//! Original lesson files across a real host change (W05, AC-16, review row 13).
//!
//! These tests drive two separately built host executables:
//! `BC_PREVIOUS_HOST` (the issuing host) and `BC_SUCCESSOR_HOST` (a later host
//! with a different version). Both must be absolute paths. They are ignored by
//! default because they need those builds. `exact_original_files` also needs
//! the licensed originals by path; without them it fails with BLOCKED.
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn host(var: &str) -> PathBuf {
    let path = PathBuf::from(
        env::var(var).unwrap_or_else(|_| panic!("BLOCKED: set {var} to an absolute host path")),
    );
    assert!(path.is_absolute(), "{var} must be absolute");
    path
}
fn sha(b: &[u8]) -> String {
    botcore::hash(b)
}
fn fresh(tag: &str) -> PathBuf {
    let d = env::temp_dir().join(format!(
        "lesson-succ-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&d).unwrap();
    d
}
fn lesson(bin: &Path, verb: &str, arg: Option<&Path>, stdin: &[u8]) -> (i32, Vec<u8>) {
    let mut c = Command::new(bin);
    c.env_clear().arg("--lesson").arg(verb);
    if let Some(a) = arg {
        c.arg(a);
    }
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap(), out.stdout)
}

/// One JSON request against a host with the classic single-lesson variables.
struct Home {
    dir: PathBuf,
    file: PathBuf,
    pin: String,
    licensed: bool,
    n: usize,
}
impl Home {
    fn call(&mut self, bin: &Path, op: &str, args: V) -> V {
        let mut q = json!({"api":1,"op":op,"args":args});
        if !matches!(op, "access.bootstrap" | "project.create")
            && !(op == "plan.create" && args["operation"] == "project.create")
        {
            q["project"] = json!("P");
        }
        if matches!(op, "project.create" | "component.add") {
            let mut p = json!({"operation":op,"target":"practice-root","proposed":args});
            if op != "project.create" {
                let cur = self.call(bin, "project.open", json!({}));
                p["target"] = cur["revision"].clone();
                p["base"] = cur["rev"].clone();
                q["expected_rev"] = cur["rev"].clone();
            }
            q["plan"] = self.call(bin, "plan.create", p)["plan"].clone();
        }
        self.n += 1;
        q["request_id"] = json!(format!("r{}", self.n));
        q["key"] = json!(format!("k{}", self.n));
        let mut c = Command::new(bin);
        c.env_clear()
            .env("BOTCORE_HOME", self.dir.join("home"))
            .env("BOTCORE_LESSON_FILE", &self.file)
            .env("BOTCORE_LESSON_PIN", &self.pin)
            .env("BOTCORE_LESSON_ALLOW", format!("P:{}", self.pin));
        if self.licensed {
            c.env("BOTCORE_LESSON_ENTITLED", format!("P:{}", self.pin));
        }
        let mut child = c
            .arg(op)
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
        let v: V = serde_json::from_slice(&out.stdout).unwrap_or(V::Null);
        assert_eq!(v["status"], "ok", "{op} on {}", bin.display());
        v["result"].clone()
    }
}

/// Bind and read one original file on a host, returning the visible replay.
fn bind_and_read(bin: &Path, original: &Path, licensed: bool, home: &mut Home) -> V {
    let bytes = fs::read(original).unwrap();
    home.file = original.to_path_buf();
    home.pin = sha(&bytes);
    home.licensed = licensed;
    let reference = json!(format!("lesson-{}", home.pin));
    let t = "x86_64-unknown-linux-gnu";
    if licensed {
        home.licensed = false;
        let denied = home.call(bin, "component.inspect", json!({"source":reference}));
        assert_eq!(denied["availability"], false);
        assert!(denied["lesson"] == json!({}));
        assert_eq!(denied["needs"], json!(["PERMISSION_REQUIRED"]));
        home.licensed = true;
    }
    let i = home.call(bin, "component.inspect", json!({"source":reference}));
    assert_eq!(i["availability"], true);
    let slot = format!("lesson-{}", i["manifest"]["id"].as_str().unwrap());
    let lock = home.call(
        bin,
        "component.resolve",
        json!({"draft":{"component":reference},"available":[reference]}),
    )["lock"]
        .clone();
    home.call(
        bin,
        "component.test",
        json!({"component":reference,"target":t,"suite":"replay-v1"}),
    );
    if home.call(bin, "project.open", json!({}))["revision"] == "R1" {
        home.call(
            bin,
            "component.add",
            json!({"slot":slot,"component":reference,"lock":lock}),
        );
    }
    let replay = home.call(
        bin,
        "replay.run",
        json!({"source":{"lesson":slot},"boundary":{"view":"known"},"lock":"practice-v1"}),
    );
    // replay.run exposes decisions. Its full results live on the saved
    // record, so comparing two direct ["results"] fields just compares null.
    let record = home.call(bin, "record.get", json!({"record": replay["run"]}));
    let results = record["value"]["results"]
        .as_array()
        .expect("missing results");
    assert!(!results.is_empty());
    assert_eq!(results.len(), replay["decisions"].as_array().unwrap().len());
    for (row, decision) in results.iter().zip(replay["decisions"].as_array().unwrap()) {
        assert!(row["verdict"] == decision["verdict"]);
    }
    record["value"].clone()
}

fn verify_versions(previous: &Path, successor: &Path) {
    let version = |path: &Path| {
        let (code, body) = lesson(path, "describe", None, b"");
        assert_eq!(code, 0);
        let v: V = serde_json::from_slice(&body).unwrap();
        v["core"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap()
            .to_owned()
    };
    assert_ne!(
        version(previous),
        version(successor),
        "same-version rebuild"
    );
    assert_ne!(
        sha(&fs::read(previous).unwrap()),
        sha(&fs::read(successor).unwrap())
    );
}

fn round_trip(recipe: &str, licensed: bool) {
    let previous = host("BC_PREVIOUS_HOST");
    let successor = host("BC_SUCCESSOR_HOST");
    verify_versions(&previous, &successor);
    let dir = fresh("rt");
    let r = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/lessons")
            .join(recipe),
    )
    .unwrap();
    // The previous host issues the original file. It is never modified again.
    let (code, out) = lesson(&previous, "write", None, &r);
    assert_eq!(code, 0);
    let original = dir.join("original.bc");
    assert_eq!(
        out.last(),
        Some(&b'\n'),
        "the writer ends its file with one newline"
    );
    fs::write(&original, &out).unwrap();
    let issued = sha(&fs::read(&original).unwrap());
    // The successor reads it unchanged with the same manifest and download digests.
    let (c1, a) = lesson(&previous, "inspect", Some(&original), b"");
    let (c2, b) = lesson(&successor, "inspect", Some(&original), b"");
    assert_eq!(
        (c1, c2),
        (0, 0),
        "successor refused the original: {}",
        String::from_utf8_lossy(&b)
    );
    let (a, b): (V, V) = (
        serde_json::from_slice(&a).unwrap(),
        serde_json::from_slice(&b).unwrap(),
    );
    assert_eq!(a["download"], b["download"]);
    assert_eq!(a["manifest_hash"], b["manifest_hash"]);
    assert_eq!(a["reference"], b["reference"]);
    // Bind on the previous host, upgrade the host, read again, then roll the host back.
    let mut home = Home {
        dir: dir.clone(),
        file: original.clone(),
        pin: String::new(),
        licensed,
        n: 0,
    };
    home.call(
        &previous,
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    home.call(&previous, "project.create", json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}));
    let before = bind_and_read(&previous, &original, licensed, &mut home);
    let after = bind_and_read(&successor, &original, licensed, &mut home);
    let rolled = bind_and_read(&previous, &original, licensed, &mut home);
    assert_eq!(before["results"], after["results"]);
    assert_eq!(before["results"], rolled["results"]);
    assert_eq!(
        sha(&fs::read(&original).unwrap()),
        issued,
        "issued original changed"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
#[ignore = "needs BC_PREVIOUS_HOST and BC_SUCCESSOR_HOST"]
fn free_synthetic_original_on_successor_and_rollback() {
    round_trip("harbor-count-free.json", false);
}

#[test]
#[ignore = "needs BC_PREVIOUS_HOST and BC_SUCCESSOR_HOST"]
fn licensed_synthetic_original_on_successor_and_rollback() {
    round_trip("harbor-pack-licensed.json", true);
}

/// The reviewer's harness for the licensed originals. Supply each file by
/// path; the expected SHA-256 values are the pinned ones from the package.
#[test]
#[ignore = "needs licensed originals and distinct builds"]
fn exact_original_files() {
    let successor = host("BC_SUCCESSOR_HOST");
    let previous = host("BC_PREVIOUS_HOST");
    verify_versions(&previous, &successor);
    for (var, pin, licensed) in [
        (
            "BC_ORIGINAL_104",
            "6f357779ea887537d55d3105c3baa3db7bcb944db1eab914c75e460ba6c9cc74",
            false,
        ),
        (
            "BC_ORIGINAL_105",
            "c6cdb77307e508646ad709fe2a7d55bf1c760f25eae2c63b3c5476ced8df6a82",
            true,
        ),
    ] {
        let path =
            PathBuf::from(env::var(var).unwrap_or_else(|_| panic!("BLOCKED: {var} not supplied")));
        let bytes = fs::read(&path).unwrap();
        assert_eq!(sha(&bytes), pin, "{var} is not the pinned original");
        let dir = fresh("exact");
        let copy = dir.join("original.bc");
        fs::write(&copy, &bytes).unwrap();
        for bin in [&previous, &successor, &previous] {
            let (code, out) = lesson(bin, "inspect", Some(&copy), b"");
            assert_eq!(code, 0, "inspection failed");
            let meta: V = serde_json::from_slice(&out).unwrap();
            assert_eq!(meta["download"], pin);
        }
        let mut home = Home {
            dir: dir.clone(),
            file: copy.clone(),
            pin: String::new(),
            licensed,
            n: 0,
        };
        home.call(
            &previous,
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        );
        home.call(&previous, "project.create", json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}));
        let a = bind_and_read(&previous, &copy, licensed, &mut home);
        let b = bind_and_read(&successor, &copy, licensed, &mut home);
        let c = bind_and_read(&previous, &copy, licensed, &mut home);
        assert!(a["results"].is_array() && a["results"] == b["results"]);
        assert!(a["results"] == c["results"]);
        assert_eq!(sha(&fs::read(&copy).unwrap()), pin);
        let _ = fs::remove_dir_all(dir);
    }
}
