//! v1 public wire contract. Registry data has no authority. Validation of
//! storage rights, document semantics and grant bindings belongs to Core.
use serde_json::{Map, Value, json};

use crate::strict::MAX_INTEGER;
pub use crate::strict::{LIMIT, parse};
const ID_PATTERN: &str = r"^[a-zA-Z0-9](?:[a-zA-Z0-9._-]{0,94}[a-zA-Z0-9])?$";
const DATE_PATTERN: &str = r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}\.[0-9]{6}Z$";

#[path = "identity.rs"]
mod identity;
pub use identity::{valid_id, valid_time};

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub op: &'static str,
    pub variant: &'static str,
    pub path: &'static str,
    pub tool: &'static str,
    pub summary: &'static str,
    pub args: &'static str,
    pub result: &'static str,
    pub scope: &'static str,
    pub retry: &'static str,
}
impl Entry {
    pub fn planned(&self) -> bool {
        matches!(self.retry, "P" | "J*")
    }
    pub fn durable(&self) -> bool {
        !matches!(self.retry, "Q" | "S")
    }
    pub fn profile(&self) -> &'static str {
        if matches!(
            self.op.split_once('.').map(|t| t.0),
            Some("author" | "audit" | "release")
        ) {
            "kit"
        } else {
            "local"
        }
    }
    /// Grant eligibility only. Every request still checks current policy,
    /// project, expiry and operation-specific prerequisites at execution.
    pub fn delegable(&self) -> bool {
        !self.scope.contains('O')
            && self.profile() != "kit"
            && !matches!(self.op, "access.change" | "rights.record")
    }
    pub fn available(&self) -> bool {
        self.profile() == "local" || cfg!(feature = "kit")
    }
}

