//! Q3-07: sondas nativas de SOLO LECTURA. No envían entrada, no cambian el foco y no
//! ejecutan ninguna acción: solo resuelven ventanas (Win32) y leen IsPassword (UIA en el STA).
#![cfg(windows)]

use orion_os_actions::*;
use std::sync::Arc;

fn native_probe_executor() -> OsActionExecutor {
    let backend = Arc::new(Win32UiaActionBackend::new().expect("UIA STA worker"));
    // dry_run (default) + resolve()/plan() only: the backend action methods are never called.
    OsActionExecutor::new(
        backend,
        ActionSafetyPolicy::default(),
        Arc::new(AuditRingLog::new(16)),
    )
}

#[test]
fn native_probes_run_on_the_sta_without_com_errors() {
    let ex = native_probe_executor();

    // Focused element IsPassword is read through the STA worker.
    let r = ex.resolve(&OsAction::TypeText {
        text: "x".into(),
        window: None,
    });
    if let Some(e) = &r.probe_error {
        assert!(
            !e.contains("800401F0") && !e.to_lowercase().contains("coinitialize"),
            "COM not initialized: {e}"
        );
    }

    // A window that does not exist fails closed with a resolution error.
    let r = ex.resolve(&OsAction::SetElementValue {
        target: ElementTarget::AutomationId("txt".into()),
        value: "v".into(),
        is_password: false,
        window: Some(WindowTarget::Title(
            "orion-qa3-nonexistent-window-7f3a".into(),
        )),
    });
    let e = r.probe_error.expect("must fail closed");
    assert!(e.contains("not found"), "{e}");
    let plan = ex.plan(&OsAction::SetElementValue {
        target: ElementTarget::AutomationId("txt".into()),
        value: "v".into(),
        is_password: false,
        window: Some(WindowTarget::Title(
            "orion-qa3-nonexistent-window-7f3a".into(),
        )),
    });
    assert!(plan.blocked);

    // A bogus HWND is rejected by IsWindow.
    let r = ex.resolve(&OsAction::FocusWindow {
        target: WindowTarget::Hwnd(0x7fff_fff0),
    });
    assert!(r.probe_error.is_some());
}
