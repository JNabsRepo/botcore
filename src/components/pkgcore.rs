//! Pure package logic shared, byte for byte, by the host, the author kit and
//! the browser crate: package file decoding, the canonical manifest,
//! `bc.capability/2`, `bc.type-schema/1`, the declarative `bc.rules/1`
//! evaluator, the protocol-2 frame and the `bc.cases/1` test pack.
//!
//! No file system, clock, process, network or host state is used here. The
//! including crate provides `serde_json` and `sha2` only.
#![allow(dead_code)]
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub type Res<T = Value> = Result<T, String>;
pub type Files = BTreeMap<String, Vec<u8>>;

pub const PACKAGE_FILE: &str = "bc.package-file/1";
pub const PACKAGE: &str = "bc.package/1";
pub const CAPABILITY: &str = "bc.capability/2";
pub const TYPE_SCHEMA: &str = "bc.type-schema/1";
pub const RULES: &str = "bc.rules/1";
pub const CASES: &str = "bc.cases/1";
pub const FRAME: &str = "bc.module/2";
pub const CALL: &str = "bc.node-call/1";
pub const RESULT: &str = "bc.node-result/1";
/// The target of a module every host runs inside itself.
pub const WASM: &str = "wasm32-unknown-unknown";
pub const MAX_PACKAGE: usize = 32 * 1024 * 1024;
pub const STATUSES: [&str; 5] = ["ok", "incomplete", "review", "refused", "error"];
/// Reason codes the host may always use (team-node v1 section 4.2).
pub const HOST_REASONS: [&str; 4] = [
    "missing-required-input",
    "unsupported-clause",
    "not-licensed",
    "input-expired",
];
/// The sentence for each host reason. Each stops the step. Only the first is
/// emitted today; the others are held for when the host first uses them,
/// with no change to when the program speaks.
pub const HOST_REASON_TEXT: [(&str, &str); 4] = [
    (
        "missing-required-input",
        "This step can't answer because a required input is missing.",
    ),
    (
        "unsupported-clause",
        "This step stopped because it couldn't read a clause.",
    ),
    (
        "not-licensed",
        "This step stopped. You don't have permission to run this pack.",
    ),
    (
        "input-expired",
        "This step can't answer because an input has expired.",
    ),
];
pub const ABSENT_REASONS: [&str; 6] = [
    "muted",
    "expired",
    "failed",
    "incomplete",
    "refused",
    "not_known_at_cutoff",
];
const ROLES: [&str; 11] = [
    "data",
    "module",
    "wasm",
    "tutor",
    "recipe",
    "test-pack",
    "sample",
    "adapter",
    "presentation",
    "terms",
    "docs",
];
pub const MANIFEST_REQUIRED: &str = "schema publisher id version edition name summary host targets parts files capabilities rights explanation evaluation rollback support isolation";
pub const MANIFEST_OPTIONAL: &str =
    "types imports dependencies conflicts requirements migration update";

fn fail<T>(code: &str) -> Res<T> {
    Err(code.to_owned())
}
fn need(ok: bool, code: &str) -> Res<()> {
    if ok { Ok(()) } else { fail(code) }
}
/// Every JSON document read from package bytes goes through the including
/// crate's exact document reader (Core: `compat::wire::parse_exact`).
/// It accepts unique keys, decimal-token integers, minus zero is zero.
pub fn parse_doc(b: &[u8]) -> Res<Value> {
    super::pkg_parse(b).map_err(|_| "MALFORMED".to_owned())
}
fn txt(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub fn sha256_hex(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
/// Digest of a JSON value: SHA-256 of its canonical (sorted key) encoding.
pub fn digest(v: &Value) -> String {
    sha256_hex(v.to_string().as_bytes())
}
pub fn is_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

// ---------- small grammars ----------

/// Lowercase token: letters, digits, '-' and '.', alphanumeric ends, no "..".
pub fn token(s: &str, max: usize) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= max
        && b[0].is_ascii_alphanumeric()
        && b[b.len() - 1].is_ascii_alphanumeric()
        && !s.contains("..")
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'.')
}
/// Port, field and node names: the team id pattern `^[a-z0-9][a-z0-9_-]{0,62}$`.
pub fn name(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=63).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}
/// Core's identifier rule: 1-96 ASCII letters or digits with internal '.', '_' or '-'.
pub fn ident(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=96).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b[b.len() - 1].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}
/// A semantic version 2.0 without build metadata: `MAJOR.MINOR.PATCH` with an optional
/// `-pre.release` part. A pre-release sorts before its release, so `0.1.0-rc.5 < 0.1.0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ver {
    pub core: [u64; 3],
    pub pre: Vec<String>,
}
fn number(p: &str) -> Option<u64> {
    let n: u64 = p.parse().ok()?;
    (n.to_string() == p).then_some(n)
}
impl Ord for Ver {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering::*;
        match self.core.cmp(&o.core) {
            Equal => {}
            other => return other,
        }
        match (self.pre.is_empty(), o.pre.is_empty()) {
            (true, true) => return Equal,
            (true, false) => return Greater,
            (false, true) => return Less,
            _ => {}
        }
        for (a, b) in self.pre.iter().zip(&o.pre) {
            let c = match (number(a), number(b)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => Less,
                (None, Some(_)) => Greater,
                (None, None) => a.cmp(b),
            };
            if c != Equal {
                return c;
            }
        }
        self.pre.len().cmp(&o.pre.len())
    }
}
impl PartialOrd for Ver {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
pub fn ver(s: &str) -> Option<Ver> {
    if s.len() > 64 {
        return None;
    }
    let (main, pre) = match s.split_once('-') {
        Some((m, p)) => (m, Some(p)),
        None => (s, None),
    };
    let mut v = [0; 3];
    let mut parts = main.split('.');
    for i in &mut v {
        *i = number(parts.next()?)?;
    }
    if parts.next().is_some() {
        return None;
    }
    let pre: Vec<String> = match pre {
        None => vec![],
        Some(p) => p.split('.').map(str::to_owned).collect(),
    };
    let ok = pre.iter().all(|id| {
        !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && (number(id).is_some() || !id.bytes().all(|b| b.is_ascii_digit()))
    });
    ok.then_some(Ver { core: v, pre })
}
pub fn semver(s: &str) -> Option<[u64; 3]> {
    ver(s).map(|v| v.core)
}
/// Half-open range `{"min":"a.b.c","max":"x.y.z"}` with min < max. Pre-releases count.
pub fn valid_range(r: &Value) -> bool {
    r.as_object().is_some_and(|o| o.len() == 2)
        && matches!((ver(txt(&r["min"])), ver(txt(&r["max"]))), (Some(a), Some(b)) if a < b)
}
pub fn in_range(v: &str, r: &Value) -> bool {
    valid_range(r)
        && matches!((ver(v), ver(txt(&r["min"])), ver(txt(&r["max"]))),
            (Some(x), Some(a), Some(b)) if a <= x && x < b)
}
pub fn utc(s: &str) -> bool {
    if s.len() != 27 || !s.is_ascii() {
        return false;
    }
    for (a, b) in s.bytes().zip(b"0000-00-00T00:00:00.000000Z") {
        if if *b == b'0' {
            !a.is_ascii_digit()
        } else {
            a != *b
        } {
            return false;
        }
    }
    let year: u32 = s[..4].parse().unwrap_or(0);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match &s[5..7] {
        "01" | "03" | "05" | "07" | "08" | "10" | "12" => "31",
        "04" | "06" | "09" | "11" => "30",
        "02" if leap => "29",
        "02" => "28",
        _ => return false,
    };
    &s[8..10] >= "01"
        && &s[8..10] <= days
        && &s[11..13] < "24"
        && &s[14..16] < "60"
        && &s[17..19] < "60"
}
fn plain(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(|c| c.is_control() && c != '\n')
}
fn exact_fields(v: &Value, required: &str, optional: &str) -> Res<()> {
    let o = v.as_object().ok_or("MALFORMED")?;
    for k in required.split_whitespace() {
        need(o.contains_key(k), "MISSING_FIELD")?;
    }
    need(
        o.keys().all(|k| {
            required
                .split_whitespace()
                .chain(optional.split_whitespace())
                .any(|n| n == k)
        }),
        "UNKNOWN_FIELD",
    )
}

// ---------- base64 (standard alphabet, padded, canonical) ----------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                B64[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}
pub fn b64_decode(s: &str) -> Res<Vec<u8>> {
    let b = s.as_bytes();
    need(b.len() % 4 == 0, "INTEGRITY")?;
    let val = |c: u8| B64.iter().position(|x| *x == c).map(|p| p as u32);
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    for (i, q) in b.chunks(4).enumerate() {
        let last = i + 1 == b.len() / 4;
        let pad = q.iter().rev().take_while(|c| **c == b'=').count();
        need(pad <= 2 && (pad == 0 || last), "INTEGRITY")?;
        let mut n = 0u32;
        for (j, c) in q.iter().enumerate() {
            let d = if j >= 4 - pad {
                0
            } else {
                val(*c).ok_or("INTEGRITY")?
            };
            n = (n << 6) | d;
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..3 - pad]);
    }
    need(b64_encode(&out) == s, "INTEGRITY")?;
    Ok(out)
}

// ---------- package file ----------

pub struct Package {
    pub manifest: Value,
    pub files: Files,
    /// Digest of the canonical manifest: the release identity.
    pub digest: String,
    /// SHA-256 of the whole package file.
    pub download: String,
}

