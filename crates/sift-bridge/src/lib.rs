//! The interface the Android and iOS apps use.
//!
//! Calls that reach the network or the key store block, so the apps make them
//! off their main thread. What is only read from memory returns at once.

use std::sync::Arc;

use sift_core::{Platform, RootKind, human_bytes};
use sift_drive::{Engine, Progress, Secret, proton_auth_rs};
use zeroize::Zeroizing;

uniffi::setup_scaffolding!();

/// Resolving keys nests large futures, more than the threads of either
/// platform have room for.
const STACK: usize = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SiftError {
    #[error("{detail}")]
    Failed { detail: String },
    /// The scan was stopped, or the app was locked meanwhile. Not worth a
    /// message.
    #[error("{detail}")]
    Stopped { detail: String },
    /// Only a new sign-in helps.
    #[error("{detail}")]
    SessionEnded { detail: String },
}

impl From<sift_drive::Error> for SiftError {
    fn from(error: sift_drive::Error) -> Self {
        let detail = error.to_string();
        match error {
            sift_drive::Error::Stopped | sift_drive::Error::Locked => Self::Stopped { detail },
            sift_drive::Error::SessionEnded => Self::SessionEnded { detail },
            _ => Self::Failed { detail },
        }
    }
}

/// An exception the platform's code let through.
impl From<uniffi::UnexpectedUniFFICallbackError> for SiftError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed {
            detail: "Unexpected error.".into(),
        }
    }
}

type Result<T> = std::result::Result<T, SiftError>;

/// The key store of the platform. `protected` secrets are only handed out
/// after a fingerprint, a face or the device passcode.
#[uniffi::export(callback_interface)]
pub trait SecretStore: Send + Sync {
    fn get(&self, name: String, protected: bool) -> Result<Option<String>>;
    fn set(&self, name: String, value: String, protected: bool) -> Result<()>;
    fn delete(&self, name: String, protected: bool) -> Result<()>;
}

struct Secrets(Box<dyn SecretStore>);

fn store_error(error: SiftError) -> proton_auth_rs::Error {
    proton_auth_rs::Error::Store(error.to_string())
}

