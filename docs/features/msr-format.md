# Soporte de Archivos MSR (`.msr`)

## Propósito operativo y alcance

CADCraft soporta la apertura e importación directa de archivos binarios **`.msr`** para trabajar con su información geométrica general CAD (polígonos 3D, mallas/superficies trianguladas, puntos/marcadores, curvas de nivel y patrones de puntos), preservando además todos los metadatos y tags del archivo para futuras integraciones y extracciones avanzadas.

### Qué resuelve
- **Apertura directa desde la interfaz:** menú **File ▸ Open** (filtro `MSR files (MSR)`), comando `OPEN`/`IMPORT` o arrastrando/abriendo un `.msr` desde línea de comandos (`cadcraft archivo.msr`).
- **Conversión y automatización headless vía CLI:**
  - `cadcraft-cli info archivo.msr` inspecciona entidades, capas y extensión del dibujo importado.
  - `cadcraft-cli convert archivo.msr salida.dxf` convierte un `.msr` a DXF estándar (o DWG / PNG / SVG / PDF).
- **Dos variantes del formato soportadas:**
  1. **Registros etiquetados estándar (`0x11 <tag>`):**
     - **Polígonos (`0x49`):** se importan como `Polyline3d` cerradas conservando las coordenadas absolutas 3D (`origen + relativo`).
     - **Curvas de nivel (`Contour`):** se importan como `Polyline3d` abiertas.
     - **Marcadores, patrones y mallas de puntos (`0x0D`):** se importan como entidades `Point` en su capa correspondiente.
  2. **Superficies trianguladas paginadas (`0x13` en offset `1024`):**
     - Decodifica bloques paginados alineados a 1024 bytes (incluidos vértices que cruzan límites de bloque) y sus triángulos indexados base 0, generando una entidad `PolyfaceMesh` lista para visualización 3D sombreada, oculta o alámbrica y exportación DXF/DWG.
- **Metadatos preservados:** el nombre del objeto se usa para crear una capa dedicada (o `MSR_SURFACE` / `MSR_POLYGON` / `MSR_POINTS` por defecto) y se adjunta un resumen JSON en XDATA (`CADCRAFT_MSR`) para consultas posteriores.

### Qué NO altera
- No modifica el flujo ni el rendimiento de archivos DXF, DWG, SVG ni PDF.
- No realiza escritura binaria `.msr` ni cálculos específicos de dominio (como voladura o cubicación de bloques), pero deja la estructura interna y los metadatos expuestos para conectar módulos especializados sin reescribir el decodificador.

---

## Cómo usar archivos `.msr` paso a paso

1. **Abrir en la aplicación de escritorio:**
   - Selecciona **File ▸ Open...**, elige el filtro **MSR files (MSR)** y abre tu archivo `.msr`.
   - Si es una superficie 3D o polígono con relieve, cambia a vista `SW Isometric` en el **ViewCube** y selecciona un estilo sombreado (`Shaded with Edges` o `Conceptual`) en **View ▸ Visual Styles**.
2. **Inspeccionar o convertir por CLI:**
   ```sh
   cadcraft-cli info superficie.msr
   cadcraft-cli convert poligono.msr poligono.dxf
   cadcraft-cli run superficie.msr --script $'view.swiso\nvscurrent.shadededges\n' --export vista.png
   ```

---

## Preguntas frecuentes y resolución de problemas

- **El archivo `.msr` no abre y muestra `MSR: invalid magic header`:** el archivo está dañado o no corresponde a la firma binaria de 8 bytes esperada (`11 15 D0 0B ED 00 00 04`).
- **Las coordenadas aparecen muy lejos del origen `(0, 0)`:** los archivos `.msr` suelen usar coordenadas topográficas absolutas (ej. Este/Norte en cientos de miles de metros). Usa doble clic en el botón central o `ZOOM Extents` para encuadrar el modelo.
- **Orden de ejes `X-Z-Y` vs `X-Y-Z`:** por defecto se decodifican las tripletas relativas en orden `X-Z-Y` (el orden verificado en las muestras de referencia). Desde la API de `cadcraft_io::msr` se puede solicitar explícitamente `MsrAxisOrder::Xyz` cuando otra variante lo requiera.
