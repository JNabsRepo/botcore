//! Verify the entire sealed page, but materialize only the collections the
//! caller will actually traverse. Full exports and replay keep the full reader.
use super::*;
use serde::de::{Deserializer, Error, IgnoredAny, MapAccess, Visitor};
use std::{collections::BTreeMap, fmt};

struct Projection<'a> {
    descriptor: &'a Value,
    admission: bool,
}
impl<'de> Visitor<'de> for Projection<'_> {
    type Value = Value;
    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a sealed history page")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut part = json!({});
        let mut actual = json!({});
        let d = self.descriptor;
        while let Some(name) = map.next_key::<String>()? {
            let key = name.as_str();
            if !FIELDS.contains(&key) || actual.get(key).is_some() {
                return Err(A::Error::custom(BAD));
            }
            let n = match key {
                "commits" => {
                    let rows = map.next_value::<Vec<Value>>()?;
                    let first = rows.first().ok_or_else(|| A::Error::custom(BAD))?;
                    let last = rows.last().ok_or_else(|| A::Error::custom(BAD))?;
                    if first["seq"] != d["start"]
                        || first["previous"] != d["prior"]
                        || last["seq"] != d["through"]
                        || last["digest"] != d["head"]
                    {
                        return Err(A::Error::custom(BAD));
                    }
                    rows.len()
                }
                "observations" => {
                    let values = map.next_value::<Vec<Value>>()?;
                    let count = values.len();
                    part[key] = Value::Array(values);
                    count
                }
                "traces" => map.next_value::<Vec<IgnoredAny>>()?.len(),
                "captured" | "deliveries" | "records" if self.admission => {
                    let values = map.next_value::<serde_json::Map<String, Value>>()?;
                    let count = values.len();
                    part[key] = Value::Object(values);
                    count
                }
                _ => map.next_value::<BTreeMap<String, IgnoredAny>>()?.len(),
            };
            actual[key] = json!(n);
        }
        if actual != d["counts"] || actual.as_object().map(|m| m.len()) != Some(FIELDS.len()) {
            return Err(A::Error::custom(BAD));
        }
        Ok(part)
    }
}
pub(super) fn read(root: &Path, d: &Value, admission: bool) -> R {
    let bytes = verified_bytes(root, d)?;
    decode(&bytes, d, admission)
}
pub(super) fn decode(bytes: &[u8], d: &Value, admission: bool) -> R {
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let part = parser
        .deserialize_map(Projection {
            descriptor: d,
            admission,
        })
        .map_err(|_| BAD)?;
    parser.end().map_err(|_| BAD)?;
    Ok(part)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_requested_rows_are_retained_but_all_rows_are_authenticated() {
        let root = std::env::temp_dir().join(uid());
        let dir = root.join("history");
        fs::create_dir_all(&dir).unwrap();
        let page = json!({
            "commits":[{"seq":1,"previous":null,"digest":"head"}],
            "observations":[{"source":"x","source_record":"a"}],
            "records":{"a":{"n":4}},"traces":[{"k":"a"}],
            "captured":{"f":{"hash":"digest"}},"deliveries":{"f":"a"},
            "decisions":{"d-1":{"nested":[true,null,{"old":"a"}]}},"effects":{"k":{"ack":true}}
        });
        let bytes = serde_json::to_vec(&page).unwrap();
        let h = hash(&bytes);
        let desc = json!({"digest":h,"counts":counts(&page).unwrap(),"start":1,"through":1,"prior":null,"head":"head"});
        fs::write(dir.join(&h), &bytes).unwrap();
        assert_eq!(read_page(&root, &desc).unwrap(), page);
        for admission in [false, true] {
            let part = read(&root, &desc, admission).unwrap();
            assert_eq!(part["observations"], page["observations"]);
            for k in ["captured", "records", "deliveries"] {
                if admission {
                    assert_eq!(part[k], page[k])
                } else {
                    assert!(part.get(k).is_none())
                }
            }
            assert!(part.get("decisions").is_none());
            for key in FIELDS {
                let mut changed = desc.clone();
                changed["counts"][key] = json!(2);
                assert!(read(&root, &changed, admission).is_err(), "{key}");
            }
            for key in ["head", "prior", "start", "through"] {
                let mut changed = desc.clone();
                changed[key] = json!("mismatch");
                assert!(read(&root, &changed, admission).is_err(), "{key}");
            }
        }
        let mut altered = page.clone();
        altered["effects"]["k"]["ack"] = json!(false);
        fs::write(dir.join(&h), altered.to_string()).unwrap();
        assert!(read(&root, &desc, false).is_err());
        assert!(read(&root, &desc, true).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
