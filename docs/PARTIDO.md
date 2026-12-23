# Cómo funciona un partido

Documento de referencia del motor de partido de Rustball, escrito leyendo
`crates/rb-sim`. Explica el ciclo de vida del partido, la máquina de estados,
los reinicios, las reglas implementadas, la IA, las métricas y cómo se conecta
con competiciones y carrera.

Convenciones:

- Rutas relativas a `rustball/`.
- `archivo:línea` remite al código que respalda cada afirmación.
- Los números de línea son una foto del código leído al escribir este documento
  (18/12/2026). `crates/rb-sim/src/engine.rs` está en edición concurrente, así
  que una línea puede correrse: el nombre de la función o del módulo citado al
  lado es la referencia estable.
- Lo que no se pudo determinar con el código se marca como **desconocido** al
  final, en vez de inventarlo.
- La arquitectura general de los crates está en
  [ARQUITECTURA.md](ARQUITECTURA.md).

---

## 1. Entrada: cómo nace un partido

### 1.1 Configuración

El partido se describe con `MatchConfig` (`crates/rb-sim/src/engine.rs:119-126`):

```rust
pub struct MatchConfig {
    pub home: TeamId,
    pub away: TeamId,
    pub rules: CompetitionRules,
    pub physics: PhysicsSettings,
    pub seed: u64,
}
```

- `rules` viene de la competición (`CompetitionRules`,
  `crates/rb-data/src/model.rs:707-724`: sustituciones, banco, alargue,
  penales, goles de visitante, minutos, suspensiones, puntos, tamaño de
  plantel).
- `physics` sale del mundo (`World::physics`,
  `crates/rb-data/src/world.rs:42-52`).
- `seed` hace el partido reproducible.

`MatchConfig::friendly` arma la configuración de un amistoso con reglas
estándar (`crates/rb-sim/src/engine.rs:128-137`), y `MatchSetup`
(`:165-195`) agrega un `MatchPlan` táctica opcional y `TeamOrders`.

### 1.2 Construcción del motor

`MatchEngine::new` (`crates/rb-sim/src/engine.rs:1009-1134`) hace, en orden:

1. Resuelve los colores de los dos equipos y elige el kit del árbitro que más
   contrasta (`:1013-1023`; lógica en `crates/rb-sim/src/kits.rs`).
2. Arma los dos equipos con `build_match_team` (`:1024-1027`).
3. Aplica el límite de sustituciones de la competición a cada equipo
   (`:1028-1029`).
4. Deriva las instrucciones tácticas del plan de cada equipo
   (`TeamInstructions::from_tactics`, `:1030-1033`; tipo en
   `crates/rb-sim/src/tactics.rs:172`).
5. Inicializa el estado (fase `Playing`, reloj en cero, mitad 1, semilla,
   `FixedStep` de 1/60, árbitro, etc.; `:1043-1130`).
6. Siembra el RNG con la semilla (`:1131`) y hace el saque inicial
   (`begin_restart(Kickoff, 0, CENTER)`, `:1132`), que deja la fase en
   `MatchPhase::Kickoff`.

`build_match_team` (`crates/rb-sim/src/player.rs:458`) arma los 11 titulares
asignando a cada slot de la formación el mejor jugador disponible para ese
puesto (puntaje por overall en el puesto + bonus por coincidencia exacta +
fuerte bonus para arqueros, `:485-507`), garantiza un arquero en cancha
(`:509-523`) y agrega un banco limitado por `bench_size`. Cada titular es un
`MatchPlayer` (`crates/rb-sim/src/player.rs:40`) con atributos, puesto, rol de
IA, stamina, etc.

La app puede reemplazar después el once automático por la alineación guardada:
`apply_lineup` en `crates/rb-app/src/window_ui.rs:8962`; el modelo `Lineup` vive
en `crates/rb-ui/src/lineup.rs`.

### 1.3 Previa

Antes del primer paso, `rb-ui` escribe los planes tácticos en el motor
(`rb_ui::apply_match_plans`, `crates/rb-app/src/window_ui.rs:9508`; definición en
`crates/rb-ui/src/prematch.rs`) y, según el modo, se engancha el entrenador IA
del rival (`attach_match_coaches`, `crates/rb-app/src/window_ui.rs:9440-9511`).

---

## 2. Reloj, paso fijo y escala de tiempo

- **Paso fijo:** `FIXED_DT = 1.0 / 60.0` (`crates/rb-sim/src/engine.rs:51`).
  `MatchEngine::step(dt)` acumula el tiempo real en un `FixedStep`
  (`crates/rb-core/src/math.rs:248`) y ejecuta N `fixed_update`
  (`crates/rb-sim/src/engine.rs:2471-2476`). `simulate_to_end` hace lo mismo en
  un bucle acotado por un guard de 400 000 pasos (`:2478-2484`).
- **Escala de tiempo:** `DEFAULT_TIME_SCALE = 12.0` (`:53-55`): el reloj de
  juego avanza `dt * time_scale` (`:2545`), así un partido de 90 minutos se
  juega en unos 2 minutos y medio de simulación. Se puede cambiar con
  `set_time_scale` (`:1357`).
- **Física en tiempo real:** el vuelo del balón y las ventanas de reglas que
  dependen de él usan `dt` real, no el reloj acelerado
  (`crates/rb-sim/src/engine.rs:951-954`, `:2585-2591`).
- **Sub-pasos del balón:** la física corre a 240 Hz (`PHYSICS_SUBSTEP_HZ`,
  `crates/rb-sim/src/ball.rs:22`) con hasta 16 sub-pasos por tick
  (`:25`); el motor llama `ball.step_substepped` (`crates/rb-sim/src/ball.rs:146`;
  uso en `crates/rb-sim/src/engine.rs:2590`) para que un remate fuerte no
  atraviese postes.
