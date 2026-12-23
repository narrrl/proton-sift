//! A server of its own for each test, and a second client that changes things.
#![allow(dead_code, reason = "no test file uses all of it")]

use std::sync::Arc;

use proton_drive_rs::ProtonDriveClient;
use proton_sdk::ids::NodeUid;
use psh_conformance::Instance;
use sift_core::Index;
use sift_drive::{Engine, MemoryStore, SignIn};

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
