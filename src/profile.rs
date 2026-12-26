//! Optional aggregate diagnostics. Never write input bytes or owner identifiers.
use super::*;
pub(super) fn stage(label: &str, start: Instant) {
    if std::env::var_os("BOTCORE_PROFILE").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    let elapsed = start.elapsed().as_micros();
    let stat = fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let fields: Vec<_> = stat
        .rsplit_once(')')
        .map_or("", |(_, v)| v)
        .split_whitespace()
        .collect();
    let n = |i: usize| fields.get(i)?.parse::<u64>().ok();
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mem = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kib = |s: &str, k: &str| {
        s.lines()
            .find_map(|l| l.strip_prefix(k))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
    };
    let _ = writeln!(
        std::io::stderr(),
        "BC_METRIC {}",
        json!({"stage":label,"duration_us":elapsed,"user_ticks":n(11),"system_ticks":n(12),"minor":n(7),"major":n(9),"hwm_kib":kib(&status,"VmHWM:"),"rss_kib":kib(&status,"VmRSS:"),"mem_available_kib":kib(&mem,"MemAvailable:")})
    );
}
