//! Offline author / installation profile. A local-test key cannot mint an official release.
//! All file aliases and trust records are administered outside project data.
use crate::{digest, hash, registry::parse, valid};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const TARGET: &str = "x86_64-unknown-linux-gnu";
const RELEASE: &str = "bc.release/1.local-test";
const COMPONENT: &str = "bc.component/1.release";
const LIMIT: usize = 64 * 1024 * 1024;
type Result<T> = std::result::Result<T, String>;
type Files = BTreeMap<String, Vec<u8>>;

fn require(condition: bool, code: &str) -> Result<()> {
    if condition { Ok(()) } else { Err(code.into()) }
}
fn arg<'a>(v: &'a V, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|x| valid(x))
        .ok_or_else(|| "INVALID_ALIAS".to_owned())
}
fn path(dir: &Path, alias: &str) -> Result<PathBuf> {
    require(
        valid(alias) && !matches!(alias, "." | "..") && !alias.contains(['/', '\\']),
        "INVALID_ALIAS",
    )?;
    Ok(dir.join(alias))
}
fn dir(p: &Path) -> Result<()> {
    require(
        p.symlink_metadata().is_ok_and(|m| m.is_dir()),
        "BINDING_REQUIRED",
    )
}
fn read(p: &Path, limit: usize) -> Result<Vec<u8>> {
    let meta = p.symlink_metadata().map_err(|_| "BINDING_REQUIRED")?;
    require(meta.is_file() && meta.len() <= limit as u64, "INTEGRITY")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        require(meta.nlink() == 1, "INTEGRITY")?;
    }
    let mut b = Vec::new();
    let f = File::open(p).map_err(|_| "BINDING_REQUIRED")?;
    f.take(limit as u64 + 1)
        .read_to_end(&mut b)
        .map_err(|_| "STORE_UNAVAILABLE")?;
    require(meta.len() == b.len() as u64, "INTEGRITY")?;
    Ok(b)
}
fn owner_record(root: &Path, id: &str) -> Result<V> {
    let d = root.join("trust");
    dir(&d)?;
    parse(&read(&path(&d, id)?, 1024 * 1024)?)
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn decode<const N: usize>(v: &V) -> Result<[u8; N]> {
    let s = v.as_str().ok_or("INTEGRITY")?;
    require(
        s.len() == N * 2
            && s.bytes()
                .all(|x| x.is_ascii_hexdigit() && !x.is_ascii_uppercase()),
        "INTEGRITY",
    )?;
    let mut out = [0; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| "INTEGRITY")?;
    }
    Ok(out)
}
fn now() -> Result<String> {
    let dt = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "CLOCK")?;
    let mut days = dt.as_secs() / 86400;
    require(days < 2_932_897, "CLOCK")?;
    let mut year = 1970;
    let leap = |y: u64| u64::from(y % 4 == 0 && (y % 100 != 0 || y % 400 == 0));
    while days >= 365 + leap(year) {
        days -= 365 + leap(year);
        year += 1;
    }
    let mut m = 1;
    for size in [31, 28 + leap(year), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < size {
            break;
        }
        days -= size;
        m += 1;
    }
    let t = dt.as_secs() % 86400;
    Ok(format!(
        "{year:04}-{m:02}-{:02}T{:02}:{:02}:{:02}.{:06}Z",
        days + 1,
        t / 3600,
        t / 60 % 60,
        t % 60,
        dt.subsec_micros()
    ))
}
fn serial(v: &V) -> Vec<u8> {
    v.to_string().into_bytes()
}

