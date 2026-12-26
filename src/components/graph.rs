//! Closed, offline resolver. The graph validates before the lock can be selected.
use super::*;
use trust::Checked;
type Index<'a> = Map<String, Vec<&'a Checked>>;
type Pick<'a> = Map<String, &'a Checked>;

pub(super) fn version(s: &str) -> Option<[u64; 3]> {
    let mut v = [0; 3];
    let mut parts = s.split('.');
    for i in &mut v {
        let p = parts.next()?;
        *i = p.parse().ok()?;
        if i.to_string() != p {
            return None;
        }
    }
    parts.next().is_none().then_some(v)
}
pub(super) fn valid_range(spec: &V) -> bool {
    if let Some(exact) = spec.as_str() {
        return version(exact).is_some();
    }
    if let (Some(min), Some(max)) = (version(txt(&spec["min"])), version(txt(&spec["max"]))) {
        return min < max && spec.as_object().is_some_and(|a| a.len() == 2);
    }
    false
}
pub(super) fn satisfies(v: &str, spec: &V) -> bool {
    if spec.is_string() {
        return spec == v;
    }
    if let (Some(x), Some(min), Some(max)) = (
        version(v),
        version(txt(&spec["min"])),
        version(txt(&spec["max"])),
    ) {
        return spec.as_object().is_some_and(|a| a.len() == 2) && min <= x && x < max;
    }
    false
}
fn identity(v: &V) -> String {
    format!("{}/{}", txt(&v["publisher"]), txt(&v["id"]))
}
fn matches(m: &V, dep: &V) -> bool {
    satisfies(txt(&m["version"]), &dep["range"])
        && m["capabilities"].as_array().is_some_and(|caps| {
            caps.iter().any(|c| {
                c["name"] == dep["capability"]
                    && satisfies(txt(&c["version"]), &dep["capability_range"])
            })
        })
}
fn topological(mut deps: Map<String, Set<String>>) -> R<Vec<String>> {
    let mut order = vec![];
    while !deps.is_empty() {
        let k = deps
            .iter()
            .find(|(_, parents)| parents.is_empty())
            .map(|(k, _)| k.clone())
            .ok_or("GRAPH_CYCLE")?;
        deps.remove(&k);
        for p in deps.values_mut() {
            p.remove(&k);
        }
        order.push(k);
    }
    Ok(order)
}
fn compatible(pick: &Pick<'_>) -> R<Set<String>> {
    let mut required = Set::new();
    let mut graph = Map::new();
    for (k, item) in pick {
        let m = &item.manifest;
        let mut parents = Set::new();
        for dep in rows(&m["dependencies"])? {
            let name = identity(dep);
            if let Some(found) = pick.get(&name) {
                require(matches(&found.manifest, dep), "INCOMPATIBLE_DEPENDENCY")?;
                if dep["optional"] == false {
                    parents.insert(name);
                }
            } else if dep["optional"] == false {
                required.insert(name);
            }
        }
        for ban in rows(&m["conflicts"])? {
            if let Some(found) = pick.get(&identity(ban)) {
                require(
                    !satisfies(txt(&found.manifest["version"]), &ban["range"]),
                    "VERSION_CONFLICT",
                )?;
            }
        }
        graph.insert(k.clone(), parents);
    }
    topological(graph)?;
    Ok(required)
}
fn search<'a>(
    c: &Index<'a>,
    pick: Pick<'a>,
    wanted: &Set<String>,
    budget: &mut u32,
) -> R<Pick<'a>> {
    *budget = budget.checked_sub(1).ok_or("QUOTA")?;
    let extra = compatible(&pick)?;
    let Some(next) = wanted
        .union(&extra)
        .find(|k| !pick.contains_key(k.as_str()))
    else {
        return Ok(pick);
    };
    let mut e = "UNSATISFIABLE".to_string();
    for item in c.get(next).ok_or("MISSING_DEPENDENCY")? {
        let mut p = pick.clone();
        p.insert(next.clone(), item);
        match search(c, p, wanted, budget) {
            Ok(found) => return Ok(found),
            Err(err) => {
                if err == "QUOTA" {
                    return Err(err);
                }
                e = err;
            }
        }
    }
    Err(e)
}
fn graph(pick: &Pick<'_>, draft: &V) -> R {
    let mut ports = Map::new();
    let mut nodes = Map::new();
    let mut deps = Map::new();
    let mut edges = Map::new();
    let mut bound = Set::new();
    let mut fanout = Map::new();
    for n in rows(&draft["nodes"])? {
        fields(n, "id component capability config enabled")?;
        let key = id(&n["id"])?;
        require(
            n["enabled"] == true && n["config"] == json!({}) && !nodes.contains_key(key),
            "INVALID_NODE",
        )?;
        let (inputs, outputs) = match txt(&n["component"]) {
            "host/pair" if n["capability"] == "pair" => {
                (json!([]), caps("1.0.0")[0]["inputs"].clone())
            }
            "host/review" if n["capability"] == "review" => {
                (caps("1.0.0")[0]["outputs"].clone(), json!([]))
            }
            "host/digest" if n["capability"] == "digest" => {
                (caps("1.0.0")[0]["outputs"].clone(), json!([]))
            }
            name => {
                let item = pick.get(name).ok_or("MISSING_PROVIDER")?;
                let cap = rows(&item.manifest["capabilities"])?
                    .iter()
                    .find(|v| v["name"] == n["capability"])
                    .ok_or("MISSING_CAPABILITY")?;
                (cap["inputs"].clone(), cap["outputs"].clone())
            }
        };
        ports.insert(key, (inputs, outputs));
        deps.insert(key.to_string(), Set::new());
        let mut node = n.clone();
        node["config_hash"] = json!(digest(&n["config"]));
        node["state_schema"] = V::Null;
        nodes.insert(key, node);
    }
    for e in rows(&draft["edges"])? {
        fields(e, "from output to input required")?;
        let (f, t, o, i) = (
            id(&e["from"])?,
            id(&e["to"])?,
            id(&e["output"])?,
            id(&e["input"])?,
        );
        let output = rows(&ports.get(f).ok_or("DANGLING_OUTPUT")?.1)?
            .iter()
            .find(|p| p["name"] == o)
            .ok_or("DANGLING_OUTPUT")?;
        let input = rows(&ports.get(t).ok_or("DANGLING_INPUT")?.0)?
            .iter()
            .find(|p| p["name"] == i)
            .ok_or("DANGLING_INPUT")?;
        require(e["required"] == true && output == input, "PORT_MISMATCH")?;
        require(bound.insert((t, i)), "MULTIPLE_PROVIDERS")?;
        let count = fanout.entry((f, o)).or_insert(0);
        *count += 1;
        require(*count <= 8, "FANOUT")?;
        deps.get_mut(t).unwrap().insert(f.to_string());
        edges.insert((f, o, t, i), e);
    }
    for (n, (ins, _)) in &ports {
        for input in rows(ins)? {
            require(bound.contains(&(*n, id(&input["name"])?)), "DANGLING_INPUT")?
        }
    }
    let order = topological(deps)?;
    Ok(
        json!({"nodes":nodes.values().collect::<Vec<_>>(),"edges":edges.values().collect::<Vec<_>>(),"order":order}),
    )
}
pub(super) fn default_graph(m: &V, digest_sink: bool) -> V {
    let mut g = json!({"nodes":[
 {"id":"source","component":"host/pair","capability":"pair","enabled":true,"config":{}},
 {"id":"monitor","component":identity(m),"capability":m["capabilities"][0]["name"],"enabled":true,"config":{}},
 {"id":"queue","component":"host/review","capability":"review","enabled":true,"config":{}}],
 "edges":[{"from":"source","output":"pair","to":"monitor","input":"pair","required":true},{"from":"monitor","output":"proposal","to":"queue","input":"proposal","required":true}]});
    if digest_sink {
        g["nodes"].as_array_mut().unwrap().push(json!({"id":"digest","component":"host/digest","capability":"digest","enabled":true,"config":{}}));
        g["edges"].as_array_mut().unwrap().push(json!({"from":"monitor","output":"proposal","to":"digest","input":"proposal","required":true}));
    }
    g
}
pub(super) fn resolve(candidates: &[Checked], s: &V, draft: &V) -> R {
    require(!candidates.is_empty(), "MISSING_COMPONENT")?;
    fields(draft, "graph component digest_sink replace_pin")?;
    require(
        draft.get("digest_sink").is_none_or(V::is_boolean)
            && draft
                .get("replace_pin")
                .is_none_or(|x| x.is_null() || trust::is_hash(txt(x))),
        "INVALID_DRAFT",
    )?;
    let mut seen = Map::new();
    let mut index: Index = Map::new();
    let mut wanted = Set::new();
    let mut omitted = vec![];
    for c in candidates {
        let m = &c.manifest;
        let k = identity(m);
        let v = txt(&m["version"]);
        if let Some(old) = seen.insert((k.clone(), v), &c.manifest_hash) {
            require(old == &c.manifest_hash, "IDENTITY_CONFLICT")?;
        }
        let pinned = &s["components"]["pins"][&k];
        if draft["component"].is_string()
            && c.alias != draft["component"]
            && candidates
                .iter()
                .any(|x| x.alias == draft["component"] && identity(&x.manifest) == k)
        {
            continue;
        }
        if !pinned.is_null() && pinned != &c.manifest_hash && draft["replace_pin"] != *pinned {
            continue;
        }
        index.entry(k).or_default().push(c);
    }
    for list in index.values_mut() {
        list.sort_by_key(|item| {
            (
                std::cmp::Reverse(version(txt(&item.manifest["version"]))),
                item.attestation_hash.clone(),
                item.policy.clone(),
            )
        })
    }
    let mut graph_input = if let Some(g) = draft.get("graph") {
        fields(g, "nodes edges")?;
        g.clone()
    } else {
        let selected = if let Some(a) = draft.get("component") {
            candidates
                .iter()
                .find(|c| c.alias == *a)
                .ok_or("MISSING_COMPONENT")?
        } else {
            let mut roots = Set::new();
            let mut referenced = Set::new();
            for candidate in candidates {
                let k = identity(&candidate.manifest);
                roots.insert(k.clone());
                for dep in rows(&candidate.manifest["dependencies"])? {
                    let other = identity(dep);
                    if other != k {
                        referenced.insert(other);
                    }
                }
            }
            roots.retain(|name| !referenced.contains(name));
            require(roots.len() == 1, "SELECT_COMPONENT")?;
            candidates
                .iter()
                .find(|item| roots.contains(&identity(&item.manifest)))
                .ok_or("MISSING_COMPONENT")?
        };
        default_graph(&selected.manifest, draft["digest_sink"] != false)
    };
    for n in rows(&graph_input["nodes"])? {
        let name = txt(&n["component"]);
        if !name.starts_with("host/") {
            wanted.insert(name.to_string());
        }
    }
    require(!wanted.is_empty(), "MISSING_COMPONENT")?;
    let pick = search(&index, Map::new(), &wanted, &mut 4096)?;
    if draft.get("graph").is_none() {
        let name = txt(&graph_input["nodes"][1]["component"]);
        let selected = pick.get(name).ok_or("MISSING_COMPONENT")?;
        graph_input = default_graph(&selected.manifest, draft["digest_sink"] != false);
    }
    let graph = graph(&pick, &graph_input)?;
    let mut entries = vec![];
    for (k, item) in &pick {
        let m = &item.manifest;
        let mut deps = vec![];
        for d in rows(&m["dependencies"])? {
            let name = identity(d);
            if let Some(x) = pick.get(&name) {
                deps.push(json!({"identity":name,"version":x.manifest["version"]}));
            } else {
                omitted.push(json!({"parent":k,"dependency":name,"reason":"optional-absent"}))
            }
        }
        entries.push(json!({"publisher":m["publisher"],"id":m["id"],"version":m["version"],"manifest_hash":item.manifest_hash,"source_hash":m["provenance"]["tree_hash"],"artifact":m["artifacts"][0]["sha256"],"capabilities":m["capabilities"],"protocol":m["protocol"],"dependencies":deps,"rights":m["rights"],"attestation":item.attestation_hash,"policy":item.policy}));
    }
    let rev = s["rev"]
        .as_u64()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("QUOTA")?;
    let lock = json!({"schema":"bc.lock/1","core":env!("CARGO_PKG_VERSION"),"contract":"1.0.0","core_hash":host_hash()?,"target":TARGET,
 "features":{"kit":cfg!(feature="kit"),"mcp":cfg!(feature="mcp"),"http":cfg!(feature="http"),"postgres":cfg!(feature="postgres")},
 "revision":format!("R{rev}"),"graph":graph,"entries":entries,"disabled":omitted,"catalog":digest(&catalog())});
    let h = digest(&lock);
    let limits = if pick.len() == 1 {
        pick.values().next().unwrap().manifest["limits"].clone()
    } else {
        catalog()["limits"].clone()
    };
    Ok(
        json!({"lock":h,"conflicts":[],"changes":[{"from":s["components"]["active"]["lock"],"to":h}],"permissions":permissions(),"limits":limits,"rollback":"Reverify previous selection and preserve receipts.","inline":[{"ref":h,"schema":"bc.lock/1","digest":h,"value":lock}]}),
    )
}
