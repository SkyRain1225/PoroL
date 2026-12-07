use crate::layout::{create_work_dir, PAYLOAD_FILES};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

struct Replacement {
    target: PathBuf,
    incoming: PathBuf,
    backup: PathBuf,
    backed_up: bool,
    installed: bool,
}

pub fn replace_and_restart(
    stage: &Path,
    app: &Path,
    mut restart: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    let install = app.parent().expect("executable has an install directory");
    let mut work = None;
    let mut replacements = Vec::new();
    let result = (|| {
        // Prepare on the installation volume so renames never cross volumes.
        let directory = work.insert(create_work_dir(install, ".poro-update")?);
        for (index, name) in PAYLOAD_FILES.iter().enumerate() {
            let target = if index == 0 {
                app.to_owned()
            } else {
                install.join(name)
            };
            let incoming = directory.join(name);
            let backup = directory.join(format!("{name}.old"));
            fs::copy(stage.join(name), &incoming)?;
            replacements.push(Replacement {
                target,
                incoming,
                backup,
                backed_up: false,
                installed: false,
            });
        }
        for file in &mut replacements {
            if !fs::symlink_metadata(&file.target)?.file_type().is_file() {
                return Err(io::Error::other(format!(
                    "installed file is not a regular file: {}",
                    file.target.display()
                )));
            }
            fs::rename(&file.target, &file.backup)?;
            file.backed_up = true;
            fs::rename(&file.incoming, &file.target)?;
            file.installed = true;
        }
        restart()
    })();

    if let Err(update_error) = result {
        let mut rollback_errors = Vec::new();
        for file in replacements.iter().rev().filter(|file| file.backed_up) {
            let restore = (|| {
                if file.installed {
                    // Move it aside rather than deleting the only copy of the new file.
                    fs::rename(&file.target, &file.incoming)?;
                }
                fs::rename(&file.backup, &file.target)
            })();
            if let Err(error) = restore {
                rollback_errors.push(format!("{}: {error}", file.target.display()));
            }
        }
        if !rollback_errors.is_empty() {
            let directory = work.as_ref().expect("backups have a directory");
            return Err(io::Error::other(format!(
                "update failed: {update_error}; rollback failed: {}; files retained in {}",
                rollback_errors.join(", "),
                directory.display()
            )));
        }
        if let Some(directory) = work {
            let _ = fs::remove_dir_all(directory);
        }
        return match restart() {
            Ok(()) => Err(io::Error::other(format!(
                "update failed; restarted previous PoroL: {update_error}"
            ))),
            Err(error) => Err(io::Error::other(format!(
                "update failed: {update_error}; could not restart previous PoroL: {error}"
            ))),
        };
    }

    if let Some(directory) = work {
        let _ = fs::remove_dir_all(directory);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{APP_EXE, HELPER_EXE};

    struct TestDirectory(PathBuf);

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture() -> (TestDirectory, PathBuf, PathBuf) {
        let root = TestDirectory(create_work_dir(&std::env::temp_dir(), "PoroL-rollback").unwrap());
        let stage = root.0.join("stage");
        let install = root.0.join("install");
        fs::create_dir(&stage).unwrap();
        fs::create_dir(&install).unwrap();
        for name in PAYLOAD_FILES {
            fs::write(stage.join(name), b"new").unwrap();
            fs::write(install.join(name), b"old").unwrap();
        }
        (root, stage, install)
    }

    #[test]
    fn restores_both_files_when_restart_fails() {
        let (_root, stage, install) = fixture();
        let mut attempts = 0;
        let result = replace_and_restart(&stage, &install.join(APP_EXE), || {
            attempts += 1;
            let expected: &[u8] = if attempts == 1 { b"new" } else { b"old" };
            for name in PAYLOAD_FILES {
                assert_eq!(fs::read(install.join(name))?, expected);
            }
            if attempts == 1 {
                return Err(io::Error::other("simulated process launch failure"));
            }
            Ok(())
        });
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("restarted previous PoroL"));
        assert_eq!(attempts, 2);
        assert_eq!(fs::read_dir(install).unwrap().count(), 2);
    }

    #[test]
    fn restores_app_after_partial_replacement() {
        let (_root, stage, install) = fixture();
        let app = install.join(APP_EXE);
        fs::remove_file(install.join(HELPER_EXE)).unwrap();
        fs::create_dir(install.join(HELPER_EXE)).unwrap();
        let mut restarted = false;
        let result = replace_and_restart(&stage, &app, || {
            assert_eq!(fs::read(&app)?, b"old");
            restarted = true;
            Ok(())
        });
        assert!(result.is_err());
        assert!(restarted);
        assert!(install.join(HELPER_EXE).is_dir());
        assert_eq!(fs::read_dir(install).unwrap().count(), 2);
    }
}
