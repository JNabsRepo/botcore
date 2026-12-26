/// Export the capability Wasm ABI `bc.capability.wasm/1`. One
/// implementation for every capability module, first-party or third-party:
///
/// * `bc_cap_input(len) -> ptr`: reserve `len` bytes (1 ..= 1 MiB) for the UTF-8
///   `bc.node-call/1`; null for 0 or over 1 MiB.
/// * `bc_cap_run() -> ptr`: run the call in the buffer; the `bc.node-result/1` replaces it.
/// * `bc_cap_len() -> u32`: length of what the buffer holds now.
/// * `bc_cap_info() -> ptr`: put the module's info JSON in the buffer (read its length
///   with `bc_cap_len`).
///
/// No imports, no host calls, one request at a time per instance. The names differ
/// from Core Replay's `bc_input`, `bc_run`, `bc_len` on purpose, so a capability that
/// links Core's Replay crate does not collide with it.
///
/// ```ignore
/// bc_kit::wasm_abi!(crate::run, crate::info);
/// ```
#[macro_export]
macro_rules! wasm_abi {
    ($run:path, $info:path) => {
        #[cfg(target_arch = "wasm32")]
        mod __bc_capability_wasm_abi {
            use std::cell::RefCell;
            thread_local! {
                static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn bc_cap_input(len: u32) -> *mut u8 {
                BUFFER.with_borrow_mut(|v| {
                    v.clear();
                    if len == 0 || len as usize > $crate::strict::LIMIT {
                        return std::ptr::null_mut();
                    }
                    v.resize(len as usize, 0);
                    v.as_mut_ptr()
                })
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn bc_cap_run() -> *const u8 {
                BUFFER.with_borrow_mut(|v| {
                    *v = $crate::run_bytes(v, $run);
                    v.as_ptr()
                })
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn bc_cap_len() -> u32 {
                BUFFER.with_borrow(|v| v.len() as u32)
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn bc_cap_info() -> *const u8 {
                BUFFER.with_borrow_mut(|v| {
                    *v = $info().to_string().into_bytes();
                    v.as_ptr()
                })
            }
        }
    };
}
