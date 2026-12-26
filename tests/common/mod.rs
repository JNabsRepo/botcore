#![allow(dead_code)]
pub mod wire;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
pub struct Session {
    pub root: PathBuf,
    pub project: String,
    pub seq: usize,
    pub grant: Option<String>,
}
impl Session {
    pub fn new() -> Self {
        // Two tests can start on the same tick of the clock. The count keeps
        // their folders apart.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "botcore-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        Self {
            root,
            project: "".into(),
            seq: 0,
            grant: None,
        }
    }
    pub fn cli(&self, q: &Value) -> Value {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_botcore"));
        cmd.env_clear().env("BOTCORE_HOME", &self.root);
        if let Some(g) = &self.grant {
            cmd.env("BOTCORE_GRANT", g);
        }
        let mut child = cmd
            .arg(q["op"].as_str().unwrap())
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
        let r: Value = serde_json::from_slice(&out.stdout).unwrap();
        if let Some(e) = q["op"].as_str().and_then(botcore::registry::lookup) {
            wire::validate(&botcore::registry::describe(e.op), &r);
        }
        assert_eq!(Some(botcore::exit_code(&r)), out.status.code());
        if std::env::var_os("BC_TEST_OBSERVE").is_some() {
            println!(
                "OBSERVED {} {} {}",
                q["op"].as_str().unwrap(),
                r["status"].as_str().unwrap(),
                r["error"]["code"].as_str().unwrap_or("none")
            );
        }
        r
    }
    pub fn req(&mut self, op: &str, args: Value) -> Value {
        self.seq += 1;
        let mut q = json!({"api":1,"op":op,"args":args,"request_id":format!("r{}",self.seq),"key":format!("k{}",self.seq)});
        if !self.project.is_empty() {
            q["project"] = json!(self.project)
        }
        if let Some(g) = &self.grant {
            q["grant"] = json!(g)
        }
        q
    }
    pub fn raw(&mut self, op: &str, args: Value) -> Value {
        let q = self.req(op, args);
        self.cli(&q)
    }
    pub fn inbox_receipts(&mut self) -> Value {
        let mut all = json!({});
        let mut cursor = None;
        let mut high = None;
        loop {
            let mut q = self.req("source.inspect", json!({"source":"inbox"}));
            q["page"] = json!({"limit":100});
            if let Some(c) = cursor {
                q["page"]["cursor"] = c;
            }
            let reply = self.cli(&q);
            assert_eq!(reply["status"], "ok", "{reply}");
            let mark = reply["high_water"].as_u64().unwrap();
            assert_eq!(*high.get_or_insert(mark), mark);
            let page = reply["result"]["receipts"].as_object().unwrap();
            assert!(page.len() <= 100);
            for (file, receipt) in page {
                assert!(
                    all.as_object_mut()
                        .unwrap()
                        .insert(file.clone(), receipt.clone())
                        .is_none()
                );
            }
            cursor = reply.get("cursor").cloned();
            if cursor.is_none() {
                return all;
            }
            assert!(!page.is_empty());
        }
    }
    pub fn call(&mut self, op: &str, args: Value) -> Value {
        let v = self.raw(op, args);
        assert_eq!(v["status"], "ok", "{v}");
        v["result"].clone()
    }
    pub fn plan(&mut self, op: &str, a: Value) -> Value {
        let mut p = json!({"operation":op,"proposed":a,"target":"practice-root"});
        if !self.project.is_empty() {
            let open = self.call("project.open", json!({}));
            p["base"] = open["rev"].clone();
            p["target"] = open["revision"].clone()
        }
        let plan = self.call("plan.create", p.clone());
        let mut q = self.req(op, a);
        q["plan"] = plan["plan"].clone();
        if !p["base"].is_null() {
            q["expected_rev"] = p["base"].clone()
        }
        q
    }
    pub fn apply(&mut self, op: &str, a: Value) -> Value {
        let q = self.plan(op, a);
        let r = self.cli(&q);
        assert_eq!(r["status"], "ok", "{r}");
        r["result"].clone()
    }
    pub fn setup(&mut self) {
        self.call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        );
        let v=self.apply("project.create",json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}));
        self.project = v["project"].as_str().unwrap().into();
    }
    pub fn start(&mut self, clock: &str) -> Value {
        self.apply("run.start",json!({"revision":"R1","worker_grant":"w-P","mode":"continuous","launch":"detached","clock":clock}))
    }
    pub fn deliver(&mut self, c: &str) {
        self.call(
            "practice.deliver",
            json!({"scenario":"practice","cue":c,"delivery":format!("cue-{c}-{}",self.seq)}),
        );
    }
    pub fn advance(&mut self, m: u64) -> Value {
        for _ in 0..80 {
            let v = self.raw(
                "practice.advance",
                json!({"scenario":"practice","minute":m}),
            );
            if v["status"] == "ok" {
                return v["result"].clone();
            }
            assert_eq!(v["error"]["code"], "MISSING_INPUT", "{v}");
            std::thread::sleep(std::time::Duration::from_millis(25))
        }
        panic!("no input")
    }
    pub fn until6(&mut self) {
        for c in ["A", "B", "F", "G"] {
            self.deliver(c)
        }
        self.advance(5);
        self.deliver("C");
        self.advance(6);
    }
    pub fn stop(&mut self) {
        self.call("run.stop", json!({"run":"run-1","reason":"done"}));
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    pub fn kill(&self) {
        self.kill_worker(std::path::Path::new(env!("CARGO_BIN_EXE_botcore")))
    }
    pub fn kill_worker(&self, expected: &std::path::Path) {
        #[cfg(target_os = "linux")]
        {
            let ready: Value =
                serde_json::from_slice(&fs::read(self.root.join("ready")).unwrap()).unwrap();
            let pid = ready["pid"].as_i64().unwrap() as i32;
            assert!(pid > 1);
            assert_eq!(
                fs::read_link(format!("/proc/{pid}/exe")).unwrap(),
                fs::canonicalize(expected).unwrap()
            );
            unsafe extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            // SAFETY: this is our disposable detached test worker.
            assert_eq!(unsafe { kill(pid, 9) }, 0);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Ok(bytes) = fs::read(self.root.join("ready")) {
            let Ok(info) = serde_json::from_slice::<Value>(&bytes) else {
                return;
            };
            if let Some(project) = info["project"].as_str() {
                self.project = project.to_owned();
            }
            self.grant = None;
            let _ = self.raw("run.stop", json!({"run":info["run"],"reason":"cleanup"}));
            if self.root.join("ready").exists() {
                // Preserve the home if our disposable worker is still running.
                return;
            }
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}
