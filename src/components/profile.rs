//! The host owns a single typed pair -> review interface. An independent
//! capability supplies its own reasons and signed conformance records.
use super::*;

pub(super) fn legacy(m: &V) -> bool {
    m["capabilities"][0]["name"] == "source-change"
}

pub(super) fn check(m: &V) -> R<()> {
    if legacy(m) {
        let version = txt(&m["version"]);
        require(matches!(version, "1.0.0" | "1.1.0"), "UNSUPPORTED_VERSION")?;
        require(
            m["capabilities"] == caps(version) && m["limits"] == catalog()["limits"],
            "INCOMPATIBLE_CAPABILITY",
        )?;
        return require(m["checks"] == checks(version), "CHECKS_REQUIRED");
    }
    let capability = &m["capabilities"][0];
    let mut shape = caps("1.0.0");
    for key in ["name", "version", "reasons"] {
        shape[0][key] = capability[key].clone();
    }
    let reasons = rows(&capability["reasons"])?;
    unique(&capability["reasons"])?;
    require(
        m["capabilities"] == shape
            && token(txt(&capability["name"]))
            && capability["version"].is_string()
            && graph::valid_range(&capability["version"])
            && (1..=32).contains(&reasons.len())
            && reasons.iter().all(|v| token(txt(v))),
        "INCOMPATIBLE_CAPABILITY",
    )?;
    let mut ceilings = catalog()["limits"].clone();
    for name in ["input_bytes", "output_bytes", "wall_ms"] {
        let upper = ceilings[name].as_u64().ok_or("INTEGRITY")?;
        require(
            m["limits"][name]
                .as_u64()
                .is_some_and(|v| (1..=upper).contains(&v)),
            "QUOTA",
        )?;
        ceilings[name] = m["limits"][name].clone();
    }
    require(m["limits"] == ceilings, "QUOTA")?;
    suite_hash(m)?;
    require(
        (1..=12).contains(&rows(&m["checks"])?.len()),
        "CHECKS_REQUIRED",
    )
}

pub(super) fn suite_hash(m: &V) -> R<String> {
    if legacy(m) {
        return Ok(digest(&fixtures()));
    }
    rows(&m["files"])?
        .iter()
        .find(|f| f["role"] == "cases" && f["name"] == "cases.json")
        .and_then(|f| f["sha256"].as_str())
        .filter(|v| trust::is_hash(v))
        .map(str::to_string)
        .ok_or_else(|| "CHECKS_REQUIRED".into())
}

pub(super) fn suite(item: &trust::Checked, root: &Path) -> R {
    let m = &item.manifest;
    if legacy(m) {
        return Ok(fixtures());
    }
    let bytes = trust::read(&root.join("files").join(&item.alias), "cases.json", 65536)?;
    let cases = parse(&bytes)?;
    require(
        hash(&bytes) == suite_hash(m)? && digest(&cases) == hash(&bytes),
        "INTEGRITY",
    )?;
    let mut ids = Set::new();
    let mut checks = vec![];
    for case in rows(&cases)? {
        fields(case, "id cutoff input expected")?;
        let cutoff = txt(&case["cutoff"]);
        let key = id(&case["id"])?;
        require(
            token(key) && ids.insert(key) && valid_time(cutoff) && cutoff <= now().as_str(),
            "CHECKS_REQUIRED",
        )?;
        let d = &case["input"];
        dossier(d, cutoff)?;
        proposal(m, d, &case["expected"])?;
        checks.push(json!({"id":key,"input":digest(&json!([cutoff,d])),"expected":digest(&case["expected"])}));
    }
    require(m["checks"] == json!(checks), "CHECKS_REQUIRED")?;
    Ok(cases)
}

/// References are frozen from eligible host inputs before dispatch. The
/// synthetic ambiguity ID commits to all competing tips in the full dossier.
pub(super) fn evidence(d: &V) -> V {
    json!(
        [&d["baseline"], &d["current"]]
            .into_iter()
            .filter_map(|r| r["evidence_id"].as_str())
            .collect::<Set<_>>()
    )
}

/// Check scope and allowed effects, leaving interpretation to the author.
pub(super) fn proposal(m: &V, d: &V, p: &V) -> R<()> {
    let allowed = &m["capabilities"][0]["reasons"];
    let review = p["status"] == "REVIEW";
    require(
        p.as_object().is_some_and(|a| a.len() == 8)
            && matches!(txt(&p["status"]), "STABLE" | "WAIT" | "REVIEW")
            && rows(allowed)?.contains(&p["reason"])
            && p["evidence_ids"] == evidence(d),
        "INVALID_PROPOSAL",
    )?;
    for (field, side, source) in [
        ("previous_source", "baseline", "source_id"),
        ("observed_source", "current", "source_id"),
        ("baseline_revision", "baseline", "revision_id"),
        ("current_revision", "current", "revision_id"),
    ] {
        require(p.get(field) == Some(&d[side][source]), "INVALID_PROPOSAL")?;
    }
    let comparisons = rows(&d["comparisons"])?
        .iter()
        .filter(|_| review)
        .map(|x| txt(&x["comparison_id"]))
        .collect::<Set<_>>();
    require(
        p["comparison_ids"] == json!(comparisons),
        "INVALID_PROPOSAL",
    )
}

#[test]
fn profile_restricts_ports_reasons_versions_and_budgets() {
    let mut cap = caps("1.0.0");
    cap[0]["name"] = json!("outside");
    cap[0]["reasons"] = json!(["novel"]);
    let mut m = json!({"capabilities":cap,"limits":catalog()["limits"],"checks":[{}],
        "files":[{"role":"cases","name":"cases.json","sha256":hash(b"header")} ]});
    m["limits"]["input_bytes"] = json!(3000);
    m["limits"]["wall_ms"] = json!(1000);
    check(&m).unwrap();
    for (path, value) in [
        ("/capabilities/0/reasons", json!(["novel", "novel"])),
        ("/capabilities/0/reasons", json!(["Untrusted message"])),
        ("/capabilities/0/version", json!("1.0.0+build")),
        (
            "/capabilities/0/inputs/0/schema/hash",
            json!(hash(b"other")),
        ),
        ("/capabilities/0/outputs/0/name", json!("append")),
        ("/capabilities/0/deterministic", json!(false)),
        ("/capabilities/0/type", json!("storage")),
        ("/limits/input_bytes", json!(32769)),
        ("/limits/output_bytes", json!(0)),
        ("/limits/wall_ms", json!(2001)),
        ("/limits/memory_mib", json!(65)),
        ("/limits/external_cost_micros", json!(1)),
        ("/limits/state_bytes", json!(1)),
        ("/limits/max_calls_per_event", json!(2)),
        ("/files", json!([])),
    ] {
        let mut bad = m.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(check(&bad).is_err(), "{path}");
    }
}
