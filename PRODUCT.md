# Product

<!-- impeccable:product-schema 1 -->

## Platform

windows-desktop (Native GPUI 0.2.2 / DirectX 12)

> Native Windows desktop app (Rust 2024 + `gpui = "0.2.2"`), custom-drawn by GPUI with Direct3D 12 hardware acceleration and no OS widgets. While its design token system adheres to web-standard `shadcn/ui` visual conventions, the application runtime is 100% native bare-metal Windows desktop.

## Users

Nero, the single owner and operator of OrionXn. The HUD stays open all day on his secondary monitor while he codes or games; he reads it at a glance from a distance and only interacts when OrionXn requires active intervention (blocking approvals, voice interruptions, switching mic modes).

## Problem Statement

Operating complex autonomous agents while performing cognitively demanding tasks (such as software engineering or gaming) introduces critical friction:
1. **Context-Switching Overhead:** Tabbing into terminals or browser windows to check agent status disrupts deep work and flow state.
2. **Lack of Ambient Peripheral Visibility:** Background task progress, GPU power surges, and model states remain invisible until processes stall or hardware throttles.
3. **Execution Safety Hazards:** Granting autonomous agents desktop Computer Use capabilities without atomic, glanceable, and time-bounded human approval mechanisms risks unmonitored destructive mutations.

## Product Purpose

OrionXn is Nero's personal "Jarvis"-style assistant. The GPUI HUD is its native desktop face: a real-time voice client for the Python voice gateway (Gemini Live, PCM 16 kHz in / 24 kHz out) plus a status board for agent activities and local hardware telemetry. Success means Nero can ascertain OrionXn's complete state in one glance and never misses a blocking decision waiting on him.

## Goals & Non-Goals

### Goals
- **Glanceable Sub-16ms Render Loop:** Deliver a smooth 60–120 FPS DirectX 12 HUD that communicates agent mood, voice waveforms, and hardware telemetry without noticeable CPU/GPU overhead.
- **Low-Latency Full-Duplex Speech:** Bidirectional audio streaming with <300ms round-trip latency ceiling, software echo ducking, bounded SPSC queues, and atomic Push-to-Talk.
- **Fail-Closed Approval Surface:** High-priority visual and auditory human-in-the-loop approval cards with 60s TTL and a 600ms arming gate for dangerous OS actions.
- **Zero-Focus Ambient Overlays:** Native Win32 borderless Toast Overlays anchored at the bottom-right of the display that alert the user without stealing keyboard focus (`WS_EX_NOACTIVATE`).

### Non-Goals
- **No Local LLM Weights on Desktop GPU:** High-parameter model inference, fine-tuning, and heavy RAG workloads are strictly offloaded to remote OCI nodes to preserve local RTX 3080 Ti headroom.
- **No Unapproved Autonomous Execution:** Prohibit any bypass of the fail-closed policy layer; actions requiring elevation never run autonomously.
- **No Elevated Execution across UIPI Boundaries:** The HUD runs at Win32 Medium Integrity Level; inspecting or manipulating windows running with elevated (Admin/UAC) tokens is out of scope and strictly rejected.
- **No Cross-Platform Compatibility:** The client is engineered exclusively for Windows 10/11 64-bit; macOS, Linux, and mobile support are explicitly out of scope.

## Positioning

A voice HUD welded to a fail-closed Computer Use layer: every OS action OrionXn attempts on Windows passes a deny-by-default policy and, when dangerous, a human approval card with a 60 s TTL. Nero sees and decides on those actions from the same surface he talks to OrionXn through.

## Proposed Architecture

OrionXn operates across 3 decoupled subsystems coordinated through strict IPC and network boundaries:

1. **Voice System (Local):**
   - Real-time full-duplex speech (PCM 16 kHz in / 24 kHz out) via local `voice_gateway.py` over WebSocket (`ws://127.0.0.1:8765/ws/voice`).
   - Audio packetized in 20–50ms chunks targeting <300ms round-trip glass-to-glass latency.
   - Bounded lock-free SPSC ring buffers (`rtrb` ~200ms capacity) with drop-tail eviction under D3D12 render stalls or audio device rebinds to prevent bufferbloat.
   - Mandatory software echo ducking (-12 dB speaker attenuation during active mic capture) and VAD filtering.
