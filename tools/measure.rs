//! Budget measurements. Linux only, private and local.
//!
//! Drives a supplied `botcore` executable through its public CLI in a fresh
//! disposable home and records raw samples, one JSON object per line. Every
//! series ends with a nearest-rank summary and its target. A missed target is
//! reported as failed with its numbers. Nothing here waits on a wall clock to
//! stand in for uptime: every timed window is a bounded, labelled measurement.
//!
//! measure BIN env
//! measure BIN status PARENT N          healthy run.status and health.get, active and stopped, warm and cold
//! measure BIN open HOME PROJECT N      stopped handoff on a copy
//! measure BIN volume HOME PROJECT N    generated synthetic volumes only, stopped + active, including the output ledger
//! measure BIN discovery N              system.discover bytes and time
//! measure BIN idle PARENT SECONDS      per-wake idle profile of one worker (bounded window, not uptime)
//!
//! Cold samples request file-local cache eviction. Each sample names the
//! method. No change to global host cache settings is made.
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    error::Error,
    fs::{self, File},
    io::Write,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
type R<T> = Result<T, Box<dyn Error>>;

unsafe extern "C" {
    fn posix_fadvise(fd: i32, offset: i64, len: i64, advice: i32) -> i32;
    fn sysconf(name: i32) -> i64;
}

fn check(ok: bool, msg: &str) -> R<()> {
    if ok { Ok(()) } else { Err(msg.into()) }
}
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}
fn emit(v: V) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

/// Nearest rank over every issued sample, as the acceptance matrix asks.
fn rank(sorted: &[u64], q: u64) -> u64 {
    let n = sorted.len() as u64;
    sorted[((n * q).div_ceil(100).max(1) - 1) as usize]
}
fn summary(series: &str, mut us: Vec<u64>, target: Option<(&str, u64)>, cond: V) -> V {
    us.sort_unstable();
    if us.is_empty() {
        return json!({"series":series,"n":0,"disposition":"blocked","conditions":cond});
    }
    let (p50, p95, p99) = (rank(&us, 50), rank(&us, 95), rank(&us, 99));
    let mut v = json!({"series":series,"n":us.len(),"unit":"us","min":us[0],"p50":p50,
        "p95":p95,"p99":p99,"max":us[us.len()-1],"conditions":cond});
    if let Some((which, limit)) = target {
        let actual = match which {
            "p99" => p99,
            "max" => us[us.len() - 1],
            _ => p95,
        };
        v["target"] = json!({"percentile":which,"limit_us":limit});
        v["disposition"] = json!(if actual <= limit { "passed" } else { "failed" });
    }
    v
}

