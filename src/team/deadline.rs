//! A bounded hand-off for native, in-process builtins. The callback owns
//! only a copied frame, never the project or a sink. Rust cannot forcibly
//! cancel arbitrary thread code. If a trusted callback overruns, its answer
//! becomes unreachable and it keeps its permit until it really exits.
//! Third-party executables instead use the package runner's kill and reap.
use super::NodeFn;
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

static CALLS: AtomicUsize = AtomicUsize::new(0);
struct Slot;
impl Drop for Slot {
    fn drop(&mut self) {
        CALLS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(super) fn invoke(run: NodeFn, call: &Value, ms: u64) -> Result<Value, String> {
    let start = Instant::now();
    let limit = Duration::from_millis(ms.min(2000));
    CALLS
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < 64).then_some(n + 1)
        })
        .map_err(|_| "QUEUE_FULL")?;
    let slot = Slot;
    let (tx, rx) = sync_channel(1);
    let input = call.clone();
    std::thread::Builder::new()
        .spawn(move || {
            let _slot = slot;
            if start.elapsed() < limit {
                let _ = tx.send(run(&input));
            }
        })
        .map_err(|_| "QUEUE_FULL")?;
    match rx.recv_timeout(limit.saturating_sub(start.elapsed())) {
        Ok(answer) if start.elapsed() <= limit => Ok(answer),
        Err(RecvTimeoutError::Disconnected) if start.elapsed() < limit => Err("crash".into()),
        _ => Err("TIMEOUT".into()),
    }
}
