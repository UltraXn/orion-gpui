# Especificación ASDD / ODD — Panel de Configuración (`SettingsPanel`), Tema Claro/Oscuro, Audio I/O y Nuevas Capacidades (`/adhd`)

- **Fecha:** 2026-11-18
- **Rama base:** `feat/pilar3-gpui` (`HEAD` `f5f15bb`)
- **Alcance:** `clients/orion-gpui/` (`gpui = "0.2.2"`, Rust 2024)
- **Metodología:** Ideación divergente `/adhd` (Fase 1 y Fase 2) + Especificación ASDD (*Agentic Spec-Driven Development*) y ODD (*Outcome-Driven Development*) con contratos de crates Rust, criterios Gherkin y tajadas TDD atómicas (`S14`–`S22`).

---

## Sección A — Ejecución Completa del Flujo `/adhd` (Diverge & Focus)

### Nota de Pre-Vuelo y Aislamiento de Ramas (`adhd/SKILL.md`)

1. **Gate de Pre-Vuelo:** Invocación explícita de `/adhd` solicitada para un problema abierto y de alto impacto arquitectónico (diseño de superficie de configuración en vivo, conmutación de hardware de audio sin corte de sesión, sistema dual de temas Claro/Oscuro sin parches residuales y nuevas capacidades de alto apalancamiento para el operador).
2. **Verificación de herramientas en contexto de worker:** En este entorno de ejecución de worker de enjambre no está expuesta la herramienta `invoke_subagent` (solo primitivas de archivo, consola y pizarra). Siguiendo la regla explícita del brief y el invariante de aislamiento de `adhd/SKILL.md`, las 5 ramas de la Fase 1 se ejecutan como **5 tablas ortogonales estrictamente aisladas por marco cognitivo**, sin compartir supuestos entre marcos y prohibiendo las 3 respuestas de manual obvias:
   - *Respuesta obvia prohibida #1:* «Un modal genérico de preferencias con pestañas General / Audio / Apariencia que guarda en un JSON al pulsar Guardar».
   - *Respuesta obvia prohibida #2:* «Un botón de sol/luna en la esquina superior que invierte colores con un filtro CSS/HSLA».
   - *Respuesta obvia prohibida #3:* «Un desplegable simple de dispositivos de audio que reinicia toda la aplicación o reconecta el WebSocket al cambiar de micrófono».

---

### A.1 Brief

**Problema confirmado:** OrionXn vive todo el día en un monitor secundario como HUD de voz full-duplex (16 kHz entrada / 24 kHz salida) soldado a una capa de control del SO *fail-closed* y telemetría de hardware (RTX 3080 Ti con tope de fuente de 270 W).
**Reencuadre:** ¿Cómo diseñar el subsistema de configuración (`SettingsPanel`), el cambio de tema Claro/Oscuro, el enrutamiento de audio en caliente y las capacidades operativas adyacentes para que funcionen como **instrumentos de cabina de latencia cero** (verificables al instante, sin derribar enlaces activos y sin debilitar la política *deny-by-default*)?

---

### A.2 Fase 1 — Diverge (5 Marcos Cognitivos Aislados × 6 Ideas = 30 Candidatas)

> Ponderación de puntaje (`Phase 2 Score`): $\text{Score} = 0.35 \cdot N + 0.40 \cdot V + 0.25 \cdot F$, donde $N$ = Novedad (0–10), $V$ = Viabilidad en GPUI 0.2.2 / Rust (0–10), $F$ = Ajuste al producto OrionXn (0–10).

#### Marco 1: `hardware engineer` (Latencia, topología de bus, anillos lock-free, presupuesto eléctrico)

| ID | Idea (1 oración) | Racional de ingeniería de hardware | `[N V F]` | Score |
|---|---|---|---|---|
| **H1** | **Conmutación CPAL de doble búfer con preservación de anillo (`Zero-Drop Stream Swap`):** instanciar el stream del dispositivo nuevo en paralelo y validar su primer callback antes de soltar el stream anterior y reasignar el consumidor del `AudioRingBuffer`. | Evita silencios largos o pánicos cuando un driver Bluetooth/USB tarda 80 ms en negociar formato WASAPI, manteniendo intacto el túnel WebSocket. | `[N8 V9 F10]` | **8.95** |
| **H2** | **Inyección síncrona de ráfaga senoidal y loopback local en el anillo DSP (`Hardware Loopback Probe`):** botón de calibración que inyecta un chirp de 440 Hz con envolvente Hann en `AudioOutputEngine` o redirige durante 2 s el RMS/PCM del micrófono al medidor sin tocar la red. | Permite verificar físicamente auriculares, ganancia de entrada y latencia de buffer WASAPI aun con el gateway Python apagado. | `[N7 V9 F9]` | **8.30** |
| **H3** | **Atenuación automática de ganancia de captura durante reproducción activa (`Acoustic Echo Ducking`):** reducir en `-12 dB` la ganancia del `AudioCaptureProcessor` mediante un multiplicador `AtomicU32` mientras `AudioOutputEngine::is_playing()` sea verdadero y el usuario use altavoces abiertos. | Previene falsos disparos de *barge-in* por acoplamiento acústico entre altavoces de escritorio y micrófono en modo `Continuous`. | `[N8 V8 F9]` | **8.25** |
| **H4** | **Escalado automático de cadencia de sondeo y FPS de onda bajo presión térmica/eléctrica (`Thermal-Aware Tick Throttling`):** bajar el ticker de la onda de 30 FPS a 15 FPS y el poller HTTP cuando la RTX 3080 Ti supere el 92 % del tope de PSU (`gpu_psu_cap_w`). | El propio HUD no debe consumir ciclos de GPU/DWM cuando la estación está al borde del límite eléctrico configurado por el operador. | `[N7 V8 F8]` | **7.65** |
| **H5** | **Detector de saturación y piso de ruido con autocompensación (`RMS Clipping & Noise Gate`):** calcular en `orion-audio-dsp` el conteo de muestras en clipping (`|s| >= 0.99`) y exponer un umbral de compuerta de ruido (`noise_gate_db`) ajustable en `SettingsPanel`. | Filtra el zumbido de ventiladores de la GPU cuando sube de temperatura sin recortar el inicio de la voz de Nero. | `[N6 V8 F8]` | **7.30** |
| **H6** | **Sincronización del modo de tema por sensor de iluminancia HID o luminancia de captura DXGI:** muestrear 1 píxel promedio del monitor primario cada 60 s vía DXGI Desktop Duplication para conmutar `ThemeMode` automáticamente. | Ajusta el contraste percibido según la luz real de la pantalla principal sin depender de relojes fijos. *(Ver sección Traps)*. | `[N8 V3 F3]` | **4.75** |

#### Marco 2: `regulator` (Cumplimiento fail-closed, trazabilidad, no-exfiltración, pruebas deterministas)

| ID | Idea (1 oración) | Racional regulatorio y de seguridad | `[N V F]` | Score |
|---|---|---|---|---|
| **R1** | **Concesiones temporales de escritura por proceso con expiración automática (`ScopedProcessLease`):** permitir en `SettingsPanel` autorizar un ejecutable en `allowed_write_processes` solo por `15 min`, `1 h` o «1 acción», revocándolo automáticamente al expirar el reloj monotónico. | Elimina el riesgo de olvidar un proceso sensible (ej. `cmd.exe` o `code.exe`) permanentemente abierto en la lista blanca tras una sesión de depuración. | `[N8 V9 F9]` | **8.65** |
| **R2** | **Transacción de configuración con reversión automática de red (`Transactional Gateway Rebind`):** al cambiar `voice_gateway_url` o `api_url`, probar un handshake de salud con timeout de 3 s y revertir a la URL previa si falla, salvo confirmación explícita de «Forzar guardado offline». | Impide que un error de tipeo en el puerto deje al HUD permanentemente incomunicado sin ruta de retorno obvia. | `[N7 V8 F8]` | **7.65** |
| **R3** | **Auditor de contraste WCAG 2.1 en tiempo de compilación y en cambio de tema (`Runtime & Test WCAG Gate`):** validar que cada par `(texto, superficie)` de `BrandTokens::dark()` y `BrandTokens::light()` supere `>= 4.5:1` (texto) y `>= 3.0:1` (UI) antes de activar el tema. | Garantiza por contrato matemático que ninguna modificación futura de paleta introduzca texto ilegible ni parches oscuros en modo claro. | `[N6 V10 F10]` | **8.60** |
| **R4** | ** Escritura atómica de `settings.toml` con huella de exclusión de secretos (`Secret-Free Atomic Persistence`):** serializar `DesktopConfig` en `settings.toml.tmp`, verificar por inspección de cadena que no contenga `auth_token` ni credenciales en URLs, y ejecutar `rename` atómico. | Protege contra corrupción de archivo por corte de energía y certifica cero fugas de secretos en disco. | `[N5 V10 F10]` | **8.25** |
| **R5** | **Bitácora inmutable de mutaciones de política en el feed de herramientas (`Policy Mutation Audit Entry`):** cada vez que el operador edite `allowed_write_processes` o `gpu_psu_cap_w` en `SettingsPanel`, insertar una fila firmada localmente en el feed de `Automatización`. | Deja rastro visible en la línea de tiempo del HUD de cuándo y por qué cambió el perímetro de seguridad durante la sesión. | `[N7 V9 F8]` | **8.05** |
| **R6** | **Firma criptográfica Ed25519 con llave física FIDO2/WebAuthn para cada cambio en `SettingsPanel`:** exigir toque de llave USB de seguridad antes de guardar cualquier preferencia de audio o tema. | Máxima no-repudiación física para cambios de configuración. *(Ver sección Traps)*. | `[N7 V2 F2]` | **3.75** |

#### Marco 3: `game design` (Bucles de feedback, estados guardados, ergonomía de jugador, telemetría diegética)

| ID | Idea (1 oración) | Racional de diseño de juegos | `[N V F]` | Score |
|---|---|---|---|---|
| **G1** | **Perfiles de estación de 1 tecla (`Operator Loadouts`: *Coding*, *Gaming*, *Night Ops*):** slots preconfigurados en la cabecera de `SettingsPanel` que conmutan atómicamente `(mic_mode, gpu_psu_cap_w, toasts_enabled, theme_mode)` como el equipamiento de un juego táctico. | Cuando Nero pasa de programar de día (*Light*, escucha continua, toasts activos, tope 270 W) a jugar de noche (*Dark*, PTT, tope 250 W), un clic cambia toda la postura del HUD. | `[N8 V8 F8]` | **8.00** |
| **G2** | **Previsualización acústica instantánea al cambiar de voz o volumen (`Diegetic Voice Sample`):** al seleccionar `Fenrir`, `Puck`, `Kore`, `Charon` o `Aoede` o soltar el slider de volumen, reproducir un pulso tonal característico en el motor local `orion-audio-out`. | Da confirmación sensorial inmediata del nivel de salida sin esperar a que el modelo de lenguaje hable. | `[N7 V9 F8]` | **8.05** |
| **G3** | **Cajón deslizable superpuesto con teclado rápido (`Quick-Tweak Drawer` con `Ctrl+,` / `S` y cierre `Esc`):** abrir `SettingsPanel` reemplazando temporalmente la columna derecha (440 px) sin tapar la celda de voz, la telemetría GPU ni las tarjetas de aprobación urgentes. | En un HUD de segundo monitor, un modal centrado cegaría la telemetría y bloquearía aprobaciones críticas; usar la columna derecha preserva la conciencia situacional. | `[N7 V10 F10]` | **8.95** |
| **G4** | **Medidor de nivel de micrófono con zona dulce marcada (`Sweet-Spot VU Bar`):** pintar en el medidor en vivo de `SettingsPanel` tres bandas discretas (piso de ruido `< -45 dBFS`, zona óptima de reconocimiento `-35..-6 dBFS` en violeta/verde, y alerta de saturación `> -3 dBFS` en rojo). | Convierte el ajuste de ganancia de micrófono en una micro-mecánica visual clara de un vistazo. | `[N7 V9 F9]` | **8.30** |
| **G5** | **Captura interactiva de tecla Push-to-Talk (`Bind-on-Press Key Catcher`):** botón «Pulsar tecla…» en `SettingsPanel` que escucha el próximo `KeyDownEvent` válido y valida colisiones contra atajos reservados (`Esc`, `L`, `D`, `S`). | Elimina errores de tipeo al configurar `ptt_key` y previene que el usuario rompa el atajo de denegación/interrupción `Esc`. | `[N6 V9 F8]` | **7.70** |
| **G6** | **Sistema de rachas, puntos de experiencia y logros por mantener la GPU bajo 200 W:** otorgar medallas animadas en la barra superior cada hora sin picos de potencia. | Gamificación clásica de retención. *(Ver sección Traps)*. | `[N6 V7 F1]` | **5.15** |

