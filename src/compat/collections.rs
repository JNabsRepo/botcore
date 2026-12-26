//! One project-local head per collection. Member pointers keep an omitted
//! case alive without searching historical reports for a compatible pass.
use super::*;

pub(super) struct Collection {
    key: String,
    pub name: String,
    index: Value,
    pub prior: Value,
}

fn ids(suite: &Value) -> BTreeSet<&str> {
    arr(&suite["cases"]).iter().map(|c| txt(&c["id"])).collect()
}

fn profile(suite: &Value, id: &str) -> String {
    let role = if suite["scope"] == "personal" {
        "personal"
    } else if arr(&suite["freeIds"]).iter().any(|v| v == id) {
        "free"
    } else {
        "pack"
    };
    digest(&json!([
        suite["schema"],
        suite["component"],
        suite["edition"],
        role
    ]))
}

// RC1 used the key "suite-" for every anonymous request. Preserve its one
// surviving active head. Never infer history by scanning orphaned attempts.
fn migrate(s: &mut Value) -> Result<(), String> {
    let head = s["compat"]["history"]["suite-"].clone();
    if head.is_null() || !s["compat"]["anonymous_migration"].is_null() {
        return Ok(());
    }
    let old = lookup(s, &head)?;
    let name = fresh(s);
    let key = format!("suite-{name}");
    let mut members = json!({});
    for id in arr(&old["missing"])
        .iter()
        .map(txt)
        .chain(arr(&old["rows"]).iter().map(|r| txt(&r["id"])))
    {
        members[id] = json!({});
    }
    for h in arr(&old["history"]) {
        members[txt(&h["id"])] = json!({"attempt":head});
    }
    s["compat"]["collections"][&key] = json!({"automatic":true,"members":members});
    s["compat"]["history"][&key] = head;
    s["compat"]["anonymous_migration"] = json!(name);
    Ok(())
}

fn fresh(s: &Value) -> String {
    let mut n = s["seq"].as_u64().unwrap_or_default();
    loop {
        let name = format!("auto-{n}");
        if s["compat"]["history"]
            .get(format!("suite-{name}"))
            .is_none()
        {
            return name;
        }
        n = n.wrapping_add(1);
    }
}

fn automatic(s: &Value, suite: &Value) -> Result<String, String> {
    let incoming = ids(suite);
    let mut found = None;
    if let Some(index) = s["compat"]["collections"].as_object() {
        for (key, entry) in index {
            if entry["automatic"] != true {
                continue;
            }
            let known: BTreeSet<_> = entry["members"]
                .as_object()
                .ok_or("INTEGRITY")?
                .keys()
                .map(String::as_str)
                .collect();
            if incoming.is_disjoint(&known) {
                continue;
            }
            // Growth and omitted cases are unambiguous only if one set
            // contains the other and no second automatic collection overlaps.
            if found.is_some() || !(incoming.is_subset(&known) || known.is_subset(&incoming)) {
                return Err("AMBIGUOUS_COLLECTION".into());
            }
            found = Some(key.strip_prefix("suite-").ok_or("INTEGRITY")?.to_string());
        }
    }
    Ok(found.unwrap_or_else(|| fresh(s)))
}

impl Collection {
    pub fn open(s: &mut Value, a: &Value, suite: &Value) -> Result<Self, String> {
        compare::validate(suite)?;
        migrate(s)?;
        let (key, name, auto) = if let Some(v) = suite.get("lineage") {
            if !replay::token(v) {
                return Err("INVALID_LINEAGE".into());
            }
            (format!("suite-{}", txt(v)), txt(v).to_owned(), false)
        } else if let Some(resource) = a["suite"].as_str() {
            (resource.to_owned(), resource.to_owned(), false)
        } else {
            let name = automatic(s, suite)?;
            (format!("suite-{name}"), name, true)
        };
        let head = &s["compat"]["history"][&key];
        if let Some(p) = a.get("prior")
            && !head.is_null()
            && p != head
        {
            return Err("STALE_PRIOR".into());
        }
        let mut prior =
            if let Some(p) = a.get("prior").or_else(|| (!head.is_null()).then_some(head)) {
                lookup(s, p)?
            } else {
                Value::Null
            };
        if prior["native"]
            .get("collection_key")
            .is_some_and(|v| v != &key)
        {
            return Err("STALE_PRIOR".into());
        }
        let mut index = s["compat"]["collections"][&key].clone();
        if index.is_null() {
            index = json!({"automatic":auto,"members":{}});
            // The first comparison can be seeded by a compatible prior,
            // including a previously labelled RC1 project.
        } else {
            let mut history = vec![];
            for c in arr(&suite["cases"]) {
                let id = txt(&c["id"]);
                let m = &index["members"][id];
                let Some(attempt) = m["attempt"].as_str() else {
                    continue;
                };
                if m.get("profile").is_some_and(|v| v != &profile(suite, id)) {
                    continue;
                }
                let h = arr(&s["records"][attempt]["history"])
                    .iter()
                    .find(|row| row["id"] == id)
                    .ok_or("INTEGRITY")?;
                // compare::previous also compares the complete baseline,
                // including expectations, ordered reports and review notes.
                history.push(h.clone());
            }
            prior["history"] = json!(history);
        }
        Ok(Self {
            key,
            name,
            index,
            prior,
        })
    }
    pub fn commit(mut self, s: &mut Value, suite: &Value, report: &mut Value) -> String {
        // Two genuinely separate attempts may have identical answers. A
        // sequence-bound commitment prevents an old receipt from passing
        // the current-head check after a baseline changed and returned.
        report["native"] = json!({
            "collection":self.name, "collection_key":self.key, "seq":s["seq"],
            "engine":env!("CARGO_PKG_VERSION"), "suite_digest":digest(suite),
            "project":s["id"], "revision":s["revision"], "lock":s["lock"]
        });
        let attempt = remember(s, "report", report);
        let active: BTreeSet<_> = arr(&report["history"])
            .iter()
            .map(|row| txt(&row["id"]))
            .collect();
        for id in ids(suite) {
            // Changes to a full baseline invalidate that member even if
            // this attempt could not verify a replacement. Omitted members
            // outside the submitted suite retain their exact old pointers.
            self.index["members"][id] = json!({"profile":profile(suite,id),"attempt":active.contains(id).then_some(&attempt)});
        }
        s["compat"]["collections"][&self.key] = self.index;
        s["compat"]["history"][&self.key] = json!(attempt);
        attempt
    }
}
