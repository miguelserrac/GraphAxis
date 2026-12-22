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
  servicios externos.
- **Servidor MCP local.** Escucha exclusivamente en `127.0.0.1`, valida las
  cabeceras `Host` y `Origin` y admite un token Bearer opcional. Cualquier
  programa de tu usuario puede conectarse si no defines un token; actívalo en
  equipos compartidos o desactiva el servidor en su diálogo.
- **Archivos del cliente MCP.** La herramienta `import_graph` lee las rutas que
  se le indican con los permisos de tu usuario. Concede acceso solo a clientes
  en los que confíes.
- **SQLite.** Las bases de datos se abren en modo de solo lectura y únicamente
  se admiten consultas `SELECT`.
- **Archivos de proyecto.** Un `.graphaxis` es JSON sin código ejecutable y se
  valida al abrirse.
