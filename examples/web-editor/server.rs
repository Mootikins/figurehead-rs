//! Simple HTTP server for serving the web examples
//!
//! Run with: cargo run --manifest-path examples/web-editor/Cargo.toml
//! Or: just web-server

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Component, Path, PathBuf};

fn main() -> std::io::Result<()> {
    let port = std::env::var("PORT").unwrap_or_else(|_| "8000".to_string());
    let addr = format!("0.0.0.0:{}", port);
    let listener = TcpListener::bind(&addr)?;

    println!("Figurehead web server listens on all interfaces, port {}", port);
    println!("Available pages:");
    println!("  /index.html - Interactive editor (also at /)");
    println!("Press Ctrl+C to stop");

    for stream in listener.incoming() {
        let mut stream = stream?;
        let mut buffer = [0; 4096];
        let bytes_read = stream.read(&mut buffer)?;

        if bytes_read == 0 {
            continue;
        }

        let request = String::from_utf8_lossy(&buffer[..bytes_read]);
        let path = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("/");

        let (status, content_type, body) = match resolve_path(path) {
            Some((file_path, content_type)) => serve_file(file_path, content_type),
            None => (
                "404 Not Found".to_string(),
                "text/plain".to_string(),
                format!("404 Not Found: {}", path).into_bytes(),
            ),
        };

        write_response(&mut stream, &status, &content_type, &body)?;
        stream.flush()?;
    }

    Ok(())
}

/// Map a request path to a file in the web folder and its content type
fn resolve_path(path: &str) -> Option<(&str, &'static str)> {
    // The page reads the query string itself, for example `/?diagram=...`.
    let path = path.split('?').next().unwrap_or_default();
    match path {
        "/" | "/index.html" => Some(("index.html", "text/html")),
        "/manifest.json" => Some(("manifest.json", "application/manifest+json")),
        "/sw.js" => Some(("sw.js", "application/javascript")),
        _ => {
            // Check the part after `/pkg/`, so that `/pkg//etc/passwd` counts as absolute.
            let pkg_path = Path::new(path.strip_prefix("/pkg/")?);
            if !pkg_path.components().all(|c| matches!(c, Component::Normal(_))) {
                return None;
            }
            let content_type = if path.ends_with(".wasm") {
                "application/wasm"
            } else if path.ends_with(".js") {
                "application/javascript"
            } else if path.ends_with(".ts") {
                "application/typescript"
            } else {
                "application/octet-stream"
            };
            Some((&path[1..], content_type))
        }
    }
}

fn serve_file(path: &str, content_type: &str) -> (String, String, Vec<u8>) {
    let base_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let file_path = base_path.join(path);

    if content_type == "application/wasm" || content_type == "application/octet-stream" {
        // Binary file
        match fs::read(&file_path) {
            Ok(bytes) => ("200 OK".to_string(), content_type.to_string(), bytes),
            Err(_) => (
                "404 Not Found".to_string(),
                "text/plain".to_string(),
                format!("File not found: {}", path).into_bytes(),
            ),
        }
    } else {
        // Text file
        match fs::read_to_string(&file_path) {
            Ok(content) => ("200 OK".to_string(), content_type.to_string(), content.into_bytes()),
            Err(_) => (
                "404 Not Found".to_string(),
                "text/plain".to_string(),
                format!("File not found: {}", path).into_bytes(),
            ),
        }
    }
}

fn write_response(stream: &mut std::net::TcpStream, status: &str, content_type: &str, body: &[u8]) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\n\r\n",
        status,
        content_type,
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_pkg_paths_with_special_components() {
        for path in [
            "/pkg/../../outside.txt",
            "/pkg/..",
            "/pkg/sub/../../server.rs",
            "/pkg/./figurehead.js",
            "/pkg//etc/passwd",
            "/pkg///etc/passwd",
        ] {
            assert_eq!(resolve_path(path), None, "{path}");
        }
    }

    #[test]
    fn rejects_paths_without_a_route() {
        for path in ["", "//etc/passwd", "/../outside.txt", "/pkg", "/server.rs", "/editor.html"] {
            assert_eq!(resolve_path(path), None, "{path}");
        }
    }

    #[test]
    fn resolves_pkg_files() {
        for (path, expected) in [
            ("/pkg/figurehead.js", ("pkg/figurehead.js", "application/javascript")),
            ("/pkg/figurehead_bg.wasm", ("pkg/figurehead_bg.wasm", "application/wasm")),
            ("/pkg/figurehead.d.ts", ("pkg/figurehead.d.ts", "application/typescript")),
            ("/pkg/snippets/a/b.js", ("pkg/snippets/a/b.js", "application/javascript")),
            ("/pkg/LICENSE", ("pkg/LICENSE", "application/octet-stream")),
        ] {
            assert_eq!(resolve_path(path), Some(expected), "{path}");
        }
    }

    #[test]
    fn ignores_the_query_string() {
        for (path, expected) in [
            ("/?diagram=graph%20LR", ("index.html", "text/html")),
            ("/index.html?new=1", ("index.html", "text/html")),
            ("/manifest.json?v=2", ("manifest.json", "application/manifest+json")),
            ("/pkg/figurehead.js?v=2", ("pkg/figurehead.js", "application/javascript")),
        ] {
            assert_eq!(resolve_path(path), Some(expected), "{path}");
        }
        assert_eq!(resolve_path("/pkg/../x?a"), None);
    }

    #[test]
    fn resolves_app_files_that_exist() {
        for (path, expected) in [
            ("/", ("index.html", "text/html")),
            ("/index.html", ("index.html", "text/html")),
            ("/manifest.json", ("manifest.json", "application/manifest+json")),
            ("/sw.js", ("sw.js", "application/javascript")),
        ] {
            assert_eq!(resolve_path(path), Some(expected), "{path}");
            assert_eq!(serve_file(expected.0, expected.1).0, "200 OK", "{path}");
        }
    }
}
