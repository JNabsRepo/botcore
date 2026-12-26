#![recursion_limit = "512"]
#[cfg(any(feature = "http", feature = "mcp"))]
pub mod transports;
use redb::ReadableDatabase;
use redb::{Database, TableDefinition};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
mod authoring;
mod domain;
pub mod guides;
pub mod registry;
mod strict;
/// The build this binary came from, when the release build names it with
/// BOTCORE_BUILD (a commit). "local" otherwise. The compatibility version
/// stays CARGO_PKG_VERSION; this only tells two builds of it apart.
pub const BUILD: &str = match option_env!("BOTCORE_BUILD") {
    Some(b) => b,
    None => "local",
};
/// The version people see: compatibility version and build.
pub fn version() -> String {
    format!("{} (build {BUILD})", env!("CARGO_PKG_VERSION"))
}
pub use domain::judge;
use domain::*;
pub mod compat;
mod components;
pub use components::lesson;
mod control;
mod data;
mod history;
#[cfg(feature = "kit")]
pub mod kit;
mod learning;
mod paging;
pub mod platform;
mod profile;
mod runtime;
mod windows;
// New modules. One heading per area, so that independent additions do not collide.
// -- agent journey: add below this line --
//
//
// -- teams and runtime: add below this line --
pub mod team;
//
// -- data and lake: add below this line --
//
//
// -- learning: add below this line --
pub use learning::agents;
//
//
// -- author tooling: add below this line --
//
//
type R<T = Value> = Result<T, String>;
pub fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
pub fn digest(v: &Value) -> String {
    hash(v.to_string().as_bytes())
}
fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn num(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}
pub fn valid(s: &str) -> bool {
    registry::valid_id(s)
}
fn micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}
fn millis() -> u64 {
    micros() / 1000
}
fn stamp(us: u64) -> String {
    let t = us / 1_000_000;
    let z = t / 86400 + 719468;
    let era = z / 146097;
    let d = z % 146097;
    let y = (d - d / 1460 + d / 36524 - d / 146096) / 365;
    let day = d - (365 * y + y / 4 - y / 100);
    let p = (5 * day + 2) / 153;
    let m = if p < 10 { p + 3 } else { p - 9 };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:06}Z",
        era * 400 + y + u64::from(m <= 2),
        m,
        day - (153 * p + 2) / 5 + 1,
        t / 3600 % 24,
        t / 60 % 60,
        t % 60,
        us % 1_000_000
    )
}
pub fn now() -> String {
    stamp(micros())
}
fn uid() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "r{}-{}-{}",
        micros(),
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}
fn ioerr<E>(_: E) -> String {
    "STORE_UNAVAILABLE".into()
}
fn publish(p: &Path, b: &[u8], replace: bool) -> R<()> {
    publish_gated(p, b, replace, None, || Ok(()))
}

// The staged file is invisible to mailbox enumeration. Only the capacity
// check and atomic link need to exclude other producers. Keep both fsyncs
// and return success only after the directory entry is durable.
fn publish_gated<G>(
    p: &Path,
    b: &[u8],
    replace: bool,
    stage: Option<runtime::LockFile>,
    gate: impl FnOnce() -> R<G>,
) -> R<()> {
    let dir = p.parent().ok_or("BINDING_REQUIRED")?;
    // Only request/reply publishers supply a lease. Hold it through the
    // directory sync, regardless of the name of the containing folder.
    let tmp = if stage.is_some() {
        dir.join(format!(".mbx-{}.part", uid()))
    } else {
        dir.join(format!(".{}.part", uid()))
    };
    let mut f = File::create_new(&tmp).map_err(ioerr)?;
    let staged = f.write_all(b).and_then(|()| f.sync_all());
    drop(f);
    let guard = staged
        .map_err(ioerr)
        .and_then(|()| gate())
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })?;
    if replace {
        fs::rename(&tmp, p).map_err(ioerr)?;
    } else {
        if let Err(e) = fs::hard_link(&tmp, p) {
            if e.kind() != std::io::ErrorKind::AlreadyExists || read(p, b.len())? != b {
                let _ = fs::remove_file(tmp);
                return Err("INTEGRITY".into());
            }
        }
        drop(guard);
        fs::remove_file(tmp).map_err(ioerr)?;
    }
    platform::sync_dir(dir).map_err(ioerr)
}
fn read(p: &Path, max: usize) -> R<Vec<u8>> {
    let meta = p.symlink_metadata().map_err(ioerr)?;
    if !meta.is_file() || meta.len() > max as u64 {
        return Err("INVALID_FILE".into());
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x20000 | 0x800);
    }
    let f = opts.open(p).map_err(ioerr)?;
    let mut b = vec![];
    (&f).take(max as u64 + 1)
        .read_to_end(&mut b)
        .map_err(ioerr)?;
    let end = f.metadata().map_err(ioerr)?;
    if b.len() as u64 != meta.len() || meta.modified().ok() != end.modified().ok() {
        return Err("SOURCE_CHANGED".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.ino() != end.ino() || meta.dev() != end.dev() {
            return Err("SOURCE_CHANGED".into());
        }
    }
    Ok(b)
}
const STATE: TableDefinition<&str, &[u8]> = TableDefinition::new("state");
// A performance crossover, never a limit on accepted records or runs.
fn large_team(w: &Value) -> bool {
    w["projects"].as_object().is_some_and(|ps| {
        ps.values().any(|s| {
            s["team"]["runs"]
                .as_object()
                .is_some_and(|r| r.len() >= 256)
        })
    })
}

// A large decoded checkpoint can leave a redb page in a free arena
// underneath live Rust values. Return whole unused pages before the next
// allocation peak. This hint has no role in persistence or correctness.
fn reclaim_pages() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: glibc's thread-safe allocator operation takes a byte
        // count only. It does not invalidate any live allocation.
        let _ = unsafe { malloc_trim(0) };
    }
}

