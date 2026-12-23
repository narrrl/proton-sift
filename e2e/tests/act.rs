//! Changing the Drive, while a second client does so too.

mod common;

use common::{Setup, scan};
use proton_drive_rs::{DeviceType, PhotoUploadMetadata, ProtonPhotosClient};
use proton_sdk::ids::NodeUid;
use sift_core::{Action, Id, Index, Outcome, RootKind};
use sift_drive::Engine;

const MB: usize = 1 << 20;

fn id(uid: &NodeUid) -> Id {
    uid.to_string().into()
}

async fn act(engine: &Engine, action: Action) -> Outcome {
    engine.act(&action, |_| {}).await.unwrap()
}

fn index(engine: &Engine) -> std::sync::Arc<Index> {
    engine.index().unwrap().unwrap()
}

/// What the app now shows is what a scan from nothing finds.
async fn assert_true(engine: &Engine) {
    let key = |index: &Index| {
        let mut all: Vec<_> = index
            .entries()
            .map(|e| {
                (
                    e.id.clone(),
                    e.parent.clone(),
                    e.name.clone(),
                    index.total(&e.id),
                )
            })
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    };
    let shown = key(&index(engine));
    engine.scan(true, |_| {}).await.unwrap();
    assert_eq!(shown, key(&index(engine)));
}

#[tokio::test]
async fn trash_undo_and_delete() {
    let setup = Setup::new().await;
    let folder = setup.folder(&setup.root, "folder").await;
    let inner = setup.file(&folder, "inner.txt", 40_000).await;
    let file = setup.file(&setup.root, "file.txt", 20_000).await;
    let stays = setup.file(&setup.root, "stays.txt", 10_000).await;
    let engine = setup.signed_in().await;
    let before = scan(&engine).await;

    // The file inside goes with its folder.
    let ids = vec![id(&folder), id(&inner), id(&file)];
    let outcome = act(&engine, Action::Trash(ids.clone())).await;
    assert_eq!(outcome.done.len(), 2);
    assert!(outcome.skipped.is_empty());
    assert_eq!(
        outcome.bytes,
        before.total(&id(&folder)).bytes + before.total(&id(&file)).bytes
    );
    let page = index(&engine).trash_page(10);
    assert_eq!((page.found, page.bytes), (2, outcome.bytes));
    assert_true(&engine).await;

    // Undo brings back the folder with its content.
    let undone = act(&engine, Action::Restore(outcome.done.clone())).await;
    assert_eq!(undone.done.len(), 2);
    let now = index(&engine);
    assert_eq!(now.total(&id(&folder)).files, 1);
    assert_eq!(now.trash_page(10).found, 0);
    assert_true(&engine).await;

    // Only what is in the trash can be deleted.
    let outcome = act(&engine, Action::Trash(vec![id(&file)])).await;
    assert_eq!(outcome.done.len(), 1);
    let outcome = act(&engine, Action::Delete(vec![id(&file), id(&stays)])).await;
    assert_eq!(outcome.done, [id(&file)]);
    assert_eq!(outcome.skipped.len(), 1);
    let now = index(&engine);
    assert!(now.get(&id(&file)).is_none());
    assert!(now.get(&id(&stays)).is_some());
    assert_true(&engine).await;
}

#[tokio::test]
async fn what_another_client_changed_is_left_alone() {
    let setup = Setup::new().await;
    let folder = setup.folder(&setup.root, "folder").await;
    let moved = setup.file(&setup.root, "moved.txt", 1000).await;
    let gone = setup.file(&setup.root, "gone.txt", 1000).await;
    let same = setup.file(&setup.root, "same.txt", 1000).await;
    let target = setup.folder(&setup.root, "target").await;
    let engine = setup.signed_in().await;
    scan(&engine).await;

    setup.file(&folder, "new.txt", 1000).await;
    setup.other.move_node(&moved, &target).await.unwrap();
    setup
        .other
        .trash_nodes(std::slice::from_ref(&gone))
        .await
        .unwrap();

    let ids = [&folder, &moved, &gone, &same].map(id).to_vec();
    let outcome = act(&engine, Action::Trash(ids)).await;
    assert_eq!(outcome.done, [id(&same)]);
    let skipped: Vec<_> = outcome.skipped.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(skipped, ["folder", "moved.txt", "gone.txt"]);
    let now = index(&engine);
    assert_eq!(now.total(&id(&folder)).files, 1);
    assert!(now.get(&id(&moved)).is_some());
    assert_true(&engine).await;
}

