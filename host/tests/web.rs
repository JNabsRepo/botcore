//! The host as Railway would run it: one address, one home folder.
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Up {
    child: Child,
    port: u16,
    home: PathBuf,
}
impl Drop for Up {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A stand-in for the botcore program. Only its version is asked for here.
fn app(name: &str) -> (PathBuf, PathBuf) {
    let at = std::env::temp_dir().join(format!("botcore-host-web-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&at);
    let (app, home) = (at.join("app"), at.join("home"));
    fs::create_dir_all(&app).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::write(
        app.join("bot-core.html"),
        "<!doctype html><title>page</title>",
    )
    .unwrap();
    fs::write(app.join("LIMITS.md"), "# What it does \u{2019}\n").unwrap();
    program(
        &app.join("botcore"),
        "#!/bin/sh\necho 'Bot Core 0.0.0 (build test)'\n",
    );
    (app, home)
}
fn program(at: &Path, text: &str) {
    fs::write(at, text).unwrap();
    fs::set_permissions(at, fs::Permissions::from_mode(0o755)).unwrap();
}
fn command(app: &Path, home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_botcore-host"));
    c.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("BOTCORE_APP", app)
        .stdin(Stdio::null());
    c
}
fn up(name: &str, extra: &[(&str, &str)]) -> Up {
    let (app, home) = app(name);
    // Another program can take a free port before the host does. Then the host
    // stops, and this tries the next one.
    for _ in 0..5 {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let log = fs::File::create(home.join("log")).unwrap();
        let child = command(&app, &home)
            .env("PORT", port.to_string())
            .envs(extra.iter().copied())
            .stdout(log)
            .spawn()
            .unwrap();
        let mut up = Up {
            child,
            port,
            home: home.clone(),
        };
        let until = Instant::now() + Duration::from_secs(10);
        while up.child.try_wait().unwrap().is_none() {
            if up.log().contains("The page is on port ") {
                return up;
            }
            assert!(Instant::now() < until, "it didn't open its port");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    panic!("the host stopped five times");
}
impl Up {
    fn raw(&self, request: &[u8]) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let _ = s.write_all(request);
        let mut all = Vec::new();
        let end = s.read_to_end(&mut all);
        assert!(!all.is_empty(), "no reply: {end:?}\n{}", self.log());
        String::from_utf8(all).unwrap()
    }
    fn ask(&self, method: &str, path: &str) -> (u16, String, String) {
        let all = self.raw(
            format!("{method} {path} HTTP/1.1\r\nhost: healthcheck.railway.app\r\n\r\n").as_bytes(),
        );
        let (head, body) = all.split_once("\r\n\r\n").expect("a whole head");
        (head[9..12].parse().unwrap(), head.into(), body.into())
    }
    fn log(&self) -> String {
        fs::read_to_string(self.home.join("log")).unwrap()
    }
}

#[test]
fn it_shows_the_page_the_limits_and_its_health() {
    let up = up("shows", &[]);
    let (code, head, body) = up.ask("GET", "/");
    assert_eq!(
        (code, body.as_str()),
        (200, "<!doctype html><title>page</title>")
    );
    assert!(head.contains("content-type: text/html; charset=utf-8"));
    assert!(head.contains("frame-ancestors 'none'") && head.contains("nosniff"));
    assert_eq!(up.ask("GET", "/?utm=1").0, 200);
    assert_eq!(up.ask("GET", "/limits").2, "# What it does \u{2019}\n");
    let (code, _, body) = up.ask("GET", "/health");
    assert_eq!(code, 200);
    assert_eq!(
        body,
        "{\"ok\":true,\"core\":\"Bot Core 0.0.0 (build test)\",\"keeps_bots_after_a_deploy\":null}\n"
    );
    let (code, head, body) = up.ask("HEAD", "/");
    assert_eq!((code, body.as_str()), (200, ""));
    assert!(head.contains("content-length: 34"));
}

#[test]
fn it_takes_nothing_in_over_the_web() {
    let up = up("nothing", &[]);
    fs::create_dir_all(up.home.join("botcore-bots/snow-bot")).unwrap();
    fs::write(up.home.join("botcore-bots/snow-bot/owner.redb"), "secret").unwrap();
    for path in [
        "/botcore-bots",
        "/../home/log",
        "/%2e%2e/home/log",
        "/etc/passwd",
        "/LIMITS.md",
        "//",
        "http://x/",
    ] {
        let (code, _, body) = up.ask("GET", path);
        assert_eq!(code, 404, "{path}");
        assert!(!body.contains("secret") && !body.contains("root:"));
    }
    for method in ["POST", "PUT", "DELETE", "PATCH", "OPTIONS", "get"] {
        assert_eq!(up.ask(method, "/").0, 405, "{method}");
    }
}

#[test]
fn a_bad_or_slow_visitor_doesnt_stop_it() {
    let up = up("bad", &[]);
    assert!(up.raw(b"nonsense\r\n\r\n").starts_with("HTTP/1.1 400"));
    assert!(
        up.raw(b"GET / HTTP/1.1 more\r\n\r\n")
            .starts_with("HTTP/1.1 400")
    );
    assert!(up.raw(b"\xff\xfe\r\n\r\n").starts_with("HTTP/1.1 400"));
    let long = format!("GET / HTTP/1.1\r\nx: {}\r\n\r\n", "a".repeat(8 * 1024));
    let said = up.raw(long.as_bytes());
    assert!(
        said.is_empty() || said.starts_with("HTTP/1.1 431"),
        "{said}"
    );
    // More visitors than it keeps, all silent. They time out and it recovers.
    let silent = (0..80)
        .filter_map(|_| TcpStream::connect(("127.0.0.1", up.port)).ok())
        .collect::<Vec<_>>();
    std::thread::sleep(Duration::from_millis(5600));
    assert_eq!(up.ask("GET", "/health").0, 200);
    drop(silent);
}

#[test]
fn a_feed_runs_at_the_start_and_the_log_says_so() {
    let (app, home) = app("feed");
    program(&home.join("feed"), "#!/bin/sh\necho \"$PWD\" > ran\n");
    let log = fs::File::create(home.join("log")).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = command(&app, &home)
        .env("PORT", port.to_string())
        .stdout(log)
        .spawn()
        .unwrap();
    let up = Up { child, port, home };
    let until = Instant::now() + Duration::from_secs(5);
    while !up.log().contains("feed: finished") {
        assert!(Instant::now() < until, "{}", up.log());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        up.log().contains("It runs every 60 minutes."),
        "{}",
        up.log()
    );
    let ran = fs::read_to_string(up.home.join("ran")).unwrap();
    assert_eq!(
        Path::new(ran.trim()).canonicalize().unwrap(),
        up.home.canonicalize().unwrap()
    );
}

#[test]
fn on_railway_it_says_whether_bots_outlive_a_deploy() {
    let bare = up("bare", &[("RAILWAY_ENVIRONMENT_ID", "e")]);
    assert!(
        bare.ask("GET", "/health")
            .2
            .contains("\"keeps_bots_after_a_deploy\":false")
    );
    assert!(
        bare.log().contains("WARNING: No volume is attached at "),
        "{}",
        bare.log()
    );
    let at = std::env::temp_dir();
    let kept = up(
        "kept",
        &[
            ("RAILWAY_ENVIRONMENT_ID", "e"),
            ("RAILWAY_VOLUME_MOUNT_PATH", at.to_str().unwrap()),
        ],
    );
    assert!(
        kept.ask("GET", "/health")
            .2
            .contains("\"keeps_bots_after_a_deploy\":true")
    );
    assert!(!kept.log().contains("WARNING"), "{}", kept.log());
}

#[test]
fn a_wrong_setting_is_named_and_stops_it() {
    let (app, home) = app("settings");
    for (name, bad) in [
        ("PORT", "0"),
        ("PORT", "web"),
        ("FEED_MINUTES", "0"),
        ("FEED_MINUTES", "1.5"),
    ] {
        let out = command(&app, &home).env(name, bad).output().unwrap();
        assert!(!out.status.success());
        let why = String::from_utf8(out.stderr).unwrap();
        assert!(why.contains(name) && why.contains(bad), "{why}");
    }
}