2. **Decision & OS Control System (Local):**
   - Autonomous agents issue desktop automation commands via `orion-mcp-host`, a stdio JSON-RPC Model Context Protocol (MCP) server.
   - Action dispatching connects to an in-process blocking channel (`HudApprovalHub`) that halts agent worker execution until the operator approves or the 60s TTL elapses.
   - Local fail-closed policy evaluation (`orion-os-actions`), Windows UI Automation (UIA) inspection, hardware telemetry collector (`nvidia-smi` polling every 2s), and approval cards with atomic 60s TTL.
   - Status synchronization via local HTTP endpoint (`GET http://127.0.0.1:5050/api/desktop/hud`).
   - *Windows UIPI Boundary:* Standard Medium Integrity execution guarantees fail-closed error handling when target applications run under elevated/UAC tokens.
3. **Coding & Heavy Compute System (Remote / OCI Node):**
   - Code generation, large-scale refactoring, extensive test suites, and vector database operations offloaded to the Oracle Cloud Infrastructure (OCI) server to shield the desktop RTX 3080 Ti and CPU from thermal and memory saturation.

## Operating Context

- Always-on window on a secondary monitor, glanced at peripherally; long sessions, dark rooms.
- Information priority: (1) OS action approvals (blocking, expire in 60 s), (2) OrionXn's mood and the tools/transcript feed, (3) voice state (listening/speaking, mic mode, waveform, interrupt), (4) GPU telemetry (RTX 3080 Ti power vs. 270 W PSU cap, temperature, utilization, VRAM).
- Connects to `voice_gateway.py` over `ws://127.0.0.1:8765/ws/voice` and polls the Orion API (`/api/desktop/hud`); `--mock` runs everything against simulated deterministic data.

## Capabilities and Constraints

- **Main HUD Window:** GPUI borderless window with custom controls, draggable header, collapsible settings drawer, and live audio spectrogram.
- **Win32 Toast Overlays:** Custom-drawn, borderless, always-on-top micro-windows anchored at bottom-right of the display (`WS_EX_NOACTIVATE`) for instant action approvals, telemetry spikes, and voice events.
  - *Resource Bounds:* Maximum 3 visible stacked toasts; high-frequency telemetry alerts are coalesced; atomic `HWND` recycling to prevent handle exhaustion.
  - *Arming Gate:* Mandatory 600ms input cooldown (`ApprovalArmGate`) upon toast popup to prevent accidental double-clicks or clickjacking.
  - *Backlog Management:* If burst agent tools exceed 3 concurrent pending actions, surplus approvals queue in FIFO order with visual backlog badges in the HUD; TTL countdown activates when the approval becomes visible.
- **Mic Modes:** Continuous, push-to-talk (configurable, rejecting reserved HUD keys), and muted.
- **Hard Constraints:** `gpui` stays at 0.2.2; work stays inside `clients/orion-gpui/`; strict LF endings; every visible string exists in Spanish and English (`orion-config` I18n with parity test); secrets and confirmation tokens are always redacted in UI and logs; OS control starts in dry-run and is fail-closed.

## Alternatives Considered

| Dimension | Option Selected | Alternatives Rejected | Rationale & Technical Trade-offs |
| :--- | :--- | :--- | :--- |
| **GUI Framework** | **GPUI 0.2.2 (Rust)** | Slint, Tauri v2, Electron / WebView2 | **GPUI** provides sub-16ms direct DirectX 12 hardware rendering, lock-free SPSC audio buffer integration, and minimal memory footprint (~40 MB). **Slint** lacked maturity for complex multi-HWND Win32 toast overlays. **Tauri v2 / Electron** introduce Chromium process overhead, GC pauses, and rendering latency jitter during 60 FPS audio waveform animations. |
| **Audio & Control IPC** | **Localhost WebSockets (`ws://`) & MCP Stdio** | Win32 Named Pipes, Shared Memory, gRPC | **WebSockets** provide native bi-directional streaming compatible with Python asyncio (`voice_gateway.py`). **MCP Stdio** provides standard JSON-RPC protocol interop with autonomous AI coding agents without open network attack surfaces. **Named Pipes** added Windows-specific duplex framing complexity. **Shared Memory** was deemed over-engineering for 16 kHz/24 kHz mono PCM bandwidth. |
| **Telemetry Sync** | **HTTP Polling (`GET /api/desktop/hud`)** | Server-Sent Events (SSE), ZeroMQ | **HTTP Polling** at 1–2s intervals suffices for peripheral telemetry without maintaining stateful subscriptions. Full event-driven push is scheduled for migration under the unified OmniMesh WebSocket protocol. |

