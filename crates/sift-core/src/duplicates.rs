use std::collections::{HashMap, HashSet};

use crate::format::{count, human_bytes};
use crate::{Entry, Id, Index, RootKind};

/// Smaller files take long to compare and free little.
pub(crate) const LEAST: u64 = 1 << 20;
/// Files from this size on are worth a look for older versions, which only the
/// details give away.
const VERSIONS: u64 = 50 << 20;

/// One of several files or folders with the same content.
#[derive(Clone)]
pub struct FileCopy {
    pub id: Id,
    pub name: String,
    /// The folders it is in, from its root down.
    pub place: String,
    pub modified: i64,
    /// Whether to offer it for the trash without being asked. Never the first
    /// copy, nothing shared, and only from My files: a computer may delete its
    /// own file along with it, and a photo belongs to albums.
    pub suggested: bool,
}

/// Files or folders with the same content. The first copy is the one to keep.
#[derive(Clone)]
pub struct Duplicates {
    pub copies: Vec<FileCopy>,
    /// How many files each copy holds. `None` for files themselves.
    pub files: Option<u64>,
    /// Why the first copy is the one to keep.
    pub keep: &'static str,
    /// Size of one copy.
    pub size: u64,
    /// What all copies but the first use.
    pub extra: u64,
}

impl Duplicates {
    pub fn title(&self) -> String {
        let name = self.copies.first().map_or("", |copy| &copy.name);
        match self.files {
            Some(files) => format!("{name} (folder with {})", count(files, "file", "files")),
            None => name.into(),
        }
    }

    /// The copies that go: the suggested ones, changed by hand where `flipped`
    /// names them.
    pub fn chosen<'a>(&'a self, flipped: &'a HashSet<Id>) -> impl Iterator<Item = &'a FileCopy> {
        self.copies
            .iter()
            .filter(|copy| copy.suggested != flipped.contains(&copy.id))
    }
}

/// What the duplicates page shows.
#[derive(Clone, Default)]
pub struct DuplicatesPage {
    /// The most wasteful ones.
    pub sets: Vec<Duplicates>,
    /// How many sets there are in all.
    pub found: u64,
    /// How many of them are sets of folders.
    pub folders: u64,
    /// What all extra copies use.
    pub extra: u64,
    /// Files still to be read before more can be found.
    pub unread: u64,
}

impl DuplicatesPage {
    /// The state in a sentence or two.
    pub fn summary(&self) -> String {
        let mut text = if self.found == 0 {
            if self.unread == 0 {
                "No duplicates. Every file over 1 MB is different.".to_owned()
            } else {
                "Nothing found yet.".to_owned()
            }
        } else {
            let files = count(self.found - self.folders, "file", "files");
            let folders = count(self.folders, "folder", "folders");
            let what = match (self.folders, self.found - self.folders) {
                (0, _) => files,
                (_, 0) => folders,
                _ => format!("{folders} and {files}"),
            };
            format!(
                "{what} with extra copies that use {}.",
                human_bytes(self.extra)
            )
        };
        if self.found > self.sets.len() as u64 {
            text += &format!(" These are the largest {}.", self.sets.len());
        }
        if self.unread > 0 {
            text += &format!(" {} still to check.", count(self.unread, "file", "files"));
        }
        text
    }
}

/// What decides which copy stays, the most important first.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    not_shared: bool,
    on_computer: bool,
    looks_like_copy: bool,
    in_downloads: bool,
    depth: usize,
    created: i64,
}

impl Index {
    /// The files whose details must be read before duplicates and older
    /// versions can be found, largest first. A smaller file that no other comes
    /// close to in size cannot have a duplicate, so its details are not needed.
    /// Small files count only where they decide whether folders are alike.
    pub fn to_compare(&self) -> Vec<Id> {
        let mut sizes: Vec<(u64, u64, &Entry)> = self
            .comparable()
            .filter_map(|entry| {
                let (least, most) = content_size(entry)?;
                Some((least, most, entry))
            })
            .collect();
        sizes.sort_unstable_by_key(|(least, most, _)| (*least, *most));
        let mut wanted: Vec<&Entry> = Vec::new();
        let mut reach = 0;
        for (n, (least, most, entry)) in sizes.iter().enumerate() {
            let before = n > 0 && reach >= *least;
            let after = sizes.get(n + 1).is_some_and(|next| next.0 <= *most);
            let detailed = entry.file().is_some_and(|file| file.detailed);
            if !detailed && (before || after || *most >= VERSIONS) {
                wanted.push(entry);
            }
            reach = reach.max(*most);
        }
        let known: HashSet<&Id> = wanted.iter().map(|entry| &entry.id).collect();
        let small: Vec<&Entry> = self
            .to_compare_folders()
            .into_iter()
            .filter(|id| !known.contains(id))
            .filter_map(|id| self.get(id))
            .collect();
        wanted.extend(small);
        wanted.sort_by_key(|entry| std::cmp::Reverse(entry.file().map(|file| file.stored)));
        wanted.into_iter().map(|entry| entry.id.clone()).collect()
    }

