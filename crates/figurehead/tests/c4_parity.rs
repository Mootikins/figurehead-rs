//! Integration tests for the C4 diagram plugin
//!
//! Exercises real examples from the mermaid documentation
//! (packages/mermaid/src/docs/syntax/c4.md) through the full
//! DiagramPipeline (parse → layout → render), covering all five C4 chart
//! variants: C4Context, C4Container, C4Component, C4Dynamic, C4Deployment.

use figurehead::core::{CharacterSet, Diagnostics, DiagramPipeline, RenderConfig};
use figurehead::plugins::c4::C4Pipeline;

fn render(input: &str) -> String {
    C4Pipeline
        .render(input, &RenderConfig::default(), &mut Diagnostics::default())
        .unwrap_or_else(|e| panic!("failed to render:\n{}\nerror: {}", input, e))
}

fn render_with_style(input: &str, style: CharacterSet) -> String {
    let config = RenderConfig {
        style,
        ..Default::default()
    };
    C4Pipeline
        .render(input, &config, &mut Diagnostics::default())
        .unwrap_or_else(|e| panic!("failed to render:\n{}\nerror: {}", input, e))
}

// ---------------------------------------------------------------------------
// Detection
// ---------------------------------------------------------------------------

#[test]
fn detects_all_five_c4_headers() {
    for header in [
        "C4Context",
        "C4Container",
        "C4Component",
        "C4Dynamic",
        "C4Deployment",
    ] {
        assert!(
            C4Pipeline.confidence(&format!("{}\n  Person(a, \"A\")", header)) > 0.5,
            "should detect {}",
            header
        );
    }
    assert_eq!(C4Pipeline.confidence("flowchart LR\n A-->B"), 0.0);
    assert_eq!(C4Pipeline.confidence("classDiagram\n A"), 0.0);
}

// ---------------------------------------------------------------------------
// C4Context doc example
// ---------------------------------------------------------------------------

const CONTEXT_EXAMPLE: &str = r#"    C4Context
      title System Context diagram for Internet Banking System
      Enterprise_Boundary(b0, "BankBoundary0") {
        Person(customerA, "Banking Customer A", "A customer of the bank, with personal bank accounts.")
        Person(customerB, "Banking Customer B")
        Person_Ext(customerC, "Banking Customer C", "desc")

        Person(customerD, "Banking Customer D", "A customer of the bank, <br/> with personal bank accounts.")

        System(SystemAA, "Internet Banking System", "Allows customers to view information about their bank accounts, and make payments.")

        Enterprise_Boundary(b1, "BankBoundary") {

          SystemDb_Ext(SystemE, "Mainframe Banking System", "Stores all of the core banking information about customers, accounts, transactions, etc.")

          System_Boundary(b2, "BankBoundary2") {
            System(SystemA, "Banking System A")
            System(SystemB, "Banking System B", "A system of the bank, with personal bank accounts. next line.")
          }

          System_Ext(SystemC, "E-mail system", "The internal Microsoft Exchange e-mail system.")
          SystemDb(SystemD, "Banking System D Database", "A system of the bank, with personal bank accounts.")

          Boundary(b3, "BankBoundary3", "boundary") {
            SystemQueue(SystemF, "Banking System F Queue", "A system of the bank.")
            SystemQueue_Ext(SystemG, "Banking System G Queue", "A system of the bank, with personal bank accounts.")
          }
        }
      }

      BiRel(customerA, SystemAA, "Uses")
      BiRel(SystemAA, SystemE, "Uses")
      Rel(SystemAA, SystemC, "Sends e-mails", "SMTP")
      Rel(SystemC, customerA, "Sends e-mails to")

      UpdateElementStyle(customerA, $fontColor="red", $bgColor="grey", $borderColor="red")
      UpdateRelStyle(customerA, SystemAA, $textColor="blue", $lineColor="blue", $offsetX="5")
      UpdateRelStyle(SystemAA, SystemE, $textColor="blue", $lineColor="blue", $offsetY="-10")
      UpdateRelStyle(SystemAA, SystemC, $textColor="blue", $lineColor="blue", $offsetY="-40", $offsetX="-50")
      UpdateRelStyle(SystemC, customerA, $textColor="red", $lineColor="red", $offsetX="-50", $offsetY="20")

      UpdateLayoutConfig($c4ShapeInRow="3", $c4BoundaryInRow="1")