/// Decode and fully verify a package file. Every digest is recomputed from
/// the actual bytes; a well-formed but wrong digest is `DIGEST_MISMATCH`.
pub fn decode_package(bytes: &[u8]) -> Res<Package> {
    need(bytes.len() <= MAX_PACKAGE, "TOO_LARGE")?;
    let doc: Value = serde_json::from_slice(bytes).map_err(|_| "MALFORMED")?;
    need(doc["schema"] == PACKAGE_FILE, "UNSUPPORTED_VERSION")?;
    exact_fields(&doc, "schema manifest files", "")?;
    need(format!("{doc}\n").as_bytes() == bytes, "INTEGRITY")?;
    let manifest = doc["manifest"].clone();
    let listed = manifest["files"].as_array().ok_or("MALFORMED")?;
    let enc = doc["files"].as_object().ok_or("MALFORMED")?;
    need(
        listed.len() == enc.len() && !listed.is_empty() && listed.len() <= 64,
        "INTEGRITY",
    )?;
    let mut files = Files::new();
    for f in listed {
        exact_fields(f, "name size sha256 media_type", "")?;
        let n = txt(&f["name"]);
        need(ident(n) && plain(txt(&f["media_type"]), 80), "MALFORMED")?;
        need(is_hash(txt(&f["sha256"])), "MALFORMED")?;
        let data = b64_decode(txt(enc.get(n).ok_or("INTEGRITY")?))?;
        need(
            f["size"].as_u64() == Some(data.len() as u64),
            "DIGEST_MISMATCH",
        )?;
        need(sha256_hex(&data) == txt(&f["sha256"]), "DIGEST_MISMATCH")?;
        need(files.insert(n.to_owned(), data).is_none(), "DUPLICATE")?;
    }
    check_manifest(&manifest, &files)?;
    Ok(Package {
        digest: digest(&manifest),
        download: sha256_hex(bytes),
        manifest,
        files,
    })
}

/// The canonical writer. Fills `manifest.files` from the payloads.
/// The manifest's `files` list for a set of files: name, size, SHA-256 and
/// media type, in name order. `encode_package` writes exactly this.
pub fn file_list(files: &Files) -> Value {
    let listed: Vec<Value> = files
        .iter()
        .map(|(n, b)| {
            let media = if n.ends_with(".json") {
                "application/json"
            } else if n.ends_with(".md") {
                "text/markdown"
            } else if n.ends_with(".wasm") {
                "application/wasm"
            } else {
                "application/octet-stream"
            };
            json!({"name":n,"size":b.len(),"sha256":sha256_hex(b),"media_type":media})
        })
        .collect();
    json!(listed)
}
pub fn encode_package(manifest: &Value, files: &Files) -> Res<Vec<u8>> {
    let mut m = manifest.clone();
    m["files"] = file_list(files);
    let enc: Map<String, Value> = files
        .iter()
        .map(|(n, b)| (n.clone(), json!(b64_encode(b))))
        .collect();
    let doc = json!({"schema":PACKAGE_FILE,"manifest":m,"files":enc});
    let bytes = format!("{doc}\n").into_bytes();
    decode_package(&bytes)?;
    Ok(bytes)
}

pub fn identity(m: &Value) -> String {
    format!("{}/{}", txt(&m["publisher"]), txt(&m["id"]))
}
pub fn part<'a>(m: &'a Value, name: &str) -> Option<&'a Value> {
    arr(&m["parts"]).iter().find(|p| p["name"] == name)
}
pub fn part_json(m: &Value, files: &Files, name: &str) -> Res<Value> {
    let p = part(m, name).ok_or("WRONG_ADAPTER")?;
    let bytes = files.get(txt(&p["file"])).ok_or("INTEGRITY")?;
    parse_doc(bytes)
}
pub fn capability<'a>(m: &'a Value, name: &str) -> Option<&'a Value> {
    arr(&m["capabilities"]).iter().find(|c| c["name"] == name)
}
pub fn module_targets(m: &Value) -> BTreeSet<String> {
    arr(&m["parts"])
        .iter()
        .filter(|p| p["role"] == "module")
        .map(|p| txt(&p["target"]).to_owned())
        .collect()
}

/// Full manifest validation against its payloads. Rejects any unknown field,
/// any isolation the host cannot give and any part used under a wrong adapter.
pub fn check_manifest(m: &Value, files: &Files) -> Res<()> {
    need(m["schema"] == PACKAGE, "UNSUPPORTED_VERSION")?;
    exact_fields(m, MANIFEST_REQUIRED, MANIFEST_OPTIONAL)?;
    let publisher = txt(&m["publisher"]);
    need(
        token(publisher, 64) && !matches!(publisher, "host" | "bc") && token(txt(&m["id"]), 64),
        "INVALID_MANIFEST",
    )?;
    need(semver(txt(&m["version"])).is_some(), "INVALID_MANIFEST")?;
    need(
        m["edition"]
            .as_u64()
            .is_some_and(|e| (1..=1000).contains(&e)),
        "INVALID_MANIFEST",
    )?;
    need(
        plain(txt(&m["name"]), 80) && plain(txt(&m["summary"]), 240),
        "INVALID_MANIFEST",
    )?;
    exact_fields(&m["host"], "api core", "")?;
    need(
        m["host"]["api"] == 1 && valid_range(&m["host"]["core"]),
        "INVALID_MANIFEST",
    )?;
    // Parts and files: each file belongs to exactly one part.
    let mut names = BTreeSet::new();
    let mut used = BTreeSet::new();
    for p in arr(&m["parts"]) {
        let role = txt(&p["role"]);
        need(ROLES.contains(&role), "INVALID_MANIFEST")?;
        if role == "module" || role == "wasm" {
            exact_fields(p, "name role file target", "")?;
            need(
                token(txt(&p["target"]), 64) || txt(&p["target"]).contains('_'),
                "INVALID_MANIFEST",
            )?;
        } else {
            exact_fields(p, "name role file", "")?;
        }
        need(
            token(txt(&p["name"]), 64) && names.insert(txt(&p["name"])),
            "INVALID_MANIFEST",
        )?;
        need(
            files.contains_key(txt(&p["file"])) && used.insert(txt(&p["file"])),
            "INVALID_MANIFEST",
        )?;
        if matches!(
            role,
            "data" | "test-pack" | "sample" | "adapter" | "presentation" | "recipe"
        ) {
            parse_doc(&files[txt(&p["file"])])?;
        }
    }
    need(
        !names.is_empty() && names.len() <= 32 && used.len() == files.len(),
        "INVALID_MANIFEST",
    )?;
    // Isolation: only what the host can honestly give. A WebAssembly module
    // always runs sandboxed, and nothing else is ever called sandboxed.
    let modules = module_targets(m);
    let given = if modules.is_empty() {
        "inert"
    } else if modules.iter().all(|t| t == WASM) {
        "sandboxed"
    } else {
        need(!modules.contains(WASM), "ISOLATION_UNAVAILABLE")?;
        "trusted-same-user"
    };
    need(m["isolation"] == given, "ISOLATION_UNAVAILABLE")?;
    let targets: BTreeSet<String> = arr(&m["targets"])
        .iter()
        .map(|t| txt(t).to_owned())
        .collect();
    need(
        targets.len() == arr(&m["targets"]).len(),
        "INVALID_MANIFEST",
    )?;
    if modules.is_empty() {
        need(
            targets == BTreeSet::from(["any".to_owned()]),
            "INVALID_MANIFEST",
        )?;
    } else {
        need(targets == modules, "INVALID_MANIFEST")?;
    }
    // Types.
    let mut types = BTreeMap::new();
    for t in arr(&m["types"]) {
        check_type_schema(t, publisher)?;
        need(
            types.insert(txt(&t["id"]).to_owned(), t.clone()).is_none(),
            "DUPLICATE",
        )?;
    }
    // A cached definition makes structural inspection possible before installation.
    // It never grants authority to use that type. The kit and host independently
    // verify it against the producer's actual package before running code.
    let refs = referenced_types(m);
    if let Some(imports) = m.get("imports") {
        for pin in imports.as_array().ok_or("INVALID_TYPE")? {
            exact_fields(pin, "package edition digest definition", "")?;
            let package = txt(&pin["package"]);
            let (owner, _) = package.split_once('/').ok_or("INVALID_TYPE")?;
            need(
                arr(&m["dependencies"])
                    .iter()
                    .any(|d| d["package"] == package && d["optional"] == false),
                "MISSING_DEPENDENCY",
            )?;
            need(
                pin["edition"]
                    .as_u64()
                    .is_some_and(|e| (1..=1000).contains(&e)),
                "INVALID_TYPE",
            )?;
            let t = &pin["definition"];
            check_type_schema(t, owner)?;
            need(pin["digest"] == digest(t), "TYPE_DIGEST_MISMATCH")?;
            let id = txt(&t["id"]);
            need(refs.contains(id), "INVALID_TYPE")?;
            need(
                types.insert(id.to_owned(), t.clone()).is_none(),
                "DUPLICATE",
            )?;
        }
    }
    need(types.len() <= 64, "QUOTA")?;
    // Capabilities.
    let caps = m["capabilities"].as_array().ok_or("INVALID_CAPABILITY")?;
    need((1..=8).contains(&caps.len()), "INVALID_CAPABILITY")?;
    let mut cap_names = BTreeSet::new();
    for c in caps {
        check_capability(c, m, files, &types)?;
        need(cap_names.insert(txt(&c["name"])), "DUPLICATE")?;
    }
    // Rights, explanation, evaluation, support, rollback.
    exact_fields(&m["rights"], "access use redistribution terms", "")?;
    need(
        matches!(txt(&m["rights"]["access"]), "free" | "licensed"),
        "INVALID_MANIFEST",
    )?;
    need(
        token(txt(&m["rights"]["use"]), 64) && m["rights"]["redistribution"].is_boolean(),
        "INVALID_MANIFEST",
    )?;
    need(
        part(m, txt(&m["rights"]["terms"])).is_some_and(|p| p["role"] == "terms"),
        "INVALID_MANIFEST",
    )?;
    exact_fields(&m["explanation"], "does cannot", "")?;
    need(
        plain(txt(&m["explanation"]["does"]), 500),
        "INVALID_MANIFEST",
    )?;
    need(
        arr(&m["explanation"]["cannot"])
            .iter()
            .all(|c| plain(txt(c), 200))
            && arr(&m["explanation"]["cannot"]).len() <= 16,
        "INVALID_MANIFEST",
    )?;
    exact_fields(&m["support"], "route boundary", "")?;
    need(
        plain(txt(&m["support"]["route"]), 200) && plain(txt(&m["support"]["boundary"]), 500),
        "INVALID_MANIFEST",
    )?;
    exact_fields(&m["rollback"], "to state", "")?;
    need(
        m["rollback"]["to"] == "prior-binding"
            && matches!(txt(&m["rollback"]["state"]), "retained" | "discarded"),
        "INVALID_MANIFEST",
    )?;
    exact_fields(&m["evaluation"], "suite golden negative", "")?;
    let suite = part(m, txt(&m["evaluation"]["suite"]))
        .filter(|p| p["role"] == "test-pack")
        .ok_or("CHECKS_REQUIRED")?;
    let cases: Value = parse_doc(&files[txt(&suite["file"])])?;
    let (golden, negative) = check_cases(&cases, m, &types)?;
    need(
        m["evaluation"]["golden"] == golden && m["evaluation"]["negative"] == negative,
        "CHECKS_REQUIRED",
    )?;
    // Optional sections.
    let mut deps = BTreeSet::new();
    need(
        m.get("dependencies").is_none_or(Value::is_array),
        "INVALID_MANIFEST",
    )?;
    for d in arr(&m["dependencies"]) {
        exact_fields(d, "package range optional", "")?;
        need(
            dep_name(txt(&d["package"])) && valid_range(&d["range"]) && d["optional"].is_boolean(),
            "INVALID_MANIFEST",
        )?;
        need(txt(&d["package"]) != identity(m), "INVALID_MANIFEST")?;
        need(deps.insert(txt(&d["package"])), "DUPLICATE")?;
    }
    for c in arr(&m["conflicts"]) {
        exact_fields(c, "package range reason", "")?;
        need(
            dep_name(txt(&c["package"]))
                && valid_range(&c["range"])
                && plain(txt(&c["reason"]), 200),
            "INVALID_MANIFEST",
        )?;
    }
    if let Some(r) = m.get("requirements") {
        exact_fields(r, "evidence data", "")?;
        need(
            arr(&r["evidence"]).iter().all(|e| plain(txt(e), 200)),
            "INVALID_MANIFEST",
        )?;
        for d in arr(&r["data"]) {
            exact_fields(d, "type classification", "")?;
        }
    }
    if let Some(x) = m.get("migration") {
        exact_fields(x, "state from", "")?;
        need(
            matches!(txt(&x["state"]), "none" | "carry" | "transform"),
            "INVALID_MANIFEST",
        )?;
        need(
            arr(&x["from"]).iter().all(|v| semver(txt(v)).is_some()),
            "INVALID_MANIFEST",
        )?;
    }
    if let Some(u) = m.get("update") {
        exact_fields(u, "replaces breaking notes", "")?;
        need(
            valid_range(&u["replaces"])
                && u["breaking"].is_boolean()
                && plain(txt(&u["notes"]), 500),
            "INVALID_MANIFEST",
        )?;
    }
    Ok(())
}
fn dep_name(s: &str) -> bool {
    s.split_once('/')
        .is_some_and(|(p, i)| token(p, 64) && token(i, 64))
}

