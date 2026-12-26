//! Pinned finite pages and a distinct live subscription cursor. All calls
//! enter here under the writer lock after grant and data-rights checks.
use super::*;
pub(crate) mod teams;
const TTL: u64 = 900_000;
const LOST: &str = "CURSOR_EXPIRED";
const SPACE: usize = registry::LIMIT - 8192;

pub fn supports(op: &str) -> bool {
    matches!(
        op,
        "project.list"
            | "team.inspect"
            | "source.inspect"
            | "output.list"
            | "review.list"
            | "deadletter.list"
            | "event.follow"
            | "trace.get"
    )
}
pub fn description(op: &str) -> Value {
    if op == "team.inspect" {
        return json!({"field":"runs, effects (including pending), receipts or later","order":"run ordinal, intent key for the ledger, recorded order within one run","default":500,"max":500,"expires_seconds":TTL/1000,
            "continue":"Use page.limit and the response cursor as page.cursor with unchanged project, caller and args. Stop when the cursor is absent. high_water is the last run ordinal. A changed delivery can expire the cursor. Restart and deduplicate by identity.",
            "newest":"Use next on the first summary page for the newest run's receipts. Request part pending to inspect unresolved team effects."});
    }
    let (field, order) = match op {
        "project.list" => ("projects", "workspace creation ordinal, project"),
        "source.inspect" => ("receipts", "seq, filename (see result.order, inbox only)"),
        "deadletter.list" => ("items", "seq, id (see result.order)"),
        "output.list" => ("effects", "seq, key"),
        "review.list" => ("items", "risk, due, id"),
        _ => ("records", "seq, trace_id"),
    };
    json!({"field":field,"order":order,"default":100,"max":if op=="event.follow"{100}else{500},"expires_seconds":TTL/1000,
    "continue":"Repeat the same args with page.limit and page.cursor from the response cursor. Stop when cursor is omitted. high_water is fixed. For event.follow use result.next as args.after for a new live pull."})
}
// Private, workspace-local cursor authentication. The key never enters project
// state, a snapshot, a request or a published digest. Provision lazily so an
// existing workspace can adopt bounded reads without a migration of its data.
fn secret(root: &Path) -> R<[u8; 32]> {
    let path = root.join(".page-key");
    if !path.try_exists().map_err(ioerr)? {
        let mut bytes = [0u8; 32];
        platform::entropy(&mut bytes).map_err(ioerr)?;
        publish(&path, &bytes, false)?;
    }
    read(&path, 32)?.try_into().map_err(|_| "INTEGRITY".into())
}
// HMAC-SHA256 with a fixed 32-byte key. Uses the existing pure Rust primitive.
fn mac(key: &[u8; 32], bytes: &[u8]) -> String {
    let mut inner = [0x36u8; 64];
    let mut outer = [0x5cu8; 64];
    for (i, c) in key.iter().enumerate() {
        inner[i] ^= *c;
        outer[i] ^= *c;
    }
    let inner = Sha256::new()
        .chain_update(inner)
        .chain_update(bytes)
        .finalize();
    format!(
        "{:x}",
        Sha256::new()
            .chain_update(outer)
            .chain_update(inner)
            .finalize()
    )
}
fn equal(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |diff, (a, b)| diff | (a ^ b))
            == 0
}
struct View {
    scope: String,
    key: [u8; 32],
    high: u64,
    at: u64,
    start: usize,
    limit: usize,
    anchor: Option<String>,
}
impl View {
    fn open(root: &Path, w: &Value, s: &Value, actor: &str, q: &Value, max: u64) -> R<Self> {
        let mut scope = digest(&json!([
            "page/1",
            actor,
            q["project"],
            q["op"],
            q["args"],
            q["expected_rev"],
            w["policy"],
            w["grants"][actor],
            s["governance"]
        ]));
        if q["op"] == "team.inspect" {
            scope = digest(&json!([scope, s["revision"], s["lock"], q["review"]]));
        }
        let at = millis();
        let limit = num(&q["page"]["limit"]);
        let mut v = Self {
            scope,
            key: secret(root)?,
            high: max,
            at,
            start: 0,
            limit: if limit == 0 { 100 } else { limit as usize },
            anchor: None,
        };
        if let Some(cursor) = q["page"]["cursor"].as_str() {
            let fields = cursor.split('.').collect::<Vec<_>>();
            let [high, issued, offset, anchor, _] = fields.as_slice() else {
                return Err(LOST.into());
            };
            v.high = high.parse().map_err(|_| LOST)?;
            v.at = issued.parse().map_err(|_| LOST)?;
            v.start = offset.parse().map_err(|_| LOST)?;
            if v.high > max
                || v.start == 0
                || v.at > at
                || at - v.at >= TTL
                || !equal(cursor, &v.token(v.start, anchor))
            {
                return Err(LOST.into());
            }
            v.anchor = Some(anchor.to_string());
        }
        Ok(v)
    }
    fn token(&self, end: usize, anchor: &str) -> String {
        let body = format!("{}.{}.{end}.{anchor}", self.high, self.at);
        let tag = mac(&self.key, format!("{}.{body}", self.scope).as_bytes());
        format!("{body}.{tag}")
    }
    // The anchor commits to the full ordered identity set and the final sort
    // key. An overwritten or removed historical member expires the traversal.
    fn slice<T>(
        &self,
        rows: &[T],
        identity: impl Fn(&T) -> Value,
        size: impl Fn(&T) -> usize,
        space: usize,
        r: &mut Value,
    ) -> R<std::ops::Range<usize>> {
        if self.start > 0 && self.start >= rows.len() {
            return Err(LOST.into());
        }
        let mut end = self.start;
        let mut bytes = 0;
        for row in rows.iter().skip(self.start).take(self.limit) {
            bytes += size(row) + 2;
            if bytes > space {
                break;
            }
            end += 1;
        }
        if end == self.start && end < rows.len() {
            return Err("RESPONSE_TOO_LARGE".into());
        }
        if self.start > 0 || end < rows.len() {
            let mut hasher = Sha256::new();
            for row in rows {
                hasher.update(identity(row).to_string());
                hasher.update([0]);
            }
            let set = format!("{:x}", hasher.finalize());
            let anchor = |n: usize| digest(&json!([set, identity(&rows[n - 1])]));
            if let Some(prior) = &self.anchor
                && prior != &anchor(self.start)
            {
                return Err(LOST.into());
            }
            if end < rows.len() {
                r["cursor"] = json!(self.token(end, &anchor(end)))
            }
        }
        r["high_water"] = json!(self.high);
        Ok(self.start..end)
    }
}
fn bytes(v: &Value) -> usize {
    v.to_string().len()
}
fn sequence(v: &Value) -> u64 {
    v["seq"]
        .as_u64()
        .or_else(|| v["receipt"]["seq"].as_u64())
        .unwrap_or(0)
}
fn mapped(view: &View, rows: &Value, reason: Option<&Value>, r: &mut Value) -> R<(Value, Value)> {
    let mut rows = rows
        .as_object()
        .ok_or("INTEGRITY")?
        .iter()
        .filter(|(_, row)| sequence(row) <= view.high && reason.is_none_or(|x| x == &row["reason"]))
        .collect::<Vec<_>>();
    rows.sort_unstable_by_key(|(key, row)| (sequence(row), *key));
    let range = view.slice(
        &rows,
        |(key, row)| json!([sequence(row), key, row["hash"], row["status"]]),
        |(k, v)| bytes(v) + 2 * bytes(&json!(k)) + 3,
        SPACE,
        r,
    )?;
    let mut items = json!({});
    let mut order = Vec::new();
    for (key, row) in &rows[range] {
        items[*key] = (*row).clone();
        order.push(key);
    }
    Ok((items, json!(order)))
}
// Stream one verified part at a time. A cursor fixes both the high water and
// which parts were already closed at issue. Their immutable descriptors commit
// to all members. Everything else retains the ordered identity commitment even
// if a subsequent rotation moves the tail to disk. A signed sequence plus the
// last identity disambiguates ties in the effect and receipt ordering.
#[derive(Clone, Copy)]
enum Selection<'a> {
    Inbox,
    Effects(&'a Value),
    Traces(&'a Value, u64),
}

#[derive(Clone, Copy)]
enum Kind {
    Capture,
    Effect(bool),
    Trace,
}

struct Member<'a> {
    key: &'a str,
    value: &'a Value,
    kind: Kind,
}
impl Member<'_> {
    fn identity(&self) -> Value {
        let row = self.value;
        match self.kind {
            Kind::Capture => json!([sequence(row), self.key, row["hash"], row["status"]]),
            Kind::Effect(old) => json!([
                row["seq"],
                row["key"],
                if old { "pending" } else { st(&row["state"]) }
            ]),
            Kind::Trace => json!([row["seq"], row["trace_id"]]),
        }
    }
    fn size(&self) -> usize {
        let extra = match self.kind {
            Kind::Capture => 2 * bytes(&json!(self.key)) + 3,
            _ => 0,
        };
        bytes(self.value) + extra + 2
    }
    fn project(&self) -> Value {
        let mut row = self.value.clone();
        if matches!(self.kind, Kind::Effect(true)) {
            row["state"] = json!("pending");
            for k in ["ack_seq", "acknowledged_at", "proof"] {
                row.as_object_mut().unwrap().remove(k);
            }
        }
        row
    }
}

