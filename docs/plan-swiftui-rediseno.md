# Plan maestro · Rediseño y migración a SwiftUI nativo (macOS Liquid Glass)

> Documento de referencia para ejecutar la migración y rediseño de la interfaz de Vectorio desde `egui` hacia SwiftUI + AppKit + Metal nativo en macOS, conservando intacto el motor en Rust (`vectorio-core`).

---

## 1. Reglas obligatorias, invariantes y forma de trabajar

### Invariantes del proyecto
- **Leer `AGENTS.md` antes de empezar** y respetar todas sus reglas sin excepción.
- **No reescribir ni alterar la lógica geométrica o de plóter de `crates/vectorio-core`.** Toda la geometría, rellenos, tipografía single-line, vectorización, generadores, motor volumétrico, planificación de secado, SVG y protocolo USB/Wi-Fi permanecen en Rust.
- **Idioma fuente: español.** Todo texto visible nuevo nace en español natural y se localiza al inglés (`es` + `en`).
- **Separación estricta entre Objetos/Capas y Tintas (rotuladores).** Nunca fusionar el concepto de objeto/capa con el de tinta/rotulador.
- **Compatibilidad total con datos del usuario:**
  - Proyectos `.vectorio` sin cambios de formato.
  - Carpeta de soporte: `~/Library/Application Support/Vectorio/` (`preferencias.json`, `estilos.json`, `paletas.json`, copias de recuperación y estilos volumétricos).
  - Esquema de salida `vectorio-output-v1` documentado en `docs/referencia/formato-salida.md`.
- **Identidad visual:** conservar el icono **E · Relieve** (`#F6F095` / `#35216C`) en `packaging/macos/Vectorio.icns`.
- **Convivencia segura durante el desarrollo:** no eliminar `crates/vectorio-app` (`egui`) hasta la Fase 6. Durante las Fases 0–5, `cargo test --workspace --locked` debe seguir pasando siempre.
- **No cerrar ni reiniciar instancias abiertas de Vectorio.** Para pruebas visuales usar un bundle temporal o una instancia aislada (`HOME=$(mktemp -d)`), e instalar en `/Applications/Vectorio.app` sin tocar ventanas del usuario.
- **Rust:** no ejecutar `cargo fmt` sobre código existente para no contaminar diffs. Añadir `/opt/homebrew/opt/rustup/bin` al `PATH` si `cargo` no aparece.

### Forma de trabajar de Codex en cada fase
1. Abrir una **sesión limpia por fase**.
2. Inspeccionar solo los archivos relevantes y mostrar un plan breve de archivos a crear o modificar antes de empezar a editar.
3. Implementar la fase completa con código limpio, idiomático y bien tipado (sin TODOs vacíos ni placeholders rotos dentro del alcance de la fase).
4. En SwiftUI, seguir estrictamente la HIG de macOS (Liquid Glass nativo macOS 26/27): una sola anatomía de ventana, una sola toolbar unificada, una sola acción primaria `.borderedProminent` por espacio, cápsula inferior flotante unificada para métricas/zoom, controles nativos (`Form`, `Section`, `DisclosureGroup`, `Settings` scene, `NSColorPanel`, SF Symbols) y cero emulación artesanal de widgets.
5. Ejecutar **todos** los comandos de verificación de la fase y corregir cualquier fallo o warning.
6. Entregar al cierre un resumen conciso con:
   - Qué se ha construido y en qué archivos.
   - Decisiones técnicas y nombres exactos de tipos/APIs relevantes para la fase siguiente.
   - Salida real de los tests y builds ejecutados.

---

## 2. Rediseño integral (macOS HIG + Liquid Glass nativo)

No se trata de traducir pantalla a pantalla el layout actual de `egui`, sino de corregir problemas estructurales de jerarquía visual y coherencia de menús detectados en la interfaz actual y en `docs/historial/auditoria-ux-2026-11-23.md`.

### 2.1 Problemas actuales que este rediseño elimina
1. **Doble acción primaria azul compitiendo:** hoy en Escenas, Foto, Modelo 3D y Salida aparecen dos botones de acento a la vez (`Exportar` arriba y `Colocar en el lienzo` / `Guardar plan` abajo).
2. **Incoherencia espacial entre espacios:** Volumen apila tres barras horizontales (toolbar + sub-barra de estilo + barra inferior); el control de zoom cambia de forma y posición en cada espacio (`70 % Fit` abajo en Diseño, `Zoom out 100 % Zoom in Fit` arriba en Escenas/Foto, `- + Fit` arriba en Salida).
3. **Ruido en el inspector de Diseño:** muestra velocidades del plóter y optimización de ruta al entrar, cuando pertenecen a Salida y Ajustes.
4. **Atajos de espacios desordenados:** hoy `⌘1 Diseño`, `⌘2 Escenas`, `⌘5 Foto`, `⌘4 Modelo 3D`, `⌘3 Salida` no coinciden con el orden visual.
5. **Menús incompletos frente a macOS:** faltan `Abrir recientes`, `Cortar/Copiar/Pegar`, `Mostrar/Ocultar barra lateral` (`⌥⌘S`), `Mostrar/Ocultar inspector` (`⌥⌘I`) y `Paletas…` está escondido al final de `Edición`.
6. **Falso vidrio y modales artesanales:** `theme.rs`, `prefs_ui.rs` y `colorpanel.rs` emulan a mano lo que el sistema ofrece de serie.

