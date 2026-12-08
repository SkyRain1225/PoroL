use crate::layout::HELPER_EXE;
use std::{
    fs::{self, File},
    io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub fn dispatch_helper() {
    let mut args = std::env::args_os().skip(1);
    let recover = match args.next().as_deref().and_then(|a| a.to_str()) {
        Some("--apply") => false,
        Some("--recover") => true,
        _ => return,
    };
    if !std::env::current_exe()
        .ok()
        .as_deref()
        .is_some_and(|exe| exe.file_name() == Some(HELPER_EXE.as_ref()))
    {
        return;
    }
    match run(recover, args) {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

// Separate from the journal so prepare and rollback never retire a live helper.
// Serialize copy/spawn against cleanup. Recovery can run alongside an applying helper.
pub(crate) struct Copies {
    root: PathBuf,
    _lock: File,
}

fn plain_directory(path: &Path) -> io::Result<bool> {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let meta = fs::symlink_metadata(path)?;
    Ok(meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
}

impl Copies {
    pub(crate) fn lock(app: &Path) -> io::Result<Self> {
        let root = app.with_file_name(".poro-helpers");
        fs::create_dir_all(&root)?;
        if !plain_directory(&root)? {
            return Err(io::Error::other("invalid helper directory"));
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("copies.lock"))?;
        lock.lock()?;
        Ok(Self { root, _lock: lock })
    }

    pub(crate) fn copy(&self, source: &Path) -> io::Result<PathBuf> {
        for index in 0u64.. {
            let dir = self.root.join(index.to_string());
            match fs::create_dir(&dir) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                result => result?,
            }
            let path = dir.join(HELPER_EXE);
            fs::copy(source, &path)?;
            return Ok(path);
        }
        unreachable!()
    }

    fn clean(&self) -> bool {
        let mut busy = false;
        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(index) = name.to_str().and_then(|s| s.parse::<u64>().ok()) else {
                    continue;
                };
                if name != index.to_string().as_str()
                    || !plain_directory(&entry.path()).unwrap_or(false)
                {
                    continue;
                }
                let dir = entry.path();
                if let Err(e) = fs::remove_file(dir.join(HELPER_EXE)) {
                    busy |= matches!(e.raw_os_error(), Some(5 | 32));
                }
                let _ = fs::remove_dir(dir);
            }
        }
        busy
    }
}

pub(crate) fn cleanup_confirmed(app: PathBuf) {
    let _ = fs::remove_file(app.with_file_name("poro-updater.exe"));
    let journal = app.with_file_name(".poro-update");
    if plain_directory(&journal).unwrap_or(false) {
        for name in ["poro-updater.exe", "poro-updater.exe.old"] {
            let _ = fs::remove_file(journal.join(name));
        }
    }
    let Ok(copies) = Copies::lock(&app) else {
        return;
    };
    if copies.clean() {
        // Windows releases the image after the observing helper exits.
        let _ = std::thread::Builder::new().spawn(move || {
            for _ in 0..30 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if !copies.clean() {
                    break;
                }
            }
        });
    }
}

fn run(recover: bool, mut args: impl Iterator<Item = std::ffi::OsString>) -> std::io::Result<()> {
    use crate::transaction::{apply_after_ready, Installation};
    use std::{
        fs,
        io::{self, Write},
        path::PathBuf,
        process::Command,
    };

    let bad = || io::Error::other("invalid updater arguments");
    let pid = args
        .next()
        .and_then(|a| a.to_str()?.parse::<u32>().ok())
        .ok_or_else(bad)?;
    let stage = PathBuf::from(args.next().ok_or_else(bad)?);
    let app = PathBuf::from(args.next().ok_or_else(bad)?);
    if !stage.is_absolute() || !app.is_absolute() || !crate::is_app_exe(&app) {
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
    let _ = fs::remove_file(stage.join(crate::layout::APP_EXE));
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
