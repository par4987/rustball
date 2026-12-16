# PES 2017 · Lectura completa y consolidada

Documento de una sola pasada de contexto largo sobre **todo** el material de PES 2017
disponible en el workspace (`E:\Projects\PES\PES 2017`). Consolida lo ya investigado en
`rustball\docs\` y en los informes de la raíz, y agrega la lectura directa de las fuentes
primarias.

- **Ejecutable leído:** `game\app\PES2017.exe` (110.180.352 B, PE32 x86, PE verificado con `pefile`).
- **Herramientas:** Python 3.14 + `pefile` 2024.8.26 + `capstone` 5.0.7, PowerShell 7.
- **Método (leanrea):** evidencia primero; slices en vez de volcados; cada afirmación se
  marca y cita su fuente; lo no encontrado se declara desconocido, no "ausente".
- **Regla legal:** no se copian textos, imágenes, audio ni assets de Konami. Se describen
  estructura y comportamiento; los identificadores técnicos (nombres de tablas, módulos,
  enums, archivos) se citan sólo como referencia.

## Leyenda

| Marca | Significado |
|---|---|
| **[V]** | Verificado sobre bytes/archivos reales en esta pasada (se cita ruta y offset, conteo o sección). |
| **[I]** | Inferido: conclusión razonada a partir de la evidencia, sin confirmación directa. |
| **[?]** | Desconocido: se buscó y no se pudo verificar, o no hay consumidor a la vista. No significa "no existe". |

---

## 0. Resumen ejecutivo

1. **El inventario está completo y cuadra.** Los 5 directorios textuales suman
   2.302 archivos y los binarios pesdb cubren el 100 % de las 139 tablas que el EXE
   declara cargar (`real_db_dec`: 162 `.dec` + 9 `.raw`; las 139 tablas están
   presentes) **[V]**.
2. **Los tamaños de registro ya no son inferencia:** se volcó el array de 139
   entradas del EXE (`0x020D43F0`, nombres en `0x024F7520`) y coincide con los
   tamaños medidos en disco (Team 1400, Player 192, Country 1348, Coach 108,
   Stadium 272, Ball 140, Boots 304, Glove 204, Competition 32, CompetitionEntry 12,
   CompetitionKind 88, CompetitionRegulation 148, PlayerAssignment 16,
   SpecialPlayerAssignment 8, Derby 12, Tactics 12, TacticsFormation 12) **[V]**.
3. **El árbol de menús quedó reconstruido como grafo:** 2.081 nodos JSON, **2.691
   documentos JSON recuperados** (no sólo el primero de cada archivo), **1.984
   transiciones `to`**, 949 destinos distintos, **1.928 transiciones resueltas** a un
   nodo existente y sólo 56 sin resolver (19 destinos) **[V]**.
4. **Las 8 entradas de `0x030B9258` son una tabla de saltos de un `switch`, no una
   tabla de reglas de partido.** El desensamblado muestra
   `jmp dword ptr [edx*4 + 0x030B9258]` y las 8 entradas valen
   `0x030B9207`×4, `0x030B9216`, `0x030B921B`, `0x030B9221`, `0x030B9227`; los bytes
   `07 92 0B 03` que se leyeron como "banco 7 / marcador 0x92 / titulares 11 /
   cambios 3" son exactamente esos punteros de código en little-endian **[V]**.
   La conclusión anterior queda refutada (ver §4).
5. **La tabla de secciones de `PES2017-ANALISIS-COMPLETO.md` estaba en RVA, no VA.**
   El PE real tiene **14 secciones** (no 11) con `.srdata` en `0x00401000`,
   `.xtls` en `0x01EA5000`, `.trace` en `0x02A00000` y `.data` en `0x047DD000`
   **[V]**. Las direcciones puntuales citadas en ese informe sí son VA correctas y
   se re-verificaron acá.
6. **La localización son 202 bancos con 11.116 cadenas por idioma**, con la misma
   estructura en inglés, español y alemán; el alemán es el más grande (936.048 B),
   luego el español (912.288 B) y luego el inglés (837.632 B) **[V]**.
7. **dt18 son 9 archivos con 149 módulos nombrados** (23+34+26+37+16+2+2+4+5),
   cada uno con su tabla de tripletas `(offset, size, nameId)` cuyos offsets son
   acumulativos (`offset_i + size_i = offset_{i+1}`) **[V]**.
8. **Los flujos de menú traen JSON seguido de un cuerpo opaco** de alta entropía
   (marca `0A 1A 0C 46` en 899 de 1.131 colas), y 924 archivos empiezan o terminan
   a mitad de JSON. No se identificó el códec (no es zlib/gzip/bz2/lzma/raw-deflate)
   **[V lo negativo / ? el códec]**.
9. **Las correcciones de los informes previos se mantienen** (Team 501×1400,
   Player 12.333×192, Country 220×1348, Stadium 28×272) y se confirman por
   aritmética exacta de tamaño, no por confianza en el informe **[V]**.
10. **Lo que sigue desconocido está acotado y listado** en §5: códec de los cuerpos
    de flujo, semántica campo a campo de los módulos `.o`, bits restantes de
    `Player.bin`, campos 2.º/3.º de `Tactics.bin`, relación entre las formas XML y
    binarias de dt18, y el cifrado del save de Master League, entre otros.

---

## 1. Inventario de fuentes leídas

| Fuente | Archivos | Bytes | Contenido | Estado |
|---|---:|---:|---|---|
| `real_db_dec\` | 171 (162 `.dec` + 9 `.raw`) | 4.780.300 | Las 139 tablas pesdb + 9 constantes dt18 + 23 `.dec` extra | Leída |
| `pristine_db\` | 9 | 3.654.832 | Copias prístinas (Player, Team, Country, Competition*, Team4, TeamColor) | Leída |
| `strings\` | 3 | 2.685.968 | `eng_all`, `spa_all`, `ger_all` (`.str.dec`) | Leída |
| `flow_dt16\` | 2.089 | 991.956 | 2.081 JSON de flujo + 8 CSV de título | Leída |
| `flow_dt00\` | 39 | 20.259.525 | Assets comunes de menú + 2 JSON de flujo | Leída |
| `extracted\` | 7 | 25.299 | `constant_*.bin` (XML/TinyXML y binario) y `constant_tutorial.bin` | Leída |
| `extracted_bin\` / `extracted_bin2\` | 6 / 2 | 442.224 / 663.448 | Payloads opacos y `.raw` de tablas de menú | Cabeceras |
| `cpk\` | 570 | 3.340.706 | `pesdb`, `flow`, `dt90` (506 archivos de debug), `etc`, `dt10` | Leída/parcial |
| `game\` | 276 | 12.116.111.273 | `PES2017.exe` + 91 CPK de datos (11,7 GB) | EXE leído; CPK inventariados |
| `iso-extract\` | 18 | 11.589.400.317 | Imagen ISO desempaquetada | Inventario |
| `patched\` | 46 | 147.484.941 | Artefactos parcheados | Inventario |
| `real_db\` | 153 | 1.015.524 | Tablas WESYS crudas | Inventario |
| `tools\` | 16.091 | 3.971.743.130 | Herramientas/entorno | Inventario |
| `data\` | 478 | 1.893.232 | Datos auxiliares del workspace | Inventario |
| `shots\` | 142 | 54.881.612 | Capturas (material visual, no leído acá) | Inventario |
| `squads\` | 41 | 83.105 | Planteles en JSON/texto | Inventario |
| Informes `.md` de la raíz | 16 | ~180 KB | Análisis 2017 de este workspace | Leídos/cruzados |
| `rustball\docs\*.md` | 16 | ~500 KB | Informes de ingeniería inversa de rondas previas | Leídos/cruzados |

---

## 2. Índice por subsistema

Cada entrada es una afirmación atómica con estado y evidencia. Las rutas son relativas a
`E:\Projects\PES\PES 2017\` salvo las de Rustball (`rustball\`).

### 2.1 Ejecutable y capa PE

| ID | Est. | Hallazgo | Evidencia |
|---|---|---|---|
| IDX-001 | [V] | `PES2017.exe` es PE32 x86 (`Machine=0x14C`), ImageBase `0x00400000`, EntryPoint `0x043D6000`, Subsystem GUI (2), 110.180.352 B. | `pefile` sobre `game\app\PES2017.exe` |
| IDX-002 | [V] | El PE tiene **14 secciones**: `.srdata`, `.sdata`, `.xtls`, `.code`, `.text`, `.idata`, `.trace`, `.xcode`, `.data1`, `.reloc`, `.link`, `.xtext`, `.data`, `.edata`. | Cabecera PE |
| IDX-003 | [V] | `.srdata` VA `0x00401000` (27.787.264 B), `.xtls` VA `0x01EA5000` (6.042.112 B), `.code` VA `0x02468000` (5.388.092 B), `.trace` VA `0x02A00000` (31.097.123 B, RWX), `.data` VA `0x047DD000` (38.670.802 B, RWX). | Cabecera PE |
| IDX-004 | [V] | Las secciones de código son RWX (`0xE0000020`/`0xE0000060`): no hay packer ni ofuscación; el código x86 es legible en disco. | Cabecera PE |
| IDX-005 | [V] | El binario contiene **671.325 cadenas ASCII de ≥4 caracteres**, base del vocabulario de símbolos del motor. | Conteo por regex sobre el archivo |
| IDX-006 | [V] | Vocabulario `PAD_ID_*`: **36 valores distintos** (entradas abstractas). | `.xtls`, p. ej. `PAD_ID_OFFSIDE_TRAP` en VA `0x01F5BE8C` |
| IDX-007 | [V] | Vocabulario `PAD_COMMAND_KIND_*`: **111 valores distintos** (acciones de juego). | `.xtls`, p. ej. `PAD_COMMAND_KIND_GK_SAVING` VA `0x01F5B448` |
| IDX-008 | [V] | Vocabulario `FEINT_KIND_*`: **115 valores distintos**; `GK_*`: **222**; `KP_*`: **33**; `TR_*`: **37**; `RESTART_*`: **23**; `HALF_*`: **22**. | Conteo por regex sobre las cadenas del EXE |
| IDX-009 | [V] | Clases RTTI del HUD de partido: **51 nombres únicos** del namespace `Screen@match2D` (p. ej. `Manager`, `Radar`, `PkScore`, `ModelStaminaGauge`). Es el único namespace `@Screen@` encontrado. | Patrón `.?AV*@Screen@match2D@@` |
| IDX-010 | [V] | El cargador de pesdb está en VA `0x35D0216`: `cmp eax,0x8B` (139), `lea esi,[eax*4]`, `mov eax,[esi+0x24F7520]` (nombres), `push "cpk_dat/common/etc/pesdb"`, `push "%s/%s"`, `mov ecx,[esi+0x20D43F0]` (tamaños), `call 0x35D06F1`. | Desensamblado capstone del slice |
| IDX-011 | [V] | El array de nombres (`0x024F7520`) tiene exactamente 139 punteros y el de tamaños (`0x020D43F0`) 139 `u32`; se volcaron completos y son paralelos. | Lectura directa por VA |
| IDX-012 | [V] | Las cadenas `MEMBERMAX` (`0x021ECBA4`) y `MAILMAX` (`0x021ECBB0`) existen una sola vez, en `.xtls`; `advantageousRateNormal` en `0x0223CBE8`; `cornerKickTime1` en `0x0223A45C`; `throwinLengthDf` en `0x02234110`; `CheckDistanceOffsidePlayerAndOffsideLine` en `0x0214A6D0`. | Búsqueda de bytes + mapeo PE |
| IDX-013 | [V] | `cpk_dat/common/etc/pesdb` aparece 2 veces (`0x020D461C`, `0x02164BE4`); `WESYS` 1 vez (`0x02160D80`). | Búsqueda de bytes |
| IDX-014 | [V] | De 18 VAs de cadenas cotejadas, 3 coinciden exactas con los informes previos (`MEMBERMAX`, `cpk_dat/common/etc/pesdb`, `WESYS`) y 15 difieren: la mayoría en `0x4020000` (p. ej. `advantageousRateNormal` previo `0x01E3ABE8` vs real `0x0223CBE8`) y otras en `0x400000`. Se corrige en §4. | Comparación con los informes citados |

### 2.2 Base de datos pesdb

| ID | Est. | Hallazgo | Evidencia |
|---|---|---|---|
| IDX-015 | [V] | El EXE declara **139 tablas pesdb** = 26 nombres distintos × variantes: 15 tablas con 7 variantes (105), 4 `InstallVersion*` con 5 (20) y 7 tablas con 2 (14) — 5 catálogos más las 2 de orden de estadios. | Volcado de `0x024F7520` |
| IDX-016 | [V] | Tamaños de registro (EXE): Team 1400 · Player 192 · Country 1348 · Coach 108 · Stadium 272 · Ball 140 · Boots 304 · Glove 204 · Competition 32 · CompetitionEntry 12 · CompetitionKind 88 · CompetitionRegulation 148 · PlayerAssignment 16 · SpecialPlayerAssignment 8 · Derby 12 · Tactics 12 · TacticsFormation 12 · BallCondition 8 · StadiumOrder 8 · StadiumOrderInConfederation 8 · DeleteList 4 · InstallVersion 4. | `0x020D43F0` + nombres |
| IDX-017 | [V] | `real_db_dec` contiene las 139 tablas del EXE (cobertura 100 %) más 23 `.dec` extra: 9 de dt18, 7 `InstallVersionPlayer*` y 7 `SpecialPlayerAssignmentKind*`. | Cruce contra la lista del EXE |
| IDX-018 | [V] | `Team.bin.dec` = 701.400 B = **501 registros × 1400 B** (la cadena japonesa del registro 0 está en +24 y la del registro 1 en +1427, stride 1400). `Team4.bin.dec` = 44.800 B = 32 × 1400. | `real_db_dec\Team.bin.dec`; aritmética y offsets de cadenas |
| IDX-019 | [V] | El registro de Team contiene el nombre en japonés (+0x18) y un bloque de ~13 ranuras de nombre localizado (la primera en +0x5E) más campos numéricos al inicio (tipo de equipo en +0x02, id en +0x08, string-id del nombre en +0x14). | `real_db_dec\Team.bin.dec`, registro 0 |
| IDX-020 | [V] | `Player.bin.dec` = 2.367.936 B = **12.333 registros × 192 B**, con ids distintos (primer id = 450), nombre JP en +0x34, nombre corto EN en +0x62 y nombre completo EN en +0x90. | `real_db_dec\Player.bin.dec` |
| IDX-021 | [V] | `Player4.bin.dec` = 182.016 B = 948 × 192 (DLC). | Aritmética |
| IDX-022 | [V] | `PlayerAssignment.bin.dec` = 201.648 B = **12.603 filas × 16 B**; 470 equipos distintos; el máximo por equipo es **32** (varios equipos exactamente en 32). | `struct.unpack('<IIIHH')` sobre el archivo |
| IDX-023 | [V] | `Country.bin.dec` = 296.560 B = **220 registros × 1348 B** (220×1348 exacto; nombre JP en +0x4E y siguiente registro en +1.426). `Country4` es idéntico byte a byte. | `real_db_dec\Country.bin.dec` |
| IDX-024 | [V] | `Coach.bin.dec` = 54.108 B = **501 × 108**; `Coach4` = 3.456 B = 32 × 108. | Aritmética |
| IDX-025 | [V] | `Stadium.bin.dec` = 7.616 B = **28 × 272**; `Stadium3` = 4.896 B = 18 × 272 (y difiere de la base). | Aritmética |
| IDX-026 | [V] | `Ball.bin.dec` = 5.320 B = 38 × 140; `Boots.bin.dec` = 11.248 B = 37 × 304; `Boots3` = 11.552 B = 38 × 304; `Glove.bin.dec` = 2.244 B = 11 × 204. | Aritmética |
| IDX-027 | [V] | `Competition.bin.dec` = 1.952 B = **61 × 32** (`[u32 flags][28 B nombre ASCII]`). | Hexdump + aritmética |
| IDX-028 | [V] | `CompetitionEntry.bin.dec` = 9.636 B = **803 × 12**; `Derby.bin.dec` = 2.580 B = 215 × 12. | Aritmética |
| IDX-029 | [V] | `CompetitionKind.bin.dec` = 704 B = **8 × 88** (8 tipos de fase): el nombre japonés del registro 0 está en +4 y el del registro 1 en +92 (stride 88); `CompetitionKind4` idéntico. | Aritmética + stride de cadenas + comparación |
| IDX-030 | [V] | `CompetitionRegulation.bin.dec` = 22.644 B = **153 × 148** (una fase por registro). | Aritmética |
| IDX-031 | [V] | `Tactics.bin.dec` = 12.024 B = **1.002 × 12** (501 equipos × 2); el tercer `u32` recorre 0..255 con **207 valores distintos**. | Aritmética + conteo |
| IDX-032 | [V] | `TacticsFormation.bin.dec` = 396.792 B = **33.066 × 12** = 501 × 66; las ranuras son exactamente 33 valores (`0..10`, `16..26`, `32..42`) y el primer campo (puesto) va 0..12. | Aritmética + conjuntos |
| IDX-033 | [V] | `TacticsFormation4` = 25.344 B = 32 × 66 × 12; `Tactics4` = 768 B = 32 × 2 × 12; `PlayerAssignment4` = 15.168 B = 948 × 16: el paquete DLC agrega 32 equipos y 948 jugadores. | Aritmética |
| IDX-034 | [V] | `SpecialPlayerAssignmentKind.bin.dec` = 952 B = **7 × 136** (categorías con nombre); no figura en la lista de 139 tablas del EXE. | Aritmética + cruce |
| IDX-035 | [V] | `SpecialPlayerAssignment.bin.dec` = 1.552 B = 194 × 8. | Aritmética |
| IDX-036 | [V] | Los 21 archivos `InstallVersion*.bin.dec` son de 4 B de registro; los de `InstallVersionPlayer*` (7) no están en la lista del EXE. | Cruce |
| IDX-037 | [V] | `cpk\pesdb\Team.dec` (701.400 B) es la misma tabla base; `Team2.dec` = 50.400 B = **36 × 1400**; `Player2.dec` = 213.312 B = 1.111 × 192; `TacticsFormation2.dec` = 28.512 B = 36 × 66 × 12; `Tactics2.dec` = 864 B = 36 × 2 × 12; `Coach2.dec` = 3.888 B = 36 × 108. | Aritmética sobre `cpk\pesdb\` |
| IDX-038 | [V] | Hay un paquete de datos de **36 equipos** en `cpk\pesdb\*2` que no coincide con el DLC de 32 equipos de `real_db_dec\*4`: son dos slots de datos distintos. | Comparación de conteos |
| IDX-039 | [I] | Las variantes `1..6` de cada tabla son slots de datos cargados como override (sólo base y `4` tienen datos en esta instalación), y cada slot puede tener su propio tamaño. | Patrón de tamaños del Anexo A |
| IDX-040 | [V] | Las tablas planas tienen registros de longitud fija y campos de nombre NUL-terminados con padding; el conteo de filas no está en el EXE (se deriva de tamaño/registro). | Cargador `0x35D0216` + tablas |

### 2.3 Constantes y selectores dt18

| ID | Est. | Hallazgo | Evidencia |
|---|---|---|---|
| IDX-041 | [V] | Formato de `dt18_*.bin.dec`: `u32 count`, `u32 8`, y `count` tripletas `(u32 offset, u32 size, u32 nameId)`; los nombres NUL-terminados están a continuación y los datos en `[offset, offset+size)`. | Parseo propio de los 9 archivos |
| IDX-042 | [V] | Los offsets son acumulativos: `offset_i + size_i = offset_{i+1}` (verificado en match y team). | `dt18_constant_match`, `dt18_constant_team` |
| IDX-043 | [V] | Módulos dt18: **149** en total = match 23 + player 34 + stadium 26 + stadiumReserve 37 + team 16 + GSR 2 + selector_match 2 + selector_player 4 + selector_sub 5. | Conteo por archivo |
| IDX-044 | [V] | Módulos de `dt18_constant_match`: `ball.o`, `blockDebug.o`, `cameraInplay.o`, `command.o`, `cpuLevel.o`, `cursor.o`, `feint.o`, `injury.o`, `inplayDemo.o`, `mlScreenShot.o`, `modeMatchup.o`, `pes15Test.o`, `pesSmart.o`, `rating.o`, `setplayGuideCommon/CornerKick/FreeKickFar/Middle/Near/GoalKick.o`, `teamEmotion.o`, `throwin.o`, `userPlayTendencyTest.o`. | Tabla de nombres del archivo |
| IDX-045 | [V] | Módulos de `dt18_constant_player`: 34, entre ellos `ballplayer*.o` (11), `gk.o`, `playStyle.o`, `trap.o`, `throughpass.o`, `shoot.o`, `passget.o`, `tackle.o`, `freekick.o`, `goalKick.o`, `penaltykick.o`, `press.o`, `matchup.o`, `motivation.o`, `reaction.o`. | Tabla de nombres |
| IDX-046 | [V] | Módulos de `dt18_constant_team`: 16 (`basePosition.o`, `defence*.o`, `spaceRun.o`, `lineBreak.o`, `overlap.o`, `diagonalRun.o`, `pullAway.o`, `support.o`, `combination.o`, `subConcept.o`, `selectorVision.o`, `teamId.o`, `centeringGet.o`, `pairAnime.o`). | Tabla de nombres |
| IDX-047 | [V] | Selectores: `defenceGkAI.o`, `defenceGkAuto.o`, `defenceGkAutoPk.o`, `offenceGk.o` (player); `Fcb0IsBallHolderVolante.o`, `Fcb0IsBallInRect.o`, `IsChanceCounter.o`, `IsCheckedTight.o`, `IsCounter.o` (sub); `audienceEvent.o`, `CoachAttackLevelChange.o` (match); `DropDeep1GSR.o`, `GSRTestSample1.o` (GSR). | Tablas de nombres |
| IDX-048 | [V] | Los módulos son bloques binarios: secuencias de `u32` (a menudo offsets internos a sub-bloques, p. ej. `blockDebug.o` = `0x30,0xD0,0xF0`) mezcladas con `f32` IEEE (p. ej. `ball.o` empieza `1.0, 1.0, 7.0, 12.0, 2.0`). | Hexdump/slice de los payloads |
| IDX-049 | [V] | Los pools de nombres de los selectores contienen predicados y tokens (`CheckInRect`, `CompareDistBall`, `CompareAngle`, `BaseTransKind`, `FormationRole`, `CheckAttackTimer`, `KP_CATCH`, `KP_PUNCH`, `KP_BLOCK`, `BALANCE`, `OFFENSIVE`, `DEFENSIVE`). | Cadenas dentro de los módulos |
| IDX-050 | [I] | Los módulos mezclan offsets internos, enteros pequeños y floats en la misma estructura; no hay nombres de campo, así que la atribución campo→significado no es verificable sólo con los datos. | Misma evidencia |
| IDX-051 | [V] | Los `.raw` de dt18 son contenedores WESYS: cabecera `00 10 51 "WESYS"`, tamaños y payload zlib (`78 DA`); el tamaño descomprimido declarado coincide con el `.dec` (p. ej. 18.864). | `real_db_dec\dt18_constant_match.bin.raw` |
| IDX-052 | [?] | La variante de cabecera WESYS con byte `0x51` (en vez de `0x81`/`0x00`) no está documentada; el significado del campo `0x0F78` tampoco. | Misma evidencia |

### 2.4 Flujos y menús

| ID | Est. | Hallazgo | Evidencia |
|---|---|---|---|
| IDX-053 | [V] | `flow_dt16` tiene 2.089 archivos: 2.081 `.json` en 77 directorios + 8 `.csv` de título (`TitleLoopData_<idioma>.csv`). | Inventario recursivo |
| IDX-054 | [V] | Se recuperaron **2.691 documentos JSON** en esos archivos (algunos archivos contienen varios): 1.715 archivos con 1, 286 con 2, 49 con 3, y casos de hasta 44; 13 archivos no tienen ninguno. | Escaneo de `{` + `json.loads` con decodificador tolerante |
| IDX-055 | [V] | Tipos de pantalla declarados (`data.type`): `menu` 699, `process` 435, `command` 31; 1.526 documentos sin `data` son continuaciones (transiciones sueltas). | Agregación sobre los 2.691 documentos |
| IDX-056 | [V] | El esquema es `events.<opción>.{to,go,clear,fadeStart,fadeEnd,bgType}` + `data.{type,bgId,dialog}`; `go` ∈ {forward, backward}; `clear` casi siempre `all`. | Documentos de muestra |
| IDX-057 | [V] | Hay **272 nombres de evento distintos**; los más usados: `return` (775), `proceed` (755), `0_error` (35), `0_skip` (24), `1_errorcompe` (10), `0_buy_pespoint` (9), `0_nodata` (9), `0_squadedit` (8). El prefijo numérico ordena los ítems de menú. | Agregación |
| IDX-058 | [V] | Hay **1.984 transiciones `to`** y 949 destinos distintos; **1.928** resuelven a un archivo de flujo existente y **56** no (19 destinos, p. ej. `Edit/Player/EditPlMontagePicSetting` ×30, `Common/CmnFinanceCheck` ×4). | Grafo construido sobre rutas normalizadas |
| IDX-059 | [V] | Hay **576 nodos raíz** (sin entrada, con salida) y **917 nodos terminales** (sin salida), consistente con un grafo de pantallas dirigido, no un árbol. | Grafo |
| IDX-060 | [V] | Hubs por grado de entrada: `Online/MyClub/MenuSquadEdit` (64), `TopMenu/TopMenu` (38), `Common/CmnPostMenuReturn` (33), `Online/MyClub/ProcessGetMainMenuInfoShort` (30), `Online/Lobby/LobbyRoomList` (18), `Online/Compe/ProcEnd` (16). | Grafo |
| IDX-061 | [V] | Reparto de archivos por modo: Online 1.073, Edit 333, Common 204, ML 99, Match 76, Option 58, League 43, Compe 42, BL 40, Intro 25, Exhibition 23, Tutorial 15, FirstFlow 12, PDMatch 10, TopMenu 9, BugCheck 6, StrmInstall 6, Viewer 3, raíz 3. | Conteo por directorio |
| IDX-062 | [V] | Transiciones por modo (mismo orden): Online 1.113, Edit 341, Common 143, ML 87, Match 53, Option 47, League 34, Compe 47, BL 28, Intro 16, Exhibition 22, Tutorial 9, FirstFlow 12, PDMatch 7, TopMenu 17. | Grafo |
| IDX-063 | [V] | Ejemplo de cadena de amistoso: `TopMenu/TopMenu → Exhibition/ExhibiMatchInit → … → Match/MatchSetup`; `MatchSideSetting` contiene el evento de inicio de partido. | `flow_dt16\...\TopMenu\TopMenu.json`, `Exhibition\ExhibiMatchInit.json` |
| IDX-064 | [V] | `MatchPause.json` contiene 9 documentos: el primero declara `0_keyconfig`, `1_assistance` y `return`; los siguientes son transiciones a `MatchReplay`, `MatchCamera`, `MatchExitDialogPause`, etc. | `flow_dt16\...\Match\MatchPause.json` |
| IDX-065 | [V] | `Online/MyClub/MenuSquadEdit.json` contiene 12 documentos y es el hub más referenciado del grafo (64 entradas). | `flow_dt16\...\Online\MyClub\MenuSquadEdit.json` |
| IDX-066 | [V] | Los flujos son data-driven: el motor identifica cada pantalla por un string registrado (`ScriptBind`), sin `main()` monolítico. | Cargador de pesdb + strings de tareas en `.xtls` |
| IDX-067 | [V] | `flow_dt00` son 39 archivos: assets comunes de menú (fuentes, texturas, títulos, modelo de personaje) + 2 JSON de flujo; uno de ellos (`Intro/MenuTitle.json`) está cifrado/empaquetado (no empieza con JSON legible). | `flow_dt00\...`; bytes iniciales |
| IDX-068 | [V] | `cpk\flow` contiene 6 JSON de override para regulaciones de competición (`CmnCheckCompeRegulation`, `CmnRegulations`, `CompeRegulationSettings`, `LeagueRegulationSettings`, `Online/Compe/Entry|Sub/MenuRegulation`). | `cpk\flow\common\script\flow\**` |
| IDX-069 | [V] | `cpk\dt90` contiene **506 archivos de debug/test**: datos de auto-debug de animación y disparo, `matchChemistry.json`, `matchStatsWarning.json`, `gate_server_list.json`, flujos de inicio directo de partido/entrenamiento/repetición y `MenuUnit/*` (compe, edit/avatar, photo scan, football life). | `cpk\dt90\test\**` |
| IDX-070 | [V] | Los JSON de debug de dt90 son Shift-JIS con comentarios japoneses y declaran enums con nombre (p. ej. `TUTORIAL_RESTART_KIND_*`, `TUTORIAL_CONE_KIND_*`). | `cpk\dt90\test\debugData\autoDebug\autoDebugShoot.json` |
| IDX-071 | [V] | Los JSON de flujo de dt16 llevan un cuerpo opaco después del texto: las colas empiezan con `0A 1A 0C 46` en 899 de 1.131 casos y tienen entropía ≈7,33 bits/byte. | `flow_dt16\...\ProcRoot.json`, conteo propio |
| IDX-072 | [?] | El códec/cifrado de ese cuerpo no se identificó: no descomprime con zlib, raw-deflate, gzip, bz2 ni lzma en offsets 0..15. | Prueba sistemática |
| IDX-073 | [?] | Por qué 924 archivos empiezan o terminan a mitad de JSON (fragmentos) no está explicado: puede ser un artefacto de extracción por bloques o un intercalado de payload y JSON. | Bytes iniciales de los archivos |

### 2.5 Localización

| ID | Est. | Hallazgo | Evidencia |
|---|---|---|---|
| IDX-074 | [V] | `strings/*.str.dec` usan el mismo formato de tabla que dt18: `u32 count=202`, `u32 8`, y 202 tripletas `(offset, size, nameId)` con nombres de banco NUL-terminados. | Cabecera de `spa_all.str.dec` |
| IDX-075 | [V] | Hay **202 bancos** y **11.116 cadenas por idioma** (la suma del `count` de cada banco coincide exactamente en eng, spa y ger). | Parseo de los tres archivos |
| IDX-076 | [V] | Tamaños: inglés 837.632 B, español 912.288 B, alemán 936.048 B; los nombres y el orden de los 202 bancos son idénticos en los tres. | Los tres archivos |
| IDX-077 | [V] | Cada banco es `[u32 count][u32 ?][count × 12 B]` + pool de cadenas; cada registro es `(u32 índice, u16 longitud con NUL, u16 longitud, u32 offset al pool)` (verificado: la longitud declarada coincide con la cadena). | Banco `G5W` de `eng_all.str.dec` |
| IDX-078 | [V] | Los nombres de banco son códigos de 4-5 caracteres con familias (`Lcm*` 21, `Ops*` 10, `Ter*` 10, `Xbl*` 9, `Nm1*` 8, `Onm*` 7, `Cmt*` 5, `Fan*` 3, `Hel*` 3, `E11/E13`, `F10`, `Fd2/Fd3`, `Mc1`, `Mds`, …). | Lista de 202 nombres |
| IDX-079 | [V] | Semántica verificada de algunos bancos: `G5W` = tipos de cámara (17 cadenas), `G3W` = opciones/menú de pausa (26), `Op3T` = ayuda de volúmenes de audio (7), `G8W` = lista de comandos por contexto (163). | Lectura de los bancos |
| IDX-080 | [I] | Las familias de prefijo agrupan bancos por subsistema (menú, opciones, comentario, nombres, ayuda); el significado exacto de cada prefijo no está documentado. | Patrón de nombres |
| IDX-081 | [V] | El juego mantiene la misma estructura de 202 bancos en los tres idiomas: no hay bancos exclusivos de un idioma. | Comparación de listas |

### 2.6 Presentación, audio y assets

| ID | Est. | Hallazgo | Evidencia |
|---|---|---|---|
| IDX-082 | [V] | `playlist-full.xml` es una lista de cues CRI con 416 cues y dos playlists (`Menu`, `Highlight`), más `RegionTopBgm`. | XML de la raíz del workspace |
| IDX-083 | [V] | `game\app\Data` tiene **91 archivos, 11.705.727.205 B**: `dt10_win.cpk` (base de datos, 1,17 MB), `dt18_win.cpk` (13,4 MB), `dt11`/`dt15` (strings), `dt36` (1,56 GB modelos), `dt40`/`dt41_<reg>` (kits/escudos), `dt44` (941 MB), `dt70` (460 MB), `dt90` (1,4 MB) y 18 `dt20_<reg>` de comentarios. | Inventario de `game\app\Data` |
| IDX-084 | [V] | `game\app` tiene 24 archivos fuera de `Data`: el EXE, un backup idéntico del EXE, `Settings.exe`/`Settings_b.dll`, DLLs de Steam y un wrapper DXVK (`d3d9_dxvk.dll`, `dxgi.dll`, `d3d11.dll`) con logs. | Inventario |
| IDX-085 | [V] | `flow_dt00` contiene los assets comunes de menú: `pes_fnt.bin` (1,87 MB), `cmnPartsComposite.bin`, `cmnTexture.bin`, títulos corporativos y de press-start por región, y `WEPES_CI.us` (5,3 MB). | Inventario de `flow_dt00` |
| IDX-086 | [V] | `cpk\etc\TeamColor.dec` (8.832 B) existe también dentro de `flow_dt00\common\etc\TeamColor.bin` (8.256 B) y en `pristine_db` (8.256 B): la tabla de colores de equipo aparece en tres capas. | Comparación de tamaños |
| IDX-087 | [V] | `extracted\constant_*.bin` mezclan formas: `constant_player/stadium/team/tutorial` son XML/TinyXML legibles (con nodos `Parameter`, `Location`, `Size`, `Comment`) y `constant_match.bin` es binario opaco. | Bytes iniciales de cada archivo |
| IDX-088 | [V] | `extracted_bin\*` y `extracted_bin2\*.raw` son payloads de alta entropía (tablas de menú empaquetadas), no texto. | Hexdump |
| IDX-089 | [V] | El EXE exporta TinyXML (`TiXmlString`, `TiXmlOutStream`) y tiene RTTI del namespace `fox` (`Entity`, `PropertyInfo`, `EnumInfo`, `HashMapBase`): el motor usa XML y un sistema de entidades/propiedades con nombre. | Imports/exports + RTTI |
| IDX-090 | [?] | La relación entre la forma XML (`extracted\constant_team.bin`) y la binaria (`real_db_dec\dt18_constant_team.bin.dec`) del mismo nombre lógico no está establecida; podrían ser fuente y compilado, o archivos de rutas distintas. | Tamaños y contenido distintos |

### 2.7 Modos, carrera, gestión y modding

| ID | Est. | Hallazgo | Evidencia |
|---|---|---|---|
| IDX-091 | [V] | Los modos del producto quedan visibles en el árbol de flujos: Exhibición, Liga, Copa/Competición, Master League, Ser una Leyenda (BL), Entrenamiento/Tutorial, Online (con myClub, lobby, MOM, divisiones, competiciones), Editar y Opciones. | `flow_dt16` por directorio |
| IDX-092 | [V] | Master League ocupa 99 archivos con pantallas de contabilidad (salarios, traspasos, tickets, patrocinadores, premios, multas, previsión de caja), negociación (`MLNego*`), juveniles, entrenamiento (`MLTraining`, `MLSkillTraining`), contratos y roles. | `flow_dt16\...\ML\**` |
| IDX-093 | [V] | Ser una Leyenda (BL) ocupa 40 archivos: creación de jugador, posición/estilo, entrenamiento, ofertas, datos por temporada, selección nacional y final. | `flow_dt16\...\BL\**` |
| IDX-094 | [V] | Online ocupa 1.073 archivos: myClub (401), MOMLobby (115), Lobby (95), Information (41), CpuMatch (40), DivMatch (38), Compe y submenús, Quick (24), AuctionScout (35), etc. | Conteo por subdirectorio |
| IDX-095 | [V] | El guardado que monta el juego: `EDIT00000000` (5.295.839 B, equipos/jugadores editados), `ML00000000` (12.612.675 B, Master League) y `settings.dat` (360 B); hay 7 backups de EDIT en la raíz y 4 `.dat` en `edit-dec/edit-mod/edit-verify`. | `backup-EDIT00000000-*`, `backup-ML00000000`, `backup-settings.dat` |
| IDX-096 | [V] | La ampliación de competencias/equipos está probada a nivel de datos: se agregaron registros a `Competition`, `CompetitionRegulation` y `CompetitionEntry`, y `cpk\pesdb` conserva variantes editadas y backups. | `cpk\pesdb\Competition.dec*`, `CompetitionRegulation.dec*` |
| IDX-097 | [V] | El tope de plantilla es 32 según la distribución real de `PlayerAssignment` (máximo 32) y la UI; no se localizó la constante que lo aplica en el código. | `PlayerAssignment.bin.dec` + informes previos |
| IDX-098 | [I] | Se pueden agregar filas a las tablas pesdb sin tocar el EXE porque el número de filas se calcula como tamaño/registro; lo que no se puede sin parchear es cambiar el tamaño de registro, agregar una tabla a la lista de 139 o renombrar un archivo. | Cargador `0x35D0216` |
| IDX-099 | [V] | El proyecto de modding incluye planes derivados: `mod_plan.json` (2,4 MB), `mod_plan_pids.json` (2,6 MB), `team_assign.json`, `team_slots.json`, `crests.json`, `team_colors.json`, `kit_textures.json`, `primera_nacional_build.json`. | Inventario de la raíz |
| IDX-100 | [V] | Hay datasets derivados de jugadores/equipos: `base_players.json` (783 KB), `player_details.json` (2,8 MB), `pes-2017.json` (1,7 MB), `soccerwiki.json` (2,5 MB), `team_names_en.json`, `nation_ids.json`. | Inventario de la raíz |

### 2.8 Herramientas y método del workspace

| ID | Est. | Hallazgo | Evidencia |
|---|---|---|---|
| IDX-101 | [V] | La raíz tiene ~700 scripts `.py` de análisis (prefijos `rea_`, `analyze_`, `build_`, `dump_`, `extract_`, `find_`, `verify_`, `check_`) más `.ps1` de control del juego. | Inventario de la raíz |
| IDX-102 | [V] | El pipeline CPK→@UTF→WESYS→tabla plana está implementado en `cri_tools.py`, `cpk_parser_fixed.py` y `extract_pesdb_final.py`; la reconstrucción en `build_correct_cpk.py` y variantes. | Nombres y contenido de los scripts |
| IDX-103 | [V] | `parse_toc_full.py`, `read_toc_robust.py` y `fix_cpk_parser*.py` documentan que el TOC del CPK es @UTF cifrado con XOR CRI (magic `0xF5F39E1F`) y que el `FileOffset` tiene un sesgo de +0x800. | Scripts del workspace |
| IDX-104 | [V] | `build_edit.py` (39 KB) documenta el layout del save EDIT: `PLAYER_ENTRY=188`, `PLAYER_DATA=116`, región de jugadores `(0x78, 0x3C3E58)` y campos de stats con nombre. | `build_edit.py` |
| IDX-105 | [V] | Hay scripts específicos de desensamblado (`disasm_*.py`, `find_roster_limit.py`, `examine_max_player_num.py`) que usan capstone sobre `PES2017.exe`. | Inventario |
| IDX-106 | [V] | Los `.txt` de salida (`*_out.txt`, `rb_workspace_test*.txt`) son logs de corridas previas, no fuentes nuevas. | Inventario |

---

## 3. Qué agrega esta lectura completa frente a los informes previos

| Tema | Informe previo | Esta lectura |
|---|---|---|
| Cobertura de tablas | `PES2017-ANALISIS-COMPLETO.md` §3.1 publica una tabla seleccionada | Se volcaron las **139** entradas (nombre + tamaño) del EXE y se cruzaron contra disco: **139/139 presentes** [V] |
| Grafo de menús | `PES_MENU_RESEARCH.md` describe cadenas puntuales; `PES_INTELIGENCIA.md` H9 cuenta archivos | Grafo completo: 2.081 nodos, 2.691 documentos, 1.984 aristas, 1.928 resueltas, 576 raíces, 917 terminales, hubs [V] |
| JSON de flujo | H10: "1.170 con prefijo legible, 911 no parsean" | Se recuperan **2.691 documentos** escaneando más allá del primer JSON; 13 archivos sin ninguno [V] |
| Secciones PE | §1.2 de `PES2017-ANALISIS-COMPLETO.md` lista 11 secciones con VAs corridas 0x400000 | 14 secciones con VA reales de `pefile` [V] |
| Direcciones de cadenas | Citadas en varios informes | Re-verificadas contra el binario: varias no coinciden (difieren 0x400000/0x4020000) [V] |
| Tabla de reglas 0x030B9258 | `MATCH_RULES_FINDINGS.md` la da por confirmada en runtime; `PES_INTELIGENCIA` H18 y `_2` R17 la repiten | Desensamblado: es un jump table; los "valores" son direcciones de código [V] |
| dt18 | Inventarios por archivo en `PES_INTELIGENCIA` Anexo A | Formato de tripleta verificado, offsets acumulativos y **149** módulos contados en 9 archivos [V] |
| Country / Team | Corrección de `PES2017-ANALISIS-COMPLETO.md` §3.1 | Confirmado por aritmética exacta y por stride de cadenas: Country 220×1348, Team 501×1400 [V] |
| Tablas extras | No tratado | `SpecialPlayerAssignmentKind` (7) e `InstallVersionPlayer` (7) existen en dt10 pero **no** están en la lista de 139 del EXE [V] |
| Strings | Conteos parciales por offsets | Estructura de 202 bancos verificada + 11.116 cadenas por idioma + tamaños por idioma [V] |
| Cuerpo opaco de los flujos | Descrito como "empaquetado/cifrado" sin más | Se midió: marca `0A 1A 0C 46`, entropía 7,33, no es zlib/gzip/bz2/lzma/raw-deflate [V]/[?] |

---

## 4. Reconciliación de contradicciones entre informes previos

Estos puntos aparecen con dos versiones en los informes; se resolvió con el binario.

| Tema | Versión A | Versión B | Resolución |
|---|---|---|---|
| Team.bin | "1400 equipos × 501 B" (`PES_DATABASE_FINDINGS.md`, `INFORME_FINAL.md`) | "501 equipos × 1400 B" (`PES2017-ANALISIS-COMPLETO.md` §3.1) | **[V] B.** 501×1400 = 701.400 exacto; la cadena JP del registro 0 está en +24 y la del 1 en +1427 (stride 1400). |
| Player.bin | "73.998 × 32" (`PES_DATABASE_FINDINGS.md`) | "12.333 × 192" (ANALISIS-COMPLETO) | **[V] B.** 12.333×192 = 2.367.936 exacto. |
| Stadium.bin | "238 × 32" (`PES_DATABASE_FINDINGS.md`) | "28 × 272" (ANALISIS-COMPLETO) | **[V] B.** 28×272 = 7.616 exacto. |
| Competition.bin | 32 B/registro (ANALISIS-COMPLETO) | 36 B/registro (lectura rápida propia del hexdump) | **[V] 32.** 61×32 = 1.952 exacto; el nombre va en +4 y ocupa 28 B (`[u32][28 B]`). |
| CompetitionKind | 8 × 88 (`PES2017-ANALISIS-COMPLETO.md`) | 22 × 32 (`PES_DATABASE_FINDINGS.md`) | **[V] 8 × 88.** 704 = 8×88; el stride de las cadenas japonesas es 88 (offsets +4, +92, …), lo que descarta 22×32 pese a que 704/32 también sea exacto. |
| Match rules | Tabla de reglas `[bench, 0x92, 11, 3]` (`MATCH_RULES_FINDINGS.md`, H18, R17) | Jump table de `switch` (`PES_MODIFICATION_SUMMARY.md` §3) | **[V] B.** `jmp [edx*4+0x030B9258]`; las 8 entradas son `0x030B9207`×4, `0x030B9216`, `0x030B921B`, `0x030B9221`, `0x030B9227`. Los bytes `07 92 0B 03` son el puntero `0x030B9207`; "banco 7/0x92/11/3" es una coincidencia de lectura. |
| `.bin` "cifrados" | "Los .bin están cifrados" (`PES_MODIFICATION_SUMMARY.md` §8) | Pipeline WESYS/zlib (`PES_DATABASE_FINDINGS.md`) | **[V] B.** El `.raw` muestra `WESYS` + `78 DA` (zlib) y el tamaño descomprimido coincide con el `.dec`. |
| Secciones PE | VAs de sección (ANALISIS-COMPLETO §1.2) | — | **[V] corrección:** eran RVAs. `.trace` real = `0x02A00000`, no `0x02600000`; hay 14 secciones, no 11. |
| RTTI `match2D` | "54 clases" (`PES_INTELIGENCIA_2` P1) | 51 únicas en esta pasada | **[V] 51 únicas** con el patrón `.?AV*@Screen@match2D@@`; la diferencia es de método de conteo (posibles duplicados/prefijos de carga). |
| `PAD_ID_*` | "30+ valores" (C1) | 36 distintos | **[V] 36.** |

---

## 5. Mapa de lo desconocido

Qué no se pudo leer, y por qué. No significa que no exista.

1. **Códec/cifrado del cuerpo de los flujos de menú** (`flow_dt16`, 1.131 colas): alta entropía, marca repetida `0A 1A 0C 46`, sin coincidencia con zlib/gzip/bz2/lzma/raw-deflate. Sin el decodificador no se puede leer el resto de cada pantalla (posiblemente las piezas `.bin` de menú referenciadas por `binFile.files`).
2. **Los 924 archivos de flujo que empiezan o terminan a mitad de JSON**: se recuperó todo el JSON presente, pero el motivo de los fragmentos (¿extracción por bloques?, ¿intercalado payload/JSON?) no está establecido. Reconstruir el orden de empaquetado del CPK dt16 lo resolvería.
3. **Semántica campo a campo de los módulos `.o`** (`ball.o`, `gk.o`, `playStyle.o`, `basePosition.o`, `setplayGuide*.o`, …): se tienen valores y nombres de módulo, no nombres de campo ni el consumidor.
4. **Los 203 bits de `Player.bin` no mapeados** (skills, estilo COM, grilla de puestos, identidad): falta una tabla de verdad externa.
5. **Campos 2.º y 3.º de `Tactics.bin`** y significado de los dos bloques de `TacticsFormation`: estructura verificada, semántica no.
6. **Relación entre las formas XML y binarias de dt18** (`extracted\constant_team.bin` vs `real_db_dec\dt18_constant_team.bin.dec`): mismo nombre lógico, contenido distinto; podría ser fuente XML y árbol compilado (el motor tiene RTTI `fox::Entity/PropertyInfo`) pero no se confirmó.
7. **Tablas pesdb fuera de la lista de 139**: `SpecialPlayerAssignmentKind*` e `InstallVersionPlayer*` existen en dt10 y no figuran en el array del cargador. ¿Las carga otro código, o son residuo?
8. **Dos slots de equipos distintos**: `*4` (32 equipos) en `real_db_dec` vs `*2` (36 equipos) en `cpk\pesdb`. Cuál usa el juego en cada modo no está verificado.
9. **Cifrado del save de Master League** (`ML00000000`, 12,6 MB): el de EDIT está documentado en `build_edit.py`; el de ML no se reprodujo.
10. **Parámetros del árbitro**: los enums existen en el EXE (`FoulKind`, `OffsideActionKind`, …) pero no hay módulo ni tabla de parámetros localizada.
11. **Correspondencia dificultad de UI ↔ filas de `cpuLevel.o`**: 6 nombres visibles vs series de 5 valores.
12. **Orden de las ranuras de nombre de Team/Country**: hay ~13-20 ranuras multilingües por registro; el idioma de cada offset es [I] por la forma de las palabras, no hay tabla que lo declare.
13. **Uso exacto de los 202 bancos de strings**: se verificaron varios por lectura (cámara, pausa, audio, comandos); el resto sólo se agrupó por prefijo.
14. **Significado del marcador `0x51` en la cabecera WESYS** de los `.raw` de dt18.
15. **Contenido de los CPK de audio/comentario** (`dt20_<reg>`): no hay decodificador de audio en el entorno; sólo se verificó estructura.

---

## 6. Top 10 de próximas lecturas

| # | Próxima lectura | Por qué | Cómo |
|---|---|---|---|
| 1 | Decodificar el cuerpo opaco de `flow_dt16` | Desbloquea el texto/estructura restante de cada pantalla | Probar LZ4/CRILAYLA y otros códecs sobre las colas; comparar la marca `0A 1A 0C 46` entre archivos; buscar el lector en `.trace` |
| 2 | Reordenar los fragmentos de flujo según el TOC de dt16 | Explica los 924 archivos partidos y recuperaría JSON faltante | Parsear el TOC de `dt16_win.cpk` y reensamblar por offset |
| 3 | Mapear los módulos dt18 contra las formas XML de `extracted\` | Convertiría 149 módulos anónimos en parámetros con nombre | Cruzar `constant_team.bin` XML con `dt18_constant_team.bin.dec` módulo a módulo |
| 4 | Terminar `Player.bin` con el save EDIT como verdad | Faltan 203 bits (skills, estilo COM, puestos) | Correlacionar `build_edit.py` con las 192 B de Player |
| 5 | Resolver `Tactics.bin`/`TacticsFormation` con consumidores del EXE | Es la base del Game Plan y de las 3 alineaciones | Buscar referencias al id de bloque en `.trace` |
| 6 | Leer el save de Master League | Estado real de carrera, contratos y finanzas | Reproducir el cifrado del EDIT y aplicarlo a `ML00000000` |
| 7 | Mapear idioma ↔ offset de las ranuras de nombre de Team/Country | Permite generar nombres por idioma sin ambigüedad | Alinear cada ranura con la misma entidad en `*_all.str.dec` |
| 8 | Localizar el límite real de 32 en plantilla | Es el techo declarado y nunca se encontró la constante | Búsqueda del consumidor del enum `MEMBERMAX` y del contador de `PlayerAssignment` |
| 9 | Enumerar y clasificar los 202 bancos de strings | Índice completo de la UI por subsistema | Leer cada banco en español y describir su tema |
| 10 | Árbitro y reglas en `.trace` | El subsistema existe pero no tiene parámetros localizados | Partir de `CheckConditionForFoul`/`CheckIsAdvantage` y seguir llamadas |

---

## 7. Reproducción (comandos usados)

```powershell
# Inventario de fuentes
Get-ChildItem real_db_dec,pristine_db,strings,flow_dt00,flow_dt16,extracted,extracted_bin -Recurse -File |
  Group-Object { $_.FullName.Split('\')[0] } | ForEach-Object { $_.Name, $_.Count }

# PE + listas de pesdb desde el EXE
@'
import pefile, struct
pe = pefile.PE(r"game\app\PES2017.exe", fast_load=True); base = pe.OPTIONAL_HEADER.ImageBase
rd = lambda va, n: pe.get_data(va - base, n)
ptrs  = struct.unpack_from("<139I", rd(0x24F7520, 139*4))
sizes = struct.unpack_from("<139I", rd(0x20D43F0, 139*4))
'@ | python -

# Grafo de flujos: escanear cada archivo por documentos JSON con json.loads tolerante
# (ver §2.4 IDX-054..062)

# Verificación de la jump table
#   capstone: 0x030B9200  jmp dword ptr [edx*4 + 0x30b9258]
#   dwords en 0x030B9258: 030B9207 x4, 030B9216, 030B921B, 030B9221, 030B9227
```

---

## Anexo A · Tablas pesdb y tamaños de registro (del EXE)

139 entradas = 26 nombres distintos. Tamaño por tabla:

| Tabla | Reg. | Variantes | Tabla | Reg. | Variantes |
|---|---:|---:|---|---:|---:|
| Team | 1400 | 7 | Player | 192 | 7 |
| Country | 1348 | 7 | Coach | 108 | 7 |
| CompetitionRegulation | 148 | 7 | CompetitionKind | 88 | 7 |
| Competition | 32 | 7 | CompetitionEntry | 12 | 7 |
| Derby | 12 | 7 | Tactics | 12 | 7 |
| TacticsFormation | 12 | 7 | PlayerAssignment | 16 | 7 |
| PlayerDeleteList | 4 | 7 | CoachDeleteList | 4 | 7 |
| SpecialPlayerAssignment | 8 | 7 | Boots | 304 | 2 |
| Stadium | 272 | 2 | Glove | 204 | 2 |
| Ball | 140 | 2 | BallCondition | 8 | 2 |
| StadiumOrder | 8 | 2 | StadiumOrderInConfederation | 8 | 2 |
| InstallVersionBall | 4 | 5 | InstallVersionBoots | 4 | 5 |
| InstallVersionGlove | 4 | 5 | InstallVersionStadium | 4 | 5 |

## Anexo B · Módulos dt18 (149)

- **match (23):** `ball.o`, `blockDebug.o`, `cameraInplay.o`, `command.o`, `cpuLevel.o`, `cursor.o`, `feint.o`, `injury.o`, `inplayDemo.o`, `mlScreenShot.o`, `modeMatchup.o`, `pes15Test.o`, `pesSmart.o`, `rating.o`, `setplayGuideCommon.o`, `setplayGuideCornerKick.o`, `setplayGuideFreeKickFar.o`, `setplayGuideFreeKickMiddle.o`, `setplayGuideFreeKickNear.o`, `setplayGuideGoalKick.o`, `teamEmotion.o`, `throwin.o`, `userPlayTendencyTest.o`.
- **player (34):** `avoid.o`, `ballplayer.o`, `ballplayerAnalyze.o`, `ballplayerClear.o`, `ballplayerDebug.o`, `ballplayerDribble.o`, `ballplayerFeint.o`, `ballplayerGk.o`, `ballplayerPass.o`, `ballplayerSetplay.o`, `ballplayerShoot.o`, `block.o`, `centering.o`, `contact.o`, `dribble.o`, `flypass.o`, `freekick.o`, `freemove.o`, `gk.o`, `goalKick.o`, `grounderpass.o`, `matchup.o`, `motivation.o`, `moveOnPass.o`, `passget.o`, `penaltykick.o`, `playStyle.o`, `press.o`, `reaction.o`, `shoot.o`, `sliding.o`, `tackle.o`, `throughpass.o`, `trap.o`.
- **team (16):** `basePosition.o`, `centeringGet.o`, `combination.o`, `defence.o`, `defenceCover.o`, `defenceMark.o`, `diagonalRun.o`, `lineBreak.o`, `overlap.o`, `pairAnime.o`, `pullAway.o`, `selectorVision.o`, `spaceRun.o`, `subConcept.o`, `support.o`, `teamId.o`.
- **stadium (26):** 25 `demoarea_stNNN.o` + `studiumPositionData.o`. **stadiumReserve (37):** 12 `demoarea_bill_*.o` + 25 `demoarea_stNNN.o`.
- **selectores:** `defenceGkAI.o`, `defenceGkAuto.o`, `defenceGkAutoPk.o`, `offenceGk.o`, `Fcb0IsBallHolderVolante.o`, `Fcb0IsBallInRect.o`, `IsChanceCounter.o`, `IsCheckedTight.o`, `IsCounter.o`, `audienceEvent.o`, `CoachAttackLevelChange.o`, `DropDeep1GSR.o`, `GSRTestSample1.o`.

## Anexo C · Flujos por subsistema

| Subsistema | Archivos | Documentos JSON | Transiciones |
|---|---:|---:|---:|
| Online | 1.073 | 1.380 | 1.113 |
| Edit | 333 | 438 | 341 |
| Common | 204 | 232 | 143 |
| ML | 99 | 155 | 87 |
| Match | 76 | 99 | 53 |
| Option | 58 | 62 | 47 |
| League | 43 | 55 | 34 |
| Compe | 42 | 49 | 47 |
| BL | 40 | 66 | 28 |
| Intro | 25 | 26 | 16 |
| Exhibition | 23 | 27 | 22 |
| Tutorial | 15 | 17 | 9 |
| FirstFlow | 12 | 14 | 12 |
| PDMatch | 10 | 17 | 7 |
| TopMenu | 9 | 33 | 17 |
| BugCheck | 6 | 7 | 3 |
| StrmInstall | 6 | 8 | 3 |
| Viewer | 3 | 4 | 1 |
| Raíz (PreStartup/ProcRoot/ProcExit) | 3 | 1 | 0 |
| Sample | 1 | 1 | 1 |
| **Total** | **2.081** | **2.691** | **1.984** |
