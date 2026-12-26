//! `--pack open|run|test FOLDER`: a pack somebody bought, from the folder they
//! unzipped to an answer on their own records.
//!
//! Every command reads the folder first and runs nothing until each package in
//! it carries our signature and the license file names this pack and edition.
//! The license is read from the folder every time, so taking the file out
//! stops the pack. Each pack version keeps a private project of its own:
//!
//! ```text
//! ~/botcore-packs/weather-highs-1.0.0/
//!   core/       a Bot Core home: the packages, the license proofs, the runs
//!   answers/    every answer on the person's own records, to read or to parse
//!   pack.json   which projects in core/ are in use
//! ```
//!
//! Two projects share that home. One holds the pack's sample day. The other
//! runs the person's records, each run on exactly the files it was given, so a
//! made-up record can never stand in for one that's missing.
use super::*;
use crate::{
    components::{
        packages,
        pkgcore::{self, Package},
    },
    data::space,
    platform, strict,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions, TryLockError},
    sync::LazyLock,
};

static WORDS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../messages/pack-words.json"))
        .expect("messages/pack-words.json is valid JSON")
});
/// The public halves of the keys that sign our packs.
const KEYS: &str = include_str!("pack-keys.json");
/// The folder in the person's home folder that holds every pack's project.
const PACKS: &str = "botcore-packs";
/// Where the program itself comes from.
const PROGRAM: &str = "https://github.com/JNabsRepo/botcore";
/// Runs one project keeps before the next one starts, so its record stays
/// quick to save.
const RUNS: u64 = 200;
/// The queue node a pack's recipe names for what a person should decide on.
const PROPOSAL: &str = "review";

/// Where packs keep their projects and which keys may sign them. The program
/// fills this in; tests bring their own.
pub struct Place {
    pub packs: PathBuf,
    pub keys: Vec<Value>,
}
impl Place {
    /// This person's own, unless they hold somebody else's assigned grant.
    pub fn here() -> R<Self> {
        if std::env::var_os("BOTCORE_GRANT").is_some() {
            return Err(say("K26", &[]));
        }
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .filter(|h| !h.is_empty())
            .map_or_else(|| PathBuf::from("."), PathBuf::from);
        let keys: Value = serde_json::from_str(KEYS).expect("pack-keys.json is valid JSON");
        Ok(Self {
            packs: home.join(PACKS),
            keys: rows(&keys["keys"]).to_vec(),
        })
    }
}

type Say<'a> = &'a mut dyn FnMut(&str) -> R<()>;
type Ask<'a> = &'a mut dyn FnMut(&str) -> Option<String>;

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

// ---------- words ----------