#[tokio::test]
async fn the_last_copy_stays() {
    let setup = Setup::new().await;
    let folder = setup.folder(&setup.root, "folder").await;
    let a = setup.file(&setup.root, "film.mp4", 3 * MB).await;
    let b = setup.file(&folder, "film.mp4", 3 * MB).await;
    let c = setup.file(&folder, "film (1).mp4", 3 * MB).await;
    let engine = setup.signed_in().await;
    scan(&engine).await;
    engine.compare(|_| {}).await.unwrap();
    assert_eq!(index(&engine).duplicates()[0].copies.len(), 3);

    // The copy that was to stay is lost to another client.
    setup
        .other
        .trash_nodes(std::slice::from_ref(&a))
        .await
        .unwrap();
    let outcome = act(&engine, Action::TrashCopies(vec![id(&b), id(&c)])).await;
    assert_eq!((outcome.done.len(), outcome.skipped.len()), (1, 1));
    let left = |uid: &NodeUid| {
        let index = index(&engine);
        let entry = index.get(&id(uid)).unwrap().clone();
        entry.trashed.is_none()
    };
    assert!(left(&b) ^ left(&c));

    // Now it has no copy, so it is none.
    let last = if left(&b) { id(&b) } else { id(&c) };
    let outcome = act(&engine, Action::TrashCopies(vec![last.clone()])).await;
    assert!(outcome.done.is_empty());
    assert!(index(&engine).get(&last).unwrap().trashed.is_none());
    assert_true(&engine).await;
}

#[tokio::test]
async fn a_folder_goes_while_its_twin_stays() {
    let setup = Setup::new().await;
    let mut tops = Vec::new();
    for name in ["trip", "trip (1)"] {
        let top = setup.folder(&setup.root, name).await;
        let inner = setup.folder(&top, "more").await;
        setup.file(&top, "film.mp4", 3 * MB).await;
        setup.file(&inner, "note.txt", 500).await;
        tops.push(top);
    }
    let engine = setup.signed_in().await;
    scan(&engine).await;
    // The notes are small, and still decide.
    assert_eq!(index(&engine).to_compare().len(), 4);
    engine.compare(|_| {}).await.unwrap();
    let page = index(&engine).duplicates_page(9);
    assert_eq!((page.found, page.folders), (1, 1));
    let copies: Vec<_> = page.sets[0].copies.iter().map(|c| c.id.clone()).collect();
    assert_eq!(copies, [id(&tops[0]), id(&tops[1])]);

    // Something new in the copy makes it none.
    let new = setup.file(&tops[1], "new.txt", 100).await;
    let outcome = act(&engine, Action::TrashCopies(vec![id(&tops[1])])).await;
    assert_eq!((outcome.done.len(), outcome.skipped.len()), (0, 1));

    setup.other.trash_nodes(&[new]).await.unwrap();
    scan(&engine).await;
    let outcome = act(&engine, Action::TrashCopies(vec![id(&tops[1])])).await;
    assert_eq!(outcome.done, [id(&tops[1])]);
    assert_eq!(index(&engine).total(&id(&tops[0])).files, 2);
    assert_true(&engine).await;
}

#[tokio::test]
async fn folders_are_made_renamed_and_moved() {
    let setup = Setup::new().await;
    let a = setup.folder(&setup.root, "a").await;
    let file = setup.file(&a, "file.txt", 1000).await;
    let engine = setup.signed_in().await;
    scan(&engine).await;

    let made = act(
        &engine,
        Action::CreateFolder {
            parent: id(&setup.root),
            name: " b ".into(),
        },
    )
    .await;
    let b = made.done[0].clone();
    assert_eq!(index(&engine).get(&b).unwrap().name, "b");
    let rename = |id: Id, name: &str| Action::Rename {
        id,
        name: name.into(),
    };
    act(&engine, rename(id(&file), "new.txt")).await;
    act(&engine, rename(id(&a), "c")).await;
    act(
        &engine,
        Action::Move {
            id: id(&a),
            to: b.clone(),
        },
    )
    .await;
    assert_eq!(index(&engine).place(&id(&file)), "My files › b › c");
    assert_eq!(index(&engine).get(&id(&file)).unwrap().name, "new.txt");

    // A taken name, a bad name, and a move into itself.
    let taken = Action::CreateFolder {
        parent: id(&setup.root),
        name: "b".into(),
    };
    let error = engine.act(&taken, |_| {}).await.err().unwrap().to_string();
    assert!(error.contains("taken"), "{error}");
    assert!(engine.act(&rename(b.clone(), "x/y"), |_| {}).await.is_err());
    let into_itself = Action::Move {
        id: b.clone(),
        to: id(&a),
    };
    assert!(engine.act(&into_itself, |_| {}).await.is_err());
    assert_true(&engine).await;
}

