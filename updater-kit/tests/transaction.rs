#![cfg(windows)]

use poro_update::transaction::{Installation, Startup};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

const HELPER: &str = env!("CARGO_BIN_EXE_poro-updater");
const APP: &str = "PoroL.exe";
const UPDATER: &str = "poro-updater.exe";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "poro-test-{}-{}-{:?}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("stage")).unwrap();
        for name in [APP, UPDATER] {
            fs::write(root.join(name), b"old").unwrap();
            fs::write(root.join("stage").join(name), b"new").unwrap();
        }
        Self(root)
    }

    fn tx(&self) -> Installation {
        Installation::new(&self.0.join(APP))
    }

    fn prepare(&self) {
        self.tx().prepare(&self.0.join("stage")).unwrap();
    }

    fn helper(&self, pid: u32) -> Child {
        Command::new(HELPER)
            .arg("--apply")
            .arg(pid.to_string())
            .arg(self.0.join("stage"))
            .arg(self.0.join(APP))
            .args(["--exact", "fixture_app"])
            .env("PORO_TEST_ROOT", &self.0)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait_for(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "timed out waiting for fixture"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn helper_refuses_handoff_on_lock_contention_open_or_staging_failure() {
    let f = Fixture::new();
    let assert_refused = || {
        let mut child = f.helper(std::process::id());
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        if !line.is_empty() {
            child.kill().unwrap();
        }
        assert!(!child.wait().unwrap().success());
        assert!(line.is_empty());
        assert_eq!(fs::read(f.0.join(APP)).unwrap(), b"old");
    };
    let held = f.tx().lock().unwrap();
    assert_refused();
    drop(held);
    let lock = f.0.join(".poro-update.lock");
    fs::remove_file(&lock).unwrap();
    fs::create_dir(&lock).unwrap();
    assert_refused();
    fs::remove_dir(lock).unwrap();
    fs::remove_file(f.0.join("stage").join(UPDATER)).unwrap();
    assert_refused();
}

#[test]
fn unexpected_file_survives_two_successful_updates_and_quick_graceful_exit() {
    let f = Fixture::new();
    let tx = f.tx();
    assert!(matches!(tx.startup().unwrap(), Startup::Normal));
    let work = f.0.join(".poro-update");
    fs::create_dir(&work).unwrap();
    fs::write(work.join("notes"), b"keep").unwrap();
    for _ in 0..2 {
        f.prepare();
        tx.install().unwrap();
        let Startup::Candidate(owner) = tx.startup().unwrap() else {
            panic!()
        };
        assert!(matches!(tx.startup().unwrap(), Startup::Normal));
        // Graceful Exit uses the same explicit confirmation as the Ready timer.
        owner.confirm().unwrap();
        drop(owner);
        let mut child = zero_exit();
        tx.observe(&mut child).unwrap();
        child.wait().unwrap();
        assert!(matches!(tx.startup().unwrap(), Startup::Normal));
    }
    assert_eq!(fs::read(work.join("notes")).unwrap(), b"keep");
}

fn zero_exit() -> Child {
    Command::new("cmd.exe")
        .args(["/d", "/c", "exit 0"])
        .spawn()
        .unwrap()
}

#[test]
fn forwarding_child_exits_zero_then_unconfirmed_primary_dies() {
    let f = Fixture::new();
    let tx = f.tx();
    f.prepare();
    tx.install().unwrap();
    let Startup::Candidate(owner) = tx.startup().unwrap() else {
        panic!()
    };
    let mut secondary = zero_exit();
    assert!(secondary.wait().unwrap().success());
    thread::scope(|scope| {
        let observer = scope.spawn(|| tx.observe(&mut secondary));
        thread::sleep(Duration::from_millis(250));
        assert!(!observer.is_finished());
        assert_eq!(
            fs::read(f.0.join(".poro-update/PoroL.exe.old")).unwrap(),
            b"old"
        );
        drop(owner);
        assert!(observer.join().unwrap().is_err());
    });
    tx.rollback().unwrap();
    for name in [APP, UPDATER] {
        assert_eq!(fs::read(f.0.join(name)).unwrap(), b"old");
    }
}

#[test]
fn interrupted_partial_pair_restores_only_overwritten_file() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    let tx = f.tx();
    f.prepare();
    let _mapped = File::options()
        .read(true)
        .share_mode(1)
        .open(f.0.join(APP))
        .unwrap();
    assert!(tx.install().is_err());
    assert!(matches!(tx.startup().unwrap(), Startup::Recover));
    tx.rollback().unwrap();
    for name in [APP, UPDATER] {
        assert_eq!(fs::read(f.0.join(name)).unwrap(), b"old");
    }
}

// The same test executable serves as the two app versions. Only the old image
// carries a trailer. The processes use the production startup/recovery entry points.
#[test]
fn fixture_app() {
    let Some(root) = std::env::var_os("PORO_TEST_ROOT").map(PathBuf::from) else {
        return;
    };
    let app = std::env::current_exe().unwrap();
    match Installation::new(&app).startup().unwrap() {
        Startup::Recover => poro_update::request_recovery(&app).unwrap(),
        Startup::Candidate(owner) => {
            fs::write(root.join("candidate"), []).unwrap();
            if root.join("confirm").exists() {
                owner.confirm().unwrap();
                return;
            }
            wait_for(|| root.join("crash").exists());
            std::process::exit(7);
        }
        Startup::Normal => {
            assert!(fs::read(app).unwrap().ends_with(b"old-version"));
            fs::write(root.join("restored"), []).unwrap();
        }
    }
}

#[test]
fn killed_helper_and_crashing_candidate_recover_on_ordinary_launch() {
    let f = Fixture::new();
    let app = f.0.join(APP);
    let stage = f.0.join("stage");
    let harness = std::env::current_exe().unwrap();
    fs::copy(&harness, &app).unwrap();
    File::options()
        .append(true)
        .open(&app)
        .unwrap()
        .write_all(b"old-version")
        .unwrap();
    fs::copy(&harness, stage.join(APP)).unwrap();
    fs::copy(HELPER, f.0.join(UPDATER)).unwrap();

    let mut helper = start_install(&f);
    wait_for(|| f.0.join("candidate").exists());
    helper.kill().unwrap();
    helper.wait().unwrap();
    fs::write(f.0.join("crash"), []).unwrap();
    wait_for(|| matches!(f.tx().startup(), Ok(Startup::Recover)));
    let status = Command::new(&app)
        .args(["--exact", "fixture_app"])
        .env("PORO_TEST_ROOT", &f.0)
        .status()
        .unwrap();
    assert!(status.success());
    wait_for(|| f.0.join("restored").exists());
    assert_eq!(
        fs::metadata(f.0.join(UPDATER)).unwrap().len(),
        fs::metadata(Path::new(HELPER)).unwrap().len()
    );
}

fn start_install(f: &Fixture) -> Child {
    let mut parent = Command::new("cmd.exe")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut helper = f.helper(parent.id());
    let mut line = String::new();
    BufReader::new(helper.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line.trim_end(), "READY");
    parent.kill().unwrap();
    parent.wait().unwrap();
    helper
}

#[test]
fn confirmed_primary_commits_despite_cleanup_failure() {
    let f = Fixture::new();
    let stage = f.0.join("stage");
    fs::copy(std::env::current_exe().unwrap(), stage.join(APP)).unwrap();
    let work = f.0.join(".poro-update");
    fs::create_dir(&work).unwrap();
    fs::write(work.join("notes"), b"keep").unwrap();
    fs::write(f.0.join("confirm"), []).unwrap();
    let mut helper = start_install(&f);
    wait_for(|| helper.try_wait().unwrap().is_some());
    assert!(helper.wait().unwrap().success());
    assert!(f.0.join("candidate").exists());
    assert_eq!(fs::read(work.join("notes")).unwrap(), b"keep");
    assert!(!work.join("PoroL.exe.old").exists());
    assert!(!work.join("poro-updater.exe.old").exists());
}
