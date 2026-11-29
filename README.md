<div align="center">
  <img src="docs/brand/orionxn-symbol-animated-dark.svg" alt="OrionXn Desktop HUD" width="112" height="112" />
  <h1>orion-gpui</h1>
  <p><strong>Native Desktop HUD Client for OrionXn</strong> · Rust 2024 · GPUI 0.2.2 (DX12) · 20-Crate Workspace · Full-Duplex PCM Voice &amp; Local MCP Computer-Use</p>
</div>

---

`orion-gpui` es el cliente nativo de escritorio siempre abierto del ecosistema **OrionXn**, construido en **Rust** sobre **GPUI 0.2.2 (DirectX 12)** con arquitectura modular de **20 crates**.

## Crates principales

| Crate | Responsabilidad |
|---|---|
| `orion-app` | Ventana principal, bucle GPUI, bandeja del sistema (`HICON`), atajo PTT y modo `--mock` / live |
| `orion-theme` | Tokens de marca OrionXn (dark/light WCAG AA), fuentes Geist embebidas y lockups SVG |
| `orion-protocol` | Contratos tipados HTTP/WS entre el HUD y el backend `OrionXn` |
| `orion-audio-dsp` / `orion-audio-in` / `orion-audio-out` | Captura/reproducción PCM en tiempo real y envelope DSP |
| `orion-hud-waveform` | Onda acústica de doble horizonte con ataque/decaimiento basado en tiempo |
| `orion-hud-tools` | Consola de herramientas, tarjetas de aprobación humana armada (`600 ms` hold) y redacción automática |
| `orion-hud-telemetry` / `orion-hw-probe` | Telemetría en vivo de GPU/CPU/VRAM y latencia |
| `orion-os-uia` / `orion-os-actions` / `orion-mcp-host` | Control local UIA de Windows y servidor MCP stdio con guardrails fail-closed |
| `orion-net-ws` / `orion-net-http` | Canales WebSocket de voz (`:8765`) y gateway REST (`:5050`) |

## Compilación y tests

```powershell
# Compilar y correr tests unitarios/proptest del workspace
cargo test --workspace

# Ejecutar HUD en modo mock local sin backend remoto
cargo run -p orion-app -- --mock
```

> Ver [`docs/brand/MANUAL-DE-MARCA.md`](docs/brand/MANUAL-DE-MARCA.md) para el sistema visual y [`PRODUCT.md`](PRODUCT.md) para los invariantes funcionales del cliente.

## Ecosistema OrionXn

- Bot &amp; Gateway Core: [`UltraXn/OrionXn`](https://github.com/UltraXn/OrionXn)
- Autonomous Coding Harness: [`UltraXn/orion-harness`](https://github.com/UltraXn/orion-harness)
- Native Rust Desktop HUD: **`UltraXn/orion-gpui`**
