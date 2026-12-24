//! The one object an app holds.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use proton_auth_rs::{SecretStore, StoredPassphrases, StoredSession};
use proton_drive_rs::ProtonDriveClient;
use proton_sdk::account::KeyPassphrases;
use proton_sdk::config::ProtonClientConfiguration;
use proton_sdk::login::Step;
use proton_sdk::session::ProtonApiSession;
use sift_core::{Action, Id, Index, Outcome, Versions};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::act::{self, Request};
use crate::scan::{self, Cursors, Progress, Stage};
use crate::sign_in::{self, SignIn, decode, encode};
use crate::snapshot::{self, Key};
use crate::{Error, Result, Secret};

const SNAPSHOT: &str = "index.sift";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    SignedOut,
    /// Signed in, but neither the keys nor the index are in memory.
    Locked,
    Open,
}

/// The session outlives a lock, so that tokens renewed at that moment are not
/// lost. It cannot decrypt anything.
struct Live {
    session: ProtonApiSession,
    /// Whether renewed tokens are still to be stored.
    keep: Arc<Mutex<bool>>,
}

/// The index and the actions on it that wait.
#[derive(Default)]
struct Held {
    /// What Proton says.
    index: Option<Arc<Index>>,
    /// The same, with what waits as if it was done.
    view: Option<Arc<Index>>,
    /// In order. The first `taken` are being done.
    waiting: VecDeque<Arc<Request>>,
    taken: usize,
    /// Up to where the actions read what changed, past the index's cursors.
    ahead: Option<Cursors>,
    /// Something was done since the last full look at what changed.
    stale: bool,
    last: Option<(Action, Outcome)>,
    problem: Option<String>,
    /// What waits needs another try, for example with a connection.
    paused: bool,
}

impl Held {
    fn wants_a_turn(&self) -> bool {
        !self.waiting.is_empty() && !self.paused
    }

    fn show(&mut self) {
        let Some(index) = &self.index else {
            self.view = None;
            return;
        };
        let mut view = index.clone();
        for request in &self.waiting {
            if shows(&request.action) {
                Arc::make_mut(&mut view).expect(&request.action, scan::now());
            }
        }
        self.view = Some(view);
    }

    fn set(&mut self, index: Arc<Index>) {
        self.index = Some(index);
        self.show();
    }

    fn said(&mut self, action: &Action, outcome: Outcome) {
        match &mut self.last {
            // Until people close it, one message counts all that was trashed,
            // so that one undo brings all of it back.
            Some((last, so_far)) if last.can_undo() && action.can_undo() => so_far.add(outcome),
            last => *last = Some((action.clone(), outcome)),
        }
    }
}

/// Whether an action changes the view before it is done.
fn shows(action: &Action) -> bool {
    matches!(
        action,
        Action::Trash(_) | Action::TrashCopies(_) | Action::Restore(_) | Action::Delete(_)
    )
}

/// The actions people started: what waits and what was done.
#[derive(Clone, Default)]
pub struct Queue {
    /// What is not done yet, in words.
    pub waiting: Option<String>,
    /// What was done, until [`Engine::dismiss`].
    pub last: Option<(Action, Outcome)>,
    /// Why something was not done.
    pub problem: Option<String>,
    /// What waits needs another call of [`Engine::work`].
    pub paused: bool,
}

impl Queue {
    /// What was done, in words.
    pub fn said(&self) -> Option<String> {
        self.last
            .as_ref()
            .map(|(action, outcome)| action.said(outcome))
    }

    /// What an undo restores.
    pub fn undo(&self) -> &[Id] {
        match &self.last {
            Some((action, outcome)) if action.can_undo() => &outcome.done,
            _ => &[],
        }
    }
}

/// What exists only while the app is unlocked.
struct Open {
    drive: ProtonDriveClient,
    key: Key,
    account: String,
    held: Mutex<Held>,
    /// Something was added to what waits.
    added: Notify,
    closing: CancellationToken,
    scan: Mutex<CancellationToken>,
    /// Whether the snapshot may be written. Held while writing, so that once
    /// it is false no late save brings a deleted file back.
    writable: Mutex<bool>,
}

