//! Independent integration fixture for signed local Linux component tests.
//! Only synthetic manifests and ephemeral local test keys are created here.
//! No signer, key or owner privilege is ever provided to a transport.
use super::{fs, scoped};
use botcore::{digest, hash, now, registry::parse};
use serde_json::{Value as V, json};
use std::{collections::BTreeMap as Map, path::Path};
const TARGET: &str = "x86_64-unknown-linux-gnu";
const PURPOSE: &str = "bc.component/1.release";
const CATALOG: &[u8] = include_bytes!("../../src/components/catalog.json");
const FIXTURES: &[u8] = include_bytes!("../../src/components/fixtures.json");
fn catalog() -> V {
    parse(CATALOG).expect("compiled catalog")
}
fn fixtures() -> V {
    parse(FIXTURES).expect("compiled fixtures")
}
fn caps(version: &str) -> V {
    let c = catalog();
    let port = |k: &str| {
        let p = &c[k];
        json!({"name":p["port"],"schema":{"name":p["schema"],"hash":digest(p)},"cardinality":"one","unit":"none","clock":"known","classification":"fictional","purpose":"review"})
    };
    let mut reasons = c["reasons"].clone();
    if version == "1.1.0" {
        reasons
            .as_array_mut()
            .unwrap()
            .push(json!("alias-ambiguous"))
    }
    json!([{"name":"source-change","type":"decision","version":"1.0.0","inputs":[port("input")],"outputs":[port("output")],"config":{"name":"source-config/1","hash":digest(&c["config"])},"deterministic":true,"replay":"pure","reasons":reasons}])
}
fn permissions() -> V {
    json!([{"action":"read","resource":"paired-dossier"},{"action":"propose","resource":"local-review"}])
}
const TIME: &str = "2026-01-01T00:06:00.000000Z";
fn fixture_revision(name: &str) -> V {
    let (source, status) = match name {
        "R1" | "R2" => (json!("HarborOffice"), "complete"),
        "R3" | "R4" => (json!("FestivalOffice"), "complete"),
        "stale" => (json!("HarborOffice"), "stale"),
        "withdrawn" => (V::Null, "withdrawn"),
        _ => (V::Null, "ambiguous"),
    };
    json!({"revision_id":name,"contract_id":"F7","source_id":source,"status":status,"received_at":TIME,"eligible_at":TIME,"terms_hash":hash(name.as_bytes()),"evidence_id":format!("ev-{name}"),"mapping_revision":"M1"})
}
fn pair(f: &V) -> V {
    let mut baseline = if let Some(b) = f["baseline"].as_str() {
        fixture_revision(b)
    } else {
        V::Null
    };
    if !baseline.is_null() {
        baseline["approval_id"] = json!("reviewed")
    }
    let mut current = if let Some(c) = f["current"].as_str() {
        fixture_revision(c)
    } else {
        V::Null
    };
    if f["alias_conflict"] == true {
        current["alias_conflict"] = json!(true);
    }
    let mut d = json!({"contract_id":"F7","baseline":baseline,"current":current,"comparisons":[{"comparison_id":"P8","contract_id":"F7","mapping_revision":"M1"},{"comparison_id":"P7","contract_id":"F7","mapping_revision":"M1"}]});
    if f["id"] == "RS08" {
        d["comparisons"][1] =
            json!({"comparison_id":"P9","contract_id":"Other","mapping_revision":"M2"});
    }
    d
}
fn checks(version: &str) -> V {
    let fs = fixtures();
    let mut checks = vec![];
    for f in fs.as_array().unwrap() {
        if f.get("since").is_some_and(|x| x != version) {
            continue;
        }
        checks.push(json!({"id":f["id"],"input":digest(&pair(f)),"expected":digest(f)}));
    }
    json!(checks)
}
use ed25519_dalek::SigningKey;
use std::{
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
};
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn bins() -> PathBuf {
    PathBuf::from(
        std::env::var_os("BC_MODULE_FIXTURES").expect("Set path to reviewed Rust test binaries"),
    )
}
fn files(alias: &str) -> Map<&'static str, (&'static str, Vec<u8>)> {
    let bytes = fs::read(bins().join(alias)).unwrap();
    let pins = std::env::var("BC_MODULE_HASHES").expect("Explicit digest pins required");
    let pin = format!("{alias}={}", hash(&bytes));
    assert!(pins.split(',').any(|s| s == pin), "No approval for {pin}");
    let source = if alias.starts_with('v') {
        include_bytes!("../../src/components/external/main.rs").as_slice()
    } else {
        include_bytes!("../../src/components/external/fault.rs").as_slice()
    };
    Map::from([
        ("source-watch", ("executable", bytes)),
        ("main.rs", ("source", source.to_vec())),
        (
            "author.rs",
            (
                "source",
                include_bytes!("../../src/components/author.rs").to_vec(),
            ),
        ),
        (
            "dependencies",
            (
                "dependencies",
                fs::read(bins().join("dependencies")).unwrap(),
            ),
        ),
        (
            "toolchain",
            ("toolchain", fs::read(bins().join("toolchain")).unwrap()),
        ),
        (
            "build",
            (
                "build",
                json!({"edition":"2024","rustc":"1.91.1","profile":alias,"serde_json":"1.0.145"})
                    .to_string()
                    .into_bytes(),
            ),
        ),
        (
            "terms",
            (
                "license",
                b"Local synthetic test only. No grant of distribution rights.".to_vec(),
            ),
        ),
    ])
}
fn save(path: &Path, v: &V) {
    fs::write(path, v.to_string()).unwrap()
}
fn package(root: &Path, alias: &str, s: &mut V) -> V {
    let mut src = files(alias);
    let dir = root.join("files").join(alias);
    fs::create_dir(&dir).unwrap();
    let tree_hash = digest(&json!(
        src.iter()
            .filter(|(_, v)| v.0 == "source")
            .map(|(n, (_, b))| json!({"name":n,"size":b.len(),"sha256":hash(b)}))
            .collect::<Vec<_>>()
    ));
    let version = if alias == "v11" { "1.1.0" } else { "1.0.0" };
    let entry = hash(&src["source-watch"].1);
    let deps = hash(&src["dependencies"].1);
    let compiler = hash(&src["toolchain"].1);
    let build = hash(&src["build"].1);
    let evidence = json!({"scope":"local synthetic test only. Owner-supplied test pins. Not release review.","language":"Rust","foreign":0,"native_algorithms":0,"entry":entry,"target":TARGET,"tree_hash":tree_hash,"dependencies":deps,"toolchain":compiler,"build":build});
    src.insert("audit", ("audit", evidence.to_string().into_bytes()));
    let audit = hash(&src["audit"].1);
    let mut inventory = vec![];
    for (name, (role, b)) in &src {
        let media = match *role {
            "source" => "text/rust",
            "executable" => "application/octet-stream",
            _ => "text/plain",
        };
        fs::write(dir.join(name), b).unwrap();
        inventory.push(json!({"name":name,"role":role,"sha256":hash(b),"size":b.len(),"media_type":media,"rights":"local-review"}));
    }
    let m = json!({"schema":"bc.component/1","publisher":"pier-research","id":"source-watch","version":version,
 "kind":"process","name":"Source watch","purpose":"Monitor the named authority in fictional dossiers.","excludes":["trading","network","publishing"],"support":"local",
 "core":{"min":"1.0.0","max":"2.0.0"},"protocol":1,"required_features":[],
 "provenance":{"source":"local","revision":alias,"author":"pier-research","tree_hash":tree_hash,"produced_at":now(),"build":build,"audit":audit},
 "license":{"expression":"LicenseRef-LocalReview","terms_hash":hash(&src["terms"].1)},"rights":"local-review",
 "files":inventory,"artifacts":[{"target":TARGET,"entry":"source-watch","sha256":entry,"size":src["source-watch"].1.len(),"toolchain":compiler,"dependencies":deps}],
 "capabilities":caps(version),"dependencies":[],"conflicts":[],"permissions":permissions(),"limits":catalog()["limits"],"checks":checks(version)});
    save(&dir.join("manifest.json"), &m);
    let key = root.join("keys").join(alias);
    let mut seed = [0; 32];
    fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut seed)
        .unwrap();
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&key)
        .unwrap()
        .write_all(&seed)
        .unwrap();
    let expiry = "2099-01-01T00:00:00.000000Z";
    let pin = json!({"tier":"local-test","publisher":m["publisher"],"purpose":PURPOSE,"manifest_hash":digest(&m),"expires":expiry,"audit":audit,"public_key":hex(&SigningKey::from_bytes(&seed).verifying_key().to_bytes()),"revoked":false});
    save(&root.join("trust").join(alias), &pin);
    botcore::kit::handle(
        "author.sign",
        &json!({"manifest":alias,"audit":audit,"signing_alias":alias,"purpose":"component"}),
        s,
        root,
    )
    .unwrap();
    fs::remove_file(key).unwrap();
    let consent = json!({"project":"P","publisher":m["publisher"],"manifest_hash":digest(&m),"artifact":entry,"target":TARGET,"permissions":permissions(),"isolation":"trusted-same-user","acknowledges_disk_access":true,"revoked":false,"rights":"local-review","expires":expiry});
    save(&root.join("approvals").join(digest(&m)), &consent);
    m
}
#[test]
#[ignore = "Requires reviewed v10 and v11 module binaries, their SHA-256 pins and the exact CLI digest"]
fn signed_component_lifecycle() {
    let host = fs::read(env!("CARGO_BIN_EXE_botcore")).unwrap();
    assert_eq!(
        std::env::var("BC_MODULE_CLI_HASH").expect("Supply reviewed CLI digest"),
        hash(&host)
    );
    scoped(
        "component.inspect component.verify component.test component.resolve component.add component.pin component.upgrade component.rollback component.disable component.remove snapshot.create record.get",
        |x, b| {
            let mut local = json!({"id":"P","actor":"owner"});
            for d in ["keys", "trust", "approvals"] {
                fs::create_dir_all(x.root.join(d)).unwrap();
            }
            let mut pin = V::Null;
            for (alias, n) in [("v10", 10), ("v11", 11)] {
                let m = package(&x.root, alias, &mut local);
                assert!(!x.root.join("keys").join(alias).exists());
                let inspection = b.call("component.inspect", json!({"source":alias}));
                assert_eq!(inspection["digest"], digest(&m));
                assert_eq!(inspection["availability"], true);
                let verified = b.call(
                    "component.verify",
                    json!({"component":alias,"target":TARGET}),
                );
                assert_eq!(verified["manifest_hash"], digest(&m));
                assert_eq!(verified["integrity"], "verified");
                let checked = b.call(
                    "component.test",
                    json!({"component":alias,"suite":"source-watch-v1","target":TARGET}),
                );
                assert_eq!(checked["passed"], n);
                assert_eq!(checked["failures"], json!([]));
                let report = b.call("record.get", json!({"record":checked["report"]}));
                assert_eq!(report["value"]["reviewer"], "reader");
                assert_eq!(
                    report["value"]["host"],
                    if b.direct {
                        hash(&fs::read(std::env::current_exe().unwrap()).unwrap())
                    } else {
                        std::env::var("BC_MODULE_CLI_HASH").unwrap()
                    }
                );
                let resolved=b.call("component.resolve",json!({"draft":{"component":alias,"digest_sink":true,"replace_pin":pin},"available":[alias]}));
                assert_eq!(
                    resolved["inline"][0]["value"]["entries"][0]["manifest_hash"],
                    digest(&m)
                );
                if alias == "v10" {
                    let active = b.call(
                        "component.add",
                        json!({"component":alias,"slot":"monitor","lock":resolved["lock"]}),
                    );
                    assert_eq!(active["revision"], "R2");
                    pin = verified["manifest_hash"].clone();
                    let frozen=b.call("component.pin",json!({"slot":"monitor","version":"1.0.0","digest":pin,"lock":active["lock"]}));
                    assert_eq!(frozen["revision"], "R3");
                } else {
                    let s = b.call("snapshot.create", json!({"purpose":"upgrade"}));
                    let next=b.call("component.upgrade",json!({"slot":"monitor","replacement":alias,"lock":resolved["lock"],"snapshot":s["snapshot"]}));
                    assert_eq!(next["revision"], "R4");
                }
            }
            let s = b.call("snapshot.create", json!({"purpose":"rollback"}));
            let reverted = b.call(
                "component.rollback",
                json!({"slot":"monitor","prior":"R2","snapshot":s["snapshot"]}),
            );
            assert_eq!(reverted["revision"], "R5");
            let restored = b.call("record.get", json!({"record":reverted["lock"]}));
            assert_eq!(restored["value"]["entries"][0]["manifest_hash"], pin);
            assert_eq!(
                b.call(
                    "component.disable",
                    json!({"slot":"digest","reason":"test narrowing"})
                )["revision"],
                "R6"
            );
            let s = b.call("snapshot.create", json!({"purpose":"remove"}));
            let removed = b.call(
                "component.remove",
                json!({"slot":"monitor","snapshot":s["snapshot"]}),
            );
            assert_eq!(removed["revision"], "R7");
            assert_eq!(
                removed["retained"],
                json!(["decisions", "receipts", "locks"])
            );
        },
    );
}
