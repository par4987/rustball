# PES 2017 · Posicionamiento de los jugadores por situación

> Investigación hecha con el método **leanrea** (evidencia primero: inventario,
> slice, interpretación) sobre la instalación de PES 2017 en
> `E:\Projects\PES\PES 2017` (solo lectura) y su traslado a Rustball.
>
> **Leyenda de estado**
>
> - **[V] VERIFICADA**: leído directamente en un binario o en un documento con
>   evidencia reproducible (tamaño, nombre, valor, cadena).
> - **[I] INFERIDA**: interpretación razonable a partir de la evidencia, sin
>   confirmación del código que consume el dato.
> - **[?] DESCONOCIDA**: no se pudo verificar; se deja constancia en vez de
>   inventar.

---

## 0. Resumen ejecutivo

1. PES separa el posicionamiento en **módulos con nombre** dentro de
   `dt18_win.cpk`: `basePosition.o`, `spaceRun.o`, `defence.o`,
   `defenceCover.o`, `defenceMark.o`, `support.o`, `combination.o`,
   `lineBreak.o`, `overlap.o`, `diagonalRun.o`, `pullAway.o`,
   `selectorVision.o` para el equipo; `goalKick.o`, `freekick.o`,
   `penaltykick.o`, `ballplayerSetplay.o`, `centering.o`, `press.o`,
   `matchup.o`, `tackle.o`, `block.o` para el jugador. [V]
2. El **balón parado tiene una guía numérica propia por situación**:
   `setplayGuideGoalKick.o`, `setplayGuideCornerKick.o`,
   `setplayGuideFreeKickNear/Middle/Far.o` y `setplayGuideCommon.o`, todas de
   176 B (44 valores de 32 bits) salvo la común (32 B). Son tablas distintas:
   PES no usa la misma colocación para un córner, un tiro libre lejano, uno
   medio, uno cercano y un saque de arco. [V]
3. Los **selectores** de IA son árboles de decisión con predicados con nombre
   que clasifican la situación antes de decidir: `IsCounter.o`,
   `IsChanceCounter.o`, `IsCheckedTight.o`, `Fcb0IsBallHolderVolante.o`,
   `Fcb0IsBallInRect.o`. Usan `CheckInRect` con rectángulos negativos,
   `CheckAttackTimer`, `CheckBallKeep`, `CompareDistBall`, `CompareDistPlayer`,
   `CompareAngle` (`AngleKind MOVE_A` / `ATTACK_A`), `FormationRole`,
   `BaseTransKind` y `CheckSetplayKind`/`RestartKind`. [V nombres / I
   semántica]
4. Las **formaciones son contextuales**: la tabla `TacticsFormation.bin.dec`
   guarda 66 registros por equipo = 2 bloques × 3 grupos de 11. Los tres grupos
   son las formaciones de inicio / con balón / sin balón que ofrece la UI de
   "Formación fluida". [V estructura / I lectura de los grupos]
5. Rustball adoptó esto como un **modelo de situación explícito**
   (`crate::positioning`): clasifica la jugada (ataque organizado, contra,
   defensa organizada, defensa replegada, saque de arco propio/rival, tiro
   libre, córner, lateral, penal) y ajusta la formación base con una forma por
   situación (profundidad, amplitud, estiramiento de líneas, arrastre al balón
   y compactación), más acomodos explícitos en saques de arco y tiros libres.

---

## 1. Fuentes e inventario

### 1.1 Cómo se obtienen los datos

`dt18_win.cpk` (`game\app\Data\dt18_win.cpk`, 13.431.440 B) se abre con el
parser CPK propio del proyecto (`cri_tools.py`) y cada archivo interno se
descifra con WESYS → zlib (`extract_dt18_constants.py`). El resultado queda en
`real_db_dec\dt18_*.bin.dec`.

Cada `.dec` tiene una cabecera simple, leída esta sesión:

```text
u32 count
count × { u32 offset, u32 size, u32 name_offset }
nombres NUL-separados a continuación
módulos: offset..offset+size
```

