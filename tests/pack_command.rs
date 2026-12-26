//! `--pack open|run|test`: a buyer's folder, checked before anything in it
//! runs. Small signed packs made here stand in for the paid ones, with a
//! signing key made here too. No network, no sleeps.
mod pkg;
use botcore::guides::pack::{self, Place};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

const P: &str = "sloppy-stakes";
const KEY_ID: &str = "sloppy-stakes-00112233445566aa";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}
fn pin(seed: u8, id: &str) -> Value {
    json!({"schema":"bc.publisher-key/1","key_id":id,"publisher":P,"public_key":hex(key(seed).verifying_key().as_bytes()),
           "expires":"2099-01-01T00:00:00.000000Z","revoked":false})
}
fn signed(mut body: Value, seed: u8) -> Value {
    let sig = key(seed).sign(body.to_string().as_bytes());
    body["signature"] = json!(hex(&sig.to_bytes()));
    body
}

/// A data package that reads a level and a gate, with a sample day and a
/// recipe when it's a pack. Its rules answer, propose, or ask for a person.
fn package(id: &str, name: &str, version: &str, needs: Option<&str>, core: &str) -> Vec<u8> {
    let ty = |t: &str| format!("{P}.type/{id}-{t}-1");
    let reading = json!({"schema":"bc.type-schema/1","id":ty("reading"),"shape":{"kind":"object","fields":{
        "type":{"kind":"string","max":64},
        "value":{"kind":"integer","min":-100,"max":100},
        "at":{"kind":"time"},
        "station":{"kind":"id"},
        "state":{"kind":"enum","values":["draft","final"]},
        "note":{"kind":"string","max":12,"optional":true},
        "cutoff":{"kind":"time","optional":true},
        "past":{"kind":"array","max":3,"items":{"kind":"object","fields":{"value":{"kind":"integer","min":-100,"max":100}}}}}}});
    let gate = json!({"schema":"bc.type-schema/1","id":ty("gate"),"shape":{"kind":"object","fields":{
        "open":{"kind":"boolean"}}}});
    let rules = json!({"schema":"bc.rules/1","rules":[
        {"id":"odd-one","when":[{"left":"$.inputs.reading.value","op":"eq","right":98}],
         "status":"error","outputs":{"summary":null},
         "reasons":[{"code":"odd-one","message":"The reading is from another day."}]},
        {"id":"odd","when":[{"left":"$.inputs.reading.value","op":"eq","right":99}],
         "status":"review","outputs":{"summary":null},
         "reasons":[{"code":"odd","message":"The reading is 99, which stations use for a fault."}],
         "unknowns":[{"fact":"reading.value","why":"a fault code","resolve":"Read the station's own page."},
                     {"fact":"reading.value","why":"a fault code","resolve":"Then run level again."}]},
        {"id":"above","when":[{"left":"$.inputs.reading.value","op":"gt","right":30},{"left":"$.inputs.gate.open","op":"eq","right":true}],
         "status":"ok","outputs":{"summary":{"text":"For review only. Nothing was sent. The level is high.","key":"level-high"}},
         "reasons":[{"code":"above","message":"The reading is above 30."}]}],
        "otherwise":{"status":"ok","outputs":{"summary":null},
         "reasons":[{"code":"within","message":"The reading is within 30."}]}});
    let value = |n: i64| json!({"type":ty("reading"),"value":n,"at":"2026-10-01T13:00:00.000000Z","station":"KGNB","state":"final","past":[]});
    let call = |n: i64| {
        json!({"cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z","config":{},
               "inputs":{"reading":value(n),"gate":{"open":true}}})
    };
    let cases = json!({"schema":"bc.cases/1","capability":"level","cases":[
        {"id":"above","kind":"golden","call":call(31),
         "expect":{"status":"ok","outputs":{"summary":{"text":"For review only. Nothing was sent. The level is high.","key":"level-high"}},"reasons":["above"]}},
        {"id":"within","kind":"golden","call":call(30),"expect":{"status":"ok","outputs":{"summary":null},"reasons":["within"]}},
        {"id":"text","kind":"negative","call":{"cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z","config":{},
            "inputs":{"reading":"31","gate":{"open":true}}},"expect":{"refused_by_host":"INPUT_TYPE"}}]});
    let mut summary = pkg::port("summary", "bc.type/summary-1");
    summary["nullable"] = json!(true);
    let cap = json!({"schema":"bc.capability/2","name":"level","version":"1.0.0",
        "execution":{"kind":"data","part":"rules"},
        "inputs":[pkg::port("reading",&ty("reading")),pkg::port("gate",&ty("gate"))],"outputs":[summary],
        "config":null,"reasons":["odd","odd-one","above","within"],"state":{"bytes":0,"migrates_from":[]},
        "permissions":pkg::permissions(),"limits":pkg::limits(),"effects":[]});
    let mut parts = vec![
        json!({"name":"rules","role":"data","file":"rules.json"}),
        json!({"name":"cases","role":"test-pack","file":"cases.json"}),
        json!({"name":"terms","role":"terms","file":"TERMS.md"}),
    ];
    let mut files = vec![
        ("rules.json", rules.to_string().into_bytes()),
        ("cases.json", cases.to_string().into_bytes()),
        ("TERMS.md", b"Synthetic package for local tests.\n".to_vec()),
    ];
    if let Some(needs) = needs {
        let input = |name: &str, rev: &str, at: &str, v: Value| json!({"schema":"bc.team-input/1","name":name,"revision":rev,"known_at":at,"corrects":null,"value":v});
        let sample = json!({"schema":"bc.example-inputs/1","about":"A made-up day at Gannet Bay.",
            "cutoffs":[{"cutoff":"2026-10-01T12:00:00.000000Z","what":"Noon. The gate is still shut."},
                       {"cutoff":"2026-10-01T14:00:01.500000Z","what":"The level went over 30."},
                       {"cutoff":"2026-10-01T14:00:00.500000Z","what":"One second before the new level."}],
            "inputs":[input("reading","r1","2026-10-01T11:00:00.000000Z",value(20)),
                      input("gate","g1","2026-10-01T13:00:00.000000Z",json!({"open":true})),
                      input("reading","r2","2026-10-01T14:00:01.000000Z",value(31))]});
        let recipe = json!({"schema":"bc.example/1","release":format!("{id}-1"),
            "downloads":[{"name":needs,"source":format!("{needs}-1.0.0.bcpkg"),"expect":"free"}],
            "draft":{"template":"team/1","project":name,"free_only":false,"team":{"schema":"bc.team/1",
            "purpose":"Say when the level is high","mode":"replay","cutoff":"2026-10-01T14:00:01.500000Z",
            "inputs":[{"name":"reading","type":ty("reading")},
                      {"name":"gate","type":ty("gate")}],
            "nodes":[{"id":"check","use":{"package":format!("{P}/{id}"),"capability":"level","range":{"min":"1.0.0","max":"2.0.0"}},
                      "in":{"reading":"input:reading","gate":"input:gate"}},
                     {"id":"review","use":{"package":"bc-host/review-queue","capability":"review-queue","range":"1.0.0"},
                      "in":{"summary":"check.summary"}}],
            "outputs":[{"name":"review","from":"review.intent","required":false}],
            "effects":["review_queue"],"forbidden":["external_write","payment","telemetry"]}}});
        parts.push(json!({"name":"day","role":"sample","file":"day.sample.json"}));
        parts.push(json!({"name":"desk","role":"recipe","file":"desk.recipe.json"}));
        files.push(("day.sample.json", sample.to_string().into_bytes()));
        files.push(("desk.recipe.json", recipe.to_string().into_bytes()));
    }
    let deps = needs.map_or(json!([]), |n| {
        json!([{"package":format!("{P}/{n}"),"range":{"min":"1.0.0","max":"2.0.0"},"optional":false}])
    });
    let m = json!({"schema":"bc.package/1","publisher":P,"id":id,"version":version,"edition":1,
        "name":name,"summary":"Says when a level is high.",
        "host":{"api":1,"core":{"min":core,"max":"9.0.0"}},"targets":["any"],
        "parts":parts,"types":[reading,gate],"capabilities":[cap],"dependencies":deps,
        "rights":{"access":if needs.is_some() {"licensed"} else {"free"},"use":"personal-local","redistribution":false,"terms":"terms"},
        "explanation":{"does":"Compares one level with 30.","cannot":["Fetch levels"]},
        "evaluation":{"suite":"cases","golden":2,"negative":1},
        "rollback":{"to":"prior-binding","state":"retained"},
        "support":{"route":"local author","boundary":"Synthetic local use only."},"isolation":"inert"});
    pkg::assemble(m, &files)
}
fn signature(bytes: &[u8], seed: u8, key_id: &str) -> Value {
    let doc: Value = serde_json::from_slice(bytes).unwrap();
    signed(
        json!({"schema":"bc.package-signature/1","package":pkg::digest(&doc["manifest"]),"publisher":P,"key_id":key_id}),
        seed,
    )
}
fn license(name: &str, id: &str, edition: u64) -> Value {
    json!({"schema":"bc.license/1","name":name,"entitlements":[signed(
        json!({"schema":"bc.entitlement/1","package":format!("{P}/{id}"),"publisher":P,"edition":edition,"key_id":KEY_ID}),
        7,
    )]})
}

