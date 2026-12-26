//! Commands and sealed files can wake the worker. Notifications carry no
//! authority or receipt time. The periodic source scan is never postponed
//! by a hint. A lost watch or dropped event forces full reconciliation.
use super::*;
use std::collections::BTreeSet;

const FALLBACK: Duration = Duration::from_millis(40);
const WATCHDOG: Duration = Duration::from_secs(1);
const MAX_HINTS: usize = 256;
const COALESCE: Duration = Duration::from_millis(3);

#[derive(Debug, PartialEq)]
enum Wake {
    Control,
    Source,
    Deadline,
}

#[derive(Default)]
struct Events {
    names: BTreeSet<String>,
    full: bool,
    age: Option<Instant>,
    overflows: u64,
    hints: u64,
}
impl Events {
    fn name(&mut self, name: &str) {
        if self.full
            || name.starts_with('.')
            || !name.ends_with(".json")
            || name.contains('/')
            || name.contains('\0')
        {
            return;
        }
        self.hints += 1;
        if self.names.len() >= MAX_HINTS && !self.names.contains(name) {
            self.overflows += 1;
            self.reconcile();
        } else {
            self.age.get_or_insert_with(Instant::now);
            self.names.insert(name.to_owned());
        }
    }
    fn reconcile(&mut self) {
        self.names.clear();
        self.age = None;
        self.full = true;
    }
}

fn budget(now: Instant, scan: Option<Instant>, beat: Instant, busy: bool) -> Duration {
    let next = scan.map_or(beat, |at| at.min(beat));
    next.saturating_duration_since(now)
        .min(if busy { FALLBACK } else { WATCHDOG })
}

pub(super) struct Schedule {
    watch: Option<platform::Watch>,
    inbox: Option<File>,
    project: String,
    generation: u64,
    events: Events,
    reason: Option<&'static str>,
    hint_scans: u64,
    completed_ms: Option<u64>,
    timings: Value,
    start: Instant,
    last_scan: Option<Instant>,
    max_scan_interval: Duration,
    pub passes: u64,
    pub requests: u64,
    pub heartbeats: u64,
    signals: u64,
    source_wakeups: u64,
    deadlines: u64,
    fallbacks: u64,
    scans: u64,
}