- **Duraciones:** cada mitad dura `match_minutes / 2` minutos
  (`half_seconds`, `crates/rb-sim/src/engine.rs:2419-2421`), cada mitad del
  alargue 15 minutos (`half_end`, `:2423-2432`) y el tiempo añadido es
  `clamp(30 s + tiempo perdido, 30 s, 300 s)` (`added_time`, `:2441-2445`).
  El reloj se muestra en `MatchClock` (segundos jugados y mitad 1..4;
  `:508-520`).

---

## 3. Fases del partido

`MatchPhase` (`crates/rb-sim/src/engine.rs:494-506`):

| fase | significado | quién la pone |
|---|---|---|
| `Kickoff { team }` | espera y ejecución del saque inicial | `begin_restart(Kickoff…)`, `:2646` |
| `Playing` | juego abierto | `execute_restart`, `:3418` |
| `Restart { kind, team }` | lateral, saque de arco, córner o tiro libre | `begin_restart`, `:2646` |
| `Penalty { team }` | penal ejecutado por la IA | `begin_restart(Penalty…)` |
| `SetPiece { team, kind }` | tiro libre, córner, lateral, saque de arco o penal a cargo del humano | `enter_set_piece`, `:3743` |
| `HalfTime` | entretiempo | `check_clock`, `:11441` |
| `ExtraTimeBreak` | descanso antes de la 3.ª/4.ª mitad | `check_clock`, `:11462`, `:11477` |
| `Shootout` | tanda de penales | `start_shootout`, `:11575` |
| `Finished` | partido terminado | `finish_match`, `:11505` |

Los reinicios posibles son `RestartKind` (`:484-492`): `Kickoff`, `ThrowIn`,
`GoalKick`, `Corner`, `FreeKick`, `Penalty`.

---

## 4. Un tick completo

`fixed_update` (`crates/rb-sim/src/engine.rs:2498-2640`) es el corazón del
partido. En cada paso de 1/60 s:

1. Si el partido terminó, no hace nada (`:2499-2501`).
2. Avanza `real_time` (`:2503`).
3. Despacha según la fase (`:2505-2543`):
   - `HalfTime`/`ExtraTimeBreak`: descuenta el temporizador y reanuda con
     saque (`:2506-2520`).
   - `Shootout`: ejecuta `step_shootout` (`:2521-2524`).
   - `SetPiece`: avanza **el reloj de juego en tiempo real**, descuenta la
     ventana de decisión, actualiza IA, mantiene el orden del penal, mueve
     jugadores y, si vence la ventana, la IA ejecuta la jugada
     (`:2525-2540`). Es la única fase donde el reloj no se acelera.
   - `Finished`: nada (`:2541`).
4. Calcula `game_dt = dt * time_scale` (`:2545`).
5. Para `Kickoff`, `Restart` y `Penalty`: si hay pausa de escena bloqueante
   (`restart_hold`: cartel de tarjeta, saque inicial o penal de la IA), la
   descuenta y vuelve; si no, descuenta el temporizador del reinicio en tiempo
   real, reubica al árbitro, mueve jugadores y ejecuta el reinicio cuando
   corresponde (`fixed_update`, rama `Restart`). La espera no consume reloj de
   juego (`dead_ball_time`). La IA no tiene pantalla de espera: decide durante
   un tiempo aleatorio (`ai_restart_delay`) y ejecuta al vencerlo; el humano
   abre su ventana de decisión en el primer paso de la fase.
6. En `Playing`, avanza el reloj y enfría la pausa de cartel pendiente
   (`:2571-2576`).
7. Actualiza entrenadores IA (`:2580`), IA (`:2581`), árbitro (`:2582`) y
   momentum (`:2583`).
8. Mueve jugadores (`:2584`).
9. Si el balón no tiene dueño, integra la física con sub-pasos (`:2585-2591`).
10. Resuelve el toque del árbitro al balón (Ley 9): si corresponde, balón a
    tierra (`:2596-2605`).
11. Cobra offside por interferencia sin tocar el balón (Ley 11)
    (`:2608-2611`).
12. Actualiza posesión (`:2612`), resuelve el pase en curso (`:2615`), aleja
    al árbitro (`:2618`), mide avance central (`:2619`) y eventos tácticos
    (`:2620`).
13. Si hay un penal en curso y alguien controló el balón, lo resuelve como no
    gol (`:2623-2627`).
14. Actualiza la ley de la ventaja (`:2628`).
15. Revisa reglas de balón (gol, salida, marco): si algo pasó, termina el tick
    (`:2632-2635`).
16. Evalúa atajada del arquero (`:2636`), estadísticas de posesión (`:2637`),
    sustituciones automáticas (`:2638`) y reloj (`:2639`).

Entre tick y tick, la app sólo aporta entradas y dibuja el estado resultante.

---

## 5. Reinicios y pelota parada

### 5.1 `begin_restart`

`begin_restart(kind, team, spot)` (`crates/rb-sim/src/engine.rs:2646-2749`):

- Muestra la tarjeta pendiente si la había y descarta el pase en curso
  (`:2648-2650`).
- Cierra el penal en curso sin resolver (`:2652-2654`).
- Coloca el balón en el punto (limitado a la cancha), en cero y sin dueño
  (`:2656-2660`).
- Limpia offside pendiente, pase en vuelo, mano previa, ventaja, tiro libre
  indirecto, ejecutor y origen del reinicio (`:2661-2680`).