/// A line that stays whole: a command, a web address or a path on its own.
fn whole(line: &str) -> bool {
    // {folder}, or {folder}/sample-records.
    let slot = line
        .strip_prefix('{')
        .and_then(|l| l.split_once('}'))
        .is_some_and(|(slot, path)| {
            slot.bytes().all(|b| b.is_ascii_lowercase())
                && (path.is_empty() || path.starts_with('/') && !path.contains(' '))
        });
    line.is_empty() || slot || line.starts_with("./botcore") || line.starts_with("https://")
}
/// One message with its slots filled, each paragraph wrapped to the screen.
fn say(id: &str, pairs: &[(&str, &str)]) -> String {
    let mut paragraphs: Vec<(bool, String)> = vec![];
    let words = st(&WORDS[id]);
    // With no sentence in it, a message is a heading, and its lines stay lines.
    let heading = !words.contains(['.', '?', ':']);
    for line in words.lines() {
        match paragraphs.last_mut() {
            // A break after a whole sentence starts a new thought and stays.
            Some((false, p)) if !whole(line) && !heading && !p.ends_with(['.', '?', ':']) => {
                p.push(' ');
                p.push_str(line);
            }
            _ => paragraphs.push((whole(line), line.to_owned())),
        }
    }
    // A path with spaces in it stays in one piece.
    const HELD: char = '\u{1}';
    let fill = |text: &str, command: bool| {
        pairs.iter().fold(text.to_owned(), |text, (slot, value)| {
            let value = if command {
                quoted(value)
            } else if value.contains(['/', '\\']) {
                value.replace(' ', &HELD.to_string())
            } else {
                (*value).to_owned()
            };
            text.replace(&format!("{{{slot}}}"), &value)
        })
    };
    paragraphs
        .into_iter()
        .map(|(whole, text)| {
            if whole {
                fill(&text, text.starts_with("./botcore")).replace(HELD, " ")
            } else {
                wrap(&fill(&text, false), 80).replace(HELD, " ")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
/// A folder as one word of a command, for sh, zsh and PowerShell alike.
fn quoted(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_alphanumeric() || "/\\._-+,:@%~".contains(c))
    {
        s.to_owned()
    } else if s.contains('\'') {
        format!("\"{s}\"")
    } else {
        format!("'{s}'")
    }
}
fn listed(parts: &[String], last: &str) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., end] => format!("{} {last} {end}", rest.join(", ")),
    }
}
/// "Aug 3, 16:00", with the year or the seconds when they matter.
fn clock(t: &str, year: bool, seconds: bool) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = t[5..7]
        .parse::<usize>()
        .ok()
        .and_then(|m| MONTHS.get(m.wrapping_sub(1)))
        .unwrap_or(&"");
    let year = if year {
        format!(", {}", &t[..4])
    } else {
        String::new()
    };
    let end = if seconds {
        t[16..26].trim_end_matches('0').trim_end_matches('.')
    } else {
        ""
    };
    format!(
        "{month} {}{year}, {}{end}",
        t[8..10].trim_start_matches('0'),
        &t[11..16]
    )
}
/// The person's own folder as `~` where a terminal takes it.
fn near(path: &Path) -> String {
    let home = std::env::var_os("HOME").filter(|h| !cfg!(windows) && !h.is_empty());
    match home.and_then(|h| path.strip_prefix(h).ok().map(Path::to_owned)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
fn cannot_save(folder: &Path, why: &std::io::Error) -> String {
    say(
        "K80",
        &[
            ("folder", &near(folder)),
            (
                "why",
                &format!("{}.", why.to_string().trim_end_matches('.')),
            ),
        ],
    )
}

// ---------- the folder a buyer has ----------

/// A package as the folder holds it, with the signature beside it.
struct Signed {
    bytes: Vec<u8>,
    sig: Vec<u8>,
    package: Package,
}
/// A checked folder: its pack and everything the pack needs, in the order
/// they're set up.
struct Bundle {
    /// The folder as the person typed it, for lines they'll type again.
    shown: String,
    dir: PathBuf,
    files: Vec<Signed>,
    title: String,
    version: String,
}
impl Bundle {
    fn pack(&self) -> &Package {
        &self.files.last().expect("a checked pack").package
    }
    fn slug(&self) -> String {
        slug(&self.title)
    }
    fn license_name(&self) -> String {
        format!("{}.license", self.slug())
    }
    fn part(&self, role: &str) -> Value {
        let p = self.pack();
        rows(&p.manifest["parts"])
            .iter()
            .find(|x| x["role"] == role)
            .and_then(|x| pkgcore::parse_doc(p.files.get(st(&x["file"]))?).ok())
            .unwrap_or_default()
    }
}
fn slug(title: &str) -> String {
    title
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}
fn named(dir: &Path, end: &str) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.') && n.to_lowercase().ends_with(end))
        .collect();
    found.sort();
    found
}
/// The folder that holds the pack's files: the one typed, or the one inside it
/// that Windows makes when it extracts a ZIP into a folder of the same name.
fn folder(typed: &str) -> R<(String, PathBuf)> {
    let shown = match typed.trim_end_matches(['/', '\\']) {
        "" => typed,
        s => s,
    };
    let dir = PathBuf::from(shown);
    if shown.to_lowercase().ends_with(".zip") && !dir.is_dir() {
        let inside = &shown[..shown.len() - 4];
        return Err(say("K41", &[("file", shown), ("folder", inside)]));
    }
    if !dir.is_dir() {
        let zip = format!("{shown}.zip");
        return Err(if Path::new(&zip).is_file() {
            say("K41", &[("file", &zip), ("folder", shown)])
        } else {
            say("K40", &[("folder", shown)])
        });
    }
    if !named(&dir, ".bcpkg").is_empty() {
        return Ok((shown.to_owned(), dir));
    }
    let inner: Vec<String> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir() && !named(&e.path(), ".bcpkg").is_empty())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    match inner.as_slice() {
        [one] => Ok((format!("{shown}/{one}"), dir.join(one))),
        _ => Err(say("K42", &[("folder", shown)])),
    }
}
fn read_file(path: &Path, limit: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = vec![];
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}
/// Reads and checks every package in the folder. Nothing in it has run.
fn bundle(typed: &str, place: &Place) -> R<Bundle> {
    let (shown, dir) = folder(typed)?;
    let mut found = BTreeMap::new();
    for name in named(&dir, ".bcpkg") {
        let damaged = || say("K50", &[("file", &name)]);
        let bytes = read_file(&dir.join(&name), pkgcore::MAX_PACKAGE).map_err(|_| damaged())?;
        let package = pkgcore::decode_package(&bytes).map_err(|_| damaged())?;
        let sig = read_file(&dir.join(format!("{name}.sig")), 4096)
            .map_err(|_| say("K51", &[("file", &name)]))?;
        let doc = registry::parse(&sig).map_err(|_| damaged())?;
        let Some(pin) = place.keys.iter().find(|k| k["key_id"] == doc["key_id"]) else {
            return Err(say("K52", &[("file", &name)]));
        };
        if !packages::vouched(pin, &doc, &package) {
            return Err(damaged());
        }
        let id = pkgcore::identity(&package.manifest);
        found.insert(
            id,
            Signed {
                bytes,
                sig,
                package,
            },
        );
    }
    // The pack is the one package that nothing else here needs.
    let needed: BTreeSet<&str> = found
        .values()
        .flat_map(|f| rows(&f.package.manifest["dependencies"]))
        .map(|d| st(&d["package"]))
        .collect();
    let tops: Vec<&String> = found
        .keys()
        .filter(|id| !needed.contains(id.as_str()))
        .collect();
    let top = match tops.as_slice() {
        [one] => (*one).clone(),
        many => {
            let mut titles: Vec<String> = many
                .iter()
                .map(|id| st(&found[*id].package.manifest["name"]).to_owned())
                .collect();
            titles.sort();
            return Err(say(
                "K43",
                &[("folder", &shown), ("packs", &listed(&titles, "and"))],
            ));
        }
    };
    let m = &found[&top].package.manifest;
    let (title, version) = (st(&m["name"]).to_owned(), st(&m["version"]).to_owned());
    let mut order = vec![];
    let mut wanted = vec![(top, Value::Null)];
    while let Some((id, range)) = wanted.pop() {
        order.retain(|x| *x != id);
        let fits = found.get(&id).is_some_and(|f| {
            range.is_null() || pkgcore::in_range(st(&f.package.manifest["version"]), &range)
        });
        if !fits {
            let name = id.rsplit('/').next().unwrap_or(&id);
            return Err(say("K53", &[("pack", &title), ("package", name)]));
        }
        for d in rows(&found[&id].package.manifest["dependencies"]) {
            if d["optional"] != true && order.len() < 64 {
                wanted.push((st(&d["package"]).to_owned(), d["range"].clone()));
            }
        }
        order.push(id);
    }
    let files: Vec<Signed> = order
        .iter()
        .rev()
        .filter_map(|id| found.remove(id))
        .collect();
    if let Some(m) = files
        .iter()
        .map(|f| &f.package.manifest)
        .find(|m| packages::unfit(m).is_some())
    {
        let core = env!("CARGO_PKG_VERSION");
        let older = pkgcore::ver(core) < pkgcore::ver(st(&m["host"]["core"]["min"]));
        return Err(say(
            if older { "K54" } else { "K56" },
            &[
                ("pack", &title),
                ("version", &version),
                ("address", PROGRAM),
            ],
        ));
    }
    Ok(Bundle {
        shown,
        dir,
        files,
        title,
        version,
    })
}

// ---------- the license file ----------

