//! Offline paired evaluation. Only the disposable practice slot can be promoted.
//! Neither classifier receives labels or a reference to project state.
use crate::{digest, valid};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    fs,
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
type R<T = V> = Result<T, String>;
pub mod agents;
mod decision;
mod evidence;
mod exact;
mod forecast;
mod guide;
mod lessons;
mod monitoring;
mod promotion;
mod teaching;
pub(crate) use evidence::check_reader;
pub(crate) use promotion::verify_forecast_draft;
fn text(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
fn n(v: &V) -> u64 {
    v.as_u64().unwrap_or_default()
}
fn millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn owner(s: &V) -> R<()> {
    if s["actor"] == "owner" {
        Ok(())
    } else {
        Err("FORBIDDEN".into())
    }
}
fn named(v: &V) -> R<&str> {
    v.as_str().filter(|id| valid(id)).ok_or("INVALID_ID".into())
}
fn fields(v: &V, list: &str) -> bool {
    v.as_object()
        .is_some_and(|o| o.keys().all(|k| list.split_whitespace().any(|z| z == k)))
}
fn ratio(a: u64, b: u64) -> V {
    if b == 0 {
        json!({"unavailable":true})
    } else {
        json!([a, b])
    }
}
fn date(t: &V) -> R<&str> {
    let t = text(t);
    if crate::registry::valid_time(t) {
        Ok(t)
    } else {
        Err("INVALID_TIME".into())
    }
}
fn refs(s: &V, v: &V) -> R<()> {
    if !v.as_array().is_some_and(|a| {
        !a.is_empty() && a.len() <= 100 && a.iter().all(|x| valid(text(x)) && known(s, text(x)))
    }) {
        return Err("EVIDENCE_REQUIRED".into());
    }
    Ok(())
}
fn known(s: &V, id: &str) -> bool {
    ["records", "reviews", "decisions"]
        .iter()
        .any(|k| s[*k].get(id).is_some())
}
fn save(s: &mut V, kind: &str, body: V) -> String {
    let mut rec = json!({"schema":format!("bc.{kind}/1"),"project":s["id"],"rev":s["rev"],"seq":s["seq"],"recorded_at":crate::now(),"actor":s["actor"],"authority_rev":s["policy_rev"],"policy":"practice-v1","rights":"offline","correlation":s["correlation"],"trace_id":s["trace_id"],"body":body});
    let id = format!("{kind}-{}", digest(&rec));
    rec["id"] = json!(id);
    rec["digest"] = json!(digest(&rec));
    s["records"][&id] = rec;
    id
}
fn enqueue(s: &mut V, target: &str, kind: &str, reason: &str, critical: bool) -> String {
    let id = format!(
        "review-{}",
        digest(&json!([s["id"], s["seq"], target, kind, reason]))
    );
    let now = millis();
    s["reviews"][&id] = json!({"id":id,"target":target,"kind":kind,"risk":if critical{"critical"}else{"ordinary"},"reason":reason,"status":"open","owner":"owner","created":now,"due":now+if critical{0}else{604_800_000u64},"proposer":s["actor"],"seq":s["seq"],"correlation":s["correlation"],"rev":1});
    id
}
/// Discovery text for the learning operations, placed inside the existing
/// `binding` object and `examples` list of `system.describe`.
pub fn describe(op: &str, d: &mut V) {
    if let Some((guide, examples)) = guide::describe(op) {
        d["binding"]["guide"] = guide;
        if let Some(list) = d["examples"].as_array_mut() {
            list.extend(examples);
        }
    }
}
pub fn queue(a: &V, s: &V) -> V {
    queue_at(a, s, millis(), u64::MAX)
}
pub fn queue_at(a: &V, s: &V, now: u64, through: u64) -> V {
    let mut items: Vec<_> = s["reviews"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter(|r| {
            n(&r["seq"]) <= through
                && ["status", "risk", "kind", "target", "owner", "correlation"]
                    .iter()
                    .all(|k| a[*k].is_null() || a[*k] == r[*k])
                && now.saturating_sub(n(&r["created"])) >= n(&a["age_ms"])
        })
        .collect();
    items.sort_by_key(|r| {
        (
            match text(&r["risk"]) {
                "critical" => 0,
                "material" | "high" => 1,
                _ => 2,
            },
            r["due"].as_u64().unwrap_or(u64::MAX),
            text(&r["id"]),
        )
    });
    let overdue = items
        .iter()
        .filter(|r| r["status"] == "open" && r["due"].as_u64().is_some_and(|d| d < now))
        .count();
    let oldest = items
        .iter()
        .filter(|r| r["status"] == "open")
        .filter_map(|r| r["created"].as_u64())
        .min()
        .map(|t| now.saturating_sub(t));
    json!({"items":items,"overdue":overdue,"oldest_ms":oldest})
}
fn reason(v: &V) -> R<&str> {
    let code = text(&v["reason"]);
    if matches!(
        code,
        "SOURCE_MISSING"
            | "SOURCE_WEAK"
            | "CLAIM_UNSUPPORTED"
            | "CAUSATION_OVERSTATED"
            | "UNCERTAINTY_MISSING"
            | "CONTRACT_MISMATCH"
            | "STALE_DATA"
            | "RIGHTS_UNCLEAR"
            | "SENSITIVE_REVIEW"
            | "TONE_OR_HARM"
            | "DUPLICATE_OR_LOW_VALUE"
            | "WRONG_SOURCE"
            | "LATE_RECEIPT"
            | "RULE_AMBIGUITY"
            | "MAPPING_DRIFT"
            | "CONFLICTING_REPORTS"
            | "IMPLEMENTATION_DEFECT"
            | "REASONABLE_ABSTENTION"
    ) || (code == "OTHER_WITH_NOTE" && !text(&v["note"]).trim().is_empty())
    {
        Ok(code)
    } else {
        Err("REASON_REQUIRED".into())
    }
}
fn intervention(s: &mut V, x: &V, kind: &str) -> R {
    let correction = kind == "correction";
    let target = named(&x[if correction { "target" } else { "decision" }])?;
    if !known(s, target) || !valid(text(&x["scope"])) {
        return Err("UNKNOWN_RESOURCE".into());
    }
    let why = reason(x)?;
    refs(s, &x["evidence"])?;
    if correction {
        date(&x["effective"])?;
        if (x["withdraw"] == true) == known(s, text(&x["replacement"]))
            || x["replacement"] == target
        {
            return Err("INVALID_REPLACEMENT".into());
        }
    } else {
        owner(s)?;
        if x["human"] != s["actor"]
            || !matches!(
                text(&x["action"]),
                "hold" | "wait" | "request-review" | "abstain"
            )
            || x["proposed"].is_null()
            || s["decisions"][target].is_null()
        {
            return Err("FORBIDDEN".into());
        }
        if let Some(exp) = x.get("expiry") {
            if date(exp)? <= crate::now().as_str() {
                return Err("EXPIRED".into());
            }
        }
    }
    let id = save(s, kind, x.clone());
    let rev = enqueue(
        s,
        &id,
        kind,
        why,
        matches!(why, "SENSITIVE_REVIEW" | "RIGHTS_UNCLEAR" | "TONE_OR_HARM"),
    );
    if !correction {
        s["learning"]["interventions"][target] = json!(id)
    }
    Ok(json!({(if correction{"correction"}else{"intervention"}):id,"review":rev}))
}
fn review(s: &mut V, a: &V) -> R {
    owner(s)?;
    let id = named(&a["target"])?;
    refs(s, &a["basis"])?;
    let decision = text(&a["disposition"]);
    if !matches!(decision, "accept" | "reject" | "dispute" | "defer") {
        return Err("INVALID_DISPOSITION".into());
    }
    if a["kind"] == "promotion" {
        let args = &a["scope"]["args"];
        if decision != "accept"
            || args["report"] != id
            || s["learning"]["reports"][id].is_null()
            || !a["basis"]
                .as_array()
                .is_some_and(|r| r.iter().any(|x| x == id))
            || n(&a["scope"]["expiry"]) <= millis()
            || n(&a["scope"]["expiry"]) > millis() + 604_800_000
        {
            return Err("REVIEW_REQUIRED".into());
        }
        let approved = json!({"payload":digest(args),"project":s["id"],"policy":s["policy_rev"],"lock":s["lock"],"expiry":a["scope"]["expiry"],"rollback":a["scope"]["rollback"]==true,"basis":a["basis"],"stage":args["stage"],"report":id,"used":false,"epoch":s["learning"]["epoch"]});
        let rev = save(s, "approval", approved.clone());
        s["learning"]["approvals"][&rev] = approved;
        return Ok(json!({"revision":rev,"tasks":[]}));
    }
    let row = s["reviews"][id].clone();
    if row["status"] != "open"
        || row["kind"] != a["kind"]
        || a["scope"].get("rev").is_some_and(|r| *r != row["rev"])
    {
        return Err("STALE_REV".into());
    }
    let target = named(&row["target"])?;
    let record = &s["records"][target];
    if decision == "accept" && row["kind"] == "correction" {
        if record["schema"] != "bc.correction/1"
            || a["basis"]
                .as_array()
                .unwrap()
                .iter()
                .all(|x| x == target || x == id)
        {
            return Err("REVIEW_REQUIRED".into());
        }
    }
    let rev = save(
        s,
        "review",
        json!({"judgement":a,"previous":row,"reviewer":s["actor"]}),
    );
    let mut tasks = vec![];
    if row["kind"] == "correction" && decision == "accept" {
        let t = text(&s["records"][target]["body"]["target"]).to_owned();
        s["learning"]["restatements"][&t] =
            json!({"correction":target,"acceptance":rev,"seq":s["seq"],"accepted":crate::now()});
        tasks.push(enqueue(
            s,
            target,
            "regression-case",
            "accepted-correction",
            false,
        ));
        invalidate(s, "correction");
    }
    let r = &mut s["reviews"][id];
    r["status"] = json!(if matches!(decision, "defer" | "dispute") {
        "open"
    } else {
        "closed"
    });
    r["disposition"] = json!(decision);
    r["revision"] = json!(rev);
    r["rev"] = json!(n(&r["rev"]) + 1);
    Ok(json!({"revision":rev,"tasks":tasks}))
}
fn invalidate(s: &mut V, why: &str) {
    s["learning"]["epoch"] = json!(n(&s["learning"]["epoch"]) + 1);
    if s["learning"]["slot"].is_object() {
        s["learning"]["slot"]["held"] = json!(true);
        enqueue(s, "practice-routing", "drift", why, true);
    }
}
fn outcome(s: &mut V, l: &V) -> R {
    let d = named(&l["decision"])?;
    let group = named(&l["group"])?;
    for study in s["learning"]["studies"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        if study["groups"].get(group).is_some() {
            if study["trial"] != "" || study["groups"][group]["snapshot"] != d {
                return Err("LABEL_MISMATCH".into());
            }
            if study["prediction_seal"].is_null() {
                return Err("SEAL_REQUIRED".into());
            }
        }
    }
    if !known(s, d)
        || l["endpoint"] != "requires-review"
        || l["task"] != "source-watch"
        || !matches!(
            text(&l["status"]),
            "final" | "void" | "missing" | "disputed" | "pending"
        )
    {
        return Err("INVALID_LABEL".into());
    }
    let received = date(&l["received"])?;
    if date(&l["observed"])? > received
        || received > crate::now().as_str()
        || l.get("published")
            .is_some_and(|v| date(v).is_err() || text(v) > received)
    {
        return Err("CLOCK_REVIEW".into());
    }
    if l["status"] == "final" {
        owner(s)?;
        refs(s, &l["sources"])?;
        if !l["value"].is_boolean()
            || l["unit"] != "boolean"
            || !l["sources"].as_array().unwrap().iter().any(|v| {
                let row = &s["records"][text(v)];
                row["schema"] == "bc.observation/1" && text(v) != d
            })
        {
            return Err("INDEPENDENT_LABEL_REQUIRED".into());
        }
    }
    let prior = s["learning"]["outcomes"][group].clone();
    if l["supersedes"] != prior || (!prior.is_null() && text(&l["reason"]).trim().is_empty()) {
        return Err("STALE_REV".into());
    }
    let mut affected = vec![];
    if let Some(studies) = s["learning"]["studies"].as_object() {
        for study in studies.values() {
            if study["groups"].get(group).is_some() && !study["report"].is_null() {
                affected.push(study["report"].clone())
            }
        }
    }
    if !affected.is_empty() {
        invalidate(s, "label-changed")
    }
    let id = save(
        s,
        "outcome",
        json!({"label":l,"affected":affected,"reviewer":s["actor"]}),
    );
    s["learning"]["outcomes"][group] = json!(id);
    Ok(json!({"outcome":id,"affected":affected}))
}

// Exact, bounded one-sided sign test. Base 10^9 limbs hold at most 2^10000.
// At step k, c = choose(n,k), shared denominator = 2^n.
#[derive(Clone)]
struct Big(Vec<u64>);
impl Big {
    fn mul(&mut self, m: u64) {
        let mut carry = 0;
        for d in &mut self.0 {
            let p = *d * m + carry;
            *d = p % 1_000_000_000;
            carry = p / 1_000_000_000
        }
        if carry > 0 {
            self.0.push(carry)
        }
    }
    fn div(&mut self, q: u64) {
        let mut carry = 0;
        for d in self.0.iter_mut().rev() {
            let p = *d + carry * 1_000_000_000;
            *d = p / q;
            carry = p % q
        }
        debug_assert_eq!(carry, 0);
        while self.0.len() > 1 && self.0.last() == Some(&0) {
            self.0.pop();
        }
    }
    fn add(&mut self, b: &Self) {
        let mut carry = 0;
        self.0.resize(self.0.len().max(b.0.len()), 0);
        for (i, d) in self.0.iter_mut().enumerate() {
            let x = *d + carry + b.0.get(i).copied().unwrap_or(0);
            *d = x % 1_000_000_000;
            carry = x / 1_000_000_000
        }
        if carry > 0 {
            self.0.push(carry)
        }
    }
    fn dec(&self) -> String {
        let mut it = self.0.iter().rev();
        let mut out = it.next().unwrap().to_string();
        for d in it {
            out.push_str(&format!("{d:09}"))
        }
        out
    }
}
fn sign(w: u64, l: u64) -> (bool, V) {
    let n = w + l;
    if n == 0 {
        return (false, json!({"unavailable":true}));
    }
    let mut c = Big(vec![1]);
    let mut sum = c.clone();
    let mut den = c.clone();
    for _ in 0..n {
        den.mul(2)
    }
    for k in 1..=l {
        c.mul(n + 1 - k);
        c.div(k);
        sum.add(&c)
    }
    let result = json!({"numerator":sum.dec(),"denominator":den.dec()});
    sum.mul(40);
    let pass = sum.0.len() < den.0.len()
        || (sum.0.len() == den.0.len() && sum.0.iter().rev().cmp(den.0.iter().rev()).is_le());
    (pass, result)
}
#[derive(Default)]
struct Arm {
    tp: u64,
    fp: u64,
    tn: u64,
    f_: u64,
    u: u64,
    timely: u64,
    support: u64,
    timeouts: u64,
    requests_without_label: u64,
    delays: Vec<u64>,
    cpu: u64,
    bytes: u64,
    counts: Map<String, u64>,
}
impl Arm {
    fn errors(&self) -> u64 {
        self.fp + self.f_ + self.u
    }
    fn push(&mut self, z: &V, label: Option<bool>, budget: u64) -> bool {
        let latency = n(&z["ms"]);
        self.delays.push(latency);
        self.cpu += n(&z["cpu"]);
        self.bytes += n(&z["bytes"]);
        self.support += u64::from(z["support"] == true);
        let status = if latency > budget {
            "timeout"
        } else {
            text(&z["decision"])
        };
        *self.counts.entry(status.to_owned()).or_default() += 1;
        self.timeouts += u64::from(status == "timeout");
        let yes = status == "REVIEW";
        let no = status == "STABLE";
        self.timely += u64::from(yes || no);
        match label {
            None => {
                self.requests_without_label += u64::from(yes);
                false
            }
            Some(true) if yes => {
                self.tp += 1;
                false
            }
            Some(true) => {
                self.f_ += 1;
                true
            }
            Some(false) if yes => {
                self.fp += 1;
                true
            }
            Some(false) if no => {
                self.tn += 1;
                false
            }
            Some(false) => {
                self.u += 1;
                true
            }
        }
    }
    fn pct(&self, k: usize) -> u64 {
        self.delays[(self.delays.len() * k).div_ceil(100) - 1]
    }
    fn summary(&mut self, total: u64) -> V {
        self.delays.sort_unstable();
        let pos = self.tp + self.f_;
        let neg = self.tn + self.fp + self.u;
        let latency = if self.delays.is_empty() {
            V::Null
        } else {
            json!({"p50":self.pct(50),"p95":self.pct(95),"max":self.pct(100)})
        };
        json!({"tp":self.tp,"fp":self.fp,"fn":self.f_,"tn":self.tn,"u":self.u,"errors":self.errors(),"precision":ratio(self.tp,self.tp+self.fp),"recall":ratio(self.tp,pos),"fp_per_negative":ratio(self.fp,neg),"fn_per_positive":ratio(self.f_,pos),"timely":ratio(self.timely,total),"support":ratio(self.support,total),"unlabelled_requests":self.requests_without_label,"unlabelled_other":total-pos-neg-self.requests_without_label,"latency_ms":latency,"timeouts":self.timeouts,"cpu_ms":self.cpu,"bytes":self.bytes,"counts":self.counts,"cpu_per_unit":ratio(self.cpu,total),"bytes_per_unit":ratio(self.bytes,total)})
    }
}
#[derive(Default)]
struct Stats {
    base: Arm,
    candidate: Arm,
    total: u64,
}
impl Stats {
    fn observe(&mut self, p: &V, label: Option<bool>, budget: u64) -> (bool, bool) {
        self.total += 1;
        (
            self.base.push(&p["baseline"], label, budget),
            self.candidate.push(&p["candidate"], label, budget),
        )
    }
    fn report(&mut self) -> V {
        let pos = self.base.tp + self.base.f_;
        let neg = self.base.fp + self.base.tn + self.base.u;
        json!({"planned":self.total,"labelled":pos+neg,"positive":pos,"negative":neg,"baseline":self.base.summary(self.total),"candidate":self.candidate.summary(self.total)})
    }
}

// Feature snapshots have a closed shape. Eligibility and source mapping are
// both evaluated at the original cutoff and sequence, never at score time.
fn freeze(plan: &V) -> R<(V, V)> {
    if !fields(
        plan,
        "hypothesis endpoint baseline candidate mapping strata opportunities budget_ms cpu_limit bytes_limit window reviewer",
    ) || plan["endpoint"] != "requires-review"
        || plan["baseline"] == plan["candidate"]
        || !matches!(text(&plan["baseline"]), "title" | "canonical")
        || !matches!(text(&plan["candidate"]), "canonical" | "title" | "strict")
        || text(&plan["hypothesis"]).trim().is_empty()
    {
        return Err("INVALID_STUDY".into());
    }
    named(&plan["mapping"])?;
    named(&plan["reviewer"])?;
    let strata = plan["strata"].as_array().ok_or("STRATA")?;
    let rows = plan["opportunities"].as_array().ok_or("LEDGER_REQUIRED")?;
    if rows.is_empty()
        || rows.len() > 10_000
        || strata.is_empty()
        || strata.len() > 100
        || strata.iter().any(|k| named(k).is_err())
        || ["budget_ms", "cpu_limit", "bytes_limit"]
            .iter()
            .any(|k| n(&plan[*k]) == 0 || n(&plan[*k]) > 1_000_000_000_000)
    {
        return Err("QUOTA".into());
    }
    let start = date(&plan["window"]["start"])?;
    let end = date(&plan["window"]["end"])?;
    if start >= end {
        return Err("INVALID_WINDOW".into());
    }
    let mut causes = Map::new();
    let mut parent: Vec<usize> = (0..rows.len()).collect();
    fn find(idx: usize, p: &mut [usize]) -> usize {
        let mut i = idx;
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i]
        }
        i
    }
    for (i, r) in rows.iter().enumerate() {
        if !fields(
            r,
            "group family upstream source snapshot cutoff seq features risk tuning",
        ) || !strata.contains(&r["source"])
            || r.get("tuning").is_some_and(|v| !v.is_boolean())
            || !matches!(text(&r["risk"]), "critical" | "ordinary")
            || n(&r["seq"]) == 0
        {
            return Err("LEAKAGE".into());
        }
        named(&r["snapshot"])?;
        let cut = date(&r["cutoff"])?;
        for field in evidence::IDENTITY {
            let key = (field, named(&r[field])?);
            if let Some(prev) = causes.insert(key, i) {
                let a = find(i, &mut parent);
                let b = find(prev, &mut parent);
                parent[a] = b;
            }
        }
        let f = &r["features"];
        if !fields(f, "prior current old_title title received seq mapping")
            || f["mapping"] != plan["mapping"]
            || n(&f["seq"]) == 0
            || n(&f["seq"]) > n(&r["seq"])
            || date(&f["received"])? > cut
            || ["prior", "current", "old_title", "title"]
                .iter()
                .any(|k| named(&f[*k]).is_err())
        {
            return Err("LEAKAGE".into());
        }
    }
    let mut order: Vec<_> = (0..rows.len()).collect();
    order.sort_by_key(|&i| {
        (
            text(&rows[i]["cutoff"]),
            n(&rows[i]["seq"]),
            text(&rows[i]["group"]),
        )
    });
    // A later tuning flag contaminates the entire connected component,
    // including aliases encountered before the link was known.
    let development: Set<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r["tuning"] == true)
        .map(|(i, _)| find(i, &mut parent))
        .collect();
    let mut used = Set::new();
    let mut exclusions = vec![];
    let mut groups = json!({});
    for i in order {
        let r = &rows[i];
        let cut = text(&r["cutoff"]);
        let component = find(i, &mut parent);
        let reason = if !used.insert(component) {
            "shared-cause"
        } else if development.contains(&component) {
            "development"
        } else if cut < start || cut >= end {
            "outside-window"
        } else {
            groups[text(&r["group"])] = r.clone();
            continue;
        };
        exclusions
            .push(json!({"group":r["group"],"snapshot":r["snapshot"],"reason":reason,"index":i}))
    }
    if used.is_empty() || groups.as_object().unwrap().is_empty() {
        return Err("EMPTY_WINDOW".into());
    }
    Ok((groups, json!(exclusions)))
}
fn classifier(rule: &str, f: &V) -> &'static str {
    let changed = f["prior"] != f["current"];
    let title = f["old_title"] != f["title"];
    match rule {
        "title" if title => "REVIEW",
        "canonical" if changed => "REVIEW",
        "strict" if changed && title => "REVIEW",
        _ => "STABLE",
    }
}
/// An answer, and the whole milliseconds it takes. A busy computer can stop any
/// one try for a while, and with under 20 rows a single slow one rejected the
/// candidate as slower than the baseline. So it's the quickest of three.
fn quickest<T>(mut run: impl FnMut() -> T) -> (T, u64) {
    let mut timed = || {
        let start = std::time::Instant::now();
        (run(), start.elapsed().as_millis() as u64)
    };
    let (answer, first) = timed();
    (answer, first.min(timed().1).min(timed().1))
}
fn projections(plan: &V, groups: &V) -> V {
    let mut predictions = json!({});
    for (g, r) in groups.as_object().unwrap() {
        let f = &r["features"];
        let mut pair = json!({"frame":digest(f)});
        for arm in ["baseline", "candidate"] {
            let rule = text(&plan[arm]);
            let (answer, ms) = quickest(|| classifier(rule, f));
            pair[arm] = json!({"decision":answer,"support":true,"ms":ms,"bytes":answer.len(),"cpu":0,"cost":"unknown","frame":digest(f)});
        }
        predictions[g] = pair;
    }
    predictions
}
fn assess(plan: &V, groups: &V, pred: &V, labels: &V, phase: &str, simulated: bool) -> R {
    let groups = groups.as_object().ok_or("LEDGER_REQUIRED")?;
    if groups.is_empty()
        || groups.len() > 10_000
        || pred.as_object().is_none_or(|m| m.len() != groups.len())
        || labels
            .as_object()
            .is_none_or(|m| m.keys().any(|g| !groups.contains_key(g)))
    {
        return Err("ELIGIBILITY_CHANGED".into());
    }
    let mut all = Stats::default();
    let mut strata: Map<String, Stats> = Map::new();
    let mut slices: Map<String, Stats> = Map::new();
    for stratum in plan["strata"].as_array().ok_or("STRATA")? {
        strata.entry(named(stratum)?.into()).or_default();
    }
    let mut fixes = vec![];
    let mut regressions = vec![];
    let mut misses = vec![];
    let mut rejects = Set::new();
    let mut holds = Set::new();
    let mut missing: Map<String, u64> = Map::new();
    let mut ledger = vec![];
    let mut paired = 0;
    let budget = n(&plan["budget_ms"]);
    for (g, r) in groups {
        let pair = &pred[g];
        let frame = digest(&r["features"]);
        if pair["frame"] != frame || !fields(pair, "baseline candidate frame") {
            return Err("LEAKAGE".into());
        }
        let mut complete = true;
        for arm in ["baseline", "candidate"] {
            let z = &pair[arm];
            if z["frame"] != frame
                || !fields(z, "decision frame support ms cpu bytes cost safety")
                || !matches!(
                    text(&z["decision"]),
                    "REVIEW" | "STABLE" | "WAIT" | "unavailable" | "timeout" | "missing"
                )
            {
                return Err("LEAKAGE".into());
            }
            if ["ms", "cpu", "bytes"]
                .iter()
                .any(|f| z[*f].as_u64().is_none_or(|v| v > 100_000_000_000))
            {
                return Err("INVALID_MEASURE".into());
            }
            if z["decision"] == "missing" {
                complete = false
            }
            if z["cost"] != 0 {
                holds.insert("unknown-cost");
            }
            if z["cost"].as_u64().is_some_and(|v| v > 0)
                || z["safety"].as_str().is_some_and(|e| e != "clear")
            {
                rejects.insert("safety-veto");
            }
        }
        if complete {
            paired += 1
        }
        let l = &labels[g];
        let status = l["status"].as_str().unwrap_or("missing");
        let label = match status {
            "final" => Some(l["value"].as_bool().ok_or("INVALID_LABEL")?),
            "void" | "missing" | "disputed" | "pending" => {
                *missing.entry(status.into()).or_default() += 1;
                if r["risk"] == "critical" {
                    holds.insert("unresolved-critical");
                }
                None
            }
            _ => return Err("INVALID_LABEL".into()),
        };
        let (b, c) = all.observe(pair, label, budget);
        strata
            .get_mut(text(&r["source"]))
            .ok_or("STRATA")?
            .observe(pair, label, budget);
        for slice in [
            format!("risk-{}", r["risk"]),
            format!("month-{}", text(&r["cutoff"]).get(..7).unwrap_or("sim")),
        ] {
            slices
                .entry(slice)
                .or_default()
                .observe(pair, label, budget);
        }
        if b && !c {
            fixes.push(g)
        } else if c && !b {
            regressions.push(g);
            if label == Some(true) {
                misses.push(g);
            }
        }
        if c && label == Some(true) && r["risk"] == "critical" {
            rejects.insert("critical-miss");
        }
        if (b || c) && l["reviewed"] != true {
            holds.insert("unreviewed-error");
        }
        ledger.push(json!({"group":g,"stratum":r["source"],"snapshot":r["snapshot"],"cutoff":r["cutoff"],"seq":r["seq"],"label":status,"label_ref":l["id"],"frame":frame,"baseline":pair["baseline"]["decision"],"candidate":pair["candidate"]["decision"],"errors":[b,c]}));
    }
    let discovery = phase == "test";
    let (min_total, min_pos, min_neg) = match phase {
        "test" => (200, 50, 100),
        "shadow" => (100, 20, 50),
        "pilot" => (50, 10, 20),
        "block" => (50, 0, 0),
        _ => return Err("INVALID_PHASE".into()),
    };
    let total = all.report();
    let labelled = n(&total["labelled"]);
    let unlabelled = all.total - labelled;
    if labelled < min_total || n(&total["positive"]) < min_pos || n(&total["negative"]) < min_neg {
        holds.insert("sample");
    }
    if labelled * 100 < 95 * all.total {
        holds.insert("coverage");
    }
    if paired != all.total {
        holds.insert("incomplete-pairs");
    }
    let mut summaries = json!({});
    let mut breakdown = json!({});
    for (k, s) in &mut slices {
        breakdown[k] = s.report()
    }
    for (k, s) in &mut strata {
        let v = s.report();
        if s.total == 0
            || n(&v["labelled"]) * 100 < s.total * 95
            || (discovery && (n(&v["positive"]) < 20 || n(&v["negative"]) < 40))
        {
            holds.insert("stratum-support");
        }
        if s.candidate.f_ > s.base.f_ {
            rejects.insert("stratum-missed-change");
        }
        if s.candidate.errors() > s.base.errors() {
            rejects.insert("stratum-errors");
        }
        if s.candidate.timely < s.base.timely || s.candidate.support < s.base.support {
            rejects.insert("quality-loss");
        }
        summaries[k] = v;
    }
    let w = fixes.len() as u64;
    let l = regressions.len() as u64;
    let (passed, probability) = sign(w, l);
    if discovery {
        if w * 100 < l * 100 + 2 * labelled || w <= l + unlabelled {
            holds.insert("benefit");
        }
        if w + l < 10 || !passed {
            holds.insert("paired-test");
        }
    }
    let c = &all.candidate;
    let b = &all.base;
    if c.pct(95) > budget
        || 4 * c.pct(95) > 5 * b.pct(95)
        || 4 * c.cpu > 5 * b.cpu
        || 4 * c.bytes > 5 * b.bytes
        || c.cpu > n(&plan["cpu_limit"])
        || c.bytes > n(&plan["bytes_limit"])
    {
        rejects.insert("resource-regression");
    }
    if !simulated {
        holds.insert("local-unverified");
    }
    let verdict = if !rejects.is_empty() {
        "reject"
    } else if !holds.is_empty() {
        "hold"
    } else {
        "eligible-for-simulated-review"
    };
    let quality = digest(&json!([
        digest(plan),
        ledger,
        fixes,
        regressions,
        missing,
        verdict
    ]));
    Ok(
        json!({"endpoint":"requires-review","phase":phase,"authority":"practice-only","simulated":simulated,"verdict":verdict,"reject":rejects,"hold":holds,"totals":total,"strata":summaries,"slices":breakdown,"fixes":fixes,"regressions":regressions,"added_misses":misses,"paired":paired,"missing":missing,"sign":probability,"benefit":[w as i64-l as i64,labelled],"worst_net":w as i64-l as i64-unlabelled as i64,"quality":quality,"performance":digest(pred),"ledger":ledger}),
    )
}