struct Bench {
    dir: PathBuf,
    place: Place,
    said: RefCell<String>,
    asked: RefCell<Vec<String>>,
}
impl Drop for Bench {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
impl Bench {
    fn empty() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "bc-pack-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap();
        Self {
            place: Place {
                packs: dir.join("home/botcore-packs"),
                keys: vec![pin(7, KEY_ID)],
            },
            dir,
            said: RefCell::default(),
            asked: RefCell::default(),
        }
    }
    /// A folder as a buyer has it after unzipping Level Watch 1.0.0.
    fn new() -> Self {
        let x = Self::empty();
        x.unzip("level-watch", "1.0.0");
        x
    }
    fn at(&self, path: &str) -> PathBuf {
        self.dir.join(path)
    }
    fn put(&self, path: &str, bytes: &[u8]) {
        let p = self.at(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }
    fn json(&self, path: &str, v: &Value) {
        self.put(path, v.to_string().as_bytes());
    }
    fn package(&self, folder: &str, id: &str, version: &str, bytes: &[u8]) {
        self.put(&format!("{folder}/{id}-{version}.bcpkg"), bytes);
        self.json(
            &format!("{folder}/{id}-{version}.bcpkg.sig"),
            &signature(bytes, 7, KEY_ID),
        );
    }
    fn unzip(&self, folder: &str, version: &str) {
        self.package(folder, "level-basics", "1.0.0", &basics());
        self.package(folder, "level-watch", version, &watch(version));
        self.json(
            &format!("{folder}/level-watch.license"),
            &license("Level Watch", "level-watch", 1),
        );
        fs::create_dir_all(self.at(folder).join("my-records")).unwrap();
        for (name, at, value) in [
            ("reading", "2026-10-01T14:00:01.000000Z", level(31)),
            ("gate", "2026-10-01T13:00:00.000000Z", json!({"open":true})),
        ] {
            self.json(
                &format!("{folder}/sample-records/{name}.json"),
                &json!({"known_at":at,"value":value}),
            );
        }
    }
    /// Copies the sample records over, as the page tells a buyer to.
    fn own(&self) {
        for f in ["reading.json", "gate.json"] {
            fs::copy(
                self.at("level-watch/sample-records").join(f),
                self.at("level-watch/my-records").join(f),
            )
            .unwrap();
        }
    }
    fn reading(&self, v: Value) {
        self.json("level-watch/my-records/reading.json", &v);
    }
    fn answer(&self, line: &str, answer: Option<&str>) -> Result<String, String> {
        self.said.borrow_mut().clear();
        let words = line
            .split_whitespace()
            .map(|w| {
                if w.contains("level-watch") || w.contains('/') {
                    self.at(w).to_string_lossy().into_owned()
                } else {
                    w.to_string()
                }
            })
            .collect::<Vec<_>>();
        pack::run(
            &words,
            &self.place,
            &mut |t| {
                self.said.borrow_mut().push_str(t);
                self.said.borrow_mut().push('\n');
                Ok(())
            },
            &mut |q| {
                self.asked.borrow_mut().push(q.into());
                answer.map(str::to_owned)
            },
        )
        .map(|()| self.tidy(&self.said.borrow()))
        .map_err(|e| self.tidy(&e))
    }
    /// The words with this test's own folder taken out of them, on one line
    /// a paragraph, so a test reads what a person reads.
    fn tidy(&self, text: &str) -> String {
        text.replace(&format!("{}/", self.dir.display()), "")
    }
    fn ok(&self, line: &str) -> String {
        self.answer(line, Some("yes"))
            .unwrap_or_else(|e| panic!("{line}\n{e}"))
    }
    fn no(&self, line: &str) -> String {
        let e = self
            .answer(line, Some("yes"))
            .expect_err("this should have been refused");
        assert!(
            !e.contains('{') && !e.contains("null"),
            "a slot or a code shows: {e}"
        );
        e
    }
    fn home(&self, version: &str) -> PathBuf {
        self.place.packs.join(format!("level-watch-{version}"))
    }
}
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn basics() -> Vec<u8> {
    package("level-basics", "Level Basics", "1.0.0", None, "0.1.0-rc.1")
}
fn watch(version: &str) -> Vec<u8> {
    package(
        "level-watch",
        "Level Watch",
        version,
        Some("level-basics"),
        "0.1.0-rc.1",
    )
}
fn level(n: i64) -> Value {
    json!({"type":format!("{P}.type/level-watch-reading-1"),"value":n,"at":"2026-10-01T13:00:00.000000Z",
           "station":"KGNB","state":"final","past":[]})
}
#[track_caller]
fn has(text: &str, words: &str) {
    assert!(
        flat(text).contains(&flat(words)),
        "missing: {words}\nin:\n{text}"
    );
}
#[track_caller]
fn hasnt(text: &str, words: &str) {
    assert!(
        !flat(text).contains(&flat(words)),
        "shouldn't say: {words}\nin:\n{text}"
    );
}
fn entries(dir: &Path) -> usize {
    fs::read_dir(dir).map_or(0, |d| {
        d.flatten()
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .count()
    })
}

#[test]
fn open_checks_every_case_and_shows_the_sample_day() {
    let x = Bench::new();
    let t = x.ok("open level-watch");
    has(&t, "Level Watch 1.0.0, from Sloppy Stakes");
    has(&t, "Sloppy Stakes signed this pack. All the files match.");
    has(&t, "The license file matches this pack.");
    has(&t, "Level Basics: 3 of 3 right Level Watch: 3 of 3 right");
    has(&t, "A made-up day at Gannet Bay.");
    has(
        &t,
        "Moment 1 of 3, Oct 1, 12:00 UTC Noon. The gate is still shut. No proposal at this moment.",
    );
    has(
        &t,
        "Moment 2 of 3, Oct 1, 14:00:01.5 UTC The level went over 30. Proposal for review For review only.",
    );
    has(
        &t,
        "Moment 3 of 3, Oct 1, 14:00:00.5 UTC One second before the new level. No proposal at this moment.",
    );
    has(&t, "Your pack is ready.");
    has(&t, "level-watch/my-records");
    assert_eq!(x.asked.borrow().len(), 1);
    assert!(
        t.lines()
            .all(|l| l.chars().count() <= 80 || l.contains('/')),
        "{t}"
    );

    // The same line again asks nothing and shows the day again.
    let t = x.ok("open level-watch");
    has(
        &t,
        "Level Watch 1.0.0 is already set up. Here’s its sample day again.",
    );
    has(&t, "Moment 2 of 3");
    hasnt(&t, "3 of 3 right");
    assert_eq!(x.asked.borrow().len(), 1);

    has(&x.ok("test level-watch"), "Level Watch: 3 of 3 right");
}

#[test]
fn nothing_is_set_up_until_the_person_says_yes() {
    let x = Bench::new();
    has(
        &x.answer("open level-watch", Some("no")).unwrap_err(),
        "Nothing was set up. To try again, run the same line, type yes and press Enter.",
    );
    has(
        &x.answer("open level-watch", None).unwrap_err(),
        "This session can’t take a reply. Nothing was set up.",
    );
    assert_eq!(entries(&x.place.packs), 0);
    // An assistant passes on the person's yes.
    has(
        &x.answer("open level-watch --yes", None).unwrap(),
        "Your pack is ready.",
    );
}

#[test]
fn a_changed_or_unsigned_file_never_runs() {
    let x = Bench::new();
    let path = "level-watch/level-watch-1.0.0.bcpkg";
    let whole = fs::read(x.at(path)).unwrap();

    // One letter inside the rules, with the file's own hashes left as they were.
    let text = String::from_utf8(whole.clone()).unwrap();
    x.put(
        path,
        text.replacen("Level Watch", "Level Wotch", 1).as_bytes(),
    );
    has(
        &x.no("open level-watch"),
        "no longer matches the file Sloppy Stakes signed. It may be damaged or changed. Nothing ran.",
    );
    // Cut short, as a broken download is.
    x.put(path, &whole[..whole.len() / 2]);
    has(
        &x.no("open level-watch"),
        "no longer matches the file Sloppy Stakes signed. It may be damaged or changed. Nothing ran.",
    );
    // Rebuilt with other contents and good hashes, under the old signature.
    x.put(
        path,
        &package(
            "level-watch",
            "Level Watch",
            "1.0.0",
            Some("level-basics"),
            "0.1.0-rc.2",
        ),
    );
    has(
        &x.no("open level-watch"),
        "no longer matches the file Sloppy Stakes signed. It may be damaged or changed. Nothing ran.",
    );
    // The same for a package the pack needs.
    x.put(path, &whole);
    x.put(
        "level-watch/level-basics-1.0.0.bcpkg",
        &package("level-basics", "Level Basics", "1.0.0", None, "0.1.0-rc.2"),
    );
    let e = x.no("open level-watch");
    has(
        &e,
        "level-basics-1.0.0.bcpkg no longer matches the file Sloppy Stakes signed. It may be damaged or changed. Nothing ran.",
    );
    x.put("level-watch/level-basics-1.0.0.bcpkg", &basics());

    // Signed by somebody else, and by somebody else using our key's name.
    let sig = format!("{path}.sig");
    let good = fs::read(x.at(&sig)).unwrap();
    x.json(&sig, &signature(&whole, 9, "somebody-else-01"));
    has(
        &x.no("open level-watch"),
        "Someone other than Sloppy Stakes signed level-watch-1.0.0.bcpkg. Nothing ran.",
    );
    x.json(&sig, &signature(&whole, 9, KEY_ID));
    has(
        &x.no("open level-watch"),
        "no longer matches the file Sloppy Stakes signed. It may be damaged or changed. Nothing ran.",
    );
    fs::remove_file(x.at(&sig)).unwrap();
    has(
        &x.no("open level-watch"),
        "The signature for level-watch-1.0.0.bcpkg is missing. Nothing ran.",
    );
    assert_eq!(entries(&x.place.packs), 0, "nothing was set up");

    // Changed after set-up: the folder is checked every time.
    x.put(&sig, &good);
    x.own();
    x.ok("open level-watch");
    x.put(
        path,
        text.replacen("Level Watch", "Level Wotch", 1).as_bytes(),
    );
    has(
        &x.no("run level-watch"),
        "no longer matches the file Sloppy Stakes signed. It may be damaged or changed. Nothing ran.",
    );
}

#[test]
fn the_license_file_is_needed_every_time() {
    let x = Bench::new();
    let file = x.at("level-watch/level-watch.license");
    let good = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    let e = x.no("open level-watch");
    has(
        &e,
        "The license file for Level Watch is missing. The pack can’t run. Copy level-watch.license from your pack ZIP into this folder",
    );
    assert_eq!(entries(&x.place.packs), 0, "nothing was set up");

    x.json(
        "level-watch/level-watch.license",
        &license("Gate Watch", "gate-watch", 1),
    );
    has(
        &x.no("open level-watch"),
        "This license file belongs to Gate Watch. Nothing ran. Use the file from the ZIP for Level Watch 1.0.0.",
    );
    x.json(
        "level-watch/level-watch.license",
        &license("Level Watch", "level-watch", 2),
    );
    has(&x.no("open level-watch"), "This license file belongs to");
    let mut changed: Value = serde_json::from_slice(&good).unwrap();
    changed["entitlements"][0]["signature"] = json!("00".repeat(64));
    x.json("level-watch/level-watch.license", &changed);
    has(
        &x.no("open level-watch"),
        "The license file changed or is damaged. Nothing ran.",
    );
    x.put("level-watch/level-watch.license", b"{\"schema\"");
    has(
        &x.no("open level-watch"),
        "The license file changed or is damaged. Nothing ran.",
    );

    // A browser that renamed a second download still works.
    fs::remove_file(&file).unwrap();
    x.put("level-watch/level-watch (1).license", &good);
    has(
        &x.ok("open level-watch"),
        "The license file matches this pack.",
    );
}

#[test]
fn a_refunded_buyer_who_removes_the_file_stops_the_pack_and_keeps_the_answers() {
    let x = Bench::new();
    x.own();
    x.ok("open level-watch");
    x.ok("run level-watch");
    let answers = x.home("1.0.0").join("answers");
    let kept = entries(&answers);
    assert!(kept > 0);
    let file = x.at("level-watch/level-watch.license");
    let good = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    for line in ["open", "run", "test"] {
        let e = x.no(&format!("{line} level-watch"));
        has(
            &e,
            "The license file for Level Watch is no longer here. The pack can’t run without it. Your records and answers are still here. If you got a refund, your right to use the pack ended. Leave the file out. If you still own the pack, copy level-watch.license back from your ZIP.",
        );
    }
    assert_eq!(entries(&answers), kept);
    assert_eq!(x.said.borrow().as_str(), "", "nothing ran");
    // The copy in the pack's own project went with it, so no other command
    // of Bot Core runs the pack from there either.
    assert_eq!(entries(&x.home("1.0.0").join("core/entitlements")), 0);
    x.put("level-watch/level-watch.license", &good);
    has(&x.ok("run level-watch"), "The reading is above 30.");
}

#[test]
fn a_new_license_for_the_same_edition_takes_over() {
    let x = Bench::new();
    x.own();
    x.ok("open level-watch");
    let mut own = json!({"schema":"bc.entitlement/1","package":format!("{P}/level-watch"),"publisher":P,"edition":1,
        "key_id":KEY_ID,"order":"o-1"});
    own = signed(own, 7);
    x.json(
        "level-watch/level-watch.license",
        &json!({"schema":"bc.license/1","name":"Level Watch","entitlements":[own]}),
    );
    has(&x.ok("run level-watch"), "The reading is above 30.");
    has(&x.ok("open level-watch"), "Moment 2 of 3");
}

/// Packs signed with the first key keep opening once a second one signs the
/// new ones, in a home made before the second key too.
#[test]
fn packs_open_with_either_key() {
    const LATER: &str = "sloppy-stakes-8899aabbccddeeff";
    let by_later = |edition: u64| {
        signed(
            json!({"schema":"bc.entitlement/1","package":format!("{P}/level-watch"),"publisher":P,"edition":edition,"key_id":LATER}),
            8,
        )
    };
    let relicense = |x: &Bench, folder: &str| {
        x.json(
            &format!("{folder}/level-watch.license"),
            &json!({"schema":"bc.license/1","name":"Level Watch","entitlements":[by_later(1)]}),
        );
    };
    let mut x = Bench::new();
    x.own();
    x.ok("open level-watch");

    // Before Bot Core knows the second key, its signature is a stranger's.
    x.unzip("new-level-watch", "1.1.0");
    let top = "new-level-watch/level-watch-1.1.0.bcpkg";
    x.json(&format!("{top}.sig"), &signature(&watch("1.1.0"), 8, LATER));
    has(
        &x.no("open new-level-watch"),
        "Someone other than Sloppy Stakes signed level-watch-1.1.0.bcpkg. Nothing ran.",
    );

    // The pack by the second key, a package it needs by the first.
    x.place.keys.push(pin(8, LATER));
    relicense(&x, "new-level-watch");
    has(&x.ok("open new-level-watch"), "Moment 2 of 3");

    // A new license by the second key, for the project the first key opened.
    relicense(&x, "level-watch");
    has(&x.ok("run level-watch"), "The reading is above 30.");
    has(&x.ok("open level-watch"), "Moment 2 of 3");

    // The second key's name on somebody else's signature.
    x.json(&format!("{top}.sig"), &signature(&watch("1.1.0"), 7, LATER));
    has(
        &x.no("open new-level-watch"),
        "no longer matches the file Sloppy Stakes signed. It may be damaged or changed. Nothing ran.",
    );
}

/// The keys in the program are ours, whole and named after themselves.
#[test]
fn the_keys_that_ship_are_whole() {
    let list: Value = serde_json::from_str(include_str!("../src/guides/pack-keys.json")).unwrap();
    assert_eq!(list["schema"], "bc.pack-keys/1");
    let keys = list["keys"].as_array().unwrap();
    let mut names = std::collections::BTreeSet::new();
    for k in keys {
        let public = k["public_key"].as_str().unwrap();
        let name = format!("{P}-{}", &botcore::hash(public.as_bytes())[..16]);
        assert_eq!(k["key_id"], json!(name));
        assert!(names.insert(name), "a key twice");
        let bytes: Vec<u8> = (0..64)
            .step_by(2)
            .map(|i| u8::from_str_radix(&public[i..i + 2], 16).unwrap())
            .collect();
        let bytes: [u8; 32] = bytes.try_into().unwrap();
        assert!(ed25519_dalek::VerifyingKey::from_bytes(&bytes).is_ok_and(|k| !k.is_weak()));
        assert_eq!(k["publisher"], P);
        assert_eq!(k["revoked"], false);
        assert_eq!(k["expires"], "2099-12-31T00:00:00.000000Z");
        assert_eq!(k.as_object().unwrap().len(), 6, "nothing else about a key");
    }
}

#[test]
fn run_answers_from_the_persons_records_alone() {
    let x = Bench::new();
    x.own();
    x.ok("open level-watch");
    let t = x.ok("run level-watch");
    has(
        &t,
        "Level Watch on your records Newest record at Oct 1, 2026, 14:00 UTC",
    );
    assert!(
        t.starts_with("Level Watch on your records\nNewest record at "),
        "{t}"
    );
    has(&t, "What it found The reading is above 30.");
    has(
        &t,
        "Proposal for review For review only. Nothing was sent. The level is high.",
    );
    has(
        &t,
        "Nothing was sent. No order was placed. Bot Core saved this answer and its evidence in",
    );
    hasnt(&t, "Effect requested");

    x.reading(json!({"known_at":"2026-10-02T09:00:00Z","value":level(5)}));
    let t = x.ok("run level-watch");
    has(&t, "Newest record at Oct 2, 2026, 09:00 UTC");
    has(
        &t,
        "The reading is within 30. No proposal. The lines above say why.",
    );

    x.reading(json!({"known_at":"2026-10-02T09:00:00Z","value":level(99)}));
    let t = x.ok("run level-watch");
    has(
        &t,
        "REVIEW The reading is 99, which stations use for a fault. Read the station's own page.",
    );
    hasnt(&t, "Then run level again.");
    has(&t, "Check the step marked REVIEW. It needs your decision.");

    // Each answer is a pair of files a person and a program can read.
    let answers = x.home("1.0.0").join("answers");
    assert_eq!(entries(&answers), 6);
    let newest = fs::read_dir(&answers)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| serde_json::from_slice::<Value>(&fs::read(p).unwrap()).unwrap())
        .find(|a| a["records"]["reading"]["value"]["value"] == 99)
        .unwrap();
    assert_eq!(newest["pack"], "Level Watch 1.0.0");
    assert!(newest["receipts"].as_array().unwrap().len() >= 2);

