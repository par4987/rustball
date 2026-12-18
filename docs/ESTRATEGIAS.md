# Estrategias y tácticas en Rustball

Investigación comparada de los sistemas tácticos de PES, FIFA y Football
Manager, con lo que se pudo verificar en la instalación de PES 2017 del
entorno, y diseño propuesto para el sistema de estrategia de Rustball.

- Fecha de la investigación: 2026-12-14.
- Alcance: documentación e investigación; **no se modificó código**.
- Autor: subagente de investigación (`strategy-research`, task-52), para el
  proyecto Rustball.
- Regla legal aplicada: **no se copiaron assets ni textos largos de Konami**.
  Se leyeron las tablas de localización y de datos para entender conceptos y
  estructura; los nombres cortos de opción se citan como evidencia y las
  descripciones se parafrasean.

---

## 0. Resumen ejecutivo: las 5 decisiones de diseño principales

1. **Modelo en capas (plantilla → alineación → plan táctico → instrucciones →
   ajustes en vivo).** El plan táctico no se edita sobre el equipo sino sobre
   un "juego de tácticas" que se elige antes del partido y se puede cambiar
   durante el mismo. PES guarda hasta 3 conjuntos por plantilla y alterna
   automáticamente entre el ofensivo y el defensivo [V]; Rustball debe poder
   guardar varios y alternarlos sin perder la alineación.
2. **Instrucciones canónicas de equipo en 0..100, con enums para lo discreto.**
   Mantener `TeamInstructions` como contrato serializable (hoy tiene 8 campos
   efectivos, y el árbol de trabajo suma `attack_support` y `fluidity` [V]),
   completar la lista con conceptos de PES/FIFA/FM que el motor ya sabe
   consumir, y no duplicar estado en `rb_data::Tactics`.
3. **Instrucciones por jugador como una capa aparte (`TeamOrders`).** Rol/
   deber por jugador (quedarse, subir siempre, marcar a un rival), asignación
   de marcaje y roles de balón parado (córner y tiro libre). Es lo que
   distingue a FM (roles + duties) y a PES (marcaje estrecho, delantero
   liberado, "jugadores para rematar") y ya existe en HEAD (`TeamOrders`,
   `PlayerDuty`, test `player_orders_apply_from_match_config`).
4. **Balón parado como sub-modo propio, con selector sobre la cancha.** PES
   elige ejecutantes (tiro libre lejano/cercano, secundario, córner izquierdo/
   derecho, penales) y hasta 3 jugadores que suben al área en jugadas a balón
   parado [V]. Rustball ya arma el córner por prioridad de puesto [V] y el
   usuario puede asignar los roles desde el playbook; el motor conserva esos
   roles manuales (test `manual_set_piece_roles_are_kept_by_the_engine`).
5. **UI en dos niveles: pantalla de estrategia completa + panel rápido en
   pausa, con presets editables.** La pantalla completa edita todo (cancha,
   instrucciones, jugadores, balón parado, marcaje, presets); la pausa muestra
   5–8 controles. Cada cambio debe ser medible con los tests y el reporte de
   métricas (`crates/rb-sim/examples/tactics_report.rs` [V]).

---

## 1. Método, fuentes y niveles de confianza

Cada afirmación del documento lleva una marca:

| Marca | Significado |
|---|---|
| **[V]** | Verificado en este entorno: archivos de PES 2017, código de Rustball o docs del propio proyecto. |
| **[V-Web]** | Verificado en línea en esta sesión con `web_fetch` (se cita la URL). |
| **[I]** | Inferencia razonada a partir de evidencia [V]; puede ser falsa. |
| **[NV]** | No verificado en esta sesión: conocimiento general del autor sobre FIFA/FM o sobre mecánicas no inspeccionadas. No debe citarse como fuente primaria. |

El buscador web falló en esta sesión (`HTTP 402: Insufficient Balance`), así
que no hubo búsqueda; lo verificable en línea se obtuvo con `web_fetch` sobre
URLs conocidas (Wikipedia). Lo que no se pudo abrir queda marcado [NV].

Fuentes locales principales:

- `E:\Projects\PES\PES 2017\strings\spa_all.str.dec` (tabla de localización
  española, UTF-8 terminado en NUL).
- `E:\Projects\PES\PES 2017\real_db_dec\Tactics.bin.dec` y
  `TacticsFormation.bin.dec` (tablas pesdb decodificadas) más las variantes
  DLC `Tactics4.bin.dec` / `TacticsFormation4.bin.dec`.
- `E:\Projects\PES\PES 2017\PES2017-ANALISIS-COMPLETO.md` y
  `PES_DATABASE_FINDINGS.md` (trabajo previo del entorno sobre las tablas).
- Código de Rustball: `crates/rb-sim/src/tactics.rs`,
  `crates/rb-sim/src/engine.rs`, `crates/rb-app/src/window_ui.rs`,
  `crates/rb-data/src/model.rs`.

---

## 2. Conceptos comunes a PES, FIFA y Football Manager

Los tres juegos resuelven el mismo problema con distinto vocabulario: *quién
hace qué, dónde y cuándo*. La siguiente tabla es una síntesis; las filas de
Los nombres de PES citados están verificados en la tabla de localización; las
columnas de FIFA y FM son [NV] (conocimiento propio), y la columna de Rustball
sale del código actual.

| Concepto | PES 2017 | FIFA (aprox.) | Football Manager | Rustball hoy |
|---|---|---|---|---|
| Mentalidad / actitud | Nivel de ataque/defensa (5 niveles) | Mentalidad de equipo (presets) + sliders | Mentalidad (de muy defensiva a muy ofensiva) | `attacking` (0..100) en `Tactics` |
| Altura del bloque | Línea defensiva | Profundidad/línea (slider de defensa) | Defensive Line + Line of Engagement | `defensive_line` |
| Cuándo y cuánto presionar | Presión en la frontal (estilos de defensa) | Presión (slider) | Trigger Press + líneas | `pressing` |
| Agresividad | Estilo de defensa "Agresivo" + primer defensa (acometer/contener) | Agresión (slider) | Tackle harder / Get stuck in | `tackle_aggression` |
| Amplitud | Ensanchar el campo / dibujo de la formación | Ancho de equipo (ataque y defensa) | Width (con y sin balón) | `width` |
| Ritmo | Implícito en estilos de ataque y proyección ofensiva | Velocidad de construcción | Tempo | `tempo` |
| Directo vs posesión | Estilos de ataque: pase corto / pase largo | Pases / posición de creación | Passing Directness | `style` (3 valores) |
| Zona de ataque | Por bandas / centro | Posición de creación | Focus Play Overlap / middle | — (no existe) |
| Marcaje | Zonal / al hombre / estrecho | Instrucciones + work rates | Marking + marcas individuales | `marking` |
| Permuta / fluidez | Mantener formación vs cambio de posiciones; formación fluida | Posición libre u organizada | Roam from position / interchange | `fluidity` |
| Jugadores al ataque | "Jugad. en ataque" (número) | Instrucciones + jugadores dentro del área | Attacking mentality + support duties | `attack_support` |
| Jugadores al área en balón parado | "Jugadores para rematar" (máx. 3) | Rutinas de córner | Set-piece routines | roles manuales del playbook |
| Instrucción individual | Marcaje estrecho, delantero liberado, estilos COM | Player instructions + work rates | Role + duty + PI | `PlayerDuty` |