fn save(root: &Path, db: &Database, w: &Value) -> R<()> {
    // The embedded binding already owns a complete value, avoid a second
    // full copy on every transaction. External bindings still stage first.
    let external = w["projects"]
        .as_object()
        .into_iter()
        .flatten()
        .any(|(_, p)| {
            p["storage"]["profile"] == "postgres"
                || p["storage"]["active"]
                    .as_str()
                    .is_some_and(|a| a != "local")
        });
    let staged = if external {
        Some(data::store(root, w)?)
    } else {
        None
    };
    let local = staged.as_ref().unwrap_or(w);
    let large = large_team(local);
    if large {
        reclaim_pages();
    }

    let mut tx = db.begin_write().map_err(ioerr)?;
    tx.set_durability(redb::Durability::Immediate)
        .map_err(ioerr)?;
    {
        use redb::{ReadableTable, ReadableTableMetadata};
        let mut t = tx.open_table(STATE).map_err(ioerr)?;
        // The closed checkpoint contains a single v1 or v3 row. Retire
        // its pages once instead of re-reading a huge leaf for each
        // possible legacy key. Preserve extra keys if present.
        let single = large
            && t.len().map_err(ioerr)? == 1
            && t.first()
                .map_err(ioerr)?
                .is_some_and(|(k, _)| matches!(k.value(), "v1" | "v3"));
        if single {
            tx.delete_table(t).map_err(ioerr)?;
            t = tx.open_table(STATE).map_err(ioerr)?;
        } else {
            for key in ["base2", "base3", "v1", "v3", "tip"] {
                t.remove(key).map_err(ioerr)?;
            }
        }
        tx.delete_table(windows::WINDOWS).map_err(ioerr)?;
        let paged = w["projects"]
            .as_object()
            .ok_or("INTEGRITY")?
            .values()
            .any(|s| !history::pages(s).is_empty());
        let key = if paged { "v3" } else { "v1" };
        if large {
            // Avoid retaining another serialized team history alongside the
            // new redb leaf. Both passes operate on the same immutable value.
            struct Size(usize);
            impl Write for Size {
                fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                    self.0 = self
                        .0
                        .checked_add(buf.len())
                        .ok_or_else(|| std::io::Error::other("checkpoint size overflow"))?;
                    Ok(buf.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            let mut size = Size(0);
            serde_json::to_writer(&mut size, local).map_err(ioerr)?;
            let mut entry = t.insert_reserve(key, size.0).map_err(ioerr)?;
            let mut bytes: &mut [u8] = entry.as_mut();
            serde_json::to_writer(&mut bytes, local).map_err(ioerr)?;
            if !bytes.is_empty() {
                return Err("INTEGRITY".into());
            }
        } else {
            let b = serde_json::to_vec(local).map_err(ioerr)?;
            t.insert(key, b.as_slice()).map_err(ioerr)?;
        }
    }
    tx.commit().map_err(ioerr)?;
    data::committed(root, &local)
}
fn load(root: &Path, db: &Database) -> R {
    let tx = db.begin_read().map_err(ioerr)?;
    let mut w = windows::recover(root, &tx)?;
    if large_team(&w) {
        reclaim_pages();
    }
    let start = Instant::now();
    data::fetch(root, &mut w)?;
    for p in w["projects"].as_object().ok_or("INTEGRITY")?.values() {
        history::validate(root, p)?;
    }
    profile::stage("post_open_validation", start);
    Ok(w)
}
pub fn exit_code(v: &Value) -> i32 {
    match st(&v["status"]) {
        "ok" | "accepted" => 0,
        "partial" => 2,
        _ => match st(&v["error"]["code"]) {
            "REVIEW_REQUIRED" | "FORBIDDEN" | "UNAUTHENTICATED" => 4,
            "BUSY" | "STALE_REV" | "KEY_REUSED" | "PLAN_EXPIRED" | "CURSOR_EXPIRED"
            | "PLAN_MISMATCH" | "DRIFT" => 5,
            "STORE_UNAVAILABLE" | "DEADLINE" | "QUOTA" | "LOW_DISK" | "MISSING_INPUT" => 6,
            "INTEGRITY" | "IDENTITY_CONFLICT" | "ACK_UNKNOWN" => 7,
            _ => 3,
        },
    }
}
fn response(q: &Value, rev: u64) -> Value {
    json!({"api":1,"schema":"bc.response/1","op":q["op"],"request_id":q["request_id"],"correlation":q.get("correlation").unwrap_or(&q["request_id"]),"status":"ok","as_of":now(),"trace_id":uid(),"authority_rev":rev,"writes":[],"next":[]})
}
pub fn reject(q: &Value, e: &str) -> Value {
    // A team fault carries its pointer, detail, message and remedy after the code.
    let (e, extra) = team::split(e);
    // Do not echo malformed identities, including values larger than the
    // reply limit. A pre-validation failure has only a local trace.
    let op = q["op"].as_str().filter(|x| valid(x)).unwrap_or("unknown");
    let durable = registry::lookup(op).is_some_and(registry::Entry::durable);
    let e = if e == "ACK_UNKNOWN" && !durable && op != "package.invoke" {
        "DEADLINE"
    } else {
        e
    };
    let request = q["request_id"]
        .as_str()
        .filter(|x| valid(x))
        .unwrap_or("unknown");
    let correlation = q["correlation"]
        .as_str()
        .filter(|x| valid(x))
        .unwrap_or(request);
    let mut v = response(
        &json!({"op":op,"request_id":request,"correlation":correlation}),
        0,
    );
    v["status"] = json!("rejected");
    v["error"] = json!({"code":e,"message":e.replace('_'," ").to_lowercase(),"retry":"none"});
    if let Some(message) = match e {
        "NOT_FOUND" if op == "access.inspect" => Some(
            "Before creation, omit the top-level project field on access.inspect. Keep your assigned grant. Check the project ID before proceeding.",
        ),
        "LOW_DISK" => Some(
            "Preserve originals. Check storage.inspect and free space on the active and target volumes before retrying the same request.",
        ),
        "QUOTA" if op == "input.submit" => Some(
            "Retain the original and retry the same request after pending work drains below 75% and storage headroom returns.",
        ),
        "PROFILE_UNAVAILABLE" if op == "storage.migrate" => Some(
            "Keep the active store. Inspect the selected binding. Paged projects need the complete local history or a verified portable export.",
        ),
        "AMBIGUOUS_COLLECTION" => {
            Some("Supply suite.lineage to distinguish overlapping collections.")
        }
        "INVALID_LINEAGE" => Some("Use a nonblank ASCII token of 1–128 characters."),
        "NATIVE_CORRECTION" => Some(
            "Legacy /1 cannot express a replacement. Use native replay or fork a snapshot taken before the correction.",
        ),
        "INVALID_SUPERSESSION" => {
            Some("A correction needs one matching earlier final. Restore the target before replay.")
        }
        "CURSOR_EXPIRED" => Some(
            "Refresh the view without a cursor and deduplicate by identity. Check scope and filters before continuing.",
        ),
        "RESPONSE_TOO_LARGE" => Some(
            "The result exceeds the inline reply budget. Narrow the selection or use a verified offline export.",
        ),
        _ => None,
    } {
        v["error"]["message"] = json!(message)
    }
    crate::guides::remedy(q, e, &mut v);
    if e == "INVALID_RANGE"
        && q["op"] == "project.validate"
        && q["args"]["draft"]["source"]["poll_ms"].is_u64()
    {
        v["error"] = json!({"code":e,"field":"/args/draft/source/poll_ms","actual":q["args"]["draft"]["source"]["poll_ms"],"suggested":1000,"message":"Choose a supported poll interval.","allowed":{"min":250,"max":60000,"unit":"ms"},"retry":"amend"});
        v["next"] = json!([{"op":"project.validate","replace":{"/args/draft/source/poll_ms":1000},"scope":"E"}]);
    }
    if e == "RUN_INTERRUPTED" {
        v["status"] = json!("held");
        v["next"] = json!([{"op":"health.get","args":{}}]);
    }
    if matches!(e, "ACK_UNKNOWN" | "STORE_UNAVAILABLE" | "DEADLINE") {
        v["status"] = json!("held");
        // API 1 permits a key on a read. Only durable operations can
        // have a receipt. Never implicitly replay a native invocation.
        if durable && q["key"].is_string() {
            let mut lookup = json!({"op":"receipt.get",
                "args":{"operation":op,"original_key":q["key"]}});
            // A commit may advance the revision. The receipt index binds
            // the original caller, project, operation and key.
            for field in ["grant", "project", "correlation"] {
                if let Some(value) = q.get(field) {
                    lookup["api"] = json!(1);
                    lookup["request_id"] = json!(uid());
                    lookup[field] = value.clone();
                }
            }
            v["error"]["message"] = json!(
                "Check the original receipt with the same grant. An unknown result cannot confirm a commit or authorize another write."
            );
            v["next"] = json!([lookup]);
        } else if !durable && op != "package.invoke" {
            if q["deadline"].as_str().is_some_and(|t| t <= now().as_str()) {
                v["error"]["message"] =
                    json!("The read deadline has passed. No fresh result is available.");
            } else {
                v["error"]["retry"] = json!("same");
                v["error"]["message"] = json!(
                    "No fresh result. Retry this exact read once after a short wait. If still unavailable, report the last verified time."
                );
                // A large read can already occupy the whole wire budget.
                if q.to_string().len() <= registry::LIMIT - 8192 {
                    // Keep the original API 1 short action for plain
                    // unscoped calls. Scoped reads are executable as-is.
                    v["next"] = if q.as_object().is_some_and(|o| {
                        o.keys()
                            .all(|k| matches!(k.as_str(), "api" | "op" | "request_id" | "args"))
                    }) {
                        json!([{"op":q["op"],"args":q["args"]}])
                    } else {
                        json!([q])
                    };
                }
            }
        }
    }
    if let Some((field, message)) = match e {
        "STALE_REV" => Some((
            "/expected_rev",
            "Open the project again. Review the effective revision and rebuild the plan.",
        )),
        "CLOCK_FORBIDDEN" if q["op"] == "run.start" => Some((
            "/args/clock",
            "Use utc for watch/1. Inspect project.open and plan the corrected start.",
        )),
        "CLOCK_FORBIDDEN" if q["op"] == "input.submit" => Some((
            "/args/record/received",
            "Omit received on UTC inputs. The host assigns receipt time.",
        )),
        "PLAN_EXPIRED" | "PLAN_MISMATCH" => Some((
            "/plan",
            "Use the actual plan.create receipt for these exact arguments. Reopen, check existing receipts and plan again if required.",
        )),
        "INVALID_WATCH" => Some((
            "/args/draft/watch",
            "Use five valid IDs for event, source, station, unit and measure.",
        )),
        _ => None,
    } {
        v["error"]["field"] = json!(field);
        v["error"]["message"] = json!(message);
    }
    if let Some(Value::Object(extra)) = extra {
        for (k, x) in extra {
            v["error"][k] = x;
        }
    }
    if op.starts_with("package.") || op.starts_with("team.") {
        components::packages::explain_refusal(e, &mut v["error"]);
    }
    if op == "team.plan" && v["error"]["next"].is_object() {
        v["next"] = json!([v["error"]["next"]]);
    }
    v
}
fn draft(a: &Value) -> R {
    if a["template"] == team::TEMPLATE {
        return team::api::resolve_draft(a);
    }
    let authored = a["template"] == authoring::TEMPLATE;
    if (!authored && a["template"] != "two-events/1")
        || a.get("free_only").is_some_and(|v| v != true)
        || a.as_object().is_none_or(|o| {
            o.keys().any(|k| match k.as_str() {
                "source" | "template" | "free_only" => false,
                "target" | "displayCents" => authored,
                "project" | "watch" | "rule" => !authored,
                _ => true,
            })
        })
        || a.get("source").is_some_and(|x| {
            x.as_object()
                .is_none_or(|o| o.keys().any(|k| k != "poll_ms"))
        })
    {
        return Err("UNSUPPORTED_DRAFT".into());
    }
    let poll = a["source"].get("poll_ms").map_or(1000, num);
    if !(250..=60000).contains(&poll) {
        return Err("INVALID_RANGE".into());
    }
    if authored {
        return authoring::resolve(a, poll);
    }
    let t = a
        .get("target")
        .map_or(Some(10), Value::as_u64)
        .filter(|n| *n <= 10000)
        .ok_or("INVALID_TARGET")?;
    let cents = a
        .get("displayCents")
        .map_or(Some(34), Value::as_u64)
        .filter(|n| *n <= 100)
        .ok_or("INVALID_DISPLAY")?;
    Ok(
        json!({"template":"two-events/1","free_only":true,"source":{"poll_ms":poll},"target":t,"displayCents":cents}),
    )
}
fn project(id: &str, d: Value) -> Value {
    json!({"id":id,"seq":0,"rev":1,"revision":"R1","lock":"practice-v1","draft":d,"definitions":{"R1":d},"worker_grant":format!("w-{id}"),"state":"Stopped","desired":"Stopped","generation":0,"minute":0,"offline":false,"observations":[],"decisions":{},"effects":{},"reviews":{},"records":{},"receipts":{},"traces":[],"captured":{},"pending":{},"jobs":{},"commits":[],"deliveries":{},"dead":{},"holds":[]})
}
fn install(root: &Path, s: &mut Value, working: Option<&str>) -> R<()> {
    let id = st(&s["id"]);
    if !valid(id) {
        return Err("INVALID_ID".into());
    }
    let p = root.join("projects").join(id);
    fs::create_dir(&p).map_err(|_| "BUSY")?;
    for d in ["inbox", "journal"] {
        fs::create_dir(p.join(d)).map_err(ioerr)?;
    }
    let text = s["draft"].to_string();
    publish(
        &p.join("working.json"),
        working.unwrap_or(&text).as_bytes(),
        false,
    )?;
    s["working_hash"] = json!(hash(text.as_bytes()));
    Ok(())
}
fn append(s: &mut Value, op: &str, trace: &Value) {
    let mut row = json!({"seq":s["seq"],"project":s["id"],"revision":s["revision"],"op":op,"recorded_at":now(),"previous":s["head"],"trace_id":trace["trace_id"],"actor":s["actor"],"writes":trace["writes"],"trace_digest":digest(trace)});
    row["digest"] = json!(digest(&row));
    s["head"] = row["digest"].clone();
    s["commits"].as_array_mut().unwrap().push(row);
    s["traces"].as_array_mut().unwrap().push(trace.clone());
}
pub struct Core {
    root: PathBuf,
    subject: String,
}
impl Core {
    pub fn owner(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            subject: "owner".into(),
        }
    }
    pub fn restricted(root: &Path, grant: &str) -> Self {
        Self {
            root: root.to_owned(),
            subject: if grant == "owner" || !valid(grant) {
                "!".into()
            } else {
                grant.into()
            },
        }
    }
    pub fn call(&self, op: &str, mut q: Value) -> Value {
        let result = (|| -> R {
            registry::envelope(op, &q)?;
            if q.to_string().len() > registry::LIMIT {
                return Err("TOO_LARGE".into());
            }
            // Discovery and typed task context cannot extend the request's
            // own lifetime. Keep the earlier instant across each next step.
            if let Some(end) = q["deadline"].as_str().map(str::to_owned) {
                let args = match op {
                    "system.discover" | "task.resolve" => Some(&mut q["args"]),
                    "access.inspect" if q["args"]["discover"].is_object() => {
                        Some(&mut q["args"]["discover"])
                    }
                    _ => None,
                };
                if let Some(args) = args
                    && args["expires"].as_str().is_none_or(|t| t > end.as_str())
                {
                    args["expires"] = json!(end);
                }
            }
            if op.starts_with("system.") {
                let mut r = response(&q, 0);
                r["result"] = if op == "system.describe" {
                    registry::describe(st(&q["args"]["operation"]))
                } else if q["args"]["profile"] == "start" {
                    // AC-06: the small start page. Not bound to a grant here.
                    let owner = self.subject == "owner" && q.get("grant").is_none();
                    let grant = q["grant"].as_str().unwrap_or(&self.subject);
                    let (bound, grant) = if owner {
                        ("owner", None)
                    } else {
                        ("unbound", Some(grant))
                    };
                    guides::start::page(&q["args"], bound, grant, &|_| true)?
                } else {
                    json!({"capabilities":registry::discover(),"templates":["two-events/1",authoring::TEMPLATE],"authoring":authoring::discovery(),"onboarding":guides::discover(),"roots":["practice-root"],"defaults":{"draft":draft(&json!({"template":"two-events/1"}))?,"clock":"practice","network":false},"scenario":{"id":"practice","cues":[[1,"A"],[2,"B"],[2,"F"],[5,"G"],[6,"C"],[8,"D"],[9,"E"],[9,"H"]]},"sequence":["access.bootstrap","access.inspect","project.validate","plan.create","project.create","project.open","plan.create","run.start","practice.deliver","practice.advance","decision.explain","snapshot.create","project.fork","case.edit","replay.run","replay.compare"],"warning":"Keep sealed .json files until capture. Polling cannot recover removed inputs."})
                };
                return Ok(r);
            }
            if q.get("grant").is_some_and(|g| g != &self.subject) {
                return Err("FORBIDDEN".into());
            }
            runtime::submit(&self.root, &self.subject, &q)
        })();
        result.and_then(bounded).unwrap_or_else(|e| {
            let mut error = reject(&q, &e);
            guides::unbound(&self.root, &self.subject, &q, &mut error);
            if valid(op) {
                error["op"] = json!(op)
            }
            error
        })
    }
}
fn bounded(r: Value) -> R {
    // Reserve space for mailbox framing and the MCP JSON-RPC result.
    if r.to_string().len() > registry::LIMIT - 4096 {
        Err("RESPONSE_TOO_LARGE".into())
    } else {
        Ok(r)
    }
}
fn allowed(w: &Value, actor: &str, op: &str, id: &str) -> R<()> {
    if actor == "owner" {
        return Ok(());
    }
    let grant = &w["grants"][actor];
    let entry = registry::lookup(op).ok_or("UNKNOWN_OPERATION")?;
    if grant["revoked"] == true
        || num(&grant["expires"]) <= millis()
        || (!id.is_empty() && grant["project"] != id && grant["copies"][id] != true)
        || entry.scope.contains('O')
        || !grant["operations"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x == op))
    {
        return Err("FORBIDDEN".into());
    }
    Ok(())
}
fn execute(root: &Path, db: &Database, w: &mut Value, actor: &str, q: &Value) -> R {
    execute_prepared(root, db, w, actor, q, None, None, None)
}
fn execute_prepared(
    root: &Path,
    db: &Database,
    w: &mut Value,
    actor: &str,
    q: &Value,
    writer: Option<&history::Index>,
    ready: Option<history::retrieval::Prepared>,
    // Only a discardable workspace or one protected by the mailbox
    // transaction may lend a project. Keep it in this slot on early return.
    staging: Option<&mut Value>,
) -> R {
    let started = Instant::now();
    let op = st(&q["op"]);
    let a = &q["args"];
    let id = st(&q["project"]);
    let entry = registry::lookup(op).ok_or("UNKNOWN_OPERATION")?;
    allowed(w, actor, op, id)?;
    if !id.is_empty() {
        data::allowed(
            root,
            &w["projects"][id],
            if op == "plan.create" {
                st(&a["operation"])
            } else {
                op
            },
        )?;
    }
    if !entry.available() {
        return Err("PROFILE_UNAVAILABLE".into());
    }
    let key = |o: &str, k: &str| digest(&json!([actor, id, o, k]));
    let k = key(op, st(&q["key"]));
    if op == "replay.run" && history::retrieval::requested(a) {
        allowed(w, actor, "decision.explain", id)?;
        data::allowed(root, &w["projects"][id], "decision.explain")?;
    }
    if matches!(op, "job.get" | "job.resume" | "record.get") {
        let name = if op == "record.get" {
            st(&a["record"])
        } else {
            st(&a["job"])
        };
        history::retrieval::check(w, actor, id, &w["projects"][id]["jobs"][name])?;
        if history::retrieval::is_job(&w["projects"][id]["jobs"][name]) {
            data::allowed(root, &w["projects"][id], "decision.explain")?;
        }
    }
    let h = digest(&json!([a, q["plan"], q["expected_rev"], q["approval"], id]));
    if w["projects"]
        .as_object()
        .unwrap()
        .values()
        .any(|p| {
         if p["compat"]["blind"][actor]!=true||matches!(op,"run.stop"|"access.inspect"){return false}
         let active=&p["compat"]["active"][actor];
         if p["id"]!=id{return true}
         match op {
            "tutor.step"=>a["session"]!=*active,
            "tutor.open"=>w["receipts"][&k]["reply"]["result"]["session"]!=*active,
            "receipt.get" if a["operation"]=="tutor.open"=>w["receipts"][key("tutor.open",st(&a["original_key"]))]["reply"]["result"]["session"]!=*active,
            _=>true
         }
    })
    {
        return Err("FORBIDDEN".into());
    }
    if entry.durable() && !w["receipts"][&k].is_null() {
        let old = &w["receipts"][&k];
        if old["reply"]["result"]["profile"] == "bc.explanation/1" {
            let job = st(&old["reply"]["result"]["job"]);
            history::retrieval::check(w, actor, id, &w["projects"][id]["jobs"][job])?;
        }
        if old["digest"] != h {
            return Err("KEY_REUSED".into());
        }
        return Ok(old["reply"].clone());
    }
    if let Some(t) = q["deadline"].as_str() {
        if t < now().as_str() {
            return Err("DEADLINE".into());
        }
    }
    if !id.is_empty() && w["projects"].get(id).is_none() {
        return Err("NOT_FOUND".into());
    }
    let auth = num(&w["policy"]);
    let mut r = response(q, auth);
    if paging::supports(op) {
        r["result"] = paging::read_page(root, w, actor, q, &mut r)?;
        return bounded(r);
    }
    if op == "project.open" {
        if id.is_empty() {
            return Err("PROJECT_REQUIRED".into());
        }
        let s = &w["projects"][id];
        if q.get("expected_rev").is_some_and(|v| v != &s["rev"]) {
            return Err("STALE_REV".into());
        }
        // Keep the entire projection on the same side of the mailbox. The
        // writer cannot publish another cut between the heading and decision.
        let current = a["revision"] == json!({"view":guides::CURRENT});
        let rev = if current {
            &s["revision"]
        } else {
            a.get("revision").unwrap_or(&s["revision"])
        };
        let effective = s["definitions"]
            .get(st(rev))
            .filter(|v| !v.is_null())
            .ok_or("NOT_FOUND")?;
        let file = root.join("projects").join(id).join("working.json");
        let h = hash(&read(&file, 262144)?);
        let mut cases = json!({});
        if s["offline"] == true && s["draft"]["template"] == "two-events/1" {
            for (name, cutoff) in [("festival", 6), ("weather", 9)] {
                let input = if let Some(c) = s["compat"]["editions"][st(rev)].get(name) {
                    c.clone()
                } else {
                    compat::native(s, name, cutoff)
                };
                cases[name] = json!({"base_hash":digest(&input),"input":input});
            }
        }
        r["result"] = json!({"cases":cases,"project":id,"revision":rev,"rev":st(rev).strip_prefix("R").and_then(|x|x.parse::<u64>().ok()).unwrap_or(num(&s["rev"])),"effective":effective,"working":[{"file":"working.json","digest":h}],"drift":if s["working_hash"]!=h{vec![if s["retained_working"]==h{"previous-revision"}else{"manual-edit"}]}else{vec![]},"lock":s["lock"],"worker_grant":s["worker_grant"],"run":s["run"],"state":s["state"],"handles":["inbox","journal","reviews"]});
        // A saved task is guidance. Keep only actions this caller can
        // still use, and never attach it to unrelated historical revisions.
        let saved = guides::deadlines::saved(s).unwrap_or(&s["compat"]["context"]);
        if rev == &s["revision"]
            && saved["schema"] == "bc.task-context/1"
            && allowed(w, actor, "task.resolve", id).is_ok()
        {
            let mut context = saved.clone();
            let stale = saved["revision"] != *rev
                || saved["case_digest"] != digest(&s["compat"]["selected"]);
            if stale {
                context["refetch"] = json!(true);
            }
            if let Some(steps) = context["steps"].as_array_mut() {
                for step in steps {
                    if stale || allowed(w, actor, st(&step["request"]["op"]), id).is_err() {
                        if let Some(row) = step.as_object_mut() {
                            row.remove("request");
                        }
                    }
                }
            }
            r["result"]["task_context"] = context;
        }
        if current {
            r["result"]["guides"] = guides::read_view(root, w, actor, q, &r["result"])?;
        }
        return bounded(r);
    }
    if op == "decision.explain" {
        if id.is_empty() {
            return Err("PROJECT_REQUIRED".into());
        }
        let s = &w["projects"][id];
        if q.get("expected_rev").is_some_and(|v| v != &s["rev"]) {
            return Err("STALE_REV".into());
        }
        r["result"] = explain(root, s, a)?;
        return bounded(r);
    }
    if matches!(op, "run.status" | "health.get") {
        if id.is_empty() {
            return Err("PROJECT_REQUIRED".into());
        }
        let s = &w["projects"][id];
        if q.get("expected_rev").is_some_and(|b| b != &s["rev"]) {
            return Err("STALE_REV".into());
        }
        if a.get("run").is_some_and(|id| id != &s["run"]) {
            return Err("NOT_FOUND".into());
        }
        let work = control::work::report(root, w, s, actor);
        let live = work["source_freshness"] != "unknown";
        let fresh = work["source_freshness"] == "current";
        let guidance = if s["state"] == "Interrupted" {
            "Inspect run.recover on this home. If authorised, repair with launch=foreground in a dedicated supervised process. Keep it open and check health.get from a second client. A detached process may be reaped with its host job."
        } else if work["pending_effects"] != 0 {
            match st(&work["next"]) {
                "team.inspect" => {
                    "Delivery is outstanding. Inspect team.inspect effects before any reconciliation."
                }
                "output.list" => {
                    "Delivery is outstanding. Inspect output.list and reconcile journal receipts before retry."
                }
                _ => "Delivery is outstanding. Ask the owner to review the affected ledger.",
            }
        } else if s["state"] == "Stopped" {
            "Check the final checkpoint and journal before planning a new start."
        } else {
            "Match run and generation. Check the live scan, holds and pending effects."
        };
        r["result"] = json!({"run":s["run"],"state":s["state"],"desired":s["desired"],"generation":s["generation"],"backlog":num(&s["source_backlog"])+s["pending"].as_object().map_or(0,|m|m.len() as u64),"checkpoint":s["checkpoint"],"head":s["head"],"lag_ms":s["last_ok"].as_u64().map(|t|millis().saturating_sub(t)),"holds":s["holds"],"health":if s["state"]=="Running"{"self-reporting"}else{"check-state"},"sampled":now(),"last_ok":s["last_ok"],"stale":s["state"]=="Interrupted"||(live&&!fresh),"freshness":if fresh{"current"}else if live{"stale"}else{"unknown"},"guidance":guidance,"deferred_peak":num(&s["deferred_peak"]),"last_durable_seq":num(&s["seq"]),"last_durable_scan_ms":s["last_sync"],"capture_commit_us":s["capture_commit_us"],"live_scan_ms":if live{&s["last_ok"]}else{&Value::Null},"repairs":if s["state"]=="Interrupted"{json!([{"op":"run.recover","args":{"run":s["run"],"mode":"inspect"}},{"op":"run.recover","args":{"run":s["run"],"mode":"repair"}}])}else{json!([])},"minute":s["minute"],"pending_effects":work["pending_effects"],"work":work});
        r["result"]["holds"] = work["hold_reasons"].clone();
        if s["admission"].is_object() {
            r["result"]["admission"] = s["admission"].clone();
        }
        return Ok(r);
    }
    if op == "receipt.get" {
        let current = if id.is_empty() {
            &w["workspace"]
        } else {
            &w["projects"][id]
        };
        if q.get("expected_rev")
            .is_some_and(|base| base != &current["rev"])
        {
            return Err("STALE_REV".into());
        }
        let receipt = &w["receipts"][key(st(&a["operation"]), st(&a["original_key"]))];
        if receipt["reply"]["result"]["profile"] == "bc.explanation/1" {
            let job = st(&receipt["reply"]["result"]["job"]);
            history::retrieval::check(w, actor, id, &w["projects"][id]["jobs"][job])?;
            allowed(w, actor, "decision.explain", id)?;
            allowed(w, actor, "replay.run", id)?;
        }
        r["result"] = if receipt.is_null() {
            json!({"state":"unknown"})
        } else {
            json!({"state":"committed","receipt":receipt["reply"]})
        };
        return bounded(r);
    }
    // These handlers inspect the target through s. Other projects,
    // policy and grants stay accessible through w. Read-only observers
    // still see the untouched workspace, including on their error paths.
    let take = staging.is_some()
        && !id.is_empty()
        && entry.durable()
        && matches!(
            op,
            "team.run"
                | "run.start"
                | "run.recover"
                | "run.stop"
                | "run.resume"
                | "run.pause"
                | "plan.create"
                | "access.revoke"
        );
    let mut local = Value::Null;
    let s = staging.unwrap_or(&mut local);
    *s = if take {
        w["projects"][id].take()
    } else if id.is_empty() {
        w["workspace"].clone()
    } else {
        w["projects"][id].clone()
    };
    // Measure the persisted project, independent of the observer's request ID.
    // Access checks above still apply. This read has no actor-dependent mutation.
    if op != "storage.inspect" {
        s["actor"] = json!(actor);
        s["approval"] = q["approval"].clone();
        s["policy_rev"] = json!(auth);
        s["trace_id"] = r["trace_id"].clone();
        s["correlation"] = r["correlation"].clone();
    }
    let base = q.get("expected_rev");
    if base.is_some_and(|b| b != &s["rev"]) {
        return Err("STALE_REV".into());
    }
    if entry.planned() {
        let p = &w["plans"][st(&q["plan"])];
        if p["used"] == true || num(&p["expiry"]) < millis() || p["policy"] != auth {
            return Err("PLAN_EXPIRED".into());
        }
        if p["actor"] != actor
            || p["op"] != op
            || p["id"] != id
            || p["digest"] != digest(a)
            || p["base"] != q["expected_rev"]
        {
            return Err("PLAN_MISMATCH".into());
        }
    }
    if entry.planned() && op == "project.apply" {
        let path = root.join("projects").join(id).join("working.json");
        if w["plans"][st(&q["plan"])]["working"] != hash(&read(&path, 262144)?) {
            return Err("DRIFT".into());
        }
    }
    if entry.durable() {
        learning::expire(s, root)?;
        s["seq"] = json!(num(&s["seq"]) + 1)
    }
    let mut target = id.to_string();
    let mut v = match op {
        "access.bootstrap" => {
            if w["owner"] == true
                || actor != "owner"
                || a["root"] != "practice-root"
                || a["policy"] != "practice"
            {
                return Err("FORBIDDEN".into());
            }
            w["owner"] = json!(true);
            json!({"workspace":"local","owner":"owner","audit":r["trace_id"]})
        }
        "access.change"
            if a["change"].get("retire_to").is_some()
                || a["change"].get("successor_of").is_some() =>
        {
            data::successor(root, w, s, a)?
        }
        "access.change" | "access.revoke" => control::access(w, s, a, op)?,
        "access.inspect" => {
            let mut r = json!({"grants":[actor],"grant":w["grants"][actor],"limits":{"network":false,"cost_usd_micros":0,"roots":["practice-root"]},"withheld":[],"policy_rev":auth});
            if a["discover"].is_object() {
                // AC-06: the start page bound to what this grant allows now.
                let (bound, grant) = if actor == "owner" {
                    ("owner", None)
                } else {
                    ("grant", Some(actor))
                };
                r["discovery"] = guides::start::page(&a["discover"], bound, grant, &|e| {
                    allowed(w, actor, e.op, id).is_ok()
                })?;
            }
            r
        }
        "plan.create" => {
            let o = st(&a["operation"]);
            let e = registry::lookup(o).ok_or("UNKNOWN_OPERATION")?;
            if !e.planned() {
                return Err("PLAN_NOT_NEEDED".into());
            }
            allowed(w, actor, o, id)?;
            registry::validate(o, &a["proposed"])?;
            if !id.is_empty() && a["base"] != s["rev"] {
                return Err(format!(
                    "STALE_REV{}{}",
                    team::SEP,
                    json!({"field":"/args/base"})
                ));
            }
            if !id.is_empty() && a["target"] != s["revision"] && a["target"] != id {
                return Err(format!(
                    "STALE_REV{}{}",
                    team::SEP,
                    json!({"field":"/args/target"})
                ));
            }
            if id.is_empty() && o == "project.create" && a["target"] != a["proposed"]["root"] {
                return Err("PLAN_MISMATCH".into());
            }
            if o == "case.edit" {
                compat::handle(o, &a["proposed"], &mut s.clone(), root)?;
            }
            if o == "project.create" {
                if !id.is_empty() {
                    return Err("PLAN_MISMATCH".into());
                }
                authoring::destination(w, actor, &a["proposed"])?;
            }
            let token = uid();
            let d = digest(&a["proposed"]);
            let exp = millis() + 600000;
            w["plans"][&token] = json!({"actor":actor,"policy":auth,"id":id,"op":o,"base":a["base"],"digest":d,"expiry":exp,"target":a["target"]});
            if o == "project.apply" {
                w["plans"][&token]["working"] = json!(hash(&read(
                    &root.join("projects").join(id).join("working.json"),
                    262144
                )?));
            }
            json!({"plan":token,"digest":d,"expires":stamp(exp*1000),"diff":a["proposed"],"base":a["base"],"writes":[o],"cost_usd_micros":0,"blockers":[],"next":[{"op":o,"plan":token,"scope":e.scope}]})
        }
        "project.validate" => json!({"valid":true,"resolved":draft(&a["draft"])?,"issues":[]}),
        "project.create" => {
            let (name, resolved) = authoring::destination(w, actor, a)?;
            target = name;
            *s = project(&target, resolved);
            if s["draft"]["template"] == authoring::TEMPLATE {
                s["lock"] = json!("watch-v1");
                s["clock"] = json!("utc");
            }
            if s["draft"]["template"] == team::TEMPLATE {
                s["lock"] = json!("team-v1");
            }
            s["actor"] = json!(actor);
            s["seq"] = json!(1);
            guides::deadlines::remember(s, a)?;
            install(root, s, None)?;
            let mut created = json!({"project":target,"revision":"R1","rev":1,"lock":s["lock"],"handles":["inbox","journal","reviews"],"worker_grant":s["worker_grant"]});
            if s["draft"]["template"] == team::TEMPLATE {
                created["next"] = json!([team::api::first_run(&s["draft"], &target)]);
            }
            created
        }
        _ => {
            if id.is_empty()
                && !matches!(
                    op.split('.').next(),
                    Some(
                        "task"
                            | "legacy"
                            | "release"
                            | "audit"
                            | "author"
                            | "access"
                            | "component"
                            | "job"
                            | "record"
                            | "team"
                    )
                )
                && !matches!(op, "backup.restore" | "project.import")
            {
                return Err("PROJECT_REQUIRED".into());
            }
            handle(root, op, a, s, w, writer, ready)?
        }
    };
    if matches!(
        op,
        "project.fork" | "project.import" | "backup.restore" | "team.fork"
    ) {
        let fields = v.as_object_mut().ok_or("INTEGRITY")?;
        let mut new = fields.remove("_project").ok_or("INTEGRITY")?;
        let dest = st(&new["id"]).to_owned();
        if !valid(&dest) || w["projects"].get(&dest).is_some() {
            return Err("BUSY".into());
        }
        let edit = fields.remove("_working");
        install(root, &mut new, edit.as_ref().and_then(Value::as_str))?;
        w["projects"][&dest] = new;
        if actor != "owner" {
            w["grants"][actor]["copies"][dest] = json!(true);
        }
    }
    if matches!(
        op,
        "project.create" | "project.fork" | "project.import" | "backup.restore" | "team.fork"
    ) {
        let ordinal = num(&w["project_count"]) + 1;
        w["project_count"] = json!(ordinal);
        w["project_order"][st(&v["project"])] = json!(ordinal);
    }
    if matches!(
        op,
        "task.resolve"
            | "plan.create"
            | "project.create"
            | "team.plan"
            | "team.run"
            | "team.inspect"
            | "package.inspect"
            | "package.test"
            | "package.preview"
            | "package.apply"
    ) {
        r["next"] = guides::start::actions(w, s, actor, q, &mut v);
    }
    if !entry.durable() {
        r["result"] = v;
        return bounded(r);
    }
    if entry.planned() {
        w["plans"][st(&q["plan"])]["used"] = json!(true)
    }
    if v["status"] == "partial" {
        r["status"] = json!("partial")
    }
    if entry.retry.starts_with('J') {
        let j = uid();
        let explanation = op == "replay.run" && history::retrieval::requested(a);
        let batched = op == "project.export" && a.get("batch_size").is_some();
        let state = if explanation {
            "queued".to_owned()
        } else if batched {
            st(&v["state"]).to_owned()
        } else if v["status"] == "partial" {
            "partial".to_owned()
        } else {
            "succeeded".to_owned()
        };
        s["jobs"][&j] = json!({"seq":s["seq"],"job":j,"kind":op,"owner":actor,"state":state,"completed":1,"total":1,"arguments":a,"result":v,"digest":h,"attempts":1,"checkpoint":format!("cp-{}",s["seq"]),"policy":auth});
        if batched {
            for k in ["completed", "total", "result", "checkpoint"] {
                s["jobs"][&j][k] = v[k].clone();
            }
            v.as_object_mut().unwrap().remove("result");
        }
        if explanation {
            s["jobs"][&j]["completed"] = json!(0);
            s["jobs"][&j]["total"] = json!(0);
        }
        v["job"] = json!(j);
        v["job_state"] = json!(state);
        if v.get("state").is_none() {
            v["state"] = json!(state)
        }
    }
    r["result"] = v;
    r["seq"] = s["seq"].clone();
    r["result_digest"] = json!(digest(&r["result"]));
    r["writes"] = json!([{"op":op,"ref":r["trace_id"],"seq":s["seq"]}]);
    let r = bounded(r)?;
    let mut trace = json!({"trace_id":r["trace_id"],"correlation":r["correlation"],"actor":actor,"op":op,"seq":s["seq"],"authority_rev":auth,"writes":r["writes"],"digest":h,"time":now(),"final_call":if actor=="owner"{"HUMAN"}else{"AGENT"}});
    if op == "practice.deliver" {
        trace["received"] = scenario(st(&a["cue"]))?["received"].clone();
    }
    if op == "input.submit" {
        trace["received"] = r["result"]["received"].clone();
    }
    learning::counter(
        s,
        op,
        r["status"] == "ok",
        started.elapsed().as_millis() as u64,
    );
    append(s, op, &trace);
    s["receipts"][&k] =
        json!({"digest":h,"seq":s["seq"],"op":op,"result_digest":r["result_digest"]});
    allowed(w, actor, op, id).or_else(|e| {
        if op == "access.revoke" {
            Ok(())
        } else {
            Err(e)
        }
    })?;
    if target.is_empty() {
        w["workspace"] = s.take()
    } else {
        w["projects"][target] = s.take()
    }
    w["receipts"][k] = json!({"digest":h,"reply":r});
    save(root, db, w)?;
    Ok(r)
}
fn explain(root: &Path, s: &Value, a: &Value) -> R {
    explain_at(root, s, a, None)
}
fn explain_at(root: &Path, s: &Value, a: &Value, views: Option<&history::Views>) -> R {
    let d = history::expand(root, s, st(&a["decision"]), views)?;
    if num(&d["seq"]) > history::boundary(root, s, &a["view"])? {
        return Err("NOT_FOUND".into());
    }
    if a["view"]["minute"]
        .as_u64()
        .is_some_and(|m| m < num(&d["minute"]))
    {
        return Err("NOT_FOUND".into());
    }
    let d = history::narrow(d, &a["view"])?;
    Ok(
        json!({"minimal":d,"facts":d["used"],"reasons":[{"code":d["reason"],"message":d["message"]}],"reversal":d["reversal"]}),
    )
}

