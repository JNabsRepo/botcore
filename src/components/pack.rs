//! One-time local rehearsal signer for a reviewed Rust-only synthetic profile.
//! Reads a fixed inventory. Never installs, approves or runs the component.
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    os::unix::fs::DirBuilderExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const TARGET: &str = "x86_64-unknown-linux-gnu";
const PURPOSE: &str = "bc.component/1.release";

fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn digest(v: &V) -> String {
    hash(v.to_string().as_bytes())
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn stamp(seconds: u64) -> String {
    let z = seconds / 86400 + 719468;
    let era = z / 146097;
    let d = z % 146097;
    let y = (d - d / 1460 + d / 36524 - d / 146096) / 365;
    let day = d - (365 * y + y / 4 - y / 100);
    let p = (5 * day + 2) / 153;
    let m = if p < 10 { p + 3 } else { p - 9 };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.000000Z",
        era * 400 + y + u64::from(m <= 2),
        m,
        day - (153 * p + 2) / 5 + 1,
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}
fn read(stage: &Path, name: &str, limit: u64) -> Vec<u8> {
    let p = stage.join(name);
    let meta = p.symlink_metadata().expect("missing stage file");
    assert!(
        meta.is_file() && (1..=limit).contains(&meta.len()),
        "invalid {name}"
    );
    let mut b = vec![];
    fs::File::open(p)
        .unwrap()
        .take(limit + 1)
        .read_to_end(&mut b)
        .unwrap();
    assert_eq!(b.len() as u64, meta.len());
    b
}
// Each object field contributes exactly one colon outside a JSON string.
// A lossy duplicate-key parse would have fewer fields than the original.
fn document(raw: &[u8]) -> V {
    fn fields(v: &V) -> usize {
        match v {
            V::Object(m) => m.len() + m.values().map(fields).sum::<usize>(),
            V::Array(a) => a.iter().map(fields).sum(),
            V::Number(n) => {
                assert!(n.as_u64().is_some_and(|x| x < (1 << 53)));
                0
            }
            _ => 0,
        }
    }
    let v: V = serde_json::from_slice(raw).expect("invalid JSON");
    let (mut quoted, mut escaped, mut count) = (false, false, 0);
    for b in raw {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b':' if !quoted => count += 1,
            _ => {}
        }
    }
    assert_eq!(count, fields(&v), "duplicate key");
    v
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [stage, out, alias] = args.as_slice() else {
        panic!("pack STAGE OUT ALIAS")
    };
    assert!(
        (1..=96).contains(&alias.len())
            && alias
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || x == b'-')
            && !alias.starts_with('-')
            && !alias.ends_with('-'),
        "use an alphanumeric or hyphenated alias"
    );
    let stage = Path::new(stage);
    let out = Path::new(out);
    let p = document(&read(stage, "profile.json", 8192));
    let cases = document(&read(stage, "cases.json", 65536));
    assert!((1..=12).contains(&cases.as_array().unwrap().len()));
    assert!(p.as_object().unwrap().keys().all(|k| matches!(
        k.as_str(),
        "publisher"
            | "id"
            | "name"
            | "purpose"
            | "version"
            | "capability"
            | "capability_version"
            | "reasons"
            | "limits"
    )));
    assert!(p["capability"] != "source-change" && p["publisher"] != "host");
    let catalog = document(include_bytes!("catalog.json"));
    let mut limits = catalog["limits"].clone();
    if let Some(bounds) = p.get("limits") {
        for (k, v) in bounds.as_object().unwrap() {
            assert!(matches!(
                k.as_str(),
                "input_bytes" | "output_bytes" | "wall_ms"
            ));
            assert!((1..=limits[k].as_u64().unwrap()).contains(&v.as_u64().unwrap()));
            limits[k] = v.clone();
        }
    }
    let port = |k: &str| {
        let a = &catalog[k];
        json!({"name":a["port"],"schema":{"name":a["schema"],"hash":digest(a)},"cardinality":"one",
            "unit":"none","clock":"known","classification":"fictional","purpose":"review"})
    };
    let capability = json!({"name":p["capability"],"type":"decision","version":p["capability_version"],
        "inputs":[port("input")],"outputs":[port("output")],"config":{"name":"source-config/1","hash":digest(&catalog["config"])},
        "deterministic":true,"replay":"pure","reasons":p["reasons"]});
    let checks: Vec<_> = cases
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            json!({"id":v["id"],
        "input":digest(&json!([v["cutoff"],v["input"]])),"expected":digest(&v["expected"])})
        })
        .collect();
    let mut files = BTreeMap::from([
        ("author.rs", ("source", read(stage, "author.rs", 1 << 20))),
        ("main.rs", ("source", read(stage, "main.rs", 1 << 20))),
        ("node", ("executable", read(stage, "node", 48 << 20))),
        (
            "dependencies",
            ("dependencies", read(stage, "dependencies", 1 << 20)),
        ),
        (
            "toolchain",
            ("toolchain", read(stage, "toolchain", 1 << 20)),
        ),
        ("build", ("build", read(stage, "build", 1 << 20))),
        ("terms", ("license", read(stage, "terms", 1 << 20))),
        ("cases.json", ("cases", cases.to_string().into_bytes())),
    ]);
    let tree = digest(&json!(
        files
            .iter()
            .filter(|(_, v)| v.0 == "source")
            .map(|(n, (_, b))| json!({"name":n,"size":b.len(),"sha256":hash(b)}))
            .collect::<Vec<_>>()
    ));
    let entry = hash(&files["node"].1);
    let deps = hash(&files["dependencies"].1);
    let toolchain = hash(&files["toolchain"].1);
    let build = hash(&files["build"].1);
    let audit = json!({"scope":"local synthetic test only, author declares reviewed Rust closure",
        "language":"Rust","foreign":0,"native_algorithms":0,"entry":entry,"target":TARGET,
        "tree_hash":tree,"dependencies":deps,"toolchain":toolchain,"build":build});
    files.insert("audit", ("audit", audit.to_string().into_bytes()));
    let inventory:Vec<_>=files.iter().map(|(name,(role,b))|{
        let media=match *role {
            "source"=>"text/rust", "executable"=>"application/octet-stream",
            "cases"=>"application/json", _=>"text/plain",
        };
        json!({"name":name,"size":b.len(),"role":role,"sha256":hash(b),"rights":"local-review","media_type":media})
    }).collect();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let issued = stamp(now);
    let expires = stamp(now + 86400);
    let m = json!({"schema":"bc.component/1","publisher":p["publisher"],"id":p["id"],"version":p["version"],
        "kind":"process","name":p["name"],"purpose":p["purpose"],"excludes":["trading","network","publishing"],"support":"local",
        "core":{"min":"1.0.0","max":"2.0.0"},"protocol":1,"required_features":[],
        "provenance":{"source":"local","revision":alias,"tree_hash":tree,"author":p["publisher"],"produced_at":issued,
            "build":build,"audit":digest(&audit)},"license":{"expression":"LicenseRef-LocalReview","terms_hash":hash(&files["terms"].1)},
        "rights":"local-review","files":inventory,"artifacts":[{"target":TARGET,"entry":"node","sha256":entry,
            "size":files["node"].1.len(),"toolchain":toolchain,"dependencies":deps}],
        "capabilities":[capability],"dependencies":[],"conflicts":[],
        "permissions":[{"action":"read","resource":"paired-dossier"},{"action":"propose","resource":"local-review"}],
        "limits":limits,"checks":checks});
    let mut seed = [0; 32];
    fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut seed)
        .unwrap();
    let key = SigningKey::from_bytes(&seed);
    let pin = json!({"tier":"local-test","purpose":PURPOSE,"publisher":p["publisher"],
        "manifest_hash":digest(&m),"public_key":hex(&key.verifying_key().to_bytes()),
        "expires":expires,"audit":digest(&audit),"revoked":false});
    let mut signature = json!({"purpose":PURPOSE,"manifest_hash":digest(&m),"publisher":p["publisher"],
        "key_id":alias,"issued":issued,"expires":expires});
    signature["signature"] = json!(hex(&key.sign(signature.to_string().as_bytes()).to_bytes()));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(out)
        .expect("choose a new output directory");
    let dir = out.join(alias);
    fs::create_dir(&dir).unwrap();
    for (name, (_, bytes)) in files {
        fs::write(dir.join(name), bytes).unwrap();
    }
    fs::write(dir.join("manifest.json"), m.to_string()).unwrap();
    fs::write(dir.join("signature.json"), signature.to_string()).unwrap();
    fs::write(out.join("issuer.json"), pin.to_string()).unwrap();
    println!(
        "{}",
        json!({"alias":alias,"issued":issued,"expires":expires,"manifest":digest(&m),"artifact":entry,
        "issuer":digest(&pin),"scope":"local synthetic review only, owner approval required"})
    );
}
