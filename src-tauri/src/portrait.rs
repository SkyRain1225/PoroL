use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::http::{
    Response, StatusCode,
    header::{self, HeaderValue},
};
use tokio::{
    fs,
    sync::{Mutex, OnceCell, Semaphore},
};

const DDRAGON: &str = "https://ddragon.leagueoflegends.com";
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const CATALOG_RETRY_DELAY: Duration = Duration::from_secs(30);

pub(crate) fn request_id(path: &str) -> Option<u32> {
    let digits = path.strip_prefix('/')?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

pub(crate) fn response(bytes: Option<Vec<u8>>) -> Response<Vec<u8>> {
    match bytes {
        Some(bytes) => {
            let mut response = Response::new(bytes);
            response
                .headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=31536000, immutable"),
            );
            response
        }
        None => {
            let mut response = Response::new(Vec::new());
            *response.status_mut() = StatusCode::NOT_FOUND;
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Catalog {
    version: String,
    files: HashMap<u32, String>,
}

fn valid_version(version: &str) -> bool {
    version
        .split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_image(name: &str) -> bool {
    name.strip_suffix(".png").is_some_and(|stem| {
        !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

fn parse_champions(json: &[u8]) -> Option<HashMap<u32, String>> {
    #[derive(Deserialize)]
    struct List {
        data: HashMap<String, Champion>,
    }
    #[derive(Deserialize)]
    struct Champion {
        key: String,
        image: Image,
    }
    #[derive(Deserialize)]
    struct Image {
        full: String,
    }

    let list: List = serde_json::from_slice(json).ok()?;
    let mut files = HashMap::new();
    for champ in list.data.into_values() {
        if !valid_image(&champ.image.full) {
            return None;
        }
        files.insert(champ.key.parse().ok()?, champ.image.full);
    }
    (!files.is_empty()).then_some(files)
}

fn image_path(root: &Path, version: &str, id: u32) -> PathBuf {
    root.join(version).join(format!("{id}.png"))
}

async fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent).await?;
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let result = async {
        fs::write(&tmp, data).await?;
        fs::rename(&tmp, path).await
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(tmp).await;
    }
    result
}

type PortraitRequest = Arc<OnceCell<Option<Vec<u8>>>>;

pub(crate) struct Cache {
    root: PathBuf,
    client: Client,
    saved: OnceCell<Option<Arc<Catalog>>>,
    latest: OnceCell<Arc<Catalog>>,
    catalog_retry_at: Mutex<Option<Instant>>,
    downloads: Mutex<HashMap<u32, PortraitRequest>>,
    download_slots: Semaphore,
}

impl Cache {
    pub(crate) fn new(root: PathBuf) -> Option<Arc<Self>> {
        Some(Arc::new(Self {
            root,
            client: Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .ok()?,
            saved: OnceCell::new(),
            latest: OnceCell::new(),
            catalog_retry_at: Mutex::new(None),
            downloads: Mutex::new(HashMap::new()),
            download_slots: Semaphore::new(8),
        }))
    }

    async fn saved(&self) -> Option<Arc<Catalog>> {
        self.saved
            .get_or_init(|| async {
                let bytes = fs::read(self.root.join("champions.json")).await.ok()?;
                let catalog: Catalog = serde_json::from_slice(&bytes).ok()?;
                (valid_version(&catalog.version)
                    && !catalog.files.is_empty()
                    && catalog.files.values().all(|name| valid_image(name)))
                .then(|| Arc::new(catalog))
            })
            .await
            .clone()
    }

    async fn fetch(&self, path: &str) -> Option<Vec<u8>> {
        self.client
            .get(format!("{DDRAGON}/{path}"))
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .bytes()
            .await
            .ok()
            .map(|body| body.to_vec())
    }

    async fn refresh(&self) -> Option<Arc<Catalog>> {
        let versions = self.fetch("api/versions.json").await?;
        let version = serde_json::from_slice::<Vec<String>>(&versions)
            .ok()?
            .into_iter()
            .next()?;
        if !valid_version(&version) {
            return None;
        }
        if let Some(saved) = self.saved().await
            && saved.version == version
        {
            return Some(saved);
        }
        let bytes = self
            .fetch(&format!("cdn/{version}/data/ko_KR/champion.json"))
            .await?;
        let catalog = Catalog {
            version,
            files: parse_champions(&bytes)?,
        };
        let json = serde_json::to_vec(&catalog).ok()?;
        let _ = atomic_write(&self.root.join("champions.json"), &json).await;
        Some(Arc::new(catalog))
    }

    async fn current(&self) -> Option<Arc<Catalog>> {
        let mut retry_at = self.catalog_retry_at.lock().await;
        if let Some(catalog) = self.latest.get() {
            return Some(catalog.clone());
        }
        if retry_at.is_some_and(|until| Instant::now() < until) {
            return None;
        }
        let catalog = self.refresh().await;
        if let Some(catalog) = &catalog {
            let _ = self.latest.set(catalog.clone());
        } else {
            *retry_at = Some(Instant::now() + CATALOG_RETRY_DELAY);
        }
        catalog
    }

    async fn image(&self, catalog: &Catalog, id: u32) -> Option<Vec<u8>> {
        let name = catalog.files.get(&id)?;
        let path = image_path(&self.root, &catalog.version, id);
        if let Ok(bytes) = fs::read(&path).await
            && bytes.starts_with(PNG_SIGNATURE)
        {
            return Some(bytes);
        }
        let _slot = self.download_slots.acquire().await.ok()?;
        let bytes = self
            .fetch(&format!("cdn/{}/img/champion/{name}", catalog.version))
            .await?;
        if !bytes.starts_with(PNG_SIGNATURE) {
            return None;
        }
        let _ = atomic_write(&path, &bytes).await;
        Some(bytes)
    }

    async fn load(&self, id: u32) -> Option<Vec<u8>> {
        // 패치 버전은 실행당 한 번 확인한다. 같으면 저장본, 바뀌었으면 새 이미지를 받는다.
        if let Some(catalog) = self.current().await
            && let Some(bytes) = self.image(&catalog, id).await
        {
            return Some(bytes);
        }
        // 오프라인이거나 새 이미지를 못 받으면 저장본을 보여 준다.
        let saved = self.saved().await?;
        self.image(&saved, id).await
    }

    pub(crate) async fn get(&self, id: u32) -> Option<Vec<u8>> {
        let request = self.downloads.lock().await.entry(id).or_default().clone();
        let result = request.get_or_init(|| self.load(id)).await;
        let mut downloads = self.downloads.lock().await;
        if downloads
            .get(&id)
            .is_some_and(|pending| Arc::ptr_eq(pending, &request))
        {
            downloads.remove(&id);
        }
        result.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_champion_ids_and_image_filenames() {
        let fixture = br#"{"data":{"Jax":{"key":"24","image":{"full":"Jax.png"}},"MonkeyKing":{"key":"62","image":{"full":"MonkeyKing.png"}}}}"#;
        let files = parse_champions(fixture).unwrap();
        assert_eq!(files[&24], "Jax.png");
        assert_eq!(files[&62], "MonkeyKing.png");
    }

    #[test]
    fn requires_one_decimal_u32_segment() {
        assert_eq!(request_id("/4294967295"), Some(u32::MAX));
        for invalid in [
            "",
            "/",
            "24",
            "/+24",
            "/4294967296",
            "/../24",
            "/24/",
            "/%32",
            "//24",
        ] {
            assert_eq!(request_id(invalid), None);
        }
    }

    #[test]
    fn cache_paths_are_versioned() {
        assert!(valid_version("16.23.1"));
        assert!(!valid_version("../16"));
        assert_eq!(
            image_path(Path::new("portraits"), "16.23.1", 24),
            Path::new("portraits").join("16.23.1").join("24.png")
        );
    }
}
