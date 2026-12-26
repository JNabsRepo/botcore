#![cfg(target_os = "linux")]
mod common;
use common::Session;
use common::wire;
use serde_json::{Value as V, json};
fn running() -> Session {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    x
}
fn describe(x: &mut Session, op: &str) -> V {
    x.call("system.describe", json!({"api":1,"operation":op}))
}
fn valid(x: &mut Session, op: &str, a: V) {
    let d = describe(x, op);
    let r = x.raw(op, a);
    assert_eq!(r["status"], "ok", "{r}");
    wire::validate(&d, &r)
}
#[test]
fn health() {
    let mut x = running();
    valid(&mut x, "health.get", json!({}));
}
#[test]
fn pause() {
    let mut x = running();
    valid(&mut x, "run.pause", json!({"run":"run-1","reason":"test"}));
}
#[test]
fn stop() {
    let mut x = running();
    valid(&mut x, "run.stop", json!({"run":"run-1","reason":"test"}));
}
#[test]
fn repair() {
    let mut x = running();
    x.kill();
    valid(
        &mut x,
        "run.recover",
        json!({"run":"run-1","mode":"repair"}),
    );
}
#[test]
fn inspect() {
    let mut x = running();
    valid(
        &mut x,
        "run.recover",
        json!({"run":"run-1","mode":"inspect"}),
    );
}
#[test]
fn errors() {
    let mut x = running();
    let d = describe(&mut x, "health.get");
    let r = x.raw("health.get", json!({"run":"wrong"}));
    assert_eq!(r["error"]["code"], "NOT_FOUND");
    wire::validate(&d, &r)
}
fn page(x: &mut Session, op: &str, a: V, from: &V) -> V {
    let mut q = x.req(op, a);
    q["page"] = json!({"limit":1});
    if let Some(cursor) = from.get("cursor") {
        q["page"]["cursor"] = cursor.clone()
    }
    x.cli(&q)
}
#[test]
fn source_page() {
    let mut x = running();
    x.until6();
    let args = json!({"source":"inbox"});
    let first = page(&mut x, "source.inspect", args.clone(), &V::Null);
    assert_eq!(first["result"]["receipts"].as_object().unwrap().len(), 1);
    assert!(first["cursor"].is_string());
    let second = page(&mut x, "source.inspect", args, &first);
    assert_ne!(first["result"]["receipts"], second["result"]["receipts"]);
}
#[test]
fn output_page() {
    let mut x = running();
    x.until6();
    let first = page(&mut x, "output.list", json!({}), &V::Null);
    assert_eq!(first["result"]["effects"].as_array().unwrap().len(), 1);
    assert!(first["cursor"].is_string());
    let second = page(&mut x, "output.list", json!({}), &first);
    assert_ne!(first["result"]["effects"], second["result"]["effects"]);
}