    // A record that isn't there yet, never borrowed from the sample day or an
    // earlier run.
    fs::remove_file(x.at("level-watch/my-records/gate.json")).unwrap();
    let t = x.ok("run level-watch");
    has(
        &t,
        "Waiting for gate. Add that file and run the command again.",
    );
    hasnt(&t, "Proposal for you to review");
}

/// Some records say which moment they were reviewed for. A step can refuse any
/// other, so the run stands there and says what the step said.
#[test]
fn a_record_reviewed_for_a_later_moment_moves_the_run_there() {
    let x = Bench::new();
    x.own();
    x.ok("open level-watch");
    let mut v = level(5);
    v["cutoff"] = json!("2026-10-02T09:00:01.5Z");
    x.reading(json!({"known_at":"2026-10-02T09:00:00Z","value":v}));
    has(
        &x.ok("run level-watch"),
        "Newest record at Oct 2, 2026, 09:00 UTC",
    );
    let answers = x.home("1.0.0").join("answers");
    let kept = fs::read_dir(&answers)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "json"))
        .unwrap();
    let kept: Value = serde_json::from_slice(&fs::read(kept).unwrap()).unwrap();
    assert_eq!(kept["as_of"], "2026-10-02T09:00:01.500000Z");

    x.reading(json!({"known_at":"2026-10-02T09:00:00Z","value":level(98)}));
    let t = x.no("run level-watch");
    has(&t, "The reading is from another day. Nothing was sent.");
    hasnt(&t, "with this code");
}

