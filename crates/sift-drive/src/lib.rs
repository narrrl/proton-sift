//! What Proton Sift does with a Drive: sign in, scan, remember, clean up.
//!
//! [`Engine`] is the one object an app holds. It reads metadata only: no file
//! content and no thumbnail is ever downloaded.

mod act;
mod engine;
mod error;
mod scan;
mod secret;
mod sign_in;
mod snapshot;

pub use engine::{Engine, Queue, Status};
pub use error::{Error, Result};
pub use proton_auth_rs::{self, MemoryStore, SecretStore};
pub use proton_sdk::config::ProtonClientConfiguration;
pub use scan::{Progress, Stage};
pub use secret::Secret;
pub use sign_in::{SignIn, is_verification_message};

/// How this app introduces itself to Proton.
pub fn config() -> ProtonClientConfiguration {
    ProtonClientConfiguration::new(concat!("external-drive-sift@", env!("CARGO_PKG_VERSION")))
        .with_user_agent(concat!("proton-sift/", env!("CARGO_PKG_VERSION")))
}
