//! What the app can change in a Drive: the question before, the checks, and
//! what is said after. The work itself is done elsewhere.

use std::collections::{HashMap, HashSet};

use crate::duplicates::content;
use crate::format::{count, human_bytes};
use crate::{Entry, Id, Index, Kind, Root, RootKind, Total};
use zeroize::Zeroize as _;

/// A change to the Drive.
#[derive(Clone)]
pub enum Action {
    /// Move files and folders to the trash.
    Trash(Vec<Id>),
    /// Move copies to the trash. One of each set stays, whatever is asked.
    TrashCopies(Vec<Id>),
    Restore(Vec<Id>),
    /// Delete what is in the trash for good.
    Delete(Vec<Id>),
    /// Delete older versions of a file for good.
    DeleteVersions {
        file: Id,
        versions: Vec<String>,
        bytes: u64,
    },
    /// Delete a computer and all it synced for good.
    RemoveComputer(Id),
    /// Give a file, a folder or a computer another name.
    Rename {
        id: Id,
        name: String,
    },
    CreateFolder {
        parent: Id,
        name: String,
    },
    Move {
        id: Id,
        to: Id,
    },
}

/// The question before an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    pub text: String,
    /// What the button says that goes on.
    pub confirm: &'static str,
    /// Nothing brings it back.
    pub permanent: bool,
}

/// What people saw of something when they decided about it.
#[derive(Clone)]
pub struct Seen {
    pub name: String,
    parent: Option<Id>,
    revision: Option<Option<String>>,
    pub total: Total,
}

/// Like the index, it takes the name with it.
impl Drop for Seen {
    fn drop(&mut self) {
        self.name.zeroize();
    }
}

/// Something an action left alone.
#[derive(Clone)]
pub struct Skipped {
    pub name: String,
    pub why: String,
}

/// What an action did.
#[derive(Clone, Default)]
pub struct Outcome {
    /// What was changed. An undo restores these from the trash.
    pub done: Vec<Id>,
    pub bytes: u64,
    pub skipped: Vec<Skipped>,
}

impl Outcome {
    /// Take in what a later action of the same kind did.
    pub fn add(&mut self, more: Self) {
        self.done.extend(more.done);
        self.bytes += more.bytes;
        self.skipped.extend(more.skipped);
    }
}

/// Files with the same content, some of which go to the trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopySet {
    pub keep: Vec<Id>,
    pub trash: Vec<Id>,
}

/// What can be done with one file or folder.
#[derive(Clone)]
pub struct Item {
    pub id: Id,
    pub name: String,
    /// Size and content in words.
    pub detail: String,
    pub computer: bool,
    pub can_trash: bool,
    /// Rename it or move it to another folder.
    pub can_change: bool,
    /// Take new folders and what is moved.
    pub can_hold: bool,
    /// Several things in this folder, or next to this file, can go to the
    /// trash together.
    pub can_pick: bool,
}

/// Older versions of a file.
#[derive(Clone, Default)]
pub struct Versions {
    pub ids: Vec<String>,
    pub bytes: u64,
}

/// Something in the trash.
#[derive(Clone)]
pub struct Trashed {
    pub id: Id,
    pub name: String,
    pub bytes: u64,
    /// Seconds since the epoch. `None` when Proton did not say.
    pub since: Option<i64>,
    pub folder: bool,
}

#[derive(Clone, Default)]
pub struct TrashPage {
    /// The largest ones.
    pub items: Vec<Trashed>,
    pub found: u64,
    pub bytes: u64,
}

impl TrashPage {
    pub fn summary(&self) -> String {
        if self.found == 0 {
            return "The trash is empty.".into();
        }
        let mut text = format!(
            "{} using {}.",
            count(self.found, "item", "items"),
            human_bytes(self.bytes)
        );
        if self.found > self.items.len() as u64 {
            text += &format!(" These are the largest {}.", self.items.len());
        }
        text
    }
}

