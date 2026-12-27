//! Reading a whole Drive, and then only what changed.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::future::try_join_all;
use futures_util::stream::{self, StreamExt as _, TryStreamExt as _};
use proton_drive_rs::{
    DeviceType, DriveEventScopeId, Node, NodeKind, ProtonDriveClient, ProtonPhotosClient,
    TrashedNode,
};
use proton_drive_tree_rs::changes::{self, Poll, Touch};
use proton_drive_tree_rs::{DEFAULT_RETRY_DELAYS, TreeSource, WalkError, WalkOptions, retry, walk};
use proton_sdk::error::ProtonError;
use proton_sdk::ids::{DriveEventId, LinkId, NodeUid, VolumeId};
use sift_core::{Entry, FileInfo, Id, Index, Kind, Platform, Quota, Root, RootKind, count};

use crate::{Error, Result};

const TRASH: &str = "trash";
const PHOTOS_TRASH: &str = "photos-trash";
/// Photos come only with all details, one key after another within a request.
/// Small requests side by side keep several cores busy.
const PHOTO_BATCH: usize = 50;
const PHOTO_REQUESTS: usize = 6;
const SIZE_REQUESTS: usize = 4;
/// Each file costs a slow key derivation, so progress moves in small steps.
const COMPARE_BATCH: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Changes,
    Files,
    Photos,
    Trash,
    /// Reading the details that duplicates are found by.
    Comparing,
    /// Changing the Drive.
    Acting,
    Saving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    /// Items found in this stage so far.
    pub items: u64,
    /// How many there will be, when that is known.
    pub total: Option<u64>,
}

impl Progress {
    /// The stage in words, with how far it is.
    pub fn text(&self) -> String {
        let items = |one, many| count(self.items, one, many);
        match (self.stage, self.total) {
            (Stage::Changes, _) => "Looking for changes".into(),
            (Stage::Files, _) => format!("Reading files: {}", items("item", "items")),
            (Stage::Photos, Some(total)) => format!("Reading photos: {}", self.of(total)),
            (Stage::Comparing, total) => {
                format!("Comparing files: {}", self.of(total.unwrap_or(self.items)))
            }
            (Stage::Photos, None) => format!("Reading photos: {}", items("photo", "photos")),
            (Stage::Trash, _) => "Looking into the trash".into(),
            (Stage::Acting, _) => "Changing your Drive".into(),
            (Stage::Saving, _) => "Encrypting and saving".into(),
        }
    }
}

impl Progress {
    fn of(&self, total: u64) -> String {
        format!(
            "{} of {}",
            count(self.items, "", "").trim_end(),
            count(total, "", "").trim_end()
        )
    }
}

/// Volume ID and the event its changes are read from next.
pub(crate) type Cursors = Vec<(String, String)>;

pub(crate) type Report<'a> = &'a (dyn Fn(Progress) + Send + Sync);

type Drive<T> = std::result::Result<T, ProtonError>;

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

pub(crate) fn id(uid: &NodeUid) -> Id {
    uid.to_string().into()
}

pub(crate) fn uid(id: &str) -> Option<NodeUid> {
    let (volume, link) = id.split_once('~')?;
    Some(NodeUid::new(VolumeId::new(volume), LinkId::new(link)))
}

