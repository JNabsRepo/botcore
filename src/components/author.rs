//! Host-to-module binding. Invoke from a trusted, independently reviewed Rust program.
use serde_json::{Value, json};
use std::io::{Read, Write};
#[allow(dead_code)]
pub fn serve(decide: fn(&Value) -> Value) {
    serve_named("source-change", decide)
}

/// Select the capability declared by a separately signed local profile.
pub fn serve_named(name: &str, decide: fn(&Value) -> Value) {
    let mut input = std::io::stdin().lock();
    let mut size = [0u8; 4];
    input.read_exact(&mut size).expect("missing size");
    let n = u32::from_be_bytes(size);
    assert!((1..=32768).contains(&n));
    let mut bytes = vec![0; n as usize];
    input.read_exact(&mut bytes).expect("incomplete request");
    assert_eq!(input.read(&mut size).expect("read"), 0);
    let request: Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_eq!(serde_json::to_vec(&request).unwrap(), bytes);
    assert_eq!(request["schema"], "bc.module/1");
    assert_eq!(request["type"], "evaluate");
    assert_eq!(request["capability"], name);
    assert_eq!(request["inputs"][0]["port"], "pair");
    assert!(request["prior_state"].is_null());
    let result = decide(&request["inputs"][0]["value"]);
    let response = json!({
        "schema":"bc.module/1", "type":"result",
        "invocation_id":request["invocation_id"],"input_hash":request["input_hash"],
        "manifest_hash":request["manifest_hash"],"proposed_state":null,
        "outputs":{"proposal":{"schema_hash":request["limits"]["proposal_schema_hash"],
            "value":result, "refs":result["evidence_ids"]}},
        "reasons":[{"code":result["reason"],"refs":result["evidence_ids"]}]
    });
    let bytes = serde_json::to_vec(&response).unwrap();
    assert!(
        bytes.len() as u64
            <= request["limits"]["output_bytes"]
                .as_u64()
                .unwrap()
                .min(8192)
    );
    let mut output = std::io::stdout().lock();
    output
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .expect("size");
    output.write_all(&bytes).expect("body");
    output.flush().expect("flush");
}
