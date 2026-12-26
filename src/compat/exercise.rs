//! Offline classroom checks. Labels are joined only after forecast selection.
use super::*;
fn number(v: &Value) -> Result<i64, String> {
    v.as_i64()
        .filter(|x| x.unsigned_abs() <= 9_007_199_254_740_991)
        .ok_or("INTEGER".into())
}
fn instant(t: &str) -> bool {
    if t.len() != 20
        || !t.is_ascii()
        || &t[10..11] != "T"
        || &t[19..] != "Z"
        || &t[13..14] != ":"
        || &t[16..17] != ":"
        || &t[4..5] != "-"
        || &t[7..8] != "-"
    {
        return false;
    }
    let n = |s: &str| s.parse::<u32>().unwrap_or(10000);
    n(&t[0..4]) <= 9999
        && (1..=12).contains(&n(&t[5..7]))
        && (1..=days(n(&t[..4]), n(&t[5..7]))).contains(&n(&t[8..10]))
        && n(&t[11..13]) < 24
        && n(&t[14..16]) < 60
        && n(&t[17..19]) < 60
}
fn days(y: u32, m: u32) -> u32 {
    match m {
        2 => {
            28 + u32::from(y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400)))
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
fn date(t: &str, offset: i64) -> Result<String, String> {
    if !instant(t) || offset.unsigned_abs() > 1440 {
        return Err("CLOCK".into());
    }
    let mut y = t[..4].parse::<u32>().unwrap();
    let mut m = t[5..7].parse::<u32>().unwrap();
    let mut d = t[8..10].parse::<u32>().unwrap();
    let time = t[11..13].parse::<i64>().unwrap() * 60 + t[14..16].parse::<i64>().unwrap() + offset;
    if time < 0 {
        if d == 1 {
            if m == 1 {
                m = 12;
                y = y.checked_sub(1).ok_or("CLOCK")?
            } else {
                m -= 1
            }
            d = days(y, m)
        } else {
            d -= 1
        }
    }
    if time >= 1440 {
        if d == days(y, m) {
            if m == 12 {
                m = 1;
                y += 1
            } else {
                m += 1
            }
            d = 1
        } else {
            d += 1
        }
    }
    Ok(format!("{y:04}-{m:02}-{d:02}"))
}
fn threshold(rule: &Value, n: i64) -> Result<&'static str, String> {
    let target = number(&rule["threshold"])?;
    let ok = match txt(&rule["op"]) {
        ">=" => n >= target,
        ">" => n > target,
        _ => return Err("RULE".into()),
    };
    Ok(if ok { "YES" } else { "NO" })
}
fn visible<'a>(rs: &'a [Value], cut: &str) -> Result<Vec<&'a Value>, String> {
    if !instant(cut) {
        return Err("CLOCK".into());
    }
    let mut out = vec![];
    for r in rs {
        let recv = txt(&r["received"]);
        if !instant(recv) {
            return Err("CLOCK".into());
        }
        if recv > cut {
            continue;
        }
        let (at, pubd) = (txt(&r["observed"]), txt(&r["published"]));
        if !instant(at) || !instant(pubd) || at > pubd || pubd > recv {
            return Err("CLOCK".into());
        }
        out.push(r);
    }
    Ok(out)
}
fn daily(t: &Value, records: &[Value]) -> R {
    let mut obs = BTreeMap::new();
    let mut replaced = BTreeSet::new();
    let mut proof = None;
    let Ok(rs) = visible(records, txt(&t["cutoff"])) else {
        return Ok(json!({"state":"REVIEW"}));
    };
    for r in &rs {
        if r["unit"] != "F"
            || r["source"] != t["issuer"]
            || !replay::integer(&r["value"])
            || !r["revision"].is_i64()
            || txt(&r["id"]).is_empty()
        {
            return Ok(json!({"state":"REVIEW"}));
        }
        let id = txt(&r["id"]);
        if let Some(other) = obs.insert(id, *r) {
            if [
                "source",
                "station",
                "day",
                "status",
                "value",
                "revision",
                "observed",
                "published",
            ]
            .iter()
            .any(|k| other[k] != r[k])
            {
                return Ok(json!({"state":"REVIEW"}));
            }
        }
    }
    let qualifies =
        |r: &Value| r["station"] == t["station"] && r["day"] == t["day"] && r["status"] == "Final";
    for r in &rs {
        for k in arr(&r["supersedes"]) {
            let Some(prior) = obs.get(txt(k)) else {
                return Err("REVIEW_REQUIRED".into());
            };
            if !qualifies(r)
                || !qualifies(prior)
                || r["authority"] != t["issuer"]
                || r["revision"].as_i64() <= prior["revision"].as_i64()
            {
                return Err("REVIEW_REQUIRED".into());
            }
            replaced.insert(txt(k));
            proof = Some(txt(&r["id"]));
        }
    }
    let values: BTreeSet<_> = obs
        .into_iter()
        .filter(|(id, r)| !replaced.contains(id) && qualifies(r))
        .map(|(_, r)| r["value"].as_i64().unwrap())
        .collect();
    let state = if values.is_empty() {
        "WAIT"
    } else if values.len() > 1 {
        "REVIEW"
    } else {
        threshold(t, *values.first().unwrap())?
    };
    let mut row = json!({"state":state});
    if let Some(id) = proof {
        row["basis"] = json!(id)
    }
    Ok(row)
}
pub fn free(v: &Value) -> R {
    if !matches!(txt(&v["edition"]), "1.0.2" | "1.0.5")
        || v["synthetic"] != true
        || v["rule"]["unit"] != "F"
        || arr(&v["tests"]).len() != 5
    {
        return Err("UNSUPPORTED_EDITION".into());
    }
    let mut rows = vec![];
    let mut ids = BTreeSet::new();
    for x in arr(&v["tests"]) {
        if !ids.insert(txt(&x["id"])) || txt(&x["id"]).is_empty() || !x["records"].is_array() {
            return Err("MALFORMED".into());
        }
        let mut r = arr(&x["records"]).to_vec();
        let first = daily(&v["rule"], &r)?;
        r.reverse();
        let second = daily(&v["rule"], &r)?;
        rows.push(json!({"id":x["id"],"state":first["state"],"pass":first["state"]==x["expected"]&&first==second,"order_dependent":first!=second}));
    }
    let n = rows.iter().filter(|r| r["pass"] == true).count();
    Ok(json!({"edition":v["edition"],"passed":n,"total":rows.len(),"rows":rows,"ok":n==rows.len()}))
}
fn id_ok(id: &str) -> bool {
    matches!(
        id.as_bytes(),
        [b'W', b'0'..=b'9', b'0'..=b'9', b'-', b'A'..=b'Z']
    )
}
fn index(doc: &Value) -> Result<BTreeMap<&str, &Value>, String> {
    if doc["schema"] != "ss.wbl.results.v1" || doc["edition"] != "1.0.5" {
        return Err("UNSUPPORTED_EDITION".into());
    }
    if !doc.as_object().is_some_and(|v| v.len() == 3)
        || !doc["rows"].is_array()
        || arr(&doc["rows"]).len() > 48
    {
        return Err("MALFORMED".into());
    }
    let mut out = BTreeMap::new();
    for r in arr(&doc["rows"]) {
        let id = txt(&r["example_id"]);
        if !id_ok(id) {
            return Err("MALFORMED".into());
        }
        if out.insert(id, r).is_some() {
            return Err("DUPLICATE".into());
        }
    }
    Ok(out)
}
fn literal(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
pub fn grade(key: &Value, observed: &Value, subset: Option<&Value>) -> R {
    let expected = index(key)?;
    let given = index(observed)?;
    let order: Vec<_> = if let Some(ids) = subset {
        let mut seen = BTreeSet::new();
        if arr(ids).is_empty()
            || arr(ids)
                .iter()
                .any(|v| !expected.contains_key(txt(v)) || !seen.insert(txt(v)))
        {
            return Err("SUBSET".into());
        }
        arr(ids).iter().map(txt).collect()
    } else {
        arr(&key["rows"])
            .iter()
            .map(|v| txt(&v["example_id"]))
            .collect()
    };
    let unexpected: Vec<_> = given
        .keys()
        .filter(|id| !expected.contains_key(**id))
        .collect();
    let mut rows = vec![];
    let mut passed = 0;
    for id in order {
        let mut diff = Vec::new();
        let e = expected[id];
        let status = if let Some(g) = given.get(id) {
            let mut bad = false;
            for (k, want) in e.as_object().unwrap() {
                let got = &g[k];
                if want.is_string() != got.is_string()
                    || want.is_i64() != got.is_i64()
                    || k == "state" && !matches!(txt(got), "YES" | "NO" | "WAIT" | "REVIEW")
                {
                    bad = true
                }
                if want != got {
                    diff.push(format!(
                        "{k} expected {} got {}",
                        literal(want),
                        literal(got)
                    ))
                }
            }
            for k in g.as_object().unwrap().keys() {
                if e.get(k).is_none() {
                    bad = true;
                    diff.push(format!("unexpected {k}"))
                }
            }
            if bad {
                "malformed"
            } else if !diff.is_empty() {
                "incorrect"
            } else {
                passed += 1;
                "pass"
            }
        } else {
            "missing"
        };
        rows.push(json!({"id":id,"status":status,"diff":diff}));
    }
    Ok(
        json!({"passed":passed,"total":rows.len(),"ok":passed==rows.len()&&unexpected.is_empty(),"unexpected":unexpected,"rows":rows}),
    )
}
/// Only forecast value and receipt are accessible to the selector.
fn select(features: &[(String, i64)], cut: &str) -> Result<i64, String> {
    features
        .iter()
        .filter(|(time, _)| time.as_str() <= cut)
        .max_by_key(|(time, _)| time)
        .map(|(_, p)| *p)
        .filter(|n| (0..=100).contains(n))
        .ok_or("MISSING_FORECAST".into())
}
pub fn prediction(row: &Value) -> Result<i64, String> {
    let features = arr(&row["records"])
        .iter()
        .map(|r| Ok((txt(&r["received"]).to_owned(), number(&r["value"])?)))
        .collect::<Result<Vec<_>, String>>()?;
    select(&features, txt(&row["terms"]["cutoff"]))
}
fn solve(row: &Value, backup: &str) -> R {
    let t = &row["terms"];
    let rec = arr(&row["records"]);
    let rs = visible(rec, txt(&t["cutoff"]))?;
    let first = rs.first().ok_or("MISSING")?;
    let n = |k: &str| number(&t[k]);
    match txt(&row["case_id"]) {
        "W01" | "W02" | "W03" | "W07" => daily(t, rec),
        "W04" => {
            if t["coverage"] != "complete" {
                return Err("INCOMPLETE".into());
            }
            let max = rs
                .iter()
                .filter(|r| {
                    r["station"] == t["station"]
                        && txt(&r["observed"]) >= txt(&t["start"])
                        && txt(&r["observed"]) < txt(&t["end"])
                })
                .map(|r| number(&r["value"]))
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .max()
                .ok_or("MISSING")?;
            Ok(json!({"max_f":max,"state":threshold(t,max)?}))
        }
        "W05" => Ok(
            json!({"report_day":date(txt(&first["observed"]),n("reportOffsetMinutes")?)?,"display_day":date(txt(&first["observed"]),n("displayOffsetMinutes")?)?}),
        ),
        "W06" => {
            let p = prediction(row)?;
            let y = match txt(&t["outcome"]) {
                "YES" => 100,
                "NO" => 0,
                _ => return Err("UNLABELLED".into()),
            };
            let b = n("baseline")?;
            if !(0..=100).contains(&b) {
                return Err("INVALID_RANGE".into());
            }
            Ok(json!({"p_yes_pct":p,"brier_1e4":(p-y).pow(2),"baseline_1e4":(b-y).pow(2)}))
        }
        "W08" => {
            let value = number(&first["value"])?;
            if value < 0
                || t["round"] != "half up"
                || t["station"] != first["station"]
                || t["day"] != first["day"]
            {
                return Err("RULE".into());
            }
            let f = (value + 5) / 10;
            Ok(
                json!({"rounded_f":f,"state":if (n("low")?..=n("high")?).contains(&f){"YES"}else{"NO"}}),
            )
        }
        "W09" => {
            let Some(r) = rs.iter().find(|r| {
                r["status"] == "Final"
                    && r["station"] == t["station"]
                    && r["day"] == t["day"]
                    && (r["source"] == t["primary"]
                        || r["source"] == backup
                            && !backup.is_empty()
                            && t["outage"] == true
                            && t["alternate"] == true)
            }) else {
                return Ok(json!({"state":"WAIT"}));
            };
            let mut ans = json!({"state":threshold(t,number(&r["value"])?)?});
            if r["source"] != t["primary"] {
                ans["basis"] = json!("authorized_alternate")
            }
            Ok(ans)
        }
        "W10" => {
            let mut commits = BTreeSet::new();
            let mut suppressed = BTreeSet::new();
            let mut proof = BTreeSet::new();
            for r in &rs {
                for j in arr(&r["journal"]) {
                    let Some(attempt) = rs
                        .iter()
                        .find(|a| a["attempt"] == j["attempt"] && a["key"] == r["key"])
                    else {
                        return Err("ACK_UNKNOWN".into());
                    };
                    let key = txt(&attempt["key"]);
                    let num = number(&j["attempt"])?;
                    proof.insert((key, num));
                    match txt(&j["result"]) {
                        "Committed" => {
                            commits.insert((key, number(&attempt["revision"])?));
                        }
                        "Suppressed" => {
                            suppressed.insert((key, num));
                        }
                        _ => return Err("ACK_UNKNOWN".into()),
                    }
                }
            }
            if rs
                .iter()
                .any(|r| !proof.contains(&(txt(&r["key"]), r["attempt"].as_i64().unwrap_or(-1))))
            {
                return Err("ACK_UNKNOWN".into());
            }
            Ok(json!({"effects":commits.len(),"suppressed":suppressed.len()}))
        }
        "W11" => {
            let mut levels = rs
                .iter()
                .map(|r| Ok((number(&r["value"])?, number(&r["quantity"])?)))
                .collect::<Result<Vec<_>, String>>()?;
            levels.sort();
            let target = n("target")?;
            let mut left = target;
            let mut cost = 0_i128;
            for (value, q) in levels {
                if value > n("limit")? {
                    break;
                }
                if value < 0 || q < 0 || left < 0 {
                    return Err("INVALID_RANGE".into());
                }
                let fill = q.min(left);
                left -= fill;
                cost += fill as i128 * value as i128
            }
            let filled = target - left;
            let fee = filled as i128 * n("fee")? as i128;
            let net = if t["net_condition"] == "YES" {
                filled as i128 * n("payout")? as i128
            } else {
                0
            } - fee
                - cost;
            Ok(
                json!({"filled":filled,"unfilled":left,"fee_cents":i64::try_from(fee).map_err(|_|"INTEGER")?,"net_cents":i64::try_from(net).map_err(|_|"INTEGER")?}),
            )
        }
        "W12" => {
            let mut sums = BTreeMap::new();
            let mut net = 0_i64;
            for r in rs {
                if r["status"] == "Closed net" {
                    let v = number(&r["value"])?;
                    net = net.checked_add(v).ok_or("INTEGER")?;
                    let sum = sums.entry(txt(&r["event"])).or_insert(0_i64);
                    *sum = sum.checked_add(v).ok_or("INTEGER")?
                }
            }
            let best = sums.values().copied().max().unwrap_or(0).max(0);
            Ok(
                json!({"net_cents":net,"best_cents":best,"without_best_cents":net.checked_sub(best).ok_or("INTEGER")?}),
            )
        }
        _ => Err("UNSUPPORTED_EXERCISE".into()),
    }
}
pub fn evaluate(v: &Value, backup: &str) -> R {
    if v["schema"] != "ss.wbl.inputs.v1"
        || v["synthetic"] != true
        || v["edition"] != "1.0.5"
        || arr(&v["rows"]).len() != 24
    {
        return Err("UNSUPPORTED_EDITION".into());
    }
    let mut rows = vec![];
    for (i, row) in arr(&v["rows"]).iter().enumerate() {
        let id = format!("W{:02}-{}", 1 + i / 2, if i % 2 == 0 { "A" } else { "B" });
        if row["example_id"] != id || row["case_id"] != &id[..3] {
            return Err("IDENTITY_CONFLICT".into());
        }
        let mut out = solve(row, backup)?;
        out["example_id"] = json!(id);
        rows.push(out)
    }
    Ok(json!({"schema":"ss.wbl.results.v1","edition":"1.0.5","rows":rows}))
}