fn entry(node: Node, parent: Option<Id>, trashed: Option<i64>) -> Entry {
    let kind = match node.kind {
        NodeKind::Folder => Kind::Folder { unlisted: 0 },
        NodeKind::File {
            media_type,
            total_size_on_storage,
            active_revision_id,
            claimed_size,
            content_sha1,
            ..
        } => {
            let size = claimed_size.and_then(|size| u64::try_from(size).ok());
            let sha1 = content_sha1
                .map(|hash| hash.to_ascii_lowercase())
                .filter(|hash| hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
            Kind::File(FileInfo {
                stored: u64::try_from(total_size_on_storage).unwrap_or(0),
                media_type,
                revision: active_revision_id,
                // Photos are read with all details even when these are absent.
                detailed: size.is_some() || sha1.is_some() || node.photo.is_some(),
                size,
                sha1,
                companion_of: node
                    .photo
                    .and_then(|photo| photo.main_photo_uid)
                    .map(|main| id(&main)),
            })
        }
    };
    Entry {
        id: id(&node.uid),
        parent,
        name: node.name,
        kind,
        created: node.creation_time,
        modified: node.modification_time,
        shared: node.is_shared,
        trashed,
    }
}

fn place(name: &str, id: &str) -> Entry {
    Entry {
        id: id.into(),
        parent: None,
        name: name.into(),
        kind: Kind::Folder { unlisted: 0 },
        created: 0,
        modified: 0,
        shared: false,
        trashed: None,
    }
}

/// Whether a failure is about this one folder. The rest of the Drive can still
/// be read then, and the folder is reported as missing.
pub(crate) fn is_local(error: &ProtonError) -> bool {
    match error {
        ProtonError::Api(api) => {
            (400..500).contains(&api.http_status) && !matches!(api.http_status, 401 | 408 | 429)
        }
        ProtonError::Crypto(_)
        | ProtonError::Integrity(_)
        | ProtonError::Serialization(_)
        | ProtonError::InvalidOperation(_) => true,
        ProtonError::Transport(_) | ProtonError::KeysLocked => false,
    }
}

/// Folders of the account, listed without the slow part of the file details.
/// Counts what it could not read instead of hiding it or giving up.
struct Listing<'a> {
    client: &'a ProtonDriveClient,
    unreadable: AtomicU32,
}

impl Listing<'_> {
    async fn list(&self, folder: &NodeUid) -> Drive<Vec<Node>> {
        let uids = self
            .client
            .enumerate_folder_children_node_uids(folder)
            .await?;
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let nodes = self.client.enumerate_nodes_light(&uids).await?;
        self.miss(uids.len().saturating_sub(nodes.len()));
        Ok(nodes)
    }

    fn miss(&self, count: usize) {
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        self.unreadable.fetch_add(count, Ordering::Relaxed);
    }
}

#[async_trait::async_trait]
impl TreeSource for Listing<'_> {
    type Node = Node;
    type Error = ProtonError;

    async fn children(&self, folder: &NodeUid) -> Drive<Vec<Node>> {
        let listed = retry(&DEFAULT_RETRY_DELAYS, ProtonError::is_retriable, || {
            self.list(folder)
        })
        .await;
        match listed {
            Err(error) if is_local(&error) => {
                self.miss(1);
                Ok(Vec::new())
            }
            other => other,
        }
    }
}

/// Put `top` and everything below it in the index. Returns how many items
/// could not be read.
async fn add_tree(
    client: &ProtonDriveClient,
    index: &mut Index,
    top: Node,
    found: impl Fn(u64),
) -> Result<u32> {
    let source = Listing {
        client,
        unreadable: AtomicU32::new(0),
    };
    // `children` retries by itself.
    let options = WalkOptions::default().with_retry_delays([]);
    let nodes = walk(&source, top, &options, |count| found(count as u64))
        .await
        .map_err(|error| match error {
            WalkError::Source(error) => Error::from(error),
            WalkError::TooManyFolders(_) => {
                Error::Proton("Your Drive has too many folders.".into())
            }
        })?;
    for node in nodes {
        let parent = node.parent_uid.as_ref().map(id);
        index.insert(entry(node, parent, None));
    }
    Ok(source.unreadable.into_inner())
}

pub(crate) struct Scanner<'a> {
    client: &'a ProtonDriveClient,
    photos: ProtonPhotosClient,
    report: Report<'a>,
}

impl<'a> Scanner<'a> {
    pub(crate) fn new(client: &'a ProtonDriveClient, report: Report<'a>) -> Self {
        Self {
            client,
            photos: ProtonPhotosClient::from_drive_client(client.clone()),
            report,
        }
    }

    pub(crate) fn at(&self, stage: Stage, items: u64, total: Option<u64>) {
        (self.report)(Progress {
            stage,
            items,
            total,
        });
    }

    async fn quota(&self) -> Result<Quota> {
        let quota = self.client.quota().await?;
        Ok(Quota {
            used: u64::try_from(quota.used_space).unwrap_or(0),
            max: u64::try_from(quota.max_space).unwrap_or(0),
        })
    }

