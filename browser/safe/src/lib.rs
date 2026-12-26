//! A safe Rust entry to the pinned Replay ABI.

/// Submit a single `bc.replay.web/1` document. The result is owned, so it
/// remains valid across subsequent calls on the same thread. This crate
/// deliberately shares the existing thread-local ABI buffer with raw users.
/// Finish reading any raw reply before starting another request.
pub fn request(input: &[u8]) -> Vec<u8> {
    let limit = br#"{"error":"TOO_LARGE","ok":false}"#;
    let Ok(len) = u32::try_from(input.len()) else {
        return limit.to_vec();
    };
    let dest = bc_replay::bc_input(len);
    if dest.is_null() {
        return limit.to_vec();
    }
    // SAFETY: bc_input returned its private thread-local buffer of len
    // writable bytes. No other call or callback intervenes before the copy.
    unsafe { std::ptr::copy_nonoverlapping(input.as_ptr(), dest, input.len()) };
    let source = bc_replay::bc_run();
    let size = bc_replay::bc_len() as usize;
    // SAFETY: bc_run returns the same thread's live result. bc_len only
    // observes its size. Copy immediately before another call can resize it.
    unsafe { std::slice::from_raw_parts(source, size) }.to_vec()
}

#[cfg(test)]
mod tests {
    #[test]
    fn independent_buffers_and_bad_input() {
        let ok = super::request(
            br#"{"schema":"bc.replay.web/1","op":"legacy.import","document":"{\"n\":3.1e1}"}"#,
        );
        let invalid = super::request(b"{");
        assert_eq!(invalid, br#"{"error":"MALFORMED","ok":false}"#);
        assert_eq!(ok, br#"{"ok":true,"result":{"n":31}}"#);
        assert_eq!(super::request(&[]), br#"{"error":"TOO_LARGE","ok":false}"#);
        assert_eq!(
            super::request(&vec![0; 1_048_577]),
            br#"{"error":"TOO_LARGE","ok":false}"#
        );
    }
}
