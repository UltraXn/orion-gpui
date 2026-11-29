use std::time::Duration;
use thiserror::Error;

/// Errors that can occur during hardware telemetry collection or CSV parsing.
#[derive(Debug, Error)]
pub enum HwProbeError {
    #[error("nvidia-smi executable not found on host (checked PATH, Program Files, DriverStore)")]
    NvidiaSmiNotFound,

    #[error("Execution failed: {0}")]
    ExecutionFailed(String),

    #[error("nvidia-smi execution timed out after {0:?}")]
    Timeout(Duration),

    #[error("nvidia-smi process exited with status {code:?}: {stderr}")]
    ProcessExit { code: Option<i32>, stderr: String },

    #[error("Empty or whitespace-only CSV output from nvidia-smi")]
    EmptyOutput,

    #[error("Malformed CSV: expected {expected} columns, found {actual} in line '{line}'")]
    InvalidColumnCount {
        expected: usize,
        actual: usize,
        line: String,
    },

    #[error("Failed to parse integer field '{field}' from value '{value}': {source}")]
    ParseInt {
        field: &'static str,
        value: String,
        #[source]
        source: std::num::ParseIntError,
    },

    #[error("Failed to parse float field '{field}' from value '{value}': {source}")]
    ParseFloat {
        field: &'static str,
        value: String,
        #[source]
        source: std::num::ParseFloatError,
    },

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, HwProbeError>;
