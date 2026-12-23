# Historial de cambios

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y
el proyecto usa [versionado semántico](https://semver.org/lang/es/).

## [0.2.0] - 2026-12-23

### Añadido

- Color de acento configurable en Ajustes → Apariencia: seis muestras, color libre, vista previa y restablecer.
- Paleta de datos Monocromo, usada por defecto en los proyectos nuevos. Los guardados conservan la suya.
- La publicación se detiene si el tag no coincide con la versión de `Cargo.toml`.

### Cambiado

- Interfaz monocromática en los temas claro y oscuro. El verde queda para el icono, el instalador y el README.
- Los botones de caída pasan a ser de contorno; rojo y ámbar se reservan para alertas y hallazgos.
- El panel izquierdo ya no se ensancha solo al abrir la pestaña Datos.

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

[0.2.0]: https://github.com/miguelserrac/GraphAxis/releases/tag/v0.2.0
[0.1.0]: https://github.com/miguelserrac/GraphAxis/releases/tag/v0.1.0