#### Marco 4: `3am on-call` (Diagnóstico de 1 vistazo, auto-recuperación, cero páginas de alerta falsas)

| ID | Idea (1 oración) | Racional de guardia a las 3 AM | `[N V F]` | Score |
|---|---|---|---|---|
| **O1** | **Sonda de salud tri-sistema de 1 clic (`Tri-System Link Probe`):** botón y tira de estado en `SettingsPanel` que mide y desglosa por separado la latencia y estado de (1) Audio CPAL In/Out, (2) WebSocket `/ws/voice` y (3) API HTTP `/api/desktop/hud`. | Cuando algo falla a las 3 AM, distingue en `< 500 ms` si se colgó el driver de audio, el gateway de voz local (8765) o el servidor API (5050). | `[N8 V9 F9]` | **8.65** |
| **O2** | **Conmutación por error automática al dispositivo predeterminado ante desconexión física (`Hot-Unplug Auto-Fallback`):** cuando `MicCaptureHandle::has_stream_error()` o el stream de salida CPAL reporta desconexión del USB/Bluetooth, conmutar automáticamente al dispositivo predeterminado del sistema y emitir un Toast informativo sin cortar `/ws/voice`. | Si los auriculares inalámbricos se quedan sin batería en mitad de una conversación, OrionXn no queda sordo ni mudo ni requiere reiniciar la app. | `[N8 V9 F10]` | **8.95** |
| **O3** | **Inyector de Toast canario desde Configuración (`Synthetic Toast Canary`):** botón «Probar notificación» en `SettingsPanel` que dispara un toast real por la cola `ToastManager` + shim Win32 `HWND_TOPMOST` y reporta si las coordenadas físicas caen dentro del `rcWork` del monitor activo. | Verifica de inmediato que Windows Focus Assist o un cambio de DPI multimonitor no estén ocultando las tarjetas de aprobación. | `[N7 V10 F9]` | **8.70** |
| **O4** | **Indicador de deriva entre variables de entorno y `settings.toml` (`Env Override Badge`):** mostrar junto a cada control en `SettingsPanel` una insignia `ENV` cuando una variable de entorno (`ORION_GPU_PSU_CAP_W`, `VOICE_GATEWAY_URL`) esté presente al arranque y documentar qué valor gana. | Evita horas de confusión preguntándose por qué un valor editado antes no coincidía con el entorno de lanzamiento del proceso. | `[N8 V8 F8]` | **8.00** |
| **O5** | **Botón de pánico «Revocar escrituras y forzar Dry-Run» (`Emergency Lockdown Toggle`):** acción de 1 clic en `SettingsPanel` que vacía `allowed_write_processes`, fuerza modo simulación (`DryRun`) y deniega toda aprobación pendiente. | Cortafuegos humano instantáneo si un prompt o herramienta empieza a comportarse de forma errática. | `[N7 V9 F9]` | **8.30** |
| **O6** | **Reinicio automático en bucle de los servicios Python locales mediante `taskkill /F /IM python.exe` desde el cliente Rust cuando falle un ping:** matar procesos Python del host desde la UI cada vez que `/api/desktop/hud` dé timeout. | Intento agresivo de auto-reparación. *(Ver sección Traps)*. | `[N6 V4 F1]` | **3.95** |

#### Marco 5: `biology` [Wild Frame] (Reflejos espinales, homeostasis fotópica, habituación sináptica, inmunidad)

| ID | Idea (1 oración) | Racional biológico | `[N V F]` | Score |
|---|---|---|---|---|
| **B1** | **Arco reflejo espinal para corte de audio y denegación sin esperar al cerebro (`Spinal Reflex Loop`):** procesar `Esc`, `Mute`, cambio de volumen y revocación de procesos en el hilo nativo con latencia `< 5 ms` mediante atómicos, incluso si el runtime Tokio o el socket de red están saturados. | En biología, retirar la mano del fuego ocurre en la médula espinal antes de llegar a la corteza cerebral; los controles de seguridad y audio de `SettingsPanel` nunca deben bloquearse en I/O. | `[N7 V10 F10]` | **8.95** |
| **B2** | **Homeostasis fotópica/escotópica sin deslumbramiento (`Photopic/Scotopic Contrast Homeostasis`):** diseñar la paleta `BrandTokens::light()` con lienzo gris piedra fría (`#F4F4F6`) y celdas blanco puro (`#FFFFFF`) con texto `#161616` y acento `#6136A1`, evitando tanto el deslumbramiento de un lienzo `#FFFFFF` plano como cualquier parche `#0A0A0A` heredado del modo escotópico (oscuro). | La retina humana adapta su ganancia según la luminancia periférica; un parche negro residual en modo claro (o blanco puro sin jerarquía de celdas) rompe la adaptación macular. | `[N7 V10 F10]` | **8.95** |
| **B3** | **Habituación sináptica a alertas repetitivas con memoria de pico (`Synaptic Habituation & Peak Hold`):** mantener el cooldown de 5 min en toasts de pico de potencia, pero mostrar una marca de retención de pico máximo de sesión (`Peak Hold W`) en el control de tope de PSU de `SettingsPanel`. | Los receptores sensoriales se habitúan al estímulo constante pero conservan sensibilización ante el umbral máximo alcanzado para que el operador ajuste su tope con datos reales. | `[N8 V9 F8]` | **8.35** |
| **B4** | **Selección clonal de procesos candidatos desde acciones bloqueadas (`Clonal Blocked-Process Suggestion`):** cuando una acción de escritura del SO es bloqueada porque el proceso destino no está en `allowed_write_processes`, mostrar ese ejecutable en `SettingsPanel` como candidato bloqueado reciente para autorizarlo con 1 clic (con lease temporal) sin tipear su nombre. | El sistema inmune adapta sus receptores a partir de los antígenos reales que tocaron la barrera, en vez de adivinar nombres de ejecutables de memoria. | `[N9 V8 F9]` | **8.60** |
| **B5** | **Respiración metabólica del intervalo de polling (`Metabolic Poll Scaling`):** permitir en `SettingsPanel` un modo adaptativo que mantenga `hud_poll_interval_ms` en `2500 ms` durante actividad de voz/herramientas y lo relaje a `10000 ms` tras 5 min de silencio e inactividad. | Reduce el metabolismo basal de red y CPU cuando el organismo está en reposo, despertando en el primer frame de audio o tecla. | `[N8 V8 F7]` | **7.75** |
| **B6** | **Apoptosis de configuración (autodestrucción de `settings.toml` cada 24 horas para obligar a reconfigurar desde cero):** borrar el archivo de preferencias diariamente como renovación celular. | Evita acumulación de configuración vieja a costa de destruir la experiencia del usuario. *(Ver sección Traps)*. | `[N8 V9 F0]` | **6.40** |

---

### A.3 Fase 2 — Wide Set Agrupado por Ángulo Subyacente (5 Clusters)

#### Cluster 1 — *Conmutación de hardware en caliente sin derribar el túnel* (`Zero-Drop Hardware Reflexes`)
- **H1** `[N8 V9 F10]` (`8.95`): Conmutación CPAL de doble búfer (`Zero-Drop Stream Swap`) en `< 150 ms` sin cerrar `/ws/voice`.
- **O2** `[N8 V9 F10]` (`8.95`): Fallback automático al dispositivo del sistema ante desconexión física USB/BT (`Hot-Unplug Auto-Fallback`).
- **B1** `[N7 V10 F10]` (`8.95`): Arco reflejo espinal por atómicos (`AtomicU32`/`AtomicBool`) para ganancia, volumen y mute con latencia `< 5 ms`.
- **H2** `[N7 V9 F9]` (`8.30`): Sonda local de calibración acústica (`Hardware Loopback Probe` / ráfaga 440 Hz sin red).
- **H3** `[N8 V8 F9]` (`8.25`): Atenuación acústica automática de ganancia de micro durante habla de OrionXn (`Acoustic Echo Ducking`).
- **H5** `[N6 V8 F8]` (`7.30`): Detector de clipping y compuerta de piso de ruido (`RMS Clipping & Noise Gate`).

#### Cluster 2 — *Gobernanza fail-closed con alcance temporal y prueba auditable* (`Scoped & Provable Policy`)
- **R1** `[N8 V9 F9]` (`8.65`): Concesiones temporales de escritura por proceso con expiración automática (`ScopedProcessLease`).
- **B4** `[N9 V8 F9]` (`8.60`): Sugerencia clonal de ejecutables bloqueados recientes para autorización acotada (`Clonal Blocked-Process Suggestion`).
- **O5** `[N7 V9 F9]` (`8.30`): Botón de bloqueo de emergencia (`Emergency Lockdown`: vacía procesos permitidos y fuerza `DryRun`).
- **R4** `[N5 V10 F10]` (`8.25`): Persistencia atómica en `settings.toml` con garantía de cero serialización de `auth_token`.
- **R5** `[N7 V9 F8]` (`8.05`): Bitácora auditable de cambios de política en el feed de `Automatización`.

#### Cluster 3 — *Homeostasis visual dual-canon y ergonomía periférica sin bloqueo* (`Homeostatic & Peripheral UI`)
- **G3** `[N7 V10 F10]` (`8.95`): Panel de configuración acoplado en la columna derecha (440 px) sin tapar voz, telemetría ni tarjeta de aprobación.
- **B2** `[N7 V10 F10]` (`8.95`): Homeostasis fotópica/escotópica (`ThemeMode::Dark | Light`) con 0 parches oscuros y sincronización de toasts.
- **R3** `[N6 V10 F10]` (`8.60`): Gate matemático WCAG 2.1 AA (`>= 4.5:1` texto, `>= 3.0:1` UI) para todos los tokens en ambos temas.
- **G4** `[N7 V9 F9]` (`8.30`): Medidor de micrófono en vivo con banda de zona óptima (`Sweet-Spot VU Bar`).
- **G2** `[N7 V9 F8]` (`8.05`): Muestra tonal diegética al cambiar volumen o voz (`Diegetic Voice Sample`).
- **G1** `[N8 V8 F8]` (`8.00`): Perfiles rápidos de estación (`Operator Loadouts`).
- **G5** `[N6 V9 F8]` (`7.70`): Captura interactiva de tecla PTT con validación de colisiones (`Bind-on-Press Key Catcher`).

