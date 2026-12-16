# PES 2017 · Habilidades del jugador → IA sin balón y estrategia de equipo

Investigación de ingeniería inversa sobre la instalación local de **PES 2017 (PC)**
(`E:\Projects\PES\PES 2017`) para entender **cómo las habilidades del jugador
modulan la IA sin balón** y **cómo las instrucciones de equipo** cambian ese
comportamiento. El objetivo final es una tabla accionable para Rustball.

**Regla legal aplicada:** no se copian imágenes, textos, audio ni código de
Konami. Se citan nombres cortos de atributos, módulos y parámetros internos como
identificadores técnicos.

**Método (leanrea):** inventario barato primero (`file`/TOC del CPK), después
extracción del texto de configuración del `dt18_win.cpk` y correlación
estadística entre tablas de datos decodificadas. Todo el análisis es estático:
no se ejecutó el juego.

## Leyenda de estado

| Marca | Significado |
|---|---|
| **[V] VERIFICADA** | Leído en bytes reales, en texto de configuración del juego o medido con correlación perfecta sobre miles de registros. Se cita ruta/offset. |
| **[I] INFERIDA** | Conclusión razonada a partir de la evidencia, sin confirmación directa del consumidor. |
| **[DESC] DESCONOCIDA** | Se buscó y no se encontró, o no hay forma de confirmarlo con las herramientas disponibles. No significa "no existe". |

