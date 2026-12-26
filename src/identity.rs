/// Only valid as a single component, never a path.
pub fn valid_id(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=96).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b[b.len() - 1].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}

pub fn valid_time(s: &str) -> bool {
    if s.len() != 27 || !s.is_ascii() {
        return false;
    }
    for (a, b) in s.bytes().zip(b"0000-00-00T00:00:00.000000Z") {
        if if *b == b'0' {
            !a.is_ascii_digit()
        } else {
            a != *b
        } {
            return false;
        }
    }
    let year = s[..4].parse::<u16>().unwrap();
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match &s[5..7] {
        "01" | "03" | "05" | "07" | "08" | "10" | "12" => "31",
        "04" | "06" | "09" | "11" => "30",
        "02" if leap => "29",
        "02" => "28",
        _ => return false,
    };
    &s[8..10] >= "01"
        && &s[8..10] <= days
        && &s[11..13] < "24"
        && &s[14..16] < "60"
        && &s[17..19] < "60"
}
