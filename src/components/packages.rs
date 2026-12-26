//! Host side of `bc.package/1`: owner-controlled package files, the four
//! separate answers, project-local bindings for many named packages, the
//! lock, the qualification matrix and capability invocation (data packs and
//! WebAssembly modules in process, native modules over protocol 2).
//!
//! A WebAssembly module runs in `sandbox`, on every host, with nothing to reach.
//! Native modules are trusted same-user code. The child gets an empty
//! environment and a private empty directory, nothing more. No memory or
//! network isolation is claimed or enforced for them.
use super::pkgcore::{self as core, CallCheck, Package};
use super::*;
use ed25519_dalek::{Signature, VerifyingKey};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const CORE: &str = env!("CARGO_PKG_VERSION");
const SIGNATURE: &str = "bc.package-signature/1";
const ENTITLEMENT: &str = "bc.entitlement/1";
const PUBLISHER_KEY: &str = "bc.publisher-key/1";
const LOCK: &str = "bc.package-lock/1";
const QUALIFICATION: &str = "bc.qualification/1";

fn advice(code: &str) -> Option<(&'static str, &'static str)> {
    Some(match code {
        "ENTITLEMENT_REQUIRED" | "RIGHT_MISSING" => (
            "This release requires a valid local right for this edition.",
            "Restore the proof issued for the exact publisher, package and edition. Preview the binding again if the proof changed.",
        ),
        "ENTITLEMENT_EXPIRED" => (
            "The local entitlement has expired.",
            "Recover a current proof for this edition and preview it again.",
        ),
        "COMPONENT_WITHDRAWN" => (
            "The publisher withdrew this release. Earlier receipts remain readable.",
            "Review the withdrawal reason in package.list and choose a supported provider or roll back.",
        ),
        "BINDING_REQUIRED" => (
            "This project has no active binding for that package.",
            "Inspect package.list. Test the file, then use package.preview and an approved package.apply.",
        ),
        "HOST_INCOMPATIBLE" => (
            "This release does not support the current host.",
            "Use a release of the package built for this host, or a host inside its range.",
        ),
        "MISSING_DEPENDENCY" => (
            "This project is missing a required package or version.",
            "Install the dependency within its required range, then test the dependent release.",
        ),
        "TYPE_DIGEST_MISMATCH" | "EDITION_MISMATCH" => (
            "The provider's type or edition differs from the pinned release.",
            "Restore the intended dependency or rebuild and test the consumer against a reviewed new version.",
        ),
        _ => return None,
    })
}
const FREE_PATH: &str =
    "Keep the free project. Omit this node and mark any answer that depends on it incomplete.";

pub(crate) fn explain_refusal(code: &str, error: &mut V) {
    if let Some((message, remedy)) = advice(code) {
        if error["detail"].is_null() {
            error["message"] = json!(message);
        }
        error["explanation"] = json!(message);
        error["remedy"] = json!(remedy);
        error["free_path"] = json!(FREE_PATH);
        error["retry"] = json!("amend");
    }
}
pub(crate) fn finding(code: &str, name: &str, explanation: &str, remedy: &str) -> V {
    let mut f = json!({"code":code,"name":name,"explanation":explanation,"remedy":remedy});
    if let Some((message, action)) = advice(code) {
        // Preserve the exact binding or file details beside the common
        // explanation, remedy and free path used for call-time refusals.
        f["detail"] = json!(explanation);
        f["suggestion"] = json!(remedy);
        f["explanation"] = json!(message);
        f["remedy"] = json!(action);
        f["free_path"] = json!(FREE_PATH);
    }
    f
}

// ---------- reading owner-controlled files ----------

fn files_dir(root: &Path) -> std::path::PathBuf {
    root.join("files")
}
/// Read and fully verify a package file by its local alias.
pub(crate) fn load(root: &Path, alias: &str) -> R<(Package, Vec<u8>)> {
    require(valid(alias), "INVALID_ID")?;
    let bytes = trust::read(&files_dir(root), alias, core::MAX_PACKAGE as u64)?;
    let p = core::decode_package(&bytes)?;
    Ok((p, bytes))
}
fn read_json(dir: &Path, alias: &str, limit: u64) -> R {
    let b = trust::read(dir, alias, limit)?;
    crate::compat::wire::parse_exact(&b, false)
}
fn hex<const N: usize>(s: &str) -> R<[u8; N]> {
    require(
        s.len() == N * 2
            && s.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
        "INTEGRITY",
    )?;
    let mut out = [0; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| "INTEGRITY")?;
    }
    Ok(out)
}
/// Verify an Ed25519 signature over the canonical document without its
/// `signature` field, against an owner-pinned publisher key.
fn signed_by(root: &Path, doc: &V, publisher: &str) -> R<&'static str> {
    let key_id = id(&doc["key_id"])?;
    let Ok(pin) = read_json(&root.join("publishers"), key_id, 4096) else {
        return Ok("unverified");
    };
    signed_with(&pin, doc, publisher)
}
fn signed_with(pin: &V, doc: &V, publisher: &str) -> R<&'static str> {
    let t = now();
    if pin["schema"] != PUBLISHER_KEY || pin["publisher"] != publisher || pin["revoked"] != false {
        return Ok("invalid");
    }
    let mut body = doc.clone();
    body.as_object_mut().ok_or("MALFORMED")?.remove("signature");
    let sig = Signature::from_bytes(&hex::<64>(txt(&doc["signature"]))?);
    let vk =
        VerifyingKey::from_bytes(&hex::<32>(txt(&pin["public_key"]))?).map_err(|_| "INTEGRITY")?;
    if vk.verify_strict(body.to_string().as_bytes(), &sig).is_err() {
        return Ok("invalid");
    }
    if !valid_time(txt(&pin["expires"])) || txt(&pin["expires"]) <= t.as_str() {
        return Ok("expired");
    }
    Ok("verified")
}
/// Whether `sig` is this key's signature over exactly this package, before
/// anything is copied into a project.
pub(crate) fn vouched(pin: &V, sig: &V, p: &Package) -> bool {
    sig["schema"] == SIGNATURE
        && sig["package"] == p.digest
        && sig["publisher"] == p.manifest["publisher"]
        && signed_with(pin, sig, txt(&p.manifest["publisher"])) == Ok("verified")
}
/// Whether a license proof names this package and edition.
pub(crate) fn covers(e: &V, m: &V) -> bool {
    e["schema"] == ENTITLEMENT
        && e["package"] == core::identity(m)
        && e["publisher"] == m["publisher"]
        && e["edition"] == m["edition"]
}
/// Whether a license proof was signed with this key and is still in force.
pub(crate) fn proven(pin: &V, e: &V) -> bool {
    e["schema"] == ENTITLEMENT
        && e["expires"]
            .as_str()
            .is_none_or(|t| valid_time(t) && t > now().as_str())
        && signed_with(pin, e, txt(&e["publisher"])) == Ok("verified")
}
/// Why this program can't run the package, if it can't.
pub(crate) fn unfit(m: &V) -> Option<V> {
    host_compatible(m)
}

// ---------- the four answers ----------

