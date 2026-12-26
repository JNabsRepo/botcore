//! Import selected data only. Historical commands, launchers and prompts have no authority.
use super::*;
fn validate_component(v: &Value) -> Result<(), String> {
    if v["schema"] != "ss.catalogue.component/1" || v["edition"] != 1 || v["tutor"]["edition"] != 1
    {
        return Err("UNSUPPORTED_EDITION".into());
    }
    let revision = match (txt(&v["id"]), txt(&v["version"])) {
        ("market-replay" | "replay-test-pack", "1.0.0-rc.3") => 3,
        ("market-replay" | "replay-test-pack", "1.0.0-rc.4") => 4,
        ("replay-test-pack", "1.0.0-rc.5") => 5,
        _ => return Err("UNSUPPORTED_VERSION".into()),
    };
    if v["tutor"]["revision"] != revision
        || v.get("projection").is_some() && v["projection"] != "ss.catalogue.public/1"
    {
        return Err("STALE_TUTOR".into());
    }
    if v.get("projection").is_none()
        && (!matches!(txt(&v["network"]), "none" | "none for local replay")
            || !v["requires"].is_array()
            || !arr(&v["requires"]).is_empty()
            || v["offer"]["purchasable"] != false)
    {
        return Err("FORBIDDEN".into());
    }
    Ok(())
}
fn inspect(name: &str, root: &Path) -> Result<(Value, Option<Value>), String> {
    let raw = wire::read(root, name, 8_388_608)?;
    let mut mapped = None;
    let mut files = vec![];
    let mut losses = vec![];
    let doc = if raw.starts_with(b"PK") {
        let entries = wire::archive(&raw, None)?;
        let metadata = wire::parse_exact(
            entries.get("component.json").ok_or("MISSING_METADATA")?,
            true,
        )?;
        validate_component(&metadata)?;
        if !entries.contains_key("Tutor.md") {
            return Err("MISSING_TUTOR".into());
        }
        if metadata["id"] == "market-replay" && metadata.get("projection").is_none() {
            let mut choice = None;
            for key in ["edited.json", "selected.json"] {
                if let Some(selected) = entries.get(key) {
                    let data = wire::parse_exact(selected, false)?;
                    if choice.as_ref().is_some_and(|x| x != &data) {
                        return Err("SELECTION_CONFLICT".into());
                    }
                    choice = Some(data);
                }
            }
            mapped = Some(match choice {
                Some(v) => v,
                None => wire::parse_exact(entries.get("case.json").ok_or("MISSING_CASES")?, false)?,
            });
        }
        for (k, data) in &entries {
            files.push(json!({"path":k,"sha256":hash(data),"role":if matches!(k.as_str(),"case.json"|"selected.json"|"edited.json")&&mapped.is_some(){"input"}else{"inert"}}))
        }
        losses.push("Legacy programs and launchers remain outside the runtime.");
        metadata
    } else {
        wire::parse_exact(&raw, false)?
    };
    let mut dialect = txt(&doc["schema"]);
    match dialect {
        VECTORS => mapped = Some(doc.clone()),
        "ss.catalogue.component/1" => validate_component(&doc)?,
        RESULTS
        | "ss.replay.job/1"
        | "ss.replay.run/1"
        | "ss.replay.correction/1"
        | "ss.catalogue.release/1"
        | "ss.replay.comparison/1"
        | "ss.replay.review/1" => losses.push("Inspection only. No authority supplied."),
        "ss.tasks/1" | "ss.path/1" | "ss.practice-question/1"
            if doc["authority"] == "none" && doc["path_revision"] == "2026-12-15.3" =>
        {
            losses.push("Inspection only. Re-resolve references locally.")
        }
        "" if doc["tests"].is_array() => {
            exercise::free(&doc)?;
            dialect = "weather-sample";
            mapped = Some(doc.clone());
        }
        _ => return Err("UNSUPPORTED_VERSION".into()),
    }
    if let Some(v) = &mapped
        && v["schema"] == VECTORS
    {
        evaluate(v)?;
    }
    let report = json!({"dialect":dialect,"edition":doc["edition"].as_str().or(doc["version"].as_str()).unwrap_or("1"),"files":files,"losses":losses,"original":hash(&raw),"origin":"unverified","rights":"local review only","can_import":mapped.is_some()});
    Ok((report, mapped))
}
fn export(s: &Value, dest: &str, v: &Value) -> R {
    let c = choose(s, v)?;
    if replay::corrected(&c) {
        return Err("NATIVE_CORRECTION".into());
    }
    replay::checked(&c)?;
    let case = json!({"schema":VECTORS,"cases":[c]});
    let result = evaluate(&case)?;
    let rule = &c["rule"];
    let text = format!(
        "Fictional exercise {:?}. Count only final {:?} from {:?} for {:?} received through minute {}. The comparison is {:?} {}. Explain every exclusion.\n",
        txt(&c["id"]),
        txt(&rule["measure"]),
        txt(&rule["source"]),
        txt(&rule["event"]),
        c["cutoff"],
        txt(&rule["comparison"]),
        rule["target"]
    );
    Ok(
        json!({"dest":dest,"data":case,"observed":result,"lesson":text,"selection":{"schema":"bc.selection/1","case_digest":digest(&c),"revision":s["revision"],"engine":env!("CARGO_PKG_VERSION"),"renderer":1,"legacy":"market-replay@1.0.0-rc.4"}}),
    )
}
fn save(s: &Value, root: &Path, dest: &str, v: &Value) -> R {
    let bundle = export(s, dest, v)?;
    let cases = bundle["data"].to_string().into_bytes();
    let mut files = vec![
        ("selected.json", cases.clone()),
        ("edited.json", cases.clone()),
        ("observed.json", bundle["observed"].to_string().into_bytes()),
        ("Tutor.md", txt(&bundle["lesson"]).as_bytes().to_vec()),
        (
            "Selected-case.md",
            txt(&bundle["lesson"]).as_bytes().to_vec(),
        ),
        (
            "selection.json",
            bundle["selection"].to_string().into_bytes(),
        ),
    ];
    let context = &s["compat"]["context"];
    if matches!(txt(&context["task"]), "rule" | "replay" | "practice") {
        files.push(("task.txt", txt(&context["task"]).as_bytes().to_vec()))
    }
    if s["draft"]["free_only"] == true || context["free_only"] == true {
        files.push(("free-only.txt", b"yes".to_vec()))
    }
    let index = wire::publish(root, dest, &files)?;
    let disk =
        fs::read(root.join("files").join(dest).join("selected.json")).map_err(|_| "INTEGRITY")?;
    if evaluate(&wire::parse_exact(&disk, false)?)? != bundle["observed"] {
        return Err("INTEGRITY".into());
    }
    Ok(
        json!({"package":dest,"manifest":index,"losses":["data-only derivative, no executable application"],"case_hash":bundle["selection"]["case_digest"]}),
    )
}
fn job(a: &Value, s: &mut Value, root: &Path) -> R {
    let bytes = wire::read(root, txt(&a["job_file"]), 1_048_576)?;
    let v = wire::parse_exact(&bytes, true)?;
    if v["schema"] != "ss.replay.job/1"
        || v["component"] != "market-replay@1.0.0-rc.4"
        || v["tutor"] != "edition 1 revision 4"
    {
        return Err("UNSUPPORTED_VERSION".into());
    }
    let m = match txt(&v["mode"]) {
        "Teach me" => "teach",
        "Build with me" => "together",
        "Challenge me" => "challenge",
        "Build it for me" => "delegate",
        "Check my work" => "check",
        _ => return Err("UNSUPPORTED_INTENT".into()),
    };
    if v["authority"]
        != json!({"read":"only selected project files","write":"a fresh local copy only","network":false,"spend":0,"memory":"this job only","commercial":"only under approved file terms"})
        || !v["freeOnly"].is_boolean()
        || !v["inputs"].is_array()
        || m == "challenge" && !arr(&v["inputs"]).is_empty()
        || m != "check" && !v["observation"].is_null()
        || v["case"].get("expected").is_some()
    {
        return Err("FORBIDDEN".into());
    }
    let c = choose(s, &a["selected"])?;
    if c != v["case"] {
        return Err("STALE_REV".into());
    }
    let out = if m == "delegate" {
        let mut local = s.clone();
        if v["freeOnly"] == true {
            local["draft"]["free_only"] = json!(true)
        }
        let saved = save(&local, root, txt(&a["dest"]), &c)?;
        let check = replay::single(&c);
        json!({"copy":saved,"check":check,"blocked":["independent references required"],"status":"partial"})
    } else {
        let begin =
            json!({"context":"local","mode":m,"case":c,"edition":"1","revision":s["revision"]});
        teach::open(s, &begin)?
    };
    Ok(
        json!({"run":out,"status":if m=="delegate"{"partial"}else{"waiting"},"unsupported":[],"job_digest":hash(&bytes),"engine":"rust","browser":"unrun","external_actions":0}),
    )
}
pub(super) fn handle(op: &str, a: &Value, s: &mut Value, root: &Path) -> R {
    match op {
        "legacy.inspect" => Ok(inspect(txt(&a["source"]), root)?.0),
        "legacy.import" => {
            let (report, mapped) = inspect(txt(&a["source"]), root)?;
            let v = mapped.ok_or("INSPECTION_ONLY")?;
            let dest = txt(&a["dest"]);
            if s["compat"]["imports"].get(dest).is_some() {
                return Err("IDENTITY_CONFLICT".into());
            }
            let id = remember(s, "legacy", &v);
            s["compat"]["imports"][dest] = json!({"report":report,"revision":id});
            if arr(&v["cases"]).len() == 1
                && replay::checked(&v["cases"][0]).is_ok()
                && !s["compat"]["selected"].is_object()
            {
                s["compat"]["selected"] = replay::input(&v["cases"][0]);
            }
            Ok(
                json!({"revision":id,"original":report["original"],"losses":report["losses"],"digest":digest(&v)}),
            )
        }
        "legacy.export" => {
            if a["dialect"] != VECTORS {
                return Err("UNSUPPORTED_VERSION".into());
            }
            let rev = &a["revision"];
            let d = txt(&a["dest"]);
            if let Ok(v) = lookup(s, rev) {
                if v["schema"] == "bc.rule-map/1" {
                    if !rev.is_string() || s["compat"]["approval"] != *rev {
                        return Err("REVIEW_REQUIRED".into());
                    }
                    let index = wire::publish(
                        root,
                        d,
                        &[
                            ("mapped.json", v["preview"].to_string().into_bytes()),
                            ("mapping.json", v.to_string().into_bytes()),
                        ],
                    )?;
                    return Ok(
                        json!({"package":d,"manifest":index,"losses":["clock and review in sidecar only"]}),
                    );
                }
                if v["schema"] == VECTORS && arr(&v["cases"]).len() != 1 {
                    if arr(&v["cases"]).iter().any(replay::corrected) {
                        return Err("NATIVE_CORRECTION".into());
                    }
                    let index = wire::publish(
                        root,
                        d,
                        &[
                            ("case.json", v.to_string().into_bytes()),
                            ("observed.json", evaluate(&v)?.to_string().into_bytes()),
                        ],
                    )?;
                    return Ok(json!({"package":d,"manifest":index,"losses":["data only"]}));
                }
            }
            save(s, root, d, rev)
        }
        "legacy.job" => job(a, s, root),
        _ => Err("UNKNOWN_OPERATION".into()),
    }
}
#[test]
fn separate_product_versions() {
    for name in ["market-replay", "replay-test-pack"] {
        for rev in 3..=6 {
            let v = json!({"schema":"ss.catalogue.component/1","edition":1,"id":name,"version":format!("1.0.0-rc.{rev}"),"tutor":{"edition":1,"revision":rev},"projection":"ss.catalogue.public/1"});
            assert_eq!(
                validate_component(&v).is_ok(),
                rev < 5 || (rev == 5 && name == "replay-test-pack")
            );
        }
    }
}
