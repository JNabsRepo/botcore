//! Keeps Bot Core on a computer that stays on, such as a Railway service.
//!
//! It does three things. It shows Bot Core's browser page. It answers a health
//! check. If the owner saves a program named `feed` in the home folder, it runs
//! that program on a timer, which is something Bot Core itself can't do.
//!
//! It takes nothing in over the web. There's no address that makes a bot, gives
//! one a report or shows one's answer. The owner does that in a terminal, with
//! the `botcore` program.
use std::{
    env, fs,
    io::{Read, Write},
    net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::{Duration, Instant},
};

const HEAD: usize = 8 * 1024;
const VISITORS: usize = 64;
const READ: Duration = Duration::from_secs(5);
const WRITE: Duration = Duration::from_secs(20);
const LOOK: Duration = Duration::from_secs(5);

struct Host {
    page: Vec<u8>,
    limits: Vec<u8>,
    version: String,
    home: PathBuf,
    kept: Option<bool>,
    well: AtomicBool,
    visitors: AtomicUsize,
}

fn say(line: &str) {
    // A closed log is no reason to stop.
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}

/// Can the home folder be written to? Bots and their answers are saved there.
fn writable(home: &Path) -> bool {
    let probe = home.join(".botcore-host-check");
    fs::write(&probe, b"ok").is_ok() && fs::remove_file(&probe).is_ok()
}

/// Whether the home folder outlives the next deploy. Only Railway tells us.
fn kept(home: &Path) -> Option<bool> {
    env::var_os("RAILWAY_ENVIRONMENT_ID")?;
    Some(
        env::var_os("RAILWAY_VOLUME_MOUNT_PATH")
            .is_some_and(|at| !at.is_empty() && home.starts_with(at)),
    )
}

fn health(host: &Host) -> (u16, Vec<u8>) {
    let well = host.well.load(SeqCst);
    let kept = host
        .kept
        .map_or("null", |k| if k { "true" } else { "false" });
    let body = format!(
        "{{\"ok\":{well},\"core\":\"{}\",\"keeps_bots_after_a_deploy\":{kept}}}\n",
        host.version
    );
    (if well { 200 } else { 503 }, body.into_bytes())
}

/// The first line of a request, once its whole head is in.
fn asked(stream: &mut TcpStream) -> Result<(String, String), u16> {
    let until = Instant::now() + READ;
    let (mut head, mut part) = (Vec::new(), [0; 1024]);
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        if head.len() >= HEAD {
            return Err(431);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return Err(408);
        }
        match stream.read(&mut part) {
            Ok(0) => return Err(400),
            Ok(n) => head.extend_from_slice(&part[..n]),
            Err(_) => return Err(408),
        }
    }
    let head = String::from_utf8_lossy(&head);
    let mut words = head.lines().next().unwrap_or("").split(' ');
    match (words.next(), words.next(), words.next(), words.next()) {
        (Some(method), Some(path), Some("HTTP/1.1" | "HTTP/1.0"), None) => {
            let path = path.split('?').next().unwrap_or("");
            Ok((method.into(), path.into()))
        }
        _ => Err(400),
    }
}

fn reply(host: &Host, stream: &mut TcpStream) {
    const TEXT: &str = "text/plain; charset=utf-8";
    let asked = asked(stream);
    let body_wanted = !matches!(&asked, Ok((method, _)) if method == "HEAD");
    let health_body;
    let (code, kind, body): (u16, &str, &[u8]) = match &asked {
        Err(code) => (*code, TEXT, b"Bot Core couldn't read this request. Open / to see the page.\n"),
        Ok((method, _)) if method != "GET" && method != "HEAD" => (
            405,
            TEXT,
            "This address can’t accept reports. Nothing was saved.\nUse botcore in a terminal on Railway to add a report.\n".as_bytes(),
        ),
        Ok((_, path)) => match path.as_str() {
            "/" => (200, "text/html; charset=utf-8", &host.page),
            "/limits" => (200, TEXT, &host.limits),
            "/health" => {
                let (code, body) = health(host);
                health_body = body;
                (code, "application/json", &health_body)
            }
            _ => (404, TEXT, b"There's nothing here. Try / or /limits.\n"),
        },
    };
    let why = match code {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Bad Request",
    };
    let allow = if code == 405 {
        "allow: GET, HEAD\r\n"
    } else {
        ""
    };
    let head = format!(
        "HTTP/1.1 {code} {why}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n{allow}cache-control: no-cache\r\nx-content-type-options: nosniff\r\nreferrer-policy: no-referrer\r\nx-robots-tag: noindex\r\ncontent-security-policy: frame-ancestors 'none'\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.set_write_timeout(Some(WRITE));
    if stream.write_all(head.as_bytes()).is_ok() && body_wanted {
        let _ = stream.write_all(body);
    }
}

fn serve(host: &Arc<Host>, listener: &TcpListener) {
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        if host.visitors.fetch_add(1, SeqCst) >= VISITORS {
            host.visitors.fetch_sub(1, SeqCst);
            continue; // Closed unanswered. The page is one request, so a retry works.
        }
        let mine = Arc::clone(host);
        let started = thread::Builder::new().spawn(move || {
            reply(&mine, &mut stream);
            mine.visitors.fetch_sub(1, SeqCst);
        });
        if started.is_err() {
            host.visitors.fetch_sub(1, SeqCst);
        }
    }
}