impl Schedule {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            watch: platform::Watch::new(&root.join("requests")),
            inbox: None,
            project: String::new(),
            generation: 0,
            events: Events::default(),
            reason: Some("not_registered"),
            hint_scans: 0,
            completed_ms: None,
            timings: Value::Null,
            start: Instant::now(),
            last_scan: None,
            max_scan_interval: Duration::ZERO,
            passes: 0,
            requests: 0,
            heartbeats: 0,
            signals: 0,
            source_wakeups: 0,
            deadlines: 0,
            fallbacks: 0,
            scans: 0,
        }
    }
    pub(super) fn bind(&mut self, dir: &Path, project: &str, g: u64, once: bool) {
        self.project = project.to_owned();
        self.generation = g;
        // Retain the original inode for this generation even on fallback.
        let inbox = dir.join("inbox");
        let mut source = OpenOptions::new();
        source.read(true);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            source.custom_flags(0x10000 | 0x20000); // O_DIRECTORY | O_NOFOLLOW
        }
        self.inbox = source.open(&inbox).ok();
        self.reason = if once {
            Some("finite_inventory")
        } else if poll_only() {
            Some("owner_poll_only")
        } else if self.watch.as_mut().is_some_and(|w| w.inbox(&inbox)) {
            None
        } else {
            Some("not_available")
        };
    }
    pub(super) fn check(&self, dir: &Path) -> R<()> {
        let current = dir.join("inbox").symlink_metadata().map_err(ioerr)?;
        if !current.is_dir() {
            return Err("INBOX_CHANGED".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let original = self
                .inbox
                .as_ref()
                .ok_or("INBOX_UNAVAILABLE")?
                .metadata()
                .map_err(ioerr)?;
            if (current.dev(), current.ino()) != (original.dev(), original.ino()) {
                return Err("INBOX_CHANGED".into());
            }
            if current.mode() & 0o500 != 0o500 {
                return Err("INBOX_UNAVAILABLE".into());
            }
        }
        Ok(())
    }
    pub(super) fn describe(&self, q: &Value, r: &mut Value) {
        if q["project"] == self.project
            && r["result"]["generation"] == self.generation
            && matches!(st(&q["op"]), "health.get" | "run.status")
        {
            r["result"]["watch"] = self.status();
        }
    }
    fn status(&self) -> Value {
        json!({
            "mode":match self.reason {
                None => "notify+poll",
                Some("finite_inventory") => "finite",
                _ => "poll"
            },
            "generation":self.generation,"fallback":self.reason,
            "hints_queued":self.events.names.len(),"hints_seen":self.events.hints,
            "rescan_required":self.events.full,"overflow":self.events.overflows,
            "hint_scans":self.hint_scans,"last_full_scan_ms":self.completed_ms,
            "last_batch":self.timings
        })
    }
    pub(super) fn rescan(&mut self) {
        self.events.reconcile();
    }
    pub(super) fn full_due(&self) -> bool {
        self.events.full
    }
    pub(super) fn full_complete(&mut self) {
        self.completed_ms = Some(millis());
        self.events.full = false;
        self.events.names.clear();
        self.events.age = None;
    }
    pub(super) fn hints(&mut self) -> Option<Vec<String>> {
        if self.events.age.is_none_or(|t| t.elapsed() < COALESCE) {
            return None;
        }
        self.events.age = None;
        self.hint_scans += 1;
        Some(std::mem::take(&mut self.events.names).into_iter().collect())
    }
    pub(super) fn captured(&mut self, start: Instant, scan_us: u64) {
        self.timings = json!({"scan_us":scan_us,"capture_elapsed_us":start.elapsed().as_micros()});
    }
    pub(super) fn stage(&mut self, key: &str, start: Instant) {
        self.timings[key] = json!(start.elapsed().as_micros());
    }
    pub(super) fn scan(&mut self, now: Instant) {
        if let Some(last) = self.last_scan.replace(now) {
            self.max_scan_interval = self.max_scan_interval.max(now.duration_since(last));
        }
        self.scans += 1;
    }
    pub(super) fn wait(&mut self, scan: Option<Instant>, beat: Instant, busy: bool) {
        let scan = scan.map(|deadline| {
            if self.events.full {
                Instant::now()
            } else {
                self.events
                    .age
                    .map_or(deadline, |t| deadline.min(t + COALESCE))
            }
        });
        let allowance = budget(Instant::now(), scan, beat, busy);
        if allowance.is_zero() {
            return;
        }
        if let Some(watch) = &mut self.watch {
            match watch.wait(allowance, &mut self.events) {
                Some(Wake::Control) => self.signals += 1,
                Some(Wake::Source) => self.source_wakeups += 1,
                Some(Wake::Deadline) => self.deadlines += 1,
                // Recheck the queue and all deadlines immediately on loss,
                // then revert to the short polling interval on later passes.
                None => {
                    self.watch = None;
                    if self.reason.is_none() {
                        self.reason = Some("watch_lost");
                        self.rescan();
                    }
                }
            }
        } else {
            thread::sleep(allowance.min(FALLBACK));
            self.fallbacks += 1;
        }
    }
    pub(super) fn metrics(&self) -> Value {
        json!({
            "source": self.status(),
            "watch_enabled": self.watch.is_some(),
            "uptime_ms": self.start.elapsed().as_millis(),
            "mailbox_passes": self.passes,
            "requests": self.requests,
            "scans": self.scans,
            "max_scan_interval_us": self.max_scan_interval.as_micros(),
            "heartbeats": self.heartbeats,
            "mailbox_wakeups": self.signals,
            "source_only_wakeups": self.source_wakeups,
            "deadline_wakeups": self.deadlines,
            "fallback_wakeups": self.fallbacks
        })
    }
}

