//! Start with only the program. Each command runs in a new process in an
//! empty directory. No imports from the Core library, project files or guides.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Trial {
    dir: PathBuf,
    count: usize,
}
impl Drop for Trial {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
impl Trial {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "first-team-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        Self { dir, count: 0 }
    }
    fn program(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"));
        c.env_clear()
            .current_dir(&self.dir)
            .env("BOTCORE_HOME", self.dir.join("fresh"));
        c
    }
    fn send(&mut self, q: &Value) -> Value {
        self.count += 1;
        assert!(self.count <= 12, "Too many requests");
        let mut child = self
            .program()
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
        assert_eq!(out.status.success(), r["status"] == "ok");
        assert_eq!(r["request_id"], q["request_id"]);
        assert_eq!(r["op"], q["op"]);
        println!(
            "{} {} {} {} bytes, next {}, error {}",
            self.count,
            r["op"],
            r["status"],
            out.stdout.len(),
            r["next"][0]["op"],
            r["error"]["code"]
        );
        if r["op"] == "task.resolve" && r["status"] == "ok" {
            println!(
                "task {} status {} steps {} next {}",
                q["args"]["task"],
                r["result"]["status"],
                r["result"]["context"]["steps"],
                r["next"]
            );
        }
        r
    }
    // Only add envelope fields described by the starter. In particular, do
    // not manufacture a project id, plan token, proposed arguments or draft.
    fn follow(&mut self, r: &Value) -> Value {
        let step = &r["next"][0];
        assert!(
            step["op"].is_string() && step["args"].is_object(),
            "No usable next after {}: {}",
            r["op"],
            r["next"]
        );
        assert!(step.get("substitute").is_none());
        let mut q = step.clone();
        q.as_object_mut().unwrap().remove("scope");
        q["api"] = json!(1);
        q["request_id"] = json!(format!("request-{}", self.count));
        q["key"] = json!(format!("action-{}", self.count));
        let reply = self.send(&q);
        assert_eq!(
            reply["status"], "ok",
            "failed {}: {}",
            q["op"], reply["error"]
        );
        reply
    }
}

#[test]
fn from_help_to_each_nodes_receipt_without_guessing() {
    station(None);
}

#[test]
fn station_build_modes_and_read_only_reopen() {
    station(Some("together"));
    station(Some("delegate"));
}

fn station(mode: Option<&str>) {
    let mut t = Trial::new();
    let help = t.program().arg("--help").output().unwrap();
    assert!(help.status.success());
    // Each request in the help is a heredoc that may span several lines.
    let mut start = String::from_utf8(help.stdout)
        .unwrap()
        .split("<<'JSON'\n")
        .skip(1)
        .filter_map(|rest| serde_json::from_str::<Value>(rest.split("\nJSON").next()?).ok())
        .find(|q| q["args"]["profile"] == "start" && q["args"]["goal"] == "build a bot team")
        .expect("team discovery in --help");
    assert_eq!(start["args"]["free_only"], true);
    if let Some(mode) = mode {
        start["args"]["mode"] = json!(mode);
    }
    let discovery = t.send(&start);
    assert!(discovery.to_string().len() <= 8192);
    let starter = discovery["result"]["start"]["starter"]["text"]
        .as_str()
        .unwrap();
    assert!(starter.len() <= 2048);
    let first: Value = serde_json::from_str(
        starter
            .lines()
            .find_map(|l| l.strip_prefix("First request: "))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(first["op"], "task.resolve");
    assert_eq!(first["args"]["budget"], "free");
    let unbound = t.send(&first);
    assert_eq!(unbound["error"]["code"], "BINDING_REQUIRED");
    assert!(!t.dir.join("fresh").exists());
    assert_eq!(unbound["next"][0]["op"], "access.bootstrap");
    // The practice owner agrees. Retry only because the response says so.
    t.follow(&unbound);
    assert!(
        unbound["error"]["message"]
            .as_str()
            .unwrap()
            .contains("send this request again")
    );
    let task = t.send(&first);
    assert_eq!(task["status"], "ok");
    assert_eq!(task["result"]["context"]["free_only"], true);
    let plan = t.follow(&task);
    assert_eq!(plan["op"], "team.plan");
    let out = &plan["result"];
    let order = out["plan"]["order"].as_array().unwrap();
    assert!(order.len() >= 3);
    assert!(
        order
            .iter()
            .all(|n| out["plan"]["nodes"][n.as_str().unwrap()]["pin"]["free"] == true)
    );
    assert_eq!(out["issues"], json!([]));
    assert_eq!(out["starter"]["free_only"], true);
    // The owner reviews the plan, accepts its zero cost and authorizes
    // creating and running this exact fictional team.
    let review = t.follow(&plan);
    assert_eq!(review["op"], "plan.create");
    assert_eq!(review["result"]["cost_usd_micros"], 0);
    assert_eq!(review["result"]["diff"]["draft"], out["starter"]);
    assert_eq!(review["next"][0]["args"], review["result"]["diff"]);
    assert_eq!(review["next"][0]["plan"], review["result"]["plan"]);
    let created = t.follow(&review);
    assert_eq!(created["op"], "project.create");
    let ran = t.follow(&created);
    assert_eq!(ran["op"], "team.run");
    assert_eq!(ran["result"]["status"], "complete");
    assert_eq!(ran["result"]["receipts"], order.len());
    assert_eq!(
        ran["result"]["outputs"]["verdict"]["value"]["verdict"],
        "YES"
    );
    assert_eq!(ran["next"][0]["project"], created["result"]["project"]);
    assert_eq!(ran["next"][0]["args"]["run"], ran["result"]["run"]);
    let inspected = t.follow(&ran);
    assert_eq!(inspected["op"], "team.inspect");
    let receipts = inspected["result"]["receipts"].as_array().unwrap();
    assert_eq!(receipts.len(), order.len());
    for (receipt, node) in receipts.iter().zip(order) {
        assert_eq!(&receipt["node"], node);
        assert_eq!(receipt["content_digest"].as_str().unwrap().len(), 64);
    }
    println!(
        "{} requests including the unbound refusal. {} receipts in plan order.",
        t.count,
        receipts.len()
    );
    assert_eq!(t.count, 9);
    if mode.is_some() {
        for read in ["challenge", "check"] {
            let mut q = first.clone();
            q["project"] = created["result"]["project"].clone();
            q["args"]["mode"] = json!(read);
            q["review"] = json!(true);
            q["request_id"] = json!(format!("reopen-{read}"));
            let response = t.send(&q);
            assert_eq!(response["status"], "ok", "{response}");
            assert_eq!(response["writes"], json!([]));
            if read == "challenge" {
                assert_eq!(response["next"], json!([]));
            } else {
                assert_eq!(response["next"][0]["op"], "team.inspect");
                assert_eq!(response["next"][0]["review"], true);
            }
        }
    }
}
