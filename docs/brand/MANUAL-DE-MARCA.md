# OrionXn — Manual de marca

Versión 1.0 · 2026-11-15 · Archivos maestros en [`kit/`](kit/) · Resumen técnico del logo en [`kit/GUIA-DE-USO.md`](kit/GUIA-DE-USO.md)

---

## 1. Qué es OrionXn

OrionXn es el asistente personal de Nero, al estilo Jarvis: escucha y habla en tiempo real, vive en un HUD de escritorio siempre abierto, coordina una malla de nodos y puede operar el sistema operativo, siempre con aprobación humana para lo que es delicado.

**Personalidad:** preciso · tranquilo · vigilante · personal · técnico.

**Principios que la marca hace visibles**
1. **De un vistazo.** Todo se entiende de reojo, desde otro monitor.
2. **Lo que te espera, primero.** Una decisión pendiente siempre gana al resto.
3. **Calma por defecto, intensidad solo para la excepción.** El color fuerte se gana.
4. **Nada de humo.** La interfaz nunca sugiere que algo se hizo si la política lo bloqueó.

---

## 2. Nombre y voz

- **Se escribe OrionXn**, siempre con esa capitalización: *O* y *X* mayúsculas, *n* minúscula. Nunca «Orion», «ORIONXN», «Orionxn» ni «Orion Xn».
- Funciona como nombre del producto y del asistente: «OrionXn está hablando», «Pídele a OrionXn…».
- Los nodos llevan nombres de estrellas de Orión (Rigel, Bellatrix, Betelgeuse, Alnilam, Mintaka); se escriben con mayúscula inicial y nunca reemplazan al nombre de la marca.
- **Idioma:** español por defecto, inglés como alternativa. Todo texto visible existe en los dos.
- **Tono:** directo, corto y concreto. Tutea. Nombra la acción («Aprobar», «Interrumpir»), no la intención. Un error dice qué pasó y cómo seguir.

| Así sí | Así no |
|---|---|
| «Pegar en el Bloc de notas: requiere tu aprobación» | «¡Ups! Algo necesita tu atención 🙂» |
| «171 W de 270. Estás holgado.» | «El consumo energético se encuentra dentro de parámetros óptimos» |
| «Bloqueado por política» | «No se pudo» |

---

## 3. El logo

### 3.1 Anatomía
- **La O:** un octógono de chaflán (esquinas cortadas a 45°), el mismo lenguaje que el wordmark.
- **La X:** dos diagonales a 45° exactos que pasan **por encima de la O** en dos esquinas y **por debajo** en las otras dos, como eslabones.
- **La estrella:** el cuadrado central donde se cruza la X. Es el corazón del símbolo y el motivo de píxel de toda la marca.
- **Wordmark:** «OrionXn» dibujado a medida con chaflanes; la X del wordmark es la misma X-estrella, en violeta.

### 3.2 Versiones y cuándo usar cada una

| Versión | Archivo | Úsala en |
|---|---|---|
| Lockup horizontal | `kit/orionxn-lockup-horizontal-dark.svg` · `-light.svg` | Barra superior del HUD, README, encabezados web. **Versión principal.** |
| Lockup apilado | `kit/orionxn-lockup-stacked-dark.svg` · `-light.svg` | Pantallas de inicio, formatos cuadrados, portadas |
| Símbolo | `kit/orionxn-symbol.svg` (fondo oscuro) · `kit/orionxn-symbol-light-bg.svg` (fondo claro) | Avatar, marcas de agua, cuando el nombre ya está presente |
| Ícono de app | `kit/orionxn-app-icon.svg` | Barra de tareas, accesos directos, instalador |
| Corte chico | `kit/orionxn-symbol-small.svg` | 16–48 px: favicon, bandeja del sistema, notificaciones |
| Una tinta | `kit/*-black.svg` · `*-white.svg` · `*-mono-8c4af0.svg` | Grabado, sellos, fondos fotográficos, impresión a un color |
| Web | `kit/web/` | `favicon.ico`, íconos PWA (incluido `maskable`), `site.webmanifest` |

### 3.3 Espacio de respeto
Alrededor del logo, en todos los lados, deja libre **el ancho de un brazo de la X** (≈ 13 % del alto del símbolo). Ningún texto, borde ni imagen entra en esa zona. La distancia escala con el logo.

