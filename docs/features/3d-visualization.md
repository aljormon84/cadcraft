# Visualización y Navegación 3D (Hito 1)

## Propósito operativo y alcance

Este módulo habilita la visualización ortográfica 3D real, el sombreado por estilos visuales y la navegación interactiva en espacio Modelo dentro de CADCraft (escritorio nativo con GPU/CPU, WebAssembly y exportación headless a PNG/SVG/PDF).

### Qué resuelve
- Proyección ortográfica 3D de geometría del espacio Modelo (`3DFACE`, `POLYFACE MESH`, `SOLID`, `TRACE`, `LINE`, `3DPOLY`, `LWPOLYLINE`, `CIRCLE`, `ARC`, `ELLIPSE`, `HELIX`, `SPLINE`, `POINT`, `RAY`, `XLINE`, `LEADER`, `MLEADER`, `HATCH`, `REGION`, bloques `INSERT` y extrusión por propiedad `THICKNESS`).
- Ocultación de líneas ocultas (`HIDE` / `Hidden`) y sombreado direccional/técnico para los 10 estilos visuales de `VSCURRENT`.
- Navegación 3D en vivo mediante ratón (`Shift + botón central`), comandos interactivos (`3DORBIT`, `3DFORBIT`) y cubo de vistas interactivo **ViewCube**.
- Encuadre automático 3D (`ZOOM Extents`) al cambiar a vistas predefinidas (Frontal, Derecha, Isométricas, etc.).
- Grilla proyectada sobre el plano XY del UCS, ejes X/Y/Z en color e ícono UCS 3D con eje Z azul.
- Etiqueta dinámica de ventana gráfica (`+  |  <Vista>  |  <Estilo visual>`).

### Qué NO altera
- **Flujo 2D clásico (vista en planta `Top` + estilo `2D Wireframe`):** mantiene exactamente el pipeline 2D original de cero sobrecosto, sin cambios de rendimiento ni de apariencia.
- **Espacio Papel (Layouts):** permanece en proyección 2D de lámina.
- **Modelado sólido B-Rep y selección/OSNAP 3D completo:** las operaciones booleanas B-Rep y el picking/OSNAP sobre raycasting 3D corresponden a hitos posteriores (Hitos 2 y 3).

---

## Cómo usar la visualización y navegación 3D paso a paso

### 1. Orbitar la vista en tiempo real
- **Desde cualquier herramienta (Espacio Modelo):** mantén presionado **`Shift` + botón central del ratón** y arrastra para orbitar suavemente alrededor del objetivo (`TARGET`). El arrastre con botón central sin `Shift` sigue haciendo **Pan** 2D.
- **Desde la línea de comandos o menú:** ejecuta `3DORBIT` (alias `3DO`, `ORBIT`) o `3DFORBIT` y arrastra con el botón izquierdo en el lienzo. Pulsa `Esc` o `Enter` para salir.
- **Desde el ViewCube:**
  - **Arrastrar** sobre el cubo o el anillo de brújula rota la vista 3D en vivo.
  - **Clic en una cara** (`TOP`, `FRONT`, `BACK`, `LEFT`, `RIGHT`, `BOTTOM`) cambia a esa vista ortogonal y encuadra el modelo si contiene entidades.
  - **Clic en el anillo de brújula** gira la vista en pasos de 45° (y sale automáticamente de planta hacia una inclinación 3D).
  - **Clic en el ícono Home (casa)** regresa a vista `Top` y ejecuta `ZOOM Extents`.
  - **Clic derecho en el ViewCube** abre el menú rápido con todas las vistas ortogonales e isométricas (`SW`, `SE`, `NE`, `NW`).

> **Nota sobre Deshacer (`UNDO`):** orbitar interactivamente con el ratón o el ViewCube actualiza la cámara en vivo sin saturar la pila de deshacer (`UNDO`), por lo que `Ctrl+Z` sigue deshaciendo tu última operación de dibujo.

### 2. Cambiar a vistas estándar por comando o menú
Menú **View ▸ 3D Views** o comandos directos:
- Ortogonales: `view.top`, `view.bottom`, `view.front`, `view.back`, `view.left`, `view.right`.
- Isométricas: `view.swiso`, `view.seiso`, `view.neiso`, `view.nwiso`.
- Dirección personalizada: `VPOINT` (acepta vector `x,y,z` o `Rotate` con ángulos XY y Z) y `VIEW` opción `Orthographic`.

