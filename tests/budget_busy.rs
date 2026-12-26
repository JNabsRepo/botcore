//! Regression for the parallel-suite `BUSY` in tests/replay_guide.rs using
//! controlled interleaving. No sleeps, no timeouts raised, no machine load.
//!
//! Finding. The writer lock is a `flock` on `writer.lock`, held through one
//! open file description. When any other thread of the same process forks a
//! child, the child receives a duplicate of every open descriptor, including
//! a held writer lock, and keeps it until its `exec` closes it. Without an
//! explicit unlock the lock outlives the call or worker. A local caller then
//! sees a held lock with no ready worker and is refused with `BUSY` before
//! anything is read or written. The test binary for replay_guide.rs runs its
//! tests on parallel threads: the other tests spawn `botcore` processes while
//! `read_only_changes_and_receipt_only_actor` makes in-process Core calls.
//!
//! Here the fork is held between fork and exec by a pipe, so the window is
//! opened and closed on demand rather than hoped for.
use serde_json::{Value as V, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{PipeWriter, Read, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
};

unsafe extern "C" {
    fn read(fd: i32, buf: *mut u8, count: usize) -> isize;
    fn write(fd: i32, buf: *const u8, count: usize) -> isize;
}

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "budget busy {label} {} {:?}",
            std::process::id(),
            thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn root(&self) -> PathBuf {
        self.0.join("home")
    }
}

fn call(core: &botcore::Core, op: &str, project: Option<&str>, key: &str, args: V) -> V {
    let mut q = json!({"api":1,"op":op,"request_id":format!("rq-{key}"),"key":key,"args":args});
    if let Some(p) = project {
        q["project"] = json!(p);
    }
    core.call(op, q)
}
fn planned(core: &botcore::Core, op: &str, project: Option<&str>, key: &str, args: V) -> V {
    let mut preview = json!({"operation":op,"target":"practice-root","proposed":args});
    if project.is_some() {
        preview["target"] = json!("R1");
        preview["base"] = json!(1);
    }
    let plan = call(
        core,
        "plan.create",
        project,
        &format!("plan-{key}"),
        preview,
    );
    assert_eq!(plan["status"], "ok", "{plan}");
    let mut q = json!({"api":1,"op":op,"request_id":format!("rq-{key}"),"key":key,"args":args,
        "plan":plan["result"]["plan"]});
    if let Some(p) = project {
        q["project"] = json!(p);
        q["expected_rev"] = json!(1);
    }
    core.call(op, q)
}

/// A fresh owner home with one continuous practice project, ready to start.
fn project(root: &Path) -> (botcore::Core, String, V, V) {
    let core = botcore::Core::owner(root);
    let boot = call(
        &core,
        "access.bootstrap",
        None,
        "boot",
        json!({"root":"practice-root","policy":"practice"}),
    );
    assert_eq!(boot["status"], "ok", "{boot}");
    let p = planned(
        &core,
        "project.create",
        None,
        "create",
        json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}),
    );
    assert_eq!(p["status"], "ok", "{p}");
    let r = &p["result"];
    (
        core,
        r["project"].as_str().unwrap().to_owned(),
        r["revision"].clone(),
        r["worker_grant"].clone(),
    )
}

/// Open the lock file the way Core does and ask for the lock without waiting.
fn lock_is_free(root: &Path) -> bool {
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("writer.lock"))
        .unwrap();
    match f.try_lock() {
        Ok(()) => true,
        Err(fs::TryLockError::WouldBlock) => false,
        Err(e) => panic!("{e:?}"),
    }
}

/// Fork a child of this process that stops between fork and exec. It says
/// it exists on `forked`, then waits for one byte on `release`. Every
/// descriptor open in this process at the fork, including any held writer
/// lock, stays duplicated in the child until that byte arrives.
struct Fork {
    spawner: thread::JoinHandle<Child>,
    release: PipeWriter,
}
fn fork_and_hold() -> Fork {
    let (release_r, release_w) = std::io::pipe().unwrap();
    let (mut forked_r, forked_w) = std::io::pipe().unwrap();
    let (rr, fw) = (release_r.as_raw_fd(), forked_w.as_raw_fd());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_botcore"));
    cmd.arg("--help")
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: only async-signal-safe read and write on descriptors that are
    // open in the child; no allocation, no locks.
    unsafe {
        cmd.pre_exec(move || {
            let mut b = [1u8];
            while write(fw, b.as_ptr(), 1) < 0 {}
            loop {
                match read(rr, b.as_mut_ptr(), 1) {
                    1 | 0 => return Ok(()),
                    _ => continue,
                }
            }
        });
    }
    // std waits in spawn until the child execs, so spawn on its own thread.
    let spawner = thread::spawn(move || {
        let child = cmd.spawn().unwrap();
        drop((release_r, forked_w));
        child
    });
    let mut b = [0u8];
    // Blocks until the child exists. Its descriptor table is now a copy.
    forked_r.read_exact(&mut b).unwrap();
    Fork {
        spawner,
        release: release_w,
    }
}
impl Fork {
    fn release(mut self) {
        self.release.write_all(&[1]).unwrap();
        let mut child = self.spawner.join().unwrap();
        assert!(child.wait().unwrap().success());
    }
}

