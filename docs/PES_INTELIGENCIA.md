# PES 2017 · Inteligencia del juego

Investigación de ingeniería inversa sobre la instalación local de **PES 2017 (PC)**
(`E:\Projects\PES\PES 2017`) para extraer ideas de diseño que Rustball pueda
adoptar con implementación y assets propios.

**Regla legal aplicada:** no se copian imágenes, textos, audio ni código de
Konami. Este documento describe **comportamiento y estructura de datos**;
los pocos textos cortos de interfaz que se citan (nombre de un atributo, de un
menú o de un módulo interno) se usan sólo como identificadores técnicos.

**Método:** análisis estático (PE + tablas pesdb decodificadas + scripts de flujo
+ tablas de localización). No hubo ejecución observada en esta sesión: el único
dato de runtime que se cita proviene de una sesión previa del propio workspace
(`MATCH_RULES_FINDINGS.md`, lectura de memoria del proceso con `ReadProcessMemory`).

## Leyenda de estado

| Marca | Significado |
|---|---|
| **[V]** | Verificado sobre bytes reales o sobre un dato leído en runtime. Se cita ruta/offset, VA o símbolo. |
| **[I]** | Inferido: conclusión razonada a partir de la evidencia, sin confirmación directa. |
| **[DESC]** | Desconocido: se buscó y no se encontró, o no hay forma de confirmarlo con las herramientas disponibles. No significa "no existe". |

