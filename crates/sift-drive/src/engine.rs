//! The one object an app holds.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use proton_auth_rs::{SecretStore, StoredPassphrases, StoredSession};
use proton_drive_rs::ProtonDriveClient;
use proton_sdk::account::KeyPassphrases;
use proton_sdk::config::ProtonClientConfiguration;
use proton_sdk::login::Step;
use proton_sdk::session::ProtonApiSession;
use sift_core::{Action, Index, Versions};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::act;
use crate::scan::{self, Progress, Stage};
use crate::sign_in::{self, Outcome, SignIn, decode, encode};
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

/// What exists only while the app is unlocked.
struct Open {
    drive: ProtonDriveClient,
    key: Key,
    account: String,
    index: Mutex<Option<Arc<Index>>>,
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
            Ok(Outcome::Waiting(step, next)) => {
                *guard(&self.pending) = Some(step);
                Ok(next)
            }
            Ok(Outcome::Verification(url)) => Ok(SignIn::Verification { url }),
            Ok(Outcome::Finished(unlocked)) => {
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
        *guard(&self.open) = Some(Arc::new(Open {
            drive: ProtonDriveClient::with_key_passphrases(&session, passphrases),
            key,
            account,
            index: Mutex::new(index.map(Arc::new)),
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
            guard(&open.index).take();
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

    /// The index as it is now, or `None` before the first scan.
    pub fn index(&self) -> Result<Option<Arc<Index>>> {
        Ok(guard(&self.opened()?.index).clone())
    }

    /// Bring the index up to date: only what changed, or the whole Drive the
    /// first time and when `from_start` asks for it.
    pub async fn scan(
        &self,
        from_start: bool,
        report: impl Fn(Progress) + Send + Sync,
    ) -> Result<()> {
        self.one_at_a_time(&report, true, async |open| {
            let known = guard(&open.index).clone().filter(|_| !from_start);
            let updated = match known {
                Some(index) => scan::update(&open.drive, Index::clone(&index), &report).await?,
                None => None,
            };
            match updated {
                Some(index) => Ok((index, ())),
                None => Ok((scan::full(&open.drive, &report).await?, ())),
            }
        })
        .await?
        .1
    }

    /// Read what [`Index::duplicates`] needs. Can take long the first time. A
    /// stop keeps most of what was read.
    pub async fn compare(&self, report: impl Fn(Progress) + Send + Sync) -> Result<()> {
        self.one_at_a_time(&report, true, async |open| {
            let index = guard(&open.index).clone().ok_or(Error::Stopped)?;
            let mut index = Index::clone(&index);
            let keep = |index: &Index| {
                let writable = guard(&open.writable);
                if !*writable {
                    return;
                }
                if snapshot::save(&self.snapshot, index, &open.key, &open.account).is_err() {
                    tracing::warn!("the index could not be saved in between");
                }
                *guard(&open.index) = Some(Arc::new(index.clone()));
            };
            scan::compare(&open.drive, &mut index, &report, keep).await?;
            Ok((index, ()))
        })
        .await?
        .1
    }

    /// Change the Drive. What is no longer as the index says is left alone.
    /// Only a lock stops it, because half of a change helps nobody.
    pub async fn act(
        &self,
        action: &Action,
        report: impl Fn(Progress) + Send + Sync,
    ) -> Result<sift_core::Outcome> {
        let (outcome, saved) = self
            .one_at_a_time(&report, false, async |open| {
                let seen = guard(&open.index).clone().ok_or(Error::Stopped)?;
                act::act(&open.drive, &seen, action, &report).await
            })
            .await?;
        if saved.is_err() {
            // The change was made, and that is what counts here.
            tracing::warn!("the index could not be saved after a change");
        }
        Ok(outcome)
    }

    /// Ask Proton for the older versions of a file.
    pub async fn versions(&self, file: &str) -> Result<Versions> {
        let open = self.opened()?;
        tokio::select! {
            () = open.closing.cancelled() => Err(Error::Stopped),
            found = act::versions(&open.drive, file) => found,
        }
    }

    /// Run `work` and save the index it makes. Returns what else it made, and
    /// whether the index was saved.
    async fn one_at_a_time<T>(
        &self,
        report: scan::Report<'_>,
        can_stop: bool,
        work: impl AsyncFnOnce(Arc<Open>) -> Result<(Index, T)>,
    ) -> Result<(T, Result<()>)> {
        let open = self.opened()?;
        let stop = open.closing.child_token();
        let _turn = tokio::select! {
            () = stop.cancelled() => return Err(Error::Stopped),
            turn = self.scanning.lock() => turn,
        };
        if can_stop {
            *guard(&open.scan) = stop.clone();
        }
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
        let path = self.snapshot.clone();
        let saved = tokio::task::spawn_blocking(move || {
            let writable = guard(&open.writable);
            if !*writable {
                return Err(Error::Stopped);
            }
            *guard(&open.index) = Some(index.clone());
            snapshot::save(&path, &index, &open.key, &open.account).map_err(Error::Storage)
        })
        .await
        .unwrap_or(Err(Error::Stopped));
        Ok((made, saved))
    }

    /// Stop a running scan. The index from before stays.
    pub fn stop_scan(&self) {
        if let Ok(open) = self.opened() {
            guard(&open.scan).cancel();
        }
    }
}
