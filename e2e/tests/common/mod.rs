//! A server of its own for each test, and a second client that changes things.
#![allow(dead_code, reason = "no test file uses all of it")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use proton_drive_rs::ProtonDriveClient;
use proton_sdk::ids::NodeUid;
use psh_conformance::Instance;
use sift_core::{Action, Id, Index, Outcome};
use sift_drive::{Engine, MemoryStore, Result, SignIn};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

pub const PASSWORD: &str = "correct horse battery staple";
pub const MARKER: &str = "marker-name";

pub struct Setup {
    pub instance: Instance,
    pub other: ProtonDriveClient,
    pub root: NodeUid,
    pub dir: tempfile::TempDir,
    pub secrets: Arc<MemoryStore>,
}

impl Setup {
    pub async fn new() -> Self {
        let instance = Instance::start().await;
        instance.create_user("alice", PASSWORD).await;
        let other = instance.drive("alice", PASSWORD).await;
        let root = other.get_my_files_folder().await.unwrap().uid;
        Self {
            instance,
            other,
            root,
            dir: tempfile::tempdir().unwrap(),
            secrets: Arc::default(),
        }
    }

    pub fn engine(&self) -> Engine {
        Engine::new(
            self.instance.client_config(),
            self.dir.path(),
            self.secrets.clone(),
        )
    }

    /// An app that reaches the server through a relay.
    pub async fn relayed(&self) -> (Engine, Relay) {
        let relay = Relay::new(&self.instance.running.base_url()).await;
        let config = self.instance.client_config().with_base_url(&*relay.url);
        let engine = Engine::new(config, self.dir.path(), self.secrets.clone());
        let step = engine.sign_in("alice", PASSWORD, "").await.unwrap();
        assert_eq!(step, SignIn::Done);
        (engine, relay)
    }

    pub async fn signed_in(&self) -> Engine {
        let engine = self.engine();
        let step = engine.sign_in("alice", PASSWORD, "").await.unwrap();
        assert_eq!(step, SignIn::Done);
        engine
    }

    pub async fn folder(&self, parent: &NodeUid, name: &str) -> NodeUid {
        self.other.create_folder(parent, name, None).await.unwrap()
    }

    pub async fn file(&self, parent: &NodeUid, name: &str, size: usize) -> NodeUid {
        self.other
            .upload_file(parent, name, "text/plain", &vec![7; size])
            .await
            .unwrap()
    }
}

pub async fn scan(engine: &Engine) -> Arc<Index> {
    engine.scan(false, |_| {}).await.unwrap();
    engine.index().unwrap().unwrap()
}

/// Do all that waits, as the apps do.
pub async fn work(engine: &Engine) -> Result<()> {
    while engine.work(|_| {}).await? {}
    Ok(())
}

/// Do one action. What was done, or why it was not.
pub async fn try_act(engine: &Engine, action: Action) -> std::result::Result<Outcome, String> {
    engine.dismiss();
    engine.add(action).unwrap();
    work(engine).await.unwrap();
    let queue = engine.queue();
    assert!(queue.waiting.is_none());
    match (queue.last, queue.problem) {
        (_, Some(problem)) => Err(problem),
        (last, None) => Ok(last.unwrap().1),
    }
}

pub async fn act(engine: &Engine, action: Action) -> Outcome {
    try_act(engine, action).await.unwrap()
}

pub fn id(uid: &NodeUid) -> Id {
    uid.to_string().into()
}

/// Stands between the app and the server: counts the requests, and can lose
/// the connection.
pub struct Relay {
    pub url: String,
    pub requests: Arc<AtomicUsize>,
    pub mode: Arc<AtomicUsize>,
}

pub const ONLINE: usize = 0;
pub const OFFLINE: usize = 1;
/// Requests to the trash arrive. Their answers do not.
pub const TRASH_ANSWER_LOST: usize = 2;

impl Relay {
    pub async fn new(to: &str) -> Self {
        let to = to
            .strip_prefix("http://")
            .unwrap()
            .trim_end_matches('/')
            .to_owned();
        let (host, path) = to.split_once('/').unwrap_or((&to, ""));
        let host = host.to_owned();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/{path}", listener.local_addr().unwrap());
        let (requests, mode) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (counted, how) = (requests.clone(), mode.clone());
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let (host, counted, how) = (host.clone(), counted.clone(), how.clone());
                tokio::spawn(async move {
                    let server = TcpStream::connect(host).await.unwrap();
                    let _ = pass(client, server, &counted, &how).await;
                });
            }
        });
        Self {
            url,
            requests,
            mode,
        }
    }
}

async fn pass(
    mut client: TcpStream,
    mut server: TcpStream,
    counted: &AtomicUsize,
    mode: &AtomicUsize,
) -> std::io::Result<()> {
    const LINE: &[u8] = b" HTTP/1.1\r\n";
    let (mut asked, mut answered) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    let mut lose = false;
    loop {
        tokio::select! {
            n = client.read(&mut asked) => {
                let n = n?;
                if n == 0 || mode.load(Ordering::SeqCst) == OFFLINE {
                    return Ok(());
                }
                let new = asked[..n].windows(LINE.len()).filter(|w| *w == LINE).count();
                counted.fetch_add(new, Ordering::SeqCst);
                lose |= mode.load(Ordering::SeqCst) == TRASH_ANSWER_LOST
                    && asked[..n].windows(14).any(|w| w == b"trash_multiple");
                server.write_all(&asked[..n]).await?;
            }
            n = server.read(&mut answered) => {
                let n = n?;
                if n == 0 || lose || mode.load(Ordering::SeqCst) == OFFLINE {
                    return Ok(());
                }
                client.write_all(&answered[..n]).await?;
            }
        }
    }
}
