use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::error::{Result, UiaError};
use crate::traits::{
    DEFAULT_TIMEOUT_MS, ElementProbe, ElementSelector, UiAutomationBackend, UiaNode, UiaWindow,
};
use orion_protocol::{UiElementNode, WindowInfo};

/// Extra time the caller waits on top of the in-STA deadline before declaring the worker hung.
const REPLY_GRACE: Duration = Duration::from_millis(2000);

type Reply<T> = Sender<Result<T>>;

enum StaRequest {
    ListWindows(Reply<Vec<WindowInfo>>),
    ListWindowsDetailed(Reply<Vec<UiaWindow>>),
    InspectForeground {
        max_depth: usize,
        max_nodes: usize,
        timeout: Duration,
        reply: Reply<UiElementNode>,
    },
    InspectWindow {
        hwnd: u64,
        max_depth: usize,
        max_nodes: usize,
        timeout: Duration,
        reply: Reply<UiaNode>,
    },
    FindElements {
        query: String,
        control_type_filter: Option<String>,
        window_hwnd_opt: Option<u64>,
        timeout: Duration,
        reply: Reply<Vec<UiElementNode>>,
    },
    FindNodes {
        query: String,
        control_type_filter: Option<String>,
        window_hwnd_opt: Option<u64>,
        timeout: Duration,
        reply: Reply<Vec<UiaNode>>,
    },
    ElementIsPassword {
        hwnd: u64,
        selector: ElementSelector,
        timeout: Duration,
        reply: Reply<bool>,
    },
    Invoke {
        hwnd: u64,
        selector: ElementSelector,
        timeout: Duration,
        reply: Reply<String>,
    },
    Toggle {
        hwnd: u64,
        selector: ElementSelector,
        timeout: Duration,
        reply: Reply<String>,
    },
    SetValue {
        hwnd: u64,
        selector: ElementSelector,
        value: String,
        timeout: Duration,
        reply: Reply<String>,
    },
    FocusedProbe(Reply<ElementProbe>),
    ProbeAt {
        x: i32,
        y: i32,
        reply: Reply<ElementProbe>,
    },
    #[cfg(test)]
    TestSleep(Duration, Reply<()>),
    Shutdown,
}

/// One STA worker thread. If a call hangs past its deadline the worker is marked poisoned
/// and replaced; a poisoned worker is detached on drop instead of joined.
struct Worker {
    tx: Sender<StaRequest>,
    handle: Mutex<Option<JoinHandle<()>>>,
    poisoned: AtomicBool,
}