### 3.4 Tamaños mínimos
| Versión | Mínimo en pantalla |
|---|---|
| Lockup horizontal | 120 px de ancho |
| Símbolo con entrelazado | 24 px de alto |
| Debajo de 24 px | Corte chico (`orionxn-symbol-small.svg`) |

### 3.5 Fondos
- **Preferido:** negro (`#000000`–`#0A0A0A`) con la versión a color (anillo plata, X violeta).
- **Fondo claro:** blanco o gris muy claro con `-light-bg` (anillo `#161616`).
- **Sobre violeta:** versión blanca.
- **Sobre fotos o fondos con textura:** versión blanca o negra en una zona calma, o el ícono de app con su baldosa.

### 3.6 Lo que no se hace
- Estirar, comprimir, inclinar o rotar el logo.
- Cambiar sus colores por otros fuera de la paleta, o invertir plata y violeta.
- Agregar sombras, brillos, resplandores neón, contornos o degradados.
- Reordenar o cambiar el tamaño relativo de las piezas de un lockup.
- Rehacer el wordmark escribiéndolo con una fuente.
- Usar el símbolo a color sobre fondo claro sin la versión `-light-bg`.
- Usar el entrelazado por debajo de 24 px.
- Encerrar el logo en formas que no sean la baldosa octogonal oficial.

---

## 4. Color

### 4.1 Paleta

**Acento (uno solo)**
| Nombre | HEX | RGB | Para qué |
|---|---|---|---|
| **Violeta OrionXn** | `#8C4AF0` | 140, 74, 240 | La X y la estrella del logo, botón primario, pestaña activa, foco, cifras clave, barras de progreso |
| Violeta profundo | `#6136A1` | 97, 54, 161 | Fondo de degradados de la onda de voz, estado presionado |
| Lavanda | `#B993FF` | 185, 147, 255 | **Texto** violeta sobre negro (cifras, etiquetas del hablante) |

**Negros y neutros (la base)**
| Nombre | HEX | Para qué |
|---|---|---|
| Lienzo | `#000000` / `#020202` | Fondo de la aplicación |
| Celda | `#0A0A0A` | Superficie de las celdas del HUD, baldosa del ícono |
| Elevado | `#161616` | Tarjeta de aprobación, pestaña y segmento activos, teclas `kbd`, hover |
| Pista elevada | `#262626` | Pistas de barras y bordes sobre superficies elevadas |
| Divisor | `#2A2A2A` | Divisores de 1 px entre celdas, bordes de componentes |
| Plata | `#E6E6E6` | Texto principal, anillo del logo sobre negro |
| Gris | `#8A8A8E` | Texto secundario, etiquetas, metadatos |
| Gris tenue | `#55535A` | Solo decorativo o deshabilitado (no para texto que haya que leer) |

**Estado (solo cuando hay un estado real)**
| Nombre | HEX | Significa |
|---|---|---|
| Verde | `#3DD68C` | Conectado, ejecutado, dentro del tope |
| Ámbar | `#F5A524` | Advertencia, modo simulación (dry-run), cerca del tope |
| Rojo | `#F04E5E` | Bloqueado, error, interrumpir, sobre el tope de 270 W |

### 4.2 Proporción
Una pantalla de OrionXn es **casi toda negra**. Como guía:

| Grupo | Superficie aproximada |
|---|---|
| Negros (`#000`–`#161616`) | ~85 % |
| Texto y divisores (plata, grises, `#2A2A2A`) | ~10 % |
| Violeta | ≤ 5 % |
| Colores de estado | Solo donde hay un estado |

El violeta pierde valor si se reparte: si todo es violeta, nada destaca. Una pantalla tiene **un** foco violeta dominante (la aprobación pendiente, la onda de voz o la cifra clave).

