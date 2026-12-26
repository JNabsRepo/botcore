mod common;
use common::Session;
use serde_json::json;
#[test]
fn out_of_order_future_receipt_is_absent_from_bounded_traces() {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    for c in ["A", "B", "F", "G"] {
        x.deliver(c)
    }
    x.advance(5);
    x.deliver("D");
    x.deliver("C");
    x.advance(6);
    let d = x.call("decision.explain", json!({"decision":"d-6"}));
    assert_eq!(d["minimal"]["verdict"], "YES");
    x.advance(8);
    let trace=x.call("trace.get",json!({"correlation":"run-1","boundary":{"minute":6,"view":"known","seq":d["minimal"]["seq"]}}));
    let rows = trace["records"].as_array().unwrap();
    assert!(
        rows.iter().any(|r| r["writes"]["source_key"] == "C"),
        "{trace}"
    );
    assert!(
        !rows.iter().any(|r| r["writes"]["source_key"] == "D"),
        "{trace}"
    );
    x.stop();
}
