//! Offline release rehearsal for the experimental Linux kit build.
//! An ephemeral synthetic signing identity tests the API. No certificate or licence is issued.
//! Preserve the printed public key separately to detect substitution. The test signer is never
//! a source of release authority. The installation is for local owner inspection only.
#![forbid(unsafe_code)]
use botcore::{Core, digest, hash, registry};
use ed25519_dalek::SigningKey;
use serde_json::{Value as V, json};
use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
type R<T> = Result<T, Box<dyn Error>>;
const TARGET: &str = "x86_64-unknown-linux-gnu";
const ALIAS: &str = "rehearsal";
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn require(ok: bool, msg: &str) -> R<()> {
    if ok { Ok(()) } else { Err(msg.into()) }
}
fn create_dir(p: &Path) -> R<()> {
    DirBuilder::new().mode(0o700).create(p)?;
    Ok(())
}
fn write(p: &Path, b: &[u8], exec: bool) -> R<()> {
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(if exec { 0o700 } else { 0o600 })
        .open(p)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(())
}
fn bytes(p: &Path) -> R<Vec<u8>> {
    let m = p.symlink_metadata()?;
    require(
        m.is_file() && m.len() <= 64 << 20 && m.nlink() == 1,
        "expected bounded regular file",
    )?;
    Ok(fs::read(p)?)
}
fn names(d: &Path, signed: bool) -> R<BTreeSet<String>> {
    require(d.symlink_metadata()?.is_dir(), "expected a directory")?;
    let mut set = BTreeSet::new();
    for e in fs::read_dir(d)? {
        let n = e?
            .file_name()
            .into_string()
            .map_err(|_| "invalid filename")?;
        require(
            matches!(
                n.as_str(),
                "README.md"
                    | "AUTHORING.md"
                    | "START-HERE.md"
                    | "AGENTS.md"
                    | "Bot-Core-Starter-Prompts.md"
                    | "botcore"
                    | "SBOM.json"
                    | "NOTICES.txt"
            ) || (signed && matches!(n.as_str(), "signature.json" | "manifest.json")),
            "unreviewed file",
        )?;
        set.insert(n);
    }
    Ok(set)
}
fn copy_bundle(from: &Path, to: &Path, exec: bool) -> R<()> {
    create_dir(to)?;
    for n in names(from, true)? {
        write(
            &to.join(&n),
            &bytes(&from.join(&n))?,
            exec && n == "botcore",
        )?;
    }
    Ok(())
}
fn call(c: &Core, log: &mut Vec<V>, op: &str, args: V) -> R<V> {
    let entry = registry::lookup(op).ok_or("registry error")?;
    let plan = if entry.planned() {
        Some(
            call(
                c,
                log,
                "plan.create",
                json!({"operation":op,"target":"practice-root","proposed":args}),
            )?["plan"]
                .clone(),
        )
    } else {
        None
    };
    let id = format!("request-{}", log.len() + 1);
    let mut q = json!({"api":1,"op":op,"request_id":id,"args":args,"correlation":"kit-rehearsal"});
    if entry.durable() {
        q["key"] = json!(id);
    }
    if let Some(plan) = plan {
        q["plan"] = plan;
    }
    let reply = c.call(op, q.clone());
    if reply["status"] != "ok" {
        return Err(format!("request {op} failed {reply}").into());
    }
    log.push(json!({"request":q,"reply":reply}));
    Ok(reply["result"].clone())
}
fn main() -> R<()> {
    let a: Vec<_> = env::args().collect();
    let verify = a.len() == 4 && a[1] == "verify";
    require(
        a.len() == 3 || verify,
        "attest INPUT_DIR NEW_OUTPUT_DIR or attest verify OUTPUT_DIR EXPECTED_PUBLIC_KEY",
    )?;
    let root = env::temp_dir().join(format!(
        "botcore-sign-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    create_dir(&root)?;
    let _cleanup = Scratch(root.clone());
    let core = Core::owner(&root);
    let mut log = vec![];
    call(
        &core,
        &mut log,
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    )?;
    let trust = root.join("trust");
    create_dir(&trust)?;
    let inputs = root.join("files");
    let verify_args = json!({"source":"candidate","root":ALIAS,"target":TARGET});
    if verify {
        let src = Path::new(&a[2]);
        let pin = bytes(&src.join("trust").join(ALIAS))?;
        require(
            registry::parse(&pin)?["public_key"] == a[3],
            "independent public key mismatch",
        )?;
        write(&trust.join(ALIAS), &pin, false)?;
        copy_bundle(
            &src.join("files/candidate"),
            &inputs.join("candidate"),
            false,
        )?;
        let checked = call(&core, &mut log, "release.verify", verify_args)?;
        println!("{checked}");
        return Ok(());
    }
    let src = Path::new(&a[1]);
    let dst = Path::new(&a[2]);
    let unsigned = inputs.join("unsigned");
    create_dir(&unsigned)?;
    let mut items = vec![];
    let manifest_body = bytes(&src.join("SBOM.json"))?;
    let sbom = registry::parse(&manifest_body)?;
    require(
        sbom["link"]["elf_sha256"] == hash(&bytes(&src.join("botcore"))?)
            && sbom["third_party_notices_sha256"] == hash(&bytes(&src.join("NOTICES.txt"))?)
            && sbom["target"] == TARGET
            && sbom["clearance"] == "pending",
        "SBOM does not match",
    )?;
    for n in names(src, false)? {
        let b = bytes(&src.join(&n))?;
        write(&unsigned.join(&n), &b, false)?;
        items.push(json!({"name":n,"sha256":hash(&b),"size":b.len(),"license":"LicenseRef-ReviewOnly","rights":"local-review","classification":"free"}));
    }
    let audit = hash(&manifest_body);
    let m = json!({"schema":"bc.release/1","publisher":"local-rehearsal","reviewer":"synthetic-byte-check","audit":audit,"profile":"local","target":TARGET,"api":1,"storage":1,"version":env!("CARGO_PKG_VERSION"),"files":items});
    write(
        &unsigned.join("manifest.json"),
        m.to_string().as_bytes(),
        false,
    )?;
    let mut seed = [0; 32];
    File::open("/dev/urandom")?.read_exact(&mut seed)?;
    let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
    let pin_value = public
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let pin = json!({"tier":"local-test","purpose":"bc.release/1.local-test","manifest_hash":digest(&m),"public_key":pin_value,
        "publisher":"local-rehearsal","revoked":false,"expires":"2027-06-30T23:59:59.000000Z","audit":audit});
    let pin_bytes = pin.to_string();
    write(&trust.join(ALIAS), pin_bytes.as_bytes(), false)?;
    let keys = root.join("keys");
    create_dir(&keys)?;
    write(&keys.join(ALIAS), &seed, false)?;
    call(
        &core,
        &mut log,
        "author.sign",
        json!({"manifest":"unsigned","audit":audit,"signing_alias":ALIAS,"purpose":"test"}),
    )?;
    fs::remove_file(keys.join(ALIAS))?;
    call(
        &core,
        &mut log,
        "release.stage",
        json!({"inventory":"unsigned","audit":audit,"target":TARGET,"dest":"staged"}),
    )?;
    call(
        &core,
        &mut log,
        "release.install",
        json!({"bundle":"staged","dest":"candidate"}),
    )?;
    let verification = call(&core, &mut log, "release.verify", verify_args)?;
    create_dir(dst)?;
    create_dir(&dst.join("files"))?;
    create_dir(&dst.join("trust"))?;
    write(&dst.join("trust").join(ALIAS), pin_bytes.as_bytes(), false)?;
    copy_bundle(
        &inputs.join("candidate"),
        &dst.join("files/candidate"),
        true,
    )?;
    let proof = json!({"schema":"bc.rehearsal/1","authority":"automated synthetic local test only","official":false,"human_approval":false,"verification":verification,"operations":log});
    write(
        &dst.join("receipt.json"),
        &serde_json::to_vec_pretty(&proof)?,
        false,
    )?;
    println!("{verification}\nLOCAL TEST PUBLIC KEY {pin_value}");
    Ok(())
}