#### Cluster 4 — *Autodiagnóstico de 1 clic y resiliencia de madrugada* (`Self-Diagnosing Runtime`)
- **O3** `[N7 V10 F9]` (`8.70`): Inyector de Toast canario desde `SettingsPanel` (`Synthetic Toast Canary`).
- **O1** `[N8 V9 F9]` (`8.65`): Sonda de salud tri-sistema de 1 clic (`Tri-System Link Probe`: Audio CPAL + WS 8765 + HTTP 5050).
- **B3** `[N8 V9 F8]` (`8.35`): Marca de retención de pico máximo de potencia (`Peak Hold W`) junto al control de tope de PSU.
- **O4** `[N8 V8 F8]` (`8.00`): Indicador de precedencia `ENV` vs `settings.toml` (`Env Override Badge`).
- **R2** `[N7 V8 F8]` (`7.65`): Rebind transaccional de URLs de gateway con prueba previa de salud.
- **B5** `[N8 V8 F7]` (`7.75`): Escalado metabólico del intervalo de polling en reposo (`Metabolic Poll Scaling`).
- **H4** `[N7 V8 F8]` (`7.65`): Reducción térmica de FPS bajo sobrecarga de PSU.

#### Cluster 5 — *Descartes por sobre-ingeniería o fricción hostil* (`Rejected / Trap Plays`)
- **B6** `[N8 V9 F0]` (`6.40`), **G6** `[N6 V7 F1]` (`5.15`), **H6** `[N8 V3 F3]` (`4.75`), **O6** `[N6 V4 F1]` (`3.95`), **R6** `[N7 V2 F2]` (`3.75`).

---

### A.4 Converge — Shortlist y Registro Explícito de Trampas (*Traps*)

#### Shortlist de Ideas Seleccionadas (4 Candidatas)

1. **Integrada en Spec #1 (`SettingsPanel` Core) — `G3 + B2 + R3 + R4 + O3` (Score compuesto `8.83`):** Panel de Configuración en columna derecha (440 px, sin ocultar aprobaciones ni telemetría), motor de temas `ThemeMode::Dark | Light` con verificación matemática WCAG AA y sincronización de toasts, persistencia atómica `settings.toml` sin secretos y botón de Toast Canario.
2. **★ Sobreviviente #1 (Spec #2) — `H1 + O2 + H2 + G4` (`Score 8.95`): Conmutador Acústico Resiliente con Hot-Swap `< 150 ms`, Auto-Fallback ante desconexión USB/Bluetooth y Sonda de Calibración Síncrona.** No obvia porque separa la vida de la sesión de voz (`/ws/voice` y `AudioRingBuffer`) de la vida efímera del handle físico `cpal::Stream`.
3. **★ Sobreviviente #2 (Spec #3) — `R1 + B4 + O5 + R5` (`Score 8.65`): Concesiones Temporales de Escritura del SO (`ScopedProcessLease`) con Sugerencia Clonal de Bloqueados y Botón de Bloqueo de Emergencia.** Transforma una lista estática y peligrosa (`allowed_write_processes`) en permisos acotados en el tiempo con revocación automática *fail-closed*.
4. **★ Sobreviviente #3 (Spec #4) — `O1 + H3 + B3` (`Score 8.60`): Sonda de Salud Tri-Sistema de 1 Clic (`Tri-System Link Probe`), Atenuación Acústica Anti-Eco (`Acoustic Echo Ducking`) y Retención de Pico Eléctrico (`Peak Hold W`).** Une diagnóstico instantáneo de los 3 subsistemas con protección acústica de bucle abierto y memoria del pico real de vatios.

#### Trampas Detectadas (*Traps* — Excluidas con Razón de 1 Línea)

| Trampa | Razón de exclusión en 1 línea |
|---|---|
| **Trap 1 — Acción rápida «Limitar a 220 W» en picos o toasts** | Prohibida expresamente por canon de producto (`PLAN-opus-hud-v2.md` / `view.rs`): acopla notificaciones efímeras con mutaciones de hardware no solicitadas. |
| **Trap 2 — Modal centrado con backdrop oscuro para `SettingsPanel`** | Ciega la telemetría de la RTX 3080 Ti, oculta la onda de voz y tapa tarjetas de aprobación de 60 s en un HUD diseñado para leerse de reojo. |
| **Trap 3 — Invertir colores automáticamente en Modo Claro (`1.0 - luminance`)** | Destruye el contraste WCAG de los colores de estado (`#3DD68C` y `#F5A524` caen a `< 2.2:1` sobre blanco) y viola el Manual de Marca §3.5/§4.3. |
| **Trap 4 — H6 (Auto-tema por captura DXGI del monitor primario)** | Introduce permisos invasivos de captura de pantalla, consumo de GPU innecesario y parpadeos histéricos al abrir ventanas blancas/oscuras en el otro monitor. |
| **Trap 5 — O6 (`taskkill /F /IM python.exe` desde el cliente Rust)** | Matar procesos Python a ciegas desde el HUD puede destruir entrenamientos CUDA, scripts de migración o agentes de Nero ajenos a `voice_gateway.py`. |
| **Trap 6 — R6 (Exigir llave física FIDO2 para cambiar volumen o tema)** | Fricción absurda para un asistente personal de un solo operador; convierte ajustes cotidianos de 1 segundo en una ceremonia burocrática. |
| **Trap 7 — G6 / B6 (Gamificación con medallas o borrado diario de config)** | Ruido visual que viola el principio de marca #3 («Calma por defecto») o pérdida deliberada de estado del operador. |
| **Trap 8 — Recrear `OrionWsClient` al cambiar de micrófono o altavoz** | Corta el turno de Gemini Live en curso, pierde el contexto de audio en vuelo y añade `> 1.5 s` de reconexión innecesaria. |

---

### A.5 Focus — Profundización del Top 3 Sobreviviente

#### Focus #1 — ★ Conmutador Acústico Resiliente con Hot-Swap `< 150 ms`, Auto-Fallback USB/BT y Sonda Síncrona (`H1 + O2 + H2`)

- ** funcionamiento (Sketch):** En lugar de acoplar el bucle de envío WebSocket a un único `MicCaptureHandle` fijo creado al arrancar `AppBridge`, el subsistema de entrada introduce un `SwappableMicSession` gobernado por un canal de control no bloqueante, mientras que `AudioOutputEngine` incorpora `rebind_output_device(device_name: Option<String>)`. Cuando el operador elige otro micrófono o altavoz en `SettingsPanel`, el hilo de audio construye primero el nuevo `cpal::Stream` (validando su configuración nativa de frecuencia y canales) y, solo tras confirmar `stream.play()`, redirige el productor hacia el mismo canal `AudioInSender` o migra el consumidor del `Arc<AudioRingBuffer>` existente sin descartar los bytes PCM de 24 kHz en cola. Si un dispositivo USB o Bluetooth activo dispara `stream_error` por desconexión física, un vigía de 250 ms detecta el flanco de error, conmuta automáticamente a `None` (*Predeterminado del sistema*), actualiza el estado visible y emite un toast informativo sin cerrar `/ws/voice`. Además, el botón de prueba local inyecta una ráfaga senoidal de 440 Hz (250 ms, envolvente Hann) directamente en `AudioOutputEngine::push_pcm24k` para verificar salida física en `< 10 ms` aun sin red.
- **Riesgo estructural (*Load-bearing risk*):** Los drivers WASAPI en Windows pueden bloquear `build_input_stream` / `build_output_stream` hasta 80–120 ms o fallar si otro proceso retiene el dispositivo en modo exclusivo; por tanto, el hot-swap NUNCA debe ejecutarse en el hilo UI de GPUI ni manteniendo bloqueado el `Mutex<PlaybackConverter>` durante la apertura del dispositivo.
- **Primer paso concreto en Rust/GPUI:** Implementar `list_output_devices() -> Result<Vec<AudioDeviceInfo>, AudioOutError>` y `AudioOutputEngine::rebind_device(&mut self, device_name: Option<String>) -> Result<AudioDeviceInfo, AudioOutError>` en `crates/orion-audio-out/src/engine.rs`, reutilizando el `Arc<AudioRingBuffer>` y el `Arc<AtomicU32>` de volumen existentes.
- **Ideas hijas (Variaciones y desbloqueos):**
  1. *Pre-calentamiento en hover:* consultar `default_input_config()` al abrir el desplegable de dispositivos para marcar con advertencia ámbar los dispositivos desconectados o en uso exclusivo antes del clic.
  2. *Persistencia de par preferido + respaldo:* guardar el último dispositivo nombrado válido para reconectarlo cuando vuelva a enchufarse el auricular USB.
  3. *Loopback de micrófono de 2 segundos:* botón «Escuchar mi micro (2 s)» que reenvía los chunks de 16 kHz capturados (reescalados a 24 kHz) al `AudioOutputEngine` local para auditar ruidos de roce o saturación.
  4. *Telemetría de salud del stream en UI:* mostrar tasa de muestreo real negociada (`48 kHz · 2 ch -> 16 kHz mono`) y contador de `dropped_chunks` debajo del selector.

#### Focus #2 — ★ Concesiones Temporales de Escritura del SO con Sugerencia Clonal y Bloqueo de Emergencia (`R1 + B4 + O5`)

