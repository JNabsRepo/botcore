//! Signed local computation for synthetic resolution dossiers. Node code never
//! receives a destination, state store, grant or an instruction to send data.
use crate::{
    digest, hash, now,
    registry::{parse, valid_time},
    valid,
};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    fs,
    path::Path,
};
mod graph;
pub mod lesson;
pub(crate) mod packages;
pub(crate) mod pkgcore;
mod profile;
mod runner;
mod sandbox;
mod team_catalogue;
pub(crate) use team_catalogue::package_bindings;
#[cfg(test)]
mod tests;
mod trust;
type R<T = V> = Result<T, String>;
/// The exact document reader for package parts (lead ruling R16), the hook
/// `pkgcore::parse_doc` calls.
pub(crate) fn pkg_parse(b: &[u8]) -> R {
    crate::compat::wire::parse_exact(b, false)
}
pub(crate) const TARGET: &str = "x86_64-unknown-linux-gnu";
const PURPOSE: &str = "bc.component/1.release";
const CATALOG: &[u8] = include_bytes!("components/catalog.json");
const FIXTURES: &[u8] = include_bytes!("components/fixtures.json");
fn require(ok: bool, code: &str) -> R<()> {
    if !ok {
        return Err(code.into());
    }
    Ok(())
}
fn token(t: &str) -> bool {
    valid(t)
        && !t.contains("..")
        && t.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'.')
}
fn id(v: &V) -> R<&str> {
    v.as_str()
        .filter(|x| valid(x))
        .ok_or_else(|| "INVALID_ID".into())
}
fn txt(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
fn rows(v: &V) -> R<&Vec<V>> {
    v.as_array()
        .filter(|a| a.len() <= 100)
        .ok_or_else(|| "INVALID_ARRAY".into())
}
fn unique(v: &V) -> R<()> {
    let mut names = Set::new();
    for n in rows(v)? {
        require(names.insert(id(n)?), "DUPLICATE")?
    }
    Ok(())
}
fn fields(v: &V, names: &str) -> R<()> {
    require(
        v.as_object()
            .is_some_and(|o| o.keys().all(|k| names.split_whitespace().any(|n| n == k))),
        "UNKNOWN_FIELD",
    )
}
fn projected(v: &V, names: &str) -> V {
    V::Object(
        names
            .split_whitespace()
            .map(|k| (k.to_string(), v[k].clone()))
            .collect(),
    )
}
fn host_hash() -> R<String> {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(h) = ID.get() {
        return Ok(h.clone());
    }
    let b = std::env::current_exe()
        .and_then(fs::read)
        .map_err(|_| "HOST_UNAVAILABLE")?;
    Ok(ID.get_or_init(|| hash(&b)).clone())
}
fn catalog() -> V {
    parse(CATALOG).expect("compiled catalog")
}
fn fixtures() -> V {
    parse(FIXTURES).expect("compiled fixtures")
}
fn caps(version: &str) -> V {
    let c = catalog();
    let port = |k: &str| {
        let p = &c[k];
        json!({"name":p["port"],"schema":{"name":p["schema"],"hash":digest(p)},"cardinality":"one","unit":"none","clock":"known","classification":"fictional","purpose":"review"})
    };
    let mut reasons = c["reasons"].clone();
    if version == "1.1.0" {
        reasons
            .as_array_mut()
            .unwrap()
            .push(json!("alias-ambiguous"))
    }
    json!([{"name":"source-change","type":"decision","version":"1.0.0","inputs":[port("input")],"outputs":[port("output")],"config":{"name":"source-config/1","hash":digest(&c["config"])},"deterministic":true,"replay":"pure","reasons":reasons}])
}
fn permissions() -> V {
    json!([{"action":"read","resource":"paired-dossier"},{"action":"propose","resource":"local-review"}])
}
/// Advertise host bindings separately from an author's stated capability.
/// Reachability of this contract conveys neither execution nor approval.
pub(crate) fn compatibility() -> V {
    let c = catalog();
    json!({
        "protocol":"bc.module/1","target":TARGET,"teaching":lesson::describe(),
        "kit":{"operation":"author.kit","edition":"1.1","available":cfg!(feature="kit"),
            "requires":"Linux x86-64 GNU, Rust 1.91.1, reviewed offline dependency directory"},
        "profiles":[
            {"template":"two-events/1","slot":"monitor","source":"rules","input":"bc.paired-rules/1",
             "port":c["input"],"result":c["output"],"clock":"Owner supplied UTC cutoff, eligible revisions only",
             "supported":true,"effects":["host/review","host/digest (optional)"]},
            {"template":"watch/1","slot":"monitor","supported":false,"reason":"INCOMPATIBLE_TEMPLATE",
             "alternative":"Use the built-in single-source integer rule with inbox and bc.observation/1."}
        ],
        "permissions":permissions(),"limits":c["limits"],"default_enabled":false,
        "provenance":"component.inspect and component.verify bind the local test issuer, source tree and executable",
        "review":"Explicit owner approval and successful conformance on the selected host required",
        "isolation":"Reviewed native code runs with the same OS identity. No hard memory or network isolation.",
        "suites":["source-watch-v1","paired-review-v1"],
        "denials":["INCOMPATIBLE_CAPABILITY","PORT_MISMATCH","TRUST_REQUIRED","TEST_REQUIRED","UNSUPPORTED_TARGET"]
    })
}
fn supports_monitor(s: &V) -> bool {
    s["draft"]["template"] == "two-events/1"
}

/// Recheck the executable, approval, host and binding at every use. Old or
/// imported projects cannot bypass the template check via a retained lock.
fn active_item(s: &V, root: &Path) -> R<trust::Checked> {
    require(supports_monitor(s), "INCOMPATIBLE_TEMPLATE")?;
    let active = &s["components"]["active"];
    require(active["enabled"] == true, "COMPONENT_DISABLED")?;
    let item = trust::check(root, id(&active["alias"])?, id(&s["id"])?)?;
    require(
        item.manifest_hash == active["manifest_hash"] && item.native,
        "TRUST_REQUIRED",
    )?;
    tested(&item, s)?;
    let lock = &s["records"][id(&active["lock"])?];
    require(
        digest(lock) == active["lock"]
            && lock["core_hash"] == host_hash()?
            && lock["entries"][0]["manifest_hash"] == item.manifest_hash
            && lock["entries"][0]["policy"] == item.policy,
        "INTEGRITY",
    )?;
    Ok(item)
}
pub(crate) fn ready(s: &V, root: &Path) -> R<()> {
    if s["components"]["active"]["enabled"] == true {
        active_item(s, root)?;
    }
    Ok(())
}
/// Select a tip of the explicit supersession graph after time filtering.
/// When multiple tips survive, bind the synthetic ambiguity to every witness.
fn select_revision(history: &V, contract: &str, cutoff: &str) -> R {
    let mut tips = Map::new();
    let mut parents = Map::new();
    for row in rows(history)? {
        let received = txt(&row["received_at"]);
        let eligible = txt(&row["eligible_at"]);
        require(
            valid_time(received) && valid_time(eligible) && received <= eligible,
            "INVALID_CLOCK",
        )?;
        if eligible > cutoff {
            continue;
        }
        require(row["contract_id"] == contract, "UNSCOPED_EVIDENCE")?;
        let name = id(&row["revision_id"])?;
        let mut r = row.clone();
        if let Some(prior) = row.get("supersedes") {
            parents.insert(name, id(prior)?);
            r.as_object_mut().ok_or("MALFORMED")?.remove("supersedes");
        }
        dossier(
            &json!({"contract_id":contract,"baseline":null,"current":r,"comparisons":[]}),
            cutoff,
        )?;
        require(tips.insert(name, r).is_none(), "IDENTITY_CONFLICT")?;
    }
    for key in parents.keys() {
        let mut seen = Set::new();
        let mut at = *key;
        while let Some(previous) = parents.get(at) {
            require(tips.contains_key(*previous), "REVISION_GAP")?;
            require(seen.insert(at), "REVISION_CYCLE")?;
            at = previous;
        }
    }
    for parent in parents.values() {
        tips.remove(*parent);
    }
    match tips.len() {
        0 => Ok(V::Null),
        1 => Ok(tips.pop_first().unwrap().1),
        _ => {
            let evidence = tips
                .values()
                .map(|v| txt(&v["evidence_id"]))
                .collect::<Set<_>>();
            let hash = digest(&json!(tips));
            Ok(
                json!({"contract_id":contract,"source_id":null,"status":"ambiguous","revision_id":hash,"terms_hash":hash,"evidence_id":hash,"mapping_revision":"ambiguous","received_at":cutoff,"eligible_at":cutoff,"competing_evidence":evidence}),
            )
        }
    }
}
fn dossier(v: &V, cutoff: &str) -> R<()> {
    fields(v, "baseline current comparisons contract_id")?;
    let contract = id(&v["contract_id"])?;
    let mut seen = Set::new();
    for key in ["baseline", "current"] {
        let r = v.get(key).ok_or("MISSING_FIELD")?;
        if r.is_null() {
            continue;
        }
        fields(
            r,
            "revision_id contract_id source_id status published_at received_at eligible_at terms_hash evidence_id mapping_revision approval_id alias_conflict competing_evidence",
        )?;
        require(
            r["contract_id"] == contract
                && seen.insert(id(&r["evidence_id"])?)
                && matches!(
                    txt(&r["status"]),
                    "complete" | "ambiguous" | "withdrawn" | "stale"
                )
                && r["terms_hash"].as_str().is_some_and(trust::is_hash),
            "UNSCOPED_EVIDENCE",
        )?;
        for k in ["mapping_revision", "revision_id"] {
            id(&r[k])?;
        }
        require(r.get("source_id").is_some(), "MISSING_FIELD")?;
        for k in ["approval_id", "source_id"] {
            if !r[k].is_null() {
                id(&r[k])?;
            }
        }
        if let Some(a) = r.get("alias_conflict") {
            require(
                a.is_boolean() && r["status"] == "ambiguous",
                "INVALID_ALIAS",
            )?;
        }
        if let Some(competing) = r.get("competing_evidence") {
            unique(competing)?;
            require(
                r["status"] == "ambiguous" && rows(competing)?.len() >= 2,
                "INVALID_AMBIGUITY",
            )?;
        }
        let (received, eligible) = (txt(&r["received_at"]), txt(&r["eligible_at"]));
        require(
            valid_time(received)
                && valid_time(eligible)
                && received <= eligible
                && eligible <= cutoff,
            "NOT_ELIGIBLE",
        )?;
        if let Some(p) = r.get("published_at") {
            require(valid_time(txt(p)) && txt(p) <= received, "CLOCK_REVIEW")?
        }
    }
    let mut mappings = Set::new();
    for p in rows(&v["comparisons"])? {
        fields(p, "contract_id comparison_id mapping_revision")?;
        id(&p["mapping_revision"])?;
        require(
            p["contract_id"] == contract && mappings.insert(id(&p["comparison_id"])?),
            "UNSCOPED_COMPARISON",
        )?;
    }
    Ok(())
}
const TIME: &str = "2026-01-01T00:06:00.000000Z";
fn fixture_revision(name: &str) -> V {
    let (source, status) = match name {
        "R1" | "R2" => (json!("HarborOffice"), "complete"),
        "R3" | "R4" => (json!("FestivalOffice"), "complete"),
        "stale" => (json!("HarborOffice"), "stale"),
        "withdrawn" => (V::Null, "withdrawn"),
        _ => (V::Null, "ambiguous"),
    };
    json!({"revision_id":name,"contract_id":"F7","source_id":source,"status":status,"received_at":TIME,"eligible_at":TIME,"terms_hash":hash(name.as_bytes()),"evidence_id":format!("ev-{name}"),"mapping_revision":"M1"})
}
fn pair(f: &V) -> V {
    let mut baseline = if let Some(b) = f["baseline"].as_str() {
        fixture_revision(b)
    } else {
        V::Null
    };
    if !baseline.is_null() {
        baseline["approval_id"] = json!("reviewed")
    }
    let mut current = if let Some(c) = f["current"].as_str() {
        fixture_revision(c)
    } else {
        V::Null
    };
    if f["alias_conflict"] == true {
        current["alias_conflict"] = json!(true);
    }
    let mut d = json!({"contract_id":"F7","baseline":baseline,"current":current,"comparisons":[{"comparison_id":"P8","contract_id":"F7","mapping_revision":"M1"},{"comparison_id":"P7","contract_id":"F7","mapping_revision":"M1"}]});
    if f["id"] == "RS08" {
        d["comparisons"][1] =
            json!({"comparison_id":"P9","contract_id":"Other","mapping_revision":"M2"});
    }
    d
}
fn checks(version: &str) -> V {
    let fs = fixtures();
    let mut checks = vec![];
    for f in fs.as_array().unwrap() {
        if f.get("since").is_some_and(|x| x != version) {
            continue;
        }
        checks.push(json!({"id":f["id"],"input":digest(&pair(f)),"expected":digest(f)}));
    }
    json!(checks)
}
fn sign_report(v: &V) -> R<V> {
    use ed25519_dalek::{Signer, SigningKey};
    let mut seed = [0; 32];
    crate::platform::entropy(&mut seed).map_err(|_| "ENTROPY_UNAVAILABLE")?;
    let one_time = SigningKey::from_bytes(&seed);
    let mut att = json!({"purpose":"bc.conformance/1.local-test","report_hash":digest(v),"key":one_time.verifying_key().to_bytes(),"scope":"ephemeral, no publisher authority"});
    let signature = one_time.sign(att.to_string().as_bytes()).to_bytes();
    att["signature"] = json!(signature.as_slice());
    Ok(att)
}
fn conformance(item: &trust::Checked, s: &mut V, root: &Path) -> R {
    require(item.native, "TRUST_REQUIRED")?;
    let fs = profile::suite(item, root)?;
    let version = txt(&item.manifest["version"]);
    let mut results = vec![];
    let mut failures = vec![];
    let mut simulation = json!({"id":"test","seq":1});
    let selection = json!({"lock":"conformance","digest_sink":true});
    for f in rows(&fs)? {
        if f.get("since").is_some_and(|v| v != version) {
            continue;
        }
        let result = (|| -> R {
            if !profile::legacy(&item.manifest) {
                let (d, time) = (&f["input"], txt(&f["cutoff"]));
                let first = runner::evaluate(item, d, 1, time, root)?;
                let second = runner::evaluate(item, d, 1, time, root)?;
                require(
                    first["proposal"] == second["proposal"]
                        && first["input_hash"] == second["input_hash"],
                    "NONDETERMINISTIC",
                )?;
                require(first["proposal"] == f["expected"], "FIXTURE_MISMATCH")?;
                return Ok(json!({"first":first,"second":second}));
            }
            let mut d = pair(f);
            if f["id"] == "RS08" {
                let reason = dossier(&d, TIME).unwrap_err();
                require(reason == "UNSCOPED_COMPARISON", "COMPARISON_LEAK")?;
                return Ok(json!({"rejected":reason,"process_calls":0}));
            }
            let r = runner::evaluate(item, &d, 1, TIME, root)?;
            require(
                r["proposal"]["reason"] == f["reason"] && r["proposal"]["status"] == f["status"],
                "FIXTURE_MISMATCH",
            )?;
            if let Some(c) = f.get("comparisons") {
                require(r["proposal"]["comparison_ids"] == *c, "COMPARISON_LEAK")?;
            }
            let r2 = runner::evaluate(item, &d, 1, TIME, root)?;
            require(
                r["proposal"] == r2["proposal"] && r["input_hash"] == r2["input_hash"],
                "NONDETERMINISTIC",
            )?;
            let mut trial = json!({"first":r,"second":r2,"semantic":digest(&r["proposal"])});
            if f["id"] == "RS03" {
                let first = commit_sink(&mut simulation, &selection, &d, &r);
                let second = commit_sink(&mut simulation, &selection, &d, &r2);
                require(
                    first == second
                        && simulation["reviews"]
                            .as_object()
                            .is_some_and(|m| m.len() == 1)
                        && simulation["components"]["digest"]
                            .as_object()
                            .is_some_and(|m| m.len() == 1),
                    "DUPLICATE",
                )?;
                trial["sink_keys"] = first;
            }
            if f["id"] == "RS04" {
                let later = "2026-01-01T00:08:00.000000Z";
                d["current"] = fixture_revision(txt(&f["later"]));
                d["current"]["received_at"] = json!(later);
                d["current"]["eligible_at"] = json!(later);
                require(dossier(&d, TIME).is_err(), "FUTURE_LEAK")?;
                let after = runner::evaluate(item, &d, 2, later, root)?;
                require(after["proposal"]["reason"] == f["then"], "FIXTURE_MISMATCH")?;
                trial["later"] = after;
            }
            Ok(trial)
        })();
        match result {
            Ok(value) => {
                let (expected, actual) = if profile::legacy(&item.manifest) {
                    (f, &value)
                } else {
                    (&f["expected"], &value["first"]["proposal"])
                };
                results.push(json!({"id":f["id"],"expected_hash":digest(expected),"actual_hash":digest(actual),"details":value}));
            }
            Err(error) => {
                failures.push(json!({"case":f["id"],"code":error}));
                break;
            }
        }
    }
    let fresh = trust::check(root, &item.alias, txt(&s["id"]))?;
    require(
        fresh.native
            && fresh.policy == item.policy
            && fresh.attestation_hash == item.attestation_hash,
        "TRUST_REQUIRED",
    )?;
    let report = json!({"schema":"bc.conformance/1","host":host_hash()?,"target":TARGET,"artifact":item.manifest["artifacts"][0]["sha256"],"manifest":item.manifest_hash,"attestation":item.attestation_hash,"graph":graph::default_graph(&item.manifest,true),"suite":digest(&fs),"policy":item.policy,"reviewer":s["actor"],"at":now(),"cases":results,"failures":failures});
    let key = digest(&report);
    let sig = sign_report(&report)?;
    s["records"][&key] = report;
    if failures.is_empty() {
        s["components"]["tested"][&item.manifest_hash] = json!(key);
        Ok(json!({"report":key,"signature":sig,"failures":[],"passed":results.len()}))
    } else {
        s["components"]["tested"][&item.manifest_hash] = V::Null;
        Ok(json!({"report":key,"signature":sig,"failures":failures,"status":"partial"}))
    }
}
fn tested(item: &trust::Checked, s: &V) -> R<()> {
    let key = id(&s["components"]["tested"][&item.manifest_hash]).map_err(|_| "TEST_REQUIRED")?;
    let record = &s["records"][key];
    require(
        item.native
            && digest(record) == key
            && record["target"] == TARGET
            && record["manifest"] == item.manifest_hash
            && record["host"] == host_hash()?
            && record["attestation"] == item.attestation_hash
            && record["policy"] == item.policy
            && record["suite"] == profile::suite_hash(&item.manifest)?
            && record["failures"] == json!([]),
        "TEST_REQUIRED",
    )
}
fn commit_sink(s: &mut V, active: &V, d: &V, r: &V) -> V {
    let p = &r["proposal"];
    let decision = digest(&json!([s["id"], active["lock"], r["input_hash"]]));
    let kind = active["capability"].as_str().unwrap_or("source-change");
    let legacy = kind == "source-change";
    let mut identity = json!([
        s["id"],
        "review",
        d["contract_id"],
        p["baseline_revision"],
        p["current_revision"],
        p["comparison_ids"],
        p["reason"]
    ]);
    if !legacy {
        identity = json!([identity, active["identity"], kind]);
    }
    let key = digest(&identity);
    let mut sinks = json!({});
    if p["status"] == "REVIEW" {
        if s["reviews"][&key].is_null() {
            let (review_kind, limitation) = if legacy {
                (
                    "source-change",
                    "Source changed or uncertain. Recheck all comparison terms before relying on them.",
                )
            } else {
                (
                    "component-review",
                    "A local decision module requested review. Check the underlying evidence.",
                )
            };
            s["reviews"][&key] = json!({"id":key,"kind":review_kind,"capability":kind,"status":"open","risk":"material","target":decision,"seq":s["seq"],"contract":d["contract_id"],"previous":p["previous_source"],"observed":p["observed_source"],"reason":p["reason"],"comparisons":p["comparison_ids"],"limitation":limitation});
        }
        sinks["review"] = json!(key);
        for pair in rows(&p["comparison_ids"]).unwrap() {
            s["components"]["suspended"][txt(pair)] = json!(key);
        }
        if active["digest_sink"] == true {
            let dk = digest(&json!([s["id"], "digest", key]));
            if s["components"]["digest"][&dk].is_null() {
                s["components"]["digest"][&dk] = json!({"schema":"bc.monitor-digest/1","id":dk,"decision":decision,"review":key,"seq":s["seq"]});
                s["records"][&dk] = s["components"]["digest"][&dk].clone();
            }
            sinks["digest"] = json!(dk);
        }
    }
    if s["records"][&decision].is_null() {
        s["records"][&decision] = json!({"schema":"bc.monitor-decision/1","id":decision,"lock":active["lock"],"dossier":d,"proposal":p,"sinks":sinks,"seq":s["seq"],"input_hash":r["input_hash"],"manifest_hash":r["manifest_hash"]});
    }
    sinks["decision"] = json!(decision);
    sinks
}
fn adopt(a: &V, s: &mut V) -> R {
    require(
        s["actor"] == "owner" && a["kind"] == "source-adoption" && a["disposition"] == "accept",
        "FORBIDDEN",
    )?;
    let key = id(&a["target"])?;
    let r = &s["reviews"][key];
    require(
        r["kind"] == "source-change" && r["status"] == "open" && r["reason"] == "source-changed",
        "REVIEW_REQUIRED",
    )?;
    let proposal = &s["records"][id(&r["target"])?];
    let mut replacement = proposal["dossier"]["current"].clone();
    let scope = id(&replacement["contract_id"])?.to_owned();
    require(
        a["scope"] == scope
            && rows(&a["basis"])?.contains(&replacement["evidence_id"])
            && rows(&a["basis"])?.contains(&replacement["mapping_revision"]),
        "MAPPING_REQUIRED",
    )?;
    let rev = digest(&json!([key, a, s["seq"]]));
    replacement["approval_id"] = json!(rev);
    s["records"][&rev] = json!({"scope":scope,"basis":a["basis"],"prior":key,"replacement":replacement,"seq":s["seq"],"reviewer":s["actor"]});
    s["components"]["adopted"][&scope] = replacement;
    s["reviews"][key]["status"] = json!("accepted");
    s["reviews"][key]["adoption"] = json!(rev);
    Ok(
        json!({"revision":rev,"tasks":[],"comparisons":"remain suspended until independently reviewed"}),
    )
}
/// Handle input.submit source=rules. This profile accepts owner-reviewed synthetic inputs only.
pub fn submit(a: &V, s: &mut V, root: &Path) -> R {
    require(
        s["actor"] == "owner"
            && a["source"] == "rules"
            && s["state"] == "Running"
            && s["offline"] != true
            && s["revoked"] != true,
        "FORBIDDEN",
    )?;
    let delivery = id(&a["delivery"])?;
    let active = s["components"]["active"].clone();
    let item = active_item(s, root)?;
    let request = &a["record"];
    fields(
        request,
        "schema contract_id baseline current comparisons cutoff history",
    )?;
    require(
        request["schema"] == "bc.paired-rules/1",
        "UNSUPPORTED_VERSION",
    )?;
    let cutoff = txt(&request["cutoff"]);
    require(
        valid_time(cutoff) && cutoff <= now().as_str(),
        "INVALID_CLOCK",
    )?;
    let mut d = projected(request, "baseline current comparisons contract_id");
    if let Some(history) = request.get("history") {
        require(request.get("current").is_none(), "AMBIGUOUS_FRAME")?;
        d["current"] = select_revision(history, id(&d["contract_id"])?, cutoff)?;
    }
    let key = if profile::legacy(&item.manifest) {
        digest(&json!([cutoff, d]))
    } else {
        digest(&json!([
            active["identity"],
            active["capability"],
            cutoff,
            d
        ]))
    };
    if let Some(old) = s["components"]["delivery"].get(delivery) {
        require(old["hash"] == key, "IDENTITY_CONFLICT")?;
        return Ok(json!({"receipt":old["receipt"],"disposition":"duplicate"}));
    }
    if let Some(done) = s["components"]["processed"].get(&key).cloned() {
        s["components"]["delivery"][delivery] = json!({"hash":key,"receipt":done["receipt"]});
        return Ok(
            json!({"receipt":done["receipt"],"disposition":"duplicate","sinks":done["sinks"]}),
        );
    }
    let c = id(&d["contract_id"])?;
    let adopted = &s["components"]["adopted"][c];
    if !adopted.is_null() && profile::legacy(&item.manifest) {
        d["baseline"] = adopted.clone()
    }
    dossier(&d, cutoff)?;
    let identity = digest(&json!([d["contract_id"], d["current"]["revision_id"]]));
    let revision_hash = digest(&d["current"]);
    if !d["current"].is_null() {
        require(
            s["components"]["revisions"]
                .get(&identity)
                .is_none_or(|r| *r == revision_hash),
            "IDENTITY_CONFLICT",
        )?;
    }
    let seq = s["seq"].as_u64().ok_or("INVALID_SEQUENCE")?;
    let r = match runner::evaluate(&item, &d, seq, cutoff, root) {
        Ok(v) => v,
        Err(reason) => {
            let receipt = digest(&json!([delivery, seq, key]));
            s["components"]["active"]["enabled"] = json!(false);
            s["records"][&receipt] = json!({"id":receipt,"delivery":delivery,"manifest":item.manifest_hash,"hash":key,"reason":reason,"seq":seq,"status":"quarantined"});
            return Ok(
                json!({"receipt":receipt,"status":"partial","disposition":"quarantined","reason":reason}),
            );
        }
    };
    let fresh = trust::check(root, &item.alias, id(&s["id"])?)?;
    require(
        fresh.native
            && fresh.policy == item.policy
            && fresh.attestation_hash == item.attestation_hash,
        "TRUST_REQUIRED",
    )?;
    let sinks = commit_sink(s, &active, &d, &r);
    let receipt = digest(&json!([delivery, seq, key]));
    s["records"][&receipt] =
        json!({"id":receipt,"delivery":delivery,"hash":key,"seq":seq,"proof":r,"sinks":sinks});
    s["components"]["delivery"][delivery] = json!({"hash":key,"receipt":receipt});
    s["components"]["processed"][&key] = json!({"receipt":receipt,"sinks":sinks});
    if !d["current"].is_null() {
        s["components"]["revisions"][&identity] = json!(revision_hash);
    }
    Ok(json!({"receipt":receipt,"disposition":"accepted","sinks":sinks,"proposal":r["proposal"]}))
}
fn bump(s: &mut V) -> R<String> {
    let rev = s["rev"]
        .as_u64()
        .ok_or("PROJECT_REQUIRED")?
        .checked_add(1)
        .ok_or("QUOTA")?;
    let name = format!("R{rev}");
    s["rev"] = json!(rev);
    s["revision"] = json!(name);
    s["definitions"][&name] = s["draft"].clone();
    s["components"]["history"][&name] = s["components"]["active"].clone();
    Ok(name)
}
fn activate(op: &str, a: &V, s: &mut V, root: &Path) -> R {
    require(
        matches!(txt(&s["state"]), "Paused" | "Stopped") && s["offline"] != true,
        "BOUNDARY_REQUIRED",
    )?;
    let slot = id(&a["slot"])?;
    require(matches!(slot, "monitor" | "digest"), "PROTECTED_SLOT")?;
    let mut active = s["components"]["active"].clone();
    if matches!(
        op,
        "component.upgrade" | "component.rollback" | "component.remove"
    ) {
        let snapshot = id(&a["snapshot"])?;
        require(
            s["snapshots"][snapshot]["snapshot"] == snapshot,
            "SNAPSHOT_REQUIRED",
        )?;
    }
    if matches!(op, "component.disable" | "component.remove") {
        require(active.is_object(), "UNKNOWN_COMPONENT")?;
        if slot == "digest" {
            // Narrow the existing selection without relaunching any process.
            let mut lock = s["records"][id(&active["lock"])?].clone();
            require(digest(&lock) == active["lock"], "INTEGRITY")?;
            for key in ["nodes", "edges", "order"] {
                let values = lock["graph"][key].as_array_mut().ok_or("INTEGRITY")?;
                values.retain(|v| v != "digest" && v["id"] != "digest" && v["to"] != "digest");
            }
            lock["revision"] = json!(format!(
                "R{}",
                s["rev"]
                    .as_u64()
                    .ok_or("STALE_REV")?
                    .checked_add(1)
                    .ok_or("QUOTA")?
            ));
            let next = digest(&lock);
            s["records"][&next] = lock;
            active["lock"] = json!(next);
            active["digest_sink"] = json!(false);
        } else if op == "component.remove" {
            active = V::Null;
        } else {
            active["enabled"] = json!(false);
        }
        s["components"]["active"] = active;
        let revision = bump(s)?;
        return Ok(
            json!({"revision":revision,"retained":["decisions","receipts","locks"],"blocked":if slot=="monitor"{vec!["monitor"]}else{vec![]}}),
        );
    }
    require(slot == "monitor", "PROTECTED_SLOT")?;
    let mut sink = true;
    let chosen = match op {
        "component.pin" => {
            require(
                active["lock"] == a["lock"]
                    && active["manifest_hash"] == a["digest"]
                    && active["version"] == a["version"],
                "CONFLICT",
            )?;
            id(&active["alias"])?
        }
        "component.add" => {
            require(active.is_null() || active["enabled"] == false, "CONFLICT")?;
            id(&a["component"])?
        }
        "component.upgrade" => {
            require(active.is_object(), "UNKNOWN_COMPONENT")?;
            id(&a["replacement"])?
        }
        "component.rollback" => {
            let prior = &s["components"]["history"][id(&a["prior"])?];
            require(
                active.is_object() && prior["enabled"] == true,
                "UNKNOWN_COMPONENT",
            )?;
            sink = prior["digest_sink"] == true;
            id(&prior["alias"])?
        }
        _ => return Err("UNKNOWN_OPERATION".into()),
    };
    let item = trust::check(root, chosen, id(&s["id"])?)?;
    tested(&item, s)?;
    let m = &item.manifest;
    let name = format!("{}/{}", txt(&m["publisher"]), txt(&m["id"]));
    let prior = &s["components"]["pins"][&name];
    let replace = matches!(op, "component.upgrade" | "component.rollback");
    if replace {
        require(
            active["identity"] == name
                && active["permissions"] == m["permissions"]
                && active["capability"].as_str().unwrap_or("source-change")
                    == m["capabilities"][0]["name"],
            "REVIEW_REQUIRED",
        )?;
    }
    if op == "component.rollback" {
        require(
            s["components"]["history"][id(&a["prior"])?]["manifest_hash"] == item.manifest_hash,
            "INTEGRITY",
        )?;
    }
    if op == "component.pin" {
        s["components"]["pins"][&name] = json!(item.manifest_hash);
        let revision = bump(s)?;
        return Ok(json!({"revision":revision,"lock":active["lock"]}));
    }
    let mut draft = json!({"component":chosen,"digest_sink":sink});
    if replace {
        draft["replace_pin"] = prior.clone();
    }
    let selected = std::slice::from_ref(&item);
    let mut next = graph::resolve(selected, s, &draft)?;
    if op != "component.rollback" && a["lock"] != next["lock"] {
        draft["digest_sink"] = json!(false);
        next = graph::resolve(selected, s, &draft)?;
        require(a["lock"] == next["lock"], "INTEGRITY")?;
        sink = false;
    }
    if replace && !prior.is_null() {
        s["components"]["pins"][&name] = json!(item.manifest_hash);
    }
    let h = id(&next["lock"])?;
    s["records"][h] = next["inline"][0]["value"].clone();
    s["components"]["active"] = json!({"identity":name,"version":m["version"],"capability":m["capabilities"][0]["name"],"manifest_hash":item.manifest_hash,"lock":h,"alias":item.alias,"permissions":m["permissions"],"enabled":true,"digest_sink":sink});
    let revision = bump(s)?;
    Ok(
        json!({"revision":revision,"slot":slot,"lock":h,"migration":"stateless","state":"receipt-ledger-retained"}),
    )
}
pub fn handle(op: &str, a: &V, s: &mut V, root: &Path) -> R {
    if op.starts_with("component.") && lesson::handles(a) {
        return lesson::handle(op, a, s);
    }
    let project = s["id"].as_str().unwrap_or("author");
    // Always permit inspection and the safe removal of legacy bindings.
    let compatible = supports_monitor(s);
    if !compatible
        && !matches!(
            op,
            "component.inspect" | "component.verify" | "component.remove" | "component.disable"
        )
    {
        return Err("INCOMPATIBLE_TEMPLATE".into());
    }
    match op {
        "component.inspect" => {
            let alias = id(&a["source"])?;
            let m = trust::manifest(root, alias)?;
            let verified = trust::check(root, alias, project);
            let mut needs = match &verified {
                Ok(c) if c.native => vec![],
                Ok(_) => vec!["TRUST_REQUIRED"],
                Err(reason) => vec![reason.as_str()],
            };
            if !compatible {
                needs.push("INCOMPATIBLE_TEMPLATE");
            }
            let mut metadata = projected(
                &m,
                "schema publisher id version kind protocol capabilities limits permissions",
            );
            metadata["compatibility"] = compatibility();
            if verified.is_ok() {
                metadata["provenance"] =
                    projected(&m["provenance"], "source tree_hash produced_at audit");
                metadata["artifact"] = m["artifacts"][0]["sha256"].clone();
            }
            // No executable path or unreviewed annotation is interpreted.
            Ok(
                json!({"manifest":metadata,"digest":digest(&m),"trust":if verified.is_ok(){"local-test"}else{"unverified"},"needs":needs,"availability":needs.is_empty(),"isolation":"trusted same-user. Can read user files. No enforced memory or network boundary."}),
            )
        }
        "component.verify" => {
            require(a["target"] == TARGET, "UNSUPPORTED_TARGET")?;
            let item = trust::check(root, id(&a["component"])?, project)?;
            Ok(
                json!({"origin":"local","integrity":"verified","compatibility":if compatible{"compatible"}else{"incompatible"},"findings":if compatible{json!([])}else{json!(["INCOMPATIBLE_TEMPLATE"])},"permission":if item.native{"granted"}else{"withheld"},"availability":compatible && item.native,"revocation":"offline local pin only","manifest_hash":item.manifest_hash,"policy":item.policy}),
            )
        }
        "component.resolve" => {
            unique(&a["available"])?;
            let aliases = rows(&a["available"])?;
            require(aliases.len() <= 16, "QUOTA")?;
            let mut items = vec![];
            for alias in aliases {
                let mut item = trust::check(root, id(alias)?, project)?;
                item.binary = Vec::new();
                items.push(item);
            }
            graph::resolve(&items, s, &a["draft"])
        }
        "component.test" => {
            require(
                !matches!(txt(&s["state"]), "Running" | "Starting" | "Recovering"),
                "BOUNDARY_REQUIRED",
            )?;
            let item = trust::check(root, id(&a["component"])?, project)?;
            let suite = if profile::legacy(&item.manifest) {
                "source-watch-v1"
            } else {
                "paired-review-v1"
            };
            require(
                a["target"] == TARGET && a["suite"] == suite,
                "PROFILE_UNAVAILABLE",
            )?;
            conformance(&item, s, root)
        }
        "review.record" => adopt(a, s),
        _ => activate(op, a, s, root),
    }
}
