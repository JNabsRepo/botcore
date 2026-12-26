# Offline replay and comparison

## Keep a collection stable

Use a unique, durable `suite.lineage` on each inline collection. It must be a printable ASCII token of 1–128 characters without spaces. Keep that token when renaming, growing or editing the collection. Use `suite: "personal"` to track the project's reviewed personal suite across additions. A literal saved resource reference addresses that specific resource.

For inline suites without a lineage, `collection.compare` returns a project-local `result.collection` token. A disjoint set of IDs gets a new token. A subset or superset of one automatic collection reuses that token. Crossing sets or multiple matches return `AMBIGUOUS_COLLECTION`. Repeat the request with a fresh key and set `suite.lineage` to the intended automatic token, or pick an unused explicit lineage for an independent suite. Two unrelated suites sharing the same IDs need distinct explicit lineages from the outset.

A member's verified reference survives omission, structural faults and provisional submissions. Changing its reviewed baseline or compatibility profile retires that reference, even when no replacement has yet been verified. Reverting the edit starts fresh. Older attempts remain available by ID. On RC1 data only the surviving anonymous head is adopted. Earlier displaced links cannot be reconstructed reliably.

The RC5 full-coverage targeted repair still exits 2 if B is missing. Check `historyUpdates`, `missing` and `rows[].change` separately. A structurally faulty batch leaves comparable verified rows `unrecorded`. A verified match establishes agreement with a saved exercise answer only.

## Explain an edited correction

Native Festival replay preserves the explicit replacement edge on both the selected alias and immutable case ID. A matching earlier final must exist under the same source, event and measure. At the correction boundary the old report stays visible with reason `replaced`. Consult the ordered trace for source-qualified exclusions. Legacy vectors/1 cannot express the edge. Keep the native snapshot or fork a snapshot taken before the correction for flat interchange.

Compare two replay run IDs for a `known-prefix` comparison. A report that first becomes visible may have a null prior value. For the complete owner scenario, compare the case edit's `previous` and `case` references. The `full-scenario` response carries the actual old and new values. Delegated comparisons stay filtered. `first` describes the first input change and `first_effect` identifies the first change in eligibility, reason or verdict. A display-only edit has no such effect.

For an authored watch, `replay.run` with source `watch`, the project lock and a known-view boundary at the original UTC millisecond timestamp returns the recorded decision under its original revision. The optional sequence must include that decision. This historical playback produces no new output effect.
