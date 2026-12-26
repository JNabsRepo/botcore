//! The few operations that differ between Linux, Mac and Windows. Linux is
//! the system Bot Core is tested on. The Mac and Windows branches keep the
//! same meaning with what each system offers.
use std::{fs::File, io, path::Path, process::Command};

/// Make new names in a folder durable. Linux and Mac sync the folder itself.
/// Windows gives a program no way to do that. NTFS journals name changes, and
/// every file's own bytes are synced before its name appears.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    {
        File::open(dir)?.sync_all()
    }
    #[cfg(windows)]
    {
        if dir.symlink_metadata()?.is_dir() {
            Ok(())
        } else {
            Err(io::ErrorKind::NotADirectory.into())
        }
    }
}

/// The file whose lock stands for a folder. Linux and Mac lock the folder
/// itself. Windows can't, so a hidden file inside it takes that part. Every
/// folder scan skips names that start with a dot.
pub fn folder_lock(dir: &Path) -> io::Result<File> {
    #[cfg(not(windows))]
    {
        File::open(dir)
    }
    #[cfg(windows)]
    {
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join(".folder.lock"))
    }
}

/// Bytes this person can still write on the disk that holds `path`, on Mac
/// and Windows. `None` on a system Bot Core can't ask. Linux has its own check
/// in `data`.
pub fn free_space(path: &Path) -> io::Result<Option<u64>> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            fn statvfs(path: *const std::ffi::c_char, buf: *mut u32) -> i32;
        }
        let path = std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::ErrorKind::InvalidInput)?;
        // Block size and fragment size are 64-bit, then 32-bit counts of all,
        // free and available blocks. The structure is 64 bytes.
        #[repr(align(8))]
        struct Buffer([u32; 32]);
        let mut buf = Buffer([0; 32]);
        // SAFETY: the path is NUL terminated and the buffer is larger than the
        // structure and aligned for it.
        if unsafe { statvfs(path.as_ptr(), buf.0.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let fragment = u64::from(buf.0[2]) | u64::from(buf.0[3]) << 32;
        Ok(fragment.checked_mul(buf.0[6].into()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(
                folder: *const u16,
                available: *mut u64,
                total: *mut u64,
                free: *mut u64,
            ) -> i32;
        }
        let folder: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut available = 0;
        // SAFETY: the name is NUL terminated, one result is live for the call
        // and the other two are optional.
        if unsafe {
            GetDiskFreeSpaceExW(
                folder.as_ptr(),
                &mut available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Some(available))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = path;
        Ok(None)
    }
}

/// Fill the buffer from the system's own random source.
pub fn entropy(bytes: &mut [u8]) -> io::Result<()> {
    #[cfg(not(windows))]
    {
        use io::Read;
        File::open("/dev/urandom")?.read_exact(bytes)
    }
    #[cfg(windows)]
    {
        // RtlGenRandom, exported under this name since Windows XP.
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn SystemFunction036(buffer: *mut u8, length: u32) -> u8;
        }
        let length = u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        // SAFETY: the pointer and length describe one live, writable buffer.
        if unsafe { SystemFunction036(bytes.as_mut_ptr(), length) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

/// Whether this program is alone in its console window, as when a person opens
/// it with a double-click on Windows. The window then closes with the program.
pub fn own_window() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        }
        let mut list = [0u32; 2];
        // SAFETY: the pointer and count describe one live, writable buffer.
        // The reply is how many programs share the console, or 0 without one.
        unsafe { GetConsoleProcessList(list.as_mut_ptr(), 2) == 1 }
    }
    #[cfg(not(windows))]
    false
}

/// Which file a name or an open handle stands for. Two marks are equal only
/// while the name still leads to the same file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub regular: bool,
    volume: u64,
    index: u64,
}

pub fn mark_open(file: &File) -> io::Result<Mark> {
    #[cfg(unix)]
    {
        file.metadata().map(|m| mark(&m))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        // BY_HANDLE_FILE_INFORMATION: thirteen 32-bit fields, among them the
        // volume's serial number (7) and the file index, high and low (11, 12).
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetFileInformationByHandle(file: *mut std::ffi::c_void, info: *mut u32) -> i32;
        }
        let mut info = [0u32; 13];
        // SAFETY: the handle is open for the call and the buffer is the
        // structure's size and alignment.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        const DIRECTORY_OR_LINK: u32 = 0x10 | 0x400;
        Ok(Mark {
            regular: info[0] & DIRECTORY_OR_LINK == 0,
            volume: info[7].into(),
            index: u64::from(info[11]) << 32 | u64::from(info[12]),
        })
    }
}

/// The file a name leads to now, without following a link.
pub fn mark_path(path: &Path) -> io::Result<Mark> {
    #[cfg(unix)]
    {
        path.symlink_metadata().map(|m| mark(&m))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        let file = std::fs::OpenOptions::new()
            .access_mode(0)
            .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
            .open(path)?;
        mark_open(&file)
    }
}
#[cfg(unix)]
fn mark(m: &std::fs::Metadata) -> Mark {
    use std::os::unix::fs::MetadataExt;
    Mark {
        regular: m.is_file(),
        volume: m.dev(),
        index: m.ino(),
    }
}

/// Whether a background worker can outlive the terminal that started it.
pub const DETACHES: bool = cfg!(any(target_os = "linux", target_os = "macos", windows));

