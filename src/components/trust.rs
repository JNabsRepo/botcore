use super::*;
use ed25519_dalek::{Signature, VerifyingKey};
use std::{fs::File, io::Read};

pub(super) fn is_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
fn decode<const N: usize>(v: &V) -> R<[u8; N]> {
    let s = txt(v);
    require(
        s.len() == 2 * N
            && s.as_bytes()
                .chunks(64)
                .all(|c| std::str::from_utf8(c).is_ok_and(is_hash)),
        "INTEGRITY",
    )?;
    let mut b = [0; N];
    for (i, n) in b.iter_mut().enumerate() {
        *n = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| "INTEGRITY")?
    }
    Ok(b)
}
pub(super) fn read(dir: &Path, name: &str, limit: u64) -> R<Vec<u8>> {
    require(
        valid(name) && dir.symlink_metadata().is_ok_and(|m| m.is_dir()),
        "BINDING_REQUIRED",
    )?;
    let p = dir.join(name);
    let m = p.symlink_metadata().map_err(|_| "BINDING_REQUIRED")?;
    require(m.is_file() && m.len() <= limit, "INTEGRITY")?;
    let f = File::open(&p).map_err(|_| "BINDING_REQUIRED")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let checked = f.metadata().map_err(|_| "INTEGRITY")?;
        require(
            checked.nlink() == 1 && m.ino() == checked.ino() && m.dev() == checked.dev(),
            "INTEGRITY",
        )?;
    }
    let mut b = vec![];
    f.take(limit + 1)
        .read_to_end(&mut b)
        .map_err(|_| "STORE_UNAVAILABLE")?;
    require(b.len() as u64 == m.len(), "INTEGRITY")?;
    Ok(b)
}
pub(super) fn manifest(root: &Path, alias: &str) -> R {
    let files = root.join("files");
    require(
        valid(alias) && files.symlink_metadata().is_ok_and(|m| m.is_dir()),
        "BINDING_REQUIRED",
    )?;
    let v = parse(&read(&files.join(alias), "manifest.json", 1 << 20)?)?;
    require(v.is_object(), "MALFORMED")?;
    Ok(v)
}

