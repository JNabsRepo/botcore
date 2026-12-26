use serde_json::{Value, json};
use sha2::{Digest, Sha256};
/// A rejection with a stable code, a JSON pointer and machine detail.
#[derive(Debug, Clone, PartialEq)]
pub struct Fault {
    pub code: &'static str,
    pub path: String,
    pub detail: Value,
}
pub type T<X = Value> = Result<X, Fault>;

pub fn fault(code: &'static str, path: impl Into<String>, detail: Value) -> Fault {
    Fault {
        code,
        path: path.into(),
        detail,
    }
}

/// The separator between a code and its JSON detail when a fault travels
/// through Core's string errors. `reject` splits it again.
pub const SEP: char = '\u{1f}';

impl Fault {
    pub fn message(&self) -> String {
        let d = &self.detail;
        let s = |k: &str| d[k].as_str().unwrap_or("").to_owned();
        match self.code {
            "UNIT_MISMATCH"
            | "CURRENCY_MISMATCH"
            | "TIME_DOMAIN_MISMATCH"
            | "PORT_TYPE_MISMATCH"
            | "CLASSIFICATION_MISMATCH"
            | "PURPOSE_MISMATCH"
            | "NULLABILITY_MISMATCH"
            | "CARDINALITY_MISMATCH" => {
                let plain = |k: &str| {
                    d[k].as_str()
                        .map_or_else(|| d[k].to_string(), str::to_owned)
                };
                format!(
                    "{} gives {} but {} expects {}.",
                    s("producer"),
                    plain("actual"),
                    s("consumer"),
                    plain("expected")
                )
            }
            "GRAPH_CYCLE" => format!("These nodes feed each other in a loop: {}.", d["cycle"]),
            "SECOND_PRODUCER" => format!("{} is declared more than once.", s("name")),
            "DANGLING_INPUT" => format!(
                "{} is wired to {}, which does not exist.",
                s("consumer"),
                s("source")
            ),
            "DANGLING_OUTPUT" => format!("{} has no output port {}.", s("node"), s("port")),
            "MISSING_INPUT" => format!("{} needs its input {} wired.", s("node"), s("port")),
            "MISSING_DEPENDENCY" => format!(
                "No installed package provides {} {}.",
                s("package"),
                s("capability")
            ),
            "INCOMPATIBLE_DEPENDENCY" => format!(
                "{} is installed, but no version is in the requested range.",
                s("package")
            ),
            "MISSING_CAPABILITY" => {
                format!("{} does not provide {}.", s("package"), s("capability"))
            }
            "COMPONENT_WITHDRAWN" => format!("{} {} was withdrawn.", s("package"), s("version")),
            "RIGHT_MISSING" => format!("This project has no right to use {}.", s("package")),
            "ENTITLEMENT_REQUIRED" => format!(
                "{} is licensed and this project holds no entitlement for it.",
                s("package")
            ),
            "BINDING_REQUIRED" => format!("{} is not bound to this project.", s("package")),
            "HOST_INCOMPATIBLE" => format!(
                "{} {} does not run on this host.",
                s("package"),
                s("version")
            ),
            "FREE_ONLY" => format!(
                "{} is not free, and this project is free only.",
                s("package")
            ),
            "AMBIGUOUS_JOIN" => format!(
                "{} can be absent, but {} requires it.",
                s("producer"),
                s("consumer")
            ),
            "HIDDEN_EFFECT" => format!(
                "{} can request {} but the team does not allow it.",
                s("node"),
                s("effect")
            ),
            "FORBIDDEN_EFFECT" => format!("{} is forbidden for this team.", s("effect")),
            "FANOUT_LIMIT" => format!("{} feeds more than {} consumers.", s("source"), d["limit"]),
            "GRAPH_TOO_LARGE" => format!(
                "The team exceeds the {} profile: {}.",
                s("profile"),
                s("limit")
            ),
            "UNSUPPORTED_DRAFT" if s("reason") == "cutoff-without-replay" => format!(
                "A cutoff applies only to replay and what_if runs. A {} run reads the current input log at its logical time.",
                s("mode")
            ),
            "UNSUPPORTED_DRAFT" if d["allowed"].is_array() => {
                let list = |k: &str| {
                    d[k].as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let at = if self
                    .path
                    .rsplit_once('/')
                    .is_some_and(|(p, _)| p.is_empty())
                {
                    "A team draft".to_owned()
                } else {
                    format!(
                        "The object at {}",
                        self.path.rsplit_once('/').map_or("", |(p, _)| p)
                    )
                };
                let what = if d["unknown"].is_string() {
                    format!("{at} has no field {}.", s("unknown"))
                } else {
                    format!("{at} needs the field {}.", s("missing"))
                };
                format!(
                    "{what} Its fields are {} (required: {}).",
                    list("allowed"),
                    list("required")
                )
            }
            "UNSUPPORTED_DRAFT" if d["missing"].is_string() => {
                format!("A {} run needs a {}.", s("mode"), s("missing"))
            }
            "UNSUPPORTED_DRAFT" if d["invalid"].is_string() => format!(
                "The draft has an invalid {} at {}.",
                s("invalid"),
                self.path
            ),
            _ => match d["reason"].as_str() {
                Some(r) => r.to_owned(),
                None => self.code.replace('_', " ").to_lowercase(),
            },
        }
    }
    pub fn remedy(&self) -> &'static str {
        match self.code {
            "UNIT_MISMATCH" | "CURRENCY_MISMATCH" | "TIME_DOMAIN_MISMATCH" => {
                "Insert a conversion node between them, or wire a source that already uses the expected form."
            }
            "PORT_TYPE_MISMATCH" => {
                "Wire a producer of the expected type, or add a node that maps one type to the other."
            }
            "NULLABILITY_MISMATCH" | "CARDINALITY_MISMATCH" => {
                "Use a consumer that accepts an absent or list value, or add a node that decides what absence means."
            }
            "CLASSIFICATION_MISMATCH" | "PURPOSE_MISMATCH" => {
                "Use data whose classification and purpose the consumer accepts. Rights are never widened by wiring."
            }
            "GRAPH_CYCLE" => {
                "Break the loop. Feedback across events uses a node's prior state, not an edge."
            }
            "SECOND_PRODUCER" => "Give every node, input and output a unique name.",
            "DANGLING_INPUT" | "DANGLING_OUTPUT" | "MISSING_INPUT" => {
                "Wire each required input to an existing team input or node output."
            }
            "MISSING_DEPENDENCY" | "INCOMPATIBLE_DEPENDENCY" | "MISSING_CAPABILITY" => {
                "Install a package that provides it (package.preview, then package.apply), or change the requested range. Nothing was written."
            }
            "COMPONENT_WITHDRAWN" => {
                "Choose another provider or roll back to a revision without this node."
            }
            "RIGHT_MISSING" | "FREE_ONLY" | "ENTITLEMENT_REQUIRED" => {
                "Mute or remove this node to keep a free result, or use a project with the needed right."
            }
            "BINDING_REQUIRED" => {
                "Bind the package to this project (package.preview, then package.apply), or remove this node."
            }
            "HOST_INCOMPATIBLE" => "Choose a version built for this host, or remove this node.",
            "AMBIGUOUS_JOIN" => {
                "Mark the consumer optional, or use a capability whose input is optional."
            }
            "HIDDEN_EFFECT" | "FORBIDDEN_EFFECT" | "UNSUPPORTED_EFFECT" => {
                "Allow the effect explicitly in team.effects, or remove the node that requests it."
            }
            "FANOUT_LIMIT" | "GRAPH_TOO_LARGE" => {
                "Split the team, or use the large profile within its documented limits."
            }
            "STALE_REV" => {
                "Open the project again and rebuild the change on the current revision. Nothing was written."
            }
            "PLAN_MISMATCH" => {
                "Run team.plan again and pass the new plan digest. Nothing was written."
            }
            "FORBIDDEN" => {
                "Choose a mode that allows this, as the message says. Nothing was written."
            }
            "IDENTITY_CONFLICT" => {
                "Give the new revision its own id. A correction names the earlier revision in corrects."
            }
            "JOB_TERMINAL" => "Start a new run, or replay this one with team.run and of.",
            "UNSUPPORTED_DRAFT" if self.detail["allowed"].is_array() => {
                "Use the fields named, or start from the starter draft: team.plan with no draft answers one that compiles as written. Nothing was written."
            }
            _ => "Correct the draft and validate again. Nothing was written.",
        }
    }
    /// Core's string error: `CODE` + SEP + JSON extras for `reject`.
    pub fn wire(&self) -> String {
        format!(
            "{}{}{}",
            self.code,
            SEP,
            json!({"path":self.path,"detail":self.detail,"message":self.message(),"remedy":self.remedy(),"retry":"amend",
                "next":{"op":"team.plan","args":{}}})
        )
    }
    pub fn to_json(&self) -> Value {
        json!({"code":self.code,"path":self.path,"detail":self.detail,"message":self.message(),"remedy":self.remedy()})
    }
}

/// Split a wired fault back into its code and extras.
pub fn split(e: &str) -> (&str, Option<Value>) {
    match e.split_once(SEP) {
        Some((code, rest)) => (code, serde_json::from_str(rest).ok()),
        None => (e, None),
    }
}

pub fn sha(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
/// sha256 of canonical JSON. serde_json's map is ordered, so `to_string` is canonical.
pub fn dg(v: &Value) -> String {
    sha(v.to_string().as_bytes())
}
pub fn txt(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
pub fn is_team_id(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=63).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
}
/// The host type `bc.type/summary-1` (rulings R25 and R26): `text`, 1 to
/// 4,096 bytes of UTF-8, and an optional `key`, a Core id (1 to 96). Nothing
/// else: a product with structured facts gives them their own typed output.
pub const SUMMARY: &str = "bc.type/summary-1";
pub fn summary_ok(v: &Value) -> bool {
    let Some(m) = v.as_object() else { return false };
    let text = m
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|t| (1..=4096).contains(&t.len()));
    let key = m
        .get("key")
        .is_none_or(|k| k.as_str().is_some_and(crate::registry::valid_id));
    text && key && m.keys().all(|k| k == "text" || k == "key")
}
pub fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
