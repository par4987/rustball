# Datos reales de clubes, ligas y planteles

**Qué se puede usar legalmente en el juego y en un repo público, y con qué fuentes.**

- Fecha de la investigación: 2026-12-11.
- Alcance: documentación e investigación, sin cambios de código.
- Autor: subagente de investigación legal/datos (`task-17`), para el proyecto Rustball.

> **Esto no es asesoría legal.** Soy un agente de investigación, no un abogado. Las
> conclusiones son un mapa de riesgos para tomar decisiones de ingeniería; antes de un
> lanzamiento comercial (o de firmar las bases de un concurso) hay que consultar a un
> abogado de propiedad intelectual y de datos, en Argentina y, si el backend o el demo
> se publica en la UE/EE. UU., en esa jurisdicción.

---

## 0. Método y confianza de esta investigación

- El **buscador web falló** en esta sesión (error `HTTP 402: Insufficient Balance`), así
  que no hubo búsqueda abierta de noticias ni de jurisprudencia. Todo lo verificable se
  obtuvo con **web_fetch sobre URLs conocidas**.
- Se verificaron en línea (URLs y hallazgos al final, en el anexo):
  - Licencia de Wikidata (CC0).
  - Licencia del texto de Wikipedia (CC BY-SA 4.0 + GFDL) y sus requisitos de atribución.
  - Licencia de OpenFootball (dominio público, según el README de `openfootball/england`).
  - Precios y Términos y Condiciones de football-data.org.
  - Términos de uso de Transfermarkt.
  - Texto de la Ley argentina 11.723 en InfoLeg.
  - Existencia de la Directiva 96/9/CE (bases de datos) en EUR-Lex y un resumen
    secundario de su contenido (Wikipedia).
- **No se pudo verificar** (se marca así en todo el documento):
  - API-Football: el sitio responde `403` (Cloudflare) a web_fetch.
  - Kaggle: la página de términos requiere JavaScript y devolvió sólo el título.
  - El texto completo de la Directiva 96/9/CE (EUR-Lex devolvió sólo el título).
  - Portales de datos abiertos concretos, jurisprudencia argentina y las normas
    argentinas citadas por número que no se leyeron en línea.
  - Wikimedia Foundation Terms of Use (la página no se pudo convertir de forma segura);
    los requisitos de atribución sí se verificaron en `Wikipedia:Reusing_Wikipedia_content`.
- Lo que viene de **mi conocimiento general** está marcado como «(no verificado en
  esta sesión)» y no debe citarse como fuente primaria.

---

## 1. Qué es protegible y qué no

### 1.1 Nombres y datos fácticos sueltos

Idea general (no es derecho específico de ningún país, pero es la línea que siguen
EE. UU., la UE y Argentina en distintos grados):

- **Un hecho aislado no es obra**: que el Club Atlético Boca Juniors se fundó en 1905,
  que un jugador mide 1,80 m o que un plantel tiene 25 jugadores no está protegido por
  derecho de autor. En EE. UU. es el principio de *Feist v. Rural* (1991); en la UE
  ningún nombre o dato aislado es «obra».
- **Los nombres en sí** no son obras. Pero un nombre de club, de liga o de competencia
  **puede ser marca registrada**, y un nombre de persona puede estar protegido por
  **derecho de la personalidad** (nombre e imagen) además de la marca.
- **Una lista o base de datos** sí puede estar protegida como compilación (ver 1.5),
  aunque los datos individuales no lo estén.

Consecuencia práctica: usar «River Plate» como texto para identificar a un equipo es
mucho más seguro que usar el escudo, el kit o la foto de un jugador. No es riesgo cero,
pero es el riesgo más bajo.

### 1.2 Marcas registradas

- Nombres, escudos, colores y siglas de clubes suelen estar registrados como marcas
  (en Argentina, bajo la Ley 22.362 de marcas; no verificada en línea en esta sesión).
- Lo mismo vale para **nombres de competencias** («Premier League», «LaLiga»,
  «Champions League», «Bundesliga»): son marcas y su uso comercial puede infringirlas.
