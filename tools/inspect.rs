//! Local evidence producer for an already-built Linux x86-64 binary.
//! Reads files only. Does not execute the target, Cargo, a linker or any other program.
#![forbid(unsafe_code)]
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    error::Error,
    fs,
    io::Write,
    path::Path,
};
type R<T> = Result<T, Box<dyn Error>>;
fn check(ok: bool, s: &str) -> R<()> {
    if ok { Ok(()) } else { Err(s.into()) }
}
fn sha(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn part(b: &[u8], off: usize, len: usize) -> R<&[u8]> {
    b.get(off..off.checked_add(len).ok_or("overflow")?)
        .ok_or_else(|| "truncated ELF".into())
}
fn num(b: &[u8], offset: usize, len: usize) -> R<usize> {
    let mut word = [0; 8];
    word[..len].copy_from_slice(part(b, offset, len)?);
    Ok(u64::from_le_bytes(word).try_into()?)
}
fn cstr(b: &[u8], base: usize) -> R<&str> {
    let rest = b.get(base..).ok_or("string offset")?;
    Ok(std::str::from_utf8(
        &rest[..rest
            .iter()
            .position(|x| *x == 0)
            .ok_or("unterminated string")?],
    )?)
}
// Read the section-backed ELF64 dynamic import table of a trusted toolchain output.
// It is a review aid, never a loader or verifier for arbitrary ELF files.
fn imports(elf: &[u8]) -> R<V> {
    check(
        elf.starts_with(b"\x7fELF\x02\x01") && num(elf, 18, 2)? == 62,
        "expected ELF64 x86-64",
    )?;
    let off = num(elf, 40, 8)?;
    let n = num(elf, 60, 2)?;
    check(
        num(elf, 58, 2)? == 64 && n > 0,
        "ELF requires section table",
    )?;
    let sections = part(elf, off, n * 64)?;
    let content = |hdr: &[u8]| part(elf, num(hdr, 24, 8)?, num(hdr, 32, 8)?);
    let mut libs = BTreeSet::new();
    let mut symbols = BTreeSet::new();
    let mut versions = BTreeSet::new();
    for h in sections.chunks_exact(64) {
        let kind = num(h, 4, 4)?;
        if !matches!(kind, 6 | 11) {
            continue;
        }
        let strings = content(part(sections, num(h, 40, 4)? * 64, 64)?)?;
        let width = if kind == 6 { 16 } else { 24 };
        let data = content(h)?;
        check(
            num(h, 56, 8)? == width && data.len() % width == 0,
            "entry size",
        )?;
        for entry in data.chunks_exact(width) {
            if kind == 6 {
                match num(entry, 0, 8)? {
                    1 => {
                        libs.insert(cstr(strings, num(entry, 8, 8)?)?);
                    }
                    15 | 29 => return Err("unexpected library search path".into()),
                    _ => (),
                }
            } else if num(entry, 6, 2)? == 0 && num(entry, 0, 4)? != 0 {
                symbols.insert(cstr(strings, num(entry, 0, 4)?)?);
            }
        }
        for token in strings.split(|b| *b == 0) {
            if token.starts_with(b"GLIBC_") || token.starts_with(b"GCC_") {
                versions.insert(std::str::from_utf8(token)?);
            }
        }
    }
    check(
        !libs.is_empty() && !symbols.is_empty(),
        "missing import evidence",
    )?;
    check(
        libs.iter().all(|l| {
            matches!(
                *l,
                "libc.so.6"
                    | "libgcc_s.so.1"
                    | "ld-linux-x86-64.so.2"
                    | "libm.so.6"
                    | "libpthread.so.0"
                    | "libdl.so.2"
                    | "librt.so.1"
            )
        }),
        "unapproved shared library",
    )?;
    Ok(
        json!({"dt_needed":libs,"undefined_symbols":symbols,"runtime_versions":versions,"elf_sha256":sha(elf),"bytes":elf.len(),"evidence":"static ELF64 imports only"}),
    )
}
fn role(name: &str) -> R<&'static str> {
    Ok(match name {
        "redb" => "transactional local store",
        "libc" => "target-specific platform declarations",
        "serde" | "serde_core" | "serde_json" => "bounded JSON interchange",
        "memchr" | "itoa" | "ryu" => "JSON search and number formatting",
        "cfg-if" | "cpufeatures" => "compile-time target selection and CPU feature plumbing",
        "ed25519" | "ed25519-dalek" | "signature" | "curve25519-dalek" | "subtle" => {
            "Ed25519 and constant-time operations"
        }
        "sha2" | "digest" | "crypto-common" | "block-buffer" | "generic-array" | "typenum" => {
            "portable SHA-2 and fixed buffers"
        }
        "semver" | "rustc_version" | "version_check" => "build-time compiler discovery",
        "serde_derive"
        | "curve25519-dalek-derive"
        | "quote"
        | "syn"
        | "unicode-ident"
        | "proc-macro2" => "conditional macro dependency",
        "fiat-crypto" => "alternate conditional curve arithmetic",
        _ => return Err(format!("unreviewed crate {name}").into()),
    })
}
fn list(v: &V) -> R<&Vec<V>> {
    v.as_array().ok_or_else(|| "metadata array expected".into())
}
fn text(v: &V) -> R<&str> {
    v.as_str().ok_or_else(|| "metadata string expected".into())
}
fn clean(id: &V) -> R<&str> {
    let id = text(id)?;
    if id.starts_with("path+") {
        return Ok("botcore");
    }
    Ok(id.rsplit_once('#').ok_or("unexpected package ID")?.1)
}
fn inventory(vendor: &Path, lock: &str, all: &V, host: &V) -> R<(Vec<V>, String)> {
    let mut notices = String::from(
        "Offline review copy. No first-party licence is granted.\nExisting upstream terms follow, including conditional packages.\n",
    );
    let mut packages = Vec::new();
    let mut sorted = BTreeMap::new();
    for p in list(&all["packages"])? {
        if p["source"].is_null() {
            check(p["name"] == "botcore", "unreviewed path package")?;
            continue;
        }
        let name = text(&p["name"])?;
        let purpose = role(name)?;
        let version = text(&p["version"])?;
        let source = text(&p["source"])?;
        let dir = vendor.join(name);
        let checksum: V = serde_json::from_slice(&fs::read(dir.join(".cargo-checksum.json"))?)?;
        let archive = text(&checksum["package"])?;
        let line = format!(
            "name = \"{name}\"\nversion = \"{version}\"\nsource = \"{source}\"\nchecksum = \"{archive}\""
        );
        check(lock.contains(&line), "vendor and lock mismatch")?;
        let mut entries = BTreeMap::new();
        let mut has_license = false;
        for (filename, expected) in checksum["files"].as_object().ok_or("checksum files")? {
            check(
                Path::new(filename)
                    .components()
                    .all(|x| matches!(x, std::path::Component::Normal(_))),
                "invalid vendor path",
            )?;
            let file = dir.join(filename);
            check(file.symlink_metadata()?.is_file(), "invalid vendor file")?;
            let b = fs::read(&file)?;
            check(expected == &sha(&b), "modified vendor file")?;
            entries.insert(filename, expected);
            if !filename.contains('/')
                && ["LICENSE", "COPYING", "NOTICE"]
                    .iter()
                    .any(|n| filename.to_uppercase().starts_with(n))
            {
                has_license = true;
                notices.push_str(&format!(
                    "\n--- {name} {version} / {filename} ---\n{}\n",
                    std::str::from_utf8(&b)?
                ));
            }
        }
        check(has_license, "missing upstream licence")?;
        let mut parents = vec![];
        for node in list(&all["resolve"]["nodes"])? {
            for dep in list(&node["deps"])? {
                if dep["pkg"] == p["id"] {
                    parents.push(json!({"parent":clean(&node["id"])?,"edge":dep["dep_kinds"]}));
                }
            }
        }
        let default = p["features"]["default"].clone();
        let host_node = list(&host["resolve"]["nodes"])?
            .iter()
            .find(|n| n["id"] == p["id"]);
        let resolved = list(&all["resolve"]["nodes"])?
            .iter()
            .find(|n| n["id"] == p["id"])
            .ok_or("missing node")?;
        let kinds = list(&p["targets"])?
            .iter()
            .flat_map(|t| {
                t["kind"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str())
            })
            .collect::<BTreeSet<_>>();
        sorted.insert(name,json!({"name":name,"version":version,"source":source,"archive_sha256":archive,
             "vendor_manifest_sha256":sha(&serde_json::to_vec(&entries)?),"file_count":entries.len(),"license":p["license"],
             "declared_targets":kinds,"default_features":default,"all_target_features":resolved["features"],
             "linux_all_profiles_features":host_node.map(|n|&n["features"]),"parents":parents,"purpose":purpose}));
    }
    check(
        sorted.len() == lock.matches("checksum = ").count(),
        "omitted lock entry",
    )?;
    packages.extend(sorted.into_values());
    Ok((packages, notices))
}
fn make_file(p: &Path, b: &[u8]) -> R<()> {
    let mut f = fs::File::create_new(p)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(())
}
fn main() -> R<()> {
    let a = env::args().collect::<Vec<_>>();
    if a.len() == 2 {
        println!(
            "{}",
            serde_json::to_string_pretty(&imports(&fs::read(&a[1])?)?)?
        );
        return Ok(());
    }
    check(
        a.len() == 8,
        "inspect VENDOR LOCK ALL_METADATA FILTERED_METADATA INVENTORY_TSV BINARY NEW_DIRECTORY",
    )?;
    let lock = fs::read_to_string(&a[2])?;
    let all = serde_json::from_slice(&fs::read(&a[3])?)?;
    let target = serde_json::from_slice(&fs::read(&a[4])?)?;
    let root = sha(&fs::read(&a[5])?);
    let binary = fs::read(&a[6])?;
    let (packages, notices) = inventory(Path::new(&a[1]), &lock, &all, &target)?;
    let linked = imports(&binary)?;
    let sbom = json!({"schema":"bc.review-sbom/1","target":"x86_64-unknown-linux-gnu","dependency_scope":"all locked targets and profiles, filtered host column separate",
        "preflight_root":root,"lock_sha256":sha(lock.as_bytes()),"packages":packages,"link":linked,
        "third_party_notices_sha256":sha(notices.as_bytes()),"clearance":"pending","trust":"local-test"});
    let out = Path::new(&a[7]);
    fs::DirBuilder::new().create(out)?;
    make_file(&out.join("SBOM.json"), &serde_json::to_vec(&sbom)?)?;
    make_file(&out.join("NOTICES.txt"), notices.as_bytes())?;
    make_file(&out.join("botcore"), &binary)?;
    println!(
        "{} packages, {} bytes, SHA-256 {}, dependency root {}",
        packages.len(),
        binary.len(),
        sha(&binary),
        root
    );
    Ok(())
}
#[test]
fn truncated() {
    assert!(imports(b"\x7fELF\x02\x01").is_err());
}
#[test]
fn reads_current() {
    assert!(imports(&fs::read(std::env::current_exe().unwrap()).unwrap()).is_ok());
}