/// Authenticity: a publisher signature beside the package (`<alias>.sig`).
fn authenticity(root: &Path, alias: &str, p: &Package) -> R<String> {
    let Ok(sig) = read_json(&files_dir(root), &format!("{alias}.sig"), 4096) else {
        return Ok("unverified".into());
    };
    if sig["schema"] != SIGNATURE
        || sig["package"] != p.digest
        || sig["publisher"] != p.manifest["publisher"]
    {
        return Ok("invalid".into());
    }
    Ok(
        match signed_by(root, &sig, txt(&p.manifest["publisher"]))? {
            "verified" => format!("publisher-verified:{}", txt(&sig["key_id"])),
            other => other.into(),
        },
    )
}
/// Entitlement: only for licensed packages. A local signed proof naming the
/// package and edition. Checkout, prices and customers are not host facts.
fn entitlement(root: &Path, m: &V, reference: Option<&str>) -> R<(String, V)> {
    if m["rights"]["access"] == "free" {
        return Ok(("free".into(), V::Null));
    }
    let Some(alias) = reference else {
        return Ok(("missing".into(), V::Null));
    };
    let Ok(bytes) = trust::read(&root.join("entitlements"), alias, 8192) else {
        return Ok(("missing".into(), V::Null));
    };
    let e = crate::compat::wire::parse_exact(&bytes, false)?;
    let r = json!({"ref":alias,"digest":hash(&bytes)});
    if !covers(&e, m) {
        return Ok(("invalid".into(), r));
    }
    if let Some(exp) = e["expires"].as_str() {
        if !valid_time(exp) || exp <= now().as_str() {
            return Ok(("expired".into(), r));
        }
    }
    Ok((
        match signed_by(root, &e, txt(&m["publisher"]))? {
            "verified" => "entitled".into(),
            "expired" => "expired".into(),
            // An unpinned, revoked or wrong key cannot prove a right.
            _ => "invalid".into(),
        },
        r,
    ))
}
pub(crate) fn requested_permissions(m: &V) -> Vec<V> {
    let mut all: Vec<V> = vec![];
    for c in m["capabilities"].as_array().into_iter().flatten() {
        for p in c["permissions"].as_array().into_iter().flatten() {
            if !all.contains(p) {
                all.push(p.clone());
            }
        }
    }
    all.sort_by_key(|p| p.to_string());
    all
}
fn permission(m: &V, approve: &V) -> &'static str {
    if !approve.is_object() {
        return "withheld";
    }
    let given = approve["permissions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if requested_permissions(m).iter().all(|p| given.contains(p))
        && approve["isolation"] == m["isolation"]
    {
        "granted"
    } else {
        "insufficient"
    }
}
/// The native modules this host can start. Only Linux on x86-64 has a runner.
const NATIVE: Option<&str> = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some(TARGET)
} else {
    None
};
/// Which of the package's targets this host runs, or None when it has none.
/// Inert packages have no code, and any host evaluates their rules.
fn target_here(m: &V) -> Option<&'static str> {
    let has = |t: &str| {
        m["targets"]
            .as_array()
            .is_some_and(|all| all.contains(&json!(t)))
    };
    if has(core::WASM) {
        Some(core::WASM)
    } else if has("any") {
        Some(TARGET)
    } else {
        NATIVE.filter(|t| has(t))
    }
}
fn host_compatible(m: &V) -> Option<V> {
    if m["host"]["api"] != 1 || !core::in_range(CORE, &m["host"]["core"]) {
        return Some(finding(
            "HOST_INCOMPATIBLE",
            "",
            &format!(
                "The package asks for host {} and API {}. This host is {CORE}, API 1.",
                m["host"]["core"], m["host"]["api"]
            ),
            "Use a release of the package built for this host, or a host inside its range.",
        ));
    }
    if target_here(m).is_none() {
        return Some(finding(
            "TARGET_UNSUPPORTED",
            "",
            &format!(
                "The package carries code for {} only. This host is {}.",
                m["targets"],
                NATIVE.unwrap_or("another system")
            ),
            "Ask the author for a build for this target, or use a data-only package.",
        ));
    }
    None
}
fn deps_key(s: &V, m: &V) -> V {
    let mut deps = json!({});
    for d in m["dependencies"].as_array().into_iter().flatten() {
        for b in s["packages"]["bindings"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|x| x.1)
        {
            if b["package"] == d["package"] {
                deps[txt(&d["package"])] = b["manifest"].clone();
            }
        }
    }
    deps
}

// Read each producing package at most once. The copy of a schema inside its
// consumer is useful for offline inspection but never proves ownership.
fn import_issues(root: &Path, bindings: &V, m: &V) -> Vec<(String, String, String)> {
    let mut loaded = Map::new();
    let mut issues = vec![];
    for pin in m["imports"].as_array().into_iter().flatten() {
        let package = txt(&pin["package"]);
        let producer = loaded.entry(package).or_insert_with(|| -> R {
            let b = bindings
                .as_object()
                .into_iter()
                .flatten()
                .map(|(_, v)| v)
                .find(|b| b["package"] == package && b["kind"] == "package")
                .ok_or("MISSING_DEPENDENCY")?;
            let (p, _) = load(root, source_alias(b)).map_err(|_| "STALE_STATE")?;
            require(
                p.digest == b["manifest"] && p.download == b["download"],
                "STALE_STATE",
            )?;
            let d = m["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|d| d["package"] == package)
                .ok_or("MISSING_DEPENDENCY")?;
            require(
                core::in_range(txt(&p.manifest["version"]), &d["range"]),
                "MISSING_DEPENDENCY",
            )?;
            Ok(p.manifest)
        });
        let result = match producer {
            Ok(producer) => core::verify_import(pin, producer),
            Err(code) => Err(code.clone()),
        };
        if let Err(code) = result {
            issues.push((
                code,
                package.to_owned(),
                txt(&pin["definition"]["id"]).to_owned(),
            ));
        }
    }
    issues
}
fn verify_imports(root: &Path, s: &V, m: &V) -> R<()> {
    if let Some((code, _, _)) = import_issues(root, &s["packages"]["bindings"], m)
        .into_iter()
        .next()
    {
        return Err(code);
    }
    Ok(())
}
fn claim_key(s: &V, p: &Package) -> R<V> {
    let m = &p.manifest;
    let target = target_here(m).unwrap_or(TARGET);
    let exe = core::module_targets(m)
        .contains(target)
        .then(|| module_bytes(p).map(core::sha256_hex))
        .transpose()?;
    let suite = core::part(m, txt(&m["evaluation"]["suite"])).ok_or("CHECKS_REQUIRED")?;
    Ok(
        json!({"package":core::identity(m),"version":m["version"],"manifest":p.digest,"download":p.download,
        "executable":exe,"host_build":host_hash()?,"core":CORE,"target":target,
        "suite":core::sha256_hex(&p.files[txt(&suite["file"])]),"dependencies":deps_key(s, m)}),
    )
}
fn qualified(s: &V, p: &Package) -> R<&'static str> {
    let claim = digest(&claim_key(s, p)?);
    Ok(match s["packages"]["matrix"][&claim]["status"].as_str() {
        Some("passed") => "compatible",
        Some(_) => "incompatible",
        None => "unknown",
    })
}

// ---------- invocation ----------

