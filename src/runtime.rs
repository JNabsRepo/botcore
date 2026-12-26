use super::*;
mod answers;
mod ownership;
mod wait;
// A concurrent fork can duplicate the open file description and remain
// blocked before exec. Closing our descriptor alone leaves its flock held.
// Explicit unlock releases that description even in a child. A competing
// writer uses an independently opened file and retains its own lock.
// Declare this guard before the database, so it outlives the final commit.
pub(super) struct LockFile(File);
impl std::ops::Deref for LockFile {
    type Target = File;
    fn deref(&self) -> &File {
        &self.0
    }
}
impl Drop for LockFile {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
fn lock(root: &Path) -> R<LockFile> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("writer.lock"))
        .map(LockFile)
        .map_err(ioerr)
}
fn active(w: &Value) -> Option<String> {
    w["projects"]
        .as_object()?
        .iter()
        .find(|(_, s)| matches!(st(&s["state"]), "Running" | "Paused" | "Starting" | "Held"))
        .map(|(id, _)| id.clone())
}
pub fn submit(root: &Path, actor: &str, q: &Value) -> R {
    let bootstrap = q["op"] == "access.bootstrap";
    if bootstrap && actor != "owner" {
        return Err("FORBIDDEN".into());
    }
    if bootstrap && !root.exists() {
        fs::create_dir(root).map_err(ioerr)?;
    }
    if !root.symlink_metadata().map_err(ioerr)?.is_dir() {
        return Err("BINDING_REQUIRED".into());
    }
    let init = bootstrap && fs::read_dir(root).map_err(ioerr)?.next().is_none();
    if init {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root, fs::Permissions::from_mode(0o700)).map_err(ioerr)?;
        }
        for d in ["projects", "files", "requests", "replies"] {
            fs::create_dir(root.join(d)).map_err(ioerr)?;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if root.metadata().map_err(ioerr)?.permissions().mode() & 0o077 != 0 {
            return Err("FORBIDDEN".into());
        }
    }
    if !init && !root.join("owner.redb").is_file() {
        return Err("BINDING_REQUIRED".into());
    }
    let guard = lock(root)?;
    // After a checkpointed stop there is no mailbox. Another terminal
    // reader can hold the writer lock briefly while reopening redb. Wait
    // only for a read with no ready worker. Never republish a mutation.
    let terminal_read = matches!(st(&q["op"]), "health.get" | "run.status" | "project.open");
    let until = Instant::now() + Duration::from_millis(200);
    let local = loop {
        match guard.try_lock() {
            Ok(()) => break true,
            Err(std::fs::TryLockError::WouldBlock)
                if terminal_read && !root.join("ready").exists() && Instant::now() < until =>
            {
                thread::sleep(Duration::from_millis(2))
            }
            Err(std::fs::TryLockError::WouldBlock) => break false,
            Err(std::fs::TryLockError::Error(_)) => return Err("STORE_UNAVAILABLE".into()),
        }
    };
    if !local {
        // A missing mailbox or a full producer lock refused this attempt
        // before enqueue. Worker answers (including BUSY) arrive as Ok.
        // Lost replies retain their receipt-lookup recovery instructions.
        let response = match send(root, actor, q) {
            Err(e) if e == "BUSY" => {
                let mut r = reject(q, "BUSY");
                r["error"]["retry"] = json!("same");
                r["error"]["message"] = json!(
                    "Writer busy. This attempt was not queued. After contention clears, retry the identical request with the same key if present. Keep the lock in place."
                );
                return Ok(r);
            }
            other => other?,
        };
        if q["op"] == "run.stop" && response["result"]["state"] == "Stopped" {
            // Wait for the acknowledged writer to relinquish its OS lock so
            // an immediate follow-up cannot queue against a closing mailbox.
            let until = Instant::now() + Duration::from_secs(10);
            while guard.try_lock().is_err() {
                if Instant::now() >= until {
                    return Err("ACK_UNKNOWN".into());
                }
                if let Ok(ready) = read(&root.join("ready"), 4096).and_then(|b| registry::parse(&b))
                    && ready["generation"] != response["result"]["generation"]
                {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        return Ok(response);
    }
    // This submitter owns writer.lock. While the worker was running,
    // each notification could have arrived before its producer released
    // the stage lease. Retry in a quiet interval, including restart after
    // a crash. Never let housekeeping alter the operation's result.
    retire_abandoned(root);
    let p = root.join("owner.redb");
    let mut held = if !init && matches!(st(&q["op"]), "run.start" | "run.recover") {
        Some(ownership::Owner::bind(root, &guard)?)
    } else {
        None
    };
    let start = Instant::now();
    let db = if init {
        owner_database().create(&p)
    } else {
        owner_database().open(&p)
    }
    .map_err(ioerr)?;
    profile::stage("database_open_including_repair", start);
    let mut w = if init {
        json!({"projects":{},"policy":1,"workspace":project("local",json!({})),"grants":{},"plans":{},"receipts":{}})
    } else {
        load(root, &db)?
    };
    if let Some(id) = active(&w) {
        let s = &mut w["projects"][id];
        if s["state"] == "Starting" && num(&s["start_at"]) + 10000 > millis() {
            return Err("BUSY".into());
        }
        s["state"] = json!("Interrupted");
        let start = Instant::now();
        save(root, &db, &w)?;
        profile::stage("first_control_checkpoint", start);
    }
    // We hold the writer lock and have already persisted any interruption.
    // A stale ready marker must not outlive this observation or be mistaken
    // for the next reservation. A marker is never the ownership fence.
    if root
        .join("ready")
        .symlink_metadata()
        .is_ok_and(|m| m.is_file())
    {
        fs::remove_file(root.join("ready")).map_err(ioerr)?;
    }
    // This load is private to the request and discarded on any failure.
    let r = execute_prepared(
        root,
        &db,
        &mut w,
        actor,
        q,
        None,
        None,
        Some(&mut Value::Null),
    )?;
    if let Some(id) = active(&w) {
        let s = &w["projects"][&id];
        if s["state"] == "Starting" {
            let token = st(&s["token"]).to_owned();
            let foreground = s["launch"] == "foreground";
            let (generation, run, mode) =
                (s["generation"].clone(), s["run"].clone(), s["mode"].clone());
            // Starting was committed with Immediate durability. Transfer the
            // exact local state under the same file identity and writer lock.
            // Validate the one-use token and commit consumption before ready
            // through the common worker path. External bindings still reopen.
            if foreground
                && large_team(&w)
                && local_only(&w)
                && let Some(owner) = held.take()
            {
                return worker_locked(root, &token, owner, db, w).map(|()| r);
            }
            drop(held);
            let release = large_team(&w);
            drop(w);
            drop(db);
            if release {
                reclaim_pages();
            }
            drop(guard);
            if foreground {
                worker(root, &token, false)?
            } else {
                let mut launch = Command::new(std::env::current_exe().map_err(ioerr)?);
                launch.env_clear();
                platform::background(&mut launch);
                if wait::poll_only() {
                    launch.env("BOTCORE_INBOX_POLL_ONLY", "1");
                }
                let mut child = launch
                    .env("BOTCORE_HOME", root)
                    .arg("--worker")
                    .arg(token)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(ioerr)?;
                let until = Instant::now() + Duration::from_secs(10);
                let mut observed = false;
                while Instant::now() < until {
                    if let Ok(b) = read(&root.join("ready"), 4096) {
                        if let Ok(v) = registry::parse(&b) {
                            if v["run"] == run
                                && v["generation"] == generation
                                && v["pid"] == child.id()
                                && v["project"] == id
                            {
                                observed = true;
                                break;
                            }
                        }
                    }
                    if let Some(exit) = child.try_wait().map_err(ioerr)? {
                        if exit.success() && mode == "once" {
                            let ended = owner_database().open(&p).map_err(ioerr)?;
                            let after = load(root, &ended)?;
                            let done = &after["projects"][&id];
                            observed = done["generation"] == generation
                                && done["state"] == "Stopped"
                                && done["checkpoint"].is_string();
                        }
                        break;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                if !observed {
                    return Err("ACK_UNKNOWN".into());
                }
            }
        }
    }
    Ok(r)
}
fn send(root: &Path, actor: &str, q: &Value) -> R {
    let start = Instant::now();
    // Enqueuing and finishing are different deadlines. The worker still
    // refuses a request more than five seconds old. An admitted explanation
    // may need to verify an entire historical prefix. Never replay a command.
    let reply_limit = if q["op"] == "decision.explain" {
        Duration::from_secs(30)
    } else {
        Duration::from_secs(5)
    };
    let control = matches!(
        st(&q["op"]),
        "run.stop"
            | "run.pause"
            | "run.status"
            | "health.get"
            | "run.resume"
            | "access.revoke"
            | "output.reconcile"
            | "source.reconcile"
            | "job.cancel"
            | "receipt.get"
    );
    let name = if control {
        format!("c-{}", uid())
    } else {
        uid()
    };
    let reply = root.join("replies").join(&name);
    let ready = registry::parse(&read(&root.join("ready"), 4096).map_err(|_| "BUSY")?)?;
    let msg = json!({"actor":actor,"request":q,"digest":digest(q),"generation":ready["generation"],"worker_project":ready["project"],"worker_run":ready["run"],"expires":millis()+5000});
    enqueue(
        &root.join("requests"),
        &name,
        msg.to_string().as_bytes(),
        control,
    )?;
    loop {
        if let Ok(b) = read(&reply, registry::LIMIT + 4096) {
            let _ = fs::remove_file(&reply);
            let r: Value = serde_json::from_slice(&b).map_err(ioerr)?;
            if r["digest"] != msg["digest"] {
                return Err("INTEGRITY".into());
            }
            return Ok(r["response"].clone());
        }
        if start.elapsed() >= reply_limit {
            break;
        }
        thread::sleep(Duration::from_millis(8));
    }
    Err("ACK_UNKNOWN".into())
}
// The short-lived directory lock serializes competing producers only.
// The consumer does not acquire this lock or wait for a producer to reply.
// Prefix ordering gives the dedicated 32 control slots priority.
fn enqueue(dir: &Path, name: &str, bytes: &[u8], control: bool) -> R<()> {
    publish_gated(
        &dir.join(name),
        bytes,
        false,
        Some(mail_stage(dir)?),
        || queue_slot(dir, bytes.len(), control),
    )
}

fn publish_reply(root: &Path, name: &str, bytes: &[u8]) -> R<()> {
    let dir = root.join("replies");
    publish_gated(
        &dir.join(name),
        bytes,
        true,
        Some(mail_stage(&dir)?),
        || Ok(()),
    )
}

fn queue_slot(dir: &Path, bytes: usize, control: bool) -> R<LockFile> {
    let guard = LockFile(platform::folder_lock(dir).map_err(ioerr)?);
    let end = Instant::now() + Duration::from_millis(200);
    loop {
        match guard.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < end => {
                thread::sleep(Duration::from_millis(1))
            }
            Err(std::fs::TryLockError::WouldBlock) => return Err("BUSY".into()),
            Err(_) => return Err("STORE_UNAVAILABLE".into()),
        }
    }
    let mut count = 0;
    let mut size = bytes as u64;
    for file in fs::read_dir(dir).map_err(ioerr)? {
        let file = file.map_err(ioerr)?;
        let key = file.file_name();
        let key = key.to_string_lossy();
        if key.starts_with('.') || control != key.starts_with("c-") {
            continue;
        }
        match file.metadata() {
            Ok(m) => {
                size = size.saturating_add(m.len());
                count += 1;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(ioerr(e)),
        }
    }
    if count >= if control { 32 } else { 96 } || (!control && size > data::space::MEMORY) {
        return Err("QUOTA".into());
    }
    Ok(guard)
}
// The parent directory is a separate inode from both writer.lock and
// the short queue_slot lock. Lease holders can still stage concurrently.
// Old releases do not participate. Never sweep legacy or unrecognised names.
fn check_lane(dir: &Path) -> R<()> {
    if !dir.symlink_metadata().map_err(ioerr)?.is_dir() {
        return Err("STORE_UNAVAILABLE".into());
    }
    Ok(())
}
fn mail_stage(dir: &Path) -> R<LockFile> {
    check_lane(dir)?;
    let guard =
        LockFile(platform::folder_lock(dir.parent().ok_or("BINDING_REQUIRED")?).map_err(ioerr)?);
    let until = Instant::now() + Duration::from_millis(200);
    loop {
        match guard.try_lock_shared() {
            Ok(()) => return Ok(guard),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => {
                thread::sleep(Duration::from_millis(1))
            }
            Err(std::fs::TryLockError::WouldBlock) => return Err("BUSY".into()),
            Err(_) => return Err("STORE_UNAVAILABLE".into()),
        }
    }
}
fn stage_name(name: &str) -> bool {
    let Some(base) = name
        .strip_prefix(".mbx-r")
        .and_then(|x| x.strip_suffix(".part"))
    else {
        return false;
    };
    let mut parts = base.split('-');
    let valid = |p: &str| {
        !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u64>().is_ok()
    };
    (0..3).all(|_| parts.next().is_some_and(valid)) && parts.next().is_none()
}
fn retire_abandoned(root: &Path) {
    for lane in ["requests", "replies"] {
        let _ = scan_names(&root.join(lane), Scan::Cleanup);
    }
}
#[derive(PartialEq, Eq, Clone, Copy)]
enum Scan {
    Files,
    Mail,
    Cleanup,
}
fn names(dir: &Path) -> R<Vec<String>> {
    scan_names(dir, Scan::Files)
}
// Only pin the directory when there is a possible abandoned stage. On
// Linux unlink through that handle so a later lane rename cannot redirect
// cleanup. If the handle path is unavailable, leave the file alone.
fn sweep_lane(dir: &Path) -> Option<(LockFile, Option<File>, PathBuf)> {
    let lease = LockFile(platform::folder_lock(dir.parent()?).ok()?);
    lease.try_lock().ok()?;
    #[cfg(target_os = "linux")]
    let (lane, path) = {
        use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};
        let lane = OpenOptions::new()
            .read(true)
            .custom_flags(0x10000 | 0x20000) // O_DIRECTORY | O_NOFOLLOW
            .open(dir)
            .ok()?;
        let path = PathBuf::from(format!("/proc/self/fd/{}", lane.as_raw_fd()));
        (Some(lane), path)
    };
    #[cfg(not(target_os = "linux"))]
    let (lane, path) = {
        check_lane(dir).ok()?;
        // Windows can't open a folder as a file, and has nothing to sync.
        let lane = if cfg!(windows) {
            None
        } else {
            Some(File::open(dir).ok()?)
        };
        (lane, dir.to_owned())
    };
    Some((lease, lane, path))
}
fn scan_names(dir: &Path, scan: Scan) -> R<Vec<String>> {
    if scan != Scan::Files {
        check_lane(dir)?;
    }
    let mut removed = false;
    let mut swept = false;
    let mut sweep = None;
    let mut v = vec![];
    for f in fs::read_dir(dir).map_err(ioerr)? {
        let f = f.map_err(ioerr)?;
        let name = f.file_name().to_string_lossy().into_owned();
        if scan != Scan::Files && stage_name(&name) {
            if !swept {
                swept = true;
                sweep = sweep_lane(dir);
            }
            if let Some((_, _, path)) = &sweep {
                let stage = path.join(&name);
                if stage.symlink_metadata().is_ok_and(|m| m.is_file())
                    && fs::remove_file(stage).is_ok()
                {
                    removed = true;
                }
            }
        }
        if scan != Scan::Cleanup && !name.starts_with('.') {
            v.push(name)
        }
        if v.len() > 100000 {
            return Err("QUOTA".into());
        }
    }
    if let Some((lease, lane, _)) = sweep {
        drop(lease);
        if let Some(lane) = lane.filter(|_| removed) {
            lane.sync_all().map_err(ioerr)?;
        }
    }
    v.sort();
    Ok(v)
}
// Freeze sealed names and their bytes in the durable start reservation,
// before any ready signal. Recovery must never widen this input set.
pub(super) fn once_inputs(dir: &Path, s: &Value) -> R {
    // Unlike a continuous run, a one-shot team can only drain after
    // accepting all its inputs. Refuse oversize inventories before launch.
    let team = s["draft"]["template"] == team::TEMPLATE;
    if team && s["pending"].as_object().is_some_and(|p| !p.is_empty()) {
        return Err("BUSY".into());
    }
    let inbox = dir.join("inbox");
    let mut inventory = json!({});
    let mut total = 0_usize;
    for name in names(&inbox)?.into_iter().filter(|n| n.ends_with(".json")) {
        let bytes = read(&inbox.join(&name), 262144)?;
        if team {
            // Account for normalization and a missing "corrects":null.
            let normalized = registry::parse(&bytes).map_or(0, |x| x.to_string().len() + 16);
            total += normalized.max(bytes.len());
            if inventory.as_object().unwrap().len() >= data::space::MAX_WAIT
                || total as u64 + 262144 > data::space::MEMORY
            {
                return Err("QUOTA".into());
            }
        } else {
            total += bytes.len();
        }
        if total > 128 * 1024 * 1024 || inventory.as_object().unwrap().len() >= 10_000 {
            return Err("QUOTA".into());
        }
        inventory[name] = json!(hash(&bytes));
    }
    Ok(inventory)
}

// replay_of suppresses delivery, leaves inputs untouched and only appends
// run, intent, plan and receipt entries. Retain the old keys and mutable
// metadata. All other graph commands keep the full before-image.
struct ReplayUndo {
    keys: std::collections::BTreeMap<&'static str, std::collections::BTreeSet<String>>,
    metadata: Vec<u8>,
}

impl ReplayUndo {
    fn capture(team: &Value, args: &Value) -> R<Option<Self>> {
        let Some(next) = team["next"].as_u64().and_then(|n| n.checked_add(1)) else {
            return Ok(None);
        };
        let id = format!("tr-{next}");
        if !args["of"].is_string()
            || args.get("resume").is_some()
            || !team["inputs"].is_array()
            || team["runs"].get(&id).is_some()
            || team["intents"].get(&id).is_some()
        {
            return Ok(None);
        }
        let mut keys = std::collections::BTreeMap::new();
        for name in ["runs", "intents", "receipts", "plans", "effects"] {
            let Some(rows) = team[name].as_object() else {
                return Ok(None);
            };
            keys.insert(name, rows.keys().cloned().collect());
        }
        let mutable: std::collections::BTreeMap<_, _> = team
            .as_object()
            .ok_or("INTEGRITY")?
            .iter()
            .filter(|(k, _)| k.as_str() != "inputs" && !keys.contains_key(k.as_str()))
            .collect();
        Ok(Some(Self {
            keys,
            metadata: serde_json::to_vec(&mutable).map_err(ioerr)?,
        }))
    }

    fn restore(self, team: &mut Value) {
        let mut before: Value =
            serde_json::from_slice(&self.metadata).expect("internal replay metadata");
        before["inputs"] = team["inputs"].take();
        for (name, keys) in self.keys {
            let mut rows = team[name].take();
            rows.as_object_mut()
                .expect("append-only team entries")
                .retain(|id, _| keys.contains(id));
            before[name] = rows;
        }
        *team = before;
    }
}

// Control commands never modify the graph, its admitted evidence or
// the ledger. Move those exact values through the transaction instead of
// cloning them twice. On any error the lent values are reattached to
// the untouched pre-command metadata, even if save itself failed.
fn transact(
    root: &Path,
    db: &Database,
    w: &mut Value,
    actor: &str,
    q: &Value,
    index: &history::Index,
) -> R {
    let id = st(&q["project"]);
    let control = matches!(
        st(&q["op"]),
        "run.stop"
            | "run.pause"
            | "run.resume"
            | "access.revoke"
            | "plan.create"
            | "run.start"
            | "run.recover"
    );
    // Workspace-level revocation need not copy any project.
    let revoke = q["op"] == "access.revoke" && id.is_empty();
    let graph = q["op"] == "team.run" && !id.is_empty();
    let lean = (control || graph) && large_team(w);
    if lean && revoke {
        let projects = w["projects"].take();
        let mut work = w.clone();
        work["projects"] = projects;
        let result = execute_prepared(
            root,
            db,
            &mut work,
            actor,
            q,
            Some(index),
            None,
            Some(&mut Value::Null),
        );
        if result.is_ok() {
            *w = work;
        } else {
            w["projects"] = work["projects"].take();
        }
        return result;
    }
    let lean = lean && !id.is_empty() && w["projects"][id].is_object();
    // Team placement only appends immutable ledger revisions. A duplicate
    // is reused and a conflict goes to a separate quarantine. Record the
    // exact key set, not a second body for every past revision. The graph
    // itself can change existing state, so retain its full before-image.
    let mut ledger_keys = None;
    let mut prior_team = None;
    let mut replay_undo = None;
    if lean && graph {
        let state = &w["projects"][id];
        if let Some(book) = state.get("ledger") {
            ledger_keys = Some(
                book.as_object()
                    .ok_or("INTEGRITY")?
                    .keys()
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>(),
            );
        }
        if let Some(team) = state.get("team") {
            if !strict::depth_ok(team, 120) {
                return Err("INTEGRITY".into());
            }
            replay_undo = ReplayUndo::capture(team, &q["args"])?;
            if replay_undo.is_none() {
                prior_team = Some(serde_json::to_vec(team).map_err(ioerr)?);
            }
        }
    }
    let fields = ["ledger", "records", "team"];
    let mut work = if lean {
        let s = &mut w["projects"][id];
        let moved = fields.map(|key| s.get_mut(key).map(Value::take));
        let mut copy = w.clone();
        for (key, value) in fields.into_iter().zip(moved) {
            if let Some(v) = value {
                copy["projects"][id][key] = v;
            }
        }
        copy
    } else {
        w.clone()
    };
    let mut slot = Value::Null;
    let result = execute_prepared(
        root,
        db,
        &mut work,
        actor,
        q,
        Some(index),
        None,
        Some(&mut slot),
    );
    if result.is_ok() {
        *w = work;
    } else if lean {
        let back = if slot.is_object() {
            &mut slot
        } else {
            &mut work["projects"][id]
        };
        for key in fields {
            if w["projects"][id].get(key).is_some() {
                w["projects"][id][key] = back[key].take();
            }
        }
        if let Some(keys) = ledger_keys {
            w["projects"][id]["ledger"]
                .as_object_mut()
                .expect("append-only ledger")
                .retain(|k, _| keys.contains(k));
        }
        if let Some(undo) = replay_undo {
            undo.restore(&mut w["projects"][id]["team"]);
        }
        if let Some(bytes) = prior_team {
            let target = &mut w["projects"][id]["team"];
            *target = Value::Null;
            *target = serde_json::from_slice(&bytes).expect("bounded internal checkpoint");
        }
    }
    result
}

fn mailbox(
    root: &Path,
    db: &Database,
    w: &mut Value,
    g: u64,
    schedule: &mut wait::Schedule,
    index: &history::Index,
    owner: &ownership::Owner<'_>,
    answers: &mut answers::Slot,
    controls_only: bool,
) -> R<bool> {
    let start = Instant::now();
    schedule.passes += 1;
    let mut queued = scan_names(&root.join("requests"), Scan::Mail)?.into_iter();
    for n in queued.by_ref().take(32) {
        if controls_only && !n.starts_with("c-") {
            break;
        }
        if !valid(&n) {
            continue;
        }
        owner.check()?;
        let p = root.join("requests").join(&n);
        if let Ok(msg) = read(&p, registry::LIMIT + 4096)
            .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(ioerr))
        {
            let q = &msg["request"];
            // During a graph the writer may inspect its durable cut or
            // interrupt it. Leave other operations in their original order.
            if controls_only
                && !matches!(
                    st(&q["op"]),
                    "health.get"
                        | "run.status"
                        | "run.pause"
                        | "run.stop"
                        | "receipt.get"
                        | "access.revoke"
                )
            {
                continue;
            }
            schedule.requests += 1;
            let res = (|| {
                if msg["generation"] != g
                    || !owner.matches(&msg)
                    || num(&msg["expires"]) < millis()
                    || digest(q) != msg["digest"]
                {
                    return Err("DEADLINE".into());
                }
                registry::envelope(st(&q["op"]), q)?;
                if answers::needs_reader(w, &msg) {
                    answers.begin(root, w, &msg, &n, index)?;
                    return Ok(None);
                }
                if matches!(
                    st(&q["op"]),
                    "run.status"
                        | "health.get"
                        | "decision.explain"
                        | "project.open"
                        | "receipt.get"
                ) || paging::supports(st(&q["op"]))
                {
                    return execute(root, db, w, st(&msg["actor"]), q).map(Some);
                }
                transact(root, db, w, st(&msg["actor"]), q, index).map(Some)
            })();
            if let Some(mut r) = res.unwrap_or_else(|e: String| Some(reject(q, &e))) {
                if r["status"] == "ok" {
                    schedule.describe(q, &mut r);
                    if q["op"] == "run.resume" {
                        schedule.rescan();
                    }
                }
                owner.check()?;
                publish_reply(
                    root,
                    &n,
                    json!({"digest":msg["digest"],"response":r})
                        .to_string()
                        .as_bytes(),
                )?;
            }
        }
        fs::remove_file(&p).map_err(ioerr)?;
        if start.elapsed().as_millis() >= 50 {
            break;
        }
    }
    Ok(queued.len() > 0)
}
fn tick(s: &mut Value, op: &str, detail: Value) {
    s["actor"] = s["worker_grant"].clone();
    let t = json!({"trace_id":uid(),"seq":s["seq"],"correlation":s["run"],"op":op,"actor":s["actor"],"writes":detail,"time":now(),"final_call":"AGENT"});
    append(s, op, &t)
}
// Keep the sealed producer backlog outside the worker's payload buffer. Only
// the admitted prefix can reach capture. A held prefix drains in bounded waves.
fn payload_cut(dir: &Path, files: &[String], delayed: bool) -> (usize, u64) {
    let ceiling = if delayed {
        data::space::PAYLOAD * 3 / 4
    } else {
        data::space::PAYLOAD
    };
    if (files.len() as u64) * 262144 < ceiling {
        return (files.len(), 0);
    }
    let mut used = 0;
    for (i, name) in files.iter().enumerate() {
        let size = dir
            .join(name)
            .symlink_metadata()
            .map_or(262144, |m| m.len().min(262144));
        if used + size >= ceiling {
            return (i, used + size);
        }
        used += size;
    }
    (files.len(), used)
}

fn scan(
    dir: &Path,
    s: &mut Value,
    once: Option<&[String]>,
    batch: &mut windows::Window,
    index: &history::Index,
) -> R<bool> {
    let start = Instant::now();
    let inbox = dir.join("inbox");
    let root = dir
        .parent()
        .and_then(Path::parent)
        .ok_or("BINDING_REQUIRED")?;
    if !history::pages(s).is_empty() {
        index.ensure(root, s)?;
    }
    let mut changed = false;
    let mut count = 0;
    let entries = match once {
        Some(names) => names.to_vec(),
        None => names(&inbox)?,
    };
    let (mut old, mut fresh): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .filter(|n| n.ends_with(".json"))
        .partition(|n| s["captured"].get(n).is_some() || index.captured.contains_key(n));
    s["source_backlog"] = json!(fresh.len());
    if fresh.len() > data::space::RECORDS {
        s["admission"] = data::space::deferred(root, "QUOTA", Some(fresh.len()))?;
        return Err("QUOTA".into());
    }
    let (waiting, mut bytes) = match data::space::inbox(root, s, 0) {
        Ok(counts) => counts,
        Err(reason) if matches!(reason.as_str(), "QUOTA" | "LOW_DISK") => {
            s["admission"] = data::space::deferred(root, &reason, Some(fresh.len()))?;
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    let delayed = s["admission"]["reason"] == "PAYLOAD_QUOTA";
    if s["admission"]["deferred"] == true {
        if waiting >= data::space::MAX_WAIT * 3 / 4 || bytes >= data::space::MEMORY * 3 / 4 {
            return Ok(false);
        }
        s.as_object_mut().ok_or("INTEGRITY")?.remove("admission");
    }
    let (cut, staged) = payload_cut(&inbox, &fresh, delayed);
    if cut < fresh.len() {
        s["admission"] = data::space::deferred(root, "PAYLOAD_QUOTA", Some(fresh.len()))?;
        s["admission"]["held_at_source"] = json!(fresh.len() - cut);
        s["admission"]["observed_bytes_at_least"] = json!(staged);
        fresh.truncate(cut);
    }
    if !old.is_empty() {
        let rotation = num(&s["rescan"]) as usize % old.len();
        old.rotate_left(rotation);
        old.truncate(16);
        s["rescan"] = json!(rotation + old.len());
    }
    fresh.extend(old);
    for n in fresh {
        let Some(delivery) = n.strip_suffix(".json") else {
            continue;
        };
        // Leave excess sealed files at their source. Do not load a payload if
        // even one further maximum-size submission could exceed the buffer.
        if waiting + count >= data::space::MAX_WAIT || bytes + 262144 > data::space::MEMORY {
            break;
        }
        let b = read(&inbox.join(&n), 262144);
        bytes += b.as_ref().map(Vec::len).unwrap_or(0) as u64;
        let raw = b.as_ref().map(|v| hash(v)).unwrap_or_else(|e| e.clone());
        // A notification subset in continuous mode is not a frozen once run.
        if s["mode"] == "once" && s["once_inputs"][&n] != raw {
            return Err("IDENTITY_CONFLICT".into());
        }
        if let Some(previous) = index.captured.get(&n) {
            if *previous == raw {
                continue;
            }
            return Err("IDENTITY_CONFLICT".into());
        }
        if s["captured"].get(&n).is_some_and(|x| x["hash"] == raw) {
            continue;
        }
        if !s["captured"].get(&n).is_some() {
            s["source_backlog"] = json!(num(&s["source_backlog"]).saturating_sub(1));
        }
        s["seq"] = json!(num(&s["seq"]) + 1);
        let result = if s["captured"].get(&n).is_some() {
            Err("IDENTITY_CONFLICT".into())
        } else {
            b.and_then(|b| registry::parse(&b)).and_then(|x| {
                if s["draft"]["template"] == team::TEMPLATE {
                    team::worker::admit(s, delivery, x, &raw)
                        .map_err(|e| team::split(&e).0.to_string())
                } else {
                    capture_indexed(s, delivery, x, &raw, index)
                }
            })
        };
        let receipt = result.unwrap_or_else(|e| {
            let h = hash(n.as_bytes());
            s["dead"][&h] =
                json!({"reason":e,"id":h,"file":n,"status":"open","hash":raw,"seq":s["seq"]});
            review(s, &h, &e, &h);
            json!({"disposition":"quarantined","reason":e})
        });
        tick(s, "input.submit", receipt.clone());
        s["captured"][&n] = json!({"hash":raw,"receipt":receipt,"seq":s["seq"]});
        batch.files.push(n);
        changed = true;
        count += 1;
        if count == 128 || start.elapsed().as_millis() >= 50 {
            break;
        }
    }
    s["last_ok"] = json!(millis());
    s["scan_generation"] = s["generation"].clone();
    if changed {
        s["last_sync"] = s["last_ok"].clone();
        s["deferred_peak"] = json!(num(&s["deferred_peak"]).max(num(&s["source_backlog"])));
    }
    Ok(changed)
}
// Caller owns the exclusive worker lock. The reserved filename is the
// committed effect ID. Never remove an unknown or incompletely written file.
fn journal(dir: &Path, k: &str, bytes: &[u8]) -> R<()> {
    if k.len() != 64 || !k.bytes().all(|x| x.is_ascii_hexdigit()) {
        return Err("INTEGRITY".into());
    }
    let p = dir.join(format!("{k}.json"));
    let tmp = dir.join(format!(".bcj-{k}.part"));
    match File::create_new(&tmp) {
        Ok(mut f) => {
            f.write_all(bytes).map_err(ioerr)?;
            f.sync_all().map_err(ioerr)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if read(&tmp, bytes.len()).ok().as_deref() != Some(bytes) {
                return Err("STAGE_CONFLICT".into());
            }
            File::open(&tmp).and_then(|f| f.sync_all()).map_err(ioerr)?;
        }
        Err(e) => return Err(ioerr(e)),
    }
    if let Err(e) = fs::hard_link(&tmp, &p) {
        if e.kind() != std::io::ErrorKind::AlreadyExists || read(&p, bytes.len())? != bytes {
            return Err("INTEGRITY".into());
        }
    }
    fs::remove_file(tmp).map_err(ioerr)?;
    platform::sync_dir(dir).map_err(ioerr)
}
#[cfg(test)]
#[test]
fn staged_effect_reuses_only_the_verified_identity() {
    let dir = std::env::temp_dir().join(uid());
    fs::create_dir(&dir).unwrap();
    let payload = b"same evidence";
    let key = hash(b"test");
    let path = dir.join(format!(".bcj-{key}.part"));
    let unknown = dir.join(".owner.part");
    fs::write(&unknown, payload).unwrap();
    fs::write(&path, b"different").unwrap();
    assert_eq!(journal(&dir, &key, payload).unwrap_err(), "STAGE_CONFLICT");
    assert_eq!(fs::read(&path).unwrap(), b"different");
    fs::write(&path, payload).unwrap();
    journal(&dir, &key, payload).unwrap();
    assert!(!path.exists());
    fs::hard_link(dir.join(format!("{key}.json")), &path).unwrap();
    journal(&dir, &key, payload).unwrap();
    assert!(!path.exists());
    assert_eq!(fs::read(&unknown).unwrap(), payload);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    fs::remove_dir_all(dir).unwrap();
}
fn project_effects(dir: &Path, s: &mut Value) -> R<bool> {
    let mut done = vec![];
    for e in s["effects"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .filter(|e| e["state"] == "pending")
        .take(32)
    {
        let k = st(&e["key"]).to_owned();
        if !valid(&k) || e["sink"] != "journal" {
            return Err("INTEGRITY".into());
        }
        done.push(k);
    }
    for k in &done {
        let e = &s["effects"][k];
        let payload = &s["decisions"][st(&e["decision"])];
        if e["payload_digest"] != digest(payload) {
            return Err("INTEGRITY".into());
        }
        journal(&dir.join("journal"), k, payload.to_string().as_bytes())?;
        s["effects"][k]["state"] = json!("acknowledged");
        s["effects"][k]["acknowledged_at"] = json!(now());
        s["seq"] = json!(num(&s["seq"]) + 1);
        s["effects"][k]["ack_seq"] = s["seq"].clone();
        compact_ack(s, k)?;
        tick(s, "journal.ack", json!([k]));
    }
    Ok(!done.is_empty())
}
fn progress(root: &Path, db: &Database, w: &mut Value, id: &str) -> R<()> {
    let s = &w["projects"][id];
    let Some((j, job)) = s["jobs"]
        .as_object()
        .ok_or("INTEGRITY")?
        .iter()
        .find(|(_, job)| job["kind"] == "project.export" && job["state"] == "running")
    else {
        return Ok(());
    };
    let j = j.clone();
    let actor = st(&job["owner"]).to_owned();
    let step = if job["policy"] != w["policy"] {
        Err("STALE_REV".into())
    } else {
        allowed(w, &actor, "project.export", id)
            .and_then(|_| data::batch(root, s, &job["arguments"], num(&job["completed"])))
    };
    let s = &mut w["projects"][id];
    match step {
        Ok(step) => {
            for key in ["completed", "total", "state", "result", "checkpoint"] {
                s["jobs"][&j][key] = step[key].clone()
            }
        }
        Err(reason) => {
            s["jobs"][&j]["state"] = json!("held");
            s["jobs"][&j]["result"] = json!({"reason":reason});
        }
    }
    s["seq"] = json!(num(&s["seq"]) + 1);
    let item = &s["jobs"][&j];
    let detail = json!({"job":j,"owner":actor,"completed":item["completed"],"state":item["state"],"checkpoint":item["checkpoint"]});
    tick(s, "project.export.batch", detail);
    save(root, db, w)
}
// Node calls may take two seconds per attempt. Service control traffic
// independently of the DAG. Only this thread can checkpoint or deliver.
fn supervised<T: Send>(
    compute: impl FnOnce(&std::sync::atomic::AtomicBool) -> R<T> + Send,
    mut poll: impl FnMut() -> R<bool>,
) -> R<Option<T>> {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    };
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let (tx, rx) = mpsc::sync_channel(1);
        let flag = &cancel;
        scope.spawn(move || {
            let _ = tx.send(compute(flag));
        });
        loop {
            let completion = rx.recv_timeout(Duration::from_millis(20));
            // Check the fence even when completion raced a pause. A
            // cancelled result (including a late error) cannot replace it.
            match poll() {
                Ok(true) => {}
                other => {
                    cancel.store(true, Ordering::SeqCst);
                    return other.map(|_| None);
                }
            }
            match completion {
                Ok(result) => return result.map(Some),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("RUN_INTERRUPTED".into()),
            }
        }
    })
}

// Preserve each cut on disk before moving to the next. Never pass a
// storage or writer-fencing failure to an effect sink.
fn advance_team(
    root: &Path,
    db: &Database,
    w: &mut Value,
    id: &str,
    dir: &Path,
    owner: &ownership::Owner<'_>,
    schedule: &mut wait::Schedule,
    index: &history::Index,
    answers: &mut answers::Slot,
) -> R<bool> {
    let mut worked = false;
    // Reconcile a previous interrupted delivery before starting new work.
    for graph in [false, true, false] {
        owner.check()?;
        let s = &mut w["projects"][id];
        data::allowed(root, s, "input.submit")?;
        let step = if graph {
            if s["mode"] != "once" && s["pending"].as_object().is_some_and(|p| p.is_empty()) {
                continue;
            }
            let generation = num(&s["generation"]);
            let seq = num(&s["seq"]);
            let policy = num(&w["policy"]);
            let mut staged = team::worker::snapshot(&w["projects"][id]);
            let outcome = supervised(
                |cancel| team::worker::compute(root, &mut staged, cancel),
                || {
                    mailbox(
                        root, db, w, generation, schedule, index, owner, answers, true,
                    )?;
                    owner.check()?;
                    let current = &w["projects"][id];
                    Ok(current["state"] == "Running"
                        && num(&current["seq"]) == seq
                        && num(&current["generation"]) == generation
                        && num(&w["policy"]) == policy)
                },
            )?;
            let Some(batch) = outcome else {
                return Ok(true);
            };
            if let Some(batch) = batch {
                let s = &mut w["projects"][id];
                data::allowed(root, s, "input.submit")?;
                Some(batch.commit(root, s)?)
            } else {
                None
            }
        } else {
            team::worker::acknowledge(dir, s)?
        };
        if let Some(detail) = step {
            let s = &mut w["projects"][id];
            s["seq"] = json!(num(&s["seq"]) + 1);
            tick(s, if graph { "team.run" } else { "team.ack" }, detail);
            owner.check()?;
            save(root, db, w)?;
            worked = true;
        }
    }
    Ok(worked)
}

fn local_only(w: &Value) -> bool {
    w["projects"].as_object().is_some_and(|ps| {
        ps.values().all(|p| {
            p["storage"]["profile"] != "postgres"
                && p["storage"]["active"]
                    .as_str()
                    .is_none_or(|binding| binding == "local")
        })
    })
}

pub fn worker(root: &Path, token: &str, detach: bool) -> R<()> {
    if detach && !platform::leave_terminal() {
        return Err("DETACH_FAILED".into());
    }
    let guard = lock(root)?;
    // A competing inspection can acquire the writer lock between reservation
    // and launch. Wait briefly, then verify the one-use token under the lock.
    // There is no second lock held during this wait.
    let until = Instant::now() + Duration::from_secs(4);
    loop {
        match guard.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => {
                thread::sleep(Duration::from_millis(5))
            }
            Err(std::fs::TryLockError::WouldBlock) => return Err("BUSY".into()),
            Err(std::fs::TryLockError::Error(_)) => return Err("STORE_UNAVAILABLE".into()),
        }
    }
    let owner = ownership::Owner::bind(root, &guard)?;
    let db = owner_database()
        .open(root.join("owner.redb"))
        .map_err(ioerr)?;
    let w = load(root, &db)?;
    worker_locked(root, token, owner, db, w)
}

fn worker_locked(
    root: &Path,
    token: &str,
    mut owner: ownership::Owner<'_>,
    db: Database,
    mut w: Value,
) -> R<()> {
    owner.check()?;
    let id = active(&w).ok_or("NOT_FOUND")?;
    let s = &mut w["projects"][&id];
    if s["state"] != "Starting" || s["token"] != token {
        return Err("FORBIDDEN".into());
    }
    let build = Instant::now();
    let mut index = history::Index::default();
    index.sync(root, s)?;
    profile::stage("index_build", build);
    s["token"] = Value::Null;
    s["state"] = s["desired"].clone();
    let g = num(&s["generation"]);
    let ready = json!({"project":id,"generation":g,"run":s["run"],"pid":std::process::id()});
    let mut schedule = wait::Schedule::new(root);
    let dir = root.join("projects").join(&id);
    schedule.bind(&dir, &id, g, s["mode"] == "once");
    let once = if s["mode"] == "once" {
        let frozen = s["once_inputs"].as_object().ok_or("REVIEW_REQUIRED")?;
        Some(frozen.keys().cloned().collect::<Vec<_>>())
    } else {
        None
    };
    owner.check()?;
    save(root, &db, &w)?;
    owner.identify(g, &id, st(&ready["run"]));
    publish(&root.join("ready"), ready.to_string().as_bytes(), true)?;
    let mut scan_at = Instant::now();
    let mut beat = Instant::now();
    let mut reads = answers::Slot::default();
    loop {
        owner.check()?;
        reads.finish(root, &mut w, &index, false, Some(&db))?;
        let mut busy = mailbox(
            root,
            &db,
            &mut w,
            g,
            &mut schedule,
            &index,
            &owner,
            &mut reads,
            false,
        )?;
        owner.check()?;
        busy |= reads.active();
        let s = &mut w["projects"][&id];
        if s["state"] == "Stopped" {
            let _ = fs::remove_file(root.join("ready"));
            break;
        }
        // Only the worker's own count hold can clear this way. A pause, a
        // revocation, a failed delivery or other integrity hold is never lifted.
        if s["state"] == "Held"
            && s["desired"] == "Running"
            && s["holds"] == json!(["QUOTA"])
            && s["admission"]["reason"] == "QUOTA"
            && s["revoked"] != true
            && once.is_none()
            && scan_at <= Instant::now()
        {
            scan_at = Instant::now() + Duration::from_secs(1);
            if let Ok(entries) = names(&dir.join("inbox")) {
                let unseen = entries
                    .into_iter()
                    .filter(|name| {
                        name.ends_with(".json")
                            && s["captured"].get(name).is_none()
                            && !index.captured.contains_key(name)
                    })
                    .collect::<Vec<_>>();
                if unseen.len() < data::space::RECORDS * 3 / 4
                    && payload_cut(&dir.join("inbox"), &unseen, true).0 == unseen.len()
                    && data::allowed(root, s, "input.submit").is_ok()
                    && data::space::inbox(root, s, 0).is_ok()
                {
                    s["state"] = json!("Running");
                    s["holds"] = json!([]);
                    scan_at = Instant::now();
                }
            }
        }
        if s["state"] == "Running"
            && let Err(e) = data::allowed(root, s, "input.submit")
        {
            s["state"] = json!("Held");
            s["holds"] = json!([e]);
            save(root, &db, &w)?;
            continue;
        }
        if s["state"] == "Running" {
            let mut captured = None;
            let full = scan_at <= Instant::now() || schedule.full_due();
            let hints = if full { None } else { schedule.hints() };
            // Hints describe a subset. Never use one to infer that an
            // earlier admission limit, backlog or deferral has cleared.
            let full = full
                || (hints.is_some()
                    && (s["admission"]["deferred"] == true || num(&s["source_backlog"]) != 0));
            let hints = if full { None } else { hints };
            if full {
                scan_at = Instant::now()
                    + Duration::from_millis(num(&s["draft"]["source"]["poll_ms"]).max(250));
            }
            if full || hints.is_some() {
                let mut batch = windows::Window::begin(s);
                let start = Instant::now();
                let scan_us = micros();
                let snapshot = (!full).then(|| {
                    [
                        "last_ok",
                        "last_sync",
                        "source_backlog",
                        "scan_generation",
                        "rescan",
                    ]
                    .map(|name| (name, s[name].clone()))
                });
                if full {
                    schedule.scan(start);
                }
                // Reuse the exact sealed file path. A hint never supplies
                // bytes or a timestamp. Ignore names withdrawn before scan.
                let admitted = schedule.check(&dir).and_then(|_| {
                    let mut hints = hints;
                    if let Some(v) = &mut hints {
                        v.retain(|n| {
                            !dir.join("inbox")
                                .join(n)
                                .symlink_metadata()
                                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                        });
                    }
                    scan(
                        &dir,
                        s,
                        once.as_deref().or(hints.as_deref()),
                        &mut batch,
                        &index,
                    )
                });
                if let Some(snapshot) = snapshot {
                    // A hint is never a census. Preserve the previous census,
                    // including the cursor used to recheck historical names.
                    if num(&s["source_backlog"]) > 0 || s["admission"]["deferred"] == true {
                        schedule.rescan();
                    }
                    for (name, prior) in snapshot {
                        s[name] = prior;
                    }
                }
                match admitted {
                    Ok(true) => {
                        owner.check()?;
                        if w["projects"][&id]["draft"]["template"] == team::TEMPLATE {
                            // The watch/1 incremental patch only covers legacy rows.
                            save(root, &db, &w)?;
                        } else {
                            batch.commit(root, &db, &w, &id)?;
                        }
                        schedule.captured(start, scan_us);
                        captured = Some(start);
                    }
                    Ok(false) => {}
                    Err(e) => {
                        s["state"] = json!("Held");
                        s["holds"] = json!([e]);
                        save(root, &db, &w)?;
                        continue;
                    }
                }
                if full {
                    schedule.full_complete();
                }
            }
            let s = &mut w["projects"][&id];
            if s["draft"]["template"] == team::TEMPLATE {
                owner.check()?;
                match advance_team(
                    root,
                    &db,
                    &mut w,
                    &id,
                    &dir,
                    &owner,
                    &mut schedule,
                    &index,
                    &mut reads,
                ) {
                    Ok(worked) => busy |= worked,
                    Err(e) => {
                        owner.check()?;
                        let s = &mut w["projects"][&id];
                        s["state"] = json!("Held");
                        s["holds"] = json!([team::split(&e).0]);
                        save(root, &db, &w)?;
                        continue;
                    }
                }
                if w["projects"][&id]["state"] != "Running" {
                    continue;
                }
            } else if !s["pending"].as_object().unwrap().is_empty() {
                let batch = windows::Window::begin(s);
                let mut ms = s["pending"]
                    .as_object()
                    .unwrap()
                    .values()
                    .map(num)
                    .collect::<Vec<_>>();
                ms.sort();
                ms.dedup();
                for m in ms {
                    s["seq"] = json!(num(&s["seq"]) + 1);
                    let r = decide(s, m)?;
                    tick(s, "decision", r)
                }
                owner.check()?;
                s["pending"] = json!({});
                batch.commit(root, &db, &w, &id)?;
            }
            let s = &mut w["projects"][&id];
            if let Some(start) = captured {
                schedule.stage("decision_elapsed_us", start);
                // Conservative start includes enumeration and file admission.
                // End is the return from the Immediate decision transaction.
                if s["clock"] == "utc" {
                    s["capture_commit_us"] = json!(start.elapsed().as_micros() as u64);
                }
            }
            let batch = windows::Window::begin(s);
            owner.check()?;
            match project_effects(&dir, s) {
                Ok(true) => {
                    if let Some(start) = captured {
                        schedule.stage("journal_sync_elapsed_us", start);
                    }
                    batch.commit(root, &db, &w, &id)?;
                    if let Some(start) = captured {
                        schedule.stage("ack_commit_elapsed_us", start);
                    }
                    history::checkpoint(root, &db, &mut w, &id)?;
                    index.sync(root, &w["projects"][&id])?;
                    busy = true;
                }
                Ok(false) => {}
                Err(e) => {
                    s["state"] = json!("Held");
                    s["holds"] = json!([e]);
                    save(root, &db, &w)?;
                }
            }
            // A hold describes an outstanding condition, not a permanent
            // label. Clear old worker errors only after a successful pass in
            // this generation. A rights hold or new projection error wins.
            let current = &mut w["projects"][&id];
            if current["state"] == "Running"
                && current["scan_generation"] == current["generation"]
                && current["admission"]["deferred"] != true
                && current["holds"].as_array().is_some_and(|h| !h.is_empty())
            {
                current["holds"] = json!([]);
                save(root, &db, &w)?;
            }
            if num(&w["projects"][&id]["source_backlog"]) > 0
                && w["projects"][&id]["admission"]["deferred"] != true
            {
                scan_at = Instant::now();
            }
            if once.is_some()
                && w["projects"][&id]["state"] == "Running"
                && w["projects"][&id]["scan_generation"] == g
                && w["projects"][&id]["admission"]["deferred"] != true
                && w["projects"][&id]["source_backlog"] == 0
                && (w["projects"][&id]["draft"]["template"] != team::TEMPLATE
                    || w["projects"][&id]["worker"]["completed"].is_string())
                && !w["projects"][&id]["effects"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|e| e["state"] == "pending")
            {
                let end = &mut w["projects"][&id];
                end["checkpoint"] = json!(uid());
                end["completed_once"] = json!(g);
                end["once_inputs"] = Value::Null;
                end["last_sync"] = end["last_ok"].clone();
                end["seq"] = json!(num(&end["seq"]) + 1);
                tick(
                    end,
                    "run.complete",
                    json!({"checkpoint":end["checkpoint"],"mode":"once"}),
                );
                w["projects"][&id]["state"] = json!("Stopped");
                w["projects"][&id]["desired"] = json!("Stopped");
                save(root, &db, &w)?;
                fs::remove_file(root.join("ready")).map_err(ioerr)?;
                platform::sync_dir(root).map_err(ioerr)?;
                break;
            }
        }
        let running = w["projects"][&id]["state"] == "Running";
        if running {
            progress(root, &db, &mut w, &id)?;
            busy |= w["projects"][&id]["jobs"]
                .as_object()
                .into_iter()
                .flatten()
                .any(|(_, job)| job["kind"] == "project.export" && job["state"] == "running");
        }
        if beat <= Instant::now() {
            for n in scan_names(&root.join("replies"), Scan::Mail)?
                .into_iter()
                .take(256)
            {
                let p = root.join("replies").join(n);
                if p.symlink_metadata().is_ok_and(|m| {
                    m.is_file()
                        && m.modified()
                            .ok()
                            .and_then(|t| t.elapsed().ok())
                            .is_some_and(|e| e.as_secs() > 600)
                }) {
                    let _ = fs::remove_file(p);
                }
            }
            beat = Instant::now() + Duration::from_secs(15);
            let mut h = ready.clone();
            schedule.heartbeats += 1;
            h["activity"] = schedule.metrics();
            h["time"] = json!(now());
            h["seq"] = w["projects"][&id]["seq"].clone();
            publish(&root.join("ready"), h.to_string().as_bytes(), true)?;
        }
        schedule.wait(running.then_some(scan_at), beat, busy);
    }
    let _ = reads.finish(root, &mut w, &index, true, Some(&db));
    // Activity is informational. A completed stop remains authoritative even
    // if the diagnostic file cannot be persisted.
    let mut final_activity = ready;
    final_activity["activity"] = schedule.metrics();
    let _ = publish(
        &root.join("last-activity"),
        final_activity.to_string().as_bytes(),
        true,
    );
    Ok(())
}

#[cfg(test)]
mod volume;

#[test]
fn post_stop_readers_share_the_final_checkpoint_without_a_worker() {
    let root = std::env::temp_dir().join(uid());
    fs::create_dir(&root).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let mut s = project("P", json!({"template":"two-events/1"}));
    s["checkpoint"] = json!("final-stop");
    let db = Database::create(root.join("owner.redb")).unwrap();
    save(
        &root,
        &db,
        &json!({"projects":{"P":s},"policy":1,"grants":{},"receipts":{}}),
    )
    .unwrap();
    drop(db);
    let observer = lock(&root).unwrap();
    observer.try_lock().unwrap();
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        drop(observer);
    });
    let reply = Core::owner(&root).call(
        "health.get",
        json!({"api":1,"request_id":"after-stop","op":"health.get","project":"P","args":{}}),
    );
    release.join().unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(reply["result"]["checkpoint"], "final-stop", "{reply}");
    assert_eq!(reply["result"]["state"], "Stopped");
}

