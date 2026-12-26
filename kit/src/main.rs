//! `bc-kit`: start, build, check, test, document, sign and publish a Bot Core
//! package from one typed Rust function. Everything runs locally and offline;
//! nothing is uploaded, paid for or registered anywhere.
#[allow(dead_code)]
#[path = "../../src/platform.rs"]
mod platform;
#[path = "../../src/components/sandbox.rs"]
mod sandbox;

use bc_kit::pkgcore::{self as core, Files};
use bc_kit::{Value, json};
use ed25519_dalek::{Signer, SigningKey};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    thread,
    time::{Duration, Instant},
};

const TARGET: &str = "x86_64-unknown-linux-gnu";
const KIT: &str = env!("CARGO_PKG_VERSION");
/// Hosts a new package accepts: from the first host with `package.*` up to,
/// not including, the next breaking series.
const HOST_MIN: &str = "0.1.0-rc.5";
const HOST_MAX: &str = "0.2.0";
const NATIVE_FILE: &str = "module-x86_64-unknown-linux-gnu";
const WASM_FILE: &str = "module.wasm";

const STARTER: [(&str, &str); 8] = [
    ("Cargo.toml", include_str!("../starter/Cargo.toml.txt")),
    // The kit's own lock, so a new package builds with the same reviewed dependency versions.
    ("Cargo.lock", include_str!("../Cargo.lock")),
    ("src/main.rs", include_str!("../starter/src/main.rs")),
    ("package.json", include_str!("../starter/package.json")),
    ("cases.json", include_str!("../starter/cases.json")),
    ("tutor.md", include_str!("../starter/tutor.md")),
    ("TERMS.md", include_str!("../starter/TERMS.md")),
    ("README.md", include_str!("../starter/README.md")),
];

const USAGE: &str = "bc-kit <command> ...

  init <dir> --publisher <name> --id <name> [--kit <kit folder>] [--data]
                                              start a package from the tiny starter
  sample <dir> [--case <id>]                  show the exact frame your function receives
  build <dir> [--offline] [--kit <folder>]    compile and assemble dist/<id>-<version>.bcpkg
  check <file.bcpkg>                          verify a package the way the host does
  conform (or test) <file.bcpkg>              run every case through the module, as the host will
  call <file.bcpkg> --case <id>               run one case and print the result
  call <file.bcpkg> --input <file.json>       run a call you wrote, as in cases.json
  docs <file.bcpkg> [--out <file.md>]         write the package's reference page
  inspect <file.bcpkg>                        print identity, digests and the four answers' inputs
  keygen --publisher <name> --out <dir> [--expires <time>]
                                              make a publisher signing key and its public pin
  sign <file.bcpkg> --key <secret.json>       write <file.bcpkg>.sig beside the package
  grant <file.bcpkg> --key <secret.json> --out <file> [--expires <time>]
                                              write a synthetic local entitlement for testing
  publish <file.bcpkg> --to <dir>             copy into a local folder registry with index.json
  version                                     print the kit version and its host range

For imported types, pass --dependency <owner.bcpkg> for each provider or
--registry <local publish folder> to build, sample, check, conform, test and call.
Times are UTC with microseconds, for example 2027-01-01T00:00:00.000000Z.";

struct Fail(String);
type Res<T = ()> = Result<T, Fail>;
fn fail<T>(s: impl Into<String>) -> Res<T> {
    Err(Fail(s.into()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(Fail(msg)) => {
            eprintln!("bc-kit: {msg}");
            ExitCode::from(2)
        }
    }
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}
fn need_flag<'a>(args: &'a [String], name: &str) -> Res<&'a str> {
    flag(args, name).ok_or_else(|| Fail(format!("missing {name}. Run `bc-kit help`.")))
}
fn positional(args: &[String], what: &str) -> Res<PathBuf> {
    args.get(1)
        .filter(|a| !a.starts_with("--"))
        .map(PathBuf::from)
        .ok_or_else(|| Fail(format!("missing {what}. Run `bc-kit help`.")))
}
fn print(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn run(args: &[String]) -> Res<ExitCode> {
    match args.first().map(String::as_str) {
        Some("init") => init(args),
        Some("sample") => sample(args),
        Some("build") => build(args),
        Some("check") => check(args),
        Some("conform" | "test") => conform(args),
        Some("call") => call(args),
        Some("docs") => docs(args),
        Some("inspect") => inspect(args),
        Some("keygen") => keygen(args),
        Some("sign") => sign(args),
        Some("grant") => grant(args),
        Some("publish") => publish(args),
        Some("version") => {
            print(
                &json!({"kit":KIT,"target":TARGET,"host":{"api":1,"core":{"min":HOST_MIN,"max":HOST_MAX}},"protocol":core::FRAME}),
            );
            Ok(ExitCode::SUCCESS)
        }
        Some("help" | "--help" | "-h") | None => {
            println!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        Some(other) => fail(format!("unknown command '{other}'. Run `bc-kit help`.")),
    }
}

// ---------- init ----------

// The installed tool must work without its original checkout. Preserve the
// relative layout used by the shared validation code in the library.
fn write_sdk(root: &Path) -> Res<()> {
    let manifest = include_str!("../Cargo.toml");
    let (lib, rest) = manifest.split_once("[[bin]]").expect("kit has a binary");
    let (_, deps) = rest.split_once("[dependencies]").expect("kit dependencies");
    // The starter owns the workspace and build profiles. A nested root would prevent compilation.
    let (deps, _) = deps
        .split_once("[profile.release]")
        .expect("kit release profile");
    // Only the command itself runs WebAssembly. A package never links that.
    let deps: String = deps
        .lines()
        .filter(|line| !line.starts_with("wasmi="))
        .map(|line| format!("{line}\n"))
        .collect();
    let cargo = format!("{lib}[dependencies]{deps}");
    for (name, body) in [
        ("kit/Cargo.toml", cargo.as_str()),
        ("kit/src/lib.rs", include_str!("lib.rs")),
        ("kit/src/wasm_abi.rs", include_str!("wasm_abi.rs")),
        ("kit/src/exact/mod.rs", include_str!("exact/mod.rs")),
        (
            "src/components/pkgcore.rs",
            include_str!("../../src/components/pkgcore.rs"),
        ),
        (
            "src/compat/decimal.rs",
            include_str!("../../src/compat/decimal.rs"),
        ),
        ("src/strict.rs", include_str!("../../src/strict.rs")),
    ] {
        let file = root.join(name);
        fs::create_dir_all(file.parent().unwrap())
            .and_then(|_| fs::write(&file, body))
            .map_err(|e| Fail(format!("writing {}: {e}", file.display())))?;
    }
    Ok(())
}
fn init(args: &[String]) -> Res<ExitCode> {
    let dir = positional(args, "the new package directory")?;
    let publisher = need_flag(args, "--publisher")?;
    let id = need_flag(args, "--id")?;
    if !core::token(publisher, 64) || matches!(publisher, "host" | "bc") {
        return fail(format!(
            "publisher '{publisher}' must be lowercase letters, digits, '-' or '.', up to 64. 'host' and 'bc' are reserved."
        ));
    }
    if !core::token(id, 64) || id.contains('.') {
        return fail(format!(
            "id '{id}' must be lowercase letters, digits or '-', up to 64."
        ));
    }
    if dir.exists()
        && fs::read_dir(&dir)
            .map(|mut d| d.next().is_some())
            .unwrap_or(true)
    {
        return fail(format!(
            "{} exists and is not empty. Choose a new directory.",
            dir.display()
        ));
    }
    let data = args.iter().any(|a| a == "--data");
    let kit = if let Some(path) = flag(args, "--kit") {
        let kit = fs::canonicalize(path).map_err(|e| Fail(format!("kit folder {path}: {e}")))?;
        if !kit.join("src/lib.rs").is_file() {
            return fail(format!(
                "{} is not the kit folder (no src/lib.rs). Pass --kit <path to the kit folder>.",
                kit.display()
            ));
        }
        kit
    } else {
        if !data {
            write_sdk(&dir.join("sdk"))?;
        }
        PathBuf::from("sdk/kit")
    };
    for (name, text) in STARTER {
        if data
            && matches!(
                name,
                "Cargo.toml" | "Cargo.lock" | "src/main.rs" | "README.md"
            )
        {
            continue;
        }
        let body = text
            .replace("{{publisher}}", publisher)
            .replace("{{id}}", id)
            .replace("{{crate}}", id)
            .replace("{{kit}}", &kit.display().to_string())
            .replace("{{host_min}}", HOST_MIN)
            .replace("{{host_max}}", HOST_MAX);
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap())
            .map_err(|e| Fail(format!("{}: {e}", path.display())))?;
        fs::write(&path, body).map_err(|e| Fail(format!("{}: {e}", path.display())))?;
    }
    let edit = if data {
        let path = dir.join("package.json");
        let mut m = read_json(&path)?;
        m["isolation"] = json!("inert");
        m["parts"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"rules","role":"data","file":"rules.json"}));
        m["capabilities"][0]["execution"] = json!({"kind":"data","part":"rules"});
        fs::write(path, serde_json::to_string_pretty(&m).unwrap())
            .map_err(|e| Fail(e.to_string()))?;
        fs::write(
            dir.join("rules.json"),
            include_str!("../starter/rules.json"),
        )
        .map_err(|e| Fail(e.to_string()))?;
        "edit rules.json (the host evaluates the rules)"
    } else {
        "edit src/main.rs (your typed function)"
    };
    print(
        &json!({"created":dir,"next":[edit,"edit package.json and cases.json",
        format!("bc-kit build {}", dir.display()),format!("bc-kit conform {}/dist/{id}-0.1.0.bcpkg", dir.display())]}),
    );
    Ok(ExitCode::SUCCESS)
}

