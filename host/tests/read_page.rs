//! read-page beside a stand-in bot and a stand-in site, from start to stop.
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct Site {
    page: String,
    robots: Option<String>,
    moved: Option<String>,
    /// A file that goes away while the page is being read.
    stopped: Option<PathBuf>,
    /// The computer has no network.
    offline: bool,
    asked: Vec<String>,
}
struct Try {
    at: PathBuf,
    port: u16,
    site: Arc<Mutex<Site>>,
}

/// A bot that writes down what it's told, and a site with one page.
fn set_up(name: &str) -> Try {
    let at = std::env::temp_dir().join(format!("read-page-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&at);
    fs::create_dir_all(at.join("bin")).unwrap();
    fs::create_dir_all(at.join("home")).unwrap();
    let bot = "#!/bin/sh\n[ \"$2 $3\" = 'check gone' ] && { echo \"There's no bot named gone.\" >&2; exit 3; }\nif [ \"$2\" = check ]; then echo 'It is running.'; [ -e \"$HOME/told\" ] && echo 'Latest answer' && printf 'WAIT · '; echo 'Town-Office · Friday · snowfall · at least 5 inches'; exit; fi\necho \"$*\" >> \"$HOME/told\"; echo told\n";
    let program = at.join("bin/botcore");
    fs::write(&program, bot).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let site = Arc::new(Mutex::new(Site::default()));
    let theirs = Arc::clone(&site);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut head = Vec::new();
            let mut byte = [0; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let path = head.split(' ').nth(1).unwrap_or("").to_owned();
            let mut site = theirs.lock().unwrap();
            if site.offline {
                continue;
            }
            site.asked.push(head);
            if path == "/snow"
                && let Some(job) = site.stopped.take()
            {
                fs::remove_file(job).unwrap();
            }
            let (code, more, body) = match (path.as_str(), &site.moved) {
                ("/robots.txt", _) => match &site.robots {
                    Some(text) => ("200 OK", String::new(), text.clone()),
                    None => ("404 Not Found", String::new(), String::new()),
                },
                ("/snow", Some(to)) => ("302 Found", format!("location: {to}\r\n"), String::new()),
                ("/snow" | "/closed", _) => ("200 OK", String::new(), site.page.clone()),
                _ => ("401 Unauthorized", String::new(), "Sign in".into()),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {code}\r\n{more}content-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Try { at, port, site }
}
/// Changes a file at once, so a window that's reading never sees half of it.
fn whole(at: &Path, text: &str) {
    let new = at.with_extension("new");
    fs::write(&new, text).unwrap();
    fs::rename(new, at).unwrap();
}
impl Try {
    fn page(&self, text: &str) {
        self.site.lock().unwrap().page = format!("<html><p>{text}</p></html>");
    }
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
    fn run(&self, words: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_read-page"))
            .args(words)
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.at.join("bin").display()),
            )
            .env("HOME", self.at.join("home"))
            .env("READ_PAGE_TIMER", "1")
            .output()
            .unwrap();
        assert!(
            out.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    }
    fn on(&self, what: &str, path: &str) -> (bool, String) {
        self.run(&[
            what,
            "snow-bot",
            &self.url(path),
            "Friday snowfall:",
            "final",
        ])
    }
    fn told(&self) -> Vec<String> {
        fs::read_to_string(self.at.join("home/told"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim_start_matches("--bot tell ").to_owned())
            .collect()
    }
    /// How often the page itself was asked for.
    fn visits(&self) -> usize {
        let site = self.site.lock().unwrap();
        site.asked
            .iter()
            .filter(|a| a.starts_with("GET /snow "))
            .count()
    }
    /// Puts the last visits back by an hour, as if the time had passed.
    fn an_hour_later(&self) {
        for copy in fs::read_dir(self.at.join("home/read-page-copies")).unwrap() {
            let copy = copy.unwrap().path();
            let text = fs::read_to_string(&copy).unwrap();
            let (read, rest) = text.split_once('\n').unwrap();
            let read = read.parse::<u64>().unwrap() - 3600;
            whole(&copy, &format!("{read}\n{rest}"));
        }
        let file = self.at.join("home/read-page-bots/snow-bot");
        let text = fs::read_to_string(&file).unwrap();
        let mut lines = text.lines().map(str::to_owned).collect::<Vec<_>>();
        let read: u64 = lines[5].parse().unwrap();
        lines[5] = (read - 3600).to_string();
        whole(&file, &(lines.join("\n") + "\n"));
    }
    /// Puts the last visit back by some seconds.
    fn earlier(&self, by: i64) {
        let file = self.at.join("home/read-page-bots/snow-bot");
        let text = fs::read_to_string(&file).unwrap();
        let (rest, read) = text.trim_end().rsplit_once('\n').unwrap();
        let read = read.parse::<i64>().unwrap() - by;
        whole(&file, &format!("{rest}\n{read}\n"));
    }
    /// The timer runs what start saved.
    fn timer(&self) -> (bool, String) {
        let ours = PathBuf::from(env!("CARGO_BIN_EXE_read-page"));
        let path = [&self.at.join("bin"), ours.parent().unwrap()].map(|p| p.display().to_string());
        let out = Command::new(self.at.join("home/feed"))
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", path.join(":")))
            .env("HOME", self.at.join("home"))
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    }
}

#[test]
fn it_follows_a_page_from_no_number_to_the_final_one_and_stops() {
    let t = set_up("whole");
    let feed = t.at.join("home/feed");
    t.page("Friday snowfall: not measured yet");
    let (well, said) = t.on("start", "/snow");
    assert!(
        well && said.contains("“not measured yet”. No number yet."),
        "{said}"
    );
    assert!(t.told().is_empty() && feed.exists());
    t.page("Friday snowfall: 4.5 inches (preliminary)");
    let before = t.visits();
    assert!(t.timer().1.contains("read less than an hour ago"));
    assert_eq!(t.visits(), before, "it read the page twice in an hour");
    t.an_hour_later();
    assert!(t.timer().0);
    assert_eq!(t.told(), ["snow-bot Town-Office 4.5 --draft"]);
    t.page("Friday snowfall: 6.5 inches (final)");
    t.an_hour_later();
    assert!(t.timer().0);
    assert_eq!(t.told()[1..], ["snow-bot Town-Office 6.5"]);
    // A page that lost its words says so, and the run counts as failed.
    t.page("We moved!");
    t.an_hour_later();
    let (well, said) = t.timer();
    assert!(
        !well && said.contains("nothing was sent. read-page couldn't find “Friday snowfall:”."),
        "{said}"
    );
    assert_eq!(t.told().len(), 2);
    assert!(t.run(&["list"]).1.contains("snow-bot: http://127.0.0.1"));
    assert!(t.run(&["stop", "snow-bot"]).0);
    assert!(!feed.exists() && !t.run(&["stop", "snow-bot"]).0);
    assert_eq!(t.run(&["list"]).1, "No pages are active.\n");
}

/// Two bots can ask about one page. The site still gets one visit an hour.
#[test]
fn two_bots_on_one_page_read_it_once_an_hour() {
    let t = set_up("two");
    t.page("Friday snowfall: not measured yet");
    assert!(t.on("start", "/snow").0);
    t.an_hour_later();
    let (well, said) = t.run(&["start", "b", &t.url("/snow"), "Friday snowfall:", "final"]);
    assert!(well, "{said}");
    let before = t.visits();
    // The first bot's hour is up. The page's isn't, so it gets the copy.
    let (well, said) = t.timer();
    assert!(
        well && said.contains("snow-bot: After")
            && said.contains("b was read less than an hour ago."),
        "{said}"
    );
    assert_eq!(t.visits(), before);
    t.an_hour_later();
    assert!(t.timer().0);
    assert_eq!(t.visits(), before + 1);
}

/// However it's started, a page is read once an hour at most.
#[test]
fn trying_again_within_the_hour_uses_the_copy() {
    let t = set_up("again");
    t.page("Friday snowfall: 4.5 inches (preliminary)");
    let (well, said) = t.run(&["try", "snow-bot", &t.url("/snow"), "Friday snow:", "final"]);
    assert!(
        !well && said.contains("couldn't find “Friday snow:”"),
        "{said}"
    );
    t.page("Friday snowfall: 6.5 inches (final)");
    for what in ["try", "start", "start"] {
        let (well, said) = t.on(what, "/snow");
        assert!(well && said.contains("The page shows 4.5 after"), "{said}");
    }
    assert_eq!(t.visits(), 1);
    assert!(t.run(&["stop", "snow-bot"]).0 && t.on("start", "/snow").0);
    assert_eq!(t.visits(), 1);
    // A page that says no was still asked.
    let gone = |t: &Try| {
        let site = t.site.lock().unwrap();
        site.asked
            .iter()
            .filter(|a| a.starts_with("GET /none "))
            .count()
    };
    for _ in 0..2 {
        let (well, said) = t.on("try", "/none");
        assert!(!well && said.contains("The page gave error 401."), "{said}");
    }
    assert_eq!(gone(&t), 1);
    t.an_hour_later();
    let (well, said) = t.on("try", "/snow");
    assert!(well && said.contains("The page shows 6.5 after"), "{said}");
    assert_eq!(t.visits(), 2);
}

/// The page counts one thing and the bot another.
#[test]
fn a_page_in_another_unit_is_refused() {
    let t = set_up("unit");
    t.page("Friday snowfall: 15 cm (final)");
    let page = t.url("/snow");
    for unit in [None, Some("cm"), Some("-")] {
        let mut line = vec!["start", "snow-bot", &page, "Friday snowfall:", "final"];
        line.extend(unit);
        let (well, said) = t.run(&line);
        assert!(
            !well && said.contains("read-page can't convert units."),
            "{said}"
        );
    }
    assert!(t.told().is_empty() && !t.at.join("home/feed").exists());
}

/// A page keeps last week's number until this week's is in.
#[test]
fn a_number_that_was_finished_before_the_start_isnt_sent() {
    let t = set_up("old");
    t.page("Friday snowfall: 6.5 inches (final)");
    let (well, said) = t.on("start", "/snow");
    assert!(
        well && said.contains("Nothing was sent")
            && said.contains("\nbotcore --bot tell snow-bot Town-Office 6.5\n"),
        "{said}"
    );
    t.an_hour_later();
    let (well, said) = t.timer();
    assert!(
        well && said.contains("Nothing was sent. The page already showed 6.5 when you started."),
        "{said}"
    );
    // A page that didn't open says nothing about the old number.
    t.page("We moved!");
    t.an_hour_later();
    assert!(!t.timer().0);
    t.page("Friday snowfall: 6.5 inches (final)");
    t.an_hour_later();
    assert!(t.timer().0 && t.told().is_empty());
    // Once the page has moved on, even the same number is a new one.
    t.page("Friday snowfall: not measured yet");
    t.an_hour_later();
    assert!(t.timer().0 && t.told().is_empty());
    t.page("Friday snowfall: 6.5 inches (final)");
    t.an_hour_later();
    assert!(t.timer().0);
    assert_eq!(t.told(), ["snow-bot Town-Office 6.5"]);
    // Another finished number is new too.
    let t = set_up("other");
    t.page("Friday snowfall: 6.5 inches (final)");
    assert!(t.on("start", "/snow").0);
    t.page("Friday snowfall: 2 inches (final)");
    t.an_hour_later();
    assert!(t.timer().0);
    assert_eq!(t.told(), ["snow-bot Town-Office 2"]);
}

#[test]
fn a_try_sends_and_saves_nothing() {
    let t = set_up("try");
    t.page("<h1>Pinehill snow</h1><p>Last Friday snowfall: 6.5 inches (final)</p><p>More</p>");
    let (well, said) = t.on("try", "/snow");
    assert!(
        well && said.contains("The line on the page: Last Friday snowfall: 6.5 inches (final)\n")
            && said.contains("The page shows 6.5 after “Friday snowfall:”. That number is final.")
            && said.contains("Nothing was sent."),
        "{said}"
    );
    assert!(
        t.told().is_empty()
            && !t.at.join("home/feed").exists()
            && !t.at.join("home/read-page-bots").exists()
    );
}

#[test]
fn it_says_what_it_is_and_obeys_the_site() {
    let t = set_up("site");
    t.page("Friday snowfall: 6.5 inches (final)");
    t.site.lock().unwrap().robots = Some("User-agent: *\nDisallow: /closed\n".into());
    let (well, said) = t.on("start", "/closed");
    assert!(
        !well && said.contains("asks programs to stay out, so read-page didn't open this page"),
        "{said}"
    );
    {
        let site = t.site.lock().unwrap();
        assert!(
            site.asked.iter().all(|a| a.starts_with("GET /robots.txt ")),
            "{:?}",
            site.asked
        );
        assert!(
            site.asked[0]
                .to_lowercase()
                .contains("user-agent: read-page/0.1 (one person's bot core copy")
        );
    }
    // A redirect into the closed part is asked about again.
    t.site.lock().unwrap().moved = Some("/closed".into());
    let (well, said) = t.on("start", "/snow");
    assert!(
        !well && said.contains("asks programs to stay out"),
        "{said}"
    );
    assert!(
        !t.site
            .lock()
            .unwrap()
            .asked
            .iter()
            .any(|a| a.starts_with("GET /closed "))
    );
    // A page behind a sign-in is where it stops.
    let (well, said) = t.on("start", "/mine");
    assert!(
        !well && said.contains("It needs a sign-in or blocks programs."),
        "{said}"
    );
    assert!(t.told().is_empty() && !t.at.join("home/feed").exists());
}

#[test]
fn it_keeps_out_of_the_way_of_your_own_program_and_names_a_missing_bot() {
    let t = set_up("mine");
    t.page("Friday snowfall: 6.5 inches (final)");
    let feed = t.at.join("home/feed");
    fs::write(&feed, "#!/bin/sh\necho mine\n").unwrap();
    let (well, said) = t.on("start", "/snow");
    assert!(
        !well && said.contains("The timer can run one program. There's already one at "),
        "{said}"
    );
    assert_eq!(fs::read_to_string(&feed).unwrap(), "#!/bin/sh\necho mine\n");
    assert!(t.told().is_empty());
    let (well, said) = t.run(&["watch"]);
    assert!(well && said.contains("timer reads every hour"), "{said}");
    let (well, said) = t.run(&["try", "gone", &t.url("/snow"), "Friday snowfall:", "final"]);
    assert!(
        !well && said.contains("There's no bot named gone."),
        "{said}"
    );
    let (well, said) = t.run(&[
        "try",
        "snow-bot",
        &t.url("/snow"),
        "Friday",
        "snowfall:",
        "final",
        "x",
    ]);
    assert!(!well && said.contains("in quotes"), "{said}");
}

#[test]
fn stopped_while_it_reads_it_stays_stopped() {
    let t = set_up("stopped");
    t.page("Friday snowfall: not measured yet");
    assert!(t.on("start", "/snow").0);
    let job = t.at.join("home/read-page-bots/snow-bot");
    t.page("Friday snowfall: 6.5 inches (final)");
    t.an_hour_later();
    t.site.lock().unwrap().stopped = Some(job.clone());
    let (well, said) = t.timer();
    assert!(well && !job.exists() && t.told().is_empty(), "{said}");
}

/// A computer that wakes has no network at first. Nothing was asked of the site,
/// so the window doesn't wait a whole hour, a few times.
#[test]
fn with_no_network_the_window_tries_again_in_five_minutes() {
    let t = set_up("wake");
    t.page("Friday snowfall: not measured yet");
    let page = t.url("/snow");
    let start = ["start", "snow-bot", &page, "Friday snowfall:", "final"];
    let window = Window::open(&t, &start, "one");
    window.says("Keep this window open");
    t.site.lock().unwrap().offline = true;
    t.page("Friday snowfall: 6.5 inches (final)");
    t.an_hour_later();
    for more in (1..=5).rev() {
        window.says(&format!(
            "It tries again in five minutes. {more} more attempt{} left.",
            if more == 1 { "" } else { "s" }
        ));
        t.earlier(5 * 60);
    }
    window.says("It tries again in an hour.");
    // Now it does wait.
    t.site.lock().unwrap().offline = false;
    t.earlier(5 * 60);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!((t.told().len(), t.visits()), (0, 1));
    // The next hour finds the network down once, then up.
    t.site.lock().unwrap().offline = true;
    t.earlier(3600);
    let twice = "It tries again in five minutes. 5 more attempts left.";
    for _ in 0..100 {
        let said = fs::read_to_string(&window.1).unwrap_or_default();
        if said.matches(twice).count() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    t.site.lock().unwrap().offline = false;
    t.earlier(5 * 60);
    window.says("That number is final.\ntold\n");
    assert_eq!(t.visits(), 2);
}

/// Someone who keeps the program in their own folder has a file of that name there.
#[test]
fn the_program_can_be_in_the_home_folder() {
    let t = set_up("athome");
    t.page("Friday snowfall: 4.5 inches (preliminary)");
    fs::copy(env!("CARGO_BIN_EXE_read-page"), t.at.join("home/read-page")).unwrap();
    let (well, said) = t.on("start", "/snow");
    assert!(well && t.told().len() == 1, "{said}");
    assert!(t.on("start", "/snow").0);
    let (well, said) = t.run(&["stop", "snow-bot"]);
    assert!(well, "{said}");
}

/// A clock that's put back by ten minutes hasn't made an hour pass.
#[test]
fn a_clock_put_back_isnt_an_hour() {
    let t = set_up("clock");
    t.page("Friday snowfall: not measured yet");
    assert!(t.on("start", "/snow").0);
    t.earlier(-10 * 60);
    let (well, said) = t.timer();
    assert!(well && said.contains("less than an hour ago"), "{said}");
    assert_eq!(t.visits(), 1);
}

/// When it can't write down that it read the page, it still waits an hour.
#[test]
fn a_window_that_cant_save_doesnt_ask_the_page_again() {
    let t = set_up("full");
    let page = t.url("/snow");
    let start = ["start", "snow-bot", &page, "Friday snowfall:", "final"];
    t.page("Friday snowfall: not measured yet");
    let window = Window::open(&t, &start, "one");
    window.says("Keep this window open");
    // Nothing can be saved where a file is in the folder's place.
    let copies = t.at.join("home/read-page-copies");
    fs::remove_dir_all(&copies).unwrap();
    fs::write(&copies, "").unwrap();
    let job = t.at.join("home/read-page-bots/snow-bot");
    let text = fs::read_to_string(&job).unwrap();
    let (rest, _) = text.trim_end().rsplit_once('\n').unwrap();
    whole(&job, &format!("{rest}\n1\n"));
    window.says("Couldn't save ");
    window.says("again in an hour");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(t.visits(), 2);
}

/// On the owner's own computer there's no timer. The window it was started in is
/// the timer, and it uses the botcore beside it.
struct Window(std::process::Child, PathBuf);
impl Window {
    fn open(t: &Try, words: &[&str], name: &str) -> Self {
        let beside = t.at.join("folder");
        fs::create_dir_all(&beside).unwrap();
        for (from, to) in [
            (PathBuf::from(env!("CARGO_BIN_EXE_read-page")), "read-page"),
            (t.at.join("bin/botcore"), "botcore"),
        ] {
            if !beside.join(to).exists() {
                // A fresh copy can be busy while another test starts a program.
                fs::hard_link(&from, beside.join(to))
                    .or_else(|_| fs::copy(&from, beside.join(to)).map(|_| ()))
                    .unwrap();
            }
        }
        let says = t.at.join(name);
        let child = Command::new(beside.join("read-page"))
            .args(words)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", t.at.join("home"))
            .env("READ_PAGE_LOOKS_EVERY", "50")
            .stdout(fs::File::create(&says).unwrap())
            .spawn()
            .unwrap();
        Self(child, says)
    }
    fn says(&self, what: &str) -> String {
        let mut text = String::new();
        for _ in 0..100 {
            // It may be halfway through a line.
            text = String::from_utf8_lossy(&fs::read(&self.1).unwrap()).into_owned();
            if text.contains(what) {
                return text;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("it never said {what}: {text}");
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn on_a_computer_with_no_timer_its_own_window_reads_every_hour() {
    let t = set_up("window");
    let page = t.url("/snow");
    let start = ["start", "snow-bot", &page, "Friday snowfall:", "final"];
    t.page("Friday snowfall: not measured yet");
    let window = Window::open(&t, &start, "one");
    let said = window.says("Keep this window open");
    assert!(said.contains("./botcore --bot check snow-bot"), "{said}");
    assert!(said.contains("./read-page stop snow-bot") && said.contains("./read-page watch"));
    assert!(!t.at.join("home/feed").exists());
    // Within the hour it leaves the page alone.
    t.page("Friday snowfall: 6.5 inches (final)");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(t.visits(), 1);
    t.an_hour_later();
    window.says("That number is final.\ntold\n");
    assert_eq!(t.told(), ["snow-bot Town-Office 6.5"]);
    assert_eq!(t.visits(), 2);
    // A second window doesn't read beside the first.
    let mut second = Window::open(&t, &["watch"], "two");
    second.says("Your other window now reads this page every hour too.");
    assert!(second.0.wait().unwrap().success());
    // Stopped from another window, it ends by itself.
    let (well, _) = t.run(&["stop", "snow-bot"]);
    assert!(well);
    let mut window = window;
    window.says("There are no more pages to read. read-page has stopped.");
    assert!(window.0.wait().unwrap().success());
}

#[test]
fn a_closed_window_takes_up_where_it_left_off() {
    let t = set_up("closed");
    t.page("Friday snowfall: 4.5 inches (preliminary)");
    let page = t.url("/snow");
    let start = ["start", "snow-bot", &page, "Friday snowfall:", "final"];
    Window::open(&t, &start, "one").says("Keep this window open");
    assert_eq!(t.told(), ["snow-bot Town-Office 4.5 --draft"]);
    t.page("Friday snowfall: 6.5 inches (final)");
    t.an_hour_later();
    let window = Window::open(&t, &["watch"], "two");
    window.says("That number is final.\ntold\n");
    assert_eq!(t.told().last().unwrap(), "snow-bot Town-Office 6.5");
}
