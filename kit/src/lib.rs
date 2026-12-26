//! Bot Core author kit: write one typed Rust function per capability and let
//! the kit answer the host's protocol-2 frames (`bc.module/2`).
//!
//! The package rules are not re-implemented here. `pkgcore` is the same Rust
//! file the host and the browser build compile (`src/components/pkgcore.rs`),
//! included by path, so the kit checks a package exactly as the host will.
//!
//! ```no_run
//! use bc_kit::{Call, Outcome, Result, Time};
//!
//! fn hour_label(call: &Call) -> Result<Outcome> {
//!     let event = call.input::<bc_kit::Record>("event")?;
//!     let at: Time = event.get("at")?;
//!     let closes: Time = event.get("closes")?;
//!     Ok(if at > closes {
//!         Outcome::ok().output("label", "too-late").because("after-close", "The event came after the close.")
//!     } else {
//!         Outcome::ok().output("label", "counts").because("before-close", "The event came before the close.")
//!     })
//! }
//!
//! fn main() {
//!     bc_kit::serve(&[("hour-label", hour_label)]);
//! }
//! ```
#[path = "../../src/components/pkgcore.rs"]
pub mod pkgcore;

// Core's strict parser, which the exact reader in `exact/` finishes with.
#[allow(dead_code)]
mod exact;
#[path = "../../src/strict.rs"]
#[allow(dead_code)]
pub mod strict;
mod wasm_abi;

/// Strict input and deterministic output for a pure browser capability.
/// The same handler can be called directly by a native module.
pub fn run_bytes(raw: &[u8], run: fn(&Value) -> Value) -> Vec<u8> {
    match strict::parse(raw) {
        Ok(call) => run(&call),
        Err(_) => Outcome::refused()
            .because(
                "bad-call-schema",
                "Use a strict node call with unique keys and whole numbers.",
            )
            .to_result(),
    }
    .to_string()
    .into_bytes()
}
/// The document reader pkgcore uses for every JSON part of a package.
pub(crate) fn pkg_parse(b: &[u8]) -> std::result::Result<Value, String> {
    exact::parse_exact(b, false)
}
/// Read a JSON document exactly as the host will (see [`pkg_parse`]).
pub fn read_document(b: &[u8]) -> std::result::Result<Value, String> {
    pkg_parse(b)
}

pub use serde_json::{self, Value, json};
use std::io::{Read, Write};

/// A failure inside the module. The kit turns it into an `error` frame; the
/// host then answers `MODULE_FAILED` and keeps the module's code and path in
/// its own record. Use [`Outcome::review`] or [`Outcome::incomplete`] for an
/// honest "I cannot say", and a `Fault` only for a real defect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub code: String,
    pub path: String,
    pub detail: String,
}
impl Fault {
    pub fn new(code: &str, path: &str, detail: &str) -> Self {
        Fault {
            code: code.to_owned(),
            path: path.to_owned(),
            detail: detail.to_owned(),
        }
    }
}
impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at {}: {}", self.code, self.path, self.detail)
    }
}
pub type Result<T> = std::result::Result<T, Fault>;

// ---------- typed values ----------

/// A UTC instant as Core writes it, `2026-10-01T16:00:00.000000Z`.
/// Ordered, and convertible to microseconds since 1970 for arithmetic.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(String);
impl Time {
    pub fn parse(s: &str) -> Option<Time> {
        pkgcore::utc(s).then(|| Time(s.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// Microseconds since 1970-01-01T00:00:00Z.
    pub fn micros(&self) -> i64 {
        let n = |a: usize, b: usize| self.0[a..b].parse::<i64>().unwrap_or(0);
        let days = days_from_civil(n(0, 4), n(5, 7), n(8, 10));
        ((days * 24 + n(11, 13)) * 60 + n(14, 16)) * 60_000_000 + n(17, 19) * 1_000_000 + n(20, 26)
    }
    pub fn from_micros(us: i64) -> Time {
        let (days, rem) = (us.div_euclid(86_400_000_000), us.rem_euclid(86_400_000_000));
        let (y, m, d) = civil_from_days(days);
        let (s, frac) = (rem / 1_000_000, rem % 1_000_000);
        Time(format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{frac:06}Z",
            s / 3600,
            s / 60 % 60,
            s % 60
        ))
    }
    pub fn plus_minutes(&self, minutes: i64) -> Time {
        Time::from_micros(self.micros() + minutes * 60_000_000)
    }
    /// Whole minutes from `self` to `later` (negative when `later` is earlier).
    pub fn minutes_until(&self, later: &Time) -> i64 {
        (later.micros() - self.micros()).div_euclid(60_000_000)
    }
}
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        m,
        d,
    )
}