    async fn poll(&self, volume: &VolumeId, cursor: Option<&DriveEventId>) -> Drive<Poll> {
        changes::poll(self.client, &DriveEventScopeId::new(volume.clone()), cursor).await
    }

    /// Bring the computers up to date: add new ones with their content, and
    /// drop those that are gone.
    pub(crate) async fn computers(&self, index: &mut Index) -> Result<()> {
        let devices = self.client.enumerate_devices().await?;
        let present: HashSet<Id> = devices.iter().map(|d| id(&d.root_folder_uid)).collect();
        let gone: Vec<Id> = index
            .roots()
            .iter()
            .filter(|root| {
                matches!(root.kind, RootKind::Computer { .. }) && !present.contains(&root.id)
            })
            .map(|root| root.id.clone())
            .collect();
        for root in gone {
            index.remove_root(&root);
        }
        for device in devices {
            let top = id(&device.root_folder_uid);
            let mut root = Root {
                id: top.clone(),
                kind: RootKind::Computer {
                    device: device.uid.as_str().to_owned(),
                    platform: match device.device_type {
                        DeviceType::Windows => Platform::Windows,
                        DeviceType::MacOs => Platform::MacOs,
                        DeviceType::Linux => Platform::Linux,
                    },
                    last_sync: device.last_sync_time,
                },
                unreadable: 0,
            };
            let name = device.name.unwrap_or_else(|_| "Unnamed computer".into());
            let mut top_entry = place(&name, &top);
            top_entry.created = device.creation_time;
            if let Some(known) = index.roots().iter().find(|known| known.id == top) {
                root.unreadable = known.unreadable;
                index.add_root(root, top_entry);
                continue;
            }
            index.add_root(root.clone(), top_entry.clone());
            let node = match self.client.get_node(&device.root_folder_uid).await {
                Ok(Some(node)) => Some(node),
                Ok(None) => None,
                Err(error) if is_local(&error) => None,
                Err(error) => return Err(error.into()),
            };
            root.unreadable = match node {
                Some(node) => {
                    let before = index.len() as u64;
                    add_tree(self.client, index, node, |found| {
                        self.at(Stage::Files, before + found, None);
                    })
                    .await?
                }
                None => 1,
            };
            // Again, because the walk put the plain folder in its place.
            index.add_root(root, top_entry);
        }
        Ok(())
    }

    pub(crate) async fn photo_nodes(
        &self,
        uids: &[NodeUid],
        found: impl Fn(u64),
    ) -> Result<Vec<Node>> {
        let mut nodes = Vec::with_capacity(uids.len());
        // Collected, because a stream that holds the closure is not `Send`.
        let requests: Vec<_> = uids
            .chunks(PHOTO_BATCH)
            .map(|batch| {
                retry(
                    &DEFAULT_RETRY_DELAYS,
                    ProtonError::is_retriable,
                    move || self.photos.enumerate_nodes(batch),
                )
            })
            .collect();
        let mut batches = stream::iter(requests).buffered(PHOTO_REQUESTS);
        while let Some(batch) = batches.try_next().await? {
            nodes.extend(batch);
            found(nodes.len() as u64);
        }
        Ok(nodes)
    }

    async fn all_photos(&self, index: &mut Index, top: &Node) -> Result<()> {
        let mut uids: Vec<NodeUid> = Vec::new();
        let mut seen: HashSet<NodeUid> = HashSet::new();
        for item in self.photos.enumerate_timeline().await? {
            if seen.insert(item.uid.clone()) {
                uids.push(item.uid);
            }
        }
        let expected = uids.len() as u64;
        self.at(Stage::Photos, 0, Some(expected));
        let mut nodes = self
            .photo_nodes(&uids, |n| self.at(Stage::Photos, n, Some(expected)))
            .await?;
        // The timeline leaves out what belongs to another photo, such as the
        // video of a live photo.
        let related: Vec<NodeUid> = nodes
            .iter()
            .filter_map(|node| node.photo.as_ref())
            .flat_map(|photo| &photo.related_photo_uids)
            .filter(|uid| seen.insert((*uid).clone()))
            .cloned()
            .collect();
        let expected = expected + related.len() as u64;
        let before = nodes.len() as u64;
        nodes.extend(
            self.photo_nodes(&related, |n| {
                self.at(Stage::Photos, before + n, Some(expected));
            })
            .await?,
        );
        let top_id = id(&top.uid);
        index.remove_root(&top_id);
        index.add_root(
            Root {
                id: top_id.clone(),
                kind: RootKind::Photos,
                unreadable: u32::try_from(seen.len().saturating_sub(nodes.len()))
                    .unwrap_or(u32::MAX),
            },
            place("Photos", &top_id),
        );
        for node in nodes {
            index.insert(entry(node, Some(top_id.clone()), None));
        }
        Ok(())
    }

