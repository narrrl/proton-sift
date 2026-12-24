//! The log of the app holds nothing about a Drive, even at its most talkative.
//! In a file of its own, because a process has one log.

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use common::{MARKER, PASSWORD, Setup, scan};
use sift_core::{Action, Id};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_log_names_nothing() {
    let log = Log::default();
    let writer = log.clone();
    tracing_subscriber::fmt()
        .with_env_filter("proton_sift=trace,sift_core=trace,sift_drive=trace")
        .with_writer(move || writer.clone())
        .init();
    let setup = Setup::new().await;
    let file = setup.file(&setup.root, MARKER, 2 << 20).await;
    let id: Id = file.to_string().into();
    let engine = setup.signed_in().await;
    scan(&engine).await;
    engine.compare(|_| {}).await.unwrap();
    // A folder that cannot be written makes the app log what went wrong.
    let dir = setup.dir.path().to_owned();
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::write(&dir, "in the way").unwrap();
    let outcome = engine.act(&Action::Trash(vec![id.clone()]), |_| {}).await;
    assert_eq!(outcome.ok().unwrap().done, [id.clone()]);
    engine.lock();
    std::fs::remove_file(&dir).unwrap();
    std::fs::create_dir(&dir).unwrap();

    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("could not be saved"), "{text}");
    for secret in [MARKER, PASSWORD, "alice", &*id, &file.volume_id.to_string()] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}
