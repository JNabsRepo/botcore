//! One browser-format request on stdin. Useful for byte comparisons with Wasm.
use std::io::{self, Read, Write};
fn main() -> io::Result<()> {
    let mut bytes = Vec::new();
    io::stdin().take(1_048_577).read_to_end(&mut bytes)?;
    io::stdout().write_all(&bc_team::request(&bytes))
}
