//! The engine against a real server, while a second client changes the Drive.

use std::path::Path;
use std::sync::Arc;

use proton_drive_rs::{DeviceType, PhotoUploadMetadata, ProtonDriveClient, ProtonPhotosClient};
use proton_sdk::ids::NodeUid;
use psh_conformance::Instance;
use sift_core::{Index, RootKind};
use sift_drive::{Engine, Error, MemoryStore, Secret, SecretStore as _, SignIn, Stage, Status};

const PASSWORD: &str = "correct horse battery staple";
const MARKER: &str = "marker-name";

struct Setup {
    instance: Instance,
    other: ProtonDriveClient,
    root: NodeUid,
    dir: tempfile::TempDir,
    secrets: Arc<MemoryStore>,
}

impl Setup {
    async fn new() -> Self {
        let instance = Instance::start().await;
        instance.create_user("alice", PASSWORD).await;
        let other = instance.drive("alice", PASSWORD).await;
        let root = other.get_my_files_folder().await.unwrap().uid;
        Self {
            instance,
            other,
            root,
            dir: tempfile::tempdir().unwrap(),
            secrets: Arc::default(),
        }
    }

    fn engine(&self) -> Engine {
        Engine::new(
            self.instance.client_config(),
            self.dir.path(),
            self.secrets.clone(),
        )
    }

    async fn signed_in(&self) -> Engine {
        let engine = self.engine();
        let step = engine.sign_in("alice", PASSWORD, "").await.unwrap();
        assert_eq!(step, SignIn::Done);
        engine
    }

    async fn folder(&self, parent: &NodeUid, name: &str) -> NodeUid {
        self.other.create_folder(parent, name, None).await.unwrap()
    }

    async fn file(&self, parent: &NodeUid, name: &str, size: usize) -> NodeUid {
        self.other
            .upload_file(parent, name, "text/plain", &vec![7; size])
            .await
            .unwrap()
    }
}

async fn scan(engine: &Engine) -> Arc<Index> {
    engine.scan(false, |_| {}).await.unwrap();
    engine.index().unwrap().unwrap()
}

fn name(index: &Index, uid: &NodeUid) -> Option<String> {
    index.get(&uid.to_string()).map(|e| e.name.clone())
}

/// Everything the update path knows must match what a scan from nothing finds.
async fn assert_same_as_a_fresh_scan(engine: &Engine) {
    let key = |index: &Index| {
        let mut all: Vec<_> = index
            .entries()
            .map(|e| {
                let bytes = index.total(&e.id);
                (e.id.to_string(), e.parent.clone(), e.name.clone(), bytes)
            })
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    };
    let updated = key(&engine.index().unwrap().unwrap());
    engine.scan(true, |_| {}).await.unwrap();
    assert_eq!(updated, key(&engine.index().unwrap().unwrap()));
}

fn assert_no_trace(dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        assert!(!bytes.windows(MARKER.len()).any(|w| w == MARKER.as_bytes()));
        assert!(!bytes.windows(5).any(|w| w == b"alice"));
    }
}

#[tokio::test]
async fn a_scan_finds_every_place() {
    let setup = Setup::new().await;
    let docs = setup.folder(&setup.root, "docs").await;
    let deep = setup.folder(&docs, "deep").await;
    setup.file(&deep, "big.txt", 50_000).await;
    setup.file(&setup.root, "small.txt", 10).await;
    let device = setup
        .other
        .create_device("laptop", DeviceType::Linux)
        .await
        .unwrap();
    setup.file(&device.root_folder_uid, "backup.txt", 20_000).await;
    let old = setup.folder(&setup.root, "old").await;
    setup.file(&old, "lost.txt", 30_000).await;
    setup.other.trash_nodes(&[old.clone()]).await.unwrap();
    ProtonPhotosClient::from_drive_client(setup.other.clone())
        .upload_photo(
            "beach.jpg",
            "image/jpeg",
            &[9; 40_000],
            PhotoUploadMetadata::default(),
        )
        .await
        .unwrap();

    let engine = setup.signed_in().await;
    assert!(engine.index().unwrap().is_none());
    let index = scan(&engine).await;
    let overview = index.overview();
    let places: Vec<_> = overview
        .roots
        .iter()
        .map(|r| (r.name.as_str(), r.total.files, r.total.folders))
        .collect();
    assert_eq!(
        places,
        [
            ("My files", 2, 2),
            ("Photos", 1, 0),
            ("laptop", 1, 0),
            ("Trash", 0, 1),
            ("Photos trash", 0, 0),
        ]
    );
    assert_eq!(overview.unreadable, 0);
    assert!(index.total(&docs.to_string()).bytes > 50_000);
    assert!(index.total(&old.to_string()).bytes > 30_000);
    assert!(matches!(
        overview.roots[2].kind,
        RootKind::Computer { .. }
    ));
    assert!(overview.quota.max > 0);
}

