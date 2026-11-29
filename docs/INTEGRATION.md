# Reporte de Integración del Workspace — Orion GPUI (Pilar 3)

> [!IMPORTANT]
> **Documento histórico (2026-11-13).** Las tablas y errores de abajo describen las
> pasadas 1 y 2 de integración y **ya no reflejan el estado actual**.
>
> **Estado al 2026-11-14 (FIX-4):** el `Cargo.toml` raíz ya es el workspace definitivo de
> los 20 crates. Los 20 compilan, y `cargo test --workspace`,
> `cargo clippy --workspace --all-targets -- -D warnings` y `cargo fmt --all --check`
> pasan. El gate es `scripts/check-all.ps1`. Detalle en `docs/qa/FIX-1..4`.
>
> **No sobrescribas el `Cargo.toml` raíz con `docs/Cargo.workspace.toml`**
> (regla Zero Blind Overwrites de `AGENTS.md`). Ese archivo es la propuesta histórica.

**Autor:** Agente 20/20 (Sub-agente de Integración de Workspace)
**Fecha:** 2026-11-13
**Repo:** `C:\Users\nacho\Desktop\Abyssal Throughts\orionXn\orionXn`
**Workspace:** `REPO\clients\orion-gpui`
**Estándar:** `edition = "2024"`, `resolver = "2"`, `gpui = "0.2.2"` puro (Zed framework, DX12 Windows)

---

## 1. Resumen Ejecutivo

Durante el desarrollo concurrente del Pilar 3, 20 agentes trabajaron simultáneamente sobre sus respectivos crates aislados en el `exclude` del workspace. Este documento reporta el estado de compilación e integración del workspace unificado a través de **dos pasadas completas**:

- **Pasada 1 (Pass 1):** `2026-11-13 02:51 UTC-3` (19 crates iniciales).
- **Pasada 2 (Pass 2):** `2026-11-13 03:02 UTC-3` (20 crates, incorporando `orion-e2e` creado por el Agente 19 y las actualizaciones finales de los demás agentes).

