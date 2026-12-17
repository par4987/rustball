---
name: tool-invocations
description: How to emit tool calls correctly in this runtime. Use it whenever you are about to call a tool (shell, file edits, subagents, task board), and especially after any call that failed to parse or was ignored - the usual cause is a missing wrapper or invented pseudo-syntax.
---

# Tool invocations

El runtime lee las llamadas a herramientas del texto del mensaje. Una llamada sólo se ejecuta si la estructura es exacta: un envoltorio, una o más invocaciones adentro, y cada parámetro dentro de su invocación.

## Forma canónica

```
(envoltorio de apertura: etiqueta function_calls)
  (invocación: etiqueta invoke con el atributo name="NOMBRE_DE_HERRAMIENTA")
    (parámetro: etiqueta parameter con name="NOMBRE" y, si es texto, string="true")
    valor
    (cierre de parameter)
  (cierre de invoke)
(cierre del envoltorio: barra function_calls)
```

Reglas que importan:

- El envoltorio es obligatorio. Una invocación sin envoltorio se ignora: el turno termina sin resultado de herramienta.
- `string="true"` sólo hace falta en parámetros de texto; para números, booleanos, arrays y objetos se escribe el valor en JSON y se omite.
- Los nombres de herramienta son exactos (`pwsh`, `read`, `write`, `edit`, `subagent`, `team_task_get`, ...). Un nombre mal escrito devuelve "unknown tool".
- Varias llamadas independientes pueden compartir un envoltorio; las dependientes tienen que esperar el resultado anterior.
- Dentro de los valores de parámetros, el código y la prosa van como texto común. Nunca pegues markup de llamadas a herramientas dentro del contenido de un archivo: el parser lee el mensaje completo y va a intentar ejecutarlo.

## Errores frecuentes

- Falta el envoltorio: el más común. Empezar siempre por la línea de apertura del envoltorio y cerrar al final.
- Sintaxis inventada (tags pseudo XML con barras o corchetes que no son la estructura canónica): la llamada se descarta en silencio.
- Invocación truncada (sin cierre): se descarta.
- Markup de ejemplo dentro de un prompt o del contenido de un archivo: se ejecuta. Evitalo describiéndolo con palabras.

## Después de un fallo

Si una llamada no produjo resultado, no repitas el mismo texto. Reescribila de cero en la forma canónica, con un payload más corto si el anterior era largo, y preferí varias llamadas chicas antes que una enorme.
