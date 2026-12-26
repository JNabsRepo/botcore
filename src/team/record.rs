//! A team run's records through the one record shape (ruling R7), using
//! W03's adapter `data::chain::append_team`: the input revisions first (a
//! correction after the revision it corrects), then each node receipt, then
//! the run's effect intents, then the run. `known` is the run's logical time.
//!
//! Hypothetical runs (`what_if`, an unapplied draft or an earlier revision)
//! are never the project's answer and are not placed in the evidence chain.
//! One intent id is one logical effect: an intent already in the chain (a
//! repeat of a delivered effect, or the suppressed copy a replay computes)
//! is not appended again, and the run links to the effect's latest vintage.
//! A delivery state change later (reconcile, review) appends a new vintage.
//!
//! Appending never changes the run's answer: the result of each step is
//! recorded on the run (`chain`), and a refusal is listed there, not hidden.
use super::txt;
use serde_json::{Value, json};

/// Chain context for one input revision. Only the purpose the team declared
/// for the input, nothing wider. Public and fictional inputs travel with an
/// export of the project (so a run can be reproduced from the export), unless
/// the project's governance has withheld transfer, as for practice records;
/// private and licensed inputs never do. Never for training or sale.
/// The evidence chain's word for a private port is `owner-private`.
fn input_ctx(s: &Value, plan: &Value, name: &str) -> Value {
    let port = plan["inputs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == name)
        .cloned()
        .unwrap_or_default();
    let class = port["classification"].as_str().unwrap_or("fictional");
    let purpose = port["purpose"].as_str().unwrap_or("review");
    let governed = s["governance"]
        .as_object()
        .is_none_or(|g| g.values().all(|x| x["transfer"] != false));
    let transfer = matches!(class, "public" | "fictional") && governed;
    let class = if class == "private" {
        "owner-private"
    } else {
        class
    };
    json!({"classification":{"/":class},
        "rights":{"ref":format!("team-input/{name}"),"purposes":[purpose],"transfer":transfer,"train":false,"sell":false}})
}

struct Book {
    appended: usize,
    duplicates: usize,
    conflicts: Vec<Value>,
    failed: Vec<Value>,
}

impl Book {
    fn add(&mut self, s: &mut Value, rec: &Value, ctx: &Value, what: String) -> bool {
        match crate::data::chain::append_team(s, rec, ctx) {
            Ok(r) => match txt(&r["disposition"]) {
                "appended" => {
                    self.appended += 1;
                    true
                }
                "duplicate" => {
                    self.duplicates += 1;
                    true
                }
                _ => {
                    self.conflicts
                        .push(json!({"record":what,"reason":r["reason"]}));
                    false
                }
            },
            Err(e) => {
                self.failed.push(json!({"record":what,"error":e}));
                false
            }
        }
    }
}

/// Place run `id` and everything it rests on. Returns the run's `chain` note.
pub fn place_run(s: &mut Value, id: &str) -> Value {
    let run = s["team"]["runs"][id].clone();
    if run["hypothetical"] == true {
        return json!({"status":"skipped","reason":"hypothetical"});
    }
    let plan = s["team"]["plans"][txt(&run["plan_digest"])].clone();
    let known = run["logical_at"].clone();
    let mut book = Book {
        appended: 0,
        duplicates: 0,
        conflicts: vec![],
        failed: vec![],
    };
    let mut used = vec![];
    for i in run["inputs"].as_array().into_iter().flatten() {
        let (name, rev) = (txt(&i["name"]), &i["revision"]);
        used.push(json!({"name":name,"revision":rev}));
        // The revision and, before it, every earlier revision it corrects.
        let log = s["team"]["inputs"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut chain = vec![];
        let mut at = log
            .iter()
            .rev()
            .find(|x| x["name"] == name && x["revision"] == *rev);
        while let Some(x) = at {
            if chain.iter().any(|c: &Value| c["revision"] == x["revision"]) {
                break;
            }
            chain.push(x.clone());
            if x["corrects"].is_null() {
                break;
            }
            at = log
                .iter()
                .rev()
                .find(|y| y["name"] == name && y["revision"] == x["corrects"]);
        }
        for x in chain.into_iter().rev() {
            let what = format!("input {name} {}", txt(&x["revision"]));
            let ctx = input_ctx(s, &plan, name);
            book.add(s, &x, &ctx, what);
        }
    }
    let ctx = json!({"known":known,"inputs":used});
    for d in run["receipts"].as_array().into_iter().flatten() {
        let rc = s["team"]["receipts"][txt(d)].clone();
        // The parent already placed this exact receipt. Reuse its link
        // without appending it under the successor's identity.
        if rc["run"] != id && run["resumed_from"].is_string() {
            continue;
        }
        let what = format!("receipt {}", txt(&rc["node"]));
        book.add(s, &rc, &ctx, what);
    }
    for i in s["team"]["intents"][id]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let intent = txt(&i["intent"]).to_owned();
        // A replay may have placed a suppressed preview before the first
        // real ledger entry. That entry needs its own vintage. Subsequent
        // replays and duplicates still point at the existing record.
        if s["team"]["chained"][&intent] == true && s["team"]["effects"][&intent]["run"] != id {
            continue;
        }
        // The ledger's entry when this run made the effect, else the run's own copy.
        let rec = match &s["team"]["effects"][&intent] {
            e if e["run"] == id => e.clone(),
            _ => {
                let mut x = i.clone();
                x.as_object_mut().unwrap().remove("duplicate");
                x
            }
        };
        if book.add(s, &rec, &ctx, format!("intent {intent}")) {
            s["team"]["chained"][&intent] = json!(true);
        }
    }
    book.add(s, &run, &json!({"known":known}), format!("run {id}"));
    let status = if book.failed.is_empty() && book.conflicts.is_empty() {
        "placed"
    } else {
        "incomplete"
    };
    json!({"status":status,"appended":book.appended,"duplicates":book.duplicates,"conflicts":book.conflicts,"failed":book.failed})
}

/// A later delivery state change of a ledger intent: a new vintage.
pub fn place_transition(s: &mut Value, intent: &str) -> Value {
    if s["team"]["chained"][intent] != true {
        return json!({"status":"skipped","reason":"not-in-chain"});
    }
    let rec = s["team"]["effects"][intent].clone();
    match crate::data::chain::append_team(s, &rec, &json!({"known":crate::now()})) {
        Ok(r) => json!({"status":r["disposition"]}),
        Err(e) => json!({"status":"failed","error":e}),
    }
}

#[cfg(test)]
mod tests {
    use super::input_ctx;
    use serde_json::json;

    #[test]
    fn only_public_and_fictional_inputs_may_travel_and_governance_can_withhold_them() {
        let plan = |class: &str| json!({"inputs":[{"name":"report","classification":class,"purpose":"review"}]});
        let s = json!({"id":"p"});
        for (class, transfer, kept) in [
            ("public", true, "public"),
            ("fictional", true, "fictional"),
            ("private", false, "owner-private"),
            ("licensed", false, "licensed"),
        ] {
            let c = input_ctx(&s, &plan(class), "report");
            assert_eq!(c["rights"]["transfer"], transfer, "{class}");
            assert_eq!(c["classification"]["/"], kept);
            assert_eq!(
                (c["rights"]["train"].clone(), c["rights"]["sell"].clone()),
                (json!(false), json!(false))
            );
            assert_eq!(c["rights"]["purposes"], json!(["review"]));
        }
        let held = json!({"id":"p","governance":{"report":{"transfer":false}}});
        assert_eq!(
            input_ctx(&held, &plan("fictional"), "report")["rights"]["transfer"],
            false
        );
    }
}