/// Why a name can’t be used.
pub fn check_name(name: &str) -> Result<&str, &'static str> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." {
        Err("Enter a name.")
    } else if name.contains(['/', '\\']) || name.chars().any(char::is_control) {
        Err("A name can’t have a slash.")
    } else if name.chars().count() > 255 {
        Err("This name is too long.")
    } else {
        Ok(name)
    }
}

impl Action {
    /// Whether an undo can bring it back from the trash.
    pub fn can_undo(&self) -> bool {
        matches!(self, Self::Trash(_) | Self::TrashCopies(_))
    }

    /// What it is about.
    pub fn ids(&self) -> &[Id] {
        match self {
            Self::Trash(ids) | Self::TrashCopies(ids) | Self::Restore(ids) | Self::Delete(ids) => {
                ids
            }
            Self::DeleteVersions { file: id, .. }
            | Self::RemoveComputer(id)
            | Self::Rename { id, .. }
            | Self::CreateFolder { parent: id, .. }
            | Self::Move { id, .. } => std::slice::from_ref(id),
        }
    }

    /// Several actions that are not done yet, in words.
    pub fn doing<'a>(actions: impl IntoIterator<Item = &'a Self>) -> Option<String> {
        let (mut items, mut only_trash) = (0, true);
        for action in actions {
            items += action.ids().len() as u64;
            only_trash &= action.can_undo();
        }
        match (items, only_trash) {
            (0, _) => None,
            (_, true) => Some(format!(
                "Moving {} to the trash",
                count(items, "item", "items")
            )),
            _ => Some(format!("Changing {}", count(items, "item", "items"))),
        }
    }

    /// What was done, in words.
    pub fn said(&self, outcome: &Outcome) -> String {
        let done = outcome.done.len() as u64;
        let items = count(done, "item", "items");
        let bytes = human_bytes(outcome.bytes);
        let mut text = match self {
            _ if done == 0 => "Nothing was changed.".to_owned(),
            Self::Trash(_) | Self::TrashCopies(_) => format!(
                "Moved {items} to the trash ({bytes}). The space is free once you empty the trash."
            ),
            Self::Restore(_) => format!("Restored {items}."),
            Self::Delete(_) => format!("Deleted {items} for good ({bytes})."),
            Self::DeleteVersions { .. } => format!("Deleted the older versions ({bytes})."),
            Self::RemoveComputer(_) => format!("Removed the computer ({bytes})."),
            Self::Rename { .. } => "Renamed.".into(),
            Self::CreateFolder { .. } => "Created the folder.".into(),
            Self::Move { .. } => "Moved.".into(),
        };
        const NAMED: usize = 3;
        for skipped in outcome.skipped.iter().take(NAMED) {
            text += &format!(" Skipped “{}”: {}", skipped.name, skipped.why);
        }
        if let Some(more) = outcome.skipped.len().checked_sub(NAMED)
            && more > 0
        {
            text += &format!(" Skipped {} more.", count(more as u64, "item", "items"));
        }
        text
    }
}

impl Index {
    pub(crate) fn root_of(&self, id: &str) -> Option<&Root> {
        let mut seen = HashSet::new();
        let mut at = self.get(id)?;
        while let Some(parent) = &at.parent {
            if !seen.insert(&at.id) {
                return None;
            }
            at = self.get(parent)?;
        }
        self.roots().iter().find(|root| root.id == at.id)
    }

