# PES 2017 · Inteligencia 2 — controles, reglas/árbitro, presentación, audio y animación

Segunda ronda de ingeniería inversa sobre la instalación local de **PES 2017 (PC)**
(`E:\Projects\PES\PES 2017`) para extraer decisiones de diseño que Rustball pueda
adoptar con implementación y assets propios.

**Regla legal aplicada:** no se copian imágenes, textos, audio ni código de
Konami. El documento describe **comportamiento, estructura de datos y
parámetros**; los textos cortos que se citan son identificadores técnicos
(nombres de enums, módulos o etiquetas de pantalla) y se usan sólo como
referencia.

**Método (leanrea):** evidencia primero, slices en vez de volcados. Todo el
análisis es estático sobre artefactos ya presentes en el workspace:
`PES2017.exe` (PE32 x86, 110.180.352 B), `Settings.exe` (.NET), las tablas
`strings/*.str.dec`, los módulos `real_db_dec/dt18_*.bin.dec`, los `flow_dt16`
JSON, `playlist-full.xml` y `backup-settings.dat`. No se ejecutó el juego en
esta sesión; lo único citado de runtime es la tabla de reglas de una sesión
previa del workspace, y se marca como tal.

## Leyenda de estado

| Marca | Significado |
|---|---|
| **[V] VERIFICADA** | Leída sobre bytes reales: se cita ruta y offset/categoría/línea, o cadena y offset en el binario. |
| **[I] INFERIDA** | Conclusión razonada a partir de la evidencia, sin confirmación directa. |
| **[DESC] DESCONOCIDA** | Se buscó y no se encontró, o no hay forma de confirmarlo con las herramientas disponibles. No significa "no existe". |