macro_rules! operations{
    ($($variant:ident($name:literal,$tool:literal,$summary:literal,$scope:literal,$retry:literal,
             $args:literal,$result:literal) { $($field:ident:$ty:ty),* })*)=>{
        pub static ENTRIES:&[Entry]=&[$(Entry{op:$name,variant:stringify!($variant),path:concat!("/v1/",$name),
             tool:$tool,summary:$summary,args:$args,result:$result,scope:$scope,retry:$retry}),*];
        /// Typed SDK arguments. Opaque domain records use Value and are
        /// rechecked by the operation handler after authorisation.
        #[derive(Debug,Clone)]
        pub enum Operation { $($variant{ $($field:$ty,)* },)* }
        impl Operation{
            pub fn op(&self)->&'static str {match self {$(Self::$variant{..}=>$name,)*}}
            pub fn args(&self)->Value {match self {$(Self::$variant{$($field,)*}=>{
                let mut body=json!({$((stringify!($field).trim_start_matches("r#")):$field,)*});
                body.as_object_mut().unwrap().retain(|_,v| !v.is_null());
                body
            },)*}}
            /// Add common context separately from operation-specific fields.
            pub fn request(&self, mut context:Value)->Result<Value,String>{
                let obj=context.as_object_mut().ok_or("MALFORMED")?;
                for (k,v) in [("api",json!(1)), ("op",json!(self.op())), ("args",self.args())] {
                    if obj.insert(k.to_owned(),v).is_some(){return Err("DUPLICATE_FIELD".to_owned())}
                }
                envelope(self.op(),&context)?;
                Ok(context)
            }
        }
    }
}
operations! {
    SystemDiscover("system.discover", "bc_system_discover", "Find usable actions", "D", "Q",
        "goal?:text, free_only?:bool, profile?:start/full, mode?:text, cursor?:text, cutoff?:time, expires?:time", "capabilities:[capability], templates:[text], roots:[alias], defaults:object, scenario:object, sequence:[id], warning:text, authoring?:object, onboarding?:object, start?:object")
        { goal: Option<String>, free_only: Option<bool> }
    SystemDescribe("system.describe", "bc_system_describe", "Read a contract", "D", "Q",
        "operation:id, api:n", "op:id, variant:text, api:n, summary:text, path:text, tool:text, schema:object, examples:[object], result:object, error:object, response:object, scope:text, retry:text, profile:text, available:bool, limits:object, paging?:object, binding?:object, substitute?:[object], explanation?:object")
        { operation: String, api: u64 }
    AccessBootstrap("access.bootstrap", "bc_access_bootstrap", "Establish local owner", "O", "A",
        "root:alias, policy:ref", "workspace:id, owner:id, audit:ref")
        { root: String, policy: Value }
    AccessInspect("access.inspect", "bc_access_inspect", "Check authority", "R", "Q",
        "subject?:id, operation?:id, discover?:object", "grants:[id], grant:?object, limits:object, withheld:[ref], policy_rev:rev, discovery?:object")
        { subject: Option<String>, operation: Option<String> }
    AccessChange("access.change", "bc_access_change", "Grant or narrow rights", "O", "P",
        "subject:id, change:change, reason:text", "grant:id, policy_rev:rev")
        { subject: String, change: Value, reason: String }
    AccessRevoke("access.revoke", "bc_access_revoke", "Stop delegated actions", "K", "A",
        "grant_id:id, reason:text", "policy_rev:rev, halted:[id]")
        { grant_id: String, reason: String }
    PlanCreate("plan.create", "bc_plan_create", "Preview a change", "R", "A",
        "operation:id, target:alias/ref, proposed:args, base?:rev", "plan:id, digest:hash, expires:time, diff:object, base:?rev, writes:[id], cost_usd_micros:n, blockers:[ref], next:[action]")
        { operation: String, target: String, proposed: Value, base: Option<u64> }
    ReceiptGet("receipt.get", "bc_receipt_get", "Resolve lost reply", "R", "Q",
        "operation:id, original_key:id", "state:id, receipt?:object")
        { operation: String, original_key: String }
    ProjectList("project.list", "bc_project_list", "Find current work", "R", "Q",
        "root?:alias", "projects:[ref]")
        { root: Option<String> }
    ProjectOpen("project.open", "bc_project_open", "Reopen real edits", "R", "Q",
        "revision?:ref", "cases:object, project:id, revision:id, rev:rev, effective:object, working:[object], drift:[text], lock:ref, worker_grant:?id, run:?id, state:id, handles:[id], guides?:object, task_context?:object")
        { revision: Option<Value> }
    ProjectValidate("project.validate", "bc_project_validate", "Check draft or template", "E", "Q",
        "draft:draft, bindings?:[alias]", "valid:bool, issues:[reason], resolved?:ref")
        { draft: Value, bindings: Option<Vec<String>> }
    ProjectCreate("project.create", "bc_project_create", "Make working bot", "E", "P",
        "root:alias, draft:draft, brief?:object", "project:id, revision:id, rev:rev, lock:ref, handles:[id], worker_grant:id, next?:[action]")
        { root: String, draft: Value }
    ProjectDiff("project.diff", "bc_project_diff", "Preview changed files", "R", "Q",
        "base:ref, candidate:draft/ref", "changes:[object], risks:[ref], lock:ref, working_digest:hash, grant_delta:[ref]")
        { base: Value, candidate: Value }
    ProjectApply("project.apply", "bc_project_apply", "Commit working changes", "E", "P",
        "base:ref, draft:draft, lock:ref", "revision:id, effective_seq:seq, changes:[object]")
        { base: Value, draft: Value, lock: Value }
    ProjectFork("project.fork", "bc_project_fork", "Isolate experiment", "E", "P",
        "snapshot:ref, dest:dest", "project:id, revision:id, parent:id, case:text, missing:[text], blocked:[text], report:object, status?:id")
        { snapshot: Value, dest: String }
    ProjectRevert("project.revert", "bc_project_revert", "Restore prior definition", "E", "P",
        "prior:ref, reason:text", "revision:id, effective_seq:seq, changes:[object]")
        { prior: Value, reason: String }
    ProjectExport("project.export", "bc_project_export", "Take project away", "M", "J*",
        "snapshot:ref, dest:dest, purpose:id, batch_size?:n", "manifest:hash, verified:bool, losses:[text], copied:n, reused:n, status?:id, package:id, state:id, job:id, job_state:id")
        { snapshot: Value, dest: String, purpose: String, batch_size: Option<u64> }
    ProjectImport("project.import", "bc_project_import", "Reopen transferred copy", "M", "J*",
        "source:file, dest:dest, bindings:[alias]", "project:id, revision:id, parent:id, case:text, missing:[text], blocked:[text], report:object, status?:id, state:id, job:id, job_state:id")
        { source: Value, dest: String, bindings: Vec<String> }
    RunStart("run.start", "bc_run_start", "Start once or watch", "W", "P",
        "revision:ref, mode:once/continuous, launch:foreground/detached, clock:practice/utc, worker_grant:id", "run:id, state:id, generation:n, report:text, remaining:[text]")
        { revision: Value, mode: String, launch: String, clock: String, worker_grant: String }
    RunStatus("run.status", "bc_run_status", "Inspect progress", "R", "Q",
        "run:id", "run:?id, state:id, desired:id, generation:n, backlog:n, checkpoint:?id, head:?hash, lag_ms:?n, holds:[text], health:text, sampled:time, last_ok:?n, stale:bool, repairs:[action], minute:n, pending_effects:n, last_durable_scan_ms?:?n, live_scan_ms?:?n, freshness?:text, last_durable_seq?:n, guidance?:?text, deferred_peak?:n, capture_commit_us?:?n, work?:work, admission?:object, watch?:object")
        { run: String }
    HealthGet("health.get", "bc_health_get", "Diagnose a worker", "R", "Q",
        "run?:id", "run:?id, state:id, desired:id, generation:n, backlog:n, checkpoint:?id, head:?hash, lag_ms:?n, holds:[text], health:text, sampled:time, last_ok:?n, stale:bool, repairs:[action], minute:n, pending_effects:n, last_durable_scan_ms?:?n, live_scan_ms?:?n, freshness?:text, last_durable_seq?:n, guidance?:?text, deferred_peak?:n, capture_commit_us?:?n, work?:work, admission?:object, watch?:object")
        { run: Option<String> }
    RunPause("run.pause", "bc_run_pause", "Freeze at checkpoint", "W", "J",
        "run:id, reason:text", "state:id, checkpoint:id, pending:pending, generation:n, unknown:[ref], work?:work, job:id, job_state:id")
        { run: String, reason: String }
    RunResume("run.resume", "bc_run_resume", "Continue approved run", "W", "P",
        "run:id, checkpoint:ref", "state:id, checkpoint:id, pending:pending, generation:n, unknown:[ref], work?:work")
        { run: String, checkpoint: Value }
    RunStop("run.stop", "bc_run_stop", "Stop gracefully", "K", "J",
        "run:id, reason:text", "state:id, checkpoint:id, pending:pending, generation:n, unknown:[ref], work?:work, job:id, job_state:id")
        { run: String, reason: String }
    RunRecover("run.recover", "bc_run_recover", "Reconcile interruption", "W", "J",
        "run:id, last_known?:ref, mode:inspect/repair, launch?:foreground/detached", "run:id, generation?:n, report:text, remaining:[text], state:id, job:id, job_state:id")
        { run: String, last_known: Option<Value>, mode: String, launch: Option<String> }
    JobGet("job.get", "bc_job_get", "Poll work", "R", "Q",
        "job:id", "seq:seq, job:id, kind:id, owner:id, state:id, completed:n, total:n, arguments:object, result?:?object, digest:hash, attempts:n, checkpoint:id, policy:rev")
        { job: String }
    JobCancel("job.cancel", "bc_job_cancel", "Stop at safe boundary", "K", "A",
        "job:id, reason:text", "state:id, preserved:[ref]")
        { job: String, reason: String }
    JobResume("job.resume", "bc_job_resume", "Resume verified batch", "W", "A",
        "job:id, checkpoint:ref", "job:id, next:n, status:id")
        { job: String, checkpoint: Value }
    EventFollow("event.follow", "bc_event_follow", "Follow activity", "R", "S",
        "after?:cursor, filter?:id, wait_ms?:n", "records:[object], next:cursor, heartbeat:time, gap?:ref")
        { after: Option<String>, filter: Option<String>, wait_ms: Option<u64> }
    InputSubmit("input.submit", "bc_input_submit", "Submit sealed input", "W", "A",
        "source:alias, delivery:id, record:observation/file", "receipt:id, disposition:id, schema?:text, delivery?:text, source_key?:text, observed_hash?:hash, received?:n, ingested?:time, seq?:seq, cursor?:n, status?:id, reason?:text, sinks?:object, proposal?:object")
        { source: String, delivery: String, record: Value }
    PracticeDeliver("practice.deliver", "bc_practice_deliver", "Drop a fixture", "E", "A",
        "scenario:id, cue:id, delivery:id", "file:file, delivery:id")
        { scenario: String, cue: String, delivery: String }
    PracticeAdvance("practice.advance", "bc_practice_advance", "Close practice minute", "E", "J",
        "scenario:id, minute:n", "boundary:boundary, decisions:[ref], state:id, job:id, job_state:id")
        { scenario: String, minute: u64 }
    SourceInspect("source.inspect", "bc_source_inspect", "Check continuity", "R", "Q",
        "source:alias", "last_ok:?n, cursor?:?n, gaps:[?ref], freshness:id, receipts?:receipts, order?:[text]")
        { source: String }
    SourceReconcile("source.reconcile", "bc_source_reconcile", "Repair a feed gap", "W", "J*",
        "source:alias, gap:ref, replay?:file, disposition:backfill/record-gap", "receipt:ref, unresolved:[ref], state:id, job:id, job_state:id")
        { source: String, gap: Value, replay: Option<Value>, disposition: String }
    EvidenceQuery("evidence.query", "bc_evidence_query", "Read then or now", "R", "Q",
        "event:id, boundary:boundary", "eligible:evidence-ids, excluded:object, limitations:[ref], decision:object")
        { event: String, boundary: Value }
    DecisionExplain("decision.explain", "bc_decision_explain", "Explain one result", "R", "Q",
        "decision:ref, view?:boundary", "minimal:object, facts:evidence-ids, reasons:[object], reversal:text")
        { decision: Value, view: Option<Value> }
    TraceGet("trace.get", "bc_trace_get", "Follow causation", "R", "Q",
        "trace_id?:id, correlation?:id, boundary?:boundary", "records:[object], next:cursor, heartbeat:time")
        { trace_id: Option<String>, correlation: Option<String>, boundary: Option<Value> }
    RecordGet("record.get", "bc_record_get", "Read permitted object", "R", "Q",
        "record:ref, boundary?:boundary", "schema:?text, digest:hash, value:object")
        { record: Value, boundary: Option<Value> }
    OutputList("output.list", "bc_output_list", "Inspect local results", "R", "Q",
        "run?:id, state?:id, boundary?:boundary", "effects:[effect]")
        { run: Option<String>, state: Option<String>, boundary: Option<Value> }
    OutputReconcile("output.reconcile", "bc_output_reconcile", "Resolve uncertain send", "V+W", "P",
        "effect:ref, basis:ref, choice:confirm/retry/abandon", "receipt:ref, status:id")
        { effect: Value, basis: Value, choice: String }
    DeadletterList("deadletter.list", "bc_deadletter_list", "See quarantined inputs", "R", "Q",
        "source?:alias, reason?:id", "items:entries, order:[text]")
        { source: Option<String>, reason: Option<String> }
    DeadletterResolve("deadletter.resolve", "bc_deadletter_resolve", "Reprocess or close", "V+W", "P",
        "item:ref, disposition:retry/replace/close, basis:ref, replacement?:file", "receipt:object, linked:[?ref]")
        { item: Value, disposition: String, basis: Value, replacement: Option<Value> }
    StorageInspect("storage.inspect", "bc_storage_inspect", "Check bindings", "M", "Q",
        "binding?:alias", "profile:id, active:id, binding:id, capabilities:[id], free_bytes:n, free_bytes_scope:id, fence:n, gaps:[text], capacity?:object")
        { binding: Option<String> }
    StorageBind("storage.bind", "bc_storage_bind", "Select owner locations", "M", "P",
        "role:state/lake/backup, binding:alias, profile:id, secret_ref?:alias", "binding:id, readiness:id, profile:id, active:bool")
        { role: String, binding: String, profile: String, secret_ref: Option<String> }
    StorageMigrate("storage.migrate", "bc_storage_migrate", "Change backend or schema", "M", "J*",
        "source:alias, target:alias, snapshot:ref, profile:id, schema:text", "report:object, active:id, generation:n, migration:ref, state:id, job:id, job_state:id")
        { source: String, target: String, snapshot: Value, profile: String, schema: String }
    SnapshotCreate("snapshot.create", "bc_snapshot_create", "Close a watermark", "M", "J",
        "through?:seq, purpose:id", "snapshot:id, through:n, manifest:hash, commit_root?:hash, state_root?:hash, excluded?:[text], signer?:text, recovered?:bool, state:id, job:id, job_state:id")
        { through: Option<u64>, purpose: String }
    SnapshotVerify("snapshot.verify", "bc_snapshot_verify", "Verify completeness", "M", "J",
        "snapshot:ref/file, depth:hashes/semantic", "integrity:id, through:n, state_root:hash, missing:[text], diff:[ref], withdrawal_check?:object, state:id, job:id, job_state:id")
        { snapshot: Value, depth: String }
    LakeSync("lake.sync", "bc_lake_sync", "Copy incremental objects", "M", "J*",
        "snapshot:ref, dest:dest, parent?:ref", "manifest:hash, verified:bool, losses:[text], copied:n, reused:n, status?:id, state:id, job:id, job_state:id")
        { snapshot: Value, dest: String, parent: Option<Value> }
    LakeCompact("lake.compact", "bc_lake_compact", "Repack closed data", "M", "J*",
        "snapshot:ref, partitions:[id]", "replacement:id, equivalence:hash, manifest:hash, retained:id, state:id, job:id, job_state:id")
        { snapshot: Value, partitions: Vec<String> }
    BackupCreate("backup.create", "bc_backup_create", "Produce recovery set", "M", "J*",
        "snapshot:ref, dest:dest", "manifest:hash, verified:bool, losses:[text], copied:n, reused:n, status?:id, backup:id, binding:id, independent_media_verified:bool, state:id, job:id, job_state:id")
        { snapshot: Value, dest: String }
    BackupRestore("backup.restore", "bc_backup_restore", "Rebuild on clean target", "M", "J*",
        "backup:file, dest:dest, binding:alias", "project:id, revision:id, parent:id, case:text, missing:[text], blocked:[text], report:object, status?:id, state:id, job:id, job_state:id")
        { backup: Value, dest: String, binding: String }
    RightsRecord("rights.record", "bc_rights_record", "Register or withdraw use", "O", "P",
        "target:ref, grant:governance, reason:text", "revision:id, affected:[ref], held:bool, transfer_blocked:bool")
        { target: Value, grant: Value, reason: String }
    RetentionApply("retention.apply", "bc_retention_apply", "Apply lifecycle policy", "O+", "J*",
        "scope:[ref], policy:ref, mode:quarantine/purge, basis:ref", "removed:n, pending:[ref], exceptions:[text], status:id, state:id, job:id, job_state:id")
        { scope: Vec<Value>, policy: Value, mode: String, basis: Value }
    ComponentInspect("component.inspect", "bc_component_inspect", "Read metadata", "R", "Q",
        "source:file/ref", "manifest:object, digest:hash, trust:text, needs:[text], availability:bool, isolation:text, lesson?:object")
        { source: Value }
    ComponentVerify("component.verify", "bc_component_verify", "Check pins and authority", "C", "Q",
        "component:ref, target:id", "origin:id, integrity:id, compatibility:id, findings:[ref], permission:id, availability:bool, revocation:text, manifest_hash:hash, policy:text")
        { component: Value, target: String }
    ComponentResolve("component.resolve", "bc_component_resolve", "Select exact graph", "C", "Q",
        "draft:draft, available:[ref]", "lock:hash, conflicts:[ref], changes:[object], permissions:[object], limits:object, rollback:text, inline:[binding]")
        { draft: Value, available: Vec<Value> }
    ComponentAdd("component.add", "bc_component_add", "Attach a component", "C", "P",
        "component:ref, slot:id, lock:ref", "revision:id, slot:id, lock:hash, migration:id, state:id")
        { component: Value, slot: String, lock: Value }
    ComponentPin("component.pin", "bc_component_pin", "Freeze one version", "C", "P",
        "slot:id, version:text, digest:hash, lock:ref", "revision:id, lock:hash")
        { slot: String, version: String, digest: String, lock: Value }
    ComponentUpgrade("component.upgrade", "bc_component_upgrade", "Move one binding", "C", "J*",
        "slot:id, replacement:ref, lock:ref, snapshot:ref", "revision:id, slot:id, lock:hash, migration:id, state:id, job:id, job_state:id")
        { slot: String, replacement: Value, lock: Value, snapshot: Value }
    ComponentDisable("component.disable", "bc_component_disable", "Suspend a binding", "C", "P",
        "slot:id, reason:text", "revision:id, retained:[id], blocked:[id]")
        { slot: String, reason: String }
    ComponentRemove("component.remove", "bc_component_remove", "Detach a binding", "C", "P",
        "slot:id, snapshot:ref", "revision:id, retained:[id], blocked:[id]")
        { slot: String, snapshot: Value }
    ComponentRollback("component.rollback", "bc_component_rollback", "Return to prior lock", "C", "J*",
        "slot:id, prior:ref, snapshot:ref", "revision:id, slot:id, lock:hash, migration:id, state:id, job:id, job_state:id")
        { slot: String, prior: Value, snapshot: Value }
    ComponentTest("component.test", "bc_component_test", "Run public conformance", "C+T", "J",
        "component:ref, suite:ref, target:id", "report:id, failures:[object], signature:object, passed?:n, status?:id, state:id, job:id, job_state:id")
        { component: Value, suite: Value, target: String }
    LegacyInspect("legacy.inspect", "bc_legacy_inspect", "Recognise old material", "R", "Q",
        "source:file", "dialect:text, edition:text, losses:[text], files:[object], original:hash, origin:id, rights:text, can_import:bool")
        { source: Value }
    LegacyImport("legacy.import", "bc_legacy_import", "Convert in fresh copy", "E", "J*",
        "source:file, dest:dest, mapping?:ref", "revision:ref, original:hash, losses:[text], digest:hash, state:id, job:id, job_state:id")
        { source: Value, dest: String, mapping: Option<Value> }
    LegacyExport("legacy.export", "bc_legacy_export", "Write supported dialect", "E", "J*",
        "revision:ref, dialect:text, dest:dest", "package:id, manifest:object, losses:[text], case_hash?:hash, state:id, job:id, job_state:id")
        { revision: Value, dialect: String, dest: String }
    LegacyJob("legacy.job", "bc_legacy_job", "Run known intent", "E+T", "J*",
        "job_file:file, selected:ref, dest:dest", "run:object, status:id, unsupported:[ref], job_digest:hash, engine:id, browser:id, external_actions:n, state:id, job:id, job_state:id")
        { job_file: Value, selected: Value, dest: String }
    TaskResolve("task.resolve", "bc_task_resolve", "Find useful step", "D", "Q",
        "task:id/text, mode?:id, depth?:id, budget:id, resources?:ref, goal?:text, cutoff?:time, expires?:time", "choices:[text], context?:ref, execution?:bool, reason?:text, mode?:text, question?:text, status?:text, fallback?:text, freshness?:text, action?:text, product?:?text, lookup?:bool, free_only?:bool")
        { task: String, mode: Option<String>, depth: Option<String>, budget: String, resources: Option<Value> }
    TaskExport("task.export", "bc_task_export", "Preserve choices", "E", "P",
        "context:ref, dest:dest, resources?:ref", "projection:object, sidecar:object, manifest:object, losses:[text]")
        { context: Value, dest: String }
    TutorOpen("tutor.open", "bc_tutor_open", "Begin or rejoin", "T", "A",
        "context:ref, case:ref, mode:id, edition:text, revision:ref", "session:id, step:id, mode:id, allowed:[text], question:text, problem:object")
        { context: Value, case: Value, mode: String, edition: String, revision: Value }
    TutorStep("tutor.step", "bc_tutor_step", "Attempt or reveal", "T", "A",
        "session:id, step:ref, action:id, answer?:text", "session:id, step:id, mode:id, allowed:[text], question:text, problem:object, feedback:text-or-object")
        { session: String, step: Value, action: String, answer: Option<String> }
    RuleMap("rule.map", "bc_rule_map", "Preview structured terms", "T", "A",
        "terms:ref, choices:ref, evidence:[ref]", "mapping:id, digest:hash, preview:object, blockers:[text]")
        { terms: Value, choices: Value, evidence: Vec<Value> }
    ExerciseCheck("exercise.check", "bc_exercise_check", "Check an exercise", "T", "J",
        "exercise:ref, inputs:hash, result?:file, subset?:[id]", "report:ref, counts:ref, state:id, job:id, job_state:id")
        { exercise: Value, inputs: String, result: Option<Value>, subset: Option<Vec<String>> }
    CaseAdd("case.add", "bc_case_add", "Create own test", "E", "A",
        "case:case, origin?:ref, collection?:ref", "case:id, id:text, lineage:id, base_hash:hash")
        { case: Value, origin: Option<Value>, collection: Option<Value> }
    CaseEdit("case.edit", "bc_case_edit", "Edit a copy", "E", "P",
        "case:ref, change:change", "case:id, revision:id, diff:object, base_hash:hash, previous:id")
        { case: Value, change: Value }
    CaseTest("case.test", "bc_case_test", "Check expected result", "T", "J",
        "case:ref, actual:ref, expected:ref", "report:object, verified:bool, independent:bool, state:id, job:id, job_state:id")
        { case: Value, actual: Value, expected: Value }
    ReplayRun("replay.run", "bc_replay_run", "Evaluate a frozen input", "T", "J",
        "source:ref, boundary:boundary, lock:ref, adopt?:bool", "run:id, decisions:[object], gaps:[ref], profile?:text, saved?:object, shared?:[id], current?:object, state:id, job:id, job_state:id")
        { source: Value, boundary: Value, lock: Value, adopt: Option<bool> }
    ReplayCompare("replay.compare", "bc_replay_compare", "Find earliest difference", "T", "J",
        "before:ref, after:ref", "first:?object, changes:[object], gaps:[ref], before?:object, after?:object, evidence_delta?:bool, mode?:text, first_effect?:?object, state:id, job:id, job_state:id")
        { before: Value, after: Value }
    CollectionCompare("collection.compare", "bc_collection_compare", "Track regressions", "T", "J",
        "suite:ref, expected:ref, actual:submission/ref, coverage:full/submitted, prior?:ref, operation?:object", "report:object, summary?:object, attempt:id, retest:id, history:id, legacy_status:n, status?:id, collection?:text, state:id, job:id, job_state:id")
        { suite: Value, expected: Value, actual: Value, coverage: String, prior: Option<Value> }
    OutcomeRecord("outcome.record", "bc_outcome_record", "Record independent label", "V", "A",
        "label:outcome", "outcome:ref, affected:[ref]")
        { label: Value }
    CorrectionRecord("correction.record", "bc_correction_record", "Propose correction", "E", "A",
        "change:correction", "correction:ref, review:ref")
        { change: Value }
    OverrideRecord("override.record", "bc_override_record", "Explain human intervention", "V", "A",
        "override:override", "intervention:ref, review:ref")
        { r#override: Value }
    ReviewList("review.list", "bc_review_list", "Find waiting work", "R", "Q",
        "status?:id, risk?:id, kind?:id, target?:id, owner?:id, age_ms?:n, correlation?:id", "items:[object], overdue:n, oldest_ms:?n")
        { status: Option<String>, risk: Option<String>, kind: Option<String>, target: Option<String>, owner: Option<String>, age_ms: Option<u64>, correlation: Option<String> }
    ReviewRecord("review.record", "bc_review_record", "Adjudicate or append test", "V", "A",
        "target:ref, kind:id, disposition:id, basis:[ref], scope:ref", "revision:ref, tasks:[text], independent?:bool, comparisons?:text")
        { target: Value, kind: String, disposition: String, basis: Vec<Value>, scope: Value }
    EvaluationRun("evaluation.run", "bc_evaluation_run", "Register, score or inspect", "T", "J",
        "phase:id, study:study/ref, predictions?:ref, labels?:ref", "study:id, planned?:n, excluded?:[object], seal?:object, next?:text, prediction_seal?:object, report?:id, summary?:object, policy?:object, stale?:bool, review?:?id, transition?:?id, binding?:?object, state:id, job:id, job_state:id")
        { phase: String, study: Value, predictions: Option<Value>, labels: Option<Value> }
    ShadowStart("shadow.start", "bc_shadow_start", "Compare silently", "T", "P",
        "study:ref, baseline:ref, candidate:ref, from:seq, window:ref, limits:ref", "shadow:id, watermark:n, authority?:text")
        { study: Value, baseline: Value, candidate: Value, from: u64, window: Value, limits: Value }
    ShadowStop("shadow.stop", "bc_shadow_stop", "Seal shadow results", "K", "J",
        "shadow:id, reason:text", "report:id, watermark:n, pairs:n, incomplete:n, study?:id, summary?:object, seal?:object, status?:id, state:id, job:id, job_state:id")
        { shadow: String, reason: String }
    CandidatePromote("candidate.promote", "bc_candidate_promote", "Approve pilot or full stage", "O+", "P",
        "slot:id, current:ref, next:ref, stage:id, report:ref, scope:ref, reason:text", "binding:ref, effective:seq, transition:id")
        { slot: String, current: Value, next: Value, stage: String, report: Value, scope: Value, reason: String }
    CandidateRevert("candidate.revert", "bc_candidate_revert", "Restore authorised baseline", "O+", "P",
        "slot:id, current:ref, prior:ref, report:ref, scope:ref, reason:text", "binding:ref, effective:seq, transition:id")
        { slot: String, current: Value, prior: Value, report: Value, scope: Value, reason: String }
    TelemetryPreview("telemetry.preview", "bc_telemetry_preview", "Inspect optional counters", "O", "Q",
        "window:ref, purpose:id", "fields:[object], suppressed:n, digest:hash, purpose:id, retention_days:n, remaining_ms:n, network:bool, warning:text")
        { window: Value, purpose: String }
    TelemetryExport("telemetry.export", "bc_telemetry_export", "Save approved summary", "O", "P",
        "digest:hash, dest:dest", "file:file, digest:hash")
        { digest: String, dest: String }
    TelemetryDelete("telemetry.delete", "bc_telemetry_delete", "Clear optional records", "O", "P",
        "window:ref, copies:[ref]", "deleted:n, remaining:[text], audit:text")
        { window: Value, copies: Vec<Value> }
    AuthorKit("author.kit", "bc_author_kit", "Export public author materials", "E", "J*",
        "edition:text, dest:dest", "catalog:ref, fixtures:ref, digest:hash, directory:id, state:id, job:id, job_state:id")
        { edition: String, dest: String }
    AuthorSign("author.sign", "bc_author_sign", "Attest a reviewed local artifact", "O", "P",
        "manifest:ref, audit:ref, signing_alias:alias, purpose:id", "attestation:id, inline:[binding]")
        { manifest: Value, audit: Value, signing_alias: String, purpose: String }
    AuditRun("audit.run", "bc_audit_run", "Check Rust closure", "C", "J*",
        "sources:file, profiles:[ref], phase:id", "inventory:id, violations:[text], gate:id, schema:text, source_hash:hash, profiles:[ref], phase:id, target:text, files:n, evidence:[object], status?:id, state:id, job:id, job_state:id")
        { sources: Value, profiles: Vec<Value>, phase: String }
    ReleaseVerify("release.verify", "bc_release_verify", "Check release identity", "D", "Q",
        "source:file, root:ref, target:text", "trust:id, inventory:hash, status:id, target:text, signature:hash")
        { source: Value, root: Value, target: String }
    ReleaseStage("release.stage", "bc_release_stage", "Prepare cleared delivery", "O", "J*",
        "inventory:ref, audit:ref, target:text, dest:dest", "bundle:id, digest:hash, findings:[ref], attestation:id, tier:id, state:id, job:id, job_state:id")
        { inventory: Value, audit: Value, target: String, dest: String }
    ReleaseInstall("release.install", "bc_release_install", "Select verified local build", "O", "J*",
        "bundle:file, dest:dest, prior?:ref, restore_point?:ref", "installation:id, digest:hash, tier:id, previous?:ref, state:id, job:id, job_state:id")
        { bundle: Value, dest: String, prior: Option<Value>, restore_point: Option<Value> }
    // API 1 additions. Append only: the 98 operations above are the frozen baseline and
    // tests/baseline_api1.rs fails if one is removed, reordered or changed. Add new operations
    // under the heading for their area, so that independent additions do not collide.
    // -- agent journey: add below this line --
    //
    //
    // -- teams and runtime: add below this line --
    TeamPlan("team.plan", "bc_team_plan", "Compile bot team", "R", "Q",
        "revision?:ref, draft?:draft, mode?:once/replay/what_if/observe/watch/shadow, cutoff?:time",
        "plan:object, issues:[object], revision:?id, team_digest:hash, catalogue?:[object], starter?:object, next?:[action]")
        { revision: Option<Value>, draft: Option<Value>, mode: Option<String>, cutoff: Option<String> }
    TeamRun("team.run", "bc_team_run", "Run bot team", "W", "J",
        "mode?:once/replay/what_if/observe/watch/shadow, cutoff?:time, inputs?:[object], overrides?:object, of?:id, resume?:id, plan?:hash, revision?:ref, draft?:draft, stop_after?:n",
        "run:id, status:id, mode:id, cutoff:?time, revision:?id, hypothetical:bool, outputs:object, missing:[object], retry_scope:[id], plan_digest:hash, outputs_digest:hash, receipts:n, effects:[ref], checkpoint:object, later:[object], next:[action], reproduced?:bool, differences?:[object], outputs_same?:bool, state:id, job:id, job_state:id")
        { mode: Option<String>, cutoff: Option<String>, inputs: Option<Vec<Value>>, overrides: Option<Value>, of: Option<String>, resume: Option<String>, plan: Option<String>, revision: Option<Value>, draft: Option<Value>, stop_after: Option<u64> }
    TeamInspect("team.inspect", "bc_team_inspect", "Read team runs and receipts", "R", "Q",
        "run?:id, node?:id, part?:run/receipts/plan/effects/inputs/later/pending",
        "project?:id, revision?:id, runs?:[object], input_count?:n, effect_count?:n, run?:object, receipts?:[object], plan?:object, effects?:[object], inputs?:object, later?:[object], next?:[action]")
        { run: Option<String>, node: Option<String>, part: Option<String> }
    TeamCompare("team.compare", "bc_team_compare", "Compare two team runs", "T", "J",
        "control:id, candidate:id",
        "control:id, candidate:id, first:?object, changes:[object], nodes:[object], same:[id], explained:[object], run_causes:[object], status:object, denominators:object, state:id, job:id, job_state:id")
        { control: String, candidate: String }
    TeamRollback("team.rollback", "bc_team_rollback", "Roll back part of a team", "E", "P",
        "scope:node/recipe/project, target?:id, prior:ref, reason:text",
        "revision:id, effective_seq:seq, changes:[object]")
        { scope: String, target: Option<String>, prior: Value, reason: String }
    TeamFork("team.fork", "bc_team_fork", "Fork a team at a run", "E", "P",
        "run:id, dest:dest",
        "project:id, revision:id, parent:id, run:id, inputs:n")
        { run: String, dest: String }
    //
    // -- data and lake: add below this line --
    LakeAppend("lake.append", "bc_lake_append", "Append one evidence record revision", "V", "A",
        "record?:object, adapter?:text, context?:object", "disposition?:appended/duplicate/conflict, ref?:text, digest?:hash, seq?:n, review?:[id], reason?:id, quarantine?:hash, appended?:n, duplicates?:n, conflicts?:n, adapter?:text")
        { record: Option<Value>, adapter: Option<String>, context: Option<Value> }
    LakeQuery("lake.query", "bc_lake_query", "Ask what was known, used or changed", "R", "Q",
        "kind:as_of/known_at/deadline/children/used_by/affected/why/previous/vintages/select/index, lineage?:id, actor?:id, purpose?:id, cutoff?:time, through_seq?:seq, id?:id, rev?:n, ref?:text, at?:time, limit?:n, next?:text, component?:id, outcome?:id, error?:id, release?:id, correlation?:id, run?:id, family?:id, subject?:text, body_schema?:text",
        "kind:id, schema:text, records?:[object], record?:object, excluded?:object, omitted?:[object], vintages?:[object], revisions?:[object], changes?:[object], start?:[text], by_family?:object, releases?:[id], components?:[id], invalidations?:[text], superseded_basis?:[text], ref?:text, deadline?:object, event?:time, cutoff?:time, at?:time, counts?:bool, later_revisions?:[text], index_digest?:hash, record_count?:n, id_count?:n, quarantined?:n, withdrawal_records?:n, invalidation_records?:n, actor?:id, purpose?:id, through_seq?:seq, id?:id, relation?:revision/superseded, supersedes?:text, superseded_by?:[text], total?:n, truncated?:bool, next?:text")
        { kind: String, lineage: Option<String>, actor: Option<String>, purpose: Option<String>, cutoff: Option<String>, through_seq: Option<u64>, id: Option<String>, rev: Option<u64>, r#ref: Option<String>, at: Option<String>, limit: Option<u64>, next: Option<String>, component: Option<String>, outcome: Option<String>, error: Option<String>, release: Option<String>, correlation: Option<String>, run: Option<String>, family: Option<String>, subject: Option<String>, body_schema: Option<String> }
    LakeWithdraw("lake.withdraw", "bc_lake_withdraw", "Stop a use of one record", "O", "P",
        "target:id, purposes:[id], reason:text", "withdrawal:text, target:id, purposes:[id], invalidated:[text], retracted_projections:[text], remaining_copies:[object], first_seq:n, next_snapshot_omits:bool, limits:[text]")
        { target: String, purposes: Vec<String>, reason: String }
    //
    // -- learning: add below this line --
    ForecastRun("forecast.run", "bc_forecast_run", "Register, seal, score, stress or export a forecast study", "T", "A",
        "phase:id, study:study/ref, arm?:id, forecasts?:object, at?:time, version?:id, inputs?:[object], effects?:[object], cutoff?:time, scenarios?:[object]", "study:id, digest?:hash, planned?:n, excluded?:[object], development?:[id], next?:text, seal?:object, report?:id, summary?:object, cutoff?:time, scenarios?:[object], survives?:object, base?:object, export?:object")
        { phase: String, study: Value, arm: Option<String>, forecasts: Option<Value>, at: Option<String>, version: Option<String>, inputs: Option<Vec<Value>>, effects: Option<Vec<Value>>, cutoff: Option<String>, scenarios: Option<Vec<Value>> }
    ForecastLabel("forecast.label", "bc_forecast_label", "Record an independent outcome vintage", "V", "A",
        "label:object", "label:id, vintage:n, affected:[object]")
        { label: Value }
    ForecastPromote("forecast.promote", "bc_forecast_promote", "Propose an approved successor team revision", "O+", "P",
        "study:id, report:id, stage:id, scope:object, reason:text, team?:object", "successor:id, stage:id, state:id, change:[object], team:?object, monitor:object")
        { study: String, report: String, stage: String, scope: Value, reason: String, team: Option<Value> }
    ForecastRevert("forecast.revert", "bc_forecast_revert", "Propose the successor that restores the prior binding", "O+", "P",
        "successor:id, reason:text", "successor:id, reverts:id, state:id, change:[object], team:?object, affected:[object]")
        { successor: String, reason: String }
    MissClassify("miss.classify", "bc_miss_classify", "Classify a scored miss", "V", "A",
        "miss:object", "miss:id, review:id, route:id, previous:?id")
        { miss: Value }
    LessonPropose("lesson.propose", "bc_lesson_propose", "Propose a private lesson", "E", "A",
        "lesson:object", "lesson:id, version:n, review:id, previous:?id, fixture?:id")
        { lesson: Value }
    LessonApply("lesson.apply", "bc_lesson_apply", "Inject reviewed lessons for one context", "T", "A",
        "context:object", "applied:[object], refused:[object], use:id")
        { context: Value }
    LessonRoute("lesson.route", "bc_lesson_route", "Export surface updates for a reviewed lesson", "E", "A",
        "lesson:id, surfaces:[object]", "updates:[object], records:[id]")
        { lesson: String, surfaces: Vec<Value> }
    LessonRevert("lesson.revert", "bc_lesson_revert", "Roll back a lesson and list affected surfaces", "O", "P",
        "lesson:id, reason:text", "lesson:id, restored:?id, affected:[object], case:id")
        { lesson: String, reason: String }
    TeachingRun("teaching.run", "bc_teaching_run", "Diagnose, reproduce, transfer-test, regress or export an explanation", "T", "A",
        "phase:id, subject?:id, explanation?:object, learner?:object, items?:[object], lesson?:id", "phase:id, result:object, record:id")
        { phase: String, subject: Option<String>, explanation: Option<Value>, learner: Option<Value>, items: Option<Vec<Value>>, lesson: Option<String> }
    //
    // -- author tooling: add below this line --
    PackageInspect("package.inspect", "bc_package_inspect", "Read a package and its four answers", "R", "Q",
        "source:file, expect?:hash", "manifest:object, digest:hash, download:hash, answers:object, findings:[object], isolation:text")
        { source: Value, expect: Option<String> }
    PackageTest("package.test", "bc_package_test", "Qualify exact bytes on this host", "C+T", "J",
        "source:file, target:id, expect?:hash", "report:hash, claim:hash, status:id, passed:n, failures:[object], row:object, state:id, job:id, job_state:id")
        { source: Value, target: String }
    PackagePreview("package.preview", "bc_package_preview", "Preview binding changes", "C", "Q",
        "changes:[object]", "lock:hash, base:?hash, diff:[object], findings:[object], ok:bool, undo:object")
        { changes: Vec<Value> }
    PackageApply("package.apply", "bc_package_apply", "Commit binding changes", "C", "P",
        "changes:[object], lock:hash", "revision:id, lock:hash, bindings:[id]")
        { changes: Vec<Value>, lock: String }
    PackageList("package.list", "bc_package_list", "See bindings, lock and matrix", "R", "Q",
        "view?:id", "bindings:object, lock:?hash, lock_document:object, matrix:object, stale:[object]")
        { view: Option<String> }
    PackageInvoke("package.invoke", "bc_package_invoke", "Run one bound capability", "C", "Q",
        "binding:id, capability:id, call:object", "result:object, receipt:object")
        { binding: String, capability: String, call: Value }
    //
    //
}

pub fn lookup(op: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.op == op)
}
pub fn by_path(path: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.path == path)
}
pub fn by_tool(tool: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.tool == tool)
}
fn fields(desc: &str) -> impl Iterator<Item = (&str, bool, &str)> {
    desc.split(", ").map(|pair| {
        let (k, t) = pair.split_once(':').expect("compiled contract");
        (k.trim_end_matches('?'), !k.ends_with('?'), t)
    })
}
fn uint(v: &Value) -> Option<u64> {
    if let Some(n) = v.as_u64() {
        return (n <= MAX_INTEGER).then_some(n);
    }
    let s = v.as_str()?;
    let n = s.parse::<u64>().ok()?;
    (n > MAX_INTEGER && n.to_string() == s).then_some(n)
}

