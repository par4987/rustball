# Importadores de datos reales: uso responsable

Rustball se distribuye con contenido propio. Los datos reales de clubes y
planteles son opcionales y los carga el usuario. Este documento aclara qué
herramientas publicamos y qué no.

## Qué NO publicamos

- **Scrapers o descargadores** de Transfermarkt, PES u otras bases propietarias.
  Sus términos de uso prohíben la extracción y la minería de datos, y reservan
  los derechos sobre sus bases (ver el detalle en [DATOS_REALES.md](DATOS_REALES.md)).
- **Datos empaquetados** de esas fuentes: ni CSV, ni JSON, ni planteles, ni
  imágenes. `saves/`, `squads/` y los CSV quedan fuera del repo (`.gitignore`).

## Qué SÍ podés hacer con el proyecto

1. **Importar un archivo que ya tengas.** El importador genérico de `rb-data`
   lee CSV/JSON que aporta el usuario; no descarga nada. Si conseguiste los
   datos, la responsabilidad de cumplir los términos de la fuente es tuya.
2. **Usar APIs con tu propia clave en runtime.** Servicios como
   football-data.org o API-Football permiten consultar datos con una cuenta
   personal, sujeto a sus propios términos (atribución, límites, no
   redistribución).
3. **Cargar un mundo propio**: el mundo entero es JSON legible
   (`World::save` / `World::load`) y se puede editar desde el juego.

## Atribución

Si usás datos de fuentes con licencia abierta (Wikidata CC0, OpenFootball de
dominio público, Wikipedia CC BY-SA), atribuí según corresponda. Para CC BY-SA
indicá la fuente, la licencia y si modificaste los datos, y no los mezcles con
el código del juego: van en una carpeta separada con su propio `NOTICE`.

## Recomendación

Para el repo público y la demo: sólo contenido propio. Para uso personal:
importá tus datos localmente y no los publiques ni los incluyas en capturas.