Ejemplo verificado en `dt18_constant_team.bin.dec` (3.760 B): `count = 16`,
`basePosition.o` en `0x1A0` con `0x360` (864) B.

### 1.2 Inventario de módulos de IA

| Archivo `.dec` | Módulos | Módulos que importan al posicionamiento |
|---|---|---|
| `dt18_constant_team` | 16 | `basePosition.o` 864 B · `defenceMark.o` 320 · `spaceRun.o` 336 · `combination.o` 288 · `support.o` 240 · `selectorVision.o` 224 · `subConcept.o` 208 · `pairAnime.o` 208 · `defence.o` 144 · `defenceCover.o` 144 · `teamId.o` 112 · `diagonalRun.o` 96 · `lineBreak.o` 64 · `pullAway.o` 48 · `overlap.o` 32 · `centeringGet.o` 16 |
| `dt18_constant_player` | 34 | `playStyle.o` 1.872 · `trap.o` 448 · `throughpass.o` 480 · `shoot.o` 320 · `ballplayerDribble.o` 288 · `flypass.o` 256 · `grounderpass.o` 256 · `passget.o` 208 · `ballplayerPass.o` 192 · `tackle.o` 176 · `centering.o` 160 · `gk.o` 128 · `goalKick.o` 32 · `freekick.o` 16 · `penaltykick.o` 16 · `press.o` 16 · `matchup.o` 48 · `block.o` 80 · `freemove.o` 80 |
| `dt18_constant_match` | 23 | `setplayGuideCommon.o` 32 · `setplayGuideCornerKick.o` 176 · `setplayGuideFreeKickFar/Middle/Near.o` 176 c/u · `setplayGuideGoalKick.o` 176 · `throwin.o` 128 |
| `dt18_selector_sub` | 5 | `Fcb0IsBallHolderVolante.o` 1.280 · `Fcb0IsBallInRect.o` 352 · `IsChanceCounter.o` 1.632 · `IsCheckedTight.o` 560 · `IsCounter.o` 1.312 |
| `dt18_selector_match` | 2 | `CoachAttackLevelChange.o` 1.200 · `audienceEvent.o` 160 |
| `dt18_selector_player` | 4 | `defenceGkAutoPk.o` 2.192 · `offenceGk.o` 1.072 · `defenceGkAI.o` 624 · `defenceGkAuto.o` 208 |
| `dt18_GSR_match` | 2 | `DropDeep1GSR.o` 32 · `GSRTestSample1.o` 32 |

Total: **86 módulos** nombrados en los `.dec` de IA de partido. [V]

### 1.3 Inventario de datos de formación y táctica

| Tabla | Archivo | Tamaño | Registro | Registros |
|---|---|---|---|---|
| Tactics | `real_db_dec\Tactics.bin.dec` | 12.024 B | 12 B | 1.002 (501 equipos × 2) |
| TacticsFormation | `real_db_dec\TacticsFormation.bin.dec` | 396.792 B | 12 B | 33.066 (1.002 × 33) |

`Tactics.bin.dec`: `[u32 id_equipo][u32 referencia][u32 valor 0..255]`; 207
valores distintos en el tercer campo. La semántica de cada campo no se pudo
resolver sin el código. [?]

`TacticsFormation.bin.dec`: `[u32 puesto 0..12][u32 desconocido][u32 ranura]`.
La ranura recorre `0..10`, `16..26`, `32..42` dos veces: **dos bloques de 33
ranuras y cada bloque con tres grupos de 11** (los bits 4 y 5 de la ranura
marcan el grupo). El primer campo coincide con los 13 puestos de PES
(`GK, CB, LB, RB, DMF, CMF, LMF, RMF, AMF, LWF, RWF, SS, CF`). [V estructura /
I lectura]

---

## 2. Qué dice PES del posicionamiento

### 2.1 Tablas numéricas por módulo

Los módulos son tablas de parámetros (no código). Muestras de valores leídas
como `f32` (las secuencias con `1.4e-45` son enteros pequeños `1`, `2`, `10`,
`30`, etc. mezclados en la misma estructura):

