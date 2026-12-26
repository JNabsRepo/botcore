//! One host, two package revisions of the same local executable. No installed
//! payload is started. Keys, pins, receipts and files all die with the session.
#![cfg(all(
    feature = "kit",
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
))]
mod common;
use botcore::{digest, hash};
use common::Session;
use ed25519_dalek::SigningKey;
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
};

const TARGET: &str = "x86_64-unknown-linux-gnu";
const EXPIRES: &str = "2099-01-01T00:00:00.000000Z";

fn committed(x: &mut Session, op: &str, args: Value) -> Value {
    let q = x.plan(op, args);
    let reply = x.cli(&q);
    assert_eq!(reply["status"], "ok", "{reply}");
    if op == "author.sign" {
        // A retry must retrieve the original receipt without signing again.
        let id = q["args"]["signing_alias"].as_str().unwrap();
        fs::remove_file(x.root.join("keys").join(id)).unwrap();
    }
    assert_eq!(x.cli(&q), reply);
    let receipt = x.call(
        "receipt.get",
        json!({"operation":op,"original_key":q["key"]}),
    );
    assert_eq!(receipt["state"], "committed");
    assert_eq!(receipt["receipt"], reply);
    reply["result"].clone()
}

fn stage(x: &mut Session, alias: &str, audit: &Value, exe: &[u8]) -> Value {
    let dir = x.root.join("files").join(alias);
    fs::create_dir(&dir).unwrap();
    let sbom =
        json!({"scope":"synthetic-local","botcore":hash(exe),"kit_inventory":audit}).to_string();
    let mut files = vec![];
    for (name, bytes) in [
        ("botcore", exe),
        ("README.md", alias.as_bytes()),
        ("NOTICES.txt", b"Local rehearsal only. No licence granted."),
        ("SBOM.json", sbom.as_bytes()),
    ] {
        fs::write(dir.join(name), bytes).unwrap();
        files.push(json!({"name":name,"sha256":hash(bytes),"size":bytes.len(),
            "license":"LicenseRef-Rehearsal","classification":"free","rights":"local-review"}));
    }
    let manifest = json!({"schema":"bc.release/1","target":TARGET,"publisher":"trial",
        "reviewer":"synthetic-check","version":alias,"api":1,"storage":1,
        "profile":"local","audit":audit,"files":files});
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    let mut seed = [0; 32];
    File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut seed)
        .unwrap();
    let public_key = SigningKey::from_bytes(&seed)
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let mut key = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(x.root.join("keys").join(alias))
        .unwrap();
    key.write_all(&seed).unwrap();
    key.sync_all().unwrap();
    drop(key);
    let pin = json!({"public_key":public_key,"publisher":"trial","tier":"local-test",
        "purpose":"bc.release/1.local-test","revoked":false,"expires":EXPIRES,
        "manifest_hash":digest(&manifest),"audit":audit});
    fs::write(x.root.join("trust").join(alias), pin.to_string()).unwrap();
    let signed = committed(
        x,
        "author.sign",
        json!({"manifest":alias,"audit":audit,
        "signing_alias":alias,"purpose":"test"}),
    );
    let staged = committed(
        x,
        "release.stage",
        json!({"inventory":alias,"audit":audit,
        "target":TARGET,"dest":format!("bundle-{alias}")}),
    );
    assert_eq!(staged["tier"], "local-test");
    assert_eq!(staged["digest"], digest(&manifest));
    assert_eq!(staged["attestation"], signed["attestation"]);
    let proof = x.call(
        "release.verify",
        json!({"source":staged["bundle"],"target":TARGET,"root":alias}),
    );
    assert_eq!(proof["status"], "verified-local-test");
    assert_eq!(proof["inventory"], staged["digest"]);
    assert_eq!(proof["signature"], staged["attestation"]);
    staged
}

