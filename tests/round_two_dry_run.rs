//! Found by the lead while building the round-two trial kit. A person who
//! checks their bot the moment its worker dies must get an answer, not an
//! internal code telling them not to retry: a read changes nothing, so it is
//! safe to ask again once the dead worker has let go of the home.
use serde_json::Value as V;
use std::{fs, path::PathBuf, process::Command, thread, time::Duration};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Dir {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "round two dry run {tag} {} {:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn cmd(&self, a: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"));
        c.env_clear()
            .env("BOTCORE_HOME", self.0.join("home"))
            .current_dir(&self.0)
            .stdin(std::process::Stdio::null())
            .args(a);
        c
    }
    fn ok(&self, a: &[&str]) -> String {
        let x = self.cmd(a).output().unwrap();
        let out = String::from_utf8_lossy(&x.stdout).into_owned();
        assert!(
            x.status.success(),
            "{a:?}: {out}{}",
            String::from_utf8_lossy(&x.stderr)
        );
        out
    }
}

fn signal(sig: &str, pid: &str) {
    assert!(
        Command::new("kill")
            .args([sig, pid])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn checking_a_bot_the_moment_its_worker_dies_still_answers() {
    let d = Dir::new("crash");
    let template: V = serde_json::from_str(&d.ok(&["--bot", "template"])).unwrap();
    fs::write(d.0.join("rule.json"), template["rule"].to_string()).unwrap();
    fs::write(d.0.join("report.json"), template["report"].to_string()).unwrap();
    d.ok(&["--bot", "start", "rule.json"]);
    d.ok(&["--bot", "report", "report.json"]);
    let ready: V = serde_json::from_slice(&fs::read(d.0.join("home/ready")).unwrap()).unwrap();
    let pid = ready["pid"].to_string();
    // The worker still holds the home but answers nothing, as in the moment
    // between a crash and the system releasing its lock.
    signal("-STOP", &pid);
    let check = d
        .cmd(&["--bot", "check"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(400));
    signal("-KILL", &pid);
    let x = check.wait_with_output().unwrap();
    let (out, err) = (
        String::from_utf8_lossy(&x.stdout),
        String::from_utf8_lossy(&x.stderr),
    );
    assert!(x.status.success(), "{out}{err}");
    let state: V = serde_json::from_str(&out).unwrap();
    assert_eq!(state["state"], "Interrupted", "{out}");
    assert_eq!(state["answers"], 1, "{out}");
    assert!(!err.contains("DEADLINE"), "{err}");
    // Nothing was lost, and the bot carries on.
    assert!(
        d.ok(&["--bot", "start", "--text"])
            .contains("is running in the background.")
    );
    let state: V = serde_json::from_str(&d.ok(&["--bot", "check"])).unwrap();
    assert_eq!(state["state"], "Running");
    assert_eq!(state["answers"], 1);
    d.ok(&["--bot", "stop"]);
}

#[test]
fn small_slips_found_while_building_the_kit() {
    let d = Dir::new("slips");
    // --text works with every other command, so a habit shouldn't break this one.
    let guides = env!("CARGO_MANIFEST_DIR");
    let plain: V = serde_json::from_str(&d.ok(&["--check-guides", guides])).unwrap();
    assert_eq!(
        d.ok(&["--check-guides", guides, "--text"]).trim_end(),
        plain["message"].as_str().unwrap()
    );
    // A flag where the project ID belongs is named, not reported as a code.
    d.ok(&["--replay", "start"]);
    let x = d
        .cmd(&["--handoff", "--check", "saved", "--text"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&x.stderr);
    assert_eq!(x.status.code(), Some(3), "{err}");
    assert!(err.contains("project ID"), "{err}");
    assert!(err.contains("--handoff P --check saved --text"), "{err}");
    assert!(!err.contains("INVALID_FIELD"), "{err}");
}