| Módulo | Cantidad de valores | Muestra (como float) |
|---|---|---|
| `basePosition.o` | 216 | `30, -10, -4, 35, -8.1, -7, 10, -5, 2, 5, 4, 1, -10, -12, … 50, 45, 42, 10, 10, 0, 10, … 100, 10, 4, 0.4, … 65, 40, 9, 15, 2.4, 1.2, … 55, 63, … 18, 0.42, 40, 20, 40, … 21, 0.42, 100, 60, 40, 0, 45, … 70, 20, 0.3` |
| `spaceRun.o` | 84 | `90, 110, 60, 90, 130, 130, 15, 15, 17, 21, 20, 25, 30, 50, 12, 17, 25, 28, 16, 20, 25, 30, … 82, 100, 15, … 40, 13, 18, 15, 20, 40, 20, 30` |
| `defenceMark.o` | 80 | `22.5, 20, 5, 3, 3, 50, 30, 40, 67.5, 0.7, 0.7, 15, 18, 1, 2, 25, 0.1, 0.3, 22.5, 2.5, 6, 2, 4, 2, 2, 2, 3, 2, 3, 4, 5, 7, 15, 20, 90, 25, 2, 4, 29.15, 15, 22.5, 10, 13, 12, 18, 135, 30, …` |
| `defenceCover.o` | 36 | `20, 50, 5, 0, 0, 2, 0.3, 165, 15, 240, 300, 25, 6, 7.5, 30, 60, 120, 10, 7.5, 10, 4, 42, 55, 18, 4.5, 50, 9, 6, 8, 1, 8, 70, 5, 0, 0, 0` |
| `support.o` | 60 | `45, 22.5, 90, 22.5, 135, 0, 20, 5, 5, 15, 5, 5, 15, 5, 5, 12, 1, 8, 2, 1, 20, 15, 5, 3, 4, 1, 10, 50, 6, …` |
| `combination.o` | 72 | `15, 60, 25, 9, 7.5, 4, …` |
| `pullAway.o` | 12 | `90, 140, 22, 5, 6.5, 30, 7, 13, 27, 35, …` |

Lectura [I]: los valores son distancias en metros (hasta 300), tiempos en
segundos (0.1, 0.3, 0.7, 2.5) y factores (0.2, 0.42, 0.8, 1.2). `basePosition.o`
es el módulo de equipo más grande: la posición base por puesto es el parámetro
más desarrollado de todo el bloque de equipo.

El desglose campo por campo de `basePosition.o` es **[?] DESCONOCIDO**: la
estructura mezcla `f32` con enteros y no hay en la instalación el código que la
consuma. Se documenta la evidencia (tamaño, vocabulario de valores) y no se
inventa el significado.

### 2.2 Guías de balón parado: una tabla por situación

Las cinco guías de 176 B (44 valores de 32 bits) se leyeron completas. Tabla
comparativa (índice = posición en el módulo):