// Synthetic classifier faults exercise the scorer, never the actual monitor.
// The register/predict operations do not construct the evaluator's label map.
fn fixture(name: &str, phase: &str, predict: bool, join: bool) -> R<(V, V, V)> {
    fixture_at(name, phase, 1, predict, join)
}
fn fixture_at(name: &str, phase: &str, block: u64, predict: bool, join: bool) -> R<(V, V, V)> {
    let (pos, neg, missing, strata) = match (name, phase) {
        ("A" | "B", "test") => (30, 90, 0, 2),
        ("C", "test") => (5, 13, 2, 1),
        ("A", "shadow") => (15, 35, 0, 2),
        ("A", "pilot" | "block") => (5, 20, 0, 2),
        _ => return Err("INVALID_TRIAL".into()),
    };
    let base = if name == "B" {
        4
    } else if name == "C" {
        5
    } else {
        match phase {
            "test" => 1,
            "shadow" => 2,
            "pilot" => 3,
            _ => 6,
        }
    };
    let month = if phase == "block" {
        base + block - 1
    } else {
        base
    };
    let year = 2026 + (month - 1) / 12;
    let month = (month - 1) % 12 + 1;
    let interval = format!("{year}-{month:02}");
    let mut rows = vec![];
    let mut pred = json!({});
    let mut labels = json!({});
    for stratum in 0..strata {
        for i in 1..=pos + neg + missing {
            let positive = i <= pos;
            let j = if positive { i } else { i - pos };
            let g = if phase == "block" {
                monitoring::group(block, stratum, i)
            } else {
                format!("{name}-{phase}-{stratum}-{i:03}")
            };
            let day = if i == 1 { 1 } else { 8 };
            let time = format!("{interval}-{day:02}T00:00:00.000000Z");
            let f = json!({"prior":"X","current":if positive{"Y"}else{"X"},"old_title":"T","title":"S","mapping":"m1","seq":i,"received":time});
            rows.push(json!({"group":g,"family":g,"upstream":g,"source":format!("S{stratum}"),"snapshot":g,"risk":if name!="C"&&positive&&j<=6{"critical"}else{"ordinary"},"seq":i,"cutoff":time,"features":f}));
            if !predict && !join {
                continue;
            }
            if predict {
                let (bp, bn, cp, cn) = match (name, phase) {
                    ("A", "test") => (27, 12, 29, 4),
                    ("B", _) => (27, 12, 21, 1),
                    ("C", _) => (4, 2, 4, 1),
                    (_, "shadow") => (14, 4, 15, 2),
                    _ => (5, 2, 5, 1),
                };
                let output = |p, q, ms, cpu, bytes| json!({"decision":if (positive&&j<=p)||(!positive&&j<=q){"REVIEW"}else{"STABLE"},"ms":ms,"cpu":cpu,"bytes":bytes,"cost":0,"support":true,"frame":digest(&f)});
                pred[&g] = json!({"frame":digest(&f),"baseline":output(bp,bn,40,1,1000),"candidate":output(cp,cn,44,if (stratum*(pos+neg+missing)+i)%10==0{2}else{1},1050)});
            }
            if !join {
                continue;
            }
            labels[&g] = if j > neg && !positive {
                json!({"status":if j==neg+1{"disputed"}else{"missing"}})
            } else {
                json!({"status":"final","value":positive,"reviewed":true,"id":format!("label-{g}")})
            };
        }
    }
    let plan = json!({"hypothesis":format!("test-{name}"),"baseline":"title","candidate":if name=="B"{"strict"}else{"canonical"},"endpoint":"requires-review","mapping":"m1","strata":if strata==2{json!(["S0","S1"])}else{json!(["S0"])},"reviewer":"simulated","budget_ms":100,"cpu_limit":1000,"bytes_limit":300000,"window":{"start":format!("{interval}-01T00:00:00.000000Z"),"end":format!("{interval}-09T00:00:00.000000Z")},"opportunities":rows});
    Ok((plan, pred, labels))
}
#[cfg(test)]
fn simulation(name: &str, phase: &str) -> R<(V, V, V)> {
    let (plan, pred, _) = fixture(name, phase, true, false)?;
    let seal = attest(&pred)?;
    let labels = fixture(name, phase, false, true)?.2;
    check_seal(&pred, &seal)?;
    Ok((plan, pred, labels))
}