- El uso **nominativo** (identificar al equipo real, sin sugerir patrocinio) es distinto
  del uso **como marca propia** (título del juego, merchandising, logo del juego con el
  escudo del club). El segundo es el que típicamente genera conflicto.
- En un juego, lo que más expone es el conjunto «nombre + escudo + kit + plantel real»:
  es lo que las licencias oficiales de EA/FIFA, Konami/eFootball o Football Manager
  pagan. No hace falta que el uso sea comercial para que haya reclamo; sí influye en la
  defensa y en la pena.

### 1.3 Escudos, kits y fotos

- **Escudo**: es una obra gráfica (dibujo) protegida por derecho de autor, además de
  marca. Wikipedia normalmente no lo aloja en Wikimedia Commons justamente porque no es
  libre; lo usa bajo uso legítimo (fair use) en el artículo del club, lo cual no permite
  reutilizarlo en tu juego.
- **Kit/camiseta**: el diseño puede estar protegido como obra o dibujo industrial, y la
  camiseta lleva marcas de indumentaria y de patrocinadores.
- **Fotos**: protegidas por derecho de autor; además, la persona retratada tiene
  derechos de imagen (ver 1.4).

Recomendación dura: **no empaquetar escudos, kits ni fotos de terceros**. Generar
escudos y camisetas procedurales o con assets propios es lo más seguro y además encaja
con el renderer actual del juego.

### 1.4 Derecho de imagen y datos personales

- **Ley 11.723 (Argentina), art. 31** (verificada en InfoLeg): el retrato fotográfico no
  puede ponerse en el comercio sin consentimiento de la persona; muerta, de cónyuge,
  hijos o padres. Es libre cuando se relaciona con fines científicos, didácticos y
  culturales en general, o con hechos de interés público o desarrollados en público.
  Esto habilita usos informativos, no necesariamente un juego comercial.
- El Código Civil y Comercial argentino protege la **imagen** como derecho personalísimo
  (arts. 52 y siguientes; no verificado en línea en esta sesión).
- **Datos personales**: nombre, fecha de nacimiento, nacionalidad y foto de una persona
  son datos personales. En Argentina, la Ley 25.326 los protege (no verificada en línea).
  Un juego offline que sólo muestra datos deportivos públicos tiene riesgo bajo; sube
  si se publican fotos, datos de contacto o se perfila a las personas.
- En la UE, el RGPD aplica si el juego o el sitio del demo recolecta datos de usuarios,
  no por el nombre de un jugador en sí.

Regla práctica: nombres y datos deportivos fácticos (posición, dorsal, edad, club) son
bajo riesgo; fotos, retratos y biografías extensas son alto riesgo sin licencia.

### 1.5 Bases de datos: derecho de autor vs. derecho sui generis (UE)

Hay **dos capas** distintas:

1. **Derecho de autor sobre la compilación** (la «selección u ordenación» de los datos).
   Es lo que protege una base si su estructura es original. No protege los datos
   individuales. En Argentina no hay una ley específica de bases de datos; la protección
   vendría, si aplica, por la Ley 11.723 como obra de compilación (interpretación; no
   verificado).
2. **Derecho sui generis del fabricante de la base de datos (UE)**: la Directiva
   96/9/CE (verificada en EUR-Lex, texto completo no leído) crea un derecho separado
   para quien hizo una inversión sustancial en **obtener, verificar o presentar** el
   contenido (art. 7), con un plazo de 15 años (art. 10; de memoria, no verificado).
   Permite prohibir la extracción o reutilización de «parte sustancial» del contenido,
   **aunque los datos sean hechos no protegidos**.

Puntos clave de la jurisprudencia de la UE (resumen secundario verificado):

- **British Horseracing Board (C-203/02, 2004)**: la inversión en **crear** los datos no
  cuenta; sólo la inversión en obtener/verificar/presentar datos existentes.
- **CV-Online Latvia (C-762/19, 2021)**: para que haya infracción, la extracción
  sustancial debe causar un **perjuicio significativo** a la inversión del fabricante.

