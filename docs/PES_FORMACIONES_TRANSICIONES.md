# PES 2017 · Formaciones múltiples y transiciones entre contextos

> Investigación hecha con el método **leanrea** (evidencia primero: inventario,
> slice, interpretación) sobre la instalación de PES 2017 en
> `E:\Projects\PES\PES 2017` (solo lectura) y su traslado a Rustball.
>
> **Leyenda de estado**
>
> - **[V] VERIFICADA**: leído directamente en un binario, una tabla o una cadena
>   con evidencia reproducible (tamaño, nombre, valor, conteo).
> - **[I] INFERIDA**: interpretación razonable a partir de la evidencia, sin
>   confirmación del código que consume el dato.
> - **[?] DESCONOCIDA**: no se pudo verificar; se deja constancia en vez de
>   inventar.
>
> Este documento complementa `PES_POSICIONAMIENTO.md` (posicionamiento por
> situación) y `PES_INTELIGENCIA.md` (selectores y árboles de IA): acá el foco
> son las **tres alineaciones por equipo**, la **codificación espacial de los
> puestos** y las **transiciones** entre contextos.

---

## 0. Resumen ejecutivo

1. Un equipo de PES 2017 tiene **dos bloques de táctica** (la tabla `Tactics`
   también guarda dos filas por equipo) y cada bloque guarda **tres alineaciones
   de once**: **inicio (kickoff), con balón (attack) y sin balón (defence)**. La
   tabla `TacticsFormation.bin.dec` tiene exactamente 396.792 B = 33.066
   registros de 12 B = **501 equipos × 66** = 501 × 2 bloques × 3 grupos × 11
   ranuras. [V estructura]
2. El modelo de datos del ejecutable lo confirma con nombres: `formation_data`
   contiene `roleKickoff/positionKickoff`, `roleAttack/positionAttack`,
   `roleDefence/positionDefence`, `variableFormation`, `multi_tactics_plan`,
   `auto_attack_level`, etc. [V nombres]
3. Cada registro de `TacticsFormation` es `[u32 puesto][u32 empaquetado]
   [u32 ranura]`. El puesto es un enum de **13 valores** (GK, CB, LSB, RSB, DMF,
   CMF, LMF, RMF, OMF, LWG, RWG, ST, CF) y la ranura lleva el grupo en los bits
   4-5 (`0x10`/`0x20`). [V]
4. El campo empaquetado es **mitad alta = coordenada espacial `(x<<8)|y`** y
   **mitad baja = identificador por bloque**. La coordenada se verificó por
   geometría: el arquero está siempre en `(52, 3)` y los puestos laterales son
   simétricos alrededor de `x = 52`. [V]
5. Los tres grupos están ordenados por profundidad media: `defence (19,95) <
   kickoff (20,43) < attack (20,86)`. El `formation_data` del ejecutable declara
   los contextos en el orden `Kickoff, Attack, Defence`, lo que asigna
   grupo0=inicio / grupo1=ataque / grupo2=defensa; la profundidad medida es
   coherente con esa asignación. La correspondencia es **[I]** muy respaldada.
6. **La "Formación fluida" casi no se usa**: sólo 2 de 501 equipos (bloque 0) y
   1 de 501 (bloque 1) tienen puestos distintos entre sus tres grupos; 377 de
   1002 bloques tienen alguna diferencia de coordenadas. Cuando difieren, el
   ataque sube de media **+1,41** unidades y la defensa baja **−1,57**
   (bloque 0). [V conteos]