pub fn declared_types(m: &Value) -> BTreeMap<String, Value> {
    arr(&m["types"])
        .iter()
        .chain(arr(&m["imports"]).iter().map(|pin| &pin["definition"]))
        .map(|t| (txt(&t["id"]).to_owned(), t.clone()))
        .collect()
}

/// Type identifiers read by this release, including configuration-only types.
pub fn referenced_types(m: &Value) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for cap in arr(&m["capabilities"]) {
        for port in arr(&cap["inputs"])
            .iter()
            .chain(arr(&cap["outputs"]))
            .chain([&cap["config"]])
        {
            if let Some(id) = port["type"].as_str() {
                ids.insert(id.to_owned());
            }
        }
    }
    ids
}

/// Only a direct dependency's own declarations can be imported. A re-export
/// would omit the independent version, rights and authority of its owner.
pub fn verify_import(pin: &Value, producer: &Value) -> Res<()> {
    need(identity(producer) == pin["package"], "MISSING_DEPENDENCY")?;
    need(producer["edition"] == pin["edition"], "EDITION_MISMATCH")?;
    let original = arr(&producer["types"])
        .iter()
        .find(|t| t["id"] == pin["definition"]["id"])
        .ok_or("TYPE_DIGEST_MISMATCH")?;
    need(
        original == &pin["definition"] && digest(original) == pin["digest"],
        "TYPE_DIGEST_MISMATCH",
    )
}

// ---------- types ----------

/// Host-defined types available to every package.
pub fn host_types() -> BTreeMap<String, Value> {
    let mk = |id: &str, shape: Value| {
        (
            id.to_owned(),
            json!({"schema":TYPE_SCHEMA,"id":id,"shape":shape}),
        )
    };
    BTreeMap::from([
        mk("bc.type/text-1", json!({"kind":"string","max":4096})),
        mk("bc.type/time-1", json!({"kind":"time"})),
        mk("bc.type/flag-1", json!({"kind":"boolean"})),
        mk(
            "bc.type/count-1",
            json!({"kind":"integer","min":0,"max":9007199254740991i64}),
        ),
        mk(
            "bc.type/interval-1",
            json!({"kind":"object","fields":{"from":{"kind":"time"},"to":{"kind":"time"}}}),
        ),
        mk(
            "bc.type/ids-1",
            json!({"kind":"array","items":{"kind":"id"},"max":1000}),
        ),
        // What a host sink node takes: what a person
        // reads and what a sink delivers. `key` makes a repeat alert the
        // same effect intent. A product that may have nothing to send
        // declares its `summary` output `nullable` and answers null.
        mk(
            "bc.type/summary-1",
            json!({"kind":"object","fields":{"text":{"kind":"string","min":1,"max":4096},
                "key":{"kind":"id","optional":true}}}),
        ),
    ])
}