/// Runs the owner's program once and waits for it, up to `limit`. What it prints
/// goes to this program's log.
fn feed_once(feed: &Path, home: &Path, limit: Duration) {
    let began = Instant::now();
    let mut child = match Command::new(feed)
        .current_dir(home)
        .stdin(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(why) => {
            return say(&format!(
                "feed: couldn't start ({why}). Check line 1. It must say what runs the file,\nas in #!/usr/bin/env python3."
            ));
        }
    };
    loop {
        match child.try_wait() {
            Ok(Some(done)) if done.success() => {
                return say(&format!(
                    "feed: finished in {} seconds.",
                    began.elapsed().as_secs()
                ));
            }
            Ok(Some(done)) => {
                return say(&format!(
                    "feed: failed ({done}). The timer will try again on schedule."
                ));
            }
            Err(why) => {
                return say(&format!(
                    "feed: lost track of the program ({why}). Check the log before restarting."
                ));
            }
            Ok(None) if began.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                return say(&format!(
                    "feed: stopped after {} seconds. Check why the program took so long.",
                    limit.as_secs()
                ));
            }
            Ok(None) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

fn runnable(feed: &Path) -> bool {
    fs::metadata(feed).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Which file this is, so a new or changed program is noticed.
fn which(feed: &Path) -> Option<(u64, i64, i64)> {
    let m = fs::metadata(feed).ok()?;
    Some((m.ino(), m.mtime(), m.mtime_nsec()))
}

/// Looks for `feed` every few seconds, so a new one needs no restart, and runs
/// it every `every`, counted from start to start. A new or changed one starts at
/// the next look. Two runs never overlap.
fn tend(host: &Host, every: Duration, look: Duration) {
    let feed = host.home.join("feed");
    let limit = every.min(Duration::from_secs(600));
    let (mut last, mut told, mut ran) = (None::<Instant>, None::<&str>, None);
    loop {
        host.well.store(writable(&host.home), SeqCst);
        let now = if runnable(&feed) {
            "ready"
        } else if feed.exists() {
            "can't run"
        } else {
            "none"
        };
        if told != Some(now) {
            told = Some(now);
            say(&match now {
                "ready" => format!(
                    "feed: found {}. It runs every {} minutes.",
                    feed.display(),
                    every.as_secs().div_ceil(60)
                ),
                "none" => format!(
                    "feed: no program found. Bot Core doesn't fetch reports on its own.\nTo add a program, save it as {}.",
                    feed.display()
                ),
                _ => format!(
                    "feed: can't run {} yet. To let the timer run it, use\nchmod +x {}",
                    feed.display(),
                    feed.display()
                ),
            });
        }
        let new = ran != which(&feed);
        if now == "ready" && (new || last.is_none_or(|t| t.elapsed() >= every)) {
            last = Some(Instant::now());
            feed_once(&feed, &host.home, limit);
            // Looked at after the run, so one that changes itself can't loop.
            ran = which(&feed);
        }
        thread::sleep(look);
    }
}

fn number(name: &str, or: u64, most: u64) -> Result<u64, String> {
    match env::var(name) {
        Err(_) => Ok(or),
        Ok(text) if text.trim().is_empty() => Ok(or),
        Ok(text) => match text.trim().parse() {
            Ok(n) if (1..=most).contains(&n) => Ok(n),
            _ => Err(format!(
                "{name} is {text}. Set it to a whole number from 1 to {most}."
            )),
        },
    }
}

fn run() -> Result<(), String> {
    let port = number("PORT", 8080, 65_535)? as u16;
    let minutes = number("FEED_MINUTES", 60, 10_080)?;
    let app = PathBuf::from(env::var_os("BOTCORE_APP").unwrap_or_else(|| "/app".into()));
    let home = PathBuf::from(
        env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .ok_or("Bot Core has nowhere to save bots. Set HOME to your home folder.")?,
    );
    let read = |name: &str| {
        fs::read(app.join(name)).map_err(|why| format!("{}: {why}", app.join(name).display()))
    };
    let version = Command::new(app.join("botcore"))
        .arg("--version")
        .output()
        .map_err(|why| {
            format!("Bot Core didn't start ({why}). Check the startup log and try again.")
        })?;
    let version = String::from_utf8_lossy(&version.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_owned();
    if !version.starts_with("Bot Core ") || version.contains(['"', '\\']) {
        return Err("Bot Core didn't report a version. Check the program in the terminal.".into());
    }
    let host = Arc::new(Host {
        page: read("bot-core.html")?,
        limits: read("LIMITS.md")?,
        kept: kept(&home),
        well: AtomicBool::new(writable(&home)),
        visitors: AtomicUsize::new(0),
        version,
        home,
    });
    say(&format!(
        "{} is ready. Bots are saved in {}.",
        host.version,
        host.home.join("botcore-bots").display()
    ));
    if host.kept == Some(false) {
        say(&format!(
            "WARNING: No volume is attached at {}. The next deploy will erase bots\nmade here. Attach a volume before making bots.",
            host.home.display()
        ));
    }
    if !host.well.load(SeqCst) {
        say(&format!(
            "WARNING: Bot Core can't save bots in {}.\nCheck the space on the volume and whether you can write to the folder.",
            host.home.display()
        ));
    }
    // Railway's private network is IPv6. A dual-stack socket takes both.
    let listener = TcpListener::bind((Ipv6Addr::UNSPECIFIED, port))
        .or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)))
        .map_err(|why| {
            format!("Port {port} is unavailable ({why}). Check whether it's already in use.")
        })?;
    say(&format!(
        "The page is on port {}.",
        listener.local_addr().map_err(|why| why.to_string())?.port()
    ));
    let tended = Arc::clone(&host);
    thread::spawn(move || tend(&tended, Duration::from_secs(minutes * 60), LOOK));
    serve(&host, &listener);
    Ok(())
}

fn main() {
    if let Err(why) = run() {
        eprintln!("{why}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let home = env::temp_dir().join(format!("botcore-host-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir(&home).unwrap();
        home
    }
    fn save(home: &Path, text: &str) -> PathBuf {
        let feed = home.join("feed");
        fs::write(&feed, text).unwrap();
        fs::set_permissions(&feed, fs::Permissions::from_mode(0o755)).unwrap();
        feed
    }
    fn lines(home: &Path) -> usize {
        fs::read_to_string(home.join("ran")).map_or(0, |t| t.lines().count())
    }

    #[test]
    fn a_feed_saved_later_is_found_and_runs_on_time_without_overlapping() {
        let home = home("timer");
        let host = Host {
            page: vec![],
            limits: vec![],
            version: "Bot Core".into(),
            home: home.clone(),
            kept: None,
            well: AtomicBool::new(false),
            visitors: AtomicUsize::new(0),
        };
        thread::spawn(move || tend(&host, Duration::from_millis(400), Duration::from_millis(20)));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(lines(&home), 0);
        // Each run marks its start and end. Two at once would interleave.
        save(
            &home,
            "#!/bin/sh\necho start >> ran\nsleep 0.1\necho end >> ran\n",
        );
        thread::sleep(Duration::from_millis(1500));
        let ran = fs::read_to_string(home.join("ran")).unwrap();
        let marks = ran.lines().collect::<Vec<_>>();
        assert!((4..=10).contains(&marks.len()), "{marks:?}");
        assert!(
            marks
                .chunks(2)
                .all(|m| m[0] == "start" && m.get(1).is_none_or(|e| *e == "end")),
            "{marks:?}"
        );
        fs::remove_file(home.join("feed")).unwrap();
        thread::sleep(Duration::from_millis(300));
        let before = lines(&home);
        thread::sleep(Duration::from_millis(600));
        assert_eq!(lines(&home), before, "a removed feed doesn't run");
    }

    #[test]
    fn a_new_feed_doesnt_wait_for_the_old_ones_hour() {
        let home = home("again");
        let host = Host {
            page: vec![],
            limits: vec![],
            version: "Bot Core".into(),
            home: home.clone(),
            kept: None,
            well: AtomicBool::new(false),
            visitors: AtomicUsize::new(0),
        };
        thread::spawn(move || tend(&host, Duration::from_secs(3600), Duration::from_millis(20)));
        for times in 1..=3 {
            // The second replaces the first in one step, too quickly to be missed.
            let text = format!("#!/bin/sh\necho once >> ran\n# {times}\necho >> \"$0\"\n");
            let new = home.join("new");
            fs::rename(save(&home, &text), &new).unwrap();
            fs::rename(&new, home.join("feed")).unwrap();
            thread::sleep(Duration::from_millis(500));
            assert_eq!(lines(&home), times, "a change starts one run, and only one");
        }
    }

    #[test]
    fn a_feed_that_hangs_fails_or_cant_start_ends() {
        let home = home("bad");
        let long = Duration::from_millis(300);
        let began = Instant::now();
        feed_once(&save(&home, "#!/bin/sh\nexec sleep 30\n"), &home, long);
        feed_once(&save(&home, "#!/bin/sh\nexit 3\n"), &home, long);
        feed_once(&save(&home, "#!/no/such/program\n"), &home, long);
        feed_once(&home.join("nothing"), &home, long);
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn only_a_program_can_be_the_feed() {
        let home = home("mode");
        let feed = save(&home, "#!/bin/sh\n");
        assert!(runnable(&feed));
        fs::set_permissions(&feed, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!runnable(&feed));
        fs::remove_file(&feed).unwrap();
        fs::create_dir(&feed).unwrap();
        assert!(!runnable(&feed), "a folder isn't one");
    }
}