fn trust(root: &Path, id: &str, purpose: &str, manifest: &V, audit: &str) -> Result<V> {
    let pin = owner_record(root, id)?;
    let expiry = pin["expires"].as_str().ok_or("INTEGRITY")?;
    require(
        pin["tier"] == "local-test"
            && pin["purpose"] == purpose
            && pin["revoked"] == false
            && pin["manifest_hash"] == digest(manifest)
            && pin["publisher"] == arg(manifest, "publisher")?
            && pin["audit"] == audit
            && crate::registry::valid_time(expiry)
            && now()?.as_str() < expiry,
        "TRUST_REQUIRED",
    )?;
    decode::<32>(&pin["audit"])?;
    Ok(pin)
}
fn sign(root: &Path, id: &str, purpose: &str, m: &V, audit: &str) -> Result<V> {
    let pin = trust(root, id, purpose, m, audit)?;
    let d = root.join("keys");
    dir(&d)?;
    let keyfile = path(&d, id)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = keyfile.symlink_metadata().map_err(|_| "BINDING_REQUIRED")?;
        require(meta.permissions().mode() & 0o077 == 0, "FORBIDDEN")?;
    }
    #[cfg(not(unix))]
    require(false, "PROFILE_UNAVAILABLE")?;
    let seed: [u8; 32] = read(&keyfile, 32)?.try_into().map_err(|_| "INTEGRITY")?;
    let key = SigningKey::from_bytes(&seed);
    require(
        key.verifying_key().to_bytes() == decode::<32>(&pin["public_key"])?,
        "TRUST_REQUIRED",
    )?;
    let mut a = json!({"purpose":purpose,"manifest_hash":digest(m),"publisher":m["publisher"],
        "key_id":id,"issued":now()?,"expires":pin["expires"]});
    let sig = key.sign(&serial(&a));
    a["signature"] = json!(hex(&sig.to_bytes()));
    Ok(a)
}
fn verify(root: &Path, id: &str, m: &V, att: &V) -> Result<()> {
    let pin = trust(root, id, RELEASE, m, arg(m, "audit")?)?;
    let issued = att["issued"].as_str().ok_or("INTEGRITY")?;
    require(
        crate::registry::valid_time(issued) && issued <= now()?.as_str(),
        "INTEGRITY",
    )?;
    let body = json!({"purpose":RELEASE,"manifest_hash":digest(m),"publisher":m["publisher"],
        "key_id":id,"issued":issued,"expires":pin["expires"]});
    let mut unsigned = att.clone();
    unsigned
        .as_object_mut()
        .ok_or("INTEGRITY")?
        .remove("signature");
    require(unsigned == body, "INTEGRITY")?;
    let key =
        VerifyingKey::from_bytes(&decode::<32>(&pin["public_key"])?).map_err(|_| "INTEGRITY")?;
    key.verify_strict(
        &serial(&body),
        &Signature::from_bytes(&decode::<64>(&att["signature"])?),
    )
    .map_err(|_| "INTEGRITY".into())
}

