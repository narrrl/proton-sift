//! Changing the Drive. Everything here first reads what happened since the
//! index was made, and leaves alone what is no longer as people saw it.

use std::collections::{HashMap, HashSet};

use proton_drive_rs::{Node, NodeKind, ProtonDriveClient, RevisionState};
use proton_drive_tree_rs::changes::Touch;
use proton_sdk::error::ProtonError;
use proton_sdk::ids::{DeviceUid, NodeUid};
use sift_core::{Action, Id, Index, Kind, Outcome, RootKind, Versions, check_name};

use crate::scan::{self, Report, Scanner, Stage, id, uid};
use crate::{Error, Result};

const GONE: &str = "It is gone.";

type Done = Vec<(NodeUid, std::result::Result<(), ProtonError>)>;

struct Work<'a> {
    client: &'a ProtonDriveClient,
    scan: Scanner<'a>,
    /// What people decided by.
    seen: &'a Index,
    index: Index,
    outcome: Outcome,
    /// What to read again afterwards.
    touched: Vec<Touch>,
}

pub(crate) async fn act(
    client: &ProtonDriveClient,
    seen: &Index,
    action: &Action,
    report: Report<'_>,
) -> Result<(Index, Outcome)> {
    let index = scan::update(client, seen.clone(), report)
        .await?
        .ok_or_else(|| {
            Error::Proton("Too much changed in your Drive. Read everything again first.".into())
        })?;
    let scan = Scanner::new(client, report);
    scan.at(Stage::Acting, 0, None);
    let mut work = Work {
        client,
        scan,
        seen,
        index,
        outcome: Outcome::default(),
        touched: Vec::new(),
    };
    match action {
        Action::Trash(ids) => work.trash(ids).await?,
        Action::TrashCopies(ids) => work.trash_copies(ids).await?,
        Action::Restore(ids) => {
            let done = client.restore_nodes(&uids(ids)).await?;
            work.record(done, false);
        }
        Action::Delete(ids) => {
            let ids = work.in_trash(ids);
            if !ids.is_empty() {
                let done = client.delete_nodes(&uids(&ids)).await?;
                work.record(done, true);
            }
        }
        Action::DeleteVersions { file, versions, .. } => {
            work.delete_versions(file, versions).await?;
        }
        Action::RemoveComputer(root) => work.remove_computer(root).await?,
        Action::Rename { id, name } => work.rename(id, name).await?,
        Action::CreateFolder { parent, name } => {
            let name = named(name)?;
            if !work.index.item(parent).is_some_and(|item| item.can_hold) {
                return Err(Error::Proton("That folder is gone.".into()));
            }
            let parent = uid(parent).ok_or(Error::Proton(GONE.into()))?;
            let made = client.create_folder(&parent, name, None).await?;
            work.done(id(&made));
            work.touch(made, false);
        }
        Action::Move { id: what, to } => {
            if !work.index.can_move(what, to) {
                return Err(Error::Proton("It can’t be moved there.".into()));
            }
            if let (Some(node), Some(folder)) = (uid(what), uid(to)) {
                client.move_node(&node, &folder).await?;
                work.done(what.clone());
                work.touch(node, false);
            }
        }
    }
    Ok(work.finish().await)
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
        let skipped = self.seen.skip(id, why);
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
    async fn fetch(&self, ids: &[Id]) -> Result<HashMap<Id, Node>> {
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
    async fn check(&self, ids: &[Id]) -> Result<HashMap<Id, &'static str>> {
        let nodes = self.fetch(ids).await?;
        let check = |id: &Id| -> std::result::Result<(), &'static str> {
            self.index.still_as(self.seen, id)?;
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

    async fn trash(&mut self, ids: &[Id]) -> Result<()> {
        let ids = self.seen.topmost(ids);
        let bad = self.check(&ids).await?;
        let mut good = Vec::with_capacity(ids.len());
        for id in ids {
            match bad.get(&id) {
                Some(why) => self.skip(&id, *why),
                None => good.push(id),
            }
        }
        self.trash_checked(&good).await
    }

    async fn trash_copies(&mut self, ids: &[Id]) -> Result<()> {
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
        self.trash_checked(&good).await
    }

    async fn trash_checked(&mut self, ids: &[Id]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let chosen: HashSet<&Id> = ids.iter().collect();
        // The video of a live photo goes with its photo.
        let parts: HashSet<Id> = self
            .index
            .entries()
            .filter(|entry| {
                entry
                    .file()
                    .and_then(|file| file.companion_of.as_ref())
                    .is_some_and(|photo| chosen.contains(photo))
                    && !chosen.contains(&entry.id)
            })
            .map(|entry| entry.id.clone())
            .collect();
        let mut nodes = uids(ids);
        nodes.extend(parts.iter().filter_map(|id| uid(id)));
        let mut done = self.client.trash_nodes(&nodes).await?;
        // Proton may take the parts along by itself, and then refuse them.
        done.retain(|(node, result)| result.is_ok() || !parts.contains(&id(node)));
        self.record(done, true);
        Ok(())
    }

    /// Only what is in the trash can be deleted for good.
    fn in_trash(&mut self, ids: &[Id]) -> Vec<Id> {
        let trash: HashSet<Id> = self.index.all_trash().into_iter().collect();
        let (good, bad): (Vec<Id>, Vec<Id>) =
            ids.iter().cloned().partition(|id| trash.contains(id));
        for id in bad {
            self.skip(&id, "It is no longer in the trash.");
        }
        good
    }

    async fn delete_versions(&mut self, file: &Id, versions: &[String]) -> Result<()> {
        if let Err(why) = self.index.still_as(self.seen, file) {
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

    fn device(&self, root: &str) -> Option<DeviceUid> {
        self.index.roots().iter().find_map(|known| {
            let RootKind::Computer { device, .. } = &known.kind else {
                return None;
            };
            (&*known.id == root).then(|| DeviceUid::new(device.as_str()))
        })
    }

    async fn remove_computer(&mut self, root: &Id) -> Result<()> {
        let device = self.device(root);
        match (self.index.still_as(self.seen, root), device) {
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

    async fn rename(&mut self, id: &Id, name: &str) -> Result<()> {
        let name = named(name)?;
        if let Some(device) = self.device(id) {
            self.client.rename_device(&device, name).await?;
            self.done(id.clone());
            return Ok(());
        }
        let (Some(item), Some(node)) = (self.index.item(id), uid(id)) else {
            return Err(Error::Proton(GONE.into()));
        };
        if !item.can_change {
            return Err(Error::Proton("It can’t be renamed.".into()));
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

    /// Bring the index in line with what was done. When that fails, for
    /// example without a connection, the next update makes up for it: the
    /// change feed names the same items.
    async fn finish(mut self) -> (Index, Outcome) {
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
