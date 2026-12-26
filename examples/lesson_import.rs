//! Authoring only. Read a private recipe, normalize a redundant legacy answer
//! identifier and emit the canonical recipe for --lesson write. No access grants.
use serde_json::Value;
use std::io::{Read, Write};

pub fn convert(mut recipe: Value) -> Result<(Value, usize), String> {
    if recipe["access"] != "licensed" || recipe["product"] != "replay-test-pack" {
        return Err("LICENSED_RECIPE_REQUIRED".into());
    }
    let mut count = 0;
    for c in recipe["vectors"]["cases"]
        .as_array_mut()
        .ok_or("INVALID_VECTORS")?
    {
        let id = c["id"].as_str().ok_or("INVALID_ID")?.to_string();
        let e = c["expected"].as_object_mut().ok_or("INVALID_BASELINE")?;
        if let Some(label) = e.remove("id") {
            if label != id {
                return Err("ANSWER_ID_CONFLICT".into());
            }
            count += 1;
        }
    }
    botcore::lesson::write(&recipe)?;
    Ok((recipe, count))
}
fn main() -> Result<(), String> {
    use std::io;
    let mut bytes = vec![];
    io::stdin()
        .lock()
        .take(524289)
        .read_to_end(&mut bytes)
        .map_err(|_| "READ_ERROR")?;
    if bytes.len() > 524288 {
        return Err("TOO_LARGE".into());
    }
    let (r, n) = convert(botcore::registry::parse(&bytes)?)?;
    eprintln!(
        "Repeated answer IDs checked and removed = {n}. Input SHA-256 = {}",
        botcore::hash(&bytes)
    );
    writeln!(io::stdout().lock(), "{r}").map_err(|_| "WRITE_ERROR".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn seed() -> Value {
        let mut r: Value = serde_json::from_str(include_str!("../tests/lesson.json")).unwrap();
        r["product"] = json!("replay-test-pack");
        r["access"] = json!("licensed");
        r["vectors"]["cases"][0]["expected"] =
            json!({"id":"delivery","verdict":"YES","visibleIds":["A"]});
        r
    }
    #[test]
    fn only_equal_redundancy_is_allowed() {
        let mut r = seed();
        let (out, count) = convert(r.clone()).unwrap();
        assert_eq!(count, 1);
        r["vectors"]["cases"][0]["expected"]
            .as_object_mut()
            .unwrap()
            .remove("id");
        assert_eq!(out, r);
        assert_eq!(convert(out).unwrap(), (r, 0));
    }
    #[test]
    fn refuse_conflict_unknowns_and_free_downgrade() {
        let mut r = seed();
        r["vectors"]["cases"][0]["expected"]["id"] = json!("other");
        assert_eq!(convert(r).unwrap_err(), "ANSWER_ID_CONFLICT");
        let mut r = seed();
        r["vectors"]["cases"][0]["expected"]["unknown"] = json!(true);
        assert_eq!(convert(r).unwrap_err(), "UNKNOWN_FIELD");
        let mut r = seed();
        r["access"] = json!("free");
        assert_eq!(convert(r).unwrap_err(), "LICENSED_RECIPE_REQUIRED");
    }
}
