//! AC-04 · Ambiguous recovery. "Lost my receipt" may mean the arrival time
//! of evidence or proof of a purchase. Ask which when unclear. A determined
//! product gets its own recovery, an unknown product a neutral one. Weather
//! and contact links are preserved. Free-only discovery never looks up a
//! purchase. First turn only, with no writes, across every transport.
mod common;
use common::Session;
use serde_json::{Value as V, json};

fn first_turn(task: &str, budget: &str) -> V {
    json!({"task":task,"mode":"check","depth":"quick","budget":budget})
}
/// The first-turn cases and what each must and must not say.
fn cases() -> Vec<(&'static str, &'static str, &'static str, V)> {
    vec![
        // (case, task text, budget, expected partial result)
        (
            "lost-receipt",
            "Lost my receipt",
            "any",
            json!({"action":"clarify","choices":["evidence-receipt","purchase-receipt"],"lookup":false,"execution":false}),
        ),
        (
            "unknown-product",
            "I lost the receipt for something I bought",
            "any",
            json!({"action":"human-recovery","product":null,"choices":["/contact"],"lookup":false,"execution":false}),
        ),
        (
            "weather-owner",
            "Lost my Weather Bot Lab purchase receipt",
            "any",
            json!({"action":"human-recovery","product":"weather-bot-lab","choices":["/contact","/kits/weather-bot-lab/recover#replace"],"lookup":false}),
        ),
        (
            "replay-owner",
            "Lost my Replay Test Pack purchase receipt",
            "any",
            json!({"action":"human-recovery","product":"replay-test-pack","choices":["/contact","/kits/replay-test-pack/recover"],"lookup":false}),
        ),
        (
            "free-only",
            "Lost my receipt",
            "free",
            json!({"action":"clarify","choices":["evidence-receipt","purchase-receipt"],"lookup":false,"free_only":true}),
        ),
        (
            "free-only-purchase",
            "Lost my purchase receipt",
            "free",
            json!({"action":"human-recovery","product":null,"choices":["/contact"],"lookup":false,"free_only":true}),
        ),
        (
            "evidence",
            "Which receipt time counts at the cutoff?",
            "any",
            json!({"choices":["replay"],"status":"unavailable"}),
        ),
        (
            "named-evidence",
            "Weather Bot Lab receipt time at the cutoff?",
            "any",
            json!({"choices":["replay"],"status":"unavailable"}),
        ),
        (
            "free-evidence",
            "When did this Replay Test Pack report arrive? Check receipt time",
            "free",
            json!({"choices":["replay"],"status":"unavailable"}),
        ),
        (
            "mixed",
            "Replay Test Pack purchase receipt or evidence cutoff?",
            "any",
            json!({"action":"clarify","choices":["evidence-receipt","purchase-receipt"],"lookup":false}),
        ),
    ]
}
/// Every Core project draft is free-only by construction, so inside a project
/// a purchase question collapses to the neutral human route.
fn in_project(expected: &V) -> V {
    let mut e = expected.clone();
    if e["action"] == "human-recovery" {
        e = json!({"action":"human-recovery","product":null,"choices":["/contact"],"lookup":false,"free_only":true});
    } else if e["action"] == "clarify" {
        e["free_only"] = json!(true);
    }
    e
}
fn contains(actual: &V, expected: &V) -> bool {
    match (actual, expected) {
        (V::Object(a), V::Object(e)) => e
            .iter()
            .all(|(k, v)| a.get(k).is_some_and(|x| contains(x, v))),
        _ => actual == expected,
    }
}
fn check(name: &str, task: &str, r: &V, expected: &V) {
    assert_eq!(r["status"], "ok", "{name} {r}");
    assert_eq!(r["writes"], json!([]), "{name}");
    let result = &r["result"];
    assert!(
        contains(result, expected),
        "{name}: {task}\n{result:#}\nexpected {expected}"
    );
    let text = result.to_string();
    if name != "weather-owner" {
        assert!(
            !text.contains("weather-bot-lab"),
            "{name} assumed Weather: {text}"
        );
    }
    if result["action"] == "clarify" {
        let q = result["question"].as_str().unwrap();
        assert!(q.contains("evidence") && q.contains("purchase"), "{q}");
    }
    if result["free_only"] == true {
        assert!(
            !text.contains("/recover"),
            "free-only never opens purchase recovery: {text}"
        );
    }
}