    async fn trash(&self, index: &mut Index, photos: bool) -> Result<()> {
        self.at(Stage::Trash, 0, None);
        index.remove_root(TRASH);
        index.remove_root(PHOTOS_TRASH);
        let uids = self.client.enumerate_trash_node_uids().await?;
        let items = if uids.is_empty() {
            Vec::new()
        } else {
            self.client.enumerate_trashed_nodes_light(&uids).await?
        };
        let missing = uids.len().saturating_sub(items.len());
        self.add_trash(index, TRASH, RootKind::Trash, items, missing)
            .await?;
        if photos {
            let items = self.photos.enumerate_trash().await?;
            self.add_trash(index, PHOTOS_TRASH, RootKind::PhotosTrash, items, 0)
                .await?;
        }
        Ok(())
    }

    async fn add_trash(
        &self,
        index: &mut Index,
        place_id: &str,
        kind: RootKind,
        items: Vec<TrashedNode>,
        missing: usize,
    ) -> Result<()> {
        // A folder in the trash is not listed, so Proton adds it up.
        let sized: Vec<(Entry, bool)> = stream::iter(items.into_iter().map(|item| async move {
            let uid = item.node.uid.clone();
            let mut entry = entry(
                item.node,
                Some(place_id.into()),
                Some(item.trash_time.unwrap_or(0)),
            );
            if !entry.is_folder() {
                return Ok((entry, true));
            }
            match self.client.get_folder_size(&uid).await {
                Ok(size) => {
                    entry.kind = Kind::Folder {
                        unlisted: size.size,
                    };
                    Ok((entry, true))
                }
                Err(error) if is_local(&error) => Ok((entry, false)),
                Err(error) => Err(Error::from(error)),
            }
        }))
        .buffered(SIZE_REQUESTS)
        .try_collect()
        .await?;
        let missing = missing + sized.iter().filter(|(_, known)| !known).count();
        index.add_root(
            Root {
                id: place_id.into(),
                kind,
                unreadable: u32::try_from(missing).unwrap_or(u32::MAX),
            },
            place("Trash", place_id),
        );
        for (entry, _) in sized {
            index.insert(entry);
        }
        self.at(Stage::Trash, index.total(place_id).files, None);
        Ok(())
    }

    /// Apply what happened on the main volume.
    async fn apply(&self, index: &mut Index, touched: &[Touch]) -> Result<()> {
        let mut seen = HashSet::new();
        let mut changed = Vec::new();
        // The last event about a node tells what it is now.
        for touch in touched.iter().rev() {
            if !seen.insert(&touch.node) {
                continue;
            }
            let node = id(&touch.node);
            let trashed = index.in_trash(&node);
            // What this app moved to the trash is there already. And what was
            // restored would otherwise count as known.
            if touch.removed != trashed {
                index.remove(&node);
            }
            if !touch.removed {
                changed.push(touch.node.clone());
            }
        }
        changed.reverse();
        if changed.is_empty() {
            return Ok(());
        }
        let nodes = self.client.enumerate_nodes_light(&changed).await?;
        let returned: HashSet<&NodeUid> = nodes.iter().map(|node| &node.uid).collect();
        for gone in changed.iter().filter(|uid| !returned.contains(uid)) {
            index.remove(&id(gone));
        }
        for node in nodes {
            let node_id = id(&node.uid);
            let known = index.get(&node_id).is_some();
            let Some(parent) = node.parent_uid.as_ref().map(id) else {
                // The top of a tree. Computers bring their names themselves.
                continue;
            };
            if index.get(&parent).is_none() {
                // In a folder that is new too, which is read with its content
                // when its own turn comes. Or nowhere in this Drive anymore.
                index.remove(&node_id);
            } else if node.is_folder() && !known {
                add_tree(self.client, index, node, |_| {}).await?;
            } else {
                index.insert(entry(node, Some(parent), None));
            }
        }
        Ok(())
    }

