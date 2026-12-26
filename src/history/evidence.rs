//! The projection retains enough information to check the exact decision in
//! admission order. A page hash authenticates all bytes, including fields that
//! are neither selected for the reply nor materialised in the resident index.
use super::*;
use std::sync::Arc;

// reference, event, receipt, integer, exclusion, supersedes, observation root
pub(crate) type Fact = (
    String,
    String,
    u64,
    i64,
    Option<String>,
    Option<String>,
    String,
);
pub(crate) type Views = Vec<Arc<Vec<Fact>>>;

fn prior(s: &Value, desc: &Value) -> R<String> {
    if desc["start"] == 1 && desc["prior"].is_null() {
        return Ok(String::new());
    }
    pages(s)
        .iter()
        .find(|d| d["head"] == desc["prior"])
        .and_then(|d| d["obs_root"].as_str())
        .map(str::to_owned)
        .ok_or(BAD.into())
}

pub(super) fn facts(part: &Value, desc: &Value, s: &Value) -> R<Vec<Fact>> {
    let mut previous = prior(s, desc)?;
    let mut facts = vec![];
    for o in part["observations"].as_array().ok_or(BAD)? {
        let f = domain::archived_fact(&s["draft"], o, &previous)?;
        previous = f.6.clone();
        facts.push(f);
    }
    if desc["obs_root"] != previous {
        return Err(BAD.into());
    }
    Ok(facts)
}

pub(crate) fn expand(root: &Path, s: &Value, id: &str, views: Option<&Views>) -> R {
    if pages(s).is_empty() {
        return explain(root, s, id);
    }
    let row = lookup(root, s, "decisions", id)?.ok_or("NOT_FOUND")?;
    let Some(basis) = row.get("_prefix") else {
        return if row.get("_basis").is_some() {
            explain(root, s, id)
        } else {
            Ok(row)
        };
    };
    let count = usize::try_from(basis["count"].as_u64().ok_or(BAD)?).map_err(|_| BAD)?;
    let mut cold = vec![];
    let mut remaining = count;
    let sealed = if let Some(v) = views {
        if v.len() != pages(s).len() {
            return Err(BAD.into());
        }
        v
    } else {
        for desc in pages(s) {
            if remaining == 0 {
                break;
            }
            let rows = admission::read_facts(root, desc, s)?;
            remaining = remaining.saturating_sub(rows.len());
            cold.push(Arc::new(rows));
        }
        &cold
    };
    let mut tail = Vec::new();
    let mut previous = sealed
        .iter()
        .rev()
        .find_map(|page| page.last())
        .map(|f| f.6.clone())
        .unwrap_or_default();
    for o in s["observations"]
        .as_array()
        .ok_or(BAD)?
        .iter()
        .take(count.saturating_sub(count_sealed(sealed)))
    {
        let fact = domain::archived_fact(&s["draft"], o, &previous)?;
        previous = fact.6.clone();
        tail.push(fact);
    }
    let facts = sealed
        .iter()
        .flat_map(|p| p.iter())
        .chain(tail.iter())
        .take(count);
    domain::verified_from_facts(s, &row, count, facts)
}

fn count_sealed(views: &Views) -> usize {
    views.iter().map(|p| p.len()).sum()
}