impl proton_auth_rs::SecretStore for Secrets {
    fn set(&self, key: &str, value: &str) -> proton_auth_rs::Result<()> {
        self.0
            .set(key.into(), value.into(), Secret::needs_presence(key))
            .map_err(store_error)
    }
    fn get(&self, key: &str) -> proton_auth_rs::Result<Option<String>> {
        self.0
            .get(key.into(), Secret::needs_presence(key))
            .map_err(store_error)
    }
    fn delete(&self, key: &str) -> proton_auth_rs::Result<()> {
        self.0
            .delete(key.into(), Secret::needs_presence(key))
            .map_err(store_error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Status {
    SignedOut,
    Locked,
    Open,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SignIn {
    Done,
    Code,
    MailboxPassword,
    /// Show this page and answer with the message it posts.
    Verification {
        url: String,
    },
}

/// Hears how a scan goes, on a thread of the scan.
#[uniffi::export(callback_interface)]
pub trait ScanListener: Send + Sync {
    /// `fraction` is negative while the end is not known.
    fn progress(&self, text: String, fraction: f32);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlaceKind {
    MyFiles,
    Photos,
    Windows,
    Mac,
    Linux,
    Trash,
}

/// One bar of the overview.
#[derive(Clone, uniffi::Record)]
pub struct Usage {
    pub name: String,
    pub size: String,
    pub detail: String,
    /// Its part of everything in Drive, 0 to 1.
    pub share: f32,
}

#[derive(Clone, uniffi::Record)]
pub struct Place {
    pub id: String,
    pub kind: PlaceKind,
    pub usage: Usage,
}

#[derive(Clone, uniffi::Record)]
pub struct Overview {
    /// Drive's total.
    pub drive: String,
    pub used: String,
    pub quota: String,
    /// Used part of the quota, mail and other Proton apps included, 0 to 1.
    pub used_share: f32,
    pub places: Vec<Place>,
    pub types: Vec<Usage>,
    /// Empty when everything could be read.
    pub incomplete: String,
    /// Seconds since the epoch.
    pub scanned_at: i64,
}

/// A folder on the way to the one on the map.
#[derive(Clone, uniffi::Record)]
pub struct Crumb {
    pub id: String,
    pub name: String,
}

/// A tile of the space map, in the units the map was asked for.
#[derive(Clone, uniffi::Record)]
pub struct MapTile {
    /// Set for a folder, which can be entered.
    pub folder: Option<String>,
    pub name: String,
    pub size: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Something worth cleaning up.
#[derive(Clone, uniffi::Record)]
pub struct BigChunk {
    pub id: String,
    pub name: String,
    pub size: String,
    pub why: String,
    pub folder: bool,
}

#[derive(Clone, uniffi::Record)]
pub struct DuplicateCopy {
    pub id: String,
    pub name: String,
    /// The folders it is in.
    pub place: String,
}

/// Files with the same content. The first copy is the one to keep.
#[derive(Clone, uniffi::Record)]
pub struct DuplicateSet {
    pub copies: Vec<DuplicateCopy>,
    pub keep: String,
    /// What the other copies use.
    pub extra: String,
}

#[derive(Clone, uniffi::Record)]
pub struct Duplicates {
    pub sets: Vec<DuplicateSet>,
    pub summary: String,
    /// Whether [`Sift::compare`] has something to read.
    pub unread: bool,
}

fn share(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        return 0.0;
    }
    (part as f64 / whole as f64).clamp(0.0, 1.0) as f32
}

impl From<sift_core::Overview> for Overview {
    fn from(o: sift_core::Overview) -> Self {
        let drive = o.drive;
        Self {
            drive: human_bytes(drive),
            used: human_bytes(o.quota.used),
            quota: human_bytes(o.quota.max),
            used_share: share(o.quota.used, o.quota.max),
            places: o
                .roots
                .into_iter()
                .map(|root| Place {
                    id: root.id.to_string(),
                    kind: match &root.kind {
                        RootKind::MyFiles => PlaceKind::MyFiles,
                        RootKind::Photos => PlaceKind::Photos,
                        RootKind::Trash | RootKind::PhotosTrash => PlaceKind::Trash,
                        RootKind::Computer { platform, .. } => match platform {
                            Platform::Windows => PlaceKind::Windows,
                            Platform::MacOs => PlaceKind::Mac,
                            Platform::Linux => PlaceKind::Linux,
                        },
                    },
                    usage: Usage {
                        size: human_bytes(root.total.bytes),
                        detail: root.detail(),
                        share: share(root.total.bytes, drive),
                        name: root.name,
                    },
                })
                .collect(),
            types: o
                .categories
                .iter()
                .map(|c| Usage {
                    name: c.category.label().into(),
                    size: human_bytes(c.bytes),
                    detail: sift_core::count(c.files, "file", "files"),
                    share: share(c.bytes, drive),
                })
                .collect(),
            incomplete: sift_core::incomplete(o.unreadable).unwrap_or_default(),
            scanned_at: o.scanned_at,
        }
    }
}

/// Whether a message posted by the verification page holds the solution.
#[uniffi::export]
pub fn is_verification_message(message: String) -> bool {
    sift_drive::is_verification_message(&message)
}

fn tell(listener: &dyn ScanListener, now: Progress) {
    let fraction = now.total.map_or(-1.0, |total| share(now.items, total));
    listener.progress(now.text(), fraction);
}

/// More than anyone looks through on a phone.
const MOST_SETS: usize = 200;

#[derive(uniffi::Object)]
pub struct Sift {
    engine: Engine,
    runtime: tokio::runtime::Runtime,
}

impl Sift {
    fn run<T: Send>(&self, work: impl Future<Output = sift_drive::Result<T>> + Send) -> Result<T> {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("sift-work".into())
                .stack_size(STACK)
                .spawn_scoped(scope, || self.runtime.block_on(work))
                .ok()
                .and_then(|thread| thread.join().ok())
        })
        .ok_or_else(|| SiftError::Failed {
            detail: "Something went wrong. Try again.".into(),
        })?
        .map_err(Into::into)
    }
}

#[uniffi::export]
impl Sift {
    /// `data_dir` is private to the app and left out of backups.
    #[uniffi::constructor]
    pub fn new(data_dir: String, secrets: Box<dyn SecretStore>) -> Result<Arc<Self>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("sift")
            .thread_stack_size(STACK)
            .enable_all()
            .build()
            .map_err(|_| SiftError::Failed {
                detail: "Sift could not start.".into(),
            })?;
        Ok(Arc::new(Self {
            engine: Engine::new(sift_drive::config(), data_dir, Arc::new(Secrets(secrets))),
            runtime,
        }))
    }

    pub fn status(&self) -> Result<Status> {
        Ok(match self.engine.status()? {
            sift_drive::Status::SignedOut => Status::SignedOut,
            sift_drive::Status::Locked => Status::Locked,
            sift_drive::Status::Open => Status::Open,
        })
    }

    pub fn sign_in(&self, username: String, password: String, answer: String) -> Result<SignIn> {
        let (password, answer) = (Zeroizing::new(password), Zeroizing::new(answer));
        let next = self.run(self.engine.sign_in(&username, &password, &answer))?;
        Ok(match next {
            sift_drive::SignIn::Done => SignIn::Done,
            sift_drive::SignIn::Code => SignIn::Code,
            sift_drive::SignIn::MailboxPassword => SignIn::MailboxPassword,
            sift_drive::SignIn::Verification { url } => SignIn::Verification { url },
        })
    }

    pub fn cancel_sign_in(&self) {
        self.engine.cancel_sign_in();
    }

    /// Reads the protected secrets. The app asks for presence before.
    pub fn unlock(&self) -> Result<()> {
        self.run(async { self.engine.unlock() })
    }

    pub fn lock(&self) {
        self.engine.lock();
    }

    pub fn lock_and_wipe(&self) -> Result<()> {
        Ok(self.engine.lock_and_wipe()?)
    }

    pub fn sign_out(&self) -> Result<()> {
        self.run(self.engine.sign_out())
    }

    /// Read what changed, or everything the first time or `from_start`.
    pub fn scan(&self, from_start: bool, listener: Box<dyn ScanListener>) -> Result<()> {
        self.run(self.engine.scan(from_start, |now| tell(&*listener, now)))
    }

    /// Read what finding duplicates needs. A stop keeps most of it.
    pub fn compare(&self, listener: Box<dyn ScanListener>) -> Result<()> {
        self.run(self.engine.compare(|now| tell(&*listener, now)))
    }

    /// `None` before the first scan.
    pub fn duplicates(&self) -> Result<Option<Duplicates>> {
        let Some(index) = self.engine.index()? else {
            return Ok(None);
        };
        let page = index.duplicates_page(MOST_SETS);
        Ok(Some(Duplicates {
            summary: page.summary(),
            unread: page.unread > 0,
            sets: page
                .sets
                .into_iter()
                .map(|set| DuplicateSet {
                    keep: set.keep.into(),
                    extra: human_bytes(set.extra),
                    copies: set
                        .copies
                        .into_iter()
                        .map(|copy| DuplicateCopy {
                            id: copy.id.to_string(),
                            name: copy.name,
                            place: copy.place,
                        })
                        .collect(),
                })
                .collect(),
        }))
    }

    pub fn stop_scan(&self) {
        self.engine.stop_scan();
    }

    /// `None` before the first scan.
    pub fn overview(&self) -> Result<Option<Overview>> {
        Ok(self.engine.index()?.map(|index| index.overview().into()))
    }

    /// The folder `folder`, or the whole Drive, as a treemap. Quick enough for
    /// the main thread.
    pub fn map(&self, folder: Option<String>, width: f32, height: f32) -> Vec<MapTile> {
        let Ok(Some(index)) = self.engine.index() else {
            return Vec::new();
        };
        index
            .map(folder.as_deref(), width, height)
            .into_iter()
            .map(|tile| MapTile {
                folder: tile.id.filter(|_| tile.folder).map(|id| id.to_string()),
                size: human_bytes(tile.bytes),
                name: tile.name,
                x: tile.rect.x,
                y: tile.rect.y,
                width: tile.rect.width,
                height: tile.rect.height,
            })
            .collect()
    }

    /// The way from its root to `folder`, both included. Empty when the folder
    /// is gone.
    pub fn trail(&self, folder: String) -> Vec<Crumb> {
        let Ok(Some(index)) = self.engine.index() else {
            return Vec::new();
        };
        index
            .trail(&folder)
            .into_iter()
            .map(|(id, name)| Crumb {
                id: id.to_string(),
                name,
            })
            .collect()
    }

    /// What is worth cleaning up, best first. `now` is in seconds.
    pub fn chunks(&self, now: i64) -> Vec<BigChunk> {
        let Ok(Some(index)) = self.engine.index() else {
            return Vec::new();
        };
        index
            .chunks(now)
            .into_iter()
            .map(|chunk| BigChunk {
                id: chunk.id.to_string(),
                name: chunk.name,
                size: human_bytes(chunk.bytes),
                why: if chunk.place.is_empty() {
                    chunk.why
                } else {
                    format!("{}. {}", chunk.place, chunk.why)
                },
                folder: chunk.folder,
            })
            .collect()
    }
}

/// Lets rustls ask Android whether a certificate is trusted.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_narl_protonsift_SiftRuntime_initTls(
    mut env: jni::JNIEnv<'_>,
    _object: jni::objects::JObject<'_>,
    context: jni::objects::JObject<'_>,
) -> jni::sys::jboolean {
    rustls_platform_verifier::android::init_with_env(&mut env, context)
        .is_ok()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_stay_between_nothing_and_everything() {
        assert_eq!(share(1, 0), 0.0);
        assert_eq!(share(5, 4), 1.0);
        assert_eq!(share(1, 4), 0.25);
    }
}