    /// What to ask before an action. `None` when it can simply be done.
    pub fn question(&self, action: &Action) -> Option<Question> {
        let what = |ids: &[Id]| match ids {
            [one] => format!("“{}”", self.name_of(one)),
            _ => count(ids.len() as u64, "item", "items"),
        };
        let bytes = |ids: &[Id]| human_bytes(ids.iter().map(|id| self.total(id).bytes).sum());
        Some(match action {
            Action::Trash(ids) | Action::TrashCopies(ids) => {
                let ids = self.topmost(ids);
                let mut text = format!(
                    "{}. You can restore from the trash. The space is free once you empty it.",
                    bytes(&ids)
                );
                if matches!(action, Action::TrashCopies(_)) {
                    text += " One copy of each file stays.";
                }
                self.warn(&ids, &mut text);
                Question {
                    title: format!("Move {} to the trash?", what(&ids)),
                    text,
                    confirm: "Move to trash",
                    permanent: false,
                }
            }
            Action::Delete(ids) => Question {
                title: format!("Delete {} for good?", what(ids)),
                text: format!("This frees {}. Nothing can bring it back.", bytes(ids)),
                confirm: "Delete for good",
                permanent: true,
            },
            Action::DeleteVersions {
                file,
                versions,
                bytes,
            } => Question {
                title: format!(
                    "Delete {} of “{}”?",
                    count(versions.len() as u64, "older version", "older versions"),
                    self.name_of(file)
                ),
                text: format!(
                    "This frees {}. The file stays as it is now. Nothing can bring the older versions back.",
                    human_bytes(*bytes)
                ),
                confirm: "Delete for good",
                permanent: true,
            },
            Action::RemoveComputer(id) => {
                let total = self.total(id);
                let mut text = format!(
                    "This deletes {} ({}) from Proton Drive for good, without the trash. If that computer is still in use, its sync stops. Sift does not touch the files on the computer itself.",
                    count(total.files, "file", "files"),
                    human_bytes(total.bytes)
                );
                self.warn_unread(std::slice::from_ref(id), &mut text);
                Question {
                    title: format!("Remove “{}” and all it synced?", self.name_of(id)),
                    text,
                    confirm: "Delete for good",
                    permanent: true,
                }
            }
            Action::Restore(_)
            | Action::Rename { .. }
            | Action::CreateFolder { .. }
            | Action::Move { .. } => return None,
        })
    }

    /// What people should know before these go to the trash.
    fn warn(&self, ids: &[Id], text: &mut String) {
        let computer = ids.iter().find_map(|id| {
            let root = self.root_of(id)?;
            matches!(root.kind, RootKind::Computer { .. }).then(|| self.name_of(&root.id))
        });
        if let Some(name) = computer {
            *text += &format!(
                " Careful: “{name}” syncs with Proton Drive and may delete this on that computer too."
            );
        }
        if ids.iter().any(|id| self.holds_shared(id)) {
            *text += " Something in it is shared. Others lose access.";
        }
        self.warn_unread(ids, text);
    }

    fn warn_unread(&self, ids: &[Id], text: &mut String) {
        let unread = ids.iter().any(|id| {
            self.get(id).is_some_and(|entry| entry.is_folder())
                && self.root_of(id).is_some_and(|root| root.unreadable > 0)
        });
        if unread {
            *text += " Some items in your Drive could not be read, so a folder can hold more than Sift shows.";
        }
    }

    /// The file itself, or every file below a folder.
    fn files_in(&self, id: &str) -> Vec<&Entry> {
        let mut files = Vec::new();
        let mut open: Vec<&Entry> = self.get(id).into_iter().collect();
        while let Some(entry) = open.pop() {
            if entry.is_folder() {
                open.extend(self.children(&entry.id));
            } else {
                files.push(entry);
            }
        }
        files
    }

    pub(crate) fn holds_shared(&self, id: &str) -> bool {
        let mut seen = HashSet::new();
        let mut open: Vec<_> = self.get(id).into_iter().collect();
        while let Some(entry) = open.pop() {
            if entry.shared {
                return true;
            }
            if seen.insert(&entry.id) {
                open.extend(self.children(&entry.id));
            }
        }
        false
    }

    /// The name people know something by.
    pub fn name_of(&self, id: &str) -> String {
        match self.roots().iter().find(|root| &*root.id == id) {
            Some(root) => self.root_name(root),
            None => self.get(id).map_or_else(String::new, |e| e.name.clone()),
        }
    }