### 2.2 Anatomía unificada de ventana (igual en los 5 espacios)

```
┌─────────────────────────────────────────────────────────────────────────┐
│ ● ● ●  Vectorio · Proyecto  │  [Diseño|Escenas|Foto|Modelo 3D|Salida]  │ [Acción primaria] [Inspector] │
├──────────────┬──────────────────────────────────────────┬───────────────┤
│              │                                          │               │
│   Sidebar    │     Lienzo / Viewport a sangre completa  │   Inspector   │
│  izquierdo   │     (el contenido pasa bajo el vidrio)   │    derecho    │
│  (plegable)  │                                          │   (plegable)  │
│  240–280 pt  │                                          │   280–310 pt  │
│              │     ╭──────────────────────────────╮     │               │
│              │     │ 9,9 m · 6 tintas · 70 %  − + Fit│  │               │
│              │     ╰──────────────────────────────╯     │               │
└──────────────┴──────────────────────────────────────────┴───────────────┘
```

- **Contenedor principal:** `NavigationSplitView` (sidebar izquierdo plegable) + detalle central a sangre completa + `.inspector(isPresented:)` derecho plegable.
- **Barra de herramientas unificada (`.windowToolbarStyle(.unified)`):**
  - **Izquierda (junto al título del documento):** `.navigationTitle` + `.navigationSubtitle` mostrando `"Sin guardar"` o `"Borrador pendiente"` cuando proceda + botón nativo de toggle de barra lateral.
  - **Centro (`.principal`):** selector segmentado único de 5 espacios en orden fijo: **`Diseño` · `Escenas` · `Foto` · `Modelo 3D` · `Salida`**.
  - **Derecha (`.primaryAction`):**
    - **Una única acción con acento (`.borderedProminent`) por espacio:**
      - **Diseño:** menú-botón **`Exportar`** (SVG para plotter, Un SVG por rotulador, Páginas de texto si aplica). Desactivado con explicación clara si el lienzo está vacío.
      - **Escenas / Foto / Modelo 3D:** **`Añadir al lienzo`** (o **`Actualizar en el lienzo`** si se está reeditando un elemento ya colocado). Un botón secundario `⋯` junto a él ofrece acciones del taller (p. ej. *"Exportar SVG del modelo 3D…"* o *"Abrir en Modelo 3D"* desde Escenas), etiquetadas siempre con su origen exacto.
      - **Salida:** **`Trazar`** (si el plóter está conectado y listo) o menú **`Exportar salida`** (`Guardar plan con esperas (JSON)…` / `Exportar ruta SVG…`).
    - Botón de toggle del inspector derecho (SF Symbol `sidebar.trailing`).
- **Cápsula inferior flotante unificada (Liquid Glass real):**
  - Construida con `GlassEffectContainer` y `.glassEffect(.regular, in: .capsule)` (con respaldo a `.regularMaterial` si el usuario activa *Reducir transparencia*).
  - Muestra siempre en el mismo sitio: métricas contextuales (longitud, trazos, tintas, tiempo estimado en segundos si `< 60 s`) + control de zoom unificado (`−`, porcentaje clicable para `100 %`, `+`, botón `Ajustar`).
- **Herramientas flotantes de Diseño:**
  - En el espacio **Diseño**, las 5 herramientas (`V`, `A`, `P`, `T`, `S`) viven en una **cápsula flotante superior izquierda sobre el lienzo**, junto al selector de tipo de forma (solo visible con `S`) y un indicador compacto de la **tinta activa para dibujar** (punto de color + nombre, clicable para cambiarla sin perder la selección de objetos).
- **Materiales, tipografía y densidad:**
  - Tipografía del sistema (SF Pro, `.monospacedDigit()` en medidas, coordenadas, porcentajes y tiempos).
  - Controles estándar de macOS: `Form` con `.formStyle(.grouped)` o secciones limpias con `.controlSize(.small)` / `.regular`, `Slider` + campo numérico alineado, `DisclosureGroup` para parámetros avanzados, `ColorPicker` / `NSColorPanel` nativo, iconos **SF Symbols** coherentes.

