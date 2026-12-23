use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use zeroize::Zeroize as _;

/// A Drive node's ID, `volume~link`.
pub type Id = Arc<str>;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    /// Encrypted bytes on Proton's storage, which is what counts against the
    /// quota.
    pub stored: u64,
    pub media_type: String,
    pub revision: Option<String>,
    /// Size of the content, once the file's details were read.
    pub size: Option<u64>,
    /// SHA-1 of the content as the uploader stated it, in lowercase hex.
    pub sha1: Option<String>,
    /// The details were read. A file can still have no size or hash then,
    /// because some clients leave them out.
    pub detailed: bool,
    /// The photo this file belongs to, such as the video of a live photo.
    pub companion_of: Option<Id>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Folder {
        /// The bytes below a folder whose content is not in the index: a
        /// folder in the trash.
        unlisted: u64,
    },
    File(FileInfo),
}

/// One file or folder.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: Id,
    /// `None` only for the top folder of a [`Root`].
    pub parent: Option<Id>,
    pub name: String,
    pub kind: Kind,
    /// Seconds since the epoch.
    pub created: i64,
    pub modified: i64,
    pub shared: bool,
    /// When it went to the trash, if it is there and Proton said.
    pub trashed: Option<i64>,
}

impl Entry {
    pub fn is_folder(&self) -> bool {
        matches!(self.kind, Kind::Folder { .. })
    }

    pub fn file(&self) -> Option<&FileInfo> {
        match &self.kind {
            Kind::File(file) => Some(file),
            Kind::Folder { .. } => None,
        }
    }

    fn own_bytes(&self) -> u64 {
        match &self.kind {
            Kind::File(file) => file.stored,
            Kind::Folder { unlisted } => *unlisted,
        }
    }
}

/// Names never reach a log through a stray `{:?}`.
impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("folder", &self.is_folder())
            .finish_non_exhaustive()
    }
}

/// Locking the app drops the index. The names go with it.
impl Drop for Entry {
    fn drop(&mut self) {
        self.name.zeroize();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RootKind {
    MyFiles,
    Computer {
        device: String,
        platform: Platform,
        last_sync: Option<i64>,
    },
    Photos,
    Trash,
    PhotosTrash,
}

/// A separate tree of the account.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Root {
    /// ID of its top folder in the index.
    pub id: Id,
    pub kind: RootKind,
    /// Items that could not be decrypted, and folders that could not be listed.
    pub unreadable: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quota {
    /// Used by the whole Proton account, mail included.
    pub used: u64,
    pub max: u64,
}

/// What a folder holds, or one file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Total {
    pub bytes: u64,
    pub files: u64,
    pub folders: u64,
}

/// Everything the app knows about a Drive.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct Index {
    roots: Vec<Root>,
    entries: HashMap<Id, Entry>,
    children: HashMap<Id, Vec<Id>>,
    totals: OnceLock<HashMap<Id, Total>>,
    pub quota: Quota,
    /// Seconds since the epoch.
    pub scanned_at: i64,
    /// Volume ID and the event its changes are read from next.
    pub cursors: Vec<(String, String)>,
}

/// The index without what can be derived.
#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    roots: Vec<Root>,
    entries: Vec<Entry>,
    quota: Quota,
    scanned_at: i64,
    cursors: Vec<(String, String)>,
}

impl From<Saved> for Index {
    fn from(saved: Saved) -> Self {
        let mut index = Self {
            roots: saved.roots,
            quota: saved.quota,
            scanned_at: saved.scanned_at,
            cursors: saved.cursors,
            ..Self::default()
        };
        for entry in saved.entries {
            index.insert(entry);
        }
        index
    }
}

impl From<Index> for Saved {
    fn from(index: Index) -> Self {
        Self {
            roots: index.roots,
            entries: index.entries.into_values().collect(),
            quota: index.quota,
            scanned_at: index.scanned_at,
            cursors: index.cursors,
        }
    }
}

