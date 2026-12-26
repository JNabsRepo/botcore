//! AC-03 · Path bridge. The Catalogue product record links to a separately
//! versioned, authority-free ordered path. task.resolve accepts the exact,
//! unmodified linked body and returns ordered executable steps. Every
//! counterexample keeps its own state: unsupported item, no resources, valid
//! link, stale revision, legacy ss.path/1, unknown version, withdrawn step,
//! offline fallback, and the distinct missing, refused and stale steps.
use serde_json::{Value as V, json};
use std::{fs, path::PathBuf, process::Command};

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "agent-path-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let h = Self(root);
        let out = h
            .cmd()
            .args(["--replay", "start", "--text"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        h
    }
    fn cmd(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"));
        c.env_clear().env("BOTCORE_HOME", self.0.join("home"));
        c
    }
    /// The interop transport: one JSON request on standard input, exit code kept.
    fn resolve(&self, args: V) -> (i32, V) {
        self.op(
            "task.resolve",
            json!({"api":1,"request_id":"t-1","project":"P","op":"task.resolve","args":args}),
        )
    }
    fn op(&self, op: &str, q: V) -> (i32, V) {
        use std::io::Write;
        let mut child = self
            .cmd()
            .arg(op)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(q.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let v: V = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["writes"], json!([]), "task.resolve never writes: {v}");
        (out.status.code().unwrap(), v)
    }
}

/// The Catalogue product record exactly as the rehearsal served it in
/// review/interop/catalogue-response.json, with the new typed relation added
/// by the producer. Product fields are unchanged.
fn product_record() -> V {
    let mut r: V = serde_json::from_str(include_str!("agent/catalogue-response.json")).unwrap();
    r["path"] = json!({"rel":"ss.path","schema":"ss.path/1","path_revision":"2026-12-15.3",
        "accept":["ss.path/1@2026-12-15.3"],"task":"replay","mode":"teach","depth":"detail","budget":"free",
        "href":"/for-agents/path-replay.json?mode=teach&depth=detail&budget=free","authority":"none"});
    r
}
/// The site producer's ss.path/1 body for the Replay task, captured from
/// /for-agents/path-replay.json with the free budget. Real step revisions:
/// content versions for Learn and Edge, reviewed card digests for curated pages.
fn linked_path() -> V {
    serde_json::from_str(include_str!("agent/path-replay-teach-free.json")).unwrap()
}

#[test]
fn unsupported_item_as_path_is_rejected_with_the_link_to_follow() {
    let h = Home::new("item");
    let (code, v) = h.resolve(json!({"task":"replay","mode":"teach","depth":"detail","budget":"free","resources":product_record()}));
    assert_eq!(code, 3, "{v}");
    assert_eq!(v["error"]["code"], "UNSUPPORTED_PATH");
    assert_eq!(v["error"]["field"], "/args/resources");
    // The remedy names the relation. Core never turns a product description into steps.
    let next = &v["next"][0];
    assert_eq!(next["op"], "task.resolve", "{v}");
    assert_eq!(
        next["replace"]["/args/resources"]["href"],
        "/for-agents/path-replay.json?mode=teach&depth=detail&budget=free"
    );
    assert_eq!(next["replace"]["/args/resources"]["schema"], "ss.path/1");
    assert!(v.get("result").is_none());
    // Without a relation the record still fails, with no invented link.
    let mut bare = product_record();
    bare.as_object_mut().unwrap().remove("path");
    let (code, v) = h.resolve(
        json!({"task":"replay","mode":"teach","depth":"detail","budget":"free","resources":bare}),
    );
    assert_eq!(code, 3);
    assert_eq!(v["error"]["code"], "UNSUPPORTED_PATH");
    assert_eq!(v["next"], json!([]));
}

