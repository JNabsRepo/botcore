//! The child is trusted, not sandboxed. Verify the exact staged inode, unlink it,
//! then launch by our open descriptor. There is no path-based fallback.
use super::*;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};
use trust::Checked;
fn frame(mut source: impl Read, max: u32) -> R {
    let mut size = [0; 4];
    source.read_exact(&mut size).map_err(|_| "BAD_FRAME")?;
    let n = u32::from_be_bytes(size);
    require(n > 0 && n <= max, "BAD_FRAME")?;
    let mut b = vec![0; n as usize];
    source.read_exact(&mut b).map_err(|_| "BAD_FRAME")?;
    require(
        source.read(&mut size).map_err(|_| "BAD_FRAME")? == 0,
        "BAD_FRAME",
    )?;
    let v = parse(&b)?;
    require(v.is_object() && v.to_string().as_bytes() == b, "BAD_FRAME")?;
    Ok(v)
}
fn unique_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!(
        "i{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}
#[cfg(not(target_os = "linux"))]
fn send(_: &Checked, _: &V, _: &Path, _: Instant) -> R {
    Err("PROFILE_UNAVAILABLE".into())
}
#[cfg(target_os = "linux")]
fn send(item: &Checked, req: &V, root: &Path, start: Instant) -> R {
    use std::os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, OpenOptionsExt},
    };
    let bounds = &item.manifest["limits"];
    let deadline = Duration::from_millis(bounds["wall_ms"].as_u64().ok_or("QUOTA")?.min(2000));
    let max_input = bounds["input_bytes"].as_u64().ok_or("QUOTA")?.min(32768);
    let max_output = bounds["output_bytes"].as_u64().ok_or("QUOTA")?.min(8192) as u32;
    let raw = req.to_string().into_bytes();
    require(!raw.is_empty() && raw.len() as u64 <= max_input, "QUOTA")?;
    let dir = root.join(unique_id());
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|_| "BUSY")?;
    struct Scratch<'a>(&'a Path);
    impl Drop for Scratch<'_> {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0);
        }
    }
    let _scratch = Scratch(&dir);
    let image = dir.join("node");
    let mut temp = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o500)
        .open(&image)
        .map_err(|_| "STORE_UNAVAILABLE")?;
    temp.write_all(&item.binary)
        .map_err(|_| "STORE_UNAVAILABLE")?;
    drop(temp);
    let held = File::open(&image).map_err(|_| "INTEGRITY")?;
    fs::remove_file(&image).map_err(|_| "INTEGRITY")?;
    let mut b = vec![];
    (&held)
        .take(item.binary.len() as u64 + 1)
        .read_to_end(&mut b)
        .map_err(|_| "INTEGRITY")?;
    require(b == item.binary, "INTEGRITY")?;
    drop(b);
    let program = format!("/proc/self/fd/{}", held.as_raw_fd());
    require(start.elapsed() < deadline, "DEADLINE")?;
    let mut child = Command::new(program)
        .current_dir(&dir)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "START_FAILED")?;
    let (mut input, output, mut diagnostic) = (
        child.stdin.take().unwrap(),
        child.stdout.take().unwrap(),
        child.stderr.take().unwrap(),
    );
    let sender = thread::spawn(move || {
        input
            .write_all(&(raw.len() as u32).to_be_bytes())
            .and_then(|_| input.write_all(&raw))
    });
    let receiver = thread::spawn(move || frame(output, max_output));
    let drain = thread::spawn(move || {
        // Drain while child runs. Diagnostics are untrusted and intentionally discarded.
        let mut buf = [0; 4096];
        let mut total = 0usize;
        while let Ok(n) = diagnostic.read(&mut buf) {
            if n == 0 {
                break;
            }
            total = total.saturating_add(n);
        }
        total
    });
    loop {
        if start.elapsed() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("DEADLINE".into());
        }
        match child.try_wait() {
            Ok(Some(status))
                if receiver.is_finished() && drain.is_finished() && sender.is_finished() =>
            {
                let write = sender.join().map_err(|_| "PIPE")?;
                let _ = drain.join().map_err(|_| "PIPE")?;
                let out = receiver.join().map_err(|_| "PIPE")?;
                require(status.success(), "ABNORMAL_EXIT")?;
                write.map_err(|_| "PIPE")?;
                return out;
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("PIPE".into());
            }
            _ => thread::sleep(Duration::from_millis(1)),
        }
    }
}
pub(super) fn evaluate(item: &Checked, d: &V, seq: u64, cutoff: &str, root: &Path) -> R {
    require(item.native, "TRUST_REQUIRED")?;
    dossier(d, cutoff)?;
    let cap = &item.manifest["capabilities"][0];
    let input = &cap["inputs"][0];
    let mut request = json!({"manifest_hash":item.manifest_hash,"capability":cap["name"],"capability_version":cap["version"],"logical_at":cutoff,"cutoff":cutoff,"sequence":seq.to_string(),"config":{},"inputs":[{"port":input["name"],"schema_hash":input["schema"]["hash"],"refs":profile::evidence(d),"value":d}],"prior_state":null});
    let h = digest(&request);
    request["input_hash"] = json!(h);
    request["schema"] = json!("bc.module/1");
    request["type"] = json!("evaluate");
    request["limits"] = item.manifest["limits"].clone();
    request["limits"]["proposal_schema_hash"] = cap["outputs"][0]["schema"]["hash"].clone();
    let mut attempts = vec![];
    let start = Instant::now();
    let response = loop {
        let i = unique_id();
        request["invocation_id"] = json!(i);
        let r = send(item, &request, root, start);
        attempts.push(json!({"invocation_id":i,"request_hash":digest(&request),"status":r.as_ref().map(|_|"ok").unwrap_or_else(|s|s.as_str())}));
        match r {
            Err(e) if matches!(e.as_str(), "PIPE" | "START_FAILED") && attempts.len() < 2 => {
                continue;
            }
            other => break other?,
        }
    };
    validate(&item.manifest, &request, &response)?;
    Ok(
        json!({"input_hash":h,"manifest_hash":item.manifest_hash,"attempts":attempts,"response_hash":digest(&response),"duration_us":start.elapsed().as_micros() as u64,"proposal":response["outputs"]["proposal"]["value"]}),
    )
}