- Guarda `restart_kind`, `restart_team` y `restart_spot` (`:2681-2683`).
- Fija la demora del reinicio: el humano recibe la ventana de decisión
  (`restart_wait`) y la IA una espera aleatoria de decisión
  (`ai_restart_delay`); sólo el saque inicial y el penal de la IA conservan
  pausa de cartel bloqueante. El silbato además limpia las acciones
  transitorias de todos los jugadores (barrida, estirada, salto, golpeo,
  velocidad y objetivo viejo) para que nadie quede colgado en la pose anterior
  durante la interrupción.
- Cambia la fase (`:2714-2718`).
- Prepara el terreno según el reinicio: saque inicial (`setup_kickoff`,
  `:2719-2724`), penal (`setup_penalty`, `:2725-2727`), distancia legal
  (`enforce_restart_distance`, `:2728`), saque de arco con su formación y
  presión (`:2729-2735`), córner con las dos áreas pobladas (`:2736-2739`),
  barrera y ataque/defensa del tiro libre (`:2740-2748`).

### 5.2 `execute_restart`

`execute_restart` (`:3418-3531`) decide quién ejecuta:

- Si el equipo que reinicia (o el que defiende un penal) tiene un humano, entra
  en `enter_set_piece` y espera la decisión (`:3425-3446`).
- Si no:
  - **Penal**: `take_penalty` (`:3448-3450`).
  - **Saque inicial**: si el rival invadió el círculo, se repite (hasta 2
    retomas); si no, el jugador del círculo **patea un pase** (nunca se lleva la
    pelota) con `take_kickoff`, y se pasa a `Playing`. Con humano en cancha el
    saque es una pelota parada más (`SetPiece`, ventana de 3 s) donde la mira
    elige la dirección del pase y el botón de pase/remate lo ejecuta; la IA
    pasa sola hacia un compañero en la dirección por defecto.
  - **Resto de reinicios**: la IA ejecuta de verdad el saque con el ejecutor
    asignado (o el más cercano; el arquero en el saque de arco) llamando a
    `take_set_piece` (`:3479-3529`): córner como centro, lateral como
    lanzamiento, tiro libre como remate o pase, saque de arco como despeje
    elevado.

### 5.3 Procedimiento de cada reinicio

`take_set_piece` (`:4416-4600`) primero valida el procedimiento con
`restart_procedure` (`:4354-4405`):

| reinicio | chequeos | evidencia |
|---|---|---|
| Lateral | pies del ejecutor en la línea o afuera (si no, lateral para el rival); rival a menos de 2 m ⇒ demora y amarilla | `:4359-4373` |
| Córner | rival dentro de 9.15 m ⇒ se repite | `:4374-4383` |
| Saque de arco | rival dentro del área ⇒ se repite | `:4384-4394` |
| Tiro libre | rival encima del balón ⇒ amarilla, pero se deja jugar rápido | `:4395-4401` |

Si el procedimiento no se rearma, ejecuta según el tipo (`:4444-4587`):

- **Penal:** el arquero elige palo (humano) o se sortea (IA); se congela la
  situación de Ley 14 y se remata (`:4445-4480`).
- **Córner:** se busca en el área al mejor compañero para el centro y se lanza
  un arco medido (`:4481-4524`).
- **Tiro libre:** pase si hay receptor, remate si está a menos de 32 m, centro
  bombeado si está lejos (`:4525-4548`).
- **Lateral:** lanzamiento con las manos, corregido para que entre al campo
  (`:4549-4561`).
- **Saque de arco:** despeje elevado largo, buscando un receptor a más de
  `GOAL_KICK_MIN_DISTANCE` (`:4562-4585`).

Al final marca al ejecutor (doble toque) y el origen del reinicio
(`:4588-4599`).

### 5.4 Pelota parada humana

Cuando hay un humano en el equipo que reinicia, `enter_set_piece`
(`:3743-3820`) acomoda al ejecutor, le entrega el balón, elige arquero/pateador
y abre `MatchPhase::SetPiece`. La ventana de decisión es de **10 segundos
reales** por defecto y configurable (`SET_PIECE_SECONDS_DEFAULT`, `:636-639`;
`configure_set_piece_decision`, `:3550-3555`); al vencer, `auto_take_set_piece`
(`:4602`) la ejecuta por la IA.

En la ventana:

- `handle_set_piece_input` (`:3922-3989`) lee `PlayerInput`: movimiento para
  apuntar, `shot_power` para la potencia, `shoot`/`pass` para ejecutar, y
  `taker_next`/`taker_prev` para rotar el ejecutor.
- Sólo una ranura humana ejecuta y sólo una elige la estirada del arquero en un
  penal (`:3953-3987`).
- El ejecutor se puede cambiar entre los elegibles
  (`eligible_set_piece_takers`, `:3591-3627`; `select_set_piece_taker`,
  `:3681-3701`; `rotate_set_piece_taker`, `:3705-3724`).

La UI de esta ventana está en `crates/rb-ui/src/setpiece.rs` (lógica y layout) y
`crates/rb-app/src/setpiece_ui.rs` (dibujo).

### 5.5 Retomas

`retake_restart` (`:4336`) repite el reinicio con el mismo o con el otro equipo
(por ejemplo, lateral mal ejecutado). `restart_retakes` limita a 2 las
repeticiones por reinicio (`:4355-4357`) y `MAX_PENALTY_RETAKES = 3`
(`:633-634`) acota los penales repetidos.

### 5.6 Distancia legal

`enforce_restart_distance` (`:3332`) reacomoda a los rivales para respetar la distancia reglamentaria
en cada reinicio (`:2728`), y en una pelota parada humana `update_ai` vuelve a
mantener a los rivales a 9.15 m (`:4852-4872`).

