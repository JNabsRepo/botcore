//! The package-binding Catalogue as the team runtime's `Catalogue` (team-node
//! v1 section 4.4). A field-for-field adapter: no logic lives here.
use super::packages::PackageCatalogue;
use crate::team::{Candidate, Catalogue};
use serde_json::Value;
use std::path::Path;

/// The team runtime's source for installed packages (`team::api::SOURCES`):
/// the project's package bindings, or nothing when it has none.
pub(crate) fn package_bindings(root: &Path, project: &Value) -> Option<Box<dyn Catalogue>> {
    let bound = project["packages"]["bindings"]
        .as_object()
        .is_some_and(|b| !b.is_empty());
    bound.then(|| Box::new(PackageCatalogue::new(root, project)) as Box<dyn Catalogue>)
}

impl From<super::packages::PackageCandidate> for Candidate {
    fn from(c: super::packages::PackageCandidate) -> Self {
        Self {
            package: c.package,
            version: c.version,
            kind: c.kind,
            artifact_digest: c.artifact_digest,
            free: c.free,
            withdrawn: c.withdrawn,
            entitled: c.entitled,
            descriptor: c.descriptor,
        }
    }
}
impl Catalogue for PackageCatalogue {
    fn candidates(&self, package: &str, capability: &str) -> Vec<Candidate> {
        PackageCatalogue::candidates(self, package, capability)
            .into_iter()
            .map(Into::into)
            .collect()
    }
    fn list(&self) -> Vec<Candidate> {
        self.all_candidates().into_iter().map(Into::into).collect()
    }
    fn invoke(&self, pin: &Value, call: &Value) -> Result<Value, String> {
        PackageCatalogue::invoke(self, pin, call)
    }
}