fn module_bytes(p: &Package) -> R<&[u8]> {
    let target = target_here(&p.manifest).ok_or("TARGET_UNSUPPORTED")?;
    let part = p.manifest["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["role"] == "module" && x["target"] == target)
        .ok_or("TARGET_UNSUPPORTED")?;
    Ok(p.files.get(txt(&part["file"])).ok_or("INTEGRITY")?)
}
fn data_parts(p: &Package, cap: &V) -> R {
    let mut out = json!({});
    for name in cap["execution"]["data"].as_array().into_iter().flatten() {
        out[txt(name)] = core::part_json(&p.manifest, &p.files, txt(name))?;
    }
    Ok(out)
}
/// Run one call. `Ok` is a checked `bc.node-result/1`; `Err` is a host refusal.
pub(crate) fn run(p: &Package, cap: &V, call: &V, scratch: &Path) -> R {
    run_from(p, cap, call, scratch, Instant::now())
}

fn run_from(p: &Package, cap: &V, call: &V, scratch: &Path, started: Instant) -> R {
    let wall = Duration::from_millis(cap["limits"]["wall_ms"].as_u64().unwrap_or(2000).min(2000));
    require(started.elapsed() < wall, "TIMEOUT")?;
    let own = core::declared_types(&p.manifest);
    let call = &core::with_config_defaults(cap, &own, call);
    match core::check_call(cap, &own, call)? {
        CallCheck::Missing(ports) => return Ok(core::incomplete(&ports)),
        CallCheck::Ready => {}
    }
    if cap["execution"]["kind"] == "data" {
        let result = core::run_data(&p.manifest, &p.files, cap, call)?;
        require(started.elapsed() <= wall, "TIMEOUT")?;
        return Ok(result);
    }
    let exe = module_bytes(p)?;
    if p.manifest["isolation"] == "sandboxed" {
        let result = sandboxed(exe, cap, call, started + wall)?;
        core::check_result(cap, &own, &result)?;
        return Ok(result);
    }
    let frame = core::frame_call(
        &p.digest,
        &core::sha256_hex(exe),
        cap,
        &data_parts(p, cap)?,
        &unique(),
        call,
    );
    let reply = spawn(exe, &frame, cap, scratch, started)?;
    let result = core::frame_result(&frame, &reply)?;
    core::check_result(cap, &own, &result)?;
    Ok(result)
}
/// Run a WebAssembly module on one checked call, within its declared limits.
fn sandboxed(module: &[u8], cap: &V, call: &V, deadline: Instant) -> R {
    let limit =
        |name: &str, ceiling: u64| cap["limits"][name].as_u64().unwrap_or(ceiling).min(ceiling);
    let limits = sandbox::Limits {
        memory_mib: limit("memory_mib", 64) as usize,
        output_bytes: limit("output_bytes", 8192) as usize,
        deadline,
    };
    let bytes = sandbox::call(module, call.to_string().as_bytes(), &limits)?;
    core::decode_result(&bytes)
}
fn unique() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "inv-{}-{t}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}
#[cfg(not(target_os = "linux"))]
fn spawn(_: &[u8], _: &V, _: &V, _: &Path, _: Instant) -> R {
    Err("PROFILE_UNAVAILABLE".into())
}
/// Start a fresh child from the exact verified bytes, send one frame, read
/// one bounded frame, enforce the wall budget and discard the instance.
#[cfg(target_os = "linux")]
fn spawn(exe: &[u8], frame: &V, cap: &V, scratch: &Path, start: Instant) -> R {
    use std::fs::{File, OpenOptions};
    use std::os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, OpenOptionsExt},
    };
    let wall = Duration::from_millis(cap["limits"]["wall_ms"].as_u64().unwrap_or(2000).min(2000));
    let out_limit = cap["limits"]["output_bytes"]
        .as_u64()
        .unwrap_or(8192)
        .min(8192) as usize
        + 1024;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(scratch)
        .map_err(|_| "STORE_UNAVAILABLE")?;
    let dir = scratch.join(unique());
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|_| "BUSY")?;
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let guard = Scratch(dir.clone());
    let image = dir.join("module");
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o500)
        .open(&image)
        .map_err(|_| "STORE_UNAVAILABLE")?;
    f.write_all(exe).map_err(|_| "STORE_UNAVAILABLE")?;
    drop(f);
    let held = File::open(&image).map_err(|_| "INTEGRITY")?;
    fs::remove_file(&image).map_err(|_| "INTEGRITY")?;
    let mut check = vec![];
    (&held)
        .take(exe.len() as u64 + 1)
        .read_to_end(&mut check)
        .map_err(|_| "INTEGRITY")?;
    require(check == exe, "INTEGRITY")?;
    drop(check);
    let work = dir.join("work");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&work)
        .map_err(|_| "BUSY")?;
    // Verification and staging consume the same attempt as the child.
    require(start.elapsed() < wall, "TIMEOUT")?;
    let mut child = Command::new(format!("/proc/self/fd/{}", held.as_raw_fd()))
        .current_dir(&work)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "MODULE_FAILED")?;
    let mut input = child.stdin.take().ok_or("PIPE")?;
    let mut output = child.stdout.take().ok_or("PIPE")?;
    let bytes = core::encode_frame(frame);
    let sender = thread::spawn(move || input.write_all(&bytes));
    let receiver = thread::spawn(move || {
        let mut b = vec![];
        let r = (&mut output).take(out_limit as u64 + 1).read_to_end(&mut b);
        r.map(|_| b)
    });
    loop {
        if start.elapsed() >= wall {
            let _ = child.kill();
            let _ = child.wait();
            drop(guard);
            return Err("TIMEOUT".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if receiver.is_finished() => {
                let _ = sender.join();
                let got = receiver.join().map_err(|_| "PIPE")?.map_err(|_| "PIPE")?;
                drop(guard);
                require(status.success(), "MODULE_FAILED")?;
                require(got.len() <= out_limit, "OUTPUT_LIMIT")?;
                return core::decode_frame(&got, out_limit);
            }
            Ok(None) if receiver.is_finished() => {
                // The child closed its output but keeps running: give it the rest of its budget.
                thread::sleep(Duration::from_millis(1));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("PIPE".into());
            }
            _ => thread::sleep(Duration::from_millis(1)),
        }
    }
}

// ---------- operations ----------

fn answers(root: &Path, s: &V, alias: &str, p: &Package, approve: &V, ent_ref: Option<&str>) -> R {
    let m = &p.manifest;
    let compat = if host_compatible(m).is_some() {
        "incompatible"
    } else if verify_imports(root, s, m).is_err() {
        "unknown"
    } else {
        qualified(s, p)?
    };
    let (ent, _) = entitlement(root, m, ent_ref)?;
    Ok(
        json!({"compatibility":compat,"authenticity":authenticity(root, alias, p)?,"entitlement":ent,"permission":permission(m, approve)}),
    )
}
fn isolation_text(m: &V) -> &'static str {
    if m["isolation"] == "inert" {
        "Inert data evaluated by Core's Rust rules evaluator. No code from the package runs."
    } else if m["isolation"] == "sandboxed" {
        "WebAssembly run inside Core, the same on every computer. It has no way to reach files, the network, the clock or other programs. Core enforces its time, memory and message limits."
    } else {
        "Trusted same-user native code. It can read this user's files and open the network. Core gives it an empty environment and a private empty directory, and enforces the wall-time and message limits only."
    }
}
fn inspect(a: &V, s: &V, root: &Path) -> R {
    let alias = id(&a["source"])?;
    let (p, _) = load(root, alias)?;
    if let Some(expect) = a.get("expect") {
        require(trust::is_hash(txt(expect)), "INVALID_HASH")?;
        require(*expect == p.download, "DIGEST_MISMATCH")?;
    }
    let m = &p.manifest;
    let mut findings = vec![];
    if let Some(f) = host_compatible(m) {
        findings.push(f);
    }
    Ok(json!({"manifest":m,"digest":p.digest,"download":p.download,
        "answers":answers(root, s, alias, &p, &V::Null, None)?,
        "findings":findings,"isolation":isolation_text(m)}))
}

fn test(a: &V, s: &mut V, root: &Path) -> R {
    require(
        !matches!(txt(&s["state"]), "Running" | "Starting" | "Recovering"),
        "BOUNDARY_REQUIRED",
    )?;
    let alias = id(&a["source"])?;
    let (p, _) = load(root, alias)?;
    // The usual name for this host also stands for a module it runs itself.
    require(
        a["target"] == TARGET || target_here(&p.manifest).is_some_and(|t| a["target"] == t),
        "UNSUPPORTED_TARGET",
    )?;
    if let Some(expected) = a.get("expect") {
        require(*expected == p.download, "DIGEST_MISMATCH")?;
    }
    let m = &p.manifest;
    if let Some(f) = host_compatible(m) {
        return Err(txt(&f["code"]).into());
    }
    verify_imports(root, s, m)?;
    let suite = core::part(m, txt(&m["evaluation"]["suite"])).ok_or("CHECKS_REQUIRED")?;
    let cases = core::parse_doc(&p.files[txt(&suite["file"])])?;
    let scratch = root.join("cache").join("runs");
    let mut failures = vec![];
    let mut observed = vec![];
    let started = Instant::now();
    for case in cases["cases"].as_array().into_iter().flatten() {
        let cap_name = case.get("capability").unwrap_or(&cases["capability"]);
        let cap = core::capability(m, txt(cap_name)).ok_or("CHECKS_REQUIRED")?;
        let outcome =
            core::complete_call(cap, &case["call"]).and_then(|call| run(&p, cap, &call, &scratch));
        if let Some(why) = core::case_failure(case, &outcome) {
            failures.push(json!({"id":case["id"],"message":why}));
        }
        observed.push(json!({"id":case["id"],"outcome":match &outcome { Ok(r) => json!({"result_digest":digest(r),"status":r["status"]}), Err(e) => json!({"refused":e}) }}));
    }
    let key = claim_key(s, &p)?;
    let claim = digest(&key);
    let status = if failures.is_empty() {
        "passed"
    } else {
        "failed"
    };
    let report = json!({"key":key,"observed":observed,"failures":failures,"elapsed_ms":started.elapsed().as_millis() as u64});
    let row = json!({"schema":QUALIFICATION,"claim":claim,"key":key,"run":digest(&report),"status":status,
        "cases":observed.len(),"failures":failures,"at":now()});
    s["packages"]["matrix"][&claim] = row.clone();
    Ok(
        json!({"report":digest(&report),"claim":claim,"status":status,"passed":observed.len() - failures.len(),"failures":failures,"row":row}),
    )
}

