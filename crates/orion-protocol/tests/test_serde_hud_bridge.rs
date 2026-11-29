use orion_protocol::{
    ApprovalDecisionOutcome, CodingJobSummary, DesktopHudPayload, RemoteApprovalItem,
};

#[test]
fn legacy_desktop_hud_payload_deserializes_with_empty_bridge_lists() {
    let raw = r#"{"mood":{"current_mood":"FOCUS"},"recent_tools":[],"timestamp":123.0}"#;
    let payload: DesktopHudPayload = serde_json::from_str(raw).expect("legacy payload must parse");
    assert!(payload.coding_jobs.is_empty());
    assert!(payload.pending_approvals.is_empty());
}

#[test]
fn remote_approval_item_debug_redacts_token_id() {
    let raw = r#"{
        "mood":{"current_mood":"FOCUS"},
        "pending_approvals":[{
            "token_id":"tok-1234",
            "source":"coding_harness",
            "action_type":"git_auto_commit",
            "summary":"Commit 2 files",
            "created_at":1000.0,
            "ttl_secs":60.0
        }]
    }"#;
    let payload: DesktopHudPayload = serde_json::from_str(raw).expect("new payload must parse");
    let dbg = format!("{:?}", payload.pending_approvals[0]);
    assert!(!dbg.contains("tok-1234"));
    assert!(dbg.contains("[REDACTED]"));
}

#[test]
fn remote_approval_item_direct_construction_and_debug() {
    let item = RemoteApprovalItem {
        token_id: "tok-test-item".to_string(),
        source: "coding_harness".to_string(),
        action_type: "bash_exec".to_string(),
        summary: "Run build".to_string(),
        job_id: Some("job-1".to_string()),
        created_at: 123.0,
        ttl_secs: 45.0,
    };
    let dbg = format!("{:?}", item);
    assert!(!dbg.contains("tok-test-item"));
    assert!(dbg.contains("[REDACTED]"));
}

#[test]
fn coding_job_summary_roundtrip() {
    let raw = r#"{
        "job_id": "job-abc",
        "goal": "Refactor protocol",
        "backend": "local",
        "status": "running",
        "branch_name": "feat/refactor",
        "iterations_used": 3,
        "updated_at": "2026-11-19T06:00:00Z"
    }"#;
    let job: CodingJobSummary = serde_json::from_str(raw).expect("coding job must parse");
    assert_eq!(job.job_id, "job-abc");
    assert_eq!(job.goal, "Refactor protocol");
    assert_eq!(job.backend, "local");
    assert_eq!(job.status, "running");
    assert_eq!(job.branch_name.as_deref(), Some("feat/refactor"));
    assert_eq!(job.iterations_used, 3);
    assert_eq!(job.updated_at, "2026-11-19T06:00:00Z");
}

#[test]
fn coding_job_summary_defaults() {
    let raw = r#"{
        "job_id": "job-min",
        "goal": "Test goal",
        "backend": "gemini",
        "status": "pending",
        "updated_at": "2026-11-19T06:00:00Z"
    }"#;
    let job: CodingJobSummary = serde_json::from_str(raw).expect("minimal coding job must parse");
    assert_eq!(job.branch_name, None);
    assert_eq!(job.iterations_used, 0);
}

#[test]
fn approval_decision_outcome_variants() {
    assert_eq!(
        serde_json::to_string(&ApprovalDecisionOutcome::Applied).unwrap(),
        "\"Applied\""
    );
    assert_eq!(
        serde_json::to_string(&ApprovalDecisionOutcome::Conflict).unwrap(),
        "\"Conflict\""
    );
    assert_eq!(
        serde_json::to_string(&ApprovalDecisionOutcome::Expired).unwrap(),
        "\"Expired\""
    );
    assert_eq!(
        serde_json::to_string(&ApprovalDecisionOutcome::NotFound).unwrap(),
        "\"NotFound\""
    );
}