struct Cli {
    bin: PathBuf,
    home: PathBuf,
    seq: u64,
    project: Option<String>,
}
struct Answer {
    us: u64,
    exit: Option<i32>,
    bytes: usize,
    body: V,
}
impl Cli {
    fn raw(&mut self, op: &str, mut q: V, extra: &[(&str, &str)]) -> R<Answer> {
        self.seq += 1;
        let seq = self.seq;
        q["api"] = json!(1);
        q["op"] = json!(op);
        q["request_id"] = json!(format!("measure-{seq}"));
        if q.get("key").is_none() {
            q["key"] = json!(format!("measure-key-{seq}"));
        }
        if let Some(p) = &self.project
            && q.get("project").is_none()
            && !op.starts_with("system.")
            && op != "access.bootstrap"
        {
            q["project"] = json!(p);
        }
        let input = q.to_string();
        let mut cmd = Command::new(&self.bin);
        cmd.env_clear()
            .env("BOTCORE_HOME", &self.home)
            .arg(op)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in extra {
            cmd.env(k, v);
        }
        let start = Instant::now();
        let mut child = cmd.spawn()?;
        child
            .stdin
            .take()
            .ok_or("stdin")?
            .write_all(input.as_bytes())?;
        let out = child.wait_with_output()?;
        let us = start.elapsed().as_micros() as u64;
        Ok(Answer {
            us,
            exit: out.status.code(),
            bytes: out.stdout.len(),
            body: serde_json::from_slice(&out.stdout).unwrap_or(V::Null),
        })
    }
    fn ok(&mut self, op: &str, q: V) -> R<V> {
        let a = self.raw(op, q, &[])?;
        check(a.body["status"] == "ok", &format!("{op}: {}", a.body))?;
        Ok(a.body["result"].clone())
    }
    fn planned(&mut self, op: &str, args: V, scoped: bool) -> R<V> {
        let mut preview = json!({"operation":op,"target":"practice-root","proposed":args});
        if scoped {
            preview["target"] = json!("R1");
            preview["base"] = json!(1);
        }
        let plan = self.ok("plan.create", json!({"args":preview}))?["plan"].clone();
        let mut q = json!({"args":args,"plan":plan});
        if scoped {
            q["expected_rev"] = json!(1);
        }
        self.ok(op, q)
    }
    /// A fresh owner home with one continuous two-events project on the UTC clock.
    fn create(&mut self, poll_ms: u64) -> R<V> {
        self.ok(
            "access.bootstrap",
            json!({"args":{"root":"practice-root","policy":"practice"}}),
        )?;
        let p = self.planned(
            "project.create",
            json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":poll_ms}}}),
            false,
        )?;
        self.project = Some(p["project"].as_str().ok_or("project id")?.to_owned());
        Ok(p)
    }
    fn start(&mut self, revision: &V, grant: &V) -> R<u64> {
        self.planned(
            "run.start",
            json!({"revision":revision,"mode":"continuous","launch":"detached","clock":"utc","worker_grant":grant}),
            true,
        )?;
        let ready: V = serde_json::from_slice(&fs::read(self.home.join("ready"))?)?;
        ready["pid"].as_u64().ok_or_else(|| "no worker pid".into())
    }
    fn stop(&mut self) -> R<V> {
        self.ok(
            "run.stop",
            json!({"args":{"run":"run-1","reason":"measure"}}),
        )
    }
}

/// File-local hints cannot guarantee a flushed host cache.
fn cold(paths: &[&Path]) -> &'static str {
    for p in paths {
        evict(p);
    }
    "fadvise_dontneed_hint"
}
fn evict(p: &Path) {
    let Ok(meta) = p.symlink_metadata() else {
        return;
    };
    if meta.is_dir() {
        if let Ok(rd) = fs::read_dir(p) {
            for e in rd.flatten() {
                evict(&e.path());
            }
        }
    } else if meta.is_file()
        && let Ok(f) = File::open(p)
    {
        // SAFETY: a live descriptor; advice 4 is POSIX_FADV_DONTNEED.
        unsafe { posix_fadvise(f.as_raw_fd(), 0, 0, 4) };
    }
}

