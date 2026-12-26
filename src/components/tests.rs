use super::*;

fn candidate(version: &str, name: &str) -> trust::Checked {
    let m = json!({"id":name,"publisher":"pier","version":version,"capabilities":caps(version),"dependencies":[],"conflicts":[]});
    trust::Checked {
        manifest_hash: digest(&m),
        manifest: m,
        policy: "test".into(),
        attestation_hash: "test".into(),
        binary: vec![],
        native: false,
        alias: format!("{name}-{version}"),
    }
}
fn needs(name: &str) -> V {
    json!({"publisher":"pier","id":name,"range":{"min":"1.0.0","max":"2.0.0"},"capability":"source-change","capability_range":"1.0.0","optional":false})
}
#[test]
fn explicit_successors_only_and_ties_are_ambiguous() {
    let first = fixture_revision("R2");
    let mut next = fixture_revision("R3");
    next["supersedes"] = json!("R2");
    let later = "2026-01-01T00:08:00.000000Z";
    next["eligible_at"] = json!(later);
    next["received_at"] = json!(later);
    next["published_at"] = json!(TIME);
    let history = json!([next, first]);
    assert_eq!(
        select_revision(&history, "F7", TIME).unwrap()["revision_id"],
        "R2"
    );
    assert_eq!(
        select_revision(&history, "F7", later).unwrap()["revision_id"],
        "R3"
    );
    let mut second = fixture_revision("R4");
    second["supersedes"] = json!("R2");
    let disputed = select_revision(&json!([next, second, first]), "F7", later).unwrap();
    assert_eq!(disputed["status"], "ambiguous");
    assert_eq!(disputed["competing_evidence"], json!(["ev-R3", "ev-R4"]));
    next["supersedes"] = json!("R3");
    assert_eq!(
        select_revision(&json!([next]), "F7", later).unwrap_err(),
        "REVISION_CYCLE"
    );
}
#[test]
fn solver_backtracks_and_never_implicitly_adds_an_optional_provider() {
    let mut high = candidate("1.1.0", "source-watch");
    high.manifest["dependencies"] = json!([needs("missing")]);
    let mut low = candidate("1.0.0", "source-watch");
    let mut optional = needs("optional");
    optional["optional"] = json!(true);
    low.manifest["dependencies"] = json!([optional]);
    let result = graph::resolve(
        &[high, low, candidate("1.0.0", "optional")],
        &json!({"rev":1}),
        &json!({}),
    )
    .unwrap();
    let lock = &result["inline"][0]["value"];
    assert_eq!(lock["entries"][0]["version"], "1.0.0");
    assert_eq!(lock["entries"].as_array().unwrap().len(), 1);
    assert_eq!(lock["disabled"][0]["reason"], "optional-absent");
    assert_eq!(result["lock"], digest(lock));
}
#[test]
fn rejects_cycles_conflicts_unsafe_ports_and_duplicate_bindings() {
    let mut x = candidate("1.0.0", "source-watch");
    x.manifest["dependencies"] = json!([needs("source-watch")]);
    let solve = |x, d| graph::resolve(&[x], &json!({"rev":1}), &d).unwrap_err();
    assert_eq!(solve(x, json!({})), "GRAPH_CYCLE");
    let x = candidate("1.0.0", "source-watch");
    let mut y = candidate("1.0.0", "source-watch");
    y.manifest_hash = "collision".into();
    assert_eq!(
        graph::resolve(&[x, y], &json!({}), &json!({})).unwrap_err(),
        "IDENTITY_CONFLICT"
    );
    let mut y = candidate("1.0.0", "source-watch");
    y.manifest["capabilities"][0]["inputs"][0]["unit"] = json!("F");
    assert_eq!(solve(y, json!({})), "PORT_MISMATCH");
    let x = candidate("1.0.0", "source-watch");
    let mut g = graph::default_graph(&x.manifest, false);
    let e = g["edges"][0].clone();
    g["edges"].as_array_mut().unwrap().push(e);
    assert_eq!(solve(x, json!({"graph":g})), "MULTIPLE_PROVIDERS");
}
#[test]
fn eligibility_is_inclusive_and_foreign_links_never_reach_a_module() {
    let f = fixtures();
    for row in f.as_array().unwrap() {
        let d = pair(row);
        if row["id"] == "RS08" {
            assert_eq!(dossier(&d, TIME).unwrap_err(), "UNSCOPED_COMPARISON");
            continue;
        }
        dossier(&d, TIME).unwrap();
        assert!(dossier(&d, "2026-01-01T00:05:59.999999Z").is_err());
        assert!(matches!(txt(&row["status"]), "STABLE" | "WAIT" | "REVIEW"));
        assert!(token(txt(&row["reason"])));
    }
}
#[cfg(all(feature = "kit", target_os = "linux"))]
mod integration {
    mod cli {
        include!("cli.rs");
    }
    use super::*;
    use ed25519_dalek::SigningKey;
    use std::{
        io::{Read, Write},
        os::unix::fs::OpenOptionsExt,
        path::PathBuf,
    };
    struct Workspace(PathBuf);
    impl Drop for Workspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }
    fn bins() -> PathBuf {
        PathBuf::from(
            std::env::var_os("BC_MODULE_FIXTURES")
                .expect("Set path to reviewed Rust test binaries"),
        )
    }
    fn files(alias: &str) -> Map<&'static str, (&'static str, Vec<u8>)> {
        let bytes = fs::read(bins().join(alias)).unwrap();
        let pins = std::env::var("BC_MODULE_HASHES").expect("Explicit digest pins required");
        let pin = format!("{alias}={}", hash(&bytes));
        assert!(pins.split(',').any(|s| s == pin), "No approval for {pin}");
        let source = if alias.starts_with('v') {
            include_bytes!("external/main.rs").as_slice()
        } else {
            include_bytes!("external/fault.rs").as_slice()
        };
        Map::from([
 ("source-watch",("executable",bytes)),
 ("main.rs",("source",source.to_vec())),
 ("author.rs",("source",include_bytes!("author.rs").to_vec())),
 ("dependencies",("dependencies",fs::read(bins().join("dependencies")).unwrap())),
 ("toolchain",("toolchain",fs::read(bins().join("toolchain")).unwrap())),
 ("build",("build",json!({"edition":"2024","rustc":"1.91.1","profile":alias,"serde_json":"1.0.145"}).to_string().into_bytes())),
 ("terms",("license",b"Local synthetic test only. No grant of distribution rights.".to_vec()))
 ])
    }
    fn save(path: &Path, v: &V) {
        fs::write(path, v.to_string()).unwrap()
    }
    fn package(root: &Path, alias: &str, s: &mut V) -> V {
        let mut src = files(alias);
        let dir = root.join("files").join(alias);
        fs::create_dir(&dir).unwrap();
        let tree_hash = digest(&json!(
            src.iter()
                .filter(|(_, v)| v.0 == "source")
                .map(|(n, (_, b))| json!({"name":n,"size":b.len(),"sha256":hash(b)}))
                .collect::<Vec<_>>()
        ));
        let version = if alias == "v11" { "1.1.0" } else { "1.0.0" };
        let entry = hash(&src["source-watch"].1);
        let deps = hash(&src["dependencies"].1);
        let compiler = hash(&src["toolchain"].1);
        let build = hash(&src["build"].1);
        let evidence = json!({"scope":"local synthetic test only. Owner-supplied test pins. Not release review.","language":"Rust","foreign":0,"native_algorithms":0,"entry":entry,"target":TARGET,"tree_hash":tree_hash,"dependencies":deps,"toolchain":compiler,"build":build});
        src.insert("audit", ("audit", evidence.to_string().into_bytes()));
        let audit = hash(&src["audit"].1);
        let mut inventory = vec![];
        for (name, (role, b)) in &src {
            let media = match *role {
                "source" => "text/rust",
                "executable" => "application/octet-stream",
                _ => "text/plain",
            };
            fs::write(dir.join(name), b).unwrap();
            inventory.push(json!({"name":name,"role":role,"sha256":hash(b),"size":b.len(),"media_type":media,"rights":"local-review"}));
        }
        let m = json!({"schema":"bc.component/1","publisher":"pier-research","id":"source-watch","version":version,
 "kind":"process","name":"Source watch","purpose":"Monitor the named authority in fictional dossiers.","excludes":["trading","network","publishing"],"support":"local",
 "core":{"min":"1.0.0","max":"2.0.0"},"protocol":1,"required_features":[],
 "provenance":{"source":"local","revision":alias,"author":"pier-research","tree_hash":tree_hash,"produced_at":now(),"build":build,"audit":audit},
 "license":{"expression":"LicenseRef-LocalReview","terms_hash":hash(&src["terms"].1)},"rights":"local-review",
 "files":inventory,"artifacts":[{"target":TARGET,"entry":"source-watch","sha256":entry,"size":src["source-watch"].1.len(),"toolchain":compiler,"dependencies":deps}],
 "capabilities":caps(version),"dependencies":[],"conflicts":[],"permissions":permissions(),"limits":catalog()["limits"],"checks":checks(version)});
        save(&dir.join("manifest.json"), &m);
        let key = root.join("keys").join(alias);
        let mut seed = [0; 32];
        fs::File::open("/dev/urandom")
            .unwrap()
            .read_exact(&mut seed)
            .unwrap();
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&key)
            .unwrap()
            .write_all(&seed)
            .unwrap();
        let expiry = "2099-01-01T00:00:00.000000Z";
        let pin = json!({"tier":"local-test","publisher":m["publisher"],"purpose":PURPOSE,"manifest_hash":digest(&m),"expires":expiry,"audit":audit,"public_key":hex(&SigningKey::from_bytes(&seed).verifying_key().to_bytes()),"revoked":false});
        save(&root.join("trust").join(alias), &pin);
        crate::kit::handle(
            "author.sign",
            &json!({"manifest":alias,"audit":audit,"signing_alias":alias,"purpose":"component"}),
            s,
            root,
        )
        .unwrap();
        fs::remove_file(key).unwrap();
        let check = trust::check(root, alias, "P").unwrap();
        assert!(!check.native);
        let consent = json!({"project":"P","publisher":m["publisher"],"manifest_hash":digest(&m),"artifact":entry,"target":TARGET,"permissions":permissions(),"isolation":"trusted-same-user","acknowledges_disk_access":true,"revoked":false,"rights":"local-review","expires":expiry});
        save(&root.join("approvals").join(digest(&m)), &consent);
        m
    }
    #[test]
    #[ignore = "Requires locally reviewed, independently built Rust executables and owner pins"]
    fn process_endurance() {
        let root = Workspace(std::env::temp_dir().join(format!(
            "bc-endurance-{}-{}",
            std::process::id(),
            hash(now().as_bytes())
        )));
        let root = &root.0;
        fs::create_dir(root).unwrap();
        for d in ["keys", "files", "trust", "approvals"] {
            fs::create_dir(root.join(d)).unwrap()
        }
        let mut s = json!({"id":"P","rev":1,"seq":1,"actor":"owner"});
        let manifest = package(root, "v10", &mut s);
        let item = trust::check(root, "v10", "P").unwrap();
        let d = pair(&fixtures()[1]);
        let descriptors = || fs::read_dir("/proc/self/fd").unwrap().count();
        let initial = descriptors();
        let start = std::time::Instant::now();
        let mut times = Vec::new();
        for seq in 1..=1000 {
            let mark = std::time::Instant::now();
            let response = runner::evaluate(&item, &d, seq, TIME, root).unwrap();
            assert_eq!(response["proposal"]["reason"], "source-changed");
            times.push(mark.elapsed().as_micros() as u64);
        }
        let elapsed = start.elapsed();
        let last = descriptors();
        let mut sorted = times.clone();
        sorted.sort_unstable();
        println!(
            "{}",
            json!({"profile":"same-user Rust synthetic direct pipes, excludes approval and store","artifact":manifest["artifacts"][0]["sha256"],"elapsed_ms":elapsed.as_millis() as u64,"attempts":times.len(),"before_descriptors":initial,"after_descriptors":last,"p95_us":sorted[949],"p99_us":sorted[989],"max_us":sorted[999],"ordered_us":times})
        );
        assert_eq!(initial, last);
    }
    #[test]
    #[ignore = "Requires locally reviewed, independently built Rust executables and owner pins"]
    fn full() {
        let root = Workspace(std::env::temp_dir().join(format!(
            "bc-components-test-{}-{}",
            std::process::id(),
            hash(now().as_bytes())
        )));
        let root = &root.0;
        fs::create_dir(root).unwrap();
        for d in ["keys", "files", "trust", "approvals"] {
            fs::create_dir(root.join(d)).unwrap()
        }
        let mut s = json!({"id":"P","rev":1,"seq":1,"actor":"owner","draft":{"template":"two-events/1","target":10},"state":"Stopped","snapshots":{"closed":{"snapshot":"closed"}}});
        let call = |s: &mut V, op: &str, args: V| {
            handle(&format!("component.{op}"), &args, s, root).unwrap()
        };
        let mut manifests = Map::new();
        for alias in ["v10", "v11", "bad", "crash", "stall", "p9"] {
            let m = package(root, alias, &mut s);
            let assessment = call(&mut s, "inspect", json!({"source":alias}));
            assert_eq!(assessment["availability"], true);
            let checked = call(&mut s, "verify", json!({"component":alias,"target":TARGET}));
            assert_eq!(checked["permission"], "granted");
            let result = call(
                &mut s,
                "test",
                json!({"component":alias,"target":TARGET,"suite":"source-watch-v1"}),
            );
            let report = s["records"][id(&result["report"]).unwrap()].clone();
            println!(
                "{}",
                json!({"alias":alias,"entry":m["artifacts"][0]["sha256"],"result":result,"report":report})
            );
            if let Some(e) = match alias {
                "bad" => Some("BAD_FRAME"),
                "crash" => Some("ABNORMAL_EXIT"),
                "stall" => Some("DEADLINE"),
                "p9" => Some("INVALID_PROPOSAL"),
                _ => None,
            } {
                assert_eq!(result["failures"][0]["code"], e);
                assert_eq!(result["status"], "partial");
            } else {
                assert!(result["passed"].as_u64().unwrap() >= 10)
            }
            manifests.insert(alias, m);
        }
        let m = &manifests["v10"];
        let mut wrong = s.clone();
        wrong["draft"]["template"] = json!("watch/1");
        let mismatch = handle(
            "component.resolve",
            &json!({"draft":{"component":"v10"},"available":["v10"]}),
            &mut wrong,
            root,
        );
        println!(
            "{}",
            json!({"template":"watch/1","profile":"v10","resolved":mismatch})
        );
        assert_eq!(mismatch.unwrap_err(), "INCOMPATIBLE_TEMPLATE");
        let view = call(&mut wrong, "inspect", json!({"source":"v10"}));
        assert_eq!(view["availability"], false);
        assert_eq!(view["needs"], json!(["INCOMPATIBLE_TEMPLATE"]));
        let result = call(
            &mut wrong,
            "verify",
            json!({"component":"v10","target":TARGET}),
        );
        assert_eq!(result["compatibility"], "incompatible");
        assert_eq!(result["availability"], false);
        let pin = digest(m);
        let lock = call(
            &mut s,
            "resolve",
            json!({"draft":{"component":"v10"},"available":["v10","v11"]}),
        )["lock"]
            .clone();
        let prior = call(
            &mut s,
            "add",
            json!({"slot":"monitor","component":"v10","lock":lock}),
        )["revision"]
            .clone();
        call(
            &mut s,
            "pin",
            json!({"slot":"monitor","lock":lock,"version":"1.0.0","digest":pin}),
        );
        let f = fixtures();
        let submit_pair = |s: &mut V, i: usize, delivery: &str| {
            let mut d = pair(&f[i]);
            d["schema"] = json!("bc.paired-rules/1");
            d["cutoff"] = json!(TIME);
            s["state"] = json!("Running");
            let result = submit(
                &json!({"source":"rules","delivery":delivery,"record":d}),
                s,
                root,
            );
            s["state"] = json!("Stopped");
            result
        };
        let initial = submit_pair(&mut s, 1, "first").unwrap();
        assert_eq!(
            submit_pair(&mut s, 1, "first").unwrap()["disposition"],
            "duplicate"
        );
        assert_eq!(
            submit_pair(&mut s, 1, "again").unwrap()["sinks"],
            initial["sinks"]
        );
        assert_eq!(
            submit_pair(&mut s, 7, "foreign").unwrap_err(),
            "UNSCOPED_COMPARISON"
        );
        let rev = initial["sinks"]["review"].clone();
        let adoption=handle("review.record",&json!({"kind":"source-adoption","target":rev,"scope":"F7","basis":["ev-R3","M1"],"disposition":"accept"}),&mut s,root).unwrap();
        let next = submit_pair(&mut s, 6, "R4").unwrap();
        assert_eq!(next["proposal"]["status"], "STABLE");
        assert_eq!(
            s["records"][id(&initial["sinks"]["decision"]).unwrap()]["proposal"]["status"],
            "REVIEW"
        );
        assert_eq!(s["reviews"].as_object().unwrap().len(), 1);
        assert_eq!(s["components"]["digest"].as_object().unwrap().len(), 1);
        assert!(
            handle(
                "component.resolve",
                &json!({"draft":{"component":"v11"},"available":["v11"]}),
                &mut s,
                root
            )
            .is_err()
        );
        let replacement = call(
            &mut s,
            "resolve",
            json!({"draft":{"component":"v11","replace_pin":pin},"available":["v11"]}),
        )["lock"]
            .clone();
        let upgrade = call(
            &mut s,
            "upgrade",
            json!({"slot":"monitor","replacement":"v11","lock":replacement,"snapshot":"closed"}),
        );
        let manifest = root.join("files").join("v11").join("manifest.json");
        let mut bad = manifests["v11"].clone();
        bad["version"] = json!("2.0.0");
        bad["protocol"] = json!(2);
        save(&manifest, &bad);
        assert_eq!(
            handle(
                "component.verify",
                &json!({"component":"v11","target":TARGET}),
                &mut s,
                root
            )
            .unwrap_err(),
            "UNSUPPORTED_VERSION"
        );
        let mut bad = manifests["v11"].clone();
        bad["permissions"] = json!([{"action":"send","resource":"other"}]);
        save(&manifest, &bad);
        assert_eq!(
            handle(
                "component.verify",
                &json!({"component":"v11","target":TARGET}),
                &mut s,
                root
            )
            .unwrap_err(),
            "FORBIDDEN"
        );
        save(&manifest, &manifests["v11"]);
        let rollback = call(
            &mut s,
            "rollback",
            json!({"slot":"monitor","prior":prior,"snapshot":"closed"}),
        );
        assert_eq!(s["components"]["active"]["version"], "1.0.0");
        assert_eq!(s["components"]["digest"].as_object().unwrap().len(), 1);
        call(
            &mut s,
            "disable",
            json!({"slot":"digest","reason":"optional"}),
        );
        assert_eq!(
            submit_pair(&mut s, 4, "withdraw").unwrap()["proposal"]["reason"],
            "source-withdrawn"
        );
        assert_eq!(s["components"]["digest"].as_object().unwrap().len(), 1);
        assert_eq!(s["reviews"].as_object().unwrap().len(), 2);
        call(
            &mut s,
            "remove",
            json!({"slot":"monitor","snapshot":"closed"}),
        );
        assert!(s["components"]["active"].is_null());
        assert_eq!(s["draft"]["target"], 10);
        let lock = call(
            &mut s,
            "resolve",
            json!({"draft":{"component":"v10"},"available":["v10"]}),
        )["lock"]
            .clone();
        let reinstall = call(
            &mut s,
            "add",
            json!({"slot":"monitor","component":"v10","lock":lock}),
        );
        let path = root.join("trust").join("v10");
        let mut trust = parse(&fs::read(&path).unwrap()).unwrap();
        trust["revoked"] = json!(true);
        save(&path, &trust);
        assert_eq!(ready(&s, root).unwrap_err(), "TRUST_REQUIRED");
        assert_eq!(
            submit_pair(&mut s, 1, "revoked").unwrap_err(),
            "TRUST_REQUIRED"
        );
        println!(
            "{}",
            json!({"initial":initial,"adoption":adoption,"next":next,"upgrade":upgrade,"rollback":rollback,"reinstall":reinstall,"reviews":s["reviews"]})
        );
    }
}

