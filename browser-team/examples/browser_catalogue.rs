//! Produce the read-only planning catalogue from checked free packages. The
//! projection contains no executable, case, key, file path or grant.
#[path = "../../src/compat/decimal.rs"]
mod decimal;
#[path = "../../src/components/pkgcore.rs"]
mod package;
#[path = "../../src/strict.rs"]
#[allow(dead_code)]
mod strict;
type R = Result<serde_json::Value, String>;
fn pkg_parse(b: &[u8]) -> R {
    decimal::parse_exact(b, false)
}
use serde_json::json;
use std::{collections::BTreeMap, env, fs};

fn main() -> Result<(), String> {
    let mut catalogue = BTreeMap::new();
    for file in env::args_os().skip(1) {
        let bytes = fs::read(file).map_err(|e| e.to_string())?;
        let p = package::decode_package(&bytes)?;
        let m = &p.manifest;
        if m["rights"]["access"] != "free" {
            return Err("FREE_ONLY".into());
        }
        let id = package::identity(m);
        let own = package::declared_types(m);
        for cap in m["capabilities"].as_array().ok_or("MISSING_CAPABILITY")? {
            let descriptor = package::resolve_descriptor(cap, &own)?;
            if descriptor["execution"]["kind"] != "module" {
                return Err("UNSUPPORTED_KIND".into());
            }
            let key = format!("{id}@{}:{}", m["version"], descriptor["name"]);
            let entry = json!({"package":id,"version":m["version"],"artifact_digest":p.digest,
                "access":"free","descriptor":descriptor,"download":p.download,
                "title":m["name"],"job":m["summary"]});
            if catalogue.insert(key, entry).is_some() {
                return Err("IDENTITY_CONFLICT".into());
            }
        }
    }
    if catalogue.is_empty() {
        return Err("MISSING_DEPENDENCY".into());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"packages":catalogue.into_values().collect::<Vec<_>>(), "preview":bc_team::preview_descriptor()})).unwrap()
    );
    Ok(())
}