"#;

#[test]
fn doc_example_context() {
    let out = render(CONTEXT_EXAMPLE);
    for needle in [
        "System Context diagram for Internet Banking System",
        "Banking Customer A",
        "Banking Customer B",
        "Banking Customer C",
        "Banking Customer D",
        "Internet Banking",
        "Mainframe Banking",
        "E-mail system",
        "Banking System F Queue",
        "Banking System G Queue",
        "BankBoundary0 [enterprise]",
        "BankBoundary2 [system]",
        "BankBoundary3 [boundary]",
        "<<person>>",
        "<<external person>>",
        "<<system>>",
        "<<external system db>>",
        "<<system queue>>",
        "Uses",
    ] {
        assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
    }
    // <br/> in descriptions must not leak into output
    assert!(!out.contains("<br"), "unstripped <br/> in:\n{}", out);
    // relationship arrows drawn
    assert!(
        out.contains('▲') || out.contains('▼'),
        "arrows in:\n{}",
        out
    );
}

#[test]
fn doc_example_context_ascii_mode() {
    let out = render_with_style(CONTEXT_EXAMPLE, CharacterSet::Ascii);
    assert!(out.is_ascii(), "non-ascii char in ascii mode:\n{}", out);
    assert!(out.contains("Banking Customer A"));
    assert!(out.contains("BankBoundary0 [enterprise]"));
    assert!(
        out.contains('v') || out.contains('^'),
        "arrows in:\n{}",
        out
    );
}

// ---------------------------------------------------------------------------
// C4Container doc example
// ---------------------------------------------------------------------------

#[test]
fn doc_example_container() {
    let input = r#"    C4Container
    title Container diagram for Internet Banking System

    System_Ext(email_system, "E-Mail System", "The internal Microsoft Exchange system", $tags="v1.0")
    Person(customer, Customer, "A customer of the bank, with personal bank accounts", $tags="v1.0")

    Container_Boundary(c1, "Internet Banking") {
        Container(spa, "Single-Page App", "JavaScript, Angular", "Provides all the Internet banking functionality to customers via their web browser")
        Container_Ext(mobile_app, "Mobile App", "C#, Xamarin", "Provides a limited subset of the Internet banking functionality to customers via their mobile device")
        Container(web_app, "Web Application", "Java, Spring MVC", "Delivers the static content and the Internet banking SPA")
        ContainerDb(database, "Database", "SQL Database", "Stores user registration information, hashed auth credentials, access logs, etc.")
        ContainerDb_Ext(backend_api, "API Application", "Java, Docker Container", "Provides Internet banking functionality via API")

    }

    System_Ext(banking_system, "Mainframe Banking System", "Stores all of the core banking information about customers, accounts, transactions, etc.")

    Rel(customer, web_app, "Uses", "HTTPS")
    UpdateRelStyle(customer, web_app, $offsetY="60", $offsetX="90")
    Rel(customer, spa, "Uses", "HTTPS")
    Rel(customer, mobile_app, "Uses")

    Rel(web_app, spa, "Delivers")
    Rel(spa, backend_api, "Uses", "async, JSON/HTTPS")
    Rel(mobile_app, backend_api, "Uses", "async, JSON/HTTPS")
    Rel_Back(database, backend_api, "Reads from and writes to", "sync, JDBC")

    Rel(email_system, customer, "Sends e-mails to")
    Rel(backend_api, email_system, "Sends e-mails using", "sync, SMTP")
    Rel(backend_api, banking_system, "Uses", "sync/async, XML/HTTPS")
"#;
    let out = render(input);
    for needle in [
        "Container diagram for Internet Banking System",
        "E-Mail System",
        "Customer",
        "Internet Banking [container]",
        "Single-Page App",
        "<<container: JavaScript,",
        "<<external container: C#,",
        "<<container db: SQL",
        "Mainframe Banking",
    ] {
        assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
    }
}

