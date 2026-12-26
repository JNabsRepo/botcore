//! Public, local-only author check for a reviewed Rust executable.
//! The production host independently checks approvals, schemas and receipts.
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn hash(v: &V) -> String { sha(v.to_string().as_bytes()) }
fn read(name: &str) -> V {
    let data = fs::read(name).unwrap();
    assert!(data.len() <= 65536);
    serde_json::from_slice(&data).unwrap()
}

fn send(path: &str, request: &V) -> (Vec<u8>, u128, Option<u64>) {
    let start = Instant::now();
    let raw = request.to_string().into_bytes();
    let bounds = &request["limits"];
    assert!(raw.len() <= bounds["input_bytes"].as_u64().unwrap().min(32768) as usize);
    let limit = bounds["output_bytes"].as_u64().unwrap().min(8192);
    let wall = Duration::from_millis(bounds["wall_ms"].as_u64().unwrap().min(2000));
    let mut child = Command::new(path).env_clear().stdin(Stdio::piped())
        .stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap().take(limit + 5);
    let send = thread::spawn(move || {
        input.write_all(&(raw.len() as u32).to_be_bytes()).and_then(|_|input.write_all(&raw))
    });
    let receive = thread::spawn(move || {
        let mut b = Vec::new();
        output.read_to_end(&mut b).unwrap();
        b
    });
    let mut hwm = None;
    let status = loop {
        if start.elapsed() >= wall {
            let _ = child.kill();
            let _ = child.wait();
            panic!("module missed deadline");
        }
        if let Ok(stats) = fs::read_to_string(format!("/proc/{}/status",child.id())) {
            let peak = stats.lines().find_map(|l|l.strip_prefix("VmHWM:"))
                .and_then(|s| s.split_whitespace().next()?.parse::<u64>().ok());
            hwm = hwm.max(peak);
        }
        if let Some(status) = child.try_wait().unwrap()
            && send.is_finished() && receive.is_finished() { break status }
        thread::sleep(Duration::from_micros(200));
    };
    assert!(status.success());
    send.join().unwrap().unwrap();
    let frame = receive.join().unwrap();
    assert!((5..=limit as usize + 4).contains(&frame.len()));
    assert_eq!(u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize, frame.len()-4);
    (frame[4..].to_vec(), start.elapsed().as_micros(), hwm)
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [consent,node,pin] = args.as_slice() else {
        panic!("conform --trusted-same-user ./node REVIEWED_SHA256")
    };
    assert_eq!(consent,"--trusted-same-user");
    let path = fs::canonicalize(node).unwrap();
    let profile = read("profile.json");
    let cases = read("cases.json");
    let contract = read("catalog.json");
    let mut limits = contract["limits"].clone();
    if let Some(changes) = profile["limits"].as_object() {
        for (k,v) in changes {
            assert!((1..=limits[k].as_u64().unwrap()).contains(&v.as_u64().unwrap()));
            limits[k] = v.clone();
        }
    }
    limits["proposal_schema_hash"] = json!(hash(&contract["output"]));
    let manifest = hash(&json!([profile,pin,hash(&contract)]));
    let rows = cases.as_array().unwrap();
    assert!((1..=12).contains(&rows.len()));
    let mut ids = BTreeSet::new();
    for (n,row) in rows.iter().enumerate() {
        assert!(ids.insert(row["id"].as_str().unwrap()));
        let d = &row["input"];
        let expected = &row["expected"];
        let refs = [&d["baseline"],&d["current"]].iter()
            .filter_map(|r| r["evidence_id"].as_str()).collect::<BTreeSet<_>>();
        let mut q = json!({"manifest_hash":manifest,"capability":profile["capability"],
            "capability_version":profile["capability_version"],"logical_at":row["cutoff"],
            "cutoff":row["cutoff"],"sequence":(n+1).to_string(),"config":{},"prior_state":null,
            "inputs":[{"port":"pair","schema_hash":hash(&contract["input"]),"refs":refs,"value":d}]});
        q["input_hash"] = json!(hash(&q));
        q["schema"] = json!("bc.module/1");
        q["type"] = json!("evaluate");
        q["limits"] = limits.clone();
        for trial in 1..=2 {
            assert_eq!(sha(&fs::read(&path).unwrap()), *pin, "unreviewed executable");
            q["invocation_id"] = json!(format!("check-{n}-{trial}"));
            let (raw,elapsed,hwm) = send(path.to_str().unwrap(), &q);
            let expected_frame = json!({"schema":"bc.module/1","type":"result",
                "invocation_id":q["invocation_id"],"manifest_hash":manifest,"input_hash":q["input_hash"],
                "proposed_state":null,"outputs":{"proposal":{"value":expected,"refs":refs,
                "schema_hash":limits["proposal_schema_hash"]}},
                "reasons":[{"code":expected["reason"],"refs":refs}]});
            assert_eq!(raw,expected_frame.to_string().as_bytes(),"public example mismatch");
            println!("{}", json!({"case":row["id"],"trial":trial,"reviewed":pin,"input":q,
                "frame":expected_frame,"response_sha256":sha(&raw),"elapsed_us":elapsed,
                "sampled_child_hwm_kib":hwm}));
        }
    }
}
