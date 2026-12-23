use std::collections::{HashMap, HashSet};

use crate::format::{count, human_bytes};
use crate::{Category, Entry, Id, Index, RootKind};

/// Why something is worth a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Already thrown away, and still counted.
    Trash,
    /// Tools make this folder again when they need it.
    Rebuildable,
    /// An archive next to the folder it was unpacked to.
    Unpacked,
    /// Much more is stored than the file is large.
    OldVersions,
    /// A disk image or installer, which can usually be downloaded again.
    Installer,
    /// A computer that no longer syncs.
    StaleComputer,
    /// Large, and not changed for years.
    Untouched,
    /// Where most of the space of its surroundings is.
    HeavyFolder,
}

/// One item of the list of big chunks.
#[derive(Clone)]
pub struct Chunk {
    pub id: Id,
    pub name: String,
    /// The folders it is in, from its root down. Empty for a root.
    pub place: String,
    pub reason: Reason,
    /// What it uses, without the chunks inside it that are listed themselves.
    pub bytes: u64,
    /// Why it is here, in a sentence.
    pub why: String,
    pub folder: bool,
}

const MB: u64 = 1 << 20;
const DAY: i64 = 86_400;
/// Smaller finds are not worth anybody's time.
const LEAST: u64 = 50 * MB;
const LARGE: u64 = 500 * MB;
const UNTOUCHED: i64 = 2 * 365 * DAY;
const STALE: i64 = 180 * DAY;
/// A fresh installer is probably still in use.
const FRESH: i64 = 30 * DAY;

/// What can be done about a chunk right from the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// Move it to the trash.
    Trash,
    /// Delete the older versions.
    Versions,
    /// Go through the trash.
    OpenTrash,
    /// Nothing without a look inside first.
    Look,
}

impl Reason {
    pub fn offer(self) -> Offer {
        match self {
            Self::Trash => Offer::OpenTrash,
            Self::Rebuildable | Self::Unpacked | Self::Installer | Self::Untouched => Offer::Trash,
            Self::OldVersions => Offer::Versions,
            Self::StaleComputer | Self::HeavyFolder => Offer::Look,
        }
    }

    /// How likely it is that the bytes can go, in percent.
    fn sureness(self) -> u64 {
        match self {
            Self::Trash => 100,
            Self::Rebuildable => 90,
            Self::Unpacked | Self::OldVersions => 70,
            Self::Installer => 60,
            Self::StaleComputer => 50,
            Self::Untouched => 30,
            Self::HeavyFolder => 10,
        }
    }
}

impl Index {
    /// What is worth cleaning up, best first: by the bytes it would free and
    /// how likely they are not needed. No byte counts twice. `now` is in
    /// seconds.
    pub fn chunks(&self, now: i64) -> Vec<Chunk> {
        let mut found: Vec<Chunk> = Vec::new();
        for root in self.roots() {
            let Some(top) = self.get(&root.id) else {
                continue;
            };
            let bytes = self.total(&root.id).bytes;
            match &root.kind {
                RootKind::Trash | RootKind::PhotosTrash => {
                    if bytes > 0 {
                        let why = "Counts against your storage until you empty it.";
                        found.push(Chunk {
                            name: self.root_name(root),
                            ..chunk(top, Reason::Trash, bytes, why.into())
                        });
                    }
                }
                RootKind::Photos => {}
                RootKind::MyFiles => self.look_into(top, now, &mut found),
                RootKind::Computer { last_sync, .. } => {
                    let away = last_sync
                        .map(|time| now - time)
                        .filter(|away| *away >= STALE);
                    match away {
                        Some(away) if bytes >= LEAST => {
                            let days = count((away / DAY).unsigned_abs(), "day", "days");
                            let why = format!("This computer has not synced for {days}.");
                            found.push(chunk(top, Reason::StaleComputer, bytes, why));
                        }
                        _ => self.look_into(top, now, &mut found),
                    }
                }
            }
        }
        self.add_heavy_folders(&mut found);
        for chunk in &mut found {
            chunk.place = self.place(&chunk.id);
        }
        found.sort_by(|a, b| {
            let score = |c: &Chunk| u128::from(c.bytes) * u128::from(c.reason.sureness());
            (score(b), &a.name).cmp(&(score(a), &b.name))
        });
        found
    }

