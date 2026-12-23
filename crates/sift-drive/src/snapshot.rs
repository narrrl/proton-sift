//! The index on disk: one file, encrypted as a whole.
//!
//! `SIFT`, a format version, a nonce, then AES-256-GCM. The version and the
//! account are authenticated, so a file of another account or format does not
//! open even with the right key. Whatever does not open is no snapshot: the
//! caller deletes it and scans again.

use std::io;
use std::path::Path;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use sift_core::Index;
use zeroize::Zeroizing;

pub(crate) type Key = Zeroizing<[u8; 32]>;

const MAGIC: &[u8; 4] = b"SIFT";
/// Raise this when `Index` changes shape. Older files are then scanned anew.
const VERSION: u16 = 1;
const HEADER: usize = MAGIC.len() + 2;
const NONCE: usize = 12;

pub(crate) fn new_key() -> io::Result<Key> {
    let mut key = Key::default();
    getrandom::fill(key.as_mut()).map_err(|_| io::Error::other("No random numbers available."))?;
    Ok(key)
}

fn header() -> [u8; HEADER] {
    let mut header = [0; HEADER];
    header[..4].copy_from_slice(MAGIC);
    header[4..].copy_from_slice(&VERSION.to_be_bytes());
    header
}

fn seal(index: &Index, key: &Key, account: &str) -> io::Result<Vec<u8>> {
    let failed = || io::Error::other("Encryption failed.");
    let plain = Zeroizing::new(postcard::to_stdvec(index).map_err(|_| failed())?);
    let mut nonce = [0; NONCE];
    getrandom::fill(&mut nonce).map_err(|_| failed())?;
    let header = header();
    let sealed = Aes256Gcm::new_from_slice(key.as_ref())
        .map_err(|_| failed())?
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &plain,
                aad: &[&header, account.as_bytes()].concat(),
            },
        )
        .map_err(|_| failed())?;
    Ok([header.as_slice(), &nonce, &sealed].concat())
}

fn open(bytes: &[u8], key: &Key, account: &str) -> Option<Index> {
    let (head, rest) = bytes.split_at_checked(HEADER)?;
    let (nonce, sealed) = rest.split_at_checked(NONCE)?;
    if head != header() {
        return None;
    }
    let nonce: [u8; NONCE] = nonce.try_into().ok()?;
    let plain = Aes256Gcm::new_from_slice(key.as_ref())
        .ok()?
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: sealed,
                aad: &[head, account.as_bytes()].concat(),
            },
        )
        .ok()
        .map(Zeroizing::new)?;
    postcard::from_bytes(&plain).ok()
}

pub(crate) fn save(path: &Path, index: &Index, key: &Key, account: &str) -> io::Result<()> {
    proton_base_rs::atomic::write(path, &seal(index, key, account)?)
}

/// The saved index, or `None` when there is none that opens.
pub(crate) fn load(path: &Path, key: &Key, account: &str) -> io::Result<Option<Index>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(open(&bytes, key, account)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Delete the snapshot, and what an interrupted save may have left beside it.
pub(crate) fn delete(path: &Path) -> io::Result<()> {
    let gone = |result: io::Result<()>| match result {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    if let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        let leftover = format!(".{name}.tmp-");
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(&leftover) {
                gone(std::fs::remove_file(entry.path()))?;
            }
        }
    }
    gone(std::fs::remove_file(path))
}

#[cfg(test)]
mod tests {
    use sift_core::{Entry, Kind, Root, RootKind};

    use super::*;

    const MARKER: &str = "tax-return-marker";

    fn sample() -> Index {
        let mut index = Index::default();
        index.add_root(
            Root {
                id: "v~top".into(),
                kind: RootKind::MyFiles,
                unreadable: 1,
            },
            Entry {
                id: "v~top".into(),
                parent: None,
                name: MARKER.into(),
                kind: Kind::Folder { unlisted: 0 },
                created: 1,
                modified: 2,
                shared: true,
                trashed: None,
            },
        );
        index.cursors = vec![("v".into(), "event".into())];
        index
    }

    #[test]
    fn a_snapshot_comes_back_and_shows_no_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index");
        let key = new_key().unwrap();
        save(&path, &sample(), &key, "me").unwrap();
        let bytes = std::fs::read(&path).unwrap();
        for hidden in [MARKER, "v~top", "event"] {
            assert!(!bytes.windows(hidden.len()).any(|w| w == hidden.as_bytes()));
        }
        let index = load(&path, &key, "me").unwrap().unwrap();
        assert_eq!(index.get("v~top").unwrap().name, MARKER);
        assert_eq!(index.roots()[0].unreadable, 1);
        assert_eq!(index.cursors.len(), 1);
    }

    #[test]
    fn a_changed_or_foreign_snapshot_does_not_open() {
        let key = new_key().unwrap();
        let good = seal(&sample(), &key, "me").unwrap();
        assert!(open(&good, &key, "me").is_some());
        assert!(open(&good, &key, "you").is_none());
        assert!(open(&good, &new_key().unwrap(), "me").is_none());
        for position in [0, 5, 8, HEADER + NONCE, good.len() - 1] {
            let mut bad = good.clone();
            bad[position] ^= 1;
            assert!(open(&bad, &key, "me").is_none(), "byte {position}");
        }
        for length in [0, 3, HEADER, HEADER + NONCE, good.len() - 1] {
            assert!(
                open(&good[..length], &key, "me").is_none(),
                "{length} bytes"
            );
        }
    }

    #[test]
    fn every_save_uses_a_new_nonce() {
        let key = new_key().unwrap();
        let nonce = |bytes: Vec<u8>| bytes[HEADER..HEADER + NONCE].to_vec();
        assert_ne!(
            nonce(seal(&sample(), &key, "me").unwrap()),
            nonce(seal(&sample(), &key, "me").unwrap())
        );
    }

    #[test]
    fn deleting_takes_interrupted_saves_along() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index");
        std::fs::write(&path, "x").unwrap();
        std::fs::write(dir.path().join(".index.tmp-1-2"), "x").unwrap();
        delete(&path).unwrap();
        delete(&path).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