fn validate(m: &V, request: &V, response: &V) -> R<()> {
    for field in ["schema", "invocation_id", "input_hash", "manifest_hash"] {
        require(response[field] == request[field], "INVALID_BINDING")?
    }
    if response["type"] == "error" {
        fields(
            response,
            "schema type invocation_id input_hash manifest_hash code path detail",
        )?;
        require(
            valid(txt(&response["code"]))
                && response["detail"].as_str().is_some_and(|s| s.len() <= 512)
                && response["path"].as_str().is_some_and(|s| s.len() <= 256),
            "BAD_FRAME",
        )?;
        return Err("MODULE_ERROR".into());
    }
    let output = &response["outputs"]["proposal"];
    let proposal = &output["value"];
    let input = &request["inputs"][0];
    profile::proposal(m, &input["value"], proposal)?;
    require(
        response.as_object().is_some_and(|v| v.len() == 8)
            && response["type"] == "result"
            && response.get("proposed_state") == Some(&V::Null)
            && response["outputs"]
                .as_object()
                .is_some_and(|v| v.len() == 1)
            && output.as_object().is_some_and(|v| v.len() == 3)
            && output["schema_hash"] == m["capabilities"][0]["outputs"][0]["schema"]["hash"]
            && output["refs"] == input["refs"]
            && response["reasons"] == json!([{"code":proposal["reason"],"refs":input["refs"]}]),
        "INVALID_PROPOSAL",
    )
}
#[test]
fn malformed_frames() {
    let valid = [0, 0, 0, 2, b'{', b'}'];
    assert!(frame(&valid[..], 2).is_ok());
    for b in [
        &valid[..3],
        &valid[..5],
        &[0, 0, 0, 0],
        &[0, 0, 255, 255],
        &[0, 0, 0, 1, 42],
        &[valid, valid].concat()[..],
    ] {
        assert!(frame(b, 8192).is_err())
    }
}

