//! Windows updates for PoroL. Network and disk operations are blocking.

use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zip::ZipArchive;

#[cfg(windows)]
mod helper;
#[cfg(windows)]
pub use helper::dispatch_helper;
mod layout;
#[cfg(any(windows, test))]
pub mod transaction;
#[cfg(windows)]
pub use layout::is_app_exe;
mod signature;
#[cfg(windows)]
use layout::APP_EXE;
use layout::{create_work_dir, PAYLOAD_FILES};
pub use signature::verify_feed_signature;

pub const FEED_URL: &str =
    "https://github.com/SkyRain1225/PoroL/releases/latest/download/latest.json";
const DOWNLOAD_URL: &str = "https://github.com/SkyRain1225/PoroL/releases/download";
const MAX_FEED_SIZE: u64 = 64 * 1024;
const MAX_PACKAGE_SIZE: u64 = 256 * 1024 * 1024;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub file: String,
    pub sha256: String,
    pub notes: String,
}

/// Returns an available update. Use `try_check` to distinguish errors.
pub fn check(current_version: &str) -> Option<UpdateInfo> {
    try_check(current_version).ok().flatten()
}

pub fn try_check(current_version: &str) -> Result<Option<UpdateInfo>> {
    let current = Version::parse(current_version)?;
    let key = signature::embedded_key()?;
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let bytes = read_metadata(&format!("{FEED_URL}?t={timestamp}"))?;
    let sig = read_metadata(&format!("{FEED_URL}.sig?t={timestamp}"))?;
    signature::verify(&key, &bytes, &sig)?;
    parse_feed(&bytes, &current)
}

fn read_metadata(url: &str) -> Result<Vec<u8>> {
    let body = get(url, Duration::from_secs(15))?;
    let mut bytes = Vec::new();
    if body.take(MAX_FEED_SIZE + 1).read_to_end(&mut bytes)? as u64 > MAX_FEED_SIZE {
        return Err("update feed is too large".into());
    }
    Ok(bytes)
}

fn parse_feed(bytes: &[u8], current: &Version) -> Result<Option<UpdateInfo>> {
    let json: Value = serde_json::from_slice(bytes)?;
    let field = |name: &str| {
        json[name]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("missing or invalid feed field: {name}"))
    };
    let info = UpdateInfo {
        version: field("version")?,
        file: field("file")?,
        sha256: field("sha256")?,
        notes: field("notes")?,
    };
    let version = validate_info(&info)?;
    Ok((version.pre.is_empty() && version.cmp_precedence(current).is_gt()).then_some(info))
}

fn validate_info(info: &UpdateInfo) -> Result<Version> {
    let version = Version::parse(&info.version)?;
    if info.file != format!("PoroL-{version}.zip") {
        return Err("invalid package filename".into());
    }
    if info.sha256.len() != 64 || !info.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid SHA-256 digest".into());
    }
    Ok(version)
}

fn get(url: &str, timeout: Duration) -> Result<impl Read> {
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_global(Some(timeout))
        .build();
    let agent: ureq::Agent = config.into();
    let response = agent.get(url).header("Cache-Control", "no-cache").call()?;
    if !response.status().is_success() {
        return Err(format!("unexpected HTTP status {}", response.status()).into());
    }
    Ok(response.into_body().into_reader())
}

/// An extracted, hash-verified update. Dropping it discards the staged files.
pub struct StagedUpdate {
    directory: Option<PathBuf>,
}

pub fn download_and_stage(info: &UpdateInfo) -> Result<StagedUpdate> {
    validate_info(info)?;
    let directory = create_work_dir(&std::env::temp_dir(), "PoroL-update")?;
    let staged = StagedUpdate {
        directory: Some(directory.clone()),
    };
    let body = get(
        &format!("{DOWNLOAD_URL}/v{}/{}", info.version, info.file),
        Duration::from_secs(180),
    )?;
    let archive_path = directory.join("package.zip");
    let mut archive = File::create_new(&archive_path)?;
    if io::copy(&mut body.take(MAX_PACKAGE_SIZE + 1), &mut archive)? > MAX_PACKAGE_SIZE {
        return Err("downloaded ZIP is too large".into());
    }
    drop(archive);
    let mut archive = File::open(&archive_path)?;
    verify_hash(&mut archive, &info.sha256)?;
    archive.rewind()?;
    extract(archive, &directory)?;
    fs::remove_file(archive_path)?;
    Ok(staged)
}

fn verify_hash(mut input: impl Read, expected: &str) -> Result<()> {
    let mut digest = Sha256::new();
    let mut buffer = [0; 32 * 1024];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    if !format!("{:x}", digest.finalize()).eq_ignore_ascii_case(expected) {
        return Err("package SHA-256 mismatch".into());
    }
    Ok(())
}

fn extract(archive: impl Read + Seek, directory: &Path) -> Result<()> {
    let mut archive = ZipArchive::new(archive)?;
    if archive.len() != PAYLOAD_FILES.len() {
        return Err("ZIP must contain only PoroL.exe".into());
    }
    let mut remaining = MAX_PACKAGE_SIZE;
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let name = entry.name();
        if entry.enclosed_name().is_none()
            || !PAYLOAD_FILES.contains(&name)
            || !entry.is_file()
            || entry.is_symlink()
        {
            return Err(format!("invalid ZIP entry: {name}").into());
        }
        if entry.size() == 0 || entry.size() > remaining {
            return Err(format!("invalid ZIP entry size: {name}").into());
        }
        let mut file = File::create_new(directory.join(name))?;
        let expected_size = entry.size();
        let copied = io::copy(&mut entry.take(expected_size + 1), &mut file)?;
        if copied != expected_size {
            return Err("ZIP entry size mismatch".into());
        }
        remaining -= copied;
    }
    Ok(())
}