#[test]
fn run_before_open_sets_the_pack_up_first() {
    let x = Bench::new();
    x.own();
    let t = x.ok("run level-watch");
    has(&t, "Level Watch: 3 of 3 right");
    has(&t, "The reading is above 30.");
    hasnt(&t, "Moment 1");
    // Records in another folder.
    x.json(
        "elsewhere/reading.json",
        &json!({"known_at":"2026-10-02T09:00:00Z","value":level(5)}),
    );
    x.json(
        "elsewhere/gate.json",
        &json!({"known_at":"2026-10-02T09:00:00Z","value":{"open":true}}),
    );
    has(
        &x.ok("run level-watch elsewhere/"),
        "The reading is within 30.",
    );
}

#[test]
fn records_take_the_forms_people_save() {
    let x = Bench::new();
    x.own();
    x.ok("open level-watch");
    // Windows PowerShell's UTF-16, a short time, no `type` line.
    let mut v = level(40);
    v.as_object_mut().unwrap().remove("type");
    v["at"] = json!("2026-10-01T13:00Z");
    let text = json!({"known_at":"2026-10-01T14:00:01Z","value":v}).to_string();
    let mut wide = vec![0xFF, 0xFE];
    wide.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    x.put("level-watch/my-records/reading.json", &wide);
    has(&x.ok("run level-watch"), "The reading is above 30.");
    // A history: the newest one counts, whatever today's date is, so the
    // made-up day runs the same before and after its own dates.
    x.reading(json!([
        {"known_at":"2026-10-01T14:00:01Z","value":level(40)},
        {"known_at":"2031-01-08T16:00:00Z","value":level(3)},
        {"known_at":"2026-10-01T15:00:00Z","value":level(50)}]));
    let t = x.ok("run level-watch");
    has(&t, "Newest record at Jan 8, 2031, 16:00 UTC");
    has(&t, "The reading is within 30.");
}