### 5.7 Playbook de pelota parada

Una jugada preparada (`SetPlay`, `crates/rb-sim/src/playbook.rs`) es un guion de
córner, tiro libre o lateral: qué rol cumple cada jugador en el área
(`PlayRole`), con qué demora se mueve, quién es el destinatario preferido del
centro y con qué id numérico se guarda. La `PlayLibrary` colecciona hasta cinco
jugadas activas por equipo y `PlayAssignments` decide cuál sale según:

- el tipo de jugada (`PlayKind`: córner, tiro libre o lateral),
- la zona (`PlayZone`: lado izquierdo/derecho visto por el atacante y sector
  defensivo/medio/ofensivo; `classify_zone` normaliza el córner a zona
  ofensiva), y
- el botón que se aprieta, sin mezclarse con los botones de remate o pase.

La ejecución arma los movimientos y los señuelos de la jugada y busca al
destinatario con el centro. Después del remate, `PlayTransition` mantiene la
fase extendida mientras el equipo atacante conserve la pelota en zona de
ataque, con histéresis para que un microtoque no desarme la jugada (0,35 s de
posesión sostenida, 0,8 s de gracia por pérdida) y un tope de tiempo de 12 s
(`PLAY_EXTENDED_MAX`). Si pierde la pelota, sale por la línea o el fondo, o se
agota el tope, se rearma la formación habitual.

La capa de UI (`crates/rb-ui/src/playbook.rs`) comparte el editor entre la
pantalla de Estrategia y el HUD: `PlaybookEditor` para la biblioteca y la matriz
de asignación, `PlaybookLayout` para dibujo e hit-test, `PlaybookBook` para
persistir por equipo en `saves/playbooks.txt` y `PlaybookHud` para mostrar la
jugada activa y sus botones durante el partido.

### 5.8 Cambio de ejecutor

En la ventana de decisión de pelota parada se puede cambiar quién ejecuta:
`eligible_set_piece_takers` arma la lista de elegibles,
`select_set_piece_taker` elige uno y `rotate_set_piece_taker` avanza/retrocede.
Las entradas son `taker_next`/`taker_prev`; sólo una ranura humana ejecuta y
sólo una elige la estirada del arquero en un penal.

La ventana dura **10 segundos reales** por defecto
(`SET_PIECE_SECONDS_DEFAULT`), se configura por partido
(`configure_set_piece_decision`) y al vencer `auto_take_set_piece` la resuelve
la IA. El saque inicial tiene su ventana corta de 3 s: es un golpeo obligatorio
(Ley 8), no una conducción.

### 5.9 Cambios

Un cambio se puede **decidir en cualquier momento** del partido
(`substitute`), pero se **ejecuta en la próxima interrupción**: salida del
balón, falta, saque de meta, lateral, córner, entretiempo o balón a tierra. Si
el juego ya está detenido, se hace en el acto. La cola es
`pending_subs` y se aplica en `begin_restart`/`drop_ball` con
`apply_pending_substitutions`; el panel de pausa muestra el cambio pedido
(`pending_substitutions`).

Al aplicarse arranca la escena del cambio (`SubstitutionWalk`): el jugador que
sale camina hasta la banda más cercana y el que entra arranca desde esa banda
hacia el puesto que quedó libre. La escena la dibuja la app (el que sale se
dibuja unos instantes más) y la IA espera a que termine antes de sacar.

### 5.10 Ventanas de cambio y convocatoria

Las reglas de partido (`CompetitionRules`, `crates/rb-data/src/model.rs`) cuentan
los cambios dos veces: por cantidad (`substitutions`, 5 por defecto) y por
**ventanas** (`substitution_windows`, 3 por defecto). Las reglas configurables
son:

| campo | efecto |
|---|---|
| `substitutions` | cambios máximos por equipo |
| `bench_size` | jugadores en el banco (12 por defecto) |
| `substitution_windows` | interrupciones en las que se pueden hacer cambios |
| `extra_time_sub_windows` | ventanas extra cuando hay alargue (1 por defecto) |
| `half_time_window` | el entretiempo no consume ventana |
| `emergency_substitutions` | lesión o arquero expulsado no consumen ventana |
| `max_matchday_squad` | convocados por partido; `0` = 11 titulares + banco |

Todos los cambios hechos en la misma interrupción comparten ventana, y
`SubstitutionReason` distingue el cambio táctico del de emergencia (lesión o
arquero expulsado).

---

## 6. Reglas implementadas

El motor aplica las leyes del juego en `engine.rs`, con evaluaciones puras en
`rules.rs` y `discipline.rs`. Los eventos públicos están en `events.rs`
(`MatchEventKind`, `:8-86`; `CardKind`, `:88`; `CardReason`, `:105`;
`GoalDisallowedReason`, `:139`).

### 6.1 Balón en juego, gol y salida

`check_ball_rules` (`crates/rb-sim/src/engine.rs:10766-10870`):

- Primero rebota en postes/travesaño como caños reales (Ley 10)
  (`:10769`, `bounce_off_goal_frame`, `:10877`).
- Gol: **todo** el balón cruzó la línea de fondo, entre los postes y por debajo
  del travesaño (Leyes 9 y 10) (`:10775-10811`).
- Si el balón salió por la línea de fondo: saque de arco o córner según el
  último toque (`:10812-10844`).
- Si salió por la banda: lateral para el otro equipo (`:10846-10867`).

Un penal en curso se resuelve aparte al cruzar la línea (`:10798-10816`).

