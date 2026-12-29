# Compatibilidad con Formatos Mineros y de Ingeniería 3D

## 1. Propósito y alcance

CADCraft incorpora lectores nativos y extensibles en Rust puro para importar geometría minera, topográfica y de mallas 3D directamente al espacio modelo, preservando los metadatos de dominio mediante XDATA para futuras extracciones.

### Formatos soportados

| Software / Estándar | Extensiones | Geometría importada | Metadatos preservados (XDATA) |
|---|---|---|---|
| **GEOVIA Surpac ASCII** | `.str`, `.dtm` | Polilíneas 3D (`Polyline3d`), puntos (`Point`), superficies trianguladas (`PolyfaceMesh`) | `CADCRAFT_SURPAC` (location, fecha, propósito, `string_id`, descriptores `D1..D5`, objetos DTM) |
| **GEOVIA GEMS ASCII** | `.tri`, `.tin` | Sólidos y superficies trianguladas (`PolyfaceMesh`) | `CADCRAFT_GEMS` (nombre del sólido/superficie, conteo de vértices y caras) |
| **Datamine ASCII / CSV** | `.asc`, `.csv` | Cadenas 3D (`Polyline3d`), puntos (`Point`) y wireframes pareados `*pt` + `*tr` (`PolyfaceMesh`) | `CADCRAFT_DATAMINE` (tipo de tabla, columnas originales, grupo/superficie y atributos de fila) |
| **LandXML 1.2** | `.xml`, `.landxml` | Superficies TIN (`PolyfaceMesh`), `<CgPoints>` (`Point`) y `<Breaklines>` (`Polyline3d`) | `CADCRAFT_LANDXML` (unidades lineales, nombre de superficie/punto/breakline) |
| **Wavefront OBJ** | `.obj` | Mallas trianguladas (`PolyfaceMesh`, soporta polígonos de N lados e índices relativos) y líneas `l` (`Polyline3d`) | `CADCRAFT_MESH` (grupo/objeto) |
| **STL (ASCII y binario)** | `.stl` | Mallas trianguladas con deduplicación de vértices (`PolyfaceMesh`) | `CADCRAFT_MESH` (nombre del sólido y modo ASCII/binario) |
| **Open Mining Format (GMG OMF v1)** | `.omf` | `SurfaceElement` (`PolyfaceMesh`), `LineSetElement` (`Polyline3d`) y `PointSetElement` (`Point`) en contenedor binario zlib o JSON | `CADCRAFT_OMF` (versión OMF, proyecto, elemento, descripción y nombres de canales `data`) |

> **Nota sobre Maptek Vulcan (`.00t` / `.dgd`):** Los formatos binarios propietarios de Vulcan no están incluidos. Para intercambiar modelos desde Vulcan hacia CADCraft, expórtalos a **DXF**, **OBJ**, **STL**, **LandXML** o **OMF**.

## 2. Cómo usar esta funcionalidad

### Desde la aplicación de escritorio (`cadcraft`)
1. Abre el menú **File ▸ Open** (o arrastra el archivo a la ventana).
2. Selecciona el filtro **Mining & 3D files (MSR, OMF, STR, DTM, TRI, TIN, XML, OBJ, STL)** o **All files**.
3. Elige el archivo deseado; CADCraft convertirá automáticamente la geometría al espacio modelo y creará capas por objeto, superficie o número de string.
4. Usa el **ViewCube 3D** o `Shift` + botón central del ratón para orbitar e inspeccionar la geometría 3D, y `VSCURRENT` para alternar entre alámbrico, sombreado o conceptual.

### Desde la línea de comandos (`cadcraft-cli`)
```bash
# Inspeccionar entidades y capas importadas
cadcraft-cli info pit_surface.dtm

# Convertir un archivo minero a DXF, DWG o render PNG
cadcraft-cli convert ore_shell.omf ore_shell.dxf
cadcraft-cli convert topo.landxml topo.png
```

## 3. Convenciones de coordenadas y archivos pareados

- **Surpac `.str`:** Las columnas siguen el estándar Surpac `String#, Y (Norte), X (Este), Z (Cota)`. CADCraft las mapea automáticamente a `(X=Este, Y=Norte, Z=Cota)`.
- **Surpac `.dtm`:** En compilaciones nativas (escritorio y CLI), al abrir `modelo.dtm` CADCraft busca y carga automáticamente el archivo compañero `modelo.str` en el mismo directorio para resolver las coordenadas de los triángulos.
- **Datamine `*tr.csv` / `*tr.asc`:** En compilaciones nativas, al abrir una tabla de triángulos cuyo nombre termina en `tr` o `_tri`, CADCraft busca automáticamente la tabla de puntos compañera (`*pt.*` o `*_pt.*`) en la misma carpeta.
- **LandXML 1.2:** Las etiquetas `<P>`, `<CgPoint>` y `<PntList3D>` siguen el estándar `Norte Este Cota` (`N E Z`), que CADCraft convierte automáticamente a `(Este, Norte, Cota)`.

## 4. Resolución rápida de problemas

- **"Surpac DTM requires its companion .str file":** Coloca el archivo `.str` con el mismo nombre base junto al `.dtm` en la misma carpeta.
- **"Datamine triangle table requires its companion points (*pt) file":** Asegúrate de tener el archivo `*pt.csv` / `*pt.asc` junto al `*tr.csv` / `*tr.asc`.
- **Un `.xml` o `.csv` no se abre como formato minero:** Por seguridad, `.xml` solo se enruta a LandXML si contiene `<LandXML`, y `.csv`/`.asc` solo se enrutan a Datamine si su encabezado coincide con columnas Datamine (`XP/YP/ZP`, `PID`, `PT1/PT2/PT3`, `PVALUE/STRING`).