#[test]
fn resolved_monitor_binds_the_authors_decision() {
    let mut x = candidate("3.2.1", "notices");
    x.manifest["capabilities"][0]["name"] = json!("notice-review");
    let result = graph::resolve(&[x], &json!({"rev":1}), &json!({})).unwrap();
    let nodes = &result["inline"][0]["value"]["graph"]["nodes"];
    assert!(
        rows(nodes)
            .unwrap()
            .iter()
            .any(|n| n["id"] == "monitor" && n["capability"] == "notice-review")
    );
}
#[test]
fn personal_watch_refuses_paired_rule_binding_before_resolution() {
    let mut watch = json!({"id":"Harbor","rev":1,"draft":{"template":"watch/1"},"state":"Stopped"});
    let before = watch.clone();
    for (op, q) in [
        (
            "component.resolve",
            json!({"available":["bad"],"draft":{"component":"bad"}}),
        ),
        (
            "component.add",
            json!({"component":"bad","slot":"monitor","lock":"bad"}),
        ),
        (
            "component.test",
            json!({"component":"bad","target":TARGET,"suite":"source-watch-v1"}),
        ),
    ] {
        assert_eq!(
            handle(op, &q, &mut watch, Path::new("absent")).unwrap_err(),
            "INCOMPATIBLE_TEMPLATE"
        );
        assert_eq!(watch, before);
    }
    watch["components"]["active"] = json!({"enabled":true});
    assert_eq!(
        ready(&watch, Path::new("absent")).unwrap_err(),
        "INCOMPATIBLE_TEMPLATE"
    );
}