pub fn check_type_schema(t: &Value, publisher: &str) -> Res<()> {
    exact_fields(t, "schema id shape", "").map_err(|_| "INVALID_TYPE".to_owned())?;
    need(t["schema"] == TYPE_SCHEMA, "INVALID_TYPE")?;
    let id = txt(&t["id"]);
    let (owner, rest) = id.split_once(".type/").ok_or("INVALID_TYPE")?;
    need(owner == publisher && token(rest, 64), "INVALID_TYPE")?;
    check_shape(&t["shape"], 0)
}
fn check_shape(s: &Value, depth: usize) -> Res<()> {
    need(depth <= 8, "INVALID_TYPE")?;
    let kind = txt(&s["kind"]);
    let base = "kind";
    let opt = "nullable optional description default";
    let r = match kind {
        "string" => exact_fields(s, base, &format!("{opt} min max")).and_then(|_| {
            let max = s.get("max").map_or(Some(1024), Value::as_u64);
            need(
                max.is_some_and(|n| (1..=65536).contains(&n))
                    && s.get("min")
                        .is_none_or(|m| m.as_u64().is_some_and(|n| max.is_some_and(|x| n <= x))),
                "INVALID_TYPE",
            )
        }),
        "id" | "time" | "boolean" => exact_fields(s, base, opt),
        "integer" => exact_fields(s, base, &format!("{opt} min max")).and_then(|_| {
            need(
                ["min", "max"]
                    .iter()
                    .all(|k| s.get(*k).is_none_or(Value::is_i64)),
                "INVALID_TYPE",
            )
        }),
        "enum" => exact_fields(s, "kind values", opt).and_then(|_| {
            let v = arr(&s["values"]);
            let set: BTreeSet<_> = v.iter().map(txt).collect();
            need(
                !v.is_empty()
                    && v.len() <= 64
                    && set.len() == v.len()
                    && v.iter().all(|x| token(txt(x), 64)),
                "INVALID_TYPE",
            )
        }),
        "array" => exact_fields(s, "kind items", &format!("{opt} max")).and_then(|_| {
            need(
                s.get("max")
                    .is_none_or(|m| m.as_u64().is_some_and(|n| (1..=1000).contains(&n))),
                "INVALID_TYPE",
            )?;
            check_shape(&s["items"], depth + 1)
        }),
        "object" => exact_fields(s, "kind fields", opt).and_then(|_| {
            let f = s["fields"].as_object().ok_or("INVALID_TYPE")?;
            need(f.len() <= 64 && f.keys().all(|k| name(k)), "INVALID_TYPE")?;
            f.values().try_for_each(|v| check_shape(v, depth + 1))
        }),
        _ => fail("INVALID_TYPE"),
    };
    r.map_err(|_| "INVALID_TYPE".to_owned())?;
    for k in ["nullable", "optional"] {
        need(s.get(k).is_none_or(Value::is_boolean), "INVALID_TYPE")?;
    }
    need(
        s.get("description")
            .is_none_or(|d| plain(txt(d), 200) && !txt(d).is_empty()),
        "INVALID_TYPE",
    )?;
    if let Some(d) = s.get("default") {
        let mut bare = s.clone();
        bare.as_object_mut()
            .ok_or("INVALID_TYPE")?
            .remove("default");
        need(check_value(&bare, d).is_ok(), "INVALID_TYPE")?;
    }
    Ok(())
}
/// The config fields a capability documents: for each
/// field of its config object, the kind, default, description and whether it
/// may be left out. Shown by `package.preview` and the kit's reference page.
pub fn config_fields(c: &Value, own: &BTreeMap<String, Value>) -> Value {
    let host = host_types();
    let Some(t) = lookup_type(txt(&c["config"]["type"]), own, &host) else {
        return json!([]);
    };
    let fields: Vec<Value> = t["shape"]["fields"].as_object().into_iter().flatten().map(|(k, s)| {
        json!({"field":k,"kind":s["kind"],"default":s.get("default").cloned().unwrap_or(Value::Null),
            "has_default":s.get("default").is_some(),"description":s.get("description").cloned().unwrap_or(Value::Null),
            "optional":s["optional"] == true || s.get("default").is_some()})
    }).collect();
    json!(fields)
}
/// Fill config fields the call left out with their declared defaults. The
/// host applies this before any check, so a kernel always sees one config.
pub fn with_config_defaults(c: &Value, own: &BTreeMap<String, Value>, call: &Value) -> Value {
    let mut out = call.clone();
    let host = host_types();
    let Some(t) = lookup_type(txt(&c["config"]["type"]), own, &host) else {
        return out;
    };
    if !out["config"].is_object() {
        return out;
    }
    for (k, s) in t["shape"]["fields"].as_object().into_iter().flatten() {
        if let Some(d) = s.get("default") {
            if out["config"].get(k).is_none() {
                out["config"][k] = d.clone();
            }
        }
    }
    out
}
/// Validate a value against a shape. Returns a JSON-pointer-like path on failure.
pub fn check_value(shape: &Value, v: &Value) -> Result<(), String> {
    value_at(shape, v, "", 0)
}
fn value_at(s: &Value, v: &Value, at: &str, depth: usize) -> Result<(), String> {
    let bad = || {
        Err(if at.is_empty() {
            "/".to_owned()
        } else {
            at.to_owned()
        })
    };
    if depth > 16 {
        return bad();
    }
    if v.is_null() {
        return if s["nullable"] == true { Ok(()) } else { bad() };
    }
    let ok = match txt(&s["kind"]) {
        "string" => v.as_str().is_some_and(|x| {
            (s["min"].as_u64().unwrap_or(0)..=s["max"].as_u64().unwrap_or(1024))
                .contains(&(x.len() as u64))
        }),
        "id" => v.as_str().is_some_and(ident),
        "time" => v.as_str().is_some_and(utc),
        "boolean" => v.is_boolean(),
        "integer" => v.as_i64().is_some_and(|n| {
            n.unsigned_abs() <= (1 << 53) - 1
                && s["min"].as_i64().is_none_or(|m| n >= m)
                && s["max"].as_i64().is_none_or(|m| n <= m)
        }),
        "enum" => arr(&s["values"]).contains(v),
        "array" => {
            let Some(a) = v.as_array() else { return bad() };
            if a.len() as u64 > s["max"].as_u64().unwrap_or(1000) {
                return bad();
            }
            for (i, x) in a.iter().enumerate() {
                value_at(&s["items"], x, &format!("{at}/{i}"), depth + 1)?;
            }
            true
        }
        "object" => {
            let (Some(o), Some(f)) = (v.as_object(), s["fields"].as_object()) else {
                return bad();
            };
            for k in o.keys() {
                if !f.contains_key(k) {
                    return Err(format!("{at}/{k}"));
                }
            }
            for (k, fs) in f {
                match o.get(k) {
                    Some(x) => value_at(fs, x, &format!("{at}/{k}"), depth + 1)?,
                    None if fs["optional"] == true => {}
                    None => return Err(format!("{at}/{k}")),
                }
            }
            true
        }
        _ => false,
    };
    if ok { Ok(()) } else { bad() }
}

/// Resolve a type id against the package's own types and the host's.
pub fn lookup_type<'a>(
    id: &str,
    own: &'a BTreeMap<String, Value>,
    host: &'a BTreeMap<String, Value>,
) -> Option<&'a Value> {
    own.get(id).or_else(|| host.get(id))
}

// ---------- capabilities ----------

const PORT_OPTIONAL: &str =
    "cardinality required unit currency time_domain nullable classification purpose";

fn zone(s: &str) -> bool {
    s.split_once('/').is_some_and(|(a, b)| {
        !a.is_empty()
            && !b.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'_' | b'-' | b'+'))
    })
}
/// Authors write `port` and `type`; every other field has the team-node v1
/// default. Authors never write `type_digest`: the host resolves it.
pub fn check_port(p: &Value, own: &BTreeMap<String, Value>) -> Res<()> {
    exact_fields(p, "port type", PORT_OPTIONAL)?;
    let host = host_types();
    let opt = |k: &str, ok: &dyn Fn(&Value) -> bool| p.get(k).is_none_or(ok);
    need(
        name(txt(&p["port"]))
            && lookup_type(txt(&p["type"]), own, &host).is_some()
            && opt("cardinality", &|v| {
                matches!(txt(v), "one" | "optional" | "many")
            })
            && opt("required", &Value::is_boolean)
            && opt("unit", &|v| ident(txt(v)))
            && opt("currency", &|v| {
                txt(v) == "none"
                    || (txt(v).len() == 3 && txt(v).bytes().all(|c| c.is_ascii_uppercase()))
            })
            && opt("time_domain", &|v| {
                matches!(txt(v), "utc" | "logical" | "none") || zone(txt(v))
            })
            && opt("nullable", &Value::is_boolean)
            && opt("classification", &|v| {
                matches!(txt(v), "public" | "fictional" | "private" | "licensed")
            })
            && opt("purpose", &|v| ident(txt(v))),
        "INVALID_CAPABILITY",
    )
}
/// The resolved port: every default filled in and the pinned type digest.
pub fn resolve_port(p: &Value, own: &BTreeMap<String, Value>, input: bool) -> Res<Value> {
    let host = host_types();
    let t = lookup_type(txt(&p["type"]), own, &host).ok_or("INTEGRITY")?;
    let mut r = json!({"port":p["port"],"type":p["type"],"type_digest":digest(t),"cardinality":"one","unit":"none",
        "currency":"none","time_domain":"utc","nullable":false,"classification":"fictional","purpose":"review"});
    if input {
        r["required"] = json!(true);
    }
    for (k, v) in p.as_object().into_iter().flatten() {
        if k != "required" || input {
            r[k] = v.clone();
        }
    }
    Ok(r)
}
/// The resolved descriptor the package catalogue hands to the runtime.
pub fn resolve_descriptor(c: &Value, own: &BTreeMap<String, Value>) -> Res<Value> {
    let mut r = c.clone();
    for (side, input) in [("inputs", true), ("outputs", false)] {
        r[side] = Value::Array(
            arr(&c[side])
                .iter()
                .map(|p| resolve_port(p, own, input))
                .collect::<Res<_>>()?,
        );
    }
    if r.get("clock").is_none() {
        r["clock"] = json!("none");
    }
    Ok(r)
}
fn port_required(p: &Value) -> bool {
    p["required"] != false
}
fn output_required(p: &Value) -> bool {
    p["cardinality"] != "optional"
}