fn read_kib(text: &str, field: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix(field))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}
fn cgroup_value(controller: &str, file: &str) -> V {
    let own = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    own.lines()
        .find_map(|l| {
            let mut parts = l.splitn(3, ':');
            let (_, names, path) = (parts.next()?, parts.next()?, parts.next()?);
            names.split(',').any(|n| n == controller).then(|| {
                fs::read_to_string(format!("/sys/fs/cgroup/{controller}{path}/{file}"))
                    .map(|s| json!(s.trim()))
                    .unwrap_or(V::Null)
            })
        })
        .unwrap_or(V::Null)
}
fn statfs_avail(p: &Path) -> V {
    // Without libc bindings, ask df for the one number. Analysis only.
    Command::new("df")
        .args(["-B1", "--output=avail,fstype"])
        .arg(p)
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| {
            let line = s.lines().nth(1)?.to_owned();
            let mut it = line.split_whitespace();
            Some(json!({"avail_bytes":it.next()?.parse::<u64>().ok()?,"fstype":it.next()?}))
        })
        .unwrap_or(V::Null)
}
fn environment(bin: &Path, scratch: &Path) -> R<V> {
    let cpu = fs::read_to_string("/proc/cpuinfo")?;
    let model = cpu
        .lines()
        .find_map(|l| l.strip_prefix("model name"))
        .map(|s| s.trim_start_matches([' ', '\t', ':']).to_owned());
    let mem = fs::read_to_string("/proc/meminfo")?;
    let status = fs::read_to_string("/proc/self/status")?;
    // SAFETY: _SC_NPROCESSORS_ONLN is 84 on Linux; no memory arguments.
    let online = unsafe { sysconf(84) };
    Ok(json!({
        "utc_ns":stamp().to_string(),
        "binary":bin.display().to_string(),"binary_sha256":hash(&fs::read(bin)?),
        "cpu_model":model,"cpus_online":online,
        "cpus_allowed":status.lines().find_map(|l| l.strip_prefix("Cpus_allowed_list:")).map(str::trim),
        "kernel":fs::read_to_string("/proc/sys/kernel/osrelease")?.trim(),
        "mem_total_kib":read_kib(&mem,"MemTotal:"),"mem_available_kib":read_kib(&mem,"MemAvailable:"),
        "loadavg":fs::read_to_string("/proc/loadavg")?.trim(),
        "cgroup_memory_limit":cgroup_value("memory","memory.limit_in_bytes"),
        "cgroup_cpu_quota_us":cgroup_value("cpu","cpu.cfs_quota_us"),
        "cgroup_cpu_period_us":cgroup_value("cpu","cpu.cfs_period_us"),
        "cgroup_cpuset":cgroup_value("cpuset","cpuset.cpus"),
        "scratch":scratch.display().to_string(),"scratch_fs":statfs_avail(scratch),
        "clock":"CLOCK_MONOTONIC via std::time::Instant"
    }))
}