**Por qué esto afecta a Transfermarkt**: Transfermarkt recopila, verifica y presenta
planteles, valores de mercado y estadísticas de miles de jugadores; es exactamente el
tipo de base que invoca este derecho, y sus Términos de uso reservan expresamente los
derechos sobre «databases» (ver 2.6). Aunque los nombres y edades sean hechos, copiar
«una parte sustancial» de su base puede infringir en la UE. En Argentina, el derecho sui
generis no existe como tal según mi conocimiento (no verificado), pero el contrato
(Términos de uso) y el derecho de autor sobre la estructura podrían invocarse.

### 1.6 La base de PES 2017

La base de PES 2017 que se usa para el importador es una **compilación propietaria de
Konami** (código y datos del juego), y el juego está bajo su EULA. Extraer los datos y
redistribuirlos casi con certeza viola el contrato de licencia (y posiblemente derechos
de autor). Es la fuente de mayor riesgo del proyecto actual: no es una fuente legal de
datos reales, aunque localmente sirva para jugar. Nunca debe publicarse en el repo.

### 1.7 Resumen de protección

| Elemento | ¿Protegible? | Riesgo de empaquetar |
|---|---|---|
| Nombre de club/jugador como texto | No por derecho de autor; sí puede ser marca o derecho de personalidad | Bajo/medio |
| Dato fáctico (edad, posición, dorsal) | No | Bajo |
| Escudo, kit, foto | Sí (autor + marca + imagen) | Alto |
| Compilación de planteles | Sí (autor en la compilación; sui generis en UE) | Medio/alto |
| Base PES 2017 | Sí (autor + contrato) | Muy alto |
| Base Transfermarkt | Sí (sui generis en UE + contrato) | Alto en la UE |

---

## 2. Fuentes concretas: licencia o ToS

### 2.1 Wikidata (Wikimedia) — CC0

- **Verificado** en <https://www.wikidata.org/wiki/Wikidata:Licensing>: todos los datos
  estructurados (espacios principales, Property, Lexeme, EntitySchema) están en
  **CC0 (dominio público)**. El texto de otros espacios está en CC BY-SA 4.0.
- Qué sirve: nombres de clubes y competiciones, país, fundación, sede, IDs, relaciones.
  No incluye planteles actuales completos de forma fiable, pero sí entidades estables.
- Se puede empaquetar en el repo. Buena práctica: igual citar la fuente y la fecha de la
  consulta, y guardar el QID.
- **Cuidado con las imágenes**: los escudos/fotos enlazados desde Wikidata viven en
  Wikimedia Commons con licencias propias, muchas veces no libres. Wikidata es CC0; los
  archivos multimedia, no necesariamente.

### 2.2 Wikipedia — CC BY-SA 4.0 (+ GFDL)

- **Verificado** en <https://en.wikipedia.org/wiki/Wikipedia:Reusing_Wikipedia_content>:
  el texto está bajo **CC BY-SA 4.0** y también GFDL; cada archivo multimedia tiene su
  propia licencia.
- Si se reutiliza texto: hay que **atribuir** (enlace a la página o a una copia estable,
  o lista de autores), **indicar cambios** y **licenciar las modificaciones bajo
  CC BY-SA 4.0**; cada copia debe incluir aviso de licencia con URL de la licencia.
- Esto es **incompatible con licenciar todo el repo como MIT/Apache-2.0** sin separar
  licencias: la prosa derivada de Wikipedia queda share-alike.
- Para el juego conviene usar Wikipedia para **verificar hechos**, no para copiar texto
  ni tablas. Los hechos no son protegidos; la redacción sí.

### 2.3 OpenFootball