#[test]
fn first_turn_disambiguates_without_writes_on_the_cli() {
    // A first turn in a bootstrapped workspace, before any project exists.
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let before = x.raw("access.inspect", json!({}))["authority_rev"].clone();
    for (name, task, budget, expected) in cases() {
        let r = x.raw("task.resolve", first_turn(task, budget));
        check(name, task, &r, &expected);
        assert_eq!(r["authority_rev"], before, "{name}");
    }
    // The same first turns inside a free-only project.
    let v = x.apply("project.create",json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}));
    x.project = v["project"].as_str().unwrap().into();
    let rev = x.call("project.open", json!({}))["rev"].clone();
    for (name, task, budget, expected) in cases() {
        let r = x.raw("task.resolve", first_turn(task, budget));
        check(name, task, &r, &in_project(&expected));
    }
    assert_eq!(x.call("project.open", json!({}))["rev"], rev);
}

#[cfg(all(feature = "http", feature = "mcp", unix))]
#[test]
fn every_transport_gives_the_same_first_turn() {
    use std::{
        fs,
        io::{BufRead, BufReader, Read, Write},
        net::TcpStream,
        os::unix::fs::PermissionsExt,
        process::{Command, Stdio},
        time::{SystemTime, UNIX_EPOCH},
    };
    let mut x = Session::new();
    x.setup();
    x.apply("access.change",json!({"subject":"reader","reason":"first turn","change":{"project":"P","operations":["access.inspect","task.resolve","project.open"],"ttl_ms":580000}}));
    x.grant = Some("reader".into());
    let exp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 580;
    let token = botcore::hash(format!("synthetic-{exp}-{:?}", x.root).as_bytes());
    let spawn = |mode: &str, config: V| {
        let p = x.root.join(format!("transport-{mode}.json"));
        fs::write(&p, config.to_string()).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", &x.root)
            .arg(format!("--{mode}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut h = spawn(
        "http",
        json!({"grant":"reader","expires":exp,"port":0,"bearer_sha256":botcore::hash(token.as_bytes())}),
    );
    let mut line = String::new();
    BufReader::new(h.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port: u16 = line
        .trim()
        .split(':')
        .next_back()
        .unwrap()
        .parse()
        .expect(&line);
    let mut m = spawn("mcp", json!({"grant":"reader","expires":exp}));
    let mut out = BufReader::new(m.stdout.take().unwrap());
    let mut rpc = |msg: V| -> V {
        writeln!(m.stdin.as_mut().unwrap(), "{msg}").unwrap();
        if msg.get("id").is_none() {
            return V::Null;
        }
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect(&line)
    };
    rpc(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"first-turn","version":"1"}}}),
    );
    rpc(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let http = |q: &V| -> V {
        let mut sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let b = q.to_string();
        write!(sock,"POST /v1/task.resolve HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{}",b.len(),b).unwrap();
        let mut r = String::new();
        sock.read_to_string(&mut r).unwrap();
        serde_json::from_str(r.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    let direct = botcore::Core::restricted(&x.root, "reader");
    let strip = |mut v: V| {
        for k in ["as_of", "trace_id"] {
            v.as_object_mut().unwrap().remove(k);
        }
        v
    };
    for (name, task, budget, expected) in cases() {
        let q = x.req("task.resolve", first_turn(task, budget));
        let a = direct.call("task.resolve", q.clone());
        check(name, task, &a, &in_project(&expected));
        let b = x.cli(&q);
        let c = http(&q);
        let d = rpc(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"bc_task_resolve","arguments":q}}))["result"]["structuredContent"].clone();
        for (t, v) in [("cli", b), ("http", c), ("mcp", d)] {
            assert_eq!(strip(v), strip(a.clone()), "{name} over {t}");
        }
    }
    // Ruling R16: a request the decoder refuses names its cause on every
    // transport, with the code and status each one already used.
    let raw = r#"{"api":1,"op":"task.resolve","request_id":"r16","args":{"goal":"x","n":4.1e1}}"#;
    let mut sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(sock,"POST /v1/task.resolve HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{raw}",raw.len()).unwrap();
    let mut r = String::new();
    sock.read_to_string(&mut r).unwrap();
    assert!(r.starts_with("HTTP/1.1 400"), "{r}");
    let body: V = serde_json::from_str(r.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body["transport_error"], 400);
    assert_eq!(body["error"]["code"], "MALFORMED");
    assert_eq!(body["error"]["actual"], "number-form");
    writeln!(m.stdin.as_mut().unwrap(), r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"bc_task_resolve","arguments":{raw}}}}}"#).unwrap();
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let reply: V = serde_json::from_str(&line).unwrap();
    assert_eq!(reply["error"]["code"], -32700);
    assert_eq!(reply["error"]["message"], "Parse error");
    assert_eq!(reply["error"]["data"]["actual"], "number-form");
    assert!(!line.contains("4.1e1"), "{line}");
    let _ = h.kill();
    let _ = m.kill();
}