En `score_goal` (`:10989`) se aplican además:

- Gol en propia desde un reinicio: córner para el rival según la matriz de las
  Leyes 8 y 13-17 (`own_goal_from_restart`, `:10971-10987`, uso `:11004-11023`).
- Gol directo de lateral: no vale, se cobra saque de arco o córner
  (`:11024-11036`).
- Anulación por infracción previa del mismo equipo (mano o falta) dentro de la
  ventana `GOAL_CANCEL_SECONDS = 10` (`:618-624`; campos `last_infraction` y
  `hand_touch`, `:711-734`).

### 6.2 Offside (Ley 11)

- **Línea:** el segundo último defensor rival, el balón o la mitad de la
  cancha, lo que esté más cerca del arco rival (`offside_line`,
  `crates/rb-sim/src/engine.rs:10178-10194`). El arquero cuenta
  (`opponent_offside_line`, `:10374`).
- **Posición:** sólo en campo rival, comparando la parte delantera del cuerpo
  (sin brazos) con la línea, con 0.2 m de tolerancia (`is_offside_position`,
  `:10149-10164`).
- **Juicio al momento del pase:** al tocar el balón se guarda una foto con los
  compañeros habilitados en posición adelantada (`record_offside_snapshot`,
  `:10196-10231`); el offside se decide con esa foto, no con la posición al
  llegar el balón.
- **Exenciones:** saque de arco, lateral y córner no tienen offside directo
  (`:4431-4435`).
- **Toque posterior:** se distingue juego deliberado del rival (habilita),
  atajada deliberada del arquero (no habilita) y rebote/desvío (no habilita)
  (`OffsideTouchKind`, `:799-808`; `resolve_offside_touch_kind`, `:10226`).
- **Interferencia sin tocar:** tapar al arquero o ir al balón también se cobra
  (`check_offside_interference`, `:10318`).
- **Trampa de offside:** la línea sube a propósito (`attempt_offside_trap`,
  `:10258`), con métricas de offsides provocados y de trampa rota
  (`trap_offsides`, `trap_breaks` en `MatchStats`, `:294-297`).
- **Ventana de la jugada:** una jugada de offside sin toque caduca a los 8 s
  reales (`OFFSIDE_PHASE_SECONDS`, `:613-616`).

### 6.3 Faltas, ventaja y tarjetas (Ley 12)

- `commit_foul` (`:8785`) aplica la falta; `keeper_challenge_foul` (`:8935`) la
  carga ilegal contra el arquero que tiene el balón.
- **Ventaja:** la falta se perdona si el agredido sigue jugando; si pierde el
  balón se vuelve al tiro libre (`update_advantage`, `:8725-8752`; ventana
  `ADVANTAGE_SECONDS = 3`, `:618-620`). Una tarjeta decidida durante la ventaja
  se muestra al reanudarse (`pending_card`, `:908-909`; `flush_pending_card`,
  `:9190`).
- **Criterio de tarjeta** (`card_for`, `:9009-9032`):
  - fuerza excesiva ⇒ roja (juego brusco grave);
  - DOGSO ⇒ roja, salvo intento genuino de jugar el balón dentro del área
    (amarilla);
  - disidencia ⇒ amarilla;
  - SPA (cortar ataque prometedor) ⇒ amarilla;
  - barrida por detrás/temeraria y plancha: roja o amarilla según gravedad y
    tirada;
  - persistencia: faltas leves acumuladas ⇒ amarilla.
- **Persistencia:** `crates/rb-sim/src/discipline.rs:56` decide la tarjeta por
  persistencia (3 faltas del mismo jugador o 4 del equipo en el período,
  `:17-23`); el conteo se reinicia al amonestar y en cada período
  (`reset_discipline_period`, `:11496-11503`).
- **Manos:** `handball_situation` (`:9344`) reúne la observación y
  `rules::assess_handball` (`crates/rb-sim/src/rules.rs:153`) decide si la mano
  fue deliberada, natural, si amplió el cuerpo o negó un gol; `commit_handball`
  (`:9393`) aplica tiro libre o penal y tarjeta.
- **DOGSO y SPA:** puntajes puros en `rules::dogso_score`
  (`crates/rb-sim/src/rules.rs:265`) y contexto de ataque prometedor en
  `promising_attack_context` (`crates/rb-sim/src/engine.rs:9059`).
- **Expulsión:** `send_off` (`:9227`) normaliza los arqueros en cancha
  (`:9290-9292`) y abandona el partido si un equipo queda con menos de 7
  jugadores (Ley 3) (`should_abandon_match`, `:9308-9312`;
  `abandon_match`, `:9296`).
- **Disidencia:** tarjeta si el infractor está cerca del árbitro
  (`dissent_card`, `:10425`; `check_dissent`, `:10429`).

### 6.4 Arquero (Leyes 12, 14 y 16)

- **Cesión (backpass):** si un compañero se la pasa con el pie, el arquero no puede tomarla con las manos (`keeper_hands_allowed`, `:7011`; `keeper_backpass`, `:966-969`); se registran cesiones con pie/pecho/cabeza y las ilegales (`MatchStats`, `:381-390`). Si la toma con la mano, tiro libre indirecto (`commit_keeper_backpass`, `:7114`).
- **Retención:** máximo 8 segundos con las manos (`KEEPER_HOLD_LIMIT_SECONDS = 8.0`, `:80-83`; `update_keeper_hold`, `:6920`). Pasado el límite, córner para el rival (`keeper_excess_hold`, `:6988`).
- **Cuerpo cuando no puede usar manos:** bloquea con el cuerpo en vez de dejar pasar el balón (`keeper_body_block`, `:7131`; métrica `keeper_body_blocks`, `:388-390`).
- **Distribución:** decide cuándo soltar o sacar (`keeper_distribute`, `:7184`); el humano tiene acciones de arquero (`KeeperAction`, `crates/rb-sim/src/input.rs:37`).
- **Carga ilegal:** se cobra falta y tarjeta al que embiste al arquero que tiene el balón en las manos (`keeper_challenge_foul`, `:8935`; test `challenging_the_keeper_holding_the_ball_is_a_foul_and_a_yellow`, `:16086`).
- **Salida:** el arquero AI sale a cortar balones sueltos y centros (`keeper_rushes`, `keeper_claims` en `MatchStats`, `:330-368`).