- **Verificado** (README de `openfootball/england`,
  <https://raw.githubusercontent.com/openfootball/england/master/README.md>): «The
  football.db schema, data and scripts are dedicated to the public domain. Use as you
  please with no restrictions whatsoever.» La organización se describe como «Open
  Public Domain Football Datasets».
- Contenido: fixtures, resultados y algunas plantillas históricas/actuales en formato
  texto (`Football.TXT`), por país y temporada.
- **Verificar repo por repo**: la declaración de dominio público que leí es la de un
  repo concreto; otro repo de la organización podría tener otra licencia. Abrir su
  README antes de empaquetar.
- Muy buena fuente por defecto para calendarios y resultados históricos.

### 2.4 football-data.org

- **Verificado** en <https://www.football-data.org/pricing> y
  <https://www.football-data.org/about> (Términos y Condiciones, versión 1 de junio de
  2018):
  - Plan gratuito: 12 competiciones, 10 llamadas/minuto, fixtures y tablas; planes
    pagos amplían datos y cuota.
  - **Art. 2.3**: la API key aplica a **una sola aplicación**; no se puede usar para
    otra aplicación.
  - **Art. 7.1**: hay que mostrar la atribución «Football data provided by the
    Football-Data.org API».
  - **Art. 9.1**: tras cancelar la suscripción no se puede seguir referenciando los
    datos en el propio sitio o servicio.
  - **Art. 9.2**: los gráficos, incluidas crestas y fotos, son de sus dueños; hay que
    obtener consentimiento aparte.
  - Ley aplicable: Países Bajos (art. 10.1).
- Lo importante: **no hay una concesión explícita de redistribución**. Los T&C regulan
  tu uso dentro de tu aplicación, no la publicación del dataset. No empaquetar sus
  datos en un repo público; si se quiere hacer, hay que pedir autorización por escrito.
- Uso razonable: proceso local del desarrollador que consulta la API y **no** publica
  el resultado; el juego puede consumir la API en runtime con la key del usuario.

### 2.5 API-Football (API-Sports)

- **No verificado**: <https://www.api-football.com/> y su documentación respondieron
  `403` (protección Cloudflare) a web_fetch.
- Según mi conocimiento (no verificado en esta sesión): es una API comercial por
  suscripción con cuotas de llamadas; sus términos suelen limitar el uso a la propia
  aplicación y no autorizan redistribuir el dataset. No asumir que se puede
  empaquetar.
- Tratarla como football-data.org: consumir en runtime, no publicar los datos, leer los
  términos antes de usarla en un demo público.

### 2.6 Transfermarkt

- **Verificado** en <https://www.transfermarkt.com/intern/anb> (Terms of Use):
  - **§3.2**: todos los derechos sobre programas, servicios, bases de datos y material
    residen exclusivamente en Transfermarkt; reproducirlos para cualquier propósito es
    ilegal.
  - **§11.1**: prohibido acceder o copiar el contenido con bots, spiders, screen
    scraping u otros procesos automatizados; prohibido usar el contenido para entrenar
    IA; la minería de textos y datos (§44b UrhG) queda expresamente reservada.
  - Ley aplicable: Alemania (§10.1).
- Además del contrato, en la UE juega el derecho sui generis de bases de datos (1.5).
- **Por qué su ToS impide redistribuir**: no hay licencia de uso de los datos; los
  derechos se reservan íntegramente y el scraping está prohibido. Publicar sus CSV, o
  un mundo derivado de ellos, en un repo público es redistribución de contenido ajeno
  sin autorización, con el agravante de haberlo obtenido por un medio que el propio ToS
  prohíbe.
- Situación actual del proyecto: `crates/rb-data/src/modern.rs` importa CSV de
  Transfermarkt del workspace, y `squads/*.json` tiene `"source": "mixed"`. Mientras
  queden locales y `saves/` esté en `.gitignore`, el riesgo es bajo; **nunca** publicar
  esos CSV, los JSON de `squads/` ni `saves/world.json`.

### 2.7 Datos abiertos oficiales

- Portales como datos.gob.ar, data.gov.uk, data.europa.eu o los portales de ligas
  publican fixtures, resultados y a veces datos estadísticos con licencias abiertas
  (frecuentemente CC BY 4.0 o equivalentes). **No verifiqué ninguno en esta sesión**;
  cada dataset trae su propio metadato de licencia y hay que leerlo.
- Ventaja: procedencia y licencia claras. Desventaja: los planteles actuales de clubes
  profesionales rara vez son datos abiertos oficiales.
- Regla: si el dataset no declara licencia explícita, no se usa.

### 2.8 Kaggle

- **No verificado**: <https://www.kaggle.com/terms> devolvió sólo el título (aplicación
  JavaScript).