// A launch-time diagnostic switch only disables an acceleration path. It
// cannot grant access, lower a poll interval or bypass an input check.
pub(super) fn poll_only() -> bool {
    std::env::var_os("BOTCORE_INBOX_POLL_ONLY").as_deref() == Some(std::ffi::OsStr::new("1"))
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
mod platform {
    use super::*;
    use std::{
        ffi::CString,
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::ffi::OsStrExt,
        },
    };

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        returned: i16,
    }
    unsafe extern "C" {
        fn inotify_init1(flags: i32) -> i32;
        fn inotify_add_watch(fd: i32, path: *const i8, mask: u32) -> i32;
        fn poll(fds: *mut PollFd, count: usize, timeout_ms: i32) -> i32;
    }
    const NONBLOCK: i32 = 0x800;
    const CLOEXEC: i32 = 0x80000;
    const CREATE: u32 = 0x100;
    const CLOSE_WRITE: u32 = 0x08;
    const ATTRIB: u32 = 0x04;
    const DIRECTORY: u32 = 0x40000000;
    const MOVED_TO: u32 = 0x80;
    const SELF: u32 = 0x400 | 0x800;
    const OVERFLOW_OR_IGNORED: u32 = 0x4000 | 0x8000;
    const DIR_NOFOLLOW: u32 = 0x01000000 | 0x02000000;
    const READABLE: i16 = 1;
    pub(super) struct Watch(File, i32, Option<i32>);

    fn parse(
        mut bytes: &[u8],
        control: i32,
        inbox: Option<i32>,
        events: &mut Events,
    ) -> Option<Wake> {
        let mut mailbox = false;
        while !bytes.is_empty() {
            let header = bytes.get(..16)?;
            let wd = i32::from_ne_bytes(header[..4].try_into().ok()?);
            let mask = u32::from_ne_bytes(header[4..8].try_into().ok()?);
            let len = u32::from_ne_bytes(header[12..16].try_into().ok()?) as usize;
            if mask & (OVERFLOW_OR_IGNORED | SELF) != 0 {
                if mask & 0x4000 != 0 {
                    events.overflows += 1;
                }
                return None;
            }
            let name = bytes.get(16..16 + len)?.split(|b| *b == 0).next()?;
            if wd == control {
                mailbox = true;
            } else if Some(wd) == inbox {
                if name.is_empty() && mask & ATTRIB != 0 {
                    events.reconcile();
                } else if mask & DIRECTORY == 0 && mask & (MOVED_TO | CLOSE_WRITE) != 0 {
                    events.name(std::str::from_utf8(name).ok()?);
                }
            } else {
                return None;
            }
            bytes = bytes.get(16 + len..)?;
        }
        Some(if mailbox { Wake::Control } else { Wake::Source })
    }

    impl Watch {
        pub(super) fn new(requests: &Path) -> Option<Self> {
            let path = CString::new(requests.as_os_str().as_bytes()).ok()?;
            // SAFETY: no borrowed memory or caller-owned descriptors.
            let fd = unsafe { inotify_init1(NONBLOCK | CLOEXEC) };
            if fd < 0 {
                return None;
            }
            // SAFETY: inotify_init1 returned a fresh valid descriptor. File
            // exclusively owns it, including on the error path below.
            let file = unsafe { File::from_raw_fd(fd) };
            let mask = CREATE | MOVED_TO | SELF | DIR_NOFOLLOW;
            // SAFETY: path is NUL terminated and kept alive for the call.
            let watch = unsafe { inotify_add_watch(fd, path.as_ptr(), mask) };
            (watch >= 0).then_some(Self(file, watch, None))
        }
        pub(super) fn inbox(&mut self, dir: &Path) -> bool {
            let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else {
                return false;
            };
            // A .part write is never an arrival. Use rename or close-write,
            // never CREATE, which can precede the first byte of a file.
            let mask = CLOSE_WRITE | MOVED_TO | SELF | DIR_NOFOLLOW | ATTRIB;
            // SAFETY: the descriptor is live. The path is NUL-terminated.
            let wd = unsafe { inotify_add_watch(self.0.as_raw_fd(), path.as_ptr(), mask) };
            self.2 = (wd >= 0 && wd != self.1).then_some(wd);
            self.2.is_some()
        }
        pub(super) fn wait(&mut self, allowance: Duration, events: &mut Events) -> Option<Wake> {
            let mut fd = PollFd {
                fd: self.0.as_raw_fd(),
                events: READABLE,
                returned: 0,
            };
            let ms = allowance.as_nanos().div_ceil(1_000_000).try_into().ok()?;
            // SAFETY: one writable Linux x86-64 pollfd with a live descriptor,
            // retained only until poll returns.
            match unsafe { poll(&mut fd, 1, ms) } {
                0 => return Some(Wake::Deadline),
                1 if fd.returned == READABLE => (),
                _ => return None,
            }
            // Bound draining, including under continuous mailbox activity.
            // Remaining notifications keep poll readable for the next pass.
            let mut buf = [0u8; 16384];
            let n = self.0.read(&mut buf).ok()?;
            if n == 0 {
                return None;
            }
            parse(&buf[..n], self.1, self.2, events)
        }
    }

    #[test]
    fn coalesced_order_and_overflow_cannot_silently_lose_an_arrival() {
        let mut buf = Vec::new();
        for name in ["z.json", "z.json", "a.json", "ignore.part"] {
            buf.extend_from_slice(&3i32.to_ne_bytes());
            buf.extend_from_slice(&MOVED_TO.to_ne_bytes());
            buf.extend_from_slice(&0u32.to_ne_bytes());
            buf.extend_from_slice(&16u32.to_ne_bytes());
            let mut payload = [0u8; 16];
            payload[..name.len()].copy_from_slice(name.as_bytes());
            buf.extend_from_slice(&payload);
        }
        let mut events = Events::default();
        assert_eq!(parse(&buf, 1, Some(3), &mut events), Some(Wake::Source));
        assert_eq!(
            events.names.iter().cloned().collect::<Vec<_>>(),
            ["a.json", "z.json"]
        );
        for i in 0..MAX_HINTS {
            events.name(&format!("entry-{i}.json"));
        }
        assert!(events.full && events.names.is_empty());
        assert_eq!(events.overflows, 1);
        buf[4..8].copy_from_slice(&0x4000u32.to_ne_bytes());
        assert_eq!(parse(&buf, 1, Some(3), &mut events), None);
        assert_eq!(events.overflows, 2);
        assert_eq!(parse(&buf[..3], 1, Some(3), &mut events), None);
    }
}
#[cfg(not(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")))]
mod platform {
    use super::*;
    pub(super) struct Watch;
    impl Watch {
        pub(super) fn new(_: &Path) -> Option<Self> {
            None
        }
        pub(super) fn inbox(&mut self, _: &Path) -> bool {
            false
        }
        pub(super) fn wait(&mut self, _: Duration, _: &mut Events) -> Option<Wake> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn equal_receipt_boundaries_group_finals_identically_on_both_paths() {
        let root = std::env::temp_dir().join(uid());
        let dir = root.join("projects/P");
        let inbox = dir.join("inbox");
        fs::create_dir_all(&inbox).unwrap();
        let mut events = Events::default();
        for (id, minute, value, status) in [
            ("F", 8, 11, "final"),
            ("C", 6, 10, "final"),
            ("B", 6, 11, "draft"),
            ("D", 8, 10, "final"),
        ] {
            let name = format!("{id}.json");
            let row = json!({"schema":"bc.observation/1","source":"Festival","source_record":id,
                "source_rev":"1","event":"NorthPier-Day1","measure":"acts","unit":"acts","value":value,
                "received":minute,"published":1,"status":status,"provenance":"fictional"});
            publish(&inbox.join(&name), row.to_string().as_bytes(), false).unwrap();
            events.name(&name);
            events.name(&name);
        }
        let names = events.names.into_iter().collect::<Vec<_>>();
        let evaluate = |selected: Option<&[String]>| {
            let mut s = project("P", json!({"template":"two-events/1"}));
            s["run"] = json!("run-1");
            s["clock"] = json!("practice");
            let mut batch = windows::Window::begin(&s);
            assert!(
                scan(
                    &dir,
                    &mut s,
                    selected,
                    &mut batch,
                    &history::Index::default()
                )
                .unwrap()
            );
            assert_eq!(batch.files.len(), 4);
            for minute in [6, 8] {
                s["seq"] = json!(num(&s["seq"]) + 1);
                decide(&mut s, minute).unwrap();
            }
            assert_eq!(s["decisions"]["d-6"]["verdict"], "YES");
            assert_eq!(s["decisions"]["d-8"]["verdict"], "REVIEW");
            assert_eq!(s["effects"].as_object().unwrap().len(), 4);
            (s["decisions"].take(), s["effects"].take())
        };
        assert_eq!(evaluate(None), evaluate(Some(&names)));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    #[cfg(unix)]
    fn permission_and_generation_checks_do_not_admit_a_replaced_inbox() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(uid());
        let inbox = root.join("inbox");
        fs::create_dir_all(&inbox).unwrap();
        let mut schedule = Schedule::new(&root);
        schedule.bind(&root, "Kites", 2, true);
        schedule.check(&root).unwrap();
        assert_eq!(schedule.status()["mode"], "finite");
        let q = json!({"op":"run.status","project":"Kites"});
        let mut r = json!({"result":{"generation":1}});
        schedule.describe(&q, &mut r);
        assert!(r["result"].get("watch").is_none());
        fs::set_permissions(&inbox, fs::Permissions::from_mode(0o300)).unwrap();
        assert_eq!(schedule.check(&root).unwrap_err(), "INBOX_UNAVAILABLE");
        fs::set_permissions(&inbox, fs::Permissions::from_mode(0o700)).unwrap();
        fs::rename(&inbox, root.join("old")).unwrap();
        fs::create_dir(&inbox).unwrap();
        assert_eq!(schedule.check(&root).unwrap_err(), "INBOX_CHANGED");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn polls_and_heartbeats_keep_their_deadlines_under_load() {
        let now = Instant::now();
        let beat = now + Duration::from_secs(15);
        let soon = now + Duration::from_millis(17);
        assert_eq!(budget(now, None, beat, false), WATCHDOG);
        assert_eq!(budget(now, Some(now), beat, false), Duration::ZERO);
        assert_eq!(
            budget(now, Some(soon), beat, true),
            Duration::from_millis(17)
        );
        assert_eq!(
            budget(now, Some(beat), soon, false),
            Duration::from_millis(17)
        );
        assert_eq!(budget(now, Some(beat), beat, true), FALLBACK);
        assert_eq!(budget(beat, Some(soon), beat, false), Duration::ZERO);
    }

    #[test]
    fn watches_publication_and_recovers_from_losing_queue() {
        let root = std::env::temp_dir().join(uid());
        let queue = root.join("requests");
        fs::create_dir(&root).unwrap();
        let mut fallback = Schedule::new(&root);
        fallback.wait(None, Instant::now() + WATCHDOG, false);
        assert_eq!(fallback.fallbacks, 1);
        fs::create_dir(&queue).unwrap();
        let mut schedule = Schedule::new(&root);
        if schedule.watch.is_some() {
            publish(&queue.join("new"), b"x", false).unwrap();
            schedule.wait(None, Instant::now() + WATCHDOG, false);
            assert_eq!(schedule.signals, 1);
            assert_eq!(fs::read(queue.join("new")).unwrap(), b"x");
            fs::rename(&queue, root.join("old")).unwrap();
            schedule.wait(None, Instant::now() + WATCHDOG, false);
            assert!(schedule.watch.is_none());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