struct Proc(PathBuf);
impl Proc {
    fn stat(&self) -> R<V> {
        let stat = fs::read_to_string(self.0.join("stat"))?;
        let f: Vec<&str> = stat
            .rsplit_once(") ")
            .ok_or("proc")?
            .1
            .split_whitespace()
            .collect();
        let sched = fs::read_to_string(self.0.join("schedstat"))?;
        let s: Vec<u64> = sched
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        let io = fs::read_to_string(self.0.join("io")).unwrap_or_default();
        let io = |k: &str| {
            io.lines()
                .find_map(|l| l.strip_prefix(k))
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        let status = fs::read_to_string(self.0.join("status"))?;
        let n = |i: usize| f.get(i).and_then(|x| x.parse::<u64>().ok());
        Ok(json!({
            "on_cpu_ns":s.first(),"runqueue_ns":s.get(1),"timeslices":s.get(2),
            "user_ticks":n(11),"system_ticks":n(12),"minor_faults":n(7),"major_faults":n(9),
            "syscr":io("syscr:"),"syscw":io("syscw:"),"rchar":io("rchar:"),"wchar":io("wchar:"),
            "read_bytes":io("read_bytes:"),"write_bytes":io("write_bytes:"),
            "voluntary_ctxt_switches":read_kib(&status,"voluntary_ctxt_switches:"),
            "nonvoluntary_ctxt_switches":read_kib(&status,"nonvoluntary_ctxt_switches:"),
            "rss_kib":read_kib(&status,"VmRSS:"),"hwm_kib":read_kib(&status,"VmHWM:"),
            "fds":fs::read_dir(self.0.join("fd")).map(|d| d.count()).ok()
        }))
    }
}
fn delta(a: &V, b: &V) -> V {
    let mut d = json!({});
    for (k, v) in b.as_object().into_iter().flatten() {
        if let (Some(x), Some(y)) = (a[k].as_u64(), v.as_u64())
            && !matches!(k.as_str(), "rss_kib" | "hwm_kib" | "fds")
        {
            d[k] = json!(y.saturating_sub(x));
        }
    }
    d
}

fn fresh(parent: &Path, label: &str) -> R<PathBuf> {
    let dir = parent.join(format!(
        "measure-{label}-{}-{}",
        std::process::id(),
        stamp()
    ));
    fs::create_dir_all(&dir)?;
    Ok(dir.join("home"))
}

/// Healthy status: active (worker mailbox) and stopped (local read), warm and cold.
fn status(bin: &Path, parent: &Path, n: usize) -> R<()> {
    let home = fresh(parent, "status")?;
    let mut cli = Cli {
        bin: bin.to_owned(),
        home: home.clone(),
        seq: 0,
        project: None,
    };
    let p = cli.create(1000)?;
    let pid = cli.start(&p["revision"], &p["worker_grant"])?;
    let worker = Proc(PathBuf::from(format!("/proc/{pid}")));
    let mut series: Vec<(String, Vec<u64>)> = vec![];
    let mut sample = |cli: &mut Cli, state: &str| -> R<()> {
        for op in ["run.status", "health.get"] {
            for temp in ["warm", "cold"] {
                let mut us = vec![];
                let q = if op == "run.status" {
                    json!({"args":{"run":"run-1"}})
                } else {
                    json!({"args":{}})
                };
                // One untimed priming call so "warm" means warm.
                if temp == "warm" {
                    cli.ok(op, q.clone())?;
                }
                for i in 0..n {
                    let method = (temp == "cold").then(|| cold(&[bin, &home]));
                    let a = cli.raw(op, q.clone(), &[])?;
                    emit(
                        json!({"series":format!("status/{op}/{state}/{temp}"),"i":i,"us":a.us,
                        "exit":a.exit,"bytes":a.bytes,"cold_method":method,"state":a.body["result"]["state"]}),
                    );
                    let wanted = if state == "active" {
                        "Running"
                    } else {
                        "Stopped"
                    };
                    check(
                        a.body["status"] == "ok"
                            && a.exit == Some(0)
                            && a.body["result"]["state"] == wanted,
                        &format!("{op} {}", a.body),
                    )?;
                    us.push(a.us);
                }
                series.push((format!("status/{op}/{state}/{temp}"), us));
            }
        }
        Ok(())
    };
    let measured = (|| -> R<_> {
        let before = worker.stat()?;
        sample(&mut cli, "active")?;
        Ok((before, worker.stat()?))
    })();
    let stopped = cli.stop()?;
    check(stopped["state"] == "Stopped", "stop not confirmed")?;
    let (before, after) = measured?;
    let metrics: V = serde_json::from_slice(&fs::read(home.join("last-activity"))?)?;
    let d = delta(&before, &after);
    // Four timed series and two warmups. Measurements cover their
    // worker CPU, including any overlapping scans or heartbeats.
    // The administrative stop occurs after the CPU sample.
    let count = n as u64 * 4 + 2;
    check(
        metrics["activity"]["requests"] == count + 1,
        "unaccounted worker requests",
    )?;
    emit(json!({"worker_during_active_status":d,"worker_end":after,
        "activity_at_stop":metrics["activity"],"status_calls":count,
        "on_cpu_ns_per_status":d["on_cpu_ns"].as_u64().filter(|v| *v>0).map(|v| v.div_ceil(count)),
        "scope":"loaded mean including warmups, excludes stop, no idle extrapolation"}));
    sample(&mut cli, "stopped")?;
    for (name, us) in series {
        emit(summary(
            &name,
            us,
            Some(("p95", 250_000)),
            json!({"path":"CLI spawn through exit","worker":"detached, notify+poll, poll_ms 1000"}),
        ));
    }
    Ok(())
}

fn volume_clock(proof: &V, project: &str) -> R<&'static str> {
    let n = proof["inputs"].as_u64().ok_or("missing input count")?;
    check(
        matches!(n, 1000 | 43200)
            && proof["reader"] == true
            && proof["inactive"] == true
            && proof["snapshot"]["state_root"].is_string()
            && proof["snapshot"]["state_root"] == proof["restore"]["state_root"],
        "complete a synthetic volume restore first",
    )?;
    match (project, proof["intake"].as_str()) {
        ("P", Some("Reference")) if proof["acknowledged"] == 2 * n => Ok("practice"),
        ("Cobalt", Some("Mixed")) if proof["acknowledged"] == n => Ok("utc"),
        _ => Err("unsupported volume".into()),
    }
}

