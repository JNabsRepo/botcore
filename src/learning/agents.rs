//! Agent cards (`bc.agent-card/1`, files under `guides/agents/`) compiled
//! into the one enforcement Core already has: an `access.change` grant.
//!
//! The card is the source. Compiling refuses a card that asks for anything
//! a grant cannot carry or that it does not declare: an owner-only
//! operation, a write it does not list as a write, an operation it also
//! forbids, any telemetry, an expired card. Delegation carries the most
//! restrictive scope: the delegate gets the intersection of both cards'
//! operations, the shorter grant and the delegator's project. The compiled
//! request is exactly the `access.change` arguments, so the owner's
//! ordinary planned grant is what enforces it.
use super::{R, V, json, named, text};

const TIERS: [&str; 5] = [
    "recommend",
    "propose",
    "propose-experiment",
    "score-local",
    "execute-bounded",
];
const MAX_GRANT_MS: u64 = 86_400_000;

fn strings(v: &V, what: &str) -> R<Vec<String>> {
    v.as_array()
        .ok_or_else(|| format!("INVALID_CARD:{what}"))?
        .iter()
        .map(|x| {
            named(x)
                .map(str::to_owned)
                .map_err(|_| format!("INVALID_CARD:{what}"))
        })
        .collect()
}

/// Check one card and return its operations, writes and limits.
fn check(card: &V, now: &str) -> R<(Vec<String>, u64, String)> {
    let need = [
        "schema",
        "id",
        "version",
        "name",
        "purpose",
        "accountable_owner",
        "autonomy_tier",
        "permitted",
        "forbidden",
        "memory_boundary",
        "escalation",
        "evals",
        "telemetry",
        "expires",
        "max_grant_ms",
        "reuse_scope",
        "delegation",
        "untrusted_content",
    ];
    if card["schema"] != "bc.agent-card/1" {
        return Err("INVALID_CARD:schema".into());
    }
    for k in need {
        let v = &card[k];
        let empty = v.is_null()
            || v.as_str().is_some_and(|s| s.trim().is_empty())
            || v.as_array()
                .is_some_and(|a| a.is_empty() && k != "forbidden");
        if empty {
            return Err(format!("INVALID_CARD:{k}"));
        }
    }
    named(&card["id"]).map_err(|_| "INVALID_CARD:id")?;
    if !TIERS.contains(&text(&card["autonomy_tier"])) {
        return Err("INVALID_CARD:autonomy_tier".into());
    }
    if card["telemetry"] != "none" {
        return Err("TELEMETRY_FORBIDDEN".into());
    }
    let expires = super::date(&card["expires"]).map_err(|_| "INVALID_CARD:expires")?;
    if expires <= now {
        return Err("EXPIRED".into());
    }
    let ops = strings(&card["permitted"]["operations"], "permitted.operations")?;
    let writes = strings(&card["permitted"]["writes"], "permitted.writes")?;
    let forbidden = strings(&card["forbidden"], "forbidden")?;
    for o in &ops {
        let e = crate::registry::lookup(o).ok_or_else(|| format!("UNKNOWN_OPERATION:{o}"))?;
        if e.scope.contains('O')
            || e.profile() == "kit"
            || matches!(e.op, "access.change" | "rights.record")
        {
            return Err(format!("NOT_GRANTABLE:{o}"));
        }
        let is_write = e.retry != "Q" && e.retry != "S";
        if is_write != writes.contains(o) {
            return Err(format!(
                "{}:{o}",
                if is_write {
                    "UNDECLARED_WRITE"
                } else {
                    "NOT_A_WRITE"
                }
            ));
        }
        if forbidden.contains(o) {
            return Err(format!("CONFLICT:{o}"));
        }
    }
    if let Some(w) = writes.iter().find(|w| !ops.contains(w)) {
        return Err(format!("UNDECLARED_WRITE:{w}"));
    }
    let to_expiry = (super::forecast::secs(expires) - super::forecast::secs(now)) / 1000;
    let ttl = card["max_grant_ms"]
        .as_u64()
        .filter(|m| *m >= 1)
        .ok_or("INVALID_CARD:max_grant_ms")?
        .min(MAX_GRANT_MS)
        .min(to_expiry.max(1) as u64);
    Ok((ops, ttl, expires.to_owned()))
}

