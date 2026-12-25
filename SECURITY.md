# Seguridad

## Versiones con soporte

Solo la última versión publicada recibe correcciones de seguridad.

## Comunicar una vulnerabilidad

Escribe a **miseco.usa@gmail.com** con el asunto `GraphAxis: seguridad`, o usa
[Security → Report a vulnerability](https://github.com/miguelserrac/GraphAxis/security/advisories/new).
No abras una incidencia pública hasta que haya una corrección. Incluye la
versión, los pasos para reproducir el problema y, si es posible, un archivo
mínimo con datos ficticios.

## Modelo de seguridad

- **Sin conexión.** La aplicación no envía datos ni telemetría y no consulta
  servicios externos. El mapa y la búsqueda de lugares usan datos incluidos en el
  ejecutable: ni las coordenadas ni los nombres de tus nodos salen del equipo.
- **Servidor MCP local.** Escucha exclusivamente en `127.0.0.1`, valida las
  cabeceras `Host` y `Origin` y admite un token Bearer opcional. Cualquier
  programa de tu usuario puede conectarse si no defines un token; actívalo en
  equipos compartidos o desactiva el servidor en su diálogo.
- **Lectura desde MCP.** `import_graph` y `compare_graphs` leen las rutas que se
  les indican con los permisos de tu usuario. Concede acceso solo a clientes en
  los que confíes.
- **Escritura desde MCP.** Está desactivada por defecto. Con el permiso
  «Permitir que los clientes MCP modifiquen datos», un cliente puede editar el
  grafo abierto, situar nodos, anotar hallazgos y guardar proyectos o exportarlos a
  `.svg`, `.png`, `.html`, `.md`, `.xlsx` y `.csv` en cualquier carpeta donde tu usuario pueda escribir. No sustituye archivos existentes si no
  lo pide de forma expresa. Cada acción queda en el Registro MCP y los cambios en
  los datos se deshacen con `Ctrl+Z`.
- **Autoguardado.** Mientras hay cambios sin guardar se escribe una copia completa
  del proyecto, sin cifrar, en `%APPDATA%\GraphAxis\recovery`. Se borra al guardar
  o al cerrar con normalidad. Las copias de proyectos sustituidos por un cliente
  MCP se conservan, diez como máximo, hasta que las borres desde **Copias de
  recuperación**.
- **SQLite.** Las bases de datos se abren en modo de solo lectura y únicamente
  se admiten consultas `SELECT`.
- **Excel.** Los libros se leen sin ejecutar macros ni recalcular fórmulas: se
  importa el último valor guardado de cada celda. Al exportar, un texto que empieza
  por `=` se escribe como texto y nunca como fórmula.
- **Informes.** El HTML no incluye scripts ni recursos externos. Contiene las notas,
  los estados y las vistas elegidas: revísalo antes de compartirlo.
- **Archivos de proyecto.** Un `.graphaxis` es JSON sin código ejecutable y se
  valida al abrirse.