// Each page goes through a fresh CLI process. Independently reconstruct
// every logical idempotency key and check the observed bytes on disk.
fn ledger(cli: &mut Cli, state: &str, proof: &V, snapshot: &V) -> R<()> {
    use std::collections::BTreeSet;
    let project = cli.project.clone().ok_or("project id")?;
    let journal = cli.home.join("projects").join(&project).join("journal");
    let mut expected = BTreeSet::new();
    for m in 1..=proof["inputs"].as_u64().ok_or("volume size")? {
        let minute = if project == "P" {
            m
        } else {
            1700000000000 + m * 60000
        };
        for prefix in if project == "P" {
            &["d", "field"][..]
        } else {
            &["d"][..]
        } {
            let wire = json!([
                project,
                "run-1",
                format!("{prefix}-{minute}"),
                "journal",
                "R1"
            ]);
            expected.insert(hash(wire.to_string().as_bytes()));
        }
    }
    let count = expected.len();
    check(
        fs::read_dir(&journal)?.count() == count,
        "physical count differs",
    )?;
    let mut mark = None;
    let mut cursor = None;
    let mut times = Vec::new();
    let mut root = Sha256::new();
    loop {
        let mut q = json!({"args":{"run":"run-1"},"page":{"limit":500}});
        if let Some(c) = cursor.take() {
            q["page"]["cursor"] = c;
        }
        let r = cli.raw("output.list", q, &[])?;
        check(
            r.body["status"] == "ok",
            &format!("output.list {:?}", r.body["error"]),
        )?;
        let high = r.body["high_water"].as_u64().ok_or("high water")?;
        check(*mark.get_or_insert(high) == high, "cursor crossed epochs")?;
        check(
            snapshot["high_water"] == high,
            "handoff and output list disagree on the cut",
        )?;
        let rows = r.body["result"]["effects"].as_array().ok_or("effects")?;
        check(!rows.is_empty() && rows.len() <= 500, "invalid page size")?;
        for row in rows {
            let k = row["key"].as_str().ok_or("effect key")?;
            check(
                expected.remove(k) && row["state"] == "acknowledged",
                "unexpected or repeated effect",
            )?;
            let payload = hash(&fs::read(journal.join(format!("{k}.json")))?);
            check(row["payload_digest"] == payload, "unmatched payload")?;
            root.update(k.as_bytes());
            root.update(payload.as_bytes());
        }
        times.push(r.us);
        emit(
            json!({"series":"output.list","state":state,"page":times.len(),
            "rows":rows.len(),"high_water":high,"us":r.us,"remaining":expected.len()}),
        );
        cursor = r.body.get("cursor").cloned();
        if cursor.is_none() {
            let last = rows.last().ok_or("no final effect")?;
            let latest = &snapshot["latest"];
            check(
                latest["effect"] == last["key"]
                    && latest["decision"] == last["decision"]
                    && latest["payload_digest"] == last["payload_digest"]
                    && latest["ack_seq"] == last["ack_seq"],
                "handoff does not describe the latest acknowledged delivery",
            )?;
            break;
        }
        if times.len() == 72 {
            // Interleave a distinct read. The next child must resume from
            // its cursor without skipping or repeating any old delivery.
            let h = cli.ok("health.get", json!({"args":{}}))?;
            emit(json!({"interleaved_after":72,"state":h["state"]}));
        }
    }
    check(expected.is_empty(), "missing effect")?;
    emit(summary(
        &format!("output.list/{state}"),
        times,
        None,
        json!({"count":count,"keys_and_payloads":format!("{:x}",root.finalize())}),
    ));
    Ok(())
}