impl StagedUpdate {
    /// Starts the helper. On success the caller must promptly exit PoroL.
    #[cfg(windows)]
    pub fn apply_and_restart(mut self) -> Result<()> {
        let exe = std::env::current_exe()?;
        if !layout::is_app_exe(&exe) {
            return Err(format!("the running executable must be named {APP_EXE}").into());
        }
        let directory = self.directory.as_ref().expect("staged directory exists");
        start_helper(&exe, directory, &exe, false)?;
        self.directory.take();
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn apply_and_restart(self) -> Result<()> {
        Err("PoroL self-update requires Windows".into())
    }
}

#[cfg(windows)]
fn start_helper(app: &Path, stage: &Path, source: &Path, recover: bool) -> io::Result<()> {
    use std::io::{BufRead, BufReader};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let copies = helper::Copies::lock(app)?;
    let helper = copies.copy(source)?;
    let log = File::create(stage.join("update-error.txt"))?;
    let mut child = Command::new(helper)
        .arg(if recover { "--recover" } else { "--apply" })
        .arg(std::process::id().to_string())
        .arg(stage)
        .arg(app)
        .args(std::env::args_os().skip(1))
        .env_remove("POROL_RESTORED_APP")
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(log)
        .spawn()?;
    drop(copies);
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line)?;
    if line.trim_end() == "READY" || (recover && line.trim_end() == "BUSY") {
        return Ok(());
    }
    let status = child.wait()?;
    Err(io::Error::other(format!(
        "updater preflight failed ({status}): {}",
        fs::read_to_string(stage.join("update-error.txt")).unwrap_or_default()
    )))
}

#[cfg(windows)]
pub fn request_recovery(app: &Path) -> io::Result<()> {
    let stage = create_work_dir(&std::env::temp_dir(), "PoroL-recovery")?;
    let backup = app.with_file_name(".poro-update").join("PoroL.exe.old");
    let source = if backup.try_exists()? {
        backup
    } else {
        app.to_owned()
    };
    start_helper(app, &stage, &source, true)
}

impl Drop for StagedUpdate {
    fn drop(&mut self) {
        if let Some(directory) = &self.directory {
            let _ = fs::remove_dir_all(directory);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    #[test]
    fn compares_semver_precedence() {
        for (published, installed, newer) in [
            ("1.10.0", "1.9.0", true),
            ("1.2.0", "1.2.0-rc.1", true),
            ("1.2.0-rc.10", "1.2.0-rc.2", false),
            ("1.2.0-rc.1", "1.2.0", false),
            ("1.2.0+b", "1.2.0+a", false),
            ("1.2.0", "1.2.0", false),
            ("1.0.0", "2.0.0", false),
        ] {
            let feed = serde_json::json!({
                "version": published, "file": format!("PoroL-{published}.zip"),
                "sha256": "a".repeat(64), "notes": "release",
            });
            assert_eq!(
                parse_feed(
                    &feed.to_string().into_bytes(),
                    &Version::parse(installed).unwrap()
                )
                .unwrap()
                .is_some(),
                newer,
                "{published} vs {installed}"
            );
        }
    }

    #[test]
    fn rejects_mismatched_hash() {
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        verify_hash(&b"abc"[..], expected).unwrap();
        assert!(verify_hash(&b"abd"[..], expected).is_err());
    }

    #[test]
    fn accepts_only_the_single_app_payload() {
        for (names, accepted) in [
            (vec!["PoroL.exe"], true),
            (vec!["other.exe"], false),
            (vec!["PoroL.exe", "poro-updater.exe"], false),
        ] {
            let directory = create_work_dir(&std::env::temp_dir(), "PoroL-zip-test").unwrap();
            let _cleanup = StagedUpdate {
                directory: Some(directory.clone()),
            };
            let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for name in names {
                writer
                    .start_file(name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(b"payload").unwrap();
            }
            let mut archive = writer.finish().unwrap();
            archive.rewind().unwrap();
            assert_eq!(extract(archive, &directory).is_ok(), accepted);
            assert_eq!(directory.join("PoroL.exe").exists(), accepted);
        }
    }

    #[test]
    fn rejects_zip_path_traversal() {
        let directory = create_work_dir(&std::env::temp_dir(), "PoroL-zip-test").unwrap();
        let _cleanup = StagedUpdate {
            directory: Some(directory.clone()),
        };
        let outside = directory.with_extension("escaped");
        let stage = directory.join("stage");
        fs::create_dir(&stage).unwrap();
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let malicious = format!("../../{}", outside.file_name().unwrap().to_str().unwrap());
        {
            let name = malicious.as_str();
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"payload").unwrap();
        }
        let mut archive = writer.finish().unwrap();
        archive.rewind().unwrap();
        assert!(extract(archive, &stage)
            .unwrap_err()
            .to_string()
            .contains("invalid ZIP entry"));
        assert!(!outside.exists());
        assert_eq!(fs::read_dir(stage).unwrap().count(), 0);
    }
}
