use thiserror::Error;

/// Structured errors emitted during UI Automation inspection or execution.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UiaError {
    #[error("COM initialization failed: {0}")]
    ComInitFailed(String),

    #[error("UI element not found: {0}")]
    ElementNotFound(String),

    #[error("Operation timed out: {0}")]
    OperationTimeout(String),

    #[error("STA worker communication channel closed")]
    ChannelClosed,

    #[error("UI Automation API error: {0}")]
    UiaAutomationError(String),

    #[error("Invalid native window handle: {0}")]
    InvalidHandle(u64),

    #[error("UI Automation backend unavailable: {0}")]
    BackendUnavailable(String),

    #[error("Platform unsupported: {0}")]
    Unsupported(String),

    #[error("Refused by fail-closed UIA guard: {0}")]
    PolicyRefused(String),
}

pub type Result<T> = std::result::Result<T, UiaError>;