// ---------- reading a source directory ----------

/// Read an author's JSON file: syntax errors with line and column, then the
/// host's exact reader for the value (repeated keys refused, integers only).
fn read_json(path: &Path) -> Res<Value> {
    let bytes = fs::read(path).map_err(|e| Fail(format!("cannot read {}: {e}", path.display())))?;
    serde_json::from_slice::<Value>(&bytes)
        .map_err(|e| Fail(format!("{} is not valid JSON: {e}", path.display())))?;
    bc_kit::read_document(&bytes).map_err(|e| Fail(format!("{} is refused by the host's document reader ({e}): a key is repeated, a number is not a whole number, or the file is over 1 MiB", path.display())))
}
/// The file and target of the module this package asks for. A sandboxed
/// package carries one WebAssembly file, and any other carries a Linux program.
fn module_of(m: &Value) -> (&'static str, &'static str) {
    if m["isolation"] == "sandboxed" {
        (WASM_FILE, core::WASM)
    } else {
        (NATIVE_FILE, TARGET)
    }
}
/// The manifest as written by the author, with the parts the kit owns added:
/// the module part and its target, and the case counts.
fn source_manifest(dir: &Path, args: &[String]) -> Res<(Value, Files)> {
    let mut m = read_json(&dir.join("package.json"))?;
    if m.get("imports").is_some() {
        return fail(
            "The kit generates imports. Declare dependencies, reference the type by id and supply --dependency or --registry.",
        );
    }
    let pins = resolve_imports(&m, args)?;
    if !pins.is_empty() {
        m["imports"] = Value::Array(pins);
    }
    if m.get("files").is_some() {
        return fail(
            "package.json must not list 'files'. The kit writes that list from the actual bytes.",
        );
    }
    let mut files = Files::new();
    for p in m["parts"].as_array().cloned().unwrap_or_default() {
        let f = p["file"].as_str().unwrap_or_default();
        if p["role"] == "module" {
            return fail(
                "package.json must not list the module part. The kit adds it from the build.",
            );
        }
        let bytes = fs::read(dir.join(f)).map_err(|e| {
            Fail(format!(
                "part '{}' names file '{f}', which cannot be read: {e}",
                p["name"].as_str().unwrap_or("?")
            ))
        })?;
        files.insert(f.to_owned(), bytes);
    }
    let modules = m["capabilities"]
        .as_array()
        .is_some_and(|c| c.iter().any(|c| c["execution"]["kind"] == "module"));
    if modules {
        let (file, target) = module_of(&m);
        if let Some(parts) = m["parts"].as_array_mut() {
            parts.push(json!({"name":"module","role":"module","file":file,"target":target}));
        }
        m["targets"] = json!([target]);
    } else {
        m["targets"] = json!(["any"]);
    }
    let suite = core::part(&m, m["evaluation"]["suite"].as_str().unwrap_or_default()).cloned();
    if let Some(s) = suite {
        let doc: Value = serde_json::from_slice(
            files
                .get(s["file"].as_str().unwrap_or_default())
                .map(Vec::as_slice)
                .unwrap_or(b"{}"),
        )
        .unwrap_or(Value::Null);
        let count = |k: &str| {
            doc["cases"]
                .as_array()
                .map_or(0, |c| c.iter().filter(|x| x["kind"] == k).count())
        };
        m["evaluation"]["golden"] = json!(count("golden"));
        m["evaluation"]["negative"] = json!(count("negative"));
    }
    Ok((m, files))
}

// ---------- diagnostics ----------

