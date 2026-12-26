//! Round two of the internal trials (ledger L07, L10, L12): refusals name what
//! is wrong. The wording itself is placeholder until Astra's brief, so these
//! tests pin the facts a message must carry, not its sentences.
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
            "round two {tag} {} {:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn home(&self) -> PathBuf {
        self.0.join("home")
    }
    fn run(&self, a: &[&str], input: Option<&str>) -> (i32, String, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"));
        c.env_clear()
            .env("BOTCORE_HOME", self.home())
            .current_dir(&self.0)
            .args(a);
        let x = if let Some(i) = input {
            use std::io::Write;
            c.stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let mut child = c.spawn().unwrap();
            child.stdin.take().unwrap().write_all(i.as_bytes()).unwrap();
            child.wait_with_output().unwrap()
        } else {
            c.output().unwrap()
        };
        (
            x.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&x.stdout).into_owned(),
            String::from_utf8_lossy(&x.stderr).into_owned(),
        )
    }
}

fn template(h: &Home) -> V {
    let (code, out, err) = h.run(&["--replay", "template"], None);
    assert_eq!(code, 0, "{err}");
    serde_json::from_str(&out).unwrap()
}

#[test]
fn a_refused_replay_file_names_the_field() {
    let h = Home::new("fields");
    let base = template(&h);
    assert_eq!(h.run(&["--replay", "start"], None).0, 0);
    type Edit = fn(&mut V);
    let cases: [(&str, Edit, &[&str]); 9] = [
        (
            "expected",
            |v| v["cases"][0]["expected"] = json!({"verdict": "YES"}),
            &["\"expected\""],
        ),
        (
            "comparison",
            |v| v["cases"][0]["rule"]["comparison"] = json!("more-than"),
            &["\"comparison\"", "more-than"],
        ),
        (
            "version",
            |v| v["cases"][0]["rule"]["version"] = json!("fair-v2"),
            &["\"version\"", "-v1"],
        ),
        (
            "status",
            |v| v["cases"][0]["reports"][1]["status"] = json!("Final"),
            &["report B", "\"status\"", "Final"],
        ),
        (
            "extra",
            |v| v["cases"][0]["reports"][2]["note"] = json!("hi"),
            &["report C", "\"note\""],
        ),
        (
            "two",
            |v| {
                let c = v["cases"][0].clone();
                v["cases"].as_array_mut().unwrap().push(c)
            },
            &["one case", "2"],
        ),
        (
            "cutoff",
            |v| v["cases"][0]["cutoff"] = json!(-1),
            &["\"cutoff\"", "-1"],
        ),
        (
            "id",
            |v| {
                v["cases"][0]["reports"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("id");
            },
            &["report #1", "\"id\""],
        ),
        (
            "schema",
            |v| v["schema"] = json!("other/1"),
            &["\"schema\"", "ss.replay.vectors/1"],
        ),
    ];
    for (name, edit, needles) in cases {
        let mut v = base.clone();
        edit(&mut v);
        let file = format!("{name}.json");
        fs::write(h.0.join(&file), v.to_string()).unwrap();
        let before = fs::read_dir(h.home().join("projects")).unwrap().count();
        let (code, out, err) = h.run(&["--replay", "try", &file], None);
        assert_eq!(code, 3, "{name}: {out}{err}");
        assert!(err.starts_with("Unsupported input: "), "{name}: {err}");
        for n in needles {
            assert!(err.contains(n), "{name} should name {n}: {err}");
        }
        assert_eq!(
            fs::read_dir(h.home().join("projects")).unwrap().count(),
            before
        );
    }
    // The untouched template is still accepted.
    fs::write(h.0.join("ok.json"), base.to_string()).unwrap();
    assert_eq!(h.run(&["--replay", "try", "ok.json"], None).0, 0);
}

#[test]
fn an_unknown_replay_step_is_named() {
    let h = Home::new("steps");
    let (code, _, err) = h.run(&["--replay", "tryy"], None);
    assert_eq!(code, 3);
    assert!(
        err.contains("--replay tryy") && err.contains("--replay plan"),
        "{err}"
    );
    assert!(
        !h.home().exists(),
        "an unknown step must not create the home"
    );
    assert_eq!(h.run(&["--replay", "start"], None).0, 0);
    let (code, _, err) = h.run(&["--replay", "try"], None);
    assert_eq!(code, 3);
    assert!(
        err.contains("--replay try") && err.contains("--replay plan"),
        "{err}"
    );
    assert_eq!(h.run(&["--replay", "help"], None).0, 0);
}

#[test]
fn the_watcher_preview_prints_text_and_writes_nothing() {
    let h = Home::new("preview");
    let goal = r#"{"project":"PineHill","watch":{"event":"PineHill5K","source":"FinishDesk","measure":"finishers","unit":"runners","station":"FinishLine"},"rule":{"op":"gte","target":120},"value":120}"#;
    let (code, out, err) = h.run(&["--watch-rule", "--preview", "--text"], Some(goal));
    assert_eq!(code, 0, "{err}");
    assert!(
        serde_json::from_str::<V>(&out).is_err(),
        "text mode printed JSON: {out}"
    );
    assert!(
        out.contains("PineHill") && out.contains("deliver-first-final"),
        "{out}"
    );
    assert!(out.contains("--watch-rule --run --text"), "{out}");
    let (code, out, _) = h.run(
        &["--watch-rule", "--preview", "--exercise", "--text"],
        Some(goal),
    );
    assert_eq!(code, 0);
    assert!(
        out.contains("deliver-other-final") && out.contains("--watch-rule --exercise --text"),
        "{out}"
    );
    assert!(!h.home().exists(), "a preview must not create the home");
    // The machine form is unchanged.
    let (code, out, _) = h.run(&["--watch-rule", "--preview"], Some(goal));
    assert_eq!(code, 0);
    assert_eq!(
        serde_json::from_str::<V>(&out).unwrap()["schema"],
        "bc.local-preview/1"
    );
}

#[test]
fn practice_on_other_work_does_not_suggest_resuming() {
    let h = Home::new("other");
    assert_eq!(h.run(&["--replay", "start"], None).0, 0);
    let (code, _, err) = h.run(&["--practice"], None);
    assert_eq!(code, 3, "{err}");
    assert!(!err.contains("--resume-practice"), "{err}");
    assert!(err.contains("BOTCORE_HOME"), "{err}");
}