### 2.3 Jerarquía visual por espacio

1. **Diseño:**
   - **Sidebar izquierdo:** selector segmentado en cabecera **`Capas | Tintas`** + franja fija inferior discreta mostrando *"Tinta para dibujar: [● Negro fino · 0,40 mm]"* (clicable para saltar a Tintas).
     - **Capas:** lista reordenable nativa (arriba = al frente), cada fila muestra icono de tipo (trazo, forma, texto, foto), nombre (doble clic para renombrar), mini muestras de contorno/relleno y toggles sutiles al pasar el ratón (visibilidad `eye`, candado `lock`). Menú contextual nativo (Duplicar, Separar trazos, Orden, Bloquear, Eliminar). Acepta soltar tintas encima para aplicar color.
     - **Tintas:** tarjetas compactas limpias (muestra de color prominente + nombre + grosor en mm + contador de objetos que la usan). **Hacer clic en una tinta NO borra la selección del lienzo**: ofrece acciones claras (*"Usar para dibujar"*, *"Aplicar al contorno"*, *"Aplicar al relleno"*, *"Editar…"*) y botón superior **`Paletas…`**.
   - **Lienzo vacío:** tarjeta limpia centrada sobre el papel con 3 acciones directas (**Dibujar**, **Escribir**, **Importar…**) + gesto sugerido según la herramienta activa.
   - **Inspector derecho:**
     - *Sin selección:* solo **Papel** (formato, ancho/alto, margen, color de previsualización) y resumen del dibujo. Sin controles de velocidad ni optimización.
     - *Con selección de objeto(s):* Transformación (posición, tamaño, rotación), Tinta del contorno y Tinta del relleno (mostrando si es tinta compartida por `N` objetos y botón *"Crear tinta independiente"*), y propiedades específicas del tipo (`Shape`, `TextSpec` con foco automático al crear caja de texto, `Fill`, `TraceParams` para fotos vivas).
     - *Con selección de trazos (`A`):* resumen de trazos seleccionados + acciones (`Separar en objeto nuevo`, `Eliminar trazos`, `Deshacer`).

2. **Escenas (antes Crear):**
   - **Sidebar izquierdo:** selector de escena con búsqueda y miniaturas (popover o hoja filtrable), semilla + botón `Aleatorio` (`N`), juego de tintas y número de rotuladores, y parámetros dinámicos agrupados en `DisclosureGroup` con candado individual para `Aleatorio`.
   - **Centro:** vista previa en vivo sobre el papel (misma cámara y cápsula inferior de zoom que Diseño) + indicador *"Vista previa · Sin añadir al lienzo"*.
   - **Inspector derecho:** desglose por partes/capas generadas, asignación de tintas y métricas.

3. **Foto:**
   - **Estado vacío (sin foto):** zona nativa centrada con botón **`Elegir imagen…`** y soporte para soltar PNG/JPG/TIFF/WebP.
   - **Sidebar izquierdo:** botón `Cambiar foto…`, histograma y ajustes de luz/color (`Brillo`, `Contraste`, `Medios tonos`, `Saturación`, `Tono`, `Temperatura`, `Niveles automáticos`).
   - **Centro:** vista previa con cápsula flotante superior **`Original | Dibujo | Superpuesto`** + cápsula inferior de zoom.
   - **Inspector derecho:** estilo de vectorización (`Colores`, `Flujo`, `Topografía`, `Mezcla óptica`, `Puntillismo`, etc.), relleno/trama, tintas resultantes y detalle.

4. **Modelo 3D (antes Volumen):**
   - **Sin sub-barra horizontal ni footer ancho.**
   - **Sidebar izquierdo (`Escena`):** selector de estilo con búsqueda/categorías/miniaturas + botón `Guardar estilo…`, importación OBJ/STL o primitivas + informe de malla en `DisclosureGroup`, cámara (proyección, presets `Superior / Frontal / Lateral / Isométrica`, acimut, elevación, bloqueo) y secciones plegables de luz/papel.
   - **Centro:** cápsula flotante superior **`Papel | Dividida`**; en modo dividido, visor 3D orbital a la izquierda y papel resultante a la derecha con cámara sincronizada.
   - **Inspector derecho (`Pasadas`):** lista reordenable de pasadas con ojo de visibilidad y muestra de tinta (popover directo de tintas del documento por familia, sin submenús anidados), botón `Añadir pasada` y propiedades de la pasada seleccionada.

