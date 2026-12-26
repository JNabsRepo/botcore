//! Preflight is an admission decision, never a guarantee about subsequent
//! writes. Staging is always in the target directory. Actual write or sync
//! failures still return an error and never synthesize a receipt.
use super::*;
pub(crate) const MAX_WAIT: usize = 256;
pub(crate) const MEMORY: u64 = 16 << 20;
pub(crate) const RECORDS: usize = 10_000;
pub(crate) const PAYLOAD: u64 = 128 << 20;
const CONTROL_RESERVE: u64 = 32 * (crate::registry::LIMIT as u64 + 4096);

pub(crate) fn reserve(root: &Path) -> R<u64> {
    // Conservative upper estimate for a local checkpoint. Include the
    // physical database extent even if some pages are currently reusable.
    let checkpoint = match fs::metadata(root.join("owner.redb")) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(_) => return Err(IO.into()),
    };
    Ok(PAYLOAD.max(checkpoint.saturating_add(2 * MEMORY + CONTROL_RESERVE)))
}

/// Whether there's less room here than Bot Core keeps free.
pub(crate) fn short(root: &Path) -> R<bool> {
    Ok(available(root)? < reserve(root)?)
}

/// Inspect the nearest existing directory, never a guessed mount or a
/// redirected symlink. A mounted backup can differ from the project volume.
fn available(dir: &Path) -> R<u64> {
    regular(dir)?;
    for path in dir.ancestors() {
        if path.try_exists().map_err(|_| IO)? {
            need(path.is_dir(), BAD)?;
            return free_bytes(path);
        }
    }
    Err(IO.into())
}

#[cfg(test)]
pub(crate) fn fake_space(path: &Path, bytes: u64) -> impl Drop {
    super::tests::quota(path, bytes)
}

pub(super) fn check(root: &Path, dir: &Path, growth: u64) -> R<()> {
    let keep = reserve(root)?;
    need(
        free_bytes(root)? >= keep && available(dir)? >= keep.saturating_add(growth),
        "LOW_DISK",
    )
}

pub(super) fn round(size: u64) -> u64 {
    size.div_ceil(4096).saturating_mul(4096)
}

/// Count logical payload without allocating a second serialization.
#[derive(Default)]
struct Counter(u64);
impl Write for Counter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len() as u64);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn bytes(value: &Value) -> R<u64> {
    let mut sink = Counter::default();
    serde_json::to_writer(&mut sink, value).map_err(|_| BAD)?;
    Ok(sink.0)
}
pub(super) fn checkpoint_growth(s: &Value) -> R<u64> {
    Ok(round(bytes(s)?))
}

pub(super) fn snapshot_growth(root: &Path, s: &Value) -> R<u64> {
    let mut total = checkpoint_growth(s)?;
    for part in cold::parts(s)? {
        let path = root.join("history").join(sha(&part["digest"])?);
        total = total.saturating_add(round(path.symlink_metadata().map_err(|_| BAD)?.len()));
    }
    Ok(total)
}

pub(super) fn transfer_growth(p: &Pack) -> u64 {
    p.files.values().map(|&len| round(len as u64)).sum::<u64>() + 8192
}

