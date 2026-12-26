//! On Windows, a program that reads what botcore prints must not wait for the
//! background worker, which runs on. We build this for Windows and run it in Wine.
#![cfg(windows)]
use std::{
    fs,
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[test]
fn whoever_reads_a_command_isnt_kept_waiting_by_the_worker_it_starts() {
    let home = std::env::temp_dir().join(format!("botcore-pipe-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir(&home).unwrap();
    let run = |words: &'static str| {
        let home = home.clone();
        let (done, wait) = mpsc::channel();
        thread::spawn(move || {
            let out = Command::new(env!("CARGO_BIN_EXE_botcore"))
                .args(words.split(' '))
                .env("USERPROFILE", home)
                .output()
                .unwrap();
            done.send((out.status.success(), out.stdout)).unwrap();
        });
        wait.recv_timeout(Duration::from_secs(15))
    };
    let new = run("--bot new snow-bot Town Friday snowfall at-least 5 inches");
    let began = Instant::now();
    // The worker is stopped before anything can fail, so it's never left behind.
    let stopped = run("--bot stop snow-bot");
    let (well, said) = new.expect("the worker kept the pipe open");
    assert!(
        well && !said.is_empty() && stopped.unwrap().0,
        "{:?}",
        began.elapsed()
    );
    let _ = fs::remove_dir_all(&home);
}