pub(super) struct Checked {
    pub manifest: V,
    pub manifest_hash: String,
    pub attestation_hash: String,
    pub policy: String,
    pub binary: Vec<u8>,
    pub native: bool,
    pub alias: String,
}
fn verify_release(root: &Path, m: &V, mut a: V) -> R<String> {
    let sig = Signature::from_bytes(&decode::<64>(&a["signature"])?);
    a.as_object_mut().ok_or("MALFORMED")?.remove("signature");
    let key = id(&a["key_id"])?;
    let pin = parse(&read(&root.join("trust"), key, 4096)?)?;
    let issued = txt(&a["issued"]);
    let expiry = txt(&a["expires"]);
    let t = now();
    require(
        valid_time(issued)
            && valid_time(expiry)
            && issued <= t.as_str()
            && expiry > t.as_str()
            && a == json!({"purpose":PURPOSE,"manifest_hash":digest(m),"publisher":m["publisher"],"key_id":key,"issued":issued,"expires":pin["expires"]})
            && pin["revoked"] == false
            && pin["tier"] == "local-test"
            && pin["publisher"] == m["publisher"]
            && pin["purpose"] == PURPOSE
            && pin["audit"] == m["provenance"]["audit"]
            && pin["manifest_hash"] == digest(m),
        "TRUST_REQUIRED",
    )?;
    let vk =
        VerifyingKey::from_bytes(&decode::<32>(&pin["public_key"])?).map_err(|_| "INTEGRITY")?;
    vk.verify_strict(a.to_string().as_bytes(), &sig)
        .map_err(|_| "INTEGRITY")?;
    Ok(digest(&pin))
}
fn header(m: &V) -> R<()> {
    fields(
        m,
        "schema publisher id version kind name purpose excludes support core protocol required_features provenance license rights files artifacts capabilities dependencies conflicts permissions limits checks annotations",
    )?;
    require(
        m["schema"] == "bc.component/1"
            && m["kind"] == "process"
            && m["protocol"] == 1
            && token(txt(&m["publisher"]))
            && token(txt(&m["id"]))
            && m["publisher"] != "host"
            && m["version"].is_string()
            && graph::valid_range(&m["version"])
            && m["required_features"] == json!([])
            && graph::satisfies("1.0.0", &m["core"]),
        "UNSUPPORTED_VERSION",
    )?;
    if let Some(ann) = m.get("annotations") {
        require(
            ann.as_object()
                .is_some_and(|a| a.keys().all(|k| token(k) && k.contains('.'))),
            "UNKNOWN_FIELD",
        )?
    }
    let text = |t: &V| {
        t.as_str()
            .is_some_and(|s| !s.trim().is_empty() && s.len() <= 256 && !s.contains('@'))
    };
    require(
        ["name", "purpose", "support"].iter().all(|k| text(&m[*k]))
            && rows(&m["excludes"])?.iter().all(text),
        "INVALID_TEXT",
    )?;
    let p = &m["provenance"];
    fields(
        p,
        "source revision tree_hash author produced_at build audit",
    )?;
    require(
        token(txt(&p["source"]))
            && token(txt(&p["author"]))
            && valid(txt(&p["revision"]))
            && valid_time(txt(&p["produced_at"]))
            && txt(&p["produced_at"]) <= now().as_str()
            && ["tree_hash", "build", "audit"]
                .iter()
                .all(|k| is_hash(txt(&p[*k]))),
        "PROVENANCE_REQUIRED",
    )?;
    fields(&m["license"], "expression terms_hash")?;
    require(
        m["license"]["expression"] == "LicenseRef-LocalReview"
            && is_hash(txt(&m["license"]["terms_hash"]))
            && m["rights"] == "local-review"
            && m["permissions"] == permissions(),
        "FORBIDDEN",
    )?;
    profile::check(m)?;
    for d in rows(&m["dependencies"])? {
        fields(d, "publisher id range capability capability_range optional")?;
        require(
            token(txt(&d["publisher"]))
                && token(txt(&d["id"]))
                && token(txt(&d["capability"]))
                && graph::valid_range(&d["range"])
                && graph::valid_range(&d["capability_range"])
                && d["optional"].is_boolean(),
            "INVALID_DEPENDENCY",
        )?;
    }
    for d in rows(&m["conflicts"])? {
        fields(d, "publisher id range")?;
        require(
            token(txt(&d["publisher"])) && token(txt(&d["id"])) && graph::valid_range(&d["range"]),
            "INVALID_DEPENDENCY",
        )?;
    }
    Ok(())
}
fn inventory(dir: &Path, m: &V) -> R<Vec<u8>> {
    let artifacts = rows(&m["artifacts"])?;
    require(
        artifacts.len() == 1 && artifacts[0]["target"] == TARGET,
        "UNSUPPORTED_TARGET",
    )?;
    let a = &artifacts[0];
    fields(a, "target entry sha256 size toolchain dependencies")?;
    require(
        is_hash(txt(&a["toolchain"])) && is_hash(txt(&a["dependencies"])),
        "PROVENANCE_REQUIRED",
    )?;
    let mut actual = Set::from(["manifest.json".to_string(), "signature.json".to_string()]);
    let mut lower = Set::from(["manifest.json".to_string(), "signature.json".to_string()]);
    let mut binary = Vec::new();
    let mut budget = 64 << 20;
    let mut src = Map::new();
    let mut roles = Set::new();
    for f in rows(&m["files"])? {
        fields(f, "name size sha256 media_type role rights")?;
        let name = id(&f["name"])?;
        require(
            lower.insert(name.to_ascii_lowercase())
                && actual.insert(name.into())
                && f["rights"] == m["rights"],
            "INTEGRITY",
        )?;
        let b = read(dir, name, budget)?;
        budget -= b.len() as u64;
        require(
            !b.is_empty() && f["size"] == b.len() && f["sha256"] == hash(&b),
            "INTEGRITY",
        )?;
        let role = id(&f["role"])?;
        require(roles.insert(role) || role == "source", "INTEGRITY")?;
        let p = &m["provenance"];
        let matches = match role {
            "source" => {
                src.insert(name, projected(f, "name size sha256"));
                name.ends_with(".rs") && f["media_type"] == "text/rust"
            }
            "executable" => {
                binary = b;
                name == a["entry"]
                    && a["sha256"] == f["sha256"]
                    && a["size"] == f["size"]
                    && f["media_type"] == "application/octet-stream"
            }
            "audit" => {
                f["sha256"] == p["audit"]
                    && parse(&b).is_ok_and(|v| {
                        v["language"] == "Rust"
                            && v["foreign"] == 0
                            && v["native_algorithms"] == 0
                            && v["entry"] == a["sha256"]
                            && v["target"] == TARGET
                            && v["tree_hash"] == p["tree_hash"]
                            && v["dependencies"] == a["dependencies"]
                            && v["toolchain"] == a["toolchain"]
                            && v["build"] == p["build"]
                    })
            }
            "license" => f["sha256"] == m["license"]["terms_hash"],
            "build" => f["sha256"] == p["build"],
            "dependencies" => f["sha256"] == a["dependencies"],
            "toolchain" => f["sha256"] == a["toolchain"],
            "cases" => {
                !profile::legacy(m)
                    && name == "cases.json"
                    && f["media_type"] == "application/json"
                    && b.len() <= 65536
            }
            _ => false,
        };
        require(matches, "PROVENANCE_REQUIRED")?;
    }
    require(
        roles.len() == (if profile::legacy(m) { 7 } else { 8 })
            && digest(&json!(src.values().collect::<Vec<_>>())) == m["provenance"]["tree_hash"]
            && binary.starts_with(b"\x7fELF\x02\x01")
            && binary.get(18..20) == Some(&[62, 0]),
        "INTEGRITY",
    )?;
    for ent in fs::read_dir(dir).map_err(|_| "BINDING_REQUIRED")? {
        let e = ent.map_err(|_| "STORE_UNAVAILABLE")?;
        require(
            e.file_name().to_str().is_some_and(|n| actual.contains(n)),
            "UNLISTED_FILE",
        )?;
    }
    Ok(binary)
}
pub(super) fn check(root: &Path, alias: &str, project: &str) -> R<Checked> {
    require(
        cfg!(all(
            target_arch = "x86_64",
            target_os = "linux",
            target_env = "gnu"
        )),
        "PROFILE_UNAVAILABLE",
    )?;
    let m = manifest(root, alias)?;
    header(&m)?;
    let dir = root.join("files").join(alias);
    let mh = digest(&m);
    let att = parse(&read(&dir, "signature.json", 4096)?)?;
    let pin = verify_release(root, &m, att.clone())?;
    let binary = inventory(&dir, &m)?;
    let approved = read(&root.join("approvals"), &mh, 4096)
        .ok()
        .and_then(|b| parse(&b).ok());
    let native = approved.as_ref().is_some_and(|a| {
        a["project"] == project
            && a["publisher"] == m["publisher"]
            && a["manifest_hash"] == mh
            && a["artifact"] == m["artifacts"][0]["sha256"]
            && a["target"] == TARGET
            && a["permissions"] == m["permissions"]
            && a["isolation"] == "trusted-same-user"
            && a["acknowledges_disk_access"] == true
            && a["revoked"] == false
            && a["rights"] == m["rights"]
            && valid_time(txt(&a["expires"]))
            && txt(&a["expires"]) > now().as_str()
    });
    let item = Checked {
        manifest: m,
        manifest_hash: mh,
        attestation_hash: digest(&att),
        policy: digest(&json!([pin, approved])),
        native,
        binary,
        alias: alias.into(),
    };
    if !profile::legacy(&item.manifest) {
        profile::suite(&item, root)?;
    }
    Ok(item)
}