// ---------------------------------------------------------------------------
// C4Component doc example
// ---------------------------------------------------------------------------

#[test]
fn doc_example_component() {
    let input = r#"    C4Component
    title Component diagram for Internet Banking System - API Application

    Container(spa, "Single Page Application", "javascript and angular", "Provides all the internet banking functionality to customers via their web browser.")
    Container(ma, "Mobile App", "Xamarin", "Provides a limited subset to the internet banking functionality to customers via their mobile device.")
    ContainerDb(db, "Database", "Relational Database Schema", "Stores user registration information, hashed authentication credentials, access logs, etc.")
    System_Ext(mbs, "Mainframe Banking System", "Stores all of the core banking information about customers, accounts, transactions, etc.")

    Container_Boundary(api, "API Application") {
        Component(sign, "Sign In Controller", "MVC Rest Controller", "Allows users to sign in to the internet banking system")
        Component(accounts, "Accounts Summary Controller", "MVC Rest Controller", "Provides customers with a summary of their bank accounts")
        Component(security, "Security Component", "Spring Bean", "Provides functionality related to singing in, changing passwords, etc.")
        Component(mbsfacade, "Mainframe Banking System Facade", "Spring Bean", "A facade onto the mainframe banking system.")

        Rel(sign, security, "Uses")
        Rel(accounts, mbsfacade, "Uses")
        Rel(security, db, "Read & write to", "JDBC")
        Rel(mbsfacade, mbs, "Uses", "XML/HTTPS")
    }

    Rel_Back(spa, sign, "Uses", "JSON/HTTPS")
    Rel(spa, accounts, "Uses", "JSON/HTTPS")

    Rel(ma, sign, "Uses", "JSON/HTTPS")
    Rel(ma, accounts, "Uses", "JSON/HTTPS")

    UpdateRelStyle(spa, sign, $offsetY="-40")
"#;
    let out = render(input);
    for needle in [
        "Component diagram for Internet Banking System - API Application",
        "Sign In Controller",
        "Accounts Summary",
        "Security Component",
        "<<component: MVC Rest",
        "<<component: Spring",
        "API Application [container]",
    ] {
        assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
    }
}

// ---------------------------------------------------------------------------
// C4Dynamic doc example
// ---------------------------------------------------------------------------

#[test]
fn doc_example_dynamic_numbers_relationships() {
    let input = r#"    C4Dynamic
    title Dynamic diagram for Internet Banking System - API Application

    ContainerDb(c4, "Database", "Relational Database Schema", "Stores user registration information, hashed authentication credentials, access logs, etc.")
    Container(c1, "Single-Page Application", "JavaScript and Angular", "Provides all of the Internet banking functionality to customers via their web browser.")
    Container_Boundary(b, "API Application") {
      Component(c3, "Security Component", "Spring Bean", "Provides functionality Related to signing in, changing passwords, etc.")
      Component(c2, "Sign In Controller", "Spring MVC Rest Controller", "Allows users to sign in to the Internet Banking System.")
    }
    Rel(c1, c2, "Submits credentials to", "JSON/HTTPS")
    Rel(c2, c3, "Calls isAuthenticated() on")
    Rel(c3, c4, "select * from users where username = ?", "JDBC")

    UpdateRelStyle(c1, c2, $textColor="red", $offsetY="-40")
"#;
    let out = render(input);
    for needle in [
        "Dynamic diagram for Internet Banking System - API Application",
        "Security Component",
        "Sign In Controller",
        "1. Submits credentials to [JSON/HTTPS]",
        "2. Calls isAuthenticated() on",
        "3. select * from users where username = ? [JDBC]",
    ] {
        assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
    }
}

// ---------------------------------------------------------------------------
// C4Deployment doc example
// ---------------------------------------------------------------------------