#[test]
fn valid_link_returns_ordered_executable_steps_with_real_revisions() {
    let h = Home::new("valid");
    let body = linked_path();
    let (code, v) = h.resolve(json!({"task":"replay","mode":"teach","depth":"detail","budget":"free","resources":body.clone()}));
    assert_eq!(code, 0, "{v}");
    let r = &v["result"];
    assert_eq!(r["status"], "matched", "{v}");
    assert_eq!(r["execution"], false);
    let c = &r["context"];
    assert_eq!(c["negotiated"], "ss.path/1@2026-12-15.3");
    assert_eq!(c["free_only"], true);
    let steps = c["steps"].as_array().unwrap();
    let ids: Vec<_> = steps.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["clock", "w-rule", "watch", "practice"]);
    for (i, s) in steps.iter().enumerate() {
        assert_eq!(s["order"], i + 1);
        assert_eq!(s["state"], "ready");
        let rev = &body["steps"][i]["revision"];
        assert!(rev.is_string() || rev.is_number());
        assert_eq!(s["revision"], *rev, "revision is copied, never invented");
        assert!(matches!(s["kind"].as_str(), Some("read" | "local")), "{s}");
    }
    // Local steps carry an exact Core request the agent can send next.
    assert_eq!(steps[3]["request"]["op"], "tutor.open");
    assert_eq!(steps[3]["request"]["args"]["mode"], "teach");
    assert_eq!(c["held"], json!([]));
    assert_eq!(c["withdrawn"], 0);
    // Resolution, export and a fresh resumption keep the same ordered steps.
    let mut q = json!({"api":1,"request_id":"x-1","project":"P","op":"task.export","key":"x-1","expected_rev":1,
        "args":{"context":c,"dest":"take-path","resources":body}});
    let core = botcore::Core::owner(&h.0.join("home"));
    let open = core.call(
        "project.open",
        json!({"api":1,"request_id":"o","project":"P","op":"project.open","args":{}}),
    );
    let plan = core.call("plan.create", json!({"api":1,"request_id":"p","key":"p","project":"P","op":"plan.create",
        "args":{"operation":"task.export","target":open["result"]["revision"],"base":open["result"]["rev"],"proposed":q["args"]}}));
    q["plan"] = plan["result"]["plan"].clone();
    q["expected_rev"] = open["result"]["rev"].clone();
    let exported = core.call("task.export", q);
    assert_eq!(exported["status"], "ok", "{exported}");
    assert_eq!(exported["result"]["sidecar"]["steps"], c["steps"]);
    let again = botcore::Core::owner(&h.0.join("home"));
    let fresh = again.call(
        "project.open",
        json!({"api":1,"request_id":"o2","project":"P","op":"project.open","args":{}}),
    );
    assert_eq!(fresh["status"], "ok");
    assert_eq!(
        fresh["result"]["task_context"],
        exported["result"]["sidecar"]
    );
    let (_, reopened) = h.op(
        "project.open",
        json!({"api":1,"request_id":"o3","project":"P","op":"project.open","args":{}}),
    );
    assert_eq!(reopened["result"]["task_context"], *c);
    let resume = h.cmd().args(["--handoff", "P"]).output().unwrap();
    assert!(resume.status.success());
    let note: V = serde_json::from_slice(&resume.stdout).unwrap();
    assert_eq!(note["task_context"], *c);
}

#[test]
fn unusable_revisions_are_held_and_never_become_local_requests() {
    let h = Home::new("revision");
    for revision in [
        json!(""),
        json!(" \t\n "),
        json!(-1),
        json!(0),
        json!(false),
    ] {
        let mut body = linked_path();
        body["steps"][3]["revision"] = revision;
        let (_, v) = h.resolve(json!({"task":"replay","mode":"teach","depth":"detail","budget":"free","resources":body}));
        assert_eq!(v["result"]["status"], "partial", "{v}");
        let c = &v["result"]["context"];
        assert_eq!(c["held"], json!([{"id":"practice","state":"missing"}]));
        assert_eq!(c["missing"], json!(["practice"]));
        assert_eq!(c["steps"].as_array().unwrap().len(), 3);
        assert!(
            c["steps"]
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s.get("request").is_none())
        );
    }
}

