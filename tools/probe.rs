//! Linux-only measurement harness. Start only a previously verified candidate.
//! Recheck the expected image digest. Use a disposable root and a real pseudoterminal.
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fs::{self, File, OpenOptions},
    io::Write,
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
type R<T> = Result<T, Box<dyn Error>>;
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn check(ok: bool, msg: &str) -> R<()> {
    if ok { Ok(()) } else { Err(msg.into()) }
}
unsafe extern "C" {
    fn setsid() -> i32;
    fn ioctl(fd: i32, request: usize, ...) -> i32;
    fn sysconf(name: i32) -> i64;
}
struct Run {
    bin: PathBuf,
    root: PathBuf,
    custom: bool,
    poll_only: bool,
    count: u64,
    scoped: bool,
    started: bool,
}
impl Run {
    fn call(&mut self, op: &str, args: V) -> R<V> {
        if !matches!(op, "source.inspect" | "output.list") {
            return Ok(self.invoke(op, args, None)?["result"].take());
        }
        let mut all = json!({"receipts":{},"effects":[]});
        let mut high = None;
        let mut cursor = None;
        loop {
            let answer = self.invoke(op, args.clone(), cursor)?;
            let watermark = answer["high_water"].as_u64().ok_or("missing high water")?;
            check(
                *high.get_or_insert(watermark) == watermark,
                "inconsistent high water",
            )?;
            let page = &answer["result"];
            let n = if op == "source.inspect" {
                let items = page["receipts"].as_object().ok_or("missing page")?;
                for (k, v) in items {
                    check(
                        all["receipts"]
                            .as_object_mut()
                            .unwrap()
                            .insert(k.clone(), v.clone())
                            .is_none(),
                        "duplicate name",
                    )?;
                }
                items.len()
            } else {
                let items = page["effects"].as_array().ok_or("missing page")?;
                all["effects"]
                    .as_array_mut()
                    .unwrap()
                    .extend(items.iter().cloned());
                items.len()
            };
            check(n <= 500, "page too large")?;
            cursor = answer.get("cursor").cloned();
            if cursor.is_none() {
                return Ok(all);
            }
            check(n > 0, "cursor without progress")?;
        }
    }
    fn invoke(&mut self, op: &str, args: V, cursor: Option<V>) -> R<V> {
        let planned = matches!(op, "project.create" | "run.start");
        let mut plan = V::Null;
        if planned {
            let mut preview = json!({"operation":op,"target":"practice-root","proposed":args});
            if self.scoped {
                preview["target"] = json!("R1");
                preview["base"] = json!(1);
            }
            plan = self.call("plan.create", preview)?["plan"].clone();
        }
        self.count += 1;
        let seq = self.count;
        let mut q = json!({"api":1,"request_id":format!("request-{seq}"),"key":format!("key-{seq}"),"op":op,"args":args});
        if self.scoped {
            q["project"] = json!(self.project());
        }
        if matches!(op, "source.inspect" | "output.list") {
            q["page"] = json!({"limit":500});
            if let Some(v) = cursor {
                q["page"]["cursor"] = v;
            }
        }
        if planned {
            q["plan"] = plan;
            if self.scoped {
                q["expected_rev"] = json!(1);
            }
        }
        let mut cmd = Command::new(&self.bin);
        cmd.env_clear()
            .env("BOTCORE_HOME", &self.root)
            .arg(op)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut terminal = None;
        if op == "run.start" {
            if self.poll_only {
                cmd.env("BOTCORE_INBOX_POLL_ONLY", "1");
            }
            let master = OpenOptions::new()
                .read(true)
                .write(true)
                .open("/dev/ptmx")?;
            let mut unlocked = 0i32;
            let mut number = 0u32;
            // SAFETY: Linux x86-64 TIOCSPTLCK and TIOCGPTN receive live 32-bit values.
            unsafe {
                check(
                    ioctl(master.as_raw_fd(), 0x40045431, &mut unlocked) == 0,
                    "unlock pty",
                )?;
                check(
                    ioctl(master.as_raw_fd(), 0x80045430, &mut number) == 0,
                    "pty number",
                )?;
            }
            let slave = OpenOptions::new()
                .read(true)
                .write(true)
                .open(format!("/dev/pts/{number}"))?;
            cmd.stderr(Stdio::from(slave));
            // SAFETY: no allocation or lock. Establish a separate session with the slave on fd 2.
            unsafe {
                cmd.pre_exec(|| {
                    if setsid() < 0 || ioctl(2, 0x540e, 0usize) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            terminal = Some(master);
        }
        let mut child = cmd.spawn()?;
        let pid = child.id();
        child
            .stdin
            .take()
            .ok_or("stdin")?
            .write_all(q.to_string().as_bytes())?;
        let output = child.wait_with_output()?;
        drop(cmd);
        if terminal.is_some() {
            drop(terminal);
            println!(
                "{}",
                json!({"setup_pid":pid,"setup_closed":true,"controlling_terminal_closed":true,"exit":output.status.code()})
            );
        }
        let answer: V = serde_json::from_slice(&output.stdout)?;
        check(
            output.status.success() && answer["status"] == "ok",
            &answer.to_string(),
        )?;
        if op == "project.create" {
            self.scoped = true;
        }
        if op == "run.start" {
            self.started = true;
        }
        if op == "run.stop" {
            self.started = false;
        }
        Ok(answer)
    }
    fn project(&self) -> &'static str {
        if self.custom { "Kites" } else { "P" }
    }
    fn start(&mut self, clock: &str, poll: u64) -> R<PathBuf> {
        self.call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        )?;
        let draft = if self.custom {
            json!({"template":"watch/1","project":self.project(),"source":{"poll_ms":poll},"free_only":true,
                   "watch":{"event":"KiteFest","source":"KiteOffice","measure":"entrants","unit":"count","station":"Bay"},
                   "rule":{"op":"gte","target":46}})
        } else {
            json!({"template":"two-events/1","source":{"poll_ms":poll}})
        };
        let project = self.call(
            "project.create",
            json!({"root":"practice-root","draft":draft}),
        )?;
        check(project["project"] == self.project(), "project mismatch")?;
        self.call("run.start",json!({"revision":project["revision"],"mode":"continuous","launch":"detached","clock":clock,"worker_grant":project["worker_grant"]}))?;
        let msg: V = serde_json::from_slice(&fs::read(self.root.join("ready"))?)?;
        let pid = msg["pid"].as_u64().ok_or("no pid")?;
        let dir = PathBuf::from(format!("/proc/{pid}"));
        check(
            fs::read_link(dir.join("exe"))? == self.bin,
            "image mismatch",
        )?;
        let stat = fs::read_to_string(dir.join("stat"))?;
        let fields = stat
            .rsplit_once(") ")
            .ok_or("proc")?
            .1
            .split_whitespace()
            .collect::<Vec<_>>();
        let session = fields[3].parse::<u64>()?;
        let tty = fields[4].parse::<u64>()?;
        check(session == pid && tty == 0, "session not detached")?;
        let maps = fs::read_to_string(dir.join("maps"))?;
        let libs = maps
            .lines()
            .filter_map(|l| l.split_whitespace().nth(5))
            .filter(|n| n.starts_with('/'))
            .filter_map(|s| Path::new(s).file_name()?.to_str())
            .collect::<BTreeSet<_>>();
        let descriptors = (0..3)
            .map(|f| fs::read_link(dir.join(format!("fd/{f}"))))
            .collect::<Result<Vec<_>, _>>()?;
        let before = Instant::now();
        let stat = self.call("run.status", json!({"run":"run-1"}))?;
        let status_us = before.elapsed().as_micros();
        check(stat["state"] == "Running", "post-close not ready")?;
        println!(
            "{}",
            json!({"pid":pid,"session":session,"tty":tty,"post_close_status":stat["state"],"loaded_files":libs,"stdio":descriptors,"parent_after_close":fields[1],"status_us":status_us})
        );
        Ok(dir)
    }
}
impl Drop for Run {
    fn drop(&mut self) {
        if self.started {
            let _ = self.call("run.stop", json!({"run":"run-1","reason":"probe-cleanup"}));
        }
        if !self.started {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Usage {
    user: u64,
    system: u64,
    minor: u64,
    major: u64,
}
impl Usage {
    fn from_stat(stat: &str) -> R<Self> {
        // Process names in /proc may contain spaces and even right parentheses.
        // Columns after the final ')' start with process state (field 3).
        let fields = stat
            .rsplit_once(") ")
            .ok_or("proc")?
            .1
            .split_whitespace()
            .collect::<Vec<_>>();
        check(fields.len() >= 13, "incomplete process statistics")?;
        Ok(Self {
            user: fields[11].parse()?,
            system: fields[12].parse()?,
            minor: fields[7].parse()?,
            major: fields[9].parse()?,
        })
    }
    fn ticks(self) -> u64 {
        self.user + self.system
    }
    fn since(self, initial: Self) -> R<Self> {
        Ok(Self {
            user: self
                .user
                .checked_sub(initial.user)
                .ok_or("user ticks decreased")?,
            system: self
                .system
                .checked_sub(initial.system)
                .ok_or("system ticks decreased")?,
            minor: self
                .minor
                .checked_sub(initial.minor)
                .ok_or("minor faults decreased")?,
            major: self
                .major
                .checked_sub(initial.major)
                .ok_or("major faults decreased")?,
        })
    }
}
fn cpu_percent_millionths(ticks: u64, hz: u128, elapsed_us: u128) -> u128 {
    // Round up so a slight overrun cannot turn into a pass.
    (u128::from(ticks) * 100_000_000 * 1_000_000).div_ceil(hz * elapsed_us)
}
fn sample(dir: &Path) -> R<(Usage, u64, usize, u64, usize)> {
    let cpu = Usage::from_stat(&fs::read_to_string(dir.join("stat"))?)?;
    let status = fs::read_to_string(dir.join("status"))?;
    let field = |n: &str| -> R<u64> {
        Ok(status
            .lines()
            .find_map(|x| x.strip_prefix(n))
            .ok_or("status")?
            .split_whitespace()
            .next()
            .ok_or("size")?
            .parse()?)
    };
    let files = fs::read_dir(dir.join("fd"))?.collect::<Result<Vec<_>, _>>()?;
    let sockets = files
        .iter()
        .filter_map(|entry| fs::read_link(entry.path()).ok())
        .filter(|p| p.to_string_lossy().starts_with("socket:"))
        .count();
    Ok((
        cpu,
        field("VmRSS:")?,
        files.len(),
        field("VmHWM:")?,
        sockets,
    ))
}
fn idle(run: &mut Run, secs: u64, trial: u64) -> R<bool> {
    let dir = run.start("practice", 1000)?;
    // SAFETY: Linux _SC_CLK_TCK is 2. sysconf has no memory arguments.
    let hz = unsafe { sysconf(2) };
    check(hz > 0, "no tick frequency")?;
    let hz = hz as u128;
    let t = Instant::now();
    let mut rss = vec![];
    let mut fds = vec![];
    let mut cpu = vec![];
    let mut sample_times = Vec::<u128>::new();
    for second in 0..=secs {
        // Start the 900-second interval at the initial observation, not
        // before opening and reading the first process sample.
        let first = Duration::from_micros(sample_times.first().copied().unwrap_or(0) as u64);
        let target = first + Duration::from_secs(second);
        sleep(target.saturating_sub(t.elapsed()));
        let (c, r, fd, peak, sockets) = sample(&dir)?;
        let elapsed_us = t.elapsed().as_micros();
        sample_times.push(elapsed_us);
        let ready: V = serde_json::from_slice(&fs::read(run.root.join("ready"))?)?;
        check(
            ready["pid"]
                .as_u64()
                .is_some_and(|p| dir == PathBuf::from(format!("/proc/{p}"))),
            "worker changed",
        )?;
        let mem = fs::read_to_string("/proc/meminfo")?;
        let available = mem
            .lines()
            .find_map(|l| l.strip_prefix("MemAvailable:"))
            .and_then(|s| s.split_whitespace().next())
            .and_then(|s| s.parse::<u64>().ok());
        println!(
            "{}",
            json!({"second":second,"trial":trial,"elapsed_ms":elapsed_us/1000,"elapsed_us":elapsed_us,
                "ticks":c.ticks(),"user_ticks":c.user,"system_ticks":c.system,"minor_faults":c.minor,
                "major_faults":c.major,"available_kib":available,"rss_kib":r,"fd":fd,
                "hwm_kib":peak,"socket_fd":sockets,"at_last_heartbeat":ready["activity"],
                "last_heartbeat_time":ready["time"]})
        );
        rss.push(r);
        fds.push(fd);
        cpu.push(c);
    }
    let elapsed = sample_times[secs as usize] - sample_times[0];
    check(elapsed > 0, "nonpositive duration")?;
    rss.sort();
    let delta = cpu[secs as usize].since(cpu[0])?;
    let pct_micros = cpu_percent_millionths(delta.ticks(), hz, elapsed);
    let within = pct_micros <= 2_000_000;
    let full = elapsed >= 900_000_000;
    println!(
        "{}",
        json!({"trial":trial,"idle_ms":elapsed/1000,"elapsed_us":elapsed,"samples":rss.len(),
          "rss_p95_kib":rss[(rss.len()*95).div_ceil(100)-1],"peak_sample_kib":rss.last(),
          "cpu_percent_millionths":pct_micros,"clock_hz":hz,"user_ticks":delta.user,"system_ticks":delta.system,
          "user_us":u128::from(delta.user)*1_000_000/hz,"system_us":u128::from(delta.system)*1_000_000/hz,
          "minor_faults":delta.minor,"major_faults":delta.major,"full_duration":full,
          "within_2_percent":within,"fds_first_last":[fds[0],fds.last()]})
    );
    Ok(within && full)
}
struct Observer(
    Option<std::thread::JoinHandle<()>>,
    std::sync::mpsc::Sender<()>,
);
impl Observer {
    fn begin(dir: PathBuf) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self(
            Some(std::thread::spawn(move || {
                let t = Instant::now();
                loop {
                    match sample(&dir) {
                        Ok((c, rss, handles, peak, sockets)) => println!(
                            "{}",
                            json!({"worker_sample_ms":t.elapsed().as_millis(),"ticks":c.ticks(),
                              "user_ticks":c.user,"system_ticks":c.system,
                              "minor_faults":c.minor,"major_faults":c.major,
                              "rss_kib":rss,"fds":handles,"peak_kib":peak,"sockets":sockets})
                        ),
                        Err(e) => {
                            eprintln!("worker sample unavailable {e}");
                            break;
                        }
                    }
                    if rx.recv_timeout(Duration::from_secs(1)).is_ok() {
                        break;
                    }
                }
            })),
            tx,
        )
    }
}
impl Drop for Observer {
    fn drop(&mut self) {
        let _ = self.1.send(());
        let _ = self.0.take().unwrap().join();
    }
}
fn main() -> R<()> {
    let a = env::args().collect::<Vec<_>>();
    check(
        a.len() == 5,
        "probe VERIFIED_IMAGE DIGEST idle-pair|idle|latency|latency250|burst|volume|soak|jitter|watch-jitter|forced|watch-forced SECONDS_OR_COUNT",
    )?;
    let image = fs::canonicalize(&a[1])?;
    let digest = hash(&fs::read(&image)?);
    check(digest == a[2], "expected image digest")?;
    let limit = a[4].parse::<u64>()?;
    check((1..=86400).contains(&limit), "range")?;
    if a[3] == "idle-pair" {
        check(
            limit == 900,
            "idle-pair requires 900 seconds for each worker",
        )?;
        // Each trial waits for lock release after a checkpointed stop before
        // the next worker starts. Preserve both results on a CPU overrun.
        let first = trial(&image, &digest, "idle", limit, 1)?;
        let second = trial(&image, &digest, "idle", limit, 2)?;
        println!(
            "{}",
            json!({"experiment":"idle-pair","sha256":digest,"source_poll_ms":1000,
                    "limit_percent":2,"within_limit":[first,second]})
        );
        return check(first && second, "idle pair incomplete or exceeded 2%");
    }
    let passed = trial(&image, &digest, &a[3], limit, 1)?;
    check(
        a[3] != "idle" || limit < 900 || passed,
        "idle CPU exceeded 2% or interval incomplete",
    )
}
fn trial(image: &Path, digest: &str, mode: &str, limit: u64, trial: u64) -> R<bool> {
    check(hash(&fs::read(image)?) == digest, "candidate changed")?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let mut run = Run {
        bin: image.to_owned(),
        root: env::temp_dir().join(format!("botcore-probe-{}-{stamp}", std::process::id())),
        custom: mode.starts_with("watch-"),
        poll_only: mode.ends_with("forced"),
        count: 0,
        scoped: false,
        started: false,
    };
    println!(
        "{}",
        json!({"timestamp_ns":stamp.to_string(),"sha256":digest,"mode":mode,"limit":limit,"trial":trial})
    );
    let mut within = true;
    match mode {
        "idle" => within = idle(&mut run, limit, trial)?,
        "soak" if limit == 1440 => exercise(&mut run, "soak", limit)?,
        "latency" | "latency250" | "burst" | "volume" => exercise(&mut run, mode, limit)?,
        "jitter" | "watch-jitter" | "forced" | "watch-forced" => exercise(&mut run, mode, limit)?,
        _ => return Err("unknown experiment".into()),
    }
    let ready: V = serde_json::from_slice(&fs::read(run.root.join("ready"))?)?;
    let start = Instant::now();
    let stopped = run.call("run.stop", json!({"run":"run-1","reason":"probe complete"}))?;
    let stop_us = start.elapsed().as_micros();
    let final_activity: V = serde_json::from_slice(&fs::read(run.root.join("last-activity"))?)?;
    println!(
        "{}",
        json!({"trial":trial,"stop_ms":stop_us/1000,"stop_us":stop_us,"ack":stopped,
               "after_stop":final_activity,"timestamp_ns":SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos().to_string()})
    );
    check(
        stopped["state"] == "Stopped"
            && stopped["checkpoint"].is_string()
            && !run.root.join("ready").exists(),
        "stop did not checkpoint and detach",
    )?;
    check(
        final_activity["pid"] == ready["pid"]
            && final_activity["generation"] == stopped["generation"]
            && final_activity["run"] == ready["run"],
        "activity changed identity",
    )?;
    let metrics = &final_activity["activity"];
    check(
        metrics["scans"].as_u64().is_some_and(|n| n > 0)
            && metrics["heartbeats"].as_u64().is_some_and(|n| n > 0)
            && metrics["requests"].as_u64().is_some_and(|n| n >= 2),
        "no worker activity",
    )?;
    Ok(within)
}
fn disk(p: &Path) -> R<u64> {
    let mut n = 0;
    for e in fs::read_dir(p)? {
        let entry = e?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            n += disk(&entry.path())?;
        } else {
            n += meta.len();
        }
    }
    Ok(n)
}
fn row(run: &Run, index: u64, synthetic: bool) -> R<(Instant, String, u128)> {
    let key = format!("probe-{index:06}");
    let weather = index % 2 == 0;
    let mut record = if run.custom {
        json!({"schema":"bc.observation/1","source":"KiteOffice","source_record":key,"source_rev":"1","event":"KiteFest","status":"final","measure":"entrants","unit":"count","station":"Bay","value":46,"published":1,"provenance":"fictional"})
    } else if weather {
        json!({"schema":"bc.observation/1","source":"HarborDesk","source_record":key,"source_rev":"1","event":"Field-2026-07-12","status":"final","measure":"high-F","unit":"F","station":"Field","value":79,"published":1,"provenance":"fictional"})
    } else {
        json!({"schema":"bc.observation/1","source":"Festival","source_record":key,"source_rev":"1","event":"NorthPier-Day1","status":"final","measure":"acts","unit":"acts","value":10,"published":1,"provenance":"fictional"})
    };
    if synthetic {
        record["published"] = json!(9 + index);
        record["received"] = json!(10 + index);
    }
    let mut bytes = record.to_string().into_bytes();
    bytes.resize(4096, b' ');
    let d = run.root.join("projects").join(run.project()).join("inbox");
    let p = d.join(format!("{key}.part"));
    let mut f = File::create_new(&p)?;
    f.write_all(&bytes)?;
    f.sync_all()?;
    drop(f);
    let digest = hash(&bytes);
    let seal_us = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros();
    let ready = Instant::now();
    fs::rename(p, d.join(format!("{key}.json")))?;
    File::open(d)?.sync_all()?;
    Ok((ready, digest, seal_us))
}
fn percentiles(mut times: Vec<u64>) -> V {
    times.sort();
    let n = times.len();
    if n == 0 {
        return V::Null;
    }
    json!({"attempts":n,"p50_ms":times[(n*50).div_ceil(100)-1],"p95_ms":times[(n*95).div_ceil(100)-1],"p99_ms":times[(n*99).div_ceil(100)-1],"worst_ms":times[n-1]})
}
fn exercise(run: &mut Run, method: &str, n: u64) -> R<()> {
    let soak = method == "soak";
    check(
        n <= 1000 || (soak && n == 1440),
        "use 1440 for 24 hours or at most 1000 smoke arrivals",
    )?;
    let volume = method == "volume";
    let jitter = method.ends_with("jitter") || run.poll_only;
    let latency = jitter || matches!(method, "latency" | "latency250" | "soak");
    let poll = if method == "latency250" { 250 } else { 1000 };
    let proc = run.start(if volume { "practice" } else { "utc" }, poll)?;
    if volume {
        for cue in ["A", "B", "C", "D", "E", "F", "G", "H"] {
            run.call(
                "practice.deliver",
                json!({"scenario":"practice","cue":cue,"delivery":format!("cue-{cue}")}),
            )?;
        }
    }
    let initial = disk(&run.root)?;
    let mut seen = BTreeSet::new();
    let journal = run
        .root
        .join("projects")
        .join(run.project())
        .join("journal");
    let start = Instant::now();
    let _samples = Observer::begin(proc.clone());
    let mut times = Vec::new();
    let mut statuses = Vec::new();
    let mut confirmed = Vec::new();
    let mut seed = 0x3c31_72d5u32;
    let mut boundaries = BTreeSet::new();
    if jitter {
        println!(
            "{}",
            json!({"seed":seed,"project":run.project(),"source_poll_ms":poll,"max_jitter_ms":100,"policy":"after-previous-status"})
        );
    }
    let mut last = start;
    for i in 1..=n {
        if method == "burst" {
            sleep(Duration::from_millis((i - 1) * 60).saturating_sub(start.elapsed()));
        }
        if soak {
            sleep(Duration::from_secs((i - 1) * 60).saturating_sub(start.elapsed()));
        }
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let delay = if jitter { u64::from(seed % 101) } else { 0 };
        sleep(Duration::from_millis(delay));
        let (ready, input_sha256, seal_us) = row(run, i, volume)?;
        last = ready;
        if i % 100 == 0 {
            let (c, rss, fd, peak, sockets) = sample(&proc)?;
            let ticks = c.ticks();
            println!(
                "{}",
                json!({"offered":i,"elapsed_ms":start.elapsed().as_millis(),"ticks":ticks,"rss_kib":rss,"fd":fd,"hwm_kib":peak,"socket_fd":sockets})
            );
        }
        if latency {
            let key = format!("probe-{i:06}");
            let mut success = false;
            let mut visible_us = None;
            let mut decision = V::Null;
            while last.elapsed() < Duration::from_secs(10) {
                for f in fs::read_dir(&journal)? {
                    let e = f?;
                    let name = e.file_name();
                    if !name.to_string_lossy().ends_with(".json") || !seen.insert(name) {
                        continue;
                    }
                    let mut d: V = serde_json::from_slice(&fs::read(e.path())?)?;
                    let visible = last.elapsed().as_micros() as u64;
                    if d["_prefix"].is_object()
                        && d["event"]
                            == if run.custom {
                                "KiteFest"
                            } else if i % 2 == 0 {
                                "Field-2026-07-12"
                            } else {
                                "NorthPier-Day1"
                            }
                    {
                        d = run.call("decision.explain", json!({"decision":d["id"]}))?["minimal"]
                            .take();
                    }
                    if d["used"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| *v == key))
                    {
                        success = true;
                        visible_us = Some(visible);
                        decision = d["id"].clone();
                        check(
                            d["verdict"]
                                == if i % 2 == 0 && !run.custom {
                                    "NO"
                                } else {
                                    "YES"
                                },
                            "incorrect verdict",
                        )?;
                    }
                }
                if success {
                    break;
                }
                sleep(Duration::from_millis(5));
            }
            let elapsed = visible_us
                .map(|t| t / 1000)
                .unwrap_or_else(|| last.elapsed().as_millis() as u64);
            times.push(elapsed);
            let before = Instant::now();
            let checked = run.call("run.status", json!({"run":"run-1"}))?;
            let status_time = before.elapsed().as_millis() as u64;
            let confirmed_us = last.elapsed().as_micros() as u64;
            confirmed.push(confirmed_us.div_ceil(1000));
            statuses.push(status_time);
            println!(
                "{}",
                json!({"index":i,"ready_to_visible_ms":elapsed,"matched":success,"status_ms":status_time,"state":checked["state"],"capture_commit_us":checked["capture_commit_us"],
                       "ready_to_visible_us":visible_us,"ready_to_confirmation_us":confirmed_us,"delay_ms":delay,
                       "input_sha256":input_sha256,"decision":decision,"seal_us":seal_us,"receipt_ms":checked["minute"],
                       "unsettled":checked["pending_effects"],"watch":checked["watch"]})
            );
            check(success, "arrival timeout over 10s")?;
            check(
                checked["pending_effects"] == 0 && checked["state"] == "Running",
                "not settled",
            )?;
            check(
                boundaries.insert(checked["minute"].as_u64().ok_or("no boundary")?),
                "reused boundary",
            )?;
            if run.poll_only {
                check(checked["watch"]["mode"] == "poll", "fallback inactive")?;
            }
        }
    }
    if soak {
        sleep(Duration::from_secs(86400).saturating_sub(start.elapsed()));
    }
    let offered = start.elapsed().as_millis();
    let mut max_rss = 0;
    loop {
        sleep(Duration::from_millis(250));
        let (c, rss, fd, peak, sockets) = sample(&proc)?;
        let ticks = c.ticks();
        max_rss = max_rss.max(peak);
        let current = run.call("source.inspect", json!({"source":"inbox"}))?;
        let receipts = current["receipts"].as_object().ok_or("missing receipts")?;
        let count = receipts
            .iter()
            .filter(|(name, r)| {
                name.starts_with("probe-") && r["receipt"]["disposition"] == "accepted"
            })
            .count();
        println!(
            "{}",
            json!({"drain_ms":last.elapsed().as_millis(),"admitted":count,"rss_kib":rss,"ticks":ticks,"sockets":sockets,"fds":fd})
        );
        if count as u64 == n {
            break;
        }
        check(
            last.elapsed() < Duration::from_secs(120),
            "input not drained",
        )?;
    }
    if volume {
        run.call(
            "practice.advance",
            json!({"scenario":"practice","minute":10+n}),
        )?;
    }
    let total;
    loop {
        let state = run.call("run.status", json!({"run":"run-1"}))?;
        let list = run.call("output.list", json!({}))?;
        let effects = list["effects"].as_array().ok_or("missing effects")?;
        if state["pending_effects"] == 0 && state["backlog"] == 0 && !effects.is_empty() {
            let mut keys = BTreeSet::new();
            let mut ids = BTreeSet::new();
            let mut latest = std::collections::BTreeMap::new();
            for effect in effects {
                let k = effect["key"].as_str().ok_or("empty key")?;
                check(
                    keys.insert(k) && effect["state"] == "acknowledged",
                    "duplicate or unresolved effect",
                )?;
                let bytes = fs::read(journal.join(format!("{k}.json")))?;
                check(
                    effect["payload_digest"] == hash(&bytes),
                    "journal bytes changed",
                )?;
                let payload: V = serde_json::from_slice(&bytes)?;
                if let Some(prefix) = payload.get("_prefix") {
                    check(
                        prefix["count"].is_u64()
                            && prefix["root"].as_str().is_some_and(|d| d.len() == 64),
                        "invalid prefix",
                    )?;
                    let event = payload["event"].to_string();
                    if latest
                        .get(&event)
                        .is_none_or(|v: &V| v["minute"].as_u64() < payload["minute"].as_u64())
                    {
                        latest.insert(event, payload);
                    }
                    continue;
                }
                check(
                    payload["verdict"]
                        == if payload["used"] == json!([]) {
                            "WAIT"
                        } else if run.custom || payload["event"] == "NorthPier-Day1" {
                            "YES"
                        } else {
                            "NO"
                        },
                    "unexpected judgment",
                )?;
                for record_id in payload["used"].as_array().ok_or("missing references")? {
                    let id = record_id.as_str().ok_or("invalid ID")?;
                    if id.starts_with("probe-") {
                        ids.insert(id.to_owned());
                    }
                }
            }
            for payload in latest.values() {
                let answer = run.call("decision.explain", json!({"decision":payload["id"]}))?;
                let expanded = &answer["minimal"];
                check(
                    expanded["event"] == payload["event"]
                        && expanded["verdict"] == payload["verdict"]
                        && expanded["id"] == payload["id"],
                    "expanded decision differs",
                )?;
                let used = expanded["used"]
                    .as_array()
                    .ok_or("missing expanded references")?;
                check(
                    expanded["verdict"]
                        == if used.is_empty() {
                            "WAIT"
                        } else if run.custom || payload["event"] == "NorthPier-Day1" {
                            "YES"
                        } else {
                            "NO"
                        },
                    "unexpected judgment",
                )?;
                for id in used {
                    let id = id.as_str().ok_or("invalid expanded ID")?;
                    if id.starts_with("probe-") {
                        ids.insert(id.to_owned());
                    }
                }
            }
            check(ids.len() == n as usize, "missing journal evidence")?;
            total = effects.len();
            if latency {
                check(
                    total as u64 == n * if run.custom { 1 } else { 2 },
                    "effect count",
                )?;
                println!(
                    "{}",
                    json!({"confirmed_ack_upper_bound_ms":percentiles(confirmed),"boundaries":boundaries.len()})
                );
            }
            break;
        }
        check(
            last.elapsed() < Duration::from_secs(120),
            "output not drained",
        )?;
        sleep(Duration::from_millis(250));
    }
    let actual = disk(&run.root)?;
    let (c, rss, fd, peak, sockets) = sample(&proc)?;
    let ticks = c.ticks();
    println!(
        "{}",
        json!({"mode":method,"count":n,"ready_to_journal_visible":percentiles(times),"status_rtt":percentiles(statuses),"offered_ms":offered,"last_to_verified_ms":last.elapsed().as_millis(),"elapsed_ms":start.elapsed().as_millis(),"effects":total,"unique_ids_in_journal":n,"rss_kib":rss,"peak_kib":max_rss.max(peak),"ticks":ticks,"fds":fd,"sockets":sockets,"workspace_bytes":actual,"initial_bytes":initial,"wire_bytes_per_record":4096,"clock":if volume{"synthetic single closing boundary"}else{"real utc"}})
    );
    Ok(())
}

#[test]
fn nearest_rank_with_a_tail() {
    let p = percentiles((1..=100).rev().collect());
    assert_eq!(p["p95_ms"], 95);
    assert_eq!(p["p99_ms"], 99);
}

#[test]
fn worker_counters_exclude_waited_children() {
    let usage =
        Usage::from_stat("22 (name) with (spaces)) S 4 5 6 7 8 9 10 999 12 998 14 15 997 996")
            .unwrap();
    assert_eq!(
        usage,
        Usage {
            user: 14,
            system: 15,
            minor: 10,
            major: 12
        }
    );
    assert_eq!(usage.ticks(), 29);
    assert!(Usage::from_stat("22 (name) S 1").is_err());
    assert!(usage.since(Usage { major: 13, ..usage }).is_err());
    assert!(usage.since(Usage { user: 15, ..usage }).is_err());
}

#[test]
fn two_percent_of_one_cpu_is_inclusive() {
    let interval = 900_000_000;
    assert_eq!(cpu_percent_millionths(1800, 100, interval), 2_000_000);
    assert!(cpu_percent_millionths(1800, 100, interval - 1) > 2_000_000);
    assert_eq!(cpu_percent_millionths(2789, 100, interval), 3_098_889);
    assert_eq!(cpu_percent_millionths(2818, 100, interval), 3_131_112);
}