- **Funcionamiento (Sketch):** Hoy `DesktopConfig.allowed_write_processes` es un `Vec<String>` estático que permanece abierto indefinidamente hasta reiniciar o editar variables de entorno. Esta capacidad introduce `ProcessWriteLease { process: String, expires_at: Option<Instant>, remaining_uses: Option<u32> }` dentro de `ActionSafetyPolicy` y `OrionHudStore`. Desde `SettingsPanel`, el operador puede agregar un ejecutable normalizado (ej. `notepad.exe`) eligiendo su alcance: *Sesión*, *15 min*, *1 hora* o *1 sola ejecución*. En cada evaluación de `ActionSafetyPolicy::evaluate`, las concesiones vencidas se purgan de forma determinista (*fail-closed*) antes de decidir si la acción de escritura se permite o se bloquea. Si una acción fue bloqueada recientemente porque el proceso destino no estaba autorizado, el nombre del proceso aparece en una bandeja de «Bloqueados recientes» dentro de `SettingsPanel` para que el operador pueda otorgarle un lease de 15 min con un solo clic en lugar de tipear el binario manualmente. Finalmente, un botón rojo «Bloqueo de emergencia (Dry-Run)» revoca al instante todos los leases activos y fuerza el modo simulación.
- **Riesgo estructural (*Load-bearing risk*):** Condición de carrera entre la expiración del lease por tiempo (`Instant`) y una tarjeta de aprobación de 60 s ya emitida: al resolver la tarjeta (`ConfirmOsAction`), el ejecutor DEBE revalidar que el proceso destino siga autorizado en el instante de ejecución (`now`), nunca solo en el instante de encolado.
- **Primer paso concreto en Rust/GPUI:** Añadir `ProcessLease` y `evaluate_at(action, now: Instant)` en `crates/orion-os-actions/src/policy.rs` con tests unitarios deterministas de expiración por tiempo y por conteo de usos.
- **Ideas hijas (Variaciones y desbloqueos):**
  1. *Lease de 1 uso («One-Shot Write»):* ideal para permitir que OrionXn pegue un bloque de código en un editor una sola vez y cierre la puerta inmediatamente después.
  2. *Contador regresivo visible en cada chip de proceso:* mostrar `notepad.exe · 14:22` en `Geist Mono` dentro de `SettingsPanel`.
  3. *Filtro estricto de nombres de imagen:* rechazar cualquier entrada con separadores de ruta (`/`, `\`), comodines (`*`, `?`) o ejecutables críticos prohibidos (`powershell.exe`, `cmd.exe`, `regedit.exe`) salvo confirmación reforzada con `ArmGate` de 600 ms.
  4. *Registro auditable en pestaña Automatización:* emitir un evento `ToolEventEntry` local cada vez que un lease se otorga, vence o se revoca manualmente.

#### Focus #3 — ★ Sonda de Salud Tri-Sistema de 1 Clic, Atenuación Acústica Anti-Eco y Retención de Pico Eléctrico (`O1 + H3 + B3`)

- **Funcionamiento (Sketch):** Conecta los tres subsistemas de OrionXn (Voz Local, Control/Telemetría Local y Nodo API/OCI) en una tira de diagnóstico accionable dentro de `SettingsPanel` combinada con protección acústica y eléctrica en tiempo real. Al pulsar «Verificar enlaces» (o al abrir `SettingsPanel`), `AppBridge` ejecuta en paralelo una sonda no bloqueante: (1) verifica estado de streams CPAL (`!has_stream_error()`, latencia de buffer y canales), (2) mide el RTT de ping/estado del WebSocket `/ws/voice` y (3) realiza un `GET /api/desktop/hud` cronometrado hacia `api_url`, presentando tres insignias con latencia en `ms` y diagnóstico específico (ej. conflicto de puerto HTTP vs gateway caído). En el plano acústico, activa la opción `echo_ducking_enabled` que atenúa la ganancia del micrófono en `-12 dB` mientras `AudioOutputEngine::is_playing()` está activo en modo `Continuous`, suprimiendo auto-interrupciones por eco de altavoces. En el plano eléctrico, el control de `gpu_psu_cap_w` muestra una marca de **Pico Máximo de Sesión (`Peak Hold W`)** registrada por `OrionHudStore` para que el operador ajuste su tope de 270 W sabiendo exactamente cuál fue la excursión máxima real de su RTX 3080 Ti.
- **Riesgo estructural (*Load-bearing risk*):** La atenuación acústica (`echo_ducking`) no debe impedir un *barge-in* legítimo cuando el usuario habla fuerte cerca del micrófono; por ello, la atenuación debe ser un factor multiplicativo (`0.25`, `-12 dB`) sobre la señal antes del detector de voz y nunca un `Muted` absoluto, liberándose en `< 50 ms` tras `flush()` o fin de locución.
- **Primer paso concreto en Rust/GPUI:** Agregar `mic_gain_bits: Arc<AtomicU32>` y `ducking_active: Arc<AtomicBool>` en `AudioCaptureProcessor` (`crates/orion-audio-in/src/processor.rs`) y `peak_power_watts_session: f32` en `OrionHudStore` (`crates/orion-state/src/store.rs`).
- **Ideas hijas (Variaciones y desbloqueos):**
  1. *Detección automática de auriculares vs altavoces:* desactivar `echo_ducking` por defecto cuando el nombre del dispositivo de salida contenga `"Headphones"` / `"Auriculares"` / `"Headset"`.
  2. *Marca visual de Peak Hold en el slider de PSU:* dibujar una línea vertical ámbar/roja en la barra de ajuste de vatios indicando el pico máximo observado en la sesión.
  3. *Botón «Reiniciar pico de sesión»:* pone a cero `peak_power_watts_session` tras cambiar de juego o carga de trabajo CUDA.
  4. *Diagnóstico de puerto cruzado:* si el usuario pone por error `ws://127.0.0.1:5050` en `voice_gateway_url`, la sonda tri-sistema reutiliza `is_non_gateway_http_error` y sugiere el puerto `8765`.

---

### A.6 Provocation (Wildcard Direction)

> **¿Y si el HUD tuviera un «Modo Reflejo Autónomo» cuando el gateway Python o la red caen?**
> Hoy, cuando `voice_gateway.py` (8765) y el API (5050) están apagados, el HUD sigue midiendo la RTX 3080 Ti y capturando el RMS del micrófono localmente. Si añadimos un detector acústico determinista de doble palmada o doble toque de `Space` en Rust puro (`orion-audio-dsp`), el operador podría silenciar alarmas, alternar el tema Claro/Oscuro o disparar el Bloqueo de Emergencia sin tocar el ratón y con **0 % de dependencia de Python o de un LLM**.

---

## Sección B — Spec ASDD/ODD #1: Panel de Settings de OrionXn (`SettingsPanel`)

### B.1 Resultados Medibles ODD (Outcome-Driven Development)

| ID ODD | Resultado medible del sistema | Métrica / Umbral de aceptación | Método de verificación |
|---|---|---|---|
| **ODD-SET-01** | Conmutación en caliente (*hot-swap*) de dispositivo de entrada (16 kHz) o salida (24 kHz) sin caída de sesión de voz. | Latencia de cambio `< 150 ms` (p99); `0` desconexiones del WebSocket `/ws/voice`; `0` pánicos en entornos sin micrófono o sin altavoces. | Test de integración con reloj monotónico en `orion-audio-in` / `orion-audio-out` y test de puente en `orion-app`. |
| **ODD-SET-02** | Alternancia instantánea entre `ThemeMode::Dark` y `ThemeMode::Light` en HUD principal y ventanas de Toasts. | Cambio completo en `1 frame` (`< 16 ms`); `100 %` de pares texto/superficie cumplen WCAG 2.1 AA (`>= 4.5:1` texto normal, `>= 3.0:1` bordes/controles, `>= 7.0:1` para `accent_text`); **0 parches oscuros** (`#020202`, `#0A0A0A`, `#161616`) presentes en superficies cuando `ThemeMode::Light` está activo. | Suite de tests `brand_light_contrast_thresholds_per_wcag_aa`, `light_theme_has_zero_dark_surface_patches` e inspección visual con Sirius CDP / captura. |
| **ODD-SET-03** | Persistencia atómica y segura de configuración de escritorio en `settings.toml`. | Escritura `< 10 ms` vía archivo temporal + `rename`; `0` bytes de `auth_token` o queries secretas en disco (`100 %` redactado/omitido); recarga idempotente al reiniciar. | Test unitario `settings_toml_roundtrip_never_persists_secrets` y prueba de corrupción simulada. |
| **ODD-SET-04** | Paridad bilingüe total (ES/EN) en todas las etiquetas, descripciones, tooltips y estados de `SettingsPanel`. | `100 %` de claves nuevas en `I18nKey` con traducción simétrica ES/EN; `0` ocurrencias de `"Orion"` sin `"Xn"`. | Tests existentes `test_exhaustive_i18n_symmetric_parity` y `no_visible_string_says_plain_orion`. |

---

### B.2 Especificación Dual-Canon: Modo Oscuro (`ThemeMode::Dark`) y Modo Claro (`ThemeMode::Light`)

#### 1. Modelo de Modo de Tema (`ThemeMode`)

Se introduce el enum `ThemeMode` en `orion-config` (para serialización en `DesktopConfig` / `settings.toml`) y su resolución en `orion-theme`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}
```

- **Atajo y acceso:** Botón de engrane (`HudIcon::Settings`) en el extremo derecho de la barra superior (`52 px`) + atajo de teclado `S` (o `Ctrl+,`), y selector segmentado `Oscuro` / `Claro` (`Dark` / `Light`) dentro de `SettingsPanel`.
- **Ubicación geométrica de `SettingsPanel`:** Cuando `is_settings_open == true`, el panel de configuración ocupa la columna derecha del bento (`440 px` de ancho, debajo de cualquier tarjeta de aprobación activa `ApprovalCard`, reemplazando la vista de pestañas `ToolsAndOsConsole` mientras esté abierto, y cerrándose con `Esc` si no hay aprobación pendiente o con el botón `✕`). Así **nunca tapa** la tarjeta de aprobación humana de 60 s, ni la celda de voz, ni la telemetría de la RTX 3080 Ti.

#### 2. Tabla Comparativa de Tokens: Canon Oscuro vs Canon Claro (`MANUAL-DE-MARCA.md` §3.2, §3.5, §4.1, §4.3)

> **Por qué los colores de estado (`ok`, `warn`, `bad`) y `accent_text` cambian en Modo Claro:**
> En el canon oscuro, el texto violeta usa Lavanda `#B993FF` (contraste `8.18:1` sobre `#0A0A0A`), y los estados usan `#3DD68C` (`10.55:1`), `#F5A524` (`9.70:1`) y `#F04E5E` (`5.62:1`). Sobre blanco `#FFFFFF` o superficie elevada clara `#EAECEF`, Lavanda `#B993FF` cae a `2.18:1` y Verde `#3DD68C` cae a `1.76:1` (fallo severo WCAG AA). Por tanto, `BrandTokens::light()` aplica los equivalentes profundos del Manual de Marca (`#6136A1` para texto violeta con `8.23:1` sobre blanco, y tonos semánticos profundos para estados) garantizando `>= 4.5:1` en toda superficie clara.

| Token Semántico (`OrionTheme` / `BrandTokens`) | Canon Oscuro (`ThemeMode::Dark`) | Contraste Oscuro (sobre `cell` / `elevated`) | Canon Claro (`ThemeMode::Light`) | Contraste Claro (sobre `cell #FFFFFF` / `elevated #EAECEF`) | Uso en el HUD y Toasts |
|---|---|---|---|---|---|
| `canvas` | `#020202` | Base | `#F4F4F6` | Base | Lienzo general de la ventana y fondo de la barra superior |
| `cell` | `#0A0A0A` | `1.04:1` vs canvas | `#FFFFFF` | `1.10:1` vs canvas | Superficie de celdas bento (Voz, GPU, Transcripción, Ánimo, Consola, Toast body) |
| `elevated` | `#161616` | Base elevada | `#EAECEF` | Base elevada | Tarjeta de aprobación, controles activos, cabeceras de toast, teclas `kbd`, hover |
| `track` | `#262626` | Pista sobre celda | `#D4D4D8` | Pista sobre celda (`1.47:1` relleno) | Pistas de barras de potencia, temperatura, segmentos de ánimo vacíos y sliders |
| `line` | `#2A2A2A` | Divisor 1 px | `#D4D4D8` | Divisor 1 px | Divisores bento de 1 px, bordes de botones secundarios, bordes de celdas y toasts |
| `line_soft` | `#1C1A1F` | Divisor interno sutil | `#E4E4E8` | Divisor interno sutil | Separadores horizontales entre filas de herramientas y filas de `SettingsPanel` |
| `dim_decor` | `#55535A` | `2.61:1` (decorativo) | `#8A8A8E` | `3.46:1` sobre `#FFFFFF` | Marcas de esquina de 5 px (chaflán) y línea discontinua del tope de 270 W |
| `fg` | `#E6E6E6` | **15.86:1** / **14.33:1** | `#161616` | **18.10:1** / **15.29:1** | Texto primario, cifras principales, títulos de celda y etiquetas activas |
| `muted` | `#8A8A8E` | **5.76:1** / **5.26:1** | `#55535A` | **7.58:1** / **6.40:1** | Texto secundario, unidades, marcas de tiempo, encabezados en mayúsculas |
| `violet` (`accent`) | `#8C4AF0` | `4.10:1` (formas/botones) | `#8C4AF0` | `4.82:1` con `#FFFFFF` | Botón primario («Aprobar»), subrayado de pestaña activa, barra de onda, foco |
| `on_violet` | `#FFFFFF` | **4.82:1** sobre `#8C4AF0` | `#FFFFFF` | **4.82:1** sobre `#8C4AF0` | Texto e íconos sobre botón primario violeta `#8C4AF0` |
| `violet_deep` | `#6136A1` | **8.23:1** con `#FFFFFF` | `#6136A1` | **8.23:1** / **6.95:1** | Degradado inferior de onda, estado presionado y texto violeta en Modo Claro |
| `accent_text` | `#B993FF` (Lavanda) | **8.18:1** / **7.39:1** | `#6136A1` (Violeta prof.) | **8.23:1** / **6.95:1** | Cifra clave de potencia, etiqueta de hablante «OrionXn», chips activos de voz |
| `ok` | `#3DD68C` | **10.55:1** / **9.53:1** | `#15803D` | **5.14:1** / **4.51:1** | Estado conectado, dentro del tope, herramienta ejecutada |
| `warn` | `#F5A524` | **9.70:1** / **8.76:1** | `#B45309` | **5.02:1** / **4.50:1** | Estado reconectando, modo simulación (`dry-run`), cerca del tope |
| `bad` | `#F04E5E` | **5.62:1** / **5.08:1** | `#C81E3A` | **5.89:1** / **4.98:1** | Bloqueado por política, sobre el tope de 270 W, botón «Interrumpir», error |