    async fn apply_photos(&self, index: &mut Index, top: &Id, touched: &[Touch]) -> Result<()> {
        let mut seen = HashSet::new();
        let mut changed = Vec::new();
        for touch in touched.iter().rev() {
            if !seen.insert(&touch.node) {
                continue;
            }
            let node = id(&touch.node);
            let trashed = index.in_trash(&node);
            // What this app moved to the trash is there already. And what was
            // restored would otherwise count as known.
            if touch.removed != trashed {
                index.remove(&node);
            }
            if !touch.removed && node != *top {
                changed.push(touch.node.clone());
            }
        }
        for node in self.photo_nodes(&changed, |_| {}).await? {
            // An album holds no bytes of its own.
            if node.is_file() {
                index.insert(entry(node, Some(top.clone()), None));
            }
        }
        Ok(())
    }
}

impl Scanner<'_> {
    /// Read these again, wherever they are.
    pub(crate) async fn settle(&self, index: &mut Index, touched: &[Touch]) -> Result<()> {
        let photos = index
            .roots()
            .iter()
            .find(|root| root.kind == RootKind::Photos)
            .map(|root| root.id.clone());
        let volume = photos.as_ref().and_then(|top| Some(uid(top)?.volume_id));
        let (of_photos, of_files): (Vec<Touch>, Vec<Touch>) = touched
            .iter()
            .cloned()
            .partition(|touch| Some(&touch.node.volume_id) == volume.as_ref());
        if !of_files.is_empty() {
            self.apply(index, &of_files).await?;
        }
        if let Some(top) = &photos
            && !of_photos.is_empty()
        {
            self.apply_photos(index, top, &of_photos).await?;
        }
        Ok(())
    }
}

/// Read the whole Drive.
pub(crate) async fn full(client: &ProtonDriveClient, report: Report<'_>) -> Result<Index> {
    let scan = Scanner::new(client, report);
    scan.at(Stage::Files, 0, None);
    let mut index = Index::default();
    index.quota = scan.quota().await?;
    let files = client.get_my_files_folder().await?;
    let photos = scan.photos.get_photos_root().await?;
    // The cursors come first, so a change made during the scan is read on the
    // next update instead of being lost.
    for top in std::iter::once(&files).chain(&photos) {
        let volume = &top.uid.volume_id;
        let cursor = scan.poll(volume, None).await?.cursor;
        index
            .cursors
            .push((volume.as_str().to_owned(), cursor.as_str().to_owned()));
    }

    let mut root = Root {
        id: id(&files.uid),
        kind: RootKind::MyFiles,
        unreadable: 0,
    };
    let top = place("My files", &root.id);
    index.add_root(root.clone(), top.clone());
    root.unreadable = add_tree(client, &mut index, files, |found| {
        scan.at(Stage::Files, found, None);
    })
    .await?;
    index.add_root(root, top);
    scan.computers(&mut index).await?;
    if let Some(top) = &photos {
        scan.all_photos(&mut index, top).await?;
    }
    scan.trash(&mut index, photos.is_some()).await?;
    index.scanned_at = now();
    Ok(index)
}