pub struct Engine {
    config: ProtonClientConfiguration,
    snapshot: PathBuf,
    secrets: Arc<dyn SecretStore>,
    pending: Mutex<Option<Step>>,
    live: Mutex<Option<Live>>,
    open: Mutex<Option<Arc<Open>>>,
    scanning: tokio::sync::Mutex<()>,
}

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Engine {
    /// `data_dir` is the app's private directory. Nothing is read yet.
    pub fn new(
        config: ProtonClientConfiguration,
        data_dir: impl Into<PathBuf>,
        secrets: Arc<dyn SecretStore>,
    ) -> Self {
        Self {
            config,
            snapshot: data_dir.into().join(SNAPSHOT),
            secrets,
            pending: Mutex::default(),
            live: Mutex::default(),
            open: Mutex::default(),
            scanning: tokio::sync::Mutex::default(),
        }
    }

    fn secret(&self, secret: Secret) -> Result<Option<Zeroizing<String>>> {
        Ok(self.secrets.get(secret.name())?.map(Zeroizing::new))
    }

    pub fn status(&self) -> Result<Status> {
        if guard(&self.open).is_some() {
            return Ok(Status::Open);
        }
        let signed_in = guard(&self.live).is_some() || self.secret(Secret::Session)?.is_some();
        Ok(if signed_in {
            Status::Locked
        } else {
            Status::SignedOut
        })
    }

    /// Take a step of the sign-in. The first carries the name and password;
    /// `answer` is what the previous step asked for.
    pub async fn sign_in(&self, username: &str, password: &str, answer: &str) -> Result<SignIn> {
        if self.status()? != Status::SignedOut {
            return Err(Error::Proton("Sign out first.".into()));
        }
        let pending = guard(&self.pending).take();
        let config = self.config.clone();
        match sign_in::step(config, pending, username, password, answer).await {
            Ok(sign_in::Outcome::Waiting(step, next)) => {
                *guard(&self.pending) = Some(step);
                Ok(next)
            }
            Ok(sign_in::Outcome::Verification(url)) => Ok(SignIn::Verification { url }),
            Ok(sign_in::Outcome::Finished(unlocked)) => {
                let params = unlocked.resume_parameters().await;
                let passphrases = encode(&StoredPassphrases::from(&unlocked.key_passphrases))?;
                // The session last: with it stored, the app counts as signed in.
                self.secrets.set(Secret::Passphrases.name(), &passphrases)?;
                self.secrets.set(
                    Secret::Session.name(),
                    &encode(&StoredSession::from(params))?,
                )?;
                self.attach(unlocked.session);
                self.open_with(unlocked.key_passphrases)?;
                Ok(SignIn::Done)
            }
            Err(failed) => {
                *guard(&self.pending) = failed.again.map(|step| *step);
                Err(failed.error)
            }
        }
    }

    /// Forget a sign-in that is not finished.
    pub fn cancel_sign_in(&self) {
        guard(&self.pending).take();
    }

    fn attach(&self, session: ProtonApiSession) {
        let keep = Arc::new(Mutex::new(true));
        let (secrets, still, template) = (self.secrets.clone(), keep.clone(), session.clone());
        session.http().set_on_tokens_refreshed(move |tokens| {
            let still = guard(&still);
            if *still
                && let Ok(value) = encode(&StoredSession::from(
                    template.resume_parameters_with(tokens),
                ))
                && secrets.set(Secret::Session.name(), &value).is_err()
            {
                tracing::warn!("renewed session could not be stored");
            }
        });
        *guard(&self.live) = Some(Live { session, keep });
    }

    /// Fetch the keys from the key store and open the saved index. This is
    /// where the platform asks for a fingerprint or passcode. No network.
    pub fn unlock(&self) -> Result<()> {
        if guard(&self.open).is_some() {
            return Ok(());
        }
        if guard(&self.live).is_none() {
            let saved = self.secret(Secret::Session)?.ok_or(Error::SignedOut)?;
            let params = decode::<StoredSession>(&saved)?.resume_parameters();
            let session = ProtonApiSession::resume(self.config.clone(), params)?;
            self.attach(session);
        }
        // Gone after the device's lock screen was removed, for example.
        let passphrases = self
            .secret(Secret::Passphrases)?
            .ok_or(Error::SessionEnded)?;
        self.open_with((&decode::<StoredPassphrases>(&passphrases)?).into())
    }

    fn open_with(&self, passphrases: KeyPassphrases) -> Result<()> {
        let session = guard(&self.live)
            .as_ref()
            .map(|live| live.session.clone())
            .ok_or(Error::SignedOut)?;
        let account = session.user_id().as_str().to_owned();
        let key = self.snapshot_key()?;
        let index = snapshot::load(&self.snapshot, &key, &account).map_err(Error::Storage)?;
        if index.is_none() {
            snapshot::delete(&self.snapshot).map_err(Error::Storage)?;
        }
        let index = index.map(Arc::new);
        *guard(&self.open) = Some(Arc::new(Open {
            drive: ProtonDriveClient::with_key_passphrases(&session, passphrases),
            key,
            account,
            held: Mutex::new(Held {
                view: index.clone(),
                index,
                ..Held::default()
            }),
            added: Notify::new(),
            closing: CancellationToken::new(),
            scan: Mutex::default(),
            writable: Mutex::new(true),
        }));
        Ok(())
    }

    /// The saved key, or a new one when there is none. A key that does not
    /// parse opens nothing, so it is replaced as well.
    fn snapshot_key(&self) -> Result<Key> {
        let saved = self.secret(Secret::SnapshotKey)?;
        let mut key = Key::default();
        if let Some(saved) = saved
            && hex::decode_to_slice(saved.as_bytes(), key.as_mut()).is_ok()
        {
            return Ok(key);
        }
        let key = snapshot::new_key().map_err(Error::Storage)?;
        let text = Zeroizing::new(hex::encode(key.as_ref()));
        self.secrets.set(Secret::SnapshotKey.name(), &text)?;
        Ok(key)
    }

    /// Drop the keys and the index from memory. The snapshot stays, encrypted.
    pub fn lock(&self) {
        if let Some(open) = guard(&self.open).take() {
            open.closing.cancel();
            *guard(&open.writable) = false;
            *guard(&open.held) = Held::default();
        }
    }

    /// Lock, and destroy the saved index and its key. The next unlock scans
    /// from the start.
    pub fn lock_and_wipe(&self) -> Result<()> {
        self.lock();
        // The key first: without it the file is noise, whatever happens next.
        let key = self.secrets.delete(Secret::SnapshotKey.name());
        snapshot::delete(&self.snapshot).map_err(Error::Storage)?;
        Ok(key?)
    }

    /// Remove every trace of the account from this device, then end the
    /// session at Proton if it can be reached.
    pub async fn sign_out(&self) -> Result<()> {
        self.cancel_sign_in();
        self.lock();
        let live = guard(&self.live).take();
        if let Some(live) = &live {
            // From here on, no renewed token is stored.
            *guard(&live.keep) = false;
        }
        let mut failed = None;
        for secret in Secret::ALL {
            if let Err(error) = self.secrets.delete(secret.name()) {
                failed.get_or_insert(error);
            }
        }
        let files = snapshot::delete(&self.snapshot);
        if let Some(live) = live {
            let _ = tokio::time::timeout(Duration::from_secs(8), live.session.end()).await;
        }
        files.map_err(Error::Storage)?;
        failed.map_or(Ok(()), |error| Err(error.into()))
    }

    fn opened(&self) -> Result<Arc<Open>> {
        guard(&self.open).clone().ok_or(Error::Locked)
    }

    /// The index as people should see it, or `None` before the first scan.
    /// What waits to go to the trash is there already.
    pub fn index(&self) -> Result<Option<Arc<Index>>> {
        Ok(guard(&self.opened()?.held).view.clone())
    }

    /// Bring the index up to date: only what changed, or the whole Drive the
    /// first time and when `from_start` asks for it.
    pub async fn scan(
        &self,
        from_start: bool,
        report: impl Fn(Progress) + Send + Sync,
    ) -> Result<()> {
        self.one_at_a_time(&report, true, async |open| {
            let known = guard(&open.held).index.clone().filter(|_| !from_start);
            Ok((refreshed(&open.drive, known, &report).await?, ()))
        })
        .await?
        .1
    }

    /// Read what [`Index::duplicates`] needs. Can take long the first time. A
    /// stop keeps most of what was read. Lets waiting actions go first.
    pub async fn compare(&self, report: impl Fn(Progress) + Send + Sync) -> Result<()> {
        loop {
            let (finished, saved) = self
                .one_at_a_time(&report, false, async |open| {
                    let index = guard(&open.held).index.clone().ok_or(Error::Stopped)?;
                    let mut index = Index::clone(&index);
                    let keep = |index: &Index| {
                        let writable = guard(&open.writable);
                        if !*writable {
                            return;
                        }
                        if snapshot::save(&self.snapshot, index, &open.key, &open.account).is_err()
                        {
                            tracing::warn!("the index could not be saved in between");
                        }
                        guard(&open.held).set(Arc::new(index.clone()));
                    };
                    let wanted = || guard(&open.held).wants_a_turn();
                    let finished =
                        scan::compare(&open.drive, &mut index, &report, keep, wanted).await?;
                    Ok((index, finished))
                })
                .await?;
            saved?;
            if finished {
                return Ok(());
            }
            self.settled(&report).await?;
        }
    }

    /// Wait until no action wants a turn.
    async fn settled(&self, report: scan::Report<'_>) -> Result<()> {
        let open = self.opened()?;
        let stop = guard(&open.scan).clone();
        report(Progress {
            stage: Stage::Acting,
            items: 0,
            total: None,
        });
        loop {
            if !guard(&open.held).wants_a_turn() {
                return Ok(());
            }
            tokio::select! {
                () = stop.cancelled() => return Err(Error::Stopped),
                () = tokio::time::sleep(Duration::from_millis(200)) => {}
            }
        }
    }

    /// Put an action behind those that wait. Quick, and without network:
    /// [`Self::work`] does it.
    pub fn add(&self, action: Action) -> Result<()> {
        let open = self.opened()?;
        let mut held = guard(&open.held);
        let view = held.view.clone().ok_or(Error::Stopped)?;
        // Not what a second click asks for again.
        let fresh =
            |ids: Vec<Id>| -> Vec<Id> { ids.into_iter().filter(|id| !view.in_trash(id)).collect() };
        let action = match action {
            Action::Trash(ids) => Action::Trash(fresh(ids)),
            Action::TrashCopies(ids) => Action::TrashCopies(fresh(ids)),
            other => other,
        };
        if action.ids().is_empty() {
            return Ok(());
        }
        if !action.can_undo() {
            held.last = None;
        }
        held.problem = None;
        held.paused = false;
        let seen = view.seen(action.ids());
        drop(view);
        if shows(&action)
            && let Some(view) = &mut held.view
        {
            Arc::make_mut(view).expect(&action, scan::now());
        }
        held.waiting.push_back(Arc::new(Request {
            action,
            seen,
            sent: AtomicBool::new(false),
        }));
        open.added.notify_one();
        Ok(())
    }

    /// Bring back what the last actions moved to the trash.
    pub fn undo(&self) -> Result<()> {
        self.add(Action::Restore(self.queue().undo().to_vec()))
    }

    /// What waits and what was done.
    pub fn queue(&self) -> Queue {
        let Ok(open) = self.opened() else {
            return Queue::default();
        };
        let held = guard(&open.held);
        Queue {
            waiting: Action::doing(held.waiting.iter().map(|request| &request.action)),
            last: held.last.clone(),
            problem: held.problem.clone(),
            paused: held.paused,
        }
    }

    /// Take away what was said about the last actions.
    pub fn dismiss(&self) {
        if let Ok(open) = self.opened() {
            let mut held = guard(&open.held);
            held.last = None;
            if !held.paused {
                held.problem = None;
            }
        }
    }

    /// Forget the actions that wait. What is under way is still done.
    pub fn forget_waiting(&self) {
        if let Ok(open) = self.opened() {
            let mut held = guard(&open.held);
            let taken = held.taken;
            held.waiting.truncate(taken);
            held.problem = None;
            held.paused = false;
            held.show();
        }
    }

    /// Do the next step of what waits. `true` when there is more to do, so an
    /// app calls this until it says `false`, and shows the index and the
    /// [`Queue`] after each step. The last step looks at what else changed and
    /// saves the index; it ends early when something new was added.
    ///
    /// Neither losing the connection nor a lock leaves anything half known:
    /// the saved index still has the old place in the change feed.
    pub async fn work(&self, report: impl Fn(Progress) + Send + Sync) -> Result<bool> {
        let open = self.opened()?;
        let _turn = tokio::select! {
            () = open.closing.cancelled() => return Err(Error::Stopped),
            turn = self.scanning.lock() => turn,
        };
        let work = async {
            let batch = take(&open);
            if batch.is_empty() {
                self.look_again(&open, &report).await
            } else {
                do_batch(&open, &batch, &report).await
            }
        };
        tokio::select! {
            () = open.closing.cancelled() => Err(Error::Stopped),
            more = work => more,
        }
    }

    async fn look_again(&self, open: &Arc<Open>, report: scan::Report<'_>) -> Result<bool> {
        let known = {
            let held = guard(&open.held);
            if !held.stale {
                return Ok(false);
            }
            held.index.clone()
        };
        let added = async {
            loop {
                open.added.notified().await;
                // It can be about what was done since.
                if !guard(&open.held).waiting.is_empty() {
                    return;
                }
            }
        };
        let index = tokio::select! {
            () = added => return Ok(true),
            found = refreshed(&open.drive, known.clone(), report) => match found {
                Ok(index) => Some(Arc::new(index)),
                Err(_) => {
                    // The actions are done, and that is what counts here.
                    tracing::warn!("what changed could not be read after an action");
                    None
                }
            },
        };
        let fresh = index.is_some();
        if let Some(index) = index.or(known)
            && self.keep(open.clone(), index, fresh).await.is_err()
        {
            tracing::warn!("the index could not be saved after an action");
        }
        Ok(!guard(&open.held).waiting.is_empty())
    }

    /// Show and save an index. `fresh` when it was read up to its cursors.
    async fn keep(&self, open: Arc<Open>, index: Arc<Index>, fresh: bool) -> Result<()> {
        let path = self.snapshot.clone();
        tokio::task::spawn_blocking(move || {
            let writable = guard(&open.writable);
            if !*writable {
                return Err(Error::Stopped);
            }
            {
                let mut held = guard(&open.held);
                if fresh {
                    held.ahead = None;
                    held.stale = false;
                }
                held.set(index.clone());
            }
            snapshot::save(&path, &index, &open.key, &open.account).map_err(Error::Storage)
        })
        .await
        .unwrap_or(Err(Error::Stopped))
    }

    /// Ask Proton for the older versions of a file.
    pub async fn versions(&self, file: &str) -> Result<Versions> {
        let open = self.opened()?;
        tokio::select! {
            () = open.closing.cancelled() => Err(Error::Stopped),
            found = act::versions(&open.drive, file) => found,
        }
    }

    /// Run `work` and save the index it makes, which is `fresh` when it was
    /// read up to its cursors. Returns what else it made, and
    /// whether the index was saved.
    async fn one_at_a_time<T>(
        &self,
        report: scan::Report<'_>,
        fresh: bool,
        work: impl AsyncFnOnce(Arc<Open>) -> Result<(Index, T)>,
    ) -> Result<(T, Result<()>)> {
        let open = self.opened()?;
        let stop = open.closing.child_token();
        let _turn = tokio::select! {
            () = stop.cancelled() => return Err(Error::Stopped),
            turn = self.scanning.lock() => turn,
        };
        *guard(&open.scan) = stop.clone();
        let (index, made) = tokio::select! {
            () = stop.cancelled() => return Err(Error::Stopped),
            done = work(open.clone()) => done?,
        };
        let index = Arc::new(index);
        report(Progress {
            stage: Stage::Saving,
            items: index.len() as u64,
            total: None,
        });
        let saved = self.keep(open, index, fresh).await;
        Ok((made, saved))
    }

    /// Stop a running scan. The index from before stays.
    pub fn stop_scan(&self) {
        if let Ok(open) = self.opened() {
            guard(&open.scan).cancel();
        }
    }
}

