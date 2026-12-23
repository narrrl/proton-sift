//! Folders with the same content: the same names inside, in the same folders,
//! with the same bytes. Their own names do not matter.

use std::collections::{HashMap, HashSet};

use crate::duplicates::{LEAST, content, content_size};
use crate::{Entry, Id, Index, RootKind};

/// What a folder holds under one name.
#[derive(PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Part<'a> {
    Folder(u32),
    File(&'a str, u64),
}

impl Index {
    /// Groups of folders with the same content. Needs the details of every
    /// file in them.
    pub(crate) fn alike_folders(&self) -> Vec<Vec<&Entry>> {
        self.grouped(content)
    }

    /// Files whose details would show whether their folders are alike.
    pub(crate) fn to_compare_folders(&self) -> HashSet<&Id> {
        let mut wanted = HashSet::new();
        // Folders in folders whose files are all in `wanted` already.
        let mut inside: HashSet<&Id> = HashSet::new();
        let mut groups = self.grouped(|_| Some(("", 0)));
        groups.sort_by_key(|group| std::cmp::Reverse(self.total(&group[0].id).bytes));
        for group in groups {
            if group.iter().all(|folder| inside.contains(&folder.id)) {
                continue;
            }
            let content: Vec<Vec<&Entry>> = group.iter().map(|f| self.in_order(f)).collect();
            let sizes: Vec<Option<Vec<(u64, u64)>>> = content
                .iter()
                .map(|all| {
                    let files = all.iter().filter(|entry| !entry.is_folder());
                    files.map(|file| content_size(file)).collect()
                })
                .collect();
            for (n, all) in content.iter().enumerate() {
                let Some(mine) = &sizes[n] else { continue };
                let has_twin = sizes.iter().enumerate().any(|(other, sizes)| {
                    other != n
                        && sizes.as_ref().is_some_and(|theirs| {
                            mine.iter()
                                .zip(theirs)
                                .all(|(a, b)| a.0 <= b.1 && b.0 <= a.1)
                        })
                });
                if !has_twin {
                    continue;
                }
                for entry in all {
                    match entry.file() {
                        Some(file) if !file.detailed => _ = wanted.insert(&entry.id),
                        Some(_) => {}
                        None => _ = inside.insert(&entry.id),
                    }
                }
            }
        }
        wanted
    }

    /// Everything below a folder, in an order that depends on names only.
    fn in_order<'a>(&'a self, folder: &'a Entry) -> Vec<&'a Entry> {
        let mut all = Vec::new();
        let mut open = vec![folder];
        while let Some(entry) = open.pop() {
            all.push(entry);
            let start = open.len();
            open.extend(self.children(&entry.id));
            open[start..].sort_unstable_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        }
        all
    }