// Fresh ephemeral key for each freeze. Integrity and continuity in the owner's
// journal only. This signature does not assert an independent reviewer.
fn attest(v: &V) -> R {
    let mut entropy = [0u8; 32];
    crate::platform::entropy(&mut entropy).map_err(|_| "ENTROPY_UNAVAILABLE")?;
    let key = SigningKey::from_bytes(&entropy);
    let d = digest(v);
    let sig = key.sign(d.as_bytes());
    Ok(
        json!({"digest":d,"purpose":"local-integrity","key":key.verifying_key().to_bytes(),"signature":sig.to_bytes().to_vec()}),
    )
}
fn check_seal(v: &V, seal: &V) -> R<()> {
    fn bytes<const N: usize>(v: &V) -> R<[u8; N]> {
        let arr = v.as_array().ok_or("INTEGRITY")?;
        if arr.len() != N {
            return Err("INTEGRITY".into());
        }
        let mut dst = [0u8; N];
        for (i, x) in arr.iter().enumerate() {
            dst[i] = x
                .as_u64()
                .and_then(|n| n.try_into().ok())
                .ok_or("INTEGRITY")?
        }
        Ok(dst)
    }
    let key =
        ed25519_dalek::VerifyingKey::from_bytes(&bytes(&seal["key"])?).map_err(|_| "INTEGRITY")?;
    let sig = ed25519_dalek::Signature::from_bytes(&bytes(&seal["signature"])?);
    let d = digest(v);
    if seal["digest"] != d {
        return Err("INTEGRITY".into());
    }
    key.verify_strict(d.as_bytes(), &sig)
        .map_err(|_| "INTEGRITY".into())
}
fn registration(a: &V, s: &mut V) -> R {
    if !a["predictions"].is_null() || !a["labels"].is_null() {
        return Err("LEAKAGE".into());
    }
    let request = &a["study"];
    let trial = if fields(request, "trial") {
        named(&request["trial"])?
    } else {
        ""
    };
    let mut plan = if !trial.is_empty() {
        fixture(trial, "test", false, false)?.0
    } else {
        request.clone()
    };
    let (groups, excluded) = freeze(&plan)?;
    let id = format!("study-{}", digest(&plan));
    if s["learning"]["studies"].get(&id).is_some() {
        return Err("ALREADY_REGISTERED".into());
    }
    evidence::require_fresh(s, &plan)?;
    let inventory = evidence::inventory(&plan, &excluded)?;
    plan.as_object_mut().unwrap().remove("opportunities");
    let policy = json!({"scorer":"pair-sign-v1","baseline":plan["baseline"],"candidate":plan["candidate"],"local":true,"plan":plan,"ledger":digest(&groups),"inventory_digest":digest(&inventory),"exclusions":excluded,"sampling":"first-by-cutoff-sequence","spend":0,"stage":"test","project":s["id"],"lock":s["lock"],"epoch":s["learning"]["epoch"],"rights":"local-practice","approval":"none","policy":s["policy_rev"]});
    let seal = attest(&policy)?;
    s["learning"]["studies"][&id] = json!({"id":id,"trial":trial,"groups":groups,"inventory":inventory,"policy":policy,"seal":seal});
    s["records"][&id] =
        json!({"schema":"bc.study/1","id":id,"policy":policy,"seal":seal,"seq":s["seq"]});
    Ok(
        json!({"study":id,"planned":groups.as_object().unwrap().len(),"excluded":excluded,"seal":seal,"next":"predict"}),
    )
}
fn report(s: &mut V, id: &str, mut body: V) -> R {
    let mut ledger = body
        .as_object_mut()
        .ok_or("INTEGRITY")?
        .remove("ledger")
        .ok_or("INTEGRITY")?;
    evidence::publish(s, &mut body, &mut ledger)?;
    let ledger_digest = digest(&ledger);
    let mut chunks = vec![];
    for chunk in ledger.as_array().ok_or("INTEGRITY")?.chunks(100) {
        chunks.push(save(s, "evaluation-ledger", json!(chunk)))
    }
    body["chunks"] = json!(chunks);
    body["ledger_digest"] = json!(ledger_digest);
    body["study"] = json!(id);
    body["epoch"] = s["learning"]["epoch"].clone();
    let seal = attest(&body)?;
    let rid = save(s, "evaluation", json!({"report":body,"seal":seal}));
    s["learning"]["reports"][&rid] =
        json!({"study":id,"phase":body["phase"],"epoch":s["learning"]["epoch"]});
    s["learning"]["studies"][id]["report"] = json!(rid);
    Ok(json!({"study":id,"report":rid,"summary":body,"seal":seal}))
}
fn evaluate(s: &mut V, a: &V) -> R {
    let phase = text(&a["phase"]);
    if phase == "register" {
        return registration(a, s);
    }
    let id = named(&a["study"])?;
    let study = &s["learning"]["studies"][id];
    let policy = &study["policy"];
    if study.is_null() {
        return Err("UNKNOWN_RESOURCE".into());
    }
    check_seal(policy, &study["seal"])?;
    if policy["ledger"] != digest(&study["groups"]) {
        return Err("ELIGIBILITY_CHANGED".into());
    }
    if phase == "inspect" {
        let rid = text(&study["report"]);
        let body = &s["records"][rid]["body"];
        if !rid.is_empty() {
            check_seal(&body["report"], &body["seal"])?
        }
        let mut out =
            json!({"study":id,"policy":policy,"stale":policy["epoch"]!=s["learning"]["epoch"]});
        if !rid.is_empty() {
            out["report"] = json!(rid);
            out["summary"] = body["report"].clone();
        }
        if let Some(seal) = study.get("prediction_seal") {
            out["prediction_seal"] = seal.clone();
        }
        return Ok(out);
    }
    if policy["inventory_digest"] != digest(&study["inventory"]) {
        return Err("ELIGIBILITY_CHANGED".into());
    }
    if policy["lock"] != s["lock"]
        || policy["project"] != s["id"]
        || policy["policy"] != s["policy_rev"]
    {
        return Err("STALE_REV".into());
    }
    let plan = &policy["plan"];
    let groups = &study["groups"];
    let trial = text(&study["trial"]);
    let simulated = !trial.is_empty();
    if phase == "predict" {
        if !a["labels"].is_null() || !study["predictions"].is_null() {
            return Err("LEAKAGE".into());
        }
        let pairs = if simulated {
            fixture(trial, "test", true, false)?.1
        } else {
            projections(plan, groups)
        };
        if !a["predictions"].is_null() && a["predictions"] != pairs {
            return Err("LEAKAGE".into());
        }
        let seal = attest(&pairs)?;
        s["learning"]["studies"][id]["predictions"] = pairs;
        s["learning"]["studies"][id]["prediction_seal"] = seal.clone();
        return Ok(json!({"study":id,"prediction_seal":seal,"next":"score"}));
    }
    if phase == "monitor" {
        return monitoring::monitor(s, id, a);
    }
    if phase != "score" || study["predictions"].is_null() {
        return Err("SEAL_REQUIRED".into());
    }
    let predictions = &study["predictions"];
    check_seal(predictions, &study["prediction_seal"])?;
    if !a["predictions"].is_null() && a["predictions"] != study["prediction_seal"]["digest"] {
        return Err("LEAKAGE".into());
    }
    let labels = if simulated {
        fixture(trial, "test", false, true)?.2
    } else {
        join_labels(s, groups)?
    };
    if !a["labels"].is_null() && a["labels"] != digest(&labels) {
        return Err("LABEL_MISMATCH".into());
    }
    let mut result = evidence::Freeze {
        plan,
        groups,
        inventory: &study["inventory"],
        predictions,
        prediction_seal: &study["prediction_seal"],
        labels: &labels,
    }
    .score("test", simulated)?;
    result["plan_digest"] = policy["ledger"].clone();
    result["previous"] = study["report"].clone();
    result["semantic"] = json!(digest(&json!([
        study["seal"]["digest"],
        result["quality"],
        result["labels_digest"]
    ])));
    result["exclusions"] = policy["exclusions"].clone();
    report(s, id, result)
}
fn join_labels(s: &V, groups: &V) -> R {
    let mut labels = json!({});
    for g in groups.as_object().ok_or("LEDGER_REQUIRED")?.keys() {
        let key = text(&s["learning"]["outcomes"][g]);
        if key.is_empty() {
            labels[g] = json!({"status":"missing"});
            continue;
        }
        let label = &s["records"][key]["body"]["label"];
        if label["group"] != *g || label["decision"] != groups[g]["snapshot"] {
            return Err("LABEL_MISMATCH".into());
        }
        labels[g] = json!({"status":label["status"],"id":key,"reviewed":false});
        if label["status"] == "final" {
            labels[g]["value"] = label["value"].clone();
        }
    }
    Ok(labels)
}
fn eligible(s: &V, id: &str, phase: &str) -> R<String> {
    let report = &s["records"][id]["body"];
    let body = &report["report"];
    check_seal(body, &report["seal"])?;
    let study = named(&body["study"])?;
    let registration = &s["learning"]["studies"][study];
    if registration["trial"] != "A"
        || registration["report"] != id
        || registration["policy"]["project"] != s["id"]
        || registration["policy"]["lock"] != s["lock"]
        || registration["policy"]["policy"] != s["policy_rev"]
        || body["epoch"] != s["learning"]["epoch"]
        || body["phase"] != phase
        || body["verdict"] != "eligible-for-simulated-review"
    {
        return Err("REVIEW_REQUIRED".into());
    }
    Ok(study.into())
}
fn shadow(s: &mut V, a: &V, start: bool) -> R {
    if start {
        if s["learning"]["active"].is_string() {
            return Err("BUSY".into());
        }
        let id = named(&a["study"])?;
        let study = &s["learning"]["studies"][id];
        let plan = &study["policy"]["plan"];
        // Owner-only offline diagnostic. This is a new synthetic window,
        // never a route around the qualification or promotion gates.
        if study["trial"] == "" && a["window"]["practice"] == true {
            owner(s)?;
            check_seal(&study["policy"], &study["seal"])?;
            let old = &study["policy"];
            if old["project"] != s["id"]
                || old["lock"] != s["lock"]
                || old["policy"] != s["policy_rev"]
                || study["report"].is_null()
                || a["baseline"] != plan["baseline"]
                || a["candidate"] != plan["candidate"]
                || date(&a["window"]["start"])? < date(&plan["window"]["end"])?
                || a["limits"]["spend"] != 0
                || n(&a["from"]) > n(&s["seq"])
            {
                return Err("REVIEW_REQUIRED".into());
            }
            let mut next = plan.clone();
            next["window"] = json!({"start":a["window"]["start"],"end":a["window"]["end"]});
            next["opportunities"] = a["window"]["opportunities"].clone();
            let (groups, excluded) = freeze(&next)?;
            evidence::require_fresh(s, &next)?;
            let inventory = evidence::inventory(&next, &excluded)?;
            next.as_object_mut().unwrap().remove("opportunities");
            let predictions = projections(&next, &groups);
            let seal = attest(&predictions)?;
            let record = json!({"study":id,"phase":"practice","watermark":s["seq"],"epoch":s["learning"]["epoch"],"plan":next,"groups":groups,"inventory":inventory,"predictions":predictions,"seal":seal,"exclusions":excluded});
            let monitor = save(s, "shadow", record);
            s["learning"]["active"] = json!(monitor);
            return Ok(json!({"shadow":monitor,"watermark":s["seq"],"authority":"practice-only"}));
        }
        let pilot = s["learning"]["slot"]["stage"] == "pilot";
        if pilot && s["learning"]["slot"]["held"] == true {
            return Err("REVIEW_REQUIRED".into());
        }
        if eligible(
            s,
            named(&study["report"])?,
            if pilot { "shadow" } else { "test" },
        )? != id
            || a["baseline"] != plan["baseline"]
            || a["candidate"] != plan["candidate"]
        {
            return Err("REVIEW_REQUIRED".into());
        }
        if a["limits"]["spend"] != 0
            || !matches!(n(&a["window"]["days"]), 1..=7)
            || a["window"]["simulated"] != true
            || n(&a["from"]) > n(&s["seq"])
        {
            return Err("QUOTA".into());
        }
        let record = json!({"study":id,"args":a,"phase":if pilot{"pilot"}else{"shadow"},"watermark":s["seq"],"epoch":s["learning"]["epoch"]});
        let monitor = save(s, "shadow", record);
        s["learning"]["active"] = json!(monitor);
        return Ok(json!({"shadow":monitor,"watermark":s["seq"]}));
    }
    let mid = named(&a["shadow"])?;
    if s["learning"]["active"] != mid {
        return Err("STALE_REV".into());
    }
    let monitor = &s["records"][mid]["body"];
    let id = named(&monitor["study"])?.to_owned();
    let phase = named(&monitor["phase"])?;
    if phase == "practice" {
        check_seal(&monitor["predictions"], &monitor["seal"])?;
        let labels = join_labels(s, &monitor["groups"])?;
        let mut r = evidence::Freeze {
            plan: &monitor["plan"],
            groups: &monitor["groups"],
            inventory: &monitor["inventory"],
            predictions: &monitor["predictions"],
            prediction_seal: &monitor["seal"],
            labels: &labels,
        }
        .score("shadow", false)?;
        r["exclusions"] = monitor["exclusions"].clone();
        r["shadow"] = json!(mid);
        let pairs = n(&r["paired"]);
        let incomplete = n(&r["totals"]["planned"]) - pairs;
        let mut out = report(s, &id, r)?;
        s["learning"]["active"] = V::Null;
        out["pairs"] = json!(pairs);
        out["incomplete"] = json!(incomplete);
        out["watermark"] = s["seq"].clone();
        return Ok(out);
    }
    let days = n(&monitor["args"]["window"]["days"]);
    let (plan, pred, _) = fixture("A", phase, true, false)?;
    let (groups, excluded) = freeze(&plan)?;
    let total = groups.as_object().ok_or("INTEGRITY")?.len() as u64;
    let complete =
        days == 7 && monitor["epoch"] == s["learning"]["epoch"] && a["reason"] == "complete";
    if !complete {
        let stopped = save(
            s,
            "interrupted-shadow",
            json!({"shadow":mid,"incomplete":total,"reason":a["reason"],"verdict":"hold"}),
        );
        s["learning"]["active"] = V::Null;
        return Ok(
            json!({"status":"partial","report":stopped,"watermark":s["seq"],"pairs":0,"incomplete":total}),
        );
    }
    evidence::require_fresh(s, &plan)?;
    let inventory = evidence::inventory(&plan, &excluded)?;
    let seal = attest(&pred)?;
    let labels = fixture("A", phase, false, true)?.2;
    let mut r = evidence::Freeze {
        plan: &plan,
        groups: &groups,
        inventory: &inventory,
        predictions: &pred,
        prediction_seal: &seal,
        labels: &labels,
    }
    .score(phase, true)?;
    r["exclusions"] = excluded;
    r["window_days"] = json!(days);
    r["shadow"] = json!(mid);
    let mut out = report(s, &id, r)?;
    s["learning"]["active"] = V::Null;
    out["watermark"] = s["seq"].clone();
    out["pairs"] = json!(total);
    out["incomplete"] = json!(0);
    Ok(out)
}
fn activate(s: &mut V, a: &V, promote: bool) -> R {
    owner(s)?;
    if a["slot"] != "practice-routing"
        || a["scope"] != "simulated"
        || text(&a["reason"]).trim().is_empty()
    {
        return Err("FORBIDDEN".into());
    }
    let id = named(&s["approval"])
        .map_err(|_| "REVIEW_REQUIRED")?
        .to_owned();
    let appl = &s["learning"]["approvals"][&id];
    if appl["used"] != false
        || appl["epoch"] != s["learning"]["epoch"]
        || appl["policy"] != s["policy_rev"]
        || appl["project"] != s["id"]
        || appl["lock"] != s["lock"]
        || appl["payload"] != digest(a)
        || n(&appl["expiry"]) <= millis()
    {
        return Err("REVIEW_REQUIRED".into());
    }
    let slot = &s["learning"]["slot"];
    let report = named(&a["report"])?;
    let next = if promote {
        let stage = named(&a["stage"])?;
        let prev = match stage {
            "pilot" if slot.is_null() && a["current"] == "title" => "shadow",
            "full"
                if slot["stage"] == "pilot"
                    && slot["held"] == false
                    && a["current"] == slot["binding"] =>
            {
                "pilot"
            }
            _ => return Err("STALE_REV".into()),
        };
        let study = eligible(s, report, prev)?;
        if a["next"] != "canonical" || appl["rollback"] != true {
            return Err("REVIEW_REQUIRED".into());
        }
        json!({"stage":stage,"binding":a["next"],"prior":"title","report":report,"approval":id,"study":study,"expires":appl["expiry"],"held":false,"rollback":true,"scope":"simulated","slot":"practice-routing","owner":a["next"]})
    } else {
        if slot["binding"] != a["current"]
            || slot["prior"] != a["prior"]
            || slot["report"] != report
            || a["prior"] != "title"
        {
            return Err("STALE_REV".into());
        }
        json!({"stage":"reverted","binding":"title","owner":"title","scope":"simulated"})
    };
    let change = save(
        s,
        "transition",
        json!({"prior":slot,"next":next,"caller":s["actor"],"approval":id,"reason":a["reason"],"effective":n(&s["seq"])+1}),
    );
    s["learning"]["approvals"][&id]["used"] = json!(true);
    s["learning"]["slot"] = next.clone();
    Ok(json!({"binding":next["binding"],"effective":n(&s["seq"])+1,"transition":change}))
}

