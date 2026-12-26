//! Package code as WebAssembly, run inside Bot Core on every computer. It
//! reaches nothing outside itself, and the time, memory and message limits hold.
mod common;
mod pkg;
use common::Session;
use pkg::wasm::{self, Does};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const WASM: &str = "wasm32-unknown-unknown";
const FILE: &str = "hour-label-2.0.0.bcpkg";

fn answer(label: &str) -> Vec<u8> {
    json!({"schema":"bc.node-result/1","status":"ok","outputs":{"label":label},
        "reasons":[{"code":"at-or-before","message":"The event is at or before the close."}],
        "unknowns":[],"state":null,"intents":[]})
    .to_string()
    .into_bytes()
}

/// The hour label package, with `module` in place of its rules.
fn package(module: Vec<u8>) -> (Value, Vec<(&'static str, Vec<u8>)>) {
    let (mut m, mut files) = pkg::hour_package("2.0.0");
    m["parts"][0] = json!({"name":"module","role":"module","file":"module.wasm","target":WASM});
    m["capabilities"][0]["execution"] = json!({"kind":"module","part":"module"});
    m["targets"] = json!([WASM]);
    m["isolation"] = json!("sandboxed");
    m["evaluation"]["golden"] = json!(1);
    let mut cases: Value = serde_json::from_slice(&files[1].1).unwrap();
    cases["cases"].as_array_mut().unwrap().truncate(1);
    files[0] = ("module.wasm", module);
    files[1].1 = cases.to_string().into_bytes();
    (m, files)
}
fn put(s: &Session, module: Vec<u8>) {
    let (m, files) = package(module);
    pkg::put(&s.root, FILE, &pkg::assemble(m, &files));
}
/// What `package.test` says about the package's one case.
fn tried(module: Vec<u8>) -> Value {
    let mut s = Session::new();
    s.setup();
    put(&s, module);
    let t = s.call("package.test", json!({"source":FILE,"target":WASM}));
    assert_eq!(t["status"], "failed", "{t}");
    t["failures"][0]["message"].clone()
}

#[test]
fn a_module_answers_through_test_preview_apply_and_invoke() {
    let mut s = Session::new();
    s.setup();
    put(&s, wasm::module(&answer("counts"), Does::Answer));
    let seen = s.call("package.inspect", json!({"source":FILE}));
    assert_eq!(seen["findings"], json!([]), "{seen}");
    assert!(
        seen["isolation"]
            .as_str()
            .unwrap()
            .contains("no way to reach files, the network"),
        "{seen}"
    );
    let t = s.call("package.test", json!({"source":FILE,"target":WASM}));
    assert_eq!(t["status"], "passed", "{t}");
    assert_eq!(t["row"]["key"]["target"], WASM);
    assert!(t["row"]["key"]["executable"].is_string());

    // The approval names how the code runs, and nothing looser is taken for it.
    let mut install = pkg::install("hour", FILE);
    install["approve"]["isolation"] = json!("trusted-same-user");
    let p = s.call("package.preview", json!({"changes":[install]}));
    assert_eq!(p["ok"], false, "{p}");
    install["approve"]["isolation"] = json!("sandboxed");
    let changes = json!([install]);
    let p = s.call("package.preview", json!({"changes":changes}));
    assert_eq!(p["ok"], true, "{p}");
    s.apply("package.apply", json!({"changes":changes,"lock":p["lock"]}));
    let at = "2026-10-01T16:00:00.000000Z";
    let r = s.call(
        "package.invoke",
        json!({"binding":"hour","capability":"hour-label","call":{"cutoff":at,"logical_at":at,
            "config":{},"inputs":{"event":{"at":at,"closes":at}}}}),
    );
    assert_eq!(r["result"]["outputs"]["label"], "counts", "{r}");
    assert_eq!(r["receipt"]["target"], WASM);
    let live = &s.call("package.list", json!({}))["matrix"]["live"][0];
    assert_eq!(
        (&live["target"], &live["compatibility"]),
        (&json!(WASM), &json!("compatible"))
    );
}

#[test]
fn the_module_cannot_reach_out_run_on_or_take_more_than_its_share() {
    let refused = |module| tried(module).as_str().unwrap().to_owned();
    // It names something outside itself, so it never starts.
    assert!(refused(wasm::module(&answer("counts"), Does::Import)).contains("MODULE_FAILED"));
    // It never ends. The clock ends it.
    let started = Instant::now();
    assert!(refused(wasm::module(&answer("counts"), Does::LoopForever)).contains("TIMEOUT"));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(6), "{took:?}");
    // Its 64 MiB is a wall, not a request. 900 pages fit under it, 1100 don't.
    let one = |does| refused(wasm::module(&answer("counts"), does));
    assert!(one(Does::TakeAllMemory).contains("MODULE_FAILED"));
    assert!(one(Does::TakePages(1100)).contains("MODULE_FAILED"));
    let mut s = Session::new();
    s.setup();
    put(&s, wasm::module(&answer("counts"), Does::TakePages(900)));
    let t = s.call("package.test", json!({"source":FILE,"target":WASM}));
    assert_eq!(t["status"], "passed", "{t}");
}

#[test]
fn what_it_writes_is_checked_like_any_other_answer() {
    let refused = |answer: &[u8]| {
        let why = tried(wasm::module(answer, Does::Answer));
        why.as_str().unwrap().to_owned()
    };
    // The wrong value, and the right type of none.
    assert!(refused(&answer("too-late")).contains("label"));
    assert!(refused(&answer("whenever")).contains("OUTPUT_TYPE"));
    assert!(refused(b"counts").contains("BAD_FRAME"));
    // The same answer with a space in it isn't the canonical document.
    let spaced = String::from_utf8(answer("counts"))
        .unwrap()
        .replacen(':', ": ", 1);
    assert!(refused(spaced.as_bytes()).contains("BAD_FRAME"));
    assert!(refused(&vec![b'x'; 8193]).contains("OUTPUT_LIMIT"));
    let not_wasm = tried(b"\x7fELF, or anything else".to_vec());
    assert!(not_wasm.as_str().unwrap().contains("MODULE_FAILED"));
}

#[test]
fn only_webassembly_is_called_sandboxed() {
    let mut s = Session::new();
    s.setup();
    let mut code = |change: &dyn Fn(&mut Value)| {
        let (mut m, files) = package(wasm::module(&answer("counts"), Does::Answer));
        change(&mut m);
        pkg::put(&s.root, FILE, &pkg::assemble(m, &files));
        s.raw("package.inspect", json!({"source":FILE}))["error"]["code"].clone()
    };
    assert_eq!(code(&|_| {}), Value::Null);
    let native = "x86_64-unknown-linux-gnu";
    assert_eq!(
        code(&|m| {
            m["parts"][0]["target"] = json!(native);
            m["targets"] = json!([native]);
        }),
        "ISOLATION_UNAVAILABLE"
    );
    for word in ["trusted-same-user", "inert"] {
        assert_eq!(
            code(&|m| m["isolation"] = json!(word)),
            "ISOLATION_UNAVAILABLE"
        );
    }
    // The call carries no data parts, so a module can't be promised one.
    assert_eq!(
        code(&|m| {
            m["parts"][2]["role"] = json!("data");
            m["parts"][2]["file"] = json!("cases.json");
            m["capabilities"][0]["execution"]["data"] = json!(["tutor"]);
        }),
        "INVALID_MANIFEST"
    );
}