#[test]
fn every_counterexample_keeps_its_own_state() {
    let h = Home::new("states");
    let base = json!({"task":"replay","mode":"teach","depth":"detail","budget":"free"});
    let with = |resources: V| {
        let mut a = base.clone();
        a["resources"] = resources;
        a
    };
    // No resources: offline fallback, unavailable, zero steps (unchanged).
    let (code, v) = h.resolve(base.clone());
    assert_eq!(code, 0);
    assert_eq!(v["result"]["status"], "unavailable");
    assert_eq!(v["result"]["fallback"], "Independent offline exercise");
    // Legacy ss.path/1 control from review/interop: unchanged four steps.
    let legacy: V =
        serde_json::from_str(include_str!("agent/03-synthetic-path-request.json")).unwrap();
    let (code, v) = h.resolve(legacy["args"].clone());
    assert_eq!(code, 0);
    assert_eq!(v["result"]["status"], "matched");
    assert_eq!(v["result"]["context"]["steps"].as_array().unwrap().len(), 4);
    // Stale: a superseded, well-formed path revision. Distinct from unknown.
    let mut stale = linked_path();
    stale["path_revision"] = json!("2026-12-14.2");
    let (code, v) = h.resolve(with(stale));
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["result"]["status"], "stale");
    assert_eq!(v["result"]["context"]["steps"], json!([]));
    assert_eq!(v["result"]["context"]["refetch"], true);
    // Unknown path version: typed refusal with the versions Core can read.
    for (schema, rev) in [("ss.path/2", "2026-12-15.3"), ("ss.path/1", "2027-01-04.1")] {
        let mut unknown = linked_path();
        unknown["schema"] = json!(schema);
        unknown["path_revision"] = json!(rev);
        let (code, v) = h.resolve(with(unknown));
        assert_eq!(code, 3, "{v}");
        assert_eq!(v["error"]["code"], "PATH_VERSION_UNSUPPORTED");
        assert_eq!(
            v["error"]["allowed"]["accept"],
            json!(["ss.path/1@2026-12-15.3"])
        );
    }
    // A successor that declares compatibility with the incumbent negotiates down.
    let mut successor = linked_path();
    successor["path_revision"] = json!("2027-01-04.1");
    successor["compatible"] = json!(["ss.path/1@2026-12-15.3"]);
    let (code, v) = h.resolve(with(successor));
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["result"]["status"], "matched");
    assert_eq!(
        v["result"]["context"]["negotiated"],
        "ss.path/1@2026-12-15.3"
    );
    // Withdrawn, missing, refused and stale steps stay distinct.
    let mut mixed = linked_path();
    mixed["steps"][1]["withdrawn"] = json!(true);
    mixed["steps"][2]["state"] = json!("refused");
    mixed["steps"][3]["state"] = json!("stale");
    mixed["steps"].as_array_mut().unwrap().remove(0);
    mixed["missing"] = json!(["clock"]);
    mixed["status"] = json!("partial");
    let (code, v) = h.resolve(with(mixed));
    assert_eq!(code, 0, "{v}");
    let c = &v["result"]["context"];
    assert_eq!(v["result"]["status"], "unavailable", "{v}");
    assert_eq!(c["steps"], json!([]));
    assert_eq!(c["withdrawn"], 1);
    assert_eq!(
        c["held"],
        json!([{"id":"clock","state":"missing"},{"id":"watch","state":"refused"},{"id":"practice","state":"stale"}])
    );
    // One withdrawn step leaves a partial, ordered path.
    let mut partial = linked_path();
    partial["steps"][1]["withdrawn"] = json!(true);
    let (_, v) = h.resolve(with(partial));
    assert_eq!(v["result"]["status"], "partial");
    let ids: Vec<_> = v["result"]["context"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].clone())
        .collect();
    assert_eq!(ids, [json!("clock"), json!("watch"), json!("practice")]);
    assert_eq!(v["result"]["context"]["withdrawn"], 1);
    // A path for another task or mode is not this path.
    let mut other = linked_path();
    other["mode"] = json!("check");
    let (code, v) = h.resolve(with(other));
    assert_eq!(code, 3);
    assert_eq!(v["error"]["code"], "UNSUPPORTED_PATH");
    // A path that claims authority is refused outright.
    let mut claims = linked_path();
    claims["authority"] = json!("install");
    let (code, v) = h.resolve(with(claims));
    assert_eq!(code, 3);
    assert_eq!(v["error"]["code"], "UNSUPPORTED_PATH");
}

#[test]
fn quick_depth_shows_the_first_step_and_says_more_exist() {
    let h = Home::new("quick");
    let (code, v) = h.resolve(json!({"task":"replay","mode":"teach","depth":"quick","budget":"free","resources":linked_path()}));
    assert_eq!(code, 0, "{v}");
    let c = &v["result"]["context"];
    assert_eq!(c["steps"].as_array().unwrap().len(), 1);
    assert_eq!(c["steps"][0]["id"], "clock");
    assert_eq!(c["more"], 3);
    assert_eq!(v["result"]["status"], "matched");
}

/// The same handoff from a record the real site producer served for a newly
/// authored synthetic free edition (written by the Core writer, see the
/// site's scripts/check-agent-lesson.mjs). The record is followed by its
/// relation, never read as a path, whoever authored the edition.
#[test]
fn synthetic_edition_record_follows_the_same_link() {
    let h = Home::new("synthetic");
    let record: V =
        serde_json::from_str(include_str!("agent/catalogue-synthetic-free.json")).unwrap();
    assert_eq!(record["publisher"], "w01-synthetic");
    assert_eq!(record["release"], "9.0.0");
    let (code, v) = h.resolve(
        json!({"task":"replay","mode":"teach","depth":"detail","budget":"free","resources":record}),
    );
    assert_eq!(code, 3, "{v}");
    assert_eq!(v["error"]["code"], "UNSUPPORTED_PATH");
    let next = &v["next"][0];
    let link = &next["replace"]["/args/resources"];
    assert_eq!(link["href"], record["path"]["href"]);
    // The agent follows the link: the body at that href resolves in order.
    let (code, v) = h.resolve(json!({"task":"replay","mode":"teach","depth":"detail","budget":"free","resources":linked_path()}));
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["result"]["status"], "matched");
    let ids: Vec<_> = v["result"]["context"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].clone())
        .collect();
    assert_eq!(
        ids,
        [
            json!("clock"),
            json!("w-rule"),
            json!("watch"),
            json!("practice")
        ]
    );
}