impl Selection<'_> {
    fn members<'a>(&self, part: &'a Value, high: u64) -> R<Vec<Member<'a>>> {
        let mut result = Vec::new();
        match self {
            Self::Inbox => {
                for (key, row) in part["captured"].as_object().ok_or("INTEGRITY")? {
                    if sequence(row) <= high {
                        result.push(Member {
                            key,
                            value: row,
                            kind: Kind::Capture,
                        });
                    }
                }
            }
            Self::Effects(a) => {
                for row in part["effects"].as_object().ok_or("INTEGRITY")?.values() {
                    if sequence(row) > high
                        || a.get("run").is_some_and(|run| {
                            *run != part["decisions"][st(&row["decision"])]["run"]
                        })
                    {
                        continue;
                    }
                    let old = row["state"] == "acknowledged"
                        && row["ack_seq"].as_u64().is_none_or(|n| n > high);
                    let status = if old { "pending" } else { st(&row["state"]) };
                    if a.get("state").is_none_or(|v| v == status) {
                        result.push(Member {
                            key: st(&row["key"]),
                            value: row,
                            kind: Kind::Effect(old),
                        });
                    }
                }
            }
            Self::Traces(a, after) => {
                for t in part["traces"].as_array().ok_or("INTEGRITY")? {
                    let seq = num(&t["seq"]);
                    if seq > *after
                        && seq <= high
                        && a["boundary"]["minute"].as_u64().is_none_or(|m| {
                            num(&t["writes"]["received"]).max(num(&t["received"])) <= m
                        })
                        && a.get("filter").is_none_or(|f| *f == t["op"])
                        && ["trace_id", "correlation"]
                            .iter()
                            .all(|k| a.get(*k).is_none_or(|f| *f == t[*k]))
                    {
                        result.push(Member {
                            key: st(&t["trace_id"]),
                            value: t,
                            kind: Kind::Trace,
                        });
                    }
                }
                // Trace arrays already follow commit order.
                return Ok(result);
            }
        }
        result.sort_unstable_by_key(|row| (sequence(row.value), row.key));
        Ok(result)
    }

    // Used only if the entire descriptor is inside the pinned cut. The
    // rotation contract requires acknowledged effects with ack_seq <= through.
    fn count(&self, desc: &Value) -> Option<u64> {
        match self {
            Self::Inbox => desc["counts"]["captured"].as_u64(),
            Self::Effects(a) => {
                if a.get("state").is_some_and(|x| x != "acknowledged") {
                    return Some(0);
                }
                if let Some(run) = a.get("run") {
                    if desc["run"].is_null() {
                        return None;
                    }
                    if *run != desc["run"] {
                        return Some(0);
                    }
                }
                desc["counts"]["effects"].as_u64()
            }
            Self::Traces(a, after) => {
                if *after >= num(&desc["through"]) {
                    return Some(0);
                }
                if num(&desc["start"]) <= *after
                    || ["filter", "correlation", "trace_id", "boundary"]
                        .iter()
                        .any(|k| a.get(*k).is_some())
                {
                    return None;
                }
                desc["counts"]["traces"].as_u64()
            }
        }
    }
}

