# Basic project automation for Figurehead

default: test

# Run full test suite with nextest
test:
	cargo nextest run

# Run tests with standard cargo (fallback)
test-cargo:
	cargo test

# Run tests showing only summary
test-quiet:
	@cargo nextest run 2>&1 | grep -E "Summary|FAIL|error\[" | grep -v "^$" || echo "All tests passed"

# Run CI checks locally (fmt, clippy, test)
ci: fmt-check clippy test
	@echo "CI checks passed!"

# Check formatting
fmt-check:
	cargo fmt --all -- --check

# Fix formatting
fmt:
	cargo fmt --all

# Run clippy lints
clippy:
	cargo clippy --all-targets

# Update snapshot fixtures and run snapshot tests
snapshots-update:
	UPDATE_FIXTURES=1 cargo test --test snapshots

# Fast snapshot check without updates
snapshots:
	cargo test --test snapshots

# Render every sample diagram to the terminal for visual inspection
samples style="unicode":
	@cargo build -q -p figurehead-cli
	@for f in samples/*.mmd; do \
	  printf '\n\033[1m=== %s ===\033[0m\n\n' "$f"; \
	  ./target/debug/figurehead --log-level warn convert -i "$f" --style {{style}}; \
	done

# Render a single sample by name fragment, e.g. `just sample gantt`
sample name style="unicode":
	@cargo build -q -p figurehead-cli
	@f=$(ls samples/*{{name}}*.mmd | head -1); \
	printf '\n\033[1m=== %s ===\033[0m\n\n' "$f"; \
	./target/debug/figurehead --log-level warn convert -i "$f" --style {{style}}

# Release dry-run (patch/minor/major)
release-dry level="patch":
	cargo release {{level}}

# Release for real (patch/minor/major)
release level="patch":
	cargo release {{level}} --execute

# Build WASM module for web examples
wasm-build:
	@echo "Building WASM module..."
	wasm-pack build crates/figurehead --target web --out-dir ../../examples/web-editor/pkg

# Run web server for examples
web-server:
	cargo run --manifest-path examples/web-editor/Cargo.toml

# Build WASM and run web server
web: wasm-build web-server

# Generate current Unicode outputs for all ideal samples
ideal-current:
	mkdir -p docs/ideal-output/current
	for f in docs/ideal-output/*.mmd; do \
	  base=$(basename "$f" .mmd); \
	  FIGUREHEAD_LOG_LEVEL=off cargo run -q -p figurehead-cli -- convert -i "$f" --style unicode > "docs/ideal-output/current/${base}.unicode.current.txt"; \
	done

# Diff ideal targets vs current outputs (requires ideal-current first)
ideal-diff: ideal-current
	for f in docs/ideal-output/*.mmd; do \
	  base=$(basename "$f" .mmd); \
	  diff -u "docs/ideal-output/${base}.unicode.ideal.txt" "docs/ideal-output/current/${base}.unicode.current.txt" || true; \
	done

# Compare the output of two figurehead binaries, e.g. `just compare old/figurehead target/release/figurehead`
compare old new *args:
	python3 -I tools/compare.py {{old}} {{new}} {{args}}
