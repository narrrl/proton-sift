//! Changing the Drive. Everything here first reads what happened since the
//! index was made, and leaves alone what is no longer as people saw it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use proton_drive_rs::{Node, NodeKind, ProtonDriveClient, RevisionState};
use proton_drive_tree_rs::changes::Touch;
use proton_sdk::error::ProtonError;
use proton_sdk::ids::{DeviceUid, NodeUid};
use sift_core::{Action, Id, Index, Kind, Outcome, RootKind, Seen, Skipped, Versions, check_name};

use crate::scan::{self, Cursors, Report, Scanner, Stage, id, uid};
use crate::{Error, Result};

const GONE: &str = "It is gone.";

type Done = Vec<(NodeUid, std::result::Result<(), ProtonError>)>;

/// An action that waits for its turn.
pub(crate) struct Request {
    pub(crate) action: Action,
    /// What people decided by.
    pub(crate) seen: HashMap<Id, Seen>,
    /// Proton was asked before, and the answer got lost.
    pub(crate) sent: AtomicBool,
}

impl Request {
    /// Whether both can go to Proton in one request. Not when something of
    /// `later` holds something of this: it was a different folder then.
    pub(crate) fn goes_with(&self, later: &Self, index: &Index) -> bool {
        let (Action::Trash(first), Action::Trash(then)) = (&self.action, &later.action) else {
            return false;
        };
        let then: HashSet<&Id> = then.iter().collect();
        !first.iter().any(|id| {
            index
                .trail(id)
                .iter()
                .any(|(above, _)| then.contains(above))
        })
    }
}

/// Why an action did not happen.
enum Fault {
    /// It cannot happen like this.
    Its(Error),
    /// It could work later, for example with a connection.
    Not(Error),
}

impl From<ProtonError> for Fault {
    fn from(error: ProtonError) -> Self {
        if scan::is_local(&error) {
            Self::Its(error.into())
        } else {
            Self::Not(error.into())
        }
    }
}

impl From<Error> for Fault {
    fn from(error: Error) -> Self {
        match error {
            Error::Proton(_) => Self::Its(error),
            _ => Self::Not(error),
        }
    }
}

type Tried<T> = std::result::Result<T, Fault>;

struct Work<'a> {
    client: &'a ProtonDriveClient,
    scan: Scanner<'a>,
    /// What people decided by.
    seen: HashMap<Id, Seen>,
    index: Index,
    outcome: Outcome,
    /// What to read again afterwards.
    touched: Vec<Touch>,
}

pub(crate) struct Acted {
    pub(crate) index: Index,
    /// Up to where the changes in `index` were read.
    pub(crate) ahead: Option<Cursors>,
    /// An error is about the request itself, so that trying again is no use.
    pub(crate) outcome: Result<Outcome>,
}

/// Do what `requests` ask for, which is one action or several that go
/// together. An error means that they can be tried again.
pub(crate) async fn act(
    client: &ProtonDriveClient,
    mut index: Index,
    mut ahead: Option<Cursors>,
    requests: &[Arc<Request>],
    report: Report<'_>,
) -> Result<Acted> {
    if !scan::changes(client, &mut index, &mut ahead, report).await? {
        index = scan::full(client, report).await?;
        ahead = None;
    }
    let scan = Scanner::new(client, report);
    scan.at(Stage::Acting, 0, None);
    let before = index.clone();
    let mut work = Work {
        client,
        scan,
        seen: HashMap::new(),
        index,
        outcome: Outcome::default(),
        touched: Vec::new(),
    };
    for request in requests {
        work.seen.extend(request.seen.clone());
    }
    match work.run(requests).await {
        Ok(()) => {
            let (index, outcome) = work.finish().await;
            Ok(Acted {
                index,
                ahead,
                outcome: Ok(outcome),
            })
        }
        Err(Fault::Its(error)) => Ok(Acted {
            index: before,
            ahead,
            outcome: Err(error),
        }),
        Err(Fault::Not(error)) => Err(error),
    }
}

/// The older versions of a file, as Proton lists them now.
pub(crate) async fn versions(client: &ProtonDriveClient, file: &str) -> Result<Versions> {
    let file = uid(file).ok_or(Error::Proton(GONE.into()))?;
    let mut found = Versions::default();
    for revision in client.enumerate_revisions(&file).await? {
        if revision.state == RevisionState::Superseded {
            found.bytes += u64::try_from(revision.size_on_storage).unwrap_or(0);
            found.ids.push(revision.revision_id);
        }
    }
    Ok(found)
}

fn uids(ids: &[Id]) -> Vec<NodeUid> {
    ids.iter().filter_map(|id| uid(id)).collect()
}

