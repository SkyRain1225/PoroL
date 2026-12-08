use crate::layout::{APP_EXE, PAYLOAD_FILES};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

// Under the installation lock: pending (replacement in progress) -> trial (candidate
// installed). Under the startup lock the first candidate changes trial to attempted
// and holds its file lock until confirmation or process death.
const MARKERS: [&str; 3] = ["pending", "trial", "attempted"];

pub struct Installation {
    install: PathBuf,
    work: PathBuf,
}

impl Installation {
    pub fn new(app: &Path) -> Self {
        let install = app.parent().expect("executable has a parent").to_owned();
        Self {
            work: install.join(".poro-update"),
            install,
        }
    }

    pub fn lock(&self) -> io::Result<File> {
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.install.join(".poro-update.lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        Ok(lock)
    }

    fn active(&self) -> io::Result<bool> {
        for name in MARKERS {
            if self.work.join(name).try_exists()? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn backup(&self, name: &str) -> PathBuf {
        self.work.join(format!("{name}.old"))
    }

    // Leave unknown files alone. A nonempty directory can be reused.
    fn clean(&self) {
        let log = |result: io::Result<()>| {
            if let Err(err) = result {
                if err.kind() != io::ErrorKind::NotFound {
                    let _ = writeln!(io::stderr(), "update cleanup: {err}");
                }
            }
        };
        for name in PAYLOAD_FILES {
            log(fs::remove_file(self.work.join(name)));
            log(fs::remove_file(self.backup(name)));
        }
        log(fs::remove_file(self.work.join("healthy")));
        log(fs::remove_dir(&self.work));
    }

    pub fn prepare(&self, stage: &Path) -> io::Result<()> {
        if self.work.try_exists()? && !fs::symlink_metadata(&self.work)?.is_dir() {
            return Err(io::Error::other("invalid recovery directory"));
        }
        if self.active()? {
            return Err(io::Error::other("update recovery in progress"));
        }
        self.clean();
        fs::create_dir_all(&self.work)?;
        for name in PAYLOAD_FILES {
            let target = self.install.join(name);
            if !fs::symlink_metadata(&target)?.is_file() {
                return Err(io::Error::other("invalid installed executable"));
            }
            for (src, dest) in [
                (stage.join(name), self.work.join(name)),
                (target, self.backup(name)),
            ] {
                let mut out = File::create_new(dest)?;
                io::copy(&mut File::open(src)?, &mut out)?;
                out.sync_all()?;
            }
        }
        Ok(())
    }

    pub fn install(&self) -> io::Result<()> {
        File::create_new(self.work.join("pending"))?.sync_all()?;
        for name in PAYLOAD_FILES {
            fs::rename(self.work.join(name), self.install.join(name))?;
        }
        fs::rename(self.work.join("pending"), self.work.join("trial"))
    }

    pub fn rollback(&self) -> io::Result<()> {
        if self.active()? {
            // Keep recovery idempotent even if interrupted during restoration.
            for marker in ["trial", "attempted"] {
                if self.work.join(marker).try_exists()? {
                    fs::rename(self.work.join(marker), self.work.join("pending"))?;
                    break;
                }
            }
            // A consumed staged file was installed. A consumed backup was already restored.
            for name in PAYLOAD_FILES {
                if !self.work.join(name).try_exists()? && self.backup(name).try_exists()? {
                    fs::rename(self.backup(name), self.install.join(name))?;
                }
            }
            for name in MARKERS {
                match fs::remove_file(self.work.join(name)) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    result => result?,
                }
            }
        }
        self.clean();
        Ok(())
    }

    // Called while the app startup lock is held, before Tauri/plugin initialization.
    pub fn startup(&self) -> io::Result<Startup> {
        match fs::symlink_metadata(&self.work) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Startup::Normal),
            Ok(meta) if !meta.is_dir() => return Ok(Startup::Normal),
            result => {
                result?;
            }
        }
        if self.work.join("pending").try_exists()? {
            return Ok(Startup::Recover);
        }
        let attempted = self.work.join("attempted");
        if let Some(file) = open_marker(&attempted)? {
            return match file.try_lock() {
                Ok(()) => Ok(Startup::Recover),
                Err(std::fs::TryLockError::WouldBlock) => Ok(Startup::Normal), // concurrent launch
                Err(std::fs::TryLockError::Error(e)) => Err(e),
            };
        }
        let trial = self.work.join("trial");
        let Some(file) = open_marker(&trial)? else {
            return Ok(Startup::Normal);
        };
        file.lock()?;
        fs::rename(trial, &attempted)?;
        Ok(Startup::Candidate(Confirmation {
            #[cfg(windows)]
            app: self.install.join(APP_EXE),
            marker: attempted,
            _owner: file,
        }))
    }