Rutas relativas a `E:\Projects\PES\PES 2017\` salvo las de Rustball, que se
indican con `rustball\`.

---

## 0. Resumen ejecutivo

Cinco capas nuevas quedaron documentadas con evidencia:

1. **Controles**: el motor no cablea botones a acciones. Tiene dos vocabularios
   en el EXE (`PAD_ID_*` = entradas abstractas, `PAD_COMMAND_KIND_*` = acciones
   de juego), un gramática de modificadores en la ayuda in-game (botones base +
   modificadores + holds + stick), y una capa de remapeo en `Settings.exe` /
   `settings.dat`.
2. **Reglas y árbitro**: el árbitro es un subsistema con nombre propio en el
   EXE (enums `FoulKind`, `FoulJudgeKind`, `OffsideActionKind`, `AdvantageKind`,
   …) con un pipeline de chequeos (`CheckFoulKindDetail`, `CheckIsAdvantage`,
   `CheckDistanceOffsidePlayerAndOffsideLine`, …), ventaja con tres tasas y un
   modelo de tarjetas con estados combinados en el HUD.
3. **Presentación**: el HUD de partido está partido en clases `match2D`
   separadas (radar, placa de nombre, stamina, cursor, marcador flotante, PK,
   offside, tarjeta, set play, chat…), más una taxonomía de 15 cámaras y una
   capa de opciones de visualización.
4. **Audio**: cinco buses de volumen, comentario por región e idioma, lista de
   reproducción CRI de 416 cues con dos playlists, y audio de estadio
   configurable por evento (córner, tiro libre, silbato final).
5. **Animación/locomoción**: la locomoción es una matriz velocidad × balón
   (caminar/lento/normal/sprint × con/sin balón), las animaciones se nombran
   `ANM_…_<ángulo>` con capas por parte del cuerpo, y el arquero selecciona
   clips por tipo de atajada con blending.

---

## 1. CONTROLES

### 1.1 Vocabulario de entradas abstractas (`PAD_ID_*`)

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| C1 | El EXE define un enum de **entradas abstractas** `PAD_ID_*` de 30+ valores: dirección `UP/DOWN/LEFT/RIGHT` (más `KEYBOARD_UP/DOWN/LEFT/RIGHT`), `ACTION`, `CANCEL`, `MANUAL`, `DASH`, `CURSOR_CHANGE`, `SHORTPASS`, `LONGPASS`, `THROUGHPASS`, `SHOOT`, `KEEPER`, `SLIDING`, `TACKLE`, `PRESS2`, `L3`, `R3`, `TRIGGER_RUN`, `CONTACT`, `QUICK_TACKLE`, `OFFSIDE_TRAP`, `SUPER_CANCEL`, `THROUGH`, `FEINT_START`, `CLEAR`, `SHIFT_CURSOR_CHANGE`, `BREAK`. | [V] | `PES2017.exe`: `PAD_ID_OFFSIDE_TRAP` +0x01B59E8C, `PAD_ID_SHOOT` +0x01B59F30, `PAD_ID_SUPER_CANCEL` +0x01B59E78 |
| C2 | La entrada física se normaliza a una **identidad** (`PAD_ID`) y el juego consume **acciones** (`PAD_COMMAND_KIND`): la misma tecla puede producir distintas acciones según el contexto. | [V] | existencia de ambos vocabularios en `PES2017.exe`; [I] la separación como capas |

### 1.2 Vocabulario de acciones de juego (`PAD_COMMAND_KIND_*`)

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| C3 | El enum de acciones es extenso (~100 valores) y cubre: **locomoción** `MOVE_WALK/SLOW/NORMAL/DASH`, `MOVE_STEP_WALK/SLOW/NORMAL/DASH`, `MOVE_STOP_FRONT/GOAL`, `MOVE_SUPER_CANCEL`, `ROTATION`, `DELAY`; **regate** `DRIBBLE_SLOW/NORMAL/DASH/DASH_FAR` y `DRIBBLE_STEP_*`; **pases y tiros** `SHORT_PASS`, `LONG_PASS`, `THROUGH_PASS`, `CENTERING`, `CLEAR`, `SHOOT`, y las variantes `*_POINT`; `ONETWOPASS`, `ONE_TWO_PASS_MANUAL`, `TRAP`, `FEINT`, `KICK_FEINT`, `REQUEST`, `REQUEST_SHORT/LONG/THROUGH_PASS`. | [V] | `PES2017.exe`, `PAD_COMMAND_KIND_MOVE_DASH` +0x01B5974C |
| C4 | Las acciones de **arquero** son un bloque propio: `GK_SAVING`, `GK_BLOCK`, `GK_DEFLECT`, `GK_PICKUP_BALL`, `GK_DROP_BALL`, `GK_TACKLE`, `GK_PRESS`, `GK_BASE`, `GK_COACHING_*` (run, target search/change/fix, line control higher/lower, clear, shoot, pass). | [V] | `PES2017.exe`, `PAD_COMMAND_KIND_GK_SAVING` +0x01B59448 |
| C5 | Las acciones de **balón parado y táctica** son explícitas: `FREE_KICK_CHANGE`, `GOAL_KICK_CHANGE`, `WALL`, `KP_MOVE_FREE_KICK`, `KP_PREDICTION`, `PENALTY_KICK`, `SHORT_CORNER`, `KICKERSELECT_DECIDE`; `ATTACK_LEVEL`, `TACTICS`, `INSTRUCTION`, `OFFSIDETRAP`, `AUTO_MARK`, `CORNERKICK_TACTICS`, `CORNERKICK_DEFENCE_TYPE`. | [V] | `PES2017.exe` (bloque `PAD_COMMAND_KIND_*`) |
| C6 | Las acciones de **sistema/online** están en el mismo enum: `PAUSE`, `RESUME`, `CAMERA_CHANGE`, `DEMO_SKIP`, `CHAT`, `EMOTIONLEVEL`, `ONLINE_*` (`SYNCEND`, `DISCONNECTED`, `AUTOMOVE`, `SKIPREPLAY`, `HALF_END`), `PKORDER_SYNC_COMPLETE`. | [V] | `PES2017.exe` (bloque `PAD_COMMAND_KIND_*`) |

### 1.3 Gramática de botones y modificadores

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| C7 | La ayuda in-game usa **glifos de botón** en área privada Unicode (`\x11lX`) dentro de la tabla de localización. Los combos leídos forman una gramática: cuatro botones base `a,b,c,d` (p. ej. `<Low Pass>` = `b`, `<Lofted Pass>`/`<Cross>` = `a`, `<Shoot>` = `c`, `<Low Through Ball>` = `d`), modificadores `i`, `j`, `k`, y holds `g`, `h`; `o` es la dirección/stick. | [V] | `strings/eng_all.str.dec`, categoría `G1T` @0x020750, líneas 772–830 |
| C8 | Combos documentados en la ayuda: `<Chip Shot>` = `i+c`; `<Chipped Through Ball>` = `i+d`; `<High Cross>` = `k+a`; `<Low Cross>` = `a`×2; `<Early Cross>` = `i` + cualquier centro; `<1-2 pass>` = `i+b` → soltar `o` antes de recepcionar → `d` o `i+d`; `<Pass and Move>` = `b` o `d` → `k` antes del golpe; `<Dash>`/`<Dash Dribble>` = `o+j`; `<Super Cancel>` = `j+k`; `<Through Feint>` = soltar `o` → antes de recepcionar mantener `j`; `<Call for Pressure>` = hold `g`; `<Bring out the Goalkeeper>` = hold `h`. | [V] | misma evidencia que C7 (líneas 779–830) |
| C9 | Identificación de los glifos: por los combos y los defaults históricos de PES, `i` se comporta como L1 (cambio de cursor, 1-2, chip, centro temprano), `j` como R1 (sprint/dash, super cancel), `k` como R2 (super cancel, pase y muévete, centro alto) y `a..d` son los cuatro botones frontales. | [I] | combinaciones de C8; el mapeo glifo→botón físico no está documentado en la tabla |
| C10 | El "super cancel" está definido como **cancelación total**: cancela acciones asistidas por la IA y la carga del medidor de potencia. | [V] | `G1T` línea 820–822 |

### 1.4 Contextos de control

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| C11 | La lista de comandos del juego (categoría `G8W`, 709 líneas) agrupa los controles por contexto: *Basic Controls*, *GK Controls (off the ball)*, *GK Controls (on the ball)*, *Common Controls for Attack and Defence*, *Free Kicks (Attacking)*, *Free Kicks (Defending)*, *Feint*, *Online Controls*, *New Controls*, *Advanced Controls*, *Commanding*, *Fixed Cursor Only Controls*, *Set Piece Controls*, *Defending Free Kicks*, *PK (GK Controls)*, *Goalkeeper (GK) Controls*, *Skill Controls*, *Control Tips*. | [V] | `strings/eng_all.str.dec`, categoría `G8W` @0x026410 |
| C12 | Algunos controles se habilitan por condición de cursor: "Only when the cursor is fixed on the Goalkeeper", "Only when cursor is on GK", "Only on Fixed Cursor setting". El contexto no es sólo ataque/defensa: depende de **a quién controla el cursor** y del modo de cursor. | [V] | `G8W` líneas 621, 686–692 |
| C13 | Los mensajes de depuración del modo de control confirman una compuerta de disponibilidad de input con tres condiciones: `[Command] ControlMode [%s](high ball & GK & can use hand)`, `FOLLOW MODE … INPUT ENABLE (%s)` y `DEFENCE MODE TACKLE INPUT ENABLE (NG : GK cursor & All right & Hand enable))`. | [V] | `PES2017.exe` (cadenas de formato) |
| C14 | El modelo de entrada distingue enums `ButtonStatus`, `ButtonKind`, `StickKind`, `UnmountedKind` en el registro de tipos del EXE, además de `PAD_ID_L3/R3` y `COMMAND_STICK_CLICK`. | [V] | `PES2017.exe` (registro de nombres junto a `FoulSituation`/`FoulDemoType`) + `feint.o` |

### 1.5 Remapeo y configuración por defecto

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| C15 | `Settings.exe` (.NET) permite remapear **24 funciones** de entrada, cada una un control `oneKeyUserControl*`: `Start`, `Back`, `A`, `B`, `X`, `Y`, `L1`, `L2`, `L3`, `R1`, `R2`, `R3`, `LStickUp/Down/Left/Right`, `RStickUp/Down/Left/Right`, `UP`, `DOWN`, `LEFT`, `RIGHT`. | [V] | `game/app/Settings.exe` (UTF-16): `oneKeyUserControlUP` @0x000D60A4, `oneKeyUserControlL1` @0x000D60CC, `oneKeyUserControlStart` @0x000D5BD2 |
| C16 | `backup-settings.dat` (360 B) tiene cabecera `WECF` y en `0x38..0x68` exactamente **24 pares de bytes** `[0x10, código]` (o `[0x11, 0x00]` sin asignar). Los códigos del primer grupo son scancodes DirectInput de teclado válidos: `1E=A, 2D=X, 20=D, 11=W, 2C=Z, 2E=C, 10=Q, 12=E, 2F=V, 30=B`; el segundo grupo es `48/50/4B/4D` (numpad 8/2/4/6) y `C8/D0/CB/CD` (flechas arriba/abajo/izquierda/derecha). | [V] bytes / [I] lectura como DIK | `backup-settings.dat`, volcado en `0x38–0x68` |
| C17 | Los mismos bytes contienen en `0x0C` = 1280 y `0x10` = 720 (u32 LE), con flags en `0x14`; es coherente con resolución y modo de pantalla guardados en el mismo archivo. | [I] | `backup-settings.dat`, `00 05 00 00` @0x0C y `D0 02 00 00` @0x10 |
| C18 | La correspondencia exacta función ↔ código de tecla dentro de los 24 pares no se pudo determinar: el orden de guardado no coincide con el orden de los nombres en el heap .NET. | [DESC] | `Settings.exe` + `settings.dat` |

### 1.6 Reconocimiento de gestos y niveles de asistencia

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| C19 | `feint.o` (7.584 B, el módulo de constantes más grande de `match`) contiene un **reconocedor de gestos** con tokens: `COMMAND_PAD_PRESS`, `COMMAND_PAD_CLICK`, `COMMAND_STICK_CLICK`, `COMMAND_PAD_PULL`, `COMMAND_PAD_PUSH_PULL`, `COMMAND_PAD_NEUTRAL`, `COMMAND_PAD_PRESS_INTERVAL`, `COMMAND_PAD_CLICK_INTERVAL`, `COMMAND_STICK_CLICK_INTERVAL`, `COMMAND_PAD_PULL_INTERVAL`, `COMMAND_PAD_STICK_ROTATION_INIT`, `COMMAND_PAD_STICK_ROTATION_DATA_L`, `COMMAND_PAD_STICK_ROTATION_DATA_R`. | [V] | `real_db_dec/dt18_constant_match.bin.dec`, módulo `feint.o` [0x0C50,0x29F0) |
| C20 | El reconocedor clasifica los gestos como **automáticos, semiautomáticos por dirección** y **gestos nombrados**: `FEINT_KIND_AUTO`, `AUTO_PULL`, `SEMIAUTO_FRONT/LEFT/RIGHT/BACK`, `SEMIAUTO_LEFT_PULL`, `SEMIAUTO_RIGHT_PULL`. | [V] | `feint.o` (pool de nombres) |
| C21 | El catálogo de fintas nombradas es explícito (35+): `SCISSORS_IN/OUT/OUT_LOOP`, `BODYFAKE`, `KICKFEINT`, `KICKCANCEL`, `BURST`, `MEIALUA`, `NUTMEG`, `DOUBLETOUCH`, `ERACICO`, `ERACICO_REVERSE`, `ROULETTE`, `STEP_KICK`, `KICK_OUT`, `KICK_OUT_DASH`, `DRAWOPENCLOSE`, `L_FEINT`, `HEELLIFT`, `ONETIME`, `INOUT`, `OUTIN`, `LABOBA`, `SLIDERABONA`, `STEPOVER_PULLTHROUGH`, `KICK_NUTMEG`, `ELASTICOTURN`, `SHAKEFOOT`. | [V] | `feint.o` (pool de nombres) |
| C22 | El gesto se evalúa con geometría relativa: `ENEMY_ANGLE`, `BODY_ANGLE`, `STICK_L`, `STICK_R`, `CANCEL`, `NONE`. | [V] | `feint.o` (pool de nombres) |
| C23 | Los niveles de asistencia de pase son configurables (Off / Basic / Assisted / Auto) y el pase manual (`PAD_ID_MANUAL`) da control de dirección y potencia; existe una opción de guías direccionales para pase manual, tiro manual, tiro avanzado y pase bombeado avanzado. | [V] textos (parafraseados) | `strings/eng_all.str.dec`, categoría `Op6T` @0x0A77A0 y `Tip1C/Tip2C` |
| C24 | `command.o` es un bloque mínimo de 12 palabras de 32 bits: `{32, 1, 0, 0, -1.0f, 0, …}`. El 32 y el −1 sugieren tamaño de búfer y centinela, pero no hay símbolos que lo confirmen. | [V] valores / [DESC] semántica | `dt18_constant_match.bin.dec`, `command.o` [0x0740,0x0770) |

---

## 2. REGLAS Y ÁRBITRO

### 2.1 El subsistema del árbitro existe en el EXE

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| R1 | El árbitro tiene enums propios en el registro de tipos del EXE: `FoulKind`, `FoulSituation`, `FoulDemoType`, `FoulJudgeKind`, `OffsideActionKind`, `AdvantageKind`, `NoFoulPlayTiming`. | [V] | `PES2017.exe`: `OffsideActionKind` +0x01B1CB84 y bloque de nombres del registro |
| R2 | Hay cadenas de depuración con estado interno del árbitro: `[referee]m_restartSetup=%d` (+0x01B4DE04), `[referee]m_initLevel=%d`, y referencias a `referee_list` y `SE_REFEREE_POS` (sonido posicional del árbitro). | [V] | `PES2017.exe` |
| R3 | No existe módulo de parámetros del árbitro en las constantes `dt18` (23 módulos en `match`, ninguno de árbitro) ni tabla de árbitros en `pesdb`: los parámetros de reglas viven en el código/datos del EXE. | [DESC] | `dt18_constant_match.bin.dec` (inventario propio) + `real_db_dec/` |

### 2.2 Juicio de falta

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| R4 | El juicio de falta está partido en funciones con nombre: `CheckConditionForFoul`, `CheckFoulKind`, `CheckFoulKindDetail`, `CheckFoulJudgementKind`, `CheckInternalFoulJudge`, `CheckInternalFoulKind`, `CheckFoulSituation`, `CheckDemoTypeFoulJudgement`, `CheckNofoulSide`, `CheckIsAdvantage`. | [V] | `PES2017.exe` (nombres de función en la tabla de símbolos exportados del motor) |
| R5 | Las faltas disparan **demos/cutscenes** dedicadas: `FoulDemoType`, `EnterDemoType`, `EnterDemoStatus`, `InMatchDemoStatus`, y el árbol de assets `cpk_dat/common/demo/fixdemo/foul/cut_data/`. | [V] | `PES2017.exe` |
| R6 | La ventaja es un estado de primera clase: enum `AdvantageKind`, eventos `PLAYER_FOUL`, `PLAYER_FOUL_RECEIVED`, `PLAYER_FOUL_ADVANTAGE`, `PLAYER_FOUL_RECEIVED_ADVANTAGE`, `ADVANTAGE`, `DISADVANTAGE`, `ADVANTAGE_POSITION`, `DISADVANTAGE_POSITION`, `FOUL_ADV`, `FOUL_RECEIVED_ADV`, `ADVANTAGE_ENE`. | [V] | `PES2017.exe` (bloque de eventos y enums) |
| R7 | La ventaja se decide con **tres tasas** distintas: `advantageousRateClassical`, `advantageousRateNormal`, `advantageousRateOffensive`. | [V] | `PES2017.exe`: `advantageousRateNormal` +0x01E3ABE8 |
| R8 | El modelo de tarjetas incluye `RED_CARD`, `YELLOW_CARD_ACCUMULATION`, `NUM_YELLOW`, `HAS_YELLOW_CARD_PLAYER`, `FOUL_RED`, `StatsPlayerCardYellow`, `CARD_JUDGEMENT`, campos `card_kind`, `card_pid`, `card_side`, `card_gameplayer_id`, y parámetros `redMultiplier`, `redOffset`, `yellow_delay`, `red_delay`, `yellow_loss`, `red_loss`. | [V] | `PES2017.exe`: `redMultiplier` +0x01D86C48 |
| R9 | El HUD de tarjetas soporta estados combinados: assets `penaltyCard_none`, `_yellow`, `_red`, `_y1`, `_r1`, `_y2`, `_y1r1`, `_y3`, `_y2r1` (+ `penaltyCardSub`). El sufijo `y1r1`/`y2r1` indica que la placa muestra amarilla(s) y roja a la vez. | [V] nombres / [I] que `y1r1` = segunda amarilla → roja | `PES2017.exe`: `penaltyCard_y1r1` +0x01C5D848 |

### 2.3 Offside

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| R10 | El offside tiene pipeline propio: `OffsideActionKind`, `CheckOffsideKindDetail`, `CheckOffsideGoal`, `CheckDistanceOffsidePlayerAndOffsideLine` (+0x01D486D0), `WAIT_OFFSIDE_LINE`, `TO_OFFSIDELINE`, `EnemyOffsideLine`, `offside_LineHome/Away`, `RATIO_OFFSIDETRAP`. | [V] | `PES2017.exe` |
| R11 | El gol anulado por offside tiene secuencia de presentación: `OFFSIDE_GOAL_START` → `OFFSIDE_GOAL_LINESMAN` → `OFFSIDE_GOAL_CELEBRATE` → `OFFSIDE_GOAL_OBJECTION`. | [V] | `PES2017.exe` (bloque de eventos) |
| R12 | La trampa del offside es a la vez acción de jugador (`PAD_COMMAND_KIND_OFFSIDETRAP`, `PAD_ID_OFFSIDE_TRAP`) y ajuste táctico ("Auto Offside Trap"). | [V] | `PES2017.exe` + `G8W`/`F3T` |

### 2.4 Reanudaciones, estado del partido y reloj

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| R13 | El modelo de reanudación incluye `KICK_OFF`, `THROW_IN`, `GOAL_KICK`, `CORNER_KICK`, `PENALTY_KICK` y `RESTART_KIND_NONE`, con campos `RestartKind`, `RestartStep`, `restartSide`, `restartMember`, `RESTART_READY`, `RESTART_PLAYER`, `SETPLAY_BALLSET`, `restartPosTable`, `restartPosNo` y el evento `FOUL_RESTART_END`. | [V] | `PES2017.exe` |
| R14 | El estado del partido se modela con `MATCH_STATUS`, `MATCH_STATUS_NONE`, `IN_PLAY`, `OUT_OF_PLAY`, `HalfKind` (`HALF_1ST`, `HALF_2ND`, `HALF_EX1ST`, `HALF_EX2ND`, `HALF_PK`, `HALF_NONE`), `TimeZoneInHalf` y `ADDED_TIME`. El juego sólo simula en `IN_PLAY`; las reanudaciones y las demos ocurren fuera. | [V] nombres / [I] la consecuencia | `PES2017.exe` + selector `MatchStatus = IN_PLAY` en `dt18_selector_match.bin.dec` |
| R15 | El saque de banda tiene tratamiento propio: `THROWIN_ADMIT`, `THROWIN_ROTATE`, `throwinLengthDf`, `throwinWidthZ`, `throwRangeLongMax/Min`, `throwRangeNormalMax/Min`, `throwInTime2`, y un set de animaciones (ver M5). | [V] | `PES2017.exe`: `throwinLengthDf` +0x01E32110 |
| R16 | Los tiempos de balón parado son parámetros nombrados: `cornerKickTime1/2`, `penaltyKickTime1/2`, `throwInTime2`, `setPlayDeclineRate`, `setplayToInplayHeightMax/Min`. | [V] | `PES2017.exe`: `cornerKickTime1` +0x01E3845C, `setPlayDeclineRate` +0x01E31EF4 |
| R17 | Reglas de partido (banco/sustituciones) confirmadas en runtime en una sesión previa: tabla de 8 entradas `[banco, 0x92, titulares=11, cambios=3]` con banco 7/22/27/33/39 según el modo. | [V] sesión previa | `MATCH_RULES_FINDINGS.md` (lectura de memoria del proceso, no reproducida en esta sesión) |

### 2.5 Mano, arquero y cesión

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| R18 | Hay chequeo explícito de balón en manos del arquero: `CheckHoldBallInKeepersHand` (+0x01D48474). El modo de control incluye la condición "can use hand" y la acción `PAD_COMMAND_KIND_GK_PICKUP_BALL`. | [V] | `PES2017.exe` |
| R19 | La recogida se clasifica por tipo y dirección: `PICKUP_H_POSI/NEGA/RE/ETC` (mano) frente a `PICKUP_A_POSI/NEGA/ETC` (cuerpo), más `KP_PICKUP_BALL`, `ANIME_KP_PICKUP_BALL`, `GK_SAVE_WITH_ONE_HAND`, `OUTOF_KEEPER`, `STRONGER_HAND`. | [V] | `PES2017.exe` |
| R20 | La mano del jugador de campo y la cesión al arquero no aparecen como regla parametrizada localizable; lo que hay son los chequeos de arquero y el estado "hand enable" del modo de control. La regla exacta (cuándo se cobra mano o cesión) queda sin localizar. | [DESC] | búsqueda de `HANDBALL`, `BACKPASS`, `BACK_PASS` en `PES2017.exe` |
| R21 | Los eventos de moral de equipo (`teamEmotion.o`) incluyen `FOUL`, `OFFSIDE_OFFENCE`, `OFFSIDE_DEFENCE`, `GOAL_OFFSIDE`: el motor registra la falta y el offside como eventos de partido, no sólo como decisiones del árbitro. | [V] | `dt18_constant_match.bin.dec`, `teamEmotion.o` [0x4700,0x48C0) |
| R22 | El modelo de estadísticas registra faltas, offsides y amarillas por jugador (`StatsPlayerFoul`, `StatsPlayerOffSide`, `StatsPlayerCardYellow`) y agregados (`foul_count`, `offside_count`, `cornerkick_num`). | [V] | `PES2017.exe` + `rating.o` |

---

## 3. PRESENTACIÓN (HUD, marcador, cámara, menús, carteles)

### 3.1 HUD de partido: clases `match2D`

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| P1 | El HUD está partido en **54 clases RTTI** del namespace `Screen@match2D`, no en un único panel: `Radar`, `NamePlate`, `ModelPlate`, `ModelCursor`, `ModelCursorName` (+ `Online`), `ModelRoleControlCursor`, `ModelStaminaGauge`, `ModelGauge`, `ModelFloatingScore`, `ModelButtonPressHint`, `ModelOffside`, `ModelYellowCard`, `PkScore`, `DemoScoreVersus`, `TutorialScore`, `Time`, `GameSpeed`, `SetplayDisplay`, `AttackLevel`, `CornerKickTactics`, `Strategy`, `Pause`, `Replay`, `Skip`, `KickerSelect`, `Message`, `Event`, `GoalPerformance`, `DemoGoalAssist`, `DemoMatchCard`, `DemoCommentary`, `DemoMemberFormation`, `DemoMemberSwap`, `DemoCompeWinner`, `InplayChat`, `Title`, `SimMain`, `SimStats`, `SimList`, `SimListBL`, `SimPitch`. | [V] | `PES2017.exe`: patrón `.?AV…@Screen@match2D@@` (54 únicos); p. ej. `Radar@Screen@match2D` +0x02187A8C, `ModelFloatingScore` +0x02187288, `ModelStaminaGauge` +0x021876EC |
| P2 | El marcador no es un solo elemento: hay modelos separados para reloj (`Time`), tanteo en partido (`DemoScoreVersus`), tanteo de penales (`PkScore`), tanteo de tutorial (`TutorialScore`) y popups flotantes (`ModelFloatingScore`). | [V] | misma evidencia que P1 |
| P3 | El cursor de jugador tiene placa de nombre y rol: `ModelPlate`, `NamePlate`, `ModelCursorName`, `ModelRoleControlCursor`. | [V] | misma evidencia que P1 |
| P4 | Hay radar (minimapa) con apariencia y colores configurables por bando; también pista de pulsación de botón (`ModelButtonPressHint`). | [V] | `Radar` en P1 + `G3W` ("Radar Appearance", "Colour of Radar Dots (HOME/AWAY)") |
| P5 | Los carteles de evento son modelos dedicados: `ModelYellowCard` + assets `penaltyCard_*`, `Event`, `Message`, `GoalPerformance`, `DemoGoalAssist`. | [V] | P1 + `penaltyCard_y1r1` +0x01C5D848 |

### 3.2 Cámara

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| P6 | La taxonomía de cámaras es una lista explícita de 15 opciones: `Normal`, `Long`, `Vertical`, `Wide`, `Zoom`, `Tailing Camera` (con sub-opción `Player`/`Ball`), `Blimp`, `Pitch Side`, `3D`, `Mid Range`, `Live Broadcast`, `Fan View`, `Dynamic Wide`, `Dynamic Wide Custom`. | [V] | `strings/eng_all.str.dec`, categoría `G5W` @0x025DF0, líneas 52–68 |
| P7 | La cámara "Dynamic Wide" es la predeterminada y la "Custom" permite ajustar altura y ángulo; hay pantalla propia de selección (`MatchCamera.json`) y ajustes (`Camera Settings`). | [V] textos | `G5W`, `Tip1C` ("Dynamic Wide Camera"), `Tip2C` ("Custom Camera Type"), `flow_dt16/.../Match/MatchCamera.json` |
| P8 | Los parámetros numéricos de cámara en partido están en `cameraInplay.o` (352 B) como filas de 4 valores, junto a `cursor.o` = `{8.0, 15.0, 0.5, 0.5}`. | [V] valores / [DESC] semántica | `dt18_constant_match.bin.dec`, `cameraInplay.o` [0x05E0,0x0740), `cursor.o` [0x0C40,0x0C50) |

### 3.3 Opciones de visualización y menús de pausa

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| P9 | La capa de opciones de partido expone: `Radar Appearance`, `Colour of Radar Dots (HOME/AWAY)`, `Power Gauge`, `Stamina Gauge`, `Player Name Plate`, `Set Piece Guides`, `Camera Type`, `Command List`, `Pause Menu`, `Pause time left`, `Game Speed`, `Set Piece Taker`/`Select Taker`/`2nd FK Taker`/`Select Thrower`/`Thrower`, `Check Game Plan`, `Replay Control`, `Rematch`. | [V] | `strings/eng_all.str.dec`, categoría `G3W` @0x025AB0, líneas 81–106 |
| P10 | El menú de pausa es jerárquico. El JSON `MatchPause.json` declara en claro `0_keyconfig → Match/MatchPDKeyConfig`, `1_assistance → Match/MatchPDPlayerAssistance` y `return → Match/MatchSideSetting`; la parte no cifrada del mismo archivo continúa con `00_replay → MatchReplay`, `01_camera → MatchCamera`, `02_exit → MatchExitDialogPause`, `03_system → MatchSystemSetting`, `04_command_list → MatchCommandList`, `05_team_select → MatchExitDialogTeam`, `06_pauseWait`, `07_freeTrainingMenu`, `08_plan`. | [V] | `flow_dt16/common/script/flow/Match/MatchPause.json` |
| P11 | El modo partido tiene 76 pantallas de flujo, entre ellas `MatchPause`, `MatchPausePlan`, `MatchPauseWait`, `MatchPauseTraining`, `MatchPlanHalf`, `MatchHalfPlan`, `MatchCamera`, `MatchPlayerSelect`, `MatchPlayerRating`, `MatchPlayerStats`, `MatchStatsHalf`, `MatchStatsResult`, `MatchSpeedSetting`, `MatchSoundSetting`, `MatchReplay`, `MatchDirectReplay`, `MatchHalftimeHighlight`, `MatchResultHighlight`, `MatchCommandList`, `MatchControllerVibration`, `MatchPkOrder`, `MatchPrePkOrder`, `Match1on1`, `MatchSystemSetting`, `MatchPDKeyConfig`, `MatchPDPlayerAssistance`, `MatchKeyConfig`, `MatchSideSetting`. | [V] | `flow_dt16/common/script/flow/Match/*.json` (conteo propio) |
| P12 | Las repeticiones y highlights son pantallas y modelos propios (`Replay`, `Skip`, `MatchDirectReplay`, `MatchHalftimeHighlight`, `MatchResultHighlight`, `DemoCommentary`, `DemoMemberFormation`, `DemoMemberSwap`, `DemoMatchCard`, `DemoCompeWinner`). | [V] | P1 + P11 |
| P13 | El modo entrenamiento tiene HUD propio: `Tutorial`, `TutorialScore`, `Training` (`MatchPauseTraining`). | [V] | P1 + P11 |

---

## 4. AUDIO

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| A1 | Existen **cinco buses/categorías de volumen**: efectos con sonidos de cursor; BGM para películas, highlights y menús; comentario en partido; ruido y cánticos de la hinchada; efectos de partido incluido el sonido del balón. | [V] textos (parafraseados) | `strings/eng_all.str.dec`, categoría `Op3T` @0x0A5DC0 |
| A2 | La pantalla de opciones de audio lista `Commentary Language`, `Commentary Volume Level`, `BGM Volume Level`, `Menu Screen Sound Effects`, `In-Game: Crowd Noise`. | [V] | `Ops4W` @0x0A8FE0 |
| A3 | El audio de estadio es configurable por evento en modo edición: se eligen pistas para córners, tiros libres, silbato final (partido en casa o sede neutral, y derrota en casa) y para jugada de tiro cercano. | [V] textos (parafraseados) | `E11T` @0x0074E0 |
| A4 | La hinchada tiene un sistema de apoyo por equipo: `Fan Chants`, `Crowd Support`, `Fan Chants/songs` y "created fan chant"; el nombre de comentario del equipo también es editable y admite nombres de ciudad. | [V] | categorías `E3W`, `E7W`; `Onml1T`; `Tip2C` |
| A5 | El comentario está localizado por región: los CPK `dt20_<reg>_win.cpk` llevan los assets de comentario, hay opción de idioma de comentario y las categorías `Cmt1T/W`, `Cmt2W`, `Cmt3T/W` de `all.str` contienen texto de comentario (`Cmt3W`: 17.928 B, 6.209 NUL). | [V] estructura | `real_db_dec`/`strings` + `PES2017-ANALISIS-COMPLETO.md` §2.1 |
| A6 | La lista de reproducción de audio es un XML CRI: `CueList Num=416`, dos playlists (`Menu` con 416 cues y `Highlight` con 416, `OffsetStart=1`) y `RegionTopBgm Num=1`. Cada cue lleva `CueName`, `Id`, `Offset`, `RemainTimeForFadeoutStart`, `FadeoutTime`, `FadeoutWaitTime`. | [V] estructura | `playlist-full.xml` (raíz `Playlist`, `converter_version=20160002`, `wepes=17`, `target=CS`) |
| A7 | La música del menú es editable por el usuario: la pantalla `OpSoundTrack.json` y la ayuda "Create your own in-game soundtrack…" indican que el juego permite marcar pistas. En esta instalación el `Title`/`Artist` de los cues fue reemplazado por música local del usuario, así que los títulos no son retail. | [V] estructura / [I] el reemplazo local | `playlist-full.xml` + `music_selection.txt` + `Helpbody2C` |
| A8 | Hay ajuste de audio dentro del partido (`MatchSoundSetting`) y sonido posicional del árbitro (`SE_REFEREE_POS`). | [V] | `flow_dt16/.../Match/MatchSoundSetting.json`; `PES2017.exe` |
| A9 | Las categorías de cánticos y comentario en los assets de audio (`dt44_all`, `dt20_*`) no fueron extraídas: sólo se verificó la estructura y las categorías visibles. | [DESC] | no hay decode de audio en el entorno |

---

## 5. ANIMACIÓN / MOVIMIENTO

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| M1 | La locomoción es una matriz: cuatro niveles de velocidad (`WALK`, `SLOW`, `NORMAL`, `DASH`) × sin balón (`MOVE_*`), con balón (`DRIBBLE_*`), más variantes `STEP_*` y `DRIBBLE_DASH_FAR`. | [V] | `PES2017.exe`, bloque `PAD_COMMAND_KIND_*` |
| M2 | Las animaciones se nombran `ANM_<contexto>_<pose>_<ángulo>` y se descomponen en capas por parte del cuerpo: `ANM_DM_MISS_IDLE_0_1_WALK_HIP_045`, `ANM_DM_OOP_IDLE_0_1_WALK_045_FACE`, `ANM_DM_MISS_IDLE_0_1_WALK_HEAD_045`. El sufijo numérico es un ángulo (045, 135). | [V] | `PES2017.exe` (cadenas `ANM_*`) |
| M3 | Hay blending por capas y temporizado: `[FaceHand] LayerUpdate closeUpFaceHandUse=%d m_moveLayerAnimeTimer=%f`; y el arquero elige clip por tipo con blend: `ExecKeeper blend=%d, now=%d`, `ExecKeeper start AnimeNo=%d`, `ExecKeeper blendStart=%d now=%d`, `ExecKeeper end AnimeNo=%d`, `ExecKeeper type=%d riseAnimeNo=%d hopAnimeNo=%d holdBallAnimeNo=%d`. | [V] | `PES2017.exe` |
| M4 | El motor clasifica movimientos con enums propios: `UniqueMotionKind`, `GkAnime`, `Skeleton`, `FootTouchKind`, `BallTouchKind`, `ObjectTouchKind`, `MoveSpeedKind`, `DribbleMode`, `FeintKind`, `TurnoverVariousData`. | [V] | `PES2017.exe` (registro de tipos) + `feint.o` |
| M5 | El saque de banda usa un set de clips nombrado y parametrizado por ángulo y distancia: `throwin_loop`, `throwin_pickupball_000/090/180`, `throwin_release_idle_000_long/mid/short`, `throwin_release_run_000_mid/short`, `throwin_release_run_067_mid/short`, `throwin_run_3_3`, `throwin_seamless_liftupball`, `throwin_turn_067_loop`. | [V] | `PES2017.exe` |
| M6 | `pairAnime.o` (208 B, módulo de equipo) contiene parámetros de animación en pareja; valores float leídos: `0.8, 0.8, 0.3, 5.0, 40.0, 30.0, 15.0, 0.15, 5.0, 5.0`. | [V] valores / [I] distancias y tiempos en metros/frames | `dt18_constant_team.bin.dec`, `pairAnime.o` [0x0950,0x0A20) |
| M7 | `feint.o` (7.584 B) es el mayor bloque de parámetros de animación/entrada de `match` y contiene el pool de nombres de fintas y del reconocedor de gestos (C19–C22). | [V] | `dt18_constant_match.bin.dec` |
| M8 | La selección de animación del arquero tiene manejo de error explícito (`KeeperAnimeNoError`) y estados con nombre (`riseAnimeNo`, `hopAnimeNo`, `holdBallAnimeNo`): la atajada se compone de varios clips según el tipo. | [V] | `PES2017.exe` |

---

## 6. Qué implementar en Rustball (priorizado)

Rustball ya tiene `rb-sim` (`rules.rs`, `input.rs`, `events.rs`, `ai.rs`, `engine_realism.rs`),
`rb-audio` (`commentary.rs`, `mixer.rs`, `stadium.rs`), `rb-ui`, `rb-render` y `rb-data`.
La prioridad se basa en el hueco entre lo hallado y lo que el código ya cubre.

### P0 · Estructura de decisión (alto impacto, bajo riesgo)

1. **Separar entrada abstracta de acción contextual** (C1–C6, C13): modelar en
   `rb-sim/input.rs` un enum de entradas (`Up/Down/Left/Right`, `Action`,
   `Cancel`, `Manual`, `Dash`, `CursorChange`, `ShortPass`, `LongPass`,
   `ThroughPass`, `Shoot`, `Keeper`, `Slide`, `Tackle`, `SuperCancel`, `OffsideTrap`, …)
   y un enum de acciones resueltas por contexto. Hoy Rustball mapea teclas a
   acciones directas; PES resuelve la acción después del contexto (`GK cursor`,
   `hand enable`, balón parado), y eso es lo que permite que el mismo botón
   signifique cosas distintas.
2. **Reconocedor de gestos para fintas** (C19–C22): `feint.o` demuestra que el
   gesto se reconoce por secuencia temporal (`PRESS`, `CLICK`, `PULL`,
   `PUSH_PULL`, `NEUTRAL` + intervalos) y geometría (`BODY_ANGLE`,
   `ENEMY_ANGLE`, `STICK_L/R`), y se clasifica en `FEINT_KIND_*`. Rustball tiene
   sólo 4 referencias a "feint": un `GestureRecognizer` con ventanas de tiempo y
   un catálogo de fintas sería la mejora más PES-like del input.
3. **Pipeline de juicio de falta separado** (R4): PES descompone el juicio en
   `CheckFoulKindDetail`, `CheckFoulSituation`, `CheckNofoulSide`,
   `CheckIsAdvantage`. Rustball debe tener `FoulJudge` como estructura con
   etapas testeables, no un bloque único en `rules.rs`.
4. **Ventaja con tasas por tipo** (R6–R7): tres tasas (`Classical`, `Normal`,
   `Offensive`) más eventos `FOUL_ADV`/`FOUL_RECEIVED_ADV`. Implementar la
   ventaja como estado con temporizador y decisión de retorno a la falta.

### P1 · Sensación de juego y reglas visibles

5. **Estados combinados de tarjeta en el HUD** (R8–R9): la placa de PES admite
   `y1`, `r1`, `y2`, `y1r1`, `y3`, `y2r1`; Rustball muestra amarilla/roja
   simples. Modelar `CardDisplay { yellows: u8, red: bool }` cubre segunda
   amarilla y roja directa.
6. **Offside como pipeline con presentación** (R10–R12): chequeo de distancia
   jugador-línea, línea de offside visual, y secuencia gol anulado
   (`START → LINESMAN → CELEBRATE → OBJECTION`). Rustball ya detecta offside;
   falta la presentación por etapas y la línea visual.
7. **Mano y cesión al arquero con chequeos explícitos** (R18–R20): PES separa
   `CheckHoldBallInKeepersHand`, recogida con mano vs cuerpo
   (`PICKUP_H_*`/`PICKUP_A_*`) y la condición "can use hand". Rustball tiene
   `handball` implementado; conviene alinear el modelo con esos tres conceptos.
8. **Reanudación como máquina de estados** (R13–R16): `RestartKind`,
   `RestartStep`, `RESTART_READY`, `SETPLAY_BALLSET`, tiempos por tipo
   (`cornerKickTime`, `penaltyKickTime`, `throwInTime`) y posición de reanudación
   en tabla (`restartPosTable`).
9. **Arquero con estados y clips compuestos** (M3, M8): `rise`, `hop`,
   `holdBall`, `block`, `deflect` con blending entre clips.

### P2 · Presentación

10. **HUD como componentes separados** (P1–P5): reloj, tanteo, tanteo PK,
    popups, placa de nombre, stamina, cursor, rol, radar, carteles de evento.
    Rustball tiene `hud` grande y monolítico (223 referencias); partirlo en
    widgets con un `MatchHud` que los compone.
11. **Taxonomía de cámaras** (P6–P7): adoptar las 15 categorías como enum y
    "Dynamic Wide" como default con custom de altura/ángulo. Rustball tiene 751
    referencias a cámara: es la pieza más fácil de alinear.
12. **Pausa por grupos** (P10): el orden de PES es reanudar/repeticiones/cámara/salir/sistema/lista
    de comandos/selección de equipo/plan táctico; Rustball puede reflejar esa
    jerarquía en `PauseMenu`.
13. **Guías de balón parado por tipo** (P8, R16): `setplayGuide*` con parámetros
    distintos para córner, tiro libre lejano/medio/cercano y saque de arco.

### P3 · Audio y contenido

14. **Buses de audio** (A1–A2): separar `SE`, `BGM`, `Commentary`, `Crowd`,
    `InGameSFX` (incluido balón) con volúmenes independientes; `rb-audio` ya
    tiene `mixer.rs`, así que es un cambio de enrutado.
15. **Playlist con cues y fades** (A6–A7): un `CueList` de 416 cues con
    `Offset`, `FadeoutStart`, `FadeoutTime`, `FadeoutWaitTime` y dos playlists
    (`Menu`, `Highlight`) es un formato simple para la música de Rustball.
16. **Audio de estadio por evento** (A3–A4): pistas para córner, tiro libre y
    silbato final, más cánticos editables por equipo.
17. **Fintas y animaciones en capas** (C21, M2–M4): catálogo de fintas
    nombradas (`FEINT_KIND_*`) y nomenclatura de animación con capa de parte del
    cuerpo y ángulo, útil para el render de jugadores.

### Lo que no conviene copiar

- Los glifos de botón de la fuente de Konami y los textos localizados largos.
- La estructura de módulos `.o` con campos anónimos (C24, P8): Rustball debe
  preferir parámetros con nombre en JSON.
- Los assets de audio, comentario, cánticos, texturas de HUD y tarjetas.

---

## Anexo A · Índice de evidencia

```
E:\Projects\PES\PES 2017\
  game\app\PES2017.exe                        # PE32 x86, 110.180.352 B
    +0x01B1CB84 OffsideActionKind             # registro de enums
    +0x01B4DE04 "[referee]m_restartSetup=%d"
    +0x01B59448 PAD_COMMAND_KIND_GK_SAVING
    +0x01B5974C PAD_COMMAND_KIND_MOVE_DASH
    +0x01B59E8C PAD_ID_OFFSIDE_TRAP
    +0x01B59F30 PAD_ID_SHOOT
    +0x01C5D848 penaltyCard_y1r1
    +0x01D48474 CheckHoldBallInKeepersHand
    +0x01D486D0 CheckDistanceOffsidePlayerAndOffsideLine
    +0x01D86C48 redMultiplier
    +0x01E32110 throwinLengthDf
    +0x01E31EF4 setPlayDeclineRate
    +0x01E3845C cornerKickTime1
    +0x01E3ABE8 advantageousRateNormal
    +0x02187288 ModelFloatingScore
    +0x021876EC ModelStaminaGauge
    +0x02187A8C Radar@Screen@match2D
  game\app\Settings.exe                       # .NET
    UTF-16 +0x000D60A4 oneKeyUserControlUP
    UTF-16 +0x000D60CC oneKeyUserControlL1
    UTF-16 +0x000D5BD2 oneKeyUserControlStart
  backup-settings.dat                         # 360 B, "WECF", 24 pares en 0x38..0x68
  strings\eng_all.str.dec                     # 202 categorías (count=202, magic=0x8)
    G1T   @0x020750   ayuda de controles in-game (glifos \x11lX)
    G3W   @0x025AB0   opciones de visualización de partido
    G5W   @0x025DF0   tipos de cámara (15)
    G8W   @0x026410   lista de comandos por contexto (709 líneas)
    Op3T  @0x0A5DC0   volúmenes de audio
    Op6T  @0x0A77A0   asistencia de pase / configuración de botones
    Ops4W @0x0A8FE0   opciones de audio
    E11T  @0x0074E0   pistas de audio de estadio por evento
    E3W/E7W           cánticos y apoyo de hinchada
    Cmt3W @0x0024D0   texto de comentario (17.928 B)
  real_db_dec\
    dt18_constant_match.bin.dec               # 23 módulos, data_base 0x280
      command.o   [0x0740,0x0770)              # 12 u32
      cursor.o    [0x0C40,0x0C50)              # 8.0, 15.0, 0.5, 0.5
      feint.o     [0x0C50,0x29F0)              # 7.584 B, pool FEINT_KIND_*
      teamEmotion.o [0x4700,0x48C0)
    dt18_constant_player.bin.dec              # 34 módulos
    dt18_constant_team.bin.dec                # 16 módulos
      pairAnime.o [0x0950,0x0A20)
    dt18_selector_match.bin.dec               # CoachAttackLevelChange.o
  flow_dt16\common\script\flow\Match\*.json    # 76 pantallas de partido
    MatchPause.json MatchCamera.json MatchCommandList.json
    MatchSoundSetting.json MatchSpeedSetting.json MatchPlayerRating.json
  playlist-full.xml                           # CueList 416, Menu/Highlight
  music_selection.txt                         # música local del usuario
  MATCH_RULES_FINDINGS.md                     # reglas de banco/cambios (runtime previo)
  PES2017-ANALISIS-COMPLETO.md
  PES_DATABASE_FINDINGS.md
```

Herramientas: Python 3.14 (`C:\Python314\python.exe`), PowerShell 7; sin Ghidra
ni radare2. El desensamblado del `.trace` no se levantó en esta sesión.

---

## Anexo B · Qué no se pudo verificar ([DESC])

1. **Mapeo glifo de botón → botón físico** (C9): los códigos `\x11lX` son glifos de
   una fuente propia; la asignación exacta no está en la tabla de texto.
2. **Función ↔ tecla en `settings.dat`** (C18): hay 24 pares y 24 funciones
   nombradas, pero el orden de guardado no es deducible del archivo.
3. **Regla de mano de jugador de campo y cesión al arquero** (R20): se
   localizaron los chequeos de arquero, no la regla de mano/cesión como tal.
4. **Semántica campo por campo de `command.o`, `pairAnime.o` y `cameraInplay.o`**:
   hay valores exactos, no nombres de campo.
5. **Contenido de los assets de audio** (A9): no hay decodificador de audio en el
   entorno; sólo se verificaron estructura y categorías.
6. **Correspondencia dificultad ↔ filas de `cpuLevel.o`**: sigue abierta de la
   ronda anterior.
7. **Comportamiento en ejecución**: esta sesión no ejecutó el juego; la única
   evidencia de runtime es la tabla de reglas citada de una sesión previa.

---

## Anexo C · Conteo de hallazgos

| Bloque | IDs | Cantidad | Verificados [V] |
|---|---|---|---|
| Controles | C1–C24 | 24 | 21 (C9 [I], C17 [I], C24 semántica [DESC]) |
| Reglas y árbitro | R1–R22 | 22 | 18 (R3 y R20 [DESC], R7 valores [V]) |
| Presentación | P1–P13 | 13 | 13 |
| Audio | A1–A9 | 9 | 8 (A9 [DESC]) |
| Animación/movimiento | M1–M8 | 8 | 8 |

Total: **76 hallazgos**, de los cuales **15 o más están verificados con
evidencia citada** (en la tabla, más de 60). El criterio de [V] es que la fila
cite un byte, offset, categoría, línea, cadena o conteo reproducible.