Lectura de diseño [I]: los tres juegos coinciden en separar **instrucciones de
equipo** (el "plan") de **instrucciones individuales** (el "rol"), y en ofrecer
**presets** que son combinaciones coherentes de ambas. Rustball ya tiene el
plan de equipo y está empezando la capa individual; el hueco grande es la
gestión de balón parado y la persistencia.

---

## 3. PES 2017: el Game Plan

Todo lo de esta sección es **[V]** salvo donde se indique. La evidencia son
cadenas de `strings/spa_all.str.dec` (se cita el offset en bytes del comienzo
de cada cadena) y las tablas pesdb decodificadas.

### 3.1 Estructura de la pantalla "Estrategia"

PES organiza la estrategia en grupos de pantallas; las cadenas de la sección
Estrategia (a partir del offset ~76.5k) describen estos submenús:

| Submenú | Qué contiene |
|---|---|
| Alineación | Once, suplentes, capitán, marcaje al hombre por jugador. |
| Tácticas Favoritas | Conjunto de formación + instrucciones + marcaje, guardable. |
| Opciones jugada a balón parado | Lanzadores y jugadores que se incorporan al remate. |
| Opciones asistidas | Atajos para elegir tácticas y once inicial. |
| Opciones automáticas | Qué se aplica solo durante el partido. |
| Opciones tácticas | Activar/desactivar formación fluida y cambio de Tácticas Favoritas. |
| Gestión de datos | Guardar/cargar los datos de estrategia. |

### 3.2 Tácticas Favoritas: tres conjuntos por plantilla

- Cada espacio de datos personales puede guardar **tres conjuntos** de
  estrategia (lo dice la ayuda de "Gestión de datos").
- La pantalla permite fijar una táctica **principal (Ofensiva)** y **dos
  secundarias: Defensiva / Personalizada** (`PES_MENU_RESEARCH.md` §6 [V] y
  la cadena "Tácticas Favoritas(Ofensivo/Defensivo)").
- Con "Cambio de Tácticas Favoritas auto." el equipo alterna entre la
  principal (Ofensiva) y la Defensiva según la situación del partido.
- El editor de estrategia también ofrece "Cambio de Nivel de ataque/defensa
  auto.", "Fuera de juego automático" y "Sustituciones automáticas".

**Aplicación a Rustball [I]:** modelar `TacticSet` (nombre, formación,
instrucciones, órdenes por jugador) y un `MatchPlan` con 3 sets más una regla
de alternancia automática (marcador/minuto). Hoy `MatchPlan` sólo tiene
`home`/`away`.

### 3.3 Formación y "formación fluida"

- PES permite definir **tres formaciones** por conjunto táctico: la de
  inicio del partido, la de "Con balón" y la de "Sin balón" (la etiqueta
  "Formación fluida" está en el offset 76.534 y su ayuda lo detalla; también
  `PES_MENU_RESEARCH.md` §6).
- Con la formación fluida desactivada, el equipo mantiene una sola formación.
- El editor permite arrastrar jugadores sobre la cancha; la zona amarilla
  indica los puestos en los que el jugador puede rendir mejor.
- Se ofrecen formaciones predeterminadas con descripción de su idea de juego
  (bloque en el offset ~92.425..94.659):
  4-2-3-1, 4-1-4-1, 4-3-2-1, 4-2-2-2, 4-3-1-2, 4-2-1-3, 4-1-2-3, 3-2-4-1,
  3-2-3-2, 3-3-2-2, 3-2-2-3, 5-2-2-1, 5-2-1-2 y 5-3-2.

**Rustball hoy [V]:** sólo hay una formación por equipo (`Formation` con
`slots`), sin contextos con/sin balón. `Formation::preset` soporta 4-3-3,
4-4-2, 4-2-3-1, 3-5-2, 5-3-2 y 4-1-4-1
(`crates/rb-data/src/model.rs`).

### 3.4 Instrucciones del equipo **con balón**

Opciones verificadas en las cadenas (offsets ~115.348..116.460):

| Grupo | Opciones | Idea de juego |
|---|---|---|
| Estilos de ataque | Contraataque | Salir rápido hacia arriba para llegar a posiciones de peligro. |
| | Posesión | Ante la falta de espacios, conservar con apoyos constantes. |
| | Pase largo | Juego directo con balones largos a la frontal; los delanteros se ofrecen tras un pase acertado. |
| | Pase corto | Romper al rival en todas las líneas con distancia entre jugadores para dar opciones de pase. |
| Zona de ataque | Por bandas | Más combinaciones por las bandas durante la creación. |
| | Centro | Más combinaciones en zonas centrales. |
| Mantener formación | Mantener formación | Se respeta el esquema general del equipo. |
| | Cambio de posiciones | Jugar con ritmo intercambiando posiciones constantemente. |
| Jugadores en ataque | Nivel numérico | Cambia cuántos jugadores se incorporan al ataque. |

### 3.5 Instrucciones del equipo **sin balón**

Cadenas en el offset ~116.878 (estilos de defensa) y descripciones de ayuda en
torno a ~101.1k..101.8k:

| Grupo | Opciones | Idea de juego |
|---|---|---|
| Estilos de defensa | Presión en la frontal | Tras perder el balón, presionar muy arriba para recuperarlo en campo rival. |
| | Defensa total | Bajar a la propia mitad y formar barrera. |
| | (variante de red defensiva) | Cortar opciones de pase adelantado y empujar al rival al medio campo donde hay superioridad numérica. |
| | (variante de empuje a bandas) | Empujar al rival hacia las bandas y neutralizar sus pases adelantados con superioridad. |
| Primer defensa | Acometer | El primer defensa se adelanta a presionar. |
| | Contener | El primer defensa mantiene distancia en vez de encimarse. |
| Jugadores en defensa | Nivel numérico | Cambia cuántos jugadores bajan a defender. |

### 3.6 Instrucciones avanzadas (sliders)

Bloque de ayuda en el offset ~91.399..92.000. Son ocho ajustes numéricos:

| Instrucción | Efecto declarado por el juego |
|---|---|
| Ofrecerse para el pase | Más valor = más énfasis en conservar el balón al posicionarse; menos = mantener el esquema. |
| Zona en la que ofrecerse | Más nivel = más tendencia a abrirse para recibir. |
| Cambio de posiciones | Más nivel = intercambios de posición más frecuentes. |
| Presión en la frontal | Más nivel = más presión en posiciones avanzadas. |
| Línea defensiva | Más nivel = línea más adelantada. |
| Cierre de filas defens. | Más nivel = esquema más compacto al defender. |
| Proyección ofensiva | Más nivel = los jugadores se aventuran más adelante al salir en ataque; menos = priorizan posesión. |
| Nivel de ataque/defensa | Más nivel = tendencia a avanzar posiciones; **afecta cuántos suben al ataque a balón parado**. |

El nivel de ataque/defensa tiene **5 niveles** (cadena explícita en el offset
82.464). La escala exacta del resto de los sliders no se pudo verificar en
los datos: **[NV]** cuántos niveles tiene cada uno.

### 3.7 Marcaje

- Marcaje zonal o **al hombre** (opción del equipo).
- **Marcaje estrecho** y **delantero liberado** como instrucciones por jugador:
  si el jugador designado abandona el campo, se cancelan (offset ~82.054).
- La pantalla de marcaje permite elegir a qué rival marcar: **máximo 3
  jugadores** sobre un mismo rival, y los marcajes activos se dibujan con una
  línea roja (texto de ayuda de esa pantalla; no se midió su offset).

### 3.8 Jugadas a balón parado

En "Opciones jugada a balón parado" (bloque de offsets ~94.942..95.411, con
las etiquetas de tiro libre lejano, córner izquierdo, penaltis y jugadores
para rematar; los tiros libres lejano/cercano también aparecen en
~124.180..124.200) se asignan:

- **Tiro libre lejano**, **tiro libre cercano** y **lanzador secundario**.
- **Córner izquierdo** y **córner derecho**.
- **Penales**.
- **Jugadores para rematar**: quiénes se incorporan al remate; **máximo 3
  jugadores**. Si se elige un cuarto, sale el primero seleccionado.

### 3.9 Estilos de juego del jugador (COM styles)

Lista de arquetipos individuales (etiquetas en el bloque ~96.021..97.806), que PES usa para
ajustar el comportamiento de cada jugador: cazagoles, señuelo, hombre de
área, proteger el balón, creador de juego, extremo prolífico, diez clásico,
jugador de huecos, de área a área, el destructor, el protector, creación,
atacante extra, lateral ofensivo, lateral defensivo, portero ofensivo y
portero defensivo.

Además existen "Estilos de juego" y "Estilos de juego COM (con el balón)"
que son modificadores de habilidad, y las "Habilidades de jugador" (marcaje,
delantero atrasado, capitán, espíritu de lucha, etc., bloque
~111.573..113.141).

### 3.10 Tablas de datos: qué se decodificó y qué no

Tamaños verificados en `PES2017-ANALISIS-COMPLETO.md` (Tabla de tamaños de
registro leída de `PES2017.exe`) y en `PES_DATABASE_FINDINGS.md`:

| Tabla | Archivo base | Tamaño | Registro | Filas |
|---|---|---|---|---|
| Tactics | `real_db_dec\Tactics.bin.dec` | 12.024 B | 12 B | 1.002 |
| TacticsFormation | `real_db_dec\TacticsFormation.bin.dec` | 396.792 B | 12 B | 33.066 |
| Tactics (DLC) | `real_db_dec\Tactics4.bin.dec` | 768 B | 12 B | 64 |
| TacticsFormation (DLC) | `real_db_dec\TacticsFormation4.bin.dec` | 25.344 B | 12 B | 2.112 |

Estructura observada [V] y su lectura [I]:

- **Tactics:** 1.002 registros con **501 ids de equipo distintos, cada uno
  exactamente 2 veces** [V]. Cada registro de 12 B se lee como
  `[u32 id de equipo][u32 referencia][u32 valor]`: la referencia es un
  contador creciente con huecos (1..30.339, no coincide con el número de
  registro) y el valor final es un byte 0..255. No se pudieron mapear a una
  instrucción conocida sin el código del juego.
- **TacticsFormation:** 33.066 registros = 66 por equipo (confirmado con el
  DLC: 2.112 = 32 equipos × 66). Cada registro es
  `[u32 jugador/puesto][u32 desconocido][u32 ranura]`.
  - `ranura` recorre `0..10`, `16..26` y `32..42`, dos veces. Eso da **dos
    bloques de 33 ranuras**, cada bloque con **3 grupos de 11**.
  - En el primer campo del primer slot vale 0 en los 501 equipos (portero) y
    en el resto aparecen valores 1..12, que coinciden con los 13 puestos de
    PES (GK, CB, LB, RB, DMF, CMF, LMF, RMF, AMF, LWF, RWF, SS, CF) — el mismo
    juego de puestos que `Position` de `rb-data` [V para la coincidencia de
    rango; I para el significado].
  - El conteo de defensores por grupo es realista: 4 defensores en 456 de los
    501 equipos, 3 en 34 y 5 en 11.
  - Dentro del primer bloque, sólo 9 de los 501 equipos tienen los tres
    grupos distintos entre sí; en el segundo bloque son 15. En 192 equipos
    cambian los dos bloques entre sí.
  - **Lectura [I]:** cada bloque sería un conjunto de Tácticas Favoritas y
    cada grupo una formación contextual (empezar / con balón / sin balón);
    la mayoría de los equipos no usa formación fluida (sólo 9 y 15 equipos
    tienen los grupos distintos en cada bloque). No es seguro: el segundo
    bloque también podría ser otra cosa (por ejemplo la táctica de la CPU en
    otro modo de juego).
  - El segundo campo de 32 bits se comporta como una referencia de runtime
    (su valor bajo decrece 2 por cada equipo) y **no** se interpretó como dato
    de diseño.

Límite importante: estos números describen **estructura**, no semántica. No se
pudo leer el código que consume las tablas, así que el significado exacto de
cada campo queda pendiente. Lo que sí es firme: PES separa por equipo
2 registros de táctica y 66 de formación, y la formación se organiza por
contextos de 11 jugadores.

---

## 4. FIFA (modelo aproximado) [NV]

> Esta sección es conocimiento general del autor sobre las entregas de la era
> PES 2017 / FIFA 17–23 y posteriores. **No se pudo verificar en esta
> sesión**: el buscador no funciona y no hay acceso local a FIFA. Los nombres
> exactos pueden variar entre ediciones.

**Estructura del plan táctico de FIFA:**

1. **Formación** (con la posibilidad de mover jugadores y definir puestos).
2. **Custom Tactics (sliders 1..100)**, agrupados en tres bloques:
   - *Build-Up Play*: velocidad de construcción, pases, posición
     (organizada / libre).
   - *Chance Creation*: pases, remate, centros, posición (organizada / libre).
   - *Defence*: presión, agresión, amplitud.