| # | Córner | TL lejano | TL medio | TL cercano | Saque de arco |
|---|---|---|---|---|---|
| 0 | 0.8 | 0.8 | 0.8 | 0.6 | 0.8 |
| 1-3 | 32, 96, 160 | 32, 96, 160 | 32, 96, 160 | 32, 96, 160 | 32, 96, 160 |
| 4 | 5 | 4 | 4 | 4 | 5 |
| 5 | 50 | 55 | 55 | 55 | 50 |
| 6 | 30 | 25 | 25 | 25 | 30 |
| 7 | 0 | 0 | 1 | 1 | 0 |
| 8 | 2 | 0 | 0 | 4 | 2 |
| 9 | 5 | 5 | 6.5 | 6.5 | 5 |
| 10 | 16 | 16 | 16 | 16 | 16 |
| 11 | 14 | 18 | 14 | 14 | 19 |
| 12 | 8 | 3 | 3 | 3 | 17 |
| 13-15 | 0 | 0 | 0 | 0 | 0 |
| 16 | 10 | 10 | 10 | 10 | 10 |
| 17 | 25 | 45 | 10 | 45 | 20 |
| 18-19 | 0 | 0 | 0 | 0 | 0 |
| 20 | -1 | -1 | -1 | -1 | -1 |
| 21 | 99 | 99 | 99 | 99 | 99 |
| 22 | 40 | 40 | 40 | 40 | 40 |
| 23 | 1 | 1 | 1 | 1 | 1 |
| 24 | 64 | 64 | 64 | 64 | 64 |
| 25 | 70 | 55 | 80 | 55 | 80 |
| 26 | 80 | 80 | 80 | 80 | 80 |
| 27 | 0 | 0 | 0 | 0 | 0 |
| 28 | 3 | 5 | 3.5 | 2.5 | 2.5 |
| 29 | 0 | 0 | 0 | 2 | 2 |
| 30-31 | 0 | 0 | 0 | 0 | 0 |
| 32 | 5 | 2 | 5 | 5 | 1 |
| 33 | 2.5 | 1 | 2.5 | 2.5 | 0 |
| 34 | 4 | 4 | 4 | 4 | 4 |
| 35 | 0 | 0 | 0 | 0 | 0 |
| 36 | 0.6 | 0.6 | 0.8 | 0.7 | 0.8 |
| 37 | 0.2 | 0 | 0.2 | 0.2 | 0.2 |
| 38-39 | 0 | 0 | 0 | 0 | 0 |
| 40-42 | 112, 128, 144 | 112, 128, 144 | 112, 128, 144 | 112, 128, 144 | 112, 128, 144 |
| 43 | 0 | 0 | 0 | 0 | 0 |

[V] todos los valores. La guía común (`setplayGuideCommon.o`, 32 B) aporta
`0, 4, 1, 200, 50, 25, 0, 0`.

Lo que sí se puede decir con evidencia:

- **Cada situación tiene su propia tabla** y difieren en los índices 4-9, 11-12,
  17, 25, 28-29, 32-33, 36-37. [V]
- Los campos 1-3 (`32, 96, 160`), 10 (`16`), 16 (`10`), 21-24 (`99, 40, 1, 64`),
  26 (`80`), 34 (`4`), 40-42 (`112, 128, 144`) son iguales en las cinco guías:
  parecen constantes del sistema de guía, no de la situación. [I]
- El patrón "tres guías de tiro libre según la distancia" (cercano, medio,
  lejano) es exactamente lo que hace falta para ubicar barrera, área y
  coberturas según dónde esté la falta. [I]
- El significado de cada campo es **[?] DESCONOCIDO**. No se encontró en la
  instalación el consumidor de estas tablas.

### 2.3 Selectores: la situación se decide con predicados

Cadenas leídas en cada módulo de `dt18_selector_*` [V]:

| Módulo | Predicados / tokens |
|---|---|
| `IsCounter.o` | `CheckBallKeep FALSE` · `CheckInRect -25 -18` · `BaseTransKind BALL` · `CheckAttackTimer Sign UNDER` · `TargetPlayer KEEP_PLAYER` · `Friend/FRIEND` · `RegisterTarget/TargetRegister REGISTER_0` · `CompareAngle AngleKind MOVE_A` · `Inverse ATTACK_A` · `ALL/ENEMY` · `CompareDistBall` · `NOT` |
| `IsChanceCounter.o` | `CheckAttackTimer UNDER` · `CheckInRect -36 -20` · `BaseTransKind BALL` · `ENEMY` · `CompareDistBall KEEP_PLAYER` · `CompareAngle MOVE_A` · `Inverse ATTACK_A` · `NOT MOVE_B` |
| `Fcb0IsBallHolderVolante.o` | `CheckBallKeepHistory` · `TargetPlayer ALL` · `Friend` · `FormationRole` · `CheckInRect -18` · `BaseTransKind BALL` · `CompareAngle ATTACK_A` · `Inverse MOVE_A` · `Sign UNDER` |
| `Fcb0IsBallInRect.o` | `CheckInRect` · `Numeric -18` · `BaseTransKind BALL` |
| `IsCheckedTight.o` | `TargetCopy` · `TargetRegister REGISTER_0` · `TargetToMarkPlayer` · `TargetToPassCourceCutPlayer` · `CompareDistPlayer Sign UNDER` |
| `CoachAttackLevelChange.o` | `CheckMatchStatus IN_PLAY` · `CheckTimeDesignatedHalf HALF_2ND` · `CheckTargetGoalDifference OVER/UNDER/EQUAL` · estados `DEFENSIVE`, `OFFENSIVE`, `BALANCE` |