// A closed flat bundle is deliberate. No overlays, shell hooks, symlinks or ambient key material.
fn check_package(d: &Path, signed: bool) -> Result<(V, Files)> {
    dir(d)?;
    let raw = read(&d.join("manifest.json"), 1024 * 1024)?;
    let m = parse(&raw)?;
    require(
        m["schema"] == "bc.release/1"
            && m["target"] == TARGET
            && m["api"] == 1
            && m["storage"] == 1
            && m["profile"] == "local"
            && arg(&m, "reviewer")? != arg(&m, "publisher")?
            && valid(arg(&m, "version")?)
            && raw == serial(&m),
        "INTEGRITY",
    )?;
    decode::<32>(&m["audit"])?;
    let mut bytes = Files::from([("manifest.json".into(), raw)]);
    if signed {
        bytes.insert(
            "signature.json".into(),
            read(&d.join("signature.json"), 4096)?,
        );
    }
    let mut size = 0;
    for f in m["files"].as_array().ok_or("INTEGRITY")? {
        let name = arg(f, "name")?;
        require(
            matches!(
                name,
                "botcore"
                    | "README.md"
                    | "AUTHORING.md"
                    | "START-HERE.md"
                    | "AGENTS.md"
                    | "Bot-Core-Starter-Prompts.md"
                    | "NOTICES.txt"
                    | "SBOM.json"
            ) && !bytes.contains_key(name)
                && f["rights"] == "local-review"
                && f["classification"] == "free"
                && f["license"].as_str().is_some_and(|x| !x.trim().is_empty()),
            "RIGHTS_REQUIRED",
        )?;
        let b = read(&path(d, name)?, LIMIT - size)?;
        size += b.len();
        require(
            !b.is_empty() && f["sha256"] == hash(&b) && f["size"] == b.len(),
            "INTEGRITY",
        )?;
        if name == "botcore" {
            require(
                b.starts_with(b"\x7fELF\x02\x01") && b.get(18..20) == Some(b"\x3e\x00"),
                "UNSUPPORTED_TARGET",
            )?;
        } else {
            require(
                std::str::from_utf8(&b).is_ok() && !b.contains(&0),
                "INTEGRITY",
            )?;
        }
        bytes.insert(name.into(), b);
    }
    require(
        bytes.contains_key("botcore")
            && bytes.contains_key("NOTICES.txt")
            && bytes.contains_key("SBOM.json"),
        "RIGHTS_REQUIRED",
    )?;
    for e in fs::read_dir(d).map_err(|_| "STORE_UNAVAILABLE")? {
        let name = e
            .map_err(|_| "STORE_UNAVAILABLE")?
            .file_name()
            .into_string()
            .map_err(|_| "INTEGRITY")?;
        require(bytes.contains_key(&name), "UNLISTED_FILE")?;
    }
    Ok((m, bytes))
}
fn sync(d: &Path) -> Result<()> {
    File::open(d)
        .and_then(|f| f.sync_all())
        .map_err(|_| "STORE_UNAVAILABLE".into())
}
fn write_new(parent: &Path, dest: &str, files: &Files, executable: bool) -> Result<()> {
    dir(parent)?;
    let final_path = path(parent, dest)?;
    require(
        !final_path.try_exists().map_err(|_| "STORE_UNAVAILABLE")?
            && final_path.symlink_metadata().is_err(),
        "IDENTITY_CONFLICT",
    )?;
    let temp = parent.join(format!(".pending-{}-{}", std::process::id(), dest));
    fs::create_dir(&temp).map_err(|_| "BUSY")?;
    let result = (|| {
        for (name, b) in files {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(if executable && name == "botcore" {
                    0o700
                } else {
                    0o600
                });
            }
            let mut out = opts
                .open(path(&temp, name)?)
                .map_err(|_| "STORE_UNAVAILABLE")?;
            out.write_all(b)
                .and_then(|_| out.sync_all())
                .map_err(|_| "STORE_UNAVAILABLE")?;
        }
        sync(&temp)?;
        fs::rename(&temp, &final_path).map_err(|_| "STORE_UNAVAILABLE")?;
        sync(parent)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&temp);
    }
    result
}
// The offline runtime checks recorded builds only. It cannot invoke a builder.
fn inspect(
    tree: &Path,
    at: &Path,
    entries: &mut BTreeMap<String, String>,
    violations: &mut BTreeSet<String>,
    budget: &mut usize,
) -> Result<()> {
    dir(at)?;
    for entry in fs::read_dir(at).map_err(|_| "STORE_UNAVAILABLE")? {
        let p = entry.map_err(|_| "STORE_UNAVAILABLE")?.path();
        let rel = p
            .strip_prefix(tree)
            .map_err(|_| "INTEGRITY")?
            .to_str()
            .ok_or("INTEGRITY")?;
        require(
            rel.len() <= 512 && rel.split('/').count() <= 24 && entries.len() < 8192,
            "QUOTA",
        )?;
        let meta = p.symlink_metadata().map_err(|_| "INTEGRITY")?;
        if meta.is_dir() {
            inspect(tree, &p, entries, violations, budget)?;
            continue;
        }
        let bytes = read(&p, *budget)?;
        *budget -= bytes.len();
        let raw = hash(&bytes);
        entries.insert(rel.to_owned(), raw.clone());
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
        let text = std::str::from_utf8(&bytes);
        // Admit the one reviewed non-code file without a normal extension by
        // path AND digest. Its bytes still contribute to the owner's root.
        let ignore = rel == ".gitignore"
            && raw == "7fbc3566c8af9360a2a551fa48bb2988b82bdfce87c7535000b91edbceadcdf2";
        if !ignore
            && !matches!(
                ext,
                "rs" | "toml" | "md" | "json" | "lock" | "txt" | "jsonl"
            )
            || text.is_err()
            || bytes.starts_with(b"\x7fELF")
            || bytes.contains(&0)
        {
            violations.insert("UNAPPROVED_BYTES".into());
        }
        if ext == "toml" {
            let compact = text.unwrap_or("").split_whitespace().collect::<String>();
            if [
                "links=",
                "-sys",
                "dep:cc",
                "dependencies.cc]",
                "cmake",
                "bindgen",
                "nasm",
                "sha2-asm",
            ]
            .iter()
            .any(|s| compact.contains(s))
            {
                violations.insert("NATIVE_DEPENDENCY".into());
            }
        }
        if ext == "rs" {
            let markers = [
                "cargo:rustc-link-lib",
                "cargo::rustc-link-lib",
                "cc::Build::",
                "cmake::Config::",
                "asm!(",
            ];
            let src = text.unwrap_or("");
            // The two scanners contain their own search literals. Do not
            // grant a filename exemption. Require byte identity, and for
            // this module allow exactly one standalone literal per marker.
            let inert_probes = (rel == "tools/inventory.rs"
                && raw == "d10c88090889c43d182bb41d381bcf946f841bbab1de79c87320e5a4ac8edd41")
                || (rel == "src/kit.rs"
                    && bytes == include_bytes!("kit.rs")
                    && markers.iter().all(|m| {
                        src.matches(m).count() == 1
                            && src.lines().any(|line| line.trim() == format!("{m:?},"))
                    }));
            if !inert_probes && markers.iter().any(|m| src.contains(m)) {
                violations.insert("FOREIGN_BUILD".into());
            }
        }
    }
    Ok(())
}
fn audit(root: &Path, a: &V, s: &mut V) -> Result<V> {
    let phase = arg(a, "phase")?;
    require(
        matches!(phase, "inventory" | "build" | "compare"),
        "UNSUPPORTED_VERSION",
    )?;
    let tree = path(&root.join("files"), arg(a, "sources")?)?;
    let mut entries = BTreeMap::new();
    let mut issues = BTreeSet::new();
    let mut remaining = LIMIT;
    inspect(&tree, &tree, &mut entries, &mut issues, &mut remaining)?;
    require(!entries.is_empty(), "INTEGRITY")?;
    let source_hash = digest(&json!(entries));
    let profiles = a["profiles"].as_array().ok_or("INVALID_PROFILE")?;
    require(!profiles.is_empty(), "INVALID_PROFILE")?;
    let mut witnesses = vec![];
    for alias in profiles {
        let p = owner_record(root, alias.as_str().ok_or("INVALID_PROFILE")?)?;
        if p["source_hash"] != source_hash
            || p["target"] != TARGET
            || p["revoked"] != false
            || !p["expires"].as_str().is_some_and(|x| {
                crate::registry::valid_time(x) && now().is_ok_and(|n| n.as_str() < x)
            })
        {
            issues.insert("UNREVIEWED_ROOT".into());
        }
        if phase != "inventory" {
            let proof = parse(&read(
                &path(&root.join("files"), arg(&p, "proof")?)?,
                1024 * 1024,
            )?)?;
            let key = VerifyingKey::from_bytes(&decode::<32>(&p["public_key"])?)
                .map_err(|_| "INTEGRITY")?;
            let input = &proof["statement"];
            let sig = Signature::from_bytes(&decode::<64>(&proof["signature"])?);
            require(
                input["purpose"] == "bc.inventory/1.review"
                    && input["source_hash"] == source_hash
                    && input["target"] == TARGET
                    && input["isolated"] == true
                    && input["gate"] == "pass"
                    && input["build_plan"] == p["build_plan"]
                    && key.verify_strict(&serial(input), &sig).is_ok(),
                "REVIEW_REQUIRED",
            )?;
            decode::<32>(&input["build_plan"])?;
            let mut builds = vec![];
            for i in 0..if phase == "compare" { 2 } else { 1 } {
                let build = &input["builds"][i];
                let payload = read(&path(&root.join("files"), arg(build, "file")?)?, LIMIT)?;
                let computed = hash(&payload);
                require(build["sha256"] == computed, "INTEGRITY")?;
                if i == 1 {
                    require(
                        arg(build, "host")? != arg(&input["builds"][0], "host")?,
                        "REVIEW_REQUIRED",
                    )?;
                    if builds[0] != computed {
                        issues.insert("BUILD_DRIFT".into());
                    }
                }
                builds.push(computed);
            }
            witnesses.push(json!({"proof":digest(&proof),"artifacts":builds}));
        }
    }
    let report = json!({"schema":"bc.audit/1","source_hash":source_hash,"profiles":profiles,"phase":phase,
        "target":TARGET,"files":entries.len(),"violations":issues,"evidence":witnesses,
        "gate":if issues.is_empty(){"pass"}else{"hold"}});
    let id = digest(&report);
    s["records"][&id] = report.clone();
    let mut result = report;
    result["inventory"] = json!(id);
    if !issues.is_empty() {
        result["status"] = json!("partial");
    }
    Ok(result)
}
fn attach(d: &Path, att: &V) -> Result<()> {
    let bytes = serial(att);
    let dest = d.join("signature.json");
    if dest.symlink_metadata().is_ok() {
        return require(read(&dest, 4096)? == bytes, "IDENTITY_CONFLICT");
    }
    let tmp = d.join(format!(".signature-{}", std::process::id()));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(|_| "BUSY")?;
    f.write_all(&bytes)
        .and_then(|_| f.sync_all())
        .map_err(|_| "STORE_UNAVAILABLE")?;
    fs::rename(tmp, dest).map_err(|_| "STORE_UNAVAILABLE")?;
    sync(d)
}
fn export_kit(a: &V, files: &Path, s: &mut V) -> Result<V> {
    require(
        matches!(
            a["edition"].as_str(),
            Some("1" | "1.0" | "1.0.0" | "1.1" | "1.1.0")
        ),
        "UNSUPPORTED_VERSION",
    )?;
    let dest = arg(a, "dest")?;
    let mut contents = Files::from([
        (
            "AUTHOR.md".into(),
            include_bytes!("components/AUTHOR.md").to_vec(),
        ),
        (
            "author.rs".into(),
            include_bytes!("components/author.rs").to_vec(),
        ),
        (
            "pack.rs".into(),
            include_bytes!("components/pack.rs").to_vec(),
        ),
        (
            "catalog.json".into(),
            include_bytes!("components/catalog.json").to_vec(),
        ),
        (
            "fixtures.json".into(),
            include_bytes!("components/fixtures.json").to_vec(),
        ),
    ]);
    if matches!(a["edition"].as_str(), Some("1.1" | "1.1.0")) {
        macro_rules! starter {
            ($($file:literal),+) => {
                $(contents.insert($file.into(), include_bytes!(concat!("components/starter/", $file)).to_vec());)+
            }
        }
        starter!(
            "Cargo.toml",
            "Cargo.lock",
            "main.rs",
            "conform.rs",
            "cases.json",
            "profile.json",
            "offline.toml"
        );
    }
    let index: BTreeMap<_, _> = contents.iter().map(|(k, v)| (k, hash(v))).collect();
    for name in ["catalog.json", "fixtures.json"] {
        s["records"][&index[&name.to_owned()]] = parse(&contents[name])?;
    }
    write_new(files, dest, &contents, false)?;
    Ok(
        json!({"catalog":index[&"catalog.json".to_owned()],"fixtures":index[&"fixtures.json".to_owned()],"digest":digest(&json!(index)),"directory":dest}),
    )
}
pub fn handle(op: &str, a: &V, s: &mut V, root: &Path) -> Result<V> {
    require(
        cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )),
        "PROFILE_UNAVAILABLE",
    )?;
    let files = root.join("files");
    dir(&files)?;
    if !matches!(op, "audit.run" | "author.kit") {
        require(s["actor"] == "owner", "FORBIDDEN")?;
    }
    match op {
        "author.kit" => export_kit(a, &files, s),
        "audit.run" => audit(root, a, s),
        "author.sign" => {
            let alias = arg(a, "manifest")?;
            let d = path(&files, alias)?;
            dir(&d)?;
            let audit = arg(a, "audit")?;
            let id = arg(a, "signing_alias")?;
            let purpose = match arg(a, "purpose")? {
                "component" => COMPONENT,
                "test" => RELEASE,
                _ => return Err("FORBIDDEN".into()),
            };
            let m = if purpose == RELEASE {
                let (m, _) = check_package(&d, false)?;
                require(m["audit"] == audit, "INTEGRITY")?;
                m
            } else {
                let m = parse(&read(&d.join("manifest.json"), 1024 * 1024)?)?;
                require(
                    m["schema"] == "bc.component/1" && m["provenance"]["audit"] == audit,
                    "INTEGRITY",
                )?;
                m
            };
            let att = sign(root, id, purpose, &m, audit)?;
            if purpose == COMPONENT {
                attach(&d, &att)?;
            }
            let key = digest(&att);
            s["records"][&key] = att.clone();
            s["kit"]["attestations"][digest(&m)] = json!(key);
            Ok(
                json!({"attestation":key,"inline":[{"ref":key,"schema":"bc.attestation/1","digest":key,"value":att}]}),
            )
        }
        "release.stage" => {
            require(a["target"] == TARGET, "UNSUPPORTED_TARGET")?;
            let (m, mut bytes) = check_package(&path(&files, arg(a, "inventory")?)?, false)?;
            require(m["audit"] == arg(a, "audit")?, "INTEGRITY")?;
            let att_id = s["kit"]["attestations"][digest(&m)]
                .as_str()
                .ok_or("REVIEW_REQUIRED")?;
            let att = &s["records"][att_id];
            verify(root, arg(att, "key_id")?, &m, att)?;
            bytes.insert("signature.json".into(), serial(att));
            let dest = arg(a, "dest")?;
            write_new(&files, dest, &bytes, false)?;
            Ok(
                json!({"bundle":dest,"digest":digest(&m),"attestation":att_id,"findings":[],"tier":"local-test"}),
            )
        }
        "release.verify" | "release.install" => {
            let install = op == "release.install";
            let alias = arg(a, if install { "bundle" } else { "source" })?;
            let (m, bytes) = check_package(&path(&files, alias)?, true)?;
            let att = parse(&bytes["signature.json"])?;
            require(serial(&att) == bytes["signature.json"], "INTEGRITY")?;
            let id = arg(&att, "key_id")?;
            if !install {
                require(
                    a["target"] == TARGET && arg(a, "root")? == id,
                    "TRUST_REQUIRED",
                )?;
            }
            verify(root, id, &m, &att)?;
            if !install {
                return Ok(
                    json!({"trust":id,"inventory":digest(&m),"status":"verified-local-test","target":TARGET,"signature":digest(&att)}),
                );
            }
            require(
                s["state"].as_str().is_none_or(|x| x == "Stopped")
                    && s["desired"].as_str().is_none_or(|x| x == "Stopped"),
                "BUSY",
            )?;
            let previous = s["kit"]["selected"].clone();
            require(previous == a["prior"], "STALE_REV")?;
            if let Some(old) = previous.as_str() {
                let restore = &s["kit"]["installed"][old];
                require(
                    a["restore_point"] == restore["digest"] && restore["storage"] == m["storage"],
                    "RESTORE_REQUIRED",
                )?;
                let (old_manifest, old_bytes) = check_package(&path(&files, old)?, true)?;
                let old_att = parse(&old_bytes["signature.json"])?;
                require(digest(&old_manifest) == restore["digest"], "INTEGRITY")?;
                verify(root, arg(&old_att, "key_id")?, &old_manifest, &old_att)?;
            }
            let dest = arg(a, "dest")?;
            write_new(&files, dest, &bytes, true)?;
            s["kit"]["installed"][dest] =
                json!({"digest":digest(&m),"storage":m["storage"],"version":m["version"]});
            s["kit"]["selected"] = json!(dest);
            let mut result = json!({"installation":dest,"digest":digest(&m),"tier":"local-test"});
            if !previous.is_null() {
                result["previous"] = previous;
            }
            Ok(result)
        }
        _ => Err("UNKNOWN_OPERATION".into()),
    }
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
mod tests {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    #[test]
    fn own_probe_literals_are_content_bound() {
        let root = setup();
        let d = root.0.join("files/src");
        fs::create_dir(&d).unwrap();
        let p = d.join("kit.rs");
        fs::write(&p, include_bytes!("kit.rs")).unwrap();
        let scan = || {
            let mut findings = BTreeSet::new();
            inspect(
                &root.0.join("files"),
                &root.0.join("files"),
                &mut BTreeMap::new(),
                &mut findings,
                &mut 1_000_000,
            )
            .unwrap();
            findings
        };
        assert!(scan().is_empty());
        OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"\n// one changed byte")
            .unwrap();
        assert!(scan().contains("FOREIGN_BUILD"));
        fs::rename(&p, d.join("other.rs")).unwrap();
        assert!(scan().contains("FOREIGN_BUILD"));
    }
    struct Workspace(PathBuf);
    impl Drop for Workspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn setup() -> Workspace {
        let root = std::env::temp_dir().join(format!(
            "botcore-kit-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        for dir in ["files", "keys", "trust"] {
            fs::create_dir(root.join(dir)).unwrap();
        }
        Workspace(root)
    }
    fn key(root: &Path, id: &str) -> SigningKey {
        let mut seed = [0; 32];
        File::open("/dev/urandom")
            .unwrap()
            .read_exact(&mut seed)
            .unwrap();
        let p = root.join("keys").join(id);
        fs::write(&p, seed).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o600)).unwrap();
        SigningKey::from_bytes(&seed)
    }
    fn prepare(root: &Path, s: &mut V, id: &str) -> V {
        let d = root.join("files").join(id);
        fs::create_dir(&d).unwrap();
        let mut files = Vec::new();
        for (name, b) in [
            (
                "botcore",
                fs::read(std::env::current_exe().unwrap()).unwrap(),
            ),
            ("NOTICES.txt", b"synthetic, no release".to_vec()),
            ("SBOM.json", b"{}".to_vec()),
        ] {
            files.push(json!({"name":name,"size":b.len(),"sha256":hash(&b),"classification":"free","rights":"local-review","license":"LicenseRef-Rehearsal"}));
            fs::write(d.join(name), b).unwrap();
        }
        let audit = hash(b"isolated test");
        let manifest = json!({"schema":"bc.release/1","target":TARGET,"publisher":"trial","reviewer":"synthetic-check","version":id,"storage":1,"api":1,"profile":"local","files":files,"audit":audit});
        fs::write(d.join("manifest.json"), serial(&manifest)).unwrap();
        let pubkey = key(root, id).verifying_key().to_bytes();
        let pin = json!({"public_key":hex(&pubkey),"purpose":RELEASE,"publisher":"trial","manifest_hash":digest(&manifest),"audit":audit,"tier":"local-test","revoked":false,"expires":"2099-01-01T00:00:00.000000Z"});
        fs::write(root.join("trust").join(id), serial(&pin)).unwrap();
        let args = json!({"manifest":id,"audit":audit,"signing_alias":id,"purpose":"test"});
        let mut restricted = json!({"actor":"agent"});
        assert_eq!(
            handle("author.sign", &args, &mut restricted, root).unwrap_err(),
            "FORBIDDEN"
        );
        let signed = handle("author.sign", &args, s, root).unwrap();
        assert!(signed["attestation"].is_string());
        handle(
            "release.stage",
            &json!({"inventory":id,"audit":audit,"target":TARGET,"dest":format!("bundle-{id}")}),
            s,
            root,
        )
        .unwrap()
    }
    #[test]
    fn side_by_side_install_and_reverse() {
        let root = setup();
        let p = &root.0;
        let mut s = json!({"actor":"owner","state":"Stopped","desired":"Stopped"});
        let one = prepare(p, &mut s, "one");
        let two = prepare(p, &mut s, "two");
        let install = json!({"bundle":one["bundle"],"dest":"first"});
        s["state"] = json!("Running");
        assert_eq!(
            handle("release.install", &install, &mut s, p).unwrap_err(),
            "BUSY"
        );
        s["state"] = json!("Stopped");
        handle("release.install", &install, &mut s, p).unwrap();
        let mut upgrade = json!({"bundle":two["bundle"],"dest":"second","prior":"first"});
        assert_eq!(
            handle("release.install", &upgrade, &mut s, p).unwrap_err(),
            "RESTORE_REQUIRED"
        );
        upgrade["restore_point"] = one["digest"].clone();
        handle("release.install", &upgrade, &mut s, p).unwrap();
        let back = json!({"bundle":one["bundle"],"dest":"return","prior":"second","restore_point":two["digest"]});
        let reverted = handle("release.install", &back, &mut s, p).unwrap();
        assert_eq!(reverted["digest"], one["digest"]);
        assert_eq!(reverted["previous"], "second");
        assert_eq!(s["kit"]["selected"], "return");
        for d in ["first", "second", "return"] {
            assert!(p.join("files").join(d).join("botcore").is_file());
        }
    }
    #[test]
    fn release_requires_intact_bytes_rights_and_live_pin() {
        let root = setup();
        let p = &root.0;
        let mut s = json!({"actor":"owner","state":"Stopped"});
        let one = prepare(p, &mut s, "one");
        let args = json!({"source":one["bundle"],"target":TARGET,"root":"one"});
        let check = |s: &mut V| handle("release.verify", &args, s, p);
        assert_eq!(check(&mut s).unwrap()["inventory"], one["digest"]);
        let d = p.join("files/bundle-one");
        fs::write(d.join("extra.bin"), b"unlisted").unwrap();
        assert_eq!(check(&mut s).unwrap_err(), "UNLISTED_FILE");
        fs::remove_file(d.join("extra.bin")).unwrap();
        let mut m = parse(&fs::read(d.join("manifest.json")).unwrap()).unwrap();
        let old = m.clone();
        m["files"][0]["classification"] = json!("licensed");
        fs::write(d.join("manifest.json"), serial(&m)).unwrap();
        assert_eq!(check(&mut s).unwrap_err(), "RIGHTS_REQUIRED");
        m = old.clone();
        m["storage"] = json!(0);
        fs::write(d.join("manifest.json"), serial(&m)).unwrap();
        assert_eq!(check(&mut s).unwrap_err(), "INTEGRITY");
        fs::write(d.join("manifest.json"), serial(&old)).unwrap();
        let mut pin = owner_record(p, "one").unwrap();
        pin["revoked"] = json!(true);
        fs::write(p.join("trust/one"), serial(&pin)).unwrap();
        assert_eq!(check(&mut s).unwrap_err(), "TRUST_REQUIRED");
        pin["revoked"] = json!(false);
        fs::write(p.join("trust/one"), serial(&pin)).unwrap();
        fs::write(d.join("NOTICES.txt"), b"changed").unwrap();
        assert_eq!(check(&mut s).unwrap_err(), "INTEGRITY");
    }
    #[test]
    fn exported_author_workspace_has_locked_sources_and_conformance() {
        let root = setup();
        let mut s = json!({"actor":"owner"});
        let r = handle(
            "author.kit",
            &json!({"edition":"1.1","dest":"kit"}),
            &mut s,
            &root.0,
        )
        .unwrap();
        let dir = root.0.join("files/kit");
        let mut entries = BTreeMap::new();
        for name in [
            "AUTHOR.md",
            "Cargo.toml",
            "Cargo.lock",
            "author.rs",
            "catalog.json",
            "fixtures.json",
            "pack.rs",
            "main.rs",
            "profile.json",
            "cases.json",
            "conform.rs",
            "offline.toml",
        ] {
            entries.insert(name, hash(&fs::read(dir.join(name)).unwrap()));
        }
        assert_eq!(r["digest"], digest(&json!(entries)));
    }
    #[test]
    fn exports_kit_and_rejects_foreign_input() {
        let root = setup();
        let p = &root.0;
        let mut s = json!({"actor":"owner"});
        let args = json!({"edition":"1","dest":"kit"});
        let result = handle("author.kit", &args, &mut s, p).unwrap();
        assert_eq!(
            result["catalog"],
            hash(&fs::read(p.join("files/kit/catalog.json")).unwrap())
        );
        assert_eq!(
            handle("author.kit", &args, &mut s, p).unwrap_err(),
            "IDENTITY_CONFLICT"
        );
        let tree = p.join("files/kit");
        let mut entries = BTreeMap::new();
        inspect(
            &tree,
            &tree,
            &mut entries,
            &mut BTreeSet::new(),
            &mut 1000000,
        )
        .unwrap();
        let pin = json!({"source_hash":digest(&json!(entries)),"target":TARGET,"expires":"2099-12-31T00:00:00.000000Z","revoked":false});
        fs::write(p.join("trust/test"), serial(&pin)).unwrap();
        let req = json!({"profiles":["test"],"phase":"inventory","sources":"kit"});
        assert_eq!(
            handle("audit.run", &req, &mut s, p).unwrap()["gate"],
            "pass"
        );
        let nested = tree.join("a/b/c");
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            nested.join("Cargo.toml"),
            b"[features]\nlatent=[\"dep:cc\"]",
        )
        .unwrap();
        fs::write(nested.join("data.txt"), b"\x7fELF").unwrap();
        let denied = handle("audit.run", &req, &mut s, p).unwrap();
        assert_eq!(denied["gate"], "hold");
        assert_eq!(
            denied["violations"],
            json!(["NATIVE_DEPENDENCY", "UNAPPROVED_BYTES", "UNREVIEWED_ROOT"])
        );
    }
    #[test]
    fn standard_digests() {
        assert_eq!(
            hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // RFC 8032 §7.1 test 1, verification only.
        let key = VerifyingKey::from_bytes(
            &decode::<32>(&json!(
                "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
            ))
            .unwrap(),
        )
        .unwrap();
        let sig=Signature::from_bytes(&decode::<64>(&json!("e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b")).unwrap());
        assert!(key.verify_strict(b"", &sig).is_ok());
        assert!(key.verify_strict(b"changed", &sig).is_err());
    }
    #[test]
    fn signed_build_evidence_requires_distinct_hosts_and_observed_bytes() {
        // Synthetic records test the verifier only, never a second machine claim.
        let root = setup();
        let p = &root.0;
        let mut s = json!({"actor":"owner"});
        let seed = key(p, "synthetic");
        fs::create_dir(p.join("files/source")).unwrap();
        fs::write(p.join("files/source/lib.rs"), b"pub fn one()->i32{1}").unwrap();
        let source_hash = digest(&json!({"lib.rs":hash(b"pub fn one()->i32{1}")}));
        let plan = hash(b"test plan");
        let pin = json!({"source_hash":source_hash,"target":TARGET,"expires":"2099-12-31T00:00:00.000000Z","revoked":false,"public_key":hex(&seed.verifying_key().to_bytes()),"build_plan":plan,"proof":"proof"});
        fs::write(p.join("trust/test"), serial(&pin)).unwrap();
        let req = json!({"profiles":["test"],"phase":"compare","sources":"source"});
        let proof = |second: &str, artifact: &[u8]| {
            fs::write(p.join("files/art1"), b"synthetic").unwrap();
            fs::write(p.join("files/art2"), artifact).unwrap();
            let st = json!({"purpose":"bc.inventory/1.review","target":TARGET,"source_hash":source_hash,"isolated":true,"gate":"pass","build_plan":plan,"builds":[{"host":"fixture-a","file":"art1","sha256":hash(b"synthetic")},{"host":second,"file":"art2","sha256":hash(artifact)}]});
            let signature = hex(&seed.sign(&serial(&st)).to_bytes());
            fs::write(
                p.join("files/proof"),
                serial(&json!({"statement":st,"signature":signature})),
            )
            .unwrap();
        };
        proof("fixture-a", b"synthetic");
        assert_eq!(
            handle("audit.run", &req, &mut s, p).unwrap_err(),
            "REVIEW_REQUIRED"
        );
        proof("fixture-b", b"synthetic");
        assert_eq!(
            handle("audit.run", &req, &mut s, p).unwrap()["gate"],
            "pass"
        );
        fs::write(p.join("files/art1"), b"tampered").unwrap();
        assert_eq!(
            handle("audit.run", &req, &mut s, p).unwrap_err(),
            "INTEGRITY"
        );
        proof("fixture-b", b"different");
        assert_eq!(
            handle("audit.run", &req, &mut s, p).unwrap()["violations"],
            json!(["BUILD_DRIFT"])
        );
    }
}
