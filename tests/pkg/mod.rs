//! Independent package builders for the package tests. They assemble
//! `bc.package-file/1` bytes without calling Core's writer, so the host is
//! checked against a separate encoding of the contract.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::{fs, path::Path};

pub mod wasm;

pub const TARGET: &str = "x86_64-unknown-linux-gnu";

pub fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn sha(b: &[u8]) -> String {
    botcore::hash(b)
}

pub fn digest(v: &Value) -> String {
    sha(v.to_string().as_bytes())
}

/// Assemble a package file from a manifest without `files` and the payloads.
pub fn assemble(mut manifest: Value, payloads: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut listed = vec![];
    let mut files = serde_json::Map::new();
    for (name, bytes) in payloads {
        let media = if name.ends_with(".json") {
            "application/json"
        } else if name.ends_with(".md") {
            "text/markdown"
        } else {
            "application/octet-stream"
        };
        listed.push(json!({"name":name,"size":bytes.len(),"sha256":sha(bytes),"media_type":media}));
        files.insert(name.to_string(), json!(b64(bytes)));
    }
    listed.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    manifest["files"] = json!(listed);
    let doc = json!({"schema":"bc.package-file/1","manifest":manifest,"files":files});
    format!("{doc}\n").into_bytes()
}

pub fn port(name: &str, ty: &str) -> Value {
    json!({"port":name,"type":ty,"cardinality":"one","required":true,"unit":"none",
           "time_domain":"utc","nullable":false,"classification":"fictional","purpose":"review"})
}

pub fn limits() -> Value {
    json!({"input_bytes":32768,"output_bytes":8192,"state_bytes":0,"wall_ms":2000,"memory_mib":64})
}

pub fn permissions() -> Value {
    json!([{"action":"read","resource":"node-inputs"},{"action":"propose","resource":"node-outputs"}])
}

pub fn approve() -> Value {
    json!({"permissions":permissions(),"isolation":"inert","authenticity":"own-code"})
}