    /// Walk down from `top`. Nothing is looked for inside a find.
    fn look_into(&self, top: &Entry, now: i64, found: &mut Vec<Chunk>) {
        let mut open = vec![top];
        while let Some(folder) = open.pop() {
            for entry in self.children(&folder.id) {
                if self.total(&entry.id).bytes < LEAST {
                    continue;
                }
                match self.judge(folder, entry, now) {
                    Some(chunk) => found.push(chunk),
                    None if entry.is_folder() => open.push(entry),
                    None => {}
                }
            }
        }
    }

    fn judge(&self, parent: &Entry, entry: &Entry, now: i64) -> Option<Chunk> {
        let bytes = self.total(&entry.id).bytes;
        let Some(file) = entry.file() else {
            let tool = self.rebuilt_by(parent, &entry.name)?;
            let why = format!("{tool} makes this folder again when needed.");
            return Some(chunk(entry, Reason::Rebuildable, bytes, why));
        };
        let category = Category::of(&entry.name, &file.media_type);
        let age = now - entry.modified.max(entry.created);
        if category == Category::Archives
            && let Some(folder) = self.unpacked(parent, &entry.name)
        {
            let why = format!(
                "The folder “{}” next to it looks like its content.",
                folder.name
            );
            return Some(chunk(entry, Reason::Unpacked, bytes, why));
        }
        if let Some(size) = file.size
            && let old = file.stored.saturating_sub(size)
            && old >= LEAST
            && old >= size / 2
        {
            let why = format!(
                "The file has {}. The rest is probably older versions.",
                human_bytes(size)
            );
            return Some(chunk(entry, Reason::OldVersions, old, why));
        }
        if category == Category::Images && age >= FRESH {
            let why = "Disk images and installers can usually be downloaded again.";
            return Some(chunk(entry, Reason::Installer, bytes, why.into()));
        }
        if bytes >= LARGE && age >= UNTOUCHED {
            let years = count((age / (365 * DAY)).unsigned_abs(), "year", "years");
            let why = format!("Not changed for {years}.");
            return Some(chunk(entry, Reason::Untouched, bytes, why));
        }
        None
    }