#### 3. Regla de Cero Parches Oscuros en Modo Claro

1. **Prohibición de colores hexadecimales literales en vistas:** Ningún panel (`orion-app`, `orion-hud-waveform`, `orion-hud-telemetry`, `orion-hud-mood`, `orion-hud-tools`, `orion-hud-toast`) puede invocar `Color::from_hex(0x0A0A0A)`, `0x161616`, `0x1C1A1F` ni `0x2A2A2A` directamente en su método `render`. Todo color debe fluir de `theme.<accesor>()` o `brand.<accesor>()`.
2. **Activos de marca por tema (`MANUAL-DE-MARCA.md` §3.2 y §3.5):**
   - `ThemeMode::Dark`:
     - Barra superior: `docs/brand/kit/orionxn-lockup-horizontal-dark.svg` (anillo plata `#E6E6E6`, wordmark plata, X violeta `#8C4AF0`).
     - Símbolo `>= 24 px`: `docs/brand/kit/orionxn-symbol.svg`.
   - `ThemeMode::Light`:
     - Barra superior: `docs/brand/kit/orionxn-lockup-horizontal-light.svg` (anillo `#161616`, wordmark `#161616`, X violeta `#8C4AF0`).
     - Símbolo `>= 24 px`: `docs/brand/kit/orionxn-symbol-light-bg.svg`.
   - Ambos lockups se cachean en `OnceLock<Arc<Image>>` separados (`cached_lockup_image(mode: ThemeMode)`) para que cambiar de tema nunca re-aloje ni re-parseé el SVG por frame.
3. **Sincronización de Toasts (`ToastManager` + `orion-hud-toast`):**
   - `ToastManager` almacena `brand_tokens: BrandTokens` (actualizado vía `toast_manager.set_brand_tokens(BrandTokens::for_mode(mode), cx)`).
   - Al alternar `ThemeMode`, `OrionHudApp` actualiza `self.theme = OrionTheme::for_mode(mode, fonts_loaded)`, `self.brand_tokens = BrandTokens::for_mode(mode)`, propaga `set_theme(self.theme)` a `waveform_panel`, `telemetry_panel`, `mood_panel` y `tools_console`, y notifica a cada ventana popup activa en `ToastManager` para que se repinte en el mismo frame.

---

### B.3 Entrada y Salida de Audio (`cpal` + `orion-audio-in` + `orion-audio-out`)

#### 1. Enumeración y Selección de Dispositivos

- **Entrada (Micrófono — 16 kHz PCM mono hacia `/ws/voice`):**
  - Usa `orion_audio_in::list_input_devices() -> Result<Vec<AudioDeviceInfo>, AudioInError>`.
  - La primera opción del selector es siempre `Predeterminado del sistema` / `System default` (`DesktopConfig.audio_device = None`), mostrando entre paréntesis el nombre del dispositivo marcado con `is_default == true`.
  - Si el dispositivo persistido en `settings.toml` no está conectado al iniciar o durante un cambio, el selector lo muestra como `«<nombre> (Desconectado — usando predeterminado)»` en tono `warn` y captura desde el dispositivo por defecto sin pánico.
- **Salida (Altavoces / Auriculares — 24 kHz PCM mono desde `/ws/voice`):**
  - Se añade `orion_audio_out::list_output_devices() -> Result<Vec<AudioOutputDeviceInfo>, AudioOutError>` en `crates/orion-audio-out/src/device.rs` con la misma estructura resiliente que `orion-audio-in`.
  - La primera opción es `Predeterminado del sistema` / `System default` (`DesktopConfig.audio_output_device = None`).

#### 2. Arquitectura de Hot-Swap en `< 150 ms` sin Caída de WebSocket

```
[SettingsPanel UI]
   │ BridgeCommand::SelectAudioInput(Option<String>)
   │ BridgeCommand::SelectAudioOutput(Option<String>)
   ▼
[AppBridge Command Loop (no-await on network)]
   ├──► Input Swap: construye nuevo MicCaptureHandle (16 kHz) ──► enlaza al AudioInSender existente
   │    (OrionWsClient sigue conectado en ws://127.0.0.1:8765/ws/voice sin interrupción)
   └──► Output Swap: AudioOutputEngine::rebind_device(Option<String>)
        (Preserva Arc<AudioRingBuffer>, AtomicU32 volume y AtomicBool muted; recrea solo cpal::Stream)
```

- **Invariante de continuidad WebSocket:** Cambiar `audio_device` o `audio_output_device` **jamás** envía `Shutdown` ni recrea `OrionWsClient`. El bucle que drena `AudioInReceiver` hacia `ws_handle.try_send_audio(chunk.pcm16_16k)` recibe los chunks del nuevo stream a través de un receptor conmutable (`SwappableAudioInReceiver`) o re-enlazando el `AudioInSender` compartido al nuevo `AudioCaptureProcessor`.
- **Invariante de salida 24 kHz:** `AudioOutputEngine::rebind_device` abre el nuevo `cpal::Stream` de salida, actualiza `PlaybackConverter` a la nueva `sample_rate` del hardware (`48000`, `44100`, etc.) bajo el lock corto de `self.converter`, ajusta la capacidad efectiva del `AudioRingBuffer` si la frecuencia subió, y reemplaza `self._stream` soltando el stream viejo. Tiempo total en hardware WASAPI estándar: `25–90 ms` (`< 150 ms` p99).

#### 3. Ganancia de Micrófono, Volumen de Salida, Medidores en Vivo y Tono de Prueba

- **Ganancia de entrada (`mic_gain`):**
  - Campo en `DesktopConfig`: `pub mic_gain: f32` (rango `0.0..=2.0`, por defecto `1.0` = `100 %` / `0 dB`).
  - Aplicado en `AudioCaptureProcessor::process_interleaved` multiplicando cada muestra `f32` por `gain * ducking_factor` y saturando con `.clamp(-1.0, 1.0)` antes del remuestreo a 16 kHz y cálculo de RMS. Actualizado sin locks vía `Arc<AtomicU32>`.
- **Volumen de salida (`speaker_volume`):**
  - Campo en `DesktopConfig`: `pub speaker_volume: f32` (rango `0.0..=1.0`, por defecto `1.0` = `100 %`).
  - Conectado directamente a `AudioOutputEngine::set_volume(vol)` (`AtomicU32` existente en `engine.rs:73`).
- **Medidores en vivo (`Live Input / Output Meters`):**
  - En `SettingsPanel`, dos barras horizontales segmentadas leen el RMS actual de micrófono (`mic_rms` en `%` y `dBFS`, más indicador de zona óptima `-35..-6 dBFS`) y el RMS de salida (`output_rms` en `%`) a 30 FPS desde el snapshot/ticker existente.
- **Botón «Probar audio» (`TestAudioTone`):**
  - Envía `BridgeCommand::TestAudioOutputTone`.
  - `AppBridge` sintetiza en memoria `250 ms` (`6000` muestras a `24000 Hz`) de una onda senoidal de `440 Hz` modulada con ventana Hann (amplitud pico `0.35`, sin clic al inicio ni al final) y la encola con `audio_out.push_pcm24k(&tone_bytes)`.
  - Funciona `100 %` offline y mueve en tiempo real el medidor de salida y la onda de voz del HUD durante `250 ms`.

---

### B.4 Controles Adicionales del Panel de Settings (`SettingsPanel`)

1. **Selector de Voz Gemini Live (`voice_name`):**
   - Píldoras seleccionables para las 5 voces canónicas: `Fenrir` (default), `Puck`, `Kore`, `Charon`, `Aoede`.
   - Al seleccionar una voz, despacha `BridgeCommand::ChangeVoice(voice)` (que envía el comando JSON de configuración al gateway `/ws/voice` si está conectado) y persiste en `settings.toml`.
2. **Selector de Idioma (`locale`):**
   - Control segmentado `Español (ES)` / `English (EN)`.
   - Conmuta `I18n::new(locale)` de forma síncrona en `OrionHudApp` y todos sus subpaneles, además de persistir `locale` en `DesktopConfig`.
3. **Tope de Potencia PSU GPU (`gpu_psu_cap_w`):**
   - Presets rápidos en píldoras (`220 W`, `250 W`, `270 W` [Default RTX 3080 Ti], `300 W`) + ajuste fino `±5 W` dentro del rango seguro validado por `validate_gpu_psu_cap` (`50.0..=1200.0 W`; en UI acotado a `150.0..=450.0 W` para operación práctica de escritorio).
   - Actualiza en vivo el umbral de alerta (`PowerSeverity`), la línea discontinua del gráfico de 5 min y el umbral de disparo de toasts de `PowerSpike`.
   - **Regla inquebrantable:** Jamás se añade un botón «Limitar a 220 W» en los toasts de alerta ni en el encabezado de la celda GPU; el único lugar donde el operador cambia su tope de referencia es `SettingsPanel`.
4. **Notificaciones Toast (`toasts_enabled` + `TestToast`):**
   - Interruptor `Activar notificaciones flotantes (Toasts)` (`toasts_enabled: bool`).
   - Botón `Probar notificación` (`BridgeUiEvent` / método directo en `OrionHudApp::trigger_test_toast`): si `toasts_enabled == true`, encola un `ToastKind::Info { title, body }` en `ToastManager` verificando posicionamiento físico Win32 (`HWND_TOPMOST`, `WS_EX_NOACTIVATE`) y la paleta del `ThemeMode` activo.
5. **URLs de Red e Intervalo de Sondeo (`voice_gateway_url`, `api_url`, `hud_poll_interval_ms`):**
   - Entradas editables con validación pura en cada cambio mediante `validate_voice_gateway_url`, `validate_api_url` y `validate_hud_poll_interval`.
   - Si una URL es inválida, el borde del campo pasa a `theme.bad()`, muestra el mensaje localizado del `ConfigValidationError` y **bloquea la aplicación del cambio** (*fail-closed*).
   - Botón `Aplicar y reconectar` que despacha `BridgeCommand::UpdateNetworkConfig { voice_gateway_url, api_url, hud_poll_interval_ms }`.
6. **Editor Fail-Closed de Procesos de Escritura Permitidos (`allowed_write_processes`):**
   - Muestra el estado actual: si la lista está vacía, destaca la insignia `Bloqueo total por defecto (0 procesos autorizados)` en tono `ok`/`muted`.
   - Permite añadir nombres de ejecutables (`notepad.exe`, `code.exe`) normalizados con `parse_process_list` y validados por `validate_process_name` (solo `[a-z0-9._-]+\.exe`, rechazando rutas, espacios o comodines `*`/`?`) y eliminarlos con un clic en `✕`.

---

### B.5 Criterios de Aceptación Gherkin (`Given / When / Then`)