// RC2 accepts a run if the current project or any retained effect knows it,
// even when the pinned cut and status filter leave an empty page.
fn known_run(root: &Path, s: &Value, run: &Value) -> R<bool> {
    let contains = |part: &Value| {
        part["effects"]
            .as_object()
            .into_iter()
            .flatten()
            .any(|(_, e)| part["decisions"][st(&e["decision"])]["run"] == *run)
    };
    if *run == s["run"] || contains(s) {
        return Ok(true);
    }
    for d in history::pages(s) {
        if (d["run"] == *run && num(&d["counts"]["effects"]) > 0)
            || (d["run"].is_null() && contains(&history::read_page(root, d)?))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

struct Scan<'a> {
    view: &'a View,
    selection: Selection<'a>,
    sealed: usize,
    commitment: Sha256,
    // RC2 used an ordered hash of every identity, followed by an offset.
    legacy: Option<Sha256>,
    skip: usize,
    skipped: Option<Value>,
    seek: Option<(u64, String)>,
    expected: Option<String>,
    last: Option<(u64, String)>,
    page: Vec<(String, Value)>,
    more: bool,
    budget: usize,
}

impl<'a> Scan<'a> {
    fn open(view: &'a View, selection: Selection<'a>, pages: &[Value]) -> R<Self> {
        let available = pages.partition_point(|d| num(&d["through"]) <= view.high);
        let mut sealed = available;
        let mut seek = None;
        let mut expected = None;
        let mut legacy = None;
        let mut skip = 0;
        if let Some(anchor) = &view.anchor {
            if let Some(encoded) = anchor.strip_prefix("p3:") {
                let pieces = encoded.split(':').collect::<Vec<_>>();
                let [count, seq, last, commitment] = pieces.as_slice() else {
                    return Err(LOST.into());
                };
                sealed = count.parse().map_err(|_| LOST)?;
                let seq = seq.parse().map_err(|_| LOST)?;
                if sealed > available || seq > view.high {
                    return Err(LOST.into());
                }
                seek = Some((seq, last.to_string()));
                expected = Some(commitment.to_string());
            } else {
                legacy = Some(Sha256::new());
                skip = view.start;
            }
        }
        let mut commitment = Sha256::new();
        commitment.update(b"history/3\0");
        for d in &pages[..sealed] {
            commitment.update(d.to_string());
            commitment.update([0]);
        }
        Ok(Self {
            view,
            selection,
            sealed,
            commitment,
            legacy,
            skip,
            skipped: None,
            seek,
            expected,
            last: None,
            page: Vec::new(),
            more: false,
            budget: if matches!(selection, Selection::Traces(..)) {
                255000
            } else {
                SPACE
            },
        })
    }
    fn visit(&mut self, part: &Value, tail: bool) -> R<()> {
        for member in self.selection.members(part, self.view.high)? {
            let id = member.identity();
            if let Some(all) = &mut self.legacy {
                all.update(id.to_string());
                all.update([0]);
            }
            if tail {
                self.commitment.update(id.to_string());
                self.commitment.update([0]);
            }
            if self.skip > 0 {
                self.skip -= 1;
                if self.skip == 0 {
                    self.skipped = Some(id);
                }
                continue;
            }
            let seq = sequence(member.value);
            if let Some((target, last)) = &self.seek {
                if seq > *target {
                    return Err(LOST.into());
                }
                if seq == *target && digest(&id) == *last {
                    self.seek = None;
                }
                continue;
            }
            if self.more {
                continue;
            }
            let size = member.size();
            if self.page.len() >= self.view.limit || size > self.budget {
                self.more = true;
                if !tail && self.legacy.is_none() {
                    break;
                }
                continue;
            }
            self.budget -= size;
            self.last = Some((seq, digest(&id)));
            self.page.push((member.key.to_owned(), member.project()));
        }
        Ok(())
    }
    fn finish(self, r: &mut Value) -> R<Vec<(String, Value)>> {
        if self.skip != 0 || self.seek.is_some() {
            return Err(LOST.into());
        }
        if let Some(all) = self.legacy {
            let set = format!("{:x}", all.finalize());
            let prior = digest(&json!([set, self.skipped.ok_or(LOST)?]));
            if self.view.anchor.as_ref() != Some(&prior) {
                return Err(LOST.into());
            }
        }
        let set = format!("{:x}", self.commitment.finalize());
        if self.expected.is_some_and(|old| old != set) {
            return Err(LOST.into());
        }
        if self.more {
            let (seq, last) = self.last.ok_or("RESPONSE_TOO_LARGE")?;
            let anchor = format!("p3:{}:{seq}:{last}:{set}", self.sealed);
            let end = self.view.start.checked_add(self.page.len()).ok_or(LOST)?;
            r["cursor"] = json!(self.view.token(end, &anchor));
        } else if self.view.start != 0 && self.page.is_empty() {
            return Err(LOST.into());
        }
        r["high_water"] = json!(self.view.high);
        Ok(self.page)
    }
}
fn stream(
    root: &Path,
    s: &Value,
    view: &View,
    selection: Selection<'_>,
    r: &mut Value,
) -> R<Vec<(String, Value)>> {
    let pages = history::pages(s);
    let mut scan = Scan::open(view, selection, pages)?;
    for (i, d) in pages.iter().enumerate() {
        if num(&d["start"]) > view.high {
            break;
        }
        let tail = i >= scan.sealed;
        if !tail && scan.legacy.is_none() {
            // The seek position belongs to the previous page. Skip older
            // files and no-match partitions before decoding a page.
            if scan.more
                || scan
                    .seek
                    .as_ref()
                    .is_some_and(|(seq, _)| num(&d["through"]) < *seq)
            {
                continue;
            }
            if let Some(count) = selection.count(d) {
                if count == 0 {
                    continue;
                }
                if scan.seek.is_none() && scan.page.len() >= view.limit {
                    scan.more = true;
                    continue;
                }
            }
        }
        scan.visit(&history::read_page(root, d)?, tail)?;
    }
    scan.visit(s, true)?;
    scan.finish(r)
}

fn events(root: &Path, mut view: View, s: &Value, a: &Value, r: &mut Value, actor: &str) -> R {
    let mut args = a.clone();
    args.as_object_mut().unwrap().remove("after");
    args.as_object_mut().unwrap().remove("wait_ms");
    let scope = digest(&json!([
        "follow/1",
        s["id"],
        r["op"],
        r["authority_rev"],
        args,
        actor,
        s["governance"]
    ]));
    let token = |seq, exp| {
        let tag = mac(&view.key, format!("{scope}.{seq}.{exp}").as_bytes());
        format!("{seq}.{exp}.{tag}")
    };
    let mut after = 0;
    if let Some(cursor) = a["after"].as_str() {
        let mut fields = cursor.split('.');
        after = fields.next().and_then(|v| v.parse().ok()).ok_or(LOST)?;
        let exp = fields
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or(LOST)?;
        if after > view.high || view.at >= exp || !equal(cursor, &token(after, exp)) {
            return Err(LOST.into());
        }
    }
    if r["op"] == "event.follow" {
        view.limit = view.limit.min(100);
    }
    let page = stream(root, s, &view, Selection::Traces(a, after), r)?
        .into_iter()
        .map(|(_, v)| v)
        .collect::<Vec<_>>();
    if let Some(t) = page.last() {
        after = num(&t["seq"])
    }
    Ok(json!({"records":page,"next":token(after,millis()+TTL),"heartbeat":now()}))
}
pub fn read_page(root: &Path, w: &Value, actor: &str, q: &Value, r: &mut Value) -> R {
    let op = st(&q["op"]);
    let id = st(&q["project"]);
    let a = &q["args"];
    let s = if id.is_empty() {
        &w["workspace"]
    } else {
        &w["projects"][id]
    };
    if id.is_empty() && op != "project.list" {
        return Err("PROJECT_REQUIRED".into());
    }
    if q.get("expected_rev").is_some_and(|x| *x != s["rev"]) {
        return Err("STALE_REV".into());
    }
    if op == "team.inspect" {
        return teams::read(root, w, s, actor, q, r);
    }
    let high = if op == "project.list" {
        num(&w["project_count"])
    } else {
        history::boundary(root, s, &a["boundary"])?
    };
    let view = View::open(root, w, s, actor, q, high)?;
    match op {
        "project.list" => {
            if a.get("root").is_some_and(|x| x != "practice-root") {
                return Err("NOT_FOUND".into());
            }
            let mut rows = w["projects"]
                .as_object()
                .ok_or("INTEGRITY")?
                .keys()
                .filter(|k| {
                    num(&w["project_order"][*k]) <= view.high && allowed(w, actor, op, k).is_ok()
                })
                .collect::<Vec<_>>();
            rows.sort_unstable_by_key(|id| (num(&w["project_order"][*id]), *id));
            let range = view.slice(&rows, |id| json!(id), |id| id.len() + 2, SPACE, r)?;
            Ok(json!({"projects":rows[range]}))
        }
        "source.inspect" if a["source"] == "rules" => {
            let f = &s["feed"];
            Ok(
                json!({"cursor":f["cursor"],"last_ok":f["last_ok"],"gaps":if f["gap"].is_null(){json!([])}else{json!([f["gap"]])},"freshness":if f["gap"].is_null()&&millis().saturating_sub(num(&f["last_ok"]))<90000{"current"}else{"stale"}}),
            )
        }
        "source.inspect" => {
            if a["source"] != "inbox" {
                return Err("NOT_FOUND".into());
            }
            let mut items = json!({});
            let mut order = Vec::new();
            for (name, v) in stream(root, s, &view, Selection::Inbox, r)? {
                items[&name] = v;
                order.push(name);
            }
            Ok(
                json!({"last_ok":s["last_ok"],"gaps":s["holds"],"freshness":control::work::freshness(s),"receipts":items,"order":order}),
            )
        }
        "deadletter.list" => {
            if a.get("source").is_some_and(|x| x != "inbox") {
                return Err("NOT_FOUND".into());
            }
            let (items, order) = mapped(&view, &s["dead"], a.get("reason"), r)?;
            Ok(json!({"items":items,"order":order}))
        }
        "review.list" => {
            let mut result = learning::queue_at(a, s, view.at, view.high);
            let rows = result["items"].as_array().unwrap();
            let range = view.slice(
                rows,
                |v| json!([v["id"], v["seq"], v["rev"], v["status"]]),
                bytes,
                SPACE,
                r,
            )?;
            result["items"] = json!(rows[range]);
            Ok(result)
        }
        "output.list" => {
            if let Some(run) = a.get("run")
                && !known_run(root, s, run)?
            {
                return Err("NOT_FOUND".into());
            }
            let items = stream(root, s, &view, Selection::Effects(a), r)?
                .into_iter()
                .map(|(_, v)| v)
                .collect::<Vec<_>>();
            Ok(json!({"effects":items}))
        }
        "trace.get" | "event.follow" => events(root, view, s, a, r, actor),
        _ => Err("INVALID_FIELD".into()),
    }
}

#[cfg(test)]
#[path = "../tests/paging/archive.rs"]
mod archive;