fn named(name: &str) -> Result<&str> {
    check_name(name).map_err(|why| Error::Proton(why.into()))
}

impl Work<'_> {
    async fn run(&mut self, requests: &[Arc<Request>]) -> Tried<()> {
        let [first, ..] = requests else {
            return Ok(());
        };
        match &first.action {
            // Only these come together with others.
            Action::Trash(_) => {
                let ids: Vec<Id> = requests
                    .iter()
                    .flat_map(|request| request.action.ids())
                    .cloned()
                    .collect();
                let ids = self.without_done(ids, requests).await?;
                self.trash(&ids, requests).await?;
            }
            Action::TrashCopies(ids) => {
                let ids = self.without_done(ids.clone(), requests).await?;
                self.trash_copies(&ids, requests).await?;
            }
            Action::Restore(ids) => {
                let ids = self.in_trash(ids);
                if !ids.is_empty() {
                    let done = self.restore(&ids).await?;
                    self.record(done, false);
                }
            }
            Action::Delete(ids) => {
                let ids = self.in_trash(ids);
                if !ids.is_empty() {
                    let done = self.client.delete_nodes(&uids(&ids)).await?;
                    self.record(done, true);
                }
            }
            Action::DeleteVersions { file, versions, .. } => {
                self.delete_versions(file, versions).await?;
            }
            Action::RemoveComputer(root) => self.remove_computer(root).await?,
            Action::Rename { id, name } => self.rename(id, name).await?,
            Action::CreateFolder { parent, name } => {
                let name = named(name)?;
                if !self.index.item(parent).is_some_and(|item| item.can_hold) {
                    return Err(Error::Proton("That folder is gone.".into()).into());
                }
                let parent = uid(parent).ok_or(Error::Proton(GONE.into()))?;
                let made = self.client.create_folder(&parent, name, None).await?;
                self.done(id(&made));
                self.touch(made, false);
            }
            Action::Move { id: what, to } => {
                if !self.index.can_move(what, to) {
                    return Err(Error::Proton("It can’t be moved there.".into()).into());
                }
                if let (Some(node), Some(folder)) = (uid(what), uid(to)) {
                    self.client.move_node(&node, &folder).await?;
                    self.done(what.clone());
                    self.touch(node, false);
                }
            }
        }
        Ok(())
    }

    /// Nothing can return to a folder that is in the trash itself. What went
    /// last returns first, as the folder of earlier things can be among it.
    /// Where that order was not enough, a second try is.
    async fn restore(&self, ids: &[Id]) -> Tried<Done> {
        let mut nodes = uids(ids);
        nodes.reverse();
        let (mut done, failed): (Done, Done) = self
            .client
            .restore_nodes(&nodes)
            .await?
            .into_iter()
            .partition(|(_, result)| result.is_ok());
        if done.is_empty() || failed.is_empty() {
            done.extend(failed);
            return Ok(done);
        }
        let again: Vec<NodeUid> = failed.into_iter().map(|(node, _)| node).collect();
        done.extend(self.client.restore_nodes(&again).await?);
        Ok(done)
    }

    /// After a lost answer: take what did go to the trash as done.
    async fn without_done(&mut self, ids: Vec<Id>, requests: &[Arc<Request>]) -> Tried<Vec<Id>> {
        if !requests.iter().any(|r| r.sent.load(Ordering::Relaxed)) {
            return Ok(ids);
        }
        let nodes = self.fetch(&ids).await?;
        let (done, left): (Vec<Id>, Vec<Id>) = ids
            .into_iter()
            .partition(|id| nodes.get(id).is_some_and(|node| node.trashed));
        for id in done {
            self.outcome.bytes += self.seen.get(&id).map_or(0, |seen| seen.total.bytes);
            self.done(id);
        }
        Ok(left)
    }

    fn done(&mut self, id: Id) {
        self.outcome.done.push(id);
    }

    fn touch(&mut self, node: NodeUid, removed: bool) {
        self.touched.push(Touch {
            node,
            parent: None,
            removed,
        });
    }

    fn skip(&mut self, id: &str, why: impl Into<String>) {
        // By its old name: it can be gone from the new index.
        let skipped = match self.seen.get(id) {
            Some(seen) => Skipped {
                name: seen.name.clone(),
                why: why.into(),
            },
            None => self.index.skip(id, why),
        };
        self.outcome.skipped.push(skipped);
    }

    fn photo_volume(&self) -> Option<NodeUid> {
        let root = |root: &&sift_core::Root| root.kind == RootKind::Photos;
        uid(&self.index.roots().iter().find(root)?.id)
    }

    /// Take in what Proton answered for each item.
    fn record(&mut self, done: Done, removed: bool) {
        for (node, result) in done {
            let node_id = id(&node);
            match result {
                Ok(()) => {
                    self.outcome.bytes += self.index.total(&node_id).bytes;
                    self.done(node_id);
                    self.touch(node, removed);
                }
                Err(error) => self.skip(&node_id, Error::from(error).to_string()),
            }
        }
    }

    /// Ask Proton for these items right now. The change feed can be a moment
    /// behind.
    async fn fetch(&self, ids: &[Id]) -> Tried<HashMap<Id, Node>> {
        let photos = self.photo_volume().map(|top| top.volume_id);
        let (photos, files): (Vec<NodeUid>, Vec<NodeUid>) = uids(ids)
            .into_iter()
            .partition(|uid| Some(&uid.volume_id) == photos.as_ref());
        let mut nodes = Vec::with_capacity(ids.len());
        if !files.is_empty() {
            nodes = self.client.enumerate_nodes_light(&files).await?;
        }
        if !photos.is_empty() {
            nodes.extend(self.scan.photo_nodes(&photos, |_| {}).await?);
        }
        Ok(nodes
            .into_iter()
            .map(|node| (id(&node.uid), node))
            .collect())
    }

    /// What must not be touched, and why.
    async fn check(&self, ids: &[Id]) -> Tried<HashMap<Id, &'static str>> {
        let nodes = self.fetch(ids).await?;
        let check = |id: &Id| -> std::result::Result<(), &'static str> {
            // A copy that stays was not chosen, so nobody saw it that way.
            if let Some(seen) = self.seen.get(id) {
                self.index.still_as(seen, id)?;
            } else if self.index.get(id).is_none() {
                return Err(GONE);
            }
            if !self.index.item(id).is_some_and(|item| item.can_trash) {
                return Err("It can’t be moved to the trash.");
            }
            let node = nodes.get(id).ok_or(GONE)?;
            if node.trashed {
                return Err("It is in the trash already.");
            }
            let known = self.index.get(id).and_then(|entry| entry.file());
            if let (
                Some(known),
                NodeKind::File {
                    active_revision_id, ..
                },
            ) = (known, &node.kind)
                && known.revision != *active_revision_id
            {
                return Err("It changed meanwhile.");
            }
            Ok(())
        };
        Ok(ids
            .iter()
            .filter_map(|id| Some((id.clone(), check(id).err()?)))
            .collect())
    }

    async fn trash(&mut self, ids: &[Id], requests: &[Arc<Request>]) -> Tried<()> {
        let ids = self.index.topmost(ids);
        let bad = self.check(&ids).await?;
        let mut good = Vec::with_capacity(ids.len());
        for id in ids {
            match bad.get(&id) {
                Some(why) => self.skip(&id, *why),
                None => good.push(id),
            }
        }
        self.trash_checked(&good, requests).await
    }

    async fn trash_copies(&mut self, ids: &[Id], requests: &[Arc<Request>]) -> Tried<()> {
        // From the new index: content that changed since is no copy there.
        let (sets, skipped) = self.index.copy_sets(ids);
        self.outcome.skipped.extend(skipped);
        let all: Vec<Id> = sets
            .iter()
            .flat_map(|set| set.keep.iter().chain(&set.trash))
            .cloned()
            .collect();
        if all.is_empty() {
            return Ok(());
        }
        let bad = self.check(&all).await?;
        let mut good = Vec::new();
        for set in sets {
            let stays = set.keep.iter().any(|id| !bad.contains_key(id));
            for id in set.trash {
                match bad.get(&id) {
                    Some(why) => self.skip(&id, *why),
                    None if !stays => self.skip(&id, "The copy to keep changed meanwhile."),
                    None => good.push(id),
                }
            }
        }
        // A file in a folder that goes, goes with it.
        let good = self.index.topmost(&good);
        self.trash_checked(&good, requests).await
    }

    async fn trash_checked(&mut self, ids: &[Id], requests: &[Arc<Request>]) -> Tried<()> {
        if ids.is_empty() {
            return Ok(());
        }
        // The video of a live photo goes with its photo.
        let parts = self.index.parts_of(ids);
        let nodes = [uids(ids), uids(&parts)].concat();
        for request in requests {
            request.sent.store(true, Ordering::Relaxed);
        }
        let mut done = self.client.trash_nodes(&nodes).await?;
        // Proton may take the parts along by itself, and then refuse them.
        let parts: HashSet<Id> = parts.into_iter().collect();
        done.retain(|(node, result)| result.is_ok() || !parts.contains(&id(node)));
        let mut gone = Vec::with_capacity(done.len());
        for (node, result) in done {
            let node = id(&node);
            match result {
                Ok(()) => {
                    self.outcome.bytes += self.index.total(&node).bytes;
                    self.done(node.clone());
                    gone.push(node);
                }
                Err(error) => self.skip(&node, Error::from(error).to_string()),
            }
        }
        // Where they are now is known. Listing the whole trash for it takes
        // long, so that waits until nothing else does.
        self.index.to_trash(&gone, scan::now());
        Ok(())
    }

    /// What is in the trash. Only that can be restored or deleted for good.
    fn in_trash(&mut self, ids: &[Id]) -> Vec<Id> {
        let trash: HashSet<Id> = self.index.all_trash().into_iter().collect();
        let (good, bad): (Vec<Id>, Vec<Id>) =
            ids.iter().cloned().partition(|id| trash.contains(id));
        for id in bad {
            self.skip(&id, "It is no longer in the trash.");
        }
        good
    }

    async fn delete_versions(&mut self, file: &Id, versions: &[String]) -> Tried<()> {
        if let Err(why) = self.still(file) {
            self.skip(file, why);
            return Ok(());
        }
        let Some(node) = uid(file) else {
            return Ok(());
        };
        let mut failed = None;
        for revision in self.client.enumerate_revisions(&node).await? {
            // Never the current one, and nothing people were not asked about.
            if revision.state != RevisionState::Superseded
                || !versions.contains(&revision.revision_id)
            {
                continue;
            }
            match self
                .client
                .delete_revision(&node, &revision.revision_id)
                .await
            {
                Ok(()) => {
                    self.outcome.bytes += u64::try_from(revision.size_on_storage).unwrap_or(0);
                    if self.outcome.done.is_empty() {
                        self.done(file.clone());
                    }
                }
                Err(error) => failed = Some(Error::from(error).to_string()),
            }
        }
        if let Some(why) = failed {
            self.skip(file, why);
        }
        self.touch(node, false);
        Ok(())
    }

    fn still(&self, id: &Id) -> std::result::Result<(), &'static str> {
        self.index.still_as(self.seen.get(id).ok_or(GONE)?, id)
    }

    fn device(&self, root: &str) -> Option<DeviceUid> {
        self.index.roots().iter().find_map(|known| {
            let RootKind::Computer { device, .. } = &known.kind else {
                return None;
            };
            (&*known.id == root).then(|| DeviceUid::new(device.as_str()))
        })
    }

    async fn remove_computer(&mut self, root: &Id) -> Tried<()> {
        let device = self.device(root);
        match (self.still(root), device) {
            (Err(why), _) => self.skip(root, why),
            (Ok(()), None) => self.skip(root, GONE),
            (Ok(()), Some(device)) => {
                self.client.delete_device(&device).await?;
                self.outcome.bytes = self.index.total(root).bytes;
                self.done(root.clone());
                self.index.remove_root(root);
            }
        }
        Ok(())
    }

    async fn rename(&mut self, id: &Id, name: &str) -> Tried<()> {
        let name = named(name)?;
        if let Some(device) = self.device(id) {
            self.client.rename_device(&device, name).await?;
            if self.scan.computers(&mut self.index).await.is_err() {
                tracing::warn!("the computers could not be read after a change");
            }
            self.done(id.clone());
            return Ok(());
        }
        let (Some(item), Some(node)) = (self.index.item(id), uid(id)) else {
            return Err(Error::Proton(GONE.into()).into());
        };
        if !item.can_change {
            return Err(Error::Proton("It can’t be renamed.".into()).into());
        }
        let media_type = self.index.get(id).and_then(|entry| match &entry.kind {
            Kind::File(file) => Some(file.media_type.clone()),
            Kind::Folder { .. } => None,
        });
        self.client
            .rename_node(&node, name, media_type.as_deref())
            .await?;
        self.done(id.clone());
        self.touch(node, false);
        Ok(())
    }

    /// Read again what was changed. When that fails, for example without a
    /// connection, the next update makes up for it: the change feed names the
    /// same items.
    async fn finish(mut self) -> (Index, Outcome) {
        if self.touched.is_empty() {
            return (self.index, self.outcome);
        }
        let mut plain = self.index.clone();
        for touch in &self.touched {
            if touch.removed {
                plain.remove(&id(&touch.node));
            }
        }
        match self.scan.settle(&mut self.index, &self.touched).await {
            Ok(()) => (self.index, self.outcome),
            Err(_) => {
                tracing::warn!("the index could not be brought up to date after a change");
                (plain, self.outcome)
            }
        }
    }
}