const RETENTION: u64 = 30 * 86_400_000;
pub fn consent(s: &mut V, enabled: bool) -> R<()> {
    owner(s)?;
    let now = millis();
    let channel = &mut s["diagnostics"];
    channel["enabled"] = json!(enabled);
    channel["until"] = json!(if enabled { now + RETENTION } else { now });
    channel["generation"] = json!(n(&channel["generation"]) + 1);
    channel["cells"] = json!({});
    Ok(())
}
fn enabled(s: &V) -> bool {
    s["diagnostics"]["enabled"] == true && n(&s["diagnostics"]["until"]) > millis()
}
/// Advance prospective counters only. Do not derive them from retained evidence.
pub fn counter(s: &mut V, op: &str, completed: bool, elapsed_ms: u64) {
    if !enabled(s) {
        if s["diagnostics"]["enabled"] == true {
            s["diagnostics"]["enabled"] = json!(false);
            s["diagnostics"]["cells"] = json!({});
        }
        return;
    }
    let category = match op {
        "project.create" | "run.start" | "project.validate" => "setup",
        "storage.migrate" | "storage.bind" | "snapshot.create" => "storage",
        "run.recover" | "backup.restore" => "recovery",
        "legacy.import" | "legacy.inspect" | "legacy.export" => "compatibility",
        "input.submit" | "job.resume" => "capacity",
        _ => return,
    };
    let bucket = match elapsed_ms {
        0..60000 => "under-one",
        60000..=600000 => "one-to-ten",
        _ => "over-ten",
    };
    let month = crate::now()[..7].to_owned();
    let cell = &mut s["diagnostics"]["cells"][&month][category][bucket];
    cell["attempted"] = json!(n(&cell["attempted"]).saturating_add(1));
    cell["completed"] = json!(n(&cell["completed"]).saturating_add(u64::from(completed)));
}
fn preview(s: &V, month: &str) -> R {
    if !enabled(s) {
        return Err("CONSENT_REQUIRED".into());
    }
    if month != &crate::now()[..7] {
        return Err("INVALID_WINDOW".into());
    }
    let mut rows = vec![];
    let mut suppressed = 0;
    if let Some(categories) = s["diagnostics"]["cells"][month].as_object() {
        for (k, times) in categories {
            if !matches!(
                k.as_str(),
                "setup" | "storage" | "recovery" | "compatibility" | "capacity"
            ) {
                return Err("UNKNOWN_FIELD".into());
            }
            for (bucket, c) in times.as_object().ok_or("INVALID_COUNTER")? {
                if !matches!(bucket.as_str(), "under-one" | "one-to-ten" | "over-ten")
                    || !fields(c, "attempted completed")
                    || n(&c["completed"]) > n(&c["attempted"])
                {
                    return Err("UNKNOWN_FIELD".into());
                }
                if n(&c["attempted"]) < 10 {
                    suppressed += 1;
                    continue;
                }
                rows.push(json!({"month":month,"core":"0.1","platform":std::env::consts::OS,"category":k,"elapsed_minutes":bucket,"attempted":n(&c["attempted"]),"completed":n(&c["completed"])}))
            }
        }
    }
    Ok(
        json!({"fields":rows,"suppressed":suppressed,"digest":digest(&json!(rows)),"purpose":"diagnostics","retention_days":30,"remaining_ms":n(&s["diagnostics"]["until"]).saturating_sub(millis()),"network":false,"warning":"Local only. Small cells and repeated summaries may identify people."}),
    )
}
fn folder(root: &Path) -> R<std::path::PathBuf> {
    let dir = root.join("diagnostics");
    if !dir.exists() {
        fs::create_dir(&dir).map_err(|_| "STORE_UNAVAILABLE")?
    }
    if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Err("INTEGRITY".into());
    }
    Ok(dir)
}
fn erase(root: &Path, s: &mut V, ids: Vec<String>) -> R {
    let mut deleted = 0;
    let mut remaining = vec![];
    for id in ids {
        if !valid(&id) || !s["diagnostics"]["copies"][&id].is_object() {
            return Err("UNKNOWN_RESOURCE".into());
        }
        let path = folder(root)?.join(&id);
        if path.exists() {
            let verified = fs::symlink_metadata(&path)
                .is_ok_and(|m| m.is_file() && m.len() < 1 << 20)
                && fs::read(&path)
                    .is_ok_and(|b| crate::hash(&b) == s["diagnostics"]["copies"][&id]["digest"]);
            if !verified || fs::remove_file(&path).is_err() {
                remaining.push(id);
                continue;
            }
        }
        if let Some(copies) = s["diagnostics"]["copies"].as_object_mut() {
            copies.remove(&id);
        }
        deleted += 1;
    }
    Ok(
        json!({"deleted":deleted,"remaining":remaining,"audit":"Evidence and unmanaged copies remain."}),
    )
}
pub fn expire(s: &mut V, root: &Path) -> R<()> {
    let ids = s["diagnostics"]["copies"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.iter())
        .filter_map(|(id, x)| (n(&x["expires"]) <= millis()).then_some(id.clone()))
        .collect::<Vec<_>>();
    if !ids.is_empty() {
        let status = erase(root, s, ids)?;
        if status["remaining"] != json!([]) {
            s["diagnostics"]["cleanup"] = status;
        }
    }
    if s["diagnostics"]["enabled"] == true && !enabled(s) {
        s["diagnostics"]["cells"] = json!({});
        s["diagnostics"]["enabled"] = json!(false)
    }
    Ok(())
}
fn telemetry(op: &str, s: &mut V, a: &V, root: &Path) -> R {
    owner(s)?;
    let month = crate::now()[..7].to_owned();
    match op {
        "telemetry.preview" if a["purpose"] == "diagnostics" => preview(
            s,
            if a["window"] == "current" {
                &month
            } else {
                text(&a["window"])
            },
        ),
        "telemetry.export" => {
            let snap = preview(s, &month)?;
            if snap["digest"] != a["digest"] {
                return Err("STALE_REV".into());
            }
            let id = named(&a["dest"])?;
            let dir = folder(root)?;
            let path = dir.join(id);
            let d = named(&a["digest"])?;
            if !s["diagnostics"]["exported"][d].is_null() {
                return Err("ALREADY_EXPORTED".into());
            }
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|_| "DESTINATION_BUSY")?;
            out.write_all(snap["fields"].to_string().as_bytes())
                .and_then(|_| out.sync_all())
                .and_then(|_| crate::platform::sync_dir(&dir))
                .map_err(|_| "STORE_UNAVAILABLE")?;
            s["diagnostics"]["copies"][id] =
                json!({"digest":d,"expires":s["diagnostics"]["until"],"month":month});
            s["diagnostics"]["exported"][d] = json!(true);
            Ok(json!({"file":id,"digest":d}))
        }
        "telemetry.delete" => {
            let month = if a["window"] == "current" {
                &month
            } else {
                text(&a["window"])
            };
            let ids = a["copies"]
                .as_array()
                .ok_or("INVALID_COPY")?
                .iter()
                .map(|v| named(v).map(String::from))
                .collect::<R<Vec<_>>>()?;
            if ids.iter().collect::<Set<_>>().len() != ids.len()
                || ids
                    .iter()
                    .any(|k| s["diagnostics"]["copies"][k]["month"] != month)
            {
                return Err("UNKNOWN_RESOURCE".into());
            }
            let mut result = erase(root, s, ids)?;
            if let Some(cells) = s["diagnostics"]["cells"].as_object_mut() {
                if let Some(m) = cells.remove(month) {
                    let count = m
                        .as_object()
                        .into_iter()
                        .flat_map(|map| map.values())
                        .filter_map(|v| v.as_object().map(|t| t.len()))
                        .sum::<usize>();
                    result["deleted"] = json!(n(&result["deleted"]) + count as u64)
                }
            }
            Ok(result)
        }
        _ => Err("INVALID_PURPOSE".into()),
    }
}
/// Operations added by the learning workstream (W04) after the API 1 baseline.
pub fn added(op: &str) -> bool {
    matches!(
        op,
        "forecast.run"
            | "forecast.label"
            | "forecast.promote"
            | "forecast.revert"
            | "miss.classify"
            | "lesson.propose"
            | "lesson.apply"
            | "lesson.route"
            | "lesson.revert"
            | "teaching.run"
    )
}
pub fn handle(op: &str, a: &V, s: &mut V, root: &Path) -> R {
    match op {
        "evaluation.run" => evaluate(s, a),
        "outcome.record" => outcome(s, &a["label"]),
        "correction.record" => intervention(s, &a["change"], "correction"),
        "override.record" => intervention(s, &a["override"], "override"),
        "review.record" => review(s, a),
        "review.list" => Ok(queue(a, s)),
        "shadow.start" | "shadow.stop" => shadow(s, a, op == "shadow.start"),
        "candidate.promote" | "candidate.revert" => activate(s, a, op == "candidate.promote"),
        "telemetry.preview" | "telemetry.delete" | "telemetry.export" => telemetry(op, s, a, root),
        "forecast.run" => forecast::run(s, a),
        "forecast.label" => forecast::label(s, &a["label"]),
        "forecast.promote" => promotion::promote(s, a),
        "forecast.revert" => promotion::revert(s, a),
        "miss.classify" => forecast::classify(s, &a["miss"]),
        "lesson.propose" => lessons::propose(s, &a["lesson"]),
        "lesson.apply" => lessons::apply(s, &a["context"]),
        "lesson.route" => lessons::route(s, a),
        "lesson.revert" => lessons::revert(s, a),
        "teaching.run" => teaching::run(s, a),
        _ => Err("UNKNOWN_OPERATION".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> V {
        json!({"id":"P","actor":"owner","seq":1,"policy_rev":1,"lock":"l1","records":{"proof":{"schema":"bc.observation/1"},"new":{"schema":"bc.observation/1"}},"decisions":{"d":{"verdict":"REVIEW"}},"effects":{"old":{"state":"acknowledged"}}})
    }
    fn call(s: &mut V, op: &str, a: V) -> R {
        crate::registry::validate(op, &a)?;
        s["seq"] = json!(n(&s["seq"]) + 1);
        handle(op, &a, s, Path::new("."))
    }
    fn trial(s: &mut V, name: &str) -> V {
        let id = call(
            s,
            "evaluation.run",
            json!({"phase":"register","study":{"trial":name}}),
        )
        .unwrap()["study"]
            .clone();
        assert_eq!(
            call(s, "evaluation.run", json!({"phase":"score","study":id})).unwrap_err(),
            "SEAL_REQUIRED"
        );
        call(s, "evaluation.run", json!({"phase":"predict","study":id})).unwrap();
        call(s, "evaluation.run", json!({"phase":"score","study":id})).unwrap()
    }
    #[test]
    fn paired_trials() {
        let mut s = project();
        let a = trial(&mut s, "A");
        let b = trial(&mut s, "B");
        let c = trial(&mut s, "C");
        for (v, base, cand, verdict) in [
            (
                &a,
                [54, 6, 24, 156, 0],
                [58, 2, 8, 172, 0],
                "eligible-for-simulated-review",
            ),
            (&b, [54, 6, 24, 156, 0], [42, 18, 2, 178, 0], "reject"),
            (&c, [4, 1, 2, 11, 0], [4, 1, 1, 12, 0], "hold"),
        ] {
            let r = &v["summary"];
            let t = &r["totals"];
            for (arm, counts) in [("baseline", base), ("candidate", cand)] {
                for (k, expected) in ["tp", "fn", "fp", "tn", "u"].into_iter().zip(counts) {
                    assert_eq!(t[arm][k], expected)
                }
            }
            assert_eq!(r["verdict"], verdict);
            assert_eq!(r["exclusions"], json!([]));
            let inspection = call(
                &mut s,
                "evaluation.run",
                json!({"phase":"inspect","study":v["study"]}),
            )
            .unwrap();
            assert_eq!(inspection["summary"], *r);
            println!(
                "trial {} {}",
                v["study"],
                json!({"gate":r["verdict"],"sign":r["sign"],"totals":t,"holds":r["hold"],"reject":r["reject"],"worst_net":r["worst_net"]})
            );
        }
        assert_eq!(
            a["summary"]["sign"],
            json!({"numerator":"1","denominator":"1048576"})
        );
        assert_eq!(a["summary"]["totals"]["candidate"]["cpu_ms"], 264);
        assert_eq!(a["summary"]["totals"]["candidate"]["bytes"], 252000);
        assert_eq!(b["summary"]["added_misses"].as_array().unwrap().len(), 12);
        assert_eq!(
            c["summary"]["sign"],
            json!({"numerator":"1","denominator":"2"})
        );
        assert_eq!(c["summary"]["missing"], json!({"disputed":1,"missing":1}));
        assert_eq!(c["summary"]["worst_net"], -1);
        assert_eq!(
            call(
                &mut s,
                "evaluation.run",
                json!({"phase":"register","study":{"trial":"A"}})
            )
            .unwrap_err(),
            "ALREADY_REGISTERED"
        );
    }
    #[test]
    fn exact_arithmetic() {
        assert!(!sign(0, 0).0);
        assert_eq!(ratio(0, 0), json!({"unavailable":true}));
        assert_eq!(
            sign(9, 1),
            (true, json!({"numerator":"11","denominator":"1024"}))
        );
        assert!(!sign(8, 2).0);
        assert!(sign(10000, 0).0);
        assert_eq!(
            sign(0, 100).1["numerator"],
            "1267650600228229401496703205376"
        );
    }
    #[test]
    fn reject_leakage_and_changed_eligibility() {
        let (p, mut pred, labels) = simulation("C", "test").unwrap();
        for (k, v) in [
            ("received", json!("2026-05-08T00:00:00.000000Z")),
            ("mapping", json!("corrected")),
            ("label", json!("final")),
            ("seq", json!(9)),
        ] {
            let mut z = p.clone();
            z["opportunities"][0]["features"][k] = v;
            assert_eq!(freeze(&z).unwrap_err(), "LEAKAGE")
        }
        let (g, _) = freeze(&p).unwrap();
        let key = "C-test-0-001";
        pred[key]["candidate"]["frame"] = json!("changed");
        assert_eq!(
            assess(&p, &g, &pred, &labels, "test", true).unwrap_err(),
            "LEAKAGE"
        );
        pred.as_object_mut().unwrap().remove(key);
        assert_eq!(
            assess(&p, &g, &pred, &labels, "test", true).unwrap_err(),
            "ELIGIBILITY_CHANGED"
        );
        let mut s = project();
        let id = trial(&mut s, "C")["study"].clone();
        s["learning"]["studies"][text(&id)]["groups"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert_eq!(
            call(
                &mut s,
                "evaluation.run",
                json!({"phase":"score","study":id})
            )
            .unwrap_err(),
            "ELIGIBILITY_CHANGED"
        );
    }
    /// One pause of the computer isn't the candidate being slow.
    #[test]
    fn one_pause_is_not_a_slow_candidate() {
        let mut tries = 0;
        let (answer, ms) = quickest(|| {
            tries += 1;
            let wait = if tries == 1 { 50 } else { 0 };
            std::thread::sleep(std::time::Duration::from_millis(wait));
            "REVIEW"
        });
        assert_eq!(answer, "REVIEW");
        assert!(ms < 50, "{ms}");
        // One that is slower on every row still fails.
        let (p, _, labels) = simulation("C", "test").unwrap();
        let (g, _) = freeze(&p).unwrap();
        let mut pred = projections(&p, &g);
        let verdict = |pred: &V| assess(&p, &g, pred, &labels, "test", true).unwrap();
        let slow = |r: &V| r["reject"].to_string().contains("resource-regression");
        assert!(!slow(&verdict(&pred)));
        for (_, pair) in pred.as_object_mut().unwrap() {
            pair["candidate"]["ms"] = json!(1);
        }
        assert!(slow(&verdict(&pred)));
    }
    #[test]
    fn grouped_and_tuned_rows_excluded_once() {
        let (mut p, _, _) = simulation("C", "test").unwrap();
        p["opportunities"][0]["tuning"] = json!(true);
        p["opportunities"][1]["family"] = p["opportunities"][0]["family"].clone();
        p["opportunities"][2]["upstream"] = p["opportunities"][1]["upstream"].clone();
        let (g, x) = freeze(&p).unwrap();
        assert_eq!(g.as_object().unwrap().len(), 17);
        assert_eq!(x.as_array().unwrap().len(), 3);
        let mut s = project();
        let id = call(
            &mut s,
            "evaluation.run",
            json!({"phase":"register","study":p}),
        )
        .unwrap()["study"]
            .clone();
        call(
            &mut s,
            "evaluation.run",
            json!({"phase":"predict","study":id}),
        )
        .unwrap();
        let r = call(
            &mut s,
            "evaluation.run",
            json!({"phase":"score","study":id}),
        )
        .unwrap();
        assert_eq!(r["summary"]["verdict"], "hold");
        assert_eq!(r["summary"]["missing"]["missing"], 17);
        let mut row = p["opportunities"][4].clone();
        for k in ["group", "family", "upstream", "snapshot"] {
            row[k] = json!("fresh");
        }
        row["cutoff"] = json!("2026-05-10T00:00:00.000000Z");
        let w = json!({"start":"2026-05-09T00:00:00.000000Z","end":"2026-05-16T00:00:00.000000Z","practice":true,"opportunities":[row]});
        let start=call(&mut s,"shadow.start",json!({"study":id,"baseline":"title","candidate":"canonical","from":1,"window":w,"limits":{"spend":0}})).unwrap();
        let end = call(
            &mut s,
            "shadow.stop",
            json!({"shadow":start["shadow"],"reason":"complete"}),
        )
        .unwrap();
        assert_eq!(end["pairs"], 1);
        assert_eq!(end["summary"]["verdict"], "hold");
        assert_eq!(s["effects"].as_object().unwrap().len(), 1);
    }
    #[test]
    fn wait_on_hard_rows_and_latency_do_not_improve_quality() {
        let (plan, mut pred, labels) = simulation("A", "test").unwrap();
        let (g, _) = freeze(&plan).unwrap();
        for p in pred.as_object_mut().unwrap().values_mut() {
            p["candidate"]["decision"] = json!("WAIT")
        }
        let r = assess(&plan, &g, &pred, &labels, "test", true).unwrap();
        assert_eq!(r["totals"]["candidate"]["fn"], 60);
        assert_eq!(r["totals"]["candidate"]["u"], 180);
        assert_eq!(r["verdict"], "reject");
        for p in pred.as_object_mut().unwrap().values_mut() {
            p["candidate"]["ms"] = json!(200)
        }
        let late = assess(&plan, &g, &pred, &labels, "test", true).unwrap();
        assert_eq!(late["totals"]["candidate"]["timeouts"], 240);
        assert!(
            late["reject"]
                .as_array()
                .unwrap()
                .contains(&json!("resource-regression"))
        );
    }
    fn shadow_window(s: &mut V, id: &V, days: u64) -> V {
        let start = json!({"study":id,"from":s["seq"],"window":{"days":days,"simulated":true},"baseline":"title","candidate":"canonical","limits":{"spend":0}});
        let mid = call(s, "shadow.start", start.clone()).unwrap()["shadow"].clone();
        assert_eq!(call(s, "shadow.start", start).unwrap_err(), "BUSY");
        call(s, "shadow.stop", json!({"shadow":mid,"reason":"complete"})).unwrap()
    }
    fn approve(s: &mut V, a: &V) {
        let revision=call(s,"review.record",json!({"target":a["report"],"kind":"promotion","disposition":"accept","basis":[a["report"]],"scope":{"args":a,"expiry":millis()+60_000,"rollback":true}})).unwrap()["revision"].clone();
        s["approval"] = revision;
    }
    fn full() -> (V, V, V) {
        let mut s = project();
        let id = trial(&mut s, "A")["study"].clone();
        let short = shadow_window(&mut s, &id, 3);
        assert_eq!(short["status"], "partial");
        assert_eq!(short["incomplete"], 100);
        let mut previous = V::Null;
        for (stage, current, count, tp, fp) in [
            ("pilot", "title", 100, 30, 4),
            ("full", "canonical", 50, 10, 2),
        ] {
            let r = shadow_window(&mut s, &id, 7);
            assert_eq!(r["pairs"], count);
            assert_eq!(r["incomplete"], 0);
            assert_eq!(r["summary"]["totals"]["candidate"]["tp"], tp);
            assert_eq!(r["summary"]["totals"]["candidate"]["fp"], fp);
            println!(
                "{} simulated pairs {} baseline {} candidate {}",
                stage,
                count,
                r["summary"]["totals"]["baseline"],
                r["summary"]["totals"]["candidate"]
            );
            let a = json!({"slot":"practice-routing","current":current,"next":"canonical","stage":stage,"report":r["report"],"scope":"simulated","reason":"trial"});
            s["actor"] = json!("agent");
            assert_eq!(
                call(&mut s, "candidate.promote", a.clone()).unwrap_err(),
                "FORBIDDEN"
            );
            s["actor"] = json!("owner");
            assert_eq!(
                call(&mut s, "candidate.promote", a.clone()).unwrap_err(),
                "REVIEW_REQUIRED"
            );
            approve(&mut s, &a);
            let mut changed = a.clone();
            changed["reason"] = json!("changed");
            assert_eq!(
                call(&mut s, "candidate.promote", changed).unwrap_err(),
                "REVIEW_REQUIRED"
            );
            let outcome = call(&mut s, "candidate.promote", a.clone()).unwrap();
            assert_eq!(outcome["binding"], "canonical");
            assert_eq!(
                call(&mut s, "candidate.promote", a.clone()).unwrap_err(),
                "REVIEW_REQUIRED"
            );
            previous = r["report"].clone();
        }
        (s, id, previous)
    }
    #[test]
    fn shadow_pilot_and_critical_rollback() {
        let (mut s, id, r) = full();
        let mut manual = s.clone();
        let mut pending = s.clone();
        let mut drift = s.clone();
        let mut high = s.clone();
        let mut repeated = s.clone();
        let run = |s: &mut V, name: &str| {
            call(
                s,
                "evaluation.run",
                json!({"phase":"monitor","study":id,"predictions":name}),
            )
            .unwrap()
        };
        let old = s["effects"].clone();
        let out = run(&mut s, "critical-miss");
        assert_eq!(out["binding"]["owner"], "title");
        assert_eq!(s["effects"], old);
        assert_eq!(s["reviews"].as_object().unwrap().len(), 1);
        assert_eq!(s["reviews"][text(&out["review"])]["status"], "open");
        assert_eq!(
            s["records"][text(&out["transition"])]["schema"],
            "bc.rollback/1"
        );
        pending["effects"]["old"]["state"] = json!("unknown");
        assert_eq!(run(&mut pending, "critical-miss")["binding"]["held"], true);
        assert_eq!(run(&mut drift, "drift")["binding"]["held"], true);
        assert_eq!(run(&mut repeated, "higher-error")["binding"]["bad"], 1);
        assert_eq!(run(&mut repeated, "higher-error")["binding"]["bad"], 1);
        let second = call(
            &mut repeated,
            "evaluation.run",
            json!({"phase":"monitor","study":id,"predictions":{"trial":"higher-error","block":2}}),
        )
        .unwrap();
        assert_eq!(second["binding"]["stage"], "reverted");
        assert_eq!(
            run(&mut high, "excess-latency")["binding"]["stage"],
            "reverted"
        );
        let revert = json!({"slot":"practice-routing","current":"canonical","prior":"title","report":r,"scope":"simulated","reason":"manual"});
        approve(&mut manual, &revert);
        manual["policy_rev"] = json!(2);
        assert_eq!(
            call(&mut manual, "candidate.revert", revert.clone()).unwrap_err(),
            "REVIEW_REQUIRED"
        );
        approve(&mut manual, &revert);
        assert_eq!(
            call(&mut manual, "candidate.revert", revert).unwrap()["binding"],
            "title"
        );
    }
    #[test]
    fn monitoring_checks_aliases_order_and_consecutive_complete_windows() {
        let (mut s, id, _) = full();
        let run = |s: &mut V, trial: &str, block: u64| {
            call(
                s,
                "evaluation.run",
                json!({"phase":"monitor","study":id,"predictions":{"trial":trial,"block":block}}),
            )
        };
        assert_eq!(run(&mut s, "higher-error", 0).unwrap_err(), "INVALID_RANGE");
        assert_eq!(
            run(&mut s, "higher-error", 201).unwrap_err(),
            "INVALID_RANGE"
        );
        assert_eq!(
            run(&mut s, "higher-error", 2).unwrap_err(),
            "INVALID_SEQUENCE"
        );
        let one = run(&mut s, "higher-error", 1).unwrap();
        assert_eq!(one["binding"]["bad"], 1);
        assert_eq!(run(&mut s, "normal", 1).unwrap_err(), "TEST_REUSE");
        let mut held = s.clone();
        assert_eq!(run(&mut held, "drift", 2).unwrap()["binding"]["held"], true);
        assert_eq!(held["learning"]["slot"]["bad"], 1);
        let mut urgent = s.clone();
        assert_eq!(
            run(&mut urgent, "critical-miss", 2).unwrap()["binding"]["owner"],
            "title"
        );
        assert_eq!(run(&mut s, "normal", 2).unwrap()["binding"]["bad"], 0);
        let replay = run(&mut s, "higher-error", 1).unwrap();
        assert_eq!(replay["report"], one["report"]);
        assert_eq!(replay["binding"]["bad"], 0);
        assert_eq!(run(&mut s, "slow-p95", 3).unwrap()["binding"]["bad"], 1);
        let last = run(&mut s, "slow-p95", 4).unwrap();
        assert_eq!(last["binding"]["owner"], "title");
        let count = s["records"].as_object().unwrap().len();
        assert_eq!(run(&mut s, "slow-p95", 4).unwrap(), last);
        assert_eq!(s["records"].as_object().unwrap().len(), count);
        assert_eq!(s["reviews"].as_object().unwrap().len(), 1);
        let (mut plan, _, _) = fixture("C", "test", false, false).unwrap();
        plan["opportunities"][0]["family"] = json!(monitoring::group(2, 1, 3));
        assert_eq!(
            registration(&json!({"study":plan}), &mut s).unwrap_err(),
            "TEST_REUSE"
        );
    }
    #[test]
    fn custom_outcome_requires_sealed_predictions_and_frozen_revisions_survive_dissent() {
        let mut s = project();
        let (mut plan, _, _) = fixture("C", "test", false, false).unwrap();
        plan["opportunities"].as_array_mut().unwrap().truncate(1);
        plan["opportunities"][0]["snapshot"] = json!("d");
        let reg = call(
            &mut s,
            "evaluation.run",
            json!({"phase":"register","study":plan}),
        )
        .unwrap();
        let id = &reg["study"];
        let time = "2026-01-01T00:00:00.000000Z";
        let mut label = json!({"decision":"d","endpoint":"requires-review","task":"source-watch","group":"C-test-0-001","observed":time,"received":time,"unit":"boolean","status":"final","value":true,"sources":["proof"]});
        assert_eq!(
            call(&mut s, "outcome.record", json!({"label":label})).unwrap_err(),
            "SEAL_REQUIRED"
        );
        call(
            &mut s,
            "evaluation.run",
            json!({"phase":"predict","study":id}),
        )
        .unwrap();
        let first = call(&mut s, "outcome.record", json!({"label":label})).unwrap();
        let score = json!({"phase":"score","study":id});
        let original = call(&mut s, "evaluation.run", score.clone()).unwrap();
        let page = text(&original["summary"]["evidence"][0]);
        let saved = s["records"][page].clone();
        assert_eq!(saved["body"][0]["label"]["id"], first["outcome"]);
        assert_eq!(saved["body"][0]["label"]["value"], true);
        assert_eq!(saved["body"][0]["group_ref"]["kind"], "local-group");
        check_reader(&s, page, &saved).unwrap();
        let mut changed = saved.clone();
        changed["body"][0]["label"]["value"] = json!(false);
        assert_eq!(check_reader(&s, page, &changed).unwrap_err(), "INTEGRITY");
        changed.as_object_mut().unwrap().remove("digest");
        changed["digest"] = json!(digest(&changed));
        assert_eq!(check_reader(&s, page, &changed).unwrap_err(), "INTEGRITY");
        label["supersedes"] = first["outcome"].clone();
        label["reason"] = json!("disputed evidence");
        label["status"] = json!("disputed");
        let dissent = call(&mut s, "outcome.record", json!({"label":label})).unwrap();
        assert_eq!(dissent["affected"][0], original["report"]);
        let revised = call(&mut s, "evaluation.run", score).unwrap();
        assert_eq!(revised["summary"]["previous"], original["report"]);
        assert_eq!(revised["summary"]["totals"]["labelled"], 0);
        assert_eq!(revised["summary"]["missing"]["disputed"], 1);
        assert_eq!(s["records"][page], saved);
        let new_page = text(&revised["summary"]["evidence"][0]);
        assert!(s["records"][new_page]["body"][0]["label"]["value"].is_null());
    }
    #[test]
    fn preserve_corrections_interventions_and_outcomes() {
        let mut s = project();
        let original = s["decisions"].clone();
        let time = "2026-01-01T00:00:00.000000Z";
        s["actor"] = json!("analyst");
        let correction=call(&mut s,"correction.record",json!({"change":{"effective":time,"target":"d","replacement":"new","reason":"IMPLEMENTATION_DEFECT","scope":"local","evidence":["proof"]}})).unwrap();
        let a = json!({"target":correction["review"],"kind":"correction","disposition":"accept","scope":{"rev":1},"basis":["proof"]});
        assert_eq!(
            call(&mut s, "review.record", a.clone()).unwrap_err(),
            "FORBIDDEN"
        );
        s["actor"] = json!("owner");
        let disposition = call(&mut s, "review.record", a.clone()).unwrap();
        assert_eq!(disposition["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(
            queue(&json!({"status":"open"}), &s)["items"][0]["kind"],
            "regression-case"
        );
        assert_eq!(call(&mut s, "review.record", a).unwrap_err(), "STALE_REV");
        let action = json!({"override":{"decision":"d","proposed":"accept","action":"hold","human":"owner","reason":"RIGHTS_UNCLEAR","scope":"local","evidence":["proof"]}});
        call(&mut s, "override.record", action.clone()).unwrap();
        let mut bad = action;
        bad["override"]["action"] = json!("publish");
        assert!(call(&mut s, "override.record", bad).is_err());
        let mut label = json!({"decision":"d","endpoint":"requires-review","task":"source-watch","group":"one","observed":time,"received":time,"unit":"boolean","status":"final","value":true,"sources":["d"]});
        assert_eq!(
            call(&mut s, "outcome.record", json!({"label":label})).unwrap_err(),
            "INDEPENDENT_LABEL_REQUIRED"
        );
        label["sources"] = json!(["proof"]);
        let out = call(&mut s, "outcome.record", json!({"label":label})).unwrap();
        label["supersedes"] = out["outcome"].clone();
        label["reason"] = json!("dissent");
        label["status"] = json!("disputed");
        call(&mut s, "outcome.record", json!({"label":label})).unwrap();
        assert_eq!(s["decisions"], original);
    }
    #[test]
    fn diagnostics_are_off_local_reversible_and_suppressed() {
        let root = std::env::temp_dir().join(format!(
            "bc-local-study-{}-{}",
            std::process::id(),
            millis()
        ));
        fs::create_dir(&root).unwrap();
        let mut s = project();
        let request = json!({"window":"current","purpose":"diagnostics"});
        let view = |s: &mut V| handle("telemetry.preview", &request, s, &root);
        counter(&mut s, "project.create", true, 50);
        assert_eq!(view(&mut s).unwrap_err(), "CONSENT_REQUIRED");
        consent(&mut s, true).unwrap();
        for _ in 0..9 {
            counter(&mut s, "project.create", true, 25)
        }
        let p = view(&mut s).unwrap();
        assert_eq!(p["suppressed"], 1);
        assert_eq!(p["fields"], json!([]));
        counter(&mut s, "project.create", false, 3);
        let p = view(&mut s).unwrap();
        assert_eq!(p["fields"][0]["completed"], 9);
        let args = json!({"digest":p["digest"],"dest":"local-copy"});
        let mut disabled = s.clone();
        consent(&mut disabled, false).unwrap();
        assert_eq!(
            handle("telemetry.export", &args, &mut disabled, &root).unwrap_err(),
            "CONSENT_REQUIRED"
        );
        handle("telemetry.export", &args, &mut s, &root).unwrap();
        let path = root.join("diagnostics/local-copy");
        let bytes = fs::read(&path).unwrap();
        assert_eq!(crate::hash(&bytes), p["digest"]);
        assert_eq!(
            handle("telemetry.export", &args, &mut s, &root).unwrap_err(),
            "ALREADY_EXPORTED"
        );
        let mut expired = s.clone();
        expired["diagnostics"]["copies"]["local-copy"]["expires"] = json!(0);
        expired["diagnostics"]["until"] = json!(0);
        expire(&mut expired, &root).unwrap();
        assert!(!path.exists());
        assert_eq!(view(&mut expired).unwrap_err(), "CONSENT_REQUIRED");
        fs::write(&path, &bytes).unwrap();
        handle(
            "telemetry.delete",
            &json!({"window":"current","copies":["local-copy"]}),
            &mut s,
            &root,
        )
        .unwrap();
        assert!(!path.exists());
        assert!(!s["records"]["proof"].is_null());
        fs::remove_dir_all(root).unwrap();
    }
}
