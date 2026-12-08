#[cfg(windows)]
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    std::process::exit(1);
}

#[cfg(windows)]
fn run() -> std::io::Result<()> {
    use poro_update::transaction::{apply_after_ready, Installation};
    use std::{
        fs,
        io::{self, Write},
        path::PathBuf,
        process::Command,
    };

    let mut args = std::env::args_os().skip(1);
    let bad = || io::Error::other("invalid updater arguments");
    let mode = args.next().ok_or_else(bad)?;
    let recover = mode == "--recover";
    if !recover && mode != "--apply" {
        return Err(bad());
    }
    let pid = args
        .next()
        .and_then(|a| a.to_str()?.parse::<u32>().ok())
        .ok_or_else(bad)?;
    let stage = PathBuf::from(args.next().ok_or_else(bad)?);
    let app = PathBuf::from(args.next().ok_or_else(bad)?);
    if !stage.is_absolute() || !app.is_absolute() || !poro_update::is_app_exe(&app) {
        return Err(bad());
    }
    let tx = Installation::new(&app);
    let lock = match tx.lock() {
        Err(e) if recover && e.kind() == io::ErrorKind::WouldBlock => {
            // The applying helper already owns rollback and relaunch.
            io::stdout().write_all(b"BUSY\n")?;
            return Ok(());
        }
        result => result?,
    };
    let parent = Parent::open(pid)?;
    if !recover {
        tx.prepare(&stage)?;
    }
    io::stdout().write_all(b"READY\n")?;
    let mut command = Command::new(app);
    command.args(args).stdout(std::process::Stdio::null());
    apply_after_ready(&tx, lock, || parent.wait(), recover, &mut command)?;
    for name in ["PoroL.exe", "poro-updater.exe"] {
        let _ = fs::remove_file(stage.join(name));
    }
    Ok(())
}

#[cfg(windows)]
struct Parent(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl Parent {
    fn open(pid: u32) -> std::io::Result<Self> {
        use std::os::windows::io::FromRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        }
        let h = unsafe { OpenProcess(0x0010_0000, 0, pid) };
        if h.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(unsafe {
            std::os::windows::io::OwnedHandle::from_raw_handle(h)
        }))
    }

    fn wait(&self) -> std::io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn WaitForSingleObject(h: *mut std::ffi::c_void, ms: u32) -> u32;
        }
        if unsafe { WaitForSingleObject(self.0.as_raw_handle(), u32::MAX) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
}