impl Worker {
    fn spawn() -> Result<Self> {
        let (tx, rx) = channel();
        let handle = std::thread::Builder::new()
            .name("orion-uia-sta".to_string())
            .spawn(move || run_sta_thread(rx))
            .map_err(|e| UiaError::ComInitFailed(format!("Failed to spawn STA thread: {e}")))?;
        Ok(Self {
            tx,
            handle: Mutex::new(Some(handle)),
            poisoned: AtomicBool::new(false),
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(StaRequest::Shutdown);
        let handle = self.handle.lock().ok().and_then(|mut h| h.take());
        // Poisoned: the thread is stuck inside a COM call; detach it instead of joining.
        if let Some(h) = handle
            && !self.poisoned.load(Ordering::SeqCst)
        {
            let _ = h.join();
        }
    }
}

/// Dedicated COM STA worker thread backend.
/// Guarantees UI Automation calls never block GPUI's render thread or tokio executors,
/// and that every COM/UIA object lives and dies on the STA thread that created it.
#[derive(Clone)]
pub struct StaUiAutomationBackend {
    worker: Arc<Mutex<Arc<Worker>>>,
}

impl StaUiAutomationBackend {
    /// Spawns a dedicated worker thread initialized with COM STA (`COINIT_APARTMENTTHREADED`).
    pub fn new() -> Result<Self> {
        Ok(Self {
            worker: Arc::new(Mutex::new(Arc::new(Worker::spawn()?))),
        })
    }

    fn current(&self) -> Arc<Worker> {
        match self.worker.lock() {
            Ok(g) => g.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    /// Replaces `stale` with a fresh STA worker (only if it is still the current one).
    fn replace_worker(&self, stale: &Arc<Worker>) {
        stale.poisoned.store(true, Ordering::SeqCst);
        let mut guard = match self.worker.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if Arc::ptr_eq(&guard, stale)
            && let Ok(fresh) = Worker::spawn()
        {
            *guard = Arc::new(fresh);
        }
    }

    fn call<T>(
        &self,
        op: &str,
        wait: Duration,
        make: impl FnOnce(Reply<T>) -> StaRequest,
    ) -> Result<T> {
        let worker = self.current();
        let (reply_tx, reply_rx) = channel();
        worker
            .tx
            .send(make(reply_tx))
            .map_err(|_| UiaError::ChannelClosed)?;
        match reply_rx.recv_timeout(wait) {
            Ok(res) => res,
            Err(RecvTimeoutError::Timeout) => {
                self.replace_worker(&worker);
                Err(UiaError::OperationTimeout(format!(
                    "{op} timed out; STA worker replaced"
                )))
            }
            Err(RecvTimeoutError::Disconnected) => Err(UiaError::ChannelClosed),
        }
    }

    fn default_timeout() -> Duration {
        Duration::from_millis(DEFAULT_TIMEOUT_MS)
    }

    /// Reads `IsPassword` of an element inside window `hwnd` (fail-closed: unreadable = true).
    pub fn element_is_password(
        &self,
        hwnd: u64,
        selector: &ElementSelector,
        timeout: Option<Duration>,
    ) -> Result<bool> {
        let timeout = timeout.unwrap_or_else(Self::default_timeout);
        let selector = selector.clone();
        self.call("element_is_password", timeout + REPLY_GRACE, |reply| {
            StaRequest::ElementIsPassword {
                hwnd,
                selector,
                timeout,
                reply,
            }
        })
    }

    /// Invokes an element inside window `hwnd` on the STA thread.
    pub fn invoke_element(
        &self,
        hwnd: u64,
        selector: &ElementSelector,
        timeout: Option<Duration>,
    ) -> Result<String> {
        let timeout = timeout.unwrap_or_else(Self::default_timeout);
        let selector = selector.clone();
        self.call("invoke_element", timeout + REPLY_GRACE, |reply| {
            StaRequest::Invoke {
                hwnd,
                selector,
                timeout,
                reply,
            }
        })
    }

    /// Toggles an element inside window `hwnd` on the STA thread.
    pub fn toggle_element(
        &self,
        hwnd: u64,
        selector: &ElementSelector,
        timeout: Option<Duration>,
    ) -> Result<String> {
        let timeout = timeout.unwrap_or_else(Self::default_timeout);
        let selector = selector.clone();
        self.call("toggle_element", timeout + REPLY_GRACE, |reply| {
            StaRequest::Toggle {
                hwnd,
                selector,
                timeout,
                reply,
            }
        })
    }

    /// Sets an element value on the STA thread. Refuses `IsPassword` targets.
    pub fn set_element_value(
        &self,
        hwnd: u64,
        selector: &ElementSelector,
        value: &str,
        timeout: Option<Duration>,
    ) -> Result<String> {
        let timeout = timeout.unwrap_or_else(Self::default_timeout);
        let selector = selector.clone();
        let value = value.to_string();
        self.call("set_element_value", timeout + REPLY_GRACE, |reply| {
            StaRequest::SetValue {
                hwnd,
                selector,
                value,
                timeout,
                reply,
            }
        })
    }

    /// Security facts about the focused element.
    pub fn focused_element_probe(&self) -> Result<ElementProbe> {
        self.call(
            "focused_element_probe",
            Self::default_timeout() + REPLY_GRACE,
            StaRequest::FocusedProbe,
        )
    }

    /// Security facts about the element under a physical screen point.
    pub fn element_probe_at(&self, x: i32, y: i32) -> Result<ElementProbe> {
        self.call(
            "element_probe_at",
            Self::default_timeout() + REPLY_GRACE,
            |reply| StaRequest::ProbeAt { x, y, reply },
        )
    }
}

#[cfg(windows)]
fn run_sta_thread(rx: Receiver<StaRequest>) {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    // SAFETY: initializes COM for this dedicated thread only.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let com_ok = hr.is_ok();

    // Nested scope: every COM interface is dropped BEFORE CoUninitialize.
    {
        let worker_res = if com_ok {
            crate::windows_backend::WindowsUiaWorker::new()
        } else {
            Err(UiaError::ComInitFailed(format!(
                "CoInitializeEx(STA) failed: {hr:?}"
            )))
        };

        macro_rules! with_worker {
            ($reply:expr, |$w:ident| $body:expr) => {{
                let res = match &worker_res {
                    Ok($w) => $body,
                    Err(e) => Err(e.clone()),
                };
                let _ = $reply.send(res);
            }};
        }

        while let Ok(req) = rx.recv() {
            match req {
                StaRequest::ListWindows(reply) => {
                    with_worker!(reply, |w| w.list_top_level_windows())
                }
                StaRequest::ListWindowsDetailed(reply) => {
                    with_worker!(reply, |w| w.list_windows_detailed())
                }
                StaRequest::InspectForeground {
                    max_depth,
                    max_nodes,
                    timeout,
                    reply,
                } => with_worker!(reply, |w| w
                    .inspect_foreground_tree(max_depth, max_nodes, timeout)),
                StaRequest::InspectWindow {
                    hwnd,
                    max_depth,
                    max_nodes,
                    timeout,
                    reply,
                } => with_worker!(reply, |w| w
                    .inspect_window(hwnd, max_depth, max_nodes, timeout)),
                StaRequest::FindElements {
                    query,
                    control_type_filter,
                    window_hwnd_opt,
                    timeout,
                    reply,
                } => with_worker!(reply, |w| w.find_elements(
                    &query,
                    control_type_filter.as_deref(),
                    window_hwnd_opt,
                    timeout
                )),
                StaRequest::FindNodes {
                    query,
                    control_type_filter,
                    window_hwnd_opt,
                    timeout,
                    reply,
                } => with_worker!(reply, |w| w.find_nodes(
                    &query,
                    control_type_filter.as_deref(),
                    window_hwnd_opt,
                    timeout
                )),
                StaRequest::ElementIsPassword {
                    hwnd,
                    selector,
                    timeout,
                    reply,
                } => with_worker!(reply, |w| w.element_is_password(hwnd, &selector, timeout)),
                StaRequest::Invoke {
                    hwnd,
                    selector,
                    timeout,
                    reply,
                } => with_worker!(reply, |w| w.invoke_element(hwnd, &selector, timeout)),
                StaRequest::Toggle {
                    hwnd,
                    selector,
                    timeout,
                    reply,
                } => with_worker!(reply, |w| w.toggle_element(hwnd, &selector, timeout)),
                StaRequest::SetValue {
                    hwnd,
                    selector,
                    value,
                    timeout,
                    reply,
                } => with_worker!(reply, |w| w
                    .set_element_value(hwnd, &selector, &value, timeout)),
                StaRequest::FocusedProbe(reply) => {
                    with_worker!(reply, |w| w.focused_element_probe())
                }
                StaRequest::ProbeAt { x, y, reply } => {
                    with_worker!(reply, |w| w.element_probe_at(x, y))
                }
                #[cfg(test)]
                StaRequest::TestSleep(d, reply) => {
                    std::thread::sleep(d);
                    let _ = reply.send(Ok(()));
                }
                StaRequest::Shutdown => break,
            }
        }
    }

    if com_ok {
        // SAFETY: balanced with the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
}

#[cfg(not(windows))]
fn run_sta_thread(rx: Receiver<StaRequest>) {
    fn unsupported<T>(reply: Reply<T>) {
        let _ = reply.send(Err(UiaError::Unsupported(
            "UI Automation is only supported on Windows".to_string(),
        )));
    }
    while let Ok(req) = rx.recv() {
        match req {
            StaRequest::ListWindows(reply) => unsupported(reply),
            StaRequest::ListWindowsDetailed(reply) => unsupported(reply),
            StaRequest::InspectForeground { reply, .. } => unsupported(reply),
            StaRequest::InspectWindow { reply, .. } => unsupported(reply),
            StaRequest::FindElements { reply, .. } => unsupported(reply),
            StaRequest::FindNodes { reply, .. } => unsupported(reply),
            StaRequest::ElementIsPassword { reply, .. } => unsupported(reply),
            StaRequest::Invoke { reply, .. } => unsupported(reply),
            StaRequest::Toggle { reply, .. } => unsupported(reply),
            StaRequest::SetValue { reply, .. } => unsupported(reply),
            StaRequest::FocusedProbe(reply) => unsupported(reply),
            StaRequest::ProbeAt { reply, .. } => unsupported(reply),
            #[cfg(test)]
            StaRequest::TestSleep(d, reply) => {
                std::thread::sleep(d);
                let _ = reply.send(Ok(()));
            }
            StaRequest::Shutdown => break,
        }
    }
}

impl UiAutomationBackend for StaUiAutomationBackend {
    fn list_top_level_windows(&self) -> Result<Vec<WindowInfo>> {
        self.call(
            "list_top_level_windows",
            Self::default_timeout() + REPLY_GRACE,
            StaRequest::ListWindows,
        )
    }

    fn list_windows_detailed(&self) -> Result<Vec<UiaWindow>> {
        self.call(
            "list_windows_detailed",
            Self::default_timeout() + REPLY_GRACE,
            StaRequest::ListWindowsDetailed,
        )
    }

    fn inspect_foreground_tree(&self, max_depth: usize, max_nodes: usize) -> Result<UiElementNode> {
        let timeout = Self::default_timeout();
        self.call("inspect_foreground_tree", timeout + REPLY_GRACE, |reply| {
            StaRequest::InspectForeground {
                max_depth,
                max_nodes,
                timeout,
                reply,
            }
        })
    }

    fn inspect_window(
        &self,
        hwnd: u64,
        max_depth: usize,
        max_nodes: usize,
        timeout: Option<Duration>,
    ) -> Result<UiaNode> {
        let timeout = timeout.unwrap_or_else(Self::default_timeout);
        self.call("inspect_window", timeout + REPLY_GRACE, |reply| {
            StaRequest::InspectWindow {
                hwnd,
                max_depth,
                max_nodes,
                timeout,
                reply,
            }
        })
    }

    fn inspect_foreground(
        &self,
        max_depth: usize,
        max_nodes: usize,
        timeout: Option<Duration>,
    ) -> Result<UiaNode> {
        self.inspect_window(0, max_depth, max_nodes, timeout)
    }

    fn find_elements(
        &self,
        query: &str,
        control_type_filter: Option<&str>,
        window_hwnd_opt: Option<u64>,
    ) -> Result<Vec<UiElementNode>> {
        let timeout = Self::default_timeout();
        let query = query.to_string();
        let control_type_filter = control_type_filter.map(str::to_string);
        self.call("find_elements", timeout + REPLY_GRACE, |reply| {
            StaRequest::FindElements {
                query,
                control_type_filter,
                window_hwnd_opt,
                timeout,
                reply,
            }
        })
    }

    fn find_nodes(
        &self,
        query: &str,
        control_type_filter: Option<&str>,
        window_hwnd_opt: Option<u64>,
    ) -> Result<Vec<UiaNode>> {
        let timeout = Self::default_timeout();
        let query = query.to_string();
        let control_type_filter = control_type_filter.map(str::to_string);
        self.call("find_nodes", timeout + REPLY_GRACE, |reply| {
            StaRequest::FindNodes {
                query,
                control_type_filter,
                window_hwnd_opt,
                timeout,
                reply,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q3-19: one hung call must not wedge every later request.
    #[test]
    fn hung_worker_is_replaced_and_later_calls_succeed() {
        let backend = StaUiAutomationBackend::new().expect("STA backend");
        let first = backend.current();
        let err = backend
            .call("sleep", Duration::from_millis(50), |reply| {
                StaRequest::TestSleep(Duration::from_millis(1500), reply)
            })
            .unwrap_err();
        assert!(matches!(err, UiaError::OperationTimeout(_)));
        assert!(first.poisoned.load(Ordering::SeqCst));
        assert!(
            !Arc::ptr_eq(&first, &backend.current()),
            "worker not replaced"
        );
        drop(first);

        let ok = backend.call("sleep", Duration::from_millis(1000), |reply| {
            StaRequest::TestSleep(Duration::from_millis(1), reply)
        });
        assert!(ok.is_ok(), "fresh worker must answer: {ok:?}");
    }
}