fn kind_ok(kind: &str, v: &Value) -> bool {
    if let Some(list) = kind.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return v
            .as_array()
            .is_some_and(|a| a.len() <= 500 && a.iter().all(|item| kind_ok(list, item)));
    }
    let id = v.as_str().is_some_and(valid_id);
    match kind {
        "id" | "alias" | "dest" | "alias/ref" => id,
        "cursor" => v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 4096),
        "ref" | "file" | "file/ref" | "ref/file" | "draft" | "draft/ref" | "observation/file"
        | "study/ref" | "submission/ref" => id || v.is_object(),
        "n" | "rev" => uint(v).is_some(),
        "seq" => uint(v).is_some_and(|n| n != 0),
        "bool" => v.is_boolean(),
        "text" | "id/text" => v.as_str().is_some_and(|s| s.len() <= 4096),
        "hash" => v.as_str().is_some_and(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }),
        "time" => v.as_str().is_some_and(valid_time),
        "change" => {
            v.is_object()
                || v.as_array().is_some_and(|a| {
                    !a.is_empty() && a.len() <= 100 && a.iter().all(Value::is_object)
                })
        }
        _ if kind.contains('/') => v.as_str().is_some_and(|s| kind.split('/').any(|k| k == s)),
        _ => v.is_object(),
    }
}
fn check_fields(desc: &str, v: &Value) -> Result<(), String> {
    let args = v.as_object().ok_or("MALFORMED")?;
    for (name, required, kind) in fields(desc) {
        match args.get(name) {
            None if required => return Err("MISSING_FIELD".into()),
            Some(arg) if !kind_ok(kind, arg) => return Err("INVALID_FIELD".into()),
            _ => {}
        }
    }
    if args.keys().any(|k| !fields(desc).any(|(f, _, _)| f == k)) {
        return Err("UNKNOWN_FIELD".into());
    }
    Ok(())
}
pub fn validate(op: &str, args: &Value) -> Result<(), String> {
    let entry = lookup(op).ok_or("UNKNOWN_OPERATION")?;
    check_fields(entry.args, args)?;
    match op {
        "system.describe" if args["api"] != 1 => Err("UNSUPPORTED_VERSION".into()),
        "system.describe" if lookup(args["operation"].as_str().unwrap_or_default()).is_none() => {
            Err("UNKNOWN_OPERATION".into())
        }
        "trace.get" if args.get("trace_id").is_none() && args.get("correlation").is_none() => {
            Err("MISSING_FIELD".into())
        }
        "event.follow" if uint(&args["wait_ms"]).is_some_and(|v| v > 20000) => {
            Err("INVALID_RANGE".into())
        }
        "project.export" if uint(&args["batch_size"]).is_some_and(|v| !(1..=256).contains(&v)) => {
            Err("INVALID_RANGE".into())
        }
        "plan.create" => {
            let target = lookup(args["operation"].as_str().unwrap_or_default())
                .ok_or("UNKNOWN_OPERATION")?;
            if !target.planned() {
                return Err("NOT_PLANNABLE".into());
            }
            validate(target.op, &args["proposed"])
        }
        _ => Ok(()),
    }
}
const HEADER: &str = "api:n, op:id, request_id:id, args:args, grant?:id, project?:id, expected_rev?:rev, key?:id, plan?:id, approval?:id, correlation?:id, caused_by?:id, deadline?:time, review?:bool, page?:page, inline?:[ref]";
pub fn envelope(op: &str, v: &Value) -> Result<(), String> {
    let entry = lookup(op).ok_or("UNKNOWN_OPERATION")?;
    if !crate::strict::depth_ok(v, 32) {
        return Err("DEPTH".into());
    }
    check_fields(HEADER, v)?;
    if v["api"] != 1 {
        return Err("UNSUPPORTED_VERSION".into());
    }
    if v["op"] != op {
        return Err("SELECTOR_MISMATCH".into());
    }
    // A check is a narrower request even when the actor owns the workspace.
    // It cannot create a plan, start a job, or invoke a native extension.
    if v["review"] == true && (entry.durable() || op == "package.invoke") {
        return Err("FORBIDDEN".into());
    }
    if entry.durable() && v.get("key").is_none() {
        return Err("KEY_REQUIRED".into());
    }
    if entry.planned() && v.get("plan").is_none() {
        return Err("PLAN_REQUIRED".into());
    }
    if let Some(p) = v.get("page") {
        if !crate::paging::supports(op) {
            return Err("INVALID_FIELD".into());
        }
        check_fields("limit:n, cursor?:cursor", p)?;
        if !uint(&p["limit"]).is_some_and(|n| (1..=500).contains(&n)) {
            return Err("INVALID_RANGE".into());
        }
    }
    if let Some(bindings) = v.get("inline").and_then(Value::as_array) {
        for binding in bindings {
            check_fields("ref:id, schema:text, digest:hash, value:record", binding)?
        }
    }
    validate(op, &v["args"])
}
fn shape(kind: &str) -> Value {
    if let Some(member) = kind.strip_prefix('?') {
        return json!({"anyOf":[shape(member),{"type":"null"}]});
    }
    if let Some(member) = kind.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return json!({"type":"array","items":shape(member),"maxItems":500});
    }
    match kind {
        "id" | "alias" | "dest" | "alias/ref" => {
            json!({"type":"string","pattern":ID_PATTERN,"maxLength":96})
        }
        "ref" | "file" | "file/ref" | "ref/file" | "draft" | "draft/ref" | "observation/file"
        | "study/ref" | "submission/ref" => json!({"anyOf":[shape("id"),{"type":"object"}]}),
        "n" | "rev" | "seq" => {
            json!({"anyOf":[{"type":"integer","minimum":if kind=="seq"{1}else{0},"maximum":MAX_INTEGER},{"type":"string","pattern":"^[1-9][0-9]{15,19}$","description":"Canonical u64 above JSON safe range"}]})
        }
        "bool" => json!({"type":"boolean"}),
        "text" | "id/text" => json!({"type":"string","maxLength":4096}),
        "cursor" => json!({"type":"string","minLength":1,"maxLength":4096}),
        "text-or-object" => json!({"anyOf":[shape("text"),shape("object")]}),
        "evidence-ids" => {
            json!({"type":"array","items":shape("text"),"description":"Embedded references for one immutable decision. Subject to the full reply byte limit."})
        }
        "action" => object_schema(
            "op:id, args?:object, plan?:id, scope?:text, replace?:object, project?:id, expected_rev?:rev, substitute?:[object], review?:bool, deadline?:time",
        ),
        "binding" => object_schema("ref:id, schema:text, digest:hash, value:object"),
        "write" => object_schema("op:id, ref:id, seq:seq"),
        "effect" => object_schema(
            "key:hash, state:id, decision:id, sink:id, payload_digest:hash, writer_generation:n, seq:seq, ack_seq?:seq, acknowledged_at?:time, proof?:ref",
        ),
        "work" => object_schema(
            "project:id, generation:n, mode:?id, observed_at:time, source_freshness:id, source_backlog:?n, backlog_scope:text, undecided:n, queued:n, unknown:n, held:n, hold_count:n, hold_reasons:[text], pending_effects:n, delivery:id, next:id, next_args:object, undecided_refs:[ref], queued_refs:[hash], unknown_refs:[hash], held_refs:[hash], omitted_refs:n, finite_complete:bool",
        ),
        "pending" => json!({"type":"object","additionalProperties":shape("n")}),
        "entries" => json!({"type":"object","additionalProperties":shape("object")}),
        "receipts" => {
            json!({"type":"object","additionalProperties":object_schema("hash:text, receipt:object, seq?:seq")})
        }
        "actual" => json!({}),
        "hash" => json!({"type":"string","pattern":"^[0-9a-f]{64}$"}),
        "time" => json!({"type":"string","pattern":DATE_PATTERN,"format":"date-time"}),
        "change" => {
            json!({"anyOf":[{"type":"object"},{"type":"array","items":{"type":"object"},"minItems":1,"maxItems":100}]})
        }
        "page" => {
            let mut page = object_schema("limit:n, cursor?:cursor");
            page["properties"]["limit"] = json!({"type":"integer","minimum":1,"maximum":500});
            page
        }
        _ if kind.contains('/') => json!({"enum":kind.split('/').collect::<Vec<_>>()}),
        _ => json!({"type":"object","title":kind}),
    }
}
fn object_schema(desc: &str) -> Value {
    let mut req = vec![];
    let mut props = Map::new();
    for (name, required, kind) in fields(desc) {
        if required {
            req.push(name);
        }
        props.insert(name.to_owned(), shape(kind));
    }
    json!({"type":"object","additionalProperties":false,"required":req,"properties":props})
}
pub fn request_schema(e: &Entry) -> Value {
    let mut v = object_schema(HEADER);
    v["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    v["properties"]["op"] = json!({"const":e.op});
    v["properties"]["api"] = json!({"const":1});
    v["properties"]["args"] = object_schema(e.args);
    if !crate::paging::supports(e.op) {
        v["properties"].as_object_mut().unwrap().remove("page");
    }
    if e.op == "project.export" {
        v["properties"]["args"]["properties"]["batch_size"] =
            json!({"type":"integer","minimum":1,"maximum":256});
    }
    if e.durable() {
        v["required"].as_array_mut().unwrap().push(json!("key"))
    }
    if e.planned() {
        v["required"].as_array_mut().unwrap().push(json!("plan"))
    }
    v
}
fn sample(kind: &str) -> Value {
    match kind {
        "n" | "seq" | "rev" => json!(1),
        "bool" => json!(true),
        "hash" => json!("0".repeat(64)),
        "time" => json!("2026-01-01T00:00:00.000000Z"),
        "args" | "case" | "correction" | "override" | "governance" | "outcome" | "change"
        | "study/ref" | "object" => json!({}),
        "draft" | "draft/ref" => json!({"template":"two-events/1","free_only":true}),
        "boundary" => json!({"view":"known","minute":6}),
        "id/text" => json!("watch-evidence"),
        _ if kind.starts_with('[') => json!([]),
        "alias/ref" | "ref/file" | "file/ref" | "submission/ref" | "observation/file" => {
            json!("object1")
        }
        _ if kind.contains('/') => json!(kind.split('/').next().unwrap()),
        _ => json!("example"),
    }
}
pub fn example(e: &Entry) -> Value {
    let mut a = Map::new();
    for (name, required, kind) in fields(e.args) {
        if required {
            a.insert(name.to_owned(), sample(kind));
        }
    }
    let mut args = Value::Object(a);
    let watch = matches!(
        e.op,
        "project.validate" | "project.create" | "run.start" | "plan.create" | "input.submit"
    );
    let sample = if watch {
        crate::guides::sample_watch()
    } else {
        Value::Null
    };
    match e.op {
        "system.discover" => args = json!({"goal":"watch-evidence","free_only":true}),
        "system.describe" => args["operation"] = json!("project.validate"),
        "trace.get" => args["correlation"] = json!("watch-1"),
        "plan.create" => {
            args = json!({"operation":"project.create","target":"practice-root","proposed":{"root":"practice-root","draft":sample["draft"]}})
        }
        "task.resolve" => {
            args = json!({"task":"rule","goal":"Watch for changes to both contracts’ closing deadlines","budget":"free","mode":"teach"})
        }
        "access.bootstrap" => args = json!({"root":"practice-root","policy":"practice"}),
        "project.create" => args = json!({"root":"practice-root","draft":sample["draft"]}),
        "project.validate" => args = json!({"draft":sample["draft"]}),
        "input.submit" => args = sample["inputs"][0].clone(),
        "author.kit" => args = json!({"edition":"1.1","dest":"review-clock"}),
        "run.start" => {
            args = json!({"revision":"R1","mode":"continuous","launch":"foreground","clock":"utc","worker_grant":format!("w-{}",sample["project"].as_str().unwrap())})
        }
        "case.edit" => {
            args = json!({"case":"festival","change":[{"kind":"replace","path":"/reports/3/received","base_hash":"use project.open cases.festival.base_hash","value":6}]})
        }
        // data and lake examples
        "lake.append" => {
            args = json!({"record":{"id":"terms-a","family":"sense","body_schema":"ss.terms/1","project":"P",
                "producer":{"kind":"person","name":"owner","version":"1"},"subject":"contract-a/close",
                "times":{"published":{"at":"2026-10-01T12:40:00Z"},"received":{"at":"2026-10-01T13:00:00Z"},"known":{"at":"2026-10-01T13:00:00Z"}},
                "classification":{"/":"fictional"},"policy":"practice-v1",
                "rights":{"ref":"owner","purposes":["practice"],"transfer":true,"train":false,"sell":false},
                "body":{"contract":"a","closes":"2026-10-01T16:00:00Z"}}})
        }
        "lake.query" => {
            args = json!({"kind":"as_of","actor":"owner","purpose":"practice","cutoff":"2026-10-01T14:00:00.000000Z"})
        }
        "lake.withdraw" => {
            args = json!({"target":"terms-a","purposes":["learning"],"reason":"owner withdrew learning use"})
        }
        "practice.deliver" => args = json!({"scenario":"practice","cue":"A","delivery":"report-a"}),
        "practice.advance" => args = json!({"scenario":"practice","minute":1}),
        "replay.run" => {
            args = json!({"source":"festival","boundary":{"minute":6,"view":"known"},"lock":"practice-v1"})
        }
        "replay.compare" => args = json!({"before":"original","after":"selected"}),
        "project.fork" => args = json!({"snapshot":"from-snapshot-create","dest":"copy"}),
        "tutor.open" => {
            args = json!({"context":"local","case":"festival","mode":"teach","edition":"1","revision":"R1"})
        }
        "decision.explain" => args["decision"] = json!("d-6"),
        _ => {}
    }
    let mut v = json!({"api":1,"op":e.op,"args":args,"request_id":"req-1"});
    if !matches!(
        e.op,
        "system.discover"
            | "system.describe"
            | "access.bootstrap"
            | "project.list"
            | "project.validate"
            | "project.create"
            | "plan.create"
            | "access.inspect"
            | "access.change"
            | "access.revoke"
            | "receipt.get"
            | "task.resolve"
            | "project.import"
            | "backup.restore"
    ) && e.profile() == "local"
    {
        v["project"] = if watch {
            sample["project"].clone()
        } else {
            json!("P")
        };
        if e.durable() {
            v["expected_rev"] = json!(1)
        }
    }
    if e.durable() {
        v["key"] = json!("unique-per-intent")
    }
    if e.planned() {
        v["plan"] = json!("from-plan-create")
    }
    v
}
pub fn result_schema(e: &Entry) -> Value {
    let result = object_schema(e.result);
    if e.op == "project.export" {
        return json!({"oneOf":[result,object_schema("job:id, job_state:id, state:id, completed:n, total:n, checkpoint:id")]});
    }
    result
}
pub fn error_schema() -> Value {
    object_schema(
        "code:text, message:text, retry:text, field?:text, actual?:actual, suggested?:n, allowed?:object, path?:text, detail?:object, remedy?:text, next?:action, explanation?:text, free_path?:text",
    )
}
/// The same two disjoint branches are exported by discovery, HTTP and MCP.
pub fn response_schema(e: &Entry) -> Value {
    const HEAD: &str = "api:n, schema:text, op:id, request_id:id, correlation:id, trace_id:id, authority_rev:n, as_of:time, writes:[write], next:[action]";
    let base = |tail: &str| {
        let mut v = object_schema(&format!("{HEAD}, {tail}"));
        for (name, value) in [
            ("api", json!(1)),
            ("schema", json!("bc.response/1")),
            ("op", json!(e.op)),
        ] {
            v["properties"][name] = json!({"const":value});
        }
        v
    };
    let mut success = base("status:ok/accepted/partial, result:object");
    if e.durable() {
        for (name, kind) in [("seq", "seq"), ("result_digest", "hash")] {
            success["properties"][name] = shape(kind);
            success["required"]
                .as_array_mut()
                .unwrap()
                .push(json!(name));
        }
    }
    if crate::paging::supports(e.op) {
        success["properties"]["cursor"] = shape("cursor");
        success["properties"]["high_water"] = shape("n");
    }
    success["properties"]["result"] = result_schema(e);
    let mut fail = base("status:rejected/held, error:object");
    // A held read can return an exact, directly executable request. It
    // preserves page, deadline and authority without widening success actions.
    fail["properties"]["next"]["items"] = json!({"anyOf":[shape("action"),object_schema(HEADER)]});
    fail["properties"]["error"] = error_schema();
    fail["properties"]["writes"] = json!({"const":[]});
    json!({"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","oneOf":[success,fail]})
}
pub fn describe(op: &str) -> Value {
    let Some(e) = lookup(op) else {
        return json!({"error":{"code":"UNKNOWN_OPERATION"}});
    };
    let mut d = json!({"op":op,"variant":e.variant,"api":1,"summary":e.summary,"path":e.path,"tool":e.tool,
        "schema":request_schema(e),"examples":[example(e)],"result":result_schema(e),"error":error_schema(),"response":response_schema(e),
        "scope":e.scope,"retry":e.retry,"profile":e.profile(),"available":e.available(),
        "limits":{"bytes":LIMIT,"depth":32,"page":500,"cost_usd_micros":0,"plan_seconds":600}});
    if crate::paging::supports(op) {
        d["paging"] = crate::paging::description(op)
    } else if op == "decision.explain" {
        d["paging"] = json!({"scope":"args.view","detail":["full","summary","page"],
            "default":"full","page":{"offset":0,"limit":500,"max":5000},
            "order":"visible observations in admission order, including exclusions",
            "response":"minimal.evidence_window. Bind pages to decision_digest, continue at next_offset until null. Narrow limit on RESPONSE_TOO_LARGE. Summary samples up to four distinct qualifying values and four exclusions."});
    }
    if op == "replay.run" {
        d["explanation"] = json!({"source":{"schema":"bc.explanation/1","decision":"d-6","limit":500},"boundary":{"view":"known"},"permissions":["decision.explain","replay.run","job.get","job.resume"],"progress":"First rationale in decisions[0]. job.get returns checkpoint, completed and total (unknown until first resume). Each job.resume advances one page of 1 to 2000 visible IDs. Save result.page before advancing, check decision_digest throughout. job.cancel preserves progress."});
    }
    d["binding"] = crate::guides::binding(op);
    crate::learning::describe(op, &mut d);
    crate::team::api::describe(op, &mut d);
    d
}
pub fn discover() -> Value {
    Value::Array(ENTRIES.iter().map(|e|json!({
        "op":e.op,"api":1,"scope":e.scope,"retry":e.retry,"tool":e.tool,"path":e.path,"profile":e.profile(),
        "available":e.available(), "reason":if e.available(){"requires-grant"}else{"PROFILE_UNAVAILABLE"},
        "summary":e.summary,"args":e.args,"result":e.result,"cost_usd_micros":0,
        "next":[{"op":"system.describe","args":{"operation":e.op,"api":1}}]
    })).collect())
}
pub fn openapi() -> Value {
    let mut paths = Map::new();
    for e in ENTRIES {
        paths.insert(e.path.to_owned(),json!({"post":{
            "operationId":e.op, "summary":e.summary,"x-scope":e.scope,"x-retry":e.retry,
            "x-mcp-tool":e.tool,"x-delegable":e.delegable(),"x-profile":e.profile(),"x-available":e.available(),
            "requestBody":{"required":true,"content":{"application/json":{"schema":request_schema(e),"example":describe(e.op)["examples"][0]}}},
            "responses":{"200":{"description":"Domain response","content":{"application/json":{"schema":response_schema(e)}}},
            "default":{"description":"Rejected, held, accepted or transport failure","content":{"application/json":{"schema":{"oneOf":[response_schema(e),object_schema("transport_error:n")]}}}}}}}));
    }
    json!({"openapi":"3.1.1","info":{"title":"Bot Core","version":"1.0.0"},"paths":paths,
        "components":{"securitySchemes":{"session":{"type":"http","scheme":"bearer"}}},"security":[{"session":[]}]})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_covers_every_binding() {
        // The exact baseline set, order and shapes are held by tests/baseline_api1.rs.
        assert!(ENTRIES.len() >= 98);
        let api = openapi();
        assert_eq!(api["paths"].as_object().unwrap().len(), ENTRIES.len());
        for e in ENTRIES {
            assert_eq!(by_path(e.path).unwrap().op, e.op);
            assert_eq!(by_tool(e.tool).unwrap().op, e.op);
            assert_eq!(e.tool, format!("bc_{}", e.op.replace('.', "_")));
            let mut req = example(e);
            assert_eq!(envelope(e.op, &req), Ok(()), "{} {}", e.op, req);
            assert_eq!(req, parse(&serde_json::to_vec(&req).unwrap()).unwrap());
            assert_eq!(
                api["paths"][e.path]["post"]["requestBody"]["content"]["application/json"]["schema"],
                describe(e.op)["schema"]
            );
            let post = &api["paths"][e.path]["post"];
            assert_eq!(post["x-mcp-tool"], e.tool);
            let published = &post["requestBody"]["content"]["application/json"]["example"];
            assert_eq!(*published, describe(e.op)["examples"][0]);
            assert_eq!(envelope(e.op, published), Ok(()), "{} {}", e.op, published);
            req["args"]["extraneous"] = json!("reject");
            assert!(envelope(e.op, &req).is_err());
        }
    }
    #[test]
    fn strict_decoder() {
        for s in [
            r#"{"x":1,"\u0078":2}"#,
            r#"{"o":[{"x":0,"x":1}]}"#,
            "1.1",
            "1e3",
            "-0",
            "9007199254740992",
            r#""\ud800""#,
            "true false",
        ] {
            assert!(parse(s.as_bytes()).is_err(), "{s}")
        }
        assert!(parse(format!("{}{}", "[".repeat(33), "]".repeat(33)).as_bytes()).is_err());
        assert!(parse(&[0xff]).is_err());
        assert!(parse(&vec![b' '; LIMIT + 1]).is_err());
        assert!(valid_time("2024-02-29T00:00:00.123456Z"));
        assert!(!valid_time("2025-02-29T00:00:00.123456Z"));
        assert!(!valid_time("2024-01-01T00:60:00.123456Z"));
        for s in [".", "..", "./inbox", "-name", "name.", "a b", "a\\b"] {
            assert!(!valid_id(s))
        }
    }
    #[test]
    fn sdk_shape() {
        let req = Operation::SystemDiscover {
            goal: None,
            free_only: Some(true),
        }
        .request(json!({"request_id":"r1"}))
        .unwrap();
        assert_eq!(req["args"], json!({"free_only":true}));
        assert!(envelope("system.describe", &req).is_err());
        assert!(validate("run.start",&json!({"revision":"R1","mode":"once","launch":"x","clock":"utc","worker_grant":"worker"})).is_err());
        assert!(validate("access.inspect", &json!({"subject":null})).is_err());
        assert!(
            validate(
                "plan.create",
                &json!({"operation":"plan.create","target":"a","proposed":{}})
            )
            .is_err()
        );
    }
}