Lectura [I]: antes de decidir una acción, el selector **clasifica la jugada**:
si el rival tiene el balón (`CheckBallKeep FALSE`), si el balón está en un
rectángulo relativo a la jugada (`CheckInRect` con valores negativos), si el
ataque lleva poco tiempo (`CheckAttackTimer UNDER`), si el jugador está en
ventana de mover o atacar (`AngleKind MOVE_A` vs `ATTACK_A`), qué puesto ocupa
(`FormationRole`) y si es una transición con balón (`BaseTransKind BALL`).
Es el mismo patrón que Rustball usa en `decisions.rs` (`press_choice`,
`keeper_choice`) y que ahora usa `positioning.rs`.

### 2.4 Formaciones contextuales

- PES permite tres formaciones por conjunto táctico: **inicio, con balón y sin
  balón**, más la "formación fluida" opcional. [V] textos de la UI
  (`ESTRATEGIAS.md` §3.3, offsets 76.534).
- `TacticsFormation.bin.dec` guarda exactamente 3 grupos de 11 por bloque y 2
  bloques por equipo. [V estructura]
- La mayoría de los equipos no usa formación fluida: sólo 9 (bloque 1) y 15
  (bloque 2) de 501 tienen los tres grupos distintos. [V conteo]
- En el primer grupo hay 4 defensores en 456 equipos, 3 en 34 y 5 en 11.
  [V conteo / I lectura]

---

## 3. Tabla situación → comportamiento esperado

Estado de la fila = qué parte está respaldada por la evidencia de PES.

| Situación | Evidencia PES | Comportamiento esperado del bloque | Estado |
|---|---|---|---|
| **Ataque organizado** | `BaseTransKind BALL` · `FormationRole` · `AngleKind ATTACK_A` · módulos `support.o`, `combination.o`, `spaceRun.o` · UI "con balón" | El bloque acompaña con balón, se estira para dar opciones, los apoyos se ofrecen cerca y los delanteros buscan el espacio. | [V] concepto / [I] magnitud |
| **Contraataque** | `IsCounter.o`, `IsChanceCounter.o`: `CheckAttackTimer UNDER`, `CheckInRect`, `CompareDistBall`, `CompareAngle MOVE_A` vs `ATTACK_A` | Tras recuperar, el bloque pasa a modo vertical y angosto: la delantera se lanza, la línea media acompaña por el centro y la defensa no sube de más. | [V] nombres / [I] forma |
| **Saque de arco propio** | `setplayGuideGoalKick.o` · `goalKick.o` (32 B) · `ballplayerSetplay.o` | El arquero ejecuta; defensores abiertos a los costados del área para la salida, medios escalonados y delanteros altos. | [V] módulo / [I] geometría |
| **Saque de arco rival** | misma guía · Ley 16 (rival fuera del área) · `press.o`, `matchup.o` | Línea alta y compacta; delanteros presionan el borde del área, medios detrás y defensa cerca del medio campo. | [V] regla / [I] presión |
| **Tiro libre** | `setplayGuideFreeKickNear/Middle/Far.o` · `freekick.o` · `ballplayerSetplay.o` · `defenceMark.o` · `CheckSetplayKind → RestartKind FREE_KICK` | Barrera de 3 jugadores a 9,15 m del balón; los que sobran marcan a los atacantes del área, cubren el palo lejano y el borde para el rebote. La guía cambia según la distancia de la falta. | [V] tres guías / [I] reparto |
| **Córner** | `setplayGuideCornerKick.o` · `centering.o`, `centeringGet.o` | Atacantes al área (primer palo, segundo, punto penal, frontal, rebote), ejecutor y pase corto; defensores marcan del lado del arco, cubren palos y frontal. | [V] módulo / [I] reparto |
| **Defensa replegada** | `defence.o`, `defenceCover.o`, `defenceMark.o` · `CoachAttackLevelChange.o` estado `DEFENSIVE` · `DropDeep1GSR.o` | Bloque bajo y corto: líneas juntas, amplitud reducida, coberturas escalonadas y marcaje estrecho en el área. | [V] módulos / [I] forma |
| **Banda** | `centering.o`, `centeringGet.o` · `AngleKind MOVE_A` · `CheckInRect` · UI "por bandas" | El bloque se corre al lado del balón, el extremo de ese lado mantiene amplitud y el del otro lado se cierra al área. | [V] módulos / [I] forma |
| **Marcaje estrecho** | `IsCheckedTight.o`: `TargetToMarkPlayer`, `TargetToPassCourceCutPlayer`, `CompareDistPlayer UNDER` | El defensor se pega al marcado y corta la línea de pase, no sólo lo sigue. | [V] nombres / [I] significado |
| **Transición defensa→ataque** | `IsCounter` / `IsChanceCounter` + `teamEmotion.o` (`COUNTER`) | Ventana corta de contra: se decide con temporizador de ataque y zona del balón. | [V] tokens / [I] duración |

