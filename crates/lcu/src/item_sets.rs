use std::{
    fs,
    future::Future,
    io::ErrorKind,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use domain::{ChampionId, ItemSet};
use serde::Serialize;
use serde_json::{Value, json};

const FILE_NAME: &str = "!porol-0.json";

#[derive(Debug, PartialEq, Eq, Serialize)]
pub enum ItemSetError {
    Unavailable,
    InvalidSet,
    InvalidResponse,
}

fn item_set_json(champion_id: ChampionId, map_id: u32, set: &ItemSet) -> Value {
    let blocks: Vec<_> = set
        .blocks
        .iter()
        .map(|block| {
            let items: Vec<_> = block
                .items
                .iter()
                .map(|item| json!({ "id": item.item_id.to_string(), "count": item.count }))
                .collect();
            json!({
                "type": block.name,
                "items": items,
                "hideIfSummonerSpell": "",
                "showIfSummonerSpell": "",
            })
        })
        .collect();
    json!({
        "title": set.name,
        "type": "custom",
        "map": "any",
        "mode": "any",
        "priority": true,
        "sortrank": 0,
        "associatedChampions": [champion_id.0],
        "associatedMaps": [map_id],
        "blocks": blocks,
    })
}

fn is_redirected(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn require_directory(path: &Path) -> Result<(), ItemSetError> {
    let metadata = fs::symlink_metadata(path).map_err(|_| ItemSetError::Unavailable)?;
    if !metadata.is_dir() || is_redirected(&metadata) {
        return Err(ItemSetError::Unavailable);
    }
    Ok(())
}

fn write_item_set(install_dir: &Path, contents: &[u8]) -> Result<(), ItemSetError> {
    require_directory(install_dir)?;
    let config = install_dir.join("Config");
    require_directory(&config)?;

    let global = config.join("Global");
    require_directory(&global)?;
    let recommended = global.join("Recommended");
    require_directory(&recommended)?;

    let path = recommended.join(FILE_NAME);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && !is_redirected(&metadata) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        _ => return Err(ItemSetError::Unavailable),
    }
    fs::write(path, contents).map_err(|_| ItemSetError::Unavailable)
}

#[derive(Default)]
struct Requests {
    max_seq: u64,
    latest: Option<Arc<()>>,
}

impl Requests {
    fn begin(&mut self, seq: u64) -> Option<Arc<()>> {
        if seq <= self.max_seq {
            return None;
        }

        self.max_seq = seq;
        let request = Arc::new(());
        self.latest = Some(request.clone());
        Some(request)
    }

    fn write_if_current(
        &self,
        request: &Arc<()>,
        install_dir: &Path,
        contents: &[u8],
    ) -> Result<(), ItemSetError> {
        if self
            .latest
            .as_ref()
            .is_some_and(|latest| Arc::ptr_eq(latest, request))
        {
            write_item_set(install_dir, contents)?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct ItemSetApplier(Arc<Mutex<Requests>>);

impl ItemSetApplier {
    pub fn cancel(&self, seq: u64) {
        let mut requests = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if seq > requests.max_seq {
            requests.max_seq = seq;
            requests.latest = None;
        }
    }

    pub async fn submit(
        &self,
        seq: u64,
        install_dir: &Path,
        champion_id: ChampionId,
        map_id: impl Future<Output = Result<u32, ItemSetError>>,
        set: ItemSet,
    ) -> Result<(), ItemSetError> {
        if champion_id.0 == 0
            || set.name.trim().is_empty()
            || set.blocks.is_empty()
            || set.blocks.iter().any(|block| {
                block.name.trim().is_empty()
                    || block.items.is_empty()
                    || block
                        .items
                        .iter()
                        .any(|item| item.item_id == 0 || item.count == 0)
            })
        {
            return Err(ItemSetError::InvalidSet);
        }

        let request = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .begin(seq);
        let Some(request) = request else {
            return Ok(());
        };

        let map_id = map_id.await?;
        if map_id == 0 {
            return Err(ItemSetError::InvalidSet);
        }

        let requests = self.0.clone();
        let install_dir = install_dir.to_owned();
        tokio::task::spawn_blocking(move || {
            let contents = item_set_json(champion_id, map_id, &set).to_string();
            // Hold the same lock through the write so submit and cancel cannot
            // invalidate this request between the check and the overwrite.
            requests
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .write_if_current(&request, &install_dir, contents.as_bytes())
        })
        .await
        .map_err(|_| ItemSetError::Unavailable)?
    }
}

#[cfg(test)]
mod tests {
    use std::{
        future::ready,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use domain::{ItemBlock, ItemStack};

    use super::*;

    struct TempInstall(PathBuf);

    impl TempInstall {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "porol-item-sets-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed),
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("could not create test directory: {error}"),
                }
            }
        }

        fn recommended(&self) -> PathBuf {
            self.0.join("Config").join("Global").join("Recommended")
        }

        fn read(&self) -> Value {
            serde_json::from_slice(&fs::read(self.recommended().join(FILE_NAME)).unwrap()).unwrap()
        }
    }

    impl Drop for TempInstall {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn set(name: &str) -> ItemSet {
        ItemSet {
            name: name.into(),
            blocks: vec![ItemBlock {
                name: "시작 아이템".into(),
                items: vec![ItemStack {
                    item_id: 2003,
                    count: 2,
                }],
            }],
        }
    }

    #[tokio::test]
    async fn writes_the_shop_format() {
        let install = TempInstall::new();
        fs::create_dir_all(install.recommended()).unwrap();

        ItemSetApplier::default()
            .submit(
                1,
                &install.0,
                ChampionId(22),
                ready(Ok(42)),
                set("PoroL 애쉬"),
            )
            .await
            .unwrap();

        assert_eq!(
            install.read(),
            json!({
                "title": "PoroL 애쉬",
                "type": "custom",
                "map": "any",
                "mode": "any",
                "priority": true,
                "sortrank": 0,
                "associatedChampions": [22],
                "associatedMaps": [42],
                "blocks": [{
                    "type": "시작 아이템",
                    "items": [{"id": "2003", "count": 2}],
                    "hideIfSummonerSpell": "",
                    "showIfSummonerSpell": ""
                }]
            })
        );
        assert_eq!(fs::read_dir(install.recommended()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn overwrites_only_the_porol_file() {
        let install = TempInstall::new();
        fs::create_dir_all(install.recommended()).unwrap();
        let other = install.recommended().join("!opgg-0.json");
        fs::write(&other, br#"{"title":"OP.GG"}"#).unwrap();

        let applier = ItemSetApplier::default();
        applier
            .submit(
                1,
                &install.0,
                ChampionId(266),
                ready(Ok(11)),
                set("PoroL first set"),
            )
            .await
            .unwrap();
        applier
            .submit(2, &install.0, ChampionId(22), ready(Ok(11)), set("PoroL"))
            .await
            .unwrap();
        applier.cancel(3);

        assert_eq!(
            install.read(),
            item_set_json(ChampionId(22), 11, &set("PoroL"))
        );
        assert_eq!(fs::read(other).unwrap(), br#"{"title":"OP.GG"}"#);
        assert_eq!(fs::read_dir(install.recommended()).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn missing_install_or_config_creates_nothing() {
        let install = TempInstall::new();
        let applier = ItemSetApplier::default();

        for (seq, path) in [(1, install.0.join("missing")), (2, install.0.clone())] {
            assert_eq!(
                applier
                    .submit(seq, &path, ChampionId(22), ready(Ok(11)), set("PoroL"))
                    .await,
                Err(ItemSetError::Unavailable)
            );
        }
        assert_eq!(fs::read_dir(&install.0).unwrap().count(), 0);
        let config = install.0.join("Config");
        fs::create_dir(&config).unwrap();
        assert_eq!(
            applier
                .submit(3, &install.0, ChampionId(22), ready(Ok(11)), set("PoroL"))
                .await,
            Err(ItemSetError::Unavailable)
        );
        assert_eq!(fs::read_dir(config).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn invalid_input_does_not_write() {
        let install = TempInstall::new();
        fs::create_dir(install.0.join("Config")).unwrap();
        let applier = ItemSetApplier::default();
        let mut no_blocks = set("PoroL");
        no_blocks.blocks.clear();
        let mut empty_block_name = set("PoroL");
        empty_block_name.blocks[0].name = " ".into();
        let mut no_items = set("PoroL");
        no_items.blocks[0].items.clear();
        let mut zero_item_id = set("PoroL");
        zero_item_id.blocks[0].items[0].item_id = 0;
        let mut zero_count = set("PoroL");
        zero_count.blocks[0].items[0].count = 0;

        for (champion, item_set) in [
            (0, set("PoroL")),
            (22, set(" ")),
            (22, no_blocks),
            (22, empty_block_name),
            (22, no_items),
            (22, zero_item_id),
            (22, zero_count),
        ] {
            assert_eq!(
                applier
                    .submit(1, &install.0, ChampionId(champion), ready(Ok(11)), item_set)
                    .await,
                Err(ItemSetError::InvalidSet)
            );
        }
        assert_eq!(fs::read_dir(install.0.join("Config")).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn a_new_request_waiting_for_its_map_supersedes_an_older_request() {
        let install = TempInstall::new();
        fs::create_dir_all(install.recommended()).unwrap();
        let applier = ItemSetApplier::default();

        applier
            .submit(
                1,
                &install.0,
                ChampionId(22),
                async {
                    applier
                        .submit(
                            2,
                            &install.0,
                            ChampionId(22),
                            async {
                                assert!(applier.0.lock().unwrap().begin(1).is_none());
                                Ok(42)
                            },
                            set("PoroL new"),
                        )
                        .await
                        .unwrap();
                    Ok(11)
                },
                set("PoroL old"),
            )
            .await
            .unwrap();

        assert_eq!(
            install.read(),
            item_set_json(ChampionId(22), 42, &set("PoroL new"))
        );
    }

    #[test]
    fn superseded_and_cancelled_requests_cannot_write() {
        let install = TempInstall::new();
        fs::create_dir_all(install.recommended()).unwrap();
        let applier = ItemSetApplier::default();
        let (old, latest) = {
            let mut requests = applier.0.lock().unwrap();
            let old = requests.begin(1).unwrap();
            let latest = requests.begin(3).unwrap();
            assert!(requests.begin(2).is_none());
            requests.write_if_current(&old, &install.0, b"old").unwrap();
            (old, latest)
        };
        assert!(!install.recommended().join(FILE_NAME).exists());

        let cancelled = {
            let mut requests = applier.0.lock().unwrap();
            requests
                .write_if_current(&latest, &install.0, b"latest")
                .unwrap();
            requests.write_if_current(&old, &install.0, b"old").unwrap();
            requests.begin(4).unwrap()
        };
        applier.cancel(3);
        assert!(applier.0.lock().unwrap().latest.is_some());
        applier.cancel(6);
        let mut requests = applier.0.lock().unwrap();
        assert!(requests.begin(5).is_none());
        assert!(requests.begin(6).is_none());
        requests
            .write_if_current(&cancelled, &install.0, b"cancelled")
            .unwrap();
        assert_eq!(
            fs::read(install.recommended().join(FILE_NAME)).unwrap(),
            b"latest"
        );
        assert!(requests.begin(7).is_some());
    }
}
