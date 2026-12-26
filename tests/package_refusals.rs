//! Compatibility needs tested bytes (W05, AC-17). Each refusal goes through
//! the real registry, loader, CLI and JSON views.
mod common;
mod pkg;
use common::Session;
use serde_json::json;

fn home() -> Session {
    let mut s = Session::new();
    s.setup();
    s
}

fn err(v: &serde_json::Value) -> String {
    v["error"]["code"].as_str().unwrap_or("").to_owned()
}

#[test]
fn well_formed_wrong_digest_is_refused_everywhere() {
    let mut s = home();
    let (m, f) = pkg::deadline_package("1.0.0");
    let good = pkg::assemble(m.clone(), &f);
    pkg::put(&s.root, "good.bcpkg", &good);
    // A manifest whose listed file digest is well formed but wrong.
    let mut doc: serde_json::Value = serde_json::from_slice(&good).unwrap();
    doc["manifest"]["files"][0]["sha256"] = json!("0".repeat(64));
    pkg::put(&s.root, "lying.bcpkg", format!("{doc}\n").as_bytes());
    let v = s.raw("package.inspect", json!({"source":"lying.bcpkg"}));
    assert_eq!(err(&v), "DIGEST_MISMATCH", "{v}");
    let v = s.raw(
        "package.test",
        json!({"source":"lying.bcpkg","target":pkg::TARGET}),
    );
    assert_eq!(err(&v), "DIGEST_MISMATCH", "{v}");
    // A caller's expected download digest that is well formed but wrong.
    let v = s.raw(
        "package.inspect",
        json!({"source":"good.bcpkg","expect":"a".repeat(64)}),
    );
    assert_eq!(err(&v), "DIGEST_MISMATCH", "{v}");
    let ok = s.call(
        "package.inspect",
        json!({"source":"good.bcpkg","expect":pkg::sha(&good)}),
    );
    assert_eq!(ok["download"], pkg::sha(&good));
    assert_eq!(
        ok["digest"],
        pkg::digest(&serde_json::from_slice::<serde_json::Value>(&good).unwrap()["manifest"])
    );
    // A well formed but wrong lock is refused before any write.
    s.call(
        "package.test",
        json!({"source":"good.bcpkg","target":pkg::TARGET}),
    );
    let c = json!([pkg::install("deadlines", "good.bcpkg")]);
    let q = s.plan("package.apply", json!({"changes":c,"lock":"b".repeat(64)}));
    let v = s.cli(&q);
    assert_eq!(err(&v), "LOCK_MISMATCH", "{v}");
    assert!(
        s.call("package.list", json!({}))["bindings"]
            .as_object()
            .is_none_or(|b| b.is_empty())
    );
    // Bytes swapped on disk after binding are detected as stale state.
    let p = s.call("package.preview", json!({"changes":c}));
    s.apply("package.apply", json!({"changes":c,"lock":p["lock"]}));
    let (m2, mut f2) = pkg::deadline_package("1.0.0");
    f2[2].1 = b"# Changed tutor\n".to_vec();
    pkg::put(&s.root, "good.bcpkg", &pkg::assemble(m2, &f2));
    let list = s.call("package.list", json!({}));
    assert_eq!(list["stale"][0]["code"], "STALE_STATE", "{list}");
    let v = s.raw("package.invoke", json!({"binding":"deadlines","capability":"deadline-diff","call":{
        "cutoff":"2026-10-01T14:00:00.000000Z","logical_at":"2026-10-01T14:00:00.000000Z","config":{},
        "inputs":{"deadlines":{"a_closes":"2026-10-01T16:00:00.000000Z","b_closes":"2026-10-01T17:00:00.000000Z"}}}}));
    assert_eq!(err(&v), "STALE_STATE", "{v}");
}