3. **Instrucciones por jugador** (dependen de la posición): quedarse atrás,
   unirse al ataque, desmarcarse al espacio, abrirse a la banda, cerrarse al
   centro, liberar posición, hombre objetivo, apoyar el ataque, intercepciones
   conservadoras/agresivas, marcaje, portero líbero, salir a los centros...
4. **Work rates** por jugador (ataque/defensa: alto, medio, bajo), que actúan
   como modificador permanente de la disposición.
5. **Balón parado**: rutinas de córner y tiro libre, cuántos jugadores
   entran al área y quién se queda, y ejecutantes.

Lectura de diseño [I]: FIFA se distingue por (a) sliders de equipo muy
granulares con dos ejes separados (construcción y creación), (b) instrucciones
por jugador combinadas con work rates, y (c) meter la "posición libre" como
un booleano por fase en lugar de una fluidez global.

---

## 5. Football Manager (modelo aproximado) [NV]

> Conocimiento general del autor sobre la serie FM. **No verificado en esta
> sesión.** Es el modelo más cercano a lo que Rustball necesita para la capa
> individual.

**Capas de FM:**

- **Mentality** (de muy defensiva a muy ofensiva): modifica la altura y el
  riesgo de todo el equipo.
- **Team instructions** en tres momentos:
  - *In Possession*: directness de pase, tempo, amplitud, jugar desde atrás,
    mantener posesión, trabajo al área, tiros desde lejos, cruces tempranos,
    overlap, etc.
  - *In Transition*: contrapresión o replegarse, contragolpe o mantener la
    forma, distribución del portero y velocidad de salida.
  - *Out of Possession*: línea defensiva, línea de presión (line of
    engagement), intensidad de la presión, marca de salida corta del rival,
    trampa de fuera de juego, defensa del área, etc.
- **Roles y duties por jugador**: cada jugador tiene un rol (por ejemplo
  *Deep Lying Playmaker*, *Ball Winning Midfielder*, *Inside Forward*,
  *Advanced Forward*) y un deber: **Defender (D), Support (S), Attack (A)** o
  automático. Rol y deber cambian su altura base, sus decisiones y su
  disposición en ataque/defensa.
- **Player instructions**: instrucciones finas (pasar más corto, driblar más,
  cerrar más, marcar más cerca, quedarse abierto, moverse a los canales, tirar
  más, arriesgar más...).
- **Opposition instructions** y **marcaje individual**: marcar a un rival
  concreto, con dureza o con cierre agresivo.
- **Set pieces**: roles por jugada (córner: primer palo, segundo palo, atacar
  al portero, ofrecer en corto, esperar fuera del área, quedarse atrás;
  además quién ejecuta cada lado).
- **Presets / estilos tácticos** que combinan todo lo anterior.

Lectura de diseño [I]: lo que FM aporta y PES/FIFA no tienen igual es
**deber (duty)** como contrato explícito por jugador. Es una buena base para
`PlayerDuty` en Rustball: por defecto / quedarse atrás / subir siempre /
marcar al hombre.

---

## 6. Rustball: estado actual del sistema táctico

Todo lo de esta sección es **[V]** sobre el árbol de trabajo al 2026-12-14
(HEAD = `be0b010`, con `crates/rb-sim/src/tactics.rs` modificado por otro
agente en curso).