- Según mi conocimiento (no verificado): cada dataset declara su propia licencia en la
  página del dataset, y Kaggle permite filtrar por licencia. Hay datasets CC0, CC BY,
  «Other» y muchos derivados de scraping.
- Recomendación: usar sólo datasets con licencia explícita y procedencia documentada;
  descartar los que se anuncian como scrapeados de Transfermarkt/FIFA, porque el
  problema del upstream se hereda aunque el dataset diga «CC0».

### 2.9 Otras fuentes a mencionar

- **Wikimedia Commons**: no es fuente de escudos de clubes (la mayoría no está libre);
  sí puede ser fuente de fotos de estadios con licencia CC, siempre citando autor y
  licencia.
- **Soccerway / SoyFútbol / sitios de prensa**: scraping normalmente prohibido por sus
  ToS; no se investigaron en esta sesión.
- **FIFA/EA/Konami/eFootball**: no hay datasets licenciados utilizables; los
  videojuegos de fútbol pagan licencias.

### 2.10 Tabla comparativa

| Fuente | Licencia/ToS | ¿Empaquetar en repo público? | Verificación |
|---|---|---|---|
| Wikidata (datos) | CC0 | Sí | Verificado |
| Wikipedia (texto) | CC BY-SA 4.0 + GFDL | Sólo con atribución y share-alike; mejor no | Verificado |
| OpenFootball | Dominio público (repo a repo) | Sí, si el repo lo declara | Verificado un repo |
| football-data.org | T&C sin cesión de redistribución; atribución | No | Verificado |
| API-Football | Comercial por suscripción | No asumir; leer ToS | No verificado (403) |
| Transfermarkt | ToS reserva todos los derechos; prohíbe scraping | No | Verificado |
| Datos abiertos oficiales | Licencia por dataset (a menudo CC BY) | Sí, si la licencia lo permite | No verificado |
| Kaggle | Licencia por dataset | Sólo si licencia explícita y procedencia limpia | No verificado |
| PES 2017 | Konami EULA | No | Por contrato |

---

## 3. Riesgos para Argentina y para un concurso con demo y repo públicos

### 3.1 Argentina

- La Argentina adhiere al Convenio de Berna y aplica la **Ley 11.723** (verificada en
  InfoLeg). Las obras extranjeras están protegidas igual que las nacionales (art. 13 de
  la ley, leído en línea): no se puede asumir «es una base europea, acá no aplica».
- **Marcas**: Ley 22.362 (no verificada en línea). Un club argentino o una liga pueden
  reclamar por el uso no autorizado de su escudo o su nombre como marca.
- **Imagen**: art. 31 de la Ley 11.723 (verificado) y protección civil de la imagen.
- **Datos personales**: Ley 25.326 (no verificada en línea).
- **Bases de datos**: no hay derecho sui generis equivalente al europeo según mi
  conocimiento (no verificado). Pero:
  - si el juego se vende o se distribuye en la UE, aplica el derecho europeo;
  - los contratos (ToS de la fuente) pueden invocarse aunque el derecho sui generis no
    exista localmente;
  - el derecho de autor sobre la compilación original sí puede existir.
- La Argentina no tiene una doctrina general de «fair use» como EE. UU.; hay excepciones
  específicas (cita art. 10, retrato art. 31). No conviene apoyarse en «fair use».

### 3.2 Concurso con demo pública y repo público

- **Repo público = distribución**. Publicar el dataset es el acto más expuesto; el demo
  solo añade el uso.
- **GitHub está en EE. UU.**: un titular puede enviar un **takedown DMCA** contra el
  repo aunque el desarrollador esté en Argentina. Un repo eliminado justo antes de la
  entrega es un riesgo práctico concreto.
- **Bases del concurso**: leerlas. Suelen exigir repo abierto con una licencia
  específica (MIT/Apache), declarar dependencias y librerías de terceros, y a veces
  prohíben contenido de terceros sin licencia. Meter datos CC BY-SA en un repo
  MIT/Apache puede incumplir las propias bases aunque el resto del código esté limpio.
- **Demo pública**: muestra el juego con equipo real, escudo y plantel. El riesgo de
  marca/imagen aumenta si el demo se graba y queda publicado.
