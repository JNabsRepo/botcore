//! Owner-controlled snapshots and immutable, inspectable evidence streams.
//! All entry points called under the workspace lock. Secrets never enter portable state.
use crate::{digest, hash, now, registry::parse, valid};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde_json::{Value, json};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[cfg(all(unix, feature = "postgres"))]
mod postgres;
type R<T = Value> = Result<T, String>;
const BAD: &str = "INTEGRITY";
const IO: &str = "STORE_UNAVAILABLE";
const MB: usize = 1 << 20;
const MAX: usize = 64 * MB;
fn need(ok: bool, err: &str) -> R<()> {
    if ok { Ok(()) } else { Err(err.into()) }
}
fn id(v: &Value) -> R<&str> {
    v.as_str()
        .filter(|t| valid(t) && !matches!(*t, "." | ".."))
        .ok_or("INVALID_ID".into())
}
fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn sha(v: &Value) -> R<&str> {
    v.as_str()
        .filter(|x| {
            x.len() == 64
                && x.bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        })
        .ok_or(BAD.into())
}
fn random() -> R<[u8; 32]> {
    let mut seed = [0; 32];
    crate::platform::entropy(&mut seed).map_err(|_| IO)?;
    Ok(seed)
}
/// The first five unsigned longs of the x86_64 glibc statvfs structure
/// contain block size, fragment size, blocks, free blocks and owner-available blocks.
pub fn free_bytes(path: &Path) -> R<u64> {
    #[cfg(test)]
    if let Some(bytes) = tests::SPACE.with(|slot| {
        slot.borrow()
            .as_ref()
            .filter(|(p, _)| path.starts_with(p))
            .map(|v| v.1)
    }) {
        return Ok(bytes);
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn statvfs(path: *const std::ffi::c_char, buf: *mut u64) -> i32;
        }
        let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| IO)?;
        let mut buf = [0u64; 16];
        // SAFETY: on this target struct statvfs is 112 bytes aligned to 8.
        // The path is NUL terminated and the buffer outlives the call.
        need(unsafe { statvfs(path.as_ptr(), buf.as_mut_ptr()) } == 0, IO)?;
        buf[1].checked_mul(buf[4]).ok_or(IO.into())
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")))]
    crate::platform::free_space(path)
        .map_err(|_| IO)?
        .ok_or("PROFILE_UNAVAILABLE".into())
}
fn sync(dir: &Path) -> R<()> {
    crate::platform::sync_dir(dir).map_err(|_| IO.into())
}
fn regular(p: &Path) -> R<()> {
    for d in p.ancestors().filter(|d| !d.as_os_str().is_empty()) {
        match fs::symlink_metadata(d) {
            Ok(m) => need(!m.is_symlink(), BAD)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err(IO.into()),
        }
    }
    Ok(())
}
fn mkdir(dir: &Path) -> R<()> {
    regular(dir)?;
    if !dir.exists() {
        if let Some(d) = dir.parent().filter(|d| !d.as_os_str().is_empty()) {
            mkdir(d)?;
        }
        fs::create_dir(dir).map_err(|_| IO)?;
        if let Some(d) = dir.parent().filter(|d| !d.as_os_str().is_empty()) {
            sync(d)?
        }
    }
    need(dir.is_dir(), BAD)
}
fn read(p: &Path, max: usize) -> R<Vec<u8>> {
    regular(p)?;
    let m = fs::symlink_metadata(p).map_err(|_| "MISSING_SEGMENT")?;
    need(m.is_file() && m.len() <= max as u64, BAD)?;
    let mut v = Vec::new();
    File::open(p)
        .map_err(|_| IO)?
        .take(max as u64 + 1)
        .read_to_end(&mut v)
        .map_err(|_| IO)?;
    need(v.len() as u64 == m.len(), BAD)?;
    #[cfg(test)]
    tests::READS.with(|counter| {
        let (calls, bytes) = counter.get();
        counter.set((calls + 1, bytes + v.len() as u64));
    });
    Ok(v)
}
/// Same-directory stage and flush, then install under workspace exclusivity.
/// A content collision is an error, including on retry.
fn put(p: &Path, b: &[u8], replace: bool) -> R<bool> {
    let d = p.parent().ok_or(BAD)?;
    mkdir(d)?;
    regular(p)?;
    if p.exists() && !replace {
        need(read(p, b.len())? == b, BAD)?;
        return Ok(false);
    }
    let tmp = d.join(format!(".{}.partial", hex(&random()?[..12])));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut f = opts.open(&tmp).map_err(|_| IO)?;
    f.write_all(b).and_then(|_| f.sync_all()).map_err(|_| IO)?;
    drop(f);
    if replace {
        fs::rename(&tmp, p).map_err(|_| IO)?
    } else {
        fs::hard_link(&tmp, p).map_err(|_| IO)?;
        fs::remove_file(tmp).map_err(|_| IO)?;
    }
    sync(d)?;
    Ok(true)
}
fn key(root: &Path) -> R<SigningKey> {
    let secret = root.join(".data/attestor");
    if !secret.try_exists().map_err(|_| IO)? {
        need(!root.join(".data/public").exists(), "BINDING_REQUIRED")?;
        put(&secret, &random()?, false)?;
    }
    let sk = SigningKey::from_bytes(&read(&secret, 32)?.try_into().map_err(|_| BAD)?);
    put(
        &root.join(".data/public"),
        sk.verifying_key().as_bytes(),
        false,
    )?;
    Ok(sk)
}
fn origin(s: &Value) -> R<&str> {
    id(s.get("origin_project").unwrap_or(&s["id"]))
}
fn blocked(root: &Path, origin: &str) -> R<bool> {
    root.join(".data/withdrawn")
        .join(origin)
        .try_exists()
        .map_err(|_| IO.into())
}
fn rights_ok(s: &Value, transfer: bool) -> R<()> {
    for g in s["governance"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        need(
            g["local"] == true
                && (!transfer || g["transfer"] == true)
                && g["expires"].as_str().is_none_or(|t| t > now().as_str()),
            "RIGHTS_HELD",
        )?;
    }
    Ok(())
}
pub fn allowed(root: &Path, s: &Value, op: &str) -> R<()> {
    if s.get("retirement").is_some()
        && crate::registry::lookup(op).is_some_and(|e| e.durable())
        && !matches!(
            op,
            "access.change"
                | "access.revoke"
                | "retention.apply"
                | "rights.record"
                | "lake.withdraw"
        )
    {
        return Err("WRITER_RETIRED".into());
    }
    if s["id"].is_null()
        || matches!(
            op,
            "run.stop"
                | "run.pause"
                | "health.get"
                | "run.status"
                | "access.revoke"
                | "retention.apply"
                | "rights.record"
                | "lake.withdraw"
        )
    {
        return Ok(());
    }
    need(!blocked(root, origin(s)?)?, "RIGHTS_HELD")?;
    rights_ok(
        s,
        matches!(
            op,
            "project.export" | "backup.create" | "lake.sync" | "storage.migrate"
        ),
    )
}
fn govern(op: &str, a: &Value, s: &mut Value, root: &Path) -> R {
    let retention = op == "retention.apply";
    let targets = if retention {
        a["scope"].as_array().ok_or("INVALID_SCOPE")?.clone()
    } else {
        vec![a["target"].clone()]
    };
    need(!targets.is_empty(), "INVALID_SCOPE")?;
    for t in &targets {
        id(t)?;
    }
    let held = retention || a["grant"]["local"] != true;
    let no_export = held || a["grant"]["transfer"] != true;
    let rid = format!("rights-{}", s["seq"]);
    let doc = json!({"schema":"bc.governance/1","id":rid,"actor":s["actor"],"at":now(),"targets":targets,"grant":a["grant"],"reason":a["reason"],"basis":a["basis"],"policy":a["policy"],"mode":a["mode"]});
    let attestor = key(root)?;
    let sign = hex(&attestor.sign(doc.to_string().as_bytes()).to_bytes());
    if no_export {
        // Refuse ALL historical transfer within this lineage after loss of rights.
        put(
            &root.join(".data/no-transfer").join(origin(s)?),
            b"hold",
            false,
        )?;
    }
    if held {
        put(
            &root.join(".data/withdrawn").join(origin(s)?),
            b"hold",
            false,
        )?;
        s["desired"] = json!("Stopped");
        s["state"] = json!("Held");
    }
    let mut removed = 0;
    for t in &targets {
        let t = id(t)?;
        if !retention {
            s["governance"][t] = a["grant"].clone();
        }
        if retention
            && a["mode"] == "purge"
            && s["governance"][t]["legal_hold"] != true
            && s["records"]
                .as_object_mut()
                .is_some_and(|m| m.remove(t).is_some())
        {
            removed += 1;
        }
    }
    s["records"][&rid] =
        json!({"record":doc,"signature":sign,"signer":hex(attestor.verifying_key().as_bytes())});
    if retention {
        Ok(
            json!({"status":"partial","removed":removed,"pending":targets,"exceptions":["LINEAGE_QUARANTINED","OWNER_COPIES_REQUIRE_REVIEW","NO_SECURE_ERASURE_CLAIM"]}),
        )
    } else {
        Ok(json!({"revision":rid,"affected":targets,"held":held,"transfer_blocked":no_export}))
    }
}
fn may_transfer(root: &Path, owner: &str) -> R<()> {
    need(
        !blocked(root, owner)?
            && !root
                .join(".data/no-transfer")
                .join(owner)
                .try_exists()
                .map_err(|_| IO)?,
        "RIGHTS_HELD",
    )
}
fn stream(k: &str) -> &'static str {
    match k {
        "commits" => "commits",
        "observations" | "deliveries" | "captured" => "observations",
        "decisions" => "decisions",
        "effects" | "receipts" => "effects",
        "reviews" | "governance" | "traces" => "governance",
        "learning" | "evaluation" | "outcomes" => "learning",
        _ => "derived",
    }
}
pub(crate) mod chain;
#[cfg(test)]
mod chain_tests;
mod cold;
mod jobs;
mod projection;
pub(crate) mod space;
pub(crate) use jobs::batch;
mod succession;
#[cfg(test)]
use projection::portable;
use projection::{Members, Pack, build, root_digest};
pub(crate) use succession::successor;
const CLOSURE_LIMIT: usize = 1024 * MB;
const ROW_LIMIT: usize = 2_000_000;
struct Bundle {
    state: Value,
    manifest: Value,
    working: Vec<u8>,
    pack: Pack,
}
fn head(dir: &Path) -> R<String> {
    let d = String::from_utf8(read(&dir.join("HEAD"), 64)?).map_err(|_| BAD)?;
    sha(&json!(d))?;
    Ok(d)
}
fn canonical(b: &[u8]) -> R<Value> {
    let v = if b.len() <= MB {
        parse(b)?
    } else {
        serde_json::from_slice(b).map_err(|_| BAD)?
    };
    need(v.to_string().as_bytes() == b, BAD)?;
    Ok(v)
}
const CLEARANCE_MS: u64 = 300_000;
fn clearance(root: &Path, m: &Value, head: &str, when: u64) -> R {
    may_transfer(root, id(&m["origin"])?)?;
    let sk = key(root)?;
    need(
        hex(sk.verifying_key().as_bytes()) == m["signer"],
        "UNTRUSTED_SIGNER",
    )?;
    let record = json!({"schema":"bc.withdrawal-check/1","scope":"restore","status":"clear","origin":m["origin"],"signer":m["signer"],"manifest":head,"deletion_watermark":m["deletion_watermark"],"issued_ms":when,"expires_ms":when+ CLEARANCE_MS});
    let sig = sk.sign(record.to_string().as_bytes()).to_bytes();
    Ok(json!({"record":record,"signature":sig.as_slice()}))
}
fn check_clearance(root: &Path, m: &Value, d: &str, key: &VerifyingKey) -> R<()> {
    const HOLD: &str = "CURRENT_WITHDRAWAL_CHECK_REQUIRED";
    let file = root.join(".data/current").join(sha(&m["signer"])?).join(d);
    let status = parse(&read(&file, 4096).map_err(|_| HOLD)?).map_err(|_| HOLD)?;
    let record = &status["record"];
    let signature =
        serde_json::from_value::<Vec<u8>>(status["signature"].clone()).map_err(|_| HOLD)?;
    let sig = Signature::from_slice(&signature).map_err(|_| HOLD)?;
    key.verify_strict(record.to_string().as_bytes(), &sig)
        .map_err(|_| HOLD)?;
    let issued = record["issued_ms"].as_u64().ok_or(HOLD)?;
    let expires = record["expires_ms"].as_u64().ok_or(HOLD)?;
    let at = crate::millis();
    need(
        record["schema"] == "bc.withdrawal-check/1"
            && record["scope"] == "restore"
            && record["status"] == "clear"
            && record["origin"] == m["origin"]
            && record["signer"] == m["signer"]
            && record["manifest"] == d
            && record["deletion_watermark"] == m["deletion_watermark"]
            && issued <= at
            && at < expires
            && expires.saturating_sub(issued) <= CLEARANCE_MS,
        HOLD,
    )
}
fn load_bundle(root: &Path, dir: &Path, d: &str) -> R<Bundle> {
    sha(&json!(d))?;
    let mut pack = Pack {
        dir: dir.to_owned(),
        head: d.to_owned(),
        ..Default::default()
    };
    let mut get = |path: &str, limit: usize| -> R<Vec<u8>> {
        let bytes = read(&dir.join(path), limit)?;
        pack.remember(path, bytes.len())?;
        Ok(bytes)
    };
    let b = get(&format!("manifests/{d}.json"), MB)?;
    need(hash(&b) == d, BAD)?;
    let sig = Signature::from_slice(&get(&format!("manifests/{d}.sig"), 64)?).map_err(|_| BAD)?;
    let m = canonical(&b)?;
    let signer = sha(&m["signer"])?;
    let own = root.join(".data/public");
    let local = own.exists()
        && hex(&read(&own, 32)?) == signer
        && root.join(".data/attestor").is_file()
        && hex(key(root)?.verifying_key().as_bytes()) == signer;
    let pubkey = if local {
        read(&own, 32)?
    } else {
        read(&root.join(".data/trust").join(signer), 32).map_err(|_| "UNTRUSTED_SIGNER")?
    };
    need(hex(&pubkey) == signer, BAD)?;
    let verifier =
        VerifyingKey::from_bytes(&pubkey.try_into().map_err(|_| BAD)?).map_err(|_| BAD)?;
    verifier.verify_strict(&b, &sig).map_err(|_| BAD)?;
    if !local {
        check_clearance(root, &m, d, &verifier)?;
    }
    need(
        ((m["schema"] == "bc.manifest/1"
            && m["reader_min"] == 1
            && m.get("membership_pages").is_none())
            || (m["schema"] == "bc.manifest/2" && m["reader_min"] == 2)
            || (m["schema"] == "bc.manifest/3"
                && m["reader_min"] == 3
                && m["projection"] == "receipt-sequence/1"))
            && m["from"] == 1
            && m["deletion_watermark"] == 0
            && m["gaps"] == json!([])
            && matches!(
                m["replay_grade"].as_str(),
                Some("fictional" | "owner-private")
            ),
        "UNSUPPORTED_VERSION",
    )?;
    let project = id(&m["project"])?;
    need(!blocked(root, id(&m["origin"])?)?, "RIGHTS_HELD")?;
    let mut objects = BTreeMap::new();
    for o in m["objects"].as_array().ok_or(BAD)? {
        let digest = sha(&o["digest"])?;
        let size = usize::try_from(n(&o["bytes"])).map_err(|_| BAD)?;
        let cap = match o["name"].as_str() {
            Some("working.json" | "membership-part") => MB,
            Some("membership" | "value") => MAX,
            Some("history-part") if m["reader_min"] == 3 => cold::LIMIT,
            _ => return Err(BAD.into()),
        };
        need(size <= cap, "LAKE_OBJECT_TOO_LARGE")?;
        let raw = get(&format!("objects/sha256/{digest}"), size)?;
        need(
            raw.len() == size && hash(&raw) == digest && objects.insert(digest, o).is_none(),
            BAD,
        )?;
    }
    let object = |field: &Value, role: &str| -> R<Vec<u8>> {
        let key = sha(field)?;
        let info = objects.get(key).ok_or(BAD)?;
        need(info["name"] == role, BAD)?;
        let bytes = read(
            &dir.join(format!("objects/sha256/{key}")),
            n(&info["bytes"]) as usize,
        )?;
        need(hash(&bytes) == key, BAD)?;
        Ok(bytes)
    };
    let working = object(&m["working"], "working.json")?;
    let mut state = json!({});
    let mut scalars = BTreeSet::new();
    let mut arrays = BTreeMap::new();
    for (k, t) in m["containers"].as_object().ok_or(BAD)? {
        state[k] = match t.as_str() {
            Some("scalar") => {
                scalars.insert(k.as_str());
                Value::Null
            }
            Some("array") => json!([]),
            Some("object") => json!({}),
            _ => return Err(BAD.into()),
        }
    }
    let mut rows = BTreeMap::new();
    let mut expanded = 0usize;
    let mut counts = json!({});
    for seg in m["segments"].as_array().ok_or(BAD)? {
        let file_digest = sha(&seg["digest"])?;
        let kind = id(&seg["stream"])?;
        let first = n(&seg["first"]);
        let last = n(&seg["last"]);
        let date = id(&seg["date"])?;
        let p = format!("v1/{project}/{kind}/{date}/{first}-{last}-{file_digest}.jsonl");
        need(
            seg["path"] == p
                && seg["schema"] == "bc.lake-row/1"
                && first > 0
                && last >= first
                && last <= n(&m["through"]),
            BAD,
        )?;
        let raw = get(&p, 8 * MB)?;
        need(
            raw.len() as u64 == n(&seg["bytes"])
                && hash(&raw) == file_digest
                && raw.ends_with(b"\n"),
            BAD,
        )?;
        let mut i = 0;
        let mut prev = (0, 0);
        for line in raw[..raw.len() - 1].split(|&b| b == b'\n') {
            need(line.len() < MB, BAD)?;
            let mut r = canonical(line)?;
            let seq = r["seq"].as_u64().ok_or(BAD)?;
            let ordinal = r["ordinal"].as_u64().ok_or(BAD)?;
            need(
                r["schema"] == "bc.lake-row/1"
                    && r["project"] == project
                    && (if m["reader_min"] == 3 && r["field"] == "_history" {
                        kind == "derived"
                    } else {
                        stream(id(&r["field"])?) == kind
                    })
                    && (seq, ordinal) > prev,
                BAD,
            )?;
            if i == 0 {
                need(seq == first && ordinal == n(&seg["ordinal_start"]), BAD)?
            }
            let d = r.as_object_mut().ok_or(BAD)?.remove("digest").ok_or(BAD)?;
            need(rows.len() < ROW_LIMIT, "LAKE_EXCEEDS_2000000_ROWS")?;
            need(
                digest(&r) == d && rows.insert((seq, ordinal), d).is_none(),
                BAD,
            )?;
            let x = match (r.as_object_mut().ok_or(BAD)?.remove("value"), r.get("blob")) {
                (Some(x), None) => x,
                (None, Some(blob)) => {
                    let bytes = object(blob, "value")?;
                    expanded = expanded.checked_add(bytes.len()).ok_or(BAD)?;
                    need(
                        expanded <= CLOSURE_LIMIT,
                        "LAKE_EXPANDED_BLOBS_EXCEED_1_GIB",
                    )?;
                    canonical(&bytes)?
                }
                _ => return Err(BAD.into()),
            };
            let field = if m["reader_min"] == 3 && r["field"] == "_history" {
                need(x["start"] == seq, BAD)?;
                "_history"
            } else {
                id(&r["field"])?
            };
            let k = r.get("key").ok_or(BAD)?;
            match m["containers"][field].as_str() {
                Some("scalar") if k.is_null() && scalars.remove(field) => state[field] = x,
                Some("object") => need(
                    state[field]
                        .as_object_mut()
                        .ok_or(BAD)?
                        .insert(k.as_str().ok_or(BAD)?.to_owned(), x)
                        .is_none(),
                    BAD,
                )?,
                Some("array") => need(
                    arrays
                        .entry(field.to_string())
                        .or_insert_with(BTreeMap::new)
                        .insert(k.as_u64().ok_or(BAD)?, x)
                        .is_none(),
                    BAD,
                )?,
                _ => return Err(BAD.into()),
            }
            i += 1;
            prev = (seq, ordinal);
        }
        need(
            prev == (last, n(&seg["ordinal_end"])) && i == n(&seg["lines"]),
            BAD,
        )?;
        counts[kind] = json!(n(&counts[kind]) + i);
    }
    need(counts == m["counts"] && scalars.is_empty(), BAD)?;
    for (field, items) in arrays {
        need(items.keys().copied().eq(0..items.len() as u64), BAD)?;
        state[field] = Value::Array(items.into_values().collect());
    }
    let cold_end = cold::extent(&state, &m, &objects)?;
    let mut members = Members::default();
    let mut page = 0;
    let pages = m.get("membership_pages");
    if let Some(list) = pages {
        need(
            m["membership"].is_null() && list.as_array().is_some_and(|v| v.len() > 1),
            BAD,
        )?;
    }
    let mut prior = 0;
    let mut index = 0;
    for ((seq, ordinal), d) in rows {
        if prior != seq {
            // A page row commits the entire closed range at its first sequence.
            need(
                seq > prior && (seq == prior + 1 || seq <= cold_end.saturating_add(1)),
                BAD,
            )?;
            prior = seq;
            index = 0;
        }
        need(index == ordinal, BAD)?;
        index += 1;
        if let Some(list) = pages {
            if members.full() {
                let bytes = members.close();
                need(bytes == object(&list[page], "membership-part")?, BAD)?;
                page += 1;
            }
        }
        members.push(seq, ordinal, sha(&d)?)?;
        need(members.page.len() <= MAX, "LAKE_OBJECT_EXCEEDS_64_MIB")?;
    }
    let tail = members.close();
    if let Some(list) = pages {
        need(
            page + 1 == list.as_array().ok_or(BAD)?.len()
                && tail == object(&list[page], "membership-part")?,
            BAD,
        )?;
    } else {
        need(tail == object(&m["membership"], "membership")?, BAD)?;
    }
    need(
        prior.max(cold_end) == n(&m["through"])
            && m["commit_root"] == format!("{:x}", sha2::Digest::finalize(members.hashes)),
        BAD,
    )?;
    need(
        m["state_root"] == root_digest(&state)?
            && m["through"] == state["seq"]
            && m["generation"] == state["generation"]
            && m["receipt_complete"]
                == state["effects"]
                    .as_object()
                    .is_some_and(|es| es.values().all(|e| e["state"] == "acknowledged"))
            && state["id"] == project
            && origin(&state)? == m["origin"]
            && m["config"] == digest(&state["draft"])
            && m["component"] == digest(&state["lock"])
            && m["rights"] == digest(&state["governance"]),
        BAD,
    )?;
    rights_ok(&state, false)?;
    if !local {
        check_clearance(root, &m, d, &verifier)?;
    }
    Ok(Bundle {
        state,
        manifest: m,
        working,
        pack,
    })
}
fn publish(root: &Path, dir: &Path, p: &Pack, expected: Option<&str>) -> R<(Bundle, usize, usize)> {
    let d = p.head.as_str();
    let mut reused = 0;
    let mut copied = 0;
    let current = || -> R<Option<String>> {
        if dir.join("HEAD").try_exists().map_err(|_| IO)? {
            Ok(Some(head(dir)?))
        } else {
            Ok(None)
        }
    };
    let before = current()?;
    need(
        before.as_deref() == expected || before.as_deref() == Some(d),
        "STALE_REV",
    )?;
    if p.dir != dir {
        for (path, len) in &p.files {
            let b = read(&p.dir.join(path), *len)?;
            need(b.len() == *len, BAD)?;
            if put(&dir.join(path), &b, false)? {
                copied += 1
            } else {
                reused += 1
            }
        }
    }
    let bundle = load_bundle(root, dir, d)?;
    if let Some(prior) = before.as_deref().filter(|old| *old != d) {
        let old = load_bundle(root, dir, prior)?;
        need(
            old.state["id"] == bundle.state["id"]
                && n(&old.manifest["through"]) <= n(&bundle.manifest["through"]),
            "STALE_REV",
        )?;
        cold::extends(&old.state, &bundle.state, &dir.join("objects/sha256"))?;
    }
    need(before == current()?, "STALE_REV")?;
    put(&dir.join("HEAD"), d.as_bytes(), true)?;
    Ok((bundle, reused, copied))
}
fn lake(root: &Path, s: &Value) -> R<PathBuf> {
    let binding = s["storage"]["lake"].as_str().unwrap_or("local");
    need(valid(binding), BAD)?;
    Ok(root.join("lake").join(binding).join(id(&s["id"])?))
}
fn pin(s: &mut Value, root: &Path, compact: Option<&Bundle>) -> R {
    let dir = lake(root, s)?;
    let state = compact.map_or(&*s, |b| &b.state);
    space::check(root, &dir, space::snapshot_growth(root, state)?)?;
    let pack = build(state, root, &dir, compact)?;
    let prior = s["lake_head"].as_str();
    // A crash may leave a verified successor published just before the
    // authoritative store commits the cursor. Never adopt a divergent head.
    let actual = if dir.join("HEAD").try_exists().map_err(|_| IO)? {
        Some(head(&dir)?)
    } else {
        None
    };
    let mut recovered = None;
    let mut adopted = None;
    if actual.as_deref() != prior {
        let ahead = actual.as_deref().ok_or(BAD)?;
        let orphan = load_bundle(root, &dir, ahead)?;
        need(
            orphan.state["id"] == s["id"]
                && orphan.state["lake_head"].as_str() == prior
                && orphan.state["generation"] == s["generation"]
                && orphan.manifest["rights"] == digest(&s["governance"])
                && orphan.manifest["signer"] == hex(&read(&root.join(".data/public"), 32)?),
            "DIVERGED_HISTORY",
        )?;
        cold::extends(&orphan.state, s, &root.join("history"))?;
        verify_bundle_history(&orphan)?;
        // Reuse an already durable closure only for the same verified prefix,
        // working file and omission set. A compaction has distinct packing.
        let target = &pack.head;
        let desired = canonical(&read(&dir.join(format!("manifests/{target}.json")), MB)?)?;
        if compact.is_none()
            && [
                "state_root",
                "working",
                "excluded",
                "commit_root",
                "through",
                "segments",
                "objects",
            ]
            .iter()
            .all(|k| desired[*k] == orphan.manifest[*k])
        {
            need(head(&dir)? == ahead, "STALE_REV")?;
            adopted = Some(orphan);
        } else {
            recovered = Some(orphan.manifest);
        }
    }
    let reused = adopted.is_some();
    let b = match adopted {
        Some(bundle) => bundle,
        None => publish(root, &dir, &pack, actual.as_deref())?.0,
    };
    if let Some(m) = recovered {
        let name = id(&m["snapshot"])?;
        s["snapshots"][name] =
            json!({"snapshot":name,"manifest":actual,"through":m["through"],"recovered":true});
    }
    let d = head(&dir)?;
    let m = b.manifest;
    need(d == digest(&m), "STALE_REV")?;
    #[cfg(test)]
    if tests::CUT_AFTER_HEAD.get() {
        // Isolated child test only. The parent checks both HEAD and the
        // durable owner database after the operating system releases the lock.
        std::process::exit(85);
    }
    let snap = id(&m["snapshot"])?;
    let result = json!({"snapshot":snap,"manifest":d,"through":m["through"],"commit_root":m["commit_root"],"state_root":m["state_root"],"excluded":m["excluded"],"signer":m["signer"]});
    s["snapshots"][snap] = result.clone();
    if reused {
        s["snapshots"][snap]["recovered"] = json!(true);
    }
    s["lake_head"] = json!(d);
    Ok(result)
}
fn pinned(root: &Path, s: &Value, a: &Value) -> R<Bundle> {
    let snap = id(&a["snapshot"])?;
    let rec = &s["snapshots"][snap];
    need(!rec.is_null(), "UNKNOWN_SNAPSHOT")?;
    let b = load_bundle(root, &lake(root, s)?, sha(&rec["manifest"])?)?;
    need(
        b.manifest["snapshot"] == snap && b.state["id"] == s["id"],
        BAD,
    )?;
    Ok(b)
}
fn copy_dir(root: &Path, binding: &str, name: &str) -> R<PathBuf> {
    need(valid(binding) && valid(name), "BINDING_REQUIRED")?;
    if binding == "local" {
        return Ok(root.join("files").join(name));
    }
    let base = root.join("backup").join(binding);
    regular(&base)?;
    need(base.is_dir(), "BINDING_REQUIRED")?;
    Ok(base.join(name))
}
fn transfer(b: &Bundle, a: &Value, root: &Path, op: &str, binding: &str) -> R {
    may_transfer(root, origin(&b.state)?)?;
    rights_ok(&b.state, true)?;
    let dest = id(&a["dest"])?;
    let dir = copy_dir(root, binding, dest)?;
    space::check(root, &dir, space::transfer_growth(&b.pack))?;
    let parent = if let Some(p) = a.get("parent") {
        Some(sha(p)?)
    } else {
        None
    };
    if op != "lake.sync" {
        regular(&dir)?;
        let intent = dir.join("COPY");
        let identity = b.pack.head.as_bytes();
        if dir.try_exists().map_err(|_| IO)? && dir.read_dir().map_err(|_| IO)?.next().is_some() {
            need(
                read(&intent, 64).ok().as_deref() == Some(identity),
                "DESTINATION_BUSY",
            )?;
        } else {
            put(&intent, identity, false)?;
        }
    }
    let (copy, reused, copied) = publish(root, &dir, &b.pack, parent)?;
    let d = head(&dir)?;
    need(copy.manifest == b.manifest, BAD)?;
    let mut r = json!({"manifest":d,"copied":copied,"reused":reused,"verified":true,"losses":b.manifest["excluded"]});
    if op == "backup.create" {
        r["backup"] = json!(dest);
        r["binding"] = json!(binding);
        r["independent_media_verified"] = json!(false)
    }
    if op == "project.export" {
        r["package"] = json!(dest)
    }
    if b.manifest["excluded"] != json!([]) {
        r["status"] = json!("partial")
    }
    Ok(r)
}
fn restore(b: Bundle, dest: &str, root: &Path) -> R {
    if b.state.get("_history").is_some() {
        cold::verify(&b)?;
    }
    space::check(
        root,
        &root.join("projects"),
        space::checkpoint_growth(&b.state)?,
    )?;
    if b.state.get("_history").is_some() {
        space::check(root, &root.join("history"), space::transfer_growth(&b.pack))?;
    }
    let mut p = b.state;
    may_transfer(root, origin(&p)?)?;
    need(
        !root
            .join("projects")
            .join(dest)
            .try_exists()
            .map_err(|_| IO)?,
        "DESTINATION_BUSY",
    )?;
    for part in cold::parts(&p)? {
        let bytes = cold::page(&b.pack.dir.join("objects/sha256"), part)?;
        put(
            &root.join("history").join(sha(&part["digest"])?),
            &bytes,
            false,
        )?;
    }
    let old = p["id"].clone();
    p["origin_project"] = b.manifest["origin"].clone();
    p["id"] = json!(dest);
    p["offline"] = json!(true);
    p["desired"] = json!("Stopped");
    p["state"] = json!("Stopped");
    p["parent"] = json!({"project":old,"snapshot":b.manifest["snapshot"],"state_root":b.manifest["state_root"]});
    p["generation"] = json!(n(&p["generation"]).checked_add(1).ok_or(BAD)?);
    p["snapshots"] = json!({});
    for k in [
        "lake_head",
        "worker_grant",
        "token",
        "grants",
        "retirement",
        "local_authority",
        "storage",
        "bindings",
        "worker",
        "service",
        "resume",
        "active_grants",
        "component_trust",
        "launch",
        "approvals",
    ] {
        p.as_object_mut().ok_or(BAD)?.remove(k);
    }
    if p.get("_history").is_none() {
        for k in ["decision_tally", "observation_root"] {
            p.as_object_mut().ok_or(BAD)?.remove(k);
        }
    }
    let mut result = json!({"project":dest,"revision":p["revision"],"parent":b.manifest["snapshot"],"case":"festival","missing":b.manifest["excluded"],"blocked":["DISPATCH_OFF","FRESH_GRANTS_REQUIRED"],"report":p["parent"],"_working":String::from_utf8(b.working).map_err(|_|"INVALID_UTF8")?});
    // Apply the same boundary to older snapshots. A verified source lock
    // identifies bytes, never permission or qualification in this copy.
    if p["packages"].is_object() {
        p["packages"] = projection::portable_packages(&p["packages"]);
        let pins = &p["packages"]["portable"];
        if let Some(lock) = pins["current"].as_str()
            && let Some(rows) = pins["locks"][lock].as_object()
            && !rows.is_empty()
        {
            result["blocked"]
                .as_array_mut()
                .ok_or(BAD)?
                .push(json!("PACKAGE_REVIEW_REQUIRED"));
            result["report"]["package_lock"] = json!(lock);
            result["report"]["package_pins"] = json!(rows);
        }
    }
    if let Some(records) = p["records"].as_object_mut() {
        records.retain(|_, r| r["schema"] != "bc.package-lock/1");
    }
    if b.manifest["excluded"] != json!([]) {
        result["status"] = json!("partial")
    }
    if p["draft"]["template"] == "watch/1" {
        result["case"] = json!("watch");
    } else if p["draft"]["template"] == crate::team::TEMPLATE {
        result["case"] = json!("team");
    }
    result["_project"] = p;
    Ok(result)
}
fn profile(a: &Value) -> R<&str> {
    let p = id(&a["profile"])?;
    need(
        matches!(p, "local" | "redb") || cfg!(all(unix, feature = "postgres")) && p == "postgres",
        "PROFILE_UNAVAILABLE",
    )?;
    Ok(if p == "redb" { "local" } else { p })
}
fn bind(s: &mut Value, a: &Value, root: &Path) -> R {
    need(s["state"] == "Stopped", "BUSY")?;
    let role = id(&a["role"])?;
    let binding = id(&a["binding"])?;
    let p = profile(a)?;
    need(
        matches!(role, "state" | "lake" | "backup") && a.get("secret_ref").is_none(),
        "BINDING_REQUIRED",
    )?;
    need(
        binding != "local" && s["storage"]["targets"].get(binding).is_none(),
        "DESTINATION_BUSY",
    )?;
    if p == "postgres" {
        need(role == "state", "PROFILE_UNAVAILABLE")?;
        #[cfg(all(unix, feature = "postgres"))]
        postgres::probe(root, binding, id(&s["id"])?)?;
    } else {
        let dir = root.join(role).join(binding);
        need(!dir.try_exists().map_err(|_| IO)?, "DESTINATION_BUSY")?;
        if role == "lake" {
            need(s.get("lake_head").is_none(), "PINNED_LAKE")?
        }
        mkdir(&dir)?;
        if role != "state" {
            s["storage"][role] = json!(binding)
        }
    }
    s["storage"]["targets"][binding] = json!({"role":role,"profile":p});
    Ok(json!({"binding":binding,"readiness":"ready","profile":p,"active":role!="state"}))
}
fn migrate(s: &mut Value, a: &Value, root: &Path) -> R {
    need(s["state"] == "Stopped" && s["desired"] == "Stopped", "BUSY")?;
    need(
        matches!(a["schema"].as_str(), Some("bc.project/1" | "bc.state/1")),
        "UNSUPPORTED_VERSION",
    )?;
    let source = id(&a["source"])?;
    let target = id(&a["target"])?;
    let p = profile(a)?;
    need(
        source != target && source == s["storage"]["active"].as_str().unwrap_or("local"),
        "STALE_REV",
    )?;
    let t = &s["storage"]["targets"][target];
    need(
        (target == "local" && p == "local") || (t["role"] == "state" && t["profile"] == p),
        "BINDING_REQUIRED",
    )?;
    need(
        s["storage"]["profile"] != "postgres" || p != "postgres",
        "PROFILE_UNAVAILABLE",
    )?;
    need(
        s.get("_history").is_none() || p == "local",
        "PROFILE_UNAVAILABLE",
    )?;
    let stage = if target != "local" && p == "local" {
        root.join("state").join(target)
    } else {
        root.to_owned()
    };
    space::check(root, &stage, space::checkpoint_growth(s)?)?;
    let b = pinned(root, s, a)?;
    need(
        b.state["state"] == "Stopped" && b.state["generation"] == s["generation"],
        "STALE_REV",
    )?;
    need(b.state.get("_history") == s.get("_history"), "STALE_REV")?;
    if s.get("_history").is_some() {
        cold::verify(&b)?;
    }
    for field in [
        "observations",
        "effects",
        "decisions",
        "deliveries",
        "reviews",
        "pending",
        "draft",
        "lock",
        "revision",
        "governance",
    ] {
        if field == "decisions" && s[field] != b.state[field] {
            // The lake expands hot, receipt-based decision rows. Comparing the
            // encoded representations directly rejects an equivalent snapshot.
            let hot = s[field].as_object().ok_or(BAD)?;
            need(
                b.state[field]
                    .as_object()
                    .is_some_and(|v| v.len() == hot.len()),
                "STALE_REV",
            )?;
            for (k, d) in hot {
                need(
                    crate::domain::full_decision(s, d)? == b.state[field][k],
                    "STALE_REV",
                )?;
            }
        } else {
            need(b.state[field] == s[field], "STALE_REV")?;
        }
    }
    may_transfer(root, origin(s)?)?;
    let generation = n(&s["generation"]) + 1;
    let report = json!({"source":source,"target":target,"generation":generation,"snapshot":a["snapshot"],"state_root":b.manifest["state_root"],"basis":s["head"],"through":s["seq"]});
    let migration = digest(&report);
    s["storage"]["retired"][source] = report.clone();
    s["storage"]["active"] = json!(target);
    s["storage"]["profile"] = json!(p);
    s["storage"]["migration"] = json!(migration);
    s["generation"] = json!(generation);
    if p == "local" && source != "local" && s["storage"]["targets"][source]["profile"] == "postgres"
    {
        s["storage"]["retire_pg"] = json!(source);
    }
    Ok(json!({"report":report,"active":target,"generation":generation,"migration":migration}))
}
/// The redb transaction is the atomic selector, including on cutover.
/// The selected payload itself resides on exactly one backend.
pub fn store(root: &Path, w: &Value) -> R {
    let mut local = w.clone();
    if let Some(map) = local["projects"].as_object_mut() {
        for (name, p) in map {
            if p["storage"]["profile"] == "postgres" {
                need(valid(name) && p["id"] == *name, BAD)?;
                #[cfg(all(unix, feature = "postgres"))]
                {
                    *p = postgres::save(root, p)?;
                }
                #[cfg(not(all(unix, feature = "postgres")))]
                return Err("PROFILE_UNAVAILABLE".into());
            } else if let Some(alias) = p["storage"]["active"].as_str().filter(|a| *a != "local") {
                need(valid(alias) && valid(name), BAD)?;
                let d = digest(p);
                let path = root.join("state").join(alias).join(name).join(&d);
                put(&path, p.to_string().as_bytes(), false)?;
                need(canonical(&read(&path, MAX)?)? == *p, BAD)?;
                *p = json!({"_local":alias,"digest":d,"id":name,"generation":p["generation"],"retire_pg":p["storage"]["retire_pg"]});
            }
        }
    }
    Ok(local)
}
pub fn committed(root: &Path, local: &Value) -> R<()> {
    for (name, p) in local["projects"].as_object().into_iter().flatten() {
        let retire = p.get("retire_pg").unwrap_or(&p["storage"]["retire_pg"]);
        if let Some(binding) = retire.as_str() {
            need(valid(binding) && valid(name), BAD)?;
            let marker = root.join(".data/retired").join(name).join(binding);
            if !marker.try_exists().map_err(|_| IO)? {
                #[cfg(all(unix, feature = "postgres"))]
                {
                    postgres::retire(root, binding, name)?;
                    put(&marker, b"retired", false)?;
                }
                #[cfg(not(all(unix, feature = "postgres")))]
                return Err("PROFILE_UNAVAILABLE".into());
            }
        }
    }
    Ok(())
}
pub fn fetch(root: &Path, w: &mut Value) -> R<()> {
    committed(root, w)?;
    if let Some(map) = w["projects"].as_object_mut() {
        for (name, p) in map {
            need(valid(name) && p["id"] == *name, BAD)?;
            if p.get("_postgres").is_some() {
                #[cfg(all(unix, feature = "postgres"))]
                {
                    *p = postgres::load(root, p)?;
                }
                #[cfg(not(all(unix, feature = "postgres")))]
                return Err("PROFILE_UNAVAILABLE".into());
            } else if let Some(alias) = p.get("_local") {
                let d = sha(&p["digest"])?;
                let path = root.join("state").join(id(alias)?).join(name).join(d);
                let bytes = read(&path, MAX)?;
                need(hash(&bytes) == d, BAD)?;
                let q = canonical(&bytes)?;
                need(q["id"] == *name && q["storage"]["active"] == *alias, BAD)?;
                *p = q;
            }
        }
    }
    Ok(())
}
pub fn handle(op: &str, a: &Value, s: &mut Value, root: &Path) -> R {
    allowed(root, s, op)?;
    match op {
        "rights.record" | "retention.apply" => govern(op, a, s, root),
        "storage.inspect" => space::inspect(s, a, root),
        "storage.bind" => bind(s, a, root),
        "storage.migrate" => migrate(s, a, root),
        "lake.append" => match (
            a.get("record"),
            a.get("adapter").and_then(Value::as_str),
            a.get("context"),
        ) {
            (Some(r), None, None) => chain::append(s, r.clone()),
            (Some(r), Some("team/1"), c) => chain::append_team(s, r, c.unwrap_or(&json!({}))),
            (None, Some("core/1"), None) => chain::backfill(s),
            (_, Some(v), _) if !matches!(v, "team/1" | "core/1") => {
                Err("UNSUPPORTED_VERSION".into())
            }
            _ => Err("INVALID_FIELD".into()),
        },
        "lake.withdraw" => chain::withdraw(s, a),
        "lake.query" => {
            let mut q = a.clone();
            q["project"] = a
                .get("lineage")
                .cloned()
                .unwrap_or(json!(chain::lineage(s)?));
            chain::query(s, &q)
        }
        "snapshot.create" => {
            let frontier = s["commits"]
                .as_array()
                .and_then(|rows| rows.last())
                .and_then(|row| row["seq"].as_u64())
                .or_else(|| s["_history"].as_array()?.last()?["through"].as_u64())
                .unwrap_or(n(&s["seq"]));
            if let Some(t) = a.get("through") {
                if n(t) != frontier {
                    return s["snapshots"]
                        .as_object()
                        .into_iter()
                        .flat_map(|m| m.values())
                        .find(|r| r["through"] == *t)
                        .cloned()
                        .ok_or("NO_CLOSED_BOUNDARY".into());
                }
            }
            // The caller has allocated the next command sequence. Snapshot
            // only the previous committed prefix, excluding this command.
            let reserved = std::mem::replace(&mut s["seq"], json!(frontier));
            let answer = pin(s, root, None);
            s["seq"] = reserved;
            answer
        }
        "snapshot.verify" => {
            let b = if s["snapshots"].get(id(&a["snapshot"])?).is_some() {
                pinned(root, s, a)?
            } else {
                let directory = root.join("files").join(id(&a["snapshot"])?);
                let b = load_bundle(root, &directory, &head(&directory)?)?;
                need(s["id"].is_null() || b.state["id"] == s["id"], "FORBIDDEN")?;
                b
            };
            let mut result = json!({"integrity":"verified","through":b.manifest["through"],"state_root":b.manifest["state_root"],"missing":b.manifest["excluded"],"diff":[]});
            if a["depth"] == "semantic" {
                verify_bundle_history(&b)?;
                if s["actor"] == "owner"
                    && b.manifest["project"] == s["id"]
                    && b.manifest["rights"] == digest(&s["governance"])
                    && rights_ok(s, true).is_ok()
                    && may_transfer(root, origin(s)?).is_ok()
                {
                    result["withdrawal_check"] =
                        clearance(root, &b.manifest, &digest(&b.manifest), crate::millis())?;
                }
            }
            Ok(result)
        }
        "lake.compact" => {
            let b = pinned(root, s, a)?;
            need(
                a["partitions"].as_array().is_some_and(|f| {
                    f.iter().all(|v| {
                        matches!(
                            v.as_str(),
                            Some(
                                "all"
                                    | "commits"
                                    | "derived"
                                    | "observations"
                                    | "effects"
                                    | "governance"
                                    | "decisions"
                                    | "learning"
                            )
                        )
                    })
                }),
                "UNKNOWN_PARTITION",
            )?;
            let out = pin(s, root, Some(&b))?;
            need(
                out["commit_root"] == b.manifest["commit_root"]
                    && out["state_root"] == b.manifest["state_root"],
                BAD,
            )?;
            Ok(
                json!({"replacement":out["snapshot"],"equivalence":out["commit_root"],"manifest":out["manifest"],"retained":a["snapshot"]}),
            )
        }
        "project.export" if a.get("batch_size").is_some() => batch(root, s, a, 0),
        "project.export" | "backup.create" | "lake.sync" => {
            let binding = if op == "backup.create" {
                s["storage"]["backup"].as_str().unwrap_or("local")
            } else {
                "local"
            };
            let b = pinned(root, s, a)?;
            let r = transfer(&b, a, root, op, binding)?;
            if s.get("ledger").is_some() {
                // Every copy that may hold ledger records is reported on withdrawal.
                chain::note_copy(
                    s,
                    op.replace('.', "-").as_str(),
                    id(&a["dest"])?,
                    n(&b.manifest["through"]),
                )?;
            }
            Ok(r)
        }
        "project.fork" => restore(pinned(root, s, a)?, id(&a["dest"])?, root),
        "project.import" | "backup.restore" => {
            let key = if op == "project.import" {
                "source"
            } else {
                "backup"
            };
            let binding = if op == "backup.restore" {
                id(&a["binding"])?
            } else {
                "local"
            };
            let dir = copy_dir(root, binding, id(&a[key])?)?;
            let b = load_bundle(root, &dir, &head(&dir)?)?;
            if b.state.get("_history").is_none() {
                verify_history(&b.state)?;
            }
            restore(b, id(&a["dest"])?, root)
        }
        _ => Err("UNKNOWN_OPERATION".into()),
    }
}
fn verify_bundle_history(b: &Bundle) -> R<()> {
    if b.state.get("_history").is_some() {
        cold::verify(b)
    } else {
        verify_history(&b.state)
    }
}
fn verify_history(s: &Value) -> R<()> {
    let mut prefixes = BTreeMap::new();
    for decision in s["decisions"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        if let Some(pin) = decision.get("_prefix") {
            let count = pin["count"].as_u64().ok_or(BAD)?;
            let root = sha(&pin["root"])?;
            let seq = decision["seq"].as_u64().ok_or(BAD)?;
            need(
                count > 0
                    && pin.as_object().is_some_and(|v| v.len() == 2)
                    && ["visible", "used", "values", "excluded", "_basis"]
                        .iter()
                        .all(|field| decision.get(*field).is_none()),
                BAD,
            )?;
            let (saved, min, max) = prefixes.entry(count).or_insert((root, seq, seq));
            need(*saved == root, BAD)?;
            *min = (*min).min(seq);
            *max = (*max).max(seq);
        }
    }
    if !prefixes.is_empty() {
        let rows = s["observations"].as_array().ok_or(BAD)?;
        let mut root = String::new();
        let mut prior = 0;
        for (i, row) in rows.iter().enumerate() {
            let seq = row["seq"].as_u64().ok_or(BAD)?;
            need(seq >= prior, BAD)?;
            prior = seq;
            root = digest(&json!([root, row]));
            if let Some((expected, min, max)) = prefixes.remove(&(i as u64 + 1)) {
                need(
                    root == expected
                        && seq <= min
                        && rows.get(i + 1).is_none_or(|o| n(&o["seq"]) > max),
                    BAD,
                )?;
            }
        }
        need(prefixes.is_empty(), BAD)?;
    }
    let mut prior = Value::Null;
    let mut last = 0;
    for row in s["commits"].as_array().ok_or(BAD)? {
        let mut v = row.clone();
        let expected = v.as_object_mut().ok_or(BAD)?.remove("digest").ok_or(BAD)?;
        need(
            digest(&v) == expected && v["previous"] == prior && n(&v["seq"]) == last + 1,
            BAD,
        )?;
        prior = expected;
        last = n(&v["seq"]);
    }
    need(s["head"] == prior && last == n(&s["seq"]), BAD)?;
    for (k, e) in s["effects"].as_object().into_iter().flatten() {
        if e["sink"] == "journal" {
            let d = &s["decisions"][id(&e["decision"])?];
            need(
                e["key"] == *k && !d.is_null() && e["payload_digest"] == digest(d),
                BAD,
            )?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests;