pub fn check_capability(
    c: &Value,
    m: &Value,
    files: &Files,
    own: &BTreeMap<String, Value>,
) -> Res<()> {
    exact_fields(c, "schema name version execution inputs outputs config reasons state permissions limits effects", "clock")
        .map_err(|e| if e == "UNKNOWN_FIELD" { e } else { "INVALID_CAPABILITY".into() })?;
    need(
        c["schema"] == CAPABILITY
            && token(txt(&c["name"]), 64)
            && semver(txt(&c["version"])).is_some(),
        "INVALID_CAPABILITY",
    )?;
    // Execution: the part must have the adapter's role.
    let e = &c["execution"];
    let kind = txt(&e["kind"]);
    need(
        matches!(kind, "data" | "module"),
        if kind == "builtin" {
            "RESERVED"
        } else {
            "INVALID_CAPABILITY"
        },
    )?;
    exact_fields(e, "kind part", "data").map_err(|_| "INVALID_CAPABILITY".to_owned())?;
    let p = part(m, txt(&e["part"])).ok_or("WRONG_ADAPTER")?;
    need(p["role"] == kind, "WRONG_ADAPTER")?;
    // The WebAssembly call carries no data parts, so a sandboxed module that
    // needs one keeps it in its own code.
    for d in arr(&e["data"]) {
        need(
            kind == "module"
                && p["target"] != WASM
                && part(m, txt(d)).is_some_and(|x| x["role"] == "data"),
            "WRONG_ADAPTER",
        )?;
    }
    for (side, max) in [("inputs", 16), ("outputs", 16)] {
        let ports = c[side].as_array().ok_or("INVALID_CAPABILITY")?;
        need(
            !ports.is_empty() && ports.len() <= max,
            "INVALID_CAPABILITY",
        )?;
        let mut seen = BTreeSet::new();
        for p in ports {
            check_port(p, own)?;
            need(seen.insert(txt(&p["port"])), "DUPLICATE")?;
        }
    }
    if !c["config"].is_null() {
        exact_fields(&c["config"], "type", "").map_err(|_| "INVALID_CAPABILITY".to_owned())?;
        need(
            lookup_type(txt(&c["config"]["type"]), own, &host_types()).is_some(),
            "INVALID_CAPABILITY",
        )?;
    }
    let reasons = arr(&c["reasons"]);
    let set: BTreeSet<_> = reasons.iter().map(txt).collect();
    need(
        (1..=32).contains(&reasons.len())
            && set.len() == reasons.len()
            && reasons.iter().all(|r| token(txt(r), 64)),
        "INVALID_CAPABILITY",
    )?;
    exact_fields(&c["state"], "bytes migrates_from", "")
        .map_err(|_| "INVALID_CAPABILITY".to_owned())?;
    let state = c["state"]["bytes"].as_u64().ok_or("INVALID_CAPABILITY")?;
    need(
        state <= 4096
            && arr(&c["state"]["migrates_from"])
                .iter()
                .all(|v| semver(txt(v)).is_some()),
        "INVALID_CAPABILITY",
    )?;
    let perms = arr(&c["permissions"]);
    need(!perms.is_empty() && perms.len() <= 8, "INVALID_CAPABILITY")?;
    for p in perms {
        exact_fields(p, "action resource", "").map_err(|_| "INVALID_CAPABILITY".to_owned())?;
        need(
            matches!(
                (txt(&p["action"]), txt(&p["resource"])),
                ("read", "node-inputs" | "node-state" | "package-data")
                    | ("propose", "node-outputs" | "node-state")
            ),
            "PERMISSION_UNSUPPORTED",
        )?;
    }
    let l = &c["limits"];
    exact_fields(
        l,
        "input_bytes output_bytes state_bytes wall_ms memory_mib",
        "",
    )
    .map_err(|_| "INVALID_CAPABILITY".to_owned())?;
    for (k, lo, hi) in [
        ("input_bytes", 1, 32768),
        ("output_bytes", 1, 8192),
        ("state_bytes", 0, 4096),
        ("wall_ms", 1, 2000),
        ("memory_mib", 1, 64),
    ] {
        need(
            l[k].as_u64().is_some_and(|v| (lo..=hi).contains(&v)),
            "QUOTA",
        )?;
    }
    need(
        l["state_bytes"] == c["state"]["bytes"],
        "INVALID_CAPABILITY",
    )?;
    need(c["effects"] == json!([]), "EFFECTS_UNSUPPORTED")?;
    need(
        c.get("clock")
            .is_none_or(|v| matches!(txt(v), "none" | "logical")),
        "INVALID_CAPABILITY",
    )?;
    if kind == "data" {
        let doc = part_json(m, files, txt(&e["part"]))?;
        check_rules(&doc, c)?;
    }
    Ok(())
}

// ---------- calls and results ----------

/// Complete a short call (`cutoff`, `logical_at`, `config`, `inputs` and
/// optionally `node`, `sequence`, `prior_state`) into a `bc.node-call/1`.
pub fn complete_call(c: &Value, short: &Value) -> Res<Value> {
    exact_fields(
        short,
        "cutoff logical_at config inputs",
        "schema node capability capability_version sequence prior_state absent",
    )?;
    let full = json!({"schema":CALL,"node":short.get("node").cloned().unwrap_or(json!("node")),
        "capability":c["name"],"capability_version":c["version"],
        "cutoff":short["cutoff"],"logical_at":short["logical_at"],"sequence":short.get("sequence").cloned().unwrap_or(json!(0)),
        "config":short["config"],"inputs":short["inputs"],"absent":short.get("absent").cloned().unwrap_or(json!({})),
        "prior_state":short.get("prior_state").cloned().unwrap_or(Value::Null)});
    for k in ["schema", "capability", "capability_version"] {
        if let Some(v) = short.get(k) {
            need(*v == full[k], "INCOMPATIBLE_CAPABILITY")?;
        }
    }
    Ok(full)
}

pub enum CallCheck {
    Ready,
    /// Required inputs are absent: the host answers `incomplete` without running code.
    Missing(Vec<String>),
}

/// Validate a full call against the capability before any code runs.
pub fn check_call(c: &Value, own: &BTreeMap<String, Value>, call: &Value) -> Res<CallCheck> {
    exact_fields(
        call,
        "schema node capability capability_version cutoff logical_at sequence config inputs absent prior_state",
        "",
    )?;
    need(
        call["schema"] == CALL
            && call["capability"] == c["name"]
            && call["capability_version"] == c["version"],
        "INCOMPATIBLE_CAPABILITY",
    )?;
    need(
        name(txt(&call["node"])) && call["sequence"].as_u64().is_some(),
        "MALFORMED",
    )?;
    need(
        (call["cutoff"].is_null() || utc(txt(&call["cutoff"]))) && utc(txt(&call["logical_at"])),
        "INPUT_TYPE",
    )?;
    let absent = call["absent"].as_object().ok_or("MALFORMED")?;
    for (k, why) in absent {
        let port = arr(&c["inputs"])
            .iter()
            .find(|p| p["port"] == *k)
            .ok_or("UNDECLARED_PORT")?;
        need(
            !port_required(port) && ABSENT_REASONS.contains(&txt(why)),
            "MALFORMED",
        )?;
        need(
            call["inputs"].get(k).is_none_or(Value::is_null),
            "MALFORMED",
        )?;
    }
    need(
        call.to_string().len() as u64 <= c["limits"]["input_bytes"].as_u64().unwrap_or(0),
        "INPUT_LIMIT",
    )?;
    let host = host_types();
    if c["config"].is_null() {
        need(call["config"] == json!({}), "CONFIG_TYPE")?;
    } else {
        let t = lookup_type(txt(&c["config"]["type"]), own, &host).ok_or("INTEGRITY")?;
        check_value(&t["shape"], &call["config"]).map_err(|_| "CONFIG_TYPE".to_owned())?;
    }
    if c["state"]["bytes"] == 0 {
        need(call["prior_state"].is_null(), "STATE_UNSUPPORTED")?;
    } else {
        need(
            call["prior_state"].to_string().len() as u64
                <= c["state"]["bytes"].as_u64().unwrap_or(0),
            "STATE_LIMIT",
        )?;
    }
    let inputs = call["inputs"].as_object().ok_or("INPUT_TYPE")?;
    let ports = arr(&c["inputs"]);
    for k in inputs.keys() {
        need(ports.iter().any(|p| p["port"] == *k), "UNDECLARED_PORT")?;
    }
    let mut missing = vec![];
    for p in ports {
        let t = lookup_type(txt(&p["type"]), own, &host).ok_or("INTEGRITY")?;
        match inputs.get(txt(&p["port"])) {
            None | Some(Value::Null)
                if port_required(p)
                    && !(p["nullable"] == true && inputs.contains_key(txt(&p["port"]))) =>
            {
                missing.push(txt(&p["port"]).to_owned());
            }
            None => {}
            Some(v) => port_value(p, t, v).map_err(|_| "INPUT_TYPE".to_owned())?,
        }
    }
    Ok(if missing.is_empty() {
        CallCheck::Ready
    } else {
        CallCheck::Missing(missing)
    })
}
fn port_value(p: &Value, t: &Value, v: &Value) -> Result<(), String> {
    if v.is_null() {
        return if p["nullable"] == true || p["cardinality"] == "optional" || !port_required(p) {
            Ok(())
        } else {
            Err("/".into())
        };
    }
    if p["cardinality"] == "many" {
        let a = v.as_array().ok_or("/")?;
        if a.len() > 1000 {
            return Err("/".into());
        }
        return a.iter().try_for_each(|x| check_value(&t["shape"], x));
    }
    check_value(&t["shape"], v)
}

pub fn incomplete(missing: &[String]) -> Value {
    json!({"schema":RESULT,"status":"incomplete","outputs":{},
        "reasons":[{"code":"missing-required-input","message":HOST_REASON_TEXT[0].1}],
        "unknowns":missing.iter().map(|p| json!({"fact":p,"why":"required input is missing"})).collect::<Vec<_>>(),
        "state":null,"intents":[]})
}

