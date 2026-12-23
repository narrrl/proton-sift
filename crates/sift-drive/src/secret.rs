/// One thing the app keeps in the key store of the platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    /// Session tokens. Rewritten whenever Proton renews them, so they cannot
    /// wait for a fingerprint. Alone they decrypt nothing.
    Session,
    /// What unlocks the account's keys. Written once, at sign-in.
    Passphrases,
    /// The key of the snapshot file.
    SnapshotKey,
}

impl Secret {
    pub const ALL: [Self; 3] = [Self::SnapshotKey, Self::Passphrases, Self::Session];

    /// Its key in the [`SecretStore`](proton_auth_rs::SecretStore).
    pub fn name(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Passphrases => "passphrases",
            Self::SnapshotKey => "snapshot-key",
        }
    }

    /// Whether the platform should ask for a fingerprint, a face or the device
    /// passcode before handing out what is stored under `name`.
    pub fn needs_presence(name: &str) -> bool {
        name != Self::Session.name()
    }
}
