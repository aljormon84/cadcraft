# Visualización, Interacción y Modelado Sólido 3D (Hitos 1, 2 y 3)

## Propósito operativo y alcance

Este conjunto de módulos habilita en CADCraft el flujo 3D completo de extremo a extremo:
- **Hito 1 (Visualización y navegación 3D):** proyección ortográfica 3D, 10 estilos visuales (`VSCURRENT`), órbita interactiva, ViewCube 3D, grilla/ejes/ícono UCS 3D y exportación headless PNG/SVG/PDF.
- **Hito 2 (Interacción 3D):** selección/picking 3D con orden de profundidad (la cara frontal gana sobre la trasera), selección por ventana/cruce/lazo proyectado 3D, referencias a objetos **OSNAP 3D** (`END`, `MID`, `CEN`, `NOD`, `NEA` con coordenada Z real) y dibujo directo proyectado sobre el plano XY del UCS actual.
- **Hito 3 (Modelado sólido 3D):** conversión a sólidos cerrados (`CONVTOSOLID`), operaciones booleanas CSG exactas (`UNION`, `SUBTRACT`, `INTERSECT`), corte sólido por plano con tapa cerrada (`SLICE`), propiedades de masa 3D analíticas (`MASSPROP`: volumen, área superficial, centroide 3D, caja envolvente y momentos de inercia) y persistencia estándar en DXF/DWG vía `PolyfaceMesh`.

### Qué resuelve
- Proyección ortográfica 3D de geometría del espacio Modelo (`3DFACE`, `POLYFACE MESH`, `SOLID`, `TRACE`, `LINE`, `3DPOLY`, `LWPOLYLINE`, `CIRCLE`, `ARC`, `ELLIPSE`, `HELIX`, `SPLINE`, `POINT`, `RAY`, `XLINE`, `LEADER`, `MLEADER`, `HATCH`, `REGION`, bloques `INSERT` y extrusión por propiedad `THICKNESS`).
- Ocultación de líneas ocultas (`HIDE` / `Hidden`) y sombreado direccional/técnico para los 10 estilos visuales de `VSCURRENT`.
- Navegación 3D en vivo mediante ratón (`Shift + botón central`), comandos interactivos (`3DORBIT`, `3DFORBIT`) y cubo de vistas interactivo **ViewCube**.
- Encuadre automático 3D (`ZOOM Extents`) al cambiar a vistas predefinidas (Frontal, Derecha, Isométricas, etc.).
- Picking y selección por ventana/cruce/lazo en vistas 3D respetando la profundidad de caras en estilos sombreados/ocultos.
- OSNAP 3D sobre aristas, vértices y centros con elevación Z real y desproyección automática del cursor sobre el plano XY del UCS activo al dibujar.
- Operaciones sólidas 3D: `CONVTOSOLID`, `UNION`, `SUBTRACT`, `INTERSECT`, `SLICE` (con tapas cerradas y opción `keepBoth`) y `MASSPROP` 3D.

### Qué NO altera
- **Flujo 2D clásico (vista en planta `Top` + estilo `2D Wireframe`):** mantiene exactamente el pipeline 2D original de cero sobrecosto (R-tree 2D, OSNAP 2D y regiones 2D), sin cambios de rendimiento ni de apariencia.
- **Espacio Papel (Layouts):** permanece en proyección 2D de lámina.
- **Regiones 2D (`UNION`/`SUBTRACT`/`INTERSECT`/`MASSPROP` sobre `Region`):** conservan intacto el motor booleano 2D exacto de líneas y arcos.

---

## Cómo usar la visualización y navegación 3D paso a paso

### 1. Orbitar la vista en tiempo real
- **Desde cualquier herramienta (Espacio Modelo):** mantén presionado **`Shift` + botón central del ratón** y arrastra para orbitar suavemente alrededor del objetivo (`TARGET`). El arrastre con botón central sin `Shift` sigue haciendo **Pan** 2D.
- **Desde la línea de comandos o menú:** ejecuta `3DORBIT` (alias `3DO`, `ORBIT`) o `3DFORBIT` y arrastra con el botón izquierdo en el lienzo. Pulsa `Esc` o `Enter` para salir.
- **Desde el ViewCube:**
  - **Arrastrar** sobre el cubo o el anillo de brújula rota la vista 3D en vivo.
  - **Clic en una cara, arista o esquina (26 zonas):** las 6 caras (`TOP`, `FRONT`, `BACK`, `LEFT`, `RIGHT`, `BOTTOM`), las 12 aristas oblicuas a 45° (ej. `Top-Front`, `Front-Right`) y las 8 esquinas isométricas (`SW`, `SE`, `NE`, `NW` superiores e inferiores) se iluminan al pasar el ratón y cambian la vista al hacer clic encuadrando el modelo.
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

### 5. Selección, OSNAP 3D y modelado sólido (Hitos 2 y 3)
- **Selección 3D:** haz clic directamente sobre cualquier arista o cara visible en estilos sombreados/ocultos (la cara frontal tiene prioridad), o arrastra una ventana/cruce/lazo en vistas 3D.
- **OSNAP 3D y dibujo sobre UCS:** al activar comandos de dibujo en vistas isométricas o personalizadas, el cursor se engancha a vértices (`END`), puntos medios (`MID`), centros (`CEN`), nodos (`NOD`) y puntos cercanos (`NEA`) conservando la coordenada Z real; en espacio libre, los clics se proyectan sobre el plano XY del UCS a la `ELEVATION` actual.
- **Flujo de modelado booleano 3D:**
  1. Crea primitivas (`BOX`, `CYLINDER`, `SPHERE`, etc.) o contornos cerrados con `THICKNESS`.
  2. Convierte las caras en un sólido cerrado único con `CONVTOSOLID` (crea un `PolyfaceMesh` cerrado).
  3. Combina sólidos con `UNION`, `SUBTRACT` o `INTERSECT`, o córtalos con tapa cerrada usando `SLICE` (`keepBoth: true` para conservar ambas mitades).
  4. Consulta volumen, área superficial, centroide 3D y momentos de inercia con `MASSPROP`.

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