    /// The tool that makes a folder of this name, when what is around it
    /// leaves no doubt.
    fn rebuilt_by(&self, parent: &Entry, name: &str) -> Option<&'static str> {
        let beside = |names: &[&str]| {
            self.children(&parent.id)
                .any(|entry| names.contains(&entry.name.as_str()))
        };
        match name {
            "node_modules" => Some("npm"),
            "__pycache__" | ".tox" | ".mypy_cache" | ".pytest_cache" => Some("Python"),
            ".venv" => Some("Python"),
            "venv" if beside(&["requirements.txt", "pyproject.toml", "setup.py"]) => Some("Python"),
            ".gradle" => Some("Gradle"),
            "target" if beside(&["Cargo.toml"]) => Some("Cargo"),
            "target" if beside(&["pom.xml"]) => Some("Maven"),
            "build" if beside(&["build.gradle", "build.gradle.kts"]) => Some("Gradle"),
            "DerivedData" => Some("Xcode"),
            "Pods" if beside(&["Podfile"]) => Some("CocoaPods"),
            ".next" | ".nuxt" if beside(&["package.json"]) => Some("The website’s build"),
            _ => None,
        }
    }

    /// The folder beside an archive that has its name without the ending.
    fn unpacked(&self, parent: &Entry, archive: &str) -> Option<&Entry> {
        let (stem, _) = archive.rsplit_once('.')?;
        let stem = stem.strip_suffix(".tar").unwrap_or(stem);
        self.children(&parent.id).find(|entry| {
            entry.is_folder() && entry.name == stem && self.total(&entry.id).files > 0
        })
    }

    /// Folders that hold a good part of the Drive and are not explained by the
    /// finds inside them. Of nested ones only the deepest that still holds
    /// most of it.
    fn add_heavy_folders(&self, found: &mut Vec<Chunk>) {
        let drive: u64 = self
            .roots()
            .iter()
            .map(|root| self.total(&root.id).bytes)
            .sum();
        let least = (drive / 20).max(LEAST);
        // What the finds explain, for them and every folder above.
        let mut explained: HashMap<Id, u64> = HashMap::new();
        let taken: HashSet<Id> = found.iter().map(|chunk| chunk.id.clone()).collect();
        for chunk in found.iter() {
            let mut seen = HashSet::new();
            let mut at = Some(chunk.id.clone());
            while let Some(id) = at.take_if(|id| seen.insert(id.clone())) {
                *explained.entry(id.clone()).or_default() += chunk.bytes;
                at = self.get(&id).and_then(|entry| entry.parent.clone());
            }
        }
        let left = |entry: &Entry| {
            let known = explained.get(&entry.id).copied().unwrap_or_default();
            self.total(&entry.id).bytes.saturating_sub(known)
        };

        let mut open: Vec<(&Entry, bool)> = self
            .roots()
            .iter()
            .filter(|root| matches!(root.kind, RootKind::MyFiles | RootKind::Computer { .. }))
            .filter_map(|root| Some((self.get(&root.id)?, true)))
            .collect();
        while let Some((folder, top)) = open.pop() {
            if taken.contains(&folder.id) {
                continue;
            }
            let bytes = left(folder);
            let heavy: Vec<&Entry> = self
                .children(&folder.id)
                .filter(|entry| entry.is_folder() && left(entry) >= least)
                .collect();
            let inside: u64 = heavy.iter().map(|entry| left(entry)).sum();
            // Its heavy folders say it better, unless much lies beside them.
            if top || inside >= bytes / 2 {
                open.extend(heavy.into_iter().map(|entry| (entry, false)));
                continue;
            }
            let part = (u128::from(bytes) * 100 / u128::from(drive.max(1))).max(1);
            let why = if explained.contains_key(&folder.id) {
                format!("Besides what is listed on its own, it holds {part}% of your Drive.")
            } else {
                format!("Holds {part}% of your Drive.")
            };
            found.push(chunk(folder, Reason::HeavyFolder, bytes, why));
        }
    }
}