fn explain(code: &str) -> &'static str {
    match code {
        "MISSING_FIELD" => "a required field is missing",
        "UNKNOWN_FIELD" => {
            "a field is not part of the format (check spelling; unknown fields are refused, never ignored)"
        }
        "INVALID_MANIFEST" => {
            "a manifest value is outside its rule (names, versions, parts, rights, explanation, support or rollback)"
        }
        "INVALID_TYPE" => {
            "a type schema is wrong: ids are '<publisher>.type/<name>', kinds are string, id, time, boolean, integer, enum, array, object"
        }
        "INVALID_CAPABILITY" => {
            "a capability field is wrong: ports need 'port' and 'type', names use a-z, 0-9, '_' or '-', 1 to 32 distinct reasons"
        }
        "WRONG_ADAPTER" => {
            "the execution part doesn’t match the package. Use a module part for 'module' and a data part for 'data'. If the module is sandboxed, remove its data parts and put the data in the module’s code."
        }
        "RESERVED" => "execution kind 'builtin' belongs to the host",
        "ISOLATION_UNAVAILABLE" => {
            "the isolation setting doesn’t match. Use 'sandboxed' for a WebAssembly module, 'trusted-same-user' for native code or 'inert' for data alone."
        }
        "PERMISSION_UNSUPPORTED" => {
            "permissions may only read node-inputs, node-state or package-data and propose node-outputs or node-state"
        }
        "QUOTA" => {
            "a limit is above its ceiling (input 32768, output 8192, state 4096 bytes, wall 2000 ms, memory 64 MiB)"
        }
        "EFFECTS_UNSUPPORTED" => {
            "effects must be []: a capability proposes outputs, the host decides what leaves"
        }
        "CHECKS_REQUIRED" => {
            "cases.json is missing or wrong: bc.cases/1 with 1 to 64 cases, golden cases expect status, outputs and reason codes"
        }
        "INVALID_RULES" => "the bc.rules/1 document is wrong",
        "DUPLICATE" => "a name is used twice",
        "MALFORMED" => "a JSON part does not parse",
        "DIGEST_MISMATCH" => {
            "a file's bytes do not match its listed size or SHA-256: the package was changed after it was built"
        }
        "INTEGRITY" => {
            "the file is not in canonical form: rebuild it with bc-kit, never edit a .bcpkg"
        }
        "UNSUPPORTED_VERSION" => "the schema id is not one this kit and host read",
        "TOO_LARGE" => "the package is over 32 MiB",
        _ => "see docs/author-kit.md, section Errors",
    }
}
fn missing_unknown(v: &Value, required: &str, optional: &str) -> Vec<String> {
    let Some(o) = v.as_object() else {
        return vec!["is not an object".into()];
    };
    let mut out = vec![];
    for k in required.split_whitespace() {
        if !o.contains_key(k) {
            out.push(format!("missing '{k}'"));
        }
    }
    for k in o.keys() {
        if !required
            .split_whitespace()
            .chain(optional.split_whitespace())
            .any(|x| x == k)
        {
            out.push(format!("unknown '{k}'"));
        }
    }
    out
}
/// Locate the first problem in a manifest by checking it piece by piece with
/// the host's own functions.
fn diagnose(m: &Value, files: &Files) -> Vec<String> {
    let mut out = vec![];
    // A source manifest has no 'files' list yet: bc-kit build writes it.
    let listed;
    let m = if m.get("files").is_none() {
        let mut x = m.clone();
        x["files"] = core::file_list(files);
        listed = x;
        &listed
    } else {
        m
    };
    for x in missing_unknown(m, core::MANIFEST_REQUIRED, core::MANIFEST_OPTIONAL) {
        out.push(format!("package.json: {x}"));
    }
    let publisher = m["publisher"].as_str().unwrap_or_default();
    let mut own = core::declared_types(m);
    for (i, t) in m["types"].as_array().into_iter().flatten().enumerate() {
        match core::check_type_schema(t, publisher) {
            Ok(()) => {
                own.insert(t["id"].as_str().unwrap_or_default().to_owned(), t.clone());
            }
            Err(c) => out.push(format!(
                "types[{i}] '{}': {c}: {}",
                t["id"].as_str().unwrap_or("?"),
                explain(&c)
            )),
        }
    }
    for (i, c) in m["capabilities"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let n = c["name"].as_str().unwrap_or("?");
        for side in ["inputs", "outputs"] {
            for (j, p) in c[side].as_array().into_iter().flatten().enumerate() {
                if let Err(e) = core::check_port(p, &own) {
                    let t = p["type"].as_str().unwrap_or("?");
                    let hint = if core::lookup_type(t, &own, &core::host_types()).is_none() {
                        format!("type '{t}' is not declared in 'types' and is not a host type")
                    } else {
                        explain(&e).into()
                    };
                    out.push(format!(
                        "capabilities[{i}] '{n}' {side}[{j}] '{}': {e}: {hint}",
                        p["port"].as_str().unwrap_or("?")
                    ));
                }
            }
        }
        if let Err(e) = core::check_capability(c, m, files, &own) {
            out.push(format!("capabilities[{i}] '{n}': {e}: {}", explain(&e)));
        }
    }
    if let Some(s) = core::part(m, m["evaluation"]["suite"].as_str().unwrap_or_default()) {
        if let Some(Ok(doc)) = files
            .get(s["file"].as_str().unwrap_or_default())
            .map(|b| core::parse_doc(b))
        {
            if let Err(e) = core::check_cases(&doc, m, &own) {
                out.push(format!(
                    "{}: {e}: {}",
                    s["file"].as_str().unwrap_or("cases"),
                    explain(&e)
                ));
                for (i, k) in doc["cases"].as_array().into_iter().flatten().enumerate() {
                    let cap = core::capability(
                        m,
                        k.get("capability")
                            .and_then(Value::as_str)
                            .unwrap_or(doc["capability"].as_str().unwrap_or_default()),
                    );
                    match cap.map(|c| core::complete_call(c, &k["call"])) {
                        None => out.push(format!(
                            "  case[{i}] '{}': names no capability of this package",
                            k["id"].as_str().unwrap_or("?")
                        )),
                        Some(Err(e)) => out.push(format!(
                            "  case[{i}] '{}': call: {e}",
                            k["id"].as_str().unwrap_or("?")
                        )),
                        Some(Ok(_)) => {}
                    }
                }
            }
        }
    }
    if out.is_empty() {
        if let Err(e) = core::check_manifest(m, files) {
            out.push(format!("package.json: {e}: {}", explain(&e)));
        }
    }
    out
}

// ---------- build ----------

// Cargo can preserve the configured spelling in paths baked into modules
// while other inputs use the canonical directory. Remap both forms.
fn vendor_flags(dir: &Path) -> Res<Vec<String>> {
    let absolute = std::path::absolute(dir).map_err(|e| Fail(format!("BC_VENDOR_DIR: {e}")))?;
    let real = fs::canonicalize(dir).map_err(|e| Fail(format!("BC_VENDOR_DIR: {e}")))?;
    let mut paths = vec![absolute, real];
    paths.dedup();
    Ok(paths
        .into_iter()
        .map(|p| format!("--remap-path-prefix={}=/vendor", p.display()))
        .collect())
}