/// The proofs in the folder's license file, one for each licensed package.
/// The file is read again for every command.
fn license(b: &Bundle, place: &Place) -> R<Option<BTreeMap<String, Value>>> {
    let file = b.license_name();
    let bytes = match read_file(&b.dir.join(&file), 1 << 16) {
        Ok(bytes) => bytes,
        // A second download may have been given a number by the browser.
        Err(_) => match named(&b.dir, ".license").as_slice() {
            [one] => read_file(&b.dir.join(one), 1 << 16).unwrap_or_default(),
            _ => return Ok(None),
        },
    };
    let damaged = || say("K63", &[("file", &file)]);
    let doc = registry::parse(&platform::plain_text(bytes)).map_err(|_| damaged())?;
    let proofs = rows(&doc["entitlements"]);
    if doc["schema"] != "bc.license/1" || proofs.is_empty() {
        return Err(damaged());
    }
    for e in proofs {
        let pin = place.keys.iter().find(|k| k["key_id"] == e["key_id"]);
        if !pin.is_some_and(|pin| packages::proven(pin, e)) {
            return Err(damaged());
        }
    }
    let mut out = BTreeMap::new();
    for f in &b.files {
        let m = &f.package.manifest;
        if m["rights"]["access"] == "free" {
            continue;
        }
        let Some(e) = proofs.iter().find(|e| packages::covers(e, m)) else {
            let other: String = st(&doc["name"])
                .chars()
                .filter(|c| !c.is_control())
                .take(60)
                .collect();
            return Err(say(
                "K62",
                &[
                    ("other", &other),
                    ("pack", &b.title),
                    ("version", &b.version),
                ],
            ));
        };
        out.insert(st(&m["id"]).to_owned(), e.clone());
    }
    Ok(Some(out))
}

// ---------- the private project ----------

