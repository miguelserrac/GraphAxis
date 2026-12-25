<p align="center">
  <img src="assets/icon.png" width="96" alt="Icono de GraphAxis">
</p>

<h1 align="center">GraphAxis</h1>

<p align="center">
  Editor, análisis y visualización de grafos en el escritorio, con aceleración por GPU.
</p>

<p align="center">
  <a href="https://github.com/miguelserrac/GraphAxis/actions/workflows/ci.yml"><img src="https://github.com/miguelserrac/GraphAxis/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/miguelserrac/GraphAxis/releases/latest"><img src="https://img.shields.io/github/v/release/miguelserrac/GraphAxis?color=0F4F3C&label=versi%C3%B3n" alt="Última versión"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licencia-MIT-0F4F3C" alt="Licencia MIT"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0F4F3C" alt="Windows 10 y 11 x64">
  <img src="https://img.shields.io/badge/Rust-100%25-0F4F3C" alt="100 % Rust">
</p>

![Ventana principal de GraphAxis](docs/graphaxis-dark.png)

GraphAxis crea grafos desde cero o los importa desde archivos y bases de datos,
permite modificar cualquier dato, calcula métricas de red, sugiere relaciones que
no están en los datos, busca patrones sospechosos, dibuja la red sobre un mapa y
simula qué ocurre cuando falla una parte. Es una aplicación nativa: funciona sin
conexión, no incluye navegador embebido ni telemetría y los datos no salen del
equipo.

*GraphAxis is a native desktop application for building, editing, analysing
and visualizing graphs. The whole interface and its reports are available in English:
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

**Con tus datos**

1. Pulsa **Importar** o arrastra un archivo a la ventana.
2. Revisa las columnas propuestas de origen, destino, peso y fecha. Si tienes una
   tabla de nodos, añádela en el mismo diálogo.
3. En **Algoritmos**, detecta comunidades o calcula una centralidad; el resultado
   queda disponible para color, tamaño, filtros y tablas.
4. En **Auditoría**, busca ciclos o nodos de paso. Haz clic en un hallazgo para
   verlo en el lienzo.
5. Selecciona un nodo y pulsa **Simular caída** para medir el impacto.
6. En **Relaciones**, busca enlaces probables y posibles duplicados.
7. Si los nodos tienen coordenadas, ciudad o país, cambia de **Grafo** a **Mapa**
   (`M`).

Los botones **?** explican qué calcula cada opción, cuándo usarla y cómo leer el
resultado.

**Desde cero**

1. Pulsa **Nuevo** (`Ctrl+N`) y elige un proyecto vacío, una plantilla o un generador.
2. Haz doble clic en el lienzo para crear un nodo y escribe su nombre.
3. Con la herramienta de arista (`E`), arrastra de un nodo a otro.
4. Edita el resto de los datos en el inspector o en la tabla. Todo se deshace con
   `Ctrl+Z`.

Los cinco ejemplos del menú **Demos** permiten probarlo todo con datos ficticios:
fraude financiero, cadena de suministro, cadena de suministro geográfica,
dependencias de software y una red sintética de 10 000 nodos.

## Funciones

### Edición

- Crear, mover, fijar, conectar, invertir, fusionar, duplicar, copiar, pegar y
  borrar nodos y aristas en el lienzo, con menú contextual.
- Inspector y tabla editables con validación por tipo, cambios en bloque, columnas
  nuevas y pegado desde hojas de cálculo.
- Un solo historial de deshacer y rehacer para datos y vista. El archivo importado
  no se modifica nunca.
- Los análisis anteriores a un cambio se marcan como desactualizados y se
  recalculan con un clic.
- Autoguardado y recuperación tras un cierre inesperado.

### Construcción rápida

- **Plantillas** con columnas ya definidas: flujo de dinero, cadena de suministro,
  dependencias y red de contactos.
- **Entrada por texto**: una relación por línea (`A -> B`, `A -- B`,
  `A -> B : 12.5` o columnas separadas por coma o tabulador), con vista previa.
- **Generadores** con semilla: camino, ciclo, estrella, completo, árbol, rejilla,
  bipartito, Erdős–Rényi, Barabási–Albert, Watts–Strogatz y DAG por capas.