---

## 4. Qué adopta Rustball

Implementado en `crates/rb-sim/src/positioning.rs` y conectado al motor:

| Concepto PES | Rustball |
|---|---|
| Formación contextual (inicio/con/sin balón) | `Situation` + `ShapeTuning`: la formación base se ajusta por situación en `MatchEngine::tactical_base` |
| `IsCounter` / `IsChanceCounter` | `Situation::CounterAttack` (ventana `transition`/`counter_timer`) |
| `CheckInRect` / zona del balón | `ball_advance` (campo propio/rival) y `ball_side` (banda) en `SituationInput` |
| `setplayGuide*` por situación | acomodos explícitos: `setup_corner`, `setup_goal_kick`, `setup_free_kick_attack`, `setup_free_kick_defence`, `setup_wall` |
| `FormationRole` | `MatchPlayer::formation_slot` / `position` y `slot_side` |
| `defenceMark.o` / `IsCheckedTight` | marcaje de los atacantes del área en tiros libres y córners |
| `BaseTransKind` | posesión + transición en `situation_for` |

`TeamInstructions` no cambia de API: la forma por situación se **añade** a lo
que ya hacían presión, línea defensiva, amplitud, estilo, trampa y fluidez.

Reglas de aplicación, para no correr el balance de un partido simulado:

- La forma se escala por **zona**: en el círculo central (a menos de 8 m del
  centro) no hay contexto especial y a 20 m ya se aplica completa. Es el mismo
  criterio de zona que usan los selectores de PES con `CheckInRect`.
- Como el acomodo del córner que ya existía en el motor, los ajustes se
  aplican en **partidos jugables** (con un humano en cancha): una simulación
  IA vs IA se usa para métricas agregadas y no debe cambiar de balance. El
  motor documenta la misma decisión en `setup_corner`.
- Las reanudaciones (saque de arco, tiro libre, córner) se acomodan de forma
  explícita con `setup_goal_kick`, `setup_free_kick_attack`,
  `setup_free_kick_defence` y `setup_wall`.

### 4.1 Métricas medidas

`crates/rb-sim/examples/positioning_report.rs` juega un partido con humano y
agrega por situación (metros, salvo las columnas indicadas). Semilla fija,
equipo local con forma por situación:

| Situación | Muestras | Def-medio | Medio-ata | Largo | Ancho | Fuera de puesto | Opciones de pase |
|---|---|---|---|---|---|---|---|
| ataque organizado | 545 | 19.8 | 18.9 | 44.1 | 37.2 | 3.97 | 0.40 |
| contraataque | 181 | 17.4 | 21.1 | 45.3 | 34.7 | 1.94 | 0.80 |
| defensa organizada | 1292 | 14.4 | 22.0 | 48.0 | 35.2 | 1.25 | 1.09 |
| defensa replegada | 274 | 14.3 | 23.0 | 49.6 | 32.9 | 1.16 | 3.15 |
| lateral propio | 28 | 16.4 | 29.0 | 56.7 | 39.8 | 2.25 | 1.50 |
| lateral rival | 28 | 16.6 | 26.8 | 46.3 | 36.0 | 0.25 | 2.25 |
| saque de arco propio | 6 | 15.6 | 24.6 | 48.0 | 44.9 | 7.00 | 2.00 |
| saque de arco rival | 6 | 16.0 | 11.3 | 27.3 | 33.7 | 9.00 | 2.00 |
| saque inicial | 24 | 14.6 | 8.1 | 24.4 | 40.8 | 2.50 | 4.29 |
| tiro libre propio | 248 | 20.1 | 27.0 | 59.0 | 37.0 | 3.48 | 2.85 |
| tiro libre rival | 248 | 6.7 | 16.3 | 46.8 | 29.6 | 4.28 | 1.60 |

Lectura: el saque de arco propio es el bloque más ancho (44.9 m) y el rival el
más corto (27.3 m de largo) -presión junta líneas-; la contra separa medio y
ataque (21.1 m) más que el ataque organizado (18.9 m); la defensa replegada es
el bloque más angosto en juego abierto (32.9 m). Los valores exactos dependen
del partido: son indicadores, no constantes.

---

## 5. Métricas y tests

`positioning.rs` expone las métricas que usan los tests deterministas:

- `team_line_metrics`: altura media de las líneas defensiva, de medios y de
  ataque (en coordenadas de ataque), separación defensa-medio, medio-ataque,
  largo y ancho del equipo, centro de gravedad.
- `players_out_of_position`: jugadores a más de N metros de su puesto en la
  formación.
- `pass_options`: opciones de pase del portador (distancia jugable, no volver
  de más de 5 m salvo al arquero y línea de pase libre de rivales).

Tests:

- Unitarios en `positioning.rs`: clasificación (reanudación manda, contra,
  defensa replegada), monotonía de la forma (la contra es más profunda y más
  angosta que el ataque; la defensa replegada junta líneas), métricas
  espejadas por dirección de ataque.
- Integración en `engine.rs`: saque de arco propio y rival, tiro libre con
  barrera y coberturas, córner, contra, defensa replegada y banda con
  posiciones medidas sobre el motor real y semillas fijas.

---

## 6. Qué no se pudo verificar ([?] DESCONOCIDA)

- El significado campo por campo de `basePosition.o`, `spaceRun.o`,
  `defenceMark.o`, `defenceCover.o`, `support.o`, `combination.o`,
  `pullAway.o`, `selectorVision.o`: son tablas numéricas sin consumidor a la
  vista.
- El significado de cada campo de `setplayGuide*.o`; sólo se verificó que cada
  situación tiene su tabla y que hay campos constantes y campos variables.
- La semántica de `Tactics.bin.dec` y del segundo campo de
  `TacticsFormation.bin.dec`.
- Cómo pesa PES cada módulo en la posición final: la posición que ve el jugador
  es el resultado de una combinación de base, marcaje, cobertura, espacio,
  apoyo y contexto que no se puede reconstruir sin el ejecutable.

---

## Anexo · Reproducción

```powershell
# Inventario de módulos de un .dec de dt18
python dump_mod.py dt18_constant_team.bin.dec basePosition.o

# Cadenas (predicados) de los selectores
python dump_strings.py dt18_selector_sub.bin.dec

# Guías de balón parado
foreach ($m in 'setplayGuideCornerKick.o','setplayGuideFreeKickNear.o',
               'setplayGuideFreeKickMiddle.o','setplayGuideFreeKickFar.o',
               'setplayGuideGoalKick.o') {
    python dump_mod.py dt18_constant_match.bin.dec $m
}
```

Los scripts auxiliares son de análisis (fuera del repositorio); los datos de
entrada son los `.dec` de `real_db_dec\`, generados por
`extract_dt18_constants.py`.