pub(super) fn inspect(s: &Value, a: &Value, root: &Path) -> R {
    let active = s["storage"]["active"].as_str().unwrap_or("local");
    let alias = a["binding"].as_str().unwrap_or(active);
    let selected = &s["storage"]["targets"][alias];
    need(alias == "local" || !selected.is_null(), "BINDING_REQUIRED")?;
    let profile = selected["profile"].as_str().unwrap_or("local");
    let role = selected["role"].as_str().unwrap_or("state");
    need(
        valid(alias) && matches!(role, "lake" | "state" | "backup"),
        BAD,
    )?;
    let remote = profile == "postgres";
    let local = alias == "local" || remote;
    let path = if local {
        root.to_path_buf()
    } else {
        root.join(role).join(alias)
    };
    let free = available(&path)?;
    let keep = reserve(root)?;
    let logical = bytes(s)?;
    let allocated = round(logical);
    let mut gaps = Vec::new();
    let enough = free >= keep.saturating_add(allocated) && free_bytes(root)? >= keep;
    if !enough {
        gaps.push("LOW_DISK");
    }
    if remote {
        gaps.push("SERVER_CAPACITY_UNKNOWN");
    }
    let blocked_page = remote && s.get("_history").is_some();
    if blocked_page {
        gaps.push("PAGED_HISTORY_REQUIRES_LOCAL");
    }
    let reason = if role != "state" {
        "NOT_STATE_BINDING"
    } else if blocked_page {
        "PAGED_HISTORY_REQUIRES_LOCAL"
    } else if active == alias {
        "ALREADY_ACTIVE"
    } else if s["storage"]["profile"] == "postgres" && remote {
        "PROFILE_UNAVAILABLE"
    } else if s["state"] != "Stopped" || s["desired"] != "Stopped" {
        "STOP_REQUIRED"
    } else if !enough {
        "LOW_DISK"
    } else if remote && logical > MAX as u64 {
        "QUOTA"
    } else if rights_ok(s, true).is_err() || may_transfer(root, origin(s)?).is_err() {
        "RIGHTS_HELD"
    } else {
        "REQUIRES_VERIFIED_SNAPSHOT"
    };
    let action = match reason {
        "PAGED_HISTORY_REQUIRES_LOCAL" => {
            "Keep the database and history together locally. Make and verify a portable snapshot."
        }
        "LOW_DISK" => {
            "Preserve the originals and free space on both the workspace and destination before retrying."
        }
        "STOP_REQUIRED" => "Checkpoint and stop before selecting a new state binding.",
        "REQUIRES_VERIFIED_SNAPSHOT" => {
            "Use a current stopped snapshot. Recheck rights, bindings and destination capacity before cutover."
        }
        _ => "Keep the current binding. Inspect authority and migration prerequisites first.",
    };
    Ok(json!({
        "profile":profile,"active":active,"binding":alias,
        "capabilities":["immutable-snapshots","point-in-time","offline-export","exclusive-writer"],
        "free_bytes":free,"free_bytes_scope":if local {"local"} else {"binding"},
        "fence":s["generation"],"gaps":gaps,
        "capacity":{"role":role,"temporary_scope":"same-directory","server_free_bytes":null,
        "reserve_bytes":keep, "checkpoint_logical_bytes":logical,
        "estimated_checkpoint_allocation":allocated,"allocation_unit_assumed":4096,
        "estimate_scope":"mutable project only","peak_bytes":null,
        "migration_preflight":reason,"next_action":action,"independent_media_verified":false}
    }))
}

pub(crate) fn inbox(root: &Path, s: &Value, additional: u64) -> R<(usize, u64)> {
    let keep = reserve(root)?;
    let project = root.join("projects").join(id(&s["id"])?);
    for path in [
        root,
        &project,
        &project.join("journal"),
        &root.join("history"),
    ] {
        need(available(path)? >= keep, "LOW_DISK")?;
    }
    if let Some(alias) = s["storage"]["active"].as_str().filter(|a| *a != "local")
        && s["storage"]["profile"] != "postgres"
    {
        need(valid(alias), BAD)?;
        need(
            available(&root.join("state").join(alias))? >= keep,
            "LOW_DISK",
        )?;
    }
    let count = s["pending"].as_object().map_or(0, |m| m.len());
    need(count < RECORDS && count < MAX_WAIT, "QUOTA")?;
    let mut payload = additional;
    for key in s["pending"].as_object().into_iter().flat_map(|v| v.keys()) {
        payload = payload.saturating_add(bytes(s["records"].get(key).ok_or(BAD)?)?);
        need(payload <= MEMORY && payload < PAYLOAD, "QUOTA")?;
    }
    need(payload <= MEMORY, "QUOTA")?;
    Ok((count, payload))
}

pub(crate) fn deferred(root: &Path, reason: &str, backlog: Option<usize>) -> R {
    Ok(
        json!({"deferred":true,"reason":reason,"reserve_bytes":reserve(root)?,
        "source_waiting":backlog,"resume_below":{"records":RECORDS*3/4,
        "payload_bytes":PAYLOAD*3/4,"memory_items":MAX_WAIT*3/4,"memory_bytes":MEMORY*3/4}}),
    )
}
