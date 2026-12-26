//! Offline raw WebAssembly ABI. One bounded request at a time per instance.
//! Only the memory bridge is browser-specific. No host calls.
#![allow(dead_code)]
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};
#[path = "../../src/compat/decimal.rs"]
mod decimal;
#[path = "../../src/compat/prefix.rs"]
mod select;
#[path = "../../src/strict.rs"]
mod strict;
use select::prefix;
#[path = "../../src/compat/compare.rs"]
mod compare;
#[path = "../../src/compat/replay.rs"]
mod replay;
const VECTORS: &str = "ss.replay.vectors/1";
const RESULTS: &str = "ss.replay.results/1";
type R = Result<Value, String>;
fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn txt(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn digest(v: &Value) -> String {
    format!("{:x}", Sha256::digest(v.to_string().as_bytes()))
}
fn request(raw: &[u8]) -> R {
    let q = strict::parse(raw)?;
    if q["schema"] != "bc.replay.web/1" {
        return Err("UNSUPPORTED_VERSION".into());
    }
    match txt(&q["op"]) {
        "replay.run" => {
            let mut input = q["source"].clone();
            if q["view"] == "known" {
                for c in input["cases"].as_array_mut().ok_or("INVALID_VECTORS")? {
                    if replay::checked(c).is_ok() {
                        prefix(c)
                    }
                }
            } else if !matches!(txt(&q["view"]), "full" | "") {
                return Err("INVALID_BOUNDARY".into());
            }
            let v = replay::evaluate(&input)?;
            let decisions = arr(&v["results"])
                .iter()
                .zip(arr(&v["traces"]))
                .map(|(r, t)| replay::decision(r, t))
                .collect::<Vec<_>>();
            Ok(json!({"run":format!("replay-{}",digest(&v)),"decisions":decisions,"results":v}))
        }
        "collection.compare" => {
            if !matches!(txt(&q["coverage"]), "full" | "submitted") {
                return Err("INVALID_COVERAGE".into());
            }
            compare::compare(
                &q["suite"],
                q["submissions"].as_array().ok_or("INVALID_SUBMISSION")?,
                q["coverage"] == "full",
                &q["prior"],
                &[],
            )
        }
        "legacy.import" => decimal::parse_exact(
            q["document"].as_str().ok_or("INVALID_JSON")?.as_bytes(),
            false,
        ),
        _ => Err("UNKNOWN_OPERATION".into()),
    }
}
thread_local! {static BUFFER: RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};}
#[unsafe(no_mangle)]
pub extern "C" fn bc_input(len: u32) -> *mut u8 {
    BUFFER.with_borrow_mut(|v| {
        v.clear();
        if len == 0 || len as usize > strict::LIMIT {
            return std::ptr::null_mut();
        }
        v.resize(len as usize, 0);
        v.as_mut_ptr()
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn bc_run() -> *const u8 {
    BUFFER.with_borrow_mut(|v| {
        let out = match request(v) {
            Ok(result) => json!({"ok":true,"result":result}),
            Err(code) => json!({"ok":false,"error":code}),
        };
        *v = out.to_string().into_bytes();
        if v.len() > 8 * strict::LIMIT {
            *v = br#"{"ok":false,"error":"TOO_LARGE"}"#.to_vec();
        }
        v.as_ptr()
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn bc_len() -> u32 {
    BUFFER.with_borrow(|v| v.len() as u32)
}