/// One Bot Core project in the pack's home. Errors are Core's codes.
struct Desk {
    core: Core,
    project: String,
}
impl Desk {
    fn new(root: &Path, project: &str) -> Self {
        Self {
            core: Core::owner(root),
            project: project.to_owned(),
        }
    }
    fn send(&self, op: &str, args: Value, extra: Value) -> R {
        let mut q = json!({"api":1,"request_id":uid(),"op":op,"args":args});
        if !self.project.is_empty() {
            q["project"] = json!(self.project);
        }
        if registry::lookup(op).is_some_and(registry::Entry::durable) {
            q["key"] = json!(uid());
        }
        for (k, v) in extra.as_object().into_iter().flatten() {
            q[k] = v.clone();
        }
        // A virus scan can hold a file for a moment.
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let mut r = self.core.call(op, q.clone());
            if r["status"] == "ok" {
                return Ok(r["result"].take());
            }
            if r["error"]["code"] != "BUSY" || Instant::now() > until {
                return Err(st(&r["error"]["code"]).to_owned());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    fn call(&self, op: &str, args: Value) -> R {
        self.send(op, args, Value::Null)
    }
    /// A change goes through a plan of exactly the same change.
    fn change(&self, op: &str, args: Value) -> R {
        let mut plan = json!({"operation":op,"proposed":args,"target":"practice-root"});
        let mut extra = json!({});
        if !self.project.is_empty() {
            let open = self.call("project.open", json!({}))?;
            plan["target"] = open["revision"].clone();
            plan["base"] = open["rev"].clone();
            extra["expected_rev"] = open["rev"].clone();
        }
        let made = self.call("plan.create", plan)?;
        if made["blockers"] != json!([]) {
            return Err("PLAN_BLOCKED".into());
        }
        extra["plan"] = made["plan"].clone();
        self.send(op, args, extra)
    }
}
/// A code from Core as the person's next step.
fn trouble(code: &str, folder: &Path) -> String {
    match code {
        "LOW_DISK" => say("K81", &[]),
        "TIMEOUT" | "DEADLINE" => say("K83", &[]),
        "INPUT_LIMIT" | "OUTPUT_LIMIT" | "TOO_LARGE" | "GRAPH_TOO_LARGE" | "MODULE_MEMORY" => {
            say("K84", &[])
        }
        _ => say("K85", &[("folder", &near(folder)), ("code", code)]),
    }
}
/// The name a package's file has in every pack's home.
fn alias(m: &Value) -> String {
    format!("{}-{}.bcpkg", st(&m["id"]), st(&m["version"]))
}
fn proof_name(id: &str) -> String {
    format!("{id}.entitlement")
}

struct Home {
    dir: PathBuf,
    /// `pack.json`.
    state: Value,
}
impl Home {
    fn core(&self) -> PathBuf {
        self.dir.join("core")
    }
    fn save(&self) -> R<()> {
        publish(
            &self.dir.join("pack.json"),
            format!("{}\n", self.state).as_bytes(),
            true,
        )
        .map_err(|_| cannot_save(&self.dir, &std::io::Error::last_os_error()))
    }
    fn desk(&self, which: &str) -> Desk {
        Desk::new(&self.core(), st(&self.state[which]))
    }
    fn trouble(&self, code: String) -> String {
        // No case was ever counted here, so the set-up itself didn't finish.
        if num(&self.state["generation"]) == 0 && code != "LOW_DISK" {
            return say("K86", &[("code", &code)]);
        }
        trouble(&code, &self.dir)
    }
    /// Pins the keys that may sign our packs. A home set up by an earlier Bot
    /// Core gets the ones added since.
    fn trust(&self, place: &Place) -> R<()> {
        let dir = self.core().join("publishers");
        fs::create_dir_all(&dir).map_err(|e| cannot_save(&dir, &e))?;
        for pin in &place.keys {
            let mut doc = pin.clone();
            let path = dir.join(st(&doc["key_id"]));
            doc.as_object_mut().expect("a key").remove("key_id");
            let bytes = doc.to_string().into_bytes();
            if fs::read(&path).ok().as_ref() != Some(&bytes) {
                fs::write(&path, bytes).map_err(|e| cannot_save(&dir, &e))?;
            }
        }
        Ok(())
    }
    /// Puts exactly these proofs in the home, or none.
    fn prove(&self, proofs: &BTreeMap<String, Value>) -> R<()> {
        let dir = self.core().join("entitlements");
        fs::create_dir_all(&dir).map_err(|e| cannot_save(&dir, &e))?;
        for old in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let kept = proofs
                .keys()
                .any(|id| old.file_name() == proof_name(id).as_str());
            if !kept {
                fs::remove_file(old.path()).map_err(|e| cannot_save(&dir, &e))?;
            }
        }
        for (id, e) in proofs {
            let path = dir.join(proof_name(id));
            let bytes = e.to_string().into_bytes();
            if fs::read(&path).ok().as_ref() != Some(&bytes) {
                fs::write(&path, bytes).map_err(|e| cannot_save(&dir, &e))?;
            }
        }
        Ok(())
    }
    /// Makes a project from the pack's recipe with every package approved.
    fn project(&self, b: &Bundle, name: &str) -> R {
        let desk = Desk::new(&self.core(), "");
        let mut draft = b.part("recipe")["draft"].take();
        draft["project"] = json!(name);
        let made = desk
            .change(
                "project.create",
                json!({"root":"practice-root","draft":draft}),
            )
            .map_err(|e| self.trouble(e))?;
        Ok(made["project"].clone())
    }
    /// Runs one package's cases in a project and counts them.
    fn cases(&self, desk: &Desk, m: &Value) -> R<(usize, Vec<Value>)> {
        let t = desk
            .call(
                "package.test",
                json!({"source":alias(m),"target":crate::components::TARGET}),
            )
            .map_err(|e| self.trouble(e))?;
        let wrong = rows(&t["failures"]).to_vec();
        Ok((num(&t["passed"]) as usize, wrong))
    }
    fn install(&self, desk: &Desk, m: &Value) -> R<()> {
        let id = st(&m["id"]);
        let mut change = json!({"action":"install","name":id,"source":alias(m),"approve":{
            "permissions":packages::requested_permissions(m),"isolation":m["isolation"],"authenticity":"publisher"}});
        if m["rights"]["access"] != "free" {
            change["entitlement"] = json!(proof_name(id));
        }
        let looked = desk
            .call("package.preview", json!({"changes":[change]}))
            .map_err(|e| self.trouble(e))?;
        if looked["ok"] != true {
            let code = st(&looked["findings"][0]["code"]).to_owned();
            return Err(self.trouble(code));
        }
        desk.change(
            "package.apply",
            json!({"changes":[change],"lock":looked["lock"]}),
        )
        .map_err(|e| self.trouble(e))?;
        Ok(())
    }
    /// Checks and installs every package in one project. The counts are said
    /// for the first project only; the second runs the same cases.
    fn equip(&self, b: &Bundle, which: &str, mut out: Option<Say>) -> R<()> {
        let desk = self.desk(which);
        for f in &b.files {
            let m = &f.package.manifest;
            let line = self.count(&desk, m)?;
            if let Some(out) = &mut out {
                out(&line)?;
            }
            self.install(&desk, m)?;
        }
        Ok(())
    }
    /// Runs one package's cases and says how many came out right.
    fn count(&self, desk: &Desk, m: &Value) -> R<String> {
        let (right, wrong) = self.cases(desk, m)?;
        let all = (right + wrong.len()).to_string();
        if let Some(first) = wrong.first() {
            return Err(say(
                "K55",
                &[
                    ("wrong", &wrong.len().to_string()),
                    ("all", &all),
                    ("case", &format!("{}/{}", st(&m["id"]), st(&first["id"]))),
                ],
            ));
        }
        Ok(say(
            "K18",
            &[
                ("package", st(&m["name"])),
                ("right", &right.to_string()),
                ("all", &all),
            ],
        ))
    }
    /// Both projects, made fresh. Earlier ones stay in the home.
    fn projects(&mut self, b: &Bundle, out: Say) -> R<()> {
        let n = num(&self.state["generation"]) + 1;
        let title = b.part("recipe")["draft"]["project"]
            .as_str()
            .unwrap_or(&b.title)
            .to_owned();
        let more = if n > 1 {
            format!(" {n}")
        } else {
            String::new()
        };
        for (which, name) in [
            ("sample", format!("{title} sample{more}")),
            ("own", format!("{title}{more}")),
        ] {
            self.state[which] = self.project(b, &name)?;
            self.equip(b, which, (which == "sample").then_some(&mut *out))?;
        }
        self.state["generation"] = json!(n);
        self.state["used"] = json!(0);
        Ok(())
    }
    /// Brings a home that was set up earlier in line with the folder, the
    /// license and this copy of Bot Core.
    fn ready(
        &mut self,
        b: &Bundle,
        place: &Place,
        proofs: &BTreeMap<String, Value>,
        out: Say,
    ) -> R<()> {
        self.trust(place)?;
        self.prove(proofs)?;
        let mut replace = num(&self.state["used"]) >= RUNS;
        let mut again = BTreeSet::new();
        for which in ["sample", "own"] {
            let held = self
                .desk(which)
                .call("package.list", json!({}))
                .map_err(|e| self.trouble(e))?;
            for (id, e) in proofs {
                let bound = &held["bindings"][id]["entitlement_ref"]["digest"];
                replace |= *bound != json!(hash(e.to_string().as_bytes()));
            }
            let good = rows(&held["matrix"]["live"])
                .iter()
                .filter(|m| m["compatibility"] == "compatible")
                .count();
            if good < b.files.len() {
                again.insert(which);
            }
        }
        if replace {
            out(&say("K17", &[]))?;
            self.projects(b, out)?;
            out("")?;
            return self.save();
        }
        // A newer Bot Core gives the known answers again before it's used.
        for (i, which) in again.iter().enumerate() {
            if i == 0 {
                out(&say("K17", &[]))?;
            }
            for f in &b.files {
                let line = self.count(&self.desk(which), &f.package.manifest)?;
                if i == 0 {
                    out(&line)?;
                }
            }
            if i == 0 {
                out("")?;
            }
        }
        Ok(())
    }
}
/// This exact pack's home, if it was set up, and the folder one would take.
fn find(b: &Bundle, place: &Place) -> (Option<Home>, PathBuf) {
    let base = format!("{}-{}", b.slug(), b.version);
    let mine: Value = files(b);
    for n in 1.. {
        let dir = place.packs.join(if n == 1 {
            base.clone()
        } else {
            format!("{base}-{n}")
        });
        if !dir.exists() {
            return (None, dir);
        }
        // Another build of this same version keeps its own home.
        let state = fs::read(dir.join("pack.json"))
            .ok()
            .and_then(|bytes| registry::parse(&bytes).ok())
            .unwrap_or_default();
        if state["files"] == mine {
            return (Some(Home { dir, state }), PathBuf::new());
        }
    }
    unreachable!("a free number")
}
fn files(b: &Bundle) -> Value {
    b.files
        .iter()
        .map(|f| (alias(&f.package.manifest), json!(f.package.download)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}
fn lock(b: &Bundle, place: &Place) -> R<Option<File>> {
    let path = place.packs.join(format!(".{}.lock", b.slug()));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| cannot_save(&place.packs, &e))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Err(say("K82", &[("pack", &b.title)])),
        // A disk that has no locks still runs one command at a time.
        Err(TryLockError::Error(_)) => Ok(None),
    }
}
/// Builds the whole home under a working name and gives it its own name once
/// every case came out right, so a home with its own name is always complete.
fn set_up(
    b: &Bundle,
    place: &Place,
    to: &Path,
    proofs: &BTreeMap<String, Value>,
    out: Say,
) -> R<Home> {
    if space::short(&place.packs).unwrap_or(false) {
        return Err(say("K81", &[]));
    }
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let work = place.packs.join(format!(".{name}.new"));
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|e| cannot_save(&place.packs, &e))?;
    }
    let mut home = Home {
        dir: work.clone(),
        state: json!({"schema":"bc.pack-home/1","pack":format!("{} {}", b.title, b.version),
            "files":files(b),"generation":0,"used":0,"runs":0}),
    };
    let made = fill_in(&mut home, b, place, proofs, out);
    if let Err(e) = made {
        let _ = fs::remove_dir_all(&work);
        return Err(e);
    }
    // Windows can keep a new file open for a moment to scan it.
    let until = Instant::now() + Duration::from_secs(10);
    while let Err(e) = fs::rename(&work, to) {
        if Instant::now() > until {
            return Err(cannot_save(to, &e));
        }
        thread::sleep(Duration::from_millis(50));
    }
    home.dir = to.to_path_buf();
    Ok(home)
}
fn fill_in(
    home: &mut Home,
    b: &Bundle,
    place: &Place,
    proofs: &BTreeMap<String, Value>,
    out: Say,
) -> R<()> {
    let core = home.core();
    let no = |e: std::io::Error| cannot_save(&place.packs, &e);
    fs::create_dir_all(home.dir.join("answers")).map_err(no)?;
    Desk::new(&core, "")
        .call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        )
        .map_err(|e| home.trouble(e))?;
    fs::create_dir_all(core.join("files")).map_err(no)?;
    for f in &b.files {
        let to = core.join("files").join(alias(&f.package.manifest));
        fs::write(&to, &f.bytes).map_err(no)?;
        fs::write(format!("{}.sig", to.display()), &f.sig).map_err(no)?;
    }
    home.trust(place)?;
    home.prove(proofs)?;
    out(&say("K17", &[]))?;
    home.projects(b, out)?;
    home.save()
}