/// The first of what waits, with what can go to Proton in the same request.
fn take(open: &Open) -> Vec<Arc<Request>> {
    let mut held = guard(&open.held);
    let mut batch: Vec<Arc<Request>> = Vec::new();
    if let Some(index) = &held.index {
        for request in &held.waiting {
            if !batch.iter().all(|first| first.goes_with(request, index)) {
                break;
            }
            batch.push(request.clone());
        }
    }
    held.taken = batch.len();
    if held.paused {
        held.paused = false;
        held.problem = None;
    }
    batch
}

async fn do_batch(open: &Open, batch: &[Arc<Request>], report: scan::Report<'_>) -> Result<bool> {
    let (index, ahead) = {
        let held = guard(&open.held);
        (
            held.index.clone().ok_or(Error::Stopped)?,
            held.ahead.clone(),
        )
    };
    let done = act::act(&open.drive, Index::clone(&index), ahead, batch, report).await;
    let mut held = guard(&open.held);
    held.taken = 0;
    let acted = match done {
        Ok(acted) => acted,
        Err(error) => {
            held.problem = Some(error.to_string());
            held.paused = true;
            return Err(error);
        }
    };
    held.waiting.drain(..batch.len());
    held.ahead = acted.ahead;
    held.stale = true;
    match acted.outcome {
        Ok(outcome) => held.said(&batch[0].action, outcome),
        Err(error) => held.problem = Some(error.to_string()),
    }
    held.set(Arc::new(acted.index));
    Ok(true)
}

/// `known` with what changed since, or the whole Drive read again.
async fn refreshed(
    drive: &ProtonDriveClient,
    known: Option<Arc<Index>>,
    report: scan::Report<'_>,
) -> Result<Index> {
    if let Some(index) = known
        && let Some(index) = scan::update(drive, Index::clone(&index), report).await?
    {
        return Ok(index);
    }
    scan::full(drive, report).await
}