Las rutas son relativas a `E:\Projects\PES\PES 2017\` salvo las de Rustball,
que son relativas a `rustball\`.

---

## 0. Resumen ejecutivo

1. **La IA de PES 2017 no ramifica por habilidad: la habilidad escala
   parámetros.** Los cinco selectores decodificados
   (`dt18_selector_match/player/sub/pad`) no contienen ni un token que consulte
   un atributo: sus condiciones son situación (balón, rectángulo, ángulo,
   tiempo, rol de formación, botón, flags de arquero) **[V]**.
2. **Los ganchos habilidad→IA están en los JSON de parámetros**, con nombres
   propios: `adjustXFromAttackAwareness3/4` (ATK Awareness),
   `matchUpLimitDistDefensiveAwareness0/1` y
   `matchUpAdjustLineCheckDistDefensiveAwareness3/4` (DEF Awareness),
   `upperConnectionParam`/`lowerConnectionParam` (Teamwork), "パス能力" (pass
   ability), "パラメータ" (duelos) **[V]**.
3. **El registro `Player.bin` quedó mapeado.** Es un bitfield LSB-first de 52 B:
   23 stats de 6 bits codificados como `valor−40`, edad, puesto, altura, peso,
   nacionalidad, pie, forma, pie malo y resistencia a lesiones **[V]**. La
   conclusión previa "los stats están empaquetados en bits" queda confirmada y
   se reemplaza por el layout concreto.
4. **El nivel de CPU no es la dificultad de la UI solamente: es un interruptor
   de comportamientos de IA.** `cpuLevel.json` habilita/deshabilita marcaje,
   presión, doble marcaje, desmarques, contra, ruptura de línea y diagonales, y
   agrega retardos de reacción por nivel **[V]**.
5. **Las instrucciones de equipo entran por dos vías:** los sliders del Game
   Plan (8 sliders + estilos + marcaje, con 5 niveles de Attack/Defence Level
   declarados en el texto) **[V]**, y los parámetros del `dt18` que los consumen
   (`pressRate`, `dfLineRate`, `wideRate`, `adjustSandDist`, …) **[V]/[I]**.

---

## 1. Fuentes y método

| Fuente | Qué se usó |
|---|---|
| `game\app\Data\dt18_win.cpk` (13.431.440 B, 415 entradas) | Los `*.json` y `*.xml` de configuración de IA son **texto plano** dentro del CPK; se extrajeron 49 a un directorio temporal y se convirtieron de Shift-JIS a UTF-8 para su lectura. Los `*.bin` son WESYS comprimidos. |
| `real_db_dec\*.bin.dec` | Tablas pesdb decodificadas: `Player.bin.dec`, `dt18_constant_*.bin.dec`, `dt18_selector_*.bin.dec`, `Tactics.bin.dec`, `TacticsFormation.bin.dec`, `Team.bin.dec`. |
| `edit-dec\data.dat` (5.266.180 B) | EDIT descifrado del juego. Su layout de jugador está documentado en `build_edit.py` (`PLAYER_ENTRY=188`, `PLAYER_DATA=116`, `STAT_FIELDS`, `PLAYER_REGION=(0x78,0x3C3E58)`); se usó como **verdad de referencia** para mapear `Player.bin`. |
| `strings\eng_all.str.dec` | Nombres de atributos, ayudas de la UI, habilidades, estilos COM e instrucciones de equipo. |
| `base_players.json`, `soccerwiki.json`, `player_details.json` | Edad/puesto y altura/peso/nombre para validar los campos mapeados. |
| Docs previos | `PES_INTELIGENCIA.md`, `PES_INTELIGENCIA_2.md`, `PES_POSICIONAMIENTO.md`, `ESTRATEGIAS.md`. Esta investigación confirma unos hallazgos y corrige otros. |

Método de mapeo de `Player.bin`: para cada entrada del EDIT (188 B) se lee su
valor de campo conocido, se busca el registro de `Player.bin` con el mismo
`player id` (12.333/12.333 coinciden) y se prueba **cada ventana de bits**
`(offset, ancho)` de los primeros 52 B del registro calculando la correlación de
Pearson con ese valor. Una ventana con `|r| = 1.000` sobre miles de registros es
un campo (o una transformación lineal exacta de él).

---

## 2. Inventario de atributos y habilidades

### 2.1 Lista de atributos de la localización

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| A1 | El bloque contiguo de etiquetas de atributos en inglés tiene **58 entradas (≈52 nombres únicos)**: `Attack, Defence, Body Balance, Stamina, Dribble speed, Header, Jump, Swerve, Tenacity, Teamwork, Weak Foot Usage, Weak Foot Accuracy, Form, Speed, Explosive Power, Kicking Power, Place Kicking, ATK Awareness, DEF Awareness, Attacking Prowess, Defensive Prowess, Goalkeeping, Ball Control, Finishing, Ball Winning, Controlled Spin, Saving, Injury Resistance, Scoring Instinct, Ball Retention, Elusiveness, Final Ball, Vision, Penetration, Work Rate, Intercepting, Physical Strength, Strength in the Air, Long-ball Accuracy, Speed & Agility, Handling High Balls, 1-on-1, Outfield Skills, Consistency, Corner Kick, Penalties, Combined Ability, Lofted Pass, Low Pass, Body Control, Physical Contact`. | [V] | `strings\eng_all.str.dec` offsets 59.872–60.580 |
| A2 | La ayuda en juego documenta el significado y el rango de varios: `<Catching>` "más alto = ataja tiros más potentes"; `<Clearing>` despeje a zonas seguras; `<Coverage>` cobertura del arco y tamaño del área de ataje; `<Stamina>` resistencia; `<Weak Foot Usage>` **máximo 4**; `<Weak Foot Accuracy>` **máximo 4**; `<Form>` **máximo 8**; `<Injury Resistance>` **máximo 3**; `<Physical Contact>` sostener rivales y mantener equilibrio. | [V] | `strings\eng_all.str.dec` ≈111.500–112.700 |
| A3 | La pantalla de detalle agrupa los valores en categorías `DEF`, `SPD`, `TEC`, `PHY` (y `PAS`, `SHT`, `DRI` para el que tiene el balón). | [V] | `strings\eng_all.str.dec` 116.108–116.497 |
| A4 | Las "Habilidades de jugador" (Player Skills) son un catálogo aparte: `Cut Behind & Turn, Scotch Move, Fighting Spirit, Heading, Heel Trick, Rabona, Low Lofted Pass, Malicia, Acrobatic Clear, …` y los arquetipos COM: `Anchor Man, Long Range Drive, Extra Frontman, Track Back, Knuckle Shot, GK Long Throw, Speeding Bullet, Long Ball Expert, Scissors Feint, Marseille Turn, Sombrero, Precise Touch, Acrobatic Finishing, First-time Shot, One-touch Pass, Weighted Pass, Pinpoint Crossing, Outside Curler, Low Punt Trajectory, Captaincy`. | [V] etiquetas | `strings\eng_all.str.dec` 33.405–33.979 y bloque `Player Skills`; `ESTRATEGIAS.md` §3.9 |
| A5 | Los **estilos COM** son arquetipos de comportamiento por jugador (cazagoles, señuelo, hombre de área, creador, extremo, diez clásico, destructor, lateral ofensivo/defensivo, arquero ofensivo/defensivo, …) y se guardan en el módulo `playStyle.o` (1.872 B, el mayor de `dt18_constant_player.bin.dec`). | [V] existencia y tamaño / [DESC] el mapa estilo→parámetro | `real_db_dec\dt18_constant_player.bin.dec` pool de nombres en [0x1A0,0x350); `ESTRATEGIAS.md` §3.9 |
| A6 | Además de los stats numéricos hay **modificadores de habilidad**: "Estilos de juego" y "Estilos de juego COM (con el balón)" se describen como modificadores, distintos de las Player Skills. | [V] etiquetas / [DESC] efecto | `ESTRATEGIAS.md` §3.9 |

### 2.2 Qué se guarda realmente en el registro de jugador

La tabla `Player.bin` guarda, por jugador, **23 stats numéricos** (más los campos
auxiliares de §3). No guarda los ≈52 nombres únicos de A1: la lista de la UI es más
grande que el conjunto editable. Los stats mapeados son exactamente los que el
editor del juego (y por tanto el EDIT) expone:

`att, def, gk, dri, fin, lowpass, lofted, header, swerve, catching, clearing,
reflexes, bodyctrl, phys, kick, explos, ballctrl, ballwin, jump, coverage,
placekick, stamina, speed` **[V]** (offsets en §3).

> **[I]** Los atributos y habilidades restantes (A1/A4/A5) deben vivir en los
> 203 bits de la cabecera que quedaron sin mapear (§3) o en estructuras anexas,
> porque el EDIT sólo serializa los 23 stats y por eso el método de correlación
> no puede encontrarlos: no hay verdad de referencia para ellos.

---

## 3. Layout del registro `Player.bin` (192 B)

Estructura del registro:

| Rango | Contenido | Estado |
|---|---|---|
| `+0x00`, `+0x04` | dos `u16` con valores 0..~5.000 (los `u16` de `+0x02`/`+0x06` son siempre 0) | [DESC] |
| `+0x08` | `u32` player id | [V] |
| `+0x0C..+0x33` | cabecera empaquetada en bits (LSB-first) | [V] estructura / parcial |
| `+0x34` | nombre japonés (UTF-8, 46 B) | [V] |
| `+0x62` | nombre corto en inglés (46 B) | [V] |
| `+0x90` | nombre completo en inglés (48 B) | [V] |

Campos mapeados de la cabecera (bit 0 = LSB del byte `+0x00`):

| Campo | Byte.bit | Ancho | Codificación | Cómo se verificó |
|---|---|---|---|---|
| nacionalidad | `0x0C.0` | 9 | id de nación | coincidencia exacta 100 % con `u16@0x0A` del EDIT |
| altura | `0x0E.2` | 7 | cm | r = 1.00 con altura del EDIT |
| peso | `0x0F.1` | 7 | kg | r = 1.00 |
| place kicking | `0x10.7` | 6 | stat − 40 | r = 1.00 |
| low pass | `0x11.5` | 6 | stat − 40 | r = 1.00 |
| clearing (GK) | `0x12.3` | 6 | stat − 40 | r = 1.00 |
| defence | `0x13.1` | 6 | stat − 40 | r = 1.00 |
| ball control | `0x14.0` | 6 | stat − 40 | r = 1.00 |
| header | `0x14.6` | 6 | stat − 40 | r = 1.00 |
| jump | `0x15.4` | 6 | stat − 40 | r = 1.00 |
| catching (GK) | `0x16.2` | 6 | stat − 40 | r = 1.00 |
| coverage (GK) | `0x17.0` | 6 | stat − 40 | r = 1.00 |
| speed | `0x18.0` | 6 | stat − 40 | r = 1.00 |
| ball winning | `0x18.6` | 6 | stat − 40 | r = 1.00 |
| finishing | `0x19.4` | 6 | stat − 40 | r = 1.00 |
| reflexes (GK) | `0x1A.2` | 6 | stat − 40 | r = 1.00 |
| goalkeeping | `0x1B.0` | 6 | stat − 40 | r = 1.00 (un 7º bit nunca se usa) |
| swerve | `0x1C.0` | 6 | stat − 40 | r = 1.00 |
| stamina | `0x1C.6` | 6 | stat − 40 | r = 1.00 |
| explosive power | `0x1D.4` | 6 | stat − 40 | r = 1.00 |
| dribble speed | `0x1E.2` | 6 | stat − 40 | r = 1.00 |
| kicking power | `0x1F.0` | 6 | stat − 40 | r = 1.00 |
| attack | `0x20.0` | 6 | stat − 40 | r = 1.00 |
| body control | `0x20.6` | 6 | stat − 40 | r = 1.00 |
| physical strength | `0x21.4` | 6 | stat − 40 | r = 1.00 |
| lofted pass | `0x22.2` | 6 | stat − 40 | r = 1.00 |
| edad | `0x23.0` | 6 | edad − 15 | r = 1.00 con `base_players.json` |
| puesto | `0x25.1` | 4 | 0..12 | r = 1.00 |
| forma | `0x25.4` | 3 | 0..7 (UI 1..8) | r = 1.00 |
| pie malo (uso) | `0x27.6` | 2 | 0..3 (UI 1..4) | r = 1.00 |
| resistencia a lesión | `0x28.2` | 2 | 0..3 | r = 1.00 |
| pie malo (precisión) | `0x28.6` | 2 | 0..3 (UI 1..4) | r = 1.00 |
| pie hábil | `0x2E.6` | 1 | 1 = zurdo | r = 1.00 |

Rangos de bits sin mapear (no se encontró correlación con ningún campo conocido
del EDIT): `0–63` (salvo el id de `+0x08`), `105–113`, `128–134`, `159`,
`190–191`, `223`, `254–255`, `286–296`, `304–317`, `320–321`, `324–325`,
`328–373`, `375–415` → **203 bits de los 416 de la cabecera [DESC]** (181 bits
están mapeados y 32 son el id).
Ahí deben estar las habilidades especiales, el estilo COM, la grilla de puestos
(y lo que PES no expone en el editor).

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| P1 | `Player.bin` son 12.333 registros de 192 B (2.367.936 B exactos); el id está en `+0x08` y los tres nombres en `+0x34`, `+0x62` y `+0x90`. | [V] | `real_db_dec\Player.bin.dec`; coincide con `base_players.json` (12.333 ids) |
| P2 | La cabecera de 52 B es un **bitfield LSB-first** (no bytes de atributos): la edad es un campo de 6 bits en `0x23.0` = `edad−15` y el puesto 4 bits en `0x25.1`. | [V] | correlación r=1.00 sobre 12.333 filas contra `base_players.json` |
| P3 | Los 23 stats son campos de 6 bits consecutivos con huecos y **orden propio** (no el del EDIT), codificados como `valor − 40` (mín. 40, máx. 98 en el EDIT → 0..58). | [V] | diferencia `EDIT − Player.bin` = 40 constante para `att` y `speed` |
| P4 | El EDIT y `Player.bin` serializan **el mismo modelo con layouts distintos**: la edad está en `0x20.0` del EDIT y en `0x23.0` de `Player.bin`; el puesto en `0x20.6` vs `0x25.1`; la altura en el byte `0x0C` vs bits `0x0E.2`. | [V] | `build_edit.py` L202–233 + correlación de esta sesión |
| P5 | El perfil por puesto valida la semántica: `gk`, `catching`, `clearing`, `reflexes` y `coverage` son ~73 en arqueros y 40 en el resto; `def`/`ballwin` máximos en CB; `att`/`fin` máximos en CF; `speed`/`explos`/`dri` en extremos; `phys` correlaciona con el peso (r=+0.54); `jump`/`header` con la altura (r≈+0.25/+0.39). | [V] medias por puesto / [I] nombre exacto de cada stat | `Player.bin.dec` decodificado + `base_players.json` |

> **Nota sobre nombres:** los identificadores `att`, `def`, `gk`, … son las
> claves que usa el editor documentado en `build_edit.py`. Que existan esos 23
> campos está **[V]**; la atribución de cada nombre a una etiqueta concreta de
> A1 es **[I]** salvo para los de arquero, que el perfil por puesto confirma.

---

## 4. Cómo entra la habilidad en la IA sin balón

### 4.1 Los selectores no miran habilidades

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| S1 | Los 5 selectores decodificados (`dt18_selector_match`, `_player`, `_sub`, `_pad`) contienen **0 tokens** de habilidad/parámetro de jugador. Todos sus predicados son situacionales: `CheckMatchStatus`, `CheckSetplayKind`, `CheckInRect`, `CompareDistBall`, `CompareDistPlayer`, `CompareAngle`, `CheckAttackTimer`, `CheckBallKeep`, `CheckBallKeepHistory`, `CheckBallSpeed`, `CheckFutureBallPosGoalKeeper`, `CheckGoalKeeperFlag`, `CheckPassTarget`, `FormationRole`, `BaseTransKind`, `CheckButton*`, `Axis`, `Target*`. | [V] (negativo) | `real_db_dec\dt18_selector_*.bin.dec`, pools de strings en §A.1; ver también `PES_POSICIONAMIENTO.md` §2.3 |
| S2 | Lo mismo vale para los XML fuente de los selectores: los nombres de función y argumento son de situación (`CheckBallDist`, `CheckBallKeepHistory`, `CheckFutureBallPosGoalKeeper`, `CheckShootInFrame`, `RestartKind`, `PassKind`, …). Ningún `<Func>` recibe un atributo de jugador. | [V] (negativo) | `defenceGkAI/Auto/AutoPk.xml`, `offenceGk.xml`, `offenceSetPlayKeepBall.xml`, `patternSelector.xml`, `defencePatternSelector.xml`, `offencePatternSelector.xml`, `burst.xml`, `defence.xml`, `shoot.xml`, `moveSpeed.xml`, `moveKind.xml`, `dribbleKind.xml` en `dt18_win.cpk` |
| S3 | El arquero automático decide por situación del balón: velocidad, posición futura, eje (`PARALLEL/VERTICAL/UPSIDE`), flag (`CATCH/BLOCK`), tipo de reanudación. No hay una condición de "habilidad del arquero". | [V] | `dt18_selector_player.bin.dec` + `defenceGkAuto.xml`/`defenceGkAutoPk.xml` |

**Consecuencia [I]:** en PES 2017 la habilidad no cambia *qué regla* se evalúa,
sino *cuánto* pesa cada regla: los números que consumen los selectores y los
módulos de posición vienen de parámetros que sí dependen del jugador.

### 4.2 Ganchos de habilidad con nombre propio en los parámetros

Los nombres siguientes están leídos literalmente de los JSON de configuración
del `dt18_win.cpk` (comentarios en japonés incluidos).

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| S4 | **ATK Awareness** modula la posición base ofensiva en X: `adjustXFromAttackAwareness3 : 2.5` y `adjustXFromAttackAwareness4 : 5.0`, con el comentario «攻撃意識によって基本ポジションのX座標を上げる» ("subir la X de la posición base según el ataque awareness"). Los sufijos 3/4 sugieren una escala de niveles 0..4. | [V] nombre y valores / [I] escala de 5 niveles | `basePosition.json` L297–299 (UTF-8: L593–597) |
| S5 | **DEF Awareness** modula la distancia de emparejamiento (quién va a presionar): `matchUpLimitDistDefensiveAwareness0 : 5.0`, `…1 : 8.0` («守備意識が低い場合マッチアップを行なわない距離»: distancia a la que NO se empareja si la conciencia defensiva es baja) y `matchUpAdjustLineCheckDistDefensiveAwareness3 : 6.0`, `…4 : 12.0` («守備意識が高い場合マッチアップ可能な距離を伸ばす»: si es alta, se extiende la distancia). | [V] nombres y valores / [I] escala 0..4 | `defence.json` L191–203 (UTF-8: L1412–1424) |
| S6 | **Teamwork (連携パラ)** define umbrales: `upperConnectionParam : 70.0`, `lowerConnectionParam : 50.0` con comentario «連携パラが反映する範囲» (rango en el que se refleja el parámetro de conexión) y `maxWaitTime` (30 s en `basePosition`/`defence`, 60 s en `passSupport`): cuánto se puede retrasar la cobertura o el apoyo por ese parámetro. Los umbrales 70/50 sólo tienen sentido sobre una escala 0–99. | [V] nombres, valores y comentarios / [I] que se trate del atributo Teamwork | `basePosition.json` L573–587; `defence.json` L227–239; `passSupport.json` L89–97 |
| S7 | El **parámetro de presión** (instrucción de equipo) ajusta el doble marcaje y la reacción al regate: `adjustSandDist : 10.0` («プレスパラメータによる距離調整») y `adjustDribbleWaitTimer : 10.0` («プレスパラメータによるドリブルに対する反応時間調整»). | [V] | `defence.json` L213–219 (UTF-8 L1434–1442) |
| S8 | La **capacidad de pase** ensancha el cono de apoyo del pase: dos comentarios «↑をパス能力に応じて広げるときの最大値» ("valor máximo al expandir según la capacidad de pase") y «パス能力に応じて加算» ("se suma según la capacidad de pase"). | [V] comentario / [I] qué campo exacto consume | `ballplayerPass.json` L111, L151, L275 |
| S9 | Los **duelos** se resuelven con un "parámetro" del jugador: `paramDiffMax : 20.0`, `adjustRateHighFromParam : 0.125`, `adjustRateFromParam : 0.25`, `adjustRateFromPosition : 0.2`, `firstContactMargin : 10`. Es decir, la diferencia de parámetros entre dos jugadores ajusta la probabilidad de ganar el choque (hasta 25 % por parámetro y 12,5 % extra en el rango alto). | [V] nombres y valores / [I] que "param" sea el stat físico del jugador | `pairAnime.json` L41–55 |
| S10 | La **estamina** se modela por desgaste: `defenceTired:1`, `dribbleTired:2`, `speedTired:1`, `contactTired:5`, `jostleTired:2`, `dashTired:5`, `metabolism:10`. Cada acción tiene un peso distinto; el atributo Stamina del jugador debe escalar esos pesos. | [V] pesos / [I] el escalado por atributo | `stamina.json` L1–33 |
| S11 | El **espacio y la ruptura de línea** usan umbrales duplicados "normal" y `_good`: `checkBallDist_chance 12/15`, `angleDiff_chance 40/100`, `checkCrossPointDist0_chance 5/2`, `chanceScore 100/90`, `checkZ 22/28`, `checkBallDist 30/35`, `checkLastLineDist 7/10`, `angleDiff 60/100`, … | [V] nombres y valores / [DESC] qué activa la variante `_good` | `spaceRun.json`, `lineBreak.json` |
| S12 | La posición base del bloque sin balón depende de las instrucciones del equipo: `pressRate : 0.5` («FWラインの高さ調整≒プレス開始位置»), `dfLineRate : 0.3`, `dfLine : 10`, `wideRate : 0.1`, `dfLineWidth_3/4/5 : 18/23/28`, `dfLineCloseRate : 0.7`, `dfAdjustZRateMax : 40.0`. | [V] nombres y comentarios | `basePosition.json` L101–158 |
| S13 | La compactación y la línea también son parámetros: `adjustXCompactFW : 0.5`, `adjustZCompact : 1.0`, `adjustZMinCompact : 0.5` («コンパクトネスパラに対して…»: ajuste por el parámetro de compacidad). | [V] | `basePosition.json` L304–311 |
| S14 | La defensa tiene su propio modelo de decisión: `predictionFrame : 40` (futuro evaluado), `matchUpStartLine : 10`, `matchUpStartLineMax : 40`, `matchUpBallFutureFrame : 20`, límites por grupo (`matchUpDfXLimit/MfXLimit/FwXLimit`), `matchUpZLimit : 5`, conteos de emparejamiento por zona de formación (`matchUpCountOverTop*`, `matchUpCountTopToMid*`, `matchUpCountMidToLastDefault`). | [V] | `defence.json` L1–60 y L1–117 |
| S15 | El marcaje tiene parámetros propios: `needMarkAngleBase : 90`, `addAngleKickOff : 22.5`, `needMarkDistGKShort : 40`, `keepDistForGap : 5`, `gapDist : 3`, `targetLastDistForGap : 30`, `markContinueDist : 15`, `zoneMarkXLimit/ZLimit : 15`, `releaseCheckTarget*`, `dfZZoneRange : 2.5`, `mfZZoneRange : 5`, `zoneFrontXMf : 10`. | [V] | `defenceMark.json` |

### 4.3 Nivel de CPU: la IA disponible depende de la dificultad

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| S16 | `cpuLevel.json` tiene **6 columnas** (encabezado `☆ … ☆☆☆☆☆☆`) y activa/desactiva comportamientos por nivel: `dfMark`, `dfPress`, `dfSand` (doble marcaje), `dfPassPositioning`, `obSpaceRun` (desmarque), `obCounterRun` (contra), `obLineBreak`, `obDiagonalRun`, `bpDirectPlay`. Además agrega retardos: `dfKickReactionAddWait` `[12,8,4,3,0,0]`, `dfDribbleReactionAddWait` `[5,5,3,3,0,0]`, `gkKickReactionAddWait`, `bpShootTimingAddWait`, `bpPassTimingAddWait`, y `cpJostleWinRate` (ventaja del jugador con cursor). | [V] nombres, valores y 6 columnas / [I] que las columnas sean Beginner…Super Star | `cpuLevel.json` L4–51 |
| S17 | La escala visible tiene 6 niveles: `Beginner, Amateur, Regular, Professional, Top Player, Super Star` (también en el enum `MATCH_LEVEL_*` de `constant_tutorial.bin`), y el juego declara **5 niveles** de Attack/Defence Level. | [V] | `strings\eng_all.str.dec` 71.208–71.266 y 77.433; `constant_tutorial.bin` (extraído de `dt18_win.cpk`) |

> **[I]** El nivel de CPU actúa como "permisos + latencia" de la IA: en niveles
> bajos el equipo no marca, no presiona, no hace doble marcaje ni desmarques, y
> además reacciona más tarde. Es un eje independiente de la habilidad individual.

### 4.4 Estrategia de equipo y cambio automático de actitud

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| S18 | `CoachAttackLevelChange.o` (selector) cambia entre `BALANCE`, `OFFENSIVE` y `DEFENSIVE` según `CheckMatchStatus = IN_PLAY`, `CheckTimeDesignatedHalf = HALF_2ND` y `CheckTargetGoalDifference` (`OVER`/`UNDER`/`EQUAL`); los XML referenciados son `CoachAttackLevelChange.xml` y `CoachAttackLevel.xml`. | [V] nombres / [I] flujo | `dt18_selector_match.bin.dec` `[0xF0,0x5A0)`; `CoachAttackLevelChange.xml` (6.870 B) en `dt18_win.cpk` |
| S19 | Las instrucciones de equipo verificadas en la UI son: estilos de ataque (Contraataque, Posesión, Pase largo, Pase corto), zona de ataque (bandas/centro), mantener formación vs cambio de posiciones, jugadores en ataque; sin balón: estilos de defensa (presión en la frontal, defensa total, red defensiva, empujar a bandas), primer defensa (acometer/contener), jugadores en defensa; 8 sliders (ofrecerse al pase, zona para ofrecerse, cambio de posiciones, presión en la frontal, línea defensiva, cierre de filas, proyección ofensiva, nivel de ataque/defensa); marcaje zonal/hombre, marcaje estrecho y delantero liberado por jugador; lanzadores y hasta 3 que se suman al remate. | [V] textos | `ESTRATEGIAS.md` §3.4–3.8; `strings\eng_all.str.dec` 107.191–108.400, 85.024–86.200 |
| S20 | La ayuda del juego explica el efecto declarado de los sliders: `Player Support` («a mayor valor, más énfasis en el balón»), `Compactness` («a mayor nivel, más compacto al defender»), `Shifting to Attack` («a mayor nivel, más se lanzan al ataque; a menor, priorizan posesión»), `Attack/Defence Level` («a mayor nivel, posiciones más adelantadas; afecta cuántos suben a balón parado»). | [V] | `strings\eng_all.str.dec` 85.024–86.142, 77.433 |
| S21 | `Tactics.bin.dec` = 1.002 registros de 12 B (501 equipos × 2). El segundo campo **no** es un bitfield arbitrario: su mitad baja es un contador secuencial `1..1002` (`u16`), la mitad alta un `u16` desconocido y el tercer campo un byte 0..255. | [V] | recuento propio sobre `real_db_dec\Tactics.bin.dec` (corrige la lectura "bitfield" de `ESTRATEGIAS.md` §3.10) |
| S22 | `TacticsFormation.bin.dec` = 33.066 registros de 12 B = 66 por equipo: dos bloques de 33 ranuras y cada bloque con 3 grupos de 11 (formaciones contextuales inicio/con balón/sin balón). Sólo 9 y 15 equipos tienen los tres grupos distintos → la formación fluida es la excepción. | [V] estructura / [I] lectura | `ESTRATEGIAS.md` §3.10; `PES_POSICIONAMIENTO.md` §2.4 |
| S23 | Los estilos COM y las Player Skills existen como catálogo pero su consumidor en datos no está mapeado: `playStyle.o` (1.872 B) es una tabla numérica sin nombres de campo. | [V] tamaño / [DESC] semántica | `dt18_constant_player.bin.dec`; `PES_INTELIGENCIA.md` H34 |

---

## 5. Tabla accionable: habilidad de PES → comportamiento → Rustball

Propuestas de implementación (los nombres `ShapeTuning::…`, `TeamInstructions::…`
son **propuestas**, no API existente).

| Habilidad PES | Comportamiento en PES | Evidencia | Cómo implementarlo en Rustball (parámetro y efecto) |
|---|---|---|---|
| **ATK Awareness** | Sube la X de la posición base al atacar; +2,5 m en nivel 3 y +5 m en nivel 4 | [V] `basePosition.json` adjustXFromAttackAwareness3/4 | `ShapeTuning::awareness_shift_x`: al construir la forma de ataque, desplazar la línea de cada jugador hacia adelante `f(awareness)` = `max(0, aw − 2) × 2.5` m. Afecta solo fase con balón. |
| **DEF Awareness** | Si es baja, no se empareja a distancias cortas (5/8 m); si es alta, extiende el chequeo de línea (6/12 m) | [V] `defence.json` matchUp*DefensiveAwareness* | `TeamInstructions::engage_radius`: `base = 5 + aw_level*1`; `line_check_radius = 6 + (aw_level>=3 ? 6 : 0)`. Con valores bajos el defensa contiene en vez de encimar. |
| **Teamwork** | Retrasa coberturas y apoyos según "connection param" (umbral 70/50, espera máx. 30–60 s) | [V] `basePosition.json`, `defence.json`, `passSupport.json` | `ShapeTuning::support_delay`: si `teamwork >= 70` reducir el retraso de cobertura/support (más sincronía); `support_wait = maxWaitTime * (1 - clamp((teamwork-50)/20))`. |
| **Press (instrucción)** | Ajusta distancia de doble marcaje y tiempo de reacción al regate | [V] `defence.json` adjustSandDist/adjustDribbleWaitTimer | `TeamInstructions::press`: `sand_dist = base + press_level * 10`; `dribble_wait = base - press_level * 10` (más presión = reacciona antes y va más lejos al doble marcaje). |
| **Attack/Defence Level (5 niveles)** | Cambia posiciones adelantadas, cuántos suben a balón parado y la actitud `BALANCE/OFFENSIVE/DEFENSIVE` | [V] strings 77.433; `CoachAttackLevelChange.o` | `TeamInstructions::attack_defence_level: i8` (−2..+2): desplaza la línea base de todos los puestos en X y ajusta cuántos efectivos se suman al ataque en set pieces. |
| **Línea defensiva** | Altura de la línea | [V] `basePosition.json` dfLineRate/dfLine | `ShapeTuning::defensive_line`: escala la X de la última línea en defensa; combinarlo con `dfLineBack` (10 m) como distancia de repliegue. |
| **Cierre de filas / Compactness** | Bloque más compacto | [V] `basePosition.json` adjust*Compact*, strings 85.885 | `ShapeTuning::compactness`: reduce separación entre líneas y ancho efectivo; aplicar también al marcaje zonal (`dfZZoneRange`, `mfZZoneRange`). |
| **Stamina** | Desgaste por acción (defender 1, regatear 2, correr 1, choque 5, pugna 2, sprint 5) | [V] `stamina.json` | `PlayerStamina`: costo por acción y `max_stamina = f(stamina_stat)`; cuando baja, reducir velocidad de sprint y precisión de pase. |
| **Pass ability (Low Pass/Lofted Pass/Place Kicking)** | Ensancha/expande el área de apoyo del pase | [V comentario] `ballplayerPass.json` | `pass_option_radius = base_radius * (1 + pass_stat/99 * max_expand)`; usar `low_pass` para pases rasos y `lofted` para elevados. |
| **Physical Strength / Body Control / Contact** | Diferencia de "parámetro" entre jugadores ajusta la probabilidad de ganar el choque (±25 %) | [V] `pairAnime.json`, [I] qué stat | `duel_resolution`: `win_prob += (my_param - rival_param)/paramDiffMax * 0.25`; parámetro = mezcla de `phys`/`bodyctrl`/`weight`. |
| **Jump / Header / altura** | Juego aéreo | [V] correlaciones r≈0.25/0.39 | `aerial_strength = jump_stat * w1 + header_stat * w2 + height * w3`. |
| **Speed / Explosive Power** | Picos de desplazamiento y aceleración | [V] perfil por puesto | `max_speed = f(speed)`, `accel = f(explosive)`: los extremos tienen los valores más altos, los CB los más bajos. |
| **Finishing / Kicking Power / Place Kicking** | Calidad y potencia del remate | [V] perfiles | `shot_accuracy += f(finishing)`, `shot_power = f(kicking_power)`, `set_piece_quality = f(place_kicking)`. |
| **Defence / Ball Winning** | Entradas y anticipación | [V] perfiles | `tackle_success += f(defence)`, `interception_radius = f(ball_winning)`. |
| **Goalkeeping, Catching, Clearing, Reflexes, Coverage** | Atajada, despeje, reacción, área de cobertura | [V] perfil GK-only + ayuda 111.700 | `keeper_choice`: probabilidad de atajar `f(catching)`, de reaccionar `f(reflexes)`, de cubrir ángulo `f(coverage)`, de despejar `f(clearing)`. |
| **Form** (máx. 8) | Estado de forma del partido | [V] rango; [DESC] consumidor | `form_modifier`: ±x % a todos los stats efectivos del partido, recalculado por partido en la temporada. |
| **Weak Foot Usage/Accuracy** (máx. 4) | Frecuencia y precisión con la pierna mala | [V] rango; [DESC] consumidor | `weak_foot_usage`: probabilidad de usar la pierna mala; `weak_foot_accuracy`: penalización de precisión cuando se usa. |
| **Injury Resistance** (máx. 3) | Resistencia a lesión | [V] rango; [I] consumidor `injury.json` | `injury_chance *= 1 - resistance/4`; `injury.json` ya tiene umbrales de daño por nivel (120–250). |
| **Player Skills / COM styles** | Arquetipos de comportamiento individual (marcaje, capitán, espíritu de lucha, portero ofensivo, etc.) | [V] catálogo / [DESC] datos | Modelar como flags con nombre (`PlayerSkill` enum) y estilos COM como modificadores de decisión (p. ej. "lateral ofensivo" sube `join_attack`). |
| **CPU Level (dificultad)** | Habilita/deshabilita IA y agrega latencia | [V] `cpuLevel.json` | `AiConfig`: en niveles bajos desactivar marcaje, presión, doble marcaje, desmarques, contra, ruptura de línea y diagonales; sumar `reaction_delay_frames` por nivel. |

---

## 6. Prioridades para Rustball

1. **P0 – Separar "awareness" de "situación".** Rustball ya clasifica la
   situación (`positioning.rs`). Agregar `ShapeTuning` dependiente de atributos
   (S4, S5) es el cambio de mayor impacto: el mismo esquema de equipo se juega
   distinto con jugadores distintos.
2. **P0 – Teamwork como sincronía.** Umbrales 70/50 con retraso acotado (S6): no
   es un modificador de velocidad, es *cuándo* se mueve el apoyo/cobertura.
3. **P1 – Instrucciones que consumen parámetros del jugador.** Presión (S7),
   línea y compacidad (S12/S13), nivel ataque/defensa (S18/S20).
4. **P1 – Duclos y juego aéreo por parámetros** (S9 y tabla): un solo punto de
   resolución con diferencia de atributos.
5. **P2 – Nivel de CPU como permisos** (S16): permite una IA más simple en
   niveles bajos sin tocar la lógica.
6. **P2 – Catálogos de skills/COM styles** (A4/A5): empezar con flags
   booleanos y arquetipos; el mapa de PES queda [DESC].

---

## 7. Desconocidos

- **[DESC]** Significado de los 203 bits no mapeados de `Player.bin` (skills,
  estilo COM, grilla de puestos, campos de identidad).
- **[DESC]** Qué variante (`normal` vs `_good`) usan `spaceRun.json`/`lineBreak.json`
  y si depende de una habilidad.
- **[DESC]** Correspondencia exacta entre los ≈52 nombres de atributos de la UI y los 23
  stats almacenados (la UI muestra valores derivados).
- **[DESC]** Cómo consume el motor `playStyle.o` y `motivation.o`.
- **[DESC]** Si los sufijos 0/1/3/4 de `…Awareness…` se refieren al atributo del
  jugador (0–99 normalizado a 0..4) o al nivel de ataque/defensa del equipo
  (5 niveles); ambos son plausibles con la evidencia disponible.
- **[DESC]** Semántica de `Tactics.bin` más allá de su estructura.
- **[DESC]** Efecto exacto de cada una de las 8 instrucciones de equipo sobre la
  IA: la UI declara la intención, pero el mapeo slider→parámetro del `dt18` es
  [I] salvo para presión/compactación/nivel.

---

## Anexo · Reproducción

```powershell
# Listar el contenido de los CPK de partido y base de datos
python -c "import sys; sys.path.insert(0,r'E:\Projects\PES\PES 2017'); from cri_tools import parse_cpk_packet, parse_utf_table; ..."

# Extraer los JSON/XML de configuración de dt18_win.cpk (texto plano dentro del CPK)
python extract_dt18_configs.py    # mismo patrón que extract_dt18_constants.py

# Cadenas de un selector ya decodificado
python dump_strings.py real_db_dec\dt18_selector_sub.bin.dec

# Layout de Player.bin contra el EDIT
python map_player_layout.py       # correlación bit a bit EDIT <-> Player.bin
```

Los scripts de esta sesión son de análisis y no forman parte del repositorio; los
datos de entrada son `real_db_dec\*` (generados por `extract_dt18_constants.py` y
los extractores pesdb) y `edit-dec\data.dat` (EDIT descifrado).