// ---------- one run, in words ----------

#[derive(Default)]
struct Found {
    lines: Vec<String>,
    asks: bool,
    proposals: Vec<String>,
    notes: Vec<String>,
    receipts: Value,
    effects: Value,
}
fn look(home: &Home, b: &Bundle, desk: &Desk, args: Value) -> R<Found> {
    let steps: Vec<&str> = b
        .files
        .iter()
        .flat_map(|f| rows(&f.package.manifest["capabilities"]))
        .map(|c| st(&c["name"]))
        .collect();
    let call = |op: &str, args: Value| desk.call(op, args).map_err(|e| home.trouble(e));
    let run = call("team.run", args)?;
    let part = |part: &str| {
        call("team.inspect", json!({"run":run["run"],"part":part})).map(|mut r| r[part].take())
    };
    let mut found = Found {
        receipts: part("receipts")?,
        effects: part("effects")?,
        ..Found::default()
    };
    let mut receipts: Vec<&Value> = rows(&found.receipts).iter().collect();
    receipts.sort_by_key(|r| num(&r["seq"]));
    for r in receipts {
        if r["status"] == "error" {
            // The step may have said what's wrong with the records.
            if let Some(why) = rows(&r["reasons"]).first() {
                return Err(say(
                    "stopped",
                    &[("reason", &wrap(st(&why["message"]), 80))],
                ));
            }
            let code = rows(&r["attempts"])
                .last()
                .and_then(|a| a["error"].as_str())
                .or(r["detail"].as_str())
                .unwrap_or("NODE_FAILED");
            return Err(trouble(code, &home.dir));
        }
        let review = r["status"] == "review";
        found.asks |= review;
        for reason in rows(&r["reasons"]) {
            // The queue's own note that it took or skipped a proposal.
            if matches!(st(&reason["code"]), "intent-recorded" | "nothing-to-send") {
                continue;
            }
            let mut line = st(&reason["message"]).to_owned();
            if review {
                line = format!("REVIEW {line}");
                for next in rows(&r["unknowns"]).iter().map(|u| st(&u["resolve"])) {
                    // Only a whole sentence reads as a next step, and the
                    // command runs every step, so none is asked for by name.
                    if next.starts_with(char::is_uppercase)
                        && next.ends_with('.')
                        && !steps.iter().any(|s| next.contains(s))
                        && !line.contains(next)
                    {
                        line = format!("{line} {next}");
                    }
                }
            }
            if !found.lines.contains(&line) {
                found.lines.push(line);
            }
        }
    }
    for e in rows(&found.effects) {
        let text = st(&e["payload"]["text"]).to_owned();
        if text.is_empty() {
            continue;
        }
        if e["node"] == PROPOSAL {
            found.proposals.push(text);
        } else if !found.lines.contains(&text) {
            found.notes.push(text);
        }
    }
    Ok(found)
}
/// The heading over a proposal. When one side found no match, the queue line
/// proposes nothing, so it gets its own heading.
fn heading(id: &str, text: &str) -> String {
    if text.starts_with("Unmatched in simulation.") {
        say("unmatched", &[])
    } else {
        say(id, &[])
    }
}
fn sample_day(home: &Home, b: &Bundle, out: Say) -> R<()> {
    let sample = b.part("sample");
    out(&say("K19", &[]))?;
    out(&wrap(st(&sample["about"]), 80))?;
    let one = [json!({"cutoff":sample["cutoff"],"what":""})];
    let moments = match rows(&sample["cutoffs"]) {
        [] => &one[..],
        many => many,
    };
    let desk = home.desk("sample");
    for (i, m) in moments.iter().enumerate() {
        let at = st(&m["cutoff"]);
        let twin = moments
            .iter()
            .filter(|x| st(&x["cutoff"]).get(..16) == at.get(..16))
            .count()
            > 1;
        let found = look(
            home,
            b,
            &desk,
            json!({"mode":"replay","cutoff":at,"inputs":sample["inputs"]}),
        )?;
        out("")?;
        out(&say(
            "K20",
            &[
                ("n", &(i + 1).to_string()),
                ("all", &moments.len().to_string()),
                ("time", &clock(at, false, twin)),
            ],
        ))?;
        if !st(&m["what"]).is_empty() {
            out(&wrap(st(&m["what"]), 80))?;
        }
        for note in &found.notes {
            out(&wrap(note, 80))?;
        }
        if found.proposals.is_empty() {
            out(&say("K22", &[]))?;
        }
        for text in &found.proposals {
            out(&heading("K21", text))?;
            out(&wrap(text, 80))?;
        }
    }
    Ok(())
}