    /// Without what lies in another of them, and without repeats.
    pub fn topmost(&self, ids: &[Id]) -> Vec<Id> {
        let all: HashSet<&Id> = ids.iter().collect();
        let mut taken = HashSet::new();
        ids.iter()
            .filter(|id| {
                let mut above = self.trail(id);
                above.pop();
                taken.insert(*id) && !above.iter().any(|(id, _)| all.contains(id))
            })
            .cloned()
            .collect()
    }

    /// What these are now, to compare with later.
    pub fn seen(&self, ids: &[Id]) -> HashMap<Id, Seen> {
        ids.iter()
            .filter_map(|id| {
                let entry = self.get(id)?;
                let seen = Seen {
                    name: self.name_of(id),
                    parent: entry.parent.clone(),
                    revision: entry.file().map(|file| file.revision.clone()),
                    total: self.total(id),
                };
                Some((id.clone(), seen))
            })
            .collect()
    }

    /// Whether something is still what it was when people decided about it.
    /// The error says what is different.
    pub fn still_as(&self, then: &Seen, id: &str) -> Result<(), &'static str> {
        let Some(now) = self.get(id) else {
            return Err("It is gone.");
        };
        if then.parent != now.parent {
            return Err("It was moved meanwhile.");
        }
        if then.revision.as_ref() != now.file().map(|file| &file.revision) {
            return Err("It changed meanwhile.");
        }
        if now.is_folder() && then.total != self.total(id) {
            return Err("Its content changed meanwhile.");
        }
        Ok(())
    }

    /// What goes along with these photos, such as the video of a live photo.
    pub fn parts_of(&self, ids: &[Id]) -> Vec<Id> {
        let chosen: HashSet<&Id> = ids.iter().collect();
        self.entries()
            .filter(|entry| {
                let photo = entry.file().and_then(|file| file.companion_of.as_ref());
                photo.is_some_and(|photo| chosen.contains(photo)) && !chosen.contains(&entry.id)
            })
            .map(|entry| entry.id.clone())
            .collect()
    }

    /// Show an action that still waits as if it was done, where people would
    /// otherwise choose the same things again.
    pub fn expect(&mut self, action: &Action, now: i64) {
        match action {
            Action::Trash(ids) => {
                let mut ids = self.topmost(ids);
                ids.extend(self.parts_of(&ids));
                self.to_trash(&ids, now);
            }
            Action::TrashCopies(ids) => {
                let (sets, _) = self.copy_sets(ids);
                let ids: Vec<Id> = sets.into_iter().flat_map(|set| set.trash).collect();
                let mut ids = self.topmost(&ids);
                ids.extend(self.parts_of(&ids));
                self.to_trash(&ids, now);
            }
            Action::Restore(ids) | Action::Delete(ids) => {
                for id in ids {
                    if self.in_trash(id) {
                        self.remove(id);
                    }
                }
            }
            Action::DeleteVersions { .. }
            | Action::RemoveComputer(_)
            | Action::Rename { .. }
            | Action::CreateFolder { .. }
            | Action::Move { .. } => {}
        }
    }

    pub fn in_trash(&self, id: &str) -> bool {
        self.root_of(id)
            .is_some_and(|root| matches!(root.kind, RootKind::Trash | RootKind::PhotosTrash))
    }

    /// Put things in the trash they belong to, as Proton does: a folder there
    /// has a size and no list of its content.
    pub fn to_trash(&mut self, ids: &[Id], now: i64) {
        // All of them first. Each change makes the sums start over.
        let moved: Vec<(Id, Option<Entry>)> = ids
            .iter()
            .filter(|id| self.item(id).is_some_and(|item| item.can_trash))
            .map(|id| (id.clone(), self.trashed(id, now)))
            .collect();
        for (id, entry) in moved {
            self.remove(&id);
            if let Some(entry) = entry {
                self.insert(entry);
            }
        }
    }

    fn trashed(&self, id: &str, now: i64) -> Option<Entry> {
        let kind = match self.root_of(id)?.kind {
            RootKind::Photos => RootKind::PhotosTrash,
            _ => RootKind::Trash,
        };
        let trash = self.roots().iter().find(|root| root.kind == kind)?;
        let mut entry = self.get(id)?.clone();
        entry.parent = Some(trash.id.clone());
        entry.trashed = Some(now);
        if let Kind::Folder { unlisted } = &mut entry.kind {
            *unlisted = self.total(id).bytes;
        }
        Some(entry)
    }

    /// Sort out which copies may go. Every set keeps at least one, and what
    /// has no copy anymore is left alone.
    pub fn copy_sets(&self, chosen: &[Id]) -> (Vec<CopySet>, Vec<Skipped>) {
        let mut left: HashSet<&Id> = chosen.iter().collect();
        // Sets overlap: a file can be in one, and its folder in another. So
        // count what is left of each content too.
        let mut rest: HashMap<(&str, u64), usize> = HashMap::new();
        for content in self.in_use().filter_map(content) {
            *rest.entry(content).or_default() += 1;
        }
        let mut gone: HashSet<&Id> = HashSet::new();
        let mut skipped = Vec::new();
        let mut sets = Vec::new();
        for set in self.duplicates() {
            let (mut trash, mut keep): (Vec<Id>, Vec<Id>) = set
                .copies
                .into_iter()
                .map(|copy| copy.id.clone())
                .partition(|id| left.remove(id));
            if trash.is_empty() {
                continue;
            }
            if keep.is_empty() {
                let first = trash.remove(0);
                skipped.push(self.skip(&first, "One copy always stays."));
                keep.push(first);
            }
            trash.retain(|id| {
                let going: Vec<&Entry> = self
                    .files_in(id)
                    .into_iter()
                    .filter(|file| !gone.contains(&file.id))
                    .collect();
                for content in going.iter().copied().filter_map(content) {
                    if let Some(count) = rest.get_mut(&content) {
                        *count -= 1;
                    }
                }
                let lost = |file: &&Entry| {
                    let content = content(file);
                    content.is_none_or(|content| content.1 > 0 && rest.get(&content) == Some(&0))
                };
                if going.iter().any(lost) {
                    for content in going.iter().copied().filter_map(content) {
                        *rest.entry(content).or_default() += 1;
                    }
                    skipped.push(self.skip(id, "One copy always stays."));
                    keep.push(id.clone());
                    return false;
                }
                gone.extend(going.iter().map(|file| &file.id));
                true
            });
            if !trash.is_empty() {
                sets.push(CopySet { keep, trash });
            }
        }
        skipped.extend(
            chosen
                .iter()
                .filter(|id| left.contains(id))
                .map(|id| self.skip(id, "It has no other copy anymore.")),
        );
        (sets, skipped)
    }

    pub fn skip(&self, id: &str, why: impl Into<String>) -> Skipped {
        Skipped {
            name: self.name_of(id),
            why: why.into(),
        }
    }

    /// One file or folder and what can be done with it.
    pub fn item(&self, id: &str) -> Option<Item> {
        let entry = self.get(id)?;
        let root = self.root_of(id)?;
        let top = root.id == entry.id;
        let mine = root.kind == RootKind::MyFiles;
        let computer = matches!(root.kind, RootKind::Computer { .. });
        let trashable = mine || computer || root.kind == RootKind::Photos;
        let total = self.total(id);
        let detail = if entry.is_folder() {
            let files = count(total.files, "file", "files");
            let folders = match total.folders {
                0 => String::new(),
                n => format!(" and {}", count(n, "folder", "folders")),
            };
            format!("{} in {files}{folders}", human_bytes(total.bytes))
        } else {
            human_bytes(total.bytes)
        };
        Some(Item {
            id: entry.id.clone(),
            name: self.name_of(id),
            detail,
            computer: top && computer,
            can_trash: !top && trashable,
            can_change: !top && mine,
            can_hold: mine && entry.is_folder(),
            can_pick: trashable,
        })
    }

    /// What was picked to go together, in words.
    pub fn picked(&self, ids: &[Id]) -> String {
        if ids.is_empty() {
            return "Choose files and folders.".into();
        }
        let bytes = ids.iter().map(|id| self.total(id).bytes).sum();
        format!(
            "{}, {}",
            count(ids.len() as u64, "item", "items"),
            human_bytes(bytes)
        )
    }

    /// Whether something can be moved into a folder.
    pub fn can_move(&self, id: &str, to: &str) -> bool {
        self.item(id).is_some_and(|item| item.can_change)
            && self.item(to).is_some_and(|item| item.can_hold)
            && self
                .get(id)
                .is_some_and(|e| e.parent.as_deref() != Some(to))
            && !self.trail(to).iter().any(|(above, _)| &**above == id)
    }

    /// Both trashes, the largest first.
    pub fn trash_page(&self, most: usize) -> TrashPage {
        let mut items: Vec<Trashed> = self
            .roots()
            .iter()
            .filter(|root| matches!(root.kind, RootKind::Trash | RootKind::PhotosTrash))
            .flat_map(|root| self.children(&root.id))
            .map(|entry| Trashed {
                id: entry.id.clone(),
                name: entry.name.clone(),
                bytes: self.total(&entry.id).bytes,
                since: entry.trashed.filter(|time| *time > 0),
                folder: entry.is_folder(),
            })
            .collect();
        items.sort_by(|a, b| (b.bytes, &a.name, &a.id).cmp(&(a.bytes, &b.name, &b.id)));
        let (found, bytes) = (
            items.len() as u64,
            items.iter().map(|item| item.bytes).sum(),
        );
        items.truncate(most);
        TrashPage {
            items,
            found,
            bytes,
        }
    }

    /// Everything that lies in a trash.
    pub fn all_trash(&self) -> Vec<Id> {
        let page = self.trash_page(usize::MAX);
        page.items.into_iter().map(|item| item.id).collect()
    }

    /// Folders of My files without a file anywhere in them, the topmost of
    /// nested ones. None when something could not be read, because a folder
    /// may only look empty then. Shared folders wait for someone's files.
    pub fn empty_folders(&self) -> Vec<Id> {
        let mut found = Vec::new();
        let mut open: Vec<&Id> = self
            .roots()
            .iter()
            .filter(|root| root.kind == RootKind::MyFiles && root.unreadable == 0)
            .map(|root| &root.id)
            .collect();
        while let Some(id) = open.pop() {
            for entry in self.children(id).filter(|entry| entry.is_folder()) {
                if self.total(&entry.id).files == 0 && !self.holds_shared(&entry.id) {
                    found.push(entry.id.clone());
                } else {
                    open.push(&entry.id);
                }
            }
        }
        found.sort_by_cached_key(|id| (self.place(id), self.name_of(id)));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::tests::{file, folder, root};
    use crate::{Kind, Platform};

    fn ids(ids: &[&str]) -> Vec<Id> {
        ids.iter().map(|id| Id::from(*id)).collect()
    }

    fn copy(id: &str, parent: &str) -> Entry {
        let mut entry = file(id, parent, 5 << 20);
        if let Kind::File(info) = &mut entry.kind {
            info.size = Some(5 << 20);
            info.sha1 = Some("same".into());
            info.detailed = true;
            info.revision = Some("1".into());
        }
        entry
    }

    /// `a` and `a/b` and the file `a/b/c`, a computer with `d`, trash with `t`.
    fn drive() -> Index {
        let mut index = Index::default();
        index.add_root(root("top", RootKind::MyFiles), folder("top", None));
        let computer = RootKind::Computer {
            device: "x".into(),
            platform: Platform::Linux,
            last_sync: None,
        };
        index.add_root(root("pc", computer), folder("pc", None));
        index.add_root(root("trash", RootKind::Trash), folder("trash", None));
        index.insert(folder("a", Some("top")));
        index.insert(folder("b", Some("a")));
        index.insert(copy("c", "b"));
        index.insert(copy("d", "pc"));
        index.insert(file("t", "trash", 7));
        index
    }

    #[test]
    fn one_copy_always_stays() {
        let index = drive();
        let (sets, skipped) = index.copy_sets(&ids(&["d", "c"]));
        assert_eq!(sets.len(), 1);
        assert_eq!((sets[0].keep.len(), sets[0].trash.len()), (1, 1));
        assert_eq!(skipped.len(), 1);

        // The other copy is gone, so this one is the last.
        let mut index = index;
        index.remove("d");
        let (sets, skipped) = index.copy_sets(&ids(&["c"]));
        assert!(sets.is_empty());
        assert_eq!(skipped[0].name, index.name_of("c"));
    }

    #[test]
    fn what_changed_since_is_not_touched() {
        let then = drive();
        let seen = then.seen(&ids(&["a", "b", "c", "d", "gone"]));
        assert_eq!(seen.len(), 4);
        let same = |now: &Index, id: &str| now.still_as(&seen[id], id).is_ok();
        assert!(["a", "b", "c", "d"].iter().all(|id| same(&then, id)));

        let mut now = then.clone();
        now.insert(file("new", "b", 1));
        assert!(!same(&now, "a"));
        assert!(same(&now, "c"));

        let mut now = then.clone();
        let mut edited = copy("c", "b");
        if let Kind::File(info) = &mut edited.kind {
            info.revision = Some("2".into());
        }
        now.insert(edited);
        assert!(!same(&now, "c"));

        let mut now = then.clone();
        now.insert(copy("c", "a"));
        assert!(!same(&now, "c"));
        now.remove("c");
        assert!(!same(&now, "c"));
    }

    #[test]
    fn what_waits_already_looks_done() {
        let before = drive();
        let mut index = before.clone();
        let trash = Action::Trash(ids(&["b", "c"]));
        index.expect(&trash, 5);
        assert_eq!(index.total("a").files, 0);
        assert!(index.in_trash("b") && index.get("c").is_none());
        assert_eq!(index.get("b").unwrap().trashed, Some(5));
        assert_eq!(index.total("b").bytes, before.total("b").bytes);
        assert_eq!(index.total("trash").bytes, 7 + before.total("b").bytes);
        // A second click finds nothing.
        assert!(!index.item("b").unwrap().can_trash);
        let again = index.entries().count();
        index.expect(&trash, 6);
        assert_eq!(index.entries().count(), again);
        assert_eq!(index.get("b").unwrap().trashed, Some(5));

        // Undone, it is read from Proton again.
        index.expect(&Action::Restore(ids(&["b", "a"])), 7);
        assert!(index.get("b").is_none() && index.get("a").is_some());

        // One copy still stays while the other one waits.
        let mut index = drive();
        index.expect(&Action::TrashCopies(ids(&["c"])), 5);
        assert!(index.in_trash("c"));
        index.expect(&Action::TrashCopies(ids(&["d"])), 5);
        assert!(!index.in_trash("d"));
    }

    #[test]
    fn waiting_actions_are_counted_together() {
        let trash = Action::Trash(ids(&["a", "c"]));
        assert_eq!(Action::doing([]), None);
        assert_eq!(
            Action::doing([&trash, &trash]).unwrap(),
            "Moving 4 items to the trash"
        );
        let restore = Action::Restore(ids(&["t"]));
        assert_eq!(
            Action::doing([&trash, &restore]).unwrap(),
            "Changing 3 items"
        );
    }

    #[test]
    fn questions_say_what_is_at_stake() {
        let index = drive();
        let ask = |action| index.question(&action).unwrap();
        let trash = ask(Action::Trash(ids(&["a", "b", "c"])));
        assert!(!trash.permanent);
        assert!(trash.title.contains(&index.name_of("a")), "{}", trash.title);
        assert!(!trash.text.contains("Careful"));
        assert!(ask(Action::Trash(ids(&["d"]))).text.contains("Careful"));
        for action in [
            Action::Delete(ids(&["t"])),
            Action::RemoveComputer("pc".into()),
            Action::DeleteVersions {
                file: "c".into(),
                versions: vec!["1".into()],
                bytes: 5,
            },
        ] {
            assert!(!action.can_undo());
            assert!(ask(action).permanent);
        }
        assert!(index.question(&Action::Restore(ids(&["t"]))).is_none());
    }

    #[test]
    fn a_shared_file_deep_in_a_folder_is_mentioned() {
        let mut index = drive();
        let mut shared = copy("c", "b");
        shared.shared = true;
        index.insert(shared);
        let asked = index.question(&Action::Trash(ids(&["a"]))).unwrap();
        assert!(asked.text.contains("shared"));
    }

    #[test]
    fn a_folder_cannot_move_into_itself_or_out_of_my_files() {
        let mut index = drive();
        index.insert(folder("e", Some("top")));
        for (id, to, expected) in [
            ("a", "e", true),
            ("c", "a", true),
            ("a", "a", false),
            ("a", "b", false),
            ("a", "top", false),
            ("a", "pc", false),
            ("d", "a", false),
            ("top", "a", false),
            ("a", "c", false),
            ("t", "a", false),
        ] {
            assert_eq!(index.can_move(id, to), expected, "{id} to {to}");
        }
    }

    #[test]
    fn a_trashed_folder_leads_to_the_one_above() {
        let mut index = drive();
        let way = ids(&["top", "a", "b"]);
        assert_eq!(index.nearest(&way), Some("b".into()));
        index.expect(&Action::Trash(ids(&["b"])), 5);
        assert_eq!(index.nearest(&way), Some("a".into()));
        index.expect(&Action::Trash(ids(&["a"])), 5);
        assert_eq!(index.nearest(&way), Some("top".into()));
        index.remove_root("top");
        assert_eq!(index.nearest(&way), None);
        // The trash itself can be on the map.
        assert_eq!(index.nearest(&ids(&["trash"])), Some("trash".into()));
        assert_eq!(index.nearest(&[]), None);
    }

    #[test]
    fn several_are_picked_where_they_can_be_trashed() {
        let index = drive();
        let can = |id| index.item(id).unwrap().can_pick;
        assert!(can("top") && can("a") && can("c") && can("pc"));
        assert!(!can("trash") && !can("t"));
        assert_eq!(
            index.picked(&ids(&["b", "d"])),
            format!("2 items, {}", human_bytes(2 * index.total("d").bytes))
        );
    }

    #[test]
    fn places_cannot_be_trashed() {
        let index = drive();
        let can = |id| index.item(id).unwrap().can_trash;
        assert!(can("a") && can("d"));
        assert!(!can("top") && !can("pc") && !can("trash") && !can("t"));
        assert!(index.item("pc").unwrap().computer);
    }

    #[test]
    fn only_surely_empty_folders_are_offered() {
        let mut index = drive();
        assert!(index.empty_folders().is_empty());
        index.insert(folder("e", Some("a")));
        index.insert(folder("f", Some("e")));
        index.insert(folder("g", Some("pc")));
        assert_eq!(index.empty_folders(), ids(&["e"]));
        let mut top = root("top", RootKind::MyFiles);
        top.unreadable = 1;
        index.add_root(top, folder("top", None));
        assert!(index.empty_folders().is_empty());
    }

    #[test]
    fn an_outcome_names_what_was_skipped() {
        let action = Action::Trash(Vec::new());
        let mut outcome = Outcome::default();
        assert_eq!(action.said(&outcome), "Nothing was changed.");
        outcome.done = ids(&["a"]);
        outcome.skipped = vec![
            Skipped {
                name: "x".into(),
                why: "It is gone.".into()
            };
            5
        ];
        let said = action.said(&outcome);
        assert!(
            said.contains("Moved 1 item") && said.contains("Skipped 2 items more"),
            "{said}"
        );
    }

    #[test]
    fn names_are_checked() {
        assert_eq!(check_name(" a b "), Ok("a b"));
        for bad in ["", "  ", "..", "a/b", "a\nb", &"x".repeat(256)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}