- **Combinar** otro archivo con el proyecto por identificador, conservando,
  actualizando o sumando pesos.
- **Proyecto nuevo a partir de la selección.**

### Datos

- Importa CSV, TSV, Excel (`.xlsx` y `.xls`), Parquet, JSON, NDJSON, SQLite,
  GraphML y GEXF. En un libro de Excel se eligen las hojas de nodos y aristas.
- Detecta separador, coma decimal, fechas y tipos de columna.
- Grafos dirigidos o no dirigidos. Las aristas paralelas se conservan, suman,
  promedian o reducen a su máximo.
- Exporta un libro de Excel con nodos, aristas, métricas, hallazgos y sugerencias
  en hojas separadas. Un texto que empieza por `=` se escribe como texto.
- Exporta nodos y aristas con sus métricas a CSV, el grafo a GraphML y GEXF, el
  lienzo o el mapa a PNG (1×, 2× o 4×) o SVG y un informe de auditoría en Markdown
  o HTML.
- Compara el grafo con otro proyecto o archivo: lo añadido, eliminado y modificado
  se resalta en el lienzo y se exporta a CSV.
- Los proyectos `.graphaxis` guardan posiciones, estilo, filtros, hallazgos, notas,
  vistas, sugerencias y simulación, además de la semilla y la huella SHA-256 de los
  datos. Se abren los creados con versiones anteriores.

### Relaciones

- **Enlaces probables**: pares sin conectar ordenados por vecinos comunes, Jaccard,
  Adamic-Adar, asignación de recursos, coseno o conexión preferencial, con los
  vecinos que explican cada uno. Se dibujan con línea discontinua y no cuentan en
  ningún cálculo hasta que los aceptas.
- **Qué medida acierta más**: oculta parte de las aristas, intenta recuperarlas y
  compara las medidas con el azar. Avisa si ninguna lo supera.
- **Nodos parecidos** a uno dado, desde el inspector o el menú contextual.
- **Posibles duplicados**: compara nombres sin mayúsculas, tildes, puntuación ni
  forma societaria, y los vecinos que comparten. Muestra ambos nodos lado a lado y
  permite fusionarlos eligiendo el valor de cada campo. Nunca fusiona por su cuenta.

Un enlace sugerido no es un hecho comprobado. Las aristas aceptadas quedan marcadas
en la columna de origen, en el lienzo y en el informe.

### Mapa

![Caída simulada de un país sobre el mapa](docs/graphaxis-map.png)

- Mapa incluido en la aplicación, sin teselas ni peticiones de red, con más detalle
  al acercarse.
- Usa las columnas de latitud y longitud o las deduce de la ciudad y el país con una
  tabla local. Cada punto indica su precisión: exacta, ciudad o país.
- Lo ambiguo o no encontrado se lista para que lo corrijas. Los nodos sin
  coordenadas quedan en una bandeja y se arrastran a su sitio.
- Las aristas siguen el camino más corto sobre la Tierra, también al cruzar el
  antimeridiano. Su longitud en kilómetros puede guardarse en una columna.
- Los nodos que coinciden se agrupan con un contador y se separan al acercarse.

### Cadena de suministro

- Elige qué columnas hacen de coste, tiempo, distancia, capacidad, oferta y demanda.
- Flujo máximo y de coste mínimo con varios orígenes y destinos, por selección,
  categoría o país, con las aristas saturadas y la demanda sin atender.
- **Escenario geográfico**: simula la caída de un país o de un radio en kilómetros y
  mide la demanda que deja de atenderse, las componentes aisladas y la variación de
  coste.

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
| Centralidad | PageRank, HITS, intermediación (Brandes), cercanía armónica, autovector, Katz, grado y fuerza, K-Core |
| Estructura | Componentes débiles y fuertes, agrupamiento y triángulos, puntos de articulación y puentes, orden topológico, ruta crítica, árbol de expansión mínimo y máximo |
| Comunidades | Louvain y Leiden con resolución configurable y modularidad Q |
| Caminos | Camino más corto por saltos, peso, coste, tiempo o distancia y k alternativas |
| Flujo | Flujo máximo, corte mínimo y flujo de coste mínimo |
| Relaciones | Vecinos comunes, Jaccard, Adamic-Adar, asignación de recursos, coseno y conexión preferencial |