    /// Group folders by what is in them, where `read` tells what a file holds.
    /// A folder with a file it can't tell is in no group. Neither is one from
    /// a place where something could not be read: it can hold more than the
    /// index knows.
    fn grouped<'a>(
        &'a self,
        read: impl Fn(&'a Entry) -> Option<(&'a str, u64)>,
    ) -> Vec<Vec<&'a Entry>> {
        let mut open: Vec<&Id> = self
            .roots()
            .iter()
            .filter(|root| {
                root.unreadable == 0
                    && matches!(root.kind, RootKind::MyFiles | RootKind::Computer { .. })
            })
            .map(|root| &root.id)
            .collect();
        let mut folders: Vec<&Entry> = Vec::new();
        while let Some(id) = open.pop() {
            for folder in self.children(id).filter(|entry| entry.is_folder()) {
                folders.push(folder);
                open.push(&folder.id);
            }
        }
        // Whole contents are the keys, not hashes of them, so two different
        // folders never look alike.
        let mut kinds: HashMap<Vec<(&str, Part<'_>)>, u32> = HashMap::new();
        let mut kind_of: HashMap<&Id, u32> = HashMap::new();
        let mut groups: HashMap<u32, Vec<&Entry>> = HashMap::new();
        // What is inside a folder was found after it.
        for folder in folders.into_iter().rev() {
            let parts: Option<Vec<_>> = self
                .children(&folder.id)
                .map(|entry| {
                    let part = if entry.is_folder() {
                        Part::Folder(*kind_of.get(&entry.id)?)
                    } else {
                        let (sha1, size) = read(entry)?;
                        Part::File(sha1, size)
                    };
                    Some((entry.name.as_str(), part))
                })
                .collect();
            let Some(mut parts) = parts else { continue };
            parts.sort_unstable();
            let next = u32::try_from(kinds.len()).unwrap_or(u32::MAX);
            let kind = *kinds.entry(parts).or_insert(next);
            kind_of.insert(&folder.id, kind);
            if self.total(&folder.id).bytes >= LEAST {
                groups.entry(kind).or_default().push(folder);
            }
        }
        groups.into_values().filter(|all| all.len() > 1).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use crate::duplicates::tests::{drive, known};
    use crate::index::tests::{file, folder, root};
    use crate::{Id, Index, Kind, RootKind};

    const MB: u64 = 1 << 20;

    /// `a` in My files and `b` elsewhere, each with a film, a note and a
    /// folder with another note.
    fn twins(parent_of_b: &str) -> Index {
        let mut index = drive();
        for (top, parent) in [("a", "top"), ("b", parent_of_b)] {
            index.insert(folder(top, Some(parent)));
            let inner = format!("{top}-in");
            let mut entry = folder(&inner, Some(top));
            entry.name = "in".into();
            index.insert(entry);
            for (name, parent, size) in [
                ("film", top, 5 * MB),
                ("note", top, 900),
                ("more", &*inner, 800),
            ] {
                let mut entry = known(&format!("{top}-{name}"), parent, size, name);
                entry.name = name.into();
                index.insert(entry);
            }
        }
        index
    }

    fn copies(index: &Index) -> Vec<Vec<String>> {
        let sets = index.duplicates();
        let ids = |set: &crate::Duplicates| set.copies.iter().map(|c| c.id.to_string()).collect();
        sets.iter().map(ids).collect()
    }

    fn ids(ids: &[&str]) -> Vec<Id> {
        ids.iter().map(|id| Id::from(*id)).collect()
    }

    #[test]
    fn a_folder_is_shown_instead_of_its_files() {
        let index = twins("top");
        assert_eq!(copies(&index), [["a", "b"]]);
        let set = &index.duplicates()[0];
        assert_eq!(set.files, Some(3));
        assert!(set.title().contains("3 files"), "{}", set.title());
        assert!(!set.copies[0].suggested && set.copies[1].suggested);
        assert_eq!(set.extra, index.total("b").bytes);
        let page = index.duplicates_page(9);
        assert_eq!((page.found, page.folders), (1, 1));
        assert!(page.summary().starts_with("1 folder with extra copies"));

        // One on a computer stays there unless people ask.
        let index = twins("pc");
        assert_eq!(copies(&index), [["a", "b"]]);
        assert!(!index.duplicates()[0].copies.iter().any(|c| c.suggested));
    }

    #[test]
    fn any_difference_makes_folders_differ() {
        let same = twins("top");
        let mut edited = same.clone();
        let mut note = known("b-more", "b-in", 800, "edited");
        note.name = "more".into();
        edited.insert(note);
        let mut renamed = same.clone();
        let mut note = known("b-more", "b-in", 800, "more");
        note.name = "other".into();
        renamed.insert(note);
        let mut added = same.clone();
        added.insert(folder("empty", Some("b-in")));
        let mut unknown = same.clone();
        let mut note = known("b-more", "b-in", 800, "more");
        note.name = "more".into();
        if let Kind::File(file) = &mut note.kind {
            file.sha1 = None;
        }
        unknown.insert(note);
        for index in [edited, renamed, added, unknown] {
            // The film in them is still a duplicate.
            assert_eq!(copies(&index), [["a-film", "b-film"]]);
        }

        let mut index = same;
        let mut top = root("top", RootKind::MyFiles);
        top.unreadable = 1;
        index.add_root(top, folder("top", None));
        assert_eq!(copies(&index), [["a-film", "b-film"]]);
    }

    #[test]
    fn a_copy_outside_is_compared_with_one_inside() {
        let mut index = twins("top");
        index.insert(known("lone", "Downloads", 5 * MB, "film"));
        index.insert(folder("Downloads", Some("top")));
        let mut found = copies(&index);
        found.sort();
        assert_eq!(
            found,
            [vec!["a", "b"], vec!["a-film", "lone"]],
            "the film in b goes with b"
        );
    }

    #[test]
    fn some_copy_of_everything_stays() {
        let mut index = twins("top");
        index.insert(folder("Downloads", Some("top")));
        index.insert(known("lone", "Downloads", 5 * MB, "film"));
        // Both sets are fine by themselves, whatever is ticked in them.
        for chosen in [
            ids(&["a", "lone"]),
            ids(&["b", "a-film"]),
            ids(&["a", "a-film"]),
            ids(&["b", "a", "lone", "a-film"]),
        ] {
            let (sets, _) = index.copy_sets(&chosen);
            let gone: HashSet<Id> = sets.into_iter().flat_map(|set| set.trash).collect();
            let stays = |id: &str| !index.trail(id).iter().any(|(id, _)| gone.contains(id));
            for content in [
                vec!["a-film", "b-film", "lone"],
                vec!["a-note", "b-note"],
                vec!["a-more", "b-more"],
            ] {
                assert!(content.iter().any(|id| stays(id)), "{chosen:?}");
            }
        }
    }

    #[test]
    fn small_files_are_read_only_where_folders_could_be_alike() {
        let mut index = twins("top");
        for (id, parent, name) in [
            ("a-more", "a-in", "more"),
            ("b-more", "b-in", "more"),
            ("elsewhere", "top", "more"),
        ] {
            let mut entry = file(id, parent, 1300);
            entry.name = name.into();
            // A new version, so what was known before does not count.
            if let Kind::File(file) = &mut entry.kind {
                file.revision = Some("new".into());
            }
            index.insert(entry);
        }
        let mut wanted: Vec<_> = index.to_compare().iter().map(ToString::to_string).collect();
        wanted.sort();
        assert_eq!(wanted, ["a-more", "b-more"]);

        // With different films there is nothing to find out.
        let mut film = known("b-film", "b", 9 * MB, "x");
        film.name = "film".into();
        index.insert(film);
        assert!(index.to_compare().is_empty());
    }

    /// Run with `--release -- --ignored --nocapture` to see how long a large
    /// Drive takes.
    #[test]
    #[ignore = "measures time"]
    fn a_large_drive_is_quick() {
        let mut index = drive();
        for f in 0..2000 {
            let id = format!("f{f}");
            index.insert(folder(&id, Some("top")));
            for n in 0..50 {
                let content = format!("{}-{n}", f / 2);
                let mut entry = known(&format!("{id}-{n}"), &id, 30_000 + n, &content);
                entry.name = format!("{n}");
                index.insert(entry);
            }
        }
        let time = |what: &str, work: &dyn Fn() -> usize| {
            let start = std::time::Instant::now();
            let found = work();
            println!("{what}: {found} in {:?}", start.elapsed());
        };
        time("to compare", &|| index.to_compare().len());
        time("duplicates", &|| index.duplicates().len());
        let half: Vec<Id> = (0..1000).map(|n| format!("f{}", n * 2).into()).collect();
        time("copy sets", &|| index.copy_sets(&half).0.len());
    }
}