### 6.5 Penal (Ley 14)

- Un penal se inicia con `begin_penalty` (`:11525-11529`) o por una falta en el área.
- `setup_penalty` (`:3372`) ordena el área y la línea del arquero.
- Al rematar se congela la situación: invasión de atacante, invasión de defensor y arquero adelantado (`PenaltySituation`, `:748-758`; `penalty_situation`, `:9519`).
- `PenaltySituation::outcome` / `MatchEngine::penalty_outcome` (`:760-769`, `:9494`) decide gol, fallo o repetición según la Ley 14; `resolve_penalty` (`:9571`) y `resolve_penalty_kick` (`:9619`) lo aplican.
- El arquero humano elige el palo de la estirada en la pelota parada (`set_piece_keeper_dive`, `:3566-3573`).

### 6.6 Tanda de penales

- `start_shootout` (`:11553`) inicia la tanda; se dispara sola al empatar un partido de copa configurado con penales (`check_clock`, `:11468-11470`, `:11484-11489`).
- `step_shootout` (`:11721`) gestiona turnos, tiempos y resultado; `resolve_shootout` (`:11757`) ejecuta cada remate; `shootout_winner` (`:11837`) determina el ganador.
- `ShootoutInfo` (`:546-562`) es lo que la UI dibuja; `shootout_info` (`:11575`) lo expone.
- El humano patea con `submit_shootout` (`:11649`) o `submit_shootout_slot` (`:11664`) y el arquero elige la estirada con `set_shootout_dive` (`:11608`) / `set_shootout_dive_slot` (`:11620`).
- La tanda no se abandona por cantidad de jugadores (Ley 10; `should_abandon_match`, `:9308-9312`).

### 6.7 Reloj, entretiempo y alargue

`check_clock` (`:11396-11492`):

- No actúa si el partido ya está en una fase de corte (`:11397-11405`).
- Si el reloj no llegó al final de la mitad más añadido, sigue (`:11407-11410`).
- Un reinicio pendiente o un penal en curso se completan antes de cerrar la
  mitad (Leyes 7 y 14) (`:11411-11423`).
- Se anuncia el añadido antes de cerrar la mitad (`:11425-11435`).
- Mitad 1 ⇒ entretiempo, cambio de lados y recuperación de energía
  (`:11437-11453`).
- Mitad 2 ⇒ si hay empate y la competición tiene alargue, se juega; si no, se
  va a penales (si corresponde) o se termina (`:11455-11473`).
- Mitades 3 y 4 (alargue) y cierre final (`:11474-11490`).

`finish_match` (`:11505-11517`) copia el marcador y los penales a
`MatchScore`, cierra los entrenadores IA y emite `FullTime`.

---

## 7. Inteligencia artificial

La IA se actualiza en `update_ai` (`crates/rb-sim/src/engine.rs:4658-4945`),
que en cada tick:

1. Descuenta cooldowns de acciones (`:4659-4676`).
2. Refresca el control espacial del campo y la histéresis de intenciones sin
   balón (`:4677-4687`; `refresh_pitch_control`, `:6496`).
3. Tickea acciones en curso (pared, segundo jugador, pase en vuelo, ventanas de
   transición) (`:4689-4697`).
4. Actualiza el contexto de formación (inicio/ataque/defensa) con histéresis
   (`:4699-4711`).
5. Cierra el rearme defensivo si el bloque volvió a su forma (`:4712-4714`).
6. Caduca el centro en vuelo (`:4716-4738`).
7. Actualiza la retención del arquero (`:4740-4741`).
8. Elige el perseguidor de cada equipo (`:4751-4775`).
9. Si el balón tiene dueño y no es humano ni pelota parada, decide con
   `owner_decision` (`:4777-4789`).
10. Para cada jugador: temporizador de reacción por dificultad y stamina,
    `compute_target` y decisión de sprint (`:4797-4847`).
11. Aplica presión del segundo jugador (`:4849-4850`), respeta distancias en
    set pieces (`:4852-4872`), resuelve barridas y presión/entradas
    (`:4874-4935`).
12. Muestrea métricas sin balón cada 2 s (`:4937-4942`) y aplica la entrada
    humana al final (`:4944`).

### 7.1 IA con balón

`owner_decision` (`:7230-7451`) es un árbol de probabilidades por segundo
escaladas por `dt`:

- acciones especiales estilo PES (`ai_action`, `:7240`; implementadas en
  `engine_actions.rs`);
- el arquero con manos decide por `update_keeper_hold`, y con los pies juega
  rápido (`:7254-7279`);
- salida corta si está encerrado en su tercio (`:7281-7300`);
- remate según distancia, ángulo de arco, urgencia, atacando y error
  (`:7302-7328`);
- centro desde la banda en el tercio ofensivo si hay gente en el área
  (`:7330-7358`);
- centro raso atrás desde la línea de fondo (`:7360-7369`);
- pase con factores de tempo y estilo (posesión / contragolpe / equilibrado)
  (`:7371-7407`);