#[test]
fn admitted_history_read_can_finish_after_the_queue_deadline() {
    // Exercise the real request/reply transport with a delayed local reader.
    // An unclaimed request must still expire on the five-second queue budget.
    let root = std::env::temp_dir().join(uid());
    fs::create_dir(&root).unwrap();
    for p in ["requests", "replies"] {
        fs::create_dir(root.join(p)).unwrap();
    }
    fs::write(root.join("ready"), br#"{"generation":3}"#).unwrap();
    let q = json!({"op":"decision.explain","project":"P","api":1,"request_id":"archive-1",
                 "args":{"decision":"d-43200","view":{"minute":43200}}});
    let worker = root.clone();
    let start = millis();
    let handle = thread::spawn(move || {
        let limit = Instant::now() + Duration::from_secs(3);
        let (path, request) = loop {
            assert!(Instant::now() < limit);
            if let Some(n) = names(&worker.join("requests"))
                .unwrap()
                .into_iter()
                .find(|n| valid(n))
            {
                let path = worker.join("requests").join(n);
                let msg: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                break (path, msg);
            }
            thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(request["generation"], 3);
        assert!(num(&request["expires"]) <= start + 5500);
        assert_eq!(request["digest"], digest(&request["request"]));
        thread::sleep(Duration::from_millis(5150));
        let result = json!({"digest":request["digest"],"response":{"minute":43200}});
        publish(
            &worker.join("replies").join(path.file_name().unwrap()),
            result.to_string().as_bytes(),
            true,
        )
        .unwrap();
        fs::remove_file(path).unwrap();
    });
    let reply = send(&root, "owner", &q);
    handle.join().unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(reply.unwrap()["minute"], 43200);
}

#[cfg(test)]
mod intake_quota {
    use super::*;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(uid());
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn generic_directories_never_take_mailbox_leases_or_sweep() {
        let temp = Temp::new();
        for name in ["requests", "replies"] {
            let dir = temp.0.join(name);
            fs::create_dir(&dir).unwrap();
            let unrelated = dir.join(".mbx-r1-2-3.part");
            fs::write(&unrelated, b"private").unwrap();
            let parent = File::open(&temp.0).unwrap();
            parent.try_lock().unwrap();
            publish(&dir.join("ready"), b"first", true).unwrap();
            publish(&dir.join("ready"), b"second", true).unwrap();
            publish(&dir.join("activity"), b"new", false).unwrap();
            drop(parent);
            assert_eq!(names(&dir).unwrap(), ["activity", "ready"]);
            assert_eq!(fs::read(&unrelated).unwrap(), b"private");
            assert_eq!(fs::read(dir.join("ready")).unwrap(), b"second");
        }
    }
    #[cfg(unix)]
    #[test]
    fn cleanup_does_not_follow_redirected_lanes() {
        let temp = Temp::new();
        let other = Temp::new();
        let path = other.0.join(".mbx-r1-2-3.part");
        fs::write(&path, b"unrelated").unwrap();
        for lane in ["requests", "replies"] {
            std::os::unix::fs::symlink(&other.0, temp.0.join(lane)).unwrap();
        }
        retire_abandoned(&temp.0);
        assert_eq!(fs::read(path).unwrap(), b"unrelated");
    }
    #[test]
    fn mailbox_abandonment_is_invisible_and_cleanup_preserves_other_owners() {
        let temp = Temp::new();
        for lane in ["requests", "replies", "inbox"] {
            let dir = temp.0.join(lane);
            fs::create_dir(&dir).unwrap();
            let path = dir.join(".mbx-r1-20-3.part");
            fs::write(&path, b"complete").unwrap();
            fs::hard_link(&path, dir.join("delivered")).unwrap();
            let partial = dir.join(".mbx-r2-21-4.part");
            fs::write(&partial, b"partial").unwrap();
            for n in [
                ".r9-8-7.part",
                ".other.part",
                ".mbx-r2-1.part",
                ".mbx-r2-1-0-extra.part",
                ".mbx-rx-1-1.part",
            ] {
                fs::write(dir.join(n), b"unrelated").unwrap();
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&path, dir.join(".mbx-r2-3-4.part")).unwrap();
            let scan = if lane == "inbox" {
                Scan::Files
            } else {
                Scan::Mail
            };
            let guard = (scan == Scan::Mail).then(|| mail_stage(&dir).unwrap());
            assert_eq!(scan_names(&dir, scan).unwrap(), ["delivered"]);
            assert!(path.exists() && partial.exists());
            drop(guard);
            assert_eq!(scan_names(&dir, scan).unwrap(), ["delivered"]);
            assert_eq!(path.exists(), lane == "inbox");
            assert_eq!(partial.exists(), lane == "inbox");
            assert_eq!(fs::read(dir.join("delivered")).unwrap(), b"complete");
            assert_eq!(
                fs::read_dir(&dir).unwrap().count(),
                6 + usize::from(cfg!(unix)) + if lane == "inbox" { 2 } else { 0 }
            );
        }
    }
    #[test]
    fn reopen_revisits_a_pass_that_only_saw_live_publishers() {
        let temp = Temp::new();
        let a = temp.0.join("requests");
        let b = temp.0.join("replies");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        let msg = a.join(".mbx-r101-3-1.part");
        let response = b.join(".mbx-r102-4-2.part");
        fs::write(&msg, b"never queued").unwrap();
        fs::write(&response, b"reply").unwrap();
        fs::hard_link(&response, b.join("original")).unwrap();
        for _ in 0..4 {
            let _live = mail_stage(&a).unwrap();
            retire_abandoned(&temp.0);
            assert!(msg.exists() && response.exists());
        }
        retire_abandoned(&temp.0);
        retire_abandoned(&temp.0);
        assert!(!msg.exists() && !response.exists());
        assert_eq!(fs::read(b.join("original")).unwrap(), b"reply");
    }
    #[test]
    fn sweep_cannot_race_a_publisher_inside_the_gate() {
        let temp = Temp::new();
        let dir = temp.0.join("requests");
        fs::create_dir(&dir).unwrap();
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let handle = scope.spawn(|| {
                publish_gated(
                    &dir.join("delivered"),
                    b"done",
                    false,
                    Some(mail_stage(&dir)?),
                    || {
                        barrier.wait();
                        barrier.wait();
                        queue_slot(&dir, 4, false)
                    },
                )
            });
            barrier.wait();
            let visible = scan_names(&dir, Scan::Mail).unwrap();
            let staged = fs::read_dir(&dir).unwrap().count();
            barrier.wait();
            handle.join().unwrap().unwrap();
            assert!(visible.is_empty());
            assert_eq!(staged, 1);
        });
        assert_eq!(fs::read(dir.join("delivered")).unwrap(), b"done");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }
    #[test]
    fn simultaneous_staging_claims_one_remaining_slot_and_cleans_up() {
        let temp = Temp::new();
        let dir = &temp.0;
        for n in 0..95 {
            fs::write(dir.join(format!("old-{n}")), b"existing").unwrap();
        }
        let barrier = std::sync::Barrier::new(8);
        let results = std::thread::scope(|scope| {
            let ready = &barrier;
            let handles: Vec<_> = (0..8)
                .map(|n| {
                    scope.spawn(move || {
                        publish_gated(
                            &dir.join(format!("try-{n}")),
                            b"new",
                            false,
                            Some(mail_stage(dir)?),
                            || {
                                ready.wait();
                                queue_slot(dir, 3, false)
                            },
                        )
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(
            results
                .iter()
                .filter(|r| r.as_ref().is_err_and(|e| e == "QUOTA"))
                .count(),
            7
        );
        assert_eq!(fs::read_dir(dir).unwrap().count(), 96);
        assert_eq!(names(dir).unwrap().len(), 96);
        enqueue(dir, "c-priority", b"stop", true).unwrap();
        assert_eq!(names(dir).unwrap()[0], "c-priority");
    }

    #[test]
    fn lane_headroom_remains_when_producer_backlog_is_full() {
        let temp = Temp::new();
        for n in 0..96 {
            enqueue(&temp.0, &format!("r{n}"), b"data", false).unwrap();
        }
        assert_eq!(
            enqueue(&temp.0, "overflow", b"x", false).unwrap_err(),
            "QUOTA"
        );
        for n in 0..32 {
            enqueue(&temp.0, &format!("c-{n}"), b"control", true).unwrap();
        }
        let order = names(&temp.0).unwrap();
        assert_eq!(order.len(), 128);
        assert!(order[..32].iter().all(|n| n.starts_with("c-")));
        assert_eq!(
            enqueue(&temp.0, "c-extra", b"x", true).unwrap_err(),
            "QUOTA"
        );
    }

    #[test]
    fn low_water_after_scan_never_consumes_the_next_seal() {
        let temp = Temp::new();
        let dir = temp.0.join("projects/T");
        fs::create_dir_all(dir.join("inbox")).unwrap();
        let mut s = project("T", json!({"template":"two-events/1","target":10}));
        s["clock"] = json!("practice");
        s["state"] = json!("Running");
        s["generation"] = json!(1);
        let index = history::Index::default();
        let pass = |s: &mut Value| {
            let mut batch = windows::Window::begin(s);
            scan(&dir, s, None, &mut batch, &index).unwrap()
        };
        assert!(!pass(&mut s));
        let pressure = data::space::fake_space(&temp.0, 128 * 1024 * 1024 - 1);
        let path = dir.join("inbox/A.json");
        fs::write(&path, scenario("A").unwrap().to_string()).unwrap();
        let prior = s["seq"].clone();
        assert!(!pass(&mut s));
        assert_eq!(s["admission"]["reason"], "LOW_DISK");
        assert_eq!(s["seq"], prior);
        assert_eq!(s["source_backlog"], 1);
        assert!(s["captured"].get("A.json").is_none());
        assert!(path.is_file());
        drop(pressure);
        assert!(pass(&mut s));
        assert_eq!(
            s["captured"]["A.json"]["receipt"]["disposition"],
            "accepted"
        );
        assert!(!pass(&mut s));
        assert_eq!(s["source_backlog"], 0);
        assert_eq!(s["observations"].as_array().unwrap().len(), 1);
    }
    #[test]
    fn payload_cut_distinguishes_disk_pending_from_resident_queue() {
        let temp = Temp::new();
        let files = (0..513)
            .map(|n| format!("item{n}.json"))
            .collect::<Vec<_>>();
        // Holes in these disposable files simulate advertised length. No
        // payload bytes are allocated. Real sealed payloads use tests/pressure.
        for name in &files {
            fs::File::create(temp.0.join(name))
                .unwrap()
                .set_len(262144)
                .unwrap();
        }
        assert_eq!(
            payload_cut(&temp.0, &files, false),
            (511, 128 * 1024 * 1024)
        );
        assert_eq!(
            payload_cut(&temp.0, &files[..400], true),
            (383, 96 * 1024 * 1024)
        );
        assert_eq!(payload_cut(&temp.0, &files[..383], true).0, 383);
        let mut s = project("T", json!({}));
        for n in 0..256 {
            let key = format!("i{n}");
            s["pending"][&key] = json!(1);
            s["records"][&key] = json!({"value":1});
        }
        assert_eq!(data::space::inbox(&temp.0, &s, 1).unwrap_err(), "QUOTA");
        s["pending"] = json!({});
        assert_eq!(
            data::space::inbox(&temp.0, &s, 16 * 1024 * 1024 + 1).unwrap_err(),
            "QUOTA"
        );
    }
}

#[cfg(test)]
mod graph_control {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn the_writer_services_real_controls_before_a_blocked_result_can_commit() {
        for (op, expected) in [("run.pause", "Paused"), ("run.stop", "Stopped")] {
            let root = std::env::temp_dir().join(uid());
            for folder in ["requests", "replies", "projects/P/inbox"] {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            let guard = lock(&root).unwrap();
            guard.try_lock().unwrap();
            let db = Database::create(root.join("owner.redb")).unwrap();
            let mut owner = ownership::Owner::bind(&root, &guard).unwrap();
            owner.identify(2, "P", "run-1");
            let mut s = project("P", team::demo::starter());
            s["state"] = json!("Running");
            s["desired"] = json!("Running");
            s["mode"] = json!("continuous");
            s["generation"] = json!(2);
            s["run"] = json!("run-1");
            s["scan_generation"] = json!(2);
            s["source_backlog"] = json!(0);
            s["last_ok"] = json!(millis() - 60000);
            s["pending"]["revision"] = json!(1);
            let mut w = json!({"projects":{"P":s},"policy":1,"grants":{},"receipts":{}});
            save(&root, &db, &w).unwrap();
            let ready =
                json!({"project":"P","run":"run-1","generation":2,"pid":std::process::id()});
            publish(&root.join("ready"), ready.to_string().as_bytes(), true).unwrap();
            let mut schedule = wait::Schedule::new(&root);
            schedule.bind(&root.join("projects/P"), "P", 2, false);
            let mut answers = answers::Slot::default();
            let index = history::Index::default();
            // The producer, standing in for an in-flight computation,
            // cannot finish until all three replies arrive through the
            // actual queue. Only the single writer can unblock it.
            let before = Instant::now();
            let result=supervised(|cancel|{
                for (read,args) in [("health.get",json!({})),("run.status",json!({"run":"run-1"})),(op,json!({"run":"run-1","reason":"test"}))] {
                    let q=json!({"api":1,"request_id":uid(),"project":"P","op":read,"args":args,"key":uid()});
                    let r=send(&root,"owner",&q)?;
                    assert_eq!(r["status"],"ok","{r}");
                    if read!=op {
                        assert_eq!(r["result"]["freshness"],"stale");
                        assert_eq!(r["result"]["stale"],true);
                    } else {
                        assert_eq!(r["result"]["state"],expected);
                    }
                }
                while !cancel.load(Ordering::SeqCst) && before.elapsed()<Duration::from_secs(3) {
                    thread::yield_now();
                }
                assert!(cancel.load(Ordering::SeqCst));
                Ok("discard this late result")
            },||{
                mailbox(&root,&db,&mut w,2,&mut schedule,&index,&owner,&mut answers,true)?;
                Ok(w["projects"]["P"]["state"]=="Running")
            }).unwrap();
            eprintln!("control {op} elapsed_ms={}", before.elapsed().as_millis());
            assert!(before.elapsed() < Duration::from_secs(2));
            assert!(result.is_none());
            let stored = load(&root, &db).unwrap();
            assert_eq!(stored["projects"]["P"]["state"], expected);
            assert_eq!(stored["projects"]["P"]["pending"]["revision"], 1);
            assert!(stored["projects"]["P"]["team"]["runs"].is_null());
            drop(owner);
            drop(db);
            drop(guard);
            fs::remove_dir_all(root).unwrap();
        }
    }
}

#[cfg(test)]
mod long_watch;

// Keep the same cache ceiling on startup, worker restart and readback.
// The redb default by itself is the entire machine budget.
fn owner_database() -> redb::Builder {
    let mut builder = Database::builder();
    builder.set_cache_size(8 * 1024 * 1024);
    builder
}

#[cfg(test)]
mod control_history_tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn replay_rollback_restores_only_the_affected_rows() {
        let mut t = json!({"runs": {}, "receipts": {}, "intents": {}, "plans": {},
            "inputs":[{"name":"keep"}], "effects":{"key":{"state":"unknown"}},
            "cache":{"before":true}, "seq":12, "next":256});
        for i in 1..=256 {
            t["runs"][format!("tr-{i}")] = json!({"run":i,"payload":"x".repeat(256)});
        }
        let args = json!({"of":"tr-12","mode":"replay"});
        let before = t.clone();
        let undo = ReplayUndo::capture(&t, &args).unwrap().unwrap();
        assert!(undo.metadata.len() < 256);
        for k in ["runs", "intents", "receipts", "plans"] {
            t[k]["tr-257"] = json!({"unexpected":true});
        }
        t["next"] = json!(257);
        t["seq"] = json!(66);
        t["cache"] = json!({"other":false});
        t["chained"] = json!({"x":true});
        undo.restore(&mut t);
        assert_eq!(t, before);
        assert!(
            ReplayUndo::capture(&t, &json!({"resume":"tr-1","of":"tr-2"}))
                .unwrap()
                .is_none()
        );
        t["runs"]["tr-257"] = json!({"preexisting":true});
        assert!(ReplayUndo::capture(&t, &args).unwrap().is_none());
    }

    #[test]
    fn foreground_handoff_refuses_wrong_tokens_and_replaced_files() {
        let home = Scratch(std::env::temp_dir().join(uid()));
        let root = &home.0;
        fs::create_dir(root).unwrap();
        let guard = lock(root).unwrap();
        guard.try_lock().unwrap();
        let db = owner_database().create(root.join("owner.redb")).unwrap();
        let w = json!({"projects":{"P":{"token":"expected","state":"Starting"}}});
        assert!(local_only(&w));
        assert!(!local_only(
            &json!({"projects":{"Q":{"storage":{"profile":"postgres"}}}})
        ));
        let owner = ownership::Owner::bind(root, &guard).unwrap();
        assert_eq!(
            worker_locked(root, "wrong", owner, db, w.clone()).unwrap_err(),
            "FORBIDDEN"
        );
        assert!(!root.join("ready").exists());
        let db = owner_database().open(root.join("owner.redb")).unwrap();
        let owner = ownership::Owner::bind(root, &guard).unwrap();
        fs::rename(root.join("writer.lock"), root.join("former")).unwrap();
        File::create(root.join("writer.lock")).unwrap();
        assert_eq!(
            worker_locked(root, "expected", owner, db, w).unwrap_err(),
            "STORE_UNAVAILABLE"
        );
        assert!(!root.join("ready").exists());
    }

    #[test]
    fn direct_checkpoint_round_trips_and_aborted_reservations_disappear() {
        let home = Scratch(std::env::temp_dir().join(uid()));
        let root = &home.0;
        fs::create_dir(root).unwrap();
        let db = owner_database().create(root.join("owner.redb")).unwrap();
        let mut s = project("P", json!({}));
        for i in 0..256 {
            s["team"]["runs"][format!("tr-{i}")] = json!({"id":i, "old":"ñ\\escape"});
        }
        let w = json!({"projects":{"P":s},"grants":{},"policy":1,"receipts":{}});
        save(root, &db, &w).unwrap();
        {
            let tx = db.begin_write().unwrap();
            {
                let mut table = tx.open_table(STATE).unwrap();
                let mut row = table.insert_reserve("v1", 64).unwrap();
                row.as_mut()[..3].copy_from_slice(b"bad");
            }
            tx.abort().unwrap();
        }
        drop(db);
        let db = owner_database().open(root.join("owner.redb")).unwrap();
        assert_eq!(load(root, &db).unwrap(), w);
        let tx = db.begin_read().unwrap();
        let t = tx.open_table(STATE).unwrap();
        assert_eq!(
            t.get("v1").unwrap().unwrap().value(),
            serde_json::to_vec(&w).unwrap()
        );
    }

    #[test]
    fn bounded_checkpoint_is_the_original_wire_value_and_failed_controls_are_atomic() {
        let home = Scratch(std::env::temp_dir().join(uid()));
        let root = &home.0;
        fs::create_dir(root).unwrap();
        let db = owner_database().create(root.join("owner.redb")).unwrap();
        let mut s = project("P", json!({}));
        s["state"] = json!("Running");
        s["desired"] = json!("Running");
        s["run"] = json!("run-1");
        s["ledger"] = json!({"old":{"revision":1,"memo":"unicode 🧭\nquoted \""}});
        s["records"] = json!({"old":{"n":7}});
        for i in 0..256 {
            s["team"]["runs"][format!("tr-{i}")] = json!({"run":i,"delivery":"held"});
        }
        let mut w = json!({"projects":{"P":s},"policy":1,"owner":true,"grants":{},"receipts":{},"plans":{}});
        assert!(large_team(&w));
        save(root, &db, &w).unwrap();
        let check = |expected: &Value| {
            let tx = db.begin_read().unwrap();
            let table = tx.open_table(STATE).unwrap();
            assert_eq!(
                table.get("v1").unwrap().unwrap().value(),
                serde_json::to_vec(expected).unwrap()
            );
        };
        check(&w);
        let before = w.clone();
        let index = history::Index::default();
        let mut q = json!({"api":1,"op":"run.pause","project":"P","args":{"run":"run-1"},"request_id":"pause","key":"a","expected_rev":2});
        for (actor, code) in [("denied", "FORBIDDEN"), ("owner", "STALE_REV")] {
            assert_eq!(
                transact(root, &db, &mut w, actor, &q, &index).unwrap_err(),
                code
            );
            assert_eq!(w, before);
            check(&before);
        }
        let mut rejected = q.clone();
        rejected["op"] = json!("team.run");
        rejected["args"] = json!({"mode":"replay","of":"tr-1"});
        assert_eq!(
            transact(root, &db, &mut w, "owner", &rejected, &index).unwrap_err(),
            "STALE_REV"
        );
        assert_eq!(w, before);
        let refusal = json!({"api":1,"op":"access.revoke","args":{"grant_id":"missing","reason":"test"},"request_id":"revoke","key":"r"});
        assert!(transact(root, &db, &mut w, "owner", &refusal, &index).is_err());
        assert_eq!(w, before);
        q["expected_rev"] = json!(1);
        // The handler succeeds, then external staging refuses the invalid
        // binding before commit. The entire in-memory cut must survive.
        let mut bad = before.clone();
        bad["projects"]["P"]["storage"] = json!({"active":"invalid target"});
        let original_bad = bad.clone();
        assert_eq!(
            transact(root, &db, &mut bad, "owner", &q, &index).unwrap_err(),
            "INTEGRITY"
        );
        assert_eq!(bad, original_bad);
        check(&before);
        let response = transact(root, &db, &mut w, "owner", &q, &index).unwrap();
        assert_eq!(w["projects"]["P"]["state"], "Paused");
        for field in ["team", "ledger", "records"] {
            assert_eq!(w["projects"]["P"][field], before["projects"]["P"][field]);
        }
        let after = w.clone();
        assert_eq!(
            transact(root, &db, &mut w, "owner", &q, &index).unwrap(),
            response
        );
        assert_eq!(w, after);
        let receipt = json!({"op":"receipt.get","api":1,"project":"P","request_id":"verify","args":{"original_key":"a","operation":"run.pause"}});
        assert_eq!(
            execute(root, &db, &mut w, "owner", &receipt).unwrap()["result"]["receipt"],
            response
        );
        assert_eq!(w, after);
        // A store with ancillary state is not a single-row checkpoint.
        // Keep that row byte-for-byte through ordinary full replacement.
        let tx = db.begin_write().unwrap();
        {
            let mut table = tx.open_table(STATE).unwrap();
            table.insert("extra", b"retained".as_slice()).unwrap();
        }
        tx.commit().unwrap();
        save(root, &db, &w).unwrap();
        {
            let tx = db.begin_read().unwrap();
            let table = tx.open_table(STATE).unwrap();
            assert_eq!(table.get("extra").unwrap().unwrap().value(), b"retained");
        }
        check(&after);
    }
}
