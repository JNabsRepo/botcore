//! Non-authoritative admission accelerator, version 1. Each closed range owns
//! one projection. Its digest, in the redb descriptor, is bound to the same
//! immutable page, clock and subject. Untrusted or absent bytes are discarded.
//! The canonical page must still verify before the projection can be used.
use super::*;
type Pair = (String, String);
type Prior = (String, i64, u64, u64, Option<String>);
type Source = ([u8; 32], String, Option<Prior>);
type Payload = (
    String,
    Vec<Pair>,
    Vec<Pair>,
    Vec<String>,
    Vec<Source>,
    Vec<Fact>,
);
const MAX: usize = 32 << 20;

fn binding(desc: &Value, s: &Value) -> String {
    digest(&json!([
        "bc.admission/1",
        s.get("origin_project").unwrap_or(&s["id"]),
        s["draft"]["template"],
        s["draft"]["watch"],
        s["clock"],
        desc["digest"],
        desc["start"],
        desc["prior"],
        desc["through"],
        desc["head"],
        desc["counts"],
        desc["obs_root"]
    ]))
}

fn projection(part: &Value, desc: &Value, s: &Value) -> R<Payload> {
    let captured = part["captured"]
        .as_object()
        .ok_or(BAD)?
        .iter()
        .map(|(k, v)| Ok((k.clone(), v["hash"].as_str().ok_or(BAD)?.into())))
        .collect::<R<_>>()?;
    let deliveries = part["deliveries"]
        .as_object()
        .ok_or(BAD)?
        .iter()
        .map(|(k, v)| Ok((k.clone(), v.as_str().ok_or(BAD)?.into())))
        .collect::<R<_>>()?;
    let records = part["records"]
        .as_object()
        .ok_or(BAD)?
        .keys()
        .cloned()
        .collect();
    let mut sources = Vec::new();
    for v in part["observations"].as_array().ok_or(BAD)? {
        let watch = s["draft"]["template"] == authoring::TEMPLATE;
        let prior = if eligible_watch(&s["draft"], v) {
            if v.get("supersedes").is_some() && !valid(st(&v["correction_reason"])) {
                return Err(BAD.into());
            }
            Some((
                v["ref_id"].as_str().ok_or(BAD)?.to_string(),
                v["value"].as_i64().ok_or(BAD)?,
                v["published"].as_u64().ok_or(BAD)?,
                v["received"].as_u64().ok_or(BAD)?,
                v["supersedes"].as_str().map(str::to_owned),
            ))
        } else {
            if watch && v.get("supersedes").is_some() {
                return Err(BAD.into());
            }
            None
        };
        sources.push((
            source_key(v),
            v["digest"].as_str().ok_or(BAD)?.into(),
            prior,
        ));
    }
    Ok((
        binding(desc, s),
        captured,
        deliveries,
        records,
        sources,
        evidence::facts(part, desc, s)?,
    ))
}

fn location(root: &Path, h: &str) -> Option<PathBuf> {
    let dir = root.join("admission-v1");
    if h.len() != 64 || !h.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    dir.symlink_metadata().ok()?.is_dir().then(|| dir.join(h))
}

fn store(root: &Path, h: &str, bytes: &[u8]) {
    // Failure to write this optional accelerator cannot abort the
    // authoritative transaction or change the payload of an acknowledgement.
    let _ = fs::create_dir(root.join("admission-v1"));
    if bytes.len() <= MAX
        && let Some(p) = location(root, h)
    {
        let _ = publish(&p, bytes, true);
    }
}

pub(super) fn seal(root: &Path, part: &Value, desc: &mut Value, s: &Value) -> R<()> {
    let bytes = serde_json::to_vec(&projection(part, desc, s)?).map_err(ioerr)?;
    if bytes.len() <= MAX {
        let h = hash(&bytes);
        store(root, &h, &bytes);
        desc["admission_v1"] = json!(h);
    }
    Ok(())
}