/// Validate a module's or evaluator's result against the capability.
pub fn check_result(c: &Value, own: &BTreeMap<String, Value>, r: &Value) -> Res<()> {
    exact_fields(
        r,
        "schema status outputs reasons unknowns state intents",
        "",
    )
    .map_err(|_| "BAD_RESULT".to_owned())?;
    need(
        r["schema"] == RESULT && STATUSES.contains(&txt(&r["status"])),
        "BAD_RESULT",
    )?;
    need(
        r.to_string().len() as u64 <= c["limits"]["output_bytes"].as_u64().unwrap_or(0),
        "OUTPUT_LIMIT",
    )?;
    let outputs = r["outputs"].as_object().ok_or("BAD_RESULT")?;
    let ports = arr(&c["outputs"]);
    for k in outputs.keys() {
        need(ports.iter().any(|p| p["port"] == *k), "UNDECLARED_PORT")?;
    }
    let host = host_types();
    for p in ports {
        let t = lookup_type(txt(&p["type"]), own, &host).ok_or("INTEGRITY")?;
        match outputs.get(txt(&p["port"])) {
            Some(v) => {
                need(
                    !(v.is_null()
                        && r["status"] == "ok"
                        && output_required(p)
                        && p["nullable"] != true),
                    "OUTPUT_TYPE",
                )?;
                port_value(p, t, v).map_err(|_| "OUTPUT_TYPE".to_owned())?
            }
            None => need(r["status"] != "ok" || !output_required(p), "OUTPUT_MISSING")?,
        }
    }
    let reasons = r["reasons"].as_array().ok_or("BAD_RESULT")?;
    need(reasons.len() <= 32, "OUTPUT_LIMIT")?;
    for x in reasons {
        exact_fields(x, "code message", "evidence").map_err(|_| "BAD_RESULT".to_owned())?;
        need(
            arr(&c["reasons"]).contains(&x["code"]) || HOST_REASONS.contains(&txt(&x["code"])),
            "UNDECLARED_REASON",
        )?;
        need(plain(txt(&x["message"]), 500), "BAD_RESULT")?;
        need(
            x.get("evidence").is_none_or(|e| {
                e.as_array().is_some_and(|a| {
                    a.len() <= 64 && a.iter().all(|i| i.as_str().is_some_and(ident))
                })
            }),
            "BAD_RESULT",
        )?;
    }
    let unknowns = r["unknowns"].as_array().ok_or("BAD_RESULT")?;
    need(unknowns.len() <= 32, "OUTPUT_LIMIT")?;
    for u in unknowns {
        exact_fields(u, "fact why", "resolve").map_err(|_| "BAD_RESULT".to_owned())?;
        need(
            plain(txt(&u["fact"]), 200) && plain(txt(&u["why"]), 300),
            "BAD_RESULT",
        )?;
        need(
            u.get("resolve")
                .is_none_or(|r| plain(txt(r), 300) && !txt(r).is_empty()),
            "BAD_RESULT",
        )?;
    }
    // Missing evidence is never a silent NO: incomplete and review name what is unknown.
    need(
        !matches!(txt(&r["status"]), "incomplete" | "review") || !unknowns.is_empty(),
        "BAD_RESULT",
    )?;
    if c["state"]["bytes"] == 0 {
        need(r["state"].is_null(), "STATE_UNSUPPORTED")?;
    } else {
        need(
            r["state"].to_string().len() as u64 <= c["state"]["bytes"].as_u64().unwrap_or(0),
            "STATE_LIMIT",
        )?;
    }
    need(r["intents"] == json!([]), "EFFECTS_UNSUPPORTED")
}

// ---------- protocol 2 frame ----------

/// The one protocol-2 request frame.
pub fn frame_call(
    package: &str,
    executable: &str,
    c: &Value,
    data: &Value,
    invocation: &str,
    call: &Value,
) -> Value {
    json!({"schema":FRAME,"type":"node-call","invocation_id":invocation,"manifest_hash":package,"executable_hash":executable,
        "input_hash":digest(call),"limits":c["limits"],"data":data,"call":call})
}
/// Check a response frame's echo fields and return the inner result. A
/// module's own `error` frame is `MODULE_FAILED`; any malformed frame is `BAD_FRAME`.
pub fn frame_result(sent: &Value, got: &Value) -> Res<Value> {
    need(
        got["schema"] == FRAME
            && got["invocation_id"] == sent["invocation_id"]
            && got["manifest_hash"] == sent["manifest_hash"]
            && got["input_hash"] == sent["input_hash"],
        "BAD_FRAME",
    )?;
    match txt(&got["type"]) {
        "node-result" => {
            exact_fields(
                got,
                "schema type invocation_id manifest_hash input_hash result",
                "",
            )
            .map_err(|_| "BAD_FRAME".to_owned())?;
            Ok(got["result"].clone())
        }
        "error" => {
            exact_fields(
                got,
                "schema type invocation_id manifest_hash input_hash code path detail",
                "",
            )
            .map_err(|_| "BAD_FRAME".to_owned())?;
            fail("MODULE_FAILED")
        }
        _ => fail("BAD_FRAME"),
    }
}
pub fn encode_frame(v: &Value) -> Vec<u8> {
    let body = v.to_string().into_bytes();
    let mut out = (body.len() as u32).to_be_bytes().to_vec();
    out.extend(body);
    out
}
/// Decode exactly one canonical frame from `bytes` with nothing after it.
pub fn decode_frame(bytes: &[u8], limit: usize) -> Res<Value> {
    need(bytes.len() >= 4, "BAD_FRAME")?;
    let n = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    need(n <= limit, "OUTPUT_LIMIT")?;
    need(n >= 2 && bytes.len() == 4 + n, "BAD_FRAME")?;
    decode_result(&bytes[4..])
}
/// Decode one canonical JSON document that a module wrote.
pub fn decode_result(bytes: &[u8]) -> Res<Value> {
    let v: Value = serde_json::from_slice(bytes).map_err(|_| "BAD_FRAME")?;
    need(v.to_string().as_bytes() == bytes, "BAD_FRAME")?;
    Ok(v)
}

// ---------- declarative rules ----------

