mod common;
use common::Session;
use serde_json::json;
use std::process::Command;
#[test]
fn guided_rehearsal_uses_fresh_owner_root() {
    let mut x = Session::new();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", &x.root)
            .arg("--quick-practice")
            .output()
            .unwrap()
    };
    let r = run();
    let output = String::from_utf8_lossy(&r.stdout);
    println!("{output}");
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert!(
        output.contains("50 ms is too fast. Practice accepts 250 to 60000 ms and will use 250 ms.")
    );
    assert!(output.contains("Only E can replace D in this exercise."));
    assert!(output.contains("earlier · At minute 6") && output.contains("eleven  · At minute 6"));
    // A finished run can't be resumed, so --practice must not suggest it.
    let again = run();
    let refusal = String::from_utf8_lossy(&again.stderr);
    assert!(!again.status.success());
    assert!(!refusal.contains("--resume-practice"), "{refusal}");
    assert!(refusal.contains("--handoff P"), "{refusal}");
    x.project = "P".into();
    for (m, expected) in [(6, "YES"), (8, "REVIEW"), (9, "YES")] {
        let d=x.call("replay.run",json!({"source":"festival","boundary":{"minute":m,"view":"known"},"lock":"practice-v1"}));
        assert_eq!(d["decisions"][0]["verdict"], expected);
    }
    assert_eq!(x.call("project.open", json!({}))["revision"], "R1");
    // Every tick line shows the saved decisions' own reports: answer, reports
    // used, then reports set aside, for both events, minute by minute.
    let mut ids = |decision: String| {
        let d = x.call("decision.explain", json!({ "decision": decision }))["minimal"].clone();
        let used = d["used"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        let set_aside = d["excluded"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let dash = |l: &[String]| {
            if l.is_empty() {
                "-".to_string()
            } else {
                l.join(" ")
            }
        };
        (
            d["verdict"].as_str().unwrap().to_string(),
            dash(&used),
            dash(&set_aside),
            d,
        )
    };
    for m in 1..=9 {
        let (pv, pu, px, pier) = ids(format!("d-{m}"));
        let (fv, fu, fx, _) = ids(format!("field-{m}"));
        let expected =
            format!("{m}  Pier  {pv:<6}  {pu:<4} {px:<6}  Field  {fv:<4}  {fu:<2} {fx:<3}");
        let line = output
            .lines()
            .find(|l| l.starts_with(&format!("{m}  Pier ")))
            .unwrap_or_else(|| panic!("no line for minute {m}\n{output}"));
        assert!(
            line.starts_with(expected.trim_end()),
            "minute {m}: {line:?} vs {expected:?}"
        );
        if m == 9 {
            // The correction: E counts, D is set aside as replaced.
            assert_eq!(pier["excluded"]["D"], "replaced");
            assert_eq!(pu, "C E");
            assert!(line.ends_with("E replaces D. H says 79 F."), "{line}");
        }
    }
    assert!(output.contains("C 10 acts   D 11 acts   E 10 acts, replaces D   H 79 F"));
    assert!(
        output.contains("E corrected D. Both counts now say 10. Field recorded 79 F, below 80 F.")
    );
}

#[cfg(target_os = "linux")]
#[test]
fn resume_with_a_fresh_process_preserves_completed_minutes() {
    let mut x = Session::new();
    let r = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .args(["--quick-practice", "--watch"])
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    x.project = "P".into();
    let report = String::from_utf8_lossy(&r.stdout);
    let honest = report.contains("health.get")
        && report.contains("--resume-practice")
        && report.contains("practice.advance")
        && !report.contains("Stopped.")
        && !report.contains("Watching continues");
    x.kill();
    assert!(honest, "{report}");
    assert_eq!(x.call("health.get", json!({}))["state"], "Interrupted");
    let root = x.root.clone();
    let practice = || {
        let o = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", &root)
            .arg("--practice")
            .output()
            .unwrap();
        assert!(!o.status.success());
        String::from_utf8_lossy(&o.stderr).into_owned()
    };
    // While the run can continue, --practice points at --resume-practice.
    assert!(practice().contains("--resume-practice"));
    let resume = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .arg("--resume-practice")
        .output()
        .unwrap();
    assert!(
        resume.status.success(),
        "{}",
        String::from_utf8_lossy(&resume.stderr)
    );
    // It says where it picked up before it carries on.
    assert!(String::from_utf8_lossy(&resume.stdout).contains("Continuing at minute"));
    let health = x.call("health.get", json!({}));
    assert_eq!(health["state"], "Stopped");
    assert_eq!(health["generation"], 2);
    // Once it has finished, it no longer does.
    assert!(!practice().contains("--resume-practice"));
    assert_eq!(
        x.call("output.list", json!({}))["effects"]
            .as_array()
            .unwrap()
            .len(),
        18
    );
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}));
    x.apply(
        "project.fork",
        json!({"dest":"later","snapshot":snap["snapshot"]}),
    );
    x.project = "later".into();
    let p = x.call("project.open", json!({}));
    let diff=x.apply("case.edit",json!({"case":"festival","change":[{"path":"/reports/3/received","kind":"replace","value":6,"base_hash":p["cases"]["festival"]["base_hash"]}]}));
    assert_eq!(diff["diff"]["before"]["result"]["verdict"], "YES");
    assert_eq!(diff["diff"]["after"]["result"]["verdict"], "REVIEW");
}
