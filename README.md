<p align="center">
  <img src="assets/icon.png" width="96" alt="Icono de GraphAxis">
</p>

<h1 align="center">GraphAxis</h1>

<p align="center">
  Análisis, auditoría y visualización de grafos en el escritorio, con aceleración por GPU.
</p>

<p align="center">
  <a href="https://github.com/miguelserrac/GraphAxis/actions/workflows/ci.yml"><img src="https://github.com/miguelserrac/GraphAxis/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/miguelserrac/GraphAxis/releases/latest"><img src="https://img.shields.io/github/v/release/miguelserrac/GraphAxis?color=0F4F3C&label=versi%C3%B3n" alt="Última versión"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licencia-MIT-0F4F3C" alt="Licencia MIT"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0F4F3C" alt="Windows 10 y 11 x64">
  <img src="https://img.shields.io/badge/Rust-100%25-0F4F3C" alt="100 % Rust">
</p>

![Ventana principal de GraphAxis](docs/graphaxis-dark.png)

GraphAxis importa relaciones desde archivos o bases de datos, calcula métricas de
red, busca patrones sospechosos y simula qué ocurre cuando falla una parte de la
red. Es una aplicación nativa: funciona sin conexión, no incluye navegador
embebido ni telemetría y los datos no salen del equipo.

*GraphAxis is a native desktop application for graph analysis, auditing and
visualization. The whole interface and its reports are available in English:
click **ES** in the top bar to switch.*

## Instalación