#[cfg(all(test, unix))]
#[test]
fn both_spellings_of_a_linked_vendor_directory_are_remapped() {
    let dir = std::env::temp_dir().join(format!("linked vendor {}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let link = dir.join("pinned crates");
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let flags = vendor_flags(&link).unwrap_or_else(|err| panic!("{}", err.0));
    assert_eq!(flags.len(), 2);
    for path in [&link, &fs::canonicalize(&dir).unwrap()] {
        assert!(flags.contains(&format!("--remap-path-prefix={}=/vendor", path.display())));
    }
    fs::remove_dir_all(dir).unwrap();
}

/// Where cargo put this package's own WebAssembly file, by its build messages.
fn wasm_library(dir: &Path, messages: &[u8]) -> Option<PathBuf> {
    messages
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter(|m| {
            m["reason"] == "compiler-artifact"
                && m["manifest_path"]
                    .as_str()
                    .is_some_and(|p| Path::new(p) == dir.join("Cargo.toml"))
        })
        .flat_map(|m| m["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(PathBuf::from))
        .find(|f| f.extension().is_some_and(|x| x == "wasm"))
}

fn build(args: &[String]) -> Res<ExitCode> {
    let dir = fs::canonicalize(positional(args, "the package directory")?)
        .map_err(|e| Fail(format!("package directory: {e}")))?;
    let (mut m, mut files) = source_manifest(&dir, args)?;
    let (module_file, target) = module_of(&m);
    if m["targets"] == json!([target]) {
        let kit = flag(args, "--kit")
            .map(PathBuf::from)
            .unwrap_or_else(|| dir.join("sdk/kit"));
        let kit = fs::canonicalize(&kit).unwrap_or(kit);
        let cargo_home = std::env::var("CARGO_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cargo")
            });
        // Cargo's encoded form keeps a directory containing spaces as one
        // argument. More specific mappings come last and take precedence.
        let mut flags = vec![format!(
            "--remap-path-prefix={}=/cargo",
            cargo_home.display()
        )];
        if let Some(parent) = kit.parent() {
            flags.push(format!("--remap-path-prefix={}=/core", parent.display()));
        }
        flags.push(format!("--remap-path-prefix={}=/bc-kit", kit.display()));
        flags.push(format!("--remap-path-prefix={}=/author", dir.display()));
        if let Some(vendor) = std::env::var_os("BC_VENDOR_DIR") {
            flags.extend(vendor_flags(Path::new(&vendor))?);
        }
        let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
        cmd.args(["build", "--release"])
            .current_dir(&dir)
            .env("CARGO_TARGET_DIR", dir.join("target"))
            .env_remove("RUSTFLAGS")
            .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
        if args.iter().any(|a| a == "--offline") {
            cmd.arg("--offline");
        }
        let wasm = target == core::WASM;
        if wasm {
            cmd.args(["--lib", "--target", target])
                .arg("--message-format=json-render-diagnostics")
                .stdout(Stdio::piped());
        } else {
            cmd.args(["--bin", "module"]);
        }
        eprintln!("bc-kit: compiling the module (cargo build --release) ...");
        let done = cmd
            .stderr(Stdio::inherit())
            .spawn()
            .and_then(|child| child.wait_with_output())
            .map_err(|e| {
                Fail(format!(
                    "cannot start cargo: {e}. Install Rust 1.91 or later."
                ))
            })?;
        if !done.status.success() {
            let target = if wasm {
                " If the wasm32-unknown-unknown target may be missing, run `rustup target add wasm32-unknown-unknown` first."
            } else {
                ""
            };
            return fail(format!(
                "the Rust build failed. Find the file and line in the compiler’s message above, fix the error and run bc-kit build again.{target}"
            ));
        }
        let built = if wasm {
            wasm_library(&dir, &done.stdout).ok_or_else(|| {
                Fail("the build made no WebAssembly file. In Cargo.toml, give [lib] crate-type = [\"cdylib\"], or [\"rlib\", \"cdylib\"].".into())
            })?
        } else {
            dir.join("target/release/module")
        };
        let bytes = fs::read(&built).map_err(|e| Fail(format!("built module missing: {e}")))?;
        files.insert(module_file.to_owned(), bytes);
    }
    let bytes = match core::encode_package(&m, &files) {
        Ok(b) => b,
        Err(code) => {
            let mut lines = diagnose(&m, &files);
            if lines.is_empty() {
                lines.push(format!("{code}: {}", explain(&code)));
            }
            return fail(format!(
                "the package does not verify:\n  {}",
                lines.join("\n  ")
            ));
        }
    };
    let p = core::decode_package(&bytes)
        .map_err(|e| Fail(format!("internal: built bytes do not verify ({e})")))?;
    m = p.manifest.clone();
    let name = format!(
        "{}-{}.bcpkg",
        m["id"].as_str().unwrap_or("package"),
        m["version"].as_str().unwrap_or("0")
    );
    let dist = dir.join("dist");
    fs::create_dir_all(&dist).map_err(|e| Fail(format!("dist: {e}")))?;
    let out = dist.join(&name);
    fs::write(&out, &bytes).map_err(|e| Fail(format!("{}: {e}", out.display())))?;
    // The exact canonical manifest bytes, so that the SHA-256 of this file is
    // the package digest a release record pins as `manifest_digest`.
    let manifest_out = dist.join(format!("{}.manifest.json", name.trim_end_matches(".bcpkg")));
    fs::write(&manifest_out, m.to_string()).map_err(|e| Fail(format!("{e}")))?;
    let mut next = vec![
        "bc-kit".to_string(),
        "conform".to_string(),
        out.display().to_string(),
    ];
    for pair in args.windows(2) {
        if matches!(pair[0].as_str(), "--dependency" | "--registry") {
            next.extend_from_slice(pair);
        }
    }
    let command = next
        .iter()
        .map(|s| {
            if s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
            {
                s.clone()
            } else {
                format!("'{}'", s.replace('\'', "'\"'\"'"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    print(
        &json!({"package":out,"manifest":manifest_out,"identity":core::identity(&m),"version":m["version"],"edition":m["edition"],
        "digest":p.digest,"download":p.download,"size":bytes.len(),
        "executable":p.files.get(module_file).map(|b| core::sha256_hex(b)),
        "next":command,"next_args":next}),
    );
    Ok(ExitCode::SUCCESS)
}

fn load(path: &Path) -> Res<core::Package> {
    let bytes = fs::read(path).map_err(|e| Fail(format!("cannot read {}: {e}", path.display())))?;
    core::decode_package(&bytes).map_err(|code| {
        let mut detail = String::new();
        if let Ok(doc) = serde_json::from_slice::<Value>(&bytes) {
            let mut files = Files::new();
            for (k, v) in doc["files"].as_object().into_iter().flatten() {
                if let Ok(b) = core::b64_decode(v.as_str().unwrap_or_default()) {
                    files.insert(k.clone(), b);
                }
            }
            let lines = diagnose(&doc["manifest"], &files);
            if !lines.is_empty() {
                detail = format!("\n  {}", lines.join("\n  "));
            }
        }
        Fail(format!(
            "{} does not verify: {code}: {}{detail}",
            path.display(),
            explain(&code)
        ))
    })
}
/// Reconstruct imported definitions from verified direct releases. Never
/// accept a hand-written copy of another publisher's type in package.json.
fn resolve_imports(m: &Value, args: &[String]) -> Res<Vec<Value>> {
    let local = m["types"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["id"].as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let host = core::host_types();
    let needed = core::referenced_types(m)
        .into_iter()
        .filter(|id| !local.contains(id.as_str()) && !host.contains_key(id))
        .collect::<Vec<_>>();
    if needed.is_empty() {
        return Ok(vec![]);
    }
    let mut paths = vec![];
    for (i, flag) in args.iter().enumerate() {
        if !matches!(flag.as_str(), "--dependency" | "--registry") {
            continue;
        }
        let path = PathBuf::from(
            args.get(i + 1)
                .ok_or_else(|| Fail(format!("missing path after {flag}")))?,
        );
        if flag == "--dependency" {
            paths.push((path, None));
            continue;
        }
        let index = read_json(&path.join("index.json"))?;
        if index["schema"] != "bc.local-registry/1" {
            return fail("Use a folder created by bc-kit publish.");
        }
        for row in index["packages"].as_array().into_iter().flatten() {
            let file = row["file"]
                .as_str()
                .filter(|f| core::ident(f))
                .ok_or_else(|| Fail("Invalid package filename in index.json.".into()))?;
            if m["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|d| d["package"] == row["package"])
            {
                paths.push((path.join(file), Some(row.clone())));
            }
        }
    }
    let mut owners = BTreeMap::new();
    for (path, row) in paths {
        let producer = load(&path)?;
        let name = core::identity(&producer.manifest);
        if let Some(record) = row
            && (record["package"] != name
                || record["version"] != producer.manifest["version"]
                || record["edition"] != producer.manifest["edition"]
                || record["access"] != producer.manifest["rights"]["access"]
                || record["digest"] != producer.digest
                || record["download"] != producer.download)
        {
            return fail(format!(
                "REGISTRY_MISMATCH: {} differs from its local index. Verify the release again before use.",
                path.display()
            ));
        }
        let Some(dep) = m["dependencies"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| d["package"] == name && d["optional"] == false)
        else {
            continue;
        };
        if !core::in_range(
            producer.manifest["version"].as_str().unwrap_or_default(),
            &dep["range"],
        ) {
            continue;
        }
        if let Some(other) = owners.insert(name.clone(), producer.manifest.clone())
            && other != producer.manifest
        {
            return fail(format!(
                "AMBIGUOUS_DEPENDENCY: select one release of {name} with --dependency or narrow the version range."
            ));
        }
    }
    let mut pins = vec![];
    for id in needed {
        let mut found = None;
        for (identity, owner) in &owners {
            if let Some(schema) = owner["types"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|t| t["id"] == id)
            {
                if found.is_some() {
                    return fail(format!(
                        "OWNERSHIP_CONFLICT: more than one dependency defines {id}."
                    ));
                }
                found = Some(
                    json!({"package":identity,"edition":owner["edition"],"digest":core::digest(schema),"definition":schema}),
                );
            }
        }
        let pin=found.ok_or_else(|| Fail(format!("MISSING_DEPENDENCY: type '{id}' is not declared in 'types' or provided by a direct, required dependency. Check its package and version range and pass --dependency <owner.bcpkg> or --registry <folder>.")))?;
        if let Some(prior) = m["imports"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|imp| imp["definition"]["id"] == id)
        {
            let owner = &owners[pin["package"].as_str().unwrap()];
            core::verify_import(prior,owner).map_err(|code| Fail(format!("{code}: {id} differs from the supplied release. Restore the original or rebuild and test a new version.")))?;
        }
        pins.push(pin);
    }
    Ok(pins)
}
fn resolved_package(path: &Path, args: &[String]) -> Res<core::Package> {
    let p = load(path)?;
    resolve_imports(&p.manifest, args)?;
    Ok(p)
}
fn check(args: &[String]) -> Res<ExitCode> {
    let p = resolved_package(&positional(args, "a .bcpkg file")?, args)?;
    print(
        &json!({"verified":true,"identity":core::identity(&p.manifest),"version":p.manifest["version"],"digest":p.digest,"download":p.download}),
    );
    Ok(ExitCode::SUCCESS)
}
fn inspect(args: &[String]) -> Res<ExitCode> {
    let p = load(&positional(args, "a .bcpkg file")?)?;
    let m = &p.manifest;
    let caps: Vec<Value> = m["capabilities"].as_array().into_iter().flatten().map(|c| json!({"name":c["name"],"version":c["version"],"kind":c["execution"]["kind"],
        "inputs":c["inputs"].as_array().map(|a| a.iter().map(|x| x["port"].clone()).collect::<Vec<_>>()),
        "outputs":c["outputs"].as_array().map(|a| a.iter().map(|x| x["port"].clone()).collect::<Vec<_>>()),"permissions":c["permissions"]})).collect();
    print(
        &json!({"identity":core::identity(m),"version":m["version"],"edition":m["edition"],"digest":p.digest,"download":p.download,
        "access":m["rights"]["access"],"isolation":m["isolation"],"targets":m["targets"],"host":m["host"],"capabilities":caps,
        "files":m["files"],"types":m["types"],"imports":m["imports"],"dependencies":m["dependencies"]}),
    );
    Ok(ExitCode::SUCCESS)
}

// ---------- running cases ----------

/// Run one full call through a package exactly as the host does: check the
/// call, run the data rules, the WebAssembly module or the native module over
/// protocol 2, check the result.
fn run_call(
    p: &core::Package,
    exe: Option<&Path>,
    cap: &Value,
    call: &Value,
) -> Result<Value, String> {
    let own = core::declared_types(&p.manifest);
    let call = &core::with_config_defaults(cap, &own, call);
    if let core::CallCheck::Missing(ports) = core::check_call(cap, &own, call)? {
        return Ok(core::incomplete(&ports));
    }
    if cap["execution"]["kind"] == "data" {
        return core::run_data(&p.manifest, &p.files, cap, call);
    }
    if let Some(module) = p.files.get(WASM_FILE) {
        let result = sandboxed(module, cap, call)?;
        core::check_result(cap, &own, &result)?;
        return Ok(result);
    }
    let exe = exe.ok_or("TARGET_UNSUPPORTED")?;
    let mut data = json!({});
    for n in cap["execution"]["data"].as_array().into_iter().flatten() {
        data[n.as_str().unwrap_or_default()] =
            core::part_json(&p.manifest, &p.files, n.as_str().unwrap_or_default())?;
    }
    let bytes = p
        .files
        .get(NATIVE_FILE)
        .map(|b| core::sha256_hex(b))
        .unwrap_or_default();
    let frame = core::frame_call(
        &p.digest,
        &bytes,
        cap,
        &data,
        &format!("kit-{}", std::process::id()),
        call,
    );
    let reply = spawn(exe, &core::encode_frame(&frame), cap)?;
    let result = core::frame_result(&frame, &reply)?;
    core::check_result(cap, &own, &result)?;
    Ok(result)
}
fn sandboxed(module: &[u8], cap: &Value, call: &Value) -> Result<Value, String> {
    let limit =
        |name: &str, ceiling: u64| cap["limits"][name].as_u64().unwrap_or(ceiling).min(ceiling);
    let limits = sandbox::Limits {
        memory_mib: limit("memory_mib", 64) as usize,
        output_bytes: limit("output_bytes", 8192) as usize,
        deadline: Instant::now() + Duration::from_millis(limit("wall_ms", 2000)),
    };
    let bytes = sandbox::call(module, call.to_string().as_bytes(), &limits)?;
    core::decode_result(&bytes)
}
fn spawn(exe: &Path, input: &[u8], cap: &Value) -> Result<Value, String> {
    let wall = Duration::from_millis(cap["limits"]["wall_ms"].as_u64().unwrap_or(2000).min(2000));
    let limit = cap["limits"]["output_bytes"]
        .as_u64()
        .unwrap_or(8192)
        .min(8192) as usize
        + 1024;
    let work = exe.parent().unwrap().join("work");
    let _ = fs::create_dir_all(&work);
    let start = Instant::now();
    let mut child = Command::new(exe)
        .current_dir(&work)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "MODULE_FAILED")?;
    let mut sin = child.stdin.take().ok_or("PIPE")?;
    let mut sout = child.stdout.take().ok_or("PIPE")?;
    let body = input.to_vec();
    let writer = thread::spawn(move || sin.write_all(&body));
    let reader = thread::spawn(move || {
        let mut b = vec![];
        (&mut sout)
            .take(limit as u64 + 1)
            .read_to_end(&mut b)
            .map(|_| b)
    });
    loop {
        if start.elapsed() >= wall {
            let _ = child.kill();
            let _ = child.wait();
            return Err("TIMEOUT".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if reader.is_finished() => {
                let _ = writer.join();
                let got = reader.join().map_err(|_| "PIPE")?.map_err(|_| "PIPE")?;
                if !status.success() {
                    return Err("MODULE_FAILED".into());
                }
                return core::decode_frame(&got, limit);
            }
            Err(_) => return Err("PIPE".into()),
            _ => thread::sleep(Duration::from_millis(1)),
        }
    }
}
struct Unpacked {
    dir: PathBuf,
    exe: Option<PathBuf>,
}
impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn unpack(p: &core::Package) -> Res<Unpacked> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "bc-kit-{}-{nanos}-{}",
        std::process::id(),
        &p.digest[..12]
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| Fail(format!("temp: {e}")))?;
    let mut exe = None;
    if let Some(b) = p.files.get(NATIVE_FILE) {
        let path = dir.join("module");
        fs::write(&path, b).map_err(|e| Fail(format!("temp: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o500));
        }
        exe = Some(path);
    }
    Ok(Unpacked { dir, exe })
}
fn cases_of(p: &core::Package) -> Res<Value> {
    let s = core::part(
        &p.manifest,
        p.manifest["evaluation"]["suite"]
            .as_str()
            .unwrap_or_default(),
    )
    .ok_or(Fail("no test pack".into()))?;
    core::parse_doc(&p.files[s["file"].as_str().unwrap_or_default()])
        .map_err(|_| Fail("cases do not parse".into()))
}
fn run_case(
    p: &core::Package,
    u: &Unpacked,
    doc: &Value,
    case: &Value,
) -> (Result<Value, String>, Option<String>) {
    let cap_name = case
        .get("capability")
        .unwrap_or(&doc["capability"])
        .as_str()
        .unwrap_or_default();
    let outcome = match core::capability(&p.manifest, cap_name) {
        Some(cap) => core::complete_call(cap, &case["call"])
            .and_then(|call| run_call(p, u.exe.as_deref(), cap, &call)),
        None => Err("INCOMPATIBLE_CAPABILITY".into()),
    };
    let why = core::case_failure(case, &outcome);
    (outcome, why)
}
fn conform(args: &[String]) -> Res<ExitCode> {
    let path = positional(args, "a .bcpkg file")?;
    let p = resolved_package(&path, args)?;
    let u = unpack(&p)?;
    let doc = cases_of(&p)?;
    let mut rows = vec![];
    let mut failed = 0;
    for case in doc["cases"].as_array().into_iter().flatten() {
        let (outcome, why) = run_case(&p, &u, &doc, case);
        failed += usize::from(why.is_some());
        rows.push(json!({"id":case["id"],"kind":case["kind"],"passed":why.is_none(),"problem":why,
            "got":match &outcome { Ok(r) => json!({"status":r["status"],"outputs":r["outputs"],"reasons":r["reasons"].as_array().map(|a| a.iter().map(|x| x["code"].clone()).collect::<Vec<_>>())}), Err(e) => json!({"refused":e}) }}));
    }
    // Protocol checks for native modules: a tampered frame is answered with an
    // error frame (never a result), and the reply always echoes the request.
    let mut protocol = vec![];
    if let (Some(exe), Some(cap)) = (u.exe.as_deref(), p.manifest["capabilities"].get(0)) {
        let case = doc["cases"][0].clone();
        if let Ok(call) = core::complete_call(cap, &case["call"]) {
            let mut frame =
                core::frame_call(&p.digest, "0", cap, &json!({}), "kit-protocol", &call);
            frame["input_hash"] = json!("0".repeat(64));
            let ok = match spawn(exe, &core::encode_frame(&frame), cap) {
                Ok(r) => {
                    r["type"] == "error"
                        && r["code"] == "BAD_FRAME"
                        && r["invocation_id"] == "kit-protocol"
                }
                Err(_) => false,
            };
            failed += usize::from(!ok);
            protocol.push(
                json!({"check":"tampered input_hash is answered with an error frame","passed":ok}),
            );
        }
    }
    let report = json!({"package":core::identity(&p.manifest),"version":p.manifest["version"],"digest":p.digest,"download":p.download,
        "kit":KIT,"target":module_of(&p.manifest).1,"cases":rows,"protocol":protocol,"passed":failed == 0,
        "note":"Local conformance. The host still qualifies these exact bytes with package.test before it binds them."});
    print(&report);
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}
fn call(args: &[String]) -> Res<ExitCode> {
    let p = resolved_package(&positional(args, "a .bcpkg file")?, args)?;
    let u = unpack(&p)?;
    if let Some(path) = flag(args, "--input") {
        let one = read_json(Path::new(path))?;
        let name = one["capability"].as_str().unwrap_or_default();
        let cap = core::capability(&p.manifest, name)
            .ok_or_else(|| Fail(format!("{path}: the package has no capability '{name}'")))?;
        let outcome = core::complete_call(cap, &one["call"])
            .and_then(|call| run_call(&p, u.exe.as_deref(), cap, &call));
        print(&json!({"result":outcome.as_ref().ok(),"refused":outcome.as_ref().err()}));
        return Ok(ExitCode::SUCCESS);
    }
    let id = need_flag(args, "--case")?;
    let doc = cases_of(&p)?;
    let case = doc["cases"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["id"] == id)
        .ok_or(Fail(format!("no case '{id}'")))?;
    let (outcome, why) = run_case(&p, &u, &doc, case);
    print(
        &json!({"case":id,"result":outcome.as_ref().ok(),"refused":outcome.as_ref().err(),"matches_expectation":why.is_none(),"problem":why}),
    );
    Ok(ExitCode::SUCCESS)
}
fn sample(args: &[String]) -> Res<ExitCode> {
    let dir = positional(args, "the package directory")?;
    let (m, mut files) = source_manifest(&dir, args)?;
    files.insert(module_of(&m).0.into(), vec![]);
    let suite = core::part(&m, m["evaluation"]["suite"].as_str().unwrap_or_default())
        .ok_or(Fail("package.json: evaluation.suite names no part".into()))?;
    let doc: Value = core::parse_doc(&files[suite["file"].as_str().unwrap_or_default()])
        .map_err(|e| Fail(format!("cases: {e}")))?;
    let want = flag(args, "--case");
    let case = doc["cases"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| want.is_none_or(|w| c["id"] == w))
        .ok_or(Fail("no such case".into()))?;
    let cap = case
        .get("capability")
        .unwrap_or(&doc["capability"])
        .as_str()
        .unwrap_or_default();
    let note = if m["isolation"] == "sandboxed" {
        "Inspect frame.call: a sandboxed module gets that document alone, as its input."
    } else {
        "Inspect frame.call.inputs. Actual native execution uses the built manifest and executable digests and a four-byte length prefix. Data-only rules read the call directly."
    };
    let frame = bc_kit::request(&m, &files, cap, &case["call"]).map_err(|e| {
        Fail(format!(
            "case '{}': {e}: {}",
            case["id"].as_str().unwrap_or("?"),
            explain(&e)
        ))
    })?;
    print(&json!({"case":case["id"],"frame":frame,"note":note}));
    Ok(ExitCode::SUCCESS)
}

// ---------- docs ----------

fn docs(args: &[String]) -> Res<ExitCode> {
    let path = positional(args, "a .bcpkg file")?;
    let p = load(&path)?;
    let m = &p.manifest;
    let s = |v: &Value| {
        v.as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string())
    };
    let mut d = format!(
        "# {} {}\n\n{}\n\n",
        s(&m["name"]),
        s(&m["version"]),
        s(&m["summary"])
    );
    d += &format!(
        "| | |\n|---|---|\n| Package | `{}` edition {} |\n| Access | {} ({}, redistribution {}) |\n| Isolation | {} |\n| Targets | {} |\n| Host | API {}, Core {} to before {} |\n| Manifest digest | `{}` |\n| Download SHA-256 | `{}` |\n\n",
        core::identity(m),
        m["edition"],
        s(&m["rights"]["access"]),
        s(&m["rights"]["use"]),
        m["rights"]["redistribution"],
        s(&m["isolation"]),
        m["targets"]
            .as_array()
            .map(|a| a.iter().map(s).collect::<Vec<_>>().join(", "))
            .unwrap_or_default(),
        m["host"]["api"],
        s(&m["host"]["core"]["min"]),
        s(&m["host"]["core"]["max"]),
        p.digest,
        p.download
    );
    d += &format!(
        "## What it does\n\n{}\n\nIt cannot:\n\n",
        s(&m["explanation"]["does"])
    );
    for c in m["explanation"]["cannot"].as_array().into_iter().flatten() {
        d += &format!("- {}\n", s(c));
    }
    let own = core::declared_types(m);
    for c in m["capabilities"].as_array().into_iter().flatten() {
        let r = core::resolve_descriptor(c, &own).unwrap_or(c.clone());
        d += &format!(
            "\n## Capability `{}` {}\n\nRuns as: {}. Limits: {} bytes in, {} bytes out, {} bytes state, {} ms.\n\n",
            s(&c["name"]),
            s(&c["version"]),
            s(&c["execution"]["kind"]),
            c["limits"]["input_bytes"],
            c["limits"]["output_bytes"],
            c["limits"]["state_bytes"],
            c["limits"]["wall_ms"]
        );
        for side in ["inputs", "outputs"] {
            d += &format!(
                "{}:\n\n| Port | Type | Cardinality | Required | Nullable | Unit | Time | Class |\n|---|---|---|---|---|---|---|---|\n",
                if side == "inputs" {
                    "Inputs"
                } else {
                    "Outputs"
                }
            );
            for x in r[side].as_array().into_iter().flatten() {
                d += &format!(
                    "| `{}` | `{}` | {} | {} | {} | {} | {} | {} |\n",
                    s(&x["port"]),
                    s(&x["type"]),
                    s(&x["cardinality"]),
                    if side == "inputs" {
                        s(&x["required"])
                    } else {
                        "-".into()
                    },
                    x["nullable"],
                    s(&x["unit"]),
                    s(&x["time_domain"]),
                    s(&x["classification"])
                );
            }
            d += "\n";
        }
        let fields = core::config_fields(c, &own);
        if let Some(f) = fields.as_array().filter(|f| !f.is_empty()) {
            d += &format!(
                "Config (`{}`):\n\n| Field | Kind | Default | Description |\n|---|---|---|---|\n",
                s(&c["config"]["type"])
            );
            for x in f {
                d += &format!(
                    "| `{}` | {} | {} | {} |\n",
                    s(&x["field"]),
                    s(&x["kind"]),
                    if x["has_default"] == true {
                        format!("`{}`", x["default"])
                    } else if x["optional"] == true {
                        "optional".into()
                    } else {
                        "required".into()
                    },
                    x["description"].as_str().unwrap_or("")
                );
            }
            d += "\n";
        }
        d += &format!(
            "Reason codes: {}.\n\nPermissions: {}.\n",
            c["reasons"]
                .as_array()
                .map(|a| a
                    .iter()
                    .map(|x| format!("`{}`", s(x)))
                    .collect::<Vec<_>>()
                    .join(", "))
                .unwrap_or_default(),
            c["permissions"]
                .as_array()
                .map(|a| a
                    .iter()
                    .map(|x| format!("{} {}", s(&x["action"]), s(&x["resource"])))
                    .collect::<Vec<_>>()
                    .join(", "))
                .unwrap_or_default()
        );
    }
    if !own.is_empty() {
        d += "\n## Types\n\n";
        for (id, t) in &own {
            d += &format!("- `{id}`: `{}`\n", t["shape"]);
        }
    }
    if let Ok(doc) = cases_of(&p) {
        d += &format!(
            "\n## Cases ({} golden, {} negative)\n\n",
            m["evaluation"]["golden"], m["evaluation"]["negative"]
        );
        for k in doc["cases"].as_array().into_iter().flatten() {
            let e = &k["expect"];
            let want = e
                .get("refused_by_host")
                .map(|c| format!("host refuses with {}", s(c)))
                .unwrap_or_else(|| format!("{} {}", s(&e["status"]), e["reasons"]));
            d += &format!("- `{}` ({}): {}\n", s(&k["id"]), s(&k["kind"]), want);
        }
    }
    let alias = path
        .file_name()
        .and_then(|x| x.to_str())
        .unwrap_or("package.bcpkg");
    let perms: Vec<Value> = {
        let mut all: Vec<Value> = vec![];
        for c in m["capabilities"].as_array().into_iter().flatten() {
            for x in c["permissions"].as_array().into_iter().flatten() {
                if !all.contains(x) {
                    all.push(x.clone());
                }
            }
        }
        all.sort_by_key(|x| x.to_string());
        all
    };
    let mut change = json!({"action":"install","name":m["id"],"source":alias,"approve":{"permissions":perms,"isolation":m["isolation"],"authenticity":"own-code"}});
    if m["rights"]["access"] == "licensed" {
        change["entitlement"] = json!("trial");
        d += "\nThis licensed example uses a local entitlement named `trial`. Put the synthetic proof in `$BOTCORE_HOME/entitlements/trial` and the publisher's public pin in `$BOTCORE_HOME/publishers/`. Keep signing keys outside the home.\n";
    }
    if m["imports"].is_array() {
        d += "\nInstall each provider in this project first. Confirm the edition and type against the release you intend to use.\n\n";
        for pin in m["imports"].as_array().into_iter().flatten() {
            d += &format!(
                "- `{}` edition {} supplies `{}` with digest `{}`\n",
                s(&pin["package"]),
                pin["edition"],
                s(&pin["definition"]["id"]),
                s(&pin["digest"])
            );
        }
    }
    d += "\nThese requests assume practice project `P` and your own reviewed build. Use a fresh request id and key for a new attempt. For another publisher use a verified publisher signature and change authenticity to `publisher`.\n";
    d += &format!(
        "\n## Install into a host\n\nCopy `{alias}` into `$BOTCORE_HOME/files/`, then:\n\n```\nbotcore package.test    <<< '{}'\nbotcore package.preview <<< '{}'\n```\n\nThen `plan.create` for `package.apply` with the same `changes` and the `lock` the preview returned. See docs/author-kit.md, Install.\n",
        json!({"api":1,"op":"package.test","request_id":"verify-release","key":format!("test-{}",&p.digest[..20]),"project":"P","args":{"source":alias,"target":TARGET}}),
        json!({"api":1,"op":"package.preview","request_id":"preview-release","project":"P","args":{"changes":[change]}})
    );
    let out = flag(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| path.with_extension("md"));
    fs::write(&out, d).map_err(|e| Fail(format!("{}: {e}", out.display())))?;
    print(&json!({"docs":out}));
    Ok(ExitCode::SUCCESS)
}

// ---------- keys, signatures, synthetic entitlements, local publish ----------

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}
fn write_private(path: &Path, body: &str) -> Res {
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path).map_err(|e| {
        Fail(format!(
            "{}: {e} (the kit never overwrites a key)",
            path.display()
        ))
    })?;
    f.write_all(body.as_bytes())
        .map_err(|e| Fail(format!("{e}")))
}
fn keygen(args: &[String]) -> Res<ExitCode> {
    let publisher = need_flag(args, "--publisher")?;
    let out = PathBuf::from(need_flag(args, "--out")?);
    let expires = flag(args, "--expires").unwrap_or("2027-12-31T00:00:00.000000Z");
    if !core::token(publisher, 64) || !core::utc(expires) {
        return fail(
            "--publisher must be a package publisher name and --expires a UTC time with microseconds.",
        );
    }
    let mut seed = [0u8; 32];
    platform::entropy(&mut seed).map_err(|e| Fail(format!("no system randomness: {e}")))?;
    let key = SigningKey::from_bytes(&seed);
    let public = hex(key.verifying_key().as_bytes());
    let key_id = format!(
        "{}-{}",
        publisher.replace('.', "-"),
        &core::sha256_hex(public.as_bytes())[..16]
    );
    fs::create_dir_all(&out).map_err(|e| Fail(format!("{e}")))?;
    let secret = json!({"schema":"bc.publisher-secret/1","publisher":publisher,"key_id":key_id,"secret_key":hex(&seed)});
    write_private(
        &out.join(format!("{key_id}.secret.json")),
        &format!("{secret}\n"),
    )?;
    let pin = json!({"schema":"bc.publisher-key/1","publisher":publisher,"public_key":public,"expires":expires,"revoked":false});
    fs::write(out.join(&key_id), format!("{pin}\n")).map_err(|e| Fail(format!("{e}")))?;
    print(
        &json!({"key_id":key_id,"secret":out.join(format!("{key_id}.secret.json")),"public_pin":out.join(&key_id),
        "next":"Give the public pin to owners: they copy it to $BOTCORE_HOME/publishers/<key_id>. Keep the secret file private; never put it in a package."}),
    );
    Ok(ExitCode::SUCCESS)
}
fn secret(args: &[String]) -> Res<(Value, SigningKey)> {
    let s = read_json(Path::new(need_flag(args, "--key")?))?;
    let seed = unhex::<32>(s["secret_key"].as_str().unwrap_or_default())
        .filter(|_| s["schema"] == "bc.publisher-secret/1")
        .ok_or(Fail("--key is not a bc-kit secret key file".into()))?;
    Ok((s, SigningKey::from_bytes(&seed)))
}
fn signed(mut body: Value, s: &Value, key: &SigningKey) -> Value {
    body["key_id"] = s["key_id"].clone();
    let sig = key.sign(body.to_string().as_bytes());
    body["signature"] = json!(hex(&sig.to_bytes()));
    body
}
fn sign(args: &[String]) -> Res<ExitCode> {
    let path = positional(args, "a .bcpkg file")?;
    let p = load(&path)?;
    let (s, key) = secret(args)?;
    if s["publisher"] != p.manifest["publisher"] {
        return fail(format!(
            "the key belongs to {} and the package to {}.",
            s["publisher"], p.manifest["publisher"]
        ));
    }
    let doc = signed(
        json!({"schema":"bc.package-signature/1","package":p.digest,"publisher":p.manifest["publisher"]}),
        &s,
        &key,
    );
    let out = PathBuf::from(format!("{}.sig", path.display()));
    fs::write(&out, format!("{doc}\n")).map_err(|e| Fail(format!("{e}")))?;
    print(&json!({"signature":out,"package":p.digest,"key_id":s["key_id"]}));
    Ok(ExitCode::SUCCESS)
}
fn grant(args: &[String]) -> Res<ExitCode> {
    let p = load(&positional(args, "a .bcpkg file")?)?;
    let (s, key) = secret(args)?;
    let out = PathBuf::from(need_flag(args, "--out")?);
    let mut body = json!({"schema":"bc.entitlement/1","package":core::identity(&p.manifest),"publisher":p.manifest["publisher"],"edition":p.manifest["edition"]});
    if let Some(e) = flag(args, "--expires") {
        if !core::utc(e) {
            return fail("--expires must be a UTC time with microseconds.");
        }
        body["expires"] = json!(e);
    }
    let doc = signed(body, &s, &key);
    fs::write(&out, format!("{doc}\n")).map_err(|e| Fail(format!("{e}")))?;
    print(
        &json!({"entitlement":out,"note":"Synthetic local entitlement for testing your licensed package. Real entitlements come from the Catalogue's checkout; the kit never sells or grants rights to anyone else."}),
    );
    Ok(ExitCode::SUCCESS)
}
fn publish(args: &[String]) -> Res<ExitCode> {
    let path = positional(args, "a .bcpkg file")?;
    let p = load(&path)?;
    let to = PathBuf::from(need_flag(args, "--to")?);
    fs::create_dir_all(&to).map_err(|e| Fail(format!("{e}")))?;
    let m = &p.manifest;
    let name = format!(
        "{}-{}.bcpkg",
        m["id"].as_str().unwrap_or_default(),
        m["version"].as_str().unwrap_or_default()
    );
    let dest = to.join(&name);
    if dest.exists()
        && fs::read(&dest)
            .map(|b| core::sha256_hex(&b))
            .ok()
            .as_deref()
            != Some(p.download.as_str())
    {
        return fail(format!(
            "{} already holds different bytes for this version. Publish a new version instead.",
            dest.display()
        ));
    }
    fs::copy(&path, &dest).map_err(|e| Fail(format!("{e}")))?;
    let sig = PathBuf::from(format!("{}.sig", path.display()));
    let signed = sig.exists() && fs::copy(&sig, to.join(format!("{name}.sig"))).is_ok();
    let index_path = to.join("index.json");
    let mut index = if index_path.exists() {
        read_json(&index_path)?
    } else {
        json!({"schema":"bc.local-registry/1","packages":[]})
    };
    let row = json!({"package":core::identity(m),"version":m["version"],"edition":m["edition"],"access":m["rights"]["access"],"file":name,
        "digest":p.digest,"download":p.download,"signature":if signed { json!(format!("{name}.sig")) } else { Value::Null }});
    let rows = index["packages"]
        .as_array_mut()
        .ok_or(Fail("index.json is not a bc.local-registry/1 file".into()))?;
    rows.retain(|r| r["file"] != json!(name));
    rows.push(row.clone());
    rows.sort_by_key(|r| r["file"].as_str().unwrap_or_default().to_owned());
    fs::write(
        &index_path,
        serde_json::to_string_pretty(&index).unwrap_or_default() + "\n",
    )
    .map_err(|e| Fail(format!("{e}")))?;
    print(
        &json!({"published":dest,"index":index_path,"row":row,"note":"Local folder only. Nothing was uploaded."}),
    );
    Ok(ExitCode::SUCCESS)
}
