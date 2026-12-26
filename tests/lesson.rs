//! Public-client example. Compiles without linking Core.
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};
fn run(c: &mut Command, data: &V) -> (V, i32) {
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(data.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        serde_json::from_slice(&out.stdout).unwrap_or(V::Null),
        out.status.code().unwrap(),
    )
}
struct Client {
    base: PathBuf,
    file: PathBuf,
    pin: String,
    permit: bool,
    licensed: bool,
    agent: bool,
    n: usize,
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}
impl Client {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!(
            "lesson-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let mut c = Self {
            file: dir.join("book.bc"),
            base: dir,
            pin: String::new(),
            permit: true,
            licensed: false,
            agent: false,
            n: 0,
        };
        c.call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        );
        c.call("project.create",json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}));
        c
    }
    fn command(&self) -> Command {
        let mut c = Command::new(
            env::var("REVIEW_IMAGE").unwrap_or_else(|_| env!("CARGO_BIN_EXE_botcore").to_owned()),
        );
        c.env_clear()
            .env("BOTCORE_HOME", self.base.join("local"))
            .env("BOTCORE_LESSON_FILE", &self.file)
            .env("BOTCORE_LESSON_PIN", &self.pin);
        if self.permit {
            c.env("BOTCORE_LESSON_ALLOW", format!("P:{}", self.pin));
        }
        if self.licensed {
            c.env("BOTCORE_LESSON_ENTITLED", format!("P:{}", self.pin));
        }
        if self.agent {
            c.env("BOTCORE_GRANT", "helper");
        }
        c
    }
    // File inspection consumes no request body. Sending even JSON null can race
    // the inspector's exit. Keep this path separate from stdin-based requests.
    fn inspect(&self) -> std::process::Output {
        self.command()
            .args(["--lesson", "inspect"])
            .arg(&self.file)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }
    fn load(&mut self, r: &V) -> V {
        let (v, e) = run(self.command().args(["--lesson", "write"]), r);
        assert_eq!(e, 0);
        fs::write(&self.file, format!("{v}\n")).unwrap();
        let inspected = self.inspect();
        assert!(inspected.status.success());
        let x: V = serde_json::from_slice(&inspected.stdout).unwrap();
        self.pin = x["download"].as_str().unwrap().to_owned();
        x
    }
    fn raw(&mut self, op: &str, args: V) -> V {
        let mut q = json!({"api":1,"op":op,"args":args});
        if !matches!(op, "access.bootstrap" | "project.create")
            && !(op == "plan.create" && args["operation"] == "project.create")
        {
            q["project"] = json!("P");
        }
        if self.agent {
            q["grant"] = json!("helper");
        }
        if matches!(
            op,
            "project.create"
                | "access.change"
                | "component.add"
                | "component.upgrade"
                | "component.rollback"
                | "component.pin"
                | "component.disable"
                | "component.remove"
        ) {
            let mut p = json!({"operation":op,"target":"practice-root","proposed":args});
            if op != "project.create" {
                let current = self.call("project.open", json!({}));
                p["target"] = current["revision"].clone();
                p["base"] = current["rev"].clone();
                q["expected_rev"] = current["rev"].clone();
            }
            q["plan"] = self.call("plan.create", p)["plan"].clone();
        }
        self.n += 1;
        q["request_id"] = json!(format!("r{}", self.n));
        q["key"] = json!(format!("k{}", self.n));
        let (v, code) = run(self.command().arg(op), &q);
        if let Ok(d) = env::var("EXPORT_EXAMPLE") {
            fs::write(format!("{d}/{:02}-{op}.json", self.n), q.to_string()).unwrap();
            println!(
                "{} {op} {code} {} {}",
                self.n, v["status"], v["error"]["code"]
            );
        }
        assert!(v.is_object(), "{op} {code}");
        v
    }
    fn call(&mut self, op: &str, a: V) -> V {
        let v = self.raw(op, a);
        assert_eq!(v["status"], "ok", "{v}");
        v["result"].clone()
    }
    fn resolve(&mut self, h: &V) -> V {
        let x = &h["reference"];
        let t = "x86_64-unknown-linux-gnu";
        let inspect = self.call("component.inspect", json!({"source":x}));
        assert_eq!(inspect["digest"], h["manifest_hash"]);
        let verify = self.call("component.verify", json!({"component":x,"target":t}));
        assert_eq!(verify["availability"], true);
        let lock = self.call(
            "component.resolve",
            json!({"draft":{"component":x},"available":[x]}),
        );
        self.call(
            "component.test",
            json!({"component":x,"target":t,"suite":"replay-v1"}),
        );
        lock["lock"].clone()
    }
}
fn recipe() -> V {
    serde_json::from_str(include_str!("lesson.json")).unwrap()
}
#[test]
fn file_inspection_needs_no_request_and_rejects_damage() {
    let mut client = Client::new();
    let expected = client.load(&recipe());
    for _ in 0..16 {
        let out = client.inspect();
        assert!(out.status.success());
        assert_eq!(serde_json::from_slice::<V>(&out.stdout).unwrap(), expected);
    }
    fs::write(&client.file, b"{}\n").unwrap();
    let out = client.inspect();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
}
fn query() -> V {
    json!({"source":{"lesson":"lesson-book-drive","case":"delivery"},"boundary":{"view":"known"},"lock":"practice-v1"})
}
#[test]
fn offline_exchange() {
    let mut c = Client::new();
    let h = c.load(&recipe());
    let slot = &h["slot"];
    let lock = c.resolve(&h);
    let add = json!({"slot":slot,"component":h["reference"],"lock":lock});
    c.permit = false;
    assert_eq!(
        c.raw("component.add", add.clone())["error"]["code"],
        "FORBIDDEN"
    );
    c.permit = true;
    c.call("component.add", add);
    let replay = c.call("replay.run", query());
    assert_eq!(replay["decisions"][0]["verdict"], "YES");
    assert_eq!(replay["decisions"][0]["visible"], json!(["A"]));
    c.call("access.change",json!({"subject":"helper","reason":"check one fictional case","change":{"project":"P","operations":["replay.run"]}}));
    c.agent = true;
    let agent = c.call("replay.run", query());
    assert_eq!(replay["decisions"], agent["decisions"]);
    assert_eq!(replay["run"], agent["run"]);
    c.agent = false;
    let original = fs::read(&c.file).unwrap();
    let mut bad: V = serde_json::from_slice(&original).unwrap();
    bad["manifest"]["core"] = json!("0.0.1");
    fs::write(&c.file, format!("{bad}\n")).unwrap();
    assert_eq!(
        c.raw("replay.run", query())["error"]["code"],
        "UNSUPPORTED_VERSION"
    );
    bad["manifest"]["core"] = h["manifest"]["core"].clone();
    bad["content"]["lesson"] = json!("changed");
    fs::write(&c.file, format!("{bad}\n")).unwrap();
    assert_eq!(c.raw("replay.run", query())["error"]["code"], "INTEGRITY");
    fs::write(&c.file, &original).unwrap();
    c.call("component.pin",json!({"slot":slot,"lock":lock,"version":h["manifest"]["version"],"digest":h["manifest_hash"]}));
    c.call(
        "component.disable",
        json!({"slot":slot,"reason":"end trial"}),
    );
    assert_ne!(c.raw("replay.run", query())["status"], "ok");
    let snap = c.call("snapshot.create", json!({"purpose":"practice"}));
    c.call(
        "component.remove",
        json!({"slot":slot,"snapshot":snap["snapshot"]}),
    );
    assert_eq!(
        c.call("record.get", json!({"record":replay["run"]}))["value"]["results"][0]["verdict"],
        "YES"
    );
}
#[test]
fn retained_versions_and_interrupted_upgrade() {
    let mut c = Client::new();
    let first = c.load(&recipe());
    let lock = c.resolve(&first);
    let slot = &first["slot"];
    let old = c.call(
        "component.add",
        json!({"component":first["reference"],"lock":lock,"slot":slot}),
    );
    let before = c.call("replay.run", query());
    let mut r = recipe();
    r["version"] = json!("1.1.0");
    r["tutor_revision"] = json!(2);
    r["vectors"]["cases"][0]["reports"][1]["received"] = json!(6);
    let second = c.load(&r);
    let next = c.resolve(&second);
    assert_ne!(next, lock);
    let snap = c.call("snapshot.create", json!({"purpose":"practice"}))["snapshot"].clone();
    let args = json!({"slot":slot,"lock":next,"replacement":second["reference"],"snapshot":snap});
    // Abort after planning, reopen with the old bytes, then retry with the exact same intent.
    let token = c.call(
        "plan.create",
        json!({"operation":"component.upgrade","proposed":args,"target":old["revision"],"base":2}),
    );
    assert!(token["plan"].is_string());
    c.load(&recipe());
    assert_eq!(c.call("replay.run", query())["run"], before["run"]);
    assert_ne!(c.raw("component.upgrade", args.clone())["status"], "ok");
    c.load(&r);
    c.call("component.upgrade", args);
    let after = c.call("replay.run", query());
    assert_eq!(after["decisions"][0]["verdict"], "REVIEW");
    assert_eq!(after["decisions"][0]["provenance"]["version"], "1.1.0");
    let snap = c.call("snapshot.create", json!({"purpose":"practice"}))["snapshot"].clone();
    let rollback = json!({"slot":slot,"snapshot":snap,"prior":old["revision"]});
    assert_ne!(
        c.raw("component.rollback", rollback.clone())["status"],
        "ok"
    );
    assert_eq!(c.call("replay.run", query())["run"], after["run"]);
    c.load(&recipe());
    c.call("component.rollback", rollback);
    assert_eq!(
        c.call("replay.run", query())["decisions"][0]["verdict"],
        "YES"
    );
    for v in [&after, &before] {
        let rec = c.call("record.get", json!({"record":v["run"]}))["value"].clone();
        assert_eq!(rec["results"][0]["verdict"], v["decisions"][0]["verdict"]);
        assert_eq!(rec["provenance"], v["decisions"][0]["provenance"]);
    }
}
#[test]
fn licensed_requires_explicit_approval_and_keeps_partial_history() {
    for both in [false, true] {
        let mut c = Client::new();
        let mut r = recipe();
        let mut a = r["vectors"]["cases"][0].clone();
        a["id"] = json!("A");
        let mut b = a.clone();
        b["id"] = json!("B");
        r["vectors"]["cases"] = json!([a, b]);
        for row in r["vectors"]["cases"].as_array_mut().unwrap() {
            row["expected"] = json!({"verdict":"YES","visibleIds":["A"]});
        }
        assert_ne!(run(c.command().args(["--lesson", "write"]), &r).1, 0);
        r["product"] = json!("replay-test-pack");
        r["access"] = json!("licensed");
        let h = c.load(&r);
        let slot = &h["slot"];
        let test = json!({"component":h["reference"],"target":"x86_64-unknown-linux-gnu","suite":"replay-v1"});
        assert_eq!(c.raw("component.test", test)["error"]["code"], "FORBIDDEN");
        c.licensed = true;
        let lock = c.resolve(&h);
        c.call(
            "component.add",
            json!({"slot":slot,"component":h["reference"],"lock":lock}),
        );
        let args = |doc: V| json!({"suite":{"lesson":slot},"actual":doc,"expected":"embedded","coverage":"full"});
        let initial = json!({"schema":"ss.replay.results/1","inputs":[a,b],"results":[{"id":"A","verdict":"NO","visibleIds":["A"]},{"id":"B","verdict":if both{"NO"}else{"YES"},"visibleIds":["A"]}]});
        let first = c.call("collection.compare", args(initial.clone()))["report"].clone();
        let one = json!({"schema":"ss.replay.results/1","inputs":[a],"results":[{"id":"A","verdict":"YES","visibleIds":["A"]}]});
        let mut weak = one.clone();
        weak.as_object_mut().unwrap().remove("inputs");
        let mut broken = initial.clone();
        broken["results"][1]["id"] = json!("unknown");
        broken["results"][0]["verdict"] = json!("YES");
        for (i, doc) in [weak, broken].into_iter().enumerate() {
            let blocked = c.raw("collection.compare", args(doc));
            let report = &blocked["result"]["report"];
            let s = &blocked["result"]["summary"];
            assert_eq!(s["blocked"], true);
            assert_eq!(s["historySaved"], 0);
            assert_eq!(s[if i == 0 { "unverified" } else { "unrecorded" }], 1);
            assert_eq!(report["history"], first["history"]);
            assert_eq!(report["historyUpdates"], json!([]));
            if i == 1 {
                assert_eq!(report["rows"][0]["change"], "unrecorded");
            }
        }
        let partial = c.raw("collection.compare", args(one));
        let fix = &partial["result"]["report"];
        let s = &partial["result"]["summary"];
        assert_eq!(s["missing"], 1);
        assert_eq!(s["historySaved"], 1);
        assert_eq!(s["fixed"], 1);
        assert_eq!(s["blocked"], false);
        assert_eq!(fix["status"], 2);
        assert_eq!(fix["historyUpdates"], json!(["A"]));
        assert_eq!(fix["history"][1], first["history"][1]);
        c.licensed = false;
        assert_eq!(
            c.raw("collection.compare", args(initial.clone()))["error"]["code"],
            "FORBIDDEN"
        );
        c.licensed = true;
        let after = c.call("collection.compare", args(initial));
        assert_eq!(after["summary"]["regressed"], 1);
        assert_eq!(after["summary"]["unchanged"], 1);
        assert_eq!(after["summary"]["firstDifference"]["row"], 1);
        assert_eq!(after["report"]["rows"][0]["change"], "regressed");
        assert_eq!(after["report"]["rows"][1]["change"], "unchanged");
    }
}
