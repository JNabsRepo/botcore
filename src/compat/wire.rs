pub use super::decimal::parse_exact;
use super::*;
pub(super) fn read(root: &Path, name: &str, max: usize) -> Result<Vec<u8>, String> {
    if !crate::valid(name) {
        return Err("INVALID_HANDLE".into());
    }
    let dir = root.join("files");
    let path = dir.join(name);
    if dir.is_symlink() || path.is_symlink() {
        return Err("FORBIDDEN".into());
    }
    let file = fs::File::open(path).map_err(|_| "BINDING_REQUIRED")?;
    let m = file.metadata().map_err(|_| "BINDING_REQUIRED")?;
    if !m.is_file() || m.len() > max as u64 {
        return Err("SIZE".into());
    }
    let mut data = vec![];
    use std::io::Read;
    file.take(max as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "INTEGRITY")?;
    if data.len() != m.len() as usize {
        return Err("INTEGRITY".into());
    }
    Ok(data)
}
pub(super) fn publish(root: &Path, dest: &str, values: &[(&str, Vec<u8>)]) -> R {
    use std::io::Write;
    if !crate::valid(dest) {
        return Err("INVALID_HANDLE".into());
    }
    let dir = root.join("files");
    if dir.is_symlink() {
        return Err("FORBIDDEN".into());
    }
    fs::create_dir_all(&dir).map_err(|_| "STORE_UNAVAILABLE")?;
    let path = dir.join(dest);
    fs::create_dir(&path).map_err(|_| "IDENTITY_CONFLICT")?;
    let mut index = json!({});
    for (name, data) in values {
        let p = path.join(name);
        let mut f = fs::File::create_new(&p).map_err(|_| "INTEGRITY")?;
        f.write_all(data)
            .and_then(|_| f.sync_all())
            .map_err(|_| "STORE_UNAVAILABLE")?;
        if fs::read(&p).map_err(|_| "INTEGRITY")? != *data {
            return Err("INTEGRITY".into());
        }
        index[name] = json!(hash(data));
    }
    let mut f = fs::File::create_new(path.join("manifest.json")).map_err(|_| "INTEGRITY")?;
    f.write_all(index.to_string().as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|_| "STORE_UNAVAILABLE")?;
    Ok(index)
}
fn word(raw: &[u8], offset: usize) -> Result<usize, String> {
    Ok(u16::from_le_bytes(
        raw.get(offset..offset + 2)
            .ok_or("ZIP")?
            .try_into()
            .unwrap(),
    ) as usize)
}
fn dword(raw: &[u8], offset: usize) -> Result<usize, String> {
    Ok(u32::from_le_bytes(
        raw.get(offset..offset + 4)
            .ok_or("ZIP")?
            .try_into()
            .unwrap(),
    ) as usize)
}
fn crc(data: &[u8]) -> usize {
    let mut c = !0_u32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ if c & 1 == 1 { 0xedb88320 } else { 0 }
        }
    }
    (!c) as usize
}
pub type Files = BTreeMap<String, Vec<u8>>;
/// Stored, bounded ZIP with exact offsets. Optional decoder is a Rust function supplied only by the private test harness.
pub fn archive(
    raw: &[u8],
    inflate: Option<fn(&[u8], usize) -> Result<Vec<u8>, String>>,
) -> Result<Files, String> {
    let end = raw.len().checked_sub(22).ok_or("ZIP")?;
    if raw.len() > 8_388_608
        || dword(raw, end)? != 0x06054b50
        || dword(raw, end + 4)? != 0
        || word(raw, end + 20)? != 0
    {
        return Err("ZIP".into());
    }
    let mut pos = dword(raw, end + 16)?;
    let start = pos;
    let count = word(raw, end + 10)?;
    if !(1..=32).contains(&count)
        || count != word(raw, end + 8)?
        || pos + dword(raw, end + 12)? != end
    {
        return Err("ZIP_DIRECTORY".into());
    }
    let mut entries = BTreeMap::new();
    let mut names = BTreeSet::new();
    let mut total = 0;
    let mut last = 0;
    for _ in 0..count {
        if dword(raw, pos)? != 0x02014b50 {
            return Err("ZIP_DIRECTORY".into());
        }
        let p = dword(raw, pos + 42)?;
        let n = word(raw, pos + 28)?;
        let method = word(raw, pos + 10)?;
        let size = dword(raw, pos + 24)?;
        let len = dword(raw, pos + 20)?;
        let mode = word(raw, pos + 40)? & 0xf000;
        if p != last
            || dword(raw, p)? != 0x04034b50
            || !matches!(mode, 0 | 0x8000)
            || word(raw, pos + 8)? & !0x800 != 0
            || word(raw, pos + 34)? != 0
            || n > 240
            || n != word(raw, p + 26)?
            || raw.get(p + 4..p + 28) != raw.get(pos + 6..pos + 30)
        {
            return Err("ZIP_HEADER".into());
        }
        let bytes = raw.get(pos + 46..pos + 46 + n).ok_or("ZIP")?;
        let name = std::str::from_utf8(bytes).map_err(|_| "ZIP_NAME")?;
        if raw.get(p + 30..p + 30 + n) != Some(bytes)
            || !names.insert(name.to_ascii_lowercase())
            || name.split('/').any(|v| {
                v.is_empty()
                    || v.starts_with('.')
                    || v.ends_with('.')
                    || !v
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            })
        {
            return Err("ZIP_NAME".into());
        }
        total += size;
        if total > 4_194_304 || size > 2_097_152 {
            return Err("ZIP_SIZE".into());
        }
        let offset = p + 30 + n + word(raw, p + 28)?;
        last = offset + len;
        let packed = raw.get(offset..last).ok_or("ZIP")?;
        let data = match method {
            0 => packed.to_vec(),
            8 => inflate.ok_or("PROFILE_UNAVAILABLE")?(packed, size)?,
            _ => return Err("ZIP_METHOD".into()),
        };
        if data.len() != size
            || crc(&data) != dword(raw, pos + 16)?
            || data.starts_with(b"PK\x03\x04")
        {
            return Err("ZIP_INTEGRITY".into());
        }
        entries.insert(name.to_string(), data);
        pos += 46 + n + word(raw, pos + 30)? + word(raw, pos + 32)?;
    }
    if last != start || pos != end {
        return Err("ZIP_DIRECTORY".into());
    }
    if let Some(v) = entries.get("SHA256SUMS") {
        let mut keys = BTreeSet::new();
        for line in std::str::from_utf8(v).map_err(|_| "CHECKSUM")?.lines() {
            let (expected, name) = line.split_once("  ").ok_or("CHECKSUM")?;
            if !keys.insert(name) || hash(entries.get(name).ok_or("CHECKSUM")?) != expected {
                return Err("CHECKSUM".into());
            }
        }
        if keys.len() + 1 != count {
            return Err("CHECKSUM".into());
        }
    }
    Ok(entries)
}
