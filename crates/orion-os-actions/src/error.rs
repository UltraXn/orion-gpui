use thiserror::Error;

/// Errors arising from OS action validation, security policy enforcement, or execution.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ActionError {
    #[error("Action blocked by safety policy: {reason}")]
    PolicyBlocked {
        reason: String,
        requires_confirmation: bool,
        pending_token_id: Option<String>,
    },

    #[error(
        "Confirmation required for dangerous action: {reason}. Token requested: {pending_token_id}"
    )]
    ConfirmationRequired {
        reason: String,
        pending_token_id: String,
    },

    #[error("Invalid or expired confirmation token: {token} ({reason})")]
    InvalidConfirmationToken { token: String, reason: String },

    #[error("Window not found matching target: {target}")]
    WindowNotFound { target: String },

    #[error("UI element not found matching target: {target}")]
    ElementNotFound { target: String },

    #[error("Requested UI pattern '{pattern}' is not supported by target element")]
    PatternNotSupported { pattern: String },

    #[error("Action failed during desktop execution: {action} - {details}")]
    ExecutionFailed { action: String, details: String },

    #[error("Action rate limit exceeded: maximum {limit} actions allowed per {window_seconds}s")]
    RateLimitExceeded { limit: u32, window_seconds: u32 },

    #[error("DryRun simulation mode active: action planned but not executed ({summary})")]
    DryRunActive { summary: String },

    #[error("Backend platform error: {message}")]
    BackendError { message: String },
}