pub fn check_rules(doc: &Value, c: &Value) -> Res<()> {
    let bad = |_| "INVALID_RULES".to_owned();
    exact_fields(doc, "schema rules otherwise", "").map_err(bad)?;
    need(doc["schema"] == RULES, "INVALID_RULES")?;
    let rules = doc["rules"].as_array().ok_or("INVALID_RULES")?;
    need(rules.len() <= 256, "INVALID_RULES")?;
    let mut ids = BTreeSet::new();
    let inputs: BTreeSet<&str> = arr(&c["inputs"]).iter().map(|p| txt(&p["port"])).collect();
    let outputs: BTreeSet<&str> = arr(&c["outputs"]).iter().map(|p| txt(&p["port"])).collect();
    let outcome = |r: &Value| -> Res<()> {
        need(STATUSES.contains(&txt(&r["status"])), "INVALID_RULES")?;
        let o = r["outputs"].as_object().ok_or("INVALID_RULES")?;
        need(
            o.keys().all(|k| outputs.contains(k.as_str())),
            "INVALID_RULES",
        )?;
        refs_ok(&r["outputs"], &inputs)?;
        for x in arr(&r["reasons"]) {
            exact_fields(x, "code message", "evidence").map_err(bad)?;
            need(
                arr(&c["reasons"]).contains(&x["code"]) && plain(txt(&x["message"]), 500),
                "INVALID_RULES",
            )?;
            refs_ok(&x["evidence"], &inputs)?;
        }
        need(
            r["reasons"].is_array() && arr(&r["reasons"]).len() <= 32,
            "INVALID_RULES",
        )?;
        for u in arr(&r["unknowns"]) {
            exact_fields(u, "fact why", "resolve").map_err(bad)?;
        }
        need(
            !matches!(txt(&r["status"]), "incomplete" | "review")
                || !arr(&r["unknowns"]).is_empty(),
            "INVALID_RULES",
        )?;
        Ok(())
    };
    for r in rules {
        exact_fields(r, "id when status outputs reasons", "unknowns").map_err(bad)?;
        need(
            token(txt(&r["id"]), 64) && ids.insert(txt(&r["id"])),
            "INVALID_RULES",
        )?;
        let when = r["when"].as_array().ok_or("INVALID_RULES")?;
        need(!when.is_empty() && when.len() <= 16, "INVALID_RULES")?;
        for w in when {
            let op = txt(&w["op"]);
            if matches!(op, "present" | "absent") {
                exact_fields(w, "left op", "").map_err(bad)?;
            } else {
                exact_fields(w, "left op right", "").map_err(bad)?;
                need(
                    matches!(op, "eq" | "ne" | "lt" | "le" | "gt" | "ge" | "in"),
                    "INVALID_RULES",
                )?;
                need(op != "in" || w["right"].is_array(), "INVALID_RULES")?;
            }
            refs_ok(&w["left"], &inputs)?;
            refs_ok(&w["right"], &inputs)?;
        }
        outcome(r)?;
    }
    exact_fields(&doc["otherwise"], "status outputs reasons", "unknowns").map_err(bad)?;
    outcome(&doc["otherwise"])
}
fn path_of(s: &str) -> Option<Vec<&str>> {
    let rest = s.strip_prefix("$.")?;
    let p: Vec<&str> = rest.split('.').collect();
    (p.len() <= 16 && p.iter().all(|x| !x.is_empty())).then_some(p)
}
fn refs_ok(v: &Value, inputs: &BTreeSet<&str>) -> Res<()> {
    match v {
        Value::String(s) if s.starts_with("$.") => {
            let p = path_of(s).ok_or("INVALID_RULES")?;
            let ok = match p[0] {
                "inputs" => p.len() >= 2 && inputs.contains(p[1]),
                "config" => true,
                "cutoff" | "logical_at" | "effective_at" | "sequence" | "node" => p.len() == 1,
                "absent" => p.len() <= 2,
                _ => false,
            };
            need(ok, "INVALID_RULES")
        }
        Value::Array(a) => a.iter().try_for_each(|x| refs_ok(x, inputs)),
        Value::Object(o) => o.values().try_for_each(|x| refs_ok(x, inputs)),
        _ => Ok(()),
    }
}
fn resolve<'a>(call: &'a Value, s: &str) -> Option<&'a Value> {
    let mut at = call;
    for seg in path_of(s)? {
        at = match at {
            Value::Object(o) => o.get(seg)?,
            Value::Array(a) => a.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(at)
}
fn render(v: &Value, call: &Value) -> Res<Value> {
    Ok(match v {
        Value::String(s) if s.starts_with("$.") => {
            resolve(call, s).cloned().ok_or("RULE_REFERENCE")?
        }
        Value::String(s) if s.starts_with("$$") => Value::String(s[1..].to_owned()),
        Value::Array(a) => Value::Array(a.iter().map(|x| render(x, call)).collect::<Res<_>>()?),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| Ok((k.clone(), render(x, call)?)))
                .collect::<Res<_>>()?,
        ),
        other => other.clone(),
    })
}
fn operand<'a>(v: &'a Value, call: &'a Value) -> Option<std::borrow::Cow<'a, Value>> {
    match v {
        Value::String(s) if s.starts_with("$.") => resolve(call, s).map(std::borrow::Cow::Borrowed),
        Value::String(s) if s.starts_with("$$") => {
            Some(std::borrow::Cow::Owned(Value::String(s[1..].to_owned())))
        }
        other => Some(std::borrow::Cow::Borrowed(other)),
    }
}
fn holds(w: &Value, call: &Value) -> bool {
    let left = operand(&w["left"], call);
    let op = txt(&w["op"]);
    match op {
        "present" => return left.is_some_and(|l| !l.is_null()),
        "absent" => return left.is_none_or(|l| l.is_null()),
        _ => {}
    }
    let (Some(l), Some(r)) = (left, operand(&w["right"], call)) else {
        return false;
    };
    if op == "in" {
        return arr(&r).contains(&l);
    }
    let ord = match (&*l, &*r) {
        (Value::Number(a), Value::Number(b)) => match (a.as_i64(), b.as_i64()) {
            (Some(x), Some(y)) => x.cmp(&y),
            _ => return false,
        },
        (Value::String(a), Value::String(b)) => a.as_bytes().cmp(b.as_bytes()),
        (Value::Bool(a), Value::Bool(b)) if matches!(op, "eq" | "ne") => a.cmp(b),
        (Value::Null, Value::Null) if matches!(op, "eq" | "ne") => std::cmp::Ordering::Equal,
        (a @ Value::Array(_), b @ Value::Array(_))
        | (a @ Value::Object(_), b @ Value::Object(_))
            if matches!(op, "eq" | "ne") =>
        {
            return (a == b) == (op == "eq");
        }
        // Different JSON types never satisfy any comparison.
        _ => return false,
    };
    use std::cmp::Ordering::*;
    match op {
        "eq" => ord == Equal,
        "ne" => ord != Equal,
        "lt" => ord == Less,
        "le" => ord != Greater,
        "gt" => ord == Greater,
        "ge" => ord != Less,
        _ => false,
    }
}
/// Evaluate a checked `bc.rules/1` pack. First matching rule wins.
pub fn eval_rules(doc: &Value, call: &Value) -> Res<Value> {
    // `$.effective_at` is the one time to answer for, the cutoff when the
    // call has one, otherwise `logical_at`. Team runs in once, observe, watch
    // and shadow mode have no cutoff.
    let mut view = call.clone();
    if view.is_object() {
        view["effective_at"] = match &call["cutoff"] {
            Value::Null => call["logical_at"].clone(),
            c => c.clone(),
        };
    }
    let call = &view;
    let chosen = arr(&doc["rules"])
        .iter()
        .find(|r| arr(&r["when"]).iter().all(|w| holds(w, call)))
        .unwrap_or(&doc["otherwise"]);
    let mut reasons = vec![];
    for x in arr(&chosen["reasons"]) {
        let mut out = json!({"code":x["code"],"message":x["message"]});
        if let Some(e) = x.get("evidence") {
            out["evidence"] = render(e, call)?;
        }
        reasons.push(out);
    }
    Ok(
        json!({"schema":RESULT,"status":chosen["status"],"outputs":render(&chosen["outputs"], call)?,
        "reasons":reasons,"unknowns":chosen.get("unknowns").cloned().unwrap_or(json!([])),"state":null,"intents":[]}),
    )
}

// ---------- test packs ----------

/// Validate a test pack against the manifest. Returns (golden, negative) counts.
pub fn check_cases(doc: &Value, m: &Value, own: &BTreeMap<String, Value>) -> Res<(u64, u64)> {
    let bad = |_| "CHECKS_REQUIRED".to_owned();
    exact_fields(doc, "schema capability cases", "").map_err(bad)?;
    need(
        doc["schema"] == CASES && capability(m, txt(&doc["capability"])).is_some(),
        "CHECKS_REQUIRED",
    )?;
    let cases = doc["cases"].as_array().ok_or("CHECKS_REQUIRED")?;
    need(
        (1..=64).contains(&cases.len()) && doc.to_string().len() <= 256 * 1024,
        "CHECKS_REQUIRED",
    )?;
    let mut ids = BTreeSet::new();
    let (mut golden, mut negative) = (0, 0);
    for k in cases {
        exact_fields(k, "id kind call expect", "capability").map_err(bad)?;
        need(
            token(txt(&k["id"]), 64) && ids.insert(txt(&k["id"])),
            "CHECKS_REQUIRED",
        )?;
        let cap = capability(
            m,
            k.get("capability")
                .map(txt)
                .unwrap_or(txt(&doc["capability"])),
        )
        .ok_or("CHECKS_REQUIRED")?;
        // The host fills config defaults before it checks a call, so a
        // case may leave a defaulted field out.
        let call = with_config_defaults(cap, own, &complete_call(cap, &k["call"]).map_err(bad)?);
        let e = &k["expect"];
        match txt(&k["kind"]) {
            "golden" => {
                golden += 1;
                exact_fields(e, "status outputs reasons", "unknowns").map_err(bad)?;
                need(
                    match check_call(cap, own, &call) {
                        Ok(CallCheck::Ready) => true,
                        Ok(CallCheck::Missing(_)) => e["status"] == "incomplete",
                        Err(_) => false,
                    },
                    "CHECKS_REQUIRED",
                )?;
                let r = json!({"schema":RESULT,"status":e["status"],"outputs":e["outputs"],
                    "reasons":arr(&e["reasons"]).iter().map(|c| json!({"code":c,"message":"expected"})).collect::<Vec<_>>(),
                    "unknowns":e.get("unknowns").cloned().unwrap_or(json!([])),"state":null,"intents":[]});
                check_result(cap, own, &r).map_err(bad)?;
            }
            "negative" => {
                negative += 1;
                if let Some(code) = e.get("refused_by_host") {
                    exact_fields(e, "refused_by_host", "").map_err(bad)?;
                    need(
                        token(&txt(code).to_ascii_lowercase().replace('_', "-"), 64),
                        "CHECKS_REQUIRED",
                    )?;
                } else {
                    exact_fields(e, "status reasons", "outputs unknowns").map_err(bad)?;
                    need(
                        e["status"] != "ok" && STATUSES.contains(&txt(&e["status"])),
                        "CHECKS_REQUIRED",
                    )?;
                }
            }
            _ => return fail("CHECKS_REQUIRED"),
        }
    }
    Ok((golden, negative))
}

/// Compare one case's outcome. `Ok(result)` is a validated result,
/// `Err(code)` is a host refusal. Returns a failure description or None.
pub fn case_failure(case: &Value, outcome: &Result<Value, String>) -> Option<String> {
    let e = &case["expect"];
    match (outcome, e.get("refused_by_host")) {
        (Err(code), Some(want)) if want == code => None,
        (Err(code), Some(want)) => Some(format!("expected host refusal {want}, got {code}")),
        (Err(code), None) => Some(format!("host refused with {code}")),
        (Ok(_), Some(want)) => Some(format!("expected host refusal {want}, the call ran")),
        (Ok(r), None) => {
            let codes: Vec<&Value> = arr(&r["reasons"]).iter().map(|x| &x["code"]).collect();
            let want: Vec<&Value> = arr(&e["reasons"]).iter().collect();
            if r["status"] != e["status"] {
                Some(format!("status {} expected {}", r["status"], e["status"]))
            } else if e.get("outputs").is_some() && r["outputs"] != e["outputs"] {
                Some(format!(
                    "outputs {} expected {}",
                    r["outputs"], e["outputs"]
                ))
            } else if codes != want {
                Some(format!("reasons {codes:?} expected {want:?}"))
            } else if e.get("unknowns").is_some() && r["unknowns"] != e["unknowns"] {
                Some(format!(
                    "unknowns {} expected {}",
                    r["unknowns"], e["unknowns"]
                ))
            } else {
                None
            }
        }
    }
}