// ---------- the person's own records ----------

/// One file of records, as messages name it.
struct Sheet<'a> {
    b: &'a Bundle,
    file: &'a str,
    sample: String,
}
impl Sheet<'_> {
    fn no(&self, id: &str, pairs: &[(&str, &str)]) -> String {
        let mut all = vec![
            ("file", self.file),
            ("sample", self.sample.as_str()),
            ("pack", self.b.title.as_str()),
        ];
        all.extend_from_slice(pairs);
        say(id, &all)
    }
    fn wrong(&self, field: &str, kind: &str, got: &Value) -> String {
        let shown = match got {
            Value::Object(_) => st(&WORDS["got"]["object"]).to_owned(),
            Value::Array(_) => st(&WORDS["got"]["array"]).to_owned(),
            Value::Null => st(&WORDS["got"]["null"]).to_owned(),
            other => {
                let text = other.to_string();
                if text.chars().count() > 40 {
                    format!("{}…\"", text.chars().take(38).collect::<String>())
                } else {
                    text
                }
            }
        };
        self.no("K74", &[("field", field), ("kind", kind), ("got", &shown)])
    }
    /// Checks a value against its type's shape, naming the first field that's
    /// off. Short times are filled out on the way.
    fn check(&self, shape: &Value, v: &mut Value, at: &str) -> R<()> {
        let field = if at.is_empty() { "value" } else { at };
        let kind = |k: &str| st(&WORDS["kinds"][k]).to_owned();
        let below = |k: &str| {
            if at.is_empty() {
                k.to_owned()
            } else {
                format!("{at}.{k}")
            }
        };
        if v.is_null() && shape["nullable"] == true {
            return Ok(());
        }
        let expected = match st(&shape["kind"]) {
            "integer" => {
                let n = v.as_i64().filter(|n| n.unsigned_abs() < 1 << 53);
                let (min, max) = (&shape["min"], &shape["max"]);
                match n {
                    Some(n)
                        if min.as_i64().is_none_or(|m| n >= m)
                            && max.as_i64().is_none_or(|m| n <= m) =>
                    {
                        return Ok(());
                    }
                    _ if v.is_i64() || v.is_u64() => words::fill(
                        &kind("range"),
                        &[
                            ("kind", kind("integer")),
                            ("min", min.as_i64().unwrap_or(-(1 << 53) + 1).to_string()),
                            ("max", max.as_i64().unwrap_or((1 << 53) - 1).to_string()),
                        ],
                    ),
                    _ => kind("integer"),
                }
            }
            "string" => {
                let max = shape["max"].as_u64().unwrap_or(1024);
                match v.as_str().map(|s| s.len() as u64) {
                    Some(n) if n <= max && n >= shape["min"].as_u64().unwrap_or(0) => return Ok(()),
                    Some(n) if n > max => words::fill(
                        &kind("length"),
                        &[("kind", kind("string")), ("max", max.to_string())],
                    ),
                    _ => kind("string"),
                }
            }
            "id" if v.as_str().is_some_and(pkgcore::ident) => return Ok(()),
            "boolean" if v.is_boolean() => return Ok(()),
            "enum" => {
                let all = rows(&shape["values"]);
                if all.contains(v) {
                    return Ok(());
                }
                listed(&all.iter().map(Value::to_string).collect::<Vec<_>>(), "or")
            }
            "time" => match v.as_str().map(moment) {
                Some(Some(t)) => {
                    *v = json!(t);
                    return Ok(());
                }
                Some(None) => return Err(self.no("K75", &[("field", field)])),
                None => kind("time"),
            },
            "array" => {
                let max = shape["max"].as_u64().unwrap_or(1000);
                match v.as_array_mut() {
                    Some(a) if a.len() as u64 > max => {
                        return Err(self.no(
                            "K78",
                            &[
                                ("field", field),
                                ("n", &a.len().to_string()),
                                ("max", &max.to_string()),
                            ],
                        ));
                    }
                    Some(a) => {
                        for (i, x) in a.iter_mut().enumerate() {
                            self.check(&shape["items"], x, &format!("{field}[{i}]"))?;
                        }
                        return Ok(());
                    }
                    None => kind("array"),
                }
            }
            "object" => match (v.as_object_mut(), shape["fields"].as_object()) {
                (Some(o), Some(fields)) => {
                    if let Some(k) = o.keys().find(|k| !fields.contains_key(*k)) {
                        return Err(self.no("K77", &[("field", &below(k))]));
                    }
                    for (k, s) in fields {
                        match o.get_mut(k) {
                            Some(x) => self.check(s, x, &below(k))?,
                            None if s["optional"] == true => {}
                            None => return Err(self.no("K73", &[("field", &below(k))])),
                        }
                    }
                    return Ok(());
                }
                _ => kind("object"),
            },
            other => kind(other),
        };
        Err(self.wrong(field, &expected, v))
    }
}
/// A time written by hand or by a program, as Core keeps it, or None.
fn moment(s: &str) -> Option<String> {
    let s = s.strip_suffix('Z').or_else(|| s.strip_suffix("+00:00"))?;
    let (day, time) = s.split_once(['T', ' '])?;
    let (time, part) = time.split_once('.').unwrap_or((time, "0"));
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds = if time.len() == 5 { ":00" } else { "" };
    let part = part.get(..6).unwrap_or(part);
    Some(format!("{day}T{time}{seconds}.{part:0<6}Z")).filter(|t| pkgcore::utc(t))
}
/// The inputs that kept a step from running because nothing was given for them.
fn waiting(b: &Bundle, own: &Records, receipts: &Value) -> Vec<String> {
    let recipe = b.part("recipe");
    let skipped = |id: &Value| {
        rows(receipts)
            .iter()
            .any(|r| r["node"] == *id && r["status"] == "skipped")
    };
    let mut names = vec![];
    for node in rows(&recipe["draft"]["team"]["nodes"]) {
        for from in node["in"].as_object().into_iter().flatten().map(|x| x.1) {
            if let Some(name) = st(from).strip_prefix("input:")
                && !own.contains_key(name)
                && !names.iter().any(|n| n == name)
                && skipped(&node["id"])
            {
                names.push(name.to_owned());
            }
        }
    }
    names
}
/// Each input's newest record, and the time it was known.
type Records = BTreeMap<String, (String, Value)>;
/// Reads the person's folder: a file for each input, one record or a list of
/// them, or a whole set in one file as the packs' own sample days are.
fn records(b: &Bundle, dir: &Path, shown: &str) -> R<Records> {
    let recipe = b.part("recipe");
    let inputs = rows(&recipe["draft"]["team"]["inputs"]);
    let names: Vec<String> = inputs.iter().map(|i| st(&i["name"]).to_owned()).collect();
    let mut types = pkgcore::host_types();
    for f in &b.files {
        types.extend(pkgcore::declared_types(&f.package.manifest));
    }
    let samples = format!("{}/sample-records", b.shown);
    let mut found = Records::new();
    for file in named(dir, ".json") {
        let stem = file[..file.len() - 5].to_lowercase();
        let mut sheet = Sheet {
            b,
            file: &file,
            sample: format!("{samples}/{stem}.json"),
        };
        let bytes = read_file(&dir.join(&file), strict::LIMIT)
            .map_err(|e| cannot_save(dir, &e))
            .map(platform::plain_text)?;
        let line = |n: usize| [("line", n.to_string())];
        let mut doc: Value = serde_json::from_slice(&bytes).map_err(|e| {
            sheet.no(
                "K71",
                &line(e.line()).each_ref().map(|(k, v)| (*k, v.as_str())),
            )
        })?;
        if let Some(("duplicate-key", n, _)) = strict::cause(&bytes) {
            return Err(sheet.no("K79", &[("line", &n.to_string())]));
        }
        let set = doc["inputs"].is_array();
        let list = match &mut doc {
            Value::Array(a) => std::mem::take(a),
            d if set => rows(&d["inputs"]).to_vec(),
            d => vec![d.take()],
        };
        for mut r in list {
            let name = if set {
                st(&r["name"]).to_owned()
            } else {
                stem.clone()
            };
            sheet.sample = format!("{samples}/{name}.json");
            let Some(input) = inputs.iter().find(|i| i["name"] == name.as_str()) else {
                return Err(sheet.no(
                    "K72",
                    &[("name", &name), ("inputs", &listed(&names, "and"))],
                ));
            };
            let Some(o) = r.as_object_mut() else {
                let kind = st(&WORDS["kinds"]["object"]).to_owned();
                return Err(sheet.wrong(&name, &kind, &r));
            };
            for field in ["known_at", "value"] {
                if !o.contains_key(field) {
                    return Err(sheet.no("K73", &[("field", field)]));
                }
            }
            let own = |k: &&String| {
                !matches!(
                    k.as_str(),
                    "known_at" | "value" | "schema" | "name" | "revision" | "corrects"
                )
            };
            if let Some(k) = o.keys().find(own) {
                return Err(sheet.no("K77", &[("field", k)]));
            }
            let Some(at) = o["known_at"].as_str().and_then(moment) else {
                return Err(sheet.no("K75", &[("field", "known_at")]));
            };
            let mut value = o["value"].take();
            let id = st(&input["type"]);
            let shape = &types.get(id).ok_or("a declared type")?["shape"];
            if shape["fields"]["type"]["kind"] == "string"
                && let Some(v) = value.as_object_mut()
            {
                let named = v.entry("type").or_insert_with(|| json!(id));
                if named.as_str().is_some_and(|t| t != id) {
                    return Err(sheet.wrong("type", &json!(id).to_string(), named));
                }
            }
            if !(value.is_null() && input["nullable"] == true) {
                sheet.check(shape, &mut value, "")?;
            }
            if found.get(&name).is_none_or(|(old, _)| *old <= at) {
                found.insert(name, (at, value));
            }
        }
    }
    if found.is_empty() {
        return Err(say("K70", &[("folder", shown), ("sample", &samples)]));
    }
    Ok(found)
}
fn own_records(home: &mut Home, b: &Bundle, own: Records, out: Say) -> R<()> {
    let mut text = String::new();
    let mut tell = |line: &str| {
        text += line;
        text.push('\n');
        out(line)
    };
    // The run stands at the newest record, whenever that was, so the same
    // files give the same answer on any day. A record reviewed for a moment
    // just after that has the run stand there.
    let newest = own.values().map(|(t, _)| t.clone()).max();
    let newest = newest.expect("records() gives at least one");
    let time = format!("{} UTC", clock(&newest, true, false));
    tell(&say("K30", &[("pack", &b.title), ("time", &time)]))?;
    let reviewed = own
        .values()
        .filter_map(|(_, v)| moment(v["cutoff"].as_str()?));
    let at = reviewed.fold(newest, String::max);
    let values: serde_json::Map<String, Value> = own
        .iter()
        .map(|(k, (_, v))| (k.clone(), v.clone()))
        .collect();
    let found = look(
        home,
        b,
        &home.desk("own"),
        json!({"mode":"what_if","cutoff":at,"overrides":values}),
    )?;
    let waiting = waiting(b, &own, &found.receipts);
    if !found.lines.is_empty() || !found.notes.is_empty() {
        tell("")?;
        tell(&say("K31", &[]))?;
        for line in found.lines.iter().chain(&found.notes) {
            tell(&format!("  {}", wrap(line, 78).replace('\n', "\n  ")))?;
        }
    }
    tell("")?;
    for text in &found.proposals {
        tell(&heading("K32", text))?;
        tell(&wrap(text, 80))?;
    }
    if found.asks {
        let marked = found.lines.iter().filter(|l| l.starts_with("REVIEW "));
        tell(&say(if marked.count() > 1 { "K34s" } else { "K34" }, &[]))?;
    }
    match waiting.as_slice() {
        [] if found.proposals.is_empty() && !found.asks => tell(&say("K33", &[]))?,
        [] => {}
        [one] => tell(&say("K35", &[("input", one)]))?,
        many => tell(&say("K35s", &[("inputs", &listed(many, "and"))]))?,
    }
    let answers = home.dir.join("answers");
    let n = num(&home.state["runs"]) + 1;
    let records: serde_json::Map<String, Value> = own
        .into_iter()
        .map(|(k, (t, v))| (k, json!({"known_at":t,"value":v})))
        .collect();
    let kept = json!({"schema":"bc.pack-answer/1","pack":home.state["pack"],"as_of":at,"records":records,
        "waiting_for":waiting,"proposals":found.proposals,"receipts":found.receipts,"effects":found.effects});
    let name = format!("{n:04}-{}", at[..16].replace(':', ""));
    let save = |end: &str, bytes: &[u8]| {
        let path = answers.join(format!("{name}.{end}"));
        fs::write(&path, bytes).map_err(|e| cannot_save(&answers, &e))
    };
    save("json", format!("{kept}\n").as_bytes())?;
    save("txt", text.as_bytes())?;
    home.state["runs"] = json!(n);
    home.state["used"] = json!(num(&home.state["used"]) + 1);
    home.save()?;
    out("")?;
    out(&say("K36", &[("folder", &near(&answers))]))
}

