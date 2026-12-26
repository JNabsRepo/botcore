//! Local test driver over a pinned CLI. No Core linkage, signing key or
//! preselected decision. The command is explicit same-user test authorization.
//! The two issuer hashes bind manifests and therefore exact executable bytes.
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
const TARGET: &str = "x86_64-unknown-linux-gnu";
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn read(path: impl AsRef<Path>) -> V {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
fn committed(receipt: &V, request: &str) -> Option<V> {
    let reply = &receipt["result"]["receipt"];
    (receipt["status"] == "ok"
        && receipt["result"]["state"] == "committed"
        && reply["op"] == "input.submit"
        && reply["request_id"] == request
        && reply["status"] == "ok"
        && reply["result_digest"] == hash(reply["result"].to_string().as_bytes()))
        .then(|| reply.clone())
}

#[test]
fn missing_or_unrelated_receipts_never_pass() {
    let r=json!({"status":"ok","result":{"state":"committed","receipt":{
        "op":"input.submit","request_id":"r5","status":"ok","result":{},
        "result_digest":hash(b"{}")}}});
    assert!(committed(&r,"r5").is_some());
    assert!(committed(&r,"r4").is_none());
    for path in ["/result/state","/result/receipt/op","/result/receipt/status",
        "/result/receipt/result_digest","/result/receipt/result"] {
        let mut bad = r.clone();
        *bad.pointer_mut(path).unwrap()=V::Null;
        assert!(committed(&bad,"r5").is_none());
    }
}
struct Trial {
    work: PathBuf,
    host: PathBuf,
    home: PathBuf,
    rev: u64,
    count: u64,
    active: Option<V>,
}
impl Drop for Trial {
    fn drop(&mut self) {
        if let Some(run) = self.active.take() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.raw("run.stop", json!({"run":run,"reason":"end"}), None)
            }));
        }
        let _ = fs::remove_dir_all(&self.work);
    }
}
impl Trial {
    fn new(host: &str, pin: &str) -> Self {
        let bytes = fs::read(host).unwrap();
        assert_eq!(hash(&bytes), pin);
        let work = std::env::temp_dir().join(format!(
            "outside-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::DirBuilder::new().mode(0o700).create(&work).unwrap();
        let host = work.join("core");
        fs::write(&host, bytes).unwrap();
        fs::set_permissions(&host, fs::Permissions::from_mode(0o500)).unwrap();
        let home = work.join("home");
        let mut t = Self {
            work,
            host,
            home,
            rev: 0,
            count: 0,
            active: None,
        };
        t.call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        );
        t.call("project.create",json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}));
        t.rev = 1;
        for d in ["files", "trust", "approvals"] {
            fs::create_dir_all(t.home.join(d)).unwrap();
        }
        t
    }
    fn raw(&mut self, op: &str, args: V, plan: Option<V>) -> V {
        self.count += 1;
        let mut q = json!({"api":1,"op":op,"request_id":format!("r{}",self.count),"key":format!("k{}",self.count),"args":args});
        if self.rev > 0 {
            q["project"] = json!("P");
        }
        if let Some(p) = plan {
            q["plan"] = p;
            if self.rev > 0 {
                q["expected_rev"] = json!(self.rev);
            }
        }
        let mut child = Command::new(&self.host)
            .arg(op)
            .env_clear()
            .env("BOTCORE_HOME", &self.home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(q.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let response: V = serde_json::from_slice(&out.stdout).unwrap();
        println!(
            "{}",
            json!({"request":q,"reply":response,"exit":out.status.code()})
        );
        assert_eq!(out.status.success(), response["status"] == "ok");
        response
    }
    fn call(&mut self, op: &str, args: V) -> V {
        let plan = if matches!(
            op,
            "project.create"
                | "run.start"
                | "component.add"
                | "component.pin"
                | "component.upgrade"
                | "component.rollback"
                | "component.disable"
                | "component.remove"
        ) {
            let mut a = json!({"target":"practice-root","operation":op,"proposed":args});
            if self.rev > 0 {
                a["target"] = json!("P");
                a["base"] = json!(self.rev);
            }
            Some(self.call("plan.create", a)["plan"].clone())
        } else {
            None
        };
        let mut r = self.raw(op, args, plan);
        // Never resubmit an ambiguous operation. Require the exact committed
        // reply under the original key. Keep the first timeout in the log.
        if op == "input.submit" && r["error"]["code"] == "ACK_UNKNOWN" {
            let seq = self.count;
            let receipt = self.raw("receipt.get",
                json!({"operation":op,"original_key":format!("k{seq}")}), None);
            r = committed(&receipt,&format!("r{seq}")).expect("inconclusive delivery");
        }
        assert_eq!(r["status"], "ok", "{r}");
        r["result"].clone()
    }
    fn verify_package(&mut self, dir: &str, issuer_hash: &str, probe: &V) -> (String, V) {
        let out = Path::new(dir);
        let issuer = fs::read(out.join("issuer.json")).unwrap();
        assert_eq!(hash(&issuer), issuer_hash);
        let pin: V = serde_json::from_slice(&issuer).unwrap();
        let dirs: Vec<_> = fs::read_dir(out)
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().unwrap().is_dir())
            .collect();
        assert_eq!(dirs.len(), 1);
        let alias = dirs[0].file_name().into_string().unwrap();
        let src = dirs[0].path();
        let dest = self.home.join("files").join(&alias);
        let manifest = fs::read(src.join("manifest.json")).unwrap();
        let mh = hash(&manifest);
        assert_eq!(mh, pin["manifest_hash"]);
        let m: V = serde_json::from_slice(&manifest).unwrap();
        assert_eq!(
            m["permissions"],
            json!([{"action":"read","resource":"paired-dossier"},{"action":"propose","resource":"local-review"}])
        );
        assert_eq!(m["rights"], "local-review");
        assert_eq!(m["artifacts"][0]["target"], TARGET);
        assert_eq!(
            m["artifacts"][0]["sha256"],
            hash(&fs::read(src.join("node")).unwrap())
        );
        assert_ne!(m["capabilities"][0]["name"], "source-change");
        let cases = read(src.join("cases.json"));
        for case in cases.as_array().unwrap() {
            for held in probe.as_array().unwrap() {
                assert_ne!(
                    case["input"], held["input"],
                    "use distinct held-out evidence"
                );
            }
        }
        fs::create_dir(&dest).unwrap();
        for e in fs::read_dir(&src).unwrap() {
            let e = e.unwrap();
            assert!(e.file_type().unwrap().is_file());
            fs::copy(e.path(), dest.join(e.file_name())).unwrap();
        }
        fs::write(self.home.join("trust").join(&alias), issuer).unwrap();
        let q = json!({"component":alias,"target":TARGET});
        let before = self.call("component.verify", q.clone());
        assert_eq!(before["permission"], "withheld");
        assert_eq!(before["manifest_hash"], mh);
        let mut suite = q.clone();
        suite["suite"] = json!("paired-review-v1");
        let refusal = self.raw("component.test", suite.clone(), None);
        assert_eq!(refusal["error"]["code"], "TRUST_REQUIRED");
        let approval = json!({"project":"P","publisher":m["publisher"],"manifest_hash":mh,
            "artifact":m["artifacts"][0]["sha256"],"target":TARGET,"permissions":m["permissions"],
            "isolation":"trusted-same-user","acknowledges_disk_access":true,"revoked":false,"rights":"local-review","expires":pin["expires"]});
        fs::write(self.home.join("approvals").join(&mh), approval.to_string()).unwrap();
        let verified = self.call("component.verify", q);
        assert_eq!(verified["permission"], "granted");
        let tested = self.call("component.test", suite);
        assert_eq!(tested["passed"], cases.as_array().unwrap().len());
        let report = self.call("record.get", json!({"record":tested["report"]}));
        for r in report["value"]["cases"].as_array().unwrap() {
            assert_eq!(r["expected_hash"], r["actual_hash"]);
        }
        (alias, m)
    }
    fn start(&mut self, revision: &V) {
        let r=self.call("run.start",json!({"revision":revision,"worker_grant":"w-P","mode":"continuous","launch":"detached","clock":"practice"}));
        self.active = Some(r["run"].clone());
    }
    fn stop(&mut self) {
        let r = self.call("run.stop", json!({"run":self.active,"reason":"end"}));
        assert_eq!(r["state"], "Stopped");
        self.active = None;
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    fn check_case(&mut self, f: &V, delivery: &str) -> V {
        let r = self.call("input.submit", input(f, delivery));
        assert_eq!(r["disposition"], "accepted");
        assert_eq!(r["proposal"], f["expected"]);
        let d = self.call("record.get", json!({"record":r["sinks"]["decision"]}));
        assert_eq!(d["value"]["dossier"], f["input"]);
        assert_eq!(d["value"]["proposal"], f["expected"]);
        r
    }
}
fn input(f: &V, delivery: &str) -> V {
    let mut record = f["input"].clone();
    record["cutoff"] = f["cutoff"].clone();
    record["schema"] = json!("bc.paired-rules/1");
    json!({"source":"rules","delivery":delivery,"record":record})
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [
        consent,
        host,
        host_pin,
        one,
        first_pin,
        two,
        second_pin,
        fixture,
    ] = args.as_slice()
    else {
        panic!(
            "witness --trusted-same-user HOST HOST_SHA OUT1 ISSUER_SHA1 OUT2 ISSUER_SHA2 HELD_OUT.json"
        )
    };
    assert_eq!(consent, "--trusted-same-user");
    let cases = read(fixture);
    assert_eq!(cases.as_array().unwrap().len(), 3);
    assert_eq!(cases[0]["expected"]["status"], "REVIEW");
    assert_ne!(cases[1]["expected"]["status"], "REVIEW");
    assert_eq!(
        cases[0]["input"]["contract_id"],
        cases[1]["input"]["contract_id"]
    );
    assert_ne!(
        cases[0]["input"]["current"]["revision_id"],
        cases[1]["input"]["current"]["revision_id"]
    );
    assert!(
        !cases[0]["input"]["comparisons"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    println!(
        "{}",
        json!({"host":host_pin,"issuers":[first_pin,second_pin],"held_out":hash(&cases.to_string().into_bytes()),"profile":"synthetic trusted same-user"})
    );
    let mut t = Trial::new(host, host_pin);
    let (a, m) = t.verify_package(one, first_pin, &cases);
    let plan = t.call(
        "component.resolve",
        json!({"available":[a],"draft":{"component":a,"digest_sink":true}}),
    );
    let first = t.call(
        "component.add",
        json!({"slot":"monitor","component":a,"lock":plan["lock"]}),
    );
    t.rev += 1;
    t.start(&first["revision"]);
    let review = t.check_case(&cases[0], "original");
    let duplicate = t.call("input.submit", input(&cases[0], "redelivery"));
    assert_eq!(duplicate["disposition"], "duplicate");
    assert_eq!(duplicate["receipt"], review["receipt"]);
    let mut foreign = input(&cases[0], "foreign");
    foreign["record"]["comparisons"][0]["contract_id"] = json!("different-contract");
    let refusal = t.raw("input.submit", foreign, None);
    assert_eq!(refusal["error"]["code"], "UNSCOPED_COMPARISON");
    let digest = t.call("record.get", json!({"record":review["sinks"]["digest"]}));
    assert_eq!(digest["value"]["decision"], review["sinks"]["decision"]);
    assert_eq!(digest["value"]["review"], review["sinks"]["review"]);
    let correction = t.check_case(&cases[1], "correction");
    assert!(correction["sinks"]["review"].is_null() && correction["sinks"]["digest"].is_null());
    let queue = t.call("review.list", json!({"kind":"component-review"}));
    assert_eq!(queue["items"].as_array().unwrap().len(), 1);
    assert_eq!(queue["items"][0]["id"], review["sinks"]["review"]);
    t.stop();
    let pin = hash(m.to_string().as_bytes());
    t.call(
        "component.pin",
        json!({"slot":"monitor","lock":plan["lock"],"digest":pin,"version":m["version"]}),
    );
    t.rev += 1;
    let (b, m2) = t.verify_package(two, second_pin, &cases);
    assert_ne!(m["version"], m2["version"]);
    let replacement = t.call(
        "component.resolve",
        json!({"available":[b],"draft":{"component":b,"replace_pin":pin}}),
    );
    let snap = t.call("snapshot.create", json!({"purpose":"upgrade"}));
    let upgraded=t.call("component.upgrade",json!({"slot":"monitor","replacement":b,"lock":replacement["lock"],"snapshot":snap["snapshot"]}));
    t.rev += 1;
    t.start(&upgraded["revision"]);
    let changed = t.check_case(&cases[2], "upgraded");
    t.stop();
    let snap = t.call("snapshot.create", json!({"purpose":"rollback"}));
    let prior = t.call(
        "component.rollback",
        json!({"slot":"monitor","prior":first["revision"],"snapshot":snap["snapshot"]}),
    );
    t.rev += 1;
    let lock = t.call("record.get", json!({"record":prior["lock"]}));
    assert_eq!(lock["value"]["entries"][0]["manifest_hash"], pin);
    t.start(&prior["revision"]);
    let old = t.call("input.submit", input(&cases[0], "after-rollback"));
    assert_eq!(old["disposition"], "duplicate");
    assert_eq!(old["receipt"], review["receipt"]);
    t.stop();
    let independent = t.call("component.disable",
        json!({"slot":"digest","reason":"test local review alone"}));
    t.rev += 1;
    t.start(&independent["revision"]);
    let mut different = cases[0].clone();
    // A new fictional contract keeps the same interpretation and identifiers
    // within its scope. It must never republish the optional digest.
    let dossier = &mut different["input"];
    for ptr in ["/contract_id","/baseline/contract_id","/current/contract_id"] {
        *dossier.pointer_mut(ptr).unwrap() = json!("Separate");
    }
    for row in dossier["comparisons"].as_array_mut().unwrap() {
        row["contract_id"] = json!("Separate");
    }
    let separate = t.check_case(&different, "separate");
    assert!(separate["sinks"]["review"].is_string() && separate["sinks"]["digest"].is_null());
    t.stop();
    let snapshot=t.call("snapshot.create",json!({"purpose":"remove"}));
    t.call("component.remove",json!({"slot":"monitor","snapshot":snapshot["snapshot"]}));
    t.rev += 1;
    let original = t.call("record.get", json!({"record":review["sinks"]["decision"]}));
    assert_eq!(original["value"]["proposal"], cases[0]["expected"]);
    println!(
        "{}",
        json!({"passed":true,"calls":t.count,"host":host_pin,"versions":[m["version"],m2["version"]],"review":review,"correction":correction,"upgraded":changed,"rollback":prior["revision"]})
    );
}
