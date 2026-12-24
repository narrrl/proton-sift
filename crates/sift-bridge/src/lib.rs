//! The interface the Android and iOS apps use.
//!
//! Calls that reach the network or the key store block, so the apps make them
//! off their main thread. What is only read from memory returns at once.

use std::sync::Arc;

use sift_core::{Id, Offer, Platform, RootKind, human_bytes};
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
    /// `None` for the many small ones shown as one.
    pub id: Option<String>,
    /// A folder can be entered.
    pub folder: bool,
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
    pub offer: ChunkOffer,
}

/// What can be done about a chunk right from the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ChunkOffer {
    Trash,
    Versions,
    OpenTrash,
    Look,
}

#[derive(Clone, uniffi::Record)]
pub struct DuplicateCopy {
    pub id: String,
    pub name: String,
    /// The folders it is in.
    pub place: String,
    /// Whether it is ticked for the trash without being asked. Never all of
    /// a set.
    pub suggested: bool,
}

/// Files or folders with the same content. The first copy is the one to keep.
#[derive(Clone, uniffi::Record)]
pub struct DuplicateSet {
    /// The name, and for a folder what is in it.
    pub title: String,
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

/// A change to the Drive.
#[derive(Clone, uniffi::Enum)]
pub enum Action {
    Trash {
        ids: Vec<String>,
    },
    /// One copy of each set stays, whatever is asked.
    TrashCopies {
        ids: Vec<String>,
    },
    Restore {
        ids: Vec<String>,
    },
    Delete {
        ids: Vec<String>,
    },
    DeleteVersions {
        file: String,
        versions: Vec<String>,
        bytes: u64,
    },
    RemoveComputer {
        id: String,
    },
    Rename {
        id: String,
        name: String,
    },
    CreateFolder {
        parent: String,
        name: String,
    },
    Move {
        id: String,
        to: String,
    },
}

fn ids(ids: Vec<String>) -> Vec<Id> {
    ids.into_iter().map(Id::from).collect()
}

impl From<Action> for sift_core::Action {
    fn from(action: Action) -> Self {
        match action {
            Action::Trash { ids: all } => Self::Trash(ids(all)),
            Action::TrashCopies { ids: all } => Self::TrashCopies(ids(all)),
            Action::Restore { ids: all } => Self::Restore(ids(all)),
            Action::Delete { ids: all } => Self::Delete(ids(all)),
            Action::DeleteVersions {
                file,
                versions,
                bytes,
            } => Self::DeleteVersions {
                file: file.into(),
                versions,
                bytes,
            },
            Action::RemoveComputer { id } => Self::RemoveComputer(id.into()),
            Action::Rename { id, name } => Self::Rename {
                id: id.into(),
                name,
            },
            Action::CreateFolder { parent, name } => Self::CreateFolder {
                parent: parent.into(),
                name,
            },
            Action::Move { id, to } => Self::Move {
                id: id.into(),
                to: to.into(),
            },
        }
    }
}

/// The question before an action.
#[derive(Clone, uniffi::Record)]
pub struct Question {
    pub title: String,
    pub text: String,
    pub confirm: String,
    /// Nothing brings it back.
    pub permanent: bool,
}

/// The actions people started. A text is empty when there is nothing to say.
#[derive(Clone, uniffi::Record)]
pub struct Queue {
    /// What is not done yet.
    pub waiting: String,
    /// What was done, until [`Sift::dismiss`].
    pub said: String,
    pub can_undo: bool,
    /// Why something was not done.
    pub problem: String,
    /// What waits needs another try: [`Sift::work`] or [`Sift::forget_waiting`].
    pub paused: bool,
}

/// One file or folder and what can be done with it.
#[derive(Clone, uniffi::Record)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub folder: bool,
    pub computer: bool,
    pub can_trash: bool,
    pub can_change: bool,
    pub can_hold: bool,
    /// Several things in this folder, or next to this file, can go to the
    /// trash together.
    pub can_pick: bool,
}

#[derive(Clone, uniffi::Record)]
pub struct TrashedItem {
    pub id: String,
    pub name: String,
    pub size: String,
    /// Seconds since the epoch, or 0 when Proton did not say.
    pub since: i64,
}

#[derive(Clone, uniffi::Record)]
pub struct TrashPage {
    pub items: Vec<TrashedItem>,
    pub summary: String,
    /// Everything in the trash, also what is not listed.
    pub all: Vec<String>,
}

#[derive(Clone, uniffi::Record)]
pub struct EmptyFolders {
    pub ids: Vec<String>,
    /// Where the first ones are.
    pub examples: Vec<String>,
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