- **Licencia del repo hoy**: `Cargo.toml` declara `MIT OR Apache-2.0` y no hay archivo
  `LICENSE` en la raíz (verificado). Si se agregan datos con otra licencia, hace falta
  declararlo por separado (carpeta con su propio `LICENSE`/`NOTICE`), no mezclarlo en el
  código.

### 3.3 Riesgos concretos detectados en este repo

1. `../README.md` documenta `import_pes_db` con «501 equipos, 12.139 jugadores y 16 ligas
   reales» a partir de la base de PES 2017, e `import_modern` «desde los CSV de
   Transfermarkt». El código no distribuye los datos, pero el README deja por escrito
   que el proyecto usa fuentes propietarias. Conviene reformularlo como importadores
   opcionales de datos provistos por el usuario y aclarar que los datos no se incluyen
   (cambio de README, fuera del alcance de esta tarea).
2. `.gitignore` ya excluye `/saves/`, `/snapshots/`, `/capturas/` y los BMP
   (verificado): es la política correcta y debe mantenerse. No agregar
   `saves/world.json` ni `squads/` al repo.
3. `squads/*.json` (en el workspace padre) tienen `"source": "mixed"`; no publicarlos
   sin revisar de dónde salió cada dato.
4. El workspace padre contiene la ISO del juego y la base decodificada. No deben
   copiarse a `rustball/` ni mencionarse como fuente en el repo público.

---

## 4. Recomendación práctica

### 4.1 Por defecto en el juego (seguro)

- **Contenido propio**: equipos, ligas, planteles y atributos ficticios o generados de
  forma determinista, como ya hace `rb-data`. Es lo que puede licenciarse como
  MIT/Apache sin mezcla.
- **Datos CC0/dominio público** si se quiere realismo:
  - nombres de clubes y competencias desde Wikidata (CC0), guardando QID y fecha;
  - calendarios y resultados históricos desde OpenFootball, si el repo declara
    dominio público.
- **Escudos y kits procedurales** (o assets propios con licencia clara). No usar
  escudos reales.
- **Sin fotos de jugadores**. Si se usan retratos, sólo con licencia explícita y
  consentimiento.

### 4.2 Importadores opcionales (no empaquetar los datos)

- Mantener los importadores existentes como **herramientas que leen archivos que aporta
  el usuario**, con el dato fuera del repo y fuera del ejecutable.
- No incluir en el repo: CSV de Transfermarkt, `squads/`, `saves/`, la base de PES ni
  datos de API-Football/football-data.org.
- No incluir instrucciones de scraping en la documentación pública.
- Documentar en el README del importador: «el usuario es responsable de la licencia de
  los datos que importa; este proyecto no distribuye datos de terceros».
- Para el demo del concurso: usar el mundo ficticio por defecto. Si se quiere mostrar un
  equipo real, limitarse a **nombre y datos fácticos**, sin escudo, kit ni foto.

### 4.3 Cómo atribuir CC BY-SA (si se usa)

Requisitos (verificados en Wikipedia:Reusing_Wikipedia_content) aplicados a este repo:

1. Archivo `NOTICE` (o un archivo de atribuciones dentro de `docs/`) con: obra original, URL de la página,
   autores (o enlace al historial), licencia (CC BY-SA 4.0) y URL de la licencia.
2. Indicar si hubo modificaciones («adaptado de…», «datos normalizados y traducidos»).
3. Las adaptaciones del material CC BY-SA deben quedar licenciadas bajo CC BY-SA 4.0.
   Por eso los datos derivados van en una carpeta separada con su propio `LICENSE`, no
   mezclados con el código MIT/Apache.
4. Ejemplo de aviso:
   > «Este archivo contiene datos derivados de “Club Atlético X”, Wikipedia (enlace),
   > bajo CC BY-SA 4.0. Modificaciones: normalización de nombres y traducción. Los
   > datos derivados se distribuyen bajo CC BY-SA 4.0.»
5. Para CC0 (Wikidata) no es obligatorio atribuir, pero es buena práctica citar fuente
   y fecha.

### 4.4 Empaquetar vs. importador

