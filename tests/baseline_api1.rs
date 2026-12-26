//! Guard for the frozen API 1 baseline (Core 3a3e672, 98 operations: 92 local, 6 kit).
//! Successors may add operations, optional arguments and optional result fields.
//! They may not remove or change anything a baseline client relies on.
use botcore::registry::ENTRIES;
use std::collections::BTreeMap;

const BASELINE: &str = include_str!("baseline/api1-operations.tsv");

fn fields(spec: &str) -> BTreeMap<String, String> {
    // "a:id, b?:[text], c:alias/ref" -> {a: "id", b?: "[text]", c: "alias/ref"}
    let mut out = BTreeMap::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut parts = vec![];
    for ch in spec.chars() {
        match ch {
            '[' | '{' | '(' => depth += 1,
            ']' | '}' | ')' => depth -= 1,
            _ => {}
        }
        if ch == ',' && depth == 0 {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    for p in parts {
        let p = p.trim();
        let (k, v) = p.split_once(':').unwrap_or((p, ""));
        out.insert(k.trim().to_string(), v.trim().to_string());
    }
    out
}

#[test]
fn baseline_operations_are_preserved() {
    let mut seen = 0;
    for line in BASELINE.lines().filter(|l| !l.is_empty()) {
        let c: Vec<&str> = line.split('\t').collect();
        assert_eq!(c.len(), 8, "fixture row {line}");
        let e = ENTRIES
            .iter()
            .find(|e| e.op == c[0])
            .unwrap_or_else(|| panic!("baseline operation {} was removed", c[0]));
        assert_eq!(e.variant, c[1], "{} variant", c[0]);
        assert_eq!(e.path, c[2], "{} path", c[0]);
        assert_eq!(e.tool, c[3], "{} tool", c[0]);
        assert_eq!(e.scope, c[4], "{} scope", c[0]);
        assert_eq!(e.retry, c[5], "{} retry", c[0]);
        let (old_args, new_args) = (fields(c[6]), fields(e.args));
        for (k, v) in &old_args {
            assert_eq!(
                new_args.get(k),
                Some(v),
                "{} argument {k} changed or was removed",
                c[0]
            );
        }
        for k in new_args.keys().filter(|k| !old_args.contains_key(*k)) {
            assert!(k.ends_with('?'), "{} gained a required argument {k}", c[0]);
        }
        let (old_res, new_res) = (fields(c[7]), fields(e.result));
        for (k, v) in &old_res {
            assert_eq!(
                new_res.get(k),
                Some(v),
                "{} result field {k} changed or was removed",
                c[0]
            );
        }
        for k in new_res.keys().filter(|k| !old_res.contains_key(*k)) {
            assert!(
                k.ends_with('?'),
                "{} gained a required result field {k}",
                c[0]
            );
        }
        seen += 1;
    }
    assert_eq!(seen, 98, "the baseline fixture holds 98 operations");
    let kit = BASELINE
        .lines()
        .filter(|l| matches!(l.split('.').next(), Some("author" | "audit" | "release")))
        .count();
    assert_eq!(
        (seen - kit, kit),
        (92, 6),
        "92 local and 6 kit operations at baseline"
    );
}

#[test]
fn baseline_operations_keep_their_order_and_additions_come_after() {
    // Paged tool lists and generated documents follow registry order, so a baseline client
    // must find the first 98 entries where it left them.
    for (i, line) in BASELINE.lines().filter(|l| !l.is_empty()).enumerate() {
        let op = line.split('\t').next().unwrap();
        assert_eq!(ENTRIES[i].op, op, "registry position {i} moved");
    }
}

#[test]
fn every_operation_has_a_unique_name_path_and_tool() {
    let mut names = std::collections::BTreeSet::new();
    for e in ENTRIES {
        assert!(names.insert(("op", e.op)), "duplicate op {}", e.op);
        assert!(names.insert(("path", e.path)), "duplicate path {}", e.path);
        assert!(names.insert(("tool", e.tool)), "duplicate tool {}", e.tool);
        assert!(
            names.insert(("variant", e.variant)),
            "duplicate variant {}",
            e.variant
        );
    }
    assert!(ENTRIES.len() >= 98);
}