### 3. Cambiar el estilo visual (`VSCURRENT` / `HIDE`)
Menú **View ▸ Visual Styles** o línea de comandos (`VSCURRENT`, alias `SHADEMODE` / `VISUALSTYLES`, o `HIDE` / `HI`):

| Estilo (`VSCURRENT`) | Etiqueta en viewport | Comportamiento visual |
|---|---|---|
| `2dWireframe` | `2D Wireframe` | Alámbrico clásico; en vista `Top` usa el motor 2D directo. |
| `Wireframe` | `Wireframe` | Alámbrico 3D proyectado con aristas sin relleno de caras. |
| `Hidden` | `Hidden` | Ocultación de aristas traseras (caras opacas con color de fondo + contornos). |
| `Shaded` | `Shaded` | Caras sólidas sombreadas con doble luz direccional sin aristas sobrepuestas. |
| `Shaded with Edges` | `Shaded with Edges` | Caras sombreadas con contornos oscuros definidos. |
| `Realistic` | `Realistic` | Sombreado con iluminación direccional y brillo especular. |
| `Conceptual` | `Conceptual` | Sombreado técnico tipo Gooch (tonos cálidos y fríos) + aristas. |
| `Shades of Gray` | `Shades of Gray` | Sombreado monocromático en escala de grises + aristas. |
| `Sketchy` | `Sketchy` | Caras ocultas con trazo enfatizado estilo boceto. |
| `X-Ray` | `X-Ray` | Caras translúcidas sombreadas que dejan ver la geometría interior. |

### 4. Renderizado headless (CLI y automatización)
La proyección 3D y los estilos visuales funcionan igual sin interfaz gráfica mediante `cadcraft-cli`:
```sh
cadcraft-cli run \
  --script $'BOX 0,0,0 10 10 15\nview.swiso\nvscurrent.shadededges\n' \
  --export caja3d.png
```

---

## Interpretación de indicadores visuales

- **Etiqueta superior izquierda del lienzo:** muestra `+  |  <Vista>  |  <Estilo visual>` (ej. `+  |  SW Isometric  |  Shaded with Edges`, o `Custom View` al orbitar libremente). En vista en planta con `2D Wireframe` conserva exactamente `+  |  Top  |  2D Wireframe`.
- **Ejes 3D e ícono UCS:** en vistas 3D los ejes se codifican por color: **X** rojo, **Y** verde y **Z** azul (`#4C8BF5`). Cuando un eje apunta casi perpendicular a la pantalla se oculta su etiqueta para evitar superposiciones.
- **Grilla 3D:** proyecta el plano XY del UCS actual con adaptación automática de escala; en vistas totalmente de canto (como `Front` o `Right` exactas) oculta las líneas coplanares degeneradas y mantiene visibles los ejes X/Z o Y/Z.

---

## Preguntas frecuentes y resolución de problemas

- **No veo relleno sólido al dibujar un `BOX` o `3DFACE`:** verifica que el estilo visual no sea `2D Wireframe` ni `Wireframe`. Cambia a `Shaded with Edges` o `Conceptual` desde **View ▸ Visual Styles** o escribiendo `VSCURRENT Shaded`.
- **Al cambiar a `Front` el dibujo parece quedar fuera de pantalla:** las vistas predefinidas encuadran automáticamente cuando hay objetos; si orbitaste manualmente o ajustaste `TARGET`, haz doble clic en el botón central o ejecuta `ZOOM Extents`.
- **Dos caras intersectándose en medio del aire muestran un orden aproximado:** el motor del Hito 1 utiliza algoritmo del pintor por profundidad de cara para compatibilidad total con WebGL2, GPUs sin buffer de profundidad y exportación vectorial/PNG. Para cortes exactos en intersecciones complejas se incorporará geometría B-Rep en hitos posteriores.
- **Cómo volver rápidamente a trabajo 2D estándar:** pulsa el botón **Home** del ViewCube (o ejecuta `view.top`) y cambia el estilo a `2D Wireframe` (`vscurrent.2dwireframe`).