#[test]
fn a_wrong_record_is_named_with_its_file_and_field() {
    let x = Bench::new();
    x.ok("open level-watch");
    let t = x.no("run level-watch");
    has(
        &t,
        "Bot Core found no records in level-watch/my-records. Nothing was saved. Copy the files from level-watch/sample-records into your records folder.",
    );
    x.own();
    let at = "2026-10-01T14:00:01Z";
    let with = |field: &str, v: Value| {
        let mut r = level(31);
        r[field] = v;
        x.reading(json!({"known_at":at,"value":r}));
        x.no("run level-watch")
    };
    has(
        &with("value", json!("31")),
        "In reading.json, the value for value is \"31\". Nothing was saved. Use a whole number and try again.",
    );
    has(
        &with("value", json!(31.5)),
        "In reading.json, the value for value is 31.5. Nothing was saved. Use a whole number and try again.",
    );
    has(
        &with("value", json!(400)),
        "In reading.json, the value for value is 400. Nothing was saved. Use a whole number from -100 to 100 and try again.",
    );
    has(
        &with("state", json!("done")),
        "In reading.json, the value for state is \"done\". Nothing was saved. Use \"draft\" or \"final\" and try again.",
    );
    has(
        &with("station", json!("Gannet Bay")),
        "the value for station is \"Gannet Bay\". Nothing was saved.",
    );
    has(
        &with("note", json!("far too long to keep")),
        "up to 12 characters long",
    );
    has(
        &with("past", json!({"value":1})),
        "In reading.json, the value for past is a group of named fields. Nothing was saved. Use a list and try again.",
    );
    has(
        &with("past", json!([{"value":1},{"value":true}])),
        "the value for past[1].value is true. Nothing was saved. Use a whole number and try again.",
    );
    has(
        &with(
            "past",
            json!([{"value":1},{"value":1},{"value":1},{"value":1}]),
        ),
        "The past list in reading.json has 4 items. The limit is 3. Nothing was saved. Shorten the list and try again.",
    );
    has(
        &with("at", json!("Oct 1")),
        "Bot Core can’t read the time in at in reading.json. Nothing was saved. Write the time like 2026-08-03T16:00:00Z and try again.",
    );
    has(
        &with("vaule", json!(3)),
        "Level Watch doesn’t use the field vaule in reading.json. Nothing was saved.",
    );
    let mut r = level(31);
    r.as_object_mut().unwrap().remove("value");
    x.reading(json!({"known_at":at,"value":r}));
    has(
        &x.no("run level-watch"),
        "reading.json is missing value. Nothing was saved. See where it goes in level-watch/sample-records/reading.json, add it and try again.",
    );
    x.reading(json!({"value":level(31)}));
    has(
        &x.no("run level-watch"),
        "reading.json is missing known_at. Nothing was saved.",
    );
    x.reading(json!({"known_at":"yesterday","value":level(31)}));
    has(
        &x.no("run level-watch"),
        "Bot Core can’t read the time in known_at in reading.json. Nothing was saved.",
    );
    x.put(
        "level-watch/my-records/reading.json",
        b"{\"known_at\": \"2026-10-01T14:00:01Z\",\n \"value\": {\"value\" 3}}",
    );
    has(
        &x.no("run level-watch"),
        "Bot Core can’t read reading.json near line 2. Nothing was saved. Check for a missing comma or quotation mark, then try again.",
    );
    x.put(
        "level-watch/my-records/reading.json",
        b"{\"known_at\": \"2026-10-01T14:00:01Z\",\n \"value\": {\"value\": 3,\n \"value\": 4}}",
    );
    has(&x.no("run level-watch"), "reading.json");
    x.own();
    x.json("level-watch/my-records/levels.json", &json!({}));
    has(
        &x.no("run level-watch"),
        "Level Watch has no input named levels. Nothing was saved. Check the file name against these input names and try again. reading and gate",
    );
}