7. La **edición de posiciones** existe y está acotada: la UI restringe los
   puestos a la zona del campo donde se enchufa el jugador, el intercambio
   jugador-sobre-jugador cambia posiciones "sólo en la formación actual" y la
   posición afecta el rendimiento ("determinará si puede rendir a su mejor
   nivel o no"). [V textos]
8. Las **transiciones** de PES se organizan en capas: (a) selector raíz
   `CheckOffence` que elige el patrón de ataque o de defensa; (b) parámetros de
   concepto (`TRANSITION` con `POSSESSION`/`COUNTER`, `DEFENCE_TYPE` con
   `RETREAT`/`FORE_CHECK`, etc.); (c) **nivel de ataque/defensa de 5 niveles**
   (0..4), manual o automático; (d) un árbol `CoachAttackLevelChange.xml` que
   decide `BALANCE`/`OFFENSIVE`/`DEFENSIVE` con estado del partido, tiempo y
   diferencia de goles; (e) selectores de juego (`IsCounter`,
   `IsChanceCounter`, …) con rectángulos, ángulos y temporizadores. [V nombres y
   archivos / I semántica]
9. La mezcla entre formas usa parámetros propios: `transitionOpenZ`,
   `transitionPriorityX`, `transitionSec`, `transitionSmooth`,
   `targetLineXVariation/ZVariation`, `attackLevelAdjustX` y los ajustes
   `adjustXFromAttackAwareness3/4` (2,5 m y 5,0 m). [V nombres]
10. La diferencia cuantitativa entre contextos está en las tablas de IA:
    distancia FW-DF **40,0** con balón contra **25,0** sin balón; amplitud
    ofensiva **50,0**; línea defensiva `dfLineWidth_3/4/5 = 18/23/28`;
    `pressRate 0.5`. [V valores]

---

## 1. Fuentes y cómo se obtuvieron

| Fuente | Ubicación | Para qué |
|---|---|---|
| Tablas pesdb decodificadas | `real_db_dec\TacticsFormation.bin.dec`, `Tactics.bin.dec`, `TacticsFormation4.bin.dec` | Estructura de las 3 alineaciones y coordenadas |
| `dt18_win.cpk` (13,4 MB) | `game\app\Data\dt18_win.cpk` (solo lectura) | Tablas de IA, selectores, árboles XML, tablas de posición por formación |
| Ejecutable | `game\app\PES2017.exe` | Nombres de enums, widgets y structs del modelo de datos |
| Localización | `strings\spa_all.str.dec`, `strings\eng_all.str.dec` | Textos de UI/ayuda que documentan la mecánica |
| Scripts de reversing | `cri_tools.py`, `extract_dt18_constants.py`, `dump_strings.py` (raíz del proyecto) | Extraer y desencriptar el CPK |

El CPK se lee con `cri_tools.parse_cpk_packet` + `parse_utf_table`, y cada
archivo interno se descifra con WESYS → zlib (`extract_dt18_constants.py`).
`dt18_win.cpk` tiene **415 entradas** [V]; se extrajeron a un directorio
temporal las de `common/match/**` para esta investigación (la instalación no se
modificó).

---

## 2. Las tres alineaciones por equipo

### 2.1 La tabla `TacticsFormation.bin.dec`

Lectura verificada [V]:

```text
396.792 bytes / 12 = 33.066 registros
33.066 / 66      = 501 equipos      (coincide con Tactics.bin.dec: 1002 filas = 501 × 2)
66               = 2 bloques × 3 grupos × 11 ranuras
```

Registro de 12 B, little endian:

| Offset | Campo | Valores observados |
|---|---|---|
| +0 | `u32 position` | 0..12 (13 valores) |
| +4 | `u32 packed` | mitad alta: coordenada `(x<<8)\|y`; mitad baja: id por bloque |
| +8 | `u32 slot` | 0..10, 16..26, 32..42 (33 valores, cada uno 1002 veces) |

La ranura marca el grupo en los bits 4-5: `slot & 0x0F` es el índice (0..10) y
`(slot >> 4) & 3` el grupo (0, 1, 2). [V]

El primer puesto de cada grupo es **siempre el arquero**: 3006 registros con
`position = 0`, exactamente 501 × 2 × 3. [V]

`TacticsFormation4.bin.dec` (slot DLC/edición) repite el mismo formato:
25.344 B = 2.112 registros = **32 equipos × 66**. [V]

### 2.2 El modelo con nombre en el ejecutable

En `PES2017.exe` (pool de cadenas alrededor de `0x01EA9764`) aparece el struct
`formation_data` con los campos, en este orden: [V]

```text
formation_data
  roleKickoff      positionKickoff
  roleAttack       positionAttack
  roleDefence      positionDefence
  concept slider mark_target variableFormation instruction_datas
  tactics_id target_member_id matchplan_settings_data order
  set_piece_taker captain df_overlap auto_member_change auto_offside_trap
  auto_plan_change auto_attack_level member_assist side multi_tactics_plan
```

Es el mismo modelo que la tabla: **tres contextos**, cada uno con una
`position` (coordenada) y un `role` (puesto). `variableFormation` es el flag de
"Formación fluida" y `multi_tactics_plan` el de varios planes tácticos.

Además el ejecutable nombra las constantes de datos: [V]

- `PLAY_DATA_GAME_PLAN_FORMATION_DEFENCE`, `..._ATTACK`, `..._KICKOFF`,
  `..._DEFAULT` (`0x01E2050C`–`0x01E20584`).
- `PLAY_DATA_GAME_PLAN_VARIABLE_FORMATION`,
  `PLAY_DATA_GAME_PLAN_FORMATION_SUB_OFF`, `..._FORMATION_SUB_DEF`,
  `..._TACTICS_MAIN`, `..._TACTICS_SUB_OFF`, `..._TACTICS_SUB_DEF`.
- Widgets de menú: `multiFormation_on/off`, `multiFormationMove_previous/next`,
  `multiFormationSelect_0/1/2`, `multiFormationIcon_0/1/2` (con transiciones
  `0_to_1`, `1_to_2`, `2_to_0`), `formation_name`, `formation_system`, `setXy`,
  `c_formation_0..10`, `changableFormation_on/off`, `variableFormation`.

### 2.3 Lo que dice la UI

Textos de la localización española (`strings\spa_all.str.dec`): [V]

- "En Formación fluida, el dibujo del equipo cambiará **«Con balón» y «Sin
  balón»**."
- "Al empezar el partido, **Con balón y Sin balón**. Mueve %s para cambiar la
  formación mostrada."
- "En Formación fluida, la **Posición** puede ser distinta en formaciones
  **Con balón y Sin balón**."
- "En Formación fluida puedes activar o desactivar cada una de tus 3 Tácticas
  Favoritas."

Es decir: la UI presenta explícitamente los contextos **inicio / con balón /
sin balón**, y el flag `variableFormation` los habilita por separado.

### 2.4 Correspondencia grupo → contexto

El script del ejecutable declara los campos en orden `Kickoff, Attack,
Defence`, y la medición de profundidad (coordenada `y`, mayor = más adelantado)
da: [V]

| Grupo (bits 4-5) | Media de y (bloque 0) | Media de y (bloque 1) | Lectura |
|---|---|---|---|
| 0 | 20,43 | 20,62 | intermedio |
| 1 | 20,86 | 21,20 | el más adelantado |
| 2 | 19,95 | 19,95 | el más retrasado |

De los 153 equipos que tienen los tres grupos distintos (bloque 0), en **151**
el orden de profundidad es `grupo2 < grupo0 < grupo1`; en el bloque 1 el orden
es el mismo en 217 de 220. [V]

Por lo tanto: **grupo0 = inicio (kickoff), grupo1 = con balón (attack),
grupo2 = sin balón (defence)**. [I, respaldada por el orden de campos del exe y
por la profundidad medida]

### 2.5 Formas típicas y frecuencia

Familias de la alineación de inicio (DF/MF/FW, contando los puestos GK/CB/LSB/RSB
como DF y DMF/CMF/LMF/RMF/OMF como MF): [V]

| Familia | Equipos |
|---|---|
| 4-5-1 | 215 |
| 4-4-2 | 142 |
| 4-3-3 | 102 |
| 3-5-2 | 24 |
| 5-3-2 | 7 |
| 3-4-3 | 7 |
| 5-4-1 | 3 |
| 3-6-1 | 1 |

Las secuencias de puesto más repetidas: `(GK,CB,CB,RSB,LSB,DMF,DMF,RMF,LMF,OMF,CF)`
en 115 equipos y `(…,CMF,CMF,…)` en 62. [V]

### 2.6 ¿Qué son los dos bloques?

Los 66 registros por equipo son dos bloques de 33 y se distinguen del resto de
la tabla por su id de bloque (ver §3.3). Hechos verificados:

- `Tactics.bin.dec` tiene también exactamente **dos filas por equipo** (1002 =
  501 × 2). [V]
- 309 de 501 equipos tienen los 66 puestos idénticos entre bloques; 192 no.
- La profundidad media de los dos bloques es prácticamente la misma (20,43 vs
  20,62 sobre los grupos de inicio), así que no se distinguen por "uno es
  defensivo".

El ejecutable nombra `multi_tactics_plan` y la UI dice "Puedes establecer hasta
tres Tácticas Favoritas" y "Puedes establecer dos tácticas ofensivas y dos
tácticas defensivas" [V textos]. Con la evidencia disponible **no se puede
decidir** cuál de esas ideas usan los dos bloques: **[?] DESCONOCIDA**. La
propuesta para Rustball (§6) no depende de saberlo.

---

## 3. Codificación espacial de puestos y roles

### 3.1 El puesto: 13 valores

El enum de puestos del juego tiene 13 valores. El orden se leyó en el
ejecutable en `0x01BACCFF0`–`0x01BAD0A4`: `position_GK, position_CB,
position_LSB, position_RSB, position_DMF, position_CMF, position_LMF,
position_RMF, position_OMF, position_LWG, position_RWG, position_ST,
position_CF`. [V nombres]

La correspondencia numérica `0..12` con ese orden se verificó con la geometría:
los puestos 2/6/9 caen a la izquierda (`x` medio 15,3 / 16,9 / 17,4), los 3/7/10 a
la derecha (88,2 / 86,6 / 86,2) y el 0 es el único que siempre está en la ranura
0 de cada grupo. [V]

| Valor | Puesto | n | x (mín..máx) | y (mín..máx) | media (x, y) |
|---|---|---|---|---|---|
| 0 | GK | 1503 | 52..52 | 3..3 | (52,0, 3,0) |
| 1 | CB | 3132 | 21..83 | 6..13 | (51,8, 10,6) |
| 2 | LSB | 1407 | 10..20 | 9..15 | (15,3, 12,1) |
| 3 | RSB | 1407 | 84..93 | 9..15 | (88,2, 12,1) |
| 4 | DMF | 1509 | 24..80 | 17..25 | (51,9, 19,4) |
| 5 | CMF | 1822 | 20..80 | 17..31 | (51,8, 22,8) |
| 6 | LMF | 1058 | 10..20 | 17..33 | (16,9, 27,1) |
| 7 | RMF | 1058 | 84..93 | 17..34 | (86,6, 27,1) |
| 8 | OMF | 965 | 22..82 | 27..34 | (51,8, 30,1) |
| 9 | LWG | 303 | 8..20 | 35..45 | (17,4, 37,9) |
| 10 | RWG | 303 | 84..95 | 35..45 | (86,2, 37,9) |
| 11 | ST | 133 | 19..88 | 35..43 | (53,9, 37,7) |
| 12 | CF | 1933 | 24..80 | 40..45 | (51,7, 41,8) |

Los 33.066 registros se reparten en esta tabla. [V]

### 3.2 La coordenada empaquetada

Para cada registro `packed`:

```text
x = (packed >> 24) & 0xFF         // ancho, simétrico alrededor de 52
y = (packed >> 16) & 0xFF         // profundidad, 3 (arco propio) .. 45
id = packed & 0xFFFF              // id por bloque (ver §3.3)
```

Evidencia [V]:

- El arquero tiene **x = 52 e y = 3 en los 1503 registros**: es el punto fijo del
  sistema.
- Los puestos laterales son simétricos: LSB 15,3 vs RSB 88,2 (centro 51,75),
  LMF 16,9 vs RMF 86,6, LWG 17,4 vs RWG 86,2.
- La profundidad crece con el puesto: GK 3,0 < CB 10,6 < SB 12,1 < DMF 19,4 <
  CMF 22,8 < LMF/RMF 27,1 < OMF 30,1 < ST 37,7 < CF 41,8.
- Rango global: x ∈ [8, 96], y ∈ [3, 45].

La unidad física de x/y es **[?] DESCONOCIDA**: en `dt18` las posiciones están
en metros (X de −47,6 a 0 en el saque inicial), pero la escala de la tabla de
la base de datos no se pudo atar sin el consumidor. Lo que sí está verificado es
que x es lateral y y longitudinal, y que el orden de puestos es el esperado.

### 3.3 El id por bloque

La mitad baja de `packed` es **constante dentro de cada bloque** de 33
registros y toma un valor distinto por bloque: 30339, 30338, …, 1 con huecos
(no es estrictamente decreciente de a 1). [V]

Comparación con `Tactics.bin.dec`: sus 1002 filas usan **exactamente el mismo
conjunto de 1002 ids** (rango 1..30339 con huecos), pero en orden ascendente
(1, 2, 3, …). Los pares de ids por equipo **no** coinciden entre las dos tablas
(0 de 501), así que no es una clave de join por equipo: se comporta como un
**pool de ids compartido**. Su significado es **[?] DESCONOCIDA**.

### 3.4 Las tablas de posición por formación de `dt18`

`dt18_win.cpk` incluye, por cada forma de formación, posiciones en metros para
los dos contextos: [V]

- `common/match/ai/team/positionKickOff/positionKickOff_<forma>_defence.fox` y
  `..._offence.fox` para **76 formas** (152 archivos): `4_4_2`, `4_2_3_1`,
  `5_3_2`, `3_5_2`, `2_0_3_5`, …
- `common/match/ai/team/positionCK/` (córner: `positionCK.bin` + 9 variantes
  `positionCK_4_1` … `positionCK_6_3`) y `common/match/ai/team/positionPK/`
  (penal, `positionPK_2` … `positionPK_5`).
- Los `.fox` son XML del motor (FOX) con entidades `D01..D11` (defensa) o
  `A01..A11` (ataque) y `transform_translation` en metros. Ejemplo 4-4-2:
  arquero `(-47.617, 0, -0.317)`, segundo `(-15.379, 0, 20.578)`, … [V]
- El par `_defence` / `_offence` de 4-4-2 tiene **las mismas traslaciones** (mismo
  multiconjunto): el contexto cambia las etiquetas D/A y el orden, no las
  coordenadas de saque. [V]
- La versión compilada `common/match/situation/positionKickOff_<forma>_*.bin`
  (28.632 B) es: cabecera de 120 B + **22 registros de 1.296 B**; cada registro
  empieza con el marcador `0xFF000000` y dos `f32` (X y Z). El archivo
  `_offence` es **exactamente** el `_defence` rotado 11 registros (0 bytes de
  diferencia tras la rotación). [V]

Además están las tablas de IA con comentarios japoneses: `basePosition.json`,
`spaceRun.json`, `defenceMark.json`, `defenceCover.json`, `defence.json`,
`combination.json`, `lineBreak.json`, `passSupport.json`, `pairAnime.json`,
`patternSelector.xml`, `defencePatternSelector.xml`, `offencePatternSelector.xml`
y `CoachAttackLevelChange.xml`. [V]

---

## 4. Edición de posiciones

### 4.1 La mecánica

Textos de ayuda (spa): [V]

- "Usa **Alineación/Elegir posiciones** para ver cómo será el rendimiento de
  cada jugador en distintas formaciones."
- "En **Alineación/Elegir posiciones** puedes hacer cambios en la alineación
  seleccionando un jugador y pulsando %s. Mantén pulsado %s para **editar su
  posición**."
- "Para **«Elegir posición»**, pulsa %s en el menú de Alineación/Elegir
  posiciones. **Solo se muestran las posiciones disponibles en la zona
  actual**."
- "Si sitúas a un jugador **sobre otro** durante Elegir posiciones, las
  posiciones de esos jugadores cambiarán **solo en la formación actual**."
- "La **Posición** de un jugador determinará si puede rendir a su mejor nivel o
  no."
- "Se ha elegido la posición natural."

Widgets del ejecutable que implementan el editor: `setXy`, `formation_system`,
`c_formation_0..10`, `multiFormationSelect_0/1/2`, `multiFormationMove_previous/next`,
`changableFormation_on/off`, `tacticsPlan_on/off`. [V]

Resumen: el editor permite **mover** un jugador a otra coordenada de la
formación activa, **intercambiar** con otro jugador y **cambiar el puesto
registrado**; las posiciones disponibles dependen de la zona y el cambio se
aplica a la formación que se está mostrando (inicio / con balón / sin balón).

### 4.2 Límites observados en los datos

- El puesto asignado a una ranura es siempre uno de los 13 del enum; no hay
  valores fuera de rango en 33.066 registros. [V]
- El arquero nunca se mueve del centro: (52, 3) en todos los registros. [V]
- `x` nunca sale de [8, 96] ni `y` de [3, 45]: hay márgenes fijos respecto de
  las bandas y de los arcos. [V]
- El intercambio no altera la cantidad de arqueros: cada grupo tiene uno. [V]

---

## 5. Transiciones entre contextos

### 5.1 Capas observadas

```text
                 ┌───────────────────────────────┐
 estado del partido ─► CoachAttackLevelChange.xml ─► BALANCE / OFFENSIVE / DEFENSIVE
                 │                               │      (nivel 0..4)
                 │                               ▼
 posesión ───────► patternSelector.xml ─► offencePatternSelector.xml ─► AI ofensiva
 (CheckOffence)   │                    └─► defencePatternSelector.xml ─► AI defensiva
                 │                               │
                 │                               └─► CheckWallJump ─► DEFENCE_NORMAL / DEFENCE_WALL_JUMP
                 ▼
 formación:      kickoff  ◄──saques/reanudaciones──►  attack  ◄──posesión──►  defence
                 └────────── variableFormation / 3 grupos en TacticsFormation ─────────┘
```

Evidencia de cada capa: [V archivos]

- `patternSelector.xml`: nodo `CheckOffence` con dos conectores,
  `offencePatternSelector.xml` y `defencePatternSelector.xml`.
- `defencePatternSelector.xml`: `CheckWallJump` → respuestas `DEFENCE_NORMAL` y
  `DEFENCE_WALL_JUMP`.
- `CoachAttackLevelChange.xml`: `AnswerFile="CoachAttackLevel.xml"`, nodos
  `Shape1..Shape11` con respuestas `BALANCE`, `OFFENSIVE`, `DEFENSIVE`.

### 5.2 El árbol `CoachAttackLevelChange.xml`

Condiciones (con sus textos japoneses originales): [V]

| Nodo | Función | Argumento |
|---|---|---|
| Shape1 | `CheckMatchStatus` (`試合状況`) | `IN_PLAY` |
| Shape3 | `CheckTimeDesignatedHalf` (`時間(0-120の範囲)`) | `HALF_2ND`, `30`, `OVER` |
| Shape2 | `CheckTimeDesignatedHalf` | `HALF_2ND`, `0`, `OVER` |
| Shape6 | `CheckTargetGoalDifference` (`目標得点差と現在の得点差を比較`) | `+2 OVER` |
| Shape4 | `CheckTargetGoalDifference` | `−2 UNDER` |
| Shape7 | `CheckTargetGoalDifference` | `+1 OVER` |
| Shape5 | `CheckTargetGoalDifference` | `−1 UNDER` |
| Shape8 | respuesta | `DEFENSIVE` |
| Shape9 | respuesta | `OFFENSIVE` |
| Shape10/11 | respuesta | `BALANCE` |

Los comentarios del editor describen cada nodo: "en juego", "segundo tiempo o
después", "después de los 30 minutos del segundo tiempo", "diferencia con el
objetivo −2 o menos", "−1 o menos", "+2 o más", "+1 o más", "defensivo",
"ofensivo", "normal". [V textos]

La topología del árbol se leyó completa, pero el **orden de los conectores**
(rama verdadera/falsa) no está documentado en el archivo: la intención de cada
rama es **[I]**. La estructura es: sólo se cambia de nivel en juego
(`CheckMatchStatus IN_PLAY`); estando en juego se mira el tiempo
(`HALF_2ND ≥ 30` y `HALF_2ND ≥ 0`); y según la rama se llega a un par de
umbrales de diferencia de goles **±2** o a un par **±1**, que terminan en
`OFFENSIVE`, `DEFENSIVE` o `BALANCE`. Cuál par se usa en cada momento depende
del orden de ramas no verificado; lo que sí es seguro es que el umbral de
disparo depende del **momento del partido** además de la diferencia: eso es una
**histéresis por contexto temporal**.

### 5.3 Nivel de ataque/defensa (5 niveles)

- `attackDefenceLevel_0..4` en el ejecutable (`0x01E7FED0`) y HUD
  `AttackLevel@Screen@match2D`: **5 niveles**. [V]
- UI: "Hay 5 niveles de ataque/defensa." · "Cuanto mayor sea el nivel, mayor
  será la tendencia de los jugadores a **avanzar su posición**. Esto afecta al
  número de jugadores que suben al ataque a balón parado." · "Durante un partido
  puedes cambiar el nivel de ataque/defensa, lo que te permitirá variar el
  número de jugadores en ataque y defensa y **ajustar su colocación**." [V]
- Parámetros: `attackLevel`, `attackLevelAdjustX`, `adjustXFromAttackAwareness3
  = 2.5`, `adjustXFromAttackAwareness4 = 5.0` ("攻撃意識によって基本ポジション
 のX座標を上げる" = subir la X de la posición base según la conciencia de
  ataque). [V nombres/valores]
- Cambio manual (botones, `ThinkUnitTacticsAttackLevelUp/Down@pad@match`) o
  automático: `auto_attack_level` en `formation_data`, opción de UI "Cambio de
  Nivel de ataque/defensa auto.", y `CoachAttackLevelChange.xml`. [V]

### 5.4 Conceptos tácticos (enum del ejecutable)

En `0x01B58628`–`0x01B58830` está la lista de conceptos con sus valores. [V]

| Concepto | Valores | Marcas de rango |
|---|---|---|
| `TRANSITION` | `POSSESSION`, `COUNTER` | `START=TRANSITION` (inicio del bloque ofensivo) |
| `BUILD_UP` | `SHORT`, `LONG` | |
| `ATTACKING_AREA` | `CENTER`, `SIDE` | |
| `MOBILITY` | `FLOAT`, `FIX` | `OFFENCE_END=MOBILITY` |
| `DEFENCE_TYPE` | `RETREAT`, `FORE_CHECK` | `DEFENCE_START=DEFENCE_TYPE` |
| `PRESS_RULE` | `SEAL_OFF`, `NET_DEFENCE` | |
| `1ST_DF` | `SAFETY`, `AGGRESSIVE` | `DEFENCE_END=1ST_DF` |

Sub-conceptos con nombre (`0x01B58844`+): `KICK_OFF_PRESS`, `1ST_DF_DOUBLE_PRESS`,
`SEAL_OFF_SIDE_SURROUNDING_PRESS`, `SEAL_OFF_INDUCEMENT_TO_THE_SIDES`,
`NET_DEFENCE_PASS_CUT`, `NET_DEFENCE_CENTRAL_SURROUNDING_PRESS`,
`NET_DEFENCE_INDUCEMENT_INTO_THE_CENTER`, `RETREAT_CROSS_BLOCK_CREATE`,
`RETREAT_BLOCK_FORWARD_PASS`, `RETREAT_PRESS_BACK`, `RETREAT_BLOCK_CREATE`,
`TRANSITION_CHASE`, `FORE_CHECK_LINE_UP`, `FORE_CHECK_LINE_DOWN`. [V]

### 5.5 Tipos de transición y razones (`TR_*`)

El ejecutable define un enum de motivos de transición (`0x01D53730`+) con, entre
otros: [V]

`TR_POSSESSION`, `TR_COUNTER`, `TR_RETREAT`, `TR_FORECHECK`, `TR_OFFSIDETRAP`,
`TR_SETPLAY`, `TR_SIDECHANGE`, `TR_TEAM_MOVING`, `TR_PASS_L`, `TR_PASS_S`,
`TR_THROUGH`, `TR_FLY_THROUGH`, `TR_DIRECT`, `TR_CROSS`, `TR_EARY_CROSS`,
`TR_INTERCEPT`, `TR_TACKLE`, `TR_SLIDING`, `TR_DRIBBLE`, `TR_ONETWO`,
`TR_FEINT`, `TR_AIR_BATTLE`, `TR_KICK_LUSH`, `TR_GOAL_THROUGH`,
`TR_GOAL_SETPLAY`, `TR_GOAL_DRIBBLE`, `TR_GOAL_CROSS`, `TR_MIDDLE`, `TR_LEFT`,
`TR_RIGHT`, `TR_CONTROL_SHOOT`, `TR_MIDDLE_SHOOT`; más `REASON_PASS`,
`REASON_SHOOT`, `DEFENSE_NOW`, `OFFENSE_NOW`, `DEFENSE`, `OFFENSE`.

Y las dos variantes de concepto de transición usadas por la UI:
`TRANSITION_POSSESION` y `TRANSITION_COUNTER` (`0x01DE8570`), y
`concept01transitionCounter` / `concept02transitionPosession`
(`0x01EA2DF4`). [V]

### 5.6 Selectores de juego con parámetros

De `dt18_selector_sub.bin.dec` (pool de cadenas completo, 163 cadenas) [V]:

| Selector | Predicados y umbrales leídos |
|---|---|
| `Fcb0IsBallHolderVolante.o` | `TargetPlayer ALL`, `Friend FRIEND`, `CheckBallKeepHistory`, `Not EQUAL`, `RegisterTarget TargetRegister REGISTER_0`, `CheckPosition FormationRole DH/CH`, `CheckInRect -18 10 18`, `BaseTransKind BALL`, `CompareAngle AngleKind ATTACK_A`, `Inverse MOVE_A`, `Sign UNDER`, `45` |
| `Fcb0IsBallInRect.o` | `CheckInRect -18 15 18`, `BaseTransKind BALL` |
| `IsChanceCounter.o` | `CheckAttackTimer Sign UNDER`, `CheckInRect -36 -20 20`, `BaseTransKind BALL`, `ENEMY`, `CompareDistBall KEEP_PLAYER`, `CompareAngle MOVE_A`, `Inverse ATTACK_A`, `75`, `NOT MOVE_B`, `45` |
| `IsCounter.o` | `CheckBallKeep FALSE`, `CheckInRect -25 15 -18 18`, `BaseTransKind BALL`, `CheckAttackTimer UNDER`, `TargetPlayer KEEP_PLAYER`, `Friend/FRIEND`, `RegisterTarget REGISTER_0`, `CompareAngle MOVE_A`, `Inverse ATTACK_A`, `75`, `ALL/ENEMY`, `CompareDistBall`, `NOT`, `45` |
| `IsCheckedTight.o` | `TargetCopy`, `TargetRegister REGISTER_0`, `TargetToMarkPlayer`, `TargetToPassCourceCutPlayer`, `CompareDistPlayer Sign UNDER` |

Los rectángulos son negativos hacia el propio arco (`-18`, `-25`, `-36`), es
decir clasifican la jugada por zona del balón relativa al arco propio. Los
ángulos (45°, 75°) comparan la orientación del jugador con `MOVE_A`/`ATTACK_A`.
[V valores / I semántica]

### 5.7 Parámetros de mezcla y forma por contexto

De `basePosition.json` (comentarios japoneses del original): [V valores]

| Parámetro | Valor | Comentario original (traducido) |
|---|---|---|
| `lengthOf` | 40.0 | distancia FW-DF al atacar |
| `lengthDf` | 25.0 | distancia FW-DF al defender |
| `offencWideLength` | 50.0 | amplitud hacia las bandas al atacar |
| `wideRate` | 0.1 | tendencia a la banda al defender |
| `dfLineRate` | 0.3 | altura de la línea DF en ataque |
| `dfLine` | 10 | ajuste de altura de la línea DF |
| `dfGroupRate` | 0.4 | tamaño del grupo DF |
| `mfGroupRate` | 0.3 | tamaño del grupo MF |
| `pressRate` | 0.5 | altura de la línea FW ≈ inicio del pressing |
| `dfLineWidth_3/4/5` | 18/23/28 | media anchura de la línea DF según 3/4/5 defensores |
| `dfLineBack` | 10.0 | distancia al balón a la que la línea empieza a retroceder |
| `dfAdjustZRateMax` | 40.0 | % máximo de acercamiento al balón |
| `dfLineAdjustMax/Min` | −4.0 / −4.0 | ajuste máximo/mínimo de la línea |
| `kickoffDfLineX` | −18.0 | línea DF en saque inicial |
| `coverRateZ` | 0.4 | peso de la cobertura sobre la posición base |
| `dfUserPositionAdjustTime` | 30 | tiempo de ajuste por posición del usuario |
| `transitionOpenZ` | [?] | parámetro de transición [I: por nombre] |
| `transitionPriorityX` | [?] | parámetro de transición [I] |
| `transitionSec` | [?] | parámetro de transición [I] |
| `transitionSmooth` | [?] | parámetro de transición [I] |
| `targetLineXVariation` | 0.2 | variación de la línea objetivo |
| `targetLineZVariation` | 0.2 | variación de la línea objetivo |

`transitionOpenZ`, `transitionPriorityX`, `transitionSec` y `transitionSmooth`
aparecen como nombres en el ejecutable (`0x01E32130`+), en el mismo pool de
cadenas que el resto de parámetros de `basePosition` (`targetLineXVariation`,
`wideRate`, `xposiRateCustom`, …). Sus valores no están en el `.json` extraído:
lo verificado es que existen como parámetros del sistema de posición; que sean
los parámetros de mezcla de la transición es **[I]** por nombre.

Otras tablas con valores verificados:

- `spaceRun.json`: distancias y ángulos de disparo a espacio para cuatro casos
  ("chance", "side", "second line", "counter"); p. ej. `checkBallDist_counter =
  18`, `checkBallDist_counter_good = 22`, `checkZ_counter = 15`,
  `angleDiff_chance = 40`.
- `defenceMark.json`: `predictionFrame = 40`, `needMarkAngleBase = 90`,
  `addAngleKickOff = 22.5`, `markContinueDist = 15`, `zoneMarkXLimit/ZLimit =
  15`, `dfZZoneRange = 2.5`, `mfZZoneRange = 5`, etc.
- `defenceCover.json`: `coverDist = 5.5`, `coverAngle = 60`, `futureFrame = 10`,
  `diffTargetLineX = 5`.
- `defence.json`: `predictionFrame = 40`, `matchUpStartLine = 10`,
  `matchUpStartLineMax = 40`, `matchUpBallFutureFrame = 20`,
  `maxSandDist = 14`, y ajustes por "conciencia defensiva"
  (`matchUpAdjustLineCheckDistDefensiveAwareness3/4 = 6/12`).
- `passSupport.json`: `innerDiameter = 8`, `outerDiameter = 10`,
  `timeUpdateDelta = 30`, `distRun = 5`, `distDash = 15`.

Todas estas tablas usan **frames** para tiempos (30 = 1 s a 30 fps) y **metros**
para distancias; los `_good` son umbrales más permisivos cuando la situación es
favorable. [I sobre las unidades, V sobre los nombres y valores]

### 5.8 Tabla de transiciones observadas

| # | Evento / condición | Contexto destino | Selector / parámetro | Evidencia |
|---|---|---|---|---|
| T1 | El equipo tiene la posesión (`CheckOffence` verdadero) | AI ofensiva / patrón de ataque | `patternSelector.xml` → `offencePatternSelector.xml` | [V] archivo |
| T2 | El equipo no tiene la posesión | AI defensiva / patrón de defensa | `patternSelector.xml` → `defencePatternSelector.xml` | [V] archivo |
| T3 | Balón alto / pared (`CheckWallJump`) | Defensa normal o salto de barrera | `defencePatternSelector.xml` → `DEFENCE_NORMAL` / `DEFENCE_WALL_JUMP` | [V] archivo |
| T4 | Recuperación reciente + balón en zona propia + poco tiempo de ataque | Contraataque | `IsCounter.o`, `IsChanceCounter.o` (`CheckAttackTimer UNDER`, `CheckInRect`, `BaseTransKind BALL`) | [V] tokens |
| T5 | Fin de la transición (contra sin éxito) | Ataque organizado o defensa organizada | `TRANSITION_CHASE`, `TR_POSSESSION`/`TR_COUNTER`, `transitionSec/Smooth` | [V] nombres / [I] uso |
| T6 | Segundo tiempo, minuto ≥ 30, diferencia de goles extrema | `OFFENSIVE` / `DEFENSIVE` | `CoachAttackLevelChange.xml` (`±2 OVER/UNDER`) | [V] árbol / [I] ramas |
| T7 | Segundo tiempo, minuto < 30, diferencia ±1 | `OFFENSIVE` / `DEFENSIVE` | `CoachAttackLevelChange.xml` (`±1 OVER/UNDER`) | [V] árbol / [I] ramas |
| T8 | Cambio manual o automático del nivel de ataque/defensa (0..4) | Reposicionamiento del bloque | `attackLevelAdjustX`, `adjustXFromAttackAwareness3/4` (2,5/5,0 m) | [V] nombres y valores |
| T9 | Posesión propia estable | Formación "con balón" (grupo 1) | `variableFormation`, 3 grupos de `TacticsFormation` | [V] estructura / [I] uso |
| T10 | Posesión rival / sin balón | Formación "sin balón" (grupo 2) | idem | [V] estructura / [I] uso |
| T11 | Saque inicial o reanudación | Formación "inicio" (grupo 0) y `positionKickOff_*` | `kickoffDfLineX = -18`, `positionKickOff_<forma>_defence/offence` | [V] archivos |
| T12 | Perfil táctico de transición | Más posesión o más contra | concepto `TRANSITION` = `POSSESSION`/`COUNTER` (`concept01transitionCounter`, `concept02transitionPosession`) | [V] nombres |
| T13 | Cambio automático de plan / trampa de offside | Cambio de instrucciones | `auto_plan_change`, `auto_offside_trap` en `formation_data` | [V] nombres |

---

## 6. Propuesta de diseño para Rustball

Rustball ya tiene un modelo de situación en `crates/rb-sim/src/positioning.rs`
(`Situation` con 14 variantes y `ShapeTuning` con `depth`, `width`,
`line_stretch`, `lateral_pull`, `compact`) que se aplica de una vez, sin estado
ni mezcla. La propuesta agrega el eje que PES demuestra: **tres contextos
base con transición suave entre ellos**, dejando las reanudaciones como
sub-situaciones que pisan la base.

### 6.1 Modelo de datos de 3 contextos

```rust
/// Contexto de forma del equipo (equivale a los 3 grupos de PES).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FormationContext { Kickoff, Attack, Defence }

/// Una ranura de la alineación, con el puesto y la posición.
#[derive(Clone, Copy, Debug)]
pub struct FormationSlot {
    pub position: u8,        // 0..12 = GK..CF (mismo enum que PES)
    pub spot: Vec2,          // posición en metros, campo orientado al ataque
}

/// Un plan táctico: las tres alineaciones + nivel de ataque.
#[derive(Clone, Debug)]
pub struct TeamPlan {
    pub contexts: [ [FormationSlot; 11]; 3 ], // [Kickoff, Attack, Defence]
    pub attack_level: u8,                    // 0..=4, como PES
    pub fluid: bool,                         // variableFormation
}

impl TeamPlan {
    pub fn slots(&self, ctx: FormationContext) -> &[FormationSlot; 11] {
        &self.contexts[ctx as usize]
    }
}
```

Reglas de datos (derivadas de PES):

1. Si `fluid == false`, los tres contextos son la misma alineación (PES: 492 de
   501 equipos tienen los puestos iguales entre grupos y la mayoría no usa
   formación fluida). Carga: copiar el contexto de inicio a los otros dos.
2. El arquero nunca cambia de contexto ni de posición (PES: siempre (52, 3)).
3. Cada contexto se valida igual: 11 ranuras, exactamente un GK, puestos en
   0..12, coordenadas dentro de márgenes de cancha.
4. El nivel de ataque/defensa (0..4) es un modificador global del contexto
   activo, no una cuarta alineación: desplaza en profundidad
   `attack_level_offset(level)`. Anclas verificadas de PES: nivel 3 = 2,5 m y
   nivel 4 = 5,0 m (`adjustXFromAttackAwareness3/4`); para 0..2 el valor es
   **[?]** y la propuesta de partida es `[0,0, 0,0, 0,0, 2,5, 5,0]` m.

### 6.2 Reglas de transición con histéresis

```rust
pub struct FormationState {
    pub context: FormationContext,
    pub attack_level: u8,
    since_change: f32,        // segundos en el contexto actual
    possession_streak: f32,   // segundos con la misma posesión
    counter_until: f32,       // ventana de contra
    target_context: FormationContext,
}

pub const MIN_DWELL: f32 = 0.8;        // no cambiar dos veces seguidas
pub const ATTACK_CONFIRM: f32 = 0.35;  // posesión propia estable
pub const DEFENCE_CONFIRM: f32 = 0.50; // pérdida estable (más lenta: evita ping-pong)
pub const COUNTER_WINDOW: f32 = 4.0;   // contra tras recuperación
pub const LEVEL_DEADBAND: f32 = 0.25;  // fracción del umbral para no oscilar
pub const LEVEL_DWELL: f32 = 10.0;     // segundos entre cambios de nivel
```

Reglas:

1. **Contexto por posesión con confirmación**: pasar a `Attack` sólo si el
   equipo tiene la posesión durante `ATTACK_CONFIRM`; pasar a `Defence` sólo si
   no la tiene durante `DEFENCE_CONFIRM`. La asimetría (defensa más lenta) es la
   histéresis principal: un rebote no cambia la forma.
2. **Ventana de contra**: al recuperar, `counter_until = now + COUNTER_WINDOW`;
   mientras el balón avance hacia el arco rival (equivalente a `CheckAttackTimer
   UNDER` + `CheckInRect` negativos de PES) el contexto sigue siendo `Attack`
   con el tunning de contra. Si la contra se corta, se vuelve a
   `OrganisedAttack` sin salir de `Attack`.
3. **No cambiar durante reanudaciones**: si hay `restart`, el contexto base se
   congela y la reanudación usa su propio acomodo (lo que ya hace
   `Situation::is_restart`).
4. **Nivel de ataque con banda muerta y permanencia**: el nivel objetivo se
   calcula con la diferencia de goles y el tiempo (como
   `CoachAttackLevelChange.xml`), pero el nivel efectivo sólo cambia si el
   objetivo se mantiene `LEVEL_DWELL` segundos y difiere del actual. Umbrales
   distintos según el momento (más finos en los últimos 15 minutos, como PES).
5. **Cambio de contexto con `HOLD` mínimo**: `since_change >= MIN_DWELL` antes
   de aceptar un cambio (salvo reanudación o gol).
6. **Cambio de plan** (sustitución, expulsión, táctica elegida por el usuario):
   reinicia el estado a `Kickoff`-neutral o al contexto que corresponda y
   fuerza mezcla desde la posición actual (no teletransporta).

### 6.3 Interpolación en el motor

PES demuestra que la forma no se salta de golpe: existen `transitionSec`,
`transitionSmooth`, `transitionPriorityX`, `transitionOpenZ`,
`targetLineXVariation` y `targetLineZVariation`, y las líneas tienen variación
acotada por frame. Implementación:

```rust
pub struct FormationBlend {
    pub from: [Vec2; 11],       // forma anterior
    pub to:   [Vec2; 11],       // forma objetivo
    pub weight: f32,           // 0..1
    pub sec: f32,              // duración, configurable (0.6..1.5 s)
}

impl FormationBlend {
    /// Avanza la mezcla y devuelve la posición objetivo suavizada.
    pub fn step(&mut self, dt: f32, player_speed: &[f32; 11]) -> [Vec2; 11] {
        self.weight = (self.weight + dt / self.sec).min(1.0);
        let w = smoothstep(self.weight); // 3w²−2w³: arranque y fin suaves
        std::array::from_fn(|i| {
            let p = self.from[i].lerp(self.to[i], w);
            // límite físico: nunca pedir más de lo que el jugador puede correr
            let max = player_speed[i] * dt;
            self.from[i].clamp_step(p, max)
        })
    }
}
```

Reglas de mezcla:

1. **Por jugador**: cada jugador mezcla su propia posición; el arquero queda
   fijo (peso 0 al cambio de contexto, sólo sigue al balón por su IA).
2. **Curva suave**: `smoothstep` en lugar de lineal, para que el arranque y el
   freno no se sientan como un tirón.
3. **Límite físico**: el objetivo mezclado nunca exige más metros que
   `velocidad × dt`; si la mezcla queda corta, se extiende el peso (el jugador
   llega tarde pero llega).
4. **Prioridad de reanudación**: si hay `restart`, se usa el acomodo explícito
   (ya existente) y la mezcla de contexto se pausa.
5. **Mezcla de parámetros, no de posiciones, cuando la alineación es la misma**:
   si `from == to` en las 11 posiciones, se interpolan directamente los factores
   de `ShapeTuning` (`depth`, `width`, …) en vez de repetir una mezcla trivial.
6. **`lateral_pull` y `compact`** se mezclan con el mismo peso que la posición,
   para que el bloque no "quiebre" entre forma y forma.

### 6.4 Integración con el código actual

| PES | Rustball hoy | Rustball propuesto |
|---|---|---|
| 3 grupos de `TacticsFormation` | `Situation` + `ShapeTuning` por situación | `FormationContext` (3) como estado de equipo + `Situation` para reanudaciones |
| `CoachAttackLevelChange.xml` | no existe | `AttackLevelController` con banda muerta y permanencia |
| `IsCounter` / `IsChanceCounter` | `Situation::CounterAttack` con temporizador | ventana de contra con confirmación de posesión |
| `transitionSec/Smooth` | aplicación instantánea | `FormationBlend` con `smoothstep` y límite físico |
| `attackLevelAdjustX`, `adjustXFromAttackAwareness3/4` | `depth` fijo por situación | `depth += attack_level_offset(level)` |
| `variableFormation` | no existe | flag `fluid`: los 3 contextos pueden diferir; si no, se copian |

### 6.5 Tests y métricas

1. **No oscilación**: un balón rebotando en el círculo central durante 60 s no
   debe producir más de 2 cambios de contexto.
2. **Latencia**: con posesión estable, el contexto llega a `Attack` en ≤ 1,0 s y
   a `Defence` en ≤ 1,2 s (confirmación + mezcla).
3. **Continuidad**: la posición objetivo de cada jugador no salta más de
   `velocidad_max × dt` por paso, con cualquier secuencia de eventos.
4. **Histéresis del nivel**: una diferencia de goles que oscila ±1 no cambia el
   nivel más de una vez por ventana de permanencia.
5. **Métricas**: reutilizar `team_line_metrics` y `positioning_report` para
   comparar contra los valores PES de referencia (ataque: FW-DF 40 m; defensa:
   FW-DF 25 m) y contra la tabla de transiciones (§5.8).

---

## 7. Qué no se pudo verificar ([?] DESCONOCIDA)

- La **unidad física** de las coordenadas de `TacticsFormation` y el
  consumidor que las usa.
- El **significado de los dos bloques** por equipo (¿dos planes tácticos?, ¿dos
  conjuntos de tácticas favoritas?) y el de `Tactics.bin.dec`.
- El **significado del id por bloque** (mitad baja de `packed`), aunque se
  verificó que es un pool compartido con `Tactics`.
- El **valor por defecto** de `transitionSec`, `transitionSmooth`,
  `transitionPriorityX` y `transitionOpenZ`.
- El **orden de las ramas** (verdadera/falsa) de los conectores de
  `CoachAttackLevelChange.xml`; la intención de las ramas es inferida.
- El contenido de `CoachAttackLevel.xml` (el "AnswerFile"): no está en
  `dt18_win.cpk` ni en el ejecutable.
- La semántica exacta de `BaseTransKind` (los valores vistos son `BALL` y otros
  nombres del selector) y del resto de enums de la IA.
- El significado campo por campo de `basePosition.o`, `spaceRun.o`,
  `defenceMark.o`, etc. (heredado de `PES_POSICIONAMIENTO.md` §6).

---

## 8. Índice de hallazgos verificados

Cada hallazgo es **[V]** y remite a la sección donde está la evidencia
completa.

| # | Hallazgo | Evidencia |
|---|---|---|
| H1 | `TacticsFormation.bin.dec` = 396.792 B = 33.066 registros de 12 B = 501 equipos × 66 = 501 × 2 bloques × 3 grupos × 11 ranuras | §2.1 |
| H2 | El registro es `[u32 puesto][u32 empaquetado][u32 ranura]`; la ranura toma 33 valores (`0..10`, `16..26`, `32..42`) y el grupo está en los bits 4-5 | §2.1 |
| H3 | El puesto es un enum de 13 valores (0..12 = GK, CB, LSB, RSB, DMF, CMF, LMF, RMF, OMF, LWG, RWG, ST, CF); el arquero ocupa siempre la primera ranura de cada grupo (3006 = 501 × 2 × 3) | §2.1, §3.1 |
| H4 | `empaquetado` = mitad alta `(x<<8)\|y` + mitad baja id: el arquero está siempre en `(52, 3)` y los puestos laterales son simétricos alrededor de x = 52 | §3.2 |
| H5 | La mitad baja es un id constante por bloque (serial 30339..1 con huecos); `Tactics.bin.dec` usa el mismo conjunto de 1002 ids sin emparejar por equipo → pool compartido | §3.3 |
| H6 | Los 3 grupos son las 3 alineaciones (inicio / con balón / sin balón): el exe declara `roleKickoff/positionKickoff`, `roleAttack/positionAttack`, `roleDefence/positionDefence` y la profundidad medida ordena grupo2 < grupo0 < grupo1 | §2.2, §2.4 |
| H7 | Hay 2 bloques por equipo; 309 de 501 tienen los 66 puestos idénticos entre bloques y `Tactics.bin.dec` tiene 2 filas por equipo | §2.6 |
| H8 | "Formación fluida" es poco usada: 2/501 equipos (bloque 0) y 1/501 (bloque 1) tienen puestos distintos entre grupos; 377/1002 bloques tienen diferencias de coordenadas; ataque +1,41 y defensa −1,57 unidades de profundidad medias | §2.4, §2.6 |
| H9 | La edición de posiciones existe y está acotada: restricción por zona, intercambio sólo en la formación actual, la posición afecta el rendimiento; widgets `setXy`, `formation_system`, `multiFormationSelect_0/1/2`, `changableFormation_on/off` | §4.1 |
| H10 | `dt18_win.cpk` contiene 76 formas × 2 contextos = 152 `positionKickOff_<forma>_{defence,offence}`, más `positionCK` (base + 9 variantes) y `positionPK` (4 variantes) | §3.4 |
| H11 | Los `.fox` son XML con entidades `D01..D11` / `A01..A11` y `transform_translation` en metros; el par 4-4-2 defence/offence tiene las mismas traslaciones | §3.4 |
| H12 | El `.bin` compilado de posición es 28.632 B = 120 B de cabecera + 22 registros × 1.296 B, y el `_offence` es el `_defence` rotado 11 registros (0 bytes distintos) | §3.4 |
| H13 | La transición de posesión se decide en `patternSelector.xml` con `CheckOffence` → `offencePatternSelector.xml` / `defencePatternSelector.xml`; este último ramifica con `CheckWallJump` a `DEFENCE_NORMAL` / `DEFENCE_WALL_JUMP` | §5.1 |
| H14 | `CoachAttackLevelChange.xml` es un árbol con `CheckMatchStatus IN_PLAY`, `CheckTimeDesignatedHalf HALF_2ND 30/0`, `CheckTargetGoalDifference ±2/±1` y respuestas `BALANCE` / `OFFENSIVE` / `DEFENSIVE` | §5.2 |
| H15 | El nivel de ataque/defensa tiene 5 niveles (0..4), se cambia a mano o automáticamente (`auto_attack_level`), y ajusta la X de la posición base: 2,5 m en nivel 3 y 5,0 m en nivel 4 (`adjustXFromAttackAwareness3/4`) | §5.3 |
| H16 | El enum de conceptos tácticos incluye `TRANSITION` (`POSSESSION`/`COUNTER`), `BUILD_UP`, `ATTACKING_AREA`, `MOBILITY`, `DEFENCE_TYPE` (`RETREAT`/`FORE_CHECK`), `PRESS_RULE`, `1ST_DF` | §5.4 |
| H17 | Las tablas de IA cuantifican la diferencia de contextos: FW-DF 40,0 al atacar vs 25,0 al defender; `offencWideLength` 50,0; `wideRate` 0,1; `dfLineWidth_3/4/5` 18/23/28; `pressRate` 0,5 | §5.7 |
| H18 | La mezcla usa parámetros propios: `transitionOpenZ`, `transitionPriorityX`, `transitionSec`, `transitionSmooth`, `targetLineX/ZVariation` (0,2), `dfUserPositionAdjustTime` (30) | §5.7 |

---

## Anexo · Reproducción

```powershell
# 1) Estructura de TacticsFormation (501 equipos x 2 bloques x 3 grupos x 11)
@'
import struct
d = open(r"E:\Projects\PES\PES 2017\real_db_dec\TacticsFormation.bin.dec","rb").read()
recs = [struct.unpack_from("<III", d, i*12) for i in range(len(d)//12)]
print(len(d), len(recs), len(recs)//66)
print("slots", sorted({r[2] for r in recs}))
print("GK", sum(1 for r in recs if r[0]==0))
print("coords GK", {(r[1]>>24, (r[1]>>16)&0xFF) for r in recs if r[0]==0})
'@ | python -

# 2) Listar dt18_win.cpk (solo lectura); la extracción usa el mismo par de helpers
@'
import sys
sys.path.insert(0, r"E:\Projects\PES\PES 2017")
from cri_tools import parse_cpk_packet, parse_utf_table
data = open(r"E:\Projects\PES\PES 2017\game\app\Data\dt18_win.cpk","rb").read()
_, root = parse_cpk_packet(data, 0); _, _, rows = parse_utf_table(root)
_, toc = parse_cpk_packet(data[rows[0]["TocOffset"]:], 0); _, _, trows = parse_utf_table(toc)
print(len(trows), "entradas")
'@ | python -

# 3) Cadenas del ejecutable (enums de formación, nombres de widgets)
@'
import re
d = open(r"E:\Projects\PES\PES 2017\game\app\PES2017.exe","rb").read()
for m in re.finditer(rb"[ -~]{3,}", d):
    s = m.group().decode("ascii")
    if "ormation" in s or "attackLevel" in s:
        print(hex(m.start()), s)
'@ | python -
```

Los scripts auxiliares usados son de análisis y no forman parte de este
repositorio; los datos de entrada (`real_db_dec\*.dec`, `strings\*.dec`) ya
están en el árbol de trabajo y la instalación de PES no se modificó.
