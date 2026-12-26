//! The author walkthrough, end to end, with the real programs: `bc-kit` from
//! this crate and a stock `botcore` host (set `BC_HOST`, or build Core first
//! so `../target/debug/botcore` exists). The install requests are read from
//! `docs/author-kit.md` and run as written, except the three named values
//! LOCK, REV and PLAN, which come from earlier replies.
//!
//! Needs the kit's dependencies in the local Cargo cache (or the network).
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const KIT: &str = env!("CARGO_BIN_EXE_bc-kit");

fn host() -> PathBuf {
    if let Some(h) = std::env::var_os("BC_HOST") {
        return PathBuf::from(h);
    }
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for p in ["target/debug/botcore", "target/release/botcore"] {
        if core.join(p).exists() {
            return core.join(p);
        }
    }
    panic!("BLOCKED: set BC_HOST to a stock botcore program, or build Core first");
}
fn scratch(tag: &str) -> PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("bc-kit-walk-{tag}-{}-{n}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    d
}
fn kit(dir: &Path, args: &[&str]) -> Value {
    let out = Command::new(KIT)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "bc-kit {args:?} failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
}
struct Host {
    bin: PathBuf,
    home: PathBuf,
    n: usize,
}
impl Host {
    fn new(home: PathBuf) -> Self {
        let mut h = Host {
            bin: host(),
            home,
            n: 0,
        };
        h.ok(json!({"api":1,"op":"access.bootstrap","args":{"root":"practice-root","policy":"practice"}}));
        let draft = json!({"template":"two-events/1","source":{"poll_ms":250}});
        let plan = h.ok(json!({"api":1,"op":"plan.create","args":{"operation":"project.create","target":"practice-root","proposed":{"root":"practice-root","draft":draft}}}));
        h.ok(json!({"api":1,"op":"project.create","plan":plan["result"]["plan"],"args":{"root":"practice-root","draft":draft}}));
        fs::create_dir_all(h.home.join("files")).unwrap();
        h
    }
    fn send(&mut self, mut q: Value) -> Value {
        self.n += 1;
        if q.get("request_id").is_none() {
            q["request_id"] = json!(format!("s{}", self.n));
            q["key"] = json!(format!("s{}", self.n));
        }
        let op = q["op"].as_str().unwrap().to_owned();
        let mut c = Command::new(&self.bin)
            .arg(&op)
            .env_clear()
            .env("BOTCORE_HOME", &self.home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin
            .take()
            .unwrap()
            .write_all(q.to_string().as_bytes())
            .unwrap();
        let out = c.wait_with_output().unwrap();
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("{op}: {}", String::from_utf8_lossy(&out.stdout)))
    }
    fn ok(&mut self, q: Value) -> Value {
        let r = self.send(q.clone());
        assert_eq!(r["status"], "ok", "{q}\n=> {r}");
        r
    }
    /// preview, plan and apply one list of changes.
    fn change(&mut self, changes: Value) -> Value {
        let p = self
            .ok(json!({"api":1,"op":"package.preview","project":"P","args":{"changes":changes}}));
        assert_eq!(p["result"]["ok"], true, "{p}");
        let lock = p["result"]["lock"].clone();
        let open = self.ok(json!({"api":1,"op":"project.open","project":"P","args":{}}));
        let rev = open["result"]["rev"].clone();
        let plan = self.ok(json!({"api":1,"op":"plan.create","project":"P","args":{"operation":"package.apply","target":open["result"]["revision"],"base":rev,"proposed":{"changes":changes,"lock":lock}}}));
        self.ok(json!({"api":1,"op":"package.apply","project":"P","plan":plan["result"]["plan"],"expected_rev":rev,"args":{"changes":changes,"lock":lock}}))
    }
}
fn walkthrough_lines() -> Vec<String> {
    let doc =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/author-kit.md"))
            .unwrap();
    let start = doc
        .find("<!-- walkthrough:start -->")
        .expect("start marker");
    let end = doc.find("<!-- walkthrough:end -->").expect("end marker");
    doc[start..end]
        .lines()
        .filter(|l| l.starts_with("{\"api\":1"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn starter_to_installed_package_with_the_documented_requests() {
    let dir = scratch("starter");
    kit(
        &dir,
        &[
            "init",
            "reading-check",
            "--publisher",
            "demo-author",
            "--id",
            "reading-check",
        ],
    );
    let pkg = dir.join("reading-check");
    let built = kit(&pkg, &["build", ".", "--offline"]);
    let file = PathBuf::from(built["package"].as_str().unwrap());
    // The manifest file is the canonical bytes a release record pins.
    let manifest = fs::read(built["manifest"].as_str().unwrap()).unwrap();
    assert_eq!(
        bc_kit::pkgcore::sha256_hex(&manifest),
        built["digest"].as_str().unwrap()
    );
    let report = kit(&pkg, &["conform", file.to_str().unwrap()]);
    assert_eq!(report["passed"], true, "{report}");
    let generated = kit(&pkg, &["docs", file.to_str().unwrap()]);

    let mut h = Host::new(dir.join("home"));
    fs::copy(&file, h.home.join("files/reading-check-0.1.0.bcpkg")).unwrap();
    let guide = fs::read_to_string(generated["docs"].as_str().unwrap()).unwrap();
    let mut tried = 0;
    for line in guide.lines().filter(|l| l.starts_with("botcore package.")) {
        let request = line
            .split_once("<<< '")
            .unwrap()
            .1
            .strip_suffix('\'')
            .unwrap();
        let reply = h.ok(serde_json::from_str(request).unwrap());
        if line.starts_with("botcore package.test") {
            assert_eq!(reply["result"]["status"], "passed", "{reply}");
        } else {
            assert_eq!(reply["result"]["ok"], true, "{reply}");
        }
        tried += 1;
    }
    assert_eq!(tried, 2);
    let lines = walkthrough_lines();
    assert!(
        lines.len() >= 8,
        "the guide's install section lost requests"
    );
    let (mut lock, mut rev, mut plan) = (String::new(), String::new(), String::new());
    let mut last = Value::Null;
    for line in lines {
        let line = line
            .replace("\"LOCK\"", &format!("\"{lock}\""))
            .replace("REV", &rev)
            .replace("\"PLAN\"", &format!("\"{plan}\""));
        let q: Value = serde_json::from_str(&line)
            .unwrap_or_else(|e| panic!("guide line is not JSON ({e}): {line}"));
        let r = h.ok(q.clone());
        match q["op"].as_str().unwrap() {
            "package.preview" => {
                lock = r["result"]["lock"].as_str().unwrap().to_owned();
                // Preview shows each config field's type, default and description.
                let f = &r["result"]["diff"][0]["config"]["reading-check"]["fields"][0];
                assert_eq!(
                    (&f["field"], &f["kind"], &f["default"]),
                    (&json!("limit"), &json!("integer"), &json!(30)),
                    "{r}"
                );
                assert!(
                    f["description"].as_str().is_some_and(|d| !d.is_empty()),
                    "{r}"
                );
            }
            "project.open" => rev = r["result"]["rev"].to_string(),
            "plan.create" => plan = r["result"]["plan"].as_str().unwrap().to_owned(),
            "package.test" => assert_eq!(r["result"]["status"], "passed", "{r}"),
            _ => {}
        }
        last = r;
    }
    assert_eq!(
        last["result"]["result"]["outputs"]["verdict"], "above",
        "{last}"
    );

    // Upgrade to a new version, roll back in one step, then remove.
    let pj = pkg.join("package.json");
    fs::write(
        &pj,
        fs::read_to_string(&pj)
            .unwrap()
            .replace("\"version\": \"0.1.0\"", "\"version\": \"0.2.0\""),
    )
    .unwrap();
    let built = kit(&pkg, &["build", ".", "--offline"]);
    fs::copy(
        built["package"].as_str().unwrap(),
        h.home.join("files/reading-check-0.2.0.bcpkg"),
    )
    .unwrap();
    let t = h.ok(json!({"api":1,"op":"package.test","project":"P","args":{"source":"reading-check-0.2.0.bcpkg","target":"x86_64-unknown-linux-gnu"}}));
    assert_eq!(t["result"]["status"], "passed");
    let approve = json!({"permissions":[{"action":"propose","resource":"node-outputs"},{"action":"read","resource":"node-inputs"}],"isolation":"trusted-same-user","authenticity":"own-code"});
    let before =
        h.ok(json!({"api":1,"op":"project.open","project":"P","args":{}}))["result"]["revision"]
            .clone();
    h.change(json!([{"action":"upgrade","name":"reading","source":"reading-check-0.2.0.bcpkg","approve":approve}]));
    let list = h.ok(json!({"api":1,"op":"package.list","project":"P","args":{}}));
    assert_eq!(list["result"]["bindings"]["reading"]["version"], "0.2.0");
    h.change(json!([{"action":"rollback","name":"reading","to":before}]));
    let list = h.ok(json!({"api":1,"op":"package.list","project":"P","args":{}}));
    assert_eq!(list["result"]["bindings"]["reading"]["version"], "0.1.0");
    h.change(json!([{"action":"remove","name":"reading"}]));
    let list = h.ok(json!({"api":1,"op":"package.list","project":"P","args":{}}));
    assert!(list["result"]["bindings"].as_object().unwrap().is_empty());
    let _ = fs::remove_dir_all(dir);
}

/// The guide's "Run on every computer" steps, on the starter.
#[test]
fn the_starter_becomes_a_webassembly_package_the_same_host_runs() {
    let dir = scratch("sandboxed");
    let name = "reading-check";
    kit(
        &dir,
        &["init", name, "--publisher", "demo-author", "--id", name],
    );
    let pkg = dir.join(name);
    let edit = |file: &str, from: &str, to: &str| {
        let path = pkg.join(file);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{file} lost: {from}");
        fs::write(path, text.replace(from, to)).unwrap();
    };
    let native = kit(&pkg, &["build", ".", "--offline"]);
    let before = kit(&pkg, &["conform", native["package"].as_str().unwrap()]);

    fs::rename(pkg.join("src/main.rs"), pkg.join("src/lib.rs")).unwrap();
    edit(
        "src/lib.rs",
        "fn main() {
    // One entry per capability in package.json: (capability name, function).
    bc_kit::serve(&[(\"reading-check\", check_reading)]);
}",
        "pub fn run(call: &Value) -> Value {
    match check_reading(&Call::new(call.clone(), Value::Null)) {
        Ok(answer) => answer.to_result(),
        Err(e) => Outcome::refused().because(\"within-limit\", &e.to_string()).to_result(),
    }
}
pub fn info() -> Value {
    bc_kit::json!({\"package\": \"demo-author/reading-check\"})
}
bc_kit::wasm_abi!(crate::run, crate::info);",
    );
    edit("src/lib.rs", "Result, Time}", "Result, Time, Value}");
    edit(
        "Cargo.toml",
        "[[bin]]
name = \"module\"
path = \"src/main.rs\"",
        "[lib]
crate-type = [\"cdylib\"]",
    );
    edit("package.json", "trusted-same-user", "sandboxed");
    let built = kit(&pkg, &["build", ".", "--offline"]);
    let file = built["package"].as_str().unwrap();
    let after = kit(&pkg, &["conform", file]);
    assert_eq!(after["passed"], true, "{after}");
    assert_eq!(after["target"], "wasm32-unknown-unknown");
    assert_eq!(after["cases"], before["cases"], "an answer changed");

    let mut h = Host::new(dir.join("home"));
    let source = "reading-check-0.1.0.bcpkg";
    fs::copy(file, h.home.join("files").join(source)).unwrap();
    let t = h.ok(json!({"api":1,"op":"package.test","project":"P","args":{"source":source,"target":"x86_64-unknown-linux-gnu"}}));
    assert_eq!(t["result"]["status"], "passed", "{t}");
    let approve = json!({"permissions":[{"action":"propose","resource":"node-outputs"},{"action":"read","resource":"node-inputs"}],"isolation":"sandboxed","authenticity":"own-code"});
    h.change(json!([{"action":"install","name":"reading","source":source,"approve":approve}]));
    let call = json!({"cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z","config":{},"inputs":{"reading":{"value":31,"at":"2026-10-01T13:00:00.000000Z"}}});
    let r = h.ok(json!({"api":1,"op":"package.invoke","project":"P","args":{"binding":"reading","capability":name,"call":call}}));
    assert_eq!(r["result"]["result"]["outputs"]["verdict"], "above", "{r}");
    assert_eq!(r["result"]["receipt"]["target"], "wasm32-unknown-unknown");
    // The same call straight through the kit, as an author would try it.
    let one = pkg.join("one.json");
    fs::write(&one, json!({"capability":name,"call":call}).to_string()).unwrap();
    let r = kit(&pkg, &["call", file, "--input", one.to_str().unwrap()]);
    assert_eq!(r["result"]["outputs"]["verdict"], "above", "{r}");
    let _ = fs::remove_dir_all(dir);
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if name == "target" || name == "dist" {
            continue;
        }
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(&name));
        } else {
            fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}

#[test]
fn licensed_worked_example_with_signature_entitlement_and_state() {
    let dir = scratch("licensed");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/packages/quorum-keeper");
    let pkg = dir.join("quorum-keeper");
    copy_dir(&src, &pkg);
    let kit_dir = fs::canonicalize(env!("CARGO_MANIFEST_DIR")).unwrap();
    let toml = fs::read_to_string(pkg.join("Cargo.toml"))
        .unwrap()
        .replace("../../../kit", kit_dir.to_str().unwrap());
    fs::write(pkg.join("Cargo.toml"), toml).unwrap();
    let built = kit(&pkg, &["build", ".", "--offline"]);
    let file = built["package"].as_str().unwrap().to_owned();
    assert_eq!(kit(&pkg, &["conform", &file])["passed"], true);
    let keys = kit(
        &pkg,
        &[
            "keygen",
            "--publisher",
            "example-club-tools",
            "--out",
            "keys",
        ],
    );
    let secret = keys["secret"].as_str().unwrap().to_owned();
    let key_id = keys["key_id"].as_str().unwrap().to_owned();
    kit(&pkg, &["sign", &file, "--key", &secret]);
    kit(
        &pkg,
        &[
            "grant",
            &file,
            "--key",
            &secret,
            "--out",
            "trial.entitlement",
            "--expires",
            "2099-01-01T00:00:00.000000Z",
        ],
    );
    kit(
        &pkg,
        &[
            "grant",
            &file,
            "--key",
            &secret,
            "--out",
            "old.entitlement",
            "--expires",
            "2020-01-01T00:00:00.000000Z",
        ],
    );
    let published = kit(&pkg, &["publish", &file, "--to", "registry"]);
    assert_eq!(published["row"]["access"], "licensed");
    assert!(published["row"]["signature"].is_string());

    let mut h = Host::new(dir.join("home"));
    for (from, to) in [
        (file.clone(), "files/quorum-keeper-1.0.0.bcpkg".to_owned()),
        (
            format!("{file}.sig"),
            "files/quorum-keeper-1.0.0.bcpkg.sig".to_owned(),
        ),
        (
            pkg.join("keys").join(&key_id).to_str().unwrap().to_owned(),
            format!("publishers/{key_id}"),
        ),
        (
            pkg.join("trial.entitlement").to_str().unwrap().to_owned(),
            "entitlements/trial".to_owned(),
        ),
        (
            pkg.join("old.entitlement").to_str().unwrap().to_owned(),
            "entitlements/old".to_owned(),
        ),
    ] {
        let dest = h.home.join(to);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(&from, &dest).unwrap();
    }
    let t = h.ok(json!({"api":1,"op":"package.test","project":"P","args":{"source":"quorum-keeper-1.0.0.bcpkg","target":"x86_64-unknown-linux-gnu"}}));
    assert_eq!(t["result"]["status"], "passed", "{t}");
    let i = h.ok(json!({"api":1,"op":"package.inspect","project":"P","args":{"source":"quorum-keeper-1.0.0.bcpkg"}}));
    assert_eq!(
        i["result"]["answers"]["authenticity"],
        format!("publisher-verified:{key_id}")
    );
    assert_eq!(i["result"]["answers"]["entitlement"], "missing");
    let approve = json!({"permissions":[{"action":"propose","resource":"node-outputs"},{"action":"propose","resource":"node-state"},
        {"action":"read","resource":"node-inputs"},{"action":"read","resource":"node-state"}],"isolation":"trusted-same-user","authenticity":"publisher"});
    // Without a right: refused with a free path. With an expired right: refused as expired.
    let none = h.ok(json!({"api":1,"op":"package.preview","project":"P","args":{"changes":[{"action":"install","name":"quorum","source":"quorum-keeper-1.0.0.bcpkg","approve":approve}]}}));
    assert_eq!(
        none["result"]["findings"][0]["code"], "ENTITLEMENT_REQUIRED",
        "{none}"
    );
    let old = h.ok(json!({"api":1,"op":"package.preview","project":"P","args":{"changes":[{"action":"install","name":"quorum","source":"quorum-keeper-1.0.0.bcpkg","approve":approve,"entitlement":"old"}]}}));
    assert_eq!(
        old["result"]["findings"][0]["code"], "ENTITLEMENT_EXPIRED",
        "{old}"
    );
    h.change(json!([{"action":"install","name":"quorum","source":"quorum-keeper-1.0.0.bcpkg","approve":approve,"entitlement":"trial"}]));
    let call = |present: i64, prior: Value| {
        json!({"api":1,"op":"package.invoke","project":"P","args":{"binding":"quorum","capability":"quorum",
        "call":{"cutoff":null,"logical_at":"2026-11-05T20:00:00.000000Z","config":{"quorum_percent":50},"prior_state":prior,
                "inputs":{"meeting":{"present":present,"members":10,"held_at":"2026-11-05T19:00:00.000000Z"}}}}})
    };
    let r = h.ok(call(
        3,
        json!({"misses":1,"last_meeting":"2026-10-29T19:00:00.000000Z"}),
    ));
    let result = &r["result"]["result"];
    assert_eq!(
        (
            result["outputs"]["quorum"].clone(),
            result["outputs"]["missed_in_a_row"].clone()
        ),
        (json!(false), json!(2)),
        "{r}"
    );
    assert_eq!(result["state"]["misses"], 2);
    // The second miss raises an alert a host sink can deliver, keyed to the meeting.
    assert_eq!(
        result["outputs"]["alert"],
        json!({"text":"Quorum missed 2 meetings in a row.","key":"quorum-missed-2026-11-05"}),
        "{r}"
    );
    // The lock records local references only: no signature, grant or key material.
    let list = h.ok(json!({"api":1,"op":"package.list","project":"P","args":{}}));
    let lock = list["result"]["lock_document"].to_string();
    for word in ["signature", "secret", "public_key"] {
        assert!(!lock.contains(word), "{word} in the lock: {lock}");
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_second_publisher_imports_exact_types_from_a_real_local_release() {
    let dir = scratch("two publishers");
    for (id, publisher) in [("sensor", "example-lab"), ("check", "example-desk")] {
        kit(
            &dir,
            &["init", id, "--publisher", publisher, "--id", id, "--data"],
        );
    }
    let path = dir.join("check/package.json");
    let mut source: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    source["dependencies"] = json!([{"package":"example-lab/sensor","range":{"min":"0.1.0","max":"1.0.0"},"optional":false}]);
    source["capabilities"][0]["inputs"][0]["type"] = json!("example-lab.type/reading-1");
    source["capabilities"][0]["config"]["type"] = json!("example-lab.type/limit-1");
    source["types"] = json!([source["types"][2]]);
    fs::write(&path, source.to_string()).unwrap();
    let refused = |args: &[&str], cause: &str| {
        let output = Command::new(KIT)
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && err.contains(cause),
            "{args:?} => {err}"
        );
    };
    refused(&["build", "check", "--offline"], "example-lab.type/limit-1");
    // A mathematically integral token must survive both kit and host checks.
    let cases = dir.join("sensor/cases.json");
    let before = fs::read_to_string(&cases).unwrap();
    let exact = before.replace("\"value\": 31", "\"value\": 3.1e1");
    assert_ne!(exact, before);
    fs::write(cases, exact).unwrap();
    let provider = kit(&dir, &["build", "sensor", "--offline"]);
    let p = provider["package"].as_str().unwrap();
    assert_eq!(kit(&dir, &["conform", p])["passed"], true);
    kit(&dir, &["publish", p, "--to", "shelf"]);
    let built = kit(&dir, &["build", "check", "--offline", "--dependency", p]);
    let consumer = built["package"].as_str().unwrap();
    let repeated = kit(
        &dir,
        &["build", "check", "--offline", "--registry", "shelf"],
    );
    assert_eq!(built["download"], repeated["download"]);
    let next = repeated["next_args"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(kit(&dir, &next)["passed"], true);
    let file = dir.join("shelf/index.json");
    let mut row: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    row["packages"][0]["edition"] = json!(2);
    fs::write(&file, row.to_string()).unwrap();
    refused(
        &["test", consumer, "--registry", "shelf"],
        "REGISTRY_MISMATCH",
    );
    kit(&dir, &["publish", p, "--to", "shelf"]);
    refused(&["check", consumer], "MISSING_DEPENDENCY");
    assert_eq!(
        kit(&dir, &["check", consumer, "--dependency", p])["verified"],
        true
    );
    assert_eq!(
        kit(&dir, &["test", consumer, "--registry", "shelf"])["passed"],
        true
    );
    assert_eq!(
        kit(&dir, &["conform", consumer, "--dependency", p])["passed"],
        true
    );
    let mut h = Host::new(dir.join("home"));
    for (name, file) in [("sensor", p), ("check", consumer)] {
        fs::copy(file, h.home.join("files").join(name)).unwrap();
        let r=h.ok(json!({"api":1,"op":"package.test","project":"P","args":{"source":name,"target":"x86_64-unknown-linux-gnu"}}));
        assert_eq!(r["result"]["status"], "passed");
        h.change(json!([{"action":"install","name":name,"source":name,
            "approve":{"isolation":"inert","authenticity":"own-code","permissions":source["capabilities"][0]["permissions"]}}]));
    }
    let result=h.ok(json!({"api":1,"op":"package.invoke","project":"P","args":{"binding":"check","capability":"check",
        "call":{"logical_at":"2026-10-01T14:00:00.000000Z","cutoff":null,"config":{},"inputs":{"reading":{"value":31,"at":"2026-10-01T13:00:00.000000Z"}}}}}));
    assert_eq!(result["result"]["result"]["outputs"]["verdict"], "above");
    let path = dir.join("sensor/package.json");
    let mut m: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    m["version"] = json!("0.1.1");
    m["edition"] = json!(2);
    fs::write(&path, m.to_string()).unwrap();
    let changed = kit(&dir, &["build", "sensor", "--offline"]);
    refused(
        &[
            "test",
            consumer,
            "--dependency",
            changed["package"].as_str().unwrap(),
        ],
        "EDITION_MISMATCH",
    );
    m["edition"] = json!(1);
    m["types"][1]["shape"]["fields"]["limit"]["description"] = json!("Check a changed policy.");
    fs::write(&path, m.to_string()).unwrap();
    let changed = kit(&dir, &["build", "sensor", "--offline"]);
    refused(
        &[
            "conform",
            consumer,
            "--dependency",
            changed["package"].as_str().unwrap(),
        ],
        "TYPE_DIGEST_MISMATCH",
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn starter_moves_without_the_build_machine() {
    let dir = scratch("portable");
    let exe = dir.join("bc-kit");
    fs::copy(KIT, &exe).unwrap();
    let init = Command::new(&exe)
        .current_dir(&dir)
        .env_clear()
        .args([
            "init",
            "arrival",
            "--id",
            "arrival",
            "--publisher",
            "example",
        ])
        .output()
        .unwrap();
    assert!(init.status.success());
    let project = dir.join("arrival");
    let manifest = fs::read_to_string(project.join("Cargo.toml")).unwrap();
    assert!(
        manifest.contains("path = \"sdk/kit\""),
        "starter depends on another machine"
    );
    assert!(!manifest.contains(env!("CARGO_MANIFEST_DIR")));
    assert_eq!(
        fs::read(project.join("sdk/src/components/pkgcore.rs")).unwrap(),
        include_bytes!("../../src/components/pkgcore.rs")
    );
    let moved = dir.join("a different owner");
    fs::rename(project, &moved).unwrap();
    assert!(moved.join("sdk/kit/src/lib.rs").is_file());
    let sdk_manifest = fs::read_to_string(moved.join("sdk/kit/Cargo.toml")).unwrap();
    assert!(!sdk_manifest.contains("[workspace]"));
    assert!(!sdk_manifest.contains("[[bin]]"));
    fs::remove_dir_all(dir).unwrap();
}