#[tokio::test]
async fn a_computer_is_renamed_and_removed() {
    let setup = Setup::new().await;
    let device = setup
        .other
        .create_device("laptop", DeviceType::Linux)
        .await
        .unwrap();
    setup
        .file(&device.root_folder_uid, "backup.txt", 20_000)
        .await;
    let engine = setup.signed_in().await;
    scan(&engine).await;
    let top = id(&device.root_folder_uid);

    let rename = Action::Rename {
        id: top.clone(),
        name: "old laptop".into(),
    };
    act(&engine, rename).await;
    assert_eq!(index(&engine).name_of(&top), "old laptop");
    assert_eq!(index(&engine).total(&top).files, 1);

    // It synced since, so the question was about something else.
    setup.file(&device.root_folder_uid, "new.txt", 20_000).await;
    let outcome = act(&engine, Action::RemoveComputer(top.clone())).await;
    assert_eq!((outcome.done.len(), outcome.skipped.len()), (0, 1));

    let outcome = act(&engine, Action::RemoveComputer(top.clone())).await;
    assert_eq!(outcome.done, [top.clone()]);
    assert!(index(&engine).get(&top).is_none());
    assert!(setup.other.enumerate_devices().await.unwrap().is_empty());
    assert_true(&engine).await;
}

#[tokio::test]
async fn older_versions_go_and_the_file_stays() {
    let setup = Setup::new().await;
    let file = setup.file(&setup.root, "file.txt", 30_000).await;
    for fill in [1, 2] {
        setup
            .other
            .upload_new_revision(&file, &vec![fill; 30_000])
            .await
            .unwrap();
    }
    let engine = setup.signed_in().await;
    scan(&engine).await;
    let found = engine.versions(&file.to_string()).await.unwrap();
    assert_eq!(found.ids.len(), 2);
    assert!(found.bytes > 60_000);

    // One that people were not asked about stays.
    let action = Action::DeleteVersions {
        file: id(&file),
        versions: found.ids[..1].to_vec(),
        bytes: found.bytes,
    };
    let outcome = act(&engine, action).await;
    assert_eq!(outcome.done, [id(&file)]);
    assert!(outcome.bytes > 30_000 && outcome.bytes < found.bytes);
    assert_eq!(
        engine.versions(&file.to_string()).await.unwrap().ids.len(),
        1
    );
    let content = setup.other.download_file(&file).await.unwrap();
    assert_eq!(content, vec![2; 30_000]);
    assert_true(&engine).await;
}

#[tokio::test]
async fn a_photo_can_go_and_come_back() {
    let setup = Setup::new().await;
    let photos = ProtonPhotosClient::from_drive_client(setup.other.clone());
    photos
        .upload_photo(
            "beach.jpg",
            "image/jpeg",
            &[9; 40_000],
            PhotoUploadMetadata::default(),
        )
        .await
        .unwrap();
    let engine = setup.signed_in().await;
    let seen = scan(&engine).await;
    let top = seen
        .roots()
        .iter()
        .find(|root| root.kind == RootKind::Photos)
        .unwrap();
    let photo = seen.children(&top.id).next().unwrap().id.clone();

    let outcome = act(&engine, Action::Trash(vec![photo.clone()])).await;
    assert_eq!(outcome.done, [photo.clone()]);
    assert_eq!(index(&engine).trash_page(10).found, 1);
    assert_true(&engine).await;
    act(&engine, Action::Restore(outcome.done)).await;
    assert_eq!(index(&engine).trash_page(10).found, 0);
    assert_eq!(index(&engine).total(&top.id).files, 1);
    assert_true(&engine).await;
}
