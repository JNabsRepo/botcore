mod common;
use common::Session;
use serde_json::json;

#[test]
fn owner_storage_transfer_migration_and_withdrawal_are_durable() {
    let mut x = Session::new();
    x.setup();
    assert_eq!(x.call("storage.inspect", json!({}))["profile"], "local");
    for (role, alias) in [
        ("lake", "archive"),
        ("backup", "separate"),
        ("state", "local2"),
    ] {
        let r = x.apply(
            "storage.bind",
            json!({"role":role,"binding":alias,"profile":"local"}),
        );
        assert_eq!(r["binding"], alias);
    }
    x.start("practice");
    x.until6();
    x.deliver("D");
    x.advance(8);
    x.stop();
    let first = x.call("snapshot.create", json!({"purpose":"practice"}));
    let verify = x.call(
        "snapshot.verify",
        json!({"snapshot":first["snapshot"],"depth":"semantic"}),
    );
    assert_eq!(verify["integrity"], "verified");
    assert_eq!(
        verify["withdrawal_check"]["record"]["manifest"],
        first["manifest"]
    );
    let p = x.plan(
        "lake.sync",
        json!({"snapshot":first["snapshot"],"dest":"mirror"}),
    );
    let sync = x.cli(&p);
    assert_eq!(sync["status"], "ok", "{sync}");
    assert_eq!(x.cli(&p), sync);
    let r = x.apply(
        "lake.compact",
        json!({"snapshot":first["snapshot"],"partitions":["all"]}),
    );
    assert_eq!(r["equivalence"], first["commit_root"]);
    let r = x.apply(
        "backup.create",
        json!({"snapshot":first["snapshot"],"dest":"safe"}),
    );
    assert_eq!(r["binding"], "separate");
    let snapshot = x.call("snapshot.create", json!({"purpose":"migration"}));
    let migrated=x.apply("storage.migrate",json!({"source":"local","target":"local2","snapshot":snapshot["snapshot"],"profile":"local","schema":"bc.project/1"}));
    assert_eq!(migrated["active"], "local2");
    assert_eq!(
        x.call("decision.explain", json!({"decision":"d-6"}))["minimal"]["verdict"],
        "YES"
    );
    let snapshot = x.call("snapshot.create", json!({"purpose":"exit"}));
    let returned=x.apply("storage.migrate",json!({"source":"local2","target":"local","snapshot":snapshot["snapshot"],"profile":"local","schema":"bc.project/1"}));
    assert_eq!(returned["active"], "local");
    x.project.clear();
    x.apply(
        "backup.restore",
        json!({"backup":"safe","dest":"revision","binding":"separate"}),
    );
    x.project = "revision".into();
    assert_eq!(
        x.call("decision.explain", json!({"decision":"d-8"}))["minimal"]["verdict"],
        "REVIEW"
    );
    x.project = "P".into();
    x.apply(
        "rights.record",
        json!({"target":"C","grant":{"local":true,"transfer":false},"reason":"withdraw transfer"}),
    );
    let old = x.call(
        "snapshot.verify",
        json!({"snapshot":first["snapshot"],"depth":"semantic"}),
    );
    assert!(old.get("withdrawal_check").is_none());
    let plan = x.plan(
        "retention.apply",
        json!({"scope":["C"],"policy":"owner","mode":"quarantine","basis":"withdrawal"}),
    );
    assert_eq!(x.cli(&plan)["status"], "partial");
    x.project = "revision".into();
    assert_eq!(
        x.raw("decision.explain", json!({"decision":"d-8"}))["error"]["code"],
        "RIGHTS_HELD"
    );
}