5. **Salida:**
   - **Centro:** cápsula flotante superior **`Tinta total | Sin secado | Preparado | Recorrido`** + toggle `Ver dibujo` (en mapas de calor) + cápsula inferior de zoom.
   - **Panel inferior flotante de vidrio (plegable):** leyenda de humedad (solo visible en mapas de calor) + barra de simulación (`Espacio`, scrubber, velocidad `×1/×5/×20/×60`, toggle `Viajes`, tiempo actual/total y timeline visual de acciones/rotuladores).
   - **Inspector derecho** en 3 bloques o pestañas claras:
     1. **Preparar:** resumen de tiempo (segundos si `< 60 s`), distancia dibujo/viaje, secado, cambios de rotulador; velocidades y optimización de ruta (trasladados aquí desde Diseño); protección por zonas húmedas y sangrado.
     2. **Exportar:** distinción explícita entre **`Guardar plan con esperas (JSON)…`** (*conserva pausas de secado*) y **`Exportar ruta SVG…`** (*solo trazos, sin esperas*).
     3. **Máquina (USB / Wi-Fi):** selector `USB | Wi-Fi`, estado de conexión en vivo, host/puerto Wi-Fi y pruebas mecánicas (pluma arriba/abajo, soltar motores, origen), botón **`Trazar`**, controles inmediatos de **`Pausar`** / **`Detener`** + diálogo nativo para cambios de rotulador y secado.

### 2.4 Estructura coherente de menús y atajos

| Menú | Elementos y atajos |
| --- | --- |
| **Vectorio** | Acerca de Vectorio · Ajustes… (`⌘,`) · Servicios · Ocultar Vectorio (`⌘H`) · Ocultar otros (`⌥⌘H`) · Mostrar todo · Salir de Vectorio (`⌘Q`) |
| **Archivo** | Nuevo (`⌘N`) · Abrir proyecto… (`⌘O`) · Abrir recientes ▸ · — · Guardar (`⌘S`) · Guardar como… (`⇧⌘S`) · Mostrar en Finder · — · Importar ▸ (`SVG…`, `Convertir foto… ⇧⌘I`, `Modelo 3D…`) · Exportar ▸ (`SVG para plotter… ⌘E`, `Un SVG por rotulador… ⇧⌘E`, `Plan con esperas (JSON)…`) · — · Cerrar ventana (`⌘W`) |
| **Edición** | Deshacer (`⌘Z`) · Rehacer (`⇧⌘Z`) · — · Cortar (`⌘X`) · Copiar (`⌘C`) · Pegar (`⌘V`) · Duplicar (`⌘D`) · Eliminar (`⌫`) · — · Separar trazos en objeto nuevo (`⇧⌘G`) · — · Seleccionar todo (`⌘A`) · Seleccionar siguiente (`⇥`) · Seleccionar anterior (`⇧⇥`) · Deseleccionar (`⇧⌘A`) |
| **Objeto** | Ordenar ▸ (`Traer adelante ⌘]`, `Enviar atrás ⌘[`, `Traer al frente ⇧⌘]`, `Enviar al fondo ⇧⌘[`) · — · Bloquear / Desbloquear (`⌘L`) · Otra variación de la letra (`⌘R`) · — · Aplicar tinta activa al contorno · Aplicar tinta activa al relleno |
| **Herramientas** | Seleccionar objetos (`V`) · Seleccionar trazos (`A`) · Mano alzada (`P`) · Texto manuscrito (`T`) · Formas (`S`) · — · Paletas de tintas… (`⇧⌘P`) |
| **Visualización** | **Diseño (`⌘1`) · Escenas (`⌘2`) · Foto (`⌘3`) · Modelo 3D (`⌘4`) · Salida (`⌘5`)** · — · Mostrar/Ocultar barra lateral (`⌥⌘S`) · Mostrar/Ocultar inspector (`⌥⌘I`) · — · Acercar (`⌘=`) · Alejar (`⌘-`) · Ajustar a la ventana (`⌘0`) · Tamaño real (`⇧⌘0`) · — · Color del papel ▸ · Apariencia ▸ · — · Pantalla completa (`⌃⌘F`) |
| **Ventana** | Estándar de macOS (`Minimizar`, `Zoom`, `Traer todo al frente`, ventanas abiertas) |
| **Ayuda** | Mi primer dibujo · Atajos de teclado (`⌘/`) |

> **Atajos de una letra (`V, A, P, T, S, N, Espacio`):** nunca registrarlos como `.keyboardShortcut` globales si pueden robar pulsaciones a campos de texto; gestionarlos desde el `NSView` del lienzo cuando ningún `NSTextView`/`NSTextField` es first responder.