    /// Files and folders with the same content anywhere outside the trash, most
    /// wasteful first. Knows only the files whose details were read. What lies
    /// in alike folders is not listed again, except next to a copy elsewhere.
    pub fn duplicates(&self) -> Vec<Duplicates> {
        let mut same: HashMap<(&str, u64), Vec<&Entry>> = HashMap::new();
        for entry in self.comparable() {
            if let Some(file) = entry.file()
                && let (Some(sha1), Some(size)) = (&file.sha1, file.size)
            {
                same.entry((sha1, size)).or_default().push(entry);
            }
        }
        let folders = self.alike_folders();
        let alike: HashSet<&Id> = folders.iter().flatten().map(|folder| &folder.id).collect();
        let mut found: Vec<Duplicates> = same
            .into_values()
            .filter(|copies| copies.len() > 1)
            .chain(folders)
            .filter_map(|copies| self.ranked(copies, &alike))
            .collect();
        found.sort_by(|a, b| {
            (b.extra, &a.copies[0].place, &a.copies[0].name).cmp(&(
                a.extra,
                &b.copies[0].place,
                &b.copies[0].name,
            ))
        });
        found
    }

    /// The duplicates as they are shown, at most `most` sets of them.
    pub fn duplicates_page(&self, most: usize) -> DuplicatesPage {
        let mut sets = self.duplicates();
        let (found, extra) = (sets.len() as u64, sets.iter().map(|set| set.extra).sum());
        let folders = sets.iter().filter(|set| set.files.is_some()).count() as u64;
        sets.truncate(most);
        DuplicatesPage {
            sets,
            found,
            folders,
            extra,
            unread: self.to_compare().len() as u64,
        }
    }