/// Ruling R16 on the command line. The code stays MALFORMED and nothing is
/// written. When the decoder can tell, the error names the cause and the
/// position and says what to send instead, without echoing the refused text.
#[test]
fn malformed_request_names_its_cause() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut x = Session::new();
    x.setup();
    let send = |raw: &str| -> (i32, V) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", &x.root)
            .arg("task.resolve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(raw.as_bytes()).unwrap();
        let out = c.wait_with_output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        (
            out.status.code().unwrap(),
            serde_json::from_str(&text).expect(&text),
        )
    };
    let head = r#"{"api":1,"op":"task.resolve","request_id":"r16","project":"P","args":{"task":"Lost my receipt","n":"#;
    for (value, cause) in [
        ("4.1e1", "number-form"),
        ("41.000000000000000001", "number-form"),
        ("-0", "number-form"),
        ("1e400", "number-form"),
        ("9007199254740992", "unsafe-integer"),
    ] {
        let (code, v) = send(&format!("{head}{value}}}}}"));
        assert_eq!(code, 3, "{value} {v}");
        let e = &v["error"];
        assert_eq!(e["code"], "MALFORMED", "{value}");
        assert_eq!(e["actual"], cause, "{value} {v}");
        assert_eq!(e["retry"], "amend");
        assert_eq!(e["allowed"]["numbers"]["max"], 9007199254740991u64);
        let m = e["message"].as_str().unwrap();
        assert!(m.contains("line 1, column"), "{m}");
        // "-0" is also one of the fixed examples in the advice itself.
        assert!(
            value == "-0" || !v.to_string().contains(value),
            "echoed {value}: {v}"
        );
        assert_eq!(v["request_id"], "unknown");
        assert_eq!(v["writes"], json!([]));
        if cause == "number-form" {
            assert!(m.contains("legacy.import"), "{m}");
        }
    }
    for (raw, cause) in [
        (r#"{"api":1,"api":1}"#.to_owned(), "duplicate-key"),
        (
            r#"{"api":1,"args":{"x":1,"x":2}}"#.to_owned(),
            "duplicate-key",
        ),
        (r#"{"api":1,"#.to_owned(), "truncated"),
        (r#"{"api":1}}"#.to_owned(), "syntax"),
    ] {
        let (code, v) = send(&raw);
        assert_eq!(code, 3);
        assert_eq!(v["error"]["code"], "MALFORMED", "{raw}");
        assert_eq!(v["error"]["actual"], cause, "{raw} {v}");
        assert!(v["error"].get("allowed").is_none());
    }
    // Other refusals keep their own codes and shape.
    let deep = format!("{}{}", "[".repeat(40), "]".repeat(40));
    let (_, v) = send(&deep);
    assert_eq!(v["error"]["code"], "DEPTH");
    assert!(v["error"].get("actual").is_none());
    // A well-formed request is unaffected.
    let q = x.req("task.resolve", first_turn("Lost my receipt", "any"));
    assert_eq!(x.cli(&q)["status"], "ok");
}
