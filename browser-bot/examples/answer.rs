//! One request per line on stdin, one reply per line on stdout, from the
//! native build of the same code. compare.mjs checks the page's build with it.
use std::io::{BufRead, Write};
fn main() {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let reply = bc_bot::request(line.expect("text").as_bytes());
        writeln!(out, "{reply}").expect("stdout");
    }
}