impl Index {
    pub fn roots(&self) -> &[Root] {
        &self.roots
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id)
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn children(&self, id: &str) -> impl Iterator<Item = &Entry> {
        self.children
            .get(id)
            .into_iter()
            .flatten()
            .filter_map(|id| self.entries.get(id))
    }

    /// Add a tree by its top folder, replacing the root of the same ID.
    /// What is below it stays.
    pub fn add_root(&mut self, root: Root, mut top: Entry) {
        top.parent = None;
        match self.roots.iter_mut().find(|known| known.id == root.id) {
            Some(known) => *known = root,
            None => self.roots.push(root),
        }
        self.insert(top);
    }

    /// Remove a tree with everything in it.
    pub fn remove_root(&mut self, id: &str) {
        self.roots.retain(|root| &*root.id != id);
        self.remove(id);
    }

    /// Add an entry, or update the one with its ID. A folder keeps its
    /// children, wherever it is now. A file of the same revision keeps the
    /// details that were read before.
    pub fn insert(&mut self, mut entry: Entry) {
        self.totals.take();
        if let Some(known) = self.entries.get(&entry.id) {
            if let (Kind::File(new), Kind::File(old)) = (&mut entry.kind, &known.kind)
                && !new.detailed
                && old.detailed
                && new.revision.is_some()
                && new.revision == old.revision
            {
                new.size = old.size;
                new.sha1.clone_from(&old.sha1);
                new.detailed = true;
            }
            if known.parent != entry.parent {
                let id = entry.id.clone();
                self.detach(&id);
            }
        }
        let attached = self
            .entries
            .get(&entry.id)
            .is_some_and(|known| known.parent == entry.parent);
        if !attached && let Some(parent) = &entry.parent {
            self.children
                .entry(parent.clone())
                .or_default()
                .push(entry.id.clone());
        }
        self.entries.insert(entry.id.clone(), entry);
    }

    /// Take the entry off its parent's list and leave it without a parent.
    fn detach(&mut self, id: &str) {
        let Some(parent) = self.entries.get_mut(id).and_then(|e| e.parent.take()) else {
            return;
        };
        if let Some(siblings) = self.children.get_mut(&parent) {
            siblings.retain(|sibling| &**sibling != id);
            if siblings.is_empty() {
                self.children.remove(&parent);
            }
        }
    }

    /// Remove an entry with everything below it.
    pub fn remove(&mut self, id: &str) {
        if !self.entries.contains_key(id) {
            return;
        }
        self.totals.take();
        self.detach(id);
        let mut doomed: Vec<Id> = vec![Id::from(id)];
        while let Some(id) = doomed.pop() {
            self.entries.remove(&id);
            doomed.extend(self.children.remove(&id).unwrap_or_default());
        }
    }

    /// The sum of an entry and everything below it.
    pub fn total(&self, id: &str) -> Total {
        self.totals
            .get_or_init(|| self.add_up())
            .get(id)
            .copied()
            .unwrap_or_default()
    }