### Estado General
1. **Infraestructura del Workspace:** El archivo propuesto [`docs/Cargo.workspace.toml`](file:///C:/Users/nacho/Desktop/Abyssal%20Throughts/orionXn/orionXn/clients/orion-gpui/docs/Cargo.workspace.toml) unifica los 20 crates como `members` bajo `resolver = "2"` y centraliza las dependencias externas (`gpui = "0.2.2"`, `tokio 1.43`, `serde`, `cpal 0.18`, etc.).
2. **Crates Listos y Verificados (Compilación y Tests Passing):** 18 crates compilan de forma limpia individualmente (`orion-protocol`, `orion-config`, `orion-theme`, `orion-state`, `orion-audio-dsp`, `orion-audio-in`, `orion-hw-probe`, `orion-net-ws`, `orion-net-http`, `orion-os-uia`, `orion-mcp-host`, `orion-hud-mood`, `orion-hud-telemetry`, `orion-smoke`, etc.).
3. **Crates con Errores Bloqueantes de Integración:**
   - `orion-e2e`: Declaración ilegal de `[workspace]` en sub-crate; rompe la carga de Cargo (`multiple workspace roots found`).
   - `orion-audio-out`: `edition = "2021"` en vez de `"2024"`; 4 errores de tipos y aridad en `src/engine.rs`.
   - `orion-app`: 35 errores de integración en contratos entre crates (tipos de `orion-theme`, inicializador de `orion-audio-in`, `MoodSnapshot` de `orion-state`, `latency_ms` en `orion-protocol`).
   - `orion-hud-waveform`: Borrow checker en `MutexGuard` de render buffers y sintaxis inválida de macro `vec!` en tests.
   - `orion-hud-tools`: Discrepancia de tipos en GPUI (`Div` vs `Stateful<Div>`).
   - `orion-os-actions`: Patrones no exhaustivos en `executor.rs` para variantes de `OsAction`.

---

## 2. Matriz de Estado por Crate (Evolución Pass 1 -> Pass 2)

| Crate | Dueño | Pass 1 (02:51 UTC-3) | Pass 2 (03:02 UTC-3) | Estado de Integración |
| :--- | :--- | :--- | :--- | :--- |
| `orion-smoke` | Agente 20 | PASS (check) | PASS (check, test 3/3, clippy, fmt) | **100% Listo** |
| `orion-protocol` | Agente 2 | PASS | PASS | **100% Listo** |
| `orion-config` | Agente 3 | PASS | PASS | **100% Listo** |
| `orion-theme` | Agente 4 | PASS | PASS | **100% Listo** |
| `orion-state` | Agente 5 | PASS | PASS | **100% Listo** |
| `orion-audio-dsp` | Agente 6 | Error L223 resampler (mutable borrow) | PASS (corregido por agente) | **100% Listo** |
| `orion-audio-in` | Agente 7 | PASS | PASS | **100% Listo** |
| `orion-audio-out` | Agente 8 | Pendiente | FAIL (4 errores en `engine.rs`, edition 2021) | **Bloqueante** |
| `orion-hw-probe` | Agente 9 | PASS | PASS | **100% Listo** |
| `orion-net-ws` | Agente 10 | PASS (1 warning en test) | PASS (1 warning en test) | **Listo** (1 warning menor) |
| `orion-net-http` | Agente 11 | PASS | PASS | **100% Listo** |
| `orion-os-uia` | Agente 12 | PASS | PASS | **100% Listo** |
| `orion-os-actions` | Agente 13 | Pendiente | FAIL (match no exhaustivo L202) | **Bloqueante** |
| `orion-mcp-host` | Agente 14 | PASS | PASS | **100% Listo** |
| `orion-hud-waveform` | Agente 15 | FAIL (5 borrow errors, 2 test errors) | FAIL (mismos 7 errores en repo) | **Bloqueante** |
| `orion-hud-telemetry`| Agente 16 | PASS | PASS | **100% Listo** |
| `orion-hud-mood` | Agente 17 | PASS | PASS | **100% Listo** |
| `orion-hud-tools` | Agente 18 | FAIL (`Div` vs `Stateful<Div>` L182, L433)| FAIL (mismo error de tipo) | **Bloqueante** |
| `orion-e2e` | Agente 19 | No existía aún | FAIL (`[workspace]` vacía; no importa audio-out)| **Bloqueante** |
| `orion-app` | Agente 1 | FAIL (no targets: missing lib/main.rs) | FAIL (targets añadidos; 35 contract errors)| **Bloqueante** |

---

## 3. Detalle de Errores por Crate y Cambios Exactos Requeridos

### 3.1. `crates/orion-e2e` (Agente 19)
- **Archivo y Línea:** `crates/orion-e2e/Cargo.toml:7-8`
- **Error de Cargo:**
  ```text
  error: multiple workspace roots found in the same workspace:
    C:\...\crates\orion-e2e
    C:\...\clients\orion-gpui
  ```
- **Causa Probable:** El crate declara `[workspace]` en su propio `Cargo.toml`. Cargo prohíbe terminantemente anidar un workspace dentro de otro workspace activo.
- **Cambio Requerido:** Eliminar las líneas 7 y 8 (`[workspace]`) de `crates/orion-e2e/Cargo.toml`.
- **Error Secundario (`tests/e2e_scenarios.rs:14:5`):**
  `unresolved import orion_audio_out::AudioOutputEngine`. Causado por los fallos de compilación de `orion-audio-out`.

---

### 3.2. `crates/orion-audio-out` (Agente 8)
- **Archivo y Línea:** `crates/orion-audio-out/Cargo.toml:4`
- **Causa:** `edition = "2021"` en lugar de `edition = "2024"`.
- **Cambio en Cargo.toml:**
  ```toml
  [package]
  name = "orion-audio-out"
  version = "0.1.0"
  edition = "2024"
  ```
- **Errores de Compilación en `src/engine.rs`:**
  1. `src/engine.rs:138:25`: `Self::callback_f32` recibe 8 argumentos pero la función espera 6 (argumentos inesperados `#7 &vol_clone`, `#8 &mute_clone`).
  2. `src/engine.rs:157:25`: `Self::callback_i16` recibe 8 argumentos pero la función espera 6 (argumentos inesperados `#7 &vol_i16`, `#8 &mute_i16`).
  3. `src/engine.rs:213:21`: `volume: AtomicU32::new(...)` se esperaba `Arc<Atomic<u32>>`. Cambiar por `Arc::new(AtomicU32::new(...))`.
  4. `src/engine.rs:214:20`: `muted: AtomicBool::new(...)` se esperaba `Arc<Atomic<bool>>`. Cambiar por `Arc::new(AtomicBool::new(...))`.

---

### 3.3. `crates/orion-hud-waveform` (Agente 15)
- **Errores de Compilación en `src/panel.rs`:**
  1. **Borrow Checker en Canvas Lock (`src/panel.rs:439, 523, 541, 570, 601`):**
     - Error: `cannot borrow bufs as mutable more than once at a time` y `cannot borrow bufs as mutable because it is also borrowed as immutable`.
     - Causa: `render_buffers.lock()` retorna un `MutexGuard` que implementa `DerefMut`. Los borrows sucesivos sobre los campos llaman a `deref_mut()` repetidamente sobre el guard.
     - **Cambio en `src/panel.rs` (L425-430):**
       ```rust
       // Reemplazar:
       let mut bufs = match render_buffers.lock() {
           Ok(b) => b,
           Err(_) => return,
       };

       // Por (reborrow explícito del target):
       let mut bufs_guard = match render_buffers.lock() {
           Ok(b) => b,
           Err(_) => return,
       };
       let bufs = &mut *bufs_guard;
       ```
  2. **Error de Sintaxis en Macro `vec!` (`src/panel.rs:750:40` y `756:44`):**
     - Error: `no rules expected ; in macro call`.
     - Causa: `vec![0x7F, 0x3F; 320]` es sintaxis no válida en Rust (solo se permite `vec![elem; count]`).
     - **Cambio en `src/panel.rs` (L750 y L756):**
       ```rust
       // Reemplazar:
       let pcm_bytes = vec![0x7F, 0x3F; 320];
       let out_pcm_bytes = vec![0x00, 0x40; 480];

       // Por:
       let pcm_bytes = [0x7Fu8, 0x3F].repeat(160);
       let out_pcm_bytes = [0x00u8, 0x40].repeat(240);
       ```
  3. **Warnings:** Prefijar con guión bajo `_num_bars` en L144 y L156.

---

### 3.4. `crates/orion-hud-tools` (Agente 18)
- **Archivo y Línea:** `crates/orion-hud-tools/src/tools_feed.rs:182:5` y `433:5`
- **Error:** `error[E0308]: mismatched types: expected gpui::Div, found gpui::Stateful<Div>`
- **Causa:** Al asignar `.id(("tool_entry_card", index))` a un `div()`, GPUI 0.2.2 transforma el tipo de retorno en `Stateful<Div>`. Las funciones `render_tool_entry_card` y `render_tool_entry_card_interactive` tienen firma de retorno `-> Div`.
- **Cambio en `src/tools_feed.rs`:**
  Cambiar la firma de ambas funciones para retornar `gpui::Stateful<Div>` o envolver el elemento retornado con `div().child(card)` para mantener `Div`.
- **Warnings:** Limpiar imports no utilizados en `src/tests.rs:18, 21` (`redact_sensitive_value`, `render_tool_feed`, `render_tool_feed_interactive`).

---

### 3.5. `crates/orion-os-actions` (Agente 13)
- **Archivo y Línea:** `crates/orion-os-actions/src/executor.rs:202:41`
- **Error:** `error[E0004]: non-exhaustive patterns: &OsAction::ToggleElement, &OsAction::TypeText, &OsAction::ClickCoordinates not covered`.
- **Causa:** El enum `OsAction` agregó tres nuevas variantes que no fueron agregadas al `match &action` del método `execute`.
- **Cambio en `src/executor.rs`:**
  Agregar los brazos correspondientes en `match &action`:
  ```rust
  OsAction::ToggleElement { target, window } => {
      self.backend.toggle_element(target, window.as_ref())
  }
  OsAction::TypeText { text, window } => {
      self.backend.type_text(text, window.as_ref())
  }
  OsAction::ClickCoordinates { x, y, button, window } => {
      self.backend.click_coordinates(*x, *y, *button, window.as_ref())
  }
  ```

---

### 3.6. `crates/orion-app` (Agente 1)
`orion-app` actúa como el integrador de alto nivel de todos los módulos. Presenta 35 discrepancias de contrato:
1. **Tipografía y Radii de `orion-theme` (`src/controls.rs`):**
   - Error: `expected f32, found Pixels` en múltiples llamadas a `px(theme.typography.size_*)` y `px(theme.radii.*)`.
   - Causa: En `orion-theme`, dichos valores ya son de tipo `gpui::Pixels`.
   - Solución: Reemplazar `px(theme.radii.sm)` por `theme.radii.sm` y `px(theme.typography.size_xs)` por `theme.typography.size_xs`.
2. **Visibilidad en `orion-net-ws` (`src/bridge.rs:25:64`):**
   - Error: `struct OrionWsConfig is private` al importar desde `orion_net_ws::client`.
   - Solución: En `orion-net-ws/src/lib.rs`, asegurar `pub use config::OrionWsConfig;` e importarlo como `use orion_net_ws::OrionWsConfig;`.
3. **Inicializador de `MicCaptureConfig` en `orion-audio-in` (`src/bridge.rs:238:22`):**
   - Error: `missing field ptt_state in initializer of MicCaptureConfig`.
   - Solución: Agregar `ptt_state: None` (o `Some(ptt_state)`) al instanciar `MicCaptureConfig`.
4. **Campos de `MoodSnapshot` en `orion-state` (`src/bridge.rs:551, 555, 556`):**
   - Error: `struct MoodSnapshot has no field named mood, override_active, last_updated`.
   - Solución: Adaptar la instanciación de `MoodSnapshot` a los campos vigentes expuestos por `orion-state`.
5. **Incompatibilidad con `orion-protocol` en Tests (`src/tests.rs:90:13`):**
   - Error: `variant VoiceServerEvent::Status has no field named latency_ms (available: sample_rate_in, sample_rate_out)`.
   - Solución: Eliminar `latency_ms` del test y utilizar los campos válidos del evento.
6. **Dependencia Faltante `serde_json` (`src/tests.rs:125, 126`):**
   - Error: `cannot find module or crate serde_json`.
   - Solución: Agregar `serde_json = { workspace = true }` bajo `[dev-dependencies]` en `crates/orion-app/Cargo.toml`.
7. **Invocación de Render de Subpaneles HUD (`src/app.rs:287, 303, 311, 323`):**
   - Error: `expected Context<WaveformPanel>, found Context<OrionHudApp>`.
   - Solución: Encapsular los paneles HUD como `Entity<T>` o `View<T>` mediante `cx.new(|_| Panel::new(...))` para vincular correctamente el contexto reactivo de GPUI.

---

## 4. Guía de Migración a `dep.workspace = true`

Para evitar divergencias de versiones en el workspace unificado, se recomienda que cada crate migre sus dependencias a la sintaxis de workspace centralizado:

### En dependencias externas:
```toml
# En lugar de:
gpui = "0.2.2"
tokio = { version = "1.43", features = ["sync", "rt"] }
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
thiserror = "2.0"
cpal = "0.18"
parking_lot = "0.12"
tracing = "0.1"

# Migrar a:
gpui = { workspace = true }
tokio = { workspace = true }
serde = { workspace = true }
serde_json = { workspace = true }
thiserror = { workspace = true }
cpal = { workspace = true }
parking_lot = { workspace = true }
tracing = { workspace = true }
```

### En dependencias internas:
```toml
# En lugar de rutas relativas redundantes:
orion-protocol = { path = "../orion-protocol" }
orion-config = { path = "../orion-config" }
orion-theme = { path = "../orion-theme" }

# Migrar a:
orion-protocol = { workspace = true }
orion-config = { workspace = true }
orion-theme = { workspace = true }
```

---

## 5. Instrucciones para el Orquestador

Para aplicar la integración definitiva una vez que los agentes apliquen las correcciones documentadas arriba:

1. ~~Reemplazar el Cargo.toml raíz~~ **Retirado.** El `Cargo.toml` raíz ya es el
   workspace definitivo; copiar encima `docs/Cargo.workspace.toml` sería una
   sobrescritura ciega (prohibida por `AGENTS.md`). Cualquier cambio del manifiesto se
   hace editándolo.
2. **Eliminar el `[workspace]` de `orion-e2e`:**
   Borrar las líneas `[workspace]` de `clients/orion-gpui/crates/orion-e2e/Cargo.toml`.
3. **Correr la suite completa de QA:**
   ```powershell
   .\clients\orion-gpui\scripts\check-all.ps1
   ```
4. **Verificar compilación global del workspace:**
   ```powershell
   cargo check --workspace --all-targets
   cargo test --workspace --no-run
   ```