#[test]
fn stopped_writer_releases_its_lock_even_while_a_fork_is_blocked() {
    let h = Home::new("fork");
    let root = h.root();
    let (core, id, revision, grant) = project(&root);
    assert!(lock_is_free(&root));

    // 1. A real Core writer: a foreground worker running on its own thread.
    let worker = {
        let (root, id, revision, grant) = (root.clone(), id.clone(), revision, grant);
        thread::spawn(move || {
            let core = botcore::Core::owner(&root);
            planned(
                &core,
                "run.start",
                Some(&id),
                "start",
                json!({"revision":revision,"mode":"continuous","launch":"foreground","clock":"practice","worker_grant":grant}),
            )
        })
    };
    // Wait for the worker's ready marker by reading the mailbox state, not a clock.
    let mut observed = V::Null;
    for _ in 0..1_000_000 {
        if let Ok(b) = fs::read(root.join("ready"))
            && let Ok(v) = serde_json::from_slice::<V>(&b)
        {
            observed = v;
            break;
        }
        thread::yield_now();
    }
    assert_eq!(
        observed["project"],
        id.as_str(),
        "worker never became ready"
    );
    assert!(!lock_is_free(&root), "the worker holds the writer lock");

    // 2. Another thread forks while the worker holds the lock. The child
    //    now holds a duplicate of the worker's locked descriptor.
    let fork = fork_and_hold();

    // 3. Stop the worker. Its own descriptor closes when it returns, but the
    //    stop request itself waits for the lock, so stop on another thread and
    //    observe from here.
    let stopper = {
        let root = root.clone();
        let id = id.clone();
        thread::spawn(move || {
            let core = botcore::Core::owner(&root);
            call(
                &core,
                "run.stop",
                Some(&id),
                "stop",
                json!({"run":"run-1","reason":"test-stop"}),
            )
        })
    };
    let started = worker.join().unwrap();
    assert_eq!(started["status"], "ok", "{started}");
    assert!(
        !root.join("ready").exists(),
        "the stopped worker removed ready"
    );

    // 4. The worker has returned, but the child still has the descriptor.
    //    Finish the stop reply's own lock check before our next request.
    let stopped = stopper.join().unwrap();

    // 5. The exact operation that failed in replay_guide.rs line 139.
    let a = json!({"subject":"read","reason":"resume","change":{"project":id,"operations":["project.open","record.get"]}});
    let plan = call(
        &core,
        "plan.create",
        Some(&id),
        "plan-read",
        json!({"target":"R1","base":1,"operation":"access.change","proposed":a}),
    );

    // 6. Let the child exec. Exec closes the inherited descriptor.
    fork.release();
    assert_eq!(plan["status"], "ok", "{plan}");
    assert_eq!(stopped["status"], "ok", "{stopped}");
    assert_eq!(stopped["result"]["state"], "Stopped");
    assert!(lock_is_free(&root));

    // 7. The identical request with the same key reopens the same plan.
    let repeated = call(
        &core,
        "plan.create",
        Some(&id),
        "plan-read",
        json!({"target":"R1","base":1,"operation":"access.change","proposed":a}),
    );
    assert_eq!(repeated["result"], plan["result"], "{repeated}");
    let full = core.call(
        "access.change",
        json!({"api":1,"op":"access.change","request_id":"read","key":"read",
        "project":id,"args":a,"expected_rev":1,"plan":plan["result"]["plan"]}),
    );
    assert_eq!(full["status"], "ok", "{full}");
    let again = core.call(
        "access.change",
        json!({"api":1,"op":"access.change","request_id":"read-again","key":"read",
        "project":id,"args":a,"expected_rev":1,"plan":plan["result"]["plan"]}),
    );
    assert_eq!(again["status"], "ok", "{again}");
    assert_eq!(
        again["result"], full["result"],
        "same key returns the original result"
    );
}

#[test]
fn genuine_contention_keeps_the_fence_and_discloses_an_identical_retry() {
    let home = Home::new("contended");
    let root = home.root();
    let (core, id, _, _) = project(&root);
    let lock = File::open(root.join("writer.lock")).unwrap();
    lock.try_lock().unwrap();
    let request = json!({"target":"R1","base":1,"operation":"access.change",
        "proposed":{"subject":"read","reason":"resume",
            "change":{"project":id,"operations":["project.open","record.get"]}}});
    let plan = || call(&core, "plan.create", Some(&id), "same-key", request.clone());
    let blocked = plan();
    assert_eq!(blocked["status"], "rejected");
    assert_eq!(blocked["error"]["code"], "BUSY");
    assert_eq!(blocked["error"]["retry"], "same");
    assert!(
        blocked["error"]["message"]
            .as_str()
            .unwrap()
            .contains("same key")
    );
    assert!(!lock_is_free(&root));
    assert_eq!(fs::read_dir(root.join("requests")).unwrap().count(), 0);
    lock.unlock().unwrap();
    let result = plan();
    assert_eq!(result["status"], "ok", "{result}");
    assert_eq!(plan()["result"], result["result"]);
}