    fn add_up(&self) -> HashMap<Id, Total> {
        // Parents before children, so the reverse adds children up first. The
        // set guards against a loop, which Drive should never report.
        let mut order: Vec<&Entry> = Vec::with_capacity(self.entries.len());
        let mut seen: HashSet<&str> = HashSet::with_capacity(self.entries.len());
        let mut open: Vec<&Entry> = self.roots.iter().filter_map(|r| self.get(&r.id)).collect();
        while let Some(entry) = open.pop() {
            if seen.insert(&entry.id) {
                order.push(entry);
                open.extend(self.children(&entry.id));
            }
        }
        let mut totals: HashMap<Id, Total> = HashMap::with_capacity(order.len());
        for entry in order.into_iter().rev() {
            let own = totals.entry(entry.id.clone()).or_default();
            own.bytes += entry.own_bytes();
            if !entry.is_folder() {
                own.files += 1;
            }
            let own = *own;
            if let Some(parent) = &entry.parent {
                let above = totals.entry(parent.clone()).or_default();
                above.bytes += own.bytes;
                above.files += own.files;
                above.folders += own.folders + u64::from(entry.is_folder());
            }
        }
        totals
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn folder(id: &str, parent: Option<&str>) -> Entry {
        Entry {
            id: id.into(),
            parent: parent.map(Id::from),
            name: id.into(),
            kind: Kind::Folder { unlisted: 0 },
            created: 0,
            modified: 0,
            shared: false,
            trashed: None,
        }
    }

    pub fn file(id: &str, parent: &str, stored: u64) -> Entry {
        let mut entry = folder(id, Some(parent));
        entry.kind = Kind::File(FileInfo {
            stored,
            media_type: String::new(),
            revision: Some("r1".into()),
            size: None,
            sha1: None,
            detailed: false,
            companion_of: None,
        });
        entry
    }

    pub fn root(id: &str, kind: RootKind) -> Root {
        Root {
            id: id.into(),
            kind,
            unreadable: 0,
        }
    }

    fn sample() -> Index {
        let mut index = Index::default();
        index.add_root(root("top", RootKind::MyFiles), folder("top", None));
        for entry in [
            folder("a", Some("top")),
            folder("b", Some("a")),
            file("1", "top", 1),
            file("2", "a", 10),
            file("3", "b", 100),
        ] {
            index.insert(entry);
        }
        index
    }

    fn total(bytes: u64, files: u64, folders: u64) -> Total {
        Total {
            bytes,
            files,
            folders,
        }
    }

    #[test]
    fn a_folder_counts_everything_below_it() {
        let index = sample();
        assert_eq!(index.total("top"), total(111, 3, 2));
        assert_eq!(index.total("a"), total(110, 2, 1));
        assert_eq!(index.total("3"), total(100, 1, 0));
        assert_eq!(index.total("gone"), total(0, 0, 0));
    }

    #[test]
    fn a_moved_folder_takes_its_content_along() {
        let mut index = sample();
        assert_eq!(index.total("a").bytes, 110);
        index.insert(folder("b", Some("top")));
        assert_eq!(index.total("a"), total(10, 1, 0));
        assert_eq!(index.total("top"), total(111, 3, 2));
        assert_eq!(index.children("b").count(), 1);
    }

    #[test]
    fn a_repeated_insert_does_not_count_twice() {
        let mut index = sample();
        index.insert(file("2", "a", 20));
        assert_eq!(index.total("a"), total(120, 2, 1));
        assert_eq!(index.children("a").count(), 2);
    }

    #[test]
    fn removing_a_folder_removes_what_is_in_it() {
        let mut index = sample();
        index.remove("a");
        assert_eq!(index.len(), 2);
        assert_eq!(index.total("top"), total(1, 1, 0));
        index.remove_root("top");
        assert!(index.is_empty() && index.roots().is_empty());
    }

    #[test]
    fn details_survive_a_rename_but_not_a_new_revision() {
        let mut index = sample();
        let mut detailed = file("2", "a", 10);
        if let Kind::File(info) = &mut detailed.kind {
            info.sha1 = Some("ab".into());
            info.detailed = true;
        }
        index.insert(detailed);
        let mut renamed = file("2", "a", 10);
        renamed.name = "new".into();
        index.insert(renamed);
        let kept = index.get("2").unwrap();
        assert_eq!(kept.name, "new");
        assert_eq!(kept.file().unwrap().sha1.as_deref(), Some("ab"));

        let mut changed = file("2", "a", 12);
        if let Kind::File(info) = &mut changed.kind {
            info.revision = Some("r2".into());
        }
        index.insert(changed);
        assert!(!index.get("2").unwrap().file().unwrap().detailed);
    }

    #[test]
    fn a_loop_ends() {
        let mut index = sample();
        index.insert(folder("a", Some("b")));
        assert_eq!(index.total("top"), total(1, 1, 0));
    }

    #[test]
    fn debug_output_has_no_names() {
        let mut entry = file("1", "top", 1);
        entry.name = "tax-return.pdf".into();
        assert!(!format!("{entry:?}").contains("tax"));
    }
}
