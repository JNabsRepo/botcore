//! An independent client for the compact JSON Schema vocabulary emitted by
//! system.describe. Unknown validation keywords fail the test, never pass.
use serde_json::Value as V;
fn check(s: &V, v: &V, path: &str) -> Result<(), String> {
    let fail = |k: &str| Err(format!("at {path} violates {k}, value {v}"));
    let Some(map) = s.as_object() else {
        return fail("missing schema");
    };
    for (k, rule) in map {
        let matches = match k.as_str() {
            "description" | "title" | "$schema" => true,
            "const" => v == rule,
            "enum" => rule.as_array().unwrap().contains(v),
            "anyOf" | "oneOf" => {
                let attempts = rule
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|branch| check(branch, v, path))
                    .collect::<Vec<_>>();
                let count = attempts.iter().filter(|r| r.is_ok()).count();
                if count == 0 {
                    return Err(format!("at {path} no {k} matched: {attempts:?}"));
                }
                count == 1 || k == "anyOf"
            }
            "type" => match rule.as_str().unwrap() {
                "object" => v.is_object(),
                "array" => v.is_array(),
                "string" => v.is_string(),
                "integer" => v.is_i64() || v.is_u64(),
                "null" => v.is_null(),
                "boolean" => v.is_boolean(),
                t => panic!("unrecognised type {t}"),
            },
            "required" => v.as_object().is_none_or(|o| {
                rule.as_array()
                    .unwrap()
                    .iter()
                    .all(|n| o.contains_key(n.as_str().unwrap()))
            }),
            "additionalProperties" | "properties" => {
                if k == "additionalProperties"
                    && let Some(o) = v.as_object()
                {
                    for (name, val) in o {
                        let child = s["properties"].get(name).unwrap_or(rule);
                        if child == false {
                            return Err(format!("at {path}.{name} undeclared field"));
                        }
                        check(child, val, &format!("{path}.{name}"))?;
                    }
                } else if k == "properties" {
                    assert!(s.get("additionalProperties").is_some())
                }
                true
            }
            "items" => {
                if let Some(a) = v.as_array() {
                    for (n, item) in a.iter().enumerate() {
                        check(rule, item, &format!("{path}[{n}]"))?
                    }
                }
                true
            }
            "minimum" => v.as_i64().is_none_or(|i| i >= rule.as_i64().unwrap()),
            "maximum" => v.as_u64().is_none_or(|i| i <= rule.as_u64().unwrap()),
            "minLength" => v
                .as_str()
                .is_none_or(|x| x.chars().count() >= rule.as_u64().unwrap() as usize),
            "maxLength" => v
                .as_str()
                .is_none_or(|x| x.chars().count() <= rule.as_u64().unwrap() as usize),
            "maxItems" => v
                .as_array()
                .is_none_or(|a| a.len() <= rule.as_u64().unwrap() as usize),
            "format" => rule == "date-time" && v.as_str().is_none_or(botcore::registry::valid_time),
            "pattern" => v.as_str().is_none_or(|x| match rule.as_str().unwrap() {
                r"^[a-zA-Z0-9](?:[a-zA-Z0-9._-]{0,94}[a-zA-Z0-9])?$" => {
                    botcore::registry::valid_id(x)
                }
                r"^[0-9a-f]{64}$" => {
                    x.len() == 64
                        && x.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                }
                r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}\.[0-9]{6}Z$" => {
                    botcore::registry::valid_time(x)
                }
                "^[1-9][0-9]{15,19}$" => x
                    .parse::<u64>()
                    .is_ok_and(|n| n > (1 << 53) - 1 && n.to_string() == x),
                other => panic!("unsupported pattern {other}"),
            }),
            _ => panic!("unsupported keyword {k}"),
        };
        if !matches {
            return fail(k);
        }
    }
    Ok(())
}
pub fn validate(d: &V, reply: &V) {
    let op = &reply["op"];
    assert!(reply.to_string().len() <= botcore::registry::LIMIT);
    if let Some(v) = reply.get("result") {
        check(&d["result"], v, "result").unwrap_or_else(|e| panic!("{op} {e}"));
    } else {
        check(&d["error"], &reply["error"], "error").unwrap_or_else(|e| panic!("{op} {e}"));
    }
    check(&d["response"], reply, "envelope").unwrap_or_else(|e| panic!("{op} {e}"));
    let mut malformed = reply.clone();
    malformed["extra"] = V::Null;
    assert!(check(&d["response"], &malformed, "envelope").is_err());
    let mut malformed = reply.clone();
    malformed.as_object_mut().unwrap().remove("status");
    assert!(check(&d["response"], &malformed, "envelope").is_err());
    if let Some(body) = reply.get("result") {
        let mut body = body.clone();
        body["extra"] = V::Null;
        assert!(check(&d["result"], &body, "result").is_err());
    }
}