| Dato | Empaquetar por defecto | Importador opcional |
|---|---|---|
| Equipos/ligas ficticios | Sí (propio) | — |
| Nombres de clubes reales | Sí, desde Wikidata (CC0), sin escudo | — |
| Fixtures/resultados | Sí, si OpenFootball es dominio público | — |
| Escudos/kits/fotos | No | Sólo assets con licencia del usuario |
| Planteles actuales | No | Sí (archivo del usuario) |
| Transfermarkt | No | Sí (local, nunca publicado) |
| PES 2017 | No | Sí (local, nunca publicado) |
| football-data.org / API-Football | No | API en runtime con key del usuario |
| Kaggle | Sólo con licencia explícita y procedencia limpia | Sí, por dataset |

### 4.5 Checklist antes de entregar al concurso

- [ ] `saves/`, `squads/`, CSV y bases propietarias fuera del repo y del commit.
- [ ] README sin datos de terceros y sin instrucciones de scraping.
- [ ] `LICENSE` en la raíz (hoy sólo está declarado en `Cargo.toml`).
- [ ] Si hay datos CC BY-SA: carpeta separada, `NOTICE`, licencia propia y mención en el
      README.
- [ ] Escudos, kits y fotos reales: ninguno (o con licencia documentada).
- [ ] Leer las bases del concurso: licencia exigida, contenido de terceros permitido.
- [ ] Demo grabado con contenido propio o sólo nombres/datos fácticos.
- [ ] Guardar evidencia de las fuentes y licencias consultadas (este documento).

### 4.6 Antes de un lanzamiento comercial

Consultar a un abogado de propiedad intelectual (Argentina, y UE/EE. UU. si
corresponde) sobre al menos: uso de marcas de clubes y ligas, derecho de imagen de
jugadores, licencia de datos importados y la mezcla CC BY-SA con MIT/Apache. Los
contratos de licencia de clubes y jugadores son la razón por la que los juegos de
fútbol comerciales pagan.

---

## 5. Anexo: verificación en esta sesión (2026-12-11)

| URL consultada | Resultado | Qué se verificó |
|---|---|---|
| <https://www.wikidata.org/wiki/Wikidata:Licensing> | 200 | Datos estructurados CC0; texto de otros espacios CC BY-SA 4.0 |
| <https://en.wikipedia.org/wiki/Wikipedia:Reusing_Wikipedia_content> | 200 | Texto CC BY-SA + GFDL; atribución, indicar cambios, share-alike |
| <https://raw.githubusercontent.com/openfootball/england/master/README.md> | 200 | «schema, data and scripts are dedicated to the public domain» |
| <https://www.football-data.org/pricing> | 200 | Planes, cuotas y competiciones |
| <https://www.football-data.org/about> | 200 | T&C: atribución (7.1), key por aplicación (2.3), uso tras cancelar (9.1), gráficos (9.2), ley NL |
| <https://www.transfermarkt.com/intern/anb> | 200 | ToS: derechos sobre bases de datos (3.2), prohibición de scraping/IA (11.1), ley DE |
| <https://servicios.infoleg.gob.ar/infolegInternet/anexos/40000-44999/42755/norma.htm> | 200 | Ley 11.723: art. 1 (materia protegida), art. 31 (retrato), arts. 71-72 (penas) |
| <https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:31996L0009> | 200 (sólo título) | Existencia de la Directiva 96/9/CE; texto completo no legible |
| <https://en.wikipedia.org/wiki/Database_Directive> | 200 | Resumen secundario: art. 1(2), art. 3, sui generis, casos C-203/02 y C-762/19 |
| <https://www.api-football.com/> | 403 | No verificable (Cloudflare) |
| <https://www.api-football.com/documentation-v3> | 403 | No verificable (Cloudflare) |
| <https://www.kaggle.com/terms> | 200 (sólo título) | No verificable (JavaScript) |
| <https://foundation.wikimedia.org/wiki/Policy:Terms_of_Use> | 200 (no convertido) | No legible; se usó la página de reutilización |
| <https://www.football-data.org/faq> | 404 | No existe la URL |

Búsqueda web: no disponible en esta sesión (`HTTP 402: Insufficient Balance`).
