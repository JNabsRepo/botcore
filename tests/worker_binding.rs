//! A real embedding host must also serve its detached --worker invocation.
//! The ordinary Rust test harness rejects that process argument.
#[cfg(target_os = "linux")]
#[allow(dead_code, unused_imports)]
#[path = "bindings.rs"]
mod bindings;
#[cfg(target_os = "linux")]
fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--worker") {
        let root = std::path::PathBuf::from(std::env::var_os("BOTCORE_HOME").unwrap());
        botcore::launch_worker(&root, &args.next().unwrap()).unwrap();
        return;
    }
    bindings::watcher(&["direct"]);
    // This harness has no libtest summary. Say plainly what passed, so a log
    // reader never has to infer success from silence.
    println!("worker_binding: direct watcher passed through a detached worker");
}
#[cfg(not(target_os = "linux"))]
fn main() {}