/// Compile a card (and, for a delegate, the delegator's card) into the
/// arguments of `access.change` for one project.
pub fn compile(card: &V, delegator: Option<&V>, project: &str) -> R<V> {
    let now = crate::now();
    named(&json!(project)).map_err(|_| "INVALID_ID")?;
    let (mut ops, mut ttl, _) = check(card, &now)?;
    let id = text(&card["id"]).to_owned();
    let mut chain = vec![json!({"id":id,"version":card["version"],"digest":crate::digest(card)})];
    if let Some(parent) = delegator {
        let (pops, pttl, _) = check(parent, &now)?;
        let allowed = parent["delegation"]["may_delegate_to"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x == id.as_str()));
        if !allowed {
            return Err("DELEGATION_FORBIDDEN".into());
        }
        ops.retain(|o| pops.contains(o));
        ttl = ttl.min(pttl);
        chain.insert(
            0,
            json!({"id":parent["id"],"version":parent["version"],"digest":crate::digest(parent)}),
        );
    }
    ops.sort();
    ops.dedup();
    if ops.is_empty() {
        return Err("EMPTY_GRANT".into());
    }
    let subject = match delegator {
        Some(p) => format!("agent-{}-via-{}", id, text(&p["id"])),
        None => format!("agent-{id}"),
    };
    Ok(json!({
        "subject": subject,
        "change": {"operations": ops, "project": project, "ttl_ms": ttl},
        "reason": format!("agent card {} {}", id, text(&card["version"])),
        "cards": chain,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card() -> V {
        json!({"schema":"bc.agent-card/1","id":"a","version":"1.0.0","name":"A","purpose":"p","accountable_owner":"o",
            "autonomy_tier":"recommend","permitted":{"operations":["record.get","lesson.apply"],"writes":["lesson.apply"]},
            "forbidden":["lesson.route"],"memory_boundary":{"scope":"s"},"escalation":[{"when":"w","to":"o"}],"evals":["e"],
            "telemetry":"none","expires":"2099-01-01T00:00:00.000000Z","max_grant_ms":1000,"reuse_scope":"r",
            "delegation":{"may_delegate_to":[]},"untrusted_content":"data"})
    }
    #[test]
    fn a_card_compiles_only_what_it_declares() {
        let ok = compile(&card(), None, "P").unwrap();
        assert_eq!(
            ok["change"]["operations"],
            json!(["lesson.apply", "record.get"])
        );
        assert_eq!(ok["change"]["ttl_ms"], 1000);
        let mut c = card();
        c["permitted"]["operations"] = json!(["record.get", "lesson.revert"]);
        assert_eq!(
            compile(&c, None, "P").unwrap_err(),
            "NOT_GRANTABLE:lesson.revert"
        );
        let mut c = card();
        c["permitted"]["writes"] = json!([]);
        assert_eq!(
            compile(&c, None, "P").unwrap_err(),
            "UNDECLARED_WRITE:lesson.apply"
        );
        let mut c = card();
        c["permitted"]["writes"] = json!(["lesson.apply", "record.get"]);
        assert_eq!(
            compile(&c, None, "P").unwrap_err(),
            "NOT_A_WRITE:record.get"
        );
        let mut c = card();
        c["forbidden"] = json!(["record.get"]);
        assert_eq!(compile(&c, None, "P").unwrap_err(), "CONFLICT:record.get");
        let mut c = card();
        c["telemetry"] = json!("usage counters");
        assert_eq!(compile(&c, None, "P").unwrap_err(), "TELEMETRY_FORBIDDEN");
        let mut c = card();
        c["expires"] = json!("2020-01-01T00:00:00.000000Z");
        assert_eq!(compile(&c, None, "P").unwrap_err(), "EXPIRED");
        let mut c = card();
        c["escalation"] = json!([]);
        assert_eq!(
            compile(&c, None, "P").unwrap_err(),
            "INVALID_CARD:escalation"
        );
    }
    #[test]
    fn delegation_carries_the_most_restrictive_scope() {
        let mut parent = card();
        parent["id"] = json!("parent");
        parent["max_grant_ms"] = json!(500);
        let child = {
            let mut c = card();
            c["id"] = json!("child");
            c["permitted"] =
                json!({"operations":["record.get","forecast.run"],"writes":["forecast.run"]});
            c
        };
        assert_eq!(
            compile(&child, Some(&parent), "P").unwrap_err(),
            "DELEGATION_FORBIDDEN"
        );
        parent["delegation"]["may_delegate_to"] = json!(["child"]);
        let g = compile(&child, Some(&parent), "P").unwrap();
        assert_eq!(g["change"]["operations"], json!(["record.get"]));
        assert_eq!(g["change"]["ttl_ms"], 500);
        assert_eq!(g["subject"], "agent-child-via-parent");
    }
}