#[test]
fn local_author_inventory_sign_stage_verify_install_upgrade_and_rollback() {
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let files = x.root.join("files");
    for d in ["trust", "keys", "files"] {
        fs::create_dir_all(x.root.join(d)).unwrap();
    }
    let kit = committed(
        &mut x,
        "author.kit",
        json!({"edition":"1","dest":"starter"}),
    );
    let mut entries = json!({});
    for name in [
        "AUTHOR.md",
        "author.rs",
        "catalog.json",
        "fixtures.json",
        "pack.rs",
    ] {
        entries[name] = json!(hash(&fs::read(files.join("starter").join(name)).unwrap()));
    }
    assert_eq!(kit["digest"], digest(&entries));
    assert_eq!(kit["catalog"], entries["catalog.json"]);
    assert_eq!(kit["fixtures"], entries["fixtures.json"]);
    // A real inventory of the exported kit, scoped to those five files.
    let pin =
        json!({"source_hash":digest(&entries),"target":TARGET,"expires":EXPIRES,"revoked":false});
    fs::write(x.root.join("trust/assembly"), pin.to_string()).unwrap();
    let report = committed(
        &mut x,
        "audit.run",
        json!({"sources":"starter","profiles":["assembly"],"phase":"inventory"}),
    );
    assert_eq!(report["gate"], "pass");
    assert_eq!(report["files"], 5);
    let exe = fs::read(env!("CARGO_BIN_EXE_botcore")).unwrap();
    let a = stage(&mut x, "v1", &report["inventory"], &exe);
    let b = stage(&mut x, "v2", &report["inventory"], &exe);
    assert_ne!(a["digest"], b["digest"]);
    let first = committed(
        &mut x,
        "release.install",
        json!({"bundle":a["bundle"],"dest":"first"}),
    );
    assert_eq!(first["digest"], a["digest"]);
    let wrong = x.plan(
        "release.install",
        json!({"bundle":b["bundle"],"dest":"bad",
        "prior":"first","restore_point":b["digest"]}),
    );
    assert_eq!(x.cli(&wrong)["error"]["code"], "RESTORE_REQUIRED");
    assert!(!files.join("bad").exists());
    let second = committed(
        &mut x,
        "release.install",
        json!({"bundle":b["bundle"],"dest":"second",
        "prior":"first","restore_point":a["digest"]}),
    );
    assert_eq!(second["previous"], "first");
    assert_eq!(second["digest"], b["digest"]);
    let back = committed(
        &mut x,
        "release.install",
        json!({"bundle":a["bundle"],"dest":"restored",
        "prior":"second","restore_point":b["digest"]}),
    );
    assert_eq!(back["installation"], "restored");
    assert_eq!(back["previous"], "second");
    assert_eq!(back["digest"], a["digest"]);
    for (dest, version) in [("first", "v1"), ("second", "v2"), ("restored", "v1")] {
        let d = files.join(dest);
        assert_eq!(fs::read_to_string(d.join("README.md")).unwrap(), version);
        assert!(fs::read(d.join("botcore")).unwrap() == exe);
        assert_eq!(
            fs::metadata(d.join("botcore"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    let verified = x.call(
        "release.verify",
        json!({"source":"restored","target":TARGET,"root":"v1"}),
    );
    assert_eq!(verified["inventory"], a["digest"]);
    fs::write(files.join("bundle-v1/README.md"), b"edited").unwrap();
    let tampered = x.raw(
        "release.verify",
        json!({"source":"bundle-v1","target":TARGET,"root":"v1"}),
    );
    assert_eq!(tampered["error"]["code"], "INTEGRITY");
}

#[test]
fn reviewed_workspace_exports_an_independent_locked_kit() {
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    fs::create_dir_all(x.root.join("files")).unwrap();
    fs::create_dir_all(x.root.join("trust")).unwrap();
    let args = json!({"edition":"1.1","dest":"notice-workspace"});
    let kit = committed(&mut x, "author.kit", args);
    let source = x.root.join("files/notice-workspace");
    let mut entries = json!({});
    for entry in fs::read_dir(&source).unwrap() {
        let file = entry.unwrap();
        assert!(file.file_type().unwrap().is_file());
        entries[file.file_name().to_str().unwrap()] = json!(hash(&fs::read(file.path()).unwrap()));
    }
    assert_eq!(entries.as_object().unwrap().len(), 12);
    assert_eq!(kit["digest"], digest(&entries));
    assert_eq!(kit["catalog"], entries["catalog.json"]);
    assert_eq!(kit["fixtures"], entries["fixtures.json"]);
    let pin =
        json!({"source_hash":kit["digest"],"target":TARGET,"expires":EXPIRES,"revoked":false});
    fs::write(x.root.join("trust/kit-check"), pin.to_string()).unwrap();
    let report = committed(
        &mut x,
        "audit.run",
        json!({"sources":"notice-workspace",
        "profiles":["kit-check"],"phase":"inventory"}),
    );
    assert_eq!(report["gate"], "pass");
    assert_eq!(report["files"], 12);
    println!(
        "{}",
        json!({"export":kit,"root":entries,"inventory":report})
    );
}