#[test]
fn a_wrong_folder_gets_the_next_step() {
    let x = Bench::new();
    has(
        &x.no("open level-watches"),
        "There’s no folder named level-watches here.",
    );
    has(
        &x.no("open level-watch.zip"),
        "is still zipped. Nothing changed. Extract the ZIP, then open the folder.",
    );
    x.put("gone-level-watch.zip", b"PK");
    has(
        &x.no("open gone-level-watch"),
        "gone-level-watch.zip is still zipped.",
    );
    fs::create_dir_all(x.at("empty-level-watch")).unwrap();
    has(
        &x.no("open empty-level-watch"),
        "Bot Core found no pack in empty-level-watch. Nothing changed.",
    );
    has(
        &x.no("open"),
        "The pack’s folder name is missing. Nothing changed.",
    );
    has(
        &x.no("start level-watch"),
        "Bot Core doesn’t recognize start here. Nothing changed. Use open, run or test.",
    );
    has(
        &x.ok("help"),
        "Open a pack and see a day of made-up reports.",
    );
    // Windows makes a folder of the same name around the one in the ZIP.
    let y = Bench::empty();
    y.unzip("level-watch/level-watch", "1.0.0");
    let t = y.ok("open level-watch");
    has(&t, "level-watch/level-watch/my-records");
    // Two packs in one folder.
    let other = package(
        "gate-watch",
        "Gate Watch",
        "1.0.0",
        Some("level-basics"),
        "0.1.0-rc.1",
    );
    x.package("level-watch", "gate-watch", "1.0.0", &other);
    has(
        &x.no("open level-watch"),
        "There’s more than one pack in level-watch. Gate Watch and Level Watch Nothing changed.",
    );
}

