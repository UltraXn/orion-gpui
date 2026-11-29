# OrionXn — Guía de uso del logo

## 1. El logo
- **Idea:** la X de OrionXn pasa por encima de la O en dos esquinas y por debajo en las otras dos, como eslabones; en el centro, la estrella.
- **Construcción:** octógono de chaflán y brazos a 45° exactos, el mismo lenguaje que el wordmark. Todas las letras son paths construidos; no hace falta ninguna fuente para mostrarlo.
- **Versiones:** lockup horizontal (principal) · lockup apilado · símbolo · wordmark solo · ícono de app · corte chico.
- **Nombre:** siempre **OrionXn**, con esa capitalización; nunca «Orion» a secas.

| Archivo | Uso |
|---|---|
| `orionxn-lockup-horizontal-dark.svg` / `-light.svg` | Barra del HUD, README, web (fondo oscuro / claro) |
| `orionxn-lockup-stacked-dark.svg` / `-light.svg` | Formatos cuadrados, splash, redes |
| `orionxn-symbol.svg` | Símbolo sobre fondo oscuro (anillo plata, X violeta) |
| `orionxn-symbol-light-bg.svg` | Símbolo sobre fondo claro (anillo `#161616`) |
| `orionxn-app-icon.svg` | Ícono de la app de escritorio |
| `orionxn-symbol-small.svg` | Corte para 16–48 px: solo la X-estrella sobre la baldosa |
| `*-black.svg` · `*-white.svg` · `*-mono-8c4af0.svg` | Una tinta: sellos, grabado, fondos fotográficos |
| `web/` | `favicon.ico`, PNG 16–512, `maskable-512.png`, `site.webmanifest`, `head-snippet.html` |

## 2. Espacio de respeto
Deja libre alrededor del logo, por todos los lados, **el ancho de un brazo de la X** (≈ 13 % del alto del símbolo). Escala con el logo; nunca es una distancia fija.

## 3. Tamaño mínimo
| Versión | Pantalla |
|---|---|
| Lockup horizontal | 120 px de ancho |
| Símbolo completo (entrelazado) | 24 px |
| Por debajo de 24 px | `orionxn-symbol-small.svg` (el entrelazado no se distingue a 16 px) |

## 4. Color
| Nombre | HEX | RGB | Uso |
|---|---|---|---|
| Violeta OrionXn | `#8C4AF0` | 140, 74, 240 | La X y la estrella; acento único del HUD |
| Violeta profundo | `#6136A1` | 97, 54, 161 | Degradados de onda, estados presionados |
| Plata | `#E6E6E6` | 230, 230, 230 | Anillo sobre fondo oscuro, texto principal |
| Tinta | `#161616` | 22, 22, 22 | Anillo sobre fondo claro, superficie elevada |
| Celda | `#0A0A0A` | 10, 10, 10 | Baldosa del ícono, celdas del HUD |
| Divisor | `#2A2A2A` | 42, 42, 42 | Borde de la baldosa y divisores de 1 px |

CMYK y Pantone: sin definir todavía (no hay uso impreso). Si se imprime, sacarlos de una guía física, no por conversión automática.

**Contraste medido:** violeta sobre `#0A0A0A` 4,10:1 (válido para el logo y cifras grandes, que piden ≥ 3:1; no para texto chico); plata sobre `#0A0A0A` 15,86:1; violeta sobre blanco 4,82:1; tinta sobre blanco 18,10:1.

**Pares aprobados:** a color sobre negro/`#0A0A0A` · versión fondo claro sobre blanco · blanco sobre violeta · negro sobre blanco.

## 5. Tipografía
- **Logo:** wordmark de chaflán construido a medida (no es una fuente; no se recrea tipeando).
- **Interfaz (HUD):** Geist y Geist Mono (SIL Open Font License) para textos y cifras tabulares.

## 6. No hacer
No estirar ni deformar · no cambiar los colores fuera de la paleta · no rotar · no agregar sombras, brillos, contornos ni degradados · no reordenar ni redimensionar las partes de un lockup · no poner el símbolo a color sobre fondos claros sin usar la versión `-light-bg` · no usar el entrelazado por debajo de 24 px.

## 7. Notas de entrega
- **Pruebas hechas:** render a 16/24/32/64 px, una tinta, sobre fondo oscuro y claro, mockups de software (`slides/`).
- **Pendiente:** búsqueda profesional de marca registrada antes de cualquier uso público (no puedo garantizar que esté libre).
- **Archivos maestros:** esta carpeta (`clients/orion-gpui/docs/brand/kit/`). Generador reproducible en la sesión de diseño.
