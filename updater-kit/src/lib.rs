//! Windows updates for PoroL. Network and disk operations are blocking.

use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zip::ZipArchive;

mod layout;
#[cfg(windows)]
use layout::APP_EXE;
#[cfg(any(windows, test))]
use layout::HELPER_EXE;
use layout::{create_work_dir, PAYLOAD_FILES};

pub const FEED_URL: &str = "https://skyraindev.kro.kr:1223/poro-l/latest.json";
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
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let body = get(
        &format!("{FEED_URL}?t={timestamp}"),
        Duration::from_secs(15),
    )?;
    let mut bytes = Vec::new();
    if body.take(MAX_FEED_SIZE + 1).read_to_end(&mut bytes)? as u64 > MAX_FEED_SIZE {
        return Err("update feed is too large".into());
    }
    parse_feed(&bytes, &current)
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
    Ok(version.cmp_precedence(current).is_gt().then_some(info))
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
        .max_redirects(0)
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
    let (base_url, _) = FEED_URL.rsplit_once('/').expect("feed URL has a path");
    let body = get(
        &format!("{base_url}/{}", info.file),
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
        return Err("ZIP must contain exactly the two PoroL executables".into());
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
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        let exe = std::env::current_exe()?;
        if !layout::is_app_exe(&exe) {
            return Err(format!("the running executable must be named {APP_EXE}").into());
        }
        let directory = self.directory.as_ref().expect("staged directory exists");
        let helper = directory.join("apply-update.exe");
        let installed_helper = exe.with_file_name(HELPER_EXE);
        fs::copy(installed_helper, &helper)?;
        Command::new(&helper)
            .arg(std::process::id().to_string())
            .arg(directory)
            .arg(&exe)
            .args(std::env::args_os().skip(1))
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        self.directory.take();
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn apply_and_restart(self) -> Result<()> {
        Err("PoroL self-update requires Windows".into())
    }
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
            ("1.2.0-rc.10", "1.2.0-rc.2", true),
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
        for name in [malicious.as_str(), HELPER_EXE] {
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