/// Run a data capability fully in process (native host and browser alike).
pub fn run_data(m: &Value, files: &Files, cap: &Value, call: &Value) -> Res<Value> {
    let own = declared_types(m);
    match check_call(cap, &own, call)? {
        CallCheck::Missing(p) => return Ok(incomplete(&p)),
        CallCheck::Ready => {}
    }
    let doc = part_json(m, files, txt(&cap["execution"]["part"]))?;
    let r = eval_rules(&doc, call)?;
    check_result(cap, &own, &r)?;
    Ok(r)
}

#[cfg(test)]
mod tests {
    #[test]
    fn config_fields_carry_defaults_and_descriptions_and_the_host_fills_them() {
        use super::*;
        let t = json!({"schema":TYPE_SCHEMA,"id":"p.type/policy-1","shape":{"kind":"object","fields":{
            "min_shift_minutes":{"kind":"integer","min":0,"max":1440,"default":15,"description":"Smallest deadline shift that counts as a change."},
            "kinds":{"kind":"array","items":{"kind":"string","max":40},"optional":true}}}});
        check_type_schema(&t, "p").unwrap();
        let mut bad = t.clone();
        bad["shape"]["fields"]["min_shift_minutes"]["default"] = json!(9999);
        assert_eq!(
            check_type_schema(&bad, "p"),
            Err("INVALID_TYPE".into()),
            "a default must fit its own shape"
        );
        let own = BTreeMap::from([("p.type/policy-1".to_owned(), t)]);
        let c = json!({"config":{"type":"p.type/policy-1"}});
        let f = config_fields(&c, &own);
        assert_eq!(f[1]["field"], "min_shift_minutes");
        assert_eq!(
            (f[1]["default"].clone(), f[1]["has_default"].clone()),
            (json!(15), json!(true))
        );
        assert_eq!(
            f[1]["description"],
            "Smallest deadline shift that counts as a change."
        );
        let filled = with_config_defaults(&c, &own, &json!({"config":{}}));
        assert_eq!(filled["config"], json!({"min_shift_minutes":15}));
        let kept = with_config_defaults(&c, &own, &json!({"config":{"min_shift_minutes":0}}));
        assert_eq!(
            kept["config"]["min_shift_minutes"], 0,
            "an explicit value is never replaced"
        );
    }
    #[test]
    fn unknowns_take_fact_why_and_an_optional_resolve_only() {
        use super::*;
        let c = json!({"outputs":[],"reasons":["r"],"limits":{"output_bytes":4096},"state":{"bytes":0}});
        let r = |u: Value| json!({"schema":RESULT,"status":"review","outputs":{},"reasons":[],"unknowns":[u],"state":null,"intents":[]});
        let own = BTreeMap::new();
        check_result(&c, &own, &r(json!({"fact":"a.b","why":"not filed yet"}))).unwrap();
        check_result(&c, &own, &r(json!({"fact":"a.b","why":"not filed yet","resolve":"the filing after the hearing"}))).unwrap();
        assert_eq!(
            check_result(&c, &own, &r(json!({"fact":"a.b","why":"x","needed":"y"}))),
            Err("BAD_RESULT".into())
        );
        assert_eq!(
            check_result(&c, &own, &r(json!({"fact":"a.b","why":"x","resolve":""}))),
            Err("BAD_RESULT".into())
        );
    }
    #[test]
    fn prerelease_versions_order_before_their_release() {
        use super::*;
        let order = [
            "0.1.0-rc.5",
            "0.1.0-rc.6",
            "0.1.0-rc.10",
            "0.1.0",
            "0.1.1-alpha",
            "0.1.1-alpha.1",
            "0.1.1-beta",
            "0.1.1",
            "1.0.0",
        ];
        for w in order.windows(2) {
            assert!(
                ver(w[0]).unwrap() < ver(w[1]).unwrap(),
                "{} < {}",
                w[0],
                w[1]
            );
        }
        for bad in [
            "1.0",
            "01.0.0",
            "1.0.0-",
            "1.0.0-01",
            "1.0.0+b",
            "1.0.0-a..b",
        ] {
            assert!(ver(bad).is_none(), "{bad}");
        }
        let r = json!({"min":"0.1.0-rc.5","max":"1.0.0"});
        assert!(
            in_range("0.1.0-rc.6", &r)
                && in_range("0.1.0", &r)
                && !in_range("0.1.0-rc.4", &r)
                && !in_range("1.0.0", &r)
        );
    }
    use super::*;
    #[test]
    fn base64_round_trip_and_canonical() {
        for n in 0..70usize {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 % 256) as u8).collect();
            assert_eq!(b64_decode(&b64_encode(&data)).unwrap(), data);
        }
        assert!(b64_decode("QQ").is_err());
        assert!(b64_decode("QR==").is_err(), "non-canonical trailing bits");
        assert!(b64_decode("Q===").is_err());
        assert!(b64_decode("QQ==QQ==").is_err());
    }
    #[test]
    fn types_reject_unknown_fields_and_bad_values() {
        let s = json!({"kind":"object","fields":{"at":{"kind":"time"},"n":{"kind":"integer","min":0,"max":5,"nullable":true}}});
        check_shape(&s, 0).unwrap();
        check_value(&s, &json!({"at":"2026-10-01T16:00:00.000000Z","n":null})).unwrap();
        assert_eq!(
            check_value(&s, &json!({"at":"16:00","n":1})),
            Err("/at".into())
        );
        assert_eq!(
            check_value(&s, &json!({"at":"2026-10-01T16:00:00.000000Z","n":6})),
            Err("/n".into())
        );
        assert_eq!(
            check_value(&s, &json!({"at":"2026-10-01T16:00:00.000000Z","n":1,"x":1})),
            Err("/x".into())
        );
        assert!(check_shape(&json!({"kind":"object","fields":{},"extra":1}), 0).is_err());
        assert!(check_shape(&json!({"kind":"float"}), 0).is_err());
    }
    #[test]
    fn rules_compare_like_types_only_and_missing_is_not_negative() {
        let call = json!({"inputs":{"a":{"t":"2026-10-01T16:00:00.000000Z","n":3}},"cutoff":"2026-10-01T14:00:00.000000Z"});
        let w = |l: Value, op: &str, r: Value| holds(&json!({"left":l,"op":op,"right":r}), &call);
        assert!(w(json!("$.inputs.a.t"), "gt", json!("$.cutoff")));
        assert!(w(json!("$.inputs.a.n"), "ge", json!(3)));
        assert!(!w(json!("$.inputs.a.n"), "eq", json!("3")));
        assert!(
            !w(json!("$.inputs.a.missing"), "ne", json!(1)),
            "missing never satisfies a comparison"
        );
        assert!(holds(
            &json!({"left":"$.inputs.a.missing","op":"absent"}),
            &call
        ));
        assert!(
            w(json!("$$.literal"), "in", json!(["$.literal"])),
            "$$ escapes a literal dollar string"
        );
        assert!(w(json!("$.inputs.a.n"), "in", json!([1, 3])));
    }
    #[test]
    fn the_sink_summary_is_a_closed_host_type() {
        let t = &host_types()["bc.type/summary-1"];
        let shape = &t["shape"];
        check_shape(shape, 0).unwrap();
        check_value(shape, &json!({"text":"Quorum missed twice."})).unwrap();
        check_value(
            shape,
            &json!({"text":"Quorum missed twice.","key":"quorum-2026-11-05"}),
        )
        .unwrap();
        for bad in [
            json!({"text":""}),
            json!({"text":"x".repeat(4097)}),
            json!({"text":"x","key":"a:b"}),
            json!({"text":"x","level":"high"}),
            json!({"key":"k"}),
        ] {
            assert!(check_value(shape, &bad).is_err(), "{bad}");
        }
        // A string may now state a minimum length, never above its maximum.
        check_shape(&json!({"kind":"string","min":2,"max":3}), 0).unwrap();
        assert!(check_shape(&json!({"kind":"string","min":4,"max":3}), 0).is_err());
        assert!(
            check_shape(&json!({"kind":"string","min":2000}), 0).is_err(),
            "the default maximum is 1024"
        );
    }
    #[test]
    fn rules_answer_for_the_effective_time_without_a_cutoff() {
        let doc = json!({"schema":"bc.rules/1","rules":[{"id":"late","when":[{"left":"$.inputs.a.t","op":"gt","right":"$.effective_at"}],
            "status":"incomplete","outputs":{},"reasons":[{"code":"late","message":"After the time asked about."}],
            "unknowns":[{"fact":"a.t","why":"taken after the time asked about","resolve":"an earlier reading"}]}],
            "otherwise":{"status":"ok","outputs":{"at":"$.effective_at"},"reasons":[{"code":"known","message":"Known then."}]}});
        let inputs = BTreeSet::from(["a"]);
        refs_ok(&doc["rules"], &inputs).unwrap();
        let call = |cutoff: Value| json!({"inputs":{"a":{"t":"2026-10-01T13:00:00.000000Z"}},"cutoff":cutoff,"logical_at":"2026-10-01T14:00:00.000000Z"});
        let r = eval_rules(&doc, &call(Value::Null)).unwrap();
        assert_eq!(
            (r["status"].clone(), r["outputs"]["at"].clone()),
            (json!("ok"), json!("2026-10-01T14:00:00.000000Z"))
        );
        let r = eval_rules(&doc, &call(json!("2026-10-01T12:00:00.000000Z"))).unwrap();
        assert_eq!(r["status"], "incomplete");
        assert_eq!(r["unknowns"][0]["resolve"], "an earlier reading");
    }
}
