//! Offline pre-build inventory. Compile this file directly with reviewed rustc, never Cargo.
//! Usage: inventory VENDOR_DIR Cargo.lock [REVIEWED_ROOT_DIGEST]
//! Without a digest this only emits an inventory; it never approves a build.
//! The reviewer must inspect all flagged evidence, tree, toolchain and config before pinning.
#![forbid(unsafe_code)]
use std::{env, fs, io, path::Path};
fn ensure(ok: bool, reason: &str) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other(reason.to_string()))
    }
}
// FIPS 180-4 §6.2, only for bootstrap byte inventory. Cross-check with RustCrypto.
fn sha256(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut b = input.to_vec();
    b.push(128);
    while b.len() % 64 != 56 {
        b.push(0);
    }
    b.extend_from_slice(&((input.len() as u64) * 8).to_be_bytes());
    for chunk in b.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, s) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes(s.try_into().unwrap());
        }
        for i in 16..64 {
            let x = w[i - 15];
            let y = w[i - 2];
            w[i] = w[i - 16]
                .wrapping_add(w[i - 7])
                .wrapping_add(x.rotate_right(7) ^ x.rotate_right(18) ^ x >> 3)
                .wrapping_add(y.rotate_right(17) ^ y.rotate_right(19) ^ y >> 10);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut t] = h;
        for i in 0..64 {
            let p = t
                .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let q = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                .wrapping_add((a & b) ^ (a & c) ^ (b & c));
            [a, b, c, d, e, f, g, t] = [p.wrapping_add(q), a, b, c, d.wrapping_add(p), e, f, g];
        }
        for (out, part) in h.iter_mut().zip([a, b, c, d, e, f, g, t]) {
            *out = out.wrapping_add(part);
        }
    }
    h.map(|x| format!("{x:08x}")).concat()
}
fn deny(path: &Path, b: &[u8]) -> bool {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "c" | "cc"
            | "cpp"
            | "cxx"
            | "asm"
            | "s"
            | "a"
            | "so"
            | "dylib"
            | "dll"
            | "obj"
            | "o"
            | "lib"
            | "jar"
            | "exe"
            | "wasm"
            | "node"
            | "rlib"
    ) || [
        b"\x7fELF".as_slice(),
        b"MZ",
        b"!<arch>",
        b"\0asm",
        b"PK\x03\x04",
    ]
    .iter()
    .any(|s| b.starts_with(s))
    {
        return true;
    }
    let t = String::from_utf8_lossy(b);
    if path.ends_with("Cargo.toml") {
        let s = t.split_whitespace().collect::<String>();
        if [
            "links=",
            "dependencies.cc]",
            "dependencies.cmake]",
            "dep:cc\"",
            "dep:cmake\"",
            "openssl-sys",
            "-sys\"",
            "-sys]",
            "-sys=",
            "dep:bindgen\"",
            "dependencies.bindgen]",
        ]
        .iter()
        .any(|x| s.contains(x))
        {
            return true;
        }
    }
    ext == "rs"
        && [
            "cargo:rustc-link-lib",
            "cargo::rustc-link-lib",
            "cc::Build::",
            "cmake::Config::",
        ]
        .iter()
        .any(|x| t.contains(x))
}
fn walk(root: &Path, here: &Path, out: &mut Vec<String>, bad: &mut usize) -> io::Result<()> {
    ensure(here.symlink_metadata()?.is_dir(), "non-directory or link")?;
    for e in fs::read_dir(here)? {
        let e = e?;
        let p = e.path();
        let ft = e.file_type()?;
        if ft.is_dir() {
            walk(root, &p, out, bad)?;
            continue;
        }
        ensure(
            ft.is_file() && e.metadata()?.len() <= 64 << 20,
            "non-file or oversize",
        )?;
        let rel = p
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .ok_or(io::ErrorKind::InvalidData)?;
        ensure(!rel.contains(char::is_control), "ambiguous path")?;
        let b = fs::read(&p)?;
        out.push(format!("{}\t{}\t{}", sha256(&b), b.len(), rel));
        if deny(&p, &b) {
            *bad += 1;
            eprintln!("DENY\t{rel}");
        }
        if p.ends_with("Cargo.toml") || p.ends_with("build.rs") {
            eprintln!("REVIEW\t{rel}");
        }
        if p.extension().is_some_and(|x| x == "rs") {
            let text = std::str::from_utf8(&b).map_err(io::Error::other)?;
            for (n, line) in text.lines().enumerate() {
                if [
                    "extern \"",
                    "asm!",
                    "Command::",
                    "spawn(",
                    "include_bytes!",
                    "#[link",
                    "link_name",
                    "rustc-link",
                    "core::arch",
                    "std::arch",
                    "OUT_DIR",
                ]
                .iter()
                .any(|x| line.contains(x))
                {
                    eprintln!("REVIEW\t{rel}:{}\t{}", n + 1, line.trim().escape_default());
                }
            }
        }
    }
    Ok(())
}
fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().collect();
    ensure(
        matches!(args.len(), 3 | 4),
        "inventory VENDOR Cargo.lock [REVIEWED_ROOT_DIGEST]",
    )?;
    let root = Path::new(&args[1]);
    let mut rows = vec![
        format!("{}\tinventory.rs", sha256(include_bytes!("inventory.rs"))),
        format!("{}\tCargo.lock", sha256(&fs::read(&args[2])?)),
    ];
    let mut bad = 0;
    walk(root, root, &mut rows, &mut bad)?;
    ensure(rows.len() > 2, "empty inventory")?;
    rows.sort();
    let report = rows.join("\n") + "\n";
    print!("{report}");
    let digest = sha256(report.as_bytes());
    eprintln!("ROOT\t{digest}\tdenials={bad}");
    ensure(bad == 0, "prohibited input")?;
    ensure(
        args.get(3).and_then(|s| s.to_str()) == Some(digest.as_str()),
        "unreviewed root or source drift",
    )
}
#[test]
fn vectors() {
    assert_eq!(
        sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256(&vec![b'a'; 1000000]),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}
#[test]
fn hidden_native() {
    assert!(deny(
        Path::new("a/b/c/Cargo.toml"),
        b"[features]\ndefault=[]\nlatent=[\"dep:cc\"]\n[build-dependencies.cc]\noptional=true"
    ));
    assert!(deny(Path::new("a/b/c/data.txt"), b"\x7fELF"));
    assert!(deny(
        Path::new("a/b/c/build.rs"),
        b"fn main(){println!(\"cargo:rustc-link-lib=bad\");}"
    ));
}
