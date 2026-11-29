use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

/// Outcome status recorded in the audit log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditOutcome {
    Attempted,
    Blocked,
    RequiresConfirmation,
    Confirmed,
    Executed,
    DryRunSimulated,
    Failed,
    /// A read tool (list/inspect/find) passed the read policy.
    ReadAuthorized,
}

impl std::fmt::Display for AuditOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Attempted => write!(f, "ATTEMPTED"),
            Self::Blocked => write!(f, "BLOCKED"),
            Self::RequiresConfirmation => write!(f, "REQUIRES_CONFIRMATION"),
            Self::Confirmed => write!(f, "CONFIRMED"),
            Self::Executed => write!(f, "EXECUTED"),
            Self::DryRunSimulated => write!(f, "DRY_RUN_SIMULATED"),
            Self::Failed => write!(f, "FAILED"),
            Self::ReadAuthorized => write!(f, "READ_AUTHORIZED"),
        }
    }
}

/// Single record in the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRecord {
    pub id: u64,
    pub timestamp: DateTime<Utc>,
    pub action_type: String,
    pub target_description: String,
    pub outcome: AuditOutcome,
    pub details: String,
    pub confirmation_token: Option<String>,
}

pub type AuditCallback = Arc<dyn Fn(&AuditRecord) + Send + Sync>;

/// Thread-safe circular ring buffer for logging attempted, blocked, confirmed, and executed OS actions.
pub struct AuditRingLog {
    capacity: usize,
    records: Mutex<VecDeque<AuditRecord>>,
    next_id: Mutex<u64>,
    callbacks: Mutex<Vec<AuditCallback>>,
}

impl std::fmt::Debug for AuditRingLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuditRingLog")
            .field("capacity", &self.capacity)
            .field("records_count", &lock(&self.records).len())
            .finish()
    }
}

impl Default for AuditRingLog {
    fn default() -> Self {
        Self::new(256)
    }
}

impl AuditRingLog {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(16),
            records: Mutex::new(VecDeque::with_capacity(capacity.max(16))),
            next_id: Mutex::new(1),
            callbacks: Mutex::new(Vec::new()),
        }
    }

    /// Register a callback invoked whenever an action is logged.
    pub fn register_callback(&self, callback: AuditCallback) {
        lock(&self.callbacks).push(callback);
    }

    /// Record an action in the ring buffer. Evicts oldest when capacity is reached.
    /// `confirmation_token` is stored as a fingerprint, never as the full token.
    /// No lock is held while callbacks run, so a callback may call `record` again.
    pub fn record(
        &self,
        action_type: impl Into<String>,
        target_description: impl Into<String>,
        outcome: AuditOutcome,
        details: impl Into<String>,
        confirmation_token: Option<String>,
    ) -> AuditRecord {
        let id = {
            let mut id_lock = lock(&self.next_id);
            let id = *id_lock;
            *id_lock += 1;
            id
        };

        let record = AuditRecord {
            id,
            timestamp: Utc::now(),
            action_type: action_type.into(),
            target_description: target_description.into(),
            outcome,
            details: details.into(),
            confirmation_token: confirmation_token
                .as_deref()
                .map(crate::policy::token_fingerprint),
        };

        {
            let mut records = lock(&self.records);
            if records.len() >= self.capacity {
                records.pop_front();
            }
            records.push_back(record.clone());
        }

        // Snapshot the callbacks and release the lock before invoking them.
        let cbs: Vec<AuditCallback> = lock(&self.callbacks).clone();
        for cb in cbs.iter() {
            cb(&record);
        }

        record
    }

    /// Get a snapshot of all records currently in the ring buffer (oldest to newest).
    pub fn entries(&self) -> Vec<AuditRecord> {
        let records = lock(&self.records);
        records.iter().cloned().collect()
    }

    /// Get the most recent record.
    pub fn latest(&self) -> Option<AuditRecord> {
        let records = lock(&self.records);
        records.back().cloned()
    }

    /// Filter records by outcome.
    pub fn filter_by_outcome(&self, outcome: AuditOutcome) -> Vec<AuditRecord> {
        let records = lock(&self.records);
        records
            .iter()
            .filter(|r| r.outcome == outcome)
            .cloned()
            .collect()
    }

    /// Clear all records from the log.
    pub fn clear(&self) {
        let mut records = lock(&self.records);
        records.clear();
    }

    /// Ring buffer capacity.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Current number of stored records.
    pub fn len(&self) -> usize {
        lock(&self.records).len()
    }

    /// Is the ring log empty?
    pub fn is_empty(&self) -> bool {
        lock(&self.records).is_empty()
    }
}

/// Default persistent audit file: `%LOCALAPPDATA%\orion\audit\os-actions.jsonl`.
pub fn default_audit_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|base| {
        PathBuf::from(base)
            .join("orion")
            .join("audit")
            .join("os-actions.jsonl")
    })
}

/// Append-only JSONL sink: one serialized `AuditRecord` per line. Survives ring eviction
/// and process restarts.
pub fn jsonl_file_sink(path: impl Into<PathBuf>) -> std::io::Result<AuditCallback> {
    let path = path.into();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let file = Mutex::new(file);
    Ok(Arc::new(move |rec: &AuditRecord| {
        if let Ok(line) = serde_json::to_string(rec) {
            let mut f = lock(&file);
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }))
}