Descarga la última versión desde
[Releases](https://github.com/miguelserrac/GraphAxis/releases/latest):

| Archivo | Uso |
| --- | --- |
| [`GraphAxis-Setup.exe`](https://github.com/miguelserrac/GraphAxis/releases/latest/download/GraphAxis-Setup.exe) | Instalador con acceso directo, asociación de `.graphaxis` y desinstalador |
| [`GraphAxis-windows-x64-portable.zip`](https://github.com/miguelserrac/GraphAxis/releases/latest/download/GraphAxis-windows-x64-portable.zip) | Versión portable |
| `SHA256SUMS.txt` | Sumas de comprobación |

Requisitos: Windows 10 u 11 de 64 bits y una GPU con DirectX 12 o Vulkan.
Los binarios no están firmados digitalmente, por lo que SmartScreen puede pedir
confirmación la primera vez que se ejecutan.

## Primeros pasos

1. Pulsa **Importar** o arrastra un archivo a la ventana.
2. Revisa las columnas propuestas de origen, destino, peso y fecha. Si tienes una
   tabla de nodos, añádela en el mismo diálogo.
3. En **Algoritmos**, detecta comunidades o calcula una centralidad; el resultado
   queda disponible para color, tamaño, filtros y tablas.
4. En **Auditoría**, busca ciclos o nodos de paso. Haz clic en un hallazgo para
   verlo en el lienzo.
5. Selecciona un nodo y pulsa **Simular caída de este nodo** para medir el impacto.

Los cuatro ejemplos del menú **Demos** permiten probarlo todo sin datos propios:
fraude financiero, cadena de suministro, dependencias de software y una red
sintética de 10 000 nodos.

## Funciones

### Datos

- Importa CSV, TSV, Parquet, JSON, NDJSON, SQLite, GraphML y GEXF.
- Detecta separador, coma decimal, fechas y tipos de columna.
- Grafos dirigidos o no dirigidos. Las aristas paralelas se conservan, suman,
  promedian o reducen a su máximo.
- Exporta nodos y aristas con sus métricas a CSV, el grafo a GraphML y GEXF, el
  lienzo a PNG (1×, 2× o 4×) y un informe de auditoría en Markdown o HTML.
- Los proyectos `.graphaxis` guardan posiciones, estilo, filtros, hallazgos y
  simulación, además de la semilla y la huella SHA-256 de los datos.

### Layouts

| Motor | Detalles |
| --- | --- |
| ForceAtlas2 | Barnes-Hut, LinLog, gravedad fuerte, antisolapamiento, atracción por comunidad y convergencia automática |
| Fruchterman-Reingold | Fuerzas clásicas con el mismo motor paralelo |
| Circular | Agrupado por comunidades |
| Radial | Distancia al nodo seleccionado o anillos por métrica |
| Jerárquico | Capas según la dirección de las aristas |

La misma semilla produce el mismo punto de partida. Si las aristas tienen fecha,
aparece una línea temporal con ventana deslizante o acumulada.

### Algoritmos

| Grupo | Algoritmos |
| --- | --- |
| Centralidad | PageRank, HITS, intermediación (Brandes), cercanía armónica, grado y fuerza, K-Core |
| Estructura | Componentes débiles y fuertes, agrupamiento y triángulos, puntos de articulación y puentes |
| Comunidades | Louvain y Leiden con resolución configurable y modularidad Q |
| Caminos | Camino más corto con o sin pesos y k alternativas |
| Flujo | Flujo máximo y corte mínimo |

Se ejecutan en segundo plano, muestran el progreso y pueden cancelarse. En grafos
de más de 5000 nodos, la intermediación y la cercanía se estiman con una muestra
de nodos; el tamaño de la muestra es configurable.

### Auditoría y resiliencia

- **Ciclos** dirigidos con longitud y peso mínimo configurables, ordenados por
  volumen o por cuello de botella.
- **Nodos de paso**: cuentas con mucha actividad que apenas retienen saldo.
- **Intermediarios** entre comunidades y **valores atípicos** por puntuación Z
  robusta.
- **Simulación de caídas**: variación del componente gigante, nodos aislados y
  flujo antes y después.
- **Curva de percolación**: compara ataques dirigidos con fallos aleatorios y
  resume la robustez en el índice R.

![Tema claro con curvas de percolación y hallazgos](docs/graphaxis-light.png)

Un hallazgo señala un patrón que conviene revisar. No demuestra por sí solo una
irregularidad.

## Atajos

| Atajo | Acción |
| --- | --- |
| `Ctrl+K` | Buscar un nodo o ejecutar una acción |
| `Ctrl+I` | Importar datos |
| `Ctrl+O` | Abrir proyecto |
| `Ctrl+S` / `Ctrl+Mayús+S` | Guardar / guardar como |
| `Ctrl+E` | Exportar |
| `Ctrl+Z` / `Ctrl+Y` | Deshacer / rehacer |
| `Espacio` | Pausar o reanudar la física |
| `F` | Encuadrar todo |
| `Esc` | Quitar selección y resaltado |
| Rueda | Zoom en el cursor |
| Arrastrar | Desplazar la vista |
| `Mayús` + clic | Añadir a la selección |
| `Mayús` + arrastrar | Seleccionar un área |
| Clic derecho | Acciones del nodo |

## Servidor MCP

GraphAxis incluye un servidor [MCP](https://modelcontextprotocol.io) para que los
clientes MCP compatibles consulten el grafo y controlen la ventana. Escucha solo
en `127.0.0.1`; el puerto, un token opcional y su activación se configuran desde
el indicador **MCP** de la barra superior, donde también se copia la
configuración con un clic.

**Streamable HTTP**

```json
{
  "mcpServers": {
    "graphaxis": {
      "type": "http",
      "url": "http://127.0.0.1:47841/mcp"
    }
  }
}
```

**stdio**, mediante el puente `graphaxis-mcp.exe`. GraphAxis debe estar abierto:

```json
{
  "mcpServers": {
    "graphaxis": {
      "command": "C:\\Program Files\\GraphAxis\\graphaxis-mcp.exe",
      "args": []
    }
  }
}
```

Las respuestas están paginadas y resumidas para no devolver nunca el grafo
completo. Las acciones que cambian la vista se anuncian sobre el lienzo, quedan en
la pestaña **Registro MCP** y se deshacen con `Ctrl+Z`.

| Herramienta | Función |
| --- | --- |
| `get_graph_summary` | Resumen del grafo y sus columnas |
| `load_demo_graph` | Carga un ejemplo |
| `import_graph` | Importa un archivo local |
| `search_nodes` | Busca y ordena nodos por texto, valor o métrica |
| `get_node_details` | Propiedades, métricas y vecinos |
| `get_ego_network` | Red de vecinos hasta una distancia |
| `run_centrality` | Calcula una centralidad |
| `detect_communities` | Detecta comunidades |
| `find_shortest_path` | Caminos más cortos |
| `compute_max_flow` | Flujo máximo y corte mínimo |
| `find_critical_points` | Puntos de articulación y puentes |
| `detect_cycles` | Ciclos sospechosos |
| `detect_anomalies` | Nodos de paso, intermediarios y atípicos |
| `simulate_node_removal` | Impacto de eliminar nodos o aristas |
| `run_resilience_curve` | Curvas de percolación |
| `focus_subgraph` | Resalta y encuadra un subgrafo |
| `isolate_subgraph` | Muestra solo una parte del grafo |
| `style_and_filter` | Colores, tamaños, layout y filtros |
| `reset_view` | Restablece la vista |

## Compilar desde el código

Necesitas [Rust](https://rustup.rs) estable y, en Windows, las Build Tools de
Visual Studio con C++.

```powershell
git clone https://github.com/miguelserrac/GraphAxis.git
cd GraphAxis
cargo build --release --workspace
```

Los ejecutables quedan en `target\release`. Para generar el instalador, copia
`GraphAxis.exe`, `graphaxis-mcp.exe`, `LICENSE` y `README.md` en `dist` y compila
`installer\GraphAxis.iss` con Inno Setup 6.

| Crate | Contenido |
| --- | --- |
| `graphaxis-core` | Topología CSR, tablas, máscaras, importación, exportación y proyectos |
| `graphaxis-layout` | Motores de layout |
| `graphaxis-algo` | Métricas, comunidades, flujo, auditoría, resiliencia e informes |
| `graphaxis-render` | Dibujo con `wgpu`, cámara, selección e imágenes |
| `graphaxis-mcp` | Estado compartido, servidor MCP y puente stdio |
| `graphaxis-app` | Interfaz de escritorio |

Comprobaciones previas a un cambio:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Privacidad y seguridad

GraphAxis no envía datos ni comprueba actualizaciones. El modelo de seguridad y la
forma de comunicar vulnerabilidades están en [SECURITY.md](SECURITY.md).

## Autor y licencia

Creado por **Miguel Serra Cortés** ([@miguelserrac](https://github.com/miguelserrac)).
Publicado con licencia [MIT](LICENSE). Para citarlo, usa [CITATION.cff](CITATION.cff).
