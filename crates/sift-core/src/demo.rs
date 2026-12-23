//! A made-up Drive, for screenshots and for looking around without an account.

use crate::{Entry, FileInfo, Id, Index, Kind, Platform, Quota, Root, RootKind};

const MB: u64 = 1 << 20;

struct Builder {
    index: Index,
    next: u32,
    now: i64,
}

impl Builder {
    fn id(&mut self) -> Id {
        self.next += 1;
        format!("demo~{}", self.next).into()
    }

    fn root(&mut self, name: &str, kind: RootKind) -> Id {
        let id = self.id();
        let top = self.entry(&id, None, name, Kind::Folder { unlisted: 0 }, 400);
        let root = Root {
            id: id.clone(),
            kind,
            unreadable: 0,
        };
        self.index.add_root(root, top);
        id
    }

    fn entry(&self, id: &Id, parent: Option<&Id>, name: &str, kind: Kind, days: i64) -> Entry {
        let time = self.now - days * 86_400;
        Entry {
            id: id.clone(),
            parent: parent.cloned(),
            name: name.into(),
            kind,
            created: time,
            modified: time,
            shared: false,
            trashed: None,
        }
    }

    fn folder(&mut self, parent: &Id, name: &str) -> Id {
        let id = self.id();
        let entry = self.entry(&id, Some(parent), name, Kind::Folder { unlisted: 0 }, 300);
        self.index.insert(entry);
        id
    }

    /// `content` stands for the bytes: the same value is the same content.
    fn file(&mut self, parent: &Id, name: &str, megabytes: u64, content: u64, days: i64) {
        let id = self.id();
        let size = megabytes * MB + content % MB;
        let kind = Kind::File(FileInfo {
            stored: size + size / 5000 + 300,
            media_type: "application/octet-stream".into(),
            revision: Some("1".into()),
            size: Some(size),
            sha1: Some(format!("{content:040x}")),
            detailed: true,
            companion_of: None,
        });
        let entry = self.entry(&id, Some(parent), name, kind, days);
        self.index.insert(entry);
    }
}

impl Index {
    /// The made-up Drive as it would look at `now`, in seconds.
    pub fn demo(now: i64) -> Self {
        let mut b = Builder {
            index: Self::default(),
            next: 0,
            now,
        };
        let files = b.root("My files", RootKind::MyFiles);
        let videos = b.folder(&files, "Videos");
        for n in 1..=9 {
            let days = 200 + i64::try_from(n).unwrap_or(0) * 90;
            b.file(
                &videos,
                &format!("Holiday {}.mp4", 2016 + n),
                1400 + n * 310,
                n,
                days,
            );
        }
        let documents = b.folder(&files, "Documents");
        for n in 0..240 {
            b.file(&documents, &format!("Letter {n}.pdf"), n % 7, 1000 + n, 30);
        }
        let taxes = b.folder(&documents, "Taxes 2023");
        let projects = b.folder(&files, "Projects");
        let website = b.folder(&projects, "website");
        let modules = b.folder(&website, "node_modules");
        for n in 0..600 {
            b.file(&modules, &format!("package-{n}.js"), n % 3, 5000 + n, 500);
        }
        let downloads = b.folder(&files, "Downloads");
        b.file(&downloads, "ubuntu-24.04.iso", 5900, 9001, 420);
        b.file(&downloads, "Photos export.zip", 7300, 9002, 610);
        b.file(&downloads, "Holiday 2019 (1).mp4", 1400 + 3 * 310, 3, 100);

        let copy = b.folder(&downloads, "Taxes 2023 (1)");
        for folder in [&taxes, &copy] {
            for n in 0..14 {
                b.file(folder, &format!("Receipt {n}.pdf"), 2 + n, 9200 + n, 90);
            }
        }

        let photos = b.root("Photos", RootKind::Photos);
        for n in 0..1800 {
            let days = i64::try_from(n).unwrap_or(0);
            b.file(
                &photos,
                &format!("IMG_{n:04}.jpg"),
                3 + n % 6,
                20_000 + n,
                days,
            );
        }

        for (name, platform, age, share) in [
            ("Work laptop", Platform::Linux, 1, 90),
            ("Old desktop", Platform::Windows, 540, 160),
        ] {
            let kind = RootKind::Computer {
                device: name.into(),
                platform,
                last_sync: Some(now - age * 86_400),
            };
            let computer = b.root(name, kind);
            let backup = b.folder(&computer, "Backup");
            for n in 0..share {
                b.file(&backup, &format!("Backup {n}.tar"), 60 + n, 40_000 + n, age);
            }
        }

        let trash = b.root("Trash", RootKind::Trash);
        b.file(&trash, "Old recording.wav", 2100, 9100, 60);
        b.index.quota = Quota {
            used: 96 << 30,
            max: 200 << 30,
        };
        b.index.scanned_at = now;
        b.index
    }
}
