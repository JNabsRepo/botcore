//! WebAssembly modules written by hand, one byte at a time, so the host is
//! checked against code no compiler of ours produced.
#![allow(dead_code)]

fn leb(mut n: u32) -> Vec<u8> {
    let mut out = vec![];
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}
fn sleb(mut n: i32) -> Vec<u8> {
    let mut out = vec![];
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if (n == 0 && byte & 0x40 == 0) || (n == -1 && byte & 0x40 != 0) {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}
fn list(items: &[Vec<u8>]) -> Vec<u8> {
    [leb(items.len() as u32), items.concat()].concat()
}
fn sized(bytes: &[u8]) -> Vec<u8> {
    [leb(bytes.len() as u32), bytes.to_vec()].concat()
}
fn section(id: u8, body: Vec<u8>) -> Vec<u8> {
    [vec![id], sized(&body)].concat()
}
/// `i32.const n`
pub fn number(n: i32) -> Vec<u8> {
    [vec![0x41], sleb(n)].concat()
}

/// What the module does when it's asked to run, before it gives its answer.
pub enum Does {
    Answer,
    /// `loop br 0 end`
    LoopForever,
    /// Ask for one more 64 KiB page until there are none, then stop the module.
    TakeAllMemory,
    /// Ask for this many pages at once, and stop the module if they're refused.
    TakePages(i32),
    /// Name a function outside itself.
    Import,
}

/// A `bc.capability.wasm/1` module that always answers `answer`.
pub fn module(answer: &[u8], does: Does) -> Vec<u8> {
    const INPUT: i32 = 65536;
    const ANSWER: i32 = 16;
    let first = u8::from(matches!(does, Does::Import));
    let before = match does {
        Does::Answer | Does::Import => vec![],
        Does::LoopForever => vec![0x03, 0x40, 0x0c, 0x00, 0x0b],
        // loop  1 memory.grow  -1  i32.ne  br_if 0  end  unreachable
        Does::TakeAllMemory => vec![
            0x03, 0x40, 0x41, 0x01, 0x40, 0x00, 0x41, 0x7f, 0x47, 0x0d, 0x00, 0x0b, 0x00,
        ],
        // pages memory.grow  -1  i32.eq  if unreachable end
        Does::TakePages(n) => [
            number(n),
            vec![0x40, 0x00, 0x41, 0x7f, 0x46, 0x04, 0x40, 0x00, 0x0b],
        ]
        .concat(),
    };
    let body = |code: Vec<u8>| sized(&[vec![0x00], code, vec![0x0b]].concat());
    let export =
        |name: &str, kind: u8, index: u8| [sized(name.as_bytes()), vec![kind, index]].concat();
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    // (i32) -> i32 and () -> i32
    out.extend(section(
        1,
        list(&[vec![0x60, 1, 0x7f, 1, 0x7f], vec![0x60, 0, 1, 0x7f]]),
    ));
    if first == 1 {
        let import = [sized(b"env"), sized(b"open_file"), vec![0x00, 0x01]].concat();
        out.extend(section(2, list(&[import])));
    }
    out.extend(section(3, list(&[vec![0], vec![1], vec![1], vec![1]])));
    // Memory: three pages to begin with, and no top of its own.
    out.extend(section(5, list(&[vec![0x00, 0x03]])));
    out.extend(section(
        7,
        list(&[
            export("memory", 2, 0),
            export("bc_cap_input", 0, first),
            export("bc_cap_run", 0, first + 1),
            export("bc_cap_len", 0, first + 2),
            export("bc_cap_info", 0, first + 3),
        ]),
    ));
    out.extend(section(
        10,
        list(&[
            body(number(INPUT)),
            body([before, number(ANSWER)].concat()),
            body(number(answer.len() as i32)),
            body(number(ANSWER)),
        ]),
    ));
    let data = [vec![0x00], number(ANSWER), vec![0x0b], sized(answer)].concat();
    out.extend(section(11, list(&[data])));
    out
}
