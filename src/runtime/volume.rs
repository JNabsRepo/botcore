//! Opt-in Linux practice workload. Use the same test binary, reader and
//! BC_VOLUME_DIR for BC_BOUNDARIES=1000, then BC_BOUNDARIES=43200.
//! The clock and worker loop are driven here. No polling sleeps or mailbox.
//! 4096 bytes are sealed per arrival, including JSON whitespace. The actual
//! persisted footprint is measured independently. Keep each private home local.
#![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
use super::*;
use std::{
    os::unix::fs::{DirBuilderExt, MetadataExt},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Default)]
struct Progress {
    stage: &'static str,
    issued: u64,
    captured: u64,
    decided: u64,
    acknowledged: u64,
    reader: Option<std::process::Child>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Intake {
    Reference,
    Folder,
    Submit,
    Mixed,
}
impl Intake {
    fn id(self) -> &'static str {
        if self == Self::Reference {
            "P"
        } else {
            "Cobalt"
        }
    }
    fn fanout(self) -> u64 {
        if self == Self::Reference { 2 } else { 1 }
    }
    fn file_count(self, n: u64) -> u64 {
        match self {
            Self::Mixed => n.div_ceil(2),
            Self::Submit => 0,
            _ => n,
        }
    }
    fn via_file(self, n: u64) -> bool {
        self.file_count(n) > self.file_count(n - 1)
    }
    fn minute(self, n: u64) -> u64 {
        if self == Self::Reference {
            n
        } else {
            1700000000000 + n * 60000
        }
    }
    fn seal(self, n: u64) -> Vec<u8> {
        if self == Self::Reference {
            return seal(n);
        }
        let r = json!({"schema":"bc.observation/1","event":"LanternRegatta","station":"WesternBuoy","source":"BeaconOffice","measure":"flags","unit":"count","source_record":format!("v{n}"),"source_rev":"1","value":23,"status":"final","published":self.minute(n)-1000,"provenance":"fictional"});
        let mut bytes = serde_json::to_vec(&r).unwrap();
        assert!(bytes.len() <= 4096);
        bytes.resize(4096, b' ');
        bytes
    }
}
struct Trial {
    intake: Intake,
    base: PathBuf,
    root: PathBuf,
    start: Instant,
    progress: Mutex<Progress>,
    done: AtomicBool,
}
fn kib(text: &str, field: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix(field))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}
fn disk(p: &Path) -> (u64, u64) {
    let m = p.symlink_metadata().unwrap();
    if !m.is_dir() {
        return (m.len(), m.blocks() * 512);
    }
    fs::read_dir(p)
        .unwrap()
        .fold((0, m.blocks() * 512), |(a, b), e| {
            let (x, y) = disk(&e.unwrap().path());
            (a + x, b + y)
        })
}
impl Trial {
    fn stage(&self, stage: &'static str) {
        self.progress.lock().unwrap().stage = stage;
    }
    fn mark(&self, what: &str) {
        let (bytes, allocated) = disk(&self.root);
        let p = self.progress.lock().unwrap();
        eprintln!(
            "{} elapsed_ms={} stage={} issued={} captured={} decided={} acknowledged={} home_bytes={} allocated={} db_bytes={} free={}",
            what,
            self.start.elapsed().as_millis(),
            p.stage,
            p.issued,
            p.captured,
            p.decided,
            p.acknowledged,
            bytes,
            allocated,
            self.root
                .join("owner.redb")
                .metadata()
                .map_or(0, |m| m.len()),
            data::free_bytes(&self.root).unwrap_or_default()
        );
    }
    // A separate sampler covers large allocations during reload, checkpoint,
    // restore and the independent reader too. Stop this isolated test process
    // if a limit is crossed. Never let the next stage run after a guard trip.
    fn sample(&self, file: &mut File, report: bool) {
        let own = fs::read_to_string("/proc/self/status").unwrap_or_default();
        let avail = kib(
            &fs::read_to_string("/proc/meminfo").unwrap_or_default(),
            "MemAvailable:",
        )
        .unwrap_or(0);
        let free = data::free_bytes(&self.root).unwrap_or(0);
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        let child = p
            .reader
            .as_ref()
            .and_then(|c| fs::read_to_string(format!("/proc/{}/status", c.id())).ok())
            .unwrap_or_default();
        let rss = kib(&own, "VmRSS:").unwrap_or(u64::MAX / 2);
        let reader = kib(&child, "VmRSS:").unwrap_or(0);
        let hwm = kib(&own, "VmHWM:").unwrap_or(0);
        let fail = rss + reader > 400 * 1024
            || hwm > 400 * 1024
            || avail < 460 * 1024
            || free < 512 * 1024 * 1024;
        if report || fail {
            // Linux x86-64 /proc exports user, system and waited-child ticks
            // in USER_HZ (100/s). Skip the variable-length comm field.
            let stat = fs::read_to_string("/proc/self/stat").unwrap();
            let cpu: u64 = stat
                .rsplit_once(')')
                .unwrap()
                .1
                .split_whitespace()
                .skip(11)
                .take(4)
                .map(|v| v.parse::<u64>().unwrap())
                .sum();
            let row = json!({"elapsed_ms":self.start.elapsed().as_millis(),"phase":p.stage,"issued":p.issued,"captures":p.captured,
                "decisions":self.intake.fanout()*p.decided,"acks":p.acknowledged,"rss_kib":rss,"hwm_kib":hwm,"reader_kib":reader,
                "mem_available_kib":avail,"free_bytes":free,"db_bytes":self.root.join("owner.redb").metadata().map_or(0,|m|m.len()),
                "cpu_s":cpu as f64/100.0,"open_fds":fs::read_dir("/proc/self/fd").map_or(0,|it|it.count()),
                "guard_failed":fail});
            if fail {
                if let Some(c) = p.reader.as_mut() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                eprintln!("VOLUME_HOLD {row}");
                let _ = writeln!(file, "{row}");
                let _ = file.sync_all();
                std::process::exit(86);
            }
            writeln!(file, "{row}").unwrap();
        }
    }
    fn owner(&self, project: &str, op: &'static str, args: Value) -> Value {
        self.stage(op);
        let start = Instant::now();
        let mut q = request(project, op, args);
        if registry::lookup(op).unwrap().planned() {
            let mut p = json!({"target":"practice-root","operation":op,"proposed":q["args"]});
            if !project.is_empty() {
                p["base"] = json!(1);
                p["target"] = json!("R1");
                q["expected_rev"] = json!(1);
            }
            let result = self.owner(project, "plan.create", p);
            q["plan"] = result["plan"].clone();
            self.stage(op);
        }
        let reply = Core::owner(&self.root).call(op, q);
        eprintln!(
            "op={op} project={project} elapsed_us={} status={} error={}",
            start.elapsed().as_micros(),
            reply["status"],
            reply["error"]
        );
        assert_eq!(reply["status"], "ok", "{reply}");
        reply["result"].clone()
    }
}
fn request(project: &str, op: &str, args: Value) -> Value {
    let mut q = json!({"api":1,"op":op,"args":args,"key":uid(),"request_id":uid()});
    if !project.is_empty() {
        q["project"] = json!(project);
    }
    q
}
fn fingerprint(path: &Path) -> String {
    let mut file = File::open(path).unwrap();
    let mut sha = Sha256::new();
    let mut buf = [0u8; 16384];
    loop {
        let n = file.read(&mut buf).unwrap();
        if n == 0 {
            return format!("{:x}", sha.finalize());
        }
        sha.update(&buf[..n]);
    }
}
fn database(root: &Path) -> Database {
    Database::builder()
        .set_cache_size(8 * 1024 * 1024)
        .open(root.join("owner.redb"))
        .unwrap()
}
fn check(s: &Value, n: u64, intake: Intake) {
    assert_eq!(s["minute"], intake.minute(n));
    assert_eq!(
        history::count(s, "observations") + s["observations"].as_array().unwrap().len(),
        n as usize
    );
    for (key, rows) in [
        ("captured", intake.file_count(n)),
        ("deliveries", n),
        ("dead", 0),
        ("pending", 0),
        ("decisions", intake.fanout() * n),
        ("effects", intake.fanout() * n),
    ] {
        assert_eq!(
            history::count(s, key) + s[key].as_object().unwrap().len(),
            rows as usize,
            "{key}"
        );
    }
    assert!(
        s["effects"]
            .as_object()
            .unwrap()
            .values()
            .all(|e| e["state"] == "acknowledged")
    );
    assert!(
        s["captured"]
            .as_object()
            .unwrap()
            .values()
            .all(|e| e["receipt"]["disposition"] == "accepted")
    );
    assert_eq!(num(&s["source_backlog"]), 0);
}
fn seal(m: u64) -> Vec<u8> {
    let mut row = domain::scenario(if m % 2 == 1 { "C" } else { "H" }).unwrap();
    row["source_record"] = json!(format!("v{m}"));
    row["published"] = json!(m - 1);
    row["received"] = json!(m);
    let mut b = serde_json::to_vec(&row).unwrap();
    assert!(b.len() <= 4096);
    b.resize(4096, b' ');
    b
}

