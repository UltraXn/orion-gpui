pub mod client;
pub mod error;
pub mod merge;
pub mod poller;

pub use client::{DEFAULT_HTTP_TIMEOUT, HttpGatewayClient, IngestResponse};
pub use error::HttpError;
pub use merge::{is_valid_gpu_metrics, merge_hardware_telemetry};
pub use orion_protocol::ApprovalDecisionOutcome;
pub use poller::{
    DEFAULT_BACKOFF_FACTOR, DEFAULT_MAX_BACKOFF, DEFAULT_POLL_INTERVAL, HudPoller,
    LocalTelemetryProvider, PollCallback, PollState,
};