fn lock_doc(project: &str, bindings: &V) -> V {
    let entries: Vec<V> = bindings
        .as_object()
        .into_iter()
        .flatten()
        .map(|(_, b)| projected(b, "name kind package version edition manifest download source entitlement_ref authenticity permissions types capabilities dependencies withdrawn"))
        .collect();
    json!({"schema":LOCK,"project":project,"entries":entries})
}
fn entry(name: &str, alias: &str, p: &Package, approve: &V, ent: &V, auth: &str, s: &V) -> V {
    let m = &p.manifest;
    let own = core::declared_types(m);
    let mut types = json!({});
    let host = core::host_types();
    for t in core::referenced_types(m) {
        if let Some(schema) = core::lookup_type(&t, &own, &host) {
            types[&t] = json!(digest(schema));
        }
    }
    let caps: Vec<V> = m["capabilities"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| json!({"name":c["name"],"version":c["version"],"kind":c["execution"]["kind"]}))
        .collect();
    json!({"name":name,"kind":"package","package":core::identity(m),"version":m["version"],"edition":m["edition"],
        "manifest":p.digest,"download":p.download,"source":format!("files/{alias}"),"access":m["rights"]["access"],
        "entitlement_ref":ent,"authenticity":auth,"permissions":approve["permissions"],"isolation":m["isolation"],
        "types":types,"capabilities":caps,"dependencies":deps_key(s, m),"enabled":true})
}
fn source_alias(b: &V) -> &str {
    txt(&b["source"]).strip_prefix("files/").unwrap_or_default()
}
/// Bytes on disk still match what was bound.
fn fresh(root: &Path, b: &V) -> bool {
    if b["kind"] == "lesson" {
        return trust::read(&files_dir(root), source_alias(b), 512 * 1024)
            .is_ok_and(|x| hash(&x) == b["download"]);
    }
    trust::read(&files_dir(root), source_alias(b), core::MAX_PACKAGE as u64)
        .is_ok_and(|x| hash(&x) == b["download"])
}
fn stale(root: &Path, s: &V) -> Vec<V> {
    let mut out = vec![];
    let bindings = &s["packages"]["bindings"];
    for (name, b) in bindings.as_object().into_iter().flatten() {
        if !fresh(root, b) {
            out.push(finding("STALE_STATE", name, &format!("The file bound as '{name}' ({}) is missing or no longer matches the bound digest.", b["source"]), "Restore the original file, or preview an upgrade or removal for this binding."));
        }
    }
    if bindings.as_object().is_some_and(|b| !b.is_empty())
        && s["packages"]["lock"] != json!(digest(&lock_doc(txt(&s["id"]), bindings)))
    {
        out.push(finding(
            "STALE_STATE",
            "",
            "The stored lock does not match the project's bindings.",
            "Inspect the project and roll back to the last good revision.",
        ));
    }
    out
}
/// Scan the owner's files for a free package that offers the same capability.
fn free_path(root: &Path, cap_names: &[String]) -> Option<String> {
    let entries = fs::read_dir(files_dir(root)).ok()?;
    for e in entries.flatten().take(200) {
        let alias = e.file_name().to_string_lossy().to_string();
        if !alias.ends_with(".bcpkg") {
            continue;
        }
        if let Ok((p, _)) = load(root, &alias) {
            if p.manifest["rights"]["access"] == "free"
                && p.manifest["capabilities"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|c| cap_names.iter().any(|n| c["name"] == *n))
            {
                return Some(format!(
                    "Install the free package '{}' ({}) from your files instead.",
                    core::identity(&p.manifest),
                    alias
                ));
            }
        }
    }
    None
}