#[test]
fn a_missing_part_or_an_old_bot_core_is_named() {
    let x = Bench::new();
    fs::remove_file(x.at("level-watch/level-basics-1.0.0.bcpkg")).unwrap();
    has(
        &x.no("open level-watch"),
        "Level Watch needs level-basics. It’s missing from this folder. Nothing ran. Extract the whole ZIP again and open that folder.",
    );
    let y = Bench::empty();
    y.unzip("level-watch", "1.0.0");
    y.package(
        "level-watch",
        "level-watch",
        "1.0.0",
        &package(
            "level-watch",
            "Level Watch",
            "1.0.0",
            Some("level-basics"),
            "7.0.0",
        ),
    );
    has(
        &y.no("open level-watch"),
        "Level Watch 1.0.0 needs a newer version of Bot Core. Nothing ran.",
    );
    assert_eq!(entries(&y.place.packs), 0);
}

#[test]
fn a_new_version_gets_its_own_project() {
    let x = Bench::new();
    x.ok("open level-watch");
    x.unzip("new-level-watch", "1.1.0");
    let t = x.ok("open new-level-watch");
    has(
        &t,
        "Level Watch 1.0.0 and its past runs stay where they are. Version 1.1.0 gets its own project.",
    );
    assert!(x.home("1.0.0").is_dir() && x.home("1.1.0").is_dir());
}

#[test]
fn a_set_up_that_was_cut_off_starts_again() {
    let x = Bench::new();
    // What a power cut leaves: part of a project under its working name.
    fs::create_dir_all(x.place.packs.join(".level-watch-1.0.0.new/core/files")).unwrap();
    fs::write(
        x.place.packs.join(".level-watch-1.0.0.new/core/owner.redb"),
        b"half",
    )
    .unwrap();
    has(&x.ok("open level-watch"), "Your pack is ready.");
    assert!(!x.place.packs.join(".level-watch-1.0.0.new").exists());
}

#[test]
fn a_second_window_waits_its_turn() {
    let x = Bench::new();
    x.ok("open level-watch");
    let held = fs::File::open(x.place.packs.join(".level-watch.lock")).unwrap();
    held.lock().unwrap();
    has(
        &x.no("open level-watch"),
        "Level Watch is running in another window. This run didn’t start.",
    );
    drop(held);
    x.ok("open level-watch");
}