Se ejecutan en segundo plano, muestran el progreso y pueden cancelarse. En grafos
de más de 5000 nodos, la intermediación y la cercanía se estiman con una muestra
de nodos; el tamaño de la muestra es configurable. Autovector y Katz avisan si no
convergen, y el orden topológico y la ruta crítica señalan los ciclos que los
impiden.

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
- **Estados y notas**: cada hallazgo se marca como pendiente, revisado, confirmado o
  descartado, con una nota. Se conservan al repetir el análisis. También hay notas en
  nodos y aristas.
- **Vistas guardadas** con cámara, filtros, estilo, aislamiento y modo. El informe
  incluye las que elijas.

![Tema claro con curvas de percolación y hallazgos revisados](docs/graphaxis-light.png)

Un hallazgo señala un patrón que conviene revisar. No demuestra por sí solo una
irregularidad.

### Rendimiento

Memoria residente en Windows, sin tarjeta gráfica (equipo de integración continua,
dibujo por software):

| Grafo | 0.2.0 | 0.3.0 |
| --- | --- | --- |
| Sin datos | 74 MB | 74 MB |
| 800 nodos, 3190 aristas | 85 MB | 86 MB |
| 10 000 nodos, 39 990 aristas | 103 MB | 105 MB |
| 50 000 nodos, 199 990 aristas | 141 MB | 138 MB |

El mapa se carga al abrirlo y ocupa entre 10 y 15 MB (medido en Linux). El
ejecutable de Windows pasa de 38,3 a 42,6 MB por los datos cartográficos y la lectura
y escritura de Excel. Con 50 000 nodos y 199 990 aristas, buscar enlaces probables
costó 0,1 s y evaluar las seis medidas 0,6 s (Linux, 4 núcleos).

Los datos de GraphAxis ocupan unos 32 MB en el último caso; el resto es el
sistema gráfico y varía con el controlador y la resolución. Las capturas de esta
página se hicieron con dibujo por software a doble resolución, que consume más.
Editar ese mismo grafo costó entre 5 y 25 ms por operación (Linux, 4 núcleos). Sin
cambios en pantalla, la ventana no se redibuja.

### Apariencia

Temas oscuro y claro, en español e inglés. La interfaz es monocromática y el color
de acento se elige en **Ajustes → Apariencia**, con seis muestras o un color libre.

## Atajos