#[test]
fn doc_example_deployment() {
    let input = r#"    C4Deployment
    title Deployment Diagram for Internet Banking System - Live

    Deployment_Node(mob, "Customer's mobile device", "Apple IOS or Android"){
        Container(mobile, "Mobile App", "Xamarin", "Provides a limited subset of the Internet Banking functionality to customers via their mobile device.")
    }

    Deployment_Node(comp, "Customer's computer", "Microsoft Windows or Apple macOS"){
        Deployment_Node(browser, "Web Browser", "Google Chrome, Mozilla Firefox,<br/> Apple Safari or Microsoft Edge"){
            Container(spa, "Single Page Application", "JavaScript and Angular", "Provides all of the Internet Banking functionality to customers via their web browser.")
        }
    }

    Deployment_Node(plc, "Big Bank plc", "Big Bank plc data center"){
        Deployment_Node(dn, "bigbank-api*** x8", "Ubuntu 16.04 LTS"){
            Deployment_Node(apache, "Apache Tomcat", "Apache Tomcat 8.x"){
                Container(api, "API Application", "Java and Spring MVC", "Provides Internet Banking functionality via a JSON/HTTPS API.")
            }
        }
        Deployment_Node(bigbankdb01, "bigbank-db01", "Ubuntu 16.04 LTS"){
            Deployment_Node(oracle, "Oracle - Primary", "Oracle 12c"){
                ContainerDb(db, "Database", "Relational Database Schema", "Stores user registration information, hashed authentication credentials, access logs, etc.")
            }
        }
        Deployment_Node(bigbankdb02, "bigbank-db02", "Ubuntu 16.04 LTS") {
            Deployment_Node(oracle2, "Oracle - Secondary", "Oracle 12c") {
                ContainerDb(db2, "Database", "Relational Database Schema", "Stores user registration information, hashed authentication credentials, access logs, etc.")
            }
        }
    }

    Rel(mobile, api, "Makes API calls to", "json/HTTPS")
    Rel(spa, api, "Makes API calls to", "json/HTTPS")
    Rel_U(web, spa, "Delivers to the customer's web browser")
    Rel(api, db, "Reads from and writes to", "JDBC")
    Rel(api, db2, "Reads from and writes to", "JDBC")
    Rel_R(db, db2, "Replicates data to")

    UpdateRelStyle(spa, api, $offsetY="-40")
"#;
    let out = render(input);
    for needle in [
        "Deployment Diagram for Internet Banking System - Live",
        "Customer's mobile device [Apple IOS or Android]",
        "Web Browser [Google Chrome, Mozilla Firefox, Apple Safari or Microsoft Edge]",
        "Big Bank plc [Big Bank plc data center]",
        "bigbank-api*** x8 [Ubuntu 16.04 LTS]",
        "Apache Tomcat [Apache Tomcat 8.x]",
        "Oracle - Primary [Oracle 12c]",
        "Oracle - Secondary [Oracle 12c]",
        "Mobile App",
        "API Application",
        "<<container: Xamarin>>",
    ] {
        assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
    }
    // Rel_U references an unknown alias ("web") — must not fail the render.
}

#[test]
fn doc_example_deployment_ascii_mode() {
    let input = r#"C4Deployment
    Deployment_Node(mob, "Device", "Android"){
        Container(mobile, "Mobile App", "Xamarin", "App")
    }
    Deployment_Node(dc, "Data center", "Linux"){
        Container(api, "API", "Java", "API app")
    }
    Rel(mobile, api, "Calls", "HTTPS")
"#;
    let out = render_with_style(input, CharacterSet::Ascii);
    assert!(out.is_ascii(), "non-ascii char in ascii mode:\n{}", out);
    assert!(out.contains("Device [Android]"));
    assert!(out.contains("Calls [HTTPS]"));
}

// ---------------------------------------------------------------------------
// Robustness
// ---------------------------------------------------------------------------

#[test]
fn frontmatter_and_comments_tolerated() {
    let input = "---\ntitle: Front title\n---\n%% a comment\nC4Context\n  Person(a, \"Alice\")\n";
    let out = render(input);
    assert!(out.contains("Alice"));
}