/// Initial handoff: the latest answer through project.open and --handoff.
/// Works on a private copy so the source image is never changed.
fn open(bin: &Path, image: &Path, project: &str, n: usize, volume: bool) -> R<()> {
    let proof = if volume {
        let path = image.parent().ok_or("volume parent")?.join("proof.json");
        let proof: V = serde_json::from_slice(&fs::read(path)?)?;
        volume_clock(&proof, project)?;
        Some(proof)
    } else {
        None
    };
    let parent = image.parent().ok_or("image parent")?.join("measure-open");
    fs::create_dir_all(&parent)?;
    let copy = fresh(&parent, "open")?;
    let status = Command::new("cp")
        .arg("-a")
        .arg(image)
        .arg(&copy)
        .status()?;
    check(status.success(), "copy image")?;
    let mut cli = Cli {
        bin: bin.to_owned(),
        home: copy.clone(),
        seq: 0,
        project: Some(project.to_owned()),
    };
    let mut series = vec![];
    let opened = cli.ok("project.open", json!({"args":{}}))?;
    emit(
        json!({"image":image.display().to_string(),"project":project,
        "state":opened["state"],"revision":opened["revision"],
        "home_bytes":du(&copy)}),
    );
    for state in ["stopped", "active"] {
        let run = if state == "active" {
            let Some(ref p) = proof else { break };
            let clock = volume_clock(p, project)?;
            let template = if project == "P" {
                "two-events/1"
            } else {
                "watch/1"
            };
            check(
                opened["state"] == "Stopped"
                    && opened["effective"]["template"] == template
                    && opened["revision"] == "R1"
                    && opened["run"] == "run-1",
                "only freshly restored synthetic volumes may be started",
            )?;
            let launch = cli.planned(
                "run.start",
                json!({"revision":opened["revision"],
                "worker_grant":opened["worker_grant"],"mode":"continuous",
                "launch":"detached","clock":clock}),
                true,
            )?;
            Some(launch["run"].clone())
        } else {
            None
        };
        let result = (|| -> R<()> {
            let health = cli.ok("health.get", json!({"args":{}}))?;
            check(
                health["state"] == if run.is_some() { "Running" } else { "Stopped" },
                "wrong runtime state",
            )?;
            let args = json!({"args":{"revision":{"view":"current-handoff"}}});
            let scoped = cli.ok("project.open", args.clone())?;
            let view = &scoped["guides"];
            let snapshot = &view["snapshot"];
            check(
                view["project"] == project
                    && view["state"] == health["state"]
                    && snapshot["high_water"].is_u64()
                    && snapshot["revision"] == opened["revision"]
                    && snapshot["generation"] == health["generation"],
                "not the requested handoff",
            )?;
            emit(json!({"state":state,"snapshot":snapshot}));
            for (label, handoff) in [("project.open", false), ("handoff", true)] {
                for temp in ["warm", "cold"] {
                    let mut us = vec![];
                    if temp == "warm" {
                        let (_, exit, ok) = timed_open(&mut cli, &args, handoff, view)?;
                        check(ok && exit == Some(0), "warmup failed")?;
                    }
                    for i in 0..n {
                        let method = (temp == "cold").then(|| {
                            cold(&[
                                bin,
                                &copy.join("owner.redb"),
                                &copy.join("history"),
                                &copy.join("projects").join(project).join("working.json"),
                            ])
                        });
                        let (t, exit, ok) = timed_open(&mut cli, &args, handoff, view)?;
                        emit(
                            json!({"series":format!("open/{label}/{state}/{temp}"),"i":i,"us":t,"exit":exit,"ok":ok,"cold_method":method}),
                        );
                        check(ok && exit == Some(0), "failed open or handoff")?;
                        us.push(t);
                    }
                    series.push((format!("open/{label}/{state}/{temp}"), us));
                }
            }
            if let Some(ref p) = proof {
                ledger(&mut cli, state, p, snapshot)?;
            }
            Ok(())
        })();
        if let Some(id) = run {
            let stopped = cli.ok(
                "run.stop",
                json!({"args":{"run":id,"reason":"volume measurements complete"}}),
            )?;
            check(stopped["state"] == "Stopped", "stop not confirmed")?;
            emit(json!({"stopped":true,"checkpoint":stopped["checkpoint"]}));
        }
        result?;
    }
    for (name, us) in series {
        emit(summary(
            &name,
            us,
            Some(("p95", 1_000_000)),
            json!({"path":"CLI spawn through exit","image":image.display().to_string()}),
        ));
    }
    fs::remove_dir_all(copy)?;
    Ok(())
}
fn timed_open(cli: &mut Cli, args: &V, handoff: bool, expected: &V) -> R<(u64, Option<i32>, bool)> {
    let matches = |actual: &V| {
        actual["snapshot"] == expected["snapshot"]
            && actual["project"] == expected["project"]
            && actual["state"] == expected["state"]
            && actual["files"]["BOT-HANDOFF.md"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
    };
    if !handoff {
        let a = cli.raw("project.open", args.clone(), &[])?;
        return Ok((
            a.us,
            a.exit,
            a.body["status"] == "ok" && matches(&a.body["result"]["guides"]),
        ));
    }
    let start = Instant::now();
    let out = Command::new(&cli.bin)
        .env_clear()
        .env("BOTCORE_HOME", &cli.home)
        .args(["--handoff", cli.project.as_deref().unwrap_or("P")])
        .stdin(Stdio::null())
        .output()?;
    Ok((
        start.elapsed().as_micros() as u64,
        out.status.code(),
        out.status.success() && matches(&serde_json::from_slice(&out.stdout)?),
    ))
}
fn du(p: &Path) -> u64 {
    let Ok(meta) = p.symlink_metadata() else {
        return 0;
    };
    if meta.is_dir() {
        fs::read_dir(p)
            .map(|rd| rd.flatten().map(|e| du(&e.path())).sum())
            .unwrap_or(0)
    } else {
        meta.len()
    }
}

/// First response growth: bytes and time of system.discover.
fn discovery(bin: &Path, n: usize) -> R<()> {
    let parent = env::temp_dir().join(format!("measure-discovery-{}", stamp()));
    fs::create_dir_all(&parent)?;
    let mut cli = Cli {
        bin: bin.to_owned(),
        home: parent.join("home"),
        seq: 0,
        project: None,
    };
    let mut us = vec![];
    let full = cli.raw("system.discover", json!({"args":{}}), &[])?;
    check(full.body["status"] == "ok", "full discovery unavailable")?;
    let registered = full.body["result"]["capabilities"]
        .as_array()
        .ok_or("registry")?
        .len();
    emit(json!({"profile":"full","bytes":full.bytes,"operations_registered":registered}));
    let mut bytes = 0usize;
    let mut ops = 0;
    for i in 0..n {
        let a = cli.raw(
            "system.discover",
            json!({"args":{
                "profile":"start","goal":"build a bot team","mode":"delegate","free_only":true
            }}),
            &[],
        )?;
        check(a.body["status"] == "ok", &a.body.to_string())?;
        bytes = bytes.max(a.bytes);
        ops = a.body["result"]["start"]["operations"]["total"]
            .as_u64()
            .ok_or("operation count")?;
        check(
            ops > 0 && ops <= registered as u64,
            "invalid operation count",
        )?;
        emit(json!({"series":"discovery","i":i,"us":a.us,"bytes":a.bytes}));
        us.push(a.us);
    }
    emit(
        json!({"profile":"start","discovery_bytes":bytes,"operations_listed":ops,"target_bytes":8192,
        "bytes_disposition":if bytes <= 8192 && n > 0 {"passed"} else {"failed"}}),
    );
    emit(summary(
        "discovery",
        us,
        None,
        json!({"path":"CLI spawn through exit"}),
    ));
    let _ = fs::remove_dir_all(parent);
    Ok(())
}

/// One idle worker for a bounded window. Counts wakes and work per wake from
/// the worker's own counters and /proc. Measured time, never uptime.
fn idle(bin: &Path, parent: &Path, secs: u64, poll_ms: u64) -> R<()> {
    let home = fresh(parent, "idle")?;
    let mut cli = Cli {
        bin: bin.to_owned(),
        home: home.clone(),
        seq: 0,
        project: None,
    };
    let p = cli.create(poll_ms)?;
    let pid = cli.start(&p["revision"], &p["worker_grant"])?;
    let worker = Proc(PathBuf::from(format!("/proc/{pid}")));
    // Let the first full scan and heartbeat pass, then open the window.
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let a = worker.stat()?;
    let t = Instant::now();
    std::thread::sleep(Duration::from_secs(secs));
    let window_us = t.elapsed().as_micros() as u64;
    let b = worker.stat()?;
    let stopped = cli.stop()?;
    let activity: V = serde_json::from_slice(&fs::read(home.join("last-activity"))?)?;
    let d = delta(&a, &b);
    emit(
        json!({"series":"idle","pid":pid,"poll_ms":poll_ms,"window_us":window_us,
        "label":"bounded measured window, not uptime","start":a,"end":b,"delta":d,
        "activity_at_stop":activity["activity"],"stop":stopped["state"]}),
    );
    let cpu_ns = d["on_cpu_ns"].as_u64().unwrap_or(0);
    let wakes = d["voluntary_ctxt_switches"].as_u64().unwrap_or(0).max(1);
    // Percent of one CPU, rounded up so a slight overrun cannot pass.
    let ppm = (u128::from(cpu_ns) * 1_000_000).div_ceil(u128::from(window_us) * 1000);
    emit(
        json!({"series":"idle/summary","window_us":window_us,"on_cpu_ns":cpu_ns,
        "cpu_percent_of_one":format!("{}.{:04}", ppm / 10_000, ppm % 10_000),
        "voluntary_wakes":wakes,"on_cpu_ns_per_wake":cpu_ns / wakes,
        "syscalls_rw_per_wake":(d["syscr"].as_u64().unwrap_or(0)+d["syscw"].as_u64().unwrap_or(0)) as f64 / wakes as f64,
        "rchar_per_wake":d["rchar"].as_u64().unwrap_or(0) / wakes,
        "budget":"2% of one CPU = 20,000,000 ns per second of window",
        "disposition":if ppm <= 20_000 {"passed"} else {"failed"}}),
    );
    Ok(())
}

fn main() -> R<()> {
    let a: Vec<String> = env::args().collect();
    check(
        a.len() >= 3,
        "measure BIN env|status|open|volume|discovery|idle ...",
    )?;
    let bin = fs::canonicalize(&a[1])?;
    let arg = |i: usize| a.get(i).map(String::as_str).ok_or("missing argument");
    let scratch = env::temp_dir();
    emit(json!({"environment":environment(&bin, &scratch)?,"command":a[2..]}));
    match a[2].as_str() {
        "env" => Ok(()),
        "status" => status(&bin, Path::new(arg(3)?), arg(4)?.parse()?),
        "open" | "volume" => open(
            &bin,
            &fs::canonicalize(arg(3)?)?,
            arg(4)?,
            arg(5)?.parse()?,
            a[2] == "volume",
        ),
        "discovery" => discovery(&bin, arg(3)?.parse()?),
        "idle" => idle(
            &bin,
            Path::new(arg(3)?),
            arg(4)?.parse()?,
            a.get(5).map_or(Ok(1000), |s| s.parse())?,
        ),
        _ => Err("unknown measurement".into()),
    }
}

#[test]
fn nearest_rank_counts_every_issued_sample() {
    let v: Vec<u64> = (1..=100).collect();
    assert_eq!(rank(&v, 95), 95);
    assert_eq!(rank(&v, 99), 99);
    assert_eq!(rank(&[7], 95), 7);
    let s = summary("x", (1..=20).rev().collect(), Some(("p95", 18)), V::Null);
    assert_eq!(s["p95"], 19);
    assert_eq!(s["disposition"], "failed");
    let s = summary("x", (1..=20).collect(), Some(("p95", 19)), V::Null);
    assert_eq!(s["disposition"], "passed");
}

#[test]
fn active_volume_measurements_reject_unknown_or_unrestored_images() {
    let mut proof = json!({"intake":"Mixed","inputs":43200,"acknowledged":43200,
        "inactive":true,"reader":true,"snapshot":{"state_root":"one"},"restore":{"state_root":"one"}});
    assert_eq!(volume_clock(&proof, "Cobalt").unwrap(), "utc");
    assert!(volume_clock(&proof, "other").is_err());
    proof["restore"]["state_root"] = json!("other");
    assert!(volume_clock(&proof, "Cobalt").is_err());
    proof["restore"]["state_root"] = json!("one");
    proof["intake"] = json!("Reference");
    assert!(volume_clock(&proof, "P").is_err());
    proof["acknowledged"] = json!(86400);
    assert_eq!(volume_clock(&proof, "P").unwrap(), "practice");
}