/// Prepare a background worker before it is launched. On Linux and Mac the
/// worker leaves the terminal itself, in `leave_terminal`.
pub fn background(launch: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x8;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        launch.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        keep_own_output();
        // Windows system libraries look for this one setting.
        if let Some(root) = std::env::var_os("SystemRoot") {
            launch.env("SystemRoot", root);
        }
    }
    #[cfg(not(windows))]
    let _ = launch;
}

/// Windows hands a new program every handle marked to be passed on, whichever
/// three it's told to use. The worker would then hold the pipe of a program that
/// reads this command's output, and that program would wait as long as it runs.
#[cfg(windows)]
fn keep_own_output() {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetHandleInformation(handle: *mut std::ffi::c_void, mask: u32, flags: u32) -> i32;
    }
    const HANDLE_FLAG_INHERIT: u32 = 1;
    for own in [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ] {
        // SAFETY: the call reads no memory of ours. A missing handle is refused,
        // and then there's nothing to keep.
        unsafe { SetHandleInformation(own, HANDLE_FLAG_INHERIT, 0) };
    }
}

/// Leave the terminal's session, so closing it doesn't stop the worker.
pub fn leave_terminal() -> bool {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        unsafe extern "C" {
            fn setsid() -> i32;
        }
        // SAFETY: called only by a newly launched single-threaded worker; no memory arguments.
        unsafe { setsid() >= 0 }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    true
}

/// A text file's bytes as plain UTF-8. Windows PowerShell saves `>` output as
/// UTF-16 and some editors add a mark in front of UTF-8. Both read the same
/// here, on every system. Bytes in neither form are left for the reader to
/// refuse.
pub fn plain_text(bytes: Vec<u8>) -> Vec<u8> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return rest.to_vec();
    }
    let (rest, unit): (_, fn([u8; 2]) -> u16) = match bytes.as_slice() {
        [0xFF, 0xFE, rest @ ..] => (rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => (rest, u16::from_be_bytes),
        _ => return bytes,
    };
    if !rest.len().is_multiple_of(2) {
        return bytes;
    }
    let units: Vec<u16> = rest.chunks_exact(2).map(|p| unit([p[0], p[1]])).collect();
    String::from_utf16(&units).map_or(bytes, String::into_bytes)
}

/// Commands as this system's own terminal takes them. The words are written
/// for Linux and Mac; Windows PowerShell sets a variable and names a program
/// in the current folder differently.
pub fn commands(text: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows) {
        powershell(text).into()
    } else {
        text.into()
    }
}
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn powershell(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match line.strip_prefix("export BOTCORE_HOME=") {
            Some(home) => {
                let home = home.trim_matches(['"', '\'']).replace("$HOME/", "$HOME\\");
                out += &format!("$env:BOTCORE_HOME=\"{home}\"");
            }
            None => out += &line.replace("./botcore ", ".\\botcore.exe "),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn powershell_commands_keep_their_meaning() {
        assert_eq!(
            powershell(
                "To return, run both lines\nexport BOTCORE_HOME=\"$HOME/botcore-bot\"\n./botcore --bot check --text"
            ),
            "To return, run both lines\n$env:BOTCORE_HOME=\"$HOME\\botcore-bot\"\n.\\botcore.exe --bot check --text"
        );
        assert_eq!(
            powershell("export BOTCORE_HOME='C:\\Users\\Sam\\snow-bot'"),
            "$env:BOTCORE_HOME=\"C:\\Users\\Sam\\snow-bot\""
        );
    }
    #[test]
    fn files_saved_by_windows_read_as_plain_text() {
        let text = "{\"project\":\"Café\"}\r\n";
        let utf16 = |unit: fn(u16) -> [u8; 2]| {
            "\u{FEFF}"
                .encode_utf16()
                .chain(text.encode_utf16())
                .flat_map(unit)
                .collect::<Vec<u8>>()
        };
        for saved in [
            text.as_bytes().to_vec(),
            [b"\xEF\xBB\xBF".as_slice(), text.as_bytes()].concat(),
            utf16(u16::to_le_bytes),
            utf16(u16::to_be_bytes),
        ] {
            assert_eq!(plain_text(saved), text.as_bytes());
        }
        assert_eq!(plain_text(vec![0xFF, 0xFE, 1]), [0xFF, 0xFE, 1]);
    }
    #[test]
    fn a_mark_follows_the_file_and_not_its_name() {
        let dir = std::env::temp_dir().join(format!("botcore-mark-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (one, two) = (dir.join("one"), dir.join("two"));
        std::fs::write(&one, b"1").unwrap();
        let held = File::open(&one).unwrap();
        let mark = mark_open(&held).unwrap();
        assert!(mark.regular && mark == mark_path(&one).unwrap());
        std::fs::write(&two, b"1").unwrap();
        assert!(mark != mark_path(&two).unwrap());
        std::fs::rename(&two, &one).unwrap();
        assert!(mark != mark_path(&one).unwrap());
        assert!(!mark_path(&dir).unwrap().regular);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn random_bytes_differ_and_folders_sync() {
        let (mut a, mut b) = ([0; 32], [0; 32]);
        entropy(&mut a).unwrap();
        entropy(&mut b).unwrap();
        assert_ne!(a, b);
        sync_dir(&std::env::temp_dir()).unwrap();
        assert!(sync_dir(&std::env::temp_dir().join("no-such-folder")).is_err());
    }
}