```gherkin
Feature: Panel de Configuración (SettingsPanel), Tema Claro/Oscuro y Hot-Swap de Audio

  Scenario: Alternancia instantánea a Modo Claro con cero parches oscuros y contraste WCAG AA
    Given el HUD de OrionXn está abierto en ThemeMode::Dark con un toast informativo visible
    When el operador abre el SettingsPanel (tecla "S" o ícono de engrane) y selecciona "Claro"
    Then en el mismo ciclo de renderizado el lienzo cambia a #F4F4F6, las celdas a #FFFFFF y las superficies elevadas a #EAECEF
    And el lockup superior cambia a "orionxn-lockup-horizontal-light.svg"
    And el toast flotante visible actualiza su fondo a #FFFFFF, su cabecera a #EAECEF y su texto a #161616
    And ningún contenedor del HUD ni de los toasts conserva colores de superficie oscuros (#020202, #0A0A0A, #161616)
    And todas las combinaciones de texto y fondo cumplen un ratio de contraste >= 4.5:1 (y >= 7.0:1 en accent_text #6136A1)

  Scenario: Hot-swap de micrófono y altavoz en menos de 150 ms sin desconectar WebSocket
    Given OrionXn tiene una sesión activa Conectada en "ws://127.0.0.1:8765/ws/voice"
    And el micrófono activo es "Predeterminado del sistema"
    When el operador selecciona otro micrófono válido y otro dispositivo de salida en SettingsPanel
    Then el stream CPAL de entrada (16 kHz) y el de salida (24 kHz) se reenlazan en menos de 150 ms
    And el estado de conexión WebSocket permanece en "Connected" con 0 reconexiones
    And los medidores de nivel de entrada y salida reflejan la señal del nuevo hardware inmediatamente

  Scenario: Prueba local de tono de salida de 24 kHz sin conexión al gateway
    Given el gateway de voz está desconectado ("Disconnected")
    When el operador pulsa el botón "Probar audio" en SettingsPanel
    Then AudioOutputEngine encola una ráfaga senoidal de 440 Hz de 250 ms a 24 kHz con envolvente Hann
    And el medidor de salida en SettingsPanel muestra actividad RMS > 0.1 durante la ráfaga y vuelve a 0.0 al terminar

  Scenario: Validación fail-closed del editor de procesos de escritura permitidos
    Given allowed_write_processes está vacío (modo deny-by-default para escrituras SO)
    When el operador intenta agregar "*.exe", "C:\Windows\System32\cmd.exe" o una cadena vacía
    Then el editor rechaza la entrada, muestra el motivo de validación en color bad y mantiene allowed_write_processes vacío
    When el operador agrega "Notepad.EXE"
    Then la lista normaliza y guarda ["notepad.exe"] y actualiza ActionSafetyPolicy en vivo

  Scenario: Persistencia atómica en settings.toml sin exposición de tokens secretos
    Given DesktopConfig fue inicializado con auth_token = Some("super-secret-deadman-key")
    When el operador modifica el tema a Light, el volumen a 0.80 y el tope de PSU a 250.0 W
    Then el archivo settings.toml se escribe atómicamente vía archivo temporal y rename
    And el contenido en disco de settings.toml contiene theme_mode = "light", speaker_volume = 0.8 y gpu_psu_cap_w = 250.0
    And el contenido en disco no contiene la subcadena "super-secret-deadman-key" ni la clave "auth_token"

  Scenario: Apertura del SettingsPanel mientras existe una tarjeta de aprobación urgente
    Given existe una acción del SO pendiente de aprobación humana con TTL de 42 s en la columna derecha
    When el operador abre el SettingsPanel
    Then la tarjeta de aprobación permanece visible y prioritaria en la parte superior de la columna derecha
    And el SettingsPanel se renderiza debajo de la tarjeta de aprobación sin obstruir los botones "Aprobar" ni "Denegar"
    And pulsar "Esc" deniega primero la aprobación pendiente antes de cerrar el SettingsPanel
```

---

### B.6 Contratos de Crates en Rust

#### 1. `crates/orion-config/src/config.rs`

```rust
/// Modo visual del HUD y de las notificaciones flotantes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

// Nuevos campos en DesktopConfig (con defaults retrocompatibles para serde):
pub struct DesktopConfig {
    // ... campos existentes ...
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default = "default_mic_gain")]
    pub mic_gain: f32,           // 0.0..=2.0, default 1.0
    #[serde(default = "default_speaker_volume")]
    pub speaker_volume: f32,     // 0.0..=1.0, default 1.0
    #[serde(default)]
    pub echo_ducking: bool,      // default false
}

pub fn validate_process_name(raw: &str) -> Result<String, ConfigValidationError>;
pub fn validate_audio_level(val: f32, max: f32) -> Result<f32, ConfigValidationError>;

impl DesktopConfig {
    /// Carga `settings.toml` desde `path` y aplica encima las variables de entorno presentes.
    pub fn load_from_path_with_env(path: &std::path::Path) -> Result<Self, ConfigValidationError>;

    /// Escribe atómicamente (`<path>.tmp` + `fs::rename`) garantizando `auth_token` omitido.
    pub fn save_atomic(&self, path: &std::path::Path) -> std::io::Result<()>;
}
```

#### 2. `crates/orion-theme/src/{brand.rs, brand_assets.rs, lib.rs}`

```rust
// En brand_assets.rs:
pub const ORIONXN_LOCKUP_HORIZONTAL_LIGHT_SVG: &[u8] =
    include_bytes!("../../../docs/brand/kit/orionxn-lockup-horizontal-light.svg");
pub const ORIONXN_SYMBOL_LIGHT_BG_SVG: &[u8] =
    include_bytes!("../../../docs/brand/kit/orionxn-symbol-light-bg.svg");

// En brand.rs:
impl BrandTokens {
    pub const fn dark() -> Self { Self::new() }
    pub const fn light() -> Self {
        Self {
            canvas: Color::from_hex(0xF4F4F6),
            cell: Color::from_hex(0xFFFFFF),
            elevated: Color::from_hex(0xEAECEF),
            track: Color::from_hex(0xD4D4D8),
            line: Color::from_hex(0xD4D4D8),
            fg: Color::from_hex(0x161616),
            muted: Color::from_hex(0x55535A),
            violet: Color::from_hex(0x8C4AF0),
            violet_deep: Color::from_hex(0x6136A1),
            lavender: Color::from_hex(0x6136A1), // En Light, accent_text usa violet_deep (>= 8.23:1)
            ok: Color::from_hex(0x15803D),
            warn: Color::from_hex(0xB45309),
            bad: Color::from_hex(0xC81E3A),
        }
    }
    pub const fn for_mode(mode: orion_config::ThemeMode) -> Self;
}

// En lib.rs:
impl OrionTheme {
    pub fn for_mode(mode: orion_config::ThemeMode, fonts_loaded: bool) -> Self;
    pub fn mode(&self) -> orion_config::ThemeMode;
}
```

#### 3. `crates/orion-audio-in` y `crates/orion-audio-out`

```rust
// En crates/orion-audio-in/src/capture.rs:
impl MicCaptureHandle {
    /// Ajusta la ganancia de entrada en `[0.0, 2.0]` de forma lock-free.
    pub fn set_gain(&self, gain: f32);
    pub fn gain(&self) -> f32;
    /// Activa o desactiva la atenuación de -12 dB cuando OrionXn está hablando.
    pub fn set_echo_ducking_active(&self, active: bool);
}

// En crates/orion-audio-out/src/device.rs (nuevo módulo):
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutputDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub default_sample_rate: Option<u32>,
    pub default_channels: Option<u16>,
}
pub fn list_output_devices() -> Result<Vec<AudioOutputDeviceInfo>, AudioOutError>;

// En crates/orion-audio-out/src/engine.rs:
impl AudioOutputEngine {
    /// Conmuta el stream CPAL de salida hacia `device_name` (`None` = default del sistema)
    /// conservando el `Arc<AudioRingBuffer>`, el volumen y el estado de mute en `< 150 ms`.
    pub fn rebind_device(&mut self, device_name: Option<String>) -> Result<AudioOutputDeviceInfo, AudioOutError>;

    /// Genera e inyecta una ráfaga de prueba de 440 Hz (250 ms, ventana Hann) a 24 kHz.
    pub fn play_test_tone(&self) -> Result<usize, AudioOutError>;
}
```

#### 4. `crates/orion-app/src/{bridge.rs, settings_panel.rs}`

```rust
// Nuevas variantes en BridgeCommand (crates/orion-app/src/bridge.rs):
pub enum BridgeCommand {
    // ... existentes ...
    SelectAudioInput(Option<String>),
    SelectAudioOutput(Option<String>),
    SetMicGain(f32),
    SetSpeakerVolume(f32),
    SetEchoDucking(bool),
    TestAudioOutputTone,
    UpdateGpuPsuCap(f32),
    UpdateAllowedWriteProcesses(Vec<String>),
    UpdateNetworkConfig {
        voice_gateway_url: String,
        api_url: String,
        hud_poll_interval_ms: u64,
    },
}
```

---

### B.7 Slices Atómicos TDD (`S14`–`S18`)

| Slice | Alcance | Archivos (disjuntos) | Tests RED primero (Evidencia de fallo previa) | Dep. | ~LOC |
|---|---|---|---|---|---|
| **S14** | `DesktopConfig` extendido (`ThemeMode`, `mic_gain`, `speaker_volume`, persistencia atómica `settings.toml`) + claves i18n de Settings (ES/EN) | `orion-config/src/{config,i18n,lib}.rs`, `orion-config/tests/config_and_i18n_tests.rs` | `settings_toml_roundtrip_never_persists_secrets`; `validate_process_name_rejects_paths_and_wildcards`; `theme_mode_env_and_toml_precedence`; `settings_i18n_keys_exhaustive_parity` | — | 280 |
| **S15** | Canon Claro/Oscuro en `orion-theme` (`BrandTokens::light()`, activos SVG `-light`, `line_soft`/`dim_decor` dinámicos) + sincronización de paleta en `orion-hud-toast` | `orion-theme/src/{brand,brand_assets,surfaces,typography,accents,lib,tests}.rs`, `orion-hud-toast/src/{lib,view}.rs`, `orion-hud-toast/tests/model_tests.rs` | `brand_light_contrast_thresholds_per_wcag_aa` (`fg >= 15`, `muted >= 4.5`, `accent_text >= 7.0`, `ok/warn/bad >= 4.5` sobre `cell` y `elevated`); `light_theme_has_zero_dark_surface_patches`; `toast_renders_light_palette_tokens` | S14 | 310 |
| **S16** | Enumeración de salida CPAL, hot-swap `< 150 ms` en `orion-audio-in` y `orion-audio-out`, ganancia atómica de micro y tono de prueba de 440 Hz | `orion-audio-in/src/{capture,processor}.rs`, `orion-audio-out/src/{device(nuevo),engine,lib}.rs`, `orion-audio-in/tests/audio_in_tests.rs` | `mic_gain_scales_and_clamps_samples_atomically`; `output_rebind_preserves_queued_ring_buffer_samples`; `play_test_tone_enqueues_250ms_hann_440hz_burst`; `list_output_devices_never_panics_on_headless` | — (∥ S15) | 340 |
| **S17** | Cableado de comandos en `AppBridge` (hot-swap de audio sin cerrar WS, volumen, ganancia, tope PSU, procesos permitidos y rebind de red) | `orion-app/src/bridge.rs`, `orion-os-actions/src/policy.rs`, `orion-app/tests/app_tests.rs` | `audio_device_swap_command_keeps_ws_session_connected`; `update_gpu_psu_cap_updates_store_and_alert_level`; `update_allowed_write_processes_replaces_policy_fail_closed` | S14, S16 | 320 |
| **S18** | Vista `SettingsPanel` en `orion-app` + botón de engrane en barra superior + atajo `S` + sincronización en vivo de `ThemeMode` y `ToastManager` | `orion-app/src/{settings_panel(nuevo),controls,hotkeys,app,toast_manager,lib}.rs` | `settings_panel_coexists_below_active_approval_card`; `theme_toggle_propagates_to_all_panels_and_toast_manager`; `invalid_url_in_settings_blocks_apply_and_shows_error`; `test_toast_button_respects_toasts_enabled_flag` | S15, S17 | 380 |