/// Read what changed in My files, on the computers and in Photos, and nothing
/// else: what an action has to know. `ahead` is up to where that was done
/// before; the cursors of the index itself stay, so that the next [`update`]
/// reads all of it again and what is left out here. `false` when Proton can
/// no longer say.
pub(crate) async fn changes(
    client: &ProtonDriveClient,
    index: &mut Index,
    ahead: &mut Option<Cursors>,
    report: Report<'_>,
) -> Result<bool> {
    let scan = &Scanner::new(client, report);
    scan.at(Stage::Changes, 0, None);
    let cursors = ahead.clone().unwrap_or_else(|| index.cursors.clone());
    if cursors.is_empty() {
        return Ok(false);
    }
    let polls = cursors.into_iter().map(|(volume, cursor)| async move {
        let (volume, cursor) = (VolumeId::new(volume), DriveEventId::new(cursor));
        retry(&DEFAULT_RETRY_DELAYS, ProtonError::is_retriable, || {
            scan.poll(&volume, Some(&cursor))
        })
        .await
        .map(|poll| (volume.as_str().to_owned(), poll))
    });
    let polls = match try_join_all(polls).await {
        Ok(polls) => polls,
        Err(error) if is_local(&error) => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if polls.iter().any(|(_, poll)| poll.gap) {
        return Ok(false);
    }
    let mut touched = Vec::new();
    let mut read = Vec::with_capacity(polls.len());
    for (volume, poll) in polls {
        read.push((volume, poll.cursor.as_str().to_owned()));
        touched.extend(poll.touched);
    }
    scan.settle(index, &touched).await?;
    *ahead = Some(read);
    Ok(true)
}

/// Read what changed since `index` was made. `None` when Proton can no longer
/// say, and the whole Drive has to be read again.
pub(crate) async fn update(
    client: &ProtonDriveClient,
    mut index: Index,
    report: Report<'_>,
) -> Result<Option<Index>> {
    let scan = Scanner::new(client, report);
    scan.at(Stage::Changes, 0, None);
    let photos = scan.photos.get_photos_root().await?;
    let main = client.main_volume_id().await?;
    let known_photos = index
        .roots()
        .iter()
        .find(|root| root.kind == RootKind::Photos)
        .map(|root| root.id.clone());
    if index.cursors.is_empty() || photos.is_some() != known_photos.is_some() {
        return Ok(None);
    }

    let mut quiet = true;
    let mut cursors = Vec::with_capacity(index.cursors.len());
    for (volume, cursor) in index.cursors.clone() {
        let volume = VolumeId::new(volume);
        let poll = match scan.poll(&volume, Some(&DriveEventId::new(cursor))).await {
            Ok(poll) if !poll.gap => poll,
            Ok(_) => return Ok(None),
            Err(error) if is_local(&error) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        cursors.push((volume.as_str().to_owned(), poll.cursor.as_str().to_owned()));
        if poll.touched.is_empty() {
            continue;
        }
        quiet = false;
        if volume == main {
            scan.apply(&mut index, &poll.touched).await?;
        } else if let Some(top) = &known_photos
            && uid(top).is_some_and(|top| top.volume_id == volume)
        {
            scan.apply_photos(&mut index, top, &poll.touched).await?;
        }
    }
    scan.computers(&mut index).await?;
    if !quiet {
        scan.trash(&mut index, photos.is_some()).await?;
    }
    index.quota = scan.quota().await?;
    index.cursors = cursors;
    index.scanned_at = now();
    Ok(Some(index))
}

/// Read what finding duplicates needs. Hands out the index now and then, so
/// that a stop loses little of the work. `false` when it ended early because
/// something else is `wanted` first.
pub(crate) async fn compare(
    client: &ProtonDriveClient,
    index: &mut Index,
    report: Report<'_>,
    keep: impl Fn(&Index),
    wanted: impl Fn() -> bool,
) -> Result<bool> {
    let files: Vec<NodeUid> = index.to_compare().iter().filter_map(|id| uid(id)).collect();
    let total = Some(files.len() as u64);
    let mut done = 0;
    for (n, batch) in files.chunks(COMPARE_BATCH).enumerate() {
        if wanted() {
            return Ok(false);
        }
        report(Progress {
            stage: Stage::Comparing,
            items: done,
            total,
        });
        let nodes = retry(&DEFAULT_RETRY_DELAYS, ProtonError::is_retriable, || {
            client.enumerate_nodes(batch)
        })
        .await?;
        for node in nodes {
            let node_id = id(&node.uid);
            // Only the details. Where it is, the change feed says.
            let Some(known) = index.get(&node_id) else {
                continue;
            };
            let mut entry = entry(node, known.parent.clone(), known.trashed);
            if let Kind::File(file) = &mut entry.kind {
                file.detailed = true;
            }
            index.insert(entry);
        }
        done += batch.len() as u64;
        if n % 20 == 19 {
            keep(index);
        }
    }
    Ok(true)
}
