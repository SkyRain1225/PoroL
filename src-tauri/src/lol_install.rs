use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

const DEFAULT_DIR: &str = r"C:\Riot Games\League of Legends";
const RIOT_METADATA: &str =
    "Riot Games/Metadata/league_of_legends.live/league_of_legends.live.product_settings.yaml";
const REFRESH_INTERVAL: Duration = Duration::from_secs(5);

fn is_install(folder: &Path) -> bool {
    folder.is_absolute() && folder.is_dir() && folder.join("LeagueClient.exe").is_file()
}

fn parse_install_folder(yaml: &str) -> Option<PathBuf> {
    // Riot writes this field as a top-level, single-line YAML scalar.
    let value = yaml
        .trim_start_matches('\u{feff}')
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim_end() == "product_install_full_path").then(|| value.trim_start())
        })?;
    let folder = match value.as_bytes().first()? {
        b'"' => {
            let mut scalar = serde_json::Deserializer::from_str(value).into_iter::<String>();
            let folder = scalar.next()?.ok()?;
            valid_scalar_suffix(&value[scalar.byte_offset()..]).then_some(folder)?
        }
        b'\'' => {
            let mut rest = &value[1..];
            let mut folder = String::new();
            loop {
                let (part, suffix) = rest.split_once('\'')?;
                folder.push_str(part);
                if let Some(next) = suffix.strip_prefix('\'') {
                    folder.push('\'');
                    rest = next;
                } else {
                    break valid_scalar_suffix(suffix).then_some(folder)?;
                }
            }
        }
        _ => {
            let comment = value.char_indices().find_map(|(index, ch)| {
                (ch == '#' && (index == 0 || value[..index].ends_with(char::is_whitespace)))
                    .then_some(index)
            });
            value[..comment.unwrap_or(value.len())]
                .trim_end()
                .to_owned()
        }
    };
    (!folder.is_empty()).then(|| PathBuf::from(folder))
}

fn valid_scalar_suffix(suffix: &str) -> bool {
    let trimmed = suffix.trim_start();
    trimmed.is_empty() || (trimmed.len() < suffix.len() && trimmed.starts_with('#'))
}

fn resolve(metadata: Option<&Path>, default: &Path) -> PathBuf {
    metadata
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|yaml| parse_install_folder(&yaml))
        .filter(|folder| is_install(folder))
        .unwrap_or_else(|| default.to_owned())
}

pub(crate) struct LolInstall {
    metadata: Option<PathBuf>,
    cached: Mutex<Option<(Instant, PathBuf)>>,
}

impl LolInstall {
    pub(crate) fn new() -> Self {
        Self {
            metadata: std::env::var_os("PROGRAMDATA")
                .map(|dir| PathBuf::from(dir).join(RIOT_METADATA)),
            cached: Mutex::new(None),
        }
    }

    pub(crate) fn folder(&self) -> PathBuf {
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((time, folder)) = &*cached
            && time.elapsed() < REFRESH_INTERVAL
        {
            return folder.clone();
        }
        let folder = resolve(self.metadata.as_deref(), Path::new(DEFAULT_DIR));
        *cached = Some((Instant::now(), folder.clone()));
        folder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_riot_metadata_with_spaces_korean_and_yaml_quotes() {
        for (yaml, expected) in [
            (
                "\u{feff}locale: ko_KR\r\nproduct_install_full_path: D:/게임 폴더/League # comment\r\n",
                "D:/게임 폴더/League",
            ),
            (
                r#"product_install_full_path: "D:\\게임 폴더\\League #1" # comment"#,
                r"D:\게임 폴더\League #1",
            ),
            (
                r"product_install_full_path: 'D:\게임 폴더\League''s' # team's folder",
                r"D:\게임 폴더\League's",
            ),
        ] {
            assert_eq!(parse_install_folder(yaml), Some(PathBuf::from(expected)));
        }
        for yaml in [
            "other_key: D:/League",
            "nested:\n  product_install_full_path: D:/League",
            "product_install_full_path: # unset",
            "product_install_full_path: \"D:/League",
            "product_install_full_path: 'D:/League' trailing",
        ] {
            assert_eq!(parse_install_folder(yaml), None);
        }
    }

    #[test]
    fn prefers_detected_then_default_and_refreshes() {
        let root = tempfile::tempdir().unwrap();
        let detected = root.path().join("Riot 게임");
        let default = root.path().join("Default");
        fs::create_dir(&detected).unwrap();
        let metadata = root.path().join("settings.yaml");
        let scalar = serde_json::to_string(&detected).unwrap();
        fs::write(
            &metadata,
            format!(
                "product_install_full_path: {scalar}
"
            ),
        )
        .unwrap();
        let current = || resolve(Some(&metadata), &default);

        assert_eq!(current(), default);
        fs::write(detected.join("LeagueClient.exe"), []).unwrap();
        assert_eq!(current(), detected);
        fs::remove_file(detected.join("LeagueClient.exe")).unwrap();
        assert_eq!(current(), default);
    }
}