## Risks & Mitigations

| Risk / Failure Mode | Severity | Impact | Mitigation Strategy |
| :--- | :--- | :--- | :--- |
| **OCI Node WAN Partition** | Blocker | Remote build/coding tasks fail or time out. | **Asynchronous Decoupling:** Local HUD remains fully responsive; remote tasks queue gracefully with visual offline badge on the status bar. |
| **Voice Gateway Crash / Port 8765 Conflict** | Major | Voice communication lost; possible port collision with `decision_engine`. | **Failover & Reconnect:** Exponential backoff reconnection loop; configurable gateway port; visual disconnected indicator without blocking HUD render thread. |
| **GPU Transient Power Spike > 270W** | Major | Potential hardware over-current trip (OCP) on RTX 3080 Ti. | **Hardware Driver Clamp & Observability:** Physical safety enforced at OS boot via driver power cap (`nvidia-smi -pl 270`) and OCI compute offloading. HUD 2s polling serves strictly as operational observability with amber/red visual tone alerts (`bad` tone) and non-essential compute suspension. |
| **Approval Starvation & Clickjacking** | Major | Burst tool calls backlogging; accidental clicks on popup. | **Arming Gate & FIFO Queue:** Mandatory 600ms `ApprovalArmGate` cooldown disables immediate clicks; backlog badge alerts operator; per-item TTL activates upon presentation. |
| **Approval Queue TTL Expiration** | Blocker | Unattended dangerous OS action could run or hang indefinitely. | **Fail-Closed Auto-Rejection:** Actions strictly expire at t = 60s; atomic invalidation of approval tokens; automatic toast dismissal; action logged as rejected. |

## Brand Commitments

- **Name:** **OrionXn** (exact casing) for both the product and the assistant in every visible string, wordmark, and window title; never plain "Orion".
- **Theme Parity:** Dark (default) and Light themes compliant with WCAG AA contrast standards (zero dark patches in Light mode).
- **Language Parity:** Spanish is the default locale; English is the fully supported alternative; zero untranslated strings.
- **Visual Language:** `shadcn/ui` component conventions combined with the designated dark palette: pure-black ground (`#000000`–`#020202`), cell surface (`#0A0A0A`), elevated surface (`#161616`), 1 px hairline borders (`#2A2A2A`), violet accent (`#8C4AF0`, deep `#6136A1`) for key indicators, and silver/grey typography. Selected to ensure visual calmness and zero cognitive glare in dark room coding environments.
- Legacy branding ("ORION // HUD Táctico" and neon cyan styling) is completely deprecated.

## Evidence on Hand

- Current UI screenshot (pre-redesign reference): Design asset archive.
- Master technical report & active specifications: [`INFORME-pilar3-hud-v2-y-toasts.md`](docs/qa/INFORME-pilar3-hud-v2-y-toasts.md), [`SPEC-settings-y-features-adhd-asdd.md`](docs/qa/SPEC-settings-y-features-adhd-asdd.md).
- Real telemetry captures: strictly monitored against live hardware; no fabricated metrics.

## Product Principles

1. **Glanceable First:** System state must read correctly from across the desk without requiring cursor interaction or window focus.
2. **Decisions Waiting on Nero Outrank Everything:** Approval requests preempt all other UI elements and demand immediate visual priority.
3. **Calm by Default, Loud for Exceptions:** Silent, unobtrusive operation during nominal conditions; prominent visual and auditory signals only for critical events (danger, approvals, PSU over-power).
4. **Fail-Closed is Always Visible:** The UI never implies an action succeeded when policy blocked or dry-run skipped it.
5. **Bilingual Parity is Non-Negotiable:** Spanish and English strings must remain completely symmetrical across all views and notifications.

## Accessibility & Inclusion

- **Multi-Sensory Alerts:** Status must never rely on color alone (symbols, numeric metrics, and text labels accompany all telemetry states). Because GPUI 0.2.2 does not expose a native Windows UIA accessibility tree, high-priority approval requests and power limit trips emit native Win32 auditory cues (`MessageBeep` / audio chimes) to ensure non-visual awareness.
- **Contrast Ratios:** Text contrast complies strictly with WCAG AA on all surface tiers in both dark and light modes.
