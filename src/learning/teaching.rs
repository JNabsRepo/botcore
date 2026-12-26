//! Loop B, the product loop, Core side. A deterministic synthetic learner is
//! used to diagnose a confusion between publication time and receipt
//! (knowledge) time, reproduce it, and test whether an explanation transfers
//! unaided to a different subject.
//!
//! The learner is a fixture, not a person. Results exercise control flow and
//! the shape of evidence only. They are never evidence about real readers.
//!
//! Learner rule: a learner holds three beliefs (which clock decides what was
//! known, whether the closing instant itself counts, and what to do when the
//! receipt time is missing). Reading an explanation, the learner adopts a
//! claimed belief only when the explanation shows a worked example that
//! actually discriminates that belief and whose stated answer agrees with the
//! claim. Abstract statements without a discriminating example change nothing.
use super::{R, V, digest, enqueue, json, named, save, text};
use std::collections::BTreeMap as Map;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Learner {
    pub received: bool,
    pub inclusive: bool,
    pub missing_unknown: bool,
}
pub const CORRECT: Learner = Learner {
    received: true,
    inclusive: true,
    missing_unknown: true,
};

impl Learner {
    fn json(&self) -> V {
        json!({"time_basis":if self.received {"received"} else {"published"},
            "boundary":if self.inclusive {"inclusive"} else {"exclusive"},
            "missing":if self.missing_unknown {"unknown"} else {"use-published"}})
    }
    fn parse(v: &V) -> R<Self> {
        let o = v.as_object().ok_or("INVALID_FIELD")?;
        if o.keys()
            .any(|k| !matches!(k.as_str(), "time_basis" | "boundary" | "missing"))
        {
            return Err("UNKNOWN_FIELD".into());
        }
        let pick = |k: &str, a: &str, b: &str| -> R<bool> {
            match text(&v[k]) {
                x if x == a => Ok(true),
                x if x == b => Ok(false),
                _ => Err("INVALID_FIELD".into()),
            }
        };
        Ok(Self {
            received: pick("time_basis", "received", "published")?,
            inclusive: pick("boundary", "inclusive", "exclusive")?,
            missing_unknown: pick("missing", "unknown", "use-published")?,
        })
    }
    fn all() -> Vec<Self> {
        let mut v = vec![];
        for received in [true, false] {
            for inclusive in [true, false] {
                for missing_unknown in [true, false] {
                    v.push(Self {
                        received,
                        inclusive,
                        missing_unknown,
                    })
                }
            }
        }
        v
    }
    /// The learner's unaided answer for one item.
    pub fn answer(&self, it: &Item) -> &'static str {
        let t = if self.received {
            match (&it.received, self.missing_unknown) {
                (Some(r), _) => Some(r.as_str()),
                (None, true) => None,
                (None, false) => it.published.as_deref(),
            }
        } else {
            it.published.as_deref()
        };
        match t {
            None => "unknown",
            Some(t) if t < it.cutoff.as_str() || (self.inclusive && t == it.cutoff) => "known",
            Some(_) => "not-known",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub subject: String,
    pub published: Option<String>,
    pub received: Option<String>,
    pub cutoff: String,
    pub answer: Option<String>,
    /// `cleared` only when the item is newly authored or otherwise cleared
    /// for reuse in a regression fixture. Licensed lesson material is never
    /// cleared.
    pub rights: Option<String>,
}
impl Item {
    fn cleared(&self) -> bool {
        self.rights.as_deref() == Some("cleared")
    }
}
fn opt_time(v: &V) -> R<Option<String>> {
    if v.is_null() {
        Ok(None)
    } else {
        Ok(Some(super::date(v)?.to_owned()))
    }
}
fn item(v: &V) -> R<Item> {
    let o = v.as_object().ok_or("INVALID_FIELD")?;
    if o.keys().any(|k| {
        !matches!(
            k.as_str(),
            "id" | "subject" | "published" | "received" | "cutoff" | "answer" | "rights"
        )
    }) {
        return Err("UNKNOWN_FIELD".into());
    }
    let rights = match v.get("rights") {
        None => None,
        Some(r) => Some(named(r)?.to_owned()),
    };
    let answer = match v.get("answer") {
        None => None,
        Some(a) if matches!(text(a), "known" | "not-known" | "unknown") => Some(text(a).to_owned()),
        _ => return Err("INVALID_FIELD".into()),
    };
    Ok(Item {
        id: named(&v["id"])?.to_owned(),
        subject: named(&v["subject"])?.to_owned(),
        published: opt_time(&v["published"])?,
        received: opt_time(&v["received"])?,
        cutoff: super::date(&v["cutoff"])?.to_owned(),
        answer,
        rights,
    })
}
fn items(a: &V) -> R<Vec<Item>> {
    let list = a["items"].as_array().ok_or("ITEMS_REQUIRED")?;
    if list.is_empty() || list.len() > 500 {
        return Err("INVALID_RANGE".into());
    }
    list.iter().map(item).collect()
}

/// Which beliefs an explanation can actually move, and which examples are
/// inconsistent with what it claims.
pub fn adopt(start: Learner, e: &V) -> (Learner, Vec<&'static str>, Vec<String>) {
    let claims = &e["claims"];
    let mut target = start;
    let mut adopted = vec![];
    let mut inconsistent = vec![];
    let mut claimed = CORRECT;
    if let Some(b) = claims.get("time_basis") {
        claimed.received = b == "received";
    }
    if let Some(b) = claims.get("boundary") {
        claimed.inclusive = b == "inclusive";
    }
    if let Some(b) = claims.get("missing") {
        claimed.missing_unknown = b == "unknown";
    }
    let examples: Vec<Item> = e["examples"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| item(x).ok())
        .collect();
    for ex in &examples {
        if ex.answer.as_deref() != Some(claimed.answer(ex)) {
            inconsistent.push(ex.id.clone());
        }
    }
    let consistent: Vec<&Item> = examples
        .iter()
        .filter(|x| !inconsistent.contains(&x.id))
        .collect();
    let flip = |f: &dyn Fn(&mut Learner)| {
        let mut other = claimed;
        f(&mut other);
        consistent
            .iter()
            .any(|x| other.answer(x) != claimed.answer(x))
    };
    if claims.get("time_basis").is_some() && flip(&|l| l.received = !l.received) {
        target.received = claimed.received;
        adopted.push("time_basis");
    }
    if claims.get("boundary").is_some() && flip(&|l| l.inclusive = !l.inclusive) {
        target.inclusive = claimed.inclusive;
        adopted.push("boundary");
    }
    if claims.get("missing").is_some() && flip(&|l| l.missing_unknown = !l.missing_unknown) {
        target.missing_unknown = claimed.missing_unknown;
        adopted.push("missing");
    }
    (target, adopted, inconsistent)
}

pub(super) fn check_explanation(e: &V) -> R<()> {
    let o = e.as_object().ok_or("EXPLANATION_REQUIRED")?;
    if o.keys().any(|k| {
        !matches!(
            k.as_str(),
            "id" | "version" | "subject" | "text" | "claims" | "examples" | "previous"
        )
    }) {
        return Err("UNKNOWN_FIELD".into());
    }
    named(&e["id"])?;
    named(&e["subject"])?;
    if !e["version"].is_u64()
        || e["text"]
            .as_str()
            .is_none_or(|t| t.trim().is_empty() || t.len() > 4096)
    {
        return Err("INVALID_FIELD".into());
    }
    for x in e["examples"].as_array().ok_or("INVALID_FIELD")? {
        item(x)?;
    }
    Ok(())
}

fn run_items(l: Learner, list: &[Item]) -> (u64, Vec<V>) {
    let mut correct = 0;
    let mut errors = vec![];
    for it in list {
        let expected = it
            .answer
            .clone()
            .unwrap_or_else(|| CORRECT.answer(it).to_owned());
        let got = l.answer(it);
        if got == expected {
            correct += 1
        } else {
            errors.push(json!({"item":it.id,"expected":expected,"answered":got}))
        }
    }
    (correct, errors)
}

fn transfer_one(start: Learner, e: &V, list: &[Item]) -> V {
    let (after, adopted, inconsistent) = adopt(start, e);
    let (before_ok, _) = run_items(start, list);
    let (ok, errors) = run_items(after, list);
    json!({"explanation":{"id":e["id"],"version":e["version"],"digest":digest(e)},"before":start.json(),"after":after.json(),
        "adopted":adopted,"inconsistent_examples":inconsistent,"correct_before":before_ok,"correct":ok,"total":list.len(),
        "accuracy":super::exact::Frac::new(ok as i128, list.len() as u128).map(|f| f.json()),"errors":errors})
}

pub fn run(s: &mut V, a: &V) -> R {
    let phase = text(&a["phase"]);
    let result = match phase {
        "diagnose" => {
            let list = items(a)?;
            let answers = a["learner"]["answers"]
                .as_object()
                .ok_or("ANSWERS_REQUIRED")?;
            let given: Map<&str, &str> =
                answers.iter().map(|(k, v)| (k.as_str(), text(v))).collect();
            if list.iter().any(|it| !given.contains_key(it.id.as_str())) {
                return Err("ANSWERS_REQUIRED".into());
            }
            let consistent: Vec<Learner> = Learner::all()
                .into_iter()
                .filter(|l| list.iter().all(|it| l.answer(it) == given[it.id.as_str()]))
                .collect();
            let errors: Vec<&str> = list
                .iter()
                .filter(|it| CORRECT.answer(it) != given[it.id.as_str()])
                .map(|it| it.id.as_str())
                .collect();
            // The confusion is diagnosed only when every consistent model
            // uses publication time and nothing else explains the answers.
            let confusion = !consistent.is_empty() && consistent.iter().all(|l| !l.received);
            let (code, class, label) = if errors.is_empty() {
                ("NONE", "none", "no misconception shown")
            } else if confusion {
                (
                    "LATE_RECEIPT",
                    "misunderstanding",
                    "publication time used as knowledge time",
                )
            } else {
                (
                    "OTHER_WITH_NOTE",
                    "unknown",
                    "answers fit no single learner model",
                )
            };
            json!({"subject":a.get("subject"),"reason_code":code,"miss_class":class,"label":label,
                "consistent_models":consistent.iter().map(Learner::json).collect::<Vec<_>>(),"errors":errors,
                "synthetic":true})
        }
        "reproduce" => {
            let list = items(a)?;
            let l = Learner::parse(&a["learner"]["state"])?;
            let (ok, errors) = run_items(l, &list);
            // Reproduced when the same learner errs, and only on items where
            // the two clocks disagree about the cutoff.
            let discriminating: Vec<&str> = list
                .iter()
                .filter(|it| {
                    Learner {
                        received: false,
                        ..CORRECT
                    }
                    .answer(it)
                        != CORRECT.answer(it)
                })
                .map(|it| it.id.as_str())
                .collect();
            let wrong: Vec<&str> = errors.iter().map(|e| text(&e["item"])).collect();
            let reproduced = !wrong.is_empty() && wrong.iter().all(|w| discriminating.contains(w));
            // Minimize: keep the first failing item for each distinct
            // (expected, answered) pair. Each kept item still fails alone.
            let mut seen = vec![];
            let mut minimized = vec![];
            for e in &errors {
                let pair = (
                    text(&e["expected"]).to_owned(),
                    text(&e["answered"]).to_owned(),
                );
                if !seen.contains(&pair) {
                    seen.push(pair);
                    let it = list
                        .iter()
                        .find(|it| it.id == text(&e["item"]))
                        .expect("listed");
                    minimized.push(it);
                }
            }
            let uncleared: Vec<&str> = minimized
                .iter()
                .filter(|it| !it.cleared())
                .map(|it| it.id.as_str())
                .collect();
            let minimized_json: Vec<V> = a["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|x| minimized.iter().any(|it| x["id"] == it.id.as_str()))
                .cloned()
                .collect();
            json!({"learner":l.json(),"correct":ok,"total":list.len(),"errors":errors,
                "discriminating_items":discriminating,"reproduced":reproduced,
                "minimized":minimized_json,"rights_uncleared":uncleared,
                "fixture_ready":reproduced && uncleared.is_empty(),"synthetic":true})
        }
        "transfer" => {
            let e = &a["explanation"];
            check_explanation(e)?;
            let list = items(a)?;
            if list.iter().any(|it| it.subject == text(&e["subject"])) {
                return Err("SAME_SUBJECT".into());
            }
            let start = Learner::parse(&a["learner"]["state"])?;
            let new = transfer_one(start, e, &list);
            let old = match e.get("previous") {
                Some(p) => {
                    check_explanation(p)?;
                    transfer_one(start, p, &list)
                }
                None => V::Null,
            };
            let gain = if old.is_null() {
                V::Null
            } else {
                json!(
                    new["correct"].as_u64().unwrap_or(0) as i64
                        - old["correct"].as_u64().unwrap_or(0) as i64
                )
            };
            json!({"subject":list[0].subject,"explained_on":e["subject"],"unaided":true,"new":new,"old":old,
                "gain_items":gain,"synthetic":true})
        }
        "contrary" => {
            let e = &a["explanation"];
            check_explanation(e)?;
            let p = e.get("previous").ok_or("PREVIOUS_REQUIRED")?;
            check_explanation(p)?;
            let list = items(a)?;
            let profiles = Learner::all();
            let mut contrary = vec![];
            for l in &profiles {
                let (newl, _, _) = adopt(*l, e);
                let (oldl, _, _) = adopt(*l, p);
                for it in &list {
                    let expected = it
                        .answer
                        .clone()
                        .unwrap_or_else(|| CORRECT.answer(it).to_owned());
                    if newl.answer(it) != expected && oldl.answer(it) == expected {
                        contrary.push(json!({"learner":l.json(),"item":it.id,"expected":expected,
                            "new_answer":newl.answer(it),"old_answer":oldl.answer(it)}))
                    }
                }
            }
            json!({"searched":{"profiles":profiles.len(),"items":list.len()},"contrary":contrary,
                "none_found":contrary.is_empty(),"synthetic":true})
        }
        "regression" => {
            let e = &a["explanation"];
            check_explanation(e)?;
            let list = items(a)?;
            // A regression suite is kept and rerun, so it holds only
            // rights-cleared items.
            if list.iter().any(|it| !it.cleared()) {
                return Err("RIGHTS_UNCLEAR".into());
            }
            let mut failures = vec![];
            for l in Learner::all() {
                let (after, _, _) = adopt(l, e);
                let (_, errors) = run_items(after, &list);
                // A good explanation leaves no learner worse than the
                // correct rule on the regression suite once it is adopted.
                if after.received && !errors.is_empty() {
                    failures.push(json!({"learner":l.json(),"after":after.json(),"errors":errors}))
                }
            }
            let (_, from_confused) = run_items(
                adopt(
                    Learner {
                        received: false,
                        ..CORRECT
                    },
                    e,
                )
                .0,
                &list,
            );
            let pass = failures.is_empty() && from_confused.is_empty();
            json!({"explanation":{"id":e["id"],"version":e["version"],"digest":digest(e)},"pass":pass,
                "failures":failures,"confused_learner_errors":from_confused,"synthetic":true})
        }
        "export" => {
            let id = named(&a["lesson"]).map_err(|_| "LESSON_REQUIRED")?;
            return super::decision::lesson_export(s, id);
        }
        _ => return Err("INVALID_PHASE".into()),
    };
    // A run tied to a lesson must test that lesson's own explanation. It is
    // then linked forward from the lesson as a measured result.
    let lesson = match a.get("lesson") {
        None => None,
        Some(l) => {
            let l = named(l)?.to_owned();
            let row = &s["learning"]["lessons"]["rows"][&l];
            if row.is_null() {
                return Err("UNKNOWN_RESOURCE".into());
            }
            if !matches!(phase, "transfer" | "regression")
                || row["content"].get("explanation").map(digest) != Some(digest(&a["explanation"]))
            {
                return Err("LESSON_MISMATCH".into());
            }
            Some(l)
        }
    };
    let mut result = result;
    let id = save(
        s,
        "teaching-run",
        json!({"phase":phase,"args":a,"result":result}),
    );
    if let Some(l) = &lesson {
        let passed = match phase {
            "regression" => result["pass"] == true,
            _ => result["new"]["correct"] == result["new"]["total"],
        };
        let mut list = s["learning"]["lessons"]["rows"][l]["results"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        list.push(json!({"run":id,"phase":phase,"subject":result.get("subject").cloned().unwrap_or(V::Null),"passed":passed}));
        s["learning"]["lessons"]["rows"][l]["results"] = json!(list);
    }
    // A failing regression run on a routed lesson is a detected bad change:
    // withdraw it from every dependent surface and open a linked case.
    if phase == "regression" && result["pass"] == false {
        let digest_ = text(&result["explanation"]["digest"]).to_owned();
        let routed: Vec<String> = s["learning"]["lessons"]["by_digest"][&digest_]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| text(v).to_owned())
            .collect();
        let mut affected = vec![];
        for lesson in &routed {
            affected.extend(super::promotion::withdraw(s, lesson, "regression"));
        }
        if !routed.is_empty() {
            let case = save(
                s,
                "regression",
                json!({"teaching_run":id,"lessons":routed,"affected":affected,
                "next":"lesson.revert for each lesson, which restores the previous reviewed version"}),
            );
            let review = enqueue(s, &case, "regression", "teaching-regression", true);
            for lesson in &routed {
                s["learning"]["lessons"]["rows"][lesson]["state"] = json!("held");
                s["learning"]["lessons"]["rows"][lesson]["case"] = json!(case);
            }
            result["detected"] =
                json!({"case":case,"review":review,"lessons":routed,"affected":affected});
        }
    }
    Ok(json!({"phase":phase,"result":result,"record":id}))
}