| Atajo | Acción |
| --- | --- |
| `Ctrl+K` | Buscar un nodo o ejecutar una acción |
| `Ctrl+N` | Proyecto nuevo |
| `Ctrl+I` | Importar datos |
| `Ctrl+O` | Abrir proyecto |
| `Ctrl+S` / `Ctrl+Mayús+S` | Guardar / guardar como |
| `Ctrl+E` | Exportar |
| `Ctrl+Z` / `Ctrl+Y` | Deshacer / rehacer |
| `V` / `N` / `E` | Seleccionar / añadir nodo / añadir arista |
| `T` | Entrada rápida por texto |
| `Supr` | Borrar los datos seleccionados |
| `Ctrl+A` | Seleccionar todo |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` / `Ctrl+D` | Copiar / cortar / pegar / duplicar |
| `Espacio` | Pausar o reanudar la física |
| `F` | Encuadrar todo |
| `M` | Cambiar entre grafo y mapa |
| `Esc` | Cancelar o quitar selección y resaltado |
| Doble clic | Crear un nodo en el vacío, centrar un nodo o editar una celda |
| Rueda | Zoom en el cursor |
| Arrastrar | Desplazar la vista o mover un nodo |
| `Mayús` + clic | Añadir a la selección |
| `Mayús` + arrastrar | Seleccionar un área |
| Clic derecho | Acciones del nodo, la arista o el lienzo |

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

Las herramientas marcadas con ✎ cambian datos o escriben archivos. Solo funcionan
si activas **Permitir que los clientes MCP modifiquen datos** en el diálogo de
conexión, que está desactivado por defecto. Cada lote se aplica entero o no se
aplica. Las que sustituyen el proyecto lo rechazan si hay cambios sin guardar,
salvo con `discard_changes`, que antes guarda una copia de recuperación.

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
| `run_structure_analysis` | Orden topológico, ruta crítica o árbol de expansión |
| `find_shortest_path` | Caminos más cortos por saltos, peso, coste, tiempo o distancia |
| `compute_max_flow` | Flujo máximo y corte mínimo, con uno o varios extremos |
| `compute_min_cost_flow` | Flujo de coste mínimo, saturación y demanda sin atender |
| `find_critical_points` | Puntos de articulación y puentes |
| `detect_cycles` | Ciclos sospechosos |
| `detect_anomalies` | Nodos de paso, intermediarios y atípicos |
| `simulate_node_removal` | Impacto de eliminar nodos o aristas |
| `simulate_regional_failure` | Impacto de la caída de un país o un radio |
| `run_resilience_curve` | Curvas de percolación |
| `find_similar_nodes` | Nodos que comparten más vecinos con uno dado |
| `predict_links` | Enlaces probables, como sugerencias provisionales |
| `evaluate_link_prediction` | Compara las medidas de similitud con el azar |
| `find_duplicates` | Parejas que pueden ser la misma entidad |
| `compare_graphs` | Compara con otro proyecto o archivo |
| `focus_subgraph` | Resalta y encuadra un subgrafo |
| `isolate_subgraph` | Muestra solo una parte del grafo |
| `style_and_filter` | Grafo o mapa, vistas guardadas, colores, tamaños, layout y filtros |
| `reset_view` | Restablece la vista |
| `create_project` ✎ | Proyecto nuevo, vacío o desde una plantilla |
| `add_nodes` ✎, `add_edges` ✎ | Añaden nodos y aristas por lotes, o aceptan sugerencias |
| `update_elements` ✎ | Modifica, renombra, invierte o fusiona |
| `delete_elements` ✎ | Borra nodos y aristas de los datos |
| `manage_columns` ✎ | Añade, renombra, borra y convierte columnas |
| `resolve_locations` ✎ | Sitúa los nodos por ciudad y país o con coordenadas dadas |
| `annotate` ✎ | Estados, notas y propuestas descartadas |
| `generate_graph` ✎ | Genera un grafo con semilla |
| `undo` ✎ | Deshace los últimos pasos |
| `save_project` ✎ | Guarda el proyecto o exporta SVG, PNG, HTML, Markdown, Excel o la comparación en CSV |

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
| `graphaxis-core` | Topología CSR, tablas, edición reversible, generadores, importación, exportación y proyectos |
| `graphaxis-geo` | Mapa base, proyección, distancias y resolución de lugares |
| `graphaxis-layout` | Motores de layout |
| `graphaxis-algo` | Métricas, comunidades, similitud, duplicados, flujo, auditoría, resiliencia e informes |
| `graphaxis-render` | Dibujo con `wgpu`, cámara, selección e imágenes |
| `graphaxis-mcp` | Estado compartido, servidor MCP y puente stdio |
| `graphaxis-app` | Interfaz de escritorio |

Comprobaciones previas a un cambio:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

El mapa base y la tabla de lugares están en `crates/graphaxis-geo/data`. Se generan
con `python3 scripts/build_geodata.py`, que descarga la versión 5.1.2 de Natural Earth.
Solo hace falta para actualizarlos.

## Datos cartográficos

Costas, fronteras y ciudades: [Natural Earth](https://www.naturalearthdata.com), de
dominio público, tomadas de
[nvkelso/natural-earth-vector](https://github.com/nvkelso/natural-earth-vector) a
escalas 1:110m y 1:50m. Las fronteras siguen el criterio de esa fuente y no expresan
una posición propia.

## Privacidad y seguridad

GraphAxis no envía datos ni comprueba actualizaciones. El modelo de seguridad y la
forma de comunicar vulnerabilidades están en [SECURITY.md](SECURITY.md).

## Autor y licencia

Creado por **Miguel Serra Cortés** ([@miguelserrac](https://github.com/miguelserrac)).
Publicado con licencia [MIT](LICENSE). Para citarlo, usa [CITATION.cff](CITATION.cff).
