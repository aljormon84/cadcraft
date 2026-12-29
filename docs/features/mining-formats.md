# Compatibilidad con Formatos Mineros, Topografía 3D y Curvas de Nivel

## 1. Propósito y alcance

CADCraft incorpora lectores y exportadores nativos y extensibles en Rust puro para importar y guardar geometría minera, mallas de topografía 3D y curvas de nivel directamente desde/hacia el espacio modelo, preservando metadatos de dominio mediante XDATA.

### Formatos soportados (apertura y guardado)

| Software / Estándar | Extensiones | Apertura | Guardado / Exportación | Geometría soportada | Metadatos (XDATA) |
|---|---|---|---|---|---|
| **GEOVIA Surpac ASCII** | `.str`, `.dtm` | Sí | Sí (`write_surpac_str`, `write_surpac_dtm_pair`) | Cadenas 3D (`Polyline3d`), puntos (`Point`), mallas DTM (`PolyfaceMesh`) | `CADCRAFT_SURPAC` |
| **GEOVIA GEMS ASCII** | `.tri`, `.tin` | Sí | Sí (`write_gems`) | Sólidos y superficies trianguladas (`PolyfaceMesh`) | `CADCRAFT_GEMS` |
| **Datamine ASCII / CSV** | `.asc`, `.csv` | Sí | Sí (strings, `*pt.csv`, `*tr.csv`) | Cadenas 3D, puntos y wireframes pareados `*pt` + `*tr` | `CADCRAFT_DATAMINE` |
| **LandXML 1.2** | `.xml`, `.landxml` | Sí | Sí (`write_landxml`) | Superficies TIN (`<Surface>`), `<CgPoints>`, `<Breaklines>` y curvas de nivel (`<Contours><Contour elev="...">`) | `CADCRAFT_LANDXML` |
| **Wavefront OBJ** | `.obj` | Sí | Sí (`write_obj`) | Mallas trianguladas (`PolyfaceMesh`) y polilíneas (`l`) | `CADCRAFT_MESH` |
| **STL** | `.stl` | Sí (ASCII y binario) | Sí (binario) | Mallas trianguladas con deduplicación de vértices | `CADCRAFT_MESH` |
| **Open Mining Format (GMG OMF v1)** | `.omf` | Sí (binario zlib y JSON) | Sí (binario zlib v1) | `SurfaceElement`, `LineSetElement`, `PointSetElement` | `CADCRAFT_OMF` |

> **Nota sobre Maptek Vulcan (`.00t` / `.dgd`):** Los formatos binarios propietarios de Vulcan están excluidos intencionalmente. Para intercambiar modelos desde Vulcan, usa **DXF**, **OBJ**, **STL**, **LandXML** o **OMF**.

## 2. Cómo usar esta funcionalidad

### Apertura y guardado desde la app (`cadcraft`)
- **Abrir (`File ▸ Open`):** selecciona el filtro **Mining & 3D files (MSR, OMF, STR, DTM, TRI, TIN, XML, OBJ, STL)** o **All files**.
- **Guardar / Exportar (`File ▸ Save As`):** elige directamente `.omf`, `.landxml`/`.xml`, `.obj`, `.stl`, `.str`, `.dtm`, `.tri`/`.tin`, `.csv`/`.asc`, además de `.dxf`, `.dwg`, `.svg`, `.png`, `.jpg` y `.pdf`.

### Generación de curvas de nivel (`CONTOURS`)
El comando `CONTOURS` (alias: `CONTOUR`, `ISOLINES`) corta las mallas topográficas (`PolyfaceMesh` y `Face3d`) seleccionadas —o todas las del espacio modelo si no hay selección— a un intervalo vertical constante y genera polilíneas 3D continuas (`Polyline3d`):

- **Interactivo en la línea de comandos:** escribe `CONTOURS` e ingresa el intervalo deseado (por defecto `5.0`).
- **Por JSON / MCP / CLI:**
  ```json
  { "interval": 5.0, "major": 5, "minZ": 100.0, "maxZ": 500.0, "layer": "CONTOURS" }
  ```
- **Capas generadas:**
  - `<layer>_MAJOR` (por defecto `CONTOURS_MAJOR`): curvas maestras cada `major` intervalos.
  - `<layer>_MINOR` (por defecto `CONTOURS_MINOR`): curvas secundarias.
- Al exportar el dibujo a **LandXML 1.2 (`.landxml` / `.xml`)**, las polilíneas con elevación constante en capas cuyo nombre contiene `CONTOUR` se guardan automáticamente como etiquetas `<Contours><Contour elev="...">`.

### Desde la línea de comandos (`cadcraft-cli`)
```bash
# Inspeccionar entidades y capas importadas
cadcraft-cli info pit_surface.dtm

# Generar curvas de nivel cada 5m y exportar a LandXML u OMF
cadcraft-cli run pit_surface.dtm --script 'CONTOURS 5\n' --save pit_with_contours.landxml
cadcraft-cli convert topo.landxml topo.omf
```

## 3. Convenciones de coordenadas y archivos pareados

- **Surpac `.str` / `.dtm`:** el formato usa `String#, Y (Norte), X (Este), Z (Cota)` y se mapea automáticamente a `(X=Este, Y=Norte, Z=Cota)` tanto al abrir como al guardar. Al abrir `modelo.dtm` en escritorio/CLI se carga automáticamente `modelo.str` si está en la misma carpeta; al exportar a `.dtm`, guarda también un `.str` con el mismo nombre base para mantener el par completo.
- **Datamine `*pt` / `*tr`:** al abrir `*tr.csv` / `*tr.asc` se carga automáticamente el `*pt.*` compañero. Al guardar en `.csv`/`.asc`, si el nombre termina en `tr`/`_tri` se exporta la tabla de triángulos, si termina en `pt` la tabla de puntos de wireframe, y en caso contrario la tabla de strings.
- **LandXML 1.2:** `<P>`, `<CgPoint>`, `<PntList3D>` y `<PntList2D>` siguen el estándar `Norte Este [Cota]`, convertido automáticamente en ambos sentidos.