### 2.5 Ventanas secundarias y notificaciones
- **Ajustes (`⌘,`):** escena nativa `Settings` con `TabView` de 3 pestañas (`General`, `Documento nuevo`, `Salida y máquina`). Cambios aplicados al instante y guardados atómicamente en `preferencias.json`.
- **Avisos (Toasts vs Errores):**
  - Éxitos breves (guardado, exportado): píldora discreta temporal (3,5 s) arriba del lienzo con botón opcional **`Mostrar en Finder`**.
  - Errores (guardar, exportar, conectar): banner persistente o alerta nativa asociada a la ventana con causa exacta y botón **`Reintentar`** / **`Elegir ubicación`**.
- **Cambios sin guardar y recuperación:** una sola alerta nativa (`NSAlert` / `.confirmationDialog`) adjunta a la ventana; la recuperación al arrancar muestra nombre del proyecto y fecha/antigüedad con **`Recuperar`**, **`Más tarde`** y **`Descartar`**.

---

## 3. Arquitectura técnica Rust ↔ Swift

### 3.1 Estructura del repositorio objetivo

```text
Cargo.toml                        # workspace: vectorio-core, vectorio-engine, vectorio-ffi, (vectorio-app hasta Fase 6)
crates/
  vectorio-core/                  # INTACTO: núcleo geométrico y de plotter
  vectorio-engine/                # NUEVO (Fase 0): estado de sesión headless, undo/redo, workers, prefs, paletas, recovery
  vectorio-ffi/                   # NUEVO (Fase 1): puente UniFFI (staticlib) + buffers binarios planos para GPU
  vectorio-app/                   # Legacy egui (se conserva hasta Fase 6 y luego se retira)
macos/
  project.yml                     # XcodeGen: definición declarativa del proyecto Xcode
  VectorioApp/
    App/                          # VectorioApp.swift, Commands, SettingsScene, AppModel (@Observable)
    Bridge/                       # Bindings generados por UniFFI + decodificador de buffers binarios
    Canvas/                       # MetalCanvasView (MTKView + NSViewRepresentable), shaders .metal, gestos e interacción
    Workspaces/
      Design/                     # Sidebar (Capas/Tintas), Inspector, ToolStrip, EmptyState, PalettesSheet
      Scenes/                     # CreateWorkspaceView, CatalogPopover, DynamicParamsForm
      Photo/                      # PhotoWorkspaceView, HistogramView, AdjustPanel, StyleInspector
      Volumetric/                 # VolumetricWorkspaceView, OrbitMetalView, SceneSidebar, PassesInspector
      Output/                     # OutputWorkspaceView, HeatMapOverlay, TimelineBar, MachinePanel
    Components/                   # FloatingGlassBar, ZoomCapsule, InkSwatch, ToastBanner, NumericSliderRow
    Resources/                    # Localizable.xcstrings, Assets.xcassets
```

### 3.2 Estrategia de FFI
1. **UniFFI (`uniffi` v0.28+ con proc-macros)** en `crates/vectorio-ffi` exponiendo un objeto principal `VectorioEngine` + callback `EngineObserver` hacia Swift.
2. **Dos canales de datos:**
   - **Estado de UI y comandos (baja frecuencia):** structs/enums de UniFFI o DTOs ligeros observados por `@Observable @MainActor class AppModel`.
   - **Geometría, mallas 3D y mapas de calor (alta frecuencia / gran volumen):** buffers binarios planos (`Vec<u8>` → `Data`):
     - `CanvasBuffer`: cabecera `[rev, paper_w, paper_h, margin, segment_count]` + array plano de segmentos `(x0: f32, y0: f32, x1: f32, y1: f32, width_mm: f32, rgba: u32, flags: u32)` + bounding boxes por objeto para hit-testing inmediato.
     - `HeatGridBuffer`: dimensiones `(w, h)` + píxeles `RGBA8` para `MTLTexture` (`nearest`).
     - `VolumetricMeshBuffer`: triángulos 3D `(pos, normal, color_role)` para renderizado Metal con Z-buffer real.
3. **Motor gráfico del lienzo (`MetalCanvasView`):**
   - `MTKView` con `enableSetNeedsDisplay = true` (0 % CPU en reposo).
   - Shader Metal de segmentos con grosor físico en mm (quad expandido con caps redondeados en fragment shader + MSAA 4×).
   - Eventos AppKit (`mouseDown/Dragged/Up`, `magnify`, `scrollWheel`, `keyDown`, `NSDraggingDestination`) traducidos con precisión a mm del papel.

---

## 4. Modelo y esfuerzo recomendado por fase