#[tokio::test]
async fn an_update_ends_where_a_new_scan_would() {
    let setup = Setup::new().await;
    let a = setup.folder(&setup.root, "a").await;
    let b = setup.folder(&setup.root, "b").await;
    let one = setup.file(&a, "one.txt", 1_000).await;
    let two = setup.file(&a, "two.txt", 2_000).await;
    let gone = setup.file(&b, "gone.txt", 3_000).await;
    let back = setup.folder(&setup.root, "back").await;
    setup.file(&back, "inside.txt", 4_000).await;
    setup.other.trash_nodes(&[back.clone()]).await.unwrap();
    let engine = setup.signed_in().await;
    scan(&engine).await;

    // One of each: rename, move into a new folder, new content, trash,
    // restore, and a new computer.
    setup.other.rename_node(&one, "uno.txt", None).await.unwrap();
    let new = setup.folder(&b, "new").await;
    let nested = setup.folder(&new, "nested").await;
    setup.other.move_node(&two, &nested).await.unwrap();
    setup.other.move_node(&a, &new).await.unwrap();
    setup
        .other
        .upload_new_revision(&one, &[1; 9_000])
        .await
        .unwrap();
    setup.other.trash_nodes(&[gone.clone()]).await.unwrap();
    setup.other.restore_nodes(&[back.clone()]).await.unwrap();
    let device = setup
        .other
        .create_device("desktop", DeviceType::Windows)
        .await
        .unwrap();
    setup.file(&device.root_folder_uid, "x.txt", 500).await;

    let stages = std::sync::Mutex::new(Vec::new());
    engine
        .scan(false, |p| stages.lock().unwrap().push(p.stage))
        .await
        .unwrap();
    // The update, not a second full scan.
    assert_eq!(stages.lock().unwrap()[0], Stage::Changes);
    assert!(!stages.lock().unwrap().contains(&Stage::Photos));

    let index = engine.index().unwrap().unwrap();
    assert_eq!(name(&index, &one).as_deref(), Some("uno.txt"));
    assert!(index.total(&one.to_string()).bytes > 9_000);
    assert_eq!(
        index.get(&gone.to_string()).unwrap().parent.as_deref(),
        Some("trash")
    );
    assert_eq!(index.total(&back.to_string()).files, 1);
    assert_same_as_a_fresh_scan(&engine).await;
}

#[tokio::test]
async fn the_index_survives_a_restart_encrypted_and_ends_with_its_key() {
    let setup = Setup::new().await;
    let file = setup.file(&setup.root, MARKER, 100).await;
    let engine = setup.signed_in().await;
    scan(&engine).await;
    drop(engine);
    assert_no_trace(setup.dir.path());

    let engine = setup.engine();
    assert_eq!(engine.status().unwrap(), Status::Locked);
    assert!(matches!(engine.index(), Err(Error::Locked)));
    engine.unlock().unwrap();
    let index = engine.index().unwrap().unwrap();
    assert_eq!(name(&index, &file).as_deref(), Some(MARKER));

    engine.lock();
    assert!(matches!(engine.index(), Err(Error::Locked)));
    assert!(matches!(
        engine.scan(false, |_| {}).await,
        Err(Error::Locked)
    ));

    engine.unlock().unwrap();
    engine.lock_and_wipe().unwrap();
    assert!(setup.secrets.get(Secret::SnapshotKey.name()).unwrap().is_none());
    assert_eq!(std::fs::read_dir(setup.dir.path()).unwrap().count(), 0);
    engine.unlock().unwrap();
    assert!(engine.index().unwrap().is_none());
    scan(&engine).await;

    engine.sign_out().await.unwrap();
    assert_eq!(engine.status().unwrap(), Status::SignedOut);
    for secret in Secret::ALL {
        assert!(setup.secrets.get(secret.name()).unwrap().is_none());
    }
    assert_eq!(std::fs::read_dir(setup.dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn locking_stops_a_scan_and_leaves_nothing_behind() {
    let setup = Setup::new().await;
    setup.file(&setup.root, "a.txt", 100).await;
    let engine = setup.signed_in().await;
    let result = engine
        .scan(false, |p| {
            if p.stage == Stage::Files {
                engine.lock_and_wipe().unwrap();
            }
        })
        .await;
    assert!(matches!(result, Err(Error::Stopped)));
    assert_eq!(std::fs::read_dir(setup.dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn duplicates_are_found_without_reading_every_file() {
    const MB: usize = 1 << 20;
    let setup = Setup::new().await;
    let folder = setup.folder(&setup.root, "folder").await;
    let keep = setup.file(&setup.root, "film.mp4", 3 * MB).await;
    let copy = setup.file(&folder, "film (1).mp4", 3 * MB).await;
    setup.file(&setup.root, "alone.mp4", 9 * MB).await;
    // As large as the film, but different.
    setup
        .other
        .upload_file(&folder, "other.mp4", "video/mp4", &vec![8; 3 * MB])
        .await
        .unwrap();
    let engine = setup.signed_in().await;
    let index = scan(&engine).await;
    assert!(index.duplicates().is_empty());
    assert_eq!(index.to_compare().len(), 3);

    engine.compare(|_| {}).await.unwrap();
    let index = engine.index().unwrap().unwrap();
    assert!(index.to_compare().is_empty());
    let found = index.duplicates();
    assert_eq!(found.len(), 1);
    let ids: Vec<_> = found[0].copies.iter().map(|c| c.id.to_string()).collect();
    assert_eq!(ids, [keep.to_string(), copy.to_string()]);
}

#[tokio::test]
async fn a_wrong_password_signs_nobody_in() {
    let setup = Setup::new().await;
    let engine = setup.engine();
    let error = engine.sign_in("alice", "wrong", "").await.unwrap_err();
    assert!(!error.to_string().is_empty());
    assert_eq!(engine.status().unwrap(), Status::SignedOut);
}
