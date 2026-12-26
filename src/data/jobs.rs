//! Transfer slices under the exclusive writer lock. The authoritative cursor
//! is the job offset plus its pinned snapshot, and COPY records its exact
//! manifest on the receiving volume. A lost process always re-pins. A worker
//! may retain one immutable descriptor list (no payload bytes) between slices.
//! Staged files are never trusted at publication, even after a successful copy.
use super::*;
use std::cell::RefCell;

struct Entry {
    path: String,
    len: usize,
    digest: String,
}
struct Plan {
    dir: PathBuf,
    head: String,
    owner: String,
    project: String,
    snapshot: String,
    signer: String,
    expires: Option<String>,
    bytes: u64,
    entries: Vec<Entry>,
}

thread_local! {
    static PLAN: RefCell<Option<Plan>> = const { RefCell::new(None) };
}

impl Plan {
    fn new(b: &Bundle) -> R<Self> {
        rights_ok(&b.state, true)?;
        let p = &b.pack;
        let entries = p
            .files
            .iter()
            .map(|(path, &len)| {
                // These are the canonical paths validated by load_bundle. The detached
                // signature is checked separately, and is never accepted without its key.
                let digest = if path.ends_with(".sig") {
                    hash(&read(&p.dir.join(path), 64)?)
                } else if path.starts_with("manifests/") {
                    p.head.clone()
                } else if let Some(d) = path.strip_prefix("objects/sha256/") {
                    d.to_owned()
                } else {
                    path.strip_suffix(".jsonl")
                        .and_then(|x| x.rsplit('-').next())
                        .ok_or(BAD)?
                        .to_owned()
                };
                Ok(Entry {
                    path: path.clone(),
                    len,
                    digest,
                })
            })
            .collect::<R<Vec<_>>>()?;
        let expires = b.state["governance"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .filter_map(|v| v["expires"].as_str())
            .min()
            .map(str::to_owned);
        Ok(Self {
            dir: p.dir.clone(),
            head: p.head.clone(),
            owner: origin(&b.state)?.to_owned(),
            project: id(&b.state["id"])?.to_owned(),
            snapshot: id(&b.manifest["snapshot"])?.to_owned(),
            signer: sha(&b.manifest["signer"])?.to_owned(),
            expires,
            bytes: space::transfer_growth(p),
            entries,
        })
    }
    fn current(&self, root: &Path) -> R<()> {
        may_transfer(root, &self.owner)?;
        need(
            self.expires
                .as_deref()
                .is_none_or(|end| end > now().as_str()),
            "RIGHTS_HELD",
        )
    }
}

pub(crate) fn batch(root: &Path, s: &Value, a: &Value, offset: u64) -> R {
    let width = n(&a["batch_size"]) as usize;
    need((1..=256).contains(&width), "INVALID_RANGE")?;
    allowed(root, s, "project.export")?;
    let snapshot = id(&a["snapshot"])?;
    let rec = &s["snapshots"][snapshot];
    need(!rec.is_null(), "UNKNOWN_SNAPSHOT")?;
    let manifest = sha(&rec["manifest"])?;
    let source = lake(root, s)?;
    let project = id(&s["id"])?;
    let cached = PLAN.with(|slot| slot.borrow_mut().take()).filter(|p| {
        offset > 0
            && p.dir == source
            && p.snapshot == snapshot
            && p.head == manifest
            && p.project == project
    });
    let mut fresh = None;
    let plan = if let Some(cache) = cached {
        // Cached plans are local only. Recheck the authoritative signer, the
        // current live grants and the earliest grant expiry of the pinned view.
        need(
            hex(&read(&root.join(".data/public"), 32)?) == cache.signer,
            "UNTRUSTED_SIGNER",
        )?;
        need(root.join(".data/attestor").is_file(), "BINDING_REQUIRED")?;
        cache
    } else {
        let b = pinned(root, s, a)?;
        let plan = Plan::new(&b)?;
        fresh = Some(b);
        plan
    };
    plan.current(root)?;
    let dest = id(&a["dest"])?;
    let dir = copy_dir(root, "local", dest)?;
    let total = plan.entries.len();
    let off = usize::try_from(offset).map_err(|_| BAD)?;
    need(off < total, BAD)?;
    let mut completed = off;
    let mut slice = 0_u64;
    for file in &plan.entries[off..total.min(off + width)] {
        let next = slice + space::round(file.len as u64);
        if completed > off && next > space::MEMORY {
            break;
        }
        slice = next;
        completed += 1;
    }
    space::check(root, &dir, if off == 0 { plan.bytes } else { slice + 4096 })?;
    let intent = dir.join("COPY");
    if dir.try_exists().map_err(|_| IO)? && dir.read_dir().map_err(|_| IO)?.next().is_some() {
        need(
            read(&intent, 64).ok().as_deref() == Some(manifest.as_bytes()),
            "DESTINATION_BUSY",
        )?;
    } else {
        need(off == 0, "DESTINATION_BUSY")?;
        put(&intent, manifest.as_bytes(), false)?;
    }
    if dir.join("HEAD").try_exists().map_err(|_| IO)? {
        need(head(&dir)? == manifest, "DESTINATION_BUSY")?;
    }
    let mut copied = 0;
    for file in &plan.entries[off..completed] {
        let bytes = read(&source.join(&file.path), file.len)?;
        need(bytes.len() == file.len && hash(&bytes) == file.digest, BAD)?;
        let out = dir.join(&file.path);
        space::check(
            root,
            out.parent().ok_or(BAD)?,
            space::round(file.len as u64),
        )?;
        if put(&out, &bytes, false)? {
            copied += 1;
        }
    }
    let mut r = json!({"completed":completed,"total":total,"state":"running","checkpoint":format!("cp-{}-{completed}",n(&s["seq"]))});
    if completed == total {
        // Re-open the complete source after a multi-slice copy, and independently
        // verify every destination descriptor. Never repair a missing earlier
        // slice silently. HEAD is the last write, after final rights revalidation.
        let b = match fresh {
            Some(b) => b,
            None => pinned(root, s, a)?,
        };
        let copy = load_bundle(root, &dir, manifest)?;
        need(
            copy.manifest == b.manifest && copy.pack.files == b.pack.files,
            BAD,
        )?;
        need(
            read(&intent, 64)? == manifest.as_bytes(),
            "DESTINATION_BUSY",
        )?;
        if dir.join("HEAD").try_exists().map_err(|_| IO)? {
            need(head(&dir)? == manifest, "DESTINATION_BUSY")?;
        }
        space::check(root, &dir, 4096)?;
        allowed(root, s, "project.export")?;
        plan.current(root)?;
        put(&dir.join("HEAD"), manifest.as_bytes(), true)?;
        let losses = &b.manifest["excluded"];
        r["result"] = json!({"manifest":manifest,"copied":copied,"reused":total-copied,
            "verified":true,"losses":losses,"package":dest});
        if losses != &json!([]) {
            r["state"] = json!("partial");
            r["result"]["status"] = json!("partial");
        } else {
            r["state"] = json!("succeeded");
        }
    } else if fresh.as_ref().is_none_or(|b| {
        root.join(".data/attestor").is_file()
            && read(&root.join(".data/public"), 32).is_ok_and(|v| hex(&v) == b.manifest["signer"])
    }) {
        PLAN.with(|slot| *slot.borrow_mut() = Some(plan));
    }
    Ok(r)
}