| Fase | Alcance | Modelo | Esfuerzo | Motivo |
| --- | --- | --- | --- | --- |
| **Fase 0** | `vectorio-engine` headless | ChatGPT 6.2 | **High** (o **Extra High** si hay borrow-checker complejo) | Frontera arquitectónica clave en Rust y concurrencia de workers. |
| **Fase 1** | `vectorio-ffi` + Esqueleto HIG + Metal lectura | ChatGPT 6.2 | **Extra High** | Diseño del protocolo FFI, shaders Metal y anatomía Liquid Glass. |
| **Fase 2** | Espacio Diseño completo | ChatGPT 6.2 | **High** (lienzo) → **Medium** (inspector/paletas) | Matemática de asas/selección/drop frente a formularios SwiftUI. |
| **Fase 3** | Escenas y Foto | ChatGPT 6.2 | **Medium** | Reutiliza el patrón FFI y `MetalCanvasView` ya estabilizados. |
| **Fase 4** | Modelo 3D (`Volumen`) | ChatGPT 6.2 | **High** (visor 3D Metal) → **Medium** (paneles) | Z-buffer y cámara orbital sincronizada requieren precisión. |
| **Fase 5** | Salida, Máquina, Ajustes y Ayuda | ChatGPT 6.2 | **High** (máquina USB/Wi-Fi) / **Medium** (Ajustes/Ayuda) | Pausa/parada inmediata y estado en vivo sin bloquear UI. |
| **Fase 6** | i18n ES/EN, accesibilidad, empaquetado, CI | ChatGPT 6.2 | **Medium** (**Low** si separas traducción de cadenas) | Volumen mecánico de cadenas + scripts de release/CI. |

---

## 5. Plan de ejecución por fases

### Fase 0 · Extracción headless a `crates/vectorio-engine`
**Objetivo:** separar toda la lógica de aplicación no-UI que hoy vive en `crates/vectorio-app` para reutilizarla desde SwiftUI (vía FFI) y probarla sin interfaz.

**Cambios concretos:**
1. Crear `crates/vectorio-engine` y añadirlo a `Cargo.toml` raíz (`[workspace].members`). Dependencias: `vectorio-core`, `serde`, `serde_json`, `rayon`, `image`, `sys-locale`, `tempfile` (cero `egui`, `eframe`, `muda`, `rfd`, `objc2`).
2. Extraer desde `crates/vectorio-app/src/` a `crates/vectorio-engine/src/`:
   - `paths.rs`, `files.rs`, `fmt.rs`, `recovery.rs`.
   - `prefs.rs` (desacoplando `Appearance` de `egui::ThemePreference`; `Appearance` pasa a enum puro).
   - `palettes.rs`, `styles.rs`, `strokes.rs`, `create_catalog.rs`.
   - Lógica de negocio de `app.rs` → `session.rs`: `Session` dueño de `doc`, `file`, `saved`, `committed`, `history`/`future` (undo/redo con agrupación de ediciones continuas), `rev`, `selected`, `also`, `active_pen`, `stroke_selection`, `rendered`, `trace_jobs`; métodos puros de mutación, importación SVG y exportación.
   - Workers headless sin `egui::Context` usando callback `Arc<dyn Fn() + Send + Sync>`: `create_worker.rs`, `photo_worker.rs`, `volumetric_worker.rs` (+ `volumetric_styles/stats/reading/continuity/finishing` sin tipos `egui`), `output_worker.rs` y `machine_session.rs`.
3. Hacer que `crates/vectorio-app` consuma o reexporte los módulos extraídos sin regresiones.
4. Añadir tests unitarios en `crates/vectorio-engine` para `Session` (edición/undo/redo/guardar/exportar), `Recovery`, `Preferences`, `Palettes`, `strokes::Selection` y cancelación de workers.

**No tocar en esta fase:** nada de Swift ni de `scripts/install-macos.py`.

**Verificación:**
- `cargo test --workspace --locked`
- `cargo clippy --workspace --all-targets -- -D warnings`

---

### Fase 1 · Puente `vectorio-ffi` + Esqueleto SwiftUI HIG + Lienzo Metal de lectura
**Objetivo:** levantar la nueva app nativa en `macos/VectorioApp/` enlazada a Rust con anatomía Liquid Glass completa, menús coherentes y renderizado Metal fluido de archivos `.vectorio`.

