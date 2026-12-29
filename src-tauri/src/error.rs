use serde::Serialize;

/// Sent to the interface as `{ code, status? }`, which words it in the user's language.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum AppError {
    EmptyKey,
    InvalidKey,
    RateLimited,
    Unreachable,
    Server {
        status: u16,
    },
    UnexpectedReply,
    KeychainRead,
    KeychainWrite,
    UpdateCheck,
    UpdateInstall,
    /// The app runs from a place where it cannot be replaced.
    UpdateLocation,
}