#[test]
fn author_controls_interpretation_host_controls_identity_scope_and_effects() {
    let d = pair(&fixtures()[0]); // The source-watch example considers this stable.
    let mut cap = caps("1.0.0");
    cap[0]["name"] = json!("another-review");
    cap[0]["reasons"] = json!(["terms-revised", "ignore-format"]);
    let m = json!({"capabilities":cap});
    let input = json!({"value":d,"refs":profile::evidence(&d)});
    let req = json!({"schema":"bc.module/1","input_hash":"h","invocation_id":"i","manifest_hash":"m","inputs":[input]});
    let p = json!({"status":"REVIEW","reason":"terms-revised","evidence_ids":["ev-R1","ev-R2"],
        "comparison_ids":["P7","P8"],"baseline_revision":"R1","current_revision":"R2",
        "previous_source":"HarborOffice","observed_source":"HarborOffice"});
    let result = json!({"schema":"bc.module/1","type":"result","input_hash":"h","invocation_id":"i","manifest_hash":"m",
        "outputs":{"proposal":{"schema_hash":cap[0]["outputs"][0]["schema"]["hash"],"value":p,"refs":input["refs"]}},
        "proposed_state":null,"reasons":[{"code":p["reason"],"refs":input["refs"]}]});
    validate(&m, &req, &result).unwrap();
    let mut abstain = result.clone();
    abstain["outputs"]["proposal"]["value"]["status"] = json!("WAIT");
    abstain["outputs"]["proposal"]["value"]["comparison_ids"] = json!([]);
    validate(&m, &req, &abstain).unwrap();
    for (path, value) in [
        ("/schema", json!("bc.module/2")),
        ("/input_hash", json!("foreign")),
        ("/manifest_hash", json!("foreign")),
        ("/invocation_id", json!("previous")),
        ("/type", json!("send")),
        ("/proposed_state", json!({})),
        ("/outputs/proposal/schema_hash", json!("other")),
        ("/outputs/proposal/refs", json!([])),
        ("/outputs/proposal/value/status", json!("PUBLISH")),
        ("/outputs/proposal/value/status", json!("STABLE")),
        ("/outputs/proposal/value/reason", json!("source-changed")),
        (
            "/outputs/proposal/value/comparison_ids",
            json!(["P7", "P9"]),
        ),
        (
            "/outputs/proposal/value/comparison_ids",
            json!(["P7", "P7", "P8"]),
        ),
        (
            "/outputs/proposal/value/evidence_ids",
            json!(["ev-R1", "other"]),
        ),
        ("/outputs/proposal/value/evidence_ids", json!(["ev-R1"])),
        ("/outputs/proposal/value/current_revision", json!("R9")),
        ("/outputs/proposal/value/previous_source", V::Null),
        ("/outputs/proposal/value/observed_source", json!(1)),
        ("/reasons/0/code", json!("ignore-format")),
        ("/reasons/0/refs", json!(["other"])),
    ] {
        let mut malformed = result.clone();
        *malformed.pointer_mut(path).unwrap() = value;
        assert!(validate(&m, &req, &malformed).is_err(), "{path}");
    }
    for place in [
        "",
        "/outputs",
        "/outputs/proposal",
        "/outputs/proposal/value",
        "/reasons/0",
    ] {
        let mut malformed = result.clone();
        malformed.pointer_mut(place).unwrap()["send"] = json!(true);
        assert!(validate(&m, &req, &malformed).is_err(), "{place}");
    }
}