/// Read a typed value from the call. The host has already checked every
/// input against its declared type, so a wrong type here is the author's
/// own mismatch between `package.json` and the Rust code.
pub trait Field: Sized {
    fn read(v: &Value, path: &str) -> Result<Self>;
}
fn mismatch(path: &str, want: &str, got: &Value) -> Fault {
    let kind = match got {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    };
    Fault::new(
        "TYPE_MISMATCH",
        path,
        &format!(
            "Expected {want}, found {kind}. Check that the type in package.json matches the Rust type."
        ),
    )
}
impl Field for Value {
    fn read(v: &Value, _: &str) -> Result<Self> {
        Ok(v.clone())
    }
}
impl Field for bool {
    fn read(v: &Value, path: &str) -> Result<Self> {
        v.as_bool().ok_or_else(|| mismatch(path, "a boolean", v))
    }
}
impl Field for i64 {
    fn read(v: &Value, path: &str) -> Result<Self> {
        v.as_i64().ok_or_else(|| mismatch(path, "an integer", v))
    }
}
impl Field for u64 {
    fn read(v: &Value, path: &str) -> Result<Self> {
        v.as_u64()
            .ok_or_else(|| mismatch(path, "a non-negative integer", v))
    }
}
impl Field for String {
    fn read(v: &Value, path: &str) -> Result<Self> {
        v.as_str()
            .map(str::to_owned)
            .ok_or_else(|| mismatch(path, "a string", v))
    }
}
impl Field for Time {
    fn read(v: &Value, path: &str) -> Result<Self> {
        v.as_str()
            .and_then(Time::parse)
            .ok_or_else(|| mismatch(path, "a UTC time like 2026-10-01T16:00:00.000000Z", v))
    }
}
impl<T: Field> Field for Option<T> {
    fn read(v: &Value, path: &str) -> Result<Self> {
        if v.is_null() {
            Ok(None)
        } else {
            T::read(v, path).map(Some)
        }
    }
}
impl<T: Field> Field for Vec<T> {
    fn read(v: &Value, path: &str) -> Result<Self> {
        let a = v.as_array().ok_or_else(|| mismatch(path, "an array", v))?;
        a.iter()
            .enumerate()
            .map(|(i, x)| T::read(x, &format!("{path}/{i}")))
            .collect()
    }
}
/// An object value with typed field access: `record.get::<Time>("at")`.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    value: Value,
    path: String,
}
impl Record {
    pub fn get<T: Field>(&self, field: &str) -> Result<T> {
        T::read(
            self.value.get(field).unwrap_or(&Value::Null),
            &format!("{}/{field}", self.path),
        )
    }
    pub fn has(&self, field: &str) -> bool {
        self.value.get(field).is_some_and(|v| !v.is_null())
    }
    pub fn value(&self) -> &Value {
        &self.value
    }
}
impl Field for Record {
    fn read(v: &Value, path: &str) -> Result<Self> {
        if v.is_object() {
            Ok(Record {
                value: v.clone(),
                path: path.to_owned(),
            })
        } else {
            Err(mismatch(path, "an object", v))
        }
    }
}

/// Turn a Rust value into the JSON an output port carries.
pub trait IntoJson {
    fn into_json(self) -> Value;
}
macro_rules! plain_json {
    ($($t:ty),*) => {$(impl IntoJson for $t { fn into_json(self) -> Value { json!(self) } })*};
}
plain_json!(bool, i64, u64, i32, u32, String, &str, Value);
impl IntoJson for Time {
    fn into_json(self) -> Value {
        Value::String(self.0)
    }
}
impl IntoJson for &Time {
    fn into_json(self) -> Value {
        Value::String(self.0.clone())
    }
}
impl<T: IntoJson> IntoJson for Option<T> {
    fn into_json(self) -> Value {
        self.map_or(Value::Null, IntoJson::into_json)
    }
}
impl<T: IntoJson> IntoJson for Vec<T> {
    fn into_json(self) -> Value {
        Value::Array(self.into_iter().map(IntoJson::into_json).collect())
    }
}

// ---------- the call and the outcome ----------