    pub fn observe(&self, child: &mut Child) -> io::Result<()> {
        loop {
            // Only the primary instance can remove attempted after it is ready.
            if !self.active()? {
                return if self.work.join("healthy").try_exists()? {
                    Ok(())
                } else {
                    Err(io::Error::other("startup confirmation missing"))
                };
            }
            if let Some(status) = child.try_wait()? {
                if let Some(owner) = open_marker(&self.work.join("attempted"))? {
                    match owner.try_lock() {
                        Err(std::fs::TryLockError::WouldBlock) => (),
                        Err(std::fs::TryLockError::Error(e)) => return Err(e),
                        Ok(()) => {
                            drop(owner);
                            if self.active()? {
                                return Err(io::Error::other(
                                    "primary exited before confirming startup",
                                ));
                            }
                        }
                    }
                } else if self.active()? {
                    return Err(io::Error::other(format!("unconfirmed startup: {status}")));
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn open_marker(path: &Path) -> io::Result<Option<File>> {
    match File::options().read(true).write(true).open(path) {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub enum Startup {
    Normal,
    Candidate(Confirmation),
    Recover,
}

pub struct Confirmation {
    #[cfg(windows)]
    app: PathBuf,
    marker: PathBuf,
    _owner: File,
}

impl Confirmation {
    pub fn confirm(&self) -> io::Result<()> {
        fs::rename(&self.marker, self.marker.with_file_name("healthy"))?;
        #[cfg(windows)]
        crate::helper::cleanup_confirmed(self.app.clone());
        Ok(())
    }
}

// Once READY has been sent, every error including rollback failure reaches spawn.
pub fn apply_after_ready(
    tx: &Installation,
    lock: File,
    wait: impl FnOnce() -> io::Result<()>,
    recover: bool,
    restart: &mut Command,
) -> io::Result<()> {
    let update = wait().and_then(|()| {
        if !recover {
            tx.install()?;
            tx.observe(&mut restart.spawn()?)?;
        }
        Ok(())
    });
    if !recover && update.is_ok() {
        tx.clean();
        return Ok(());
    }

    // A failed restore leaves its journal in place for the next normal launch.
    // Run the known-good backup directly if Windows still denies the overwrite.
    let rollback = tx.rollback();
    drop(lock);
    let mut fallback;
    let command = if let Err(e) = &rollback {
        let _ = writeln!(io::stderr(), "update rollback: {e}");
        let backup = tx.backup(APP_EXE);
        if backup.is_file() {
            fallback = Command::new(backup);
            fallback
                .args(restart.get_args())
                .stdout(std::process::Stdio::null());
            &mut fallback
        } else {
            // The app backup has already been restored. Avoid a recovery loop if
            // only retiring the journal failed.
            restart.env("POROL_RESTORED_APP", "1")
        }
    } else {
        restart
    };
    if let Err(e) = command.spawn() {
        return Err(io::Error::other(format!(
            "relaunch failed: {e}; update: {update:?}; rollback: {rollback:?}"
        )));
    }
    update.and(rollback)
}
