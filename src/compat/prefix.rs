use serde_json::Value;
// Restrict a native history before validation and hashing. Preserve full
// legacy batch echoes and the editable source archive on offline branches.
pub(super) fn prefix(c: &mut Value) {
    let cutoff = c["cutoff"].as_u64();
    if let Some(rows) = c["reports"].as_array_mut() {
        rows.retain(|r| r["received"].as_u64().is_some_and(|n| Some(n) <= cutoff));
    }
}