struct Plan {
    bindings: V,
    findings: Vec<V>,
    diff: Vec<V>,
}
/// Each capability's documented config fields: type, default and description.
fn config_view(p: Option<&(Package, String)>) -> V {
    let Some((p, _)) = p else { return V::Null };
    let own = core::declared_types(&p.manifest);
    let mut out = json!({});
    for c in p.manifest["capabilities"].as_array().into_iter().flatten() {
        out[txt(&c["name"])] =
            json!({"type":c["config"]["type"],"fields":core::config_fields(c, &own)});
    }
    out
}
fn plan(a: &V, s: &V, root: &Path) -> R<Plan> {
    let changes = a["changes"]
        .as_array()
        .filter(|c| !c.is_empty() && c.len() <= 16)
        .ok_or("INVALID_ARRAY")?;
    let mut bindings = s["packages"]["bindings"].clone();
    if !bindings.is_object() {
        bindings = json!({});
    }
    let mut findings = vec![];
    let mut diff = vec![];
    let mut touched = Set::new();
    let mut removed = Set::new();
    let mut loaded: Map<String, (Package, String)> = Map::new();
    for c in changes {
        fields(c, "action name source approve entitlement to reason expect")?;
        let action = txt(&c["action"]);
        let name = id(&c["name"])?.to_owned();
        require(touched.insert(name.clone()), "DUPLICATE")?;
        let old = bindings[&name].clone();
        let add = |bindings: &mut V,
                   alias: &str,
                   findings: &mut Vec<V>,
                   loaded: &mut Map<String, (Package, String)>|
         -> R<V> {
            let (p, _) = match load(root, alias) {
                Ok(x) => x,
                Err(code) => {
                    findings.push(finding(
                        &code,
                        &name,
                        &format!("The file '{alias}' did not verify ({code})."),
                        "Use the exact file the author published. Do not edit package files.",
                    ));
                    return Ok(V::Null);
                }
            };
            if let Some(expected) = c.get("expect") {
                require(*expected == p.download, "DIGEST_MISMATCH")?;
            }
            let m = &p.manifest;
            let approve = &c["approve"];
            let ent_ref = c["entitlement"].as_str();
            let (ent, ent_doc) = entitlement(root, m, ent_ref)?;
            let auth = authenticity(root, alias, &p)?;
            let caps: Vec<String> = m["capabilities"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| txt(&x["name"]).to_owned())
                .collect();
            match ent.as_str() {
                "free" | "entitled" => {}
                "missing" => findings.push({
                    let mut f = finding("ENTITLEMENT_REQUIRED", &name, &format!("'{}' edition {} is licensed and no local entitlement file was named.", core::identity(m), m["edition"]), "Name the entitlement file you received for this edition, or keep the free project without this node.");
                    if let Some(alternative) = free_path(root, &caps) {
                        f["free_alternative"] = json!(alternative);
                    }
                    f
                }),
                "expired" => findings.push(finding("ENTITLEMENT_EXPIRED", &name, "The entitlement proof for this edition has expired.", "Recover a current proof from where you obtained the package. Existing decisions are kept.")),
                _ => findings.push(finding("ENTITLEMENT_INVALID", &name, "The entitlement file does not name this package and edition, or its signature does not verify.", "Use the entitlement issued for this exact package and edition.")),
            }
            if approve["authenticity"] == "publisher" && !auth.starts_with("publisher-verified") {
                findings.push(finding("AUTHENTICITY_UNVERIFIED", &name, &format!("You asked for a verified publisher, and the signature check answered '{auth}'."), "Pin the publisher's key under publishers/, or approve it as your own code."));
            }
            if !matches!(txt(&approve["authenticity"]), "publisher" | "own-code") {
                findings.push(finding("AUTHENTICITY_UNVERIFIED", &name, "No authenticity decision was given.", "Approve with authenticity 'publisher' (verified signature) or 'own-code' (you trust your own build)."));
            }
            if approve["isolation"] != m["isolation"] && approve.is_object() {
                findings.push(finding(
                    "ISOLATION_UNAVAILABLE",
                    &name,
                    &format!(
                        "The approval asks for isolation {} and this package runs as {}.",
                        approve["isolation"], m["isolation"]
                    ),
                    "Approve the isolation the host can give, or do not install this package.",
                ));
            } else if permission(m, approve) != "granted" {
                findings.push(finding(
                    "PERMISSION_INSUFFICIENT",
                    &name,
                    &format!(
                        "The package asks for {}. The approval covers {}.",
                        json!(requested_permissions(m)),
                        approve["permissions"]
                    ),
                    "Approve every listed permission, or do not install this package.",
                ));
            }
            if let Some(mut f) = host_compatible(m) {
                f["name"] = json!(name);
                findings.push(f);
            } else if qualified(s, &p)? != "compatible" {
                findings.push(finding("NOT_QUALIFIED", &name, "These exact bytes have no passing conformance run on this host build and target.", "Run package.test on this file first."));
            }
            let auth_label = if approve["authenticity"] == "publisher" {
                auth.clone()
            } else {
                "own-code".into()
            };
            let e = entry(&name, alias, &p, approve, &ent_doc, &auth_label, s);
            bindings[&name] = e.clone();
            loaded.insert(name.clone(), (p, alias.to_owned()));
            Ok(e)
        };
        match action {
            "install" => {
                if !old.is_null() {
                    findings.push(finding(
                        "OWNERSHIP_CONFLICT",
                        &name,
                        &format!(
                            "'{name}' is already bound to {} {}.",
                            old["package"], old["version"]
                        ),
                        "Choose another name, or preview an upgrade of the existing binding.",
                    ));
                    continue;
                }
                let new = add(&mut bindings, id(&c["source"])?, &mut findings, &mut loaded)?;
                diff.push(json!({"name":name,"action":action,"from":null,"to":projected(&new, "package version edition manifest"),"config":config_view(loaded.get(&name))}));
            }
            "upgrade" => {
                require(old.is_object(), "UNKNOWN_COMPONENT")?;
                let new = add(&mut bindings, id(&c["source"])?, &mut findings, &mut loaded)?;
                if new.is_null() {
                    continue;
                }
                if new["package"] != old["package"] {
                    findings.push(finding(
                        "OWNERSHIP_CONFLICT",
                        &name,
                        &format!(
                            "'{name}' holds {}. The replacement is {}.",
                            old["package"], new["package"]
                        ),
                        "Install the other package under its own name.",
                    ));
                }
                if core::ver(txt(&new["version"])) <= core::ver(txt(&old["version"])) {
                    findings.push(finding(
                        "PIN_CONFLICT",
                        &name,
                        &format!(
                            "Upgrade must move forward: {} to {}.",
                            old["version"], new["version"]
                        ),
                        "Use rollback to return to an earlier revision.",
                    ));
                }
                let mut d = change_diff(&name, action, &old, &new);
                d["config"] = config_view(loaded.get(&name));
                diff.push(d);
            }
            "remove" => {
                require(old.is_object(), "UNKNOWN_COMPONENT")?;
                bindings.as_object_mut().ok_or("INTEGRITY")?.remove(&name);
                removed.insert(name.clone());
                diff.push(json!({"name":name,"action":action,"from":projected(&old, "package version edition manifest"),"to":null}));
            }
            "withdraw" => {
                // Set by the Catalogue owner when a release is withdrawn: the binding stays,
                // its history and decisions stay, and no new call runs until it is restored.
                require(old.is_object(), "UNKNOWN_COMPONENT")?;
                require(
                    c["reason"]
                        .as_str()
                        .is_some_and(|r| !r.is_empty() && r.len() <= 200),
                    "INVALID_REASON",
                )?;
                bindings[&name]["withdrawn"] = json!({"reason":c["reason"]});
                diff.push(json!({"name":name,"action":action,"from":projected(&old, "package version edition manifest"),"to":projected(&bindings[&name], "package version edition manifest withdrawn")}));
            }
            "restore" => {
                require(
                    old.is_object() && old.get("withdrawn").is_some(),
                    "UNKNOWN_COMPONENT",
                )?;
                if !fresh(root, &old) {
                    findings.push(finding(
                        "STALE_STATE",
                        &name,
                        &format!("The bound file {} is missing or changed.", old["source"]),
                        "Put the original file back before restoring the binding.",
                    ));
                }
                bindings[&name]
                    .as_object_mut()
                    .ok_or("INTEGRITY")?
                    .remove("withdrawn");
                diff.push(json!({"name":name,"action":action,"from":projected(&old, "package version edition manifest withdrawn"),"to":projected(&bindings[&name], "package version edition manifest")}));
            }
            "rollback" => {
                let to = id(&c["to"])?;
                let prior = &s["packages"]["history"][to];
                require(prior.is_object(), "NOT_FOUND")?;
                let back = prior["bindings"][&name].clone();
                if back.is_null() {
                    bindings.as_object_mut().ok_or("INTEGRITY")?.remove(&name);
                } else {
                    if !fresh(root, &back) {
                        findings.push(finding(
                            "STALE_STATE",
                            &name,
                            &format!(
                                "The file for revision {to} ({}) is missing or changed.",
                                back["source"]
                            ),
                            "Restore the original file before rolling back.",
                        ));
                    }
                    bindings[&name] = back.clone();
                }
                diff.push(change_diff(&name, action, &old, &back));
            }
            _ => return Err("INVALID_ACTION".into()),
        }
    }
    // Stale state on bindings the change keeps.
    for f in stale(root, s) {
        if !removed.contains(txt(&f["name"]))
            && !(touched.contains(txt(&f["name"])) && f["name"] != "")
        {
            findings.push(f);
        }
    }
    // Whole-project checks on the result.
    let all: Vec<(String, V)> = bindings
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut owners: Map<String, String> = Map::new();
    let mut type_owner: Map<String, (String, V)> = Map::new();
    for (name, b) in &all {
        if let Some(other) = owners.insert(txt(&b["package"]).to_owned(), name.clone()) {
            findings.push(finding(
                "OWNERSHIP_CONFLICT",
                name,
                &format!(
                    "{} is already bound as '{other}'. One project binds a package once.",
                    b["package"]
                ),
                "Keep one binding; use another project for a side-by-side version.",
            ));
        }
        for (t, d) in b["types"].as_object().into_iter().flatten() {
            if t.starts_with("bc.type/") {
                continue;
            }
            if let Some((other, od)) = type_owner.get(t) {
                if od != d {
                    findings.push(finding(
                        "OWNERSHIP_CONFLICT",
                        name,
                        &format!("Type {t} is defined differently by '{other}'."),
                        "Bind compatible releases of the same publisher, or one of them only.",
                    ));
                }
            } else {
                type_owner.insert(t.clone(), (name.clone(), d.clone()));
            }
        }
    }
    let proposed = json!({"packages":{"bindings":bindings}});
    for (name, b) in &all {
        if b["kind"] != "package" {
            continue;
        }
        let bound;
        let p = if let Some((p, _)) = loaded.get(name) {
            p
        } else {
            let Ok((p, _)) = load(root, source_alias(b)) else {
                continue;
            };
            bound = p;
            &bound
        };
        check_deps(name, &p.manifest, &all, &mut findings);
        let mut changed = Set::new();
        for (code, package, id) in import_issues(root, &bindings, &p.manifest) {
            if code == "TYPE_DIGEST_MISMATCH" {
                changed.insert(id.clone());
            }
            findings.push(finding(&code,name,
                &format!("The proposed {package} does not supply the pinned type {id} for '{name}' in the required edition and version range."),
                "Keep the earlier releases, or rebuild and qualify the consumer against the intended provider."));
        }
        // The dependency set is part of the claim. Never use a passing row
        // from the pre-change graph to qualify a different graph.
        let dependencies = deps_key(&proposed, &p.manifest);
        if dependencies != b["dependencies"] || !changed.is_empty() {
            if loaded.contains_key(name) && dependencies != b["dependencies"] {
                findings.push(finding("NOT_QUALIFIED",name,
                    "The proposed dependency set differs from the set tested for this release.",
                    "Install dependencies first, then run package.test and preview the dependent package."));
            }
            if let Some(row) = diff.iter_mut().find(|row| row["name"] == *name) {
                for id in row["types_changed"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(V::as_str)
                {
                    changed.insert(id.to_owned());
                }
                row["types_changed"] = json!(changed);
            } else {
                diff.push(json!({"action":"dependency","name":name,"types_changed":changed,
                     "from":b["dependencies"],"to":dependencies,"review":"Run package.test on the changed combination before use."}));
            }
            bindings[name]["dependencies"] = dependencies;
        }
    }
    Ok(Plan {
        bindings,
        findings,
        diff,
    })
}
fn change_diff(name: &str, action: &str, old: &V, new: &V) -> V {
    let perms = |b: &V| b["permissions"].as_array().cloned().unwrap_or_default();
    let (op, np) = (perms(old), perms(new));
    let types_changed: Vec<&String> = new["types"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| old["types"].get(k.as_str()) != Some(v))
        .map(|(k, _)| k)
        .collect();
    json!({"name":name,"action":action,
        "from":if old.is_null(){V::Null}else{projected(old, "package version edition manifest")},
        "to":if new.is_null(){V::Null}else{projected(new, "package version edition manifest")},
        "permissions_added":np.iter().filter(|p| !op.contains(p)).collect::<Vec<_>>(),
        "permissions_removed":op.iter().filter(|p| !np.contains(p)).collect::<Vec<_>>(),
        "types_changed":types_changed})
}
fn check_deps(name: &str, m: &V, all: &[(String, V)], findings: &mut Vec<V>) {
    for d in m["dependencies"].as_array().into_iter().flatten() {
        if d["optional"] == true {
            continue;
        }
        let want = txt(&d["package"]);
        match all.iter().find(|(_, b)| b["package"] == want) {
            None => findings.push(finding(
                "MISSING_DEPENDENCY",
                name,
                &format!(
                    "{} needs {want} in range {}.",
                    core::identity(m),
                    d["range"]
                ),
                &format!("Install {want} first, or mark the node optional."),
            )),
            Some((other, b)) if !core::in_range(txt(&b["version"]), &d["range"]) => {
                let major = |v: &str| core::semver(v).map(|x| x[0]);
                let code = if major(txt(&b["version"])) != major(txt(&d["range"]["min"])) {
                    "INCOMPATIBLE_MAJOR"
                } else {
                    "MISSING_DEPENDENCY"
                };
                findings.push(finding(code, name, &format!("{} needs {want} {}. '{other}' holds {}.", core::identity(m), d["range"], b["version"]), "Bind a release of the dependency inside the range, or keep the previous release of this package."));
            }
            _ => {}
        }
    }
    for x in m["conflicts"].as_array().into_iter().flatten() {
        if let Some((other, b)) = all.iter().find(|(_, b)| {
            b["package"] == x["package"] && core::in_range(txt(&b["version"]), &x["range"])
        }) {
            findings.push(finding(
                "DECLARED_CONFLICT",
                name,
                &format!(
                    "{} declares a conflict with {} held by '{other}': {}",
                    core::identity(m),
                    b["package"],
                    txt(&x["reason"])
                ),
                "Remove one of the two, or use separate projects.",
            ));
        }
    }
}

fn preview(a: &V, s: &V, root: &Path) -> R {
    let pl = plan(a, s, root)?;
    let project = txt(&s["id"]);
    let lock = digest(&lock_doc(project, &pl.bindings));
    Ok(
        json!({"lock":lock,"base":s["packages"]["lock"],"diff":pl.diff,"findings":pl.findings,"ok":pl.findings.is_empty(),
        "undo":{"action":"rollback","to":s["revision"]}}),
    )
}
fn apply(a: &V, s: &mut V, root: &Path) -> R {
    require(
        matches!(txt(&s["state"]), "Stopped" | "Paused")
            // Restored teams may approve new local bindings. Import never
            // restores execution grants or switches an offline project on.
            && (s["offline"] != true || s["draft"]["template"]==crate::team::TEMPLATE),
        "BOUNDARY_REQUIRED",
    )?;
    let pl = plan(a, s, root)?;
    if let Some(f) = pl.findings.first() {
        return Err(txt(&f["code"]).to_owned());
    }
    let project = txt(&s["id"]).to_owned();
    let doc = lock_doc(&project, &pl.bindings);
    let lock = digest(&doc);
    require(trust::is_hash(txt(&a["lock"])), "INVALID_HASH")?;
    require(a["lock"] == json!(lock), "LOCK_MISMATCH")?;
    let names: Vec<String> = pl
        .bindings
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k.clone())
        .collect();
    // The undo promised by preview addresses the exact pre-apply project
    // revision. A graph edit (or the initial project creation) need not have
    // created a package history row. Capture its binding state atomically with
    // the change, including an empty set for undoing the first installation.
    let before = txt(&s["revision"]).to_owned();
    if !before.is_empty() && s["packages"]["history"][&before].is_null() {
        let bindings = s["packages"]["bindings"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        s["packages"]["history"][&before] =
            json!({"bindings":bindings,"lock":s["packages"]["lock"]});
    }
    s["packages"]["bindings"] = pl.bindings.clone();
    s["packages"]["lock"] = json!(lock);
    s["records"][&lock] = doc;
    let revision = bump(s)?;
    s["packages"]["history"][&revision] = json!({"bindings":pl.bindings,"lock":lock});
    Ok(json!({"revision":revision,"lock":lock,"bindings":names}))
}
fn list(s: &V, root: &Path) -> R {
    let mut bindings = if s["packages"]["bindings"].is_object() {
        s["packages"]["bindings"].clone()
    } else {
        json!({})
    };
    let mut matrix = vec![];
    for (_, b) in bindings.as_object_mut().into_iter().flatten() {
        if b["kind"] != "package" {
            continue;
        }
        let withdrawn = b.get("withdrawn").is_some();
        b["state"] = json!(if withdrawn { "withdrawn" } else { "enabled" });
        b["enabled"] = json!(!withdrawn);
        let (status, target) = match load(root, source_alias(b)) {
            Ok((p, _))
                if p.download == b["download"] && verify_imports(root, s, &p.manifest).is_ok() =>
            {
                (qualified(s, &p)?, target_here(&p.manifest))
            }
            _ => ("unknown", None),
        };
        matrix.push(json!({"name":b["name"],"package":b["package"],"version":b["version"],"manifest":b["manifest"],"host_build":host_hash()?,"target":target,"compatibility":status}));
    }
    let rows: Vec<V> = s["packages"]["matrix"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(_, r)| r.clone())
        .collect();
    Ok(
        json!({"bindings":bindings,"lock":s["packages"]["lock"],"lock_document":lock_doc(txt(&s["id"]), &bindings),
        "matrix":{"live":matrix,"rows":rows},"stale":stale(root, s)}),
    )
}
/// Run one full `bc.node-call/1` through a bound package, after every check
/// the binding needs: present, not withdrawn, unchanged on disk, qualified on
/// this host, and still entitled when licensed.
fn run_bound(root: &Path, s: &V, b: &V, cap_name: &str, call: &V) -> R<(Package, V)> {
    // Core reads and hashes its own program once a process, to say which build
    // ran. That is Core's work, so it is done before the package's time starts.
    host_hash()?;
    let started = Instant::now();
    require(
        b["enabled"] == true && b["kind"] == "package",
        "BINDING_REQUIRED",
    )?;
    require(b.get("withdrawn").is_none(), "COMPONENT_WITHDRAWN")?;
    require(fresh(root, b), "STALE_STATE")?;
    let (p, _) = load(root, source_alias(b))?;
    require(p.digest == b["manifest"], "STALE_STATE")?;
    verify_imports(root, s, &p.manifest)?;
    require(qualified(s, &p)? == "compatible", "NOT_QUALIFIED")?;
    if p.manifest["rights"]["access"] == "licensed" {
        let (ent, doc) = entitlement(root, &p.manifest, b["entitlement_ref"]["ref"].as_str())?;
        // The proof must still be the bound file, and still in force.
        require(
            doc["digest"] == b["entitlement_ref"]["digest"],
            "ENTITLEMENT_REQUIRED",
        )?;
        match ent.as_str() {
            "entitled" => {}
            "expired" => return Err("ENTITLEMENT_EXPIRED".into()),
            _ => return Err("ENTITLEMENT_REQUIRED".into()),
        }
    }
    let cap = core::capability(&p.manifest, cap_name).ok_or("INCOMPATIBLE_CAPABILITY")?;
    let result = run_from(&p, cap, call, &root.join("cache").join("runs"), started)?;
    Ok((p, result))
}
fn invoke(a: &V, s: &V, root: &Path) -> R {
    let name = id(&a["binding"])?;
    let b = &s["packages"]["bindings"][name];
    require(b.is_object(), "BINDING_REQUIRED")?;
    let p = load(root, source_alias(b))
        .map(|x| x.0)
        .map_err(|_| "STALE_STATE")?;
    let cap =
        core::capability(&p.manifest, txt(&a["capability"])).ok_or("INCOMPATIBLE_CAPABILITY")?;
    let call = core::complete_call(cap, &a["call"])?;
    let (p, result) = run_bound(root, s, b, txt(&a["capability"]), &call)?;
    Ok(
        json!({"result":result,"receipt":{"binding":name,"package":b["package"],"version":b["version"],"manifest":p.digest,
        "call_hash":digest(&call),"result_digest":digest(&result),"host_build":host_hash()?,"target":target_here(&p.manifest)}}),
    )
}

pub fn handle(op: &str, a: &V, s: &mut V, root: &Path) -> R {
    match op {
        "package.inspect" => inspect(a, s, root),
        "package.test" => test(a, s, root),
        "package.preview" => preview(a, s, root),
        "package.apply" => apply(a, s, root),
        "package.list" => list(s, root),
        "package.invoke" => invoke(a, s, root),
        _ => Err("UNKNOWN_OPERATION".into()),
    }
}

// ---------- the package-binding Catalogue (team-node v1 section 4.4) ----------

/// One candidate, field for field the team runtime's `Candidate`.
#[derive(Clone, Debug, PartialEq)]
pub struct PackageCandidate {
    pub package: String,
    pub version: String,
    /// `data` or `module`
    pub kind: String,
    /// The release identity: digest of the canonical manifest, which pins every file.
    pub artifact_digest: String,
    pub free: bool,
    pub withdrawn: bool,
    pub entitled: bool,
    /// Resolved `bc.capability/2`: defaults filled and `type_digest` on every port.
    pub descriptor: V,
}
/// The Catalogue over one project's package bindings. It holds a copy of the
/// project's package state, so it is `Sync` and never writes.
pub struct PackageCatalogue {
    root: std::path::PathBuf,
    state: V,
}
impl PackageCatalogue {
    pub fn new(root: &Path, project: &V) -> Self {
        PackageCatalogue {
            root: root.to_path_buf(),
            state: json!({"id":project["id"],"packages":project["packages"]}),
        }
    }
    fn bound(&self) -> impl Iterator<Item = &V> {
        self.state["packages"]["bindings"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(_, b)| b)
            .filter(|b| b["kind"] == "package" && b["enabled"] == true)
    }
    /// Discovery enumerates the same bindings used by the compiler. No
    /// separate product catalogue or product names live in the host.
    pub(super) fn all_candidates(&self) -> Vec<PackageCandidate> {
        self.select(None)
    }
    pub fn candidates(&self, package: &str, capability: &str) -> Vec<PackageCandidate> {
        self.select(Some((package, capability)))
    }
    fn select(&self, wanted: Option<(&str, &str)>) -> Vec<PackageCandidate> {
        let mut out = vec![];
        for b in self
            .bound()
            .filter(|b| wanted.is_none_or(|(package, _)| b["package"] == package))
        {
            let Ok((p, _)) = load(&self.root, source_alias(b)) else {
                continue;
            };
            if p.digest != b["manifest"] {
                continue;
            }
            let m = &p.manifest;
            if verify_imports(&self.root, &self.state, m).is_err() {
                continue;
            }
            let types = core::declared_types(m);
            let entitled = match entitlement(&self.root, m, b["entitlement_ref"]["ref"].as_str()) {
                Ok((e, doc)) => {
                    e == "free"
                        || (e == "entitled" && doc["digest"] == b["entitlement_ref"]["digest"])
                }
                Err(_) => false,
            };
            for cap in m["capabilities"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|cap| wanted.is_none_or(|(_, capability)| cap["name"] == capability))
            {
                let Ok(mut descriptor) = core::resolve_descriptor(cap, &types) else {
                    continue;
                };
                // Keep the exact executable descriptor identity when compiling.
                if wanted.is_none() && cap["config"].is_object() {
                    descriptor["config"]["fields"] = core::config_fields(cap, &types);
                }
                out.push(PackageCandidate {
                    package: core::identity(m),
                    version: txt(&m["version"]).into(),
                    kind: txt(&cap["execution"]["kind"]).into(),
                    artifact_digest: p.digest.clone(),
                    free: m["rights"]["access"] == "free",
                    withdrawn: b.get("withdrawn").is_some(),
                    entitled,
                    descriptor,
                });
            }
        }
        out
    }
    /// `pin` names package, version, artifact digest and capability; `call` is
    /// a full `bc.node-call/1`. Errors are host codes.
    pub fn invoke(&self, pin: &V, call: &V) -> R {
        let b = self
            .bound()
            .find(|b| {
                b["package"] == pin["package"]
                    && b["version"] == pin["version"]
                    && b["manifest"] == pin["artifact_digest"]
            })
            .ok_or("MISSING_DEPENDENCY")?;
        match run_bound(&self.root, &self.state, b, txt(&call["capability"]), call) {
            Ok((_, result)) => Ok(result),
            // The runtime's codes for the two separate Catalogue answers.
            Err(e) if e == "ENTITLEMENT_REQUIRED" || e == "ENTITLEMENT_EXPIRED" => {
                Err("RIGHT_MISSING".into())
            }
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
pub(super) mod catalogue_tests {
    use super::*;
    fn port(name: &str, ty: &str) -> V {
        json!({"port":name,"type":ty})
    }
    /// A one-capability data package: `flag-1` in, the same flag out.
    pub(super) fn package(version: &str, access: &str) -> Vec<u8> {
        let rules = json!({"schema":"bc.rules/1","rules":[
            {"id":"yes","when":[{"left":"$.inputs.flag","op":"eq","right":true}],"status":"ok","outputs":{"same":true},
             "reasons":[{"code":"was-true","message":"The flag was set."}]}],
            "otherwise":{"status":"ok","outputs":{"same":false},"reasons":[{"code":"was-false","message":"The flag was clear."}]}});
        let call = |f: bool| json!({"cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z","config":{},"inputs":{"flag":f}});
        let cases = json!({"schema":"bc.cases/1","capability":"echo-flag","cases":[
            {"id":"t","kind":"golden","call":call(true),"expect":{"status":"ok","outputs":{"same":true},"reasons":["was-true"]}},
            {"id":"f","kind":"golden","call":call(false),"expect":{"status":"ok","outputs":{"same":false},"reasons":["was-false"]}}]});
        let cap = json!({"schema":"bc.capability/2","name":"echo-flag","version":"1.0.0","execution":{"kind":"data","part":"rules"},
            "inputs":[port("flag","bc.type/flag-1")],"outputs":[port("same","bc.type/flag-1")],"config":null,
            "reasons":["was-true","was-false"],"state":{"bytes":0,"migrates_from":[]},
            "permissions":[{"action":"read","resource":"node-inputs"},{"action":"propose","resource":"node-outputs"}],
            "limits":{"input_bytes":1024,"output_bytes":1024,"state_bytes":0,"wall_ms":100,"memory_mib":16},"effects":[]});
        let m = json!({"schema":"bc.package/1","publisher":"unit-synthetic","id":"echo-flag","version":version,"edition":1,
            "name":"Echo flag","summary":"Returns its flag.","host":{"api":1,"core":{"min":"0.1.0-rc.1","max":"1.0.0"}},"targets":["any"],
            "parts":[{"name":"rules","role":"data","file":"rules.json"},{"name":"cases","role":"test-pack","file":"cases.json"},{"name":"terms","role":"terms","file":"TERMS.md"}],
            "capabilities":[cap],"rights":{"access":access,"use":"personal-local","redistribution":false,"terms":"terms"},
            "explanation":{"does":"Returns its flag.","cannot":[]},"evaluation":{"suite":"cases","golden":2,"negative":0},
            "rollback":{"to":"prior-binding","state":"retained"},"support":{"route":"unit test","boundary":"Synthetic."},"isolation":"inert"});
        let files = core::Files::from([
            ("rules.json".to_owned(), rules.to_string().into_bytes()),
            ("cases.json".to_owned(), cases.to_string().into_bytes()),
            ("TERMS.md".to_owned(), b"Synthetic.\n".to_vec()),
        ]);
        core::encode_package(&m, &files).unwrap()
    }
    pub(super) fn home() -> std::path::PathBuf {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!(
            "bc-cat-{}-{n}-{}",
            std::process::id(),
            now().replace([':', '.'], "-")
        ));
        fs::create_dir_all(d.join("files")).unwrap();
        d
    }
    pub(super) fn approve() -> V {
        json!({"permissions":[{"action":"read","resource":"node-inputs"},{"action":"propose","resource":"node-outputs"}],"isolation":"inert","authenticity":"own-code"})
    }
    pub(super) fn bind(root: &Path, s: &mut V, alias: &str, extra: V) {
        let r = handle(
            "package.test",
            &json!({"source":alias,"target":TARGET}),
            s,
            root,
        )
        .unwrap();
        assert_eq!(r["status"], "passed", "{r}");
        let mut change =
            json!({"action":"install","name":"echo","source":alias,"approve":approve()});
        for (k, v) in extra.as_object().into_iter().flatten() {
            change[k] = v.clone();
        }
        let p = handle(
            "package.preview",
            &json!({"changes":[change.clone()]}),
            s,
            root,
        )
        .unwrap();
        assert_eq!(p["ok"], true, "{p}");
        handle(
            "package.apply",
            &json!({"changes":[change],"lock":p["lock"]}),
            s,
            root,
        )
        .unwrap();
    }
    pub(super) fn full_call(flag: bool) -> V {
        json!({"schema":"bc.node-call/1","node":"n1","capability":"echo-flag","capability_version":"1.0.0","cutoff":null,
            "logical_at":"2026-10-01T14:00:00.000000Z","sequence":0,"config":{},"inputs":{"flag":flag},"absent":{},"prior_state":null})
    }
    #[test]
    fn candidates_carry_resolved_descriptors_and_invoke_runs_the_bound_release() {
        let root = home();
        fs::write(root.join("files/echo.bcpkg"), package("1.0.0", "free")).unwrap();
        let mut s = json!({"id":"P","state":"Stopped","rev":1,"revision":"R1"});
        bind(&root, &mut s, "echo.bcpkg", json!({}));
        let cat = PackageCatalogue::new(&root, &s);
        let c = cat.candidates("unit-synthetic/echo-flag", "echo-flag");
        assert_eq!(c.len(), 1);
        let c = &c[0];
        assert_eq!(
            (c.kind.as_str(), c.free, c.withdrawn, c.entitled),
            ("data", true, false, true)
        );
        assert_eq!(
            c.artifact_digest,
            s["packages"]["bindings"]["echo"]["manifest"]
                .as_str()
                .unwrap()
        );
        for side in ["inputs", "outputs"] {
            for p in c.descriptor[side].as_array().unwrap() {
                assert!(core::is_hash(txt(&p["type_digest"])), "{p}");
                assert_eq!(p["classification"], "fictional");
            }
        }
        assert_eq!(c.descriptor["clock"], "none");
        assert!(
            cat.candidates("unit-synthetic/echo-flag", "other")
                .is_empty()
        );
        assert!(cat.candidates("someone/else", "echo-flag").is_empty());
        let pin = json!({"package":c.package,"version":c.version,"artifact_digest":c.artifact_digest,"capability":"echo-flag"});
        let r = cat.invoke(&pin, &full_call(true)).unwrap();
        assert_eq!(
            (r["status"].as_str(), r["outputs"]["same"].as_bool()),
            (Some("ok"), Some(true))
        );
        let mut other = pin.clone();
        other["artifact_digest"] = json!("0".repeat(64));
        assert_eq!(
            cat.invoke(&other, &full_call(true)),
            Err("MISSING_DEPENDENCY".into())
        );
        // Withdrawal is its own answer: the binding and its history stay, new calls stop.
        let w =
            json!({"action":"withdraw","name":"echo","reason":"Publisher withdrew this release."});
        let p = handle(
            "package.preview",
            &json!({"changes":[w.clone()]}),
            &mut s,
            &root,
        )
        .unwrap();
        handle(
            "package.apply",
            &json!({"changes":[w],"lock":p["lock"]}),
            &mut s,
            &root,
        )
        .unwrap();
        let cat = PackageCatalogue::new(&root, &s);
        let c = &cat.candidates("unit-synthetic/echo-flag", "echo-flag")[0];
        assert_eq!((c.withdrawn, c.entitled), (true, true));
        assert_eq!(
            cat.invoke(&pin, &full_call(true)),
            Err("COMPONENT_WITHDRAWN".into())
        );
        let r = json!({"action":"restore","name":"echo"});
        let p = handle(
            "package.preview",
            &json!({"changes":[r.clone()]}),
            &mut s,
            &root,
        )
        .unwrap();
        handle(
            "package.apply",
            &json!({"changes":[r],"lock":p["lock"]}),
            &mut s,
            &root,
        )
        .unwrap();
        assert!(
            PackageCatalogue::new(&root, &s)
                .invoke(&pin, &full_call(false))
                .is_ok()
        );
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn a_licensed_release_without_its_right_is_a_candidate_that_will_not_run() {
        let root = home();
        fs::write(root.join("files/paid.bcpkg"), package("1.0.0", "licensed")).unwrap();
        let mut s = json!({"id":"P","state":"Stopped","rev":1,"revision":"R1"});
        let r = handle(
            "package.test",
            &json!({"source":"paid.bcpkg","target":TARGET}),
            &mut s,
            &root,
        )
        .unwrap();
        assert_eq!(r["status"], "passed");
        let change =
            json!({"action":"install","name":"echo","source":"paid.bcpkg","approve":approve()});
        let p = handle(
            "package.preview",
            &json!({"changes":[change]}),
            &mut s,
            &root,
        )
        .unwrap();
        assert_eq!(p["findings"][0]["code"], "ENTITLEMENT_REQUIRED", "{p}");
        assert!(p["findings"][0]["free_path"].is_string());
        let mut call_error = json!({"detail":{"binding":"echo"}});
        explain_refusal("ENTITLEMENT_REQUIRED", &mut call_error);
        for key in ["explanation", "remedy", "free_path"] {
            assert_eq!(p["findings"][0][key], call_error[key], "{key}");
        }
        // Bound anyway in state (as an earlier, entitled binding would be), the Catalogue says not entitled.
        let (pk, _) = load(&root, "paid.bcpkg").unwrap();
        s["packages"]["bindings"]["echo"] = entry(
            "echo",
            "paid.bcpkg",
            &pk,
            &approve(),
            &json!({"ref":"gone","digest":"0".repeat(64)}),
            "own-code",
            &s,
        );
        let cat = PackageCatalogue::new(&root, &s);
        let c = &cat.candidates("unit-synthetic/echo-flag", "echo-flag")[0];
        assert_eq!((c.free, c.entitled, c.withdrawn), (false, false, false));
        let pin = json!({"package":c.package,"version":c.version,"artifact_digest":c.artifact_digest,"capability":"echo-flag"});
        assert_eq!(
            cat.invoke(&pin, &full_call(true)),
            Err("RIGHT_MISSING".into())
        );
        let _ = fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod team_tests {
    use super::catalogue_tests::*;
    use super::*;
    use crate::team::{self, BuiltinCatalogue, Catalogue, Stack};
    #[test]
    fn a_team_compiles_against_a_bound_package_and_runs_its_node() {
        let root = home();
        fs::write(root.join("files/echo.bcpkg"), package("1.0.0", "free")).unwrap();
        let mut s = json!({"id":"P","state":"Stopped","rev":1,"revision":"R1"});
        bind(&root, &mut s, "echo.bcpkg", json!({}));
        let packages = PackageCatalogue::new(&root, &s);
        let builtins = BuiltinCatalogue::default();
        let cat = Stack(vec![&builtins, &packages]);
        let draft = json!({"template":"team/1","project":"Echo","free_only":true,"team":{"schema":"bc.team/1",
            "purpose":"Echo a flag through one package node","mode":"once",
            "inputs":[{"name":"flag","type":"bc.type/flag-1"}],
            "nodes":[{"id":"echo","use":{"package":"unit-synthetic/echo-flag","capability":"echo-flag","range":{"min":"1.0.0","max":"2.0.0"}},"in":{"flag":"input:flag"}}],
            "outputs":[{"name":"same","from":"echo.same"}],"effects":[],"forbidden":["external_write","payment","telemetry"]}});
        let plan = team::compile(&draft, &cat, None, None).unwrap_or_else(|f| panic!("{f:?}"));
        let pin = &plan["nodes"]["echo"]["pin"];
        assert_eq!(pin["kind"], "data");
        assert_eq!(
            pin["artifact_digest"],
            s["packages"]["bindings"]["echo"]["manifest"]
        );
        let call = json!({"schema":"bc.node-call/1","node":"echo","capability":"echo-flag","capability_version":"1.0.0","cutoff":null,
            "logical_at":"2026-10-01T14:00:00.000000Z","sequence":0,"config":{},"inputs":{"flag":true},"absent":{},"prior_state":null});
        let r = cat.invoke(pin, &call).unwrap();
        assert_eq!(r["outputs"]["same"], true);
        // Withdrawn: the compiler refuses new plans with the runtime's code.
        let w = json!({"action":"withdraw","name":"echo","reason":"Withdrawn by its publisher."});
        let p = handle(
            "package.preview",
            &json!({"changes":[w.clone()]}),
            &mut s,
            &root,
        )
        .unwrap();
        handle(
            "package.apply",
            &json!({"changes":[w],"lock":p["lock"]}),
            &mut s,
            &root,
        )
        .unwrap();
        let packages = PackageCatalogue::new(&root, &s);
        let cat = Stack(vec![&builtins, &packages]);
        assert_eq!(
            team::compile(&draft, &cat, None, None).unwrap_err().code,
            "COMPONENT_WITHDRAWN"
        );
        let _ = fs::remove_dir_all(root);
    }
}