/// One `bc.node-call/1` as the host sent it, plus the package data parts the
/// capability declared under `execution.data`.
#[derive(Clone, Debug)]
pub struct Call {
    call: Value,
    data: Value,
}
impl Call {
    pub fn new(call: Value, data: Value) -> Self {
        Call { call, data }
    }
    /// A required or optional input port. A missing required input never
    /// reaches the module: the host answers `incomplete` itself.
    pub fn input<T: Field>(&self, port: &str) -> Result<T> {
        T::read(
            self.call["inputs"].get(port).unwrap_or(&Value::Null),
            &format!("/inputs/{port}"),
        )
    }
    pub fn has_input(&self, port: &str) -> bool {
        self.call["inputs"].get(port).is_some_and(|v| !v.is_null())
    }
    /// Why an optional input is absent (`muted`, `expired`, `failed`, ...), if the host said.
    pub fn absent_reason(&self, port: &str) -> Option<&str> {
        self.call["absent"].get(port).and_then(Value::as_str)
    }
    pub fn config<T: Field>(&self, field: &str) -> Result<T> {
        T::read(
            self.call["config"].get(field).unwrap_or(&Value::Null),
            &format!("/config/{field}"),
        )
    }
    /// A data part shipped in the package (for example a lookup table).
    pub fn data(&self, part: &str) -> Option<&Value> {
        self.data.get(part)
    }
    /// The evidence cutoff of this call, when there is one.
    pub fn cutoff(&self) -> Option<Time> {
        self.call["cutoff"].as_str().and_then(Time::parse)
    }
    /// The one time a kernel should reason at: the cutoff when the call has
    /// one, otherwise `logical_at`. `once`, `observe`,
    /// `watch` and `shadow` runs send no cutoff.
    pub fn effective_time(&self) -> Time {
        self.cutoff().unwrap_or_else(|| self.logical_at())
    }
    /// Logical time of the call. Modules never read a wall clock.
    pub fn logical_at(&self) -> Time {
        self.call["logical_at"]
            .as_str()
            .and_then(Time::parse)
            .unwrap_or_else(|| Time::from_micros(0))
    }
    pub fn node(&self) -> &str {
        self.call["node"].as_str().unwrap_or_default()
    }
    pub fn sequence(&self) -> u64 {
        self.call["sequence"].as_u64().unwrap_or(0)
    }
    /// The state this node returned last time (capabilities with `state.bytes > 0`).
    pub fn prior_state<T: Field>(&self) -> Result<Option<T>> {
        Option::<T>::read(&self.call["prior_state"], "/prior_state")
    }
    pub fn raw(&self) -> &Value {
        &self.call
    }
}

/// A `bc.type/summary-1` value: the text a person reads
/// and a host sink delivers, at most 4096 bytes and never empty. `key`, a
/// Core id, makes a repeat alert the same effect intent, so an alert about
/// one thing (a meeting, a station, a day) is sent once. Output it on a
/// `summary`-typed port; on a `nullable` port answer `Value::Null` when there
/// is nothing to send.
pub fn summary(text: &str, key: Option<&str>) -> Value {
    match key {
        Some(k) => json!({"text":text,"key":k}),
        None => json!({"text":text}),
    }
}

/// The answer of one call, written as a `bc.node-result/1`.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    status: &'static str,
    outputs: serde_json::Map<String, Value>,
    reasons: Vec<Value>,
    unknowns: Vec<Value>,
    state: Value,
}
impl Outcome {
    fn with(status: &'static str) -> Self {
        Outcome {
            status,
            outputs: Default::default(),
            reasons: vec![],
            unknowns: vec![],
            state: Value::Null,
        }
    }
    /// A complete answer: every required output is set.
    pub fn ok() -> Self {
        Self::with("ok")
    }
    /// A person must look. Name what is unknown with [`Outcome::unknown`].
    pub fn review() -> Self {
        Self::with("review")
    }
    /// Evidence is missing. Name it with [`Outcome::unknown`]. Never a silent "no".
    pub fn incomplete() -> Self {
        Self::with("incomplete")
    }
    /// The module declines the request as asked (for example a clause it does not support).
    pub fn refused() -> Self {
        Self::with("refused")
    }
    pub fn output(mut self, port: &str, value: impl IntoJson) -> Self {
        self.outputs.insert(port.to_owned(), value.into_json());
        self
    }
    /// A reason code declared in the capability's `reasons`, with a plain message.
    pub fn because(mut self, code: &str, message: &str) -> Self {
        self.reasons.push(json!({"code":code,"message":message}));
        self
    }
    /// Include the array of input evidence identifiers behind this reason.
    pub fn because_with_evidence(mut self, code: &str, message: &str, evidence: Value) -> Self {
        self.reasons
            .push(json!({"code":code,"message":message,"evidence":evidence}));
        self
    }
    /// Name what is not known: `fact` is an id or `<subject>.<field>`, `why` a plain sentence.
    pub fn unknown(mut self, fact: &str, why: &str) -> Self {
        self.unknowns.push(json!({"fact":fact,"why":why}));
        self
    }
    /// As [`Outcome::unknown`], plus what would settle it.
    pub fn unknown_until(mut self, fact: &str, why: &str, resolve: &str) -> Self {
        self.unknowns
            .push(json!({"fact":fact,"why":why,"resolve":resolve}));
        self
    }
    /// State to keep for the next call of this node (at most `state.bytes`).
    pub fn state(mut self, value: impl IntoJson) -> Self {
        self.state = value.into_json();
        self
    }
    pub fn to_result(&self) -> Value {
        json!({"schema":pkgcore::RESULT,"status":self.status,"outputs":self.outputs,"reasons":self.reasons,
            "unknowns":self.unknowns,"state":self.state,"intents":[]})
    }
}