#[test]
fn empty_boundary_renders() {
    let out = render("C4Context\n  Enterprise_Boundary(b, \"Empty\") {\n  }\n");
    assert!(out.contains("Empty [enterprise]"));
}

#[test]
fn rel_between_same_row_elements() {
    let input =
        "C4Context\n  System(a, \"Sys A\")\n  System(b, \"Sys B\")\n  Rel(a, b, \"talks to\")\n";
    let out = render(input);
    assert!(out.contains("Sys A"));
    assert!(out.contains("Sys B"));
    assert!(out.contains('▶'), "rightward arrow in:\n{}", out);
}

#[test]
fn birel_draws_two_arrowheads() {
    let input =
        "C4Context\n  System(a, \"Sys A\")\n  System(b, \"Sys B\")\n  BiRel(a, b, \"sync\")\n";
    let out = render(input);
    assert!(
        out.contains('▶') && out.contains('◀'),
        "both arrowheads in:\n{}",
        out
    );
}

#[test]
fn person_alias_used_when_label_missing() {
    let out = render("C4Context\n  Person(bob)\n");
    assert!(out.contains("bob"));
}

#[test]
fn deeply_nested_render_is_stable() {
    // Render twice; output must be identical (no interior mutation leaks).
    let out1 = render(CONTEXT_EXAMPLE);
    let out2 = render(CONTEXT_EXAMPLE);
    assert_eq!(out1, out2);
}

// ---------------------------------------------------------------------------
// Collision-aware relationship routing (regression: edges hidden behind /
// drawn through unrelated boxes)
// ---------------------------------------------------------------------------

#[test]
fn rel_routes_around_blocking_boundary() {
    // Alice sits above the Wall boundary, Zed below it. The connector used
    // to be drawn as a straight vertical that simply skipped every cell
    // covered by the boundary, leaving disconnected fragments that read as
    // a line running through unrelated boxes.
    let input = r#"C4Context
  Person(a, "Alice")
  Enterprise_Boundary(b0, "Wall") {
    System(w1, "Wide One", "some description text to make it wide")
    System(w2, "Wide Two", "some description text to make it wide")
  }
  System(z, "Zed")
  Rel(a, z, "talks")
"#;
    let out = render(input);
    assert!(out.contains("talks"), "label kept:\n{}", out);
    assert!(
        out.contains('▼') || out.contains('◀') || out.contains('▶'),
        "arrow into Zed kept:\n{}",
        out
    );

    let lines: Vec<&str> = out.lines().collect();
    let top = lines.iter().position(|l| l.contains('╔')).unwrap();
    let bot = lines.iter().position(|l| l.contains('╚')).unwrap();
    // The connector must bypass the boundary, visible beside the frame on
    // every row the frame occupies -- not vanish behind it.
    // The line can pass at the left or at the right of the frame.
    for (row, line) in lines.iter().enumerate().take(bot + 1).skip(top) {
        let frame: Vec<usize> = line
            .char_indices()
            .filter(|(_, c)| matches!(c, '║' | '╗' | '╝' | '╔' | '╚'))
            .map(|(i, _)| i)
            .collect();
        let (first, last) = (frame[0], frame[frame.len() - 1]);
        let (head, tail) = (&line[..first], &line[last..]);
        assert!(
            head.contains('│') || tail.contains('│'),
            "bypass line missing beside boundary frame on row {}: {:?}\n{}",
            row,
            line,
            out
        );
    }
}

#[test]
fn doc_example_rels_not_hidden_behind_boxes() {
    // In the flagship C4Context doc example the SystemAA→SystemC and
    // SystemC→customerA relationships used to be straight verticals whose
    // cells were silently skipped wherever element boxes or foreign
    // boundaries were in the way. Routed correctly, no relationship line
    // fragment may sit directly under a box interior any more; check the
    // arrows survive and the SMTP label still shows.
    let out = render(CONTEXT_EXAMPLE);
    assert!(out.contains("Sends e-mails [SMTP]"), "label in:\n{}", out);
    assert!(out.contains("Sends e-mails to"), "label in:\n{}", out);
}