fn handle(
    root: &Path,
    op: &str,
    a: &Value,
    s: &mut Value,
    w: &mut Value,
    writer: Option<&history::Index>,
    ready: Option<history::retrieval::Prepared>,
) -> R {
    let id = st(&s["id"]).to_owned();
    let dir = root.join("projects").join(&id);
    // team.* and lake.query take a team run id, not the watch run's.
    if let Some(run) = a
        .get("run")
        .filter(|_| !op.starts_with("team.") && op != "lake.query")
    {
        if run != &s["run"] {
            return Err("NOT_FOUND".into());
        }
    }
    if op == "input.submit" && s["state"] == "Running" {
        if s["admission"]["deferred"] == true && s["admission"]["reason"] != "LOW_DISK" {
            return Err("QUOTA".into());
        }
        data::space::inbox(root, s, a["record"].to_string().len() as u64)?;
    }
    let get = |x: &Value| {
        if x.is_null() {
            Err("NOT_FOUND".to_string())
        } else {
            Ok(x.clone())
        }
    };
    match op {
        "project.diff" | "project.apply" | "project.revert" => control::definition(&dir, s, a, op),
        "input.submit" if s["mode"] == "once" => Err("FORBIDDEN".into()),
        "input.submit" if s["draft"]["template"] == team::TEMPLATE => {
            if a["source"] != "inbox" || s["mode"] != "continuous" {
                return Err("FORBIDDEN".into());
            }
            team::worker::admit(
                s,
                st(&a["delivery"]),
                a["record"].clone(),
                &digest(&a["record"]),
            )
        }
        "practice.deliver" | "practice.advance" if s["draft"]["template"] == team::TEMPLATE => {
            Err("FORBIDDEN".into())
        }
        "input.submit"
            if s["draft"]["template"] == authoring::TEMPLATE && a["source"] != "inbox" =>
        {
            Err("FORBIDDEN".into())
        }
        _ if matches!(
            op.split('.').next(),
            Some("snapshot" | "storage" | "rights" | "lake" | "backup" | "retention")
        ) || matches!(op, "project.export" | "project.import" | "project.fork") =>
        {
            data::handle(op, a, s, root)
        }
        _ if op.starts_with("component.")
            || (op == "review.record" && a["kind"] == "source-adoption") =>
        {
            components::handle(op, a, s, root)
        }
        // teams and runtime: an observe run's effect intent awaiting review.
        "review.record" if a["kind"] == team::effects::REVIEW_KIND => {
            team::effects::review(s, a, &dir)
        }
        "input.submit"
            if a["source"] == "rules" && a["record"]["schema"] == "bc.paired-rules/1" =>
        {
            components::submit(a, s, root)
        }
        _ if matches!(
            op.split('.').next(),
            Some(
                "legacy"
                    | "replay"
                    | "case"
                    | "collection"
                    | "exercise"
                    | "task"
                    | "tutor"
                    | "rule"
            )
        ) || (op == "review.record" && matches!(st(&a["kind"]), "test" | "mapping")) =>
        {
            compat::handle(op, a, s, root)
        }
        #[cfg(feature = "kit")]
        _ if matches!(op.split('.').next(), Some("author" | "release" | "audit")) => {
            if s["actor"] != "owner" {
                return Err("FORBIDDEN".into());
            }
            if op == "release.install"
                && w["projects"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|p| p["state"] != "Stopped")
            {
                return Err("BUSY".into());
            }
            kit::handle(op, a, s, root)
        }
        "run.start" | "run.recover" => {
            if op == "run.recover" && a["mode"] == "inspect" {
                return Ok(json!({"run":s["run"],"report":s["state"],"remaining":s["holds"]}));
            }
            if s["offline"] == true || s["revoked"] == true || s["worker_grant"].is_null() {
                return Err("FORBIDDEN".into());
            }
            components::ready(s, root)?;
            if w["projects"]
                .as_object()
                .into_iter()
                .flatten()
                .any(|(other, p)| {
                    *other != id
                        && matches!(st(&p["state"]), "Starting" | "Running" | "Paused" | "Held")
                })
            {
                return Err("BUSY".into());
            }
            if op == "run.start" {
                if !s["clock"].is_null() && s["clock"] != a["clock"] {
                    return Err("CLOCK_FORBIDDEN".into());
                }
                if a["launch"] == "detached" && !platform::DETACHES {
                    return Err("PROFILE_UNAVAILABLE".into());
                }
                if s["state"] != "Stopped" {
                    return Err("BUSY".into());
                }
                if a["worker_grant"] != s["worker_grant"] || a["revision"] != s["revision"] {
                    return Err("FORBIDDEN".into());
                }
                s["run"] = json!(format!("run-{}", num(&s["generation"]) + 1));
                s["clock"] = a["clock"].clone();
                s["mode"] = a["mode"].clone();
                s["once_inputs"] = if a["mode"] == "once" {
                    runtime::once_inputs(&dir, s)?
                } else {
                    Value::Null
                };
                s["completed_once"] = Value::Null;
                s["launch"] = a["launch"].clone();
                s["desired"] = json!("Running");
            } else if s["state"] != "Interrupted" || s["desired"] == "Stopped" {
                return Err("BUSY".into());
            }
            if op == "run.recover" && s["mode"] == "once" && !s["once_inputs"].is_object() {
                // Older interrupted one-shot stores do not identify the
                // frozen set. Re-enumeration would silently add later files.
                return Err("REVIEW_REQUIRED".into());
            }
            if op == "run.recover" && a["launch"].is_string() {
                if a["launch"] == "detached" && !platform::DETACHES {
                    return Err("PROFILE_UNAVAILABLE".into());
                }
                s["launch"] = a["launch"].clone();
            }
            if s["draft"]["template"] == team::TEMPLATE {
                team::worker::bind(root, s)?;
            }
            s["generation"] = json!(num(&s["generation"]) + 1);
            s["token"] = json!(uid());
            s["state"] = json!("Starting");
            s["start_at"] = json!(millis());
            Ok(
                json!({"run":s["run"],"state":"Starting","generation":s["generation"],"report":"reconcile","remaining":s["holds"]}),
            )
        }
        "run.stop" | "run.pause" | "run.resume" => {
            let next = match op {
                "run.stop" => "Stopped",
                "run.pause" if s["state"] == "Running" => "Paused",
                "run.resume"
                    if s["state"] == "Paused"
                        && s["revoked"] != true
                        && a["checkpoint"] == s["checkpoint"] =>
                {
                    components::ready(s, root)?;
                    if s["draft"]["template"] == team::TEMPLATE {
                        team::worker::bind(root, s)?;
                    }
                    "Running"
                }
                _ => return Err("BUSY".into()),
            };
            if s["state"] == "Running" && s["scan_generation"] == s["generation"] {
                s["last_sync"] = s["last_ok"].clone();
            }
            s["state"] = json!(next);
            s["desired"] = json!(next);
            if next == "Running" {
                // A caller may have added files during a long pause.
                s["scan_generation"] = Value::Null;
            }
            if next == "Stopped" {
                s["once_inputs"] = Value::Null;
            }
            s["checkpoint"] = json!(uid());
            let work = control::work::report(root, w, s, st(&s["actor"]));
            Ok(
                json!({"state":next,"checkpoint":s["checkpoint"],"pending":s["pending"],
                "generation":s["generation"],"unknown":work["unknown_refs"],"work":work}),
            )
        }
        "practice.deliver" => {
            if s["clock"] != "practice" || a["scenario"] != "practice" {
                return Err("FORBIDDEN".into());
            }
            let x = scenario(st(&a["cue"]))?;
            let p = dir
                .join("inbox")
                .join(format!("{}.json", st(&a["delivery"])));
            publish(&p, x.to_string().as_bytes(), false)?;
            Ok(json!({"file":digest(&x),"delivery":a["delivery"]}))
        }
        "practice.advance" => {
            if s["state"] != "Running" || s["clock"] != "practice" || a["scenario"] != "practice" {
                return Err(if s["state"] == "Interrupted" {
                    "RUN_INTERRUPTED"
                } else {
                    "FORBIDDEN"
                }
                .into());
            }
            let m = num(&a["minute"]);
            let cues = ["A", "B", "C", "D", "E", "F", "G", "H"];
            // Guided examples require every scheduled cue. An imported
            // non-guided series may advance one sealed minute at a time.
            if !history::pages(s).is_empty()
                && history::pages(s).iter().all(|d| d["guided"] == false)
                && cues.iter().all(|&c| s["records"].get(c).is_none())
                && num(&s["minute"]).checked_add(1) == Some(m)
                && s["observations"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|v| v["received"] == m))
            {
                return decide(s, m);
            }
            for c in cues {
                let x = scenario(c)?;
                if num(&x["received"]) <= m
                    && history::lookup(root, s, "records", c)?
                        .is_none_or(|v| v["digest"] != digest(&x))
                {
                    return Err("MISSING_INPUT".into());
                }
            }
            decide(s, m)
        }
        "input.submit" => {
            if s["state"] == "Running" && a["source"] == "rules" {
                return control::feed(s, &a["record"]);
            }
            if s["state"] != "Running" || a["source"] != "inbox" {
                return Err("FORBIDDEN".into());
            }
            let mut local = history::Index::default();
            let index = if let Some(index) = writer {
                index.ensure(root, s)?;
                index
            } else {
                local.sync(root, s)?;
                &local
            };
            capture_indexed(
                s,
                st(&a["delivery"]),
                a["record"].clone(),
                &digest(&a["record"]),
                index,
            )
        }
        "evidence.query" => {
            let e = st(&a["event"]);
            let m = a["boundary"]["minute"].as_u64().ok_or("INVALID_CLOCK")?;
            let id = decision_id(&s["draft"], e, m).ok_or("UNKNOWN_EVENT")?;
            let d = history::explain(root, s, &id)?;
            if num(&d["seq"]) > history::boundary(root, s, &a["boundary"])? {
                return Err("NOT_FOUND".into());
            }
            Ok(json!({"eligible":d["used"],"excluded":d["excluded"],"limitations":[],"decision":d}))
        }
        "record.get" => {
            let name = st(&a["record"]);
            for group in [
                "records",
                "decisions",
                "reviews",
                "effects",
                "jobs",
                "definitions",
            ] {
                if let Some(ref v) = history::lookup(root, s, group, name)? {
                    if num(&v["seq"]) > history::boundary(root, s, &a["boundary"])? {
                        return Err("NOT_FOUND".into());
                    }
                    learning::check_reader(s, name, v)?;
                    if a["boundary"].is_object()
                        && (v["seq"].as_u64().is_none()
                            || matches!(group, "jobs" | "reviews" | "effects"))
                    {
                        return Err("BOUNDARY_UNAVAILABLE".into());
                    }
                    if a["boundary"]["minute"]
                        .as_u64()
                        .is_some_and(|m| m < num(&v["received"]).max(num(&v["minute"])))
                    {
                        return Err("NOT_FOUND".into());
                    }
                    let value = if group == "decisions" {
                        history::explain(root, s, name)?
                    } else {
                        v.clone()
                    };
                    return Ok(
                        json!({"value":value,"schema":value["schema"],"digest":digest(&value)}),
                    );
                }
            }
            Err("NOT_FOUND".into())
        }
        _ if matches!(
            op.split('.').next(),
            Some(
                "evaluation"
                    | "telemetry"
                    | "override"
                    | "correction"
                    | "outcome"
                    | "review"
                    | "candidate"
                    | "shadow"
            )
        ) =>
        {
            learning::handle(op, a, s, root)
        }
        "output.reconcile" | "source.reconcile" | "deadletter.resolve" => {
            control::remediate(s, a, &dir, op)
        }
        "job.cancel" | "job.resume" => {
            let j = st(&a["job"]);
            let old = &s["jobs"][j];
            if old.is_null() || old["owner"] != s["actor"] {
                return Err("FORBIDDEN".into());
            }
            let retrieval = history::retrieval::is_job(old);
            let sliced = retrieval
                || old["kind"] == "project.export" && old["arguments"]["batch_size"].is_u64();
            let reopen = sliced && old["state"] == "cancelled" && op == "job.resume";
            if !reopen
                && !(sliced && old["state"] == "running" && (op == "job.cancel" || retrieval))
                && !matches!(st(&old["state"]), "partial" | "held" | "queued")
            {
                return Err("JOB_TERMINAL".into());
            }
            if op == "job.cancel" {
                s["jobs"][j]["state"] = json!("cancelled");
                return Ok(json!({"state":"cancelled","preserved":[s["jobs"][j]["digest"]]}));
            }
            if a["checkpoint"] != old["checkpoint"] || old["policy"] != w["policy"] {
                return Err("STALE_REV".into());
            }
            let o = st(&old["kind"]).to_owned();
            allowed(w, st(&s["actor"]), &o, &id)?;
            let args = old["arguments"].clone();
            if retrieval {
                return history::retrieval::resume(root, s, j, ready);
            }
            if sliced {
                let step = data::batch(root, s, &args, num(&old["completed"]))?;
                for key in ["completed", "total", "state", "result", "checkpoint"] {
                    s["jobs"][j][key] = step[key].clone();
                }
                s["jobs"][j]["attempts"] = json!(num(&s["jobs"][j]["attempts"]) + 1);
                return Ok(json!({"job":j,"next":s["seq"],"status":step["state"]}));
            }
            let result = handle(root, &o, &args, s, w, writer, None)?;
            s["jobs"][j]["attempts"] = json!(num(&s["jobs"][j]["attempts"]) + 1);
            s["jobs"][j]["state"] = json!(if result["status"] == "partial" {
                "partial"
            } else {
                "succeeded"
            });
            s["jobs"][j]["result"] = result;
            Ok(json!({"job":j,"next":s["seq"],"status":s["jobs"][j]["state"]}))
        }
        "job.get" => get(&s["jobs"][st(&a["job"])]),
        // API 1 additions. Keep each arm to one line that calls into the area's own module.
        // -- agent journey: add below this line --
        //
        //
        // -- teams and runtime: add below this line --
        _ if op.starts_with("team.") => team::api::handle(root, op, a, s),
        //
        // -- data and lake: add below this line --
        //
        //
        // -- learning: add below this line --
        _ if learning::added(op) => learning::handle(op, a, s, root),
        //
        // -- author tooling: add below this line --
        _ if op.starts_with("package.") => components::packages::handle(op, a, s, root),
        //
        //
        _ => Err("PROFILE_UNAVAILABLE".into()),
    }
}
pub fn launch_worker(root: &Path, token: &str) -> R<()> {
    runtime::worker(root, token, true)
}