    /// `None` when all of the copies go or stay with the folders in `alike`
    /// that they are in.
    fn ranked(&self, copies: Vec<&Entry>, alike: &HashSet<&Id>) -> Option<Duplicates> {
        let one = *copies.first()?;
        let mut ranked: Vec<(Rank, FileCopy, u64, bool)> = copies
            .into_iter()
            .map(|entry| {
                let mut trail = self.trail(&entry.id);
                trail.pop();
                let root = self.root_of(&entry.id).map(|root| &root.kind);
                let on_computer = matches!(root, Some(RootKind::Computer { .. }));
                let folders: Vec<String> = trail.into_iter().map(|(_, name)| name).collect();
                let shared = self.holds_shared(&entry.id);
                let rank = Rank {
                    not_shared: !shared,
                    on_computer,
                    looks_like_copy: looks_like_copy(&entry.name),
                    in_downloads: folders
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case("downloads")),
                    depth: folders.len(),
                    created: entry.created,
                };
                let copy = FileCopy {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                    place: self.place(&entry.id),
                    modified: entry.modified,
                    suggested: !shared && root == Some(&RootKind::MyFiles),
                };
                let covered = entry.parent.as_ref().is_some_and(|id| alike.contains(id));
                (rank, copy, self.total(&entry.id).bytes, covered)
            })
            .collect();
        ranked.sort_by(|a, b| (&a.0, &a.1.id).cmp(&(&b.0, &b.1.id)));
        // One of those in alike folders speaks for all of them.
        let mut spoken_for = false;
        ranked.retain(|(.., covered)| !(*covered && std::mem::replace(&mut spoken_for, true)));
        if ranked.len() < 2 {
            return None;
        }
        ranked[0].1.suggested = false;
        let (first, second) = (&ranked[0].0, &ranked[1].0);
        let keep = if first.not_shared != second.not_shared {
            "It is shared."
        } else if first.on_computer != second.on_computer {
            "The other is part of a computer’s sync."
        } else if first.looks_like_copy != second.looks_like_copy {
            "The other is named like a copy."
        } else if first.in_downloads != second.in_downloads {
            "The other is in a downloads folder."
        } else if first.depth != second.depth {
            "It is in fewer folders."
        } else if first.created != second.created {
            "It is the oldest."
        } else {
            "All copies are alike."
        };
        Some(Duplicates {
            keep,
            files: one.is_folder().then(|| self.total(&one.id).files),
            size: content(one).map_or_else(|| self.total(&one.id).bytes, |(_, size)| size),
            extra: ranked[1..].iter().map(|(_, _, stored, _)| stored).sum(),
            copies: ranked.into_iter().map(|(_, copy, ..)| copy).collect(),
        })
    }

    /// Files worth comparing.
    fn comparable(&self) -> impl Iterator<Item = &Entry> {
        self.in_use()
            .filter(|entry| entry.file().is_some_and(|file| file.stored >= LEAST))
    }

    /// Files that are not in the trash, and not a part of a photo, which
    /// belongs to it even when another photo has the same.
    pub(crate) fn in_use(&self) -> impl Iterator<Item = &Entry> {
        let mut trashed: HashSet<&Id> = HashSet::new();
        let mut open: Vec<&Id> = self
            .roots()
            .iter()
            .filter(|root| matches!(root.kind, RootKind::Trash | RootKind::PhotosTrash))
            .map(|root| &root.id)
            .collect();
        while let Some(id) = open.pop() {
            if trashed.insert(id) {
                open.extend(self.children(id).map(|entry| &entry.id));
            }
        }
        self.entries().filter(move |entry| {
            entry.file().is_some_and(|file| file.companion_of.is_none())
                && !trashed.contains(&entry.id)
        })
    }
}

/// The checksum and size of a file, if they are known. Empty files are all
/// alike, also without a checksum.
pub(crate) fn content(entry: &Entry) -> Option<(&str, u64)> {
    let file = entry.file()?;
    match (&file.sha1, file.size) {
        (_, Some(0)) => Some(("", 0)),
        (Some(sha1), Some(size)) => Some((sha1, size)),
        _ => None,
    }
}

/// Between what sizes the content is. Before the details are read that is a
/// guess from the encrypted size, which adds a little to every block, and a
/// preview.
pub(crate) fn content_size(entry: &Entry) -> Option<(u64, u64)> {
    let file = entry.file()?;
    if file.detailed {
        // Without a hash it cannot be compared.
        return content(entry).map(|(_, size)| (size, size));
    }
    let slack = file.stored / 500 + (128 << 10);
    Some((file.stored.saturating_sub(slack), file.stored))
}

