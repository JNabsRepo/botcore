use super::*;
/// Accept only the mathematically integral subset, with no binary floating point.
fn decimal(t: &str) -> Result<String, String> {
    let rest = t.strip_prefix('-').unwrap_or(t);
    let (mantissa, exp) = rest.split_once(['e', 'E']).unwrap_or((rest, "0"));
    if exp.trim_start_matches(['+', '-']).is_empty()
        || !exp
            .trim_start_matches(['+', '-'])
            .bytes()
            .all(|b| b.is_ascii_digit())
        || exp
            .as_bytes()
            .get(1)
            .is_some_and(|b| *b == b'+' || *b == b'-')
    {
        return Err("JSON".into());
    }
    let (integer, fract) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if integer.is_empty()
        || integer.starts_with('0') && integer.len() > 1
        || mantissa.ends_with('.')
        || !integer
            .bytes()
            .chain(fract.bytes())
            .all(|x| x.is_ascii_digit())
    {
        return Err("JSON".into());
    }
    let digits = format!("{integer}{fract}");
    let sig = digits.trim_start_matches('0');
    if sig.is_empty() {
        return Ok("0".into());
    }
    let power = exp
        .parse::<i64>()
        .map_err(|_| "INTEGER")?
        .saturating_sub(fract.len() as i64);
    let mut out = if power < 0 {
        let n = sig
            .len()
            .checked_sub(usize::try_from(power.unsigned_abs()).map_err(|_| "INTEGER")?)
            .ok_or("INTEGER")?;
        if !sig[n..].bytes().all(|b| b == b'0') {
            return Err("INTEGER".into());
        }
        sig[..n].to_string()
    } else {
        if power > 16 {
            return Err("INTEGER".into());
        }
        format!("{sig}{}", "0".repeat(power as usize))
    };
    if out.parse::<u64>().map_err(|_| "INTEGER")? > 9_007_199_254_740_991 {
        return Err("INTEGER".into());
    }
    if t.starts_with('-') {
        out.insert(0, '-');
    }
    Ok(out)
}
pub fn parse_exact(raw: &[u8], strict: bool) -> R {
    if raw.len() > 1_048_576 || raw.starts_with(&[239, 187, 191]) {
        return Err("INVALID_JSON".into());
    }
    let mut out = vec![];
    let mut i = 0;
    let mut in_string = false;
    let mut depth = 0_i32;
    while i < raw.len() {
        let c = raw[i];
        if c == b'"' {
            in_string = !in_string
        }
        if in_string && c == b'\\' {
            out.push(c);
            i += 1;
            out.push(*raw.get(i).ok_or("JSON")?);
            i += 1;
            continue;
        }
        if !in_string {
            if c == b'{' || c == b'[' {
                depth += 1;
                if strict && depth > 6 {
                    return Err("DEPTH".into());
                }
            }
            if c == b'}' || c == b']' {
                depth -= 1;
            }
            if c == b'-' || c.is_ascii_digit() {
                let first = i;
                while i < raw.len()
                    && matches!(raw[i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                {
                    i += 1;
                }
                let token = std::str::from_utf8(&raw[first..i]).map_err(|_| "JSON")?;
                match decimal(token) {
                    Ok(t) => out.extend(t.bytes()),
                    Err(e) if e == "INTEGER" && !strict => out.extend(b"null"),
                    Err(e) => return Err(e),
                }
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    crate::strict::parse(&out)
}