#[test]
fn page_cut_survives_appends_and_deduplicates_retries() {
    let mut x = running();
    x.until6();
    let source = json!({"source":"inbox"});
    let filters = json!({"state":"acknowledged","run":"run-1"});
    let mut receipt = page(&mut x, "source.inspect", source.clone(), &V::Null);
    let mut effect = page(&mut x, "output.list", filters.clone(), &V::Null);
    let mut follow = page(&mut x, "event.follow", json!({}), &V::Null);
    let cut = follow["high_water"].as_u64().unwrap();
    let count = x.call("event.follow", json!({}))["records"]
        .as_array()
        .unwrap()
        .len();
    x.deliver("D");
    x.advance(8);
    let mut names = Vec::new();
    let mut keys = Vec::new();
    let mut events = Vec::new();
    loop {
        let name = receipt["result"]["order"][0].as_str().unwrap().to_owned();
        let seq = receipt["result"]["receipts"][&name]["receipt"]["seq"]
            .as_u64()
            .unwrap();
        names.push((seq, name));
        if receipt.get("cursor").is_none() {
            break;
        }
        receipt = page(&mut x, "source.inspect", source.clone(), &receipt);
    }
    loop {
        let e = &effect["result"]["effects"][0];
        keys.push((
            e["seq"].as_u64().unwrap(),
            e["key"].as_str().unwrap().to_owned(),
        ));
        if effect.get("cursor").is_none() {
            break;
        }
        let next = page(&mut x, "output.list", filters.clone(), &effect);
        let again = page(&mut x, "output.list", filters.clone(), &effect);
        assert_eq!(next["cursor"], again["cursor"]);
        assert_eq!(next["result"], again["result"]);
        effect = next;
    }
    loop {
        assert_eq!(follow["high_water"], cut);
        events.push(follow["result"]["records"][0]["seq"].as_u64().unwrap());
        if follow.get("cursor").is_none() {
            break;
        }
        follow = page(&mut x, "event.follow", json!({}), &follow);
    }
    assert_eq!(names.len(), 5);
    assert_eq!(keys.len(), 4);
    assert_eq!(events.len(), count);
    assert!(names.windows(2).all(|w| w[0] < w[1]));
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    assert!(events.windows(2).all(|w| w[0] < w[1]));
    assert!(events.last().unwrap() <= &cut);
    assert_eq!(x.inbox_receipts().as_object().unwrap().len(), 6);
    assert_eq!(
        x.call("output.list", filters)["effects"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    let new = x.call("event.follow", json!({"after":follow["result"]["next"]}));
    assert!(new["records"][0]["seq"].as_u64().unwrap() > cut);
}
#[test]
fn page_checks_principal_filters_signature_and_policy_before_each_read() {
    let mut x = running();
    x.until6();
    x.apply("access.change",json!({"subject":"guest","reason":"test","change":{"operations":["output.list","source.inspect"],"project":"P"}}));
    let filters = json!({"state":"acknowledged"});
    let owner = page(&mut x, "output.list", filters.clone(), &V::Null);
    assert!(owner["cursor"].is_string());
    let mut altered = owner.clone();
    altered["cursor"] = json!(format!("{}x", owner["cursor"].as_str().unwrap()));
    for attempt in [
        page(&mut x, "output.list", filters.clone(), &altered),
        page(&mut x, "output.list", json!({"state":"pending"}), &owner),
        page(
            &mut x,
            "output.list",
            json!({"state":"acknowledged","boundary":{"seq":1}}),
            &owner,
        ),
        page(&mut x, "source.inspect", json!({"source":"inbox"}), &owner),
    ] {
        assert_eq!(attempt["error"]["code"], "CURSOR_EXPIRED", "{attempt}")
    }
    x.grant = Some("guest".into());
    assert_eq!(
        page(&mut x, "output.list", filters.clone(), &owner)["error"]["code"],
        "CURSOR_EXPIRED"
    );
    let guest = page(&mut x, "output.list", filters.clone(), &V::Null);
    assert!(guest["cursor"].is_string());
    x.grant = None;
    x.call("access.revoke", json!({"grant_id":"guest","reason":"test"}));
    assert_eq!(
        page(&mut x, "output.list", filters.clone(), &owner)["error"]["code"],
        "CURSOR_EXPIRED"
    );
    x.grant = Some("guest".into());
    assert_eq!(
        page(&mut x, "output.list", filters, &guest)["error"]["code"],
        "FORBIDDEN"
    );
    x.grant = None;
}
#[test]
fn bounds_and_malformed_envelopes_are_closed() {
    let mut x = running();
    for n in [0, 501] {
        let mut q = x.req("output.list", json!({}));
        q["page"] = json!({"limit":n});
        assert_eq!(x.cli(&q)["error"]["code"], "INVALID_RANGE");
    }
    let mut q = x.req("health.get", json!({}));
    q["request_id"] = json!({"wrong":true});
    let r = x.cli(&q);
    assert_eq!(r["request_id"], "unknown");
    assert_eq!(r["error"]["code"], "INVALID_FIELD");
    assert_eq!(
        x.raw("source.inspect", json!({"source":"missing"}))["error"]["code"],
        "NOT_FOUND"
    );
}