    /// What to ask before an action. `None` when it can simply be done.
    pub fn question(&self, action: Action) -> Option<Question> {
        let index = self.engine.index().ok().flatten()?;
        let asked = index.question(&action.into())?;
        Some(Question {
            title: asked.title,
            text: asked.text,
            confirm: asked.confirm.into(),
            permanent: asked.permanent,
        })
    }

    /// Put an action behind those that wait. Quick, and without network. The
    /// app shows at once what goes to the trash as gone from its place.
    pub fn add(&self, action: Action) -> Result<()> {
        Ok(self.engine.add(action.into())?)
    }

    /// Bring back what the last actions moved to the trash.
    pub fn undo(&self) -> Result<()> {
        Ok(self.engine.undo()?)
    }

    /// Do the next step of what waits. `true` when there is more to do. What
    /// is no longer as people saw it is left alone.
    pub fn work(&self) -> Result<bool> {
        self.run(self.engine.work(|_| {}))
    }

    pub fn queue(&self) -> Queue {
        let queue = self.engine.queue();
        Queue {
            said: queue.said().unwrap_or_default(),
            can_undo: !queue.undo().is_empty(),
            waiting: queue.waiting.unwrap_or_default(),
            problem: queue.problem.unwrap_or_default(),
            paused: queue.paused,
        }
    }

    /// Take away what was said about the last actions.
    pub fn dismiss(&self) {
        self.engine.dismiss();
    }

    /// Forget the actions that wait.
    pub fn forget_waiting(&self) {
        self.engine.forget_waiting();
    }

    /// The action that deletes the older versions of a file, for
    /// [`Sift::question`] and [`Sift::add`]. `None` when it has none.
    pub fn find_versions(&self, file: String) -> Result<Option<Action>> {
        let found = self.run(self.engine.versions(&file))?;
        Ok((!found.ids.is_empty()).then_some(Action::DeleteVersions {
            file,
            versions: found.ids,
            bytes: found.bytes,
        }))
    }

    pub fn item(&self, id: String) -> Option<Item> {
        let index = self.engine.index().ok().flatten()?;
        let item = index.item(&id)?;
        Some(Item {
            folder: index.get(&id).is_some_and(|entry| entry.is_folder()),
            id,
            name: item.name,
            detail: item.detail,
            computer: item.computer,
            can_trash: item.can_trash,
            can_change: item.can_change,
            can_hold: item.can_hold,
            can_pick: item.can_pick,
        })
    }

    /// What was picked to go together, in words.
    pub fn picked(&self, picked: Vec<String>) -> String {
        let index = self.engine.index().ok().flatten();
        index.map_or_else(String::new, |index| index.picked(&ids(picked)))
    }

    pub fn can_move(&self, id: String, to: String) -> bool {
        let index = self.engine.index().ok().flatten();
        index.is_some_and(|index| index.can_move(&id, &to))
    }

    /// `None` before the first scan.
    pub fn trash(&self) -> Result<Option<TrashPage>> {
        Ok(self.engine.index()?.map(|index| {
            let page = index.trash_page(MOST_SETS);
            TrashPage {
                summary: page.summary(),
                all: index.all_trash().iter().map(ToString::to_string).collect(),
                items: page
                    .items
                    .into_iter()
                    .map(|item| TrashedItem {
                        id: item.id.to_string(),
                        name: item.name,
                        size: human_bytes(item.bytes),
                        since: item.since.unwrap_or(0),
                    })
                    .collect(),
            }
        }))
    }

    pub fn empty_folders(&self) -> EmptyFolders {
        let index = self.engine.index().ok().flatten().unwrap_or_default();
        let found = index.empty_folders();
        EmptyFolders {
            examples: found
                .iter()
                .take(8)
                .map(|id| format!("{} › {}", index.place(id), index.name_of(id)))
                .collect(),
            ids: found.iter().map(ToString::to_string).collect(),
        }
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
                    title: set.title(),
                    keep: set.keep.into(),
                    extra: human_bytes(set.extra),
                    copies: set
                        .copies
                        .into_iter()
                        .map(|copy| DuplicateCopy {
                            id: copy.id.to_string(),
                            name: copy.name,
                            place: copy.place,
                            suggested: copy.suggested,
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
                folder: tile.folder,
                id: tile.id.map(|id| id.to_string()),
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

    /// The folder to show when `way`, the ids of an earlier [`Sift::trail`],
    /// may have changed. The next one up when the open one went to the trash.
    pub fn nearest(&self, way: Vec<String>) -> Option<String> {
        let index = self.engine.index().ok().flatten()?;
        index.nearest(&ids(way)).map(|id| id.to_string())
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
                offer: match chunk.reason.offer() {
                    Offer::Trash => ChunkOffer::Trash,
                    Offer::Versions => ChunkOffer::Versions,
                    Offer::OpenTrash => ChunkOffer::OpenTrash,
                    Offer::Look => ChunkOffer::Look,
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
