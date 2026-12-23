//! The steps of a sign-in.

use proton_sdk::api::{HumanVerification, HumanVerificationCredential};
use proton_sdk::config::ProtonClientConfiguration;
use proton_sdk::login::{self, LoginError, Step, Unlocked};
use serde::{Serialize, de::DeserializeOwned};
use zeroize::Zeroizing;

use crate::{Error, Result};

/// What a sign-in needs next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignIn {
    Done,
    /// A code from the authenticator app.
    Code,
    MailboxPassword,
    /// Show this page of Proton's and answer with the message it posts,
    /// or with the bare token.
    Verification {
        url: String,
    },
}

/// Whether a message posted by the verification page holds the solution.
pub fn is_verification_message(message: &str) -> bool {
    HumanVerification::token_from_message(message).is_some()
}

/// What went wrong, and the step that can be tried again.
pub(crate) struct Failed {
    pub error: Error,
    pub again: Option<Box<Step>>,
}

impl<E: Into<Error>> From<E> for Failed {
    fn from(error: E) -> Self {
        Self {
            error: error.into(),
            again: None,
        }
    }
}

pub(crate) enum Outcome {
    Finished(Box<Unlocked>),
    Waiting(Step, SignIn),
    Verification(String),
}

/// Take the next step: the first one with a name and password, a later one
/// with the answer to what `pending` waits for. On an error a second-factor
/// code is spent, but a mailbox password can be tried again: that step comes
/// back.
pub(crate) async fn step(
    config: ProtonClientConfiguration,
    pending: Option<Step>,
    username: &str,
    password: &str,
    answer: &str,
) -> std::result::Result<Outcome, Failed> {
    let next = match pending {
        Some(Step::SecondFactor(pending)) => pending.second_factor(answer).await,
        Some(Step::MailboxPassword(pending)) => {
            return match pending.mailbox_password(answer).await {
                Ok(unlocked) => Ok(Outcome::Finished(Box::new(unlocked))),
                Err(error) => Err(Failed {
                    error: error.into(),
                    again: Some(Box::new(Step::MailboxPassword(pending))),
                }),
            };
        }
        Some(Step::Unlock(_)) | None => {
            let credential = HumanVerification::token_from_message(answer)
                .or_else(|| (!answer.trim().is_empty()).then(|| answer.trim().to_owned()))
                .map(HumanVerificationCredential::captcha);
            login::begin(config, username, password, credential.as_ref()).await
        }
    };
    match next {
        Ok(Step::Unlock(pending)) => match pending.unlock().await {
            Ok(unlocked) => Ok(Outcome::Finished(Box::new(unlocked))),
            Err(error) => Err(error.into()),
        },
        Ok(step @ Step::SecondFactor(_)) => Ok(Outcome::Waiting(step, SignIn::Code)),
        Ok(step @ Step::MailboxPassword(_)) => Ok(Outcome::Waiting(step, SignIn::MailboxPassword)),
        Err(LoginError::HumanVerification(gate)) => {
            Ok(Outcome::Verification(gate.verification_url()))
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn encode<T: Serialize>(value: &T) -> Result<Zeroizing<String>> {
    serde_json::to_string(value)
        .map(Zeroizing::new)
        .map_err(|_| Error::Secrets("The sign-in could not be stored.".into()))
}

pub(crate) fn decode<T: DeserializeOwned>(value: &str) -> Result<T> {
    serde_json::from_str(value).map_err(|_| {
        Error::Secrets("The saved sign-in is damaged. Sign out and sign in again.".into())
    })
}