### 4.3 Contraste medido (WCAG)
| Combinación | Contraste | Uso permitido |
|---|---|---|
| Plata `#E6E6E6` sobre `#0A0A0A` | 15,86:1 | Cualquier texto |
| Gris `#8A8A8E` sobre `#0A0A0A` | 5,76:1 | Texto secundario |
| Gris `#8A8A8E` sobre `#161616` | 5,26:1 | Texto secundario en tarjetas elevadas |
| Lavanda `#B993FF` sobre `#0A0A0A` | 8,18:1 | Texto violeta de cualquier tamaño |
| Violeta `#8C4AF0` sobre `#0A0A0A` | 4,10:1 | Logo, formas y texto grande (≥ 24 px o ≥ 19 px en negrita); **no** texto chico |
| Violeta `#8C4AF0` sobre `#161616` | 3,75:1 | Bordes, barras y formas; no texto |
| Blanco sobre violeta `#8C4AF0` | 4,82:1 | Texto de botón primario |
| Blanco sobre violeta profundo `#6136A1` | 8,23:1 | Cualquier texto |
| Verde / Ámbar / Rojo sobre `#0A0A0A` | 10,55 / 9,70 / 5,62:1 | Etiquetas de estado |
| Gris tenue `#55535A` sobre `#0A0A0A` | 2,61:1 | Solo decorativo |

El estado nunca depende solo del color: siempre va con texto o con forma (sólido = activo, discontinuo = pendiente, tachado = bloqueado).

### 4.4 Impresión
CMYK y Pantone todavía no están definidos porque no hay piezas impresas. Cuando las haya, se fijan con una guía física de color, no por conversión automática desde HEX.

---

## 5. Tipografía

| Uso | Familia | Notas |
|---|---|---|
| Logo y wordmark | Letras de chaflán dibujadas a medida | No es una fuente: se usan siempre los archivos del kit |
| Interfaz y textos | **Geist** (400, 500, 600, 700) | SIL Open Font License; se embebe en la app |
| Cifras, código, tiempos, rutas | **Geist Mono** con cifras tabulares | Solo para datos y código, nunca como adorno «técnico» |

- **Etiquetas pequeñas:** mayúsculas, 11–12 px, espaciado amplio (+0,08 a +0,10 em), en gris.
- **Títulos de celda:** Geist 500, 12–13 px, en plata, sin etiqueta encima.
- **Cifras clave:** Geist 600, 24–34 px, con la unidad más chica y en gris («171 / 270 W»).
- Nunca mezclar más de estas dos familias.

---

## 6. Elementos gráficos

- **Motivo de píxeles:** una grilla de 3 × 3 cuadrados violetas (alternando lleno y tenue). Marca lo que está vivo: el hablante actual, el logo en la barra, las barras segmentadas de ánimo.
- **Celdas con divisores de 1 px:** las superficies se tocan y comparten bordes de `#2A2A2A`, sin espacios entre ellas. Nada de tarjetas flotantes con sombra.
- **Chaflán a 45°:** las esquinas cortadas son el detalle propio de la marca (logo, baldosa del ícono, marcas de esquina en las celdas).
- **Íconos:** Lucide, con trazo de 1,75 px, en gris o plata; violeta solo si el ícono marca el foco.
- **Movimiento:** sobrio. La onda de voz es lo único que se mueve todo el tiempo; el resto cambia sin animaciones decorativas.

---

## 7. Aplicaciones

| Lugar | Qué va |
|---|---|
| Barra superior del HUD | Lockup horizontal oscuro, a la izquierda, con su espacio de respeto |
| Ventana y barra de tareas | Ícono de app; título de ventana «OrionXn» |
| Bandeja del sistema y notificaciones de Windows | Corte chico |
| README y documentación | Lockup horizontal (oscuro o claro según el tema de la página) |
| Discord (avatar del bot) | Símbolo sobre negro, recortado a la baldosa octogonal |
| Web / PWA móvil | `kit/web/head-snippet.html` y `site.webmanifest` |

---

## 8. Lista rápida antes de publicar algo

- [ ] El nombre está escrito **OrionXn**.
- [ ] El logo viene del kit, sin modificar, y respeta el espacio y el tamaño mínimo.
- [ ] El fondo es negro, o se usa la versión correcta para fondo claro.
- [ ] Hay un solo foco violeta en la pantalla o pieza.
- [ ] El texto violeta chico usa lavanda `#B993FF`, no `#8C4AF0`.
- [ ] Los colores de estado aparecen solo donde hay un estado, con texto o forma además del color.
- [ ] Todo texto visible existe en español e inglés.
- [ ] Antes de cualquier uso público: búsqueda profesional de marca registrada.
