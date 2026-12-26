// End-to-end executable witness over the public registry. The only child
// selected by this driver is a pre-reviewed local build of Bot Core.
use super::*;
use std::process::{Command, Stdio};

struct Driver {
    host: PathBuf,
    root: PathBuf,
    request: u64,
    revision: u64,
    running: Option<V>,
}
impl Driver {
    fn raw(&mut self, op: &str, args: V, plan: Option<V>) -> V {
        self.request += 1;
        let mut q = json!({"api":1,"op":op,"request_id":format!("q{}",self.request),"key":format!("k{}",self.request),"args":args});
        if self.revision > 0 {
            q["project"] = json!("P");
        }
        if let Some(p) = plan {
            q["plan"] = p;
            if self.revision > 0 {
                q["expected_rev"] = json!(self.revision)
            }
        }
        let mut cli = Command::new(&self.host)
            .env_clear()
            .env("BOTCORE_HOME", &self.root)
            .arg(op)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        cli.stdin
            .take()
            .unwrap()
            .write_all(q.to_string().as_bytes())
            .unwrap();
        let result = cli.wait_with_output().unwrap();
        let reply: V = serde_json::from_slice(&result.stdout).unwrap();
        println!(
            "{}",
            json!({"request":q,"exit":result.status.code(),"reply":reply})
        );
        assert_eq!(result.status.success(), reply["status"] == "ok");
        reply
    }
    fn call(&mut self, op: &str, args: V) -> V {
        let plan = if crate::registry::lookup(op).unwrap().planned() {
            let mut a = json!({"operation":op,"proposed":args,"target":"practice-root"});
            if self.revision > 0 {
                a["target"] = json!("P");
                a["base"] = json!(self.revision)
            }
            Some(self.call("plan.create", a)["plan"].clone())
        } else {
            None
        };
        let reply = self.raw(op, args, plan);
        assert_eq!(reply["status"], "ok", "{reply}");
        reply["result"].clone()
    }
}
impl Drop for Driver {
    fn drop(&mut self) {
        if let Some(run) = self.running.take() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.raw("run.stop", json!({"run":run,"reason":"end"}), None)
            }));
        }
    }
}
#[test]
#[ignore = "Requires the reviewed local CLI, module binaries and explicit digest pins"]
fn module_cli() {
    use std::os::unix::fs::PermissionsExt;
    let source = std::env::var_os("BC_MODULE_CLI")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"))
                .join("debug/botcore")
        });
    let b = fs::read(source).expect("Build reviewed CLI first");
    let h = hash(&b);
    assert_eq!(
        std::env::var("BC_MODULE_CLI_HASH").expect("Supply the reviewed binary digest"),
        h
    );
    let dir = Workspace(std::env::temp_dir().join(format!(
        "bc-cli-{}-{}",
        std::process::id(),
        hash(now().as_bytes())
    )));
    fs::create_dir(&dir.0).unwrap();
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o700)).unwrap();
    let host = dir.0.join("botcore");
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o500)
        .open(&host)
        .unwrap();
    file.write_all(&b).unwrap();
    drop(file);
    drop(b);
    println!(
        "{}",
        json!({"binary":h,"profile":"local synthetic Linux CLI and owner-approved module"})
    );
    let mut cli = Driver {
        host,
        root: dir.0.join("workspace"),
        request: 0,
        revision: 0,
        running: None,
    };
    cli.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    cli.call("project.create",json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}));
    cli.revision = 1;
    for d in ["keys", "trust", "approvals"] {
        fs::create_dir_all(cli.root.join(d)).unwrap();
    }
    let mut local = json!({"actor":"owner","id":"P"});
    let m = package(&cli.root, "v10", &mut local);
    let verified = cli.call(
        "component.verify",
        json!({"component":"v10","target":TARGET}),
    );
    assert_eq!(verified["manifest_hash"], digest(&m));
    let checked = cli.call(
        "component.test",
        json!({"component":"v10","target":TARGET,"suite":"source-watch-v1"}),
    );
    assert_eq!(checked["passed"], 10);
    let resolved = cli.call(
        "component.resolve",
        json!({"draft":{"component":"v10","digest_sink":true},"available":["v10"]}),
    );
    let active = cli.call(
        "component.add",
        json!({"component":"v10","slot":"monitor","lock":resolved["lock"]}),
    );
    cli.revision = 2;
    let run=cli.call("run.start",json!({"revision":active["revision"],"mode":"continuous","clock":"practice","launch":"detached","worker_grant":"w-P"}))["run"].clone();
    cli.running = Some(run.clone());
    let q = |i: usize, name: &str| {
        let mut r = pair(&fixtures()[i]);
        r["schema"] = json!("bc.paired-rules/1");
        r["cutoff"] = json!(TIME);
        json!({"source":"rules","delivery":name,"record":r})
    };
    let change = cli.call("input.submit", q(1, "r3"));
    assert_eq!(change["proposal"]["comparison_ids"], json!(["P7", "P8"]));
    let duplicate = cli.call("input.submit", q(1, "r3"));
    assert_eq!(duplicate["disposition"], "duplicate");
    assert_eq!(duplicate["receipt"], change["receipt"]);
    let denied = cli.raw("input.submit", q(7, "r-other"), None);
    assert_eq!(denied["error"]["code"], "UNSCOPED_COMPARISON");
    let queue = cli.call("review.list", json!({"kind":"source-change"}));
    assert_eq!(queue["items"].as_array().unwrap().len(), 1);
    assert_eq!(queue["items"][0]["id"], change["sinks"]["review"]);
    let digest = cli.call("record.get", json!({"record":change["sinks"]["digest"]}));
    assert_eq!(digest["value"]["decision"], change["sinks"]["decision"]);
    cli.call("review.record",json!({"kind":"source-adoption","target":change["sinks"]["review"],"disposition":"accept","basis":["ev-R3","M1"],"scope":"F7"}));
    let stable = cli.call("input.submit", q(6, "r4"));
    assert_eq!(stable["proposal"]["status"], "STABLE");
    cli.call("run.stop", json!({"run":run,"reason":"done"}));
    cli.running = None;
    std::thread::sleep(std::time::Duration::from_millis(100));
    let history = cli.call("record.get", json!({"record":change["sinks"]["decision"]}));
    assert_eq!(history["value"]["proposal"]["status"], "REVIEW");
    let pin = verified["manifest_hash"].clone();
    let frozen = cli.call(
        "component.pin",
        json!({"slot":"monitor","version":"1.0.0","digest":pin,"lock":active["lock"]}),
    );
    assert_eq!(frozen["revision"], "R3");
    cli.revision = 3;
    let m11 = package(&cli.root, "v11", &mut local);
    let inspected = cli.call("component.inspect", json!({"source":"v11"}));
    assert_eq!(inspected["manifest"]["version"], "1.1.0");
    let checked = cli.call(
        "component.test",
        json!({"component":"v11","suite":"source-watch-v1","target":TARGET}),
    );
    assert_eq!(checked["passed"], 11);
    let plan = cli.call(
        "component.resolve",
        json!({"available":["v11"],"draft":{"component":"v11","replace_pin":pin}}),
    );
    let snapshot = cli.call("snapshot.create", json!({"purpose":"upgrade"}))["snapshot"].clone();
    let upgraded = cli.call(
        "component.upgrade",
        json!({"slot":"monitor","replacement":"v11","lock":plan["lock"],"snapshot":snapshot}),
    );
    assert_eq!(upgraded["revision"], "R4");
    cli.revision = 4;
    let manifest = cli.root.join("files/v11/manifest.json");
    let mut bad = m11.clone();
    bad["version"] = json!("2.0.0");
    bad["protocol"] = json!(2);
    save(&manifest, &bad);
    let denied = cli.raw(
        "component.verify",
        json!({"component":"v11","target":TARGET}),
        None,
    );
    assert_eq!(denied["error"]["code"], "UNSUPPORTED_VERSION");
    save(&manifest, &m11);
    let snapshot = cli.call("snapshot.create", json!({"purpose":"rollback"}))["snapshot"].clone();
    let rollback = cli.call(
        "component.rollback",
        json!({"slot":"monitor","prior":active["revision"],"snapshot":snapshot}),
    );
    assert_eq!(rollback["revision"], "R5");
    cli.revision = 5;
    let record = cli.call("record.get", json!({"record":rollback["lock"]}));
    assert_eq!(record["value"]["entries"][0]["version"], "1.0.0");
    let disabled = cli.call(
        "component.disable",
        json!({"slot":"digest","reason":"stop secondary output"}),
    );
    assert_eq!(disabled["revision"], "R6");
    cli.revision = 6;
    let snapshot = cli.call("snapshot.create", json!({"purpose":"remove"}))["snapshot"].clone();
    let rm = cli.call(
        "component.remove",
        json!({"slot":"monitor","snapshot":snapshot}),
    );
    assert_eq!(rm["revision"], "R7");
    cli.revision = 7;
    let reinstall = cli.call(
        "component.resolve",
        json!({"available":["v10"],"draft":{"component":"v10"}}),
    );
    let restored = cli.call(
        "component.add",
        json!({"slot":"monitor","component":"v10","lock":reinstall["lock"]}),
    );
    assert_eq!(restored["revision"], "R8");
    cli.revision = 8;
    let old = cli.call("record.get", json!({"record":change["sinks"]["decision"]}));
    assert_eq!(history, old);
}