---

## Sección C — Especificaciones ASDD/ODD #2, #3 y #4 (Top 3 Sobrevivientes `/adhd`)

---

### C.1 Spec ASDD/ODD #2 (Top 1 `/adhd`): Conmutador Acústico Resiliente con Auto-Fallback USB/BT y Loopback Síncrono (`Slice S19`)

#### 1. Resultados Medibles ODD
- **ODD-AUD-01 (Auto-recuperación ante desconexión física):** Cuando un micrófono o auricular USB/Bluetooth activo sufre desconexión física (`stream_error == true`), `AppBridge` detecta el fallo en `< 300 ms`, conmuta automáticamente al dispositivo predeterminado del sistema (`None`), emite un toast informativo (`ToastKind::Info`) y mantiene el WebSocket `/ws/voice` conectado con `0` caída de sesión.
- **ODD-AUD-02 (Loopback de calibración local):** El modo «Probar micro (2 s)» redirige la captura de 16 kHz hacia el motor de salida local durante exactamente `2000 ms` (suprimiendo el envío al WebSocket durante la prueba) y restaura automáticamente la transmisión normal al finalizar.

#### 2. Escenarios Gherkin (`Given / When / Then`)

```gherkin
Feature: Resiliencia Acústica ante Desconexión Física y Loopback de Calibración

  Scenario: Fallback automático al dispositivo del sistema cuando se desconecta un micrófono USB
    Given OrionXn está capturando audio desde el dispositivo USB "Blue Yeti" con conexión activa en "/ws/voice"
    When el callback de error de CPAL activa has_stream_error() por desconexión física del USB
    Then en menos de 300 ms el vigía de audio conmuta la captura a "Predeterminado del sistema"
    And el enlace WebSocket "/ws/voice" permanece en estado "Connected"
    And se emite un Toast informativo indicando el cambio automático al micrófono predeterminado

  Scenario: Loopback local de 2 segundos sin envío de audio al servidor
    Given OrionXn está en modo "Continuous" y el operador abre SettingsPanel
    When el operador pulsa "Escuchar mi micro (2 s)"
    Then durante 2000 ms los frames de audio del micrófono se bloquean hacia el WebSocket "/ws/voice"
    And las muestras capturadas se reproducen localmente en AudioOutputEngine para verificación de nivel y ruido
    And al cumplirse los 2000 ms (o al cerrar SettingsPanel) el envío normal hacia "/ws/voice" se reanuda automáticamente
```

#### 3. Contratos de Crates en Rust
- **`crates/orion-audio-in/src/capture.rs`:**
  - `pub struct AudioHealthSnapshot { pub device_name: String, pub sample_rate: u32, pub channels: u16, pub has_error: bool, pub dropped_chunks: u64, pub clipping_samples: u64 }`
  - `impl MicCaptureHandle { pub fn health_snapshot(&self) -> AudioHealthSnapshot; }`
- **`crates/orion-app/src/bridge.rs`:**
  - `BridgeCommand::StartMicLoopbackTest { duration_ms: u64 }`
  - Tarea vigía cada `250 ms` en el bucle de audio de `AppBridge`: si `mic_handle.has_stream_error()` pasa a `true` y `active_device.is_some()`, ejecuta fallback a `None` y publica `BridgeUiEvent::AudioFallbackTriggered { previous: String, fallback: String }`.

#### 4. Tareas TDD (`Slice S19` — ~260 LOC)
1. **RED:** Escribir `test_unplugged_mic_stream_error_triggers_default_device_fallback_without_ws_drop` y `test_mic_loopback_suppresses_ws_frames_for_exact_window` en `orion-app/tests/app_tests.rs`.
2. **GREEN:** Implementar detector de flanco `has_stream_error()` en `AppBridge`, re-enlace a dispositivo `None` y desvío temporal de `2000 ms` hacia `AudioOutputEngine`.
3. **TRIANGULATE:** Simular fallo simultáneo del dispositivo nombrado y ausencia total de micrófono predeterminado (`NoDefaultDevice`), verificando degradación limpia a modo sin micrófono sin pánico ni bucle infinito de reintentos.

---

### C.2 Spec ASDD/ODD #3 (Top 2 `/adhd`): Concesiones Temporales de Escritura del SO (`ScopedProcessLease`), Sugerencia Clonal y Bloqueo de Emergencia (`Slice S20`)

#### 1. Resultados Medibles ODD
- **ODD-SEC-01 (Expiración determinista *fail-closed*):** Toda concesión temporal (`15 min`, `1 h` o `1 uso`) vence exactamente al cumplirse su `Instant` o su contador de ejecuciones; cualquier acción evaluada `>= 1 ms` después de la expiración es rechazada con `PolicyDecision::Denied`.
- **ODD-SEC-02 (Revalidación en ejecución post-aprobación):** Si una acción requería aprobación humana (TTL 60 s) y el lease o el modo de emergencia cambió mientras la tarjeta estaba pendiente, al pulsar «Aprobar» la acción se bloquea (*fail-closed*).
- **ODD-SEC-03 (Bloqueo de emergencia en `< 5 ms`):** El botón «Bloqueo de emergencia» vacía todas las concesiones activas, fuerza `dry_run = true` y deniega todas las aprobaciones pendientes en un solo paso atómico.

#### 2. Escenarios Gherkin (`Given / When / Then`)

```gherkin
Feature: Concesiones Temporales de Escritura del SO (ScopedProcessLease) y Bloqueo de Emergencia

  Scenario: Concesión de escritura de 1 solo uso ("One-Shot Lease") se autodestruye tras ejecutarse
    Given el operador otorga un lease de "1 uso" para "notepad.exe" desde SettingsPanel
    When OrionXn solicita escribir texto en "notepad.exe" por primera vez
    Then ActionSafetyPolicy permite la evaluación (o solicita confirmación humana) y consume el único uso
    When OrionXn solicita una segunda escritura en "notepad.exe" 2 segundos después
    Then ActionSafetyPolicy rechaza la acción inmediatamente por política fail-closed (remaining_uses == 0)

  Scenario: Sugerencia clonal de ejecutable bloqueado recientemente
    Given OrionXn intentó escribir en "obsidian.exe" y fue bloqueado por no estar en allowed_write_processes
    When el operador abre SettingsPanel en la sección de Control del SO
    Then "obsidian.exe" aparece en la bandeja de "Bloqueados recientes"
    And el operador puede autorizar "obsidian.exe (15 min)" con un solo clic sin escribir el nombre del binario

  Scenario: Botón de Bloqueo de Emergencia revoca permisos y deniega aprobaciones en vuelo
    Given existen 2 leases activos ("notepad.exe", "code.exe") y 1 tarjeta de aprobación pendiente
    When el operador pulsa "Bloqueo de emergencia (Dry-Run)"
    Then todos los leases de escritura se eliminan, el modo pasa a DryRun y la aprobación pendiente se resuelve como Denegada
```

#### 3. Contratos de Crates en Rust
- **`crates/orion-os-actions/src/policy.rs`:**
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct ProcessWriteLease {
      pub process_name: String,
      pub expires_at: Option<Instant>,
      pub remaining_uses: Option<u32>,
  }

  impl ActionSafetyPolicy {
      pub fn grant_lease(&mut self, lease: ProcessWriteLease);
      pub fn revoke_all_leases(&mut self);
      pub fn prune_expired_leases(&mut self, now: Instant);
      pub fn evaluate_and_consume(&mut self, action: &OsAction, now: Instant) -> PolicyEvaluation;
  }
  ```
- **`crates/orion-state/src/store.rs`:**
  - `recent_blocked_processes: VecDeque<String>` (capacidad acotada a 5 ejecutables únicos, alimentado cuando una acción de escritura es bloqueada).
- **`crates/orion-app/src/bridge.rs`:**
  - `BridgeCommand::GrantProcessLease { process: String, duration_secs: Option<u64>, uses: Option<u32> }`
  - `BridgeCommand::EmergencyOsLockdown`

#### 4. Tareas TDD (`Slice S20` — ~310 LOC)
1. **RED:** Escribir `lease_expires_at_exact_instant_fail_closed`, `one_shot_lease_blocks_second_write`, `emergency_lockdown_clears_leases_and_denies_pending_cards` y `blocked_write_populates_recent_blocked_candidates`.
2. **GREEN:** Implementar `ProcessWriteLease` en `orion-os-actions`, bandeja de candidatos bloqueados en `OrionHudStore` y controles de lease (`1 uso`, `15 min`, `1 h`, `Sesión`) + botón de emergencia en `SettingsPanel`.
3. **TRIANGULATE:** Verificar que una tarjeta de aprobación aprobada *después* de que su lease venció durante la ventana de espera sea rechazada en el ejecutor antes de tocar Win32 UIA.

---

### C.3 Spec ASDD/ODD #4 (Top 3 `/adhd`): Sonda de Salud Tri-Sistema, Atenuación Acústica Anti-Eco y Retención de Pico Eléctrico (`Slice S21`)

#### 1. Resultados Medibles ODD
- **ODD-DIAG-01 (Diagnóstico Tri-Sistema en `< 500 ms`):** Al abrir `SettingsPanel` o pulsar «Verificar enlaces», el HUD muestra por separado el estado y latencia en `ms` de (1) Subsistema de Audio Local CPAL, (2) Subsistema de Voz WebSocket (`8765`) y (3) Subsistema API/Control (`5050`), con timeout máximo de `500 ms` por sonda local.
- **ODD-DIAG-02 (Atenuación acústica anti-eco `-12 dB`):** Con `echo_ducking == true` y modo de micrófono `Continuous`, mientras `AudioOutputEngine::is_playing()` sea verdadero, `AudioCaptureProcessor` aplica un factor de atenuación de `0.25` (`-12.04 dB`) al stream de captura y lo restaura a `1.0` (`0 dB`) en `< 40 ms` tras `flush()` o silencio de salida.
- **ODD-DIAG-03 (Retención de pico de potencia `Peak Hold W`):** `OrionHudStore` conserva el valor máximo `peak_power_watts_session` observado en muestras válidas (`finite && > 0.0`) durante la sesión y lo muestra en `Geist Mono` junto al control de `gpu_psu_cap_w`.

#### 2. Escenarios Gherkin (`Given / When / Then`)

```gherkin
Feature: Sonda de Salud Tri-Sistema, Atenuación Anti-Eco y Retención de Pico Eléctrico

  Scenario: Diagnóstico Tri-Sistema identifica fallo aislado en el API HTTP manteniendo Voz activa
    Given el WebSocket "/ws/voice" (8765) está conectado con RTT de 4 ms y los streams CPAL están activos
    And el servidor HTTP en "http://127.0.0.1:5050" está apagado
    When el operador pulsa "Verificar enlaces" en SettingsPanel
    Then la fila "Audio Local (CPAL)" muestra estado Nominal (ok) con frecuencias 16 kHz / 24 kHz
    And la fila "Gateway de Voz (WS)" muestra Conectado (ok) con "4 ms"
    And la fila "API OrionXn (HTTP)" muestra Sin respuesta (bad) sin bloquear ni desconectar el canal de voz

  Scenario: Atenuación automática de ganancia de micrófono durante locución de OrionXn
    Given echo_ducking está activado y el micrófono está en modo "Continuous" con ganancia 1.0
    When AudioOutputEngine entra en estado is_playing() == true
    Then el multiplicador efectivo de AudioCaptureProcessor baja a 0.25 (-12 dB)
    When el operador interrumpe con "Esc" (disparando flush())
    Then en el siguiente chunk de 20 ms el multiplicador efectivo vuelve a 1.0 (0 dB)

  Scenario: Visualización y reinicio del pico máximo de potencia (Peak Hold W)
    Given la RTX 3080 Ti registró lecturas de 165 W, 284 W y 172 W durante la sesión
    When el operador inspecciona la sección de Telemetría GPU en SettingsPanel
    Then el indicador "Pico de sesión" muestra "284 W" en tono bad (por superar el tope de 270 W)
    When el operador pulsa "Reiniciar pico"
    Then el indicador "Pico de sesión" se actualiza a la lectura actual ("172 W") en tono ok
