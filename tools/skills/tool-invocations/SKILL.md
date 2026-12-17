---
name: tool-invocations
description: Cómo emitir llamadas a herramientas en este runtime DSH. Usala antes de llamar a una herramienta (shell, edición de archivos, subagentes, tablero de tareas), y sobre todo después de una llamada que no se ejecutó o fue ignorada.
---

# Llamadas a herramientas

En DSH las llamadas son un canal estructurado: el modelo invoca una herramienta por su nombre exacto con un objeto JSON de argumentos, y el harness la ejecuta. No hay envoltorio de texto ni etiquetas que escribir.

## Reglas

- Llamá por el canal de tool calls. No escribas `<function_calls>`, `<invoke>`, `<parameter>`, `<tool_name>` ni `<edit ...>` como texto: DSH no los parsea, así que no se ejecuta nada y el turno se pierde.
- Usá el nombre exacto de la herramienta tal como aparece en la lista, con valores reales. Nunca emitas plantillas ni placeholders (`TOOL_NAME`, `PARAMETER_NAME`, `"..."`, un campo requerido vacío), y nunca copies un ejemplo de las instrucciones como si fuera una llamada.
- Los argumentos son un único objeto JSON que respeta el esquema: nombres y tipos declarados, todos los parámetros requeridos, nada de más. El orden de las claves es irrelevante.
- Las llamadas independientes pueden ir juntas; las dependientes esperan el resultado anterior.
- Leé cada resultado. Si hay error, corregí los argumentos o elegí otra herramienta; nunca repitas la misma llamada idéntica.
- Errores típicos de ejecución: `apply_patch` necesita `*** Begin Patch` ... `*** End Patch` y contexto de hunk que coincida; `grep`/`glob` con timeout necesitan una ruta y un patrón más acotados; `read` necesita un archivo de texto y un offset dentro del archivo.

## Después de un fallo

Si una llamada no produjo resultado, revisá si emitiste texto en lugar de una llamada. No repitas el mismo texto: rehacé la acción como llamada real con un payload más corto, o dividila en varias llamadas chicas.