#[test]
fn independently_named_decision_with_own_checks_is_compatible() {
    let mut capability = caps("1.0.0");
    capability[0]["name"] = json!("notice-review");
    capability[0]["version"] = json!("1.2.3");
    capability[0]["reasons"] = json!(["notice-short", "notice-ok"]);
    let h = hash(b"synthetic header only");
    let m = json!({
        "schema":"bc.component/1","publisher":"outside","id":"notices","version":"3.2.1",
        "kind":"process","name":"Notices","purpose":"Review changes to a fictional notice.",
        "excludes":["trading"],"support":"local","core":"1.0.0","protocol":1,"required_features":[],
        "provenance":{"source":"local","revision":"v1","author":"outside","tree_hash":h,
            "produced_at":TIME,"build":h,"audit":h},
        "license":{"expression":"LicenseRef-LocalReview","terms_hash":h},"rights":"local-review",
        "capabilities":capability,"dependencies":[],"conflicts":[],"permissions":permissions(),
        "limits":catalog()["limits"],"checks":[{"id":"first","input":h,"expected":h}],
        "files":[{"role":"cases","name":"cases.json","sha256":h}]
    });
    assert_eq!(header(&m), Ok(()));
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn disposable_attestation_expires_even_when_the_signature_is_good() {
    use ed25519_dalek::{Signer, SigningKey};
    let issued = now();
    let root = std::env::temp_dir().join(format!(
        "bc-expiry-{}-{}",
        std::process::id(),
        hash(issued.as_bytes())
    ));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("trust")).unwrap();
    let mut seed = [0; 32];
    File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut seed)
        .unwrap();
    let signer = SigningKey::from_bytes(&seed);
    let public: String = signer
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let m = json!({"publisher":"synthetic","provenance":{"audit":hash(b"negative test")}});
    let expires = now();
    let pin = json!({"tier":"local-test","purpose":PURPOSE,"publisher":"synthetic","manifest_hash":digest(&m),
        "public_key":public,"audit":m["provenance"]["audit"],"expires":expires,"revoked":false});
    let mut a = json!({"purpose":PURPOSE,"publisher":"synthetic","key_id":"disposable",
        "manifest_hash":digest(&m),"issued":issued,"expires":expires});
    let signature = signer.sign(a.to_string().as_bytes());
    signer
        .verifying_key()
        .verify_strict(a.to_string().as_bytes(), &signature)
        .unwrap();
    a["signature"] = json!(
        signature
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    fs::write(root.join("trust/disposable"), pin.to_string()).unwrap();
    let observed = now();
    assert!(issued <= expires && expires <= observed);
    assert_eq!(verify_release(&root, &m, a).unwrap_err(), "TRUST_REQUIRED");
    println!(
        "{}",
        json!({"issued":issued,"expires":expires,"observed":observed,"signature":"verified","result":"TRUST_REQUIRED"})
    );
    fs::remove_dir_all(root).unwrap();
}