fn chunk(entry: &Entry, reason: Reason, bytes: u64, why: String) -> Chunk {
    Chunk {
        id: entry.id.clone(),
        name: entry.name.clone(),
        place: String::new(),
        reason,
        bytes,
        why,
        folder: entry.is_folder(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::tests::{file, folder, root};
    use crate::{Kind, Platform};

    const NOW: i64 = 2_000_000_000;

    struct Drive(Index);

    impl Drive {
        fn new() -> Self {
            let mut index = Index::default();
            index.add_root(root("top", RootKind::MyFiles), folder("top", None));
            Self(index)
        }
        fn folder(mut self, id: &str, parent: &str, name: &str) -> Self {
            let mut entry = folder(id, Some(parent));
            entry.name = name.into();
            self.0.insert(entry);
            self
        }
        fn file(mut self, name: &str, parent: &str, megabytes: u64, days: i64) -> Self {
            let mut entry = file(&format!("{parent}/{name}"), parent, megabytes * MB);
            entry.name = name.into();
            entry.modified = NOW - days * DAY;
            self.0.insert(entry);
            self
        }
        fn found(&self) -> Vec<(String, Reason, u64)> {
            self.0
                .chunks(NOW)
                .into_iter()
                .map(|c| (c.name, c.reason, c.bytes / MB))
                .collect()
        }
    }

    #[test]
    fn a_build_folder_needs_its_project_beside_it() {
        let drive = Drive::new()
            .folder("a", "top", "a")
            .folder("a/target", "a", "target")
            .file("Cargo.toml", "a", 0, 0)
            .file("x", "a/target", 300, 0)
            .folder("b", "top", "b")
            .folder("b/target", "b", "target")
            .file("y", "b/target", 200, 0);
        assert_eq!(
            drive.found(),
            [
                ("target".into(), Reason::Rebuildable, 300),
                ("target".into(), Reason::HeavyFolder, 200),
            ]
        );
    }

    #[test]
    fn a_find_says_where_it_is_and_what_is_left_beside_it() {
        let drive = Drive::new()
            .folder("a", "top", "Videos")
            .file("film.mp4", "a", 900, 800)
            .file("new.mp4", "a", 400, 1);
        let found = drive.0.chunks(NOW);
        assert_eq!(found[0].place, "My files › Videos");
        assert_eq!((found[1].bytes, &*found[1].place), (400 * MB, "My files"));
        assert!(found[1].why.starts_with("Besides"));
    }

    #[test]
    fn files_are_judged_by_what_they_are_and_how_old() {
        let drive = Drive::new()
            .file("old.iso", "top", 4000, 40)
            .file("new.iso", "top", 4000, 3)
            .file("film.mp4", "top", 900, 800)
            .file("recent.mp4", "top", 900, 100)
            .file("small.iso", "top", 40, 900)
            .file("trip.tar.gz", "top", 100, 0)
            .folder("trip", "top", "trip")
            .file("1.jpg", "trip", 1, 0);
        assert_eq!(
            drive.found(),
            [
                ("old.iso".into(), Reason::Installer, 4000),
                ("film.mp4".into(), Reason::Untouched, 900),
                ("trip.tar.gz".into(), Reason::Unpacked, 100),
            ]
        );
    }

    #[test]
    fn old_versions_count_only_what_is_beyond_the_file() {
        let mut drive = Drive::new();
        let mut entry = file("db", "top", 1000 * MB);
        if let Kind::File(info) = &mut entry.kind {
            info.size = Some(100 * MB);
        }
        drive.0.insert(entry);
        assert_eq!(drive.found(), [("db".into(), Reason::OldVersions, 900)]);
    }

    #[test]
    fn no_byte_is_listed_twice() {
        let drive = Drive::new()
            .folder("work", "top", "work")
            .folder("work/site", "work", "site")
            .folder("nm", "work/site", "node_modules")
            .file("a.iso", "nm", 1000, 900)
            .file("notes", "work/site", 2000, 1)
            .folder("other", "top", "other")
            .file("b", "other", 100, 1);
        let found = drive.found();
        assert_eq!(
            found,
            [
                ("node_modules".into(), Reason::Rebuildable, 1000),
                ("site".into(), Reason::HeavyFolder, 2000),
            ]
        );
        let listed: u64 = found.iter().map(|(_, _, bytes)| bytes).sum();
        assert!(listed <= drive.0.total("top").bytes / MB);
    }

    #[test]
    fn a_silent_computer_is_one_find_and_trash_comes_first() {
        let mut drive = Drive::new();
        let kind = RootKind::Computer {
            device: "d".into(),
            platform: Platform::Windows,
            last_sync: Some(NOW - 200 * DAY),
        };
        drive.0.add_root(root("pc", kind), folder("pc", None));
        drive
            .0
            .add_root(root("trash", RootKind::Trash), folder("trash", None));
        let drive = drive
            .file("image.iso", "pc", 300, 900)
            .file("gone", "trash", 200, 0);
        assert_eq!(
            drive.found(),
            [
                ("Trash".into(), Reason::Trash, 200),
                ("pc".into(), Reason::StaleComputer, 300),
            ]
        );
        assert!(Index::default().chunks(NOW).is_empty());
    }

    #[test]
    fn the_demo_has_finds_of_many_kinds() {
        let index = Index::demo(NOW);
        let found = index.chunks(NOW);
        let kinds: HashSet<_> = found.iter().map(|c| format!("{:?}", c.reason)).collect();
        assert!(kinds.len() >= 5, "{kinds:?}");
        let listed: u64 = found.iter().map(|c| c.bytes).sum();
        assert!(listed <= index.overview().drive);
    }
}