/// One capability: its name in `package.json` and the Rust function that answers it.
pub type Handler = fn(&Call) -> Result<Outcome>;

// ---------- protocol 2 ----------

/// Largest request frame the kit reads: the package size limit plus room for the call.
pub const MAX_REQUEST: usize = pkgcore::MAX_PACKAGE + 64 * 1024;

fn error_frame(req: &Value, f: &Fault) -> Value {
    json!({"schema":pkgcore::FRAME,"type":"error","invocation_id":req["invocation_id"],"manifest_hash":req["manifest_hash"],
        "input_hash":req["input_hash"],"code":f.code,"path":f.path,"detail":f.detail})
}
/// Answer one request frame. Pure: used by [`serve`], by the kit's own
/// tests and by an author's `cargo test`.
pub fn answer(handlers: &[(&str, Handler)], req: &Value) -> Value {
    let bad = |detail: &str| error_frame(req, &Fault::new("BAD_FRAME", "/", detail));
    if req["schema"] != pkgcore::FRAME || req["type"] != "node-call" {
        return bad("not a bc.module/2 node-call frame");
    }
    if req["input_hash"] != json!(pkgcore::digest(&req["call"])) {
        return bad("input_hash does not match the call");
    }
    let cap = req["call"]["capability"].as_str().unwrap_or_default();
    let Some((_, f)) = handlers.iter().find(|(n, _)| *n == cap) else {
        return error_frame(
            req,
            &Fault::new(
                "UNKNOWN_CAPABILITY",
                "/call/capability",
                &format!("this module has no handler for '{cap}'"),
            ),
        );
    };
    let call = Call::new(req["call"].clone(), req["data"].clone());
    let ran = std::panic::catch_unwind(|| f(&call));
    match ran {
        Ok(Ok(outcome)) => {
            json!({"schema":pkgcore::FRAME,"type":"node-result","invocation_id":req["invocation_id"],
            "manifest_hash":req["manifest_hash"],"input_hash":req["input_hash"],"result":outcome.to_result()})
        }
        Ok(Err(fault)) => error_frame(req, &fault),
        Err(_) => error_frame(
            req,
            &Fault::new("PANIC", "/", "the capability function panicked"),
        ),
    }
}
/// Read one frame from standard input, answer it on standard output and exit.
/// Call this from `main`. The process is discarded after one call.
pub fn serve(handlers: &[(&str, Handler)]) -> ! {
    let mut bytes = vec![];
    let read = std::io::stdin()
        .lock()
        .take(MAX_REQUEST as u64 + 5)
        .read_to_end(&mut bytes);
    let reply = match read
        .map_err(|_| "BAD_FRAME".to_owned())
        .and_then(|_| pkgcore::decode_frame(&bytes, MAX_REQUEST))
    {
        Ok(req) => answer(handlers, &req),
        Err(code) => {
            json!({"schema":pkgcore::FRAME,"type":"error","invocation_id":null,"manifest_hash":null,"input_hash":null,
            "code":code,"path":"/","detail":"the request was not one canonical frame"})
        }
    };
    let mut out = std::io::stdout().lock();
    let ok = out
        .write_all(&pkgcore::encode_frame(&reply))
        .and_then(|_| out.flush())
        .is_ok();
    std::process::exit(if ok { 0 } else { 1 })
}

