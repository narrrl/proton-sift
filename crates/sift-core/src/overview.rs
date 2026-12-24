use std::collections::{HashMap, HashSet};

use crate::format::count;
use crate::{Category, Id, Index, Quota, Root, RootKind, Total};

/// One tree and what it uses.
#[derive(Clone)]
pub struct RootUse {
    pub id: Id,
    pub name: String,
    pub kind: RootKind,
    pub total: Total,
}

impl RootUse {
    /// What it holds, in a line.
    pub fn detail(&self) -> String {
        let files = count(self.total.files, "file", "files");
        match self.kind {
            // Photos are one flat list, and a folder in the trash is not
            // looked into, so its files are not in the count.
            RootKind::Photos => files,
            RootKind::Trash | RootKind::PhotosTrash => {
                count(self.total.files + self.total.folders, "item", "items")
            }
            _ => format!(
                "{files} in {}",
                count(self.total.folders, "folder", "folders")
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryUse {
    pub category: Category,
    pub bytes: u64,
    pub files: u64,
}

/// Where the space went, at a glance.
#[derive(Clone)]
pub struct Overview {
    pub quota: Quota,
    /// Everything found in Drive, trash included.
    pub drive: u64,
    /// My files, Photos, the computers by size, then the trash.
    pub roots: Vec<RootUse>,
    /// Largest first, without empty ones. Leaves out folders in the trash,
    /// whose files are not listed.
    pub categories: Vec<CategoryUse>,
    /// Items missing from every number here, because they could not be read.
    pub unreadable: u32,
    pub scanned_at: i64,
}

impl Index {
    /// The folders something is in, from its root down.
    pub fn place(&self, id: &str) -> String {
        let mut trail = self.trail(id);
        trail.pop();
        let names: Vec<String> = trail.into_iter().map(|(_, name)| name).collect();
        names.join(" › ")
    }

    /// The folder `id` and those above it, the root first, with the names
    /// people know.
    pub fn trail(&self, id: &str) -> Vec<(Id, String)> {
        let mut trail = Vec::new();
        let mut seen = HashSet::new();
        let mut at = self.get(id);
        while let Some(entry) = at.filter(|entry| seen.insert(&entry.id)) {
            let root = self.roots().iter().find(|root| root.id == entry.id);
            let name = root.map_or_else(|| entry.name.clone(), |root| self.root_name(root));
            trail.push((entry.id.clone(), name));
            at = entry.parent.as_ref().and_then(|parent| self.get(parent));
        }
        trail.reverse();
        trail
    }

    /// Where to go on when `way`, the trail of the open folder, may have
    /// changed: to the last folder of it that is still in the same place of
    /// the Drive. The next one up when the open one went to the trash.
    pub fn nearest(&self, way: &[Id]) -> Option<Id> {
        let start = way.first()?;
        let still = |id: &&Id| self.root_of(id).is_some_and(|root| root.id == *start);
        way.iter().rev().find(still).cloned()
    }

    pub(crate) fn root_name(&self, root: &Root) -> String {
        match root.kind {
            RootKind::MyFiles => "My files".into(),
            RootKind::Photos => "Photos".into(),
            RootKind::Trash => "Trash".into(),
            RootKind::PhotosTrash => "Photos trash".into(),
            RootKind::Computer { .. } => self
                .get(&root.id)
                .map(|top| top.name.clone())
                .unwrap_or_default(),
        }
    }

    /// The trees in the order people look for them.
    pub fn root_uses(&self) -> Vec<RootUse> {
        let mut roots: Vec<RootUse> = self
            .roots()
            .iter()
            .map(|root| RootUse {
                id: root.id.clone(),
                name: self.root_name(root),
                kind: root.kind.clone(),
                total: self.total(&root.id),
            })
            .collect();
        roots.sort_by_key(|root| {
            let place = match root.kind {
                RootKind::MyFiles => 0,
                RootKind::Photos => 1,
                RootKind::Computer { .. } => 2,
                RootKind::Trash => 3,
                RootKind::PhotosTrash => 4,
            };
            (place, std::cmp::Reverse(root.total.bytes))
        });
        roots
    }

    pub fn overview(&self) -> Overview {
        let roots = self.root_uses();
        let mut by_category: HashMap<Category, (u64, u64)> = HashMap::new();
        for entry in self.entries() {
            if let Some(file) = entry.file() {
                let sum = by_category
                    .entry(Category::of(&entry.name, &file.media_type))
                    .or_default();
                sum.0 += file.stored;
                sum.1 += 1;
            }
        }
        let mut categories: Vec<CategoryUse> = by_category
            .into_iter()
            .map(|(category, (bytes, files))| CategoryUse {
                category,
                bytes,
                files,
            })
            .collect();
        categories.sort_by_key(|c| (std::cmp::Reverse(c.bytes), c.category));

        Overview {
            quota: self.quota,
            drive: roots.iter().map(|root| root.total.bytes).sum(),
            roots,
            categories,
            unreadable: self.roots().iter().map(|root| root.unreadable).sum(),
            scanned_at: self.scanned_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::index::tests::{file, folder, root};
    use crate::{Category, Index, Kind, Platform, RootKind};

    #[test]
    fn adds_up_trees_and_types() {
        let mut index = Index::default();
        let computer = |device: &str| RootKind::Computer {
            device: device.into(),
            platform: Platform::Linux,
            last_sync: None,
        };
        index.add_root(root("trash", RootKind::Trash), folder("trash", None));
        index.add_root(root("small", computer("1")), folder("small", None));
        index.add_root(root("big", computer("2")), folder("big", None));
        let mut files = root("files", RootKind::MyFiles);
        files.unreadable = 2;
        index.add_root(files, folder("files", None));
        for (id, parent, bytes) in [
            ("a.mp4", "files", 50),
            ("b.jpg", "small", 5),
            ("c.jpg", "big", 20),
        ] {
            index.insert(file(id, parent, bytes));
        }
        let mut trashed = folder("old", Some("trash"));
        trashed.kind = Kind::Folder { unlisted: 7 };
        index.insert(trashed);

        let overview = index.overview();
        let names: Vec<&str> = overview.roots.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["My files", "big", "small", "Trash"]);
        assert_eq!(overview.drive, 82);
        assert_eq!(overview.roots[3].total.bytes, 7);
        assert_eq!(overview.roots[0].detail(), "1 file in 0 folders");
        assert_eq!(overview.roots[3].detail(), "1 item");
        assert_eq!(overview.unreadable, 2);
        index.insert(folder("deep", Some("files")));
        let trail: Vec<String> = index.trail("deep").into_iter().map(|(_, n)| n).collect();
        assert_eq!(trail, ["My files", "deep"]);
        assert!(index.trail("gone").is_empty());
        assert_eq!(overview.categories[0].category, Category::Videos);
        assert_eq!(overview.categories[1].bytes, 25);
        assert_eq!(overview.categories[1].files, 2);
    }
}
