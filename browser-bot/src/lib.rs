//! A named bot's rule and answers, for a web page. The rule engine, the line
//! reader and the answer's words are the program's own files, so a page and
//! the program give the same answer in the same words to the same lines.
//! Nothing runs in the background, nothing is stored and nothing leaves the
//! page: every request holds the whole bot.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::cell::RefCell;

#[path = "../../src/guides/answer.rs"]
mod answer;
#[path = "../../src/guides/counts.rs"]
mod counts;
#[path = "../../src/domain/decimal.rs"]
mod decimal;
#[path = "../../src/identity.rs"]
mod identity;
#[path = "../../src/guides/line.rs"]
mod line;
#[path = "../../src/strict.rs"]
mod strict;
#[path = "../../src/domain/verdict.rs"]
mod verdict;
#[path = "../../src/guides/words.rs"]
mod words;
use identity::valid_id as valid;

/// What the shared files take from the program's root.
mod authoring {
    pub fn integer(x: &super::Value) -> Option<i64> {
        x.as_i64().filter(|n| n.unsigned_abs() < 1 << 53)
    }
}
const TEMPLATE: &str = "watch/1";
fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn num(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

type R<T = Value> = Result<T, String>;
/// More reports than a person would type by hand.
const REPORTS: usize = 200;

fn texts(v: &Value) -> R<Vec<String>> {
    v.as_array()
        .filter(|a| a.len() <= 40)
        .and_then(|a| a.iter().map(|w| w.as_str().map(str::to_owned)).collect())
        .ok_or_else(|| {
            "Bot Core couldn't read that list. Nothing was saved. Put each word in quotes.".into()
        })
}

/// The number and unit someone typed with a report, for the page to keep. Typed
/// again, they're the same report. A bot that says 45 for 4.5 keeps 43 as 43,
/// since that's how the program takes it, and "plain" is what it read: 4.3. It
/// couldn't tell what 6 inches was, so in plain numbers that report stays aside
/// as "unclear-inches".
fn typed(step: &mut Value, w: &Value, o: &Value, heard: &line::Heard, point: bool) {
    let r = &heard.report;
    let own = decimal::unit_of(w);
    let value = decimal::said(&o["value"], &decimal::unit_of(o));
    let given = r["unit"].is_string();
    let name = decimal::unit(st(&o["unit"])).name;
    // A rule with no unit counts what it measures. "38 share" says 38 is right.
    let measure = st(&w["measure"]).to_owned();
    let unit = match name.is_empty() {
        true => heard.sure.then_some(&measure),
        false => given.then_some(&name),
    };
    step["value"] = json!(decimal::short(&value));
    step["unit"] = json!(unit);
    if !own.parts {
        return;
    }
    let counts = match own.name.as_str() {
        "" => st(&w["measure"]),
        own => own,
    };
    let unclear = given && o["unit"] != w["unit"] && name.eq_ignore_ascii_case(counts);
    step["plain"] = json!({
        "value":step["value"],
        "unit":if unclear { Some(format!("unclear-{name}")) } else { unit.cloned() }
    });
    if o["unit"] == w["unit"] {
        step["value"] = match point || given {
            true => json!(decimal::text(&value)),
            false => json!(o["value"].to_string()),
        };
    }
}

/// One bot: `{"schema":"bc.bot.web/1","name":…,"rule":[words],"reports":[[words],…]}`,
/// each list being what a person types after `--bot new NAME` or
/// `--bot tell NAME`. Returns the rule in words and the answer after each
/// report, with each name as Bot Core keeps it and each number as it was given.
/// `"new":2` says the person is typing the reports after the first two now. A
/// number in one of those that the bot would ask about isn't taken.
pub(crate) fn answer(q: &Value) -> Result<Value, line::Told> {
    if q["schema"] != "bc.bot.web/1" {
        return Err(
            "The page and its rule code don't match. Nothing was saved. Reload the page.".into(),
        );
    }
    let name = line::plain(st(&q["name"]));
    if !valid(&name) {
        return Err("The bot name is missing or invalid. Nothing was saved.\nUse letters, digits, dots, dashes or underscores.".into());
    }
    let goal = line::rule(&name, &texts(&q["rule"])?)?;
    let draft = json!({"template":TEMPLATE,"watch":goal["watch"],"rule":goal["rule"]});
    let event = st(&goal["watch"]["event"]);
    verdict::rule(&draft, event)
        .ok_or("Bot Core couldn't read the rule. Nothing was saved. Check the rule and retry.")?;
    let lines = q["reports"]
        .as_array()
        .ok_or("Bot Core couldn't read the reports. Nothing was saved. Put them in a list.")?;
    if lines.len() > REPORTS {
        return Err(format!("This page takes up to {REPORTS} reports per bot. Nothing was changed.\nTry again with fewer reports.").into());
    }
    let w = &goal["watch"];
    let mut seen: Vec<Value> = vec![];
    let mut steps: Vec<Value> = vec![];
    let new = q["new"].as_u64().map_or(usize::MAX, |n| n as usize);
    for (i, words) in lines.iter().enumerate() {
        let find = |id: &str| seen.iter().find(|o| o["source_record"] == id).cloned();
        let in_force = |id: &str| {
            let by = seen
                .iter()
                .filter_map(|o| {
                    Some((
                        o["supersedes"].as_str()?.into(),
                        st(&o["source_record"]).into(),
                    ))
                })
                .collect();
            line::in_force(by, id)
        };
        let words = texts(words)?;
        let point = words.get(1).is_some_and(|value| value.contains('.'));
        let heard = line::report(&goal, &name, &words, i >= new, |id| Ok(find(id)))?;
        let (r, note) = (&heard.report, &heard.note);
        let id = st(&r["id"]);
        // The same report again: the program records nothing and gives no new
        // answer, so the step repeats the last one and says so.
        if let Some(old) = find(id) {
            let mut step = steps.last().cloned().unwrap_or_default();
            let now = in_force(id);
            let kept = decimal::unit_of(&old);
            let value = decimal::said(&old["value"], &kept);
            step["id"] = r["id"].clone();
            step["who"] = old["source"].clone();
            step["send"] = Value::Null;
            typed(&mut step, w, &old, &heard, point);
            step["repeat"] = json!(true);
            step["replaced_by"] = json!(now);
            step["message"] = json!(line::repeated(
                id,
                &decimal::text(&value),
                now.as_deref(),
                &format!("./botcore --bot check {name}")
            ));
            steps.push(step);
            continue;
        }
        let minute = seen.len() as u64 + 1;
        let mut o = line::observed(w, r);
        o["source_record"] = r["id"].clone();
        o["source_rev"] = json!("1");
        o["published"] = json!(minute);
        o["received"] = json!(minute);
        if let Some(prior) = o["supersedes"].as_str() {
            let old = find(prior).ok_or_else(|| {
                line::no_report(
                    prior,
                    "bot's latest answer",
                    &format!("./botcore --bot record {name}"),
                )
            })?;
            line::cannot_replace(w, &o, prior, &old, || Ok(in_force(prior)))?;
        }
        seen.push(o);
        let mut a = verdict::judge(&json!({"draft":draft,"observations":seen}), event, minute);
        a["id"] = json!(format!("d-{minute}"));
        let o = seen.last().expect("just added");
        let value_of =
            |id: &str| Some(seen.iter().find(|o| o["source_record"] == id)?["value"].clone());
        let mut message = answer::received(
            Some(&name),
            st(&o["source_record"]),
            o,
            r["unit"].as_str(),
            &a,
            &draft,
            value_of,
        );
        let send = note.as_ref().and_then(|told| told.send.clone());
        // The question about a number that's counted as it was typed.
        let asks = note.as_ref().filter(|_| o["unit"] == w["unit"]);
        let asks = asks.map(|told| told.text.clone());
        if let Some(note) = note {
            message += &format!("\n\n{}", note.text);
        }
        let mut step = json!({
            "id":o["source_record"], "who":o["source"],
            "verdict":a["verdict"], "reason":a["reason"],
            "why":answer::reason_line(&a, &draft), "used":a["used"], "excluded":a["excluded"],
            "message":message, "send":send, "asks":asks
        });
        typed(&mut step, w, o, &heard, point);
        // 1.350 stays as it was typed, so the bot can still ask about it, and so
        // does +7, so it doesn't.
        if let Some(typed) = heard.typed {
            step["value"] = json!(typed);
        }
        steps.push(step);
    }
    // The rule as the page keeps it, in the person's own numbers. One that says
    // 45 tenths stays that way, so its reports are read as the program reads
    // them. "plain" is the same rule in plain numbers.
    let plain = line::boxes(&decimal::plain(&goal));
    let mut answer = json!({"name":name,"question":answer::question(&draft),"steps":steps});
    if let Some(note) = line::in_parts(&goal) {
        answer["rule"] = line::boxes(&goal);
        answer["plain"] = plain;
        answer["note"] = json!(note);
    } else {
        let words = texts(&q["rule"])?;
        let misread = line::misread(&goal, &words);
        answer["rule"] = plain;
        // So does 1.200 in a rule. Its numbers are the same either way.
        if misread.is_some() {
            for end in ["target", "to"] {
                let same = |word: &&String| line::same_number(word, st(&answer["rule"][end]));
                if let Some(word) = words.iter().skip(4).find(same) {
                    answer["rule"][end] = json!(line::minus(word.trim()));
                }
            }
        }
        answer["misread"] = json!(misread);
    }
    Ok(answer)
}

/// The reply to one request, as the page gets it. A report the bot can't take
/// can still come with the number to send.
pub fn request(raw: &[u8]) -> Value {
    let read = strict::parse(raw).map_err(line::Told::from);
    match read.and_then(|q| answer(&q)) {
        Ok(result) => json!({"ok":true,"result":result}),
        Err(told) => {
            json!({"ok":false,"send":told.send,"message":told.text,"asks":!told.either.is_empty()})
        }
    }
}

thread_local! {static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };}

/// Room for a request of this many bytes, or null when it's empty or too big.
#[unsafe(no_mangle)]
pub extern "C" fn bc_bot_input(len: u32) -> *mut u8 {
    BUFFER.with_borrow_mut(|v| {
        v.clear();
        if len == 0 || len as usize > strict::LIMIT {
            return std::ptr::null_mut();
        }
        v.resize(len as usize, 0);
        v.as_mut_ptr()
    })
}
/// Answers the request in the buffer and returns where the reply starts.
#[unsafe(no_mangle)]
pub extern "C" fn bc_bot_run() -> *const u8 {
    BUFFER.with_borrow_mut(|v| {
        *v = request(v).to_string().into_bytes();
        v.as_ptr()
    })
}
/// The reply's length in bytes.
#[unsafe(no_mangle)]
pub extern "C" fn bc_bot_len() -> u32 {
    BUFFER.with_borrow(|v| v.len() as u32)
}