/// Build the request frame the host would send for a short call, for local tests.
pub fn request(
    manifest: &Value,
    files: &pkgcore::Files,
    capability: &str,
    short: &Value,
) -> std::result::Result<Value, String> {
    let cap = pkgcore::capability(manifest, capability).ok_or("UNKNOWN_CAPABILITY")?;
    let call = pkgcore::with_config_defaults(
        cap,
        &pkgcore::declared_types(manifest),
        &pkgcore::complete_call(cap, short)?,
    );
    let mut data = json!({});
    for name in cap["execution"]["data"].as_array().into_iter().flatten() {
        let n = name.as_str().unwrap_or_default();
        data[n] = pkgcore::part_json(manifest, files, n)?;
    }
    Ok(pkgcore::frame_call(
        &pkgcore::digest(manifest),
        "0".repeat(64).as_str(),
        cap,
        &data,
        "local-test",
        &call,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn documents_are_read_with_the_exact_reader() {
        assert_eq!(
            read_document(br#"{"a":4.1e1,"b":-0,"c":1.00e1}"#).unwrap(),
            json!({"a":41,"b":0,"c":10})
        );
        assert!(read_document(br#"{"a":1,"a":2}"#).is_err());
        // Not whole, or beyond 2^53: that value reads as null and fails its own field.
        assert_eq!(
            read_document(br#"{"a":41.5,"b":9007199254740993,"c":41.0}"#).unwrap(),
            json!({"a":null,"b":null,"c":41})
        );
        assert!(read_document(&vec![b' '; 1_048_577]).is_err());
    }
    #[test]
    fn effective_time_is_the_cutoff_or_logical_time() {
        let c = Call::new(
            json!({"cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z"}),
            json!({}),
        );
        assert_eq!(c.effective_time().as_str(), "2026-10-01T14:00:00.000000Z");
        let c = Call::new(
            json!({"cutoff":"2026-10-01T12:00:00.000000Z","logical_at":"2026-10-01T14:00:00.000000Z"}),
            json!({}),
        );
        assert_eq!(c.effective_time().as_str(), "2026-10-01T12:00:00.000000Z");
    }
    #[test]
    fn time_arithmetic_round_trips() {
        for s in [
            "1970-01-01T00:00:00.000000Z",
            "2024-02-29T23:59:59.999999Z",
            "2026-10-01T16:00:00.000000Z",
            "1969-12-31T23:59:00.000000Z",
        ] {
            let t = Time::parse(s).unwrap();
            assert_eq!(Time::from_micros(t.micros()).as_str(), s);
        }
        let a = Time::parse("2026-12-31T23:30:00.000000Z").unwrap();
        assert_eq!(a.plus_minutes(45).as_str(), "2027-01-01T00:15:00.000000Z");
        assert_eq!(a.minutes_until(&a.plus_minutes(-90)), -90);
    }
    fn echo(call: &Call) -> Result<Outcome> {
        let flag: bool = call.input("flag")?;
        Ok(Outcome::ok()
            .output("same", flag)
            .because("echoed", "Returned the input."))
    }
    #[test]
    fn answers_frames_and_reports_faults() {
        let call = json!({"capability":"echo","inputs":{"flag":true}});
        let req = json!({"schema":pkgcore::FRAME,"type":"node-call","invocation_id":"i1","manifest_hash":"m","executable_hash":"e",
            "input_hash":pkgcore::digest(&call),"limits":{},"data":{},"call":call});
        let r = answer(&[("echo", echo)], &req);
        assert_eq!(r["type"], "node-result");
        assert_eq!(r["result"]["outputs"]["same"], true);
        let mut wrong = req.clone();
        wrong["call"]["inputs"]["flag"] = json!("yes");
        wrong["input_hash"] = json!(pkgcore::digest(&wrong["call"]));
        let r = answer(&[("echo", echo)], &wrong);
        assert_eq!(
            (r["type"].as_str(), r["code"].as_str(), r["path"].as_str()),
            (Some("error"), Some("TYPE_MISMATCH"), Some("/inputs/flag"))
        );
        let mut tampered = req.clone();
        tampered["call"]["inputs"]["flag"] = json!(false);
        assert_eq!(answer(&[("echo", echo)], &tampered)["code"], "BAD_FRAME");
        assert_eq!(answer(&[], &req)["code"], "UNKNOWN_CAPABILITY");
    }
}