- cambio de banda (`:7409-7417`);
- pase filtrado, más probable si un delantero arranca al espacio
  (`:7419-7431`);
- toque de gambeta y regate esquivando la presión (`:7433-7450`).

### 7.2 IA sin balón

`compute_target` (`:5569-6148`) decide el objetivo de cada jugador:

- arqueros: `keeper_target` (`:5580-5582`);
- receptor de un pase en vuelo: va al encuentro (`receiver_target`,
  `:5584-5589`);
- delantero que arranca: intercepta la trayectoria (`:5590-5597`);
- base posicional de la formación (`tactical_base`, `:6597`) coordinada con la
  línea según tenencia (`:5598-5608`);
- rearme tras pérdida con contra-presión o repliegue (`recovery_target`,
  `:5610-5617`; `update_defensive_recovery`, `:5058`);
- el perseguidor usa el árbol de decisión `decisions::press_choice`
  (presionar / contener / replegar) (`:5619-5681`);
- contra-presión coordinada (`:5683-5700`);
- presión coordinada cortando la mejor opción de pase (`:5702` y siguientes);
- el resto se suma a la capa de IA sin balón de `offball.rs` (desmarques,
  relevos, tercer hombre, coberturas, marcaje) y al posicionamiento por
  situación de `positioning.rs`.

### 7.3 Entrenador IA

`AiCoach` (`crates/rb-sim/src/coach.rs:365`) elige el plan inicial según la
diferencia de fuerza de los equipos y lo ajusta durante el partido (marcador,
minuto, expulsiones, posesión). Se evalúa como máximo una vez por minuto y
además ante un gol, una expulsión o el descanso (`crates/rb-sim/src/coach.rs:90`;
`update_coach`, `crates/rb-sim/src/engine.rs:1586`). Los presets de estilo
(`TacticalPreset`, `crates/rb-sim/src/tactics.rs:366`) van de `Catenaccio` a
`HighPress`.

### 7.4 Dificultad

`Difficulty` (`crates/rb-data/src/model.rs:896`) ajusta parámetros de IA
(reacción, anticipación, error, agresividad) vía `DifficultyParams`
(`crates/rb-sim/src/ai.rs`) y `difficulty_params`
(`crates/rb-sim/src/engine.rs:1714`). El valor por defecto del motor es
`Professional` (`:1079`) y se cambia con `set_difficulty` (`:1361`).

### 7.5 Control humano

- Hasta 4 ranuras humanas (`MAX_HUMAN_SLOTS = 4`, `:564-565`; `HumanSlotInfo`,
  `:580-591`), dos equipos y co-op (`crates/rb-ui/src/multiplayer.rs`).
- `apply_input_slot` guarda la entrada (`:1992`), `apply_human_slot` la procesa
  (`:2208`) y `apply_human` recorre las ranuras (`:2202`).
- El control cambia de jugador automáticamente al perder/ganar el balón
  (`select_controlled`, `:2039`; `switch_controlled`, `:2169`), salvo en modo
  fijado ("Ser leyenda": `lock_human_player`, `:1870`).
- Tras un pase, el control acompaña al receptor durante `AUTO_CHASE_SECONDS`
  (`:626-628`, `:2152-2169`).

### 7.6 Habilidades de jugador

El catálogo es `PlayerSkill` (`crates/rb-sim/src/skills.rs`), un bitmask de 12
habilidades que el motor consulta en la jugada concreta: pase incisivo (menos
error entre líneas), tiro colocado, trivela (más comba en remates y centros),
anticipación, primer toque, marcaje, cabezazo, velocidad, físico, líder
(mejora leve a los compañeros cercanos), especialista en penales y reflejos de
arquero. Cada uso se registra en `stats.skill_usage` por equipo, así que el
efecto es medible en el resumen del partido.

### 7.7 Moral de equipo

`TeamEmotion` (`crates/rb-sim/src/emotion.rs`) acumula una moral acotada a
`-1..=1` por equipo. Los eventos del partido la mueven con magnitudes fijas:
gol propio `+0.20`, gol en contra `-0.20`, atajada `+0.05`, palo `+0.03`,
amarilla `-0.05`, roja `-0.15`, penal convertido `+0.15`, penal errado `-0.10`,
entre otros. La moral decae hacia 0 con el reloj, se resetea a medias en el
entretiempo y también la mueve la charla técnica. No reemplaza al `momentum`:
se suman sin duplicar la misma fuente y su efecto es un factor multiplicativo
leve acotado a `0.97..=1.03` sobre agresividad, precisión de pase, sprint y
anticipación.

### 7.8 Lesiones del partido

`MatchPlayer.injury` marca la lesión en cancha (0 sano, 1 leve, 2 grave) y el
motor emite `MatchEventKind::Injury { team, player, severe }`. Cada lesión nueva
queda además en `match_injury_report()` (`MatchInjury { team, player, severe,
minute }`): el motor no persiste nada, sólo reporta. El riesgo sube con la fatiga
(`fatigue_injury_factor`) y es menor en amistoso (`MatchKind`).

Quien guarda el parte médico entre partidos es la capa que sobrevive al motor:

- la **carrera**, en `SquadStatus` (`rb-ui/src/contracts.rs`): registra las
  lesiones del partido jugado en ventana después de descontar las vigentes y
  antes del sorteo semanal, así una lesión nueva no pierde una fecha en el mismo
  partido en que ocurrió y no hay doble descuento;
- los **torneos multi-partido** (torneo local, escalera y draft), en
  `InjuryBook`: un libro por equipo humano que se descuenta partido a partido,
  se guarda dentro del estado del torneo y se vacía al iniciar o terminar.

