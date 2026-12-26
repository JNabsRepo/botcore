//! Inert bc.component/1 profile. The caller supplies a local, separately
//! reviewed byte pin. No product bytes, policy paths or entitlement records
//! are stored by installation. The package remains in the owner's custody.
use super::*;
use crate::compat;
use std::env;

const CORE: &str = env!("CARGO_PKG_VERSION");
const SUITE: &str = "replay-v1";
const FORMAT: &str = "bc.lesson/1";
const VECTORS: &str = "ss.replay.vectors/1";
const MAX: usize = 512 * 1024;
/// Oldest writer whose `bc.lesson/1` files this host reads. A file is read
/// only when this host rebuilds it byte for byte with the writer version it
/// records, so a reader never guesses at an older layout.
const OLDEST_WRITER: &str = "0.1.0-rc.1";
/// Writers this host reads: its own version and earlier ones in the same
/// series back to `OLDEST_WRITER`. Newer writers are refused, because a
/// later host may have changed what the file means.
fn readable(writer: &str) -> bool {
    use super::pkgcore::ver;
    matches!((ver(OLDEST_WRITER), ver(writer), ver(CORE)), (Some(lo), Some(w), Some(me)) if lo <= w && w <= me && w.core[0] == me.core[0])
}
pub fn describe() -> V {
    json!({"schema":FORMAT,"component":"bc.component/1","core":CORE,"target":TARGET,"capability":"replay","version":"1.0.0","suite":SUITE,"reference":"lesson-<download sha256>","slot":"lesson-<product>","execution":"inert","trust":"offline local review only","operations":["component.inspect","component.verify","component.resolve","component.test","component.add","component.pin","component.upgrade","component.rollback","component.disable","component.remove","replay.run","collection.compare"]})
}
fn check_vector() -> (V, V) {
    (
        json!({"schema":VECTORS,"cases":[{"id":"empty","cutoff":0,"rule":{"source":"Local","measure":"units","event":"Check","comparison":"exactly","version":"check-v1","target":1},"reports":[]}]}),
        json!([{"id":"empty","verdict":"WAIT","visibleIds":[]}]),
    )
}
fn port(name: &str, keys: &str) -> V {
    json!({"name":name,"hash":digest(&json!({"name":name,"fields":keys}))})
}
fn manifest(r: &V, core: &str) -> R {
    fields(
        r,
        "publisher product version edition tutor_revision access source revision reviewed_at review terms vectors lesson",
    )?;
    let product = txt(&r["product"]);
    let paid = r["access"] == "licensed";
    require(
        token(product)
            && product.len() <= 72
            && token(txt(&r["publisher"]))
            && r["publisher"] != "host"
            && token(txt(&r["revision"]))
            && token(txt(&r["source"]))
            && trust::is_hash(txt(&r["review"]))
            && crate::registry::valid_time(txt(&r["reviewed_at"]))
            && txt(&r["reviewed_at"]) <= now().as_str()
            && (paid || r["access"] == "free")
            && (product != "replay-test-pack" || paid)
            && (product != "market-replay" || !paid)
            && r["version"].is_string()
            && graph::valid_range(&r["version"])
            && ["edition", "tutor_revision"]
                .iter()
                .all(|k| r[k].as_u64().is_some_and(|n| n > 0))
            && ["terms", "lesson"].iter().all(|k| {
                r[k].as_str()
                    .is_some_and(|t| !t.trim().is_empty() && t.len() <= 32768)
            }),
        "INVALID_RECIPE",
    )?;
    let v = &r["vectors"];
    fields(v, "schema cases freeIds lineage")?;
    require(
        v["schema"] == VECTORS
            && v["cases"]
                .as_array()
                .is_some_and(|a| !a.is_empty() && a.len() <= 100),
        "INVALID_VECTORS",
    )?;
    let mut ids = Set::new();
    for case in rows(&v["cases"])? {
        fields(case, "id cutoff rule reports displayCents expected")?;
        fields(
            &case["rule"],
            "source event measure comparison target version",
        )?;
        for x in rows(&case["reports"])? {
            fields(x, "id source event measure status value published received")?;
        }
        require(ids.insert(id(&case["id"])?), "DUPLICATE")?;
        if !paid {
            require(case.get("expected").is_none(), "ANSWER_KEY")?;
        } else {
            fields(&case["expected"], "verdict visibleIds reason reviewer")?;
        }
    }
    if paid {
        compat::validate_suite(v)?;
    }
    if let Some(free) = v.get("freeIds") {
        unique(free)?;
        for i in rows(free)? {
            require(ids.contains(id(i)?), "INVALID_SUITE")?;
        }
    }
    if let Some(l) = v.get("lineage") {
        id(l)?;
    }
    let result = compat::evaluate(v)?;
    require(result.to_string().len() < MAX, "TOO_LARGE")?;
    let mut files = vec![];
    for (key, role) in [
        ("lesson", "instructions"),
        ("terms", "terms"),
        ("vectors", "data"),
    ] {
        let data = r[key].to_string();
        files.push(json!({"name":format!("{key}.json"),"size":data.len(),"sha256":hash(data.as_bytes()),"media_type":"application/json","role":role,"rights":"local"}));
    }
    let (input, expected) = check_vector();
    let mut m = json!({"schema":"bc.component/1","id":product,"publisher":r["publisher"],"version":r["version"],"kind":"teaching","name":product,"purpose":"Offline fictional replay","excludes":["execution","network","redistribution"],"support":"local author","core":core,"required_features":[],
 "provenance":{"source":r["source"],"revision":r["revision"],"author":r["publisher"],"tree_hash":digest(&json!(files)),"review":r["review"],"produced_at":r["reviewed_at"]},
 "license":{"expression":"LicenseRef-Local","terms_hash":digest(&r["terms"])},
 "rights":{"id":"local","use":"offline-rehearsal","attribution":r["publisher"],"expiry":"owner-revocable","redaction":"private","transfer":false,"access":r["access"]},
 "files":files,"artifacts":[],"dependencies":[],"conflicts":[],"permissions":[{"action":"read","resource":"vectors"}],
 "limits":{"input_bytes":MAX,"output_bytes":1048576,"state_bytes":0,"wall_ms":5000,"memory_mib":256,"max_calls_per_event":1,"external_cost_micros":0},
 "checks":[{"id":"empty","input":digest(&input),"expected":digest(&expected)}],
 "annotations":{"bc.lesson":{"schema":FORMAT,"product":product,"edition":r["edition"],"tutor_revision":r["tutor_revision"],"target":TARGET}}});
    m["capabilities"] = json!([{"name":"replay","type":"decision","version":"1.0.0","inputs":[port(VECTORS,"cases")],"outputs":[port("ss.replay.results/1","results inputs traces")],"config":port(FORMAT,"manifest content"),"deterministic":true,"replay":"pure","reasons":["case-id","rule","cutoff","display","report","inconsistent-record","conflicting-finals","agreed-final","no-final"]}]);
    Ok(m)
}
pub fn write(r: &V) -> R {
    write_as(r, CORE)
}
/// The file a given writer version produced for this recipe.
fn write_as(r: &V, core: &str) -> R {
    let doc = json!({"schema":FORMAT,"manifest":manifest(r, core)?,"content":r});
    require(doc.to_string().len() < MAX, "TOO_LARGE")?;
    Ok(doc)
}
fn load(path: &Path) -> R<(V, String)> {
    let bytes = trust::read(
        path.parent().ok_or("BINDING_REQUIRED")?,
        path.file_name()
            .and_then(|s| s.to_str())
            .ok_or("INVALID_ID")?,
        MAX as u64,
    )?;
    let doc = crate::compat::wire::parse_exact(&bytes, false)?;
    let m = &doc["manifest"];
    let writer = txt(&m["core"]);
    require(
        doc["schema"] == FORMAT
            && m["schema"] == "bc.component/1"
            && readable(writer)
            && m["capabilities"][0]["version"] == "1.0.0",
        "UNSUPPORTED_VERSION",
    )?;
    require(
        doc == write_as(&doc["content"], writer)? && format!("{doc}\n").as_bytes() == bytes,
        "INTEGRITY",
    )?;
    Ok((doc, hash(&bytes)))
}
pub fn inspect(path: &Path) -> R {
    let (doc, h) = load(path)?;
    let m = &doc["manifest"];
    Ok(
        json!({"manifest":m,"manifest_hash":digest(m),"download":h,"reference":format!("lesson-{h}"),"slot":format!("lesson-{}",txt(&m["id"])),"authority":"unverified"}),
    )
}
struct Lesson {
    doc: V,
    download: String,
    slot: String,
    lock: String,
    granted: bool,
}
impl Lesson {
    fn open(s: &V, reference: &str) -> R<Self> {
        let file = env::var_os("BOTCORE_LESSON_FILE").ok_or("BINDING_REQUIRED")?;
        let (doc, h) = load(Path::new(&file))?;
        require(reference == format!("lesson-{h}"), "INTEGRITY")?;
        let m = &doc["manifest"];
        let slot = format!("lesson-{}", txt(&m["id"]));
        // The lock names the writer the file records, not the reading host, so the
        // same file keeps the same lock on a successor host and after a rollback.
        let lock = digest(&json!([FORMAT, TARGET, m["core"], s["id"], digest(m), h]));
        require(
            env::var("BOTCORE_LESSON_PIN").ok().as_deref() == Some(&h),
            "TRUST_REQUIRED",
        )?;
        let grant = format!("{}:{}", txt(&s["id"]), h);
        let granted = env::var("BOTCORE_LESSON_ALLOW").ok().as_ref() == Some(&grant)
            && (m["rights"]["access"] == "free"
                || env::var("BOTCORE_LESSON_ENTITLED").ok().as_ref() == Some(&grant));
        Ok(Self {
            doc,
            download: h,
            slot,
            lock,
            granted,
        })
    }
    fn test(&self) -> R {
        let (input, expect) = check_vector();
        require(
            compat::evaluate(&input)?["results"] == expect,
            "CHECK_FAILED",
        )?;
        let results = compat::evaluate(&self.doc["content"]["vectors"])?;
        Ok(
            json!({"host":host_hash()?,"target":TARGET,"manifest":digest(&self.doc["manifest"]),"download":self.download,"fixture":digest(&input),"results":digest(&results["results"]),"trust":"local-pin"}),
        )
    }
}
fn is_slot(v: &V) -> bool {
    txt(v).starts_with("lesson-")
}
pub(super) fn handles(a: &V) -> bool {
    [
        &a["source"],
        &a["slot"],
        &a["component"],
        &a["draft"]["component"],
    ]
    .iter()
    .any(|v| is_slot(v))
}
pub(super) fn handle(op: &str, a: &V, s: &mut V) -> R {
    let slot = txt(&a["slot"]);
    let old = s["lessons"]["active"][slot].clone();
    let prior = &s["lessons"]["history"][txt(&a["prior"])];
    let reference = match op {
        "component.inspect" => &a["source"],
        "component.resolve" => &a["draft"]["component"],
        "component.upgrade" => &a["replacement"],
        "component.pin" => &old["ref"],
        "component.rollback" => &prior["ref"],
        _ => &a["component"],
    };
    if matches!(
        op,
        "component.upgrade" | "component.rollback" | "component.remove"
    ) {
        let key = id(&a["snapshot"])?;
        require(s["snapshots"][key]["snapshot"] == key, "SNAPSHOT_REQUIRED")?;
    }
    if is_slot(&a["slot"]) || op == "component.test" {
        require(
            matches!(txt(&s["state"]), "Stopped" | "Paused") && s["offline"] != true,
            "BOUNDARY_REQUIRED",
        )?;
    }
    if matches!(op, "component.disable" | "component.remove") {
        require(old.is_object(), "UNKNOWN_COMPONENT")?;
        if op == "component.disable" {
            s["lessons"]["active"][slot]["enabled"] = json!(false);
        } else {
            s["lessons"]["active"][slot] = V::Null;
        }
        let rev = bump(s)?;
        return Ok(json!({"revision":rev,"retained":["history"],"blocked":[slot]}));
    }
    let lesson = Lesson::open(s, id(reference)?)?;
    let m = &lesson.doc["manifest"];
    let h = digest(m);
    let lock = &lesson.lock;
    let granted = lesson.granted;
    if op == "component.inspect" {
        return Ok(
            json!({"manifest":m,"digest":h,"trust":"local-pin","needs":if granted{json!([])}else{json!(["PERMISSION_REQUIRED"])},"availability":granted,"isolation":"inert data only","lesson":if granted{json!({"text":lesson.doc["content"]["lesson"]})}else{json!({})}}),
        );
    }
    if matches!(op, "component.test" | "component.verify") {
        require(a["target"] == TARGET, "UNSUPPORTED_TARGET")?;
    }
    if op == "component.verify" {
        return Ok(
            json!({"origin":"local","integrity":"verified","compatibility":"compatible","permission":if granted{"granted"}else{"withheld"},"availability":granted,"manifest_hash":h,"findings":[],"revocation":"offline owner pin only","policy":"explicit-local"}),
        );
    }
    require(granted, "FORBIDDEN")?;
    if op == "component.resolve" {
        require(
            a["available"] == json!([reference]) && a["draft"] == json!({"component":reference}),
            "UNSUPPORTED_GRAPH",
        )?;
        return Ok(
            json!({"lock":lock,"conflicts":[],"changes":[{"slot":lesson.slot,"manifest":h}],"permissions":m["permissions"],"limits":m["limits"],"rollback":"retain old file and snapshot","inline":[]}),
        );
    }
    let proof = lesson.test()?;
    if op == "component.test" {
        require(a["suite"] == SUITE, "PROFILE_UNAVAILABLE")?;
        s["lessons"]["tested"][&h] = json!(digest(&proof));
        return Ok(
            json!({"report":digest(&proof),"failures":[],"signature":proof,"passed":1,"status":"passed"}),
        );
    }
    require(
        slot == lesson.slot && a["slot"].is_string(),
        "PROTECTED_SLOT",
    )?;
    require(
        s["lessons"]["tested"][&h] == digest(&proof),
        "TEST_REQUIRED",
    )?;
    let identity = digest(&json!([m["publisher"], m["id"], m["version"]]));
    require(
        s["lessons"]["identities"]
            .get(&identity)
            .is_none_or(|v| v == &h),
        "IDENTITY_CONFLICT",
    )?;
    if op != "component.rollback" {
        require(a["lock"] == *lock, "LOCK_MISMATCH")?;
    }
    let mut pin = V::Null;
    match op {
        "component.pin" => {
            require(
                old["enabled"] == true && a["digest"] == h && a["version"] == m["version"],
                "INTEGRITY",
            )?;
            pin = json!(h);
        }
        "component.add" => require(old.is_null(), "IDENTITY_CONFLICT")?,
        "component.upgrade" => require(
            old.is_object()
                && old["publisher"] == m["publisher"]
                && old["edition"] == lesson.doc["content"]["edition"]
                && old["access"] == m["rights"]["access"]
                && graph::version(txt(&old["version"])) < graph::version(txt(&m["version"]))
                && old["pin"].is_null(),
            "PIN_CONFLICT",
        )?,
        "component.rollback" => {
            require(
                old.is_object()
                    && prior["slot"] == slot
                    && old["edition"] == prior["edition"]
                    && old["access"] == prior["access"]
                    && graph::version(txt(&old["version"]))
                        > graph::version(txt(&prior["version"]))
                    && old["pin"].is_null()
                    && prior["lock"] == *lock
                    && prior["manifest"] == h
                    && old["publisher"] == m["publisher"],
                "INTEGRITY",
            )?;
            pin = prior["pin"].clone();
        }
        _ => return Err("UNKNOWN_OPERATION".into()),
    }
    let entry = json!({"slot":slot,"lock":lock,"manifest":h,"ref":reference,"enabled":true,"version":m["version"],"edition":lesson.doc["content"]["edition"],"access":m["rights"]["access"],"publisher":m["publisher"],"pin":pin});
    let revision = bump(s)?;
    s["lessons"]["identities"][identity] = json!(h);
    s["lessons"]["active"][slot] = entry.clone();
    s["lessons"]["history"][&revision] = entry;
    if op == "component.pin" {
        return Ok(json!({"revision":revision,"lock":lock}));
    }
    Ok(
        json!({"revision":revision,"slot":slot,"lock":lock,"migration":"stateless","state":"history-retained"}),
    )
}
pub(crate) fn read(s: &V, selector: &V, comparison: bool) -> R {
    let slot = id(&selector["lesson"])?;
    fields(selector, "lesson case")?;
    let binding = &s["lessons"]["active"][slot];
    require(binding["enabled"] == true, "BINDING_REQUIRED")?;
    let lesson = Lesson::open(s, id(&binding["ref"])?)?;
    let m = &lesson.doc["manifest"];
    require(
        lesson.granted
            && slot == lesson.slot
            && binding["lock"] == lesson.lock
            && binding["manifest"] == digest(m)
            && s["lessons"]["tested"][digest(m)] == digest(&lesson.test()?),
        "FORBIDDEN",
    )?;
    let mut vectors = lesson.doc["content"]["vectors"].clone();
    if comparison {
        require(
            m["rights"]["access"] == "licensed" && selector.get("case").is_none(),
            "FORBIDDEN",
        )?;
        vectors["lineage"] = json!(format!("{}-{}", slot, lesson.doc["content"]["edition"]));
    } else {
        let cases = vectors["cases"].as_array_mut().ok_or("INVALID_VECTORS")?;
        if let Some(choice) = selector.get("case") {
            id(choice)?;
            cases.retain(|c| c["id"] == *choice);
            require(cases.len() == 1, "UNKNOWN_CASE")?;
        }
        for case in cases {
            case.as_object_mut()
                .ok_or("INVALID_VECTORS")?
                .remove("expected");
        }
    }
    Ok(vectors)
}