/// The shared deadline fixture as a data-only package (constrained computation).
pub fn deadline_package(version: &str) -> (Value, Vec<(&'static str, Vec<u8>)>) {
    let p = "author-one-synthetic";
    let deadlines = json!({"schema":"bc.type-schema/1","id":format!("{p}.type/deadlines-1"),
        "shape":{"kind":"object","fields":{"a_closes":{"kind":"time"},"b_closes":{"kind":"time"}}}});
    let diff = json!({"schema":"bc.type-schema/1","id":format!("{p}.type/diff-1"),
        "shape":{"kind":"object","fields":{"differ":{"kind":"boolean"},
            "from":{"kind":"time","nullable":true},"to":{"kind":"time","nullable":true}}}});
    let rules = json!({"schema":"bc.rules/1","rules":[
        {"id":"moved","when":[{"left":"$.inputs.deadlines.a_closes","op":"ne","right":"$.inputs.deadlines.b_closes"}],
         "status":"ok","outputs":{"diff":{"differ":true,"from":"$.inputs.deadlines.a_closes","to":"$.inputs.deadlines.b_closes"}},
         "reasons":[{"code":"deadline-moved","message":"The two contracts now close at different times."}]}],
        "otherwise":{"status":"ok","outputs":{"diff":{"differ":false,"from":null,"to":null}},
         "reasons":[{"code":"no-change-known","message":"No deadline difference is known at this cutoff."}]}});
    let call = |a: &str, b: &str| {
        json!({"cutoff":"2026-10-01T14:00:00.000000Z","logical_at":"2026-10-01T14:00:00.000000Z",
        "config":{},"inputs":{"deadlines":{"a_closes":a,"b_closes":b}}})
    };
    let cases = json!({"schema":"bc.cases/1","capability":"deadline-diff","cases":[
        {"id":"moved","kind":"golden","call":call("2026-10-01T16:00:00.000000Z","2026-10-01T17:00:00.000000Z"),
         "expect":{"status":"ok","outputs":{"diff":{"differ":true,"from":"2026-10-01T16:00:00.000000Z","to":"2026-10-01T17:00:00.000000Z"}},"reasons":["deadline-moved"]}},
        {"id":"same","kind":"golden","call":call("2026-10-01T17:00:00.000000Z","2026-10-01T17:00:00.000000Z"),
         "expect":{"status":"ok","outputs":{"diff":{"differ":false,"from":null,"to":null}},"reasons":["no-change-known"]}},
        {"id":"not-a-time","kind":"negative","call":call("17:00","2026-10-01T17:00:00.000000Z"),
         "expect":{"refused_by_host":"INPUT_TYPE"}}]});
    let cap = json!({"schema":"bc.capability/2","name":"deadline-diff","version":"1.0.0",
        "execution":{"kind":"data","part":"rules"},
        "inputs":[port("deadlines",&format!("{p}.type/deadlines-1"))],
        "outputs":[port("diff",&format!("{p}.type/diff-1"))],
        "config":null,"reasons":["deadline-moved","no-change-known"],"state":{"bytes":0,"migrates_from":[]},
        "permissions":permissions(),"limits":limits(),"effects":[]});
    let manifest = json!({"schema":"bc.package/1","publisher":p,"id":"deadline-diff","version":version,"edition":1,
        "name":"Deadline difference","summary":"Says whether two closing deadlines differ.",
        "host":{"api":1,"core":{"min":"0.1.0-rc.1","max":"1.0.0"}},"targets":["any"],
        "parts":[{"name":"rules","role":"data","file":"rules.json"},{"name":"cases","role":"test-pack","file":"cases.json"},
                 {"name":"tutor","role":"tutor","file":"tutor.md"},{"name":"terms","role":"terms","file":"TERMS.md"}],
        "types":[deadlines,diff],"capabilities":[cap],
        "rights":{"access":"free","use":"personal-local","redistribution":false,"terms":"terms"},
        "explanation":{"does":"Compares two reviewed closing times.","cannot":["Read contract text","Decide equivalence"]},
        "evaluation":{"suite":"cases","golden":2,"negative":1},
        "rollback":{"to":"prior-binding","state":"retained"},
        "support":{"route":"local author","boundary":"Synthetic local use only."},
        "isolation":"inert"});
    (
        manifest,
        vec![
            ("rules.json", format!("{rules}").into_bytes()),
            ("cases.json", format!("{cases}").into_bytes()),
            (
                "tutor.md",
                b"# Deadline difference\n\nAsk which contract moved and by how much.\n".to_vec(),
            ),
            (
                "TERMS.md",
                b"Synthetic package for local tests. No redistribution.\n".to_vec(),
            ),
        ],
    )
}

/// A second, unrelated author's data package with different types.
pub fn hour_package(version: &str) -> (Value, Vec<(&'static str, Vec<u8>)>) {
    let p = "author-two-synthetic";
    let event = json!({"schema":"bc.type-schema/1","id":format!("{p}.type/event-1"),
        "shape":{"kind":"object","fields":{"at":{"kind":"time"},"closes":{"kind":"time"}}}});
    let label = json!({"schema":"bc.type-schema/1","id":format!("{p}.type/label-1"),
        "shape":{"kind":"enum","values":["counts","too-late"]}});
    let rules = json!({"schema":"bc.rules/1","rules":[
        {"id":"in-time","when":[{"left":"$.inputs.event.at","op":"le","right":"$.inputs.event.closes"}],
         "status":"ok","outputs":{"label":"counts"},"reasons":[{"code":"at-or-before","message":"The event is at or before the close."}]}],
        "otherwise":{"status":"ok","outputs":{"label":"too-late"},"reasons":[{"code":"after-close","message":"The event is after the close."}]}});
    let call = |at: &str, closes: &str| {
        json!({"cutoff":"2026-10-01T14:00:00.000000Z","logical_at":"2026-10-01T14:00:00.000000Z",
        "config":{},"inputs":{"event":{"at":at,"closes":closes}}})
    };
    let cases = json!({"schema":"bc.cases/1","capability":"hour-label","cases":[
        {"id":"b-counts","kind":"golden","call":call("2026-10-01T16:30:00.000000Z","2026-10-01T17:00:00.000000Z"),
         "expect":{"status":"ok","outputs":{"label":"counts"},"reasons":["at-or-before"]}},
        {"id":"a-late","kind":"golden","call":call("2026-10-01T16:30:00.000000Z","2026-10-01T16:00:00.000000Z"),
         "expect":{"status":"ok","outputs":{"label":"too-late"},"reasons":["after-close"]}},
        {"id":"equal-counts","kind":"golden","call":call("2026-10-01T16:00:00.000000Z","2026-10-01T16:00:00.000000Z"),
         "expect":{"status":"ok","outputs":{"label":"counts"},"reasons":["at-or-before"]}}]});
    let cap = json!({"schema":"bc.capability/2","name":"hour-label","version":"2.0.0",
        "execution":{"kind":"data","part":"rules"},
        "inputs":[port("event",&format!("{p}.type/event-1"))],"outputs":[port("label",&format!("{p}.type/label-1"))],
        "config":null,"reasons":["at-or-before","after-close"],"state":{"bytes":0,"migrates_from":[]},
        "permissions":permissions(),"limits":limits(),"effects":[]});
    let manifest = json!({"schema":"bc.package/1","publisher":p,"id":"hour-label","version":version,"edition":2,
        "name":"Hour label","summary":"Labels an event against one closing instant.",
        "host":{"api":1,"core":{"min":"0.1.0-rc.1","max":"1.0.0"}},"targets":["any"],
        "parts":[{"name":"rules","role":"data","file":"rules.json"},{"name":"cases","role":"test-pack","file":"cases.json"},
                 {"name":"tutor","role":"tutor","file":"tutor.md"},{"name":"terms","role":"terms","file":"TERMS.md"}],
        "types":[event,label],"capabilities":[cap],
        "rights":{"access":"free","use":"personal-local","redistribution":false,"terms":"terms"},
        "explanation":{"does":"At or before the closing instant counts.","cannot":["Know which close applies"]},
        "evaluation":{"suite":"cases","golden":3,"negative":0},
        "rollback":{"to":"prior-binding","state":"retained"},
        "support":{"route":"local author","boundary":"Synthetic local use only."},
        "isolation":"inert"});
    (
        manifest,
        vec![
            ("rules.json", format!("{rules}").into_bytes()),
            ("cases.json", format!("{cases}").into_bytes()),
            ("tutor.md", b"# Hour label\n\nEqual times count.\n".to_vec()),
            (
                "TERMS.md",
                b"Synthetic package for local tests. No redistribution.\n".to_vec(),
            ),
        ],
    )
}

pub fn put(root: &Path, alias: &str, bytes: &[u8]) {
    let files = root.join("files");
    fs::create_dir_all(&files).unwrap();
    fs::write(files.join(alias), bytes).unwrap();
}

pub fn install(name: &str, source: &str) -> Value {
    json!({"action":"install","name":name,"source":source,"approve":approve()})
}