```

#### 3. Contratos de Crates en Rust
- **`crates/orion-state/src/store.rs`:**
  ```rust
  #[derive(Debug, Clone, PartialEq)]
  pub struct TriSystemHealth {
      pub audio_in_ok: bool,
      pub audio_out_ok: bool,
      pub ws_rtt_ms: Option<u32>,
      pub http_rtt_ms: Option<u32>,
      pub http_ok: bool,
  }
  // En OrionHudStore / HudSnapshot:
  pub peak_power_watts_session: f32,
  pub tri_system_health: TriSystemHealth,
  pub fn reset_peak_power_session(&self);
  ```
- **`crates/orion-audio-in/src/processor.rs`:**
  - `pub const ECHO_DUCKING_MULTIPLIER: f32 = 0.25;`
  - En `process_interleaved`: `let effective_gain = user_gain * if ducking_active { ECHO_DUCKING_MULTIPLIER } else { 1.0 };`

#### 4. Tareas TDD (`Slice S21` — ~290 LOC)
1. **RED:** Escribir `echo_ducking_attenuates_capture_by_12db_only_while_output_playing`, `peak_power_watts_tracks_session_maximum_and_resets` y `tri_system_health_reports_partial_outage_accurately`.
2. **GREEN:** Conectar la bandera `AudioOutputEngine::is_playing()` con `MicCaptureHandle::set_echo_ducking_active` en el bucle de audio de `AppBridge`, registrar `peak_power_watts_session` en `OrionHudStore::update_telemetry` y renderizar las 3 píldoras de salud en `SettingsPanel`.
3. **TRIANGULATE:** Probar valores `NaN`, `Infinity` y `0.0 W` en `update_telemetry` asegurando que nunca contaminen `peak_power_watts_session`, y verificar que un *barge-in* (`flush()`) desactive `ducking_active` de forma síncrona.

---

### C.4 Spec ASDD/ODD #5 (Reserva Aprobada por Nero + Provocation): Perfiles de Estación (`OperatorLoadout`), Captura PTT Anti-Colisión (`Bind-on-Press PTT`), Precedencia `ENV` (`EnvOverrideBadge`) y Detector Offline de Doble Pulso (`DoublePulseDetector`) (`Slice S22`)

#### 1. Resultados Medibles ODD
- **ODD-RES-01 (Conmutación atómica de `OperatorLoadout` en `< 5 ms`):** Seleccionar un perfil preconfigurado aplica en una sola operación síncrona la tupla `(theme_mode, mic_mode, gpu_psu_cap_w, toasts_enabled)`:
  - *Coding*: `ThemeMode::Light`, `MicModeKind::Continuous`, `270.0 W`, `toasts_enabled = true`.
  - *Gaming*: `ThemeMode::Dark`, `MicModeKind::PushToTalk`, `250.0 W`, `toasts_enabled = false`.
  - *NightOps*: `ThemeMode::Dark`, `MicModeKind::Continuous`, `220.0 W`, `toasts_enabled = true`.
- **ODD-RES-02 (Prevención 100 % fail-closed de colisión de atajos PTT):** `validate_ptt_key` rechaza cadenas vacías y cualquier tecla reservada del HUD (`Esc`, `Escape`, `L`, `D`, `S`, insensible a mayúsculas/minúsculas) con `ConfigValidationError::InvalidPttKey`, impidiendo que la captura interactiva `Bind-on-Press` invalide la denegación/interrupción `Esc` o los conmutadores de idioma/cajón/configuración.
- **ODD-RES-03 (Trazabilidad determinista de anulaciones de entorno `ENV`):** `DesktopConfig::from_lookup` registra en `env_overrides: Vec<String>` (marcado con `#[serde(default, skip_serializing)]`) cada campo cuyo valor provino de una variable de entorno activa, permitiendo a `SettingsPanel` renderizar la insignia `ENV` junto al control afectado.
- **ODD-RES-04 (Detección acústica/pulsación refleja 100 % offline en Rust puro):** `DoublePulseDetector` en `orion-audio-dsp` detecta dos picos de energía o pulsaciones separados entre `120 ms` y `450 ms` con período refractario de enfriamiento de `800 ms`, operando en tiempo constante $O(1)$ sin asignaciones dinámicas y sin dependencia de Python ni del gateway de voz.

#### 2. Escenarios Gherkin (`Given / When / Then`)

```gherkin
Feature: OperatorLoadout, Captura PTT Anti-Colisión, Insignia ENV y DoublePulseDetector Offline

  Scenario: Conmutación de estación a perfil Gaming con un clic
    Given el HUD está en perfil Coding (Light, Continuous, 270.0 W, toasts ON)
    When el operador selecciona el loadout "Gaming" en la cabecera de SettingsPanel
    Then DesktopConfig cambia atómicamente a ThemeMode::Dark, MicModeKind::PushToTalk, gpu_psu_cap_w = 250.0 y toasts_enabled = false
    And la interfaz y el puente aplican los cuatro ajustes en el mismo ciclo sin reconectar el WebSocket

  Scenario: Captura interactiva Bind-on-Press rechaza teclas reservadas del HUD
    Given el operador activa "Pulsar tecla…" para reasignar ptt_key en SettingsPanel
    When el operador presiona "Esc", "s" o "L"
    Then validate_ptt_key rechaza la tecla por colisión con atajos reservados del sistema
    And ptt_key conserva su valor previo ("Space") mostrando el aviso de colisión en tono bad
    When el operador presiona "V"
    Then validate_ptt_key acepta "V" y actualiza ptt_key en vivo y en settings.toml

  Scenario: Insignia ENV visible cuando una variable de entorno pisa a settings.toml
    Given el proceso se inició con ORION_GPU_PSU_CAP_W="240" y VOICE_GATEWAY_URL definida en el entorno
    When DesktopConfig se resuelve con load_from_path_with_env
    Then env_overrides contiene ["voice_gateway_url", "gpu_psu_cap_w"]
    And SettingsPanel muestra la insignia "ENV" junto a ambos controles advirtiendo la precedencia de entorno
    And al guardar en settings.toml el campo env_overrides no se serializa en disco

  Scenario: DoublePulseDetector dispara acción refleja con dos pulsos en ventana 120..450 ms y respeta enfriamiento de 800 ms
    Given un DoublePulseDetector configurado con ventana 120..=450 ms y cooldown de 800 ms
    When ocurre un primer pulso en t = 100 ms y un segundo pulso en t = 320 ms (delta = 220 ms)
    Then el detector devuelve true en t = 320 ms
    When ocurre un tercer pulso en t = 550 ms (dentro de la ventana refractaria de 800 ms desde t = 320 ms)
    Then el detector devuelve false evitando disparos múltiples por rebote o eco
```

#### 3. Contratos de Crates en Rust
- **`crates/orion-config/src/config.rs` (y re-export en `lib.rs`):**
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
  #[serde(rename_all = "snake_case")]
  pub enum OperatorLoadout {
      Coding,
      Gaming,
      NightOps,
  }

  impl OperatorLoadout {
      pub fn apply_to(&self, cfg: &mut DesktopConfig);
  }

  // En DesktopConfig:
  #[serde(default, skip_serializing)]
  pub env_overrides: Vec<String>,

  pub fn validate_ptt_key(raw: &str) -> Result<String, ConfigValidationError>;
  ```
- **`crates/orion-audio-dsp/src/lib.rs`:**
  ```rust
  #[derive(Debug, Clone)]
  pub struct DoublePulseDetector {
      min_gap_ms: u64,
      max_gap_ms: u64,
      cooldown_ms: u64,
      threshold: f32,
      last_pulse_ms: Option<u64>,
      cooldown_until_ms: Option<u64>,
      above_threshold: bool,
  }

  impl DoublePulseDetector {
      pub const DEFAULT_MIN_GAP_MS: u64 = 120;
      pub const DEFAULT_MAX_GAP_MS: u64 = 450;
      pub const DEFAULT_COOLDOWN_MS: u64 = 800;

      pub fn new(threshold: f32) -> Self;
      pub fn with_timings(threshold: f32, min_gap_ms: u64, max_gap_ms: u64, cooldown_ms: u64) -> Self;
      /// Evalúa una muestra de nivel/energía en `timestamp_ms` detectando flanco de subida;
      /// devuelve `true` exactamente al completarse un doble pulso válido.
      pub fn observe_level(&mut self, level: f32, timestamp_ms: u64) -> bool;
      /// Registra un pulso discreto directo (ej. doble toque de tecla) en `timestamp_ms`.
      pub fn record_pulse(&mut self, timestamp_ms: u64) -> bool;
      pub fn reset(&mut self);
  }
  ```

#### 4. Tareas TDD (`Slice S22` — subdividido en `S22a` core/DSP y `S22b` UI/App, ~240 LOC)
1. **RED:** Escribir `operator_loadout_applies_exact_presets`, `validate_ptt_key_rejects_reserved_hud_shortcuts`, `from_lookup_records_env_overrides_without_serializing` en `orion-config/tests/config_and_i18n_tests.rs` y `double_pulse_detector_fires_on_120_to_450ms_window_and_enforces_800ms_cooldown` en `orion-audio-dsp`.
2. **GREEN:** Implementar `OperatorLoadout`, `validate_ptt_key`, rastreo de `env_overrides` en `DesktopConfig` (`S22a`), `DoublePulseDetector` en `orion-audio-dsp` (`S22a`) y los controles de Loadout, captura `Bind-on-Press` e insignia `ENV` en `SettingsPanel` (`S22b`).
3. **TRIANGULATE:** Probar pulsos demasiado rápidos (`< 120 ms`, rebote mecánico), demasiado lentos (`> 450 ms`, pulsos aislados) y ráfagas continuas sobre el umbral sin caer por debajo de histéresis (`!above_threshold`).

---

## Mapa de Ejecución y Dependencias de Slices (`S14`–`S22`)

```
Oleada 1 (Fundamentos Core, Audio Hot-Swap, Leases, Store y DSP — Crates independientes en paralelo):
  ├── S14 + S22a (orion-config + orion-audio-dsp: ThemeMode, OperatorLoadout, TOML atómico, i18n, validate_ptt_key, env_overrides, DoublePulseDetector)
  ├── S16        (orion-audio-in + orion-audio-out: list_output_devices, rebind_device <150ms, mic_gain, echo_ducking, play_test_tone, AudioHealthSnapshot)
  └── S20a + S21a(orion-os-actions + orion-state: ProcessWriteLease, TTL dinámico en PendingOsAction, TriSystemHealth, peak_power_watts_session, recent_blocked_processes)

Oleada 2 (Tema Dual Light/Dark y Cableado de Puente):
  ├── S15 (orion-theme + orion-hud-toast: BrandTokens::light(), SVGs -light, contraste WCAG AA, sincronización de paleta en toasts)
  └── S17 + S19 + S20b + S21b (orion-app/bridge.rs: comandos de hot-swap sin caer WS, auto-fallback USB/BT, loopback 2s, leases, lockdown, sonda tri-sistema)

Oleada 3 (Superficie GPUI SettingsPanel e Integración Final):
  └── S18 + S22b (orion-app/{settings_panel,controls,hotkeys,app,toast_manager}.rs: SettingsPanel 440px bajo ApprovalCard, Loadouts, Bind-on-Press PTT, insignia ENV)
```
