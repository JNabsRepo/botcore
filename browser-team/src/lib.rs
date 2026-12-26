//! A read-only team planner for browsers. The host and WebAssembly include
//! the same parser, canonicalizer, descriptor checks, ordering and faults.
//! No durable state, host calls, user code, permissions or live effects.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::cell::RefCell;

#[path = "../../src/team/common.rs"]
mod common;
#[path = "../../src/identity.rs"]
mod registry;
#[path = "../../src/strict.rs"]
mod strict;
use common::*;
#[path = "../../src/team/catalogue.rs"]
mod catalogue;
#[path = "../../src/team/compile.rs"]
mod compile;
#[path = "../../src/team/demo.rs"]
mod demo;
#[path = "../../src/team/doc.rs"]
mod doc;
use catalogue::{Candidate, Catalogue, Stack};

/// Offer only the local preview sink. The demo host has no product authority.
fn local() -> catalogue::BuiltinCatalogue {
    catalogue::BuiltinCatalogue::new(
        &demo::BUILTINS
            .iter()
            .filter(|b| b.package == "bc-host/project-preview")
            .copied()
            .collect::<Vec<_>>(),
    )
}

/// Descriptor of the only builtin available to this browser.
pub fn preview_descriptor() -> Value {
    demo::d_project_preview()
}

struct Installed(Vec<Candidate>);
impl Catalogue for Installed {
    fn candidates(&self, package: &str, capability: &str) -> Vec<Candidate> {
        self.0
            .iter()
            .filter(|c| c.package == package && c.descriptor["name"] == capability)
            .cloned()
            .collect()
    }
    fn invoke(&self, _: &Value, _: &Value) -> Result<Value, String> {
        Err("NOT_RUNNABLE".into())
    }
}

/// These are read-only records derived by the release builder from verified
/// package files. They are supplied by the embedding page, never by the draft.
fn catalogue(v: &Value) -> T<Installed> {
    let bad = || fault("INVALID_CATALOGUE", "/catalogue", json!({}));
    let entries = v.as_array().filter(|a| a.len() <= 64).ok_or_else(bad)?;
    let mut seen = std::collections::BTreeSet::new();
    let mut result = Vec::new();
    for e in entries {
        let d = &e["descriptor"];
        let p = txt(&e["package"]);
        let name = txt(&d["name"]);
        let ver = txt(&e["version"]);
        if !p
            .split_once('/')
            .is_some_and(|(a, b)| is_team_id(a) && is_team_id(b) && a != "bc-host")
            || doc::valid_version(ver).is_none()
            || !is_hex64(txt(&e["artifact_digest"]))
            || e["access"] != "free"
            || d["execution"]["kind"] != "module"
            || !seen.insert((p, name, ver))
        {
            return Err(bad());
        }
        compile::descriptor(d, "/catalogue/descriptor")?;
        result.push(Candidate {
            package: p.into(),
            version: ver.into(),
            kind: "module".into(),
            artifact_digest: txt(&e["artifact_digest"]).into(),
            free: true,
            withdrawn: false,
            entitled: true,
            descriptor: d.clone(),
        });
    }
    Ok(Installed(result))
}

fn execute(q: &Value) -> T {
    if q["schema"] != "bc.team.web/1" {
        return Err(fault("UNSUPPORTED_VERSION", "/schema", json!({})));
    }
    let host = local();
    match txt(&q["op"]) {
        "team.plan" => {
            let installed = catalogue(&q["catalogue"])?;
            compile::compile(
                &q["draft"],
                &Stack(vec![&host, &installed]),
                q["mode"].as_str(),
                q["cutoff"].as_str(),
            )
        }
        "project-preview" => {
            let call = &q["call"];
            if call["schema"] != "bc.node-call/1"
                || call["capability"] != "project-preview"
                || call["capability_version"] != "1.0.0"
                || call["inputs"]
                    .get("summary")
                    .is_none_or(|s| !s.is_null() && !summary_ok(s))
                || !registry::valid_time(txt(&call["logical_at"]))
            {
                return Err(fault("INPUT_TYPE", "/call", json!({})));
            }
            let c = host.list().pop().expect("preview sink registered");
            let pin = json!({"package":c.package, "version":c.version, "artifact_digest":c.artifact_digest});
            host.invoke(&pin, call)
                .map_err(|_| fault("NOT_RUNNABLE", "/call", json!({})))
        }
        _ => Err(fault("UNKNOWN_OPERATION", "/op", json!({}))),
    }
}