/// `Film (1).mp4`, `Film - Copy.mp4`, `Copy of Film.mp4`.
fn looks_like_copy(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let lower = stem.to_lowercase();
    let numbered = lower
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once('('))
        .is_some_and(|(before, number)| {
            !before.is_empty()
                && (1..=2).contains(&number.len())
                && number.bytes().all(|b| b.is_ascii_digit())
        });
    numbered
        || lower.starts_with("copy of ")
        || lower.ends_with(" copy")
        || lower.ends_with("- copy")
        || lower.ends_with("_copy")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::index::tests::{file, folder, root};
    use crate::{Kind, Platform};

    const MB: u64 = 1 << 20;

    pub fn drive() -> Index {
        let mut index = Index::default();
        index.add_root(root("top", RootKind::MyFiles), folder("top", None));
        index.add_root(root("trash", RootKind::Trash), folder("trash", None));
        let computer = RootKind::Computer {
            device: "d".into(),
            platform: Platform::Linux,
            last_sync: None,
        };
        index.add_root(root("pc", computer), folder("pc", None));
        index
    }

    pub fn known(id: &str, parent: &str, size: u64, sha1: &str) -> Entry {
        let mut entry = file(id, parent, size + 500);
        if let Kind::File(info) = &mut entry.kind {
            info.size = Some(size);
            info.sha1 = Some(sha1.into());
            info.detailed = true;
        }
        entry
    }

    #[test]
    fn only_files_close_in_size_are_compared() {
        let mut index = drive();
        for (id, parent, size) in [
            ("lone", "top", 40 * MB),
            ("alone", "top", 900 * MB),
            ("a", "top", 50 * MB),
            ("b", "pc", 50 * MB + 700),
            ("small", "top", 1000),
            ("small2", "top", 1000),
            ("c", "top", 200 * MB),
            ("gone", "trash", 200 * MB),
        ] {
            index.insert(file(id, parent, size));
        }
        let ids: Vec<_> = index.to_compare().iter().map(ToString::to_string).collect();
        assert_eq!(ids, ["alone", "c", "b", "a"]);

        index.insert(known("a", "top", 50 * MB - 400, "aa"));
        assert_eq!(index.to_compare().len(), 3);
        index.insert(known("b", "pc", 50 * MB - 400, "aa"));
        assert_eq!(index.to_compare().len(), 2);
        assert_eq!(index.duplicates().len(), 1);
    }

    #[test]
    fn a_near_miss_reaches_across_a_shorter_neighbour() {
        let mut index = drive();
        // The first guess spans both exact sizes; the second lies in between.
        index.insert(file("wide", "top", 40 * MB));
        index.insert(known("x", "top", 40 * MB - 200_000, "x"));
        index.insert(known("y", "top", 40 * MB - 10, "y"));
        assert_eq!(index.to_compare().len(), 1);
    }

    #[test]
    fn the_copy_people_would_miss_is_kept() {
        let mut index = drive();
        index.insert(folder("Downloads", Some("top")));
        let cases = [
            ("Film.mp4", "top", "Film (1).mp4", "top"),
            ("Film (1).mp4", "top", "Film.mp4", "pc"),
            ("a", "top", "a", "Downloads"),
        ];
        for (n, (keep, keep_in, other, other_in)) in cases.into_iter().enumerate() {
            let mut index = index.clone();
            for (id, name, parent) in [("1", other, other_in), ("2", keep, keep_in)] {
                let mut entry = known(id, parent, 5 * MB, "same");
                entry.name = name.into();
                index.insert(entry);
            }
            let found = index.duplicates();
            assert_eq!(found.len(), 1);
            assert_eq!(&*found[0].copies[0].id, "2", "case {n}");
            assert_eq!(found[0].extra, 5 * MB + 500);
        }

        let mut shared = known("1", "pc", 5 * MB, "same");
        shared.shared = true;
        index.insert(shared);
        index.insert(known("2", "top", 5 * MB, "same"));
        let found = &index.duplicates()[0];
        assert_eq!(&*found.copies[0].id, "1");
        assert_eq!(found.keep, "It is shared.");
        assert_eq!(found.copies[1].place, "My files");
        assert!(found.copies[1].suggested && !found.copies[0].suggested);
    }

    #[test]
    fn trash_and_parts_of_photos_are_no_duplicates() {
        let mut index = drive();
        index.insert(known("a", "top", 5 * MB, "same"));
        index.insert(known("b", "trash", 5 * MB, "same"));
        let mut part = known("c", "top", 5 * MB, "same");
        if let Kind::File(info) = &mut part.kind {
            info.companion_of = Some("photo".into());
        }
        index.insert(part);
        index.insert(known("d", "top", 5 * MB, "other"));
        assert!(index.duplicates().is_empty());
    }

    #[test]
    fn names_of_copies() {
        for (name, expected) in [
            ("Film (1).mp4", true),
            ("Film - Copy.mp4", true),
            ("Copy of Film.mp4", true),
            ("Film (2019).mp4", false),
            ("(1).mp4", false),
            ("Copyright.pdf", false),
            ("Film.mp4", false),
        ] {
            assert_eq!(looks_like_copy(name), expected, "{name}");
        }
    }

    #[test]
    fn the_demo_has_duplicates_and_needs_no_reading() {
        let index = Index::demo(2_000_000_000);
        assert!(index.to_compare().is_empty());
        let page = index.duplicates_page(1);
        assert_eq!(page.sets.len(), 1);
        assert!(page.summary().contains("extra copies"));
        let set = &page.sets[0];
        let suggested = set.chosen(&HashSet::new()).count();
        assert!(suggested < set.copies.len());
        let first = HashSet::from([set.copies[0].id.clone()]);
        assert_eq!(set.chosen(&first).count(), suggested + 1);
    }
}