> **Foto histórica.** Las subsecciones 6.1 a 6.6 describen el estado del
> 14/12/2026 y varias afirmaciones ya quedaron viejas. El estado vigente está
> resumido en [6.7](#67-actualización-18122026), al final de la sección.

### 6.1 Datos

`rb_data::Tactics` (`crates/rb-data/src/model.rs`):

| Campo | Tipo | Notas |
|---|---|---|
| `attacking` | u8 0..100 | Actitud defensiva/ofensiva. |
| `pressing` | u8 0..100 | Se mapea a `PressingLevel` (baja/media/alta). |
| `tempo` | u8 0..100 | Ritmo ofensivo. |
| `width` | u8 0..100 | Amplitud. |
| `defensive_line` | u8 0..100 | Altura de la línea. |
| `offside_trap` | bool | Trampa de fuera de juego. |
| `formation` | `Formation` | Slots con puesto y coordenadas normalizadas. |

No hay campos para estilo, marcaje, agresividad, apoyo al ataque, fluidez ni
órdenes por jugador: por eso `TeamInstructions` tiene su propio formato de
texto (`encode`/`decode`, en curso).

### 6.2 Instrucciones de equipo

`crates/rb-sim/src/tactics.rs` define `TeamInstructions` con 10 campos en el
árbol de trabajo (8 en HEAD):

| Campo | Rango | HEAD | Efecto real en el motor |
|---|---|---|---|
| `pressing` | baja/media/alta | sí | Factor de intensidad (0,65 / 1,0 / 1,45), distancia de persecución, doble presión con alta, frecuencia de quites. `engine.rs` ~2.723 y ~2.821. |
| `defensive_line` | 0..100 | sí | Desplaza la línea ±8 m; con la trampa sube hasta el hombro del rival. `engine.rs` ~3.295 y ~3.333. |
| `width` | 0..100 | sí | Escala la separación de la formación (más ancha con balón). `engine.rs` ~3.286. |
| `tempo` | 0..100 | sí | Probabilidad de pase y de conservar ventaja arbitral. `engine.rs` ~3.592 y ~4.553. |
| `style` | 3 valores | sí | Posesión: pases cortos, cambios de banda, apoyo; contragolpe: ventana de 4 s tras recuperar, desmarques más agresivos. `engine.rs` ~2.890, ~2.953, ~3.593, ~3.703. |
| `marking` | zonal/hombre | sí | Zonal: cuida la zona; al hombre: se pega al rival más cercano. `engine.rs` ~3.178. |
| `offside_trap` | bool | sí | Sube la línea y arriesga la ruptura (queda marcada 1 s). `engine.rs` ~3.312 y ~5.524. |
| `tackle_aggression` | 0..100 | sí | Escala intentos de quite y probabilidad de falta. `engine.rs` ~2.823 y ~4.473. |
| `attack_support` | 1..3 | sí | Cuántos acompañan el ataque y cuántos pueblan el área en córner/tiro libre (test `attack_support_level_sets_how_many_join`). |
| `fluidity` | 0..100 | sí | 0 rígido, 100 intercambio de zonas y coberturas (test `fluidity_moves_players_away_from_their_posts`). |

Presets existentes (`TacticalPreset::ALL`): Equilibrado, Tiki-taka,
Contraataque, Presión alta y Catenaccio, con los valores documentados en la
tabla del módulo.

### 6.3 Órdenes por jugador

`TeamOrders`, `PlayerDuty` y los roles de córner y tiro libre (`corner_role`,
`free_kick_role`) existen con serialización propia y se aplican al motor desde la
configuración del partido (test `player_orders_apply_from_match_config`).

### 6.4 Balón parado en el motor

- El córner (`MatchEngine::corner_plan`, `engine.rs` ~1.825) elige a los 11 de
  campo por prioridad de rol (delanteros, medios, defensores) y los reparte en
  cinco zonas del área (primer palo, segundo palo, punto penal, frontal,
  rebote), más pase corto y ejecutor. El equipo que defiende asigna un marcador
  por atacante y cubre primer palo, frontal y pase corto; el arquero queda en
  la línea.
- La selección manual de rematadores y ejecutores existe en el motor y en la UI
  (playbook de pelota parada, `setpiece_ui_taker`; test
  `manual_set_piece_roles_are_kept_by_the_engine`).

### 6.5 UI actual

- `crates/rb-app/src/window_ui.rs`, panel de pausa (`PauseView::Tactics`):
  cinco filas editables (Ataque, Presión, Ritmo, Amplitud, Línea defensiva)
  con barra y valor. Sólo escribe sobre `MatchTeam::tactics`; estilo, marcaje,
  agresividad, apoyo y fluidez no aparecen.
- Editor visual de formación (`formation_editor`, ~6.116): cancha, slots,
  presets, mouse/teclado/gamepad, guarda en `Tactics::formation`.
- La alineación se edita en `crates/rb-ui/src/lineup.rs` y se aplica al motor
  antes del partido.

### 6.6 Brechas frente a PES/FIFA/FM

1. No hay instrucciones por jugador ni marcaje asignado.
2. No hay roles de balón parado ni selector de rematadores.
3. No hay formaciones contextuales (con/sin balón) ni fluidez efectiva en
   HEAD.
4. No hay zona de ataque, directness separada del estilo ni cierre de filas.
5. La UI de pausa no expone todos los campos; no hay pantalla de estrategia
   completa.
6. No hay cambio automático de plan según marcador/minuto.

### 6.7 Actualización 18/12/2026

Estado vigente del sistema táctico, verificado en el árbol de trabajo:

- **Instrucciones de equipo completas**: `TeamInstructions` tiene los 10 campos
  (presión, línea, amplitud, ritmo, estilo, marcaje, trampa de offside,
  agresividad, apoyo al ataque y fluidez) y 5 presets.
- **Órdenes por jugador**: `TeamOrders`, `PlayerDuty`, `corner_role` y
  `free_kick_role` existen y se serializan.
- **Formaciones contextuales**: `FormationContext::ALL` con inicio, con pelota y
  sin pelota, cada una editable y validada por separado.
- **Balón parado**: roles de córner/tiro libre y playbook con biblioteca de
  jugadas, asignación por tipo, zona y botón, y cambio de ejecutor en la ventana
  de decisión (ver [PARTIDO.md](PARTIDO.md) §5.7–5.8).
- **UI**: pantalla de Estrategia completa (Game Plan + playbook) además del
  panel rápido de pausa y del editor de formación.
- **Rival**: el entrenador IA reacciona al marcador y al desarrollo del partido.

Las brechas 1, 2, 3 y 5 de 6.6 están cubiertas; siguen abiertas la separación
entre zona de ataque y estilo (4) y el cambio automático de plan del equipo
humano por marcador/minuto (6, el rival IA sí lo hace).

---

## 7. Catálogo propuesto de instrucciones

Convención: `u8 0..100` con paso de 5 en la UI y anclas con nombre; enums para
lo discreto; `1..3` para niveles contados. La columna "Hook" indica dónde
debería actuar la instrucción en el motor actual.

### 7.1 Equipo

| Instrucción | Tipo / rango | Default | Efecto esperado en la simulación | Hook |
|---|---|---|---|---|
| Presión | enum 3 (→ 0..100) | media | Intensidad y altura del bloque sin balón; quites y dobles. | presión/quites |
| Línea defensiva | 0..100 | 50 | Altura de la última línea; riesgo de espacio a la espalda. | posición base |
| Amplitud | 0..100 | 50 | Separación lateral del bloque. | posición base |
| Ritmo | 0..100 | 50 | Frecuencia de pase y de decisiones del portador. | decisiones |
| Estilo con balón | enum 3 | equilibrado | Sesgo posesión/contragolpe en pases, cambios y desmarques. | decisiones |
| Marcaje | enum 2 | zonal | Zonal vs al hombre. | marcaje |
| Trampa de offside | bool | no | Sube la línea; recompensa offside / riesgo de mano a mano. | línea |
| Agresividad de entradas | 0..100 | 50 | Más quites y barridas, más faltas. | quites |
| Apoyo al ataque | 1..3 | 2 | Jugadores que acompañan y pueblan el área a balón parado. | ataque/córner |
| Fluidez | 0..100 | 0 | Intercambio de zonas y coberturas. | posición base |
| Cierre de filas | 0..100 | 50 | Compactación al defender (reduce huecos entre líneas). | posición base |
| Línea de presión | 0..100 | 50 | Altura a la que empieza a presionar el primer defensor. | presión |
| Directness de pase | 0..100 | 50 | Corto vs largo (independiente del estilo). | decisiones |
| Zona de ataque | enum 3 (bandas/centro/equilibrada) | equilibrada | Hacia dónde se orienta la creación. | decisiones |
| Intensidad de contra | 0..100 | 50 | Ventana y agresividad del contragolpe tras recuperar. | contragolpe |
| Distribución del arquero | enum 3 (corta/larga/auto) | auto | Saque corto o largo. | arquero |
| Comportamiento del primer defensor | enum 2 (contener/acometer) | contener | Encimar o esperar. | presión |
| Gestión del resultado | 0..100 | 50 | Retención y pérdida de tiempo cuando gana al final. | decisiones |
| Tácticas automáticas | bool | no | Alternar sets por marcador/minuto. | plan de partido |

Recomendación de alcance [I]: las 8 filas que ya existen más apoyo, fluidez,
cierre de filas y línea de presión son el núcleo; directness, zona de ataque,
contra, arquero y primer defensor son segunda ola; gestión del resultado y
tácticas automáticas, tercera.

### 7.2 Jugador

| Instrucción | Valores | Efecto |
|---|---|---|
| Deber (`PlayerDuty`) | por defecto / quedarse atrás / subir siempre / marcar al hombre | Altura base, si se suma al ataque y a quién sigue sin balón. |
| Objetivo de marcaje | id de jugador rival (o índice de slot) | Al hombre sobre ese rival; PES limita a 3 por rival. |
| Rol de córner | ejecutor / primer palo / segundo palo / punto penal / frontal / rebote / pase corto / quedarse | Punto de partida en el córner. |
| Rol de tiro libre | los mismos | Punto de partida en el tiro libre ofensivo. |
| Ejecutor de penal | bool (uno por equipo) | Quién patea. |
| Ejecutor de tiro libre (cercano/lejano/secundario) | bool | Quién patea y quién acompaña. |
| Ejecutor de córner (izquierdo/derecho) | bool | Quién lo patea. |
| Capitán | bool | Único por equipo. |
| Estilo individual | arquetipo (cazagoles, protector, creador...) | Modula decisiones: subir al hueco, quedarse, crear. |

### 7.3 Balón parado

Reglas mínimas:

- **Córner**: 8 roles por jugada; si no hay asignación manual, el motor ordena
  por cabeceo/altura y por puesto (delanteros primero, como hoy).
- **Tiro libre ofensivo**: los mismos roles más el lanzador y el acompañante.
- **Penal**: un ejecutor por equipo y, si el humano es arquero, elección de
  palo/estirada (ya existe en el motor [V]).
- **Barrera**: quién se queda a la barrera y quién sale a la contra.

---

## 8. Valores y rangos sugeridos

### 8.1 Codificación canónica

| Tipo | Rango | Paso UI | Anclas |
|---|---|---|---|
| Slider normal | 0..100 | 5 | 0/25/50/75/100 = muy bajo/bajo/normal/alto/muy alto |
| Nivel de ataque | 1..5 | 1 | se mapea a 0/25/50/75/100 |
| Apoyo al ataque | 1..3 | 1 | 1 conservador, 2 equilibrado, 3 agresivo |
| Enum | 2–4 valores | — | etiqueta en español + valor estable en inglés |

### 8.2 Reglas de diseño

1. **Un campo, un efecto.** Si dos campos mueven el mismo parámetro del motor
   (por ejemplo `attacking` y `defensive_line` en la posición base), documentar
   la fórmula y sumarlos como hoy hace `tactical_base` [V].
2. **Valores por defecto = `Tactics::default()`.** Cualquier campo nuevo debe
   poder derivarse de los existentes (`from_tactics`) para no romper partidas
   viejas.
3. **Presets en los extremos, no en el medio.** Los presets deben distinguirse
   por al menos 3 campos y sobrevivir los tests de balance (máx. 10 goles por
   partido, ambos lados pueden marcar) [V, `tests/tactics.rs`].
4. **Nada de sliders ocultos sin efecto.** Todo lo que se muestre en la UI
   debe tener un hook en el motor y una métrica en `tactics_report`.

---

## 9. Presets propuestos

Los cinco primeros existen en el código [V]; "Apoyo" y "Fluidez" de esos cinco
salen del árbol de trabajo en curso, y los presets restantes son propuesta [I].
Columnas: Presión / Línea / Amplitud / Ritmo / Estilo / Marcaje / Trampa /
Entradas / Apoyo / Fluidez.

| Preset | Presión | Línea | Amp. | Ritmo | Estilo | Marcaje | Trampa | Entradas | Apoyo | Fluidez |
|---|---|---|---|---|---|---|---|---|---|---|
| Equilibrado | media | 50 | 50 | 50 | equilibrado | zonal | no | 50 | 2 | 0 |
| Tiki-taka | alta | 65 | 62 | 40 | posesión | zonal | no | 40 | 2 | 80 |
| Contraataque | baja | 38 | 45 | 78 | contragolpe | zonal | no | 55 | 1 | 30 |
| Presión alta | alta | 82 | 52 | 65 | posesión | zonal | sí | 85 | 3 | 65 |
| Catenaccio | baja | 18 | 38 | 32 | contragolpe | zonal | no | 65 | 1 | 20 |
| Posesión posicional | media | 60 | 72 | 42 | posesión | zonal | no | 35 | 2 | 75 |
| Bloque medio sólido | media | 42 | 46 | 55 | equilibrado | zonal | no | 60 | 2 | 35 |
| Balones largos a la contra | baja | 30 | 40 | 85 | contragolpe | zonal | no | 55 | 1 | 15 |
| Presión desesperada | alta | 90 | 60 | 80 | posesión | hombre | sí | 90 | 3 | 55 |
| Cerrojazo | baja | 10 | 28 | 25 | contragolpe | zonal | no | 70 | 1 | 10 |

Notas de uso:

- **Tiki-taka**: espera más posesión y pases, menos quites y menos faltas;
  métrica esperada: posesión rival con episodios más largos pero más cortos en
  presión alta.
- **Contraataque**: sube `counter_attacks` y `tempo`, baja recuperaciones
  altas; con apoyo 1 y fluidez baja conserva la forma.
- **Presión alta**: más recuperaciones en campo rival, más intentos de quite,
  más faltas y más riesgo de mano a mano por la trampa.
- **Catenaccio**: línea baja, pocas recuperaciones altas, bloque compacto;
  busca transiciones largas.
- **Cerrojazo**: el extremo defensivo; debe seguir dando lugar a algún gol en
  contra para no romper el balance.
- **Presión desesperada**: para perder al final; el marcador puede dispararse
  a favor o en contra.

Cada preset debería validarse con el reporte de métricas existente
(`cargo run -p rb-sim --offline --example tactics_report` [V]) antes de
publicarse en la UI.

---

## 10. Diseño de UI

### 10.1 Pantalla de Estrategia (pre-partido y pausa larga)

```
┌───────────────────────────────────────────────────────────────────────┐
│ RIVER PLATE · Táctica 1/3 [Ofensiva] ▾           [Formación fluida: NO]│
├──────────────────────────────┬────────────────────────────────────────┤
│                              │ Tabs: Equipo | Instrucciones | Jugadores│
│      CANCHA (vertical)       │        | Balón parado | Marcaje       │
│   slots con puesto y dorsal  │                                        │
│   [GK]                       │  Presión           ▓▓▓▓░░░░░░  media  │
│   [CB][CB][LB][RB]           │  Línea             ▓▓▓░░░░░░░  38     │
│   [DMF][CMF]                 │  Amplitud          ▓▓▓▓░░░░░░  45     │
│   [AMF]                      │  Ritmo             ▓▓▓▓▓▓▓▓░░  78     │
│   [LWF][CF][RWF]             │  Estilo    ◀ equilibrado · posesión ▶ │
│                              │  Marcaje   ◀ zonal · al hombre ▶     │
│                              │  Trampa offside  [NO]                 │
│  [suplentes: lista scrolleable]│  Entradas          ▓▓▓▓▓░░░░░  55    │
│                              │  Apoyo al ataque   ◀ 1 · 2 · 3 ▶     │
│                              │  Fluidez           ▓░░░░░░░░░  30     │
│                              │                                        │
│                              │  Preset: ◀ Contraataque ▶  [Aplicar] │
├──────────────────────────────┴────────────────────────────────────────┤
│ Esc volver · Tab cambiar panel · W/S mover · A/D ajustar · Enter aplicar│
└───────────────────────────────────────────────────────────────────────┘
```

Decisiones:

1. **Cancha como superficie principal** (PES): arrastrar mueve puestos;
   click en un jugador abre su ficha de instrucciones. Rustball ya tiene este
   editor para formación [V] y puede reutilizarlo.
2. **Pestañas** para no saturar: Equipo (sliders), Jugadores (deberes,
   marcaje), Balón parado (roles), Marcaje (asignaciones), Presets.
3. **Indicadores de coherencia** [I]: avisos suaves tipo "línea 90 + presión
   baja = bloque roto", "apoyo 3 + fluidez 100 = más huecos atrás", que
   expliquen el riesgo sin bloquear.
4. **Tres sets** en el selector superior, con el botón "copiar a otro set".

### 10.2 Selector de jugadores que suben al área

Pantalla dedicada (pestaña "Balón parado"):

```
┌───────────────────────────────────────────────────────────────────────┐
│ CÓRNER: Izquierdo · Ejecutor: [10 · Riquelme ▾]     Auto: [Mejores ▾] │
├───────────────────────────────────────────┬───────────────────────────┤
│   ÁREA RIVAL (esquema)                     │ Jugadores en el área (5/11)│
│                                           │ 1 · 10  primer palo       │
│   [1] primer palo      (x)                 │ 2 ·  9  segundo palo      │
│   [2] segundo palo     (x)                 │ 3 ·  4  punto penal       │
│   [3] punto penal      (x)                 │ 4 ·  8  frontal           │
│   [4] frontal          (x)                 │ 5 ·  5  rebote            │
│   [5] rebote           (x)                 │ ...                       │
│   [6] pase corto       (o)                 │                           │
│   [7] quedarse atrás   (o)                 │ [Auto: mejores cabeceadores]│
│   [10] ejecutor        (e)                 │                           │
├───────────────────────────────────────────┴───────────────────────────┤
│ Lista de 11: dorsal · nombre · puesto · cabeceo · altura   [asignar]   │
└───────────────────────────────────────────────────────────────────────┘
```

Reglas de interacción:

- Filas de la lista y zonas del área son la misma selección: elegir un jugador
  y luego una zona (o al revés) asigna el rol; repetir en el mismo par lo
  quita.
- "Auto" ordena por cabeceo/altura y por puesto; es el comportamiento actual
  del motor [V] y debe seguir siendo el default.
- Contador visible ("5/11" o "jugadores para rematar: 5") y advertencia
  cuando no queda nadie atrás.
- Mismo componente para tiro libre ofensivo, con sus zonas (barrera, primer
  palo, segundo, frontal, rebote, ejecutor, acompañante).

### 10.3 Panel rápido de pausa

Ampliar el panel actual de 5 filas a 8–10, en dos columnas o con scroll:

- Fila de preset (cambia todo de una vez).
- Presión, Línea, Amplitud, Ritmo, Entradas, Apoyo, Fluidez.
- Ataque/Defensa (nivel 1..5).

La pausa escribe sobre `MatchTeam::tactics` y el motor superpone [V]; el
panel debe seguir funcionando así.

### 10.4 Entradas y accesibilidad

- Teclado, mouse y gamepad como ya hace el editor de formación [V].
- No hay evento de rueda de mouse en `rb-render` (documentado en
  `PES_MENU_RESEARCH.md` §10): usar flechas clickeables y zonas de arrastre.
- Texto a 1x/2x como el resto de la UI; etiquetas cortas en español.

---

## 11. Hoja de ruta priorizada por impacto

Impacto = cuánto cambia la experiencia jugable. Esfuerzo = tamaño estimado en
el motor + UI. Cada ítem indica su criterio de aceptación.

### P0 · Base para que las tácticas avanzadas existan

| # | Ítem | Impacto | Esfuerzo | Aceptación |
|---|---|---|---|---|
| 1 | Persistir `TeamInstructions` avanzadas y `TeamOrders` (encode/decode o campos en `rb_data::Tactics`) | Alto | S | Guardar, salir y volver a cargar conserva todo. |
| 2 | Panel de pausa editable para todos los campos existentes | Alto | M | Los 10 campos se pueden editar en partido. |
| 3 | Deberes por jugador y marcaje asignado en el motor | Alto | M | Tests: el jugador con "quedarse" no pasa del mediocampo; el que marca al hombre sigue a su objetivo. |
| 4 | Roles de córner/tiro libre con auto-selección | Alto | M | Con asignación manual el jugador asignado ocupa la zona; sin ella, auto por cabeceo. |

### P1 · Lo que más se nota jugando

| # | Ítem | Impacto | Esfuerzo | Aceptación |
|---|---|---|---|---|
| 5 | `attack_support` conectado a ataque y área | Alto | M | Nivel 1/2/3 produce 1/2/3 acompañantes y más cuerpo en el área, sin romper el balance. |
| 6 | `fluidity` real (intercambio de zonas y cobertura) | Alto | M | La distancia media entre slots sube con fluidez; menos huecos al subir. |
| 7 | Selector de balón parado en la UI | Alto | M | Se pueden asignar los 8 roles con teclado/mouse/gamepad. |
| 8 | Presets ampliados + aplicar desde la UI | Medio | S | 8-10 presets, todos distintos y validados con métricas. |

### P2 · Profundidad táctica

| # | Ítem | Impacto | Esfuerzo | Aceptación |
|---|---|---|---|---|
| 9 | Formaciones contextuales (inicio/con/sin balón) y formación fluida | Medio | M | Con fluidez activa, la formación sin balón se repliega y la de ataque sube. |
| 10 | Zona de ataque y directness de pase | Medio | S | Más pases por bandas / más largos según el valor. |
| 11 | Cierre de filas, línea de presión y primer defensor | Medio | S | El bloque se compacta y presiona a la altura configurada. |
| 12 | Cambio automático de plan por marcador/minuto | Medio | M | A los 75' ganando 1-0 se aplica el set defensivo. |
| 13 | Marcaje estrecho / delantero liberado por jugador | Medio | S | El marcado queda pegando; el liberado no retrocede. |

### P3 · Pulido

| # | Ítem | Impacto | Esfuerzo | Aceptación |
|---|---|---|---|---|
| 14 | Instrucciones individuales finas (cerrar más, pasar corto, driblar, arriesgar) | Bajo | L | Cada una con efecto medible en las métricas. |
| 15 | Estilos COM / arquetipos de jugador | Bajo | L | El arquetipo modula decisiones sin romper el determinismo. |
| 16 | Distribución del arquero y gestión del resultado | Bajo | S | Saque corto/largo; retención al final. |
| 17 | Panel de métricas tácticas en la UI | Bajo | M | Antes del partido muestra el resumen esperado. |

Regla de seguridad para cada ítem: correr `cargo test -p rb-sim --offline`,
`cargo test --workspace --offline` y el ejemplo `tactics_report` para comparar
métricas antes/después (goles, recuperaciones, posesión, faltas).

---

## 12. Cómo medir el efecto de cada instrucción

`MatchEngine::stats()` ya acumula [V]: posesión, tiros, tiros a puerta,
pases, quites, intentos de quite, faltas, córners, recuperaciones,
recuperaciones en campo rival, offsides de trampa, trampas rotas, contragolpes,
atajadas y tiros elevados; el marcador sale de `result()`. `tactics_report.rs`
compara variantes contra un rival equilibrado con la misma semilla y mide
además la posición media de la línea.

Métricas por instrucción sugeridas [I]:

| Instrucción | Métrica principal | Efecto esperado |
|---|---|---|
| Presión | recuperaciones altas; duración de posesión rival | Sube las primeras, baja la segunda. |
| Línea defensiva | x media de los defensores | Sube monotónicamente. |
| Amplitud | dispersión lateral de los jugadores | Sube. |
| Ritmo | pases por minuto | Sube. |
| Estilo posesión | pases y posesión | Suben. |
| Estilo contragolpe | contragolpes, pases largos | Suben. |
| Marcaje al hombre | distancia media al rival marcado | Baja. |
| Trampa | offsides provocados y trampas rotas | Ambos suben; goles en contra no deben explotar. |
| Entradas | intentos de quite y faltas | Suben ambos. |
| Apoyo al ataque | delanteros en el área; jugadores en zona ofensiva | Sube. |
| Fluidez | distancia media entre slot y posición base | Sube. |

---

## 13. Anexo A: Evidencia

### PES 2017 (instalación local)

```
E:\Projects\PES\PES 2017\
  strings\spa_all.str.dec                  # localización española (UTF-8, NUL)
    - 76.508  Tácticas Favoritas
    - 76.534  Formación fluida
    - 76.653  Nivel de ataque/defensa
    - 83.752  Marcaje al hombre
    - 91.294  Cambio de posiciones
    - 91.165  Zona en la que ofrecerse
    - 91.399  <Presión en la frontal>   (+ ayuda)
    - 91.519  <Línea defensiva>
    - 91.617  <Cierre de filas defens.>
    - 91.740  <Proyección ofensiva>
    - 95.411  Jugadores para rematar
    - 97.897  Fuera de juego automático
    - 101.107 número de jugadores que se incorporan al ataque
    - 102.198 jugadores defensivos que se incorporan al ataque a balón parado
    - 115.348 <Estilos de ataque : ...>
    - 116.149 <Zona de ataque : ...>
    - 116.878 <Estilos de defensa : ...>
    - 123.981 Presión alta / Marcaje estrecho / Delantero liberado
    - 132.059 Estilo de juego del equipo
    - 133.028 Jugad. en ataque
    - 133.116 Jugad. en defensa
    - 715.342 Formación(Ofensivo)
    - 715.650 Formación(Defensivo)
  real_db_dec\Tactics.bin.dec               # 12.024 B = 1.002 x 12 B
  real_db_dec\TacticsFormation.bin.dec       # 396.792 B = 33.066 x 12 B
  real_db_dec\Tactics4.bin.dec               # 768 B = 64 x 12 B (DLC)
  real_db_dec\TacticsFormation4.bin.dec      # 25.344 B = 2.112 x 12 B (DLC)
  cpk\pesdb\Tactics2.dec                     # 864 B = 72 x 12 B (36 equipos AR)
  cpk\pesdb\TacticsFormation2.dec            # 28.512 B = 2.376 x 12 B (36 x 66)
  PES2017-ANALISIS-COMPLETO.md               # tamaños de registro leídos del EXE
  PES_DATABASE_FINDINGS.md                  # pipeline CPK -> @UTF -> WESYS
```

Notas:
- Los offsets son la primera aparición del texto UTF-8 en el archivo; sirven
  para reproducir la lectura.
- `Tactics2.dec` / `TacticsFormation2.dec` figuran en un doc previo como
  "36 × 24 B" y "36 × 792 B"; con el tamaño de registro del EXE (12 B) la
  lectura correcta es 72 registros y 2.376 registros respectivamente, que es
  exactamente 2 y 66 por equipo. Es la misma estructura, contada distinto.

### Rustball (implementación)

```
E:\Projects\PES\PES 2017\rustball\
  crates\rb-sim\src\tactics.rs              # TeamInstructions, presets, encode/decode
  crates\rb-sim\src\engine.rs               # consumo: presión, línea, marcaje, estilo, trap
  crates\rb-sim\tests\tactics.rs            # tests deterministas de tácticas
  crates\rb-sim\examples\tactics_report.rs  # reporte comparativo de métricas
  crates\rb-app\src\window_ui.rs            # panel de pausa y editor de formación
  crates\rb-ui\src\lineup.rs                # alineación
  crates\rb-data\src\model.rs               # Tactics, Formation, Position
```

### Fuentes web consultadas (válidas en esta sesión)

- <https://en.wikipedia.org/wiki/Tiki-taka> (200)
- <https://en.wikipedia.org/wiki/Catenaccio> (200)
- <https://en.wikipedia.org/wiki/Association_football_tactics> (200; redirige desde Gegenpressing)
- <https://en.wikipedia.org/wiki/Formation_(association_football)> (200)
- <https://en.wikipedia.org/wiki/Football_Manager> (200)
- <https://en.wikipedia.org/wiki/FIFA_(video_game_series)> (200)
- <https://en.wikipedia.org/wiki/FIFA_17> (200)
- <https://en.wikipedia.org/wiki/Football_Manager_2017> (200)

Las páginas de FIFA y FM sólo describen los juegos a alto nivel; el detalle de
sliders, roles y deberes proviene de conocimiento general [NV].

---

## 14. Anexo B: Qué no se pudo verificar

1. **Semántica completa de las tablas Tactics / TacticsFormation**: se
   decodificó la estructura (12 B por registro, 2 y 66 registros por equipo,
   ranuras 0..10/16..26/32..42 en dos bloques), pero no qué significa cada
   campo. Requiere leer el código del EXE que consume las tablas.
2. **Rangos y cantidad de niveles de los sliders de PES**: el texto de ayuda
   describe el efecto, no la escala.
3. **Mecánicas exactas de FIFA y FM** (sliders, listas de instrucciones,
   efectos internos): no hay acceso local ni búsqueda web en esta sesión.
4. **Layout y textos exactos de los menús retail de PES**: los archivos de
   menú están empaquetados (ver `PES_MENU_RESEARCH.md` §10).
5. **Valores de balance de los presets propuestos**: son diseño razonado, no
   mediciones; hay que tunearlos con `tactics_report`.

Regla de este documento: cuando falta evidencia se marca [I] o [NV]; no se
inventan valores como si fueran datos del juego.
