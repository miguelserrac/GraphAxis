# Historial de cambios

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y
el proyecto usa [versionado semántico](https://semver.org/lang/es/).

## [0.3.0] - 2026-12-25

### Añadido

- Enlaces probables con seis medidas de similitud, los vecinos comunes que explican cada uno y aceptación o descarte uno a uno o en bloque. Las aristas aceptadas quedan marcadas como sugeridas.
- Evaluación de las medidas con aristas ocultas: AUC, precisión, medida recomendada y aviso si ninguna supera al azar.
- Nodos parecidos a uno dado y detección de posibles duplicados, con comparación lado a lado y elección del valor de cada campo al fusionar.
- Vista de mapa sin conexión con Natural Earth a dos escalas, arcos de círculo máximo, agrupación de nodos coincidentes y exportación a PNG y SVG.
- Detección de coordenadas, resolución de ciudades y países con una tabla local, bandeja de nodos sin ubicación y columna de distancia en kilómetros.
- Demo de cadena de suministro geográfica.
- Columnas de coste, tiempo, distancia, capacidad, oferta y demanda para caminos y flujos.
- Flujo de coste mínimo y flujos con varios orígenes y destinos, por selección, categoría o país.
- Escenario geográfico: caída de un país o de un radio en kilómetros, con demanda sin atender y variación de coste.
- Importación de `.xlsx` y `.xls` con elección de hojas, y exportación a un libro de Excel.
- Estado y nota en cada hallazgo, y notas en nodos y aristas.
- Vistas guardadas con filtros, estilo, aislamiento y modo. El informe incluye las elegidas.
- Botones **?** con una explicación de cada algoritmo, métrica y opción de análisis.
- Ocho herramientas MCP: `find_similar_nodes`, `predict_links`, `evaluate_link_prediction`, `find_duplicates`, `resolve_locations`, `compute_min_cost_flow`, `simulate_regional_failure` y `annotate`. Las que cambian datos piden el permiso de escritura.
- `save_project` exporta también a PNG, HTML, Markdown y Excel.

### Cambiado

- El código de la ventana principal y de las herramientas MCP se reparte en módulos.
- Los proyectos usan el esquema 3. Los de la 0.1.0 y la 0.2.0 se abren sin pérdidas, pero un proyecto guardado con la 0.3.0 no se abre en versiones anteriores.
- `compute_max_flow` admite varios orígenes y destinos y usa la columna de capacidad si existe; antes usaba siempre el peso.
- `style_and_filter` cambia entre grafo y mapa y aplica vistas guardadas.
- Los marcadores de cámara pasan a ser vistas guardadas. Los antiguos siguen funcionando.

## [0.2.0] - 2026-12-23

### Añadido

- Proyectos nuevos: vacíos, desde cuatro plantillas o con un generador (`Ctrl+N`).
- Edición en el lienzo: crear, conectar, mover, fijar, fusionar, invertir, duplicar, copiar, pegar y borrar nodos y aristas.
- Edición en el inspector y en la tabla, con validación, cambios en bloque, gestión de columnas y pegado desde hojas de cálculo.
- Historial único de deshacer y rehacer para datos y vista, con menú de pasos.
- Aviso de resultados desactualizados tras un cambio, con recálculo en un clic.
- Autoguardado cada 20 segundos y recuperación tras un cierre inesperado.
- Entrada rápida por texto, once generadores con semilla, combinación con otro archivo y proyecto a partir de la selección.
- Orden topológico y ruta crítica, con los ciclos que los impiden, y árboles de expansión mínimo y máximo.
- Centralidad de autovector y de Katz, con aviso si no convergen.
- Comparación con otro proyecto o archivo: diferencias resaltadas en el lienzo, en una tabla, en el informe y en CSV.
- Exportación a SVG.
- Once herramientas MCP para crear, editar, generar, comparar, deshacer y guardar. Los cambios necesitan el permiso «Permitir que los clientes MCP modifiquen datos», desactivado por defecto.
- Color de acento configurable en Ajustes → Apariencia: seis muestras, color libre, vista previa y restablecer.
- Paleta de datos Monocromo, usada por defecto en los proyectos nuevos. Los guardados conservan la suya.
- La publicación se detiene si el tag no coincide con la versión de `Cargo.toml`.

### Cambiado

- Los bucles y las aristas paralelas se ven separados en el lienzo.
- Un proyecto editado guarda siempre sus datos. El archivo importado no se toca nunca.
- Interfaz monocromática en los temas claro y oscuro. El verde queda para el icono, el instalador y el README.
- Los botones de caída pasan a ser de contorno; rojo y ámbar se reservan para alertas y hallazgos.
- Al arrancar se prueba primero la API gráfica nativa, sin cargar en memoria los controladores de las demás.
- La ventana se abre maximizada si no cabe en la pantalla.
- El encuadre deja libre la barra de edición.
- El panel izquierdo ya no se ensancha solo al abrir la pestaña Datos.

### Corregido

- La ventana ya no se redibuja sin descanso cuando no hay cambios en pantalla.
- `load_demo_graph` e `import_graph` ya no sustituyen en silencio un proyecto con cambios sin guardar. Con `discard_changes` guardan antes una copia de recuperación.

## [0.1.0] - 2026-12-22

### Añadido

- Lienzo acelerado por GPU con nodos instanciados, aristas, flechas y etiquetas
  automáticas según el espacio disponible.
- Importación de CSV, TSV, Parquet, JSON, NDJSON, SQLite, GraphML y GEXF con
  asignación de columnas y tratamiento de aristas paralelas.
- Layouts ForceAtlas2, Fruchterman-Reingold, circular por comunidades, radial
  y jerárquico, reproducibles a partir de una semilla.
- PageRank, HITS, intermediación, cercanía armónica, K-Core, agrupamiento,
  componentes, comunidades Louvain y Leiden, caminos mínimos y flujo máximo.
- Auditoría: ciclos, nodos de paso, intermediarios, valores atípicos y puntos
  críticos.
- Simulación de caídas con impacto inmediato y curvas de percolación.
- Línea temporal con ventana deslizante o acumulada.
- Servidor MCP local por Streamable HTTP y puente stdio, con registro de
  acciones y posibilidad de deshacerlas.
- Exportación a PNG, CSV, GraphML, GEXF e informes en Markdown y HTML.
- Interfaz en español e inglés con temas oscuro y claro.
- Instalador para Windows y versión portable.

[0.3.0]: https://github.com/miguelserrac/GraphAxis/releases/tag/v0.3.0
[0.2.0]: https://github.com/miguelserrac/GraphAxis/releases/tag/v0.2.0
[0.1.0]: https://github.com/miguelserrac/GraphAxis/releases/tag/v0.1.0