**Cambios concretos:**
1. Crear `crates/vectorio-ffi` (`staticlib` + `rlib`) con UniFFI (`VectorioEngine`, `EngineObserver`) y buffers binarios planos (`canvas_render_buffer() -> Vec<u8>` con papel, segmentos en mm/RGBA y BBox por objeto).
2. Crear `scripts/build-rust-ffi.py` para compilar `libvectorio_ffi.a` y generar los bindings Swift en `macos/VectorioApp/Bridge/Generated/`.
3. Definir `macos/project.yml` (XcodeGen) con `CFBundleIdentifier = io.vectorio.mac`, tipo de documento `.vectorio`, `NSLocalNetworkUsageDescription`, `Vectorio.icns` y enlace a `libvectorio_ffi.a` + `Metal`, `MetalKit`, `AppKit`, `UniformTypeIdentifiers`, `IOKit`.
4. Construir el esqueleto SwiftUI HIG en `macos/VectorioApp/`:
   - `AppModel` (`@Observable @MainActor`) + `MainWindowView` (`NavigationSplitView` + detalle a sangre completa + `.inspector(isPresented:)`).
   - Toolbar unificada con selector `Diseño | Escenas | Foto | Modelo 3D | Salida`, título/subtítulo y toggles.
   - Barra de menús completa según la sección 2.4 (`⌘1..⌘5`, `⌥⌘S`, `⌥⌘I`, `Abrir recientes`).
   - Cápsula inferior flotante (`GlassEffectContainer` + `.glassEffect(.regular, in: .capsule)`, con respaldo si *Reducir transparencia* está activo) con métricas y zoom unificado.
   - Alerta única nativa de cambios sin guardar y diálogo de recuperación al arrancar.
5. Implementar `MetalCanvasView` (`MTKView` con shader de segmentos con grosor físico en mm y MSAA 4×), navegación por trackpad (pellizco, pan, `Espacio`+arrastre, `⌘0`, `⇧⌘0`) y apertura por arrastre de `.vectorio` y `.svg`.

**Verificación:**
- `python3 scripts/build-rust-ffi.py`
- `xcodegen generate` y `xcodebuild -project macos/Vectorio.xcodeproj -scheme Vectorio -configuration Debug build`
- `cargo test --workspace --locked`
- Revisión visual abriendo `docs/reddit/examples/design.vectorio` en modo claro y oscuro.

---

### Fase 2 · Espacio Diseño completo (interacción, capas, tintas, inspector y paletas)
**Objetivo:** paridad funcional completa (y mejor UX) del espacio **Diseño** respecto a `vectorio-app`.

**Cambios concretos:**
1. Ampliar `vectorio-ffi` para edición completa: selección simple/múltiple, transacciones `begin/commit/cancel` (un único Undo por arrastre), herramientas `V/A/P/T/S`, edición de `Item`/`Shape`/`TextSpec`/`Fill`/`TraceParams`, selección/separación de trazos individuales (`A`), gestión de tintas (incluyendo *"Crear tinta independiente"*), biblioteca de paletas y copiar/cortar/pegar vía `NSPasteboard`.
2. Completar `MetalCanvasView` con overlay de selección (marquesina, 8 asas con `⌥`/`⇧`, rotación, caja de texto redimensionable), mano alzada en vivo, resaltado de trazos individuales, drop de tintas desde el sidebar (`⌥` para relleno) y atajos del lienzo.
3. Construir la UI SwiftUI de Diseño:
   - Cápsula flotante de herramientas + píldora de tinta activa para dibujar.
   - Estado vacío accionable (*Dibujar · Escribir · Importar…*) con pista de gesto.
   - Sidebar `Capas | Tintas` con franja fija de tinta activa, reordenación drag & drop, renombrado inline y menú contextual. Hacer clic en una tinta NO deselecciona el objeto del lienzo.
   - Inspector derecho contextual limpio (sin velocidades ni optimización sin selección; foco automático al crear texto; `NSColorPanel` / `ColorPicker` nativo; aviso de tinta compartida).
   - Hoja `.sheet` de gestión de Paletas.

**Verificación:**
- Tests en Rust de transacciones Undo, trazos individuales y tintas compartidas.
- `cargo test --workspace --locked` y build limpio de Xcode.
- Prueba manual end-to-end (dibujar, escribir, formas, separar trazos, editar tinta sin perder selección, copiar/pegar, guardar/reabrir).

---

### Fase 3 · Espacios Escenas (`Crear`) y Foto (`Vectorizar`)
**Objetivo:** migrar y rediseñar los dos talleres generativos 2D con cancelación de workers y flujo coherente *"Borrador → Añadir al lienzo"*.

**Cambios concretos:**
1. Ampliar `vectorio-ffi` con catálogo unificado de Escenas, parámetros con candados, semilla/aleatorio, tintas, preview binario y colocación/apertura en Modelo 3D; y para Foto, carga de imagen, histograma, ajustes luz/color, estilos de vectorización, relleno/trama, textura original, preview binario y reedición de fotos vivas.
2. Construir `Workspaces/Scenes/` reutilizando `MetalCanvasView` y cápsula inferior de zoom, catálogo buscable con miniaturas y **`Añadir al lienzo`** como única acción primaria.
3. Construir `Workspaces/Photo/` con estado vacío + drag & drop, sidebar con `HistogramView` y ajustes, cápsula superior `Original | Dibujo | Superpuesto`, inspector de estilo/relleno/detalle y **`Añadir al lienzo` / `Actualizar en el lienzo`**.

