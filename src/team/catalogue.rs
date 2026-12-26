//! The node-call seam. A catalogue answers two questions: which candidates
//! provide a capability, and how to call a pinned one. The runtime ships the
//! builtin catalogue; product tooling plugs package bindings in beside it.
use super::{dg, txt};
use serde_json::{Value, json};

/// One typed capability served inside the host. `call` is a
/// `bc.node-call/1` object; the return value must be a `bc.node-result/1`.
/// Same signature as the author kit's `fn run(&Value) -> Value`.
pub type NodeFn = fn(&Value) -> Value;

#[derive(Clone, Copy)]
pub struct Builtin {
    /// `<publisher>/<id>`
    pub package: &'static str,
    pub version: &'static str,
    /// A Catalogue fact copied into the binding, never a price.
    pub free: bool,
    /// `bc.capability/2` with kind `builtin`.
    pub descriptor: fn() -> Value,
    pub run: NodeFn,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub package: String,
    pub version: String,
    /// `builtin`, `data` or `module`
    pub kind: String,
    pub artifact_digest: String,
    pub free: bool,
    pub withdrawn: bool,
    pub entitled: bool,
    pub descriptor: Value,
}

pub trait Catalogue: Sync {
    fn candidates(&self, package: &str, capability: &str) -> Vec<Candidate>;
    /// `pin` is the plan pin; `call` a `bc.node-call/1`. Errors are host codes.
    fn invoke(&self, pin: &Value, call: &Value) -> Result<Value, String>;
    /// Every callable candidate this catalogue offers now, so a caller can
    /// learn what a team may be built from (ruling R28). A catalogue that
    /// cannot enumerate answers empty.
    fn list(&self) -> Vec<Candidate> {
        Vec::new()
    }
}

/// Builtin artifact identity: bound to the package, version and exact
/// descriptor. The same on native and Wasm hosts, so a plan digest travels.
pub fn builtin_artifact(package: &str, version: &str, descriptor: &Value) -> String {
    dg(
        &json!({"kind":"builtin","package":package,"version":version,"descriptor_digest":dg(descriptor)}),
    )
}

#[derive(Clone)]
struct Item {
    cand: Candidate,
    run: Option<NodeFn>,
}
/// Host builtins plus local test entries. Withdrawal and entitlement are
/// separate switches so tests can show each answer on its own.
#[derive(Clone, Default)]
pub struct BuiltinCatalogue {
    items: Vec<Item>,
}
impl BuiltinCatalogue {
    pub fn new(builtins: &[Builtin]) -> Self {
        let mut c = Self::default();
        for b in builtins {
            c.add(*b);
        }
        c
    }
    pub fn add(&mut self, b: Builtin) {
        let d = (b.descriptor)();
        self.items.push(Item {
            cand: Candidate {
                package: b.package.into(),
                version: b.version.into(),
                kind: "builtin".into(),
                artifact_digest: builtin_artifact(b.package, b.version, &d),
                free: b.free,
                withdrawn: false,
                entitled: true,
                descriptor: d,
            },
            run: Some(b.run),
        });
    }
    /// A descriptor-only entry (fixtures): compiles, but cannot be called.
    pub fn describe(&mut self, package: &str, version: &str, free: bool, descriptor: Value) {
        self.items.push(Item {
            cand: Candidate {
                package: package.into(),
                version: version.into(),
                kind: txt(&descriptor["execution"]["kind"]).into(),
                artifact_digest: builtin_artifact(package, version, &descriptor),
                free,
                withdrawn: false,
                entitled: true,
                descriptor,
            },
            run: None,
        });
    }
    pub fn withdraw(&mut self, package: &str, version: &str) {
        for i in &mut self.items {
            if i.cand.package == package && i.cand.version == version {
                i.cand.withdrawn = true;
            }
        }
    }
    pub fn entitle(&mut self, package: &str, entitled: bool) {
        for i in &mut self.items {
            if i.cand.package == package {
                i.cand.entitled = entitled;
            }
        }
    }
    /// Replace the run function of one package (fault injection in tests).
    pub fn replace_run(&mut self, package: &str, run: NodeFn) {
        for i in &mut self.items {
            if i.cand.package == package {
                i.run = Some(run);
            }
        }
    }
}
impl Catalogue for BuiltinCatalogue {
    fn candidates(&self, package: &str, capability: &str) -> Vec<Candidate> {
        self.items
            .iter()
            .filter(|i| i.cand.package == package && i.cand.descriptor["name"] == capability)
            .map(|i| i.cand.clone())
            .collect()
    }
    fn invoke(&self, pin: &Value, call: &Value) -> Result<Value, String> {
        let item = self
            .items
            .iter()
            .find(|i| {
                i.cand.package == txt(&pin["package"])
                    && i.cand.version == txt(&pin["version"])
                    && i.cand.artifact_digest == txt(&pin["artifact_digest"])
            })
            .ok_or("MISSING_DEPENDENCY")?;
        if item.cand.withdrawn {
            return Err("COMPONENT_WITHDRAWN".into());
        }
        if !item.cand.entitled {
            return Err("RIGHT_MISSING".into());
        }
        let run = item.run.ok_or("NOT_RUNNABLE")?;
        invoke_builtin(run, call, &item.cand.descriptor)
    }
    fn list(&self) -> Vec<Candidate> {
        self.items
            .iter()
            .filter(|i| i.run.is_some())
            .map(|i| i.cand.clone())
            .collect()
    }
}

/// Several catalogues searched in order.
pub struct Stack<'a>(pub Vec<&'a dyn Catalogue>);
impl Catalogue for Stack<'_> {
    fn candidates(&self, package: &str, capability: &str) -> Vec<Candidate> {
        self.0
            .iter()
            .flat_map(|c| c.candidates(package, capability))
            .collect()
    }
    fn invoke(&self, pin: &Value, call: &Value) -> Result<Value, String> {
        for c in &self.0 {
            if c.candidates(txt(&pin["package"]), txt(&pin["capability"]))
                .iter()
                .any(|x| x.artifact_digest == txt(&pin["artifact_digest"]))
            {
                return c.invoke(pin, call);
            }
        }
        Err("MISSING_DEPENDENCY".into())
    }
    fn list(&self) -> Vec<Candidate> {
        self.0.iter().flat_map(|c| c.list()).collect()
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[path = "deadline.rs"]
mod deadline;

#[cfg(not(target_arch = "wasm32"))]
fn invoke_builtin(run: NodeFn, call: &Value, descriptor: &Value) -> Result<Value, String> {
    let wall = descriptor["limits"]["wall_ms"].as_u64().unwrap_or(2000);
    deadline::invoke(run, call, wall)
}

#[cfg(target_arch = "wasm32")]
fn invoke_builtin(run: NodeFn, call: &Value, _: &Value) -> Result<Value, String> {
    // The browser owns a disposable worker and linear memory.
    Ok(run(call))
}