#[test]
fn untested_bytes_are_unknown_not_compatible() {
    let mut s = home();
    let (m, f) = pkg::deadline_package("1.0.0");
    pkg::put(&s.root, "d.bcpkg", &pkg::assemble(m, &f));
    let i = s.call("package.inspect", json!({"source":"d.bcpkg"}));
    assert_eq!(i["answers"]["compatibility"], "unknown", "{i}");
    assert_eq!(i["answers"]["entitlement"], "free");
    assert_eq!(i["answers"]["authenticity"], "unverified");
    assert_eq!(i["answers"]["permission"], "withheld");
    let p = s.call(
        "package.preview",
        json!({"changes":[pkg::install("d","d.bcpkg")]}),
    );
    assert_eq!(p["ok"], false);
    assert_eq!(p["findings"][0]["code"], "NOT_QUALIFIED", "{p}");
    s.call(
        "package.test",
        json!({"source":"d.bcpkg","target":pkg::TARGET}),
    );
    let i = s.call("package.inspect", json!({"source":"d.bcpkg"}));
    assert_eq!(i["answers"]["compatibility"], "compatible", "{i}");
}

#[test]
fn missing_right_wrong_adapter_isolation_and_permissions() {
    let mut s = home();
    // A licensed package without an entitlement file.
    let (mut m, f) = pkg::deadline_package("1.0.0");
    m["rights"]["access"] = json!("licensed");
    pkg::put(&s.root, "paid.bcpkg", &pkg::assemble(m, &f));
    s.call(
        "package.test",
        json!({"source":"paid.bcpkg","target":pkg::TARGET}),
    );
    let p = s.call(
        "package.preview",
        json!({"changes":[pkg::install("paid","paid.bcpkg")]}),
    );
    let codes: Vec<_> = p["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].clone())
        .collect();
    assert!(codes.contains(&json!("ENTITLEMENT_REQUIRED")), "{p}");
    assert!(
        p["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["free_path"].is_string()),
        "{p}"
    );
    // A data package naming an executable it does not carry (wrong adapter).
    let (mut m, f) = pkg::deadline_package("1.0.0");
    m["capabilities"][0]["execution"] = json!({"kind":"module","part":"rules"});
    pkg::put(&s.root, "adapter.bcpkg", &pkg::assemble(m, &f));
    let v = s.raw("package.inspect", json!({"source":"adapter.bcpkg"}));
    assert_eq!(err(&v), "WRONG_ADAPTER", "{v}");
    // A requested isolation the host cannot give is refused.
    let (mut m, f) = pkg::deadline_package("1.0.0");
    m["isolation"] = json!("sandboxed");
    pkg::put(&s.root, "iso.bcpkg", &pkg::assemble(m, &f));
    let v = s.raw("package.inspect", json!({"source":"iso.bcpkg"}));
    assert_eq!(err(&v), "ISOLATION_UNAVAILABLE", "{v}");
    // An approval that covers less than the manifest asks for.
    let (m, f) = pkg::deadline_package("1.0.0");
    pkg::put(&s.root, "d.bcpkg", &pkg::assemble(m, &f));
    s.call(
        "package.test",
        json!({"source":"d.bcpkg","target":pkg::TARGET}),
    );
    let mut c = pkg::install("d", "d.bcpkg");
    c["approve"]["permissions"] = json!([{"action":"read","resource":"node-inputs"}]);
    let p = s.call("package.preview", json!({"changes":[c]}));
    assert_eq!(p["findings"][0]["code"], "PERMISSION_INSUFFICIENT", "{p}");
}

/// Lead ruling R16: every JSON document inside a package is read with Core's
/// exact document reader, so number lexemes read as decimal integers and a
/// repeated key is refused instead of silently keeping the last value.
#[test]
fn documents_inside_a_package_use_the_exact_reader() {
    let mut s = Session::new();
    s.setup();
    let with_sample = |bytes: &[u8]| {
        let (mut m, mut f) = pkg::deadline_package("1.0.0");
        m["parts"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"sample","role":"sample","file":"sample.json"}));
        f.push(("sample.json", bytes.to_vec()));
        pkg::assemble(m, &f)
    };
    pkg::put(
        &s.root,
        "lexemes.bcpkg",
        &with_sample(br#"{"limit":4.1e1,"zero":-0,"big":1.00e1}"#),
    );
    let ok = s.call("package.inspect", json!({"source":"lexemes.bcpkg"}));
    assert_eq!(ok["answers"]["entitlement"], "free", "{ok}");
    pkg::put(
        &s.root,
        "repeated.bcpkg",
        &with_sample(br#"{"limit":1,"limit":2}"#),
    );
    let r = s.raw("package.inspect", json!({"source":"repeated.bcpkg"}));
    assert_eq!(r["error"]["code"], "MALFORMED", "{r}");
}