**Verificación:**
- Cancelación limpia al arrastrar sliders rápidamente sin bloquear `@MainActor`.
- `cargo test --workspace --locked`, `cargo clippy --workspace --all-targets -- -D warnings` y build limpio de Xcode.

---

### Fase 4 · Espacio Modelo 3D (`Volumen`)
**Objetivo:** migrar y simplificar visualmente el espacio Volumen eliminando sus barras redundantes y ofreciendo órbita fluida en Metal.

**Cambios concretos:**
1. Ampliar `vectorio-ffi` con importación OBJ/STL y primitivas, `MeshReport`, 29 estilos agrupados + estilos guardados, cámara/luz/papel, CRUD y reordenación de pasadas con asignación de familia y tinta, buffers binarios para sólido 3D y papel, y exportación/colocación.
2. Implementar `OrbitMetalView` en Metal con Z-buffer real, ejes XYZ y órbita sincronizada con el papel.
3. Rediseñar `Workspaces/Volumetric/` sin sub-barra horizontal ni footer ancho: sidebar `Escena`, cápsula `Papel | Dividida`, inspector `Pasadas` con popover plano por familia (sin submenús anidados) y **`Añadir al lienzo`** como acción primaria (con exportación directa etiquetada en menú `⋯`).

**Verificación:**
- Prueba con modelo OBJ/STL denso sin tirones al orbitar y cancelación limpia.
- `cargo test --workspace --locked` y build limpio de Xcode.

---

### Fase 5 · Espacio Salida, Máquina (USB/Wi-Fi), Ajustes nativos y Ayuda
**Objetivo:** completar el flujo físico hacia el plóter, simplificar Salida y llevar Ajustes y Ayuda a escenas/hojas nativas.

**Cambios concretos:**
1. Ampliar `vectorio-ffi` con análisis de Salida (`output_ready()`, textura RGBA de mapas de calor, buffer de recorrido y timeline, exportación JSON `vectorio-output-v1` y ruta SVG), control completo de Máquina (USB/Wi-Fi, pausa/parada inmediata vía `Control`, cambios de rotulador, secado) y `Preferences`.
2. Construir `Workspaces/Output/`: cápsula superior `Tinta total | Sin secado | Preparado | Recorrido` + `Ver dibujo`, textura `MTLTexture` (`nearest`), recorrido respetando `paper_tint`, panel inferior flotante plegable de simulación/timeline, e inspector derecho en 3 bloques (`Preparar` con velocidades/optimización movidas desde Diseño, `Exportar` distinguiendo JSON con esperas vs SVG, y `Máquina`).
3. Construir escena `Settings` (`⌘,`) con 3 pestañas (`General`, `Documento nuevo`, `Salida y máquina`) y hojas de `Atajos de teclado (⌘/)` y `Mi primer dibujo`.

**Verificación:**
- `cargo test --workspace --locked` y build limpio de Xcode.
- Simulación con papel negro + tinta blanca, mapa de calor fluido y persistencia de `preferencias.json`.

---

### Fase 6 · Localización ES/EN, pulido HIG/Accesibilidad, empaquetado, CI y retirada de `egui`
**Objetivo:** dejar la app SwiftUI lista para producción, reemplazar `egui` en instalador y CI, y limpiar el workspace.

**Cambios concretos:**
1. Migrar cadenas de `crates/vectorio-app/locales/app.yml` a `macos/VectorioApp/Resources/Localizable.xcstrings` (`es` base + `en`) respetando `Preferences.language` y el separador decimal.
2. Revisar modo claro/oscuro en `980×620` y `1440×900`, *Reducir transparencia*, *Aumentar contraste*, etiquetas `accessibilityLabel`/`accessibilityHint` y orden de VoiceOver.
3. Actualizar `scripts/install-macos.py`, `scripts/build-dmg.py`, `.github/workflows/rust.yml` y `.github/workflows/release.yml` para compilar `vectorio-ffi` + SwiftUI, generar `Vectorio.app` autocontenido (conservando la instalación previa si falla el build) y publicar `.dmg`.
4. Retirar `crates/vectorio-app` del workspace y limpiar dependencias exclusivas de `egui`/`eframe`/`muda`/`rfd`.
5. Actualizar `AGENTS.md`, `LEEME.md` y `README.md` (y subir versión patch en `Cargo.toml` + `Cargo.lock` si es PR a `main`).

**Verificación final:**
- `cargo test --workspace --locked`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `xcodebuild test`
- `python3 scripts/install-macos.py` (sin cerrar instancias abiertas)
- `python3 scripts/build-dmg.py`
