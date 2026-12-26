//! Compare four transports including authorized practice journeys. Each
//! synthetic grant has a separate owner-provisioned home and allow-list.
//! Only successful four-way checks emit POSITIVE. Denials are separate.
#![cfg(all(feature = "mcp", feature = "http", unix))]
#[path = "common/mod.rs"]
mod common;
use common::Session;
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn http(port: u16, token: &str, path: &str, q: &V) -> V {
    let mut sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let b = q.to_string();
    write!(sock,"POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{}",b.len(),b).unwrap();
    let mut r = String::new();
    sock.read_to_string(&mut r).unwrap();
    serde_json::from_str(r.split_once("\r\n\r\n").unwrap().1).unwrap()
}
#[cfg(all(
    feature = "kit",
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
))]
#[path = "common/transport_component.rs"]
mod signed;
fn normalize(mut v: V, direct: bool) -> V {
    for k in ["as_of", "trace_id"] {
        v.as_object_mut().unwrap().remove(k);
    }
    if v["status"] == "ok" {
        match v["op"].as_str() {
            Some("project.open") if v["result"]["guides"].is_object() => {
                // Each client independently samples the same stopped state.
                // Compare every field except its changing check time.
                let guides = &mut v["result"]["guides"];
                let sample = guides.as_object_mut().unwrap().remove("sampled").unwrap();
                let when = sample.as_str().unwrap();
                assert!(botcore::registry::valid_time(when));
                let note = &mut guides["files"]["BOT-HANDOFF.md"];
                assert!(note.as_str().unwrap().contains(when));
                *note = json!(note.as_str().unwrap().replacen(when, "CHECKED", 1));
            }
            Some("component.resolve") => {
                // Resolving through the test harness and the shipping binary
                // must bind distinct host digests. Verify every dependent
                // digest before comparing the rest of the graph.
                let host = if direct {
                    std::env::current_exe().unwrap()
                } else {
                    env!("CARGO_BIN_EXE_botcore").into()
                };
                let r = &mut v["result"];
                let lock = botcore::digest(&r["inline"][0]["value"]);
                assert_eq!(
                    r["inline"][0]["value"]["core_hash"],
                    botcore::hash(&fs::read(host).unwrap())
                );
                assert_eq!(r["lock"], lock);
                assert_eq!(r["changes"][0]["to"], lock);
                assert_eq!(r["inline"][0]["digest"], lock);
                assert_eq!(r["inline"][0]["ref"], lock);
                r["inline"][0]["value"]
                    .as_object_mut()
                    .unwrap()
                    .remove("core_hash");
                r.as_object_mut().unwrap().remove("lock");
                r["changes"][0].as_object_mut().unwrap().remove("to");
                for k in ["digest", "ref"] {
                    r["inline"][0].as_object_mut().unwrap().remove(k);
                }
            }
            Some("health.get" | "run.status") => {
                assert!(v["result"]["sampled"].is_string());
                let observed = v["result"]["work"]
                    .as_object_mut()
                    .unwrap()
                    .remove("observed_at")
                    .unwrap();
                assert!(botcore::registry::valid_time(observed.as_str().unwrap()));
                assert!(v["result"]["lag_ms"].is_u64() || v["result"]["lag_ms"].is_null());
                assert!(v["result"]["last_ok"].is_u64() || v["result"]["last_ok"].is_null());
                // A scheduled reconciliation may finish between two calls even
                // when there is no new batch and no change in durable state.
                let result = &mut v["result"];
                if result["watch"].is_object() {
                    assert_eq!(result["watch"]["generation"], result["generation"]);
                    let scan = result["watch"]
                        .as_object_mut()
                        .unwrap()
                        .remove("last_full_scan_ms")
                        .unwrap();
                    assert!(scan.is_null() || scan.is_u64());
                }
                for field in ["sampled", "lag_ms", "last_ok", "live_scan_ms"] {
                    v["result"].as_object_mut().unwrap().remove(field);
                }
            }
            Some("event.follow" | "trace.get") => {
                let cursor = v["result"]["next"]
                    .as_str()
                    .unwrap()
                    .split('.')
                    .collect::<Vec<_>>();
                assert_eq!(cursor.len(), 3);
                let seq = cursor[0].parse::<u64>().unwrap();
                assert!(cursor[1].parse::<u64>().unwrap() > 0);
                assert_eq!(cursor[2].len(), 64);
                v["result"]["next"] = json!(seq);
                assert!(
                    v["result"]
                        .as_object_mut()
                        .unwrap()
                        .remove("heartbeat")
                        .unwrap()
                        .is_string()
                );
            }
            Some("review.list") => {
                let age = v["result"]
                    .as_object_mut()
                    .unwrap()
                    .remove("oldest_ms")
                    .unwrap();
                assert!(age.is_null() || age.is_u64());
            }
            Some("storage.inspect") => {
                assert!(v["result"]["free_bytes"].is_u64());
                v["result"].as_object_mut().unwrap().remove("free_bytes");
            }
            _ => {}
        }
    }
    v
}
#[test]
fn parity() {
    compare(None, None, "direct")
}
#[test]
fn positive_self_revocation() {
    // Revoking our own grant also withdraws access to the cached receipt.
    // Exercise each first writer in an entirely separate disposable root.
    for origin in ["direct", "cli", "http", "mcp"] {
        compare(None, Some(origin), origin);
    }
    println!("POSITIVE access.revoke");
}
type Journey = fn(&Session, &mut Bound<'_>);
fn compare(journey: Option<(&[&str], Journey)>, revoke: Option<&str>, origin: &str) {
    compare_home(journey, revoke, origin, "P")
}
fn compare_home(
    journey: Option<(&[&str], Journey)>,
    revoke: Option<&str>,
    origin: &str,
    project: &'static str,
) {
    println!();
    let mut x = Session::new();
    if revoke.is_some() {
        x.setup();
        x.apply("access.change",json!({"subject":"reader","reason":"self revocation","change":{"project":"P","operations":["access.inspect","access.revoke"],"ttl_ms":580000}}));
    } else if let Some((ops, _)) = journey {
        x.call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        );
        x.apply("access.change",json!({"subject":"reader","reason":"scoped practice journey","change":{"project":project,"operations":ops,"ttl_ms":580000}}));
    } else {
        x.setup();
        x.apply("access.change",json!({"subject":"reader","reason":"test","change":{"project":"P","operations":["access.inspect","project.open","project.list","case.add","collection.compare"]}}));
    }
    x.grant = Some("reader".into());
    let exp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 580;
    let token = botcore::hash(format!("synthetic-{exp}-{:?}", x.root).as_bytes());
    let spawn = |mode: &str, config: V| {
        let p = x.root.join(format!("transport-{mode}.json"));
        fs::write(&p, config.to_string()).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        Service(
            Command::new(env!("CARGO_BIN_EXE_botcore"))
                .env_clear()
                .env("BOTCORE_HOME", &x.root)
                .arg(format!("--{mode}"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        )
    };
    let mut h = spawn(
        "http",
        json!({"grant":"reader","expires":exp,"port":0,"bearer_sha256":botcore::hash(token.as_bytes())}),
    );
    let mut line = String::new();
    BufReader::new(h.0.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port = line
        .trim()
        .split(':')
        .next_back()
        .unwrap()
        .parse()
        .expect(&line);
    let mut m = spawn("mcp", json!({"grant":"reader","expires":exp}));
    let mut output = BufReader::new(m.0.stdout.take().unwrap());
    let mut rpc = |msg: V| -> V {
        writeln!(m.0.stdin.as_mut().unwrap(), "{msg}").unwrap();
        if msg.get("id").is_none() {
            return V::Null;
        }
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect(&line)
    };
    let hello = rpc(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"trial","version":"1"}}}),
    );
    assert!(hello["result"].is_object(), "{hello}");
    rpc(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    if journey.is_none() && revoke.is_none() {
        let mut advertised = vec![];
        let mut params = json!({});
        loop {
            let listing =
                rpc(json!({"jsonrpc":"2.0","id":23,"method":"tools/list","params":params}));
            for item in listing["result"]["tools"].as_array().unwrap() {
                let e = botcore::registry::by_tool(item["name"].as_str().unwrap()).unwrap();
                assert_eq!(item["inputSchema"], botcore::registry::request_schema(e));
                assert_eq!(item["outputSchema"], botcore::registry::response_schema(e));
                advertised.push(e.op);
            }
            let Some(cursor) = listing["result"].get("nextCursor") else {
                break;
            };
            params = json!({"cursor":cursor});
        }
        assert_eq!(
            advertised,
            [
                "system.discover",
                "system.describe",
                "access.inspect",
                "project.list",
                "project.open",
                "case.add",
                "collection.compare"
            ]
        );
    }
    let direct = botcore::Core::restricted(&x.root, "reader");
    let check = |e: &botcore::registry::Entry, q: &V, rpc: &mut dyn FnMut(V) -> V| {
        let a = direct.call(e.op, q.clone());
        let b = x.cli(q);
        let c = http(port, &token, e.path, q);
        let d = rpc(
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":e.tool,"arguments":q}}),
        );
        let expected = normalize(a.clone(), true);
        let schema = botcore::registry::describe(e.op);
        common::wire::validate(&schema, &a);
        for (name, v) in [
            ("cli", b),
            ("http", c),
            ("mcp", d["result"]["structuredContent"].clone()),
        ] {
            common::wire::validate(&schema, &v);
            if e.durable() && matches!(a["status"].as_str(), Some("ok" | "partial")) {
                assert_eq!(v, a, "{} {name}", e.op)
            } else {
                assert_eq!(normalize(v, false), expected, "{} {name}", e.op)
            }
        }
        a
    };
    if let Some(origin) = revoke {
        let e = botcore::registry::lookup("access.revoke").unwrap();
        let q = json!({"api":1,"op":e.op,"project":"P","grant":"reader","request_id":"revoke","key":"done","args":{"grant_id":"reader","reason":"done"}});
        let issued=match origin{
            "direct"=>direct.call(e.op,q.clone()),
            "cli"=>x.cli(&q),
            "http"=>http(port,&token,e.path,&q),
            "mcp"=>rpc(json!({"jsonrpc":"2.0","id":99,"method":"tools/call","params":{"name":e.tool,"arguments":q}}))["result"]["structuredContent"].clone(),
            _=>unreachable!()
        };
        assert_eq!(issued["status"], "ok", "{origin} {issued}");
        assert_eq!(issued["result"]["halted"], json!(["reader"]));
        assert_eq!(issued["result"]["policy_rev"], 3);
        common::wire::validate(&botcore::registry::describe(e.op), &issued);
        assert_eq!(check(e, &q, &mut rpc)["error"]["code"], "FORBIDDEN");
        let revoked = rpc(json!({"jsonrpc":"2.0","id":24,"method":"tools/list","params":{}}));
        assert_eq!(revoked["error"]["code"], -32003);
        println!("FRESH {origin} {} ok repeat=revoked", e.op);
        return;
    }
    if let Some((_, scenario)) = journey {
        let mut via = |q: &V| {
            let e = botcore::registry::lookup(q["op"].as_str().unwrap()).unwrap();
            // Each origin runs in a fresh owner-provisioned home. Only after
            // the first invocation succeeds do the four repeats run.
            let issued=match origin{
                "direct"=>direct.call(e.op,q.clone()),
                "cli"=>x.cli(q),
                "http"=>http(port,&token,e.path,q),
                "mcp"=>rpc(json!({"jsonrpc":"2.0","id":99,"method":"tools/call","params":{"name":e.tool,"arguments":q}}))["result"]["structuredContent"].clone(),
                _=>unreachable!()
            };
            common::wire::validate(&botcore::registry::describe(e.op), &issued);
            if q["op"] == "run.stop" {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let got = check(e, q, &mut rpc);
            if e.durable() {
                assert_eq!(got, issued, "{}", e.op);
            } else {
                assert_eq!(
                    normalize(got, true),
                    normalize(issued.clone(), origin == "direct"),
                    "{}",
                    e.op
                );
            }
            println!(
                "FRESH {origin} {} {} repeat=equal",
                e.op,
                issued["status"].as_str().unwrap()
            );
            issued
        };
        let mut bound = Bound {
            via: &mut via,
            direct: origin == "direct",
            project: "",
            seq: 0,
        };
        if project == "P" {
            bound.create();
        } else {
            bound.project = project;
        }
        return scenario(&x, &mut bound);
    }
    let api = botcore::registry::openapi();
    for e in botcore::registry::ENTRIES {
        let post = &api["paths"][e.path]["post"];
        let mut q = post["requestBody"]["content"]["application/json"]["example"].clone();
        assert_eq!(q, botcore::registry::describe(e.op)["examples"][0]);
        assert_eq!(post["x-mcp-tool"], e.tool);
        q["grant"] = json!("reader");
        let mut bad = q.clone();
        bad["api"] = json!(2);
        let invalid = check(e, &bad, &mut rpc);
        assert_eq!(invalid["error"]["code"], "UNSUPPORTED_VERSION");
        let mut drift = q.clone();
        drift["args"]["unexpected"] = json!("schema drift");
        assert_eq!(check(e, &drift, &mut rpc)["error"]["code"], "UNKNOWN_FIELD");
        let r = check(e, &q, &mut rpc);
        let repeat = check(e, &q, &mut rpc);
        assert_eq!(normalize(r.clone(), true), normalize(repeat, true));
        if r["status"] == "ok" {
            if e.op.starts_with("system.") {
                for origin in ["direct", "cli", "http", "mcp"] {
                    println!("FRESH {origin} {} ok repeat=equal", e.op);
                }
            }
            println!("POSITIVE {}", e.op);
        }
        println!(
            "BINDING {} invalid=UNSUPPORTED_VERSION restricted={} code={} repeated=equal drift=UNKNOWN_FIELD",
            e.op, r["status"], r["error"]["code"]
        );
    }
    let e = botcore::registry::lookup("case.add").unwrap();
    let mut req = json!({"op":e.op,"request_id":"fresh","project":"P","grant":"reader","key":"fresh","api":1,"args":{"case":{"id":"fresh","rule":{"source":"Registry","event":"Fair","measure":"acts","target":2,"comparison":"exactly","version":"fair-v1"},"reports":[],"cutoff":1}}});
    let reply = check(e, &req, &mut rpc);
    assert_eq!(reply["status"], "ok", "{reply}");
    assert_eq!(check(e, &req, &mut rpc), reply);
    println!("POSITIVE case.add");
    req["args"]["case"]["cutoff"] = json!(2);
    assert_eq!(check(e, &req, &mut rpc)["error"]["code"], "KEY_REUSED");
    // Rotate the originating caller, then replay its exact receipt on the other
    // three bindings. A partial suite may still commit a verified case repair.
    let e = botcore::registry::lookup("collection.compare").unwrap();
    let example = |id: &str| json!({"id":id,"rule":{"version":"show-v1","source":"Clerk","event":"Fair","measure":"parts","comparison":"exactly","target":3},"cutoff":3,"reports":[]});
    let mut cases = vec![example("A"), example("B")];
    for c in &mut cases {
        c["expected"] = json!({"verdict":"WAIT","visibleIds":[]})
    }
    let suite = json!({"schema":"ss.replay.vectors/1","lineage":"parity","cases":cases,"freeIds":["A","B"]});
    for mode in 0..5 {
        let mut ids = vec!["A"];
        if mode == 0 || mode == 4 {
            ids.push("B")
        }
        if mode == 2 {
            ids.extend(["B", "B"])
        }
        let results=ids.iter().map(|id|json!({"id":id,"verdict":if *id=="A"&&(mode==0||mode==4){"YES"}else{"WAIT"},"visibleIds":[]})).collect::<Vec<_>>();
        let mut actual = json!({"schema":"ss.replay.results/1","results":results});
        if mode != 1 {
            actual["inputs"] = json!(ids.iter().map(|id| example(id)).collect::<Vec<_>>());
        }
        let q = json!({"op":e.op,"api":1,"grant":"reader","project":"P","request_id":format!("verify-{mode}"),"key":format!("compare-{mode}"),"args":{"suite":suite,"expected":"embedded","actual":actual,"coverage":"full"}});
        let issued=match mode{
 1=>x.cli(&q),2|4=>http(port,&token,e.path,&q),
 3=>rpc(json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":e.tool,"arguments":q}}))["result"]["structuredContent"].clone(),
 _=>direct.call(e.op,q.clone())
 };
        assert_eq!(check(e, &q, &mut rpc), issued);
        let report = &issued["result"]["report"];
        assert_eq!(
            report["status"],
            if mode == 0 || mode == 4 { 1 } else { 2 },
            "{issued}"
        );
        assert_eq!(report["history"].as_array().unwrap().len(), 2);
        if mode == 1 || mode == 2 {
            assert_eq!(report["historyUpdates"], json!([]));
        }
        if mode == 2 {
            assert!(
                report["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v["change"] == "unrecorded"),
                "{report}"
            );
        }
        if mode == 3 {
            assert_eq!(report["historyUpdates"], json!(["A"]));
            assert_eq!(report["rows"][0]["change"], "fixed");
            assert_eq!(report["missing"], json!(["B"]));
        }
        if mode == 4 {
            assert_eq!(report["rows"][0]["change"], "regressed");
        }
    }
}
struct Bound<'a> {
    via: &'a mut dyn FnMut(&V) -> V,
    direct: bool,
    project: &'static str,
    seq: u64,
}
impl Bound<'_> {
    fn run(&mut self, op: &str, args: V, status: &str) -> V {
        self.seq += 1;
        let mut q = json!({"op":op,"api":1,"grant":"reader","request_id":format!("scope-{}",self.seq),"key":format!("scope-{}",self.seq),"args":args});
        if !self.project.is_empty() {
            q["project"] = json!(self.project)
        }
        if botcore::registry::lookup(op).unwrap().planned() {
            let mut plan = json!({"operation":op,"proposed":args,"target":"practice-root"});
            if !self.project.is_empty() {
                let p = self.call("project.open", json!({}));
                plan["target"] = p["revision"].clone();
                plan["base"] = p["rev"].clone();
                q["expected_rev"] = p["rev"].clone();
            }
            let token = self.call("plan.create", plan);
            assert_eq!(token["cost_usd_micros"], 0);
            assert_eq!(token["diff"], args);
            q["plan"] = token["plan"].clone();
        }
        let response = (self.via)(&q);
        assert_eq!(response["status"], status, "{op} {response}");
        assert!(response["result"].is_object());
        if status == "ok" {
            println!("POSITIVE {op}");
        }
        response["result"].clone()
    }
    fn call(&mut self, op: &str, args: V) -> V {
        self.run(op, args, "ok")
    }
    fn create(&mut self) {
        let inspection = self.call("access.inspect", json!({}));
        assert_eq!(inspection["grants"], json!(["reader"]));
        assert_eq!(inspection["grant"]["network"], false);
        let draft = json!({"template":"two-events/1","source":{"poll_ms":250}});
        assert_eq!(
            self.call("project.validate", json!({"draft":draft}))["valid"],
            true
        );
        assert_eq!(
            self.call(
                "project.create",
                json!({"root":"practice-root","draft":draft})
            )["project"],
            "P"
        );
        self.project = "P";
        assert_eq!(
            self.call("project.list", json!({}))["projects"],
            json!(["P"])
        );
        assert_eq!(self.call("project.open", json!({}))["state"], "Stopped");
    }
}
fn scoped(operations: &str, scenario: Journey) {
    scoped_from(&["direct", "cli", "http", "mcp"], operations, scenario)
}
fn scoped_from(origins: &[&str], operations: &str, scenario: Journey) {
    let mut ops = vec![
        "access.inspect",
        "project.validate",
        "plan.create",
        "project.create",
        "project.open",
        "project.list",
    ];
    ops.extend(operations.split_whitespace());
    for origin in origins {
        compare(Some((&ops, scenario)), None, origin);
    }
}
#[cfg(target_os = "linux")]
#[test]
fn positive_watcher() {
    watcher(&["cli", "http", "mcp"]);
}
#[cfg(target_os = "linux")]
pub fn watcher(origins: &[&str]) {
    scoped_from(
        origins,
        "run.start run.status run.pause run.resume run.recover run.stop health.get practice.deliver practice.advance input.submit source.inspect source.reconcile decision.explain output.list evidence.query trace.get record.get review.list event.follow receipt.get outcome.record correction.record deadletter.list deadletter.resolve project.diff project.apply project.revert replay.run snapshot.create snapshot.verify project.fork case.edit replay.compare output.reconcile",
        |x, b| {
            let dir = x.root.join("projects/P");
            fs::write(dir.join("inbox/bad.json"), b"{}").unwrap();
            let run=b.call("run.start",json!({"revision":"R1","mode":"continuous","launch":"detached","clock":"practice","worker_grant":"w-P"}))["run"].clone();
            let key = format!("scope-{}", b.seq - 2);
            assert_eq!(b.call("run.status", json!({"run":run}))["state"], "Running");
            let receipt = b.call(
                "receipt.get",
                json!({"operation":"run.start","original_key":key}),
            );
            assert_eq!(receipt["state"], "committed");
            let trace = b.call(
                "trace.get",
                json!({"trace_id":receipt["receipt"]["trace_id"]}),
            );
            assert_eq!(trace["records"][0]["actor"], "reader");
            let gap=b.run("input.submit",json!({"source":"rules","delivery":"gap","record":{"schema":"bc.rules-page/1","from":1,"rows":[]}}),"partial");
            let recovered=b.call("source.reconcile",json!({"source":"rules","gap":gap["receipt"],"disposition":"backfill","replay":{"schema":"bc.rules-page/1","from":0,"rows":[{"source":"desk","revision":1}]}}));
            assert_eq!(recovered["unresolved"], json!([]));
            assert_eq!(b.call("input.submit",json!({"source":"rules","delivery":"repaired","record":{"schema":"bc.rules-page/1","from":1,"rows":[{"source":"desk","revision":2}]}}))["disposition"],"accepted");
            assert_eq!(
                b.call("source.inspect", json!({"source":"rules"}))["cursor"],
                2
            );
            let pause = b.call("run.pause", json!({"run":run,"reason":"inspect"}));
            let dead = b.call("deadletter.list", json!({}));
            let (id, row) = dead["items"].as_object().unwrap().iter().next().unwrap();
            assert_eq!(row["file"], "bad.json");
            assert_eq!(
                b.call(
                    "deadletter.resolve",
                    json!({"item":id,"basis":row["hash"],"disposition":"close"})
                )["receipt"]["status"],
                "resolved"
            );
            b.call(
                "run.resume",
                json!({"run":run,"checkpoint":pause["checkpoint"]}),
            );
            for cue in ["A", "B", "C", "F", "G", "D"] {
                assert_eq!(
                    b.call(
                        "practice.deliver",
                        json!({"scenario":"practice","cue":cue,"delivery":cue})
                    )["delivery"],
                    cue
                );
            }
            let ready = (0..100).any(|_| {
                let report = x.cli(&json!({"op":"source.inspect","api":1,"project":"P","grant":"reader","request_id":"ready","args":{"source":"inbox"}}));
                if ["A","B","C","F","G","D"].iter().all(|cue| report["result"]["receipts"][format!("{cue}.json")].is_object()){return true;}
                std::thread::sleep(std::time::Duration::from_millis(30));
                false
            });
            assert!(ready, "watcher did not acknowledge all six inputs");
            fs::rename(dir.join("journal"), dir.join("saved")).unwrap();
            let first = b.call(
                "practice.advance",
                json!({"minute":6,"scenario":"practice"}),
            );
            if b.direct {
                x.kill_worker(&std::env::current_exe().unwrap())
            } else {
                x.kill()
            };
            assert_eq!(b.call("health.get", json!({}))["state"], "Interrupted");
            fs::rename(dir.join("saved"), dir.join("journal")).unwrap();
            let pending = b.call("output.list", json!({"state":"pending"}));
            let effect = &pending["effects"][0];
            assert_eq!(
                b.call(
                    "output.reconcile",
                    json!({"effect":effect["key"],"choice":"retry","basis":effect["decision"]})
                )["status"],
                "pending"
            );
            b.call("run.recover", json!({"run":run,"mode":"repair"}));
            let e = b.call(
                "evidence.query",
                json!({"event":"NorthPier-Day1","boundary":first["boundary"]}),
            );
            assert_eq!(e["eligible"], json!(["C"]));
            b.call(
                "practice.advance",
                json!({"minute":8,"scenario":"practice"}),
            );
            b.call("run.stop", json!({"run":run,"reason":"complete"}));
            assert_eq!(
                b.call("decision.explain", json!({"decision":"d-8"}))["minimal"]["verdict"],
                "REVIEW"
            );
            assert_eq!(
                b.call("record.get", json!({"record":"C"}))["value"]["received"],
                6
            );
            assert_eq!(b.call("replay.run",json!({"source":"festival","boundary":{"minute":6,"view":"known"},"lock":"practice-v1"}))["decisions"][0]["verdict"],"YES");
            let at = "2026-01-01T00:08:00.000000Z";
            let label = json!({"task":"source-watch","decision":"d-8","endpoint":"requires-review","group":"northpier","observed":at,"received":at,"sources":["C","D"],"status":"pending","reason":"awaiting-review"});
            assert!(b.call("outcome.record", json!({"label":label}))["outcome"].is_string());
            let correction=b.call("correction.record",json!({"change":{"target":"D","replacement":"C","effective":at,"reason":"CONFLICTING_REPORTS","scope":"practice","evidence":["C","D"]}}));
            assert!(correction["review"].is_string());
            assert!(
                !b.call("review.list", json!({}))["items"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            assert!(
                !b.call("event.follow", json!({}))["records"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            let s = b.call("snapshot.create", json!({"purpose":"practice"}));
            assert_eq!(
                b.call(
                    "snapshot.verify",
                    json!({"snapshot":s["snapshot"],"depth":"semantic"})
                )["integrity"],
                "verified"
            );
            b.call(
                "project.fork",
                json!({"snapshot":s["snapshot"],"dest":"edit"}),
            );
            b.project = "edit";
            let p = b.call("project.open", json!({}));
            b.call("case.edit",json!({"case":"festival","change":[{"kind":"replace","path":"/reports/3/received","base_hash":p["cases"]["festival"]["base_hash"],"value":6}]}));
            assert_eq!(
                b.call(
                    "replay.compare",
                    json!({"before":"original","after":"selected"})
                )["after"]["result"]["verdict"],
                "REVIEW"
            );
            b.project = "P";
            let mut draft = b.call("project.open", json!({}))["effective"].clone();
            draft["source"]["poll_ms"] = json!(500);
            assert_eq!(
                b.call("project.diff", json!({"base":"R1","candidate":draft}))["changes"][0]["path"],
                "/source"
            );
            assert_eq!(
                b.call(
                    "project.apply",
                    json!({"base":"R1","draft":draft,"lock":"practice-v1"})
                )["revision"],
                "R2"
            );
            assert_eq!(
                b.call("project.revert", json!({"prior":"R1","reason":"restore"}))["revision"],
                "R3"
            );
        },
    )
}
#[test]
fn positive_storage() {
    scoped(
        "storage.inspect storage.bind storage.migrate snapshot.create snapshot.verify lake.sync lake.compact backup.create backup.restore project.export project.import",
        |_, b| {
            assert_eq!(b.call("storage.inspect", json!({}))["profile"], "local");
            for (role, name) in [
                ("lake", "archive"),
                ("backup", "separate"),
                ("state", "local2"),
            ] {
                let r = b.call(
                    "storage.bind",
                    json!({"role":role,"binding":name,"profile":"local"}),
                );
                assert_eq!(r["binding"], name);
            }
            let s = b.call("snapshot.create", json!({"purpose":"practice"}));
            let id = &s["snapshot"];
            assert_eq!(
                b.call("snapshot.verify", json!({"snapshot":id,"depth":"semantic"}))["integrity"],
                "verified"
            );
            let sync = b.call("lake.sync", json!({"snapshot":id,"dest":"mirror"}));
            assert!(sync["manifest"].is_string());
            assert_eq!(
                b.call("lake.compact", json!({"snapshot":id,"partitions":["all"]}))["equivalence"],
                s["commit_root"]
            );
            assert_eq!(
                b.call("backup.create", json!({"snapshot":id,"dest":"recovery"}))["binding"],
                "separate"
            );
            b.call(
                "project.export",
                json!({"snapshot":id,"dest":"portable","purpose":"practice"}),
            );
            b.project = "";
            assert_eq!(
                b.call(
                    "backup.restore",
                    json!({"backup":"recovery","dest":"restored","binding":"separate"})
                )["project"],
                "restored"
            );
            assert_eq!(
                b.call(
                    "project.import",
                    json!({"source":"portable","dest":"away","bindings":[]})
                )["project"],
                "away"
            );
            for name in ["restored", "away"] {
                b.project = name;
                assert_eq!(b.call("project.open", json!({}))["state"], "Stopped");
            }
            b.project = "P";
            let snapshot = b.call("snapshot.create", json!({"purpose":"migration"}));
            assert_eq!(b.call("storage.migrate",json!({"source":"local","target":"local2","snapshot":snapshot["snapshot"],"profile":"local","schema":"bc.project/1"}))["active"],"local2");
            assert_eq!(b.call("storage.inspect", json!({}))["active"], "local2");
        },
    )
}
#[test]
fn positive_learning() {
    scoped("evaluation.run shadow.start shadow.stop", |_, b| {
        let study = b.call(
            "evaluation.run",
            json!({"phase":"register","study":{"trial":"A"}}),
        )["study"]
            .clone();
        b.call("evaluation.run", json!({"phase":"predict","study":study}));
        b.call("evaluation.run", json!({"phase":"score","study":study}));
        let monitor=b.call("shadow.start",json!({"study":study,"baseline":"title","candidate":"canonical","from":1,"window":{"days":7,"simulated":true},"limits":{"spend":0}}));
        let result = b.call(
            "shadow.stop",
            json!({"shadow":monitor["shadow"],"reason":"complete"}),
        );
        assert_eq!(result["pairs"], 100);
        assert_eq!(result["incomplete"], 0);
    })
}
#[test]
fn positive_classroom() {
    scoped(
        "task.resolve task.export case.add case.test review.record collection.compare tutor.open tutor.step legacy.inspect legacy.import legacy.export legacy.job rule.map exercise.check job.get job.resume job.cancel",
        |x, b| {
            let task = b.call(
                "task.resolve",
                json!({"task":"rule","budget":"free","depth":"detail","mode":"teach"}),
            );
            let export = b.call(
                "task.export",
                json!({"context":task["context"],"dest":"lesson"}),
            );
            assert_eq!(
                export["projection"]["url"],
                "/for-agents/task-rule.md?depth=detail&budget=free"
            );
            let pair=b.call("rule.map",json!({"terms":"synthetic","evidence":[],"choices":{"source":"Panel","event":"Show","period":"Friday","zone":"UTC","unit":"parts","comparison":"exactly","target":4,"cutoff":5}}));
            assert_eq!(pair["preview"]["cases"][1]["reports"][0]["received"], 6);
            let row = |id: &str| json!({"id":id,"rule":{"source":"Registry","event":"Fair","measure":"acts","target":2,"comparison":"exactly","version":"fair-v1"},"reports":[{"id":"r","source":"Registry","event":"Fair","measure":"acts","value":2,"published":1,"received":1,"status":"final"}],"cutoff":1});
            let input = row("proposed");
            let pending = b.call("case.add", json!({"case":input}));
            let review = json!({"schema":"ss.replay.review/1","tests":[{"source":"proposed","id":"accepted","reviewer":"Author","reason":"Exact matching final","reviewed":true,"verdict":"YES","visibleIds":["r"]}]});
            let approval=b.call("review.record",json!({"target":pending["case"],"kind":"test","disposition":"approve","scope":review,"basis":[pending["case"]]}));
            assert_eq!(approval["independent"], false);
            let submission = |id: &str| json!({"schema":"ss.replay.results/1","results":[{"id":id,"verdict":"YES","visibleIds":["r"]}],"inputs":[row(id)]});
            let actual = submission("accepted");
            assert_eq!(b.call("case.test",json!({"case":pending["case"],"expected":{"verdict":"YES","visibleIds":["r"]},"actual":submission("proposed")}))["verified"],true);
            assert_eq!(b.call("collection.compare",json!({"suite":"personal","expected":"embedded","actual":actual,"coverage":"full"}))["report"]["matched"],1);
            let files = x.root.join("files");
            for name in ["resume.json", "cancel.json"] {
                let batch=b.run("collection.compare",json!({"suite":"personal","expected":"embedded","actual":{"files":[{"file":name,"path":"test.json"}]},"coverage":"full"}),"partial");
                let job = b.call("job.get", json!({"job":batch["job"]}));
                assert_eq!(job["state"], "partial");
                if name == "resume.json" {
                    fs::write(files.join(name), actual.to_string()).unwrap();
                    assert_eq!(
                        b.call(
                            "job.resume",
                            json!({"job":job["job"],"checkpoint":job["checkpoint"]})
                        )["status"],
                        "succeeded"
                    );
                } else {
                    assert_eq!(
                        b.call("job.cancel", json!({"job":job["job"],"reason":"stop"}))["state"],
                        "cancelled"
                    );
                }
            }
            let copy = b.call(
                "legacy.export",
                json!({"revision":pending["case"],"dialect":"ss.replay.vectors/1","dest":"copy"}),
            );
            assert_eq!(copy["case_hash"], botcore::digest(&input));
            let contents = json!({"schema":"ss.replay.vectors/1","cases":[row("imported")]});
            fs::write(files.join("selection.json"), contents.to_string()).unwrap();
            assert_eq!(
                b.call("legacy.inspect", json!({"source":"selection.json"}))["can_import"],
                true
            );
            let imported = b.call(
                "legacy.import",
                json!({"source":"selection.json","dest":"manual"}),
            );
            let open=b.call("tutor.open",json!({"case":imported["revision"],"mode":"teach","context":"local","edition":"1","revision":"R1"}));
            let attempt=b.call("tutor.step",json!({"session":open["session"],"step":open["step"],"action":"attempt","answer":"YES"}));
            let reveal = b.call(
                "tutor.step",
                json!({"session":open["session"],"step":attempt["step"],"action":"reveal"}),
            );
            assert_eq!(reveal["feedback"]["result"]["verdict"], "YES");
            let job = json!({"schema":"ss.replay.job/1","component":"market-replay@1.0.0-rc.4","tutor":"edition 1 revision 4","mode":"Teach me","checks":[],"inputs":[],"case":input,"observation":null,"freeOnly":true,"authority":{"read":"only selected project files","write":"a fresh local copy only","network":false,"spend":0,"memory":"this job only","commercial":"only under approved file terms"}});
            fs::write(files.join("assignment.json"), job.to_string()).unwrap();
            assert_eq!(b.call("legacy.job",json!({"job_file":"assignment.json","dest":"assigned","selected":pending["case"]}))["external_actions"],0);
            let at = "2026-01-01T00:00:00Z";
            let tests=(0..5).map(|i|json!({"id":format!("t{i}"),"expected":if i>=2{"YES"}else{"NO"},"records":[{"id":"r","revision":1,"source":"Panel","station":"Hub","unit":"F","day":"2026-01-01","status":"Final","value":68+i,"observed":at,"published":at,"received":at}]})).collect::<Vec<_>>();
            let exercise = json!({"edition":"1.0.2","synthetic":true,"rule":{"issuer":"Panel","day":"2026-01-01","station":"Hub","unit":"F","cutoff":at,"op":">=","threshold":70},"tests":tests});
            let result = b.call(
                "exercise.check",
                json!({"exercise":exercise,"inputs":botcore::digest(&exercise)}),
            );
            assert_eq!(result["counts"]["passed"], 5);
        },
    )
}

#[test]
fn positive_untrusted_metadata() {
    scoped("component.inspect", |x, b| {
        let dir = x.root.join("files/unsigned");
        fs::create_dir(&dir).unwrap();
        let m = json!({"schema":"bc.component/1","kind":"process","id":"unreviewed","version":"1.0.0","publisher":"local","protocol":1});
        fs::write(dir.join("manifest.json"), m.to_string()).unwrap();
        let inspected = b.call("component.inspect", json!({"source":"unsigned"}));
        assert_eq!(inspected["digest"], botcore::digest(&m));
        assert_eq!(inspected["availability"], false);
        assert_eq!(inspected["trust"], "unverified");
        assert!(!inspected["needs"].as_array().unwrap().is_empty());
    })
}

// A single finite project setup runs through the direct composition. The
// subsequent stateless views are requested independently via all origins.
#[cfg(target_os = "linux")]
#[test]
fn custom_handoff_available_from_each_client() {
    fn read(x: &Session, b: &mut Bound<'_>) {
        let c = botcore::Core::restricted(&x.root, "reader");
        let d = b.call(
            "system.discover",
            json!({"goal":"watch-evidence","free_only":true}),
        );
        let route = &d["onboarding"]["routes"]["new-watch"];
        let mut example = route["example"].clone();
        example["project"] = json!(b.project);
        let lesson =
            botcore::guides::guided(&c, &example, botcore::guides::Lesson::Exercise).unwrap();
        let request = &d["onboarding"]["routes"]["manage"]["example"];
        let opened = b.call("project.open", request.clone());
        assert_eq!(opened["project"], b.project);
        let guides = &opened["guides"];
        assert_eq!(guides["state"], "Stopped");
        assert_eq!(guides["checkpoint"], lesson["stop"]["checkpoint"]);
        assert!(
            guides["files"]["BOT-HANDOFF.md"]
                .as_str()
                .unwrap()
                .contains("**YES**")
        );
        let answer = &lesson["lesson"]["frozen_conflict"];
        assert_eq!(
            b.call("decision.explain", json!({"decision":answer["id"]}))["minimal"],
            *answer
        );
        let denied = (b.via)(
            &json!({"api":1,"op":"project.open","request_id":"wrong-project","project":"Other","args":request}),
        );
        assert_eq!(denied["error"]["code"], "FORBIDDEN");
        assert!(denied.get("result").is_none());
        let stale = (b.via)(
            &json!({"api":1,"op":"project.open","request_id":"old-revision","project":b.project,"expected_rev":50,"args":request}),
        );
        assert_eq!(stale["error"]["code"], "STALE_REV");
        assert_eq!(stale["error"]["field"], "/expected_rev");
    }
    let ops = [
        "access.inspect",
        "project.list",
        "project.validate",
        "plan.create",
        "project.create",
        "project.open",
        "run.start",
        "run.stop",
        "output.list",
        "decision.explain",
        "health.get",
        "input.submit",
        "receipt.get",
    ];
    for origin in ["direct", "cli", "http", "mcp"] {
        compare_home(Some((&ops, read)), None, origin, "RiverWalk")
    }
}

#[test]
fn team_cursor_continues_across_the_four_scoped_clients() {
    fn inspect(x: &Session, b: &mut Bound<'_>) {
        // An owner prepares a real four-node team in this disposable home.
        // The reader receives team inspection only, with no write grant.
        let owner = botcore::Core::owner(&x.root);
        let draft = botcore::team::demo::starter();
        let proposal = json!({"root":"practice-root","draft":draft});
        let p=owner.call("plan.create",json!({"api":1,"op":"plan.create","request_id":"plan","key":"plan","args":{"operation":"project.create","proposed":proposal,"target":"practice-root"}}));
        assert_eq!(p["status"], "ok", "{p}");
        let created=owner.call("project.create",json!({"api":1,"op":"project.create","request_id":"make","key":"make","plan":p["result"]["plan"],"args":proposal}));
        assert_eq!(created["result"]["project"], b.project, "{created}");
        let run=owner.call("team.run",json!({"api":1,"op":"team.run","request_id":"run","project":b.project,"key":"run","args":created["next"][0]["args"]}));
        assert_eq!(run["result"]["receipts"], 4, "{run}");
        let reader = botcore::Core::restricted(&x.root, "reader");
        let mut q = json!({"api":1,"op":"team.inspect","project":b.project,"grant":"reader","request_id":"inspect","args":{"run":"tr-1","part":"receipts"},"page":{"limit":2}});
        let first = reader.call("team.inspect", q.clone());
        assert_eq!(first["result"]["receipts"].as_array().unwrap().len(), 2);
        q["page"]["cursor"] = first["cursor"].clone();
        q["request_id"] = json!("continue");
        // The very same continuation is replayed by CLI, HTTP, MCP and
        // direct API. The final page needs no time-dependent next token.
        let last = (b.via)(&q);
        assert_eq!(last["high_water"], first["high_water"]);
        assert_eq!(last["cursor"], V::Null);
        let receipts = b.call("team.inspect", q["args"].clone())["receipts"].clone();
        let mut joined = first["result"]["receipts"].as_array().unwrap().clone();
        joined.extend(last["result"]["receipts"].as_array().unwrap().clone());
        assert_eq!(json!(joined), receipts);
        q["args"] = json!({"part":"pending"});
        assert_eq!((b.via)(&q)["error"]["code"], "CURSOR_EXPIRED");
        assert_eq!(
            b.call("team.inspect", json!({"part":"pending"}))["effects"],
            json!([])
        );
    }
    for origin in ["direct", "cli", "http", "mcp"] {
        compare_home(
            Some((&["access.inspect", "team.inspect"], inspect)),
            None,
            origin,
            "starter-team",
        );
    }
}