pub fn request(raw: &[u8]) -> Vec<u8> {
    let answer = match strict::parse(raw) {
        Err(code) => {
            json!({"ok":false, "error":{"code":code,"path":"","message":"Invalid request.","remedy":"Use unique keys and exact safe integers within the size limit."}})
        }
        Ok(q) => match execute(&q) {
            Ok(result) => json!({"ok":true,"result":result}),
            Err(e) => json!({"ok":false,"error":e.to_json()}),
        },
    };
    answer.to_string().into_bytes()
}

thread_local! {static BUFFER: RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};}
#[unsafe(no_mangle)]
pub extern "C" fn bc_team_input(len: u32) -> *mut u8 {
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
pub extern "C" fn bc_team_run() -> *const u8 {
    BUFFER.with_borrow_mut(|v| {
        *v = request(v);
        if v.len() > 8 * strict::LIMIT {
            *v = br#"{"ok":false,"error":{"code":"TOO_LARGE"}}"#.to_vec();
        }
        v.as_ptr()
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn bc_team_len() -> u32 {
    BUFFER.with_borrow(|v| v.len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_strict_and_read_only() {
        assert!(bc_team_input(0).is_null());
        assert!(bc_team_input(strict::LIMIT as u32 + 1).is_null());
        for raw in [br#"{"op":1,"op":1}"#.as_slice(), br#"{"op":1.0}"#] {
            assert_eq!(
                serde_json::from_slice::<Value>(&request(raw)).unwrap()["error"]["code"],
                "MALFORMED"
            );
        }
        for (op, code) in [
            ("team.run", "UNKNOWN_OPERATION"),
            ("team.plan", "INVALID_CATALOGUE"),
            ("project-preview", "INPUT_TYPE"),
        ] {
            let req = json!({"schema":"bc.team.web/1","op":op,"catalogue":[{}]});
            assert_eq!(
                serde_json::from_slice::<Value>(&request(req.to_string().as_bytes())).unwrap()["error"]
                    ["code"],
                code
            );
        }
    }
    #[test]
    fn first_fault_and_success_are_core_answers() {
        let mut draft = json!({"template":"team/1","free_only":true,"team":{
            "schema":"bc.team/1","mode":"once","purpose":"Review a local summary",
            "inputs":[{"name":"note","type":"bc.type/summary-1"}],
            "nodes":[{"id":"show","use":{"package":"bc-host/project-preview","capability":"project-preview","range":"1.0.0"},"in":{"summary":"input:note"}}],
            "outputs":[{"name":"preview","from":"show.intent"}],"effects":["project_preview"]
        }});
        let expected = compile::compile(&draft, &demo::host(), None, None).unwrap();
        let plan = |d: &Value| {
            execute(&json!({"schema":"bc.team.web/1","op":"team.plan","draft":d,"catalogue":[]}))
        };
        assert_eq!(plan(&draft).unwrap(), expected);
        draft["team"]["effects"] = json!([]);
        assert_eq!(plan(&draft).unwrap_err().code, "HIDDEN_EFFECT");
        draft["team"]["nodes"][0]["in"]["summary"] = json!("show.intent");
        assert_eq!(plan(&draft).unwrap_err().code, "GRAPH_CYCLE");
        draft["team"]["nodes"][0]["in"]["summary"] = json!("input:note");
        draft["team"]["inputs"][0]["type"] = json!("bc.type/count-1");
        assert_eq!(plan(&draft).unwrap_err().code, "PORT_TYPE_MISMATCH");
    }
}
