#[cfg(any(windows, test))]
#[path = "../layout.rs"]
mod layout;
#[cfg(any(windows, test))]
#[path = "../transaction.rs"]
mod transaction;

#[cfg(windows)]
fn main() {
    use std::io;
    use std::path::PathBuf;

    let mut args = std::env::args_os().skip(1);
    let required = || io::Error::new(io::ErrorKind::InvalidInput, "missing updater argument");
    let result = (|| {
        let pid = args
            .next()
            .and_then(|arg| arg.to_str()?.parse::<u32>().ok())
            .filter(|pid| *pid != 0)
            .ok_or_else(required)?;
        let stage = PathBuf::from(args.next().ok_or_else(required)?);
        let app = PathBuf::from(args.next().ok_or_else(required)?);
        let result = windows::run(pid, &stage, &app, args);
        if let Err(error) = &result {
            let _ = std::fs::write(stage.join("update-error.txt"), error.to_string());
        }
        result
    })();

    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("PoroL self-update requires Windows");
    std::process::exit(1);
}

#[cfg(windows)]
mod windows {
    use super::{layout, transaction};
    use std::ffi::{c_void, OsString};
    use std::fs::{self, File};
    use std::io;
    use std::path::Path;
    use std::process::Command;

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    fn wait_for_exit(pid: u32) -> io::Result<()> {
        const SYNCHRONIZE: u32 = 0x0010_0000;
        const ERROR_INVALID_PARAMETER: i32 = 87;
        const WAIT_OBJECT_0: u32 = 0;
        const WAIT_TIMEOUT: u32 = 258;

        // Only a synchronization handle is needed. A finished parent may already be gone.
        let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER) {
                Ok(())
            } else {
                Err(error)
            };
        }
        let result = unsafe { WaitForSingleObject(handle, 60_000) };
        let error = io::Error::last_os_error();
        unsafe { CloseHandle(handle) };
        match result {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_TIMEOUT => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "PoroL did not exit",
            )),
            _ => Err(error),
        }
    }

    pub fn run(
        pid: u32,
        stage: &Path,
        app: &Path,
        args: impl Iterator<Item = OsString>,
    ) -> io::Result<()> {
        if !app.is_absolute() || !stage.is_absolute() || !layout::is_app_exe(app) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid updater paths",
            ));
        }
        let install = app.parent().expect("absolute executable has a parent");
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(install.join(".poro-update.lock"))?;
        lock.try_lock().map_err(io::Error::other)?;
        wait_for_exit(pid)?;

        let mut restart = Command::new(app);
        restart.args(args);
        transaction::replace_and_restart(stage, app, || restart.spawn().map(|_| ()))?;
        for name in layout::PAYLOAD_FILES {
            let _ = fs::remove_file(stage.join(name));
        }
        // Windows may keep the running apply-update.exe mapped until this process exits.
        let _ = fs::remove_file(stage.join("apply-update.exe"));
        let _ = fs::remove_dir(stage);
        Ok(())
    }
}
