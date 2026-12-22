# Historial de cambios

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y
el proyecto usa [versionado semántico](https://semver.org/lang/es/).

## [1.0.0] - 2026-12-22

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

[1.0.0]: https://github.com/miguelserrac/GraphAxis/releases/tag/v1.0.0
