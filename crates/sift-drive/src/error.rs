use proton_sdk::api::ResponseCode;
use proton_sdk::error::{ProtonApiError, ProtonError};
use proton_sdk::login::LoginError;

pub type Result<T> = std::result::Result<T, Error>;

/// Why something did not work, in words for the person using the app. Proton's
/// own messages and transport errors are left out: they can hold private data.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Sign in first.")]
    SignedOut,
    #[error("Sift is locked.")]
    Locked,
    /// Proton ended the session. Only a new sign-in helps.
    #[error("Your session has ended. Sign out and sign in again.")]
    SessionEnded,
    #[error("Proton can’t be reached. Check your connection and try again.")]
    Offline,
    #[error("Stopped.")]
    Stopped,
    #[error("{0}")]
    Proton(String),
    #[error("{0}")]
    Secrets(String),
    #[error("The encrypted index could not be saved. {0}")]
    Storage(std::io::Error),
}

impl From<proton_auth_rs::Error> for Error {
    fn from(error: proton_auth_rs::Error) -> Self {
        Self::Secrets(match error {
            // The phone apps word their own.
            proton_auth_rs::Error::Store(text) => text,
            _ => "The system keyring can’t be used. Unlock it and try again.".into(),
        })
    }
}

impl From<ProtonError> for Error {
    fn from(error: ProtonError) -> Self {
        match error {
            ProtonError::Transport(_) => Self::Offline,
            ProtonError::Api(api) if api.http_status == 401 => Self::SessionEnded,
            ProtonError::Api(api) => Self::Proton(explain(&api)),
            ProtonError::KeysLocked => Self::Proton(
                "Your account keys can’t be unlocked. If you changed your password, sign out and sign in again."
                    .into(),
            ),
            ProtonError::Serialization(_) => {
                Self::Proton("Proton sent an unexpected answer. Check for an app update.".into())
            }
            ProtonError::Crypto(_) | ProtonError::InvalidOperation(_) => {
                Self::Proton("Something in your Drive could not be read.".into())
            }
            ProtonError::Integrity(_) => {
                Self::Proton("A file is not what its author signed, so it was not opened.".into())
            }
        }
    }
}

impl From<LoginError> for Error {
    fn from(error: LoginError) -> Self {
        let text = match error {
            LoginError::Proton(ProtonError::KeysLocked) | LoginError::WrongMailboxPassword => {
                "That mailbox password did not unlock your account."
            }
            LoginError::Proton(error) => return error.into(),
            LoginError::Rejected(api) if is_limit(&api) => return Self::Proton(explain(&api)),
            LoginError::WrongCode(api) if is_limit(&api) => return Self::Proton(explain(&api)),
            LoginError::Rejected(api) if api.is_human_verification_required() => {
                "Proton wants a verification this app can’t show. Sign in at proton.me first, then try again."
            }
            LoginError::Rejected(_) => {
                "Proton didn’t accept that address and password. Check both and try again."
            }
            LoginError::WrongCode(_) => {
                "That code was not accepted. Start again with a fresh code."
            }
            LoginError::Blocked(_) => {
                "Proton has blocked sign-ins from this app for now. Wait a while, or sign in at proton.me first."
            }
            LoginError::SecurityKeyOnly => {
                "Your account uses only a security key, which this app can’t use yet. Add an authenticator app in your Proton settings."
            }
            _ => "Proton asked for a sign-in step this app doesn’t know. Check for an app update.",
        };
        Self::Proton(text.into())
    }
}

fn is_limit(api: &ProtonApiError) -> bool {
    api.http_status == 429 || api.http_status >= 500 || api.code == ResponseCode::TooManyRequests
}

fn explain(api: &ProtonApiError) -> String {
    let advice = match api.code {
        ResponseCode::TooManyRequests => "Too many requests. Wait a few minutes.",
        _ if api.http_status == 429 => "Too many requests. Wait a few minutes.",
        ResponseCode::AlreadyExists => "That name is already taken there.",
        ResponseCode::InvalidApp | ResponseCode::OutdatedApp => {
            "Proton no longer accepts this version. Check for an app update."
        }
        ResponseCode::AccountDisabled | ResponseCode::AccountDeleted => {
            "This account is not available. Check it at proton.me."
        }
        _ if api.http_status >= 500 => "Proton is having problems. Try again later.",
        _ => "Proton declined the request.",
    };
    format!(
        "{advice} (HTTP {}, code {})",
        api.http_status, api.code as u32
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proton_messages_are_not_repeated() {
        for (code, http_status, expected) in [
            (ResponseCode::Unknown, 429, "Too many"),
            (ResponseCode::InvalidApp, 400, "app update"),
            (ResponseCode::Unknown, 503, "problems"),
            (ResponseCode::Unknown, 422, "declined"),
        ] {
            let api = ProtonApiError {
                code,
                http_status,
                message: "secret".into(),
                details: Some(serde_json::json!({"name": "secret"})),
            };
            let text = Error::from(ProtonError::Api(api)).to_string();
            assert!(text.contains(expected), "{text}");
            assert!(!text.contains("secret"), "{text}");
        }
    }
}