fn drive(t: &Trial, n: u64) -> Value {
    let root = &t.root;
    let project = t.intake.id();
    let reference = t.intake == Intake::Reference;
    t.owner(
        "",
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let draft = if reference {
        json!({"template":"two-events/1","source":{"poll_ms":1000}})
    } else {
        json!({"template":"watch/1","project":project,"free_only":true,"source":{"poll_ms":1000},"watch":{"event":"LanternRegatta","station":"WesternBuoy","source":"BeaconOffice","measure":"flags","unit":"count"},"rule":{"op":"gte","target":23}})
    };
    let created = t.owner(
        "",
        "project.create",
        json!({"root":"practice-root","draft":draft}),
    );
    assert_eq!(created["project"], project);
    assert_eq!(
        created["lock"],
        if reference { "practice-v1" } else { "watch-v1" }
    );
    if !reference {
        t.owner(project,"rights.record",json!({"target":"source","grant":{"local":true,"transfer":true},"reason":"Owner generated single event fictional volume records"}));
    }
    let args = json!({"revision":created["revision"],"worker_grant":created["worker_grant"],"mode":"continuous","clock":if reference {"practice"} else {"utc"},"launch":"foreground"});
    let plan = t.owner(
        project,
        "plan.create",
        json!({"target":"R1","operation":"run.start","base":1,"proposed":args}),
    );
    let mut q = request(project, "run.start", args);
    q["expected_rev"] = json!(1);
    q["plan"] = plan["plan"].clone();
    registry::envelope("run.start", &q).unwrap();
    let _guard = lock(root).unwrap();
    _guard.try_lock().unwrap();
    let mut db = database(root);
    let mut w = load(root, &db).unwrap();
    t.stage("run.start");
    // Reserve through the handler without spawning a worker from a test exe.
    let started = execute(root, &db, &mut w, "owner", &q).unwrap();
    assert_eq!(started["result"]["state"], "Starting");
    let s = &mut w["projects"][project];
    assert_eq!(s["generation"], 1);
    assert!(s["token"].is_string());
    s["token"] = Value::Null;
    s["state"] = s["desired"].clone();
    assert_eq!(s["state"], "Running");
    let start_seq = num(&s["seq"]);
    save(root, &db, &w).unwrap();
    let dir = root.join("projects").join(project);
    let mut raw = File::create_new(t.base.join("minutes.tsv")).unwrap();
    writeln!(raw,"minute\tready_unix_us\tcapture_commit_us\tdecision_commit_us\tdecision_write_us\tjournal_return_us\tack_commit_us\tinput_sha256").unwrap();
    let mut inputs = Sha256::new();
    let mut index = history::Index::default();
    t.mark("begin");
    for m in 1..=n {
        let bytes = t.intake.seal(m);
        let boundary = t.intake.minute(m);
        let folder = t.intake.via_file(m);
        inputs.update(&bytes);
        let hash_in = hash(&bytes);
        let name = format!("v{m}.json");
        let path = dir.join("inbox").join(&name);
        {
            let mut p = t.progress.lock().unwrap();
            p.stage = "seal";
            p.issued = m;
        }
        data::allowed(root, &w["projects"][project], "input.submit").unwrap();
        if folder {
            publish(&path, &bytes, false).unwrap();
        }
        let ready = micros();
        let clock = Instant::now();
        t.stage("scan");
        let s = &mut w["projects"][project];
        let mut batch = windows::Window::begin(s);
        if !reference {
            domain::TEST_ARRIVAL.set(Some(boundary));
        }
        if folder {
            assert!(scan(&dir, s, None, &mut batch, &index).unwrap());
            assert_eq!(s["captured"][&name]["receipt"]["disposition"], "accepted");
            assert_eq!(s["captured"][&name]["hash"], hash_in);
        } else {
            // Same indexed admission, receipt and durable windows as the worker.
            // No CLI, transport, request-key or plan processing in this accelerated cut.
            let row = registry::parse(&bytes).unwrap();
            let key = format!("v{m}");
            let raw = digest(&row);
            s["seq"] = json!(num(&s["seq"]) + 1);
            let receipt = capture_indexed(s, &key, row, &raw, &index).unwrap();
            assert_eq!(receipt["disposition"], "accepted");
            tick(s, "input.submit", receipt);
        }
        if !reference {
            assert_eq!(s["pending"][format!("v{m}")], boundary);
        }
        t.stage("capture.commit");
        batch.commit(root, &db, &w, project).unwrap();
        let captured = clock.elapsed().as_micros();
        t.progress.lock().unwrap().captured = m;
        t.stage("decide");
        let s = &mut w["projects"][project];
        let batch = windows::Window::begin(s);
        s["seq"] = json!(num(&s["seq"]) + 1);
        let answer = decide(s, boundary).unwrap();
        tick(s, "decision", answer);
        if !reference {
            s["pending"] = json!({});
        }
        t.stage("decision.commit");
        let write = Instant::now();
        batch.commit(root, &db, &w, project).unwrap();
        let (committed, write_us) = commit_times(clock, write, Instant::now());
        t.progress.lock().unwrap().decided = m;
        t.stage("journal");
        let s = &mut w["projects"][project];
        let batch = windows::Window::begin(s);
        assert!(project_effects(&dir, s).unwrap());
        let journal = clock.elapsed().as_micros();
        t.stage("ack.commit");
        batch.commit(root, &db, &w, project).unwrap();
        let ack = clock.elapsed().as_micros();
        t.progress.lock().unwrap().acknowledged = t.intake.fanout() * m;
        writeln!(
            raw,
            "{m}\t{ready}\t{captured}\t{committed}\t{write_us}\t{journal}\t{ack}\t{hash_in}"
        )
        .unwrap();
        t.stage("validate");
        let s = &w["projects"][project];
        for (prefix, verdict) in [("d", "YES"), ("field", if m == 1 { "WAIT" } else { "NO" })] {
            if !reference && prefix == "field" {
                continue;
            }
            let id = format!("{prefix}-{boundary}");
            let key = digest(&json!([project, "run-1", id, "journal", "R1"]));
            let row = &s["decisions"][&id];
            assert_eq!(row["verdict"], verdict);
            assert_eq!(s["effects"][&key]["state"], "acknowledged");
            assert_eq!(
                fs::read(dir.join("journal").join(format!("{key}.json"))).unwrap(),
                row.to_string().as_bytes()
            );
        }
        t.stage("rotation");
        history::checkpoint(root, &db, &mut w, project).unwrap();
        index.sync(root, &w["projects"][project]).unwrap();
        let s = &w["projects"][project];
        assert!(s["commits"].as_array().unwrap().len() < 1024);
        // Sender discards its sealed file only after durable acknowledgement.
        if folder {
            fs::remove_file(path).unwrap();
        }
        if m % 500 == 0 || m == n {
            t.mark("progress");
        }
        if m == 1000 || m % 5000 == 0 || m == n {
            t.stage("reopen");
            let head = s["head"].clone();
            let observation_root = s["observation_root"].clone();
            drop(w);
            drop(db);
            let start = Instant::now();
            db = database(root);
            w = load(root, &db).unwrap();
            index = history::Index::default();
            index.sync(root, &w["projects"][project]).unwrap();
            let elapsed = start.elapsed().as_micros();
            let s = &w["projects"][project];
            assert_eq!(s["head"], head);
            assert_eq!(s["observation_root"], observation_root);
            assert_eq!(s["seq"], start_seq + (2 + t.intake.fanout()) * m);
            check(s, m, t.intake);
            eprintln!(
                "in_process_reopen_us={elapsed} minute={m} head={head} observation_root={observation_root} cache=uncontrolled"
            );
        }
    }
    raw.sync_all().unwrap();
    assert_eq!(
        fs::read_dir(dir.join("journal")).unwrap().count(),
        (t.intake.fanout() * n) as usize
    );
    // Keep the logically running image only after dropping all database
    // handles. Later drills operate on disposable copies of this image.
    drop(w);
    drop(db);
    let path = t.base.join("interrupted");
    fs::create_dir(&path).unwrap();
    fs::copy(root.join("owner.redb"), path.join("owner.redb")).unwrap();
    eprintln!(
        "interrupt_db_sha256={}",
        fingerprint(&path.join("owner.redb"))
    );
    db = database(root);
    w = load(root, &db).unwrap();
    t.stage("run.stop");
    let stop = request(
        project,
        "run.stop",
        json!({"run":"run-1","reason":"logical volume complete"}),
    );
    registry::envelope("run.stop", &stop).unwrap();
    let start = Instant::now();
    let reply = execute(root, &db, &mut w, "owner", &stop).unwrap();
    let result = &reply["result"];
    assert_eq!(result["state"], "Stopped");
    assert!(result["checkpoint"].is_string());
    assert_eq!(result["pending"], json!({}));
    eprintln!(
        "stop_us={} checkpoint={} seq={} inputs_sha256={:x}",
        start.elapsed().as_micros(),
        result["checkpoint"],
        reply["seq"],
        inputs.finalize()
    );
    t.mark("stopped");
    json!({"seq":reply["seq"],"checkpoint":result["checkpoint"],"head":w["projects"][project]["head"]})
}

fn explain(t: &Trial, id: &str, n: u64) -> Vec<String> {
    let mut answers = vec![];
    for m in [1, 65, n / 2, n] {
        for (prefix, first) in [("d", 1), ("field", 2)] {
            if t.intake != Intake::Reference && prefix == "field" {
                continue;
            }
            let minute = t.intake.minute(m);
            let d = format!("{prefix}-{minute}");
            // The full authored month exceeds one API-1 transport envelope.
            // Recount every supporting reference, binding pages to one decision.
            if t.intake != Intake::Reference && m > 30_000 {
                let mut offset = 0;
                let mut commitment = None;
                loop {
                    let page=t.owner(id,"decision.explain",json!({"decision":d,"view":{"detail":"page","minute":minute,"offset":offset,"limit":5000}}));
                    let row = &page["minimal"];
                    let evidence = &row["evidence_window"];
                    assert_eq!(row["minute"], minute);
                    assert_eq!(row["verdict"], "YES");
                    assert_eq!(row["excluded"], json!({}));
                    assert_eq!(evidence["visible_total"], m);
                    assert_eq!(evidence["used_total"], m);
                    assert_eq!(evidence["offset"], offset);
                    let hash = st(&evidence["decision_digest"]);
                    assert_eq!(hash.len(), 64);
                    assert_eq!(commitment.get_or_insert_with(|| hash.to_owned()), hash);
                    let returned = num(&evidence["returned"]);
                    assert!((1..=5000).contains(&returned));
                    let expected = (offset + 1..=offset + returned)
                        .map(|k| format!("v{k}"))
                        .collect::<Vec<_>>();
                    assert_eq!(row["used"], json!(expected));
                    assert_eq!(row["visible"], row["used"]);
                    offset += returned;
                    if evidence["next_offset"].is_null() {
                        break;
                    }
                    assert_eq!(evidence["next_offset"], offset);
                }
                assert_eq!(offset, m);
                answers.push(commitment.unwrap());
                continue;
            }
            let result = t.owner(
                id,
                "decision.explain",
                json!({"decision":d,"view":{"minute":minute}}),
            );
            let expected = (first..=m)
                .step_by(t.intake.fanout() as usize)
                .map(|k| format!("v{k}"))
                .collect::<Vec<_>>();
            let minimal = &result["minimal"];
            assert_eq!(minimal["minute"], minute);
            assert_eq!(minimal["used"], json!(expected));
            assert_eq!(minimal["visible"], minimal["used"]);
            assert_eq!(minimal["excluded"], json!({}));
            assert_eq!(
                minimal["verdict"],
                if first == 1 {
                    "YES"
                } else if m == 1 {
                    "WAIT"
                } else {
                    "NO"
                }
            );
            assert_eq!(result["facts"], minimal["used"]);
            answers.push(digest(&result));
        }
    }
    answers
}

fn reader(t: &Trial, bin: &Path, snap: &Value, n: u64) {
    t.stage("reader");
    let file = t.base.join("decode.json");
    let mut cmd = Command::new(bin);
    cmd.env_clear()
        .arg(t.root.join("files/copy"))
        .args([
            st(&snap["signer"]),
            st(&snap["manifest"]),
            t.intake.id(),
            t.intake.id(),
            &snap["through"].to_string(),
            "0",
            "practice",
            "clear",
        ])
        .stdin(Stdio::null())
        .stdout(File::create_new(&file).unwrap());
    let start = Instant::now();
    t.progress.lock().unwrap().reader = Some(cmd.spawn().unwrap());
    loop {
        {
            let mut p = t.progress.lock().unwrap();
            if let Some(exit) = p.reader.as_mut().unwrap().try_wait().unwrap() {
                p.reader = None;
                drop(p);
                assert!(exit.success(), "reader {exit}");
                break;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    eprintln!(
        "reader_ms={} sha256={}",
        start.elapsed().as_millis(),
        fingerprint(&file)
    );
    let report: Value = serde_json::from_reader(File::open(file).unwrap()).unwrap();
    for k in ["state_root", "commit_root", "through"] {
        assert_eq!(report[k], snap[k]);
    }
    assert_eq!(report["inputs"]["accepted"], n);
    assert_eq!(report["inputs"]["duplicate"], 0);
    assert_eq!(report["decisions_replayed"], t.intake.fanout() * n);
    assert_eq!(report["effects"]["acknowledged"], t.intake.fanout() * n);
    assert_eq!(report["effects"]["pending"], 0);
    assert_eq!(report["receipt_complete"], true);
}

fn restore(t: &Trial, n: u64, bin: &Path) -> Value {
    let cut = drive(t, n);
    let status = t.owner(t.intake.id(), "health.get", json!({}));
    assert_eq!(status["state"], "Stopped");
    assert_eq!(status["checkpoint"], cut["checkpoint"]);
    assert_eq!(status["head"], cut["head"]);
    assert_eq!(status["pending_effects"], 0);
    assert_eq!(status["backlog"], 0);
    let before = explain(t, t.intake.id(), n);
    let snap = t.owner(
        t.intake.id(),
        "snapshot.create",
        json!({"purpose":"practice"}),
    );
    assert_eq!(snap["through"], cut["seq"]);
    assert_eq!(snap["excluded"], json!([]));
    eprintln!("snapshot={snap}");
    t.mark("snapshot");
    let verified = t.owner(
        t.intake.id(),
        "snapshot.verify",
        json!({"snapshot":snap["snapshot"],"depth":"semantic"}),
    );
    assert_eq!(verified["integrity"], "verified");
    assert_eq!(verified["state_root"], snap["state_root"]);
    assert_eq!(
        verified["withdrawal_check"]["record"]["manifest"],
        snap["manifest"]
    );
    assert_eq!(verified["diff"], json!([]));
    assert_eq!(verified["missing"], json!([]));
    let backup = t.owner(
        t.intake.id(),
        "backup.create",
        json!({"snapshot":snap["snapshot"],"dest":"copy"}),
    );
    assert_eq!(backup["manifest"], snap["manifest"]);
    assert_eq!(backup["verified"], true);
    assert_eq!(backup["losses"], json!([]));
    reader(t, bin, &snap, n);
    let restored = t.owner(
        "",
        "backup.restore",
        json!({"backup":"copy","binding":"local","dest":"new"}),
    );
    assert_eq!(restored["report"]["state_root"], snap["state_root"]);
    assert_eq!(restored["missing"], json!([]));
    let open = t.owner("new", "project.open", json!({}));
    assert_eq!(open["state"], "Stopped");
    assert!(open["worker_grant"].is_null());
    let status = t.owner("new", "health.get", json!({}));
    assert_eq!(status["checkpoint"], cut["checkpoint"]);
    assert_eq!(status["head"], cut["head"]);
    assert_eq!(status["last_durable_seq"], cut["seq"]);
    assert_eq!(status["desired"], "Stopped");
    assert_eq!(status["pending_effects"], 0);
    assert_eq!(status["backlog"], 0);
    assert_eq!(before, explain(t, "new", n));
    t.stage("restored.reopen");
    let _guard = lock(&t.root).unwrap();
    _guard.try_lock().unwrap();
    let db = database(&t.root);
    let w = load(&t.root, &db).unwrap();
    let old = &w["projects"][t.intake.id()];
    let new = &w["projects"]["new"];
    check(new, n, t.intake);
    assert_eq!(new["_history"], old["_history"]);
    assert_eq!(new["offline"], true);
    assert_eq!(new["generation"], 2);
    for k in [
        "observations",
        "captured",
        "records",
        "deliveries",
        "effects",
        "decisions",
    ] {
        assert!(old[k] == new[k], "{k} changed across restore");
    }
    for k in ["traces", "commits"] {
        let saved = new[k].as_array().unwrap();
        assert_eq!(
            history::count(new, k) + saved.len(),
            num(&cut["seq"]) as usize
        );
        assert!(old[k].as_array().unwrap().starts_with(saved));
    }
    assert_eq!(
        fs::read_dir(t.root.join("projects/new/journal"))
            .unwrap()
            .count(),
        0
    );
    drop(w);
    drop(db);
    drop(_guard);
    t.mark("restored");
    let compact = t.owner(
        t.intake.id(),
        "lake.compact",
        json!({"snapshot":snap["snapshot"],"partitions":["all"]}),
    );
    eprintln!("compact={compact}");
    t.mark("compacted");
    json!({"intake":format!("{:?}",t.intake),"folder":t.intake.file_count(n),"direct_admission":n-t.intake.file_count(n),"inputs":n,"minutes":n,"sealed_bytes":4096*n,"historical_explanations":before,
        "decisions":t.intake.fanout()*n,"acknowledged":t.intake.fanout()*n,"snapshot":snap,"checkpoint":cut,"restore":restored["report"],
        "inactive":true,"reader":true,"compaction":compact,"independent_media":false})
}

#[test]
#[ignore = "Dedicated local scratch and independent Rust reader required"]
fn distinct_boundaries() {
    measure(Intake::Reference)
}
#[test]
#[ignore = "Separate private custom UTC month with its pinned independent reader"]
fn watch_boundaries() {
    measure(match std::env::var("BC_INTAKE").as_deref() {
        Ok("folder") => Intake::Folder,
        Ok("submit") => Intake::Submit,
        Ok("mixed") => Intake::Mixed,
        _ => panic!("BC_INTAKE must be folder, submit or mixed"),
    })
}
fn measure(intake: Intake) {
    let n = std::env::var("BC_BOUNDARIES")
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert!(matches!(n, 1000 | 43200) || (intake != Intake::Reference && n == 10000));
    let parent =
        fs::canonicalize(std::env::var_os("BC_VOLUME_DIR").expect("BC_VOLUME_DIR")).unwrap();
    let bin =
        fs::canonicalize(std::env::var_os("BC_TEST_READER").expect("BC_TEST_READER")).unwrap();
    let test = fingerprint(&std::env::current_exe().unwrap());
    let reader = fingerprint(&bin);
    let label = if intake == Intake::Reference {
        String::new()
    } else {
        format!("{intake:?}-")
    };
    let gate = parent.join(format!("{label}passed-1000-{test}-{reader}.json"));
    if n > 1000 {
        let proof: Value = serde_json::from_slice(
            &read(&gate, 65536).expect("complete the 1000-boundary restore first"),
        )
        .unwrap();
        assert_eq!(proof["test_sha256"], test);
        assert_eq!(proof["reader_sha256"], reader);
        assert_eq!(proof["minutes"], 1000);
        assert_eq!(proof["inactive"], true);
        assert_eq!(proof["reader"], true);
        assert!(proof["snapshot"]["state_root"].is_string());
        assert_eq!(
            proof["snapshot"]["state_root"],
            proof["restore"]["state_root"]
        );
    }
    let base = parent.join(format!("volume-{n}-{}", uid()));
    fs::DirBuilder::new().mode(0o700).create(&base).unwrap();
    let root = base.join("home");
    fs::create_dir(&root).unwrap();
    let t = Trial {
        intake,
        base,
        root,
        start: Instant::now(),
        progress: Mutex::new(Progress::default()),
        done: AtomicBool::new(false),
    };
    eprintln!(
        "intake={intake:?} start={} directory={} n={n} test={test} reader={reader} mode=accelerated poll_ms=1000 sleep=false",
        now(),
        t.base.display()
    );
    t.stage("startup");
    let mut samples = File::create_new(t.base.join("samples.jsonl")).unwrap();
    t.sample(&mut samples, true);
    let result = thread::scope(|scope| {
        let monitor = scope.spawn(|| {
            let mut last = Instant::now();
            while !t.done.load(Ordering::Acquire) {
                let report = last.elapsed() >= Duration::from_secs(1);
                t.sample(&mut samples, report);
                if report {
                    last = Instant::now();
                }
                thread::sleep(Duration::from_millis(20));
            }
            t.sample(&mut samples, true);
        });
        let result = std::panic::catch_unwind(|| restore(&t, n, &bin));
        t.done.store(true, Ordering::Release);
        monitor.join().unwrap();
        result
    });
    let mut proof = result.unwrap_or_else(|e| {
        t.mark("VOLUME_FAILED");
        std::panic::resume_unwind(e);
    });
    samples.sync_all().unwrap();
    proof["test_sha256"] = json!(test);
    proof["reader_sha256"] = json!(reader);
    proof["elapsed_ms"] = json!(t.start.elapsed().as_millis());
    publish(
        &t.base.join("proof.json"),
        proof.to_string().as_bytes(),
        false,
    )
    .unwrap();
    if n == 1000 && !gate.exists() {
        publish(&gate, proof.to_string().as_bytes(), false).unwrap();
    }
    eprintln!("VOLUME_VERIFIED {proof}");
}

#[test]
fn rc2_windows_convert_without_losing_old_evidence_or_future_clock_gates() {
    let root = std::env::temp_dir().join(uid());
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("projects")).unwrap();
    let mut s = project("P", json!({"template":"two-events/1","target":10}));
    install(&root, &mut s, None).unwrap();
    s["clock"] = json!("practice");
    s["run"] = json!("run-1");
    s["state"] = json!("Running");
    let db = Database::create(root.join("owner.redb")).unwrap();
    let mut w = json!({"projects":{"P":s}});
    save(&root, &db, &w).unwrap();
    let dir = root.join("projects/P");
    let mut index = history::Index::default();
    // Exercise the RC2 v1/base2 format, deliberately never rotating during writes.
    for m in 1..=256 {
        let s = &mut w["projects"]["P"];
        let mut batch = windows::Window::begin(s);
        let name = dir.join("inbox").join(format!("v{m}.json"));
        publish(&name, &seal(m), false).unwrap();
        assert!(scan(&dir, s, None, &mut batch, &index).unwrap());
        batch.commit(&root, &db, &w, "P").unwrap();
        let s = &mut w["projects"]["P"];
        let batch = windows::Window::begin(s);
        s["seq"] = json!(num(&s["seq"]) + 1);
        let writes = decide(s, m).unwrap();
        tick(s, "decision", writes);
        batch.commit(&root, &db, &w, "P").unwrap();
        let s = &mut w["projects"]["P"];
        let batch = windows::Window::begin(s);
        assert!(project_effects(&dir, s).unwrap());
        batch.commit(&root, &db, &w, "P").unwrap();
        fs::remove_file(name).unwrap();
    }
    let old = &w["projects"]["P"];
    let mut copy = load(&root, &db).unwrap();
    assert_eq!(history::pages(&copy["projects"]["P"]).len(), 1);
    let part = history::read_page(&root, &copy["projects"]["P"]["_history"][0]).unwrap();
    for k in [
        "commits",
        "traces",
        "effects",
        "observations",
        "decisions",
        "captured",
        "deliveries",
    ] {
        assert!(part[k] == old[k], "{k} changed");
    }
    save(&root, &db, &copy).unwrap();
    let tx = db.begin_read().unwrap();
    let state = tx.open_table(STATE).unwrap();
    assert!(state.get("v1").unwrap().is_none() && state.get("v3").unwrap().is_some());
    drop(state);
    drop(tx);
    let s = &mut copy["projects"]["P"];
    index.sync(&root, s).unwrap();
    let first: Value = serde_json::from_slice(&seal(1)).unwrap();
    assert_eq!(
        capture_indexed(s, "retry", first, "repeat", &index).unwrap()["disposition"],
        "duplicate"
    );
    for m in [259, 260, 257, 258] {
        let row: Value = serde_json::from_slice(&seal(m)).unwrap();
        s["seq"] = json!(num(&s["seq"]) + 1);
        assert_eq!(
            capture_indexed(s, &format!("q{m}"), row, "unique", &index).unwrap()["disposition"],
            "accepted"
        );
    }
    decide(s, 257).unwrap();
    for (id, verdict, n) in [
        ("d-257", "YES", 129),
        ("field-257", "NO", 128),
        ("field-256", "NO", 128),
    ] {
        let answer = history::explain(&root, s, id).unwrap();
        assert_eq!(answer["verdict"], verdict);
        assert_eq!(answer["used"].as_array().unwrap().len(), n);
    }
    let page = root.join("history").join(st(&s["_history"][0]["digest"]));
    fs::write(page, b"unreadable").unwrap();
    assert_eq!(history::explain(&root, s, "d-1").unwrap_err(), "INTEGRITY");
    assert_eq!(
        history::Index::default().sync(&root, s).unwrap_err(),
        "INTEGRITY"
    );
    drop(db);
    fs::remove_dir_all(root).unwrap();
}

// Test-only UTC receipts. First persist an admitted backlog, then let the
// ordinary one-shot worker schedule, project and acknowledge it after reopen.
// The oracle never reads pending, output counts or the scheduler’s grouping.
#[test]
fn reference_bursts_reconcile_exact_keys_including_1998() {
    use std::collections::{BTreeMap, BTreeSet};

    fn reconcile(expected: &BTreeSet<String>, actual: &[String]) -> Result<(), &'static str> {
        let mut observed = BTreeSet::new();
        for key in actual {
            if !observed.insert(key) {
                return Err("duplicate");
            }
            if !expected.contains(key) {
                return Err("extra");
            }
        }
        if observed.len() != expected.len() {
            return Err("missing");
        }
        Ok(())
    }

    let detailed = std::env::var_os("BC_BURST_LEDGER").is_some();
    for (scenario, groups, shared) in [
        ("single-pair", 999, 1),
        ("distinct", 1000, 0),
        ("quarters", 250, 250),
    ] {
        let root = std::env::temp_dir().join(uid());
        let t = Trial {
            intake: Intake::Reference,
            base: root.clone(),
            root: root.clone(),
            start: Instant::now(),
            progress: Mutex::new(Progress::default()),
            done: AtomicBool::new(false),
        };
        t.owner(
            "",
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        );
        let p = t.owner("", "project.create", json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}));
        let a = json!({"revision":p["revision"],"worker_grant":p["worker_grant"],"mode":"once","clock":"utc","launch":"foreground"});
        let plan = t.owner(
            "P",
            "plan.create",
            json!({"target":"R1","base":1,"operation":"run.start","proposed":a}),
        );
        let mut q = request("P", "run.start", a);
        q["expected_rev"] = json!(1);
        q["plan"] = plan["plan"].clone();
        registry::envelope("run.start", &q).unwrap();
        let mut receipts = BTreeMap::<u64, Vec<String>>::new();
        let mut original = BTreeMap::new();
        let mut arrivals = BTreeSet::new();
        let token = {
            let guard = lock(&root).unwrap();
            guard.try_lock().unwrap();
            let db = database(&root);
            let mut w = load(&root, &db).unwrap();
            assert_eq!(
                execute(&root, &db, &mut w, "owner", &q).unwrap()["result"]["state"],
                "Starting"
            );
            let s = &mut w["projects"]["P"];
            let index = history::Index::default();
            for i in 0..1000u64 {
                let id = format!("fixture-{i:04}");
                let stamp = 1_700_000_000_000u64
                    + match scenario {
                        "single-pair" => i.min(998),
                        "distinct" => i,
                        "quarters" => i / 4,
                        _ => unreachable!(),
                    };
                let mut row = domain::scenario(if i % 2 == 0 { "C" } else { "H" }).unwrap();
                row["source_record"] = json!(id);
                row.as_object_mut().unwrap().remove("received");
                let raw = digest(&row);
                s["seq"] = json!(num(&s["seq"]) + 1);
                domain::TEST_ARRIVAL.set(Some(stamp));
                let r = capture_indexed(s, &id, row, &raw, &index).unwrap();
                assert_eq!(r["disposition"], "accepted");
                assert_eq!(r["observed_hash"], raw);
                assert_eq!(r["source_key"], id);
                assert!(
                    original
                        .insert(st(&r["receipt"]).to_owned(), r.clone())
                        .is_none()
                );
                assert!(arrivals.insert(id.clone()));
                let received = r["received"].as_u64().unwrap();
                assert_eq!(received, stamp);
                receipts.entry(received).or_default().push(id.clone());
                if detailed {
                    println!(
                        "{}",
                        json!({"fixture":scenario,"arrival":id,"received":received,"sha256":raw})
                    );
                }
                tick(s, "input.submit", r);
            }
            let token = s["token"].as_str().unwrap().to_string();
            save(&root, &db, &w).unwrap();
            token
        };
        assert_eq!(arrivals.len(), 1000);
        assert_eq!(receipts.len(), groups);
        assert_eq!(receipts.values().filter(|g| g.len() > 1).count(), shared);
        let mut expected = BTreeSet::new();
        for (&stamp, members) in &receipts {
            let mut keys = vec![];
            for name in ["d", "field"] {
                let wire = format!(r#"["P","run-1","{name}-{stamp}","journal","R1"]"#);
                let key = format!("{:x}", Sha256::digest(wire.as_bytes()));
                assert!(expected.insert(key.clone()));
                keys.push(key);
            }
            if detailed {
                println!(
                    "{}",
                    json!({"fixture":scenario,"boundary":stamp,"members":members,"expected_keys":keys})
                );
            }
        }
        assert_eq!(expected.len(), 2 * groups);
        worker(&root, &token, false).unwrap();
        let db = database(&root);
        let w = load(&root, &db).unwrap();
        let s = &w["projects"]["P"];
        assert_eq!(s["state"], "Stopped");
        assert!(s["checkpoint"].is_string());
        assert_eq!(s["pending"], json!({}));
        let journal = root.join("projects/P/journal");
        let mut actual = Vec::new();
        let mut acks = BTreeSet::new();
        let mut inspect = |span: &Value| {
            for (id, receipt) in span["records"].as_object().unwrap() {
                if receipt["schema"] == "bc.receipt/1" {
                    assert_eq!(original.remove(id).as_ref(), Some(receipt));
                }
            }
            for (key, e) in span["effects"].as_object().unwrap() {
                assert_eq!(e["key"], *key);
                assert_eq!(e["state"], "acknowledged");
                assert!(acks.insert(e["ack_seq"].as_u64().unwrap()));
                let bytes = fs::read(journal.join(format!("{key}.json"))).unwrap();
                assert_eq!(e["payload_digest"], hash(&bytes));
                let d: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(d["id"], e["decision"]);
                assert_eq!(d["run"], "run-1");
                let m = d["minute"].as_u64().unwrap();
                let stem = match st(&d["event"]) {
                    domain::PIER => "d",
                    domain::FIELD => "field",
                    _ => panic!("unexpected event"),
                };
                assert_eq!(d["id"], format!("{stem}-{m}"));
                let wire = format!(r#"["P","run-1","{stem}-{m}","journal","R1"]"#);
                assert_eq!(key, &format!("{:x}", Sha256::digest(wire.as_bytes())));
                assert!(receipts.contains_key(&m));
                assert_eq!(
                    d["verdict"],
                    if stem == "d" {
                        "YES"
                    } else if m == 1_700_000_000_000 && scenario != "quarters" {
                        "WAIT"
                    } else {
                        "NO"
                    }
                );
                if detailed {
                    println!(
                        "{}",
                        json!({"fixture":scenario,"ack_key":key,"id":d["id"],"minute":m,"file_sha":e["payload_digest"]})
                    );
                }
                actual.push(key.clone());
            }
        };
        for page in history::pages(s) {
            inspect(&history::read_page(&root, page).unwrap());
        }
        inspect(s);
        assert!(original.is_empty());
        assert_eq!(fs::read_dir(&journal).unwrap().count(), expected.len());
        assert_eq!(reconcile(&expected, &actual), Ok(()));
        let mut used = BTreeSet::new();
        for stem in ["d", "field"] {
            let id = format!("{stem}-{}", receipts.last_key_value().unwrap().0);
            let d = history::explain(&root, s, &id).unwrap();
            for x in d["used"].as_array().unwrap() {
                assert!(used.insert(x.as_str().unwrap().to_owned()));
            }
        }
        assert_eq!(used, arrivals);
        let mut altered = actual.clone();
        altered.pop();
        assert_eq!(reconcile(&expected, &altered), Err("missing"));
        altered.push(actual[0].clone());
        assert_eq!(reconcile(&expected, &altered), Err("duplicate"));
        altered.pop();
        altered.push(hash(b"other-journal"));
        assert_eq!(reconcile(&expected, &altered), Err("extra"));
        altered.push(actual.last().unwrap().clone());
        assert_eq!(reconcile(&expected, &altered), Err("extra"));
        println!(
            "{}",
            json!({"fixture":scenario,"distinct_arrivals":arrivals.len(),"eligible_groups":groups,"shared":shared,"acknowledgements":actual.len(),"used":used.len(),"negative_checks":["missing","duplicate","extra"],"reopened":true,"ledger":digest(&json!(expected))})
        );
        drop(db);
        fs::remove_dir_all(root).unwrap();
    }
}

// The inner interval must end at the *same* sample as the outer one.
// A scheduler pause between two elapsed() calls used to inflate the write.
fn commit_times(ready: Instant, write: Instant, done: Instant) -> (u128, u128) {
    assert!(ready <= write && write <= done);
    (
        done.duration_since(ready).as_micros(),
        done.duration_since(write).as_micros(),
    )
}

#[test]
fn decision_and_write_share_the_commit_sample() {
    let ready = Instant::now();
    let us = |n| ready + std::time::Duration::from_micros(n);
    // Minute 41,251 had a decision of 8,176 us and an impossible 8,829 us
    // write. Recreate that inconsistency without a real scheduling delay.
    let write = us(2_000);
    let done = us(8_176);
    let late = us(10_829);
    assert_eq!(late.duration_since(write).as_micros(), 8_829);
    assert_eq!(commit_times(ready, write, done), (8_176, 6_176));
    assert_eq!(commit_times(ready, done, done), (8_176, 0));
    assert_eq!(commit_times(ready, ready, done), (8_176, 8_176));
}
