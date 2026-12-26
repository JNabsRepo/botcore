//! Optional private study. The owner independently provisions three files
//! under `education/<alias>/files`. No package activation or remote fetch.
//! All persisted results are aggregate counts. Detailed diffs stay in the
//! local evaluator and never enter the project, jobs, or portable snapshot.
use super::*;
pub(super) fn check(a: &Value, s: &Value, root: &Path) -> R {
    if s["actor"] != "owner" {
        return Err("FORBIDDEN".into());
    }
    let name = txt(&a["exercise"])
        .strip_prefix("study-")
        .filter(|n| crate::valid(n))
        .ok_or("INVALID_HANDLE")?;
    let dir = root.join("education");
    let local = dir.join(name);
    if dir.is_symlink() || local.is_symlink() {
        return Err("FORBIDDEN".into());
    }
    let read = |f: &str, n: usize| wire::read(&local, f, n);
    let binding = wire::parse_exact(&read("binding.json", 4096)?, true)?;
    if binding["schema"] != "bc.study-binding/1"
        || binding["purpose"] != "private-study"
        || binding["edition"] != "1.0.5"
        || binding["active"] != true
        || binding["project"] != s["id"]
    {
        return Err("FORBIDDEN".into());
    }
    if binding["inputs_sha256"] != a["inputs"] {
        return Err("INPUT_MISMATCH".into());
    }
    let raw = read("inputs.json", 1_048_576)?;
    if hash(&raw) != binding["inputs_sha256"] {
        return Err("INPUT_MISMATCH".into());
    }
    let data = wire::parse_exact(&raw, false)?;
    if data["schema"] != "ss.wbl.inputs.v1"
        || data["edition"] != binding["edition"]
        || data["synthetic"] != true
        || arr(&data["rows"]).len() != 24
    {
        return Err("UNSUPPORTED_EDITION".into());
    }
    // The selection and the answer under test are frozen before reading labels.
    let actual = if let Some(source) = a.get("result") {
        let file = source
            .as_str()
            .filter(|name| crate::valid(name))
            .ok_or("INVALID_HANDLE")?;
        let folder = local.join("submission");
        if folder.is_symlink() {
            return Err("FORBIDDEN".into());
        }
        wire::parse_exact(&wire::read(&folder, file, 65_536)?, true)?
    } else {
        exercise::evaluate(&data, txt(&binding["alternate"]))?
    };
    let raw = read("key.json", 65_536)?;
    if hash(&raw) != binding["key_sha256"] {
        return Err("KEY_MISMATCH".into());
    }
    let key = wire::parse_exact(&raw, true)?;
    if arr(&key["rows"]).len() != 24
        || arr(&key["rows"])
            .iter()
            .zip(arr(&data["rows"]))
            .enumerate()
            .any(|(i, (answer, input))| {
                let expected = format!("W{:02}-{}", i / 2 + 1, if i % 2 == 0 { "A" } else { "B" });
                answer["example_id"] != expected
                    || input["example_id"] != expected
                    || input["case_id"] != &expected[..3]
            })
    {
        return Err("KEY_MISMATCH".into());
    }
    let result = exercise::grade(&key, &actual, a.get("subset"))?;
    let count = |code: &str| {
        arr(&result["rows"])
            .iter()
            .filter(|row| row["status"] == code)
            .count()
    };
    Ok(
        json!({"report":{"schema":"bc.study-summary/1","passed":result["passed"],"total":result["total"],"ok":result["ok"],"source":if a.get("result").is_some(){"submitted"}else{"computed"}},
 "counts":{"passed":result["passed"],"total":result["total"],"missing":count("missing"),"malformed":count("malformed"),"incorrect":count("incorrect"),"unexpected":arr(&result["unexpected"]).len()}}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owner_binding_hashes_and_result_limits() {
        let home = std::env::temp_dir().join(format!(
            "study-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let dir = home.join("education/test/files");
        let submissions = home.join("education/test/submission/files");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&submissions).unwrap();
        let cases: Vec<_> = (0..24)
            .map(|i| {
                let kind = format!("W{:02}", i / 2 + 1);
                json!({"case_id":kind,"example_id":format!("{kind}-{}",if i%2==0{"A"}else{"B"})})
            })
            .collect();
        let rows: Vec<_> = cases
            .iter()
            .map(|c| json!({"example_id":c["example_id"],"state":"WAIT"}))
            .collect();
        let input =
            json!({"schema":"ss.wbl.inputs.v1","edition":"1.0.5","synthetic":true,"rows":cases})
                .to_string();
        let key = json!({"schema":"ss.wbl.results.v1","edition":"1.0.5","rows":rows}).to_string();
        fs::write(dir.join("inputs.json"), &input).unwrap();
        fs::write(dir.join("key.json"), &key).unwrap();
        fs::write(dir.join("binding.json"),json!({"schema":"bc.study-binding/1","purpose":"private-study","edition":"1.0.5","active":true,"project":"P","inputs_sha256":hash(input.as_bytes()),"key_sha256":hash(key.as_bytes())}).to_string()).unwrap();
        let mut args = json!({"exercise":"study-test","result":"attempt.json","inputs":hash(input.as_bytes()),"subset":["W01-A"]});
        let state = json!({"id":"P","actor":"owner"});
        assert!(check(&args, &state, &home).is_err());
        fs::write(submissions.join("attempt.json"), &key).unwrap();
        let accepted = check(&args, &state, &home).unwrap();
        assert_eq!(accepted["counts"]["passed"], 1);
        assert!(!accepted.to_string().contains("WAIT"));
        assert!(check(&args, &json!({"id":"P","actor":"guest"}), &home).is_err());
        args["subset"] = json!(["W01-A", "W01-A"]);
        assert_eq!(check(&args, &state, &home).unwrap_err(), "SUBSET");
        fs::write(dir.join("key.json"), "{}").unwrap();
        assert_eq!(check(&args, &state, &home).unwrap_err(), "KEY_MISMATCH");
        fs::remove_dir_all(home).unwrap();
    }
}