fn load(root: &Path, desc: &Value, s: &Value, repair: bool) -> R<Payload> {
    // No override, cache hit, or derived bytes may hide corruption.
    let raw = verified_bytes(root, desc)?;
    let key = st(&desc["admission_v1"]);
    if let Some(file) = location(root, key)
        && let Ok(bytes) = read(&file, MAX)
        && hash(&bytes) == key
        && let Ok((scope, c, d, r, o, f)) = serde_json::from_slice::<Payload>(&bytes)
        && scope == binding(desc, s)
    {
        return Ok((scope, c, d, r, o, f));
    }
    let part = projected::decode(&raw, desc, true)?;
    let payload = projection(&part, desc, s)?;
    if repair && !key.is_empty() {
        let bytes = serde_json::to_vec(&payload).map_err(ioerr)?;
        if hash(&bytes) == key {
            store(root, key, &bytes);
        }
    }
    Ok(payload)
}

pub(super) fn read_facts(root: &Path, desc: &Value, s: &Value) -> R<Vec<Fact>> {
    Ok(load(root, desc, s, false)?.5)
}

impl Index {
    fn apply(&mut self, payload: Payload) -> R<()> {
        let (_, captured, deliveries, records, sources, facts) = payload;
        self.views.push(std::sync::Arc::new(facts));
        for (k, v) in captured {
            if self.captured.insert(k, v).is_some() {
                return Err(BAD.into());
            }
        }
        for (k, v) in deliveries {
            if self.deliveries.insert(k, v).is_some() {
                return Err(BAD.into());
            }
        }
        for name in records {
            if !self.records.insert(name) {
                return Err(BAD.into());
            }
        }
        for (key, digest, prior) in sources {
            if let Some((name, value, published, received, target)) = prior {
                if let Some(target) = target {
                    let old = self.finals.remove(&target).ok_or(BAD)?;
                    if published < old.published || received < old.received {
                        return Err(BAD.into());
                    }
                }
                if self
                    .finals
                    .insert(
                        name,
                        Final {
                            value,
                            published,
                            received,
                        },
                    )
                    .is_some()
                {
                    return Err(BAD.into());
                }
            }
            if self.sources.insert(key, digest).is_some() {
                return Err(BAD.into());
            }
        }
        Ok(())
    }

    fn scope(root: &Path, s: &Value) -> Value {
        json!([
            root,
            s["id"],
            s["origin_project"],
            s["generation"],
            s["clock"],
            s["draft"]["template"],
            s["draft"]["watch"]
        ])
    }

    pub(crate) fn ensure(&self, root: &Path, s: &Value) -> R<()> {
        if self.scope != Self::scope(root, s) || self.pins.as_slice() != pages(s) {
            return Err(BAD.into());
        }
        for (desc, stamp) in self.pins.iter().zip(&self.files) {
            if &identity(root, desc)? != stamp {
                return Err(BAD.into());
            }
        }
        Ok(())
    }
    pub(crate) fn belongs_to(&self, s: &Value) -> bool {
        self.scope[1] == s["id"]
    }

    pub fn sync(&mut self, root: &Path, s: &Value) -> R<()> {
        let scope = Self::scope(root, s);
        if scope != self.scope || !pages(s).starts_with(&self.pins) {
            *self = Self {
                scope,
                ..Self::default()
            };
        }
        let result = self.extend(root, s);
        if result.is_err() {
            *self = Self::default();
        }
        result
    }

    fn extend(&mut self, root: &Path, s: &Value) -> R<()> {
        let tail = pages(s).get(self.pins.len()..).ok_or(BAD)?;
        if !tail.is_empty() {
            validate(root, s)?;
        }
        for desc in tail {
            let stamp = identity(root, desc)?;
            let payload = load(root, desc, s, true)?;
            if stamp != identity(root, desc)? {
                return Err(BAD.into());
            }
            self.apply(payload)?;
            self.pins.push(desc.clone());
            self.files.push(stamp);
        }
        Ok(())
    }
}

pub(super) type Stamp = (u64, u64, u64, i64, i64);
fn identity(root: &Path, desc: &Value) -> R<Stamp> {
    let m = path(root, desc)?.symlink_metadata().map_err(|_| BAD)?;
    if !m.is_file() {
        return Err(BAD.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec()))
    }
    #[cfg(not(unix))]
    {
        let ts = m
            .modified()
            .map_err(|_| BAD)?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| BAD)?;
        Ok((0, 0, m.len(), ts.as_secs() as i64, ts.subsec_nanos().into()))
    }
}