// ---------- the command ----------

pub fn help() -> String {
    say("K1", &[])
}

/// One `--pack` command. What it finds goes to `out` as it happens; a refusal
/// is the error, in words for the person.
pub fn run(args: &[String], place: &Place, out: Say, ask: Ask) -> R<()> {
    let yes = args.iter().any(|a| a == "--yes");
    let args: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|a| !matches!(*a, "--yes" | "--text"))
        .collect();
    let (verb, rest) = match args.as_slice() {
        [] | ["help" | "--help" | "-h", ..] => return out(&help()),
        [verb @ ("open" | "run" | "test"), rest @ ..] => (*verb, rest),
        [other, ..] => return Err(say("K45", &[("word", other)])),
    };
    let Some(first) = rest.first() else {
        return Err(say("K44", &[]));
    };
    // A folder with spaces in its name, typed without quotation marks.
    let joined = rest.join(" ");
    let (typed, records_in) = if rest.len() > 1 && Path::new(&joined).exists() {
        (joined.as_str(), None)
    } else {
        (*first, rest.get(1).copied())
    };
    let b = bundle(typed, place)?;
    let (home, free) = find(&b, place);
    let Some(proofs) = license(&b, place)? else {
        let file = b.license_name();
        let pairs = [("pack", b.title.as_str()), ("file", file.as_str())];
        let Some(home) = home else {
            return Err(say("K60", &pairs));
        };
        home.prove(&BTreeMap::new())?;
        return Err(say("K61", &pairs));
    };
    let own = if verb == "run" {
        let shown = records_in.map_or_else(
            || format!("{}/my-records", b.shown),
            |f| f.trim_end_matches(['/', '\\']).to_owned(),
        );
        let dir = records_in.map_or_else(|| b.dir.join("my-records"), PathBuf::from);
        Some(records(&b, &dir, &shown)?)
    } else {
        None
    };
    let name = [("pack", b.title.as_str()), ("version", b.version.as_str())];
    let known = home.is_some();
    let _turn;
    let mut home = match home {
        Some(mut home) => {
            _turn = lock(&b, place)?;
            home.ready(&b, place, &proofs, out)?;
            home
        }
        None => {
            out(&say("K10", &name))?;
            out(&say("K11", &[]))?;
            if !proofs.is_empty() {
                out(&say("K12", &[]))?;
            }
            for old in earlier(&b, place) {
                out(&say(
                    "K25",
                    &[("pack", &b.title), ("old", &old), ("version", &b.version)],
                ))?;
            }
            out("")?;
            out(&say("K13", &[("folder", &near(&free))]))?;
            if !yes {
                match ask(&say("K14", &[])) {
                    Some(a) if matches!(a.trim().to_lowercase().as_str(), "yes" | "y") => {}
                    Some(_) => return Err(say("K15", &[])),
                    None => return Err(say("K16", &[])),
                }
            }
            fs::create_dir_all(&place.packs).map_err(|e| cannot_save(&place.packs, &e))?;
            _turn = lock(&b, place)?;
            out("")?;
            set_up(&b, place, &free, &proofs, out)?
        }
    };
    match (verb, own) {
        ("open", _) => {
            if known {
                out(&say("K24", &name))?;
            }
            out("")?;
            sample_day(&home, &b, out)?;
            out("")?;
            out(&say("K23", &[("pack", &b.title), ("folder", &b.shown)]))
        }
        ("run", Some(own)) => {
            if !known {
                out("")?;
            }
            own_records(&mut home, &b, own, out)
        }
        // A pack that was set up just now has given its counts already.
        _ if known => {
            out(&say("K17", &[]))?;
            let desk = home.desk("sample");
            for f in &b.files {
                out(&home.count(&desk, &f.package.manifest)?)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
/// Other versions of this pack that were set up on this computer.
fn earlier(b: &Bundle, place: &Place) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(&place.packs)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| fs::read(e.path().join("pack.json")).ok())
        .filter_map(|bytes| registry::parse(&bytes).ok())
        .filter_map(|s| {
            let version = st(&s["pack"]).strip_prefix(&b.title)?.trim().to_owned();
            (pkgcore::ver(&version).is_some() && version != b.version).then_some(version)
        })
        .collect();
    found.sort();
    found.dedup();
    found
}