`set_unavailable_players` inyecta una baja previa en el motor como red de
seguridad, y la alineación se filtra antes con `Lineup::fix_with`. Un amistoso
descarta el parte: no deja consecuencias.

---

## 8. Métricas y calificaciones

`MatchStats` (`crates/rb-sim/src/engine.rs:266-427`) acumula el partido. Está
agrupado en bloques:

- **Posesión y pases:** posesión, pases, completados, cortos/largos/elevados,
  en juego abierto, centros, atacantes en el área por centro (`:268-273`,
  `:337-356`).
- **Ataque:** remates, al arco, elevados, penales, goles en propia
  (`:268-309`).
- **Defensa:** quites, intentos, duelos ganados/perdidos, atajadas, salidas,
  despejes, manos del arquero (`:274-304`, `:357-368`).
- **Reglas:** faltas, faltas leves, amarillas por persistencia, córners,
  offsides, tarjetas, laterales, cesiones, bloqueos de cuerpo, carteles y
  tiempo muerto (`:283-307`, `:377-407`).
- **Táctica y transición:** recuperaciones, recuperaciones altas, offsides de
  trampa, trampa rota, contragolpes, tiempo por tercio, avance central,
  transiciones defensivas (`:290-311`, `:419-426`).
- **Subsistemas:** métricas de IA sin balón (`offball::OffBallMetrics`,
  `:419-422`) y de transición (`crate::transition::TransitionMetrics`,
  `:423-426`).

Se derivan:

- `MatchStats::pass_accuracy` (`:429-440`),
- `possession_percent` (`:442-453`),
- `lifted_shot_percent` (`:455-464`).

Al terminar, `player_ratings` (`:1300`) calcula una calificación por jugador
(`PlayerRating`, `:467-482`) y `man_of_the_match` (`:1337`) elige el MVP. La app
los muestra en el resumen (`draw_match_summary`,
`crates/rb-app/src/window_ui.rs:11694`).

---

## 9. Del partido a la temporada

1. El motor termina en `MatchPhase::Finished` y expone `result()`
   (`MatchScore`, `crates/rb-sim/src/engine.rs:2490-2496`).
2. `MatchScore::to_result` lo convierte en `rb_comp::MatchResult`
   (`:256-263`; tipo en `crates/rb-comp/src/result.rs:6`).
3. La temporada registra el resultado con `Season::record_result`
   (`crates/rb-comp/src/season.rs:723`), que actualiza la tabla
   (`crates/rb-comp/src/table.rs:65`) o la llave
   (`crates/rb-comp/src/knockout.rs:217`).
4. Al cerrar la temporada, `Season::finish`
   (`crates/rb-comp/src/season.rs:924`) devuelve el `SeasonReport` (`:255`)
   con campeones, clasificados, ascensos/descensos y cupos continentales.
5. La carrera (`crates/rb-ui/src/career.rs`) y la leyenda
   (`crates/rb-ui/src/legend.rs`) consumen ese reporte y guardan el estado.

Para los partidos que no se juegan en ventana, la UI usa el motor detallado en
headless (`rb_ui::simulate_match`, `crates/rb-ui/src/match_mode.rs:96-105`) o la
simulación rápida `quick_simulate` (`crates/rb-sim/src/quick.rs:101-144`), que
calcula un marcador con fuerza de plantel, Poisson, alargue y penales.

---

## 10. Cómo ejecutarlo y observarlo

```powershell
# Partido detallado en consola
cargo run -p rb-app -- sim 42

# Partido IA vs IA en ventana
cargo run -p rb-app -- watch

# Tests del motor
cargo test -p rb-sim --offline
```

Ejemplos de análisis incluidos en `crates/rb-sim/examples/`: `balance_report`,
`gameplay_report`, `home_away_check`, `match_stats`, `offball_report`,
`penalty_report`, `physics_report`, `playability_report`, `positioning_report`,
`realism_report`, `rhythm_metrics`, `rules_metrics`, `spatial_report`,
`tactics_report`, `wave5_report`.

Tests de integración en `crates/rb-sim/tests/`: `coach`, `multiplayer`,
`ola5_metrics`, `penalty_law14`, `realism` y `tactics`.

El determinismo se verifica con la semilla: `same_seed_same_result`
(`crates/rb-sim/src/engine.rs:11865`) y las métricas de la ola 5
(`crates/rb-sim/tests/ola5_metrics.rs`).

---

## 11. Desconocidos y límites

- **Afinación fina:** las probabilidades y constantes del motor (tasas de
  remate, quite, tarjeta, etc.) son heurísticas ajustadas a mano; no hay un
  documento de referencia externo que las fije. Este documento describe qué
  reglas implementan, no valida que los valores sean los definitivos.
- **Funciones internas muy largas:** no se auditó línea por línea
  `compute_target` (~580 líneas) ni todo `move_players`; lo descrito sale de su
  código inicial, sus comentarios y de las funciones auxiliares que llaman.
- **Cobertura de métricas:** no se verificó que todos los campos de
  `MatchStats` se incrementen en todos los casos; algunos pueden ser
  diagnósticos de subsistemas específicos.
- **IA del arquero humano y de la tanda:** se documentó la API y los flujos
  principales; el balance exacto de las probabilidades de atajada
  (`penalty_save_chance`, `crates/rb-sim/src/engine.rs:11810`) no se contrastó
  contra un modelo externo.
- **Rendimiento:** no se midió el costo de un partido completo en este
  documento; `STATUS.md` (§ Pendientes conocidos) lista los pendientes de
  rendimiento.