Las rutas con `real_db_dec\`, `strings\`, `flow_dt16\` y `game\app\` son relativas
a `E:\Projects\PES\PES 2017\`.

---

## 0. Resumen ejecutivo

Lo que PES 2017 deja ver de su "inteligencia" se organiza en cuatro capas:

1. **Datos** (`dt10_win.cpk` → `common/etc/pesdb/*.bin`): 139 tablas con tamaño de
   registro fijo (equipos, jugadores, tácticas, competiciones, estadios, árbitros
   no aparecen). El EXE no guarda cuántas filas tiene cada tabla: las calcula en
   runtime como `tamaño descomprimido / tamaño de registro` **[V]**.
2. **Constantes y selectores de partido** (`dt18_win.cpk` → `common/match/constant/`):
   módulos con nombre propio (`ball.o`, `cpuLevel.o`, `gk.o`, `playStyle.o`,
   `basePosition.o`, `defenceGkAutoPk.o`, `setplayGuide*.o`, …). Los selectores
   son **árboles de decisión en datos** con predicados con nombre
   (`CheckInRect`, `CompareDistBall`, `CheckAttackTimer`, `FormationRole`, …)
   **[V]**.
3. **Flujo de menús** (`flow_dt16`): 2.081 JSON que describen cada pantalla como un
   grafo `events → to`, con `data.type` = `menu` / `process` / `command` **[V]**.
4. **Código** (`PES2017.exe`, `.trace` 31,4 MB de x86 plano): reglas, IA y
   simulación propiamente dichas. Aquí el análisis estático llega más lejos en
   estructura (reglas de partido, cargadores de tablas) que en semántica fina.

La conclusión más útil para Rustball: **PES separa "qué decide" (selectores y
parámetros en datos) de "cómo se mueve" (motor de jugador/balón)**, y esa
separación es exactamente lo que hace que el juego se pueda ajustar sin recompilar.

---

## 1. Arquitectura general

### 1.1 El ejecutable

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H1 | `PES2017.exe` es PE32 x86 (32 bits, **no** .NET), 110.180.352 B, ImageBase `0x00400000`, ASLR desactivado, subsystem GUI, EntryPoint `0x043D6000` (`.link`), SizeOfImage `0x691C000`. | [V] | `PES2017-ANALISIS-COMPLETO.md` §1.1 |
| H2 | Tiene 11 secciones con nombres propios del motor: `.srdata` (27,8 MB de datos ro), `.sdata`, `.xtls` (constantes de script), `.code`, `.text`, `.idata`, `.trace` (31,4 MB, el grueso del código), `.xcode`, `.data` (38,3 MB RWX), `.edata`. Las secciones de código son RWX y **no hay packer ni ofuscación**. | [V] | `PES2017-ANALISIS-COMPLETO.md` §1.2 |
| H3 | Es un motor C++ propio ("cobra" / `lib::kps`, namespaces `menu`, `process`, `online`, `MyClub`), con TinyXML exportado y RTTI visible. | [V] | `PES2017-ANALISIS-COMPLETO.md` §1.1 |
| H4 | La build corresponde al **title update 1.01.00** (leak de ruta `f:\soccer\pes17\patch10100\...`). | [V] | `PES2017-ANALISIS-COMPLETO.md` §1.1 |

### 1.2 Carga de datos: CPK → @UTF → WESYS → tabla plana

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H5 | Formato: CPK con cabecera de 16 B LE y TOC `@UTF` cifrado con XOR CRI (magic `0xF5F39E1F`); el `FileOffset` del TOC apunta un bloque antes y el dato real está en `FileOffset + 0x800`; cada `.bin` es una secuencia de chunks WESYS (`00 10` + `WESYS` + tamaños + payload: zlib si el tercer byte es `0x81`, crudo si es `0x00`). | [V] | `PES_DATABASE_FINDINGS.md` §"Cadena de capas" |
| H6 | El cargador de pesdb está en `.trace` VA `0x35D0216`: compara `cmp eax, 0x8B` (139 archivos), lee el array de nombres en `.code` VA `0x024F7520` y el array de tamaños de registro en `.xtls` VA `0x020D43F0`. | [V] | `PES2017-ANALISIS-COMPLETO.md` §2.3 |
| H7 | **El EXE no almacena el número de filas de ninguna tabla.** Las filas se calculan como `tamaño descomprimido / tamaño de registro`. Consecuencia: se pueden agregar/quitar filas a cualquier tabla sin tocar el EXE, pero no cambiar el tamaño de registro. | [V] | `PES2017-ANALISIS-COMPLETO.md` §2.3 |
| H8 | Reparto de contenido por CPK: `dt10_win.cpk` = base de datos; `dt18_win.cpk` = constantes de partido; `dt11`/`dt15` = strings y nombres; `dt36` = modelos de jugadores; `dt20_<reg>` = assets por región (comentaristas); `dt44_all` = assets comunes. `download/` está vacía en esta instalación (no hay overlay DLC local). | [V] | `PES2017-ANALISIS-COMPLETO.md` §2.1 |

### 1.3 Flujo de menús y modos (`flow_dt16`)

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H9 | `flow_dt16` contiene **2.089 archivos, 2.081 de ellos `.json`** (más 8 CSV `TitleLoopData_<idioma>.csv`). Reparto por carpeta de modo: Online 1.073, Edit 333, Common 204, ML 99, Match 76, Option 58, League 43, Compe 42, BL 40, Intro 25, Exhibition 23, Tutorial 15, FirstFlow 12, PDMatch 10, TopMenu 9, BugCheck 6, StrmInstall 6, Viewer 3 y 3 raíz (`PreStartup`, `ProcRoot`, `ProcExit`). | [V] | esta sesión: `Get-ChildItem -Recurse` sobre `flow_dt16` |
| H10 | De esos 2.081 JSON, **1.170 tienen el prefijo JSON legible** y 911 no parsean: el archivo es JSON al principio y luego tiene un cuerpo empaquetado/cifrado. Tipos declarados: `menu` 700, `process` 435, `command` 31. | [V] | esta sesión: parseo con `json.JSONDecoder.raw_decode` |
| H11 | El esquema de pantalla es `events.<opción>.{to, go, clear, fadeStart, fadeEnd, bgType}` + `data.{type, bgId}`. Ejemplo `flow_dt16\common\script\flow\Exhibition\ExhibiMatchMenu.json` (374 B): `proceed → "Match/MatchSetup"`, `data.type = "process"`. | [V] | lectura directa del JSON |
| H12 | El sistema de tareas se identifica por strings en `.xtls` (`"Compe/CompeMatchInit"`, `"Match/MatchSetup"`, `"ML/Negociation/MLNegoReturn"`, `"Edit/Team/EditTmCommentaryNational"`, …) y se registra vía `ScriptBind`; no hay un `main()` monolítico. | [V] | `PES2017-ANALISIS-COMPLETO.md` §1.4 |

### 1.4 Modos y pantallas por modo (evidencia de nombres de flujo)

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H13 | **Match**: 76 pantallas, entre ellas `MatchPause`, `MatchPausePlan`, `MatchPlanHalf`, `MatchHalfPlan`, `MatchCamera`, `MatchPlayerSelect`, `MatchRoleSelect`, `MatchPlayerRating`, `MatchPlayerStats`, `MatchStatsHalf`, `MatchStatsResult`, `MatchSpeedSetting`, `MatchSoundSetting`, `MatchReplay`, `MatchDirectReplay`, `MatchHalftimeHighlight`, `MatchResultHighlight`, `MatchCommandList`, `MatchControllerVibration`, `Match1on1`, `MatchPkOrder`, `MatchPrePkOrder`. | [V] | `flow_dt16\common\script\flow\Match\*.json` |
| H14 | **Exhibition** encadena `ExhibiTeamSel → LiveDataCheck → ExhibiMatchMenu → MatchSetup` y `ExhibiGamePlan → ExhibiSideSetting → ExhibiPDWeCrack`; `MatchSideSetting` tiene el evento `0_match_start → MatchIdle`. | [V] | `PES_MENU_RESEARCH.md` §4 + flujos `Exhibition\*.json` |
| H15 | **Master League**: 99 pantallas que revelan el alcance del modo, incluidas contabilidad (`MLAccountingSalary`, `MLAccountingTransferFeeDetail`, `MLAccountingTicketDetail`, `MLAccountingSponsor`, `MLAccountingCupPrizeDetail`, `MLAccountingPenaltyDetail`, `MLCashForecasts`), negociación (`MLNego*`: búsqueda por posición, rol, skill, play style COM, concepto, nacionalidad, parámetros; scouting; ofertas club/selección), juveniles (`MLYouthMemberList`), entrenamiento (`MLTraining`, `MLSkillTraining`), contratos (`MLUpdatePlayerContract`), roles (`MLTeamRoleList`), entrenador (`MLCoachPhilosophy`, `MLCoachTitleList`, `MLCoachStudent`, `MLCoachHistory`) y dorsales. | [V] | `flow_dt16\common\script\flow\ML\**` |
| H16 | **Ser una Leyenda (BL)**: 40 pantallas: creación de jugador, tipo de jugador, posición y estilo de juego, entrenamiento por posición/skill, ofertas, datos del jugador por temporada, selección nacional, final. | [V] | `flow_dt16\common\script\flow\BL\*.json` |
| H17 | **Save data** montado por el juego: `EDIT00000000` (5,3 MB, equipos/jugadores editados + equipos creados), `ML00000000` (12,6 MB, Master League) y `settings.dat` (360 B). Lo editado sobrescribe al CPK. | [V] | `PES2017-ANALISIS-COMPLETO.md` §6.1 |

---

## 2. Simulación del partido: reglas, física y constantes

### 2.1 Reglas de partido y árbitro

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H18 | Existe una tabla de reglas en `.trace` (VA `0x030B9258` en runtime, estática `0x6B925A` de sección, file offset `0x02CB505A`): 8 entradas de 4 B con formato `[bench, 0x92, starting=11, subs=3]`. Las 4 primeras tienen bench=7 y las 4 siguientes 22, 27, 33 y 39 (modos con banco ampliado). | [V] | `MATCH_RULES_FINDINGS.md` (leído en runtime: proceso `PES2017.exe`, PID 29780) |
| H19 | El código previo a la tabla hace `CMP EDX,3; JA` y `JMP [EDX*4+0x030B9258]` (salto por modo 0..3), y luego `CMP EAX,2; JNC` con `JMP [EAX*4+0x030B9268]` (segunda tabla). | [V] | `MATCH_RULES_FINDINGS.md` §"Código de Inicialización" |
| H20 | Strings de la misma área: `STARTING_MEMBER` (0x01B22808), `ON_PITCH` (0x01B22818), `NUM_SUBSTITUTION` (0x01B22880), `ERR_PLAYERISNOTENOUGH`, `CHECK_NUMBER_SUBSTITUTION_IS_ONE`. | [V] | `MATCH_RULES_FINDINGS.md` §"Símbolos" y §"Error Strings" |
| H21 | El árbitro **no tiene módulo ni tabla propia** en las constantes decodificadas de `dt18` (23 módulos de match, ninguno de árbitro) ni apareció un archivo de parámetros de árbitro en `real_db_dec`. La lógica de faltas/ventaja/tarjetas está en `.trace` sin parámetros localizados. | [DESC] | `real_db_dec\dt18_constant_match.bin.dec` (inventario §A.1) + búsqueda de strings |

### 2.2 Constantes del balón (`ball.o`)

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H22 | `ball.o` es el primer módulo de `dt18_constant_match.bin.dec`: 608 B = 152 valores de 4 B en `[0x280, 0x4E0)`. Es un bloque numérico sin nombres de campo propios (no tiene pool de nombres al final, a diferencia de `feint.o`). | [V] | parseo del encabezado del archivo (23 módulos) |
| H23 | Valores destacados de `ball.o` (offset relativo dentro del módulo): `0x00` 1.0 · 1.0 · 7 · 12 · 2; `0x20` 25 · 10; `0x2C` 7.5 · 20 · 5; `0x3C` 0.07; `0x44` 0.03 · 0.7 · 0.7 · 0.1 · 0.1 · 6.6; `0x70` 3 · 35 · 96.995 · 56.9956; `0x90` 0.085 · 8 · 0.98 · 20 · 0.035; `0xA8` 0.4 · 2 · 105 · 45; `0xCC` 0.07 · `0xD0` 7 · 2 · `0xDC` 7.5 · 0.7 · 0.1 · 0.2; `0xF0` 0.175 · 10; `0x124` 7.5 · 15; `0x130` 15; `0x160` 0.6 · 0.62 · 0.64 · 0.07 · 0.64; `0x180` 0.16 · 0.2 · 0.24 · 0.13 · 0.22; `0x1A0` 0.96 · 0.955 · 0.95 · 0.96 · 0.9925; `0x1C0` 0.989 · 0.987 · 0.985 · 0.95 · 0.989; `0x1E0` 25 · 25 · 25 · 70 · 8; `0x200` 15 · 15 · 15 · 30 · 2; `0x220` 0.065 · 0.055 · 0.045 · 0.065 · 0.065; `0x240` 18 · 18 · 18 · 9 · 18. | [V] | `real_db_dec\dt18_constant_match.bin.dec`, módulo `ball.o` `[0x280,0x4E0)` |
| H24 | Interpretación de `ball.o`: mezcla enteros con dimensión de juego (7, 12, 25, 35, 45, 97, 105) con fracciones en (0,1) típicas de coeficientes (0.03–0.98) y varias filas de 5 valores casi idénticos (0.7/0.7/0.7/0.5/0.7; 0.96/0.955/0.95/0.96/0.9925; 25/25/25/70/8). El patrón es consistente con velocidades, radios, coeficientes de restitución/fricción y umbrales por tipo de contacto, **pero la atribución campo por campo es desconocida**: no hay símbolos que la confirmen. | [I] valores [V]; significado [DESC] | misma evidencia que H23 |

### 2.3 Otras constantes de partido

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H25 | `injury.o`: 48 B = 12 enteros `0, 120, 220, 180, 240, 120, 250, 160, 220, 240, 230, 0`. El patrón (duraciones en decenas de minutos) sugiere una tabla de duración/gravedad de lesión. | [V] valores / [I] significado | `dt18_constant_match.bin.dec` `[0x29F0,0x2A20)` |
| H26 | `throwin.o`: 128 B con filas de 4: (32,1,48,64), (96,0,0,0), (0.5,1,0,0), (5,3,0,0), (32,25,15,5), (0.6,0,0,0), (20,10,10,50), (35,0,0,0). | [V] | `[0x48C0,0x4940)` |
| H27 | `teamEmotion.o`: 448 B con un pool de **21 nombres de evento** (`GOAL`, `GOAL_OWN`, `GOAL_OFFSIDE`, `HALF`, `SHOOT`, `SHOOT_OFFENCE`, `SHOOT_DEFENCE`, `OUT_BALL`, `FOUL`, `OFFSIDE_OFFENCE`, `OFFSIDE_DEFENCE`, `CHANCE_OFFENCE`, `CHANCE_DEFENCE`, `DEFENCE_CATCH`, `CLEAR`, `PASS`, `DRIBBLE`, `OFFENCE_STOP`, `COUNTER`, `TAKING_BALL`, `PRESS`) y valores enteros en `0xC0`: −50, −40, −20, 50, 40, 20. | [V] nombres y valores / [I] que sean deltas de moral | `[0x4700,0x48C0)` |
| H28 | `contact.o` (80 B): `56, 0.45, 0.45, 0.5, 0.25, 0.15, 0.2, 0.6, 0.5, 0.8, 0.8, 35, 27, 0.15, 0.04, 0.06, 0.03`. | [V] | `dt18_constant_player.bin.dec` `[0x950,0x9A0)` |
| H29 | `avoid.o` (80 B): `45, 45, 4, 8, 6, 2, 4, 5, 2, 6, 8, 4, 2, 4, 11.25, 6, 3, 10`. | [V] | `[0x350,0x3A0)` |
| H30 | `cursor.o` (16 B): `8, 15, 0.5, 0.5`; `cameraInplay.o` (352 B) contiene filas de 4 con valores de cámara y 3 offsets de nombre internos. | [V] | `dt18_constant_match.bin.dec` `[0xC40,0xC50)` y `[0x5E0,0x740)` |
| H31 | `mlScreenShot.o` (1.792 B) separa los parámetros de captura de pantalla del modo Master League del resto de la simulación. | [V] existencia | `[0x2A40,0x3140)` |

---

## 3. IA de jugadores y arqueros

### 3.1 Superficie de la IA: módulos con nombre

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H32 | `dt18_constant_player.bin.dec` tiene **34 módulos**, entre ellos `ballplayerAnalyze.o`, `ballplayerClear.o`, `ballplayerDribble.o` (288 B), `ballplayerFeint.o`, `ballplayerGk.o` (96 B), `ballplayerPass.o` (192 B), `ballplayerSetplay.o`, `ballplayerShoot.o`, `gk.o` (128 B), `press.o`, `reaction.o`, `trap.o` (448 B), `shoot.o` (320 B), `throughpass.o` (480 B), `flypass.o` (256 B), `grounderpass.o` (256 B), `passget.o` (208 B), `dribble.o`, `tackle.o` (176 B), `sliding.o`, `block.o`, `contact.o`, `centering.o` (160 B), `matchup.o`, `motivation.o`, `avoid.o`, `freemove.o`, `freeKick.o`, `goalKick.o`, `penaltykick.o`, **`playStyle.o` (1.872 B, el mayor)**. | [V] | inventario §A.2 |
| H33 | `dt18_constant_team.bin.dec` tiene **16 módulos**: `basePosition.o` (864 B, el mayor), `defence.o` (144), `defenceCover.o` (144), `defenceMark.o` (320), `spaceRun.o` (336), `lineBreak.o` (64), `overlap.o` (32), `diagonalRun.o` (96), `pullAway.o` (48), `support.o` (240), `combination.o` (288), `subConcept.o` (208), `selectorVision.o` (224), `teamId.o` (112), `centeringGet.o` (16), `pairAnime.o` (208). | [V] | inventario §A.3 |
| H34 | `playStyle.o` con 1.872 B = 468 valores de 4 B es el módulo de jugador más grande: coherente con una tabla por arquetipo/estilo, pero su desglose es desconocido. | [V] tamaño / [DESC] semántica | `[0xE40,0x1590)` |

### 3.2 Selectores: IA como árbol de decisión en datos

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H35 | Los archivos `dt18_selector_*.bin.dec` contienen árboles de decisión con nodos con nombre (`Shape1`, `Shape2`, …) y **predicados con nombre**: `CheckMatchStatus`, `MatchStatus`, `IN_PLAY`, `EQUAL`, `CheckSetplayKind`, `RestartKind`, `FREE_KICK`, `CheckInRect`, `CompareDistBall`, `CompareDistPlayer`, `CompareAngle`, `AngleKind` (`MOVE_A`, `ATTACK_A`), `Inverse`, `CheckAttackTimer`, `CheckBallKeep`, `CheckBallKeepHistory`, `CheckBallSpeed`, `CheckFutureBallPosGoalKeeper`, `CheckGoalKeeperFlag`, `CheckPassTarget`, `PassKind`, `RegisterTarget`, `TargetRegister`, `TargetCopy`, `TargetPlayer`, `FormationRole`, `BaseTransKind`, `Numeric`, `Sign`, `OVER`, `UNDER`, `TRUE/FALSE`. | [V] nombres; [I] que cada `ShapeN` sea un nodo del árbol | `defenceGkAI.o`, `IsCounter.o`, `IsChanceCounter.o`, `Fcb0IsBallHolderVolante.o`, `IsCheckedTight.o` (§A.4) |
| H36 | Los selectores de arquero son 4 módulos: `defenceGkAI.o` (624 B), `defenceGkAuto.o` (208 B), `defenceGkAutoPk.o` (2.192 B, penales), `offenceGk.o` (1.072 B). En `defenceGkAutoPk.o` aparecen tokens de acción `KP_CATCH`, `KP_PUNCH`, `KP_BLOCK`, `KP_SEEN_OFF` y condiciones `CheckFutureBallPosGoalKeeper`, `CheckBallSpeed`, `Axis PARALLEL/VERTICAL/UPSIDE`. | [V] | `dt18_selector_player.bin.dec` |
| H37 | `defenceGkAI.o` incluye la condición `CheckSetplayKind → RestartKind = FREE_KICK` y `KP_MOVE_FREE_KICK` / `KP_BASE_POSITION`: el arquero tiene un comportamiento específico de tiro libre. | [V] | `[0x80,0x2F0)` |
| H38 | Los selectores de subsistema (5 módulos) se llaman `Fcb0IsBallHolderVolante.o` (¿el volante tiene el balón?), `Fcb0IsBallInRect.o`, `IsChanceCounter.o`, `IsCheckedTight.o` (marcado estrecho), `IsCounter.o` (contra). Son conceptos de IA de equipo con nombre explícito. | [V] nombres / [I] significado | `dt18_selector_sub.bin.dec` |
| H39 | `dt18_selector_match.bin.dec`: `CoachAttackLevelChange.o` (1.200 B) referencia `CoachAttackLevelChange.xml` y `CoachAttackLevel.xml` y contiene los estados `BALANCE`, `OFFENSIVE`, `DEFENSIVE`, con condiciones `CheckMatchStatus = IN_PLAY`, `CheckTimeDesignatedHalf = HALF_2ND`, `CheckTargetGoalDifference` `OVER`/`UNDER`/`EQUAL`. Es el cambio automático de nivel ataque/defensa del entrenador. | [V] nombres; [I] flujo | `[0xF0,0x5A0)` |
| H40 | `dt18_GSR_match.bin.dec` contiene `DropDeep1GSR.o` y `GSRTestSample1.o` (32 B cada uno): muestras de "genre-specific rules" del motor, no reglas de partido. | [V] | `[0x40,0x80)` |

### 3.3 Dificultad de la CPU

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H41 | `cpuLevel.o` (1.232 B) contiene series de 5 valores consecutivos con escalado claro: `60/40/20/10/5`, `120/60/30/15/10`, `30/30/20/10/10`, `4/3/2/1.5/1`, `30/50/95/100/100`, `60/40/20/12/12` y también `2/1.5/1/0.5`. Las series de 5 son el indicio de **cinco niveles de CPU** con parámetros decrecientes/crecientes. | [V] valores / [I] 5 niveles | `dt18_constant_match.bin.dec` `[0x770,0xC40)` |
| H42 | La escala de dificultad visible en la UI es de **6 niveles**: en inglés `Beginner, Amateur, Regular, Professional, Top Player, Super Star` (`eng_all.str.dec` ≈ 8.513, repetido en ≈ 71.092) y en español `Alevín, Cadete, Juvenil, Profesional, Estrella, Leyenda` (`spa_all.str.dec` ≈ 75.376). "Nivel de partido 0 1 2" es un ajuste aparte. | [V] secuencias de texto; [DESC] la correspondencia exacta con las filas de `cpuLevel.o` | `strings\eng_all.str.dec`, `strings\spa_all.str.dec` |
| H43 | `pesSmart.o` (848 B) mezcla enteros que parecen referencias (208, 240, 288, 336, 400, 416, 464, 624, 688, 704, 752, 768, 784, 832) con floats de comportamiento: 0.2, 240, −70, 240, 4, 1.3, 0.85, 200, 10, 500, 75, 150, 350, 300, 25, 190, 160, 140, 0.8, 0.45, 0.7, 0.15, 60, 45, 25, 10, 80, 50, 80, 85, 70, 60, 1.1, 110, 80, 20, 1.7, 1.5, 1.3, 120, 95, 35, 30, 3, 3, 2, 10, 2, 8, 1, 3, 60, 55. | [V] valores / [DESC] semántica | `[0x32D0,0x3620)` |
| H44 | En el EXE existe la clave de script `UpdateCpuLevel` en el contexto online/myClub (`Online/CpuMatch/ProcessMatchUpdateCpuLevel`, `OnlineMyClubCheckUpdateCpuLevel`). La dificultad de CPU es un dato de partido que puede cambiar por contexto online. | [V] símbolo | `konami-strings.txt` líneas 538, 1310, 1338, 2384, 2575 |

### 3.4 Modelos de evaluación del jugador

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H45 | `rating.o` (3.408 B) contiene **las fórmulas de valoración del jugador en el partido como texto**, con pesos explícitos. Ponderaciones leídas: gol `+75…+80`, asistencia `+40`, gol en propia `−40…−60`, gol de penal `−18`, gol de falta `−10`, amarilla `−5…−10`, roja `−40…−50`, atajada `+15`, `GKShootPA` `+20`, remate `+10`, despeje `+3…+10`, corte de pase `+5…+10`, entrada ganada `+8…+10`, pase corto exitoso `+0…+1.5`, pase largo exitoso `+5…+12`, centro exitoso `+7`, regate ofensivo `+8…+10`, goles del equipo `+5…+15`, victoria `+10`, goles rivales `−15`. | [V] texto de las fórmulas / [I] su uso exacto en el HUD | `[0x3620,0x4370)` |
| H46 | Las estadísticas nombradas en esas fórmulas definen el modelo de eventos que el motor registra por jugador: `BallTouch`, `ShootShort/Middle/Long`, `ShootInFrame`, `Goal`, `PKGoal`, `FKGoal`, `OwnGoal`, `Assist`, `PassShort/Success`, `PassThrouhSuccess`, `PassLongSuccess`, `CenteringSuccess`, `TackleSuccess`, `DispossessDelay`, `DispossessPress`, `CutPass`, `Clear`, `Foul`, `OffSide`, `CardYellow`, `CardRed`, `DribbleAttack`, `GKSave`, `GKShootPA`, `Shoot`, `TeamMyScore`, `TeamEnemyScore`, `TeamWin`. | [V] | misma evidencia que H45 |

---

## 4. Tácticas y formaciones

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H47 | `Tactics.bin.dec`: 12.024 B = **1.002 registros de 12 B** = 501 equipos × 2. Columnas: `[u32 tid][u32 bitfield][u32 byte 0..255]` (el tercer campo recorre 0..255). | [V] estructura | §4 de `ESTRATEGIAS.md` y reconteo propio |
| H48 | `TacticsFormation.bin.dec`: 396.792 B = **33.066 registros de 12 B** = 1.002 × 33. Las ranuras recorren `0..10`, `16..26`, `32..42`, dos veces: **dos bloques de 33**, cada uno con **tres grupos de 11**. El primer campo va 0..12 (0 = portero; 1..12 coincide con los 13 puestos de PES). | [V] estructura | §4 de `ESTRATEGIAS.md` |
| H49 | En el primer grupo de cada bloque, 456 de los 501 equipos usan 4 defensores, 34 usan 3 y 11 usan 5: las formaciones por defecto son coherentes con formaciones reales. | [V] conteo / [I] lectura | §4 de `ESTRATEGIAS.md` |
| H50 | Instrucciones tácticas documentadas en la UI: 3 conjuntos de Tácticas Favoritas por plantilla (principal Ofensiva + Defensiva + Personalizada), formación fluida (inicio / con balón / sin balón), 8 sliders (ofrecerse al pase, zona para ofrecerse, cambio de posiciones, presión en la frontal, línea defensiva, cierre de filas, proyección ofensiva, nivel ataque/defensa), estilos de ataque (contraataque, posesión, pase largo, pase corto), zona de ataque (bandas/centro), estilos de defensa (presión frontal, defensa total, red defensiva, empujar a bandas), primer defensa (acometer/contener), mantenimiento de formación vs cambio de posiciones, jugadores en ataque/defensa (niveles numéricos). | [V] textos de la UI | `ESTRATEGIAS.md` §3.4–3.6; offsets 76.5k–133k de `spa_all.str.dec` |
| H51 | Nivel de ataque/defensa con **5 niveles** (cadena explícita); marcaje zonal o al hombre, con "marcaje estrecho" y "delantero liberado" por jugador; **máximo 3** jugadores marcando al mismo rival; **máximo 3** jugadores que se incorporan al remate a balón parado. | [V] textos de la UI | `ESTRATEGIAS.md` §3.6–3.8 |
| H52 | El menú de tácticas en inglés lista: `Defensive / Offensive / Flexible / Offensive / Balanced / Defensive`, `Auto Trigger Setting`, `Auto change`, `Preset Tactics`, `Fluid Formation`, `Main`, `Preset Tactics(Offensive)`, `Preset Tactics(Defensive)`, `Contract Expired`, `Auto Change Attack/Defence Level`, `Go to Simple Settings`. | [V] | `eng_all.str.dec` ≈ 72.180–72.600 |
| H53 | `basePosition.o` es el módulo de equipo más grande (864 B = 216 valores) y `subConcept.o` (208 B) es el que define el concepto de sustitución: la posición base por puesto y la lógica de cambios son los dos parámetros de equipo más desarrollados. | [V] tamaños / [I] lectura | `dt18_constant_team.bin.dec` |
| H54 | Estructura de competición por fase: `CompetitionRegulation.bin` = 153 registros de 148 B: `+0x00` 16 B de metadatos (incluye `u16@0` = eslabón D1→D2, `u16@2` fase, `u16@4` grupo, `u16@6`, `u32@8` string-id de nombre, `u16@12`, `u16@14`), `+0x10` 32 B nombre ASCII, `+0x30` código `NNN_`, `+0x34` descripción japonesa UTF-8. | [V] estructura | `PES_DATABASE_FINDINGS.md` §"Estructura del registro"; `PES2017-AMPLIACION-MOTOR.md` |
| H55 | `CompetitionKind.bin` define 8 tipos de fase: PLAYOFF, GROUPSTAGE, KNOCKOUT, LEAGUE, LEAGUE_2SEASONS, QUALIFICATION_1, QUALIFICATION_2, PRACTICE. | [V] | `PES2017-ANALISIS-COMPLETO.md` §4.2 |

---

## 5. Atributos de jugador, progresión y mercado

### 5.1 Atributos

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H56 | La lista de atributos de jugador de PES 2017 aparece como bloque contiguo en la localización inglesa (≈ 59.880–60.600): `Attack, Defence, Body Balance, Stamina, Dribble speed, Header, Jump, Swerve, Tenacity, Teamwork, Weak Foot Usage, Weak Foot Accuracy, Form, Explosive Power, Kicking Power, Place Kicking, ATK Awareness, DEF Awareness, Attacking Prowess, Defensive Prowess, Goalkeeping, Ball Control, Finishing, Ball Winning, Controlled Spin, Saving, Injury Resistance, Scoring Instinct, Ball Retention, Elusiveness, Final Ball, Vision, Penetration, Work Rate, Intercepting, Physical Strength, Strength in the Air, Long-ball Accuracy, Speed & Agility, Handling, High Balls, 1-on-1, Outfield Skills, Consistency, Corner Kick, Penalties, Combined Ability, Lofted Pass, Low Pass, Body Control, Physical Contact`. | [V] | `strings\eng_all.str.dec` |
| H57 | La versión española repite el mismo bloque con estos nombres (≈ 63.540–64.400): Ataque, Defensa, Equilibrio, Resistencia, Velocidad de regate, Cabeza, Salto, Efecto, Fortaleza mental, Juego en equipo, Uso de pie malo, Precisión pie malo, Regularidad, Fuerza explosiva, Potencia de tiro, Balón parado, Act. ofensiva, Act. defensiva, Destreza en ataque, Defensa, Capacidad de portero, Control de balón, Finalización, Recuperación de balón, … | [V] | `strings\spa_all.str.dec` |
| H58 | Además de los atributos numéricos existen "Habilidades de jugador" (Player Skills) y "Estilos de juego COM". En las listas aparecen nombres como `Knuckle Shot`, `GK Long Throw`, `Speeding Bullet`, `Long Ball Expert`, `Scissors Feint`, `Marseille Turn`, `Sombrero` (eng ≈ 33.565) y arquetipos COM (cazagoles, señuelo, hombre de área, creador, extremo, diez clásico, destructor, lateral ofensivo/defensivo, portero ofensivo/defensivo …). | [V] etiquetas / [I] su función exacta | `ESTRATEGIAS.md` §3.9; `strings\eng_all.str.dec` |

### 5.2 Formato de datos

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H59 | `Player.bin.dec`: 2.367.936 B = **12.333 registros de 192 B** (más 948 en `Player4.bin` DLC). El id de jugador está en `+0x08` (verificado: EMERSON SHEIK = 450 = `c2 01 00 00` coincide con `base_players.json`); los 12.341 ids de las dos tablas coinciden con ese JSON. Nombres en `+0x34` (JP), `+0x62` (corto EN), `+0x90` (completo EN). | [V] id y nombres / [V] tamaño | `PES2017-ANALISIS-COMPLETO.md` §3.3 + correlación propia esta sesión |
| H60 | La región `+0x0C..+0x2F` **no se comporta como bytes de atributos 0..99**: correlacionando las 12.333 filas contra edad/posición conocidas no hay ninguna columna que explique más del 3% (edad) ni del 14% (posición) de las filas. Conclusión: los stats están empaquetados en bits o derivan de otra tabla. | [V] el negativo de correlación / [I] empaquetado en bits | esta sesión: conteo por offset sobre `Player.bin.dec` + `base_players.json` |
| H61 | `PlayerAssignment.bin`: 201.648 B = 12.603 filas de 16 B `[u32 secuencia][u32 player id][u32 team id][u16][u16]`: la tabla de plantillas es la que asigna jugador→equipo. | [V] | `PES2017-ANALISIS-COMPLETO.md` §3.3 |
| H62 | El tope de plantilla es **32**: la UI de edición/traspaso lo declara en un texto de ayuda y la distribución de `PlayerAssignment` llega a 32 con 99 equipos exactamente en 32 (selecciones: 23). 48 no es viable sin reimplementar EXE y save. | [V] texto + distribución | `PES2017-AMPLIACION-MOTOR.md` §1; `strings\spa_all.str.dec` |
| H63 | `Coach.bin.dec`: 54.108 B = **501 entrenadores de 108 B** con nombre en varios idiomas (p. ej. `F. SOTOMAYOR`, `L. COMAS`) y hashes u32. | [V] | esta sesión sobre `real_db_dec\Coach.bin.dec` |
| H64 | `Ball.bin.dec`: 38 balones × 140 B con nombres multilingües (p. ej. `Classic`, `Ordem 4`, `myCLUB Gold`, `WE-PES 2015`); `BallCondition.bin.dec`: 43 × 8 B; `Stadium.bin.dec`: 28 × 272 B con nombres de estadio; `Derby.bin.dec`: 215 × 12 B = tripletas `(tid_a, tid_b, índice)` (p. ej. `100/173/1`, `177/103/2`, `101/179/3`). | [V] | esta sesión sobre `real_db_dec\*.dec` |

### 5.3 Progresión y mercado

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H65 | Registro de acciones de Master League en `.trace` `0x04682E30–0x04682FEF`: `CREATE_SQUAD = 0x13`, `EXPAND_CLUB_ROSTER = 0x10`, `SELL_PLAYER = 0x0F`, etc. En `0x0468315B` se registra el enum de motivo de rechazo myClub `NONE=0, TIMEOUT=1, MAILMAX=2, MEMBERMAX=3`. | [V] | `PES2017-ANALISIS-COMPLETO.md` §6.3 |
| H66 | Acciones de alta de jugador en `.srdata` VA `0x01D53349`: `JOIN_YOUTH`, `JOIN_TRANSFER`, `JOIN_RENTAL`, `JOIN_BACK`, `JOIN_EDIT`, `JOIN`, y roles `ROLE_LEGEND`, `ROLE_BANDIERA`. | [V] | `INFORME_FINAL.md` §4 |
| H67 | `SpecialPlayerAssignmentKind.bin.dec` contiene categorías con nombre: `ML_NEWFACE_ASIA`, `ML_NEWFACE_EURO`, `ML_NEWFACE_SAMERICA`, `ML_NEWFACE_J_LEAGUE`, `JAPAN_RESERVE`, `EXTRA`, `MONTAGE_PRESET`. Son las familias de jugadores especiales que el modo carrera puede generar. | [V] | esta sesión sobre `real_db_dec\SpecialPlayerAssignmentKind.bin.dec` |
| H68 | El mercado se modela con valor de mercado + ojeadores: la ayuda inglesa dice que el valor de mercado es la base del traspaso (`<Market Value>` ≈ 199.488) y el menú de ML tiene preferencias de scouting, lista de ojeados y "Scout Auction" (≈ 210.170–212.399). | [V] textos | `strings\eng_all.str.dec`; flujos `MLNego*` |
| H69 | La progresión de jugador está partida en entrenamiento normal y de habilidad (`MLTraining`, `MLSkillTraining`), contratos (`MLUpdatePlayerContract`), juventud (`MLYouthMemberList`) y roles (`MLTeamRoleList`). | [V] | `flow_dt16\common\script\flow\ML\**` |

---

## 6. Pelota parada, penales y tanda

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H70 | Hay 6 módulos de guía de balón parado en `dt18_constant_match.bin.dec`: `setplayGuideCommon.o` (32 B), `setplayGuideCornerKick.o`, `setplayGuideFreeKickFar.o`, `setplayGuideFreeKickMiddle.o`, `setplayGuideFreeKickNear.o`, `setplayGuideGoalKick.o` (176 B cada uno). | [V] | §A.1 |
| H71 | `setplayGuideCornerKick.o`: `0.8, 32, 96, 160, 5, 50, 30, 0, 2, 5, 16, 14, 8, … 10, 25, … −1, 99, 40, 1, 64, 70, 80, … 3, … 5, 2.5, 4, … 0.6, 0.2, … 112, 128, 144`. `setplayGuideFreeKickNear.o` comparte la estructura con `0.6, 32, 96, 160, 4, 55, 25, 1, 4, 6.5, 16, 14, 3, … 55, 80, … 2.5, 2, … 0.7, 0.2, …`. En `setplayGuideFreeKickNear.o` un valor de 4 B apunta a un nombre interno (`'333?'` en `0x4630`): son tablas de filas de 4. | [V] valores / [I] columnas | `[0x4390,0x4440)` etc. |
| H72 | Los parámetros cambian por tipo de reanudación: primer valor `0.8` en córner y saque de arco frente a `0.6` en tiro libre cercano; en la fila 12 el córner usa `14/8`, el tiro libre cercano `14/3` y el saque de arco `19/17`: no es un bloque genérico. | [V] valores / [I] lectura | §A.1 |
| H73 | `penaltykick.o` (16 B) = exactamente `95.0` y `75.0` y dos ceros. Es el módulo de jugador más pequeño con contenido: el penal está casi todo en código, no en datos. | [V] | `dt18_constant_player.bin.dec` `[0xE30,0xE40)` |
| H74 | La tanda de penales es un flujo propio: `MatchMatchPkOrder.json` y `MatchPrePkOrder.json` (gestión del orden de lanzadores, con transiciones a `MatchPause` / `MatchPostPause` / `MatchPauseWait`). | [V] | `flow_dt16\common\script\flow\Match\MatchPkOrder.json` |
| H75 | El arquero en penales tiene un selector dedicado de 2.192 B (`defenceGkAutoPk.o`) con acciones `KP_CATCH`, `KP_PUNCH`, `KP_BLOCK`, `KP_SEEN_OFF` y condiciones de velocidad del balón, posición futura y eje (`PARALLEL`, `VERTICAL`, `UPSIDE`). | [V] nombres | `dt18_selector_player.bin.dec` |
| H76 | La asignación de lanzadores es una pantalla de estrategia: "Elige quién tira los penaltis", córners izquierdo/derecho, tiros libres lejanos/cercanos y jugadores que se incorporan al remate (máx. 3). | [V] textos | `ESTRATEGIAS.md` §3.8; `strings\spa_all.str.dec` ≈ 77.116 |

---

## 7. Presentación: HUD, cámara, menús y audio

| ID | Hallazgo | Estado | Evidencia |
|---|---|---|---|
| H77 | Cámara: `cameraInplay.o` (352 B) tiene parámetros por fila de 4; la localización lista los tipos de cámara disponibles (`Predeterminada, Lejana, Vertical, Amplia, Zoom, Seguimiento de cámara`) y `MatchCamera.json` es una pantalla propia de selección. | [V] | `dt18_constant_match.bin.dec` `[0x5E0,0x740)`; `strings\spa_all.str.dec` ≈ 168.228 |
| H78 | El HUD de pausa/partido tiene pantallas separadas para: rating del jugador (`MatchPlayerRating`), estadísticas de jugador y de mitad/resultado (`MatchPlayerStats`, `MatchStatsHalf`, `MatchStatsResult`), lista de comandos (`MatchCommandList`), vibración (`MatchControllerVibration`), velocidad (`MatchSpeedSetting`), sonido (`MatchSoundSetting`), repetición directa y highlights de mitad/resultado. | [V] | `flow_dt16\...\Match\*.json` |
| H79 | El modelo de estadísticas que alimenta la presentación es el de H46 (`StatsPlayer*` / `StatsTeam*`), y la valoración final del partido se calcula con las fórmulas de `rating.o` (H45). | [V] | `rating.o` |
| H80 | Audio: `playlist-full.xml` es una lista CRI de cues (`<CueList Num="416">`, `converter_version="20160002"`, `wepes="17"`, `target="CS"`): 416 cues de audio del juego. El menú de opciones tiene una pantalla de soundtrack (`OpSoundTrack.json`) y los comentarios están en los CPK por región (`dt20_<reg>_win.cpk`). | [V] estructura / [V] flujos | `playlist-full.xml`; `flow_dt16\...\Option\OpSoundTrack.json` |
| H81 | El título usa un bucle de datos por idioma: `flow_dt16\common\script\title\TitleLoopData_{ara,chi,eng,fra,jpn,kor,spa,use}.csv`. | [V] | `flow_dt16` |
| H82 | La intro y el arranque son flujos: `Intro\MenuKonamiLogo`, `MenuTitle`, `ProcFileCheck`, `ProcInstall`, `ProcSystemDataLoad`, `MenuBackupErrorMessage`, `MenuBackupLoadSelect`, `MenuSettingToEdit`, `ProcEditBackupLoad/Save`, `ProcStart`, y `FirstFlow\MenuLanguage`, `MenuKeyConfig`, `MenuName`, `MenuPlayerAssistance`. | [V] | `flow_dt16\...\Intro\*.json`, `FirstFlow\*.json` |
| H83 | La interfaz de partido muestra ayudas de control contextuales con nombre propio: "Defensive Line Control" (adelantar/atrasar la línea), "Offside Trap" (×2), "Jockey", "Come to a stop and face the ball", "Manual Cursor". | [V] texto | `strings\eng_all.str.dec` ≈ 139.700 |

---

## 8. Qué adoptar en Rustball (priorizado)

Cada idea se justifica con el hallazgo de este documento. Rustball hoy tiene
`rb-sim` (física, IA, reglas, set pieces, tanda), `rb-data` (modelo editable),
`rb-render`/`rb-ui`/`rb-audio` (ver `DESIGN.md` y `STATUS.md`).

### P0 · Separa decisión de datos (impacto estructural)

1. **Parámetros de simulación en datos, no en código** (H7, H22, H32–H34): PES
   guarda `ball.o`, `gk.o`, `playStyle.o`, `basePosition.o` como tablas numéricas
   con nombre de módulo, separadas del código. Rustball ya tiene JSON propio en
   `rb-core`; conviene que cada dominio de `rb-sim` (balón, arquero, pases,
   defensa) cargue su bloque de parámetros desde un JSON con nombre de módulo en
   vez de constantes dispersas. Esto es lo que permite balancear sin recompilar.
2. **Selectores de decisión como datos con predicados nombrados** (H35–H39):
   PES define la IA de arquero, contraataque, chance y "volante con balón" como
   árboles con nodos `ShapeN` y predicados (`CompareDistBall`, `CheckInRect`,
   `CheckAttackTimer`, `FormationRole`). Rustball puede modelar sus decisiones de
   IA como una tabla de reglas (`condición → transición`) evaluable, en lugar de
   `if` anidados. Beneficio directo: testear una regla sin tocar el motor.
3. **Reglas de partido por modo como tabla** (H18–H20): la tabla de 8 entradas
   `[banco, marcador, titulares, sustituciones]` con banco 7/22/27/33/39 según el
   modo es exactamente el diseño de `CompetitionRules::substitutions` de
   Rustball; ampliarlo a banco variable por modo (amistoso, liga, ML, online) es
   barato y fiel.
4. **Separar los tres contextos de formación** (H48–H50): inicio / con balón /
   sin balón, con "formación fluida" opcional, y tres conjuntos de táctica
   favorita por equipo. Rustball hoy tiene una formación por equipo: adoptar
   `FormationContext { start, with_ball, without_ball }` + `TacticSet` es el salto
   más visible.

### P1 · Sensación de juego (lo que se nota jugando)

5. **Modelo de valoración de partido con pesos explícitos** (H45–H46): las
   fórmulas de `rating.o` muestran qué premia PES: gol +75/+80, asistencia +40,
   atajada +15, roja −40/−50, gol en propia −40/−60, penal −18 y falta −10. Es
   una base excelente para el MVP/nota del HUD de Rustball, con los pesos en un
   JSON editable.
6. **Moral de equipo por eventos** (H27): 21 eventos con deltas de −50 a +50
   (gol, gol en propia, palo/tiro, falta, fuera de juego, contra, robo, presión).
   Rustball tiene urgencia por marcador; una moral por evento que module presión
   y riesgo daría el "momentum" de PES.
7. **Arquero con estados nombrados** (H36–H37, H75): `catch`, `punch`, `block`,
   `seen off`, con chequeos de velocidad y posición futura del balón, y un
   comportamiento específico para tiro libre y otro para penal. Rustball ya
   tiene salida y estirada; agregar esos estados como enum explícito y un
   selector aparte para penales es una mejora acotada.
8. **Cambio automático de nivel ataque/defensa del entrenador** (H39): un
   selector que mira mitad, marcador (`OVER/UNDER/EQUAL`) y estado `IN_PLAY`
   para pasar de `BALANCE` a `OFFENSIVE`/`DEFENSIVE`. Es una regla simple con
   efecto táctico real.
9. **Marcaje y balón parado con límites explícitos** (H51): máximo 3 marcando
   al mismo rival y máximo 3 que se suman al remate. Son límites fáciles de
   implementar y de testear.

### P2 · Profundidad de contenido

10. **Carrera con estaciones separadas** (H15, H65–H69): PES separa contabilidad,
    negociación, scouting, contratos, roles, juveniles y entrenamiento en
    pantallas distintas. Rustball puede crecer la carrera de técnico por
    estaciones independientes (mercado, contratos, juveniles, finanzas) sin
    rehacer el flujo.
11. **Mercado con valor de mercado + ojeadores + subasta** (H68): tres fuentes de
    fichaje (valor, scouting, subasta) con filtros por posición, rol, skill y
    play style. Los filtros por concepto son reutilizables en el editor.
12. **Jugadores especiales por familia** (H67): `ML_NEWFACE_*`, `EXTRA`,
    `MONTAGE_PRESET` sugieren generación de "caras nuevas" por liga de origen y
    presets; Rustball puede tener generadores de juveniles por región y presets.
13. **Tablas de catálogo completas** (H63–H64): balones, estadios, entrenadores y
    rivalidades (`Derby`: tripletas tid/tid/índice) son catálogos pequeños y
    baratos que dan color sin assets de terceros.

### P3 · Presentación

14. **Pausa jerárquica con plan táctico y sustituciones integradas** (H78): el
    menú de pausa de PES no es un overlay simple; Rustball ya tiene `PauseMenu`
    con subs y tácticas, y puede separarlo en grupos como PES.
15. **Pantallas dedicadas de estadísticas y rating** (H78–H79): stats de jugador,
    de mitad y de resultado, más rating, en pantallas propias en vez de un solo
    panel.
16. **Gestión explícita del orden de penales** (H74): pantalla de orden de
    lanzadores antes de la tanda; en Rustball la tanda es interactiva y ese paso
    hoy no existe como pantalla.
17. **Tipos de cámara como lista** (H77): `MatchCamera` con `Predeterminada,
    Lejana, Vertical, Amplia, Zoom, Seguimiento`; Rustball puede exponer la
    misma taxonomía con sus propias cámaras.
18. **Soundtrack y audio por cues** (H80): un menú de soundtrack y un sistema de
    cues (416 en PES) sirve para organizar el audio propio de Rustball.
19. **Bucle de título por idioma** (H81) y **primer arranque con configuración de
    idioma/teclas/nombre/asistencia** (H82): dos flujos baratos que mejoran la
    primera impresión.

### Lo que NO conviene copiar

- Assets (texturas, fuentes, audio, escudos), textos localizados largos o código
  propietario: fuera de alcance legal y técnico.
- El modelo de 139 tablas pesdb con tamaños de registro fijos del EXE (H6–H7):
  es una decisión de PES para poder parchear datos; Rustball con JSON editable
  ya es más flexible.
- La opacidad de los campos empaquetados en bits (H60, H47): Rustball debe
  preferir campos con nombre y documentación.

---

## Anexo A · Inventario de módulos `dt18`

Formato de cada archivo `.dec`: `u32 count`, `u32 name0`, `u32 data_base`, y luego
`count` tripletas `(u32 size, u32 name_offset, u32 end_offset)`. Los nombres son
NUL-terminados y los datos van a continuación. **[V]**

### A.1 `dt18_constant_match.bin.dec` (18.864 B, 23 módulos)

| Módulo | Bytes | Módulo | Bytes |
|---|---|---|---|
| `ball.o` | 608 | `setplayGuideCommon.o` | 32 |
| `blockDebug.o` | 256 | `setplayGuideCornerKick.o` | 176 |
| `cameraInplay.o` | 352 | `setplayGuideFreeKickFar.o` | 176 |
| `command.o` | 48 | `setplayGuideFreeKickMiddle.o` | 176 |
| `cpuLevel.o` | 1.232 | `setplayGuideFreeKickNear.o` | 176 |
| `cursor.o` | 16 | `setplayGuideGoalKick.o` | 176 |
| `feint.o` | 7.584 | `teamEmotion.o` | 448 |
| `injury.o` | 48 | `throwin.o` | 128 |
| `inplayDemo.o` | 32 | `userPlayTendencyTest.o` | 112 |
| `mlScreenShot.o` | 1.792 | | |
| `modeMatchup.o` | 224 | | |
| `pes15Test.o` | 176 | | |
| `pesSmart.o` | 848 | | |
| `rating.o` | 3.408 | | |

### A.2 `dt18_constant_player.bin.dec` (7.008 B, 34 módulos)

`avoid.o` 80 · `ballplayer.o` 16 · `ballplayerAnalyze.o` 16 ·
`ballplayerClear.o` 16 · `ballplayerDebug.o` 480 ·
`ballplayerDribble.o` 288 · `ballplayerFeint.o` 16 · `ballplayerGk.o` 96 ·
`ballplayerPass.o` 192 · `ballplayerSetplay.o` 64 · `ballplayerShoot.o` 32 ·
`block.o` 80 · `centering.o` 160 · `contact.o` 80 · `dribble.o` 80 ·
`flypass.o` 256 · `freekick.o` 16 · `freemove.o` 80 · `gk.o` 128 ·
`goalKick.o` 32 · `grounderpass.o` 256 · `matchup.o` 48 · `motivation.o` 32 ·
`moveOnPass.o` 32 · `passget.o` 208 · `penaltykick.o` 16 · `playStyle.o` 1.872 ·
`press.o` 16 · `reaction.o` 16 · `shoot.o` 320 · `sliding.o` 32 ·
`tackle.o` 176 · `throughpass.o` 480 · `trap.o` 448

### A.3 `dt18_constant_team.bin.dec` (3.760 B, 16 módulos)

`basePosition.o` 864 · `centeringGet.o` 16 · `combination.o` 288 ·
`defence.o` 144 · `defenceCover.o` 144 · `defenceMark.o` 320 ·
`diagonalRun.o` 96 · `lineBreak.o` 64 · `overlap.o` 32 · `pairAnime.o` 208 ·
`pullAway.o` 48 · `selectorVision.o` 224 · `spaceRun.o` 336 ·
`subConcept.o` 208 · `support.o` 240 · `teamId.o` 112

### A.4 Selectores

| Archivo | Módulos |
|---|---|
| `dt18_selector_match.bin.dec` (1.440 B) | `audienceEvent.o` 160 · `CoachAttackLevelChange.o` 1.200 |
| `dt18_selector_player.bin.dec` (4.224 B) | `defenceGkAI.o` 624 · `defenceGkAuto.o` 208 · `defenceGkAutoPk.o` 2.192 · `offenceGk.o` 1.072 |
| `dt18_selector_sub.bin.dec` (5.296 B) | `Fcb0IsBallHolderVolante.o` 1.280 · `Fcb0IsBallInRect.o` 352 · `IsChanceCounter.o` 1.632 · `IsCheckedTight.o` 560 · `IsCounter.o` 1.312 |
| `dt18_GSR_match.bin.dec` (128 B) | `DropDeep1GSR.o` 32 · `GSRTestSample1.o` 32 |

### A.5 Otros

| Archivo | Módulos |
|---|---|
| `dt18_constant_stadium.bin.dec` (12.000 B) | 26 módulos `demoarea_stNNN.o` de 432 B + `studiumPositionData.o` 432 |
| `dt18_constant_stadiumReserve.bin.dec` (17.152 B) | 36 `demoarea_*` de 432 B + `demoarea_st050.o` |

---

## Anexo B · Evidencia y reproducción

```
E:\Projects\PES\PES 2017\
  game\app\PES2017.exe                        # PE32 x86, 110.180.352 B
  real_db_dec\
    dt18_constant_match.bin.dec               # 18.864 B, 23 módulos (ball.o, cpuLevel.o, rating.o, ...)
    dt18_constant_player.bin.dec              # 7.008 B, 34 módulos (gk.o, playStyle.o, trap.o, ...)
    dt18_constant_team.bin.dec                # 3.760 B, 16 módulos (basePosition.o, defenceMark.o, ...)
    dt18_selector_match.bin.dec               # CoachAttackLevelChange.o
    dt18_selector_player.bin.dec              # defenceGkAI / Auto / AutoPk / offenceGk
    dt18_selector_sub.bin.dec                 # IsCounter, IsChanceCounter, Fcb0Is*, IsCheckedTight
    dt18_GSR_match.bin.dec
    Player.bin.dec                            # 12.333 x 192 B
    Tactics.bin.dec                           # 1.002 x 12 B
    TacticsFormation.bin.dec                  # 33.066 x 12 B
    Ball.bin.dec / BallCondition.bin.dec / Derby.bin.dec / Stadium.bin.dec / Coach.bin.dec
    SpecialPlayerAssignmentKind.bin.dec
  strings\eng_all.str.dec                     # atributos, dificultad, tácticas, ayudas
  strings\spa_all.str.dec                     # idem en español
  flow_dt16\common\script\flow\**             # 2.081 JSON de pantallas
  playlist-full.xml                          # CueList CRI de 416 cues
  PES2017-ANALISIS-COMPLETO.md                # secciones, cargador pesdb, tablas, formato Player/Team
  MATCH_RULES_FINDINGS.md                    # tabla de reglas confirmada en runtime (PID 29780)
  PES_DATABASE_FINDINGS.md                   # pipeline CPK -> @UTF -> WESYS
  PES2017-AMPLIACION-MOTOR.md                 # tope de 32, competiciones, regulación
  INFORME_FINAL.md                           # strings de ML/plantilla/filial

Rustball (contexto de diseño):
  rustball\docs\ESTRATEGIAS.md               # tácticas PES ya documentadas (offsets de strings)
  rustball\docs\PES_MENU_RESEARCH.md         # arquitectura de menús
  rustball\DESIGN.md / STATUS.md             # crates y estado
```

**Herramientas usadas:** Python 3.14 (`C:\Python314\python.exe`), `pefile` y
`capstone` (para el EXE), PowerShell 7 (inventario de archivos y hexdump).
No hay Ghidra ni radare2 en el entorno, así que no se levantó pseudocódigo del
`.trace` en esta sesión.

---

## Anexo C · Qué no se pudo verificar ([DESC])

1. **Semántica campo por campo de `ball.o`, `shoot.o`, `throughpass.o`, `gk.o`,
   `cpuLevel.o`, `pesSmart.o`**: se tienen los valores exactos, pero no hay
   símbolos ni nombres de campo que permitan atribuirlos con certeza.
2. **Reglas del árbitro**: no existe un módulo ni una tabla de parámetros del
   árbitro en lo decodificado; la lógica está en `.trace` sin parámetros
   localizados.
3. **Mapeo dificultad ↔ filas de `cpuLevel.o`**: la UI muestra 6 nombres y
   `cpuLevel.o` sugiere series de 5.
4. **Atributos dentro de `Player.bin`**: la región `+0x0C..+0x2F` está empaquetada
   en bits o cruza tablas; el layout exacto sigue sin decodificar.
5. **Texto completo de los menús retail**: los `.bin` de piezas de menú están
   empaquetados/cifrados; sólo se leyó estructura y flujo.
6. **Valores de audio**: se verificó la estructura de la lista de cues (416), no
   el contenido de cada cue.
7. **Comportamiento en ejecución**: esta sesión no ejecutó el juego; todo el
   análisis es estático salvo la tabla de reglas citada de la sesión previa.

---

## Anexo D · Conteo de hallazgos

Se numeraron **83 hallazgos** (H1–H83). Estado: **81 [V]** (al menos 25 exigidos),
**1 [I]** (H24, interpretación de `ball.o`) y **1 [DESC]** (H21, reglas del
árbitro); además varios hallazgos [V] llevan una nota secundaria [I] o [DESC]
para el significado semántico de los valores. El criterio para contar [V]: hay
un byte, offset, símbolo, texto o conteo reproducible citado en la fila.
