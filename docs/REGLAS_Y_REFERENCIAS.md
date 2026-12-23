# Reglas y referencias · Rustball

> Investigación del reglamento FIFA/IFAB (las 17 leyes) y su traducción al motor
> de Rustball, con checklist accionable priorizado.
> Fecha: 2026-12-15. Alcance de escritura: `docs/` (este archivo). No se copiaron
> capturas, assets ni textos de PES al repositorio.
> Autor: subagente `rules-research` (tarea `task-80`).

---

## 0. Resumen ejecutivo

- **El reglamento vigente lo administra la IFAB** (International Football
  Association Board), con 4 votos de FIFA y 4 de las asociaciones inglesas,
  escocesa, galesa y norirlandesa; las leyes se actualizan el 1 de julio de cada
  año [V: Wikipedia, *Laws of the Game*].
- **La mayor brecha de Rustball no es "faltan reglas" sino la precisión
  geométrica:** el motor decide salida de balón y gol cuando el **centro** del
  balón cruza la línea (`pos.x < 0.0`, etc.), y la Ley exige que cruce **todo el
  balón** [V: código `crates/rb-sim/src/engine.rs:7859`, `:7945`; V: Ley 9/10].
- **La mano es el segundo hueco:** el modelo actual es probabilístico por altura
  y extensión del brazo (`rules.rs`), sin límite axila/hombro, sin exención por
  desvío en el propio cuerpo y sin "cuerpo antinaturalmente más grande"
  geométrico [V: `crates/rb-sim/src/rules.rs`; V: Ley 12].
- **El arquero tiene retención propia (6 s humano / 1.4 s IA → saque forzado),
  pero no la sanción de la Ley 12.2:** desde 2025 el máximo es de **8 s** con las
  manos y la sanción es **córner** para el rival [V: código
  `engine.rs:5015-5022`; V: Wikipedia, *Goalkeeper*, citando la aprobación de
  IFAB del 1 de marzo de 2025].
- **El offside está muy cubierto** (foto al momento del pase, exenciones de
  lateral/saque de arco/córner, trampa, rebote del arquero, fin de fase), pero
  falta el caso "interfiere con el rival sin tocar el balón" [V: tests de
  `engine.rs`; V: Ley 11].
- El documento contiene **52 detalles accionables** (24 de reglas, 10 de IA,
  8 de animación y 10 de presentación), con **10 P0** definidos en la §5.5.

---

## 1. Método, fuentes y límites

### 1.1 Leyenda

| Marca | Significado |
|---|---|
| **[V] VERIFICADA** | Leída en una fuente citada en esta sesión (texto de Wikipedia que cita las Leyes, código de Rustball con ruta y línea, o documento local con evidencia). |
| **[I] INFERIDA** | Conclusión razonada a partir de la evidencia, sin confirmación directa. |
| **[NV] NO VERIFICADA** | Conocimiento general (sobre todo de otros juegos) que no se pudo comprobar en esta sesión. No se usa como requisito. |
| **[DESC]** | Descartada / sin evidencia localizable (se usa sólo en citas de docs de PES). |

### 1.2 Fuentes consultadas

| Fuente | URL / ubicación | Resultado en esta sesión | Uso |
|---|---|---|---|
| IFAB · Laws of the Game (oficial) | https://www.theifab.com/laws/latest/offside/ | HTTP 200 pero **cuerpo vacío** (sitio renderizado por JS) | Referencia oficial citada; no se pudo extraer texto |
| IFAB · PDF 2024/25 | https://downloads.theifab.com/downloads/laws-of-the-game-2024-25?l=en | `application/pdf`: `web_fetch` no soporta PDF | No se pudo leer |
| IFAB · PDF 2025/26 | https://downloads.theifab.com/downloads/laws-of-the-game-2025-26-en | HTTP 406 | No se pudo leer |
| The FA · Law 11 (espejo oficial) | https://www.thefa.com/football-rules-governance/lawsandrules/laws/football-11-11/law-11---offside | HTTP 200, pero el texto quedó dominado por la navegación | No se usó para citar |
| Wikipedia · *Laws of the Game* | https://en.wikipedia.org/wiki/Laws_of_the_Game_(association_football) | OK | Lista de las 17 leyes, historia, jurisdicción |
| Wikipedia · *Offside*, *Fouls and misconduct*, *Goalkeeper*, *Penalty kick* | https://en.wikipedia.org/wiki/Offside_(association_football) y equivalentes | OK | Texto de las leyes con referencias |
| Wikipedia · *Throw-in*, *Goal kick*, *Corner kick*, *Kick-off*, *Free kick*, *Dropped-ball*, *Scoring in association football*, *Penalty shoot-out*, *Substitute* | https://en.wikipedia.org/wiki/Throw-in y equivalentes | OK (extractos en texto plano vía API de Wikipedia) | Detalle de reinicios |
| Wikipedia · *Penalty area* | https://en.wikipedia.org/wiki/Penalty_area | OK | Medidas del área (16.5 m) |
| Buscador web | proveedor DeepSeek | **HTTP 402 Insufficient Balance** | Sin búsqueda web esta sesión |
| Código de Rustball | `crates/rb-*/src` (workspace local) | Local | [V] comportamiento actual |
| Docs de investigación de PES | `docs/PES_INTELIGENCIA.md`, `docs/PES_INTELIGENCIA_2.md`, `docs/PES_POSICIONAMIENTO.md`, `docs/ESTRATEGIAS.md`, `docs/REFERENCIAS_VISUALES.md` | Local | [V] hallazgos de PES 2017 |
| Capturas de PES | `E:\Projects\PES\PES 2017\shots\` (PNG) | Material de referencia local | No se incluyen en el repo |

**Límite declarado:** no se pudo leer el texto oficial de la IFAB en esta sesión
(sitio JS y PDFs no soportados). Los detalles de las leyes se verificaron contra
artículos de Wikipedia que citan la edición 2019-2024 de las Leyes y, para los
cambios recientes, contra las entradas que documentan los cambios 2025 y 2026.
La fecha actual (2026-12-15) implica que puede haber cambios 2026/27 además de
los aquí documentados; conviene contrastar con la edición vigente en IFAB antes
de cerrar cada oleada [I].

### 1.3 Reglas de este documento

1. Cada afirmación lleva **[V]**, **[I]** o **[NV]** (las comparaciones con
   otros juegos son **[NV]** salvo PES 2017, que se apoya en docs locales).
2. No se inventan reglas ni medidas: lo que no se pudo verificar se marca como
   tal o se omite.
3. Las prioridades P0-P3 se definen en la §5.0.
4. No se copian assets, capturas, modelos ni textos de PES/Konami.
5. El workspace está compartido: otro agente puede estar modificando código en
   paralelo. Las rutas, líneas y nombres de test citados son los observados al
   escribir este documento (2026-12-15) y pueden haberse movido.

---

## 2. Las 17 leyes: regla esencial e impacto en el videojuego

| # | Ley | Regla esencial | Impacto en un videojuego | Marcas |
|---|---|---|---|---|
| 1 | El campo de juego | Superficie reglamentaria, marcas, áreas, arco, punto penal, círculo central, arco de esquina | Geometría, detección de límites y áreas, cámara | [V] Rustball: 105×68, área 16.5/40.32, punto penal 11, arco 7.32×2.44 (`geometry.rs`); [V] área 16.5 y punto 11 (Wikipedia); [I] rangos IFAB (largo 100-110, ancho 64-75) |
| 2 | El balón | Esférico, medidas y presión homologadas | Radio para "balón entero", física de vuelo, spin | [I] circunferencia 68-70 cm; [V] `BALL_RADIUS = 0.11` en `ball.rs` (circunferencia ≈ 0.69 m, consistente) |
| 3 | Los jugadores | 11 por lado, mínimo 7, sustituciones, arquero, expulsados | Expulsiones, cambios, abandono del partido | [I] hasta 5 cambios en 3 ventanas (+ conmoción); [V] un expulsado no se reemplaza y 5 rojas dejan al equipo por debajo del mínimo (Wikipedia, *Fouls and misconduct*; Wikipedia, *Substitute*) |
| 4 | El equipamiento | Camiseta, short, medias, canilleras, botines; arquero con color distinto; sin objetos peligrosos | Kits, colores y detalle del modelo 3D | [I] (no se verificó el texto de la Ley 4 en esta sesión) |
| 5 | El árbitro | Autoridad plena, ventaja, tarjetas, cronometraje, decisiones | Motor de decisiones y presentación | [V] ventaja y tarjetas (Wikipedia; `engine.rs`); [I] resto |
| 6 | Los otros oficiales | Jueces de línea, cuarto árbitro, VAR | Banderín, señalización, repeticiones | [I] (no se verificó el texto de la Ley 6) |
| 7 | La duración | Dos tiempos de 45, entretiempo, tiempo añadido, alargue, tanda | Reloj, descuento, fin de tiempo | [I] 2×45 y 15 de entretiempo; [V] implementación de descuento (`engine.rs:1952-1968`) |
| 8 | Inicio y reanudación | Saque inicial y balón a tierra | Reinicios | [V] (Wikipedia, *Kick-off*, *Dropped-ball*) |
| 9 | Balón dentro y fuera | El balón está fuera cuando **todo** el balón cruzó **toda** la línea | Límite de cancha y línea de fondo | [V] (Wikipedia, *Throw-in*: "the whole ball passes over the touchline") |
| 10 | El resultado | Gol: **todo** el balón pasa la línea de gol entre postes y bajo el travesaño; tanda para desempates | Validación de goles y anulaciones | [V] (Wikipedia, *Scoring in association football*; *Penalty shoot-out*) |
| 11 | El offside | Posición de offside, 3 formas de intervenir, exenciones | Regla + IA defensiva/ofensiva | [V] (Wikipedia, *Offside*) |
| 12 | Faltas y conducta incorrecta | Tiro libre directo/indirecto, mano, tarjetas, DOGSO, SPA, ventaja | Disciplina, penales, expulsiones | [V] (Wikipedia, *Fouls and misconduct*; `rules.rs`, `engine.rs`) |
| 13 | Tiros libres | Directo o indirecto, 9.15 m, barrera, gol directo limitado | Set pieces | [V] (Wikipedia, *Free kick*) |
| 14 | El penal | 11 m, procedimiento, invasión y retomas | Momento clave | [V] (Wikipedia, *Penalty kick*; tests de `engine.rs`) |
| 15 | El saque de banda | 2 m al rival, dos manos, desde atrás y arriba, sin gol directo, sin offside | Reinicio frecuente | [V] (Wikipedia, *Throw-in*) |
| 16 | El saque de arco | En juego al patear y moverse, rivales fuera del área, sin offside | Reinicio y salida de presión | [V] (Wikipedia, *Goal kick*) |
| 17 | El saque de esquina | Balón en el arco de esquina, 9.15 m, gol directo (olímpico), sin offside | Set piece ofensivo | [V] (Wikipedia, *Corner kick*) |

> Nota: las Leyes 1-7 se documentan aquí de forma breve; las Leyes 8-17 se
> desarrollan en la §3 porque son las que más cambian el resultado de un partido.

---

## 3. Temas profundos

### 3.1 Mano (Ley 12.1)

| Regla real | Marca |
|---|---|
| El límite entre hombro y brazo es la parte inferior de la axila: por debajo es mano/brazo, por encima es hombro (permitido). | [V] Wikipedia, *Fouls and misconduct*, citando la Ley 12 |
| No todo toque de mano/brazo es infracción: hay que juzgar si fue **deliberado**, si el brazo/la mano hizo el cuerpo **"antinaturalmente más grande"**, o si el jugador **marcó un gol** con mano/brazo (aun sin intención). | [V] ídem |
| Contacto accidental e inevitable, por ejemplo a corta distancia y sin tiempo razonable de reacción, no se sanciona. | [V] ídem |
| El arquero tiene las mismas reglas fuera de su área; dentro del área, si maneja el balón cuando no le está permitido (cesión, doble toque), el castigo es tiro libre indirecto. | [V] ídem |
| Un gol marcado directamente con mano/brazo por el atacante no vale, aunque sea accidental. | [V] Wikipedia, *Scoring in association football* |
| Una mano deliberada que niega un gol u ocasión manifiesta es roja, salvo arquero dentro de su propia área. | [V] Wikipedia, *Fouls and misconduct* |

**En Rustball hoy** [V]: `rules.rs` modela `HandballSituation` con altura, distancia,
velocidad, extensión del brazo, salto, barrida, estirada y cobertura del balón;
`assess_handball` devuelve `contact` y `offense` probabilísticos y
`handball_decision` resuelve con dos tiradas. Hay tests de brazo pegado,
extensión, alcance, balón a quemarropa y barrida.

**Brechas:** no hay zona axila/hombro [I], no hay exención por desvío del propio
cuerpo/cabeza/pie [I], no hay volumen "antinaturalmente más grande" [I] y la
anulación de gol con mano depende de `last_infraction` con ventana de tiempo
[V: `engine.rs` ~8047], no de una regla determinista de mano en la secuencia [I].
Ver REG-04, REG-05 y REG-06.

### 3.2 Offside (Ley 11)

| Regla real | Marca |
|---|---|
| Estar en posición de offside no es infracción: hay que estar en la mitad rival, más cerca de la línea de gol que el balón y el **segundo último rival**. Manos y brazos de todos (incluido el arquero) no cuentan; sí la cabeza, el cuerpo y los pies. | [V] Wikipedia, *Offside* |
| Hay infracción sólo si el jugador interviene en la jugada: interfiere con el juego (toca el balón), interfiere con un rival (le obstruye la visión, lo desafía, intenta jugar un balón cercano, hace una acción evidente) u obtiene ventaja de un rebote/despeje. | [V] ídem |
| Se juzga en el instante en que un compañero toca o juega el balón. | [V] ídem |
| No hay offside si el balón llega directamente de saque de arco, saque de esquina o saque de banda. Tampoco si el último toque real del rival fue un **juego deliberado** (salvo atajada deliberada). | [V] ídem |
| La sanción es tiro libre indirecto donde el jugador se involucró. No es falta ni tarjeta, salvo conducta antideportiva (por ejemplo salir del campo para engañar). | [V] ídem |

**En Rustball hoy** [V]: hay foto del offside en el toque (`record_offside_snapshot`),
resolución al control del balón (`resolve_offside_touch`), exenciones para lateral,
saque de arco y córner (`offside_exempt_kick`), fin de fase por control rival,
por tiempo (`OFFSIDE_PHASE_SECONDS = 8.0`) y por juego deliberado del rival,
línea que incluye al arquero, trampa de offside y estadísticas
(`offsides`, `trap_offsides`, `passes_to_offside`). Tests existentes:
`offside_is_judged_at_the_moment_of_the_pass`,
`the_goalkeeper_counts_for_the_offside_line`,
`no_offside_directly_from_throw_in_goal_kick_or_corner`,
`a_goalkeeper_parry_does_not_reset_offside`,
`offside_does_not_cancel_a_goal_by_another_player`,
`a_pass_to_an_offside_teammate_is_called`,
`offside_trap_steps_up_and_catches_the_runner`, entre otros.

**Brechas:** el caso "interfiere con un rival sin tocar el balón" no está
evidenciado en el código [I: sólo se resuelve al tocarse el balón], el rebote en
palo/travesaño no está cubierto de forma explícita [I], y la línea se calcula con
un punto del jugador, no con su extensión corporal excluyendo brazos [V código;
V ley]. Ver IA-01, IA-02 e IA-03.

### 3.3 Faltas, tarjetas y ventaja (Leyes 12.2-12.3)

| Regla real | Marca |
|---|---|
| Se sanciona cargar, saltar, patear, empujar, golpear, hacer tackle o entrar de forma **imprudente** (falta), **temeraria** (amarilla) o con **fuerza excesiva** (roja). | [V] Wikipedia, *Fouls and misconduct* |
| DOGSO (ocasión manifiesta de gol): roja. Excepción: si es dentro del área y hubo intento genuino de jugar el balón, amarilla. La mano deliberada que niega gol es roja incluso dentro del área (salvo arquero en su área). | [V] ídem; [V] implementación en `engine.rs::card_for` |
| SPA (detener un ataque prometedor): amarilla. | [V] ídem |
| Juego brusco grave (fuerza excesiva, en disputa del balón) y conducta violenta (agresión, incluso sin balón) son rojas. Bite/escupitajo y lenguaje ofensivo también. | [V] ídem |
| La ventaja permite seguir la jugada; la sanción queda en el bolsillo y se muestra en la próxima detención. | [V] ídem; [V] implementación (`advantage`, `pending_card`, test `a_card_is_shown_at_the_next_stoppage_after_the_advantage`) |

**En Rustball hoy** [V]: `card_for` usa contexto (barrida, desde atrás, comprometido,
área, DOGSO, disidencia) y tiradas; el DOGSO dentro del área con intento genuino
es amarilla y fuera/sin intento es roja; hay segunda amarilla → roja, disidencia
cerca del árbitro y ventaja con reversión si el agredido pierde el balón.

**Brechas:** no hay SPA, no hay distinción formal de juego brusco grave vs
conducta violenta, no hay simulación [V: búsqueda de `simulation|diving` sólo
encuentra el campo `diving` de la mano] y el DOGSO por mano no está separado.
Ver REG-11, REG-12 y REG-21.

### 3.4 Reinicios (Leyes 8, 13-17)

| Reinicio | Desde | ¿Gol directo? | ¿Offside? | Doble toque | Propia puerta |
|---|---|---|---|---|---|
| Saque inicial | Punto central | Sí (al rival) | Sí | Indirecto | Córner [V] |
| Tiro libre directo | Lugar de la falta | Sí (al rival) | Sí | Indirecto | Córner [V] |
| Tiro libre indirecto | Lugar de la falta | No | Sí | Indirecto | Córner [V] |
| Penal | Punto penal | Sí | No aplica | Indirecto | Sólo puede ser gol propio por rebote [V] |
| Lateral | Punto de salida por la banda | No | **No** | Indirecto | Córner [V] |
| Saque de arco | Área chica | Sí (al rival) | **No** | Indirecto | Córner [V] |
| Córner | Arco de esquina | Sí (olímpico) | **No** | Indirecto | Córner [V] |
| Balón a tierra | Donde estaba el balón | No hasta que toquen 2 jugadores | Sí | Permitido al primero | Gol/de arco según caso [V] |

Fuentes [V]: Wikipedia, *Kick-off*, *Free kick*, *Penalty kick*, *Throw-in*,
*Goal kick*, *Corner kick* y *Dropped-ball*. Detalles que suelen olvidarse:
- El lateral exige **2 m** de distancia al rival, ambos pies en la línea o afuera,
  balón desde atrás y por encima de la cabeza [V].
- El saque de arco está en juego desde que se patea y se mueve con claridad; desde
  2019 no hace falta que salga del área [V].
- Desde 2026 se puede dar córner al rival si el saque de arco no se ejecuta dentro
  de los 5 s posteriores a un aviso del árbitro [V]. La fecha exacta de entrada en
  vigor debería contrastarse con la edición vigente [I].
- El córner permite gol directo; un gol en propia desde el córner da córner [V].
- En balón a tierra, todos salvo el jugador designado deben estar a 4 m; el balón
  está en juego cuando toca el suelo y no vale gol hasta que lo toquen dos
  jugadores [V].

**En Rustball hoy** [V]: hay saque inicial, lateral, saque de arco, córner, penal,
tiro libre y balón a tierra, con tests (`kickoff_respects_the_centre_circle_and_halves`,
`a_throw_in_leaves_the_hands_and_not_the_foot`,
`a_throw_in_is_not_a_backpass_nor_an_offside_kick`,
`a_direct_throw_in_goal_does_not_count`,
`ai_corner_is_a_real_cross`,
`an_ai_goal_kick_is_a_real_lofted_clearance`,
`rival_goal_kick_presses_high_and_stays_out_of_the_box`,
`a_dropped_ball_restarts_with_the_last_team_and_keeps_rivals_away`).
**Brechas:** matriz uniforme de gol en propia desde reinicios [I], distancia de 9.15 m y
barrera [I], procedimiento de lateral (foul throw) [I]. Ver REG-09, REG-13 a REG-18.

### 3.5 Tiempo añadido (Ley 7)

| Regla real | Marca |
|---|---|
| El árbitro juega el tiempo perdido por: sustituciones, atención a lesionados, pérdidas de tiempo, sanciones disciplinarias, festejos de gol, revisiones de VAR, pausas médicas/refresco, penales y cualquier otra causa. El tiempo exacto lo decide el árbitro. | [I] (resumen de la Ley 7; no se pudo leer el texto oficial) |
| Si hay que ejecutar o repetir un penal, el tiempo se extiende hasta completarlo. | [I] |

**En Rustball hoy** [V]: `add_stoppage()` acumula por mitad; `added_time()` =
`30 s base + lo acumulado`, acotado a 30-300 s; se anuncia (`added_time_seconds`)
y hay tests (`added_time_counts_each_half_and_is_announced`,
`a_full_match_announces_added_time`). Los eventos que suman hoy incluyen gol,
tarjeta, cambio, lesión, penal y otras detenciones [V: llamadas a
`add_stoppage` en `engine.rs`].

**Brechas:** retención del arquero, festejo, revisión (si se agrega VAR),
completar un penal sobre el final y pausas de refresco no están como causas
explícitas [I]. Ver REG-20.

### 3.6 El arquero (Leyes 12, 14, 16)

| Regla real | Marca |
|---|---|
| Sólo el arquero puede usar las manos, y sólo dentro de su propia área. | [V] Wikipedia, *Goalkeeper* |
| No puede manejar con las manos un balón cedido deliberadamente con el pie por un compañero ni un lateral de un compañero; tampoco puede volver a manejarlo tras soltarlo, hasta que lo toque otro jugador. | [V] Wikipedia, *Fouls and misconduct* |
| Retención con las manos: desde 1997, 6 s (tiro libre indirecto); desde 2025, **8 s** y, si se excede, **córner** para el rival. La sanción se aprobó en IFAB el 1 de marzo de 2025. | [V] Wikipedia, *Goalkeeper*; [V] Wikipedia, *Corner kick* |
| En un penal, al momento del golpe, el arquero debe tener al menos parte de un pie tocando o en línea con la línea de gol, mirando al pateador. | [V] Wikipedia, *Penalty kick* |

**En Rustball hoy** [V]: `keeper_holding_hands` marca la posesión con las manos;
`update_keeper_hold` incrementa `keeper_hold` y a los **6 s** si lo controla un
humano (o **1.4 s** si es IA) llama a `keeper_distribute`. Manejar fuera del área
se sanciona como mano (`commit_handball`), y la cesión tomada con las manos es
tiro libre indirecto (`commit_keeper_backpass`), con tests.

**Brechas:** la sanción real (córner a los 8 s) no está implementada; hoy se fuerza
la distribución, que es una solución de jugabilidad razonable para la IA pero no
aplica al humano que quiere demorar [V código + I]. Ver REG-08 y ANI-01.

### 3.7 Penal y tanda de penales (Leyes 10 y 14)

| Regla real | Marca |
|---|---|
| El pateador debe identificar; sólo arquero y pateador dentro del área; el resto afuera, detrás del punto y a 9.15 m; el balón debe patearse hacia adelante y estar inmóvil. | [V] Wikipedia, *Penalty kick* |
| El arquero puede moverse antes del golpe, pero con al menos parte de un pie en la línea al momento del golpe. | [V] ídem |
| Invasión y resultado se resuelven con la matriz de la Ley 14 (gol/retención/afuera según quién invade). | [V] ídem |
| La tanda de desempate es "5 tiros por equipo, jugadores distintos, ventaja insalvable termina antes, muerte súbita después"; se aplica "reduce to equate" si un equipo tiene menos jugadores; no se abandona el partido durante la tanda aunque un equipo quede con menos de 7. | [V] Wikipedia, *Penalty shoot-out* |

**En Rustball hoy** [V]: tests `penalty_retake_rules_follow_law_14`,
`a_penalty_is_retaken_when_the_keeper_is_off_his_line`,
`an_attacker_invading_the_area_retakes_a_scored_penalty`,
`an_attacker_invasion_does_not_retake_a_missed_penalty`,
`a_keeper_off_his_line_retakes_a_missed_penalty`,
`a_retaken_penalty_is_taken_again_and_can_be_scored`, y tanda interactiva
documentada en el README.

**Brechas:** penal de dos toques (tap), penal que debe completarse más allá del
tiempo, "reduce to equate" en la tanda y no-abandono durante la tanda [I].
Ver REG-19.

---

## 4. Comparación con juegos de fútbol

### 4.1 PES 2017 (evidencia local del repo)

Estos hallazgos salen de `docs/PES_INTELIGENCIA_2.md` y compañía y están marcados
allí como [V] sobre el ejecutable de PES 2017. Se pueden usar como referencia de
diseño sin copiar assets.

| Subsistema de PES 2017 | Hallazgo verificado | ID en el doc | Lectura para Rustball |
|---|---|---|---|
| Árbitro | Subsistema propio con enums `FoulKind`, `FoulSituation`, `OffsideActionKind`, `AdvantageKind` y funciones `CheckConditionForFoul`, `CheckFoulKind`, `CheckIsAdvantage` | R1-R4 | El árbitro merece un módulo propio de decisión |
| Ventaja | Estado de primera clase con eventos `ADVANTAGE`, `DISADVANTAGE`, `FOUL_ADV` y tres tasas (`advantageousRateClassical/Normal/Offensive`) | R6-R7 | Ventaja contextual por zona y ritmo, no sólo "el agredido conserva el balón" |
| Tarjetas | Modelo con `RED_CARD`, `YELLOW_CARD_ACCUMULATION`, `NUM_YELLOW`, `redMultiplier`, `yellow_delay`, `red_delay`; HUD con estados `y1`, `r1`, `y1r1`, `y2r1` | R8-R9 | HUD que acumula amarillas y combina con roja |
| Offside | Pipeline propio: `CheckOffsideKindDetail`, `CheckOffsideGoal`, `CheckDistanceOffsidePlayerAndOffsideLine`, `WAIT_OFFSIDE_LINE`, `offside_LineHome/Away`, `RATIO_OFFSIDETRAP` | R10 | Línea de offside como objeto visual y de juego |
| Gol anulado | Secuencia `OFFSIDE_GOAL_START` → `..._LINESMAN` → `..._CELEBRATE` → `..._OBJECTION` | R11 | Pequeña secuencia de presentación, no sólo un evento de texto |
| Reinicios | `KICK_OFF`, `THROW_IN`, `GOAL_KICK`, `CORNER_KICK`, `PENALTY_KICK`, `RestartStep`, `SETPLAY_BALLSET`, `restartPosTable` | R13-R14 | Set pieces como máquina de estados |
| Lateral | `THROWIN_ADMIT`, `THROWIN_ROTATE`, `throwRangeLongMax`, `throwInTime2` | R15 | Alcance y tiempo de saque |
| Arquero | `CheckHoldBallInKeepersHand`, recogida clasificada como mano (`PICKUP_H_*`) o cuerpo (`PICKUP_A_*`), `GK_SAVE_WITH_ONE_HAND` | R18-R19 | Separar posesión con manos de posesión con cuerpo |
| Mano/cesión de campo | La regla exacta no se localizó; sólo los chequeos del arquero y el estado "hand enable" | R20 [DESC] | Oportunidad: Rustball ya tiene un modelo de mano propio |
| Estadísticas | Faltas, offsides y amarillas por jugador; `cornerkick_num` | R21-R22 | Exponer stats de reglas en el resumen |
| HUD | 54 clases RTTI de `match2D`, incluye `ModelOffside`, `ModelYellowCard`, `Radar`, `PkScore`, `Time` | P1-P3, P5 | Separar el HUD en piezas |

### 4.2 eFootball, EA FC y Football Manager [NV]

> Estas comparaciones son conocimiento general y **no se verificaron en esta
> sesión** (el buscador web no estaba disponible). Sirven para inspiración de
> diseño, no como requisito.

| Aspecto | PES 2017 / eFootball | EA FC | Football Manager | Lo que sugiere a Rustball |
|---|---|---|---|---|
| Autoridad del árbitro | Árbitro con subsistema propio en PES 2017 [V]; eFootball moderno se presume similar [NV] | Decisiones arbitrales con animaciones y revisión VAR en algunas competiciones [NV] | Motor simula árbitros, tarjetas y disciplina [NV] | Mantener el árbitro como módulo de decisión y no como efecto visual |
| Mano | PES 2017 no localizó la regla [V] | Se presume implementada y ajustada por "mano" desde 2021 [NV] | Se presume lógica discreta de eventos [NV] | Modelo geométrico propio (axila, brazo, cuerpo) |
| Offside | Pipeline propio con línea visual [V] | Presentación de línea y revisión [NV] | Eventos discretos, sin línea 3D [NV] | Cobrar bien + mostrar línea en repetición |
| Arquero | Chequeos de manos separados [V] | Animaciones de atajada y reglas de tiempo [NV] | Atributos y decisiones [NV] | Regla de 8 s con sanción, no sólo temporizador |
| Tiempo añadido | `ADDED_TIME` en el estado del partido [V] | Descuento mostrado por el cuarto árbitro [NV] | Descuento calculado por eventos [NV] | Sumar todas las causas reales |
| Presentación de regla | Secuencias de gol anulado, placa de tarjetas [V] | Replays y overlays [NV] | Sólo texto/log [NV] | Breve secuencia + repetición congelada |

### 4.3 Qué tomar de cada referencia

| Idea | Quién lo hace | Cómo se adapta a Rustball | Pri |
|---|---|---|---|
| Secuencia de gol anulado por offside | PES [V R11] | `PRE-04`: cartel + banderín + repetición congelada | P2 |
| HUD de tarjetas acumuladas | PES [V R9] | `PRE-02`: amarillas como puntos acumulados y roja combinada | P2 |
| Ventaja con contexto | PES [V R6-R7] | `REG-22`: permitir ventaja en el área si hay ocasión inmediata | P3 |
| Chequeos explícitos de arquero | PES [V R18-R19] | `REG-08`: separar manos de pies y sancionar 8 s | P0 |
| Línea de offside visual | PES [V R10] | `PRE-01`: overlay opcional en repetición y radar | P2 |
| Demos/cutscenes de falta | PES [V R5] | `ANI-05`/`PRE-04`: no hace falta una cinemática larga; un gesto breve alcanza | P3 |

---

## 5. Checklist accionable

### 5.0 Prioridades

| Prioridad | Definición | Criterio de "hecho" |
|---|---|---|
| **P0** | Regla incorrecta o ausente que **cambia el resultado** del partido o lo rompe (gol, salida, mano, arquero, offside). | Test que reproduce el caso real falla antes y pasa después; sin regresiones en `cargo test --workspace`. |
| **P1** | Regla implementada a medias o sanción que falta y **aparece seguido** en un partido. | Test de caso borde + revisión de la IA/presentación asociada. |
| **P2** | Detalle de IA, animación o presentación que **sube el realismo percibido** sin cambiar resultados. | Test determinista o snapshot de presentación. |
| **P3** | Pulido, rarezas, opción de configuración o contenido extra. | Documentado como opción; test si es lógica pura. |

### 5.1 Reglas (24 detalles)

| ID | Detalle observado | Comportamiento real (Ley) | Qué implementar | Pri | Cómo verificarlo con test |
|---|---|---|---|---|---|
| REG-01 | `check_ball_rules` compara el **centro** del balón: `pos.x < 0.0` / `pos.x > PITCH_LENGTH` / `pos.y < 0.0` (engine.rs:7859 y 7945) [V]. | Todo el balón debe cruzar toda la línea (Ley 9) [V]. | Usar `BALL_RADIUS` (0.11 m) en la salida: fuera si `pos.x + r < 0`, `pos.x - r > L`, `pos.y + r < 0`, `pos.y - r > W`. | P0 | Balón con centro a 0.05 m dentro de la línea → sigue en juego; centro 0.12 m pasado → fuera. Igual para banda y línea de fondo. |
| REG-02 | El gol se decide al cruzar el centro, con `height <= GOAL_HEIGHT` (engine.rs:7871) [V]. | Todo el balón debe pasar bajo el travesaño y entre los postes (Ley 10) [V]. | Condición con radio: `height + r <= 2.44` y `y - r > poste_izq` y `y + r < poste_der`. | P0 | Balón a 2.40 m de altura con r=0.11 → no es gol; a 2.30 → gol; centro sobre el poste con radio que toca el poste → rebote, no gol. |
| REG-03 | Palo y travesaño son una heurística de 0.25 m cuando el centro ya cruzó la línea (engine.rs:7874-7893) [V]. | El balón rebota en el marco, y puede entrar después de tocarlo (Ley 10) [V]. | Colisión real balón-marco con radio antes del cruce: postes como segmentos verticales y travesaño horizontal; reflejar velocidad con la normal del impacto. | P0 | Tiro al poste → rebote hacia adentro del campo y sigue en juego; tiro al travesaño → rebote; tiro que entra rozando el poste → gol. |
| REG-04 | La mano se evalúa por altura y extensión, sin zona axila/hombro (rules.rs) [V]. | Brazo por debajo de la axila cuenta; el hombro no; por encima del hombro es antinatural (Ley 12.1) [V]. | Altura de contacto relativa a la axila (≈1.4 m escalado por altura del jugador), zona hombro exenta y brazo sobre el hombro = infracción. | P0 | En `rules.rs`: balón a altura de hombro con brazo natural → `Incidental`; mismo balón con brazo por encima del hombro → `Deliberate`; contacto en zona axila → evaluado como mano. |
| REG-05 | No hay exención por desvío del propio cuerpo ni volumen "antinaturalmente más grande" (rules.rs) [I]. | No es falta si viene del propio cuerpo/cabeza/pie o a corta distancia sin tiempo de reacción; sí si el brazo agranda el cuerpo de forma antinatural (Ley 12.1) [V]. | Añadir trayectoria previa (último toque propio), distancia y tiempo de reacción, y un volumen corporal con el brazo abierto. | P0 | Desvío del muslo al brazo pegado → `None`; brazo abierto de espaldas al balón → `Deliberate`; balón a quemarropa → `Incidental`. |
| REG-06 | La anulación de gol con mano depende de `last_infraction` y de una ventana temporal (`GOAL_CANCEL_SECONDS`) (engine.rs:8047) [V]. | Un gol inmediato con mano/brazo del atacante se anula siempre, aunque sea accidental (Ley 10/12) [V]. | Marcar la secuencia de mano de forma determinista (goleador o compañero) y anular el gol; castigar con tiro libre o penal según zona. | P0 | Gol con mano accidental del goleador → `GoalDisallowed{Handball}`; gol de otro tras mano de un compañero → anulado; mano del defensor antes del gol → gol válido. |
| REG-07 | `commit_handball` existe (engine.rs:4997) pero no hay evidencia de una rama específica "mano que niega gol → roja" [I]. | Mano deliberada en el área propia = penal; si niega gol/ocasión manifiesta = roja; arquero exento dentro de su área (Ley 12) [V]. | Unificar: mano en área → penal; DOGSO por mano → roja siempre (sin excepción de intento genuino, que es sólo para faltas); arquero exento dentro del área. | P0 | Mano en la línea del arco → penal + roja; mano del arquero en su área → penal sin roja; mano no deliberada → sin tarjeta. |
| REG-08 | A los 6 s (humano) o 1.4 s (IA) se fuerza el saque del arquero (`update_keeper_hold`) [V]. | Ley 12.2: máximo 8 s con las manos; si se excede, córner para el rival (desde 2025). Antes: 6 s → indirecto (1997-2025) [V]. | Contar sólo posesión con manos; aviso/cuenta regresiva [I]; a los 8 s córner del rival; opción de configuración 6 s/indirecto para modo clásico; no forzar al humano salvo por la regla. | P0 | `keeper_hold = 8.01` → córner rival; 7.9 → sigue; el arquero suelta antes → sin sanción; con los pies no cuenta. |
| REG-09 | La matriz de gol en propia existe sólo para lateral y tiro libre indirecto (engine.rs:7984-8044) [V]. | Desde saque inicial, tiro libre directo/indirecto, lateral, saque de arco, córner y balón a tierra, un gol en propia da córner al rival (Ley 8-17) [V]. | Función única `own_goal_from_restart(kind)` usada por `score_goal`; cubrir los 6-7 reinicios. | P0 | Test parametrizado por reinicio: balón entra en propia → córner, nunca gol. |
| REG-10 | No hay evidencia de abandono por cantidad de jugadores (búsqueda de `abandon` sin resultados) [V]. | Con menos de 7 jugadores no se puede seguir; 5 rojas en un equipo = partido abandonado; durante la tanda no se abandona por debajo de 7 (Leyes 3 y 10) [V]. | Estado `Abandoned` al bajar de 7 en cancha, con presentación y registro; no abandonar durante la tanda. | P2 | Con 4 expulsados (7 en cancha) sigue; con 5 → abandonado; en tanda con 6 → sigue. |
| REG-11 | `card_for` no distingue SPA de una falta común (engine.rs:6511) [V]. | Detener un ataque prometedor con falta = amarilla (Ley 12.3) [V]. | Agregar contexto `spa` (rival encarando con espacio, falta fuera de su área, sin tarjeta más grave). | P1 | Falta en contraataque con 3 rivales delante y balón en campo propio → amarilla; falta intrascendente en mediocampo → ninguna. |
| REG-12 | La roja por barrida por detrás es probabilística (25%) y no hay categorías (engine.rs:6526-6533) [V]. | Fuerza excesiva = roja (juego brusco grave); agresión sin disputa del balón = roja (conducta violenta) (Ley 12.3) [V]. | Flags deterministas: `excessive_force` (sin intención de balón, pie alto, plancha) → roja; `off_ball_aggression` → roja; barrida temeraria con balón → amarilla. | P1 | Entrada sin posibilidad de jugar el balón → roja; agresión sin balón → roja; barrida al balón → amarilla o nada. |
| REG-13 | Hay barrera y tiro libre, pero no verifiqué el repliegue exacto a 9.15 m ni la regla de 1 m al atacante (engine.rs / README) [I]. | Rivales a 9.15 m salvo en su línea de gol entre postes; atacantes a 1 m de la barrera de 3+; tiro libre rápido permitido; si el rival no se repliega, se puede repetir o amonestar (Ley 13) [V]. | Enforzar 9.15 m, 1 m de barrera, opción "tiro rápido" y retoma si hay invasión sin tiro rápido. | P1 | Falta cerca del área: todos los rivales fuera de 9.15 m o retoma; atacante a 0.5 m de la barrera → indirecto; tiro rápido con rival dentro de 9.15 → sigue la jugada. |
| REG-14 | El saque de arco existe con IA que presiona fuera del área (`rival_goal_kick_presses_high_and_stays_out_of_the_box`) [V]. | En juego cuando se patea y se mueve con claridad; rivales fuera del área hasta entonces; desde 2026, aviso de 5 s y córner si demora (Ley 16) [V]. | Verificar en juego inmediato, timeout de 5 s opcional y córner si el rival invade repetidamente. | P1 | Saque de arco que se patea y mueve → en juego sin salir del área; rival dentro del área al patear → retoma; 5 s tras aviso → córner. |
| REG-15 | El lateral está implementado con ejecutor y tests de manos/no gol directo [V]. | 2 m al rival, pies en la línea o fuera, dos manos desde atrás y arriba; mal saque → lateral del rival; sin gol directo; sin offside (Ley 15) [V]. | Sumar foul throw (pie levantado, mal lugar), distancia de 2 m y amarilla por obstaculizar; verificar que no cuente como cesión ni offside. | P1 | Saque con pie dentro del campo → lateral para el rival; rival a 1 m → amarilla/indirecto si se detiene; balón entra al arco rival directo → saque de arco. |
| REG-16 | El córner está implementado con roles, plan y cruzamiento (`ai_corner_is_a_real_cross`, `corner_plan` tests) [V]. | Rivales a 9.15 m; gol directo permitido; sin offside; propia → córner; invasión/retraso pueden amonestar (Ley 17) [V]. | Enforzar 9.15 m y retoma por invasión; permitir gol olímpico; matriz de propia. | P1 | Rival a 5 m del arco de esquina al patear → retoma; tiro que entra directo → gol (olímpico); tiro a propia → córner. |
| REG-17 | El saque inicial respeta círculo y mitades (`kickoff_respects_the_centre_circle_and_halves`) y es un **golpeo obligatorio**, no una conducción: el ejecutor pasa la pelota (`take_kickoff`, `the_kickoff_is_a_pass_not_a_dribble`); con humano en cancha es pelota parada con mira y 3 s de ventana (`a_human_kickoff_waits_for_the_aim_and_passes_where_the_stick_points`) [V]. | Balón en el punto central, todos en su mitad salvo el pateador, rivales a 9.15 m; en juego al patear y moverse; gol directo sí; propia → córner (Ley 8) [V]. | Completar la regla de propia puerta y la elección de saque/arco ganador del sorteo (2019) [V]. | P2 | Gol en propia desde saque inicial → córner; jugador rival dentro del círculo → retoma; gol directo desde el saque → válido. |
| REG-18 | `drop_ball` existe y mantiene rivales lejos (`a_dropped_ball_restarts_with_the_last_team_and_keeps_rivals_away`) [V]. | Se entrega a un jugador designado (arquero si estaba en el área); resto a 4 m; en juego al tocar el suelo; no vale gol hasta 2 toques (Ley 8) [V]. | Verificar 4 m, jugador designado y la regla de 2 toques para gol; propia → córner/arco. | P2 | Rival a 3.9 m → se retoma; gol del primer toque → anulado; tras 2 toques → gol válido. |
| REG-19 | Las retomas de penal están implementadas con tests (Ley 14) [V]. | Penal debe completarse aunque expire el tiempo; tap penalty permitido si se patea hacia adelante; reglas de doble toque [V]. | Tap penalty, extensión de tiempo y matriz completa de invasiones (defensor/atacante, gol/atajada/afuera). | P2 | Penal pateado al sonar el final → se juega igual; tap a compañero → válido; invasión del atacante con gol → retoma. |
| REG-20 | El descuento suma eventos y se anuncia [V], pero no incluye festejo, revisión, retención del arquero ni completar penal [I]. | El árbitro repone todo el tiempo perdido (Ley 7) [I]. | Sumar festejo, cuenta del arquero, revisión (si existe VAR) y completar penal; mostrar el cartel recién al final de cada mitad. | P2 | Un gol con festejo largo suma más que uno rápido; un penal al 90+3 se completa; el cartel no cambia a mitad de jugada. |
| REG-21 | No hay simulación/teatro: la búsqueda de `simulation`/`diving` sólo devuelve el campo `diving` de la mano [V]. | Intentar engañar al árbitro simulando falta → amarilla (Ley 12.3) [V]. | Detectar caída sin contacto o exagerada cuando no se cobró falta, con cooldown; amarilla y no tiro libre. | P2 | Caída sin contacto en el área → amarilla al actor y sin penal; contacto real → falta normal. |
| REG-22 | Desde una falta en el área nunca se aplica ventaja (`advantage_applies` devuelve false si `in_box`) [V]. | La Ley no prohíbe la ventaja en el área; el árbitro puede dejarla si hay ocasión inmediata (Ley 5/12) [I]. | Permitir ventaja en el área sólo si el agredido sigue con balón y tiro claro; si no, penal. | P3 | Falta en el área con balón en poder del atacante frente al arco → ventaja; falta sin continuación → penal. |
| REG-23 | Hay sustituciones (forzadas por lesión) [V README], pero no verifiqué el tope de 5 en 3 ventanas ni la conmoción [I]. | Hasta 5 cambios en 3 ventanas (+1 en alargue), conmoción aparte (Ley 3) [V Wikipedia, *Substitute*]. | Contar ventanas y cambios, y permitir cambio por conmoción sin consumir ventana. | P3 | 6 cambios → rechazado; 5 en 4 ventanas → rechazado; conmoción → habilitado. |
| REG-24 | No hay VAR ni goal-line technology (búsqueda de `VAR`/`goal_line_technology` sin resultados) [V]. | VAR opcional: gol/no gol, penal, roja directa, identidad errónea (Ley 5/6) [I]. | No es necesario para jugar; si se agrega, que sea un "modo VAR" de presentación con revisión limitada. | P3 | Ajuste desactivado por defecto; con VAR, un gol dudoso se revisa y decide una sola vez. |

### 5.2 IA (10 detalles)

| ID | Detalle observado | Comportamiento real (Ley) | Qué implementar | Pri | Cómo verificarlo con test |
|---|---|---|---|---|---|
| IA-01 | El offside sólo se resuelve cuando alguien toca el balón (`resolve_offside_touch`) [V]. | Interferir con un rival (obstruir visión, desafiar, intentar jugar) también es infracción (Ley 11) [V]. | Mientras haya `offside_pending`, si el jugador adelantado obstruye la línea de visión del arquero/defensor o va al balón, cobrar offside sin esperar el toque. | P0 | Jugador en offside se cruza frente al arquero sin tocar el balón → offside; mismo jugador quieto lejos de la jugada → no. |
| IA-02 | La línea se calcula con la posición puntual de los jugadores (`opponent_offside_line`, `is_offside_position`) [V]. | Manos y brazos no cuentan; sí cualquier parte de cabeza, cuerpo o pies (Ley 11) [V]. | Usar una cápsula corporal sin brazos para el cálculo y comparar con el balón (línea = máx(segundo rival, balón)). | P1 | Defensor con brazo extendido más adelantado que su torso no habilita; balón más adelantado que el segundo defensor define la línea. |
| IA-03 | La atajada del arquero no resetea la fase (`a_goalkeeper_parry_does_not_reset_offside`) [V]; el rebote en palo no está cubierto [I]. | Obtener ventaja de un rebote en palo/travesaño/rival cuenta como offside; atajada deliberada no habilita, juego deliberado sí (Ley 11) [V]. | Clasificar último toque: `deliberate_play`, `deliberate_save`, `rebound`. | P2 | Rebote en el travesaño a un jugador que estaba adelantado → offside; defensor que juega el balón con control → onside. |
| IA-04 | El DOGSO se evalúa recién después de que hay falta (`dogso_victim`) [V]. | El defensor puede decidir faltar o no; una falta táctica que niega gol es roja (Ley 12) [V]. | Decisión del defensor: si está vencido y el atacante tiene DOGSO, probar falta táctica con probabilidad según atributos y contexto (zona, cobertura, tarjetas). | P3 | Escena 1 vs 1 con defensor vencido → sube el intento de falta; con cobertura → no. |
| IA-05 | El arquero IA distribuye a los 1.4 s, sin considerar tiempo restante ni presión (engine.rs:5015) [V]. | La retención de 8 s es un límite, no una obligación de sacar rápido (Ley 12.2) [V]. | Decidir saque según presión rival, marcador y tiempo, respetando el límite; conservar pelota si el rival está lejos. | P2 | Con rival lejos, el arquero retiene más que con presión alta; nunca supera 8 s. |
| IA-06 | Los set pieces tienen temporizadores (`SET_PIECE_SECONDS_*`) y el humano apunta [V]. | El pateador puede ejecutar rápido si no pide distancia o tiro; la IA debería aprovechar (Ley 13/15) [V]. | Detección de tiro rápido cuando el rival no se repliega, con decisión de la IA de aprovechar o pedir distancia. | P2 | Rival dentro de 9.15 m y tiro rápido disponible → la IA decide entre rápido y rearmado; nunca saca rápido si pidió barrera. |
| IA-07 | La ventaja existe y se revierte si el agredido pierde el balón [V]. | Los compañeros deben seguir la jugada durante la ventaja; la tarjeta se muestra en la detención (Ley 5/12) [V]. | Hacer que el equipo agredido mantenga agresividad ofensiva durante la ventaja; el árbitro muestra la tarjeta diferida al detenerse. | P2 | En ventaja, el equipo del agredido no vuelve a replegarse; la tarjeta aparece en la próxima detención. |
| IA-08 | No hay gestión de tiempo por parte de la IA que retiene [I]. | Equipo que gana puede perder tiempo (legal con límites), y el árbitro puede amonestar por pérdida de tiempo excesiva (Ley 12/7) [I]. | Ajustar el tiempo de saques y retención según marcador y minuto; con amarilla eventual si excede. | P3 | Ganando por 1 al 88', el arquero retiene más que yendo perdiendo; nunca supera el límite legal. |
| IA-09 | Hay barrera y posicionamiento de set pieces [V], pero no verifiqué el reparto exacto de 9.15 m [I]. | Defensores a 9.15 m salvo en la línea de gol; 1 m de separación de la barrera para atacantes (Ley 13) [V]. | Que la IA forme la barrera correcta y que los atacantes respeten 1 m. | P2 | En tiro libre frontal, la barrera queda a 9.15 m del balón; un atacante no se pega a la barrera. |
| IA-10 | La tanda es interactiva [V README], pero no verifiqué el orden de pateadores ni la IA del arquero [I]. | Orden de pateadores y "reduce to equate" importan (Ley 10) [V]. | IA que ordena por atributos de remate/presión y que ajusta si un equipo tiene menos jugadores. | P3 | El mejor pateador va primero; con 10 jugadores, el rival reduce a 10. |

### 5.3 Animación (8 detalles)

| ID | Detalle observado | Comportamiento real (Ley) | Qué implementar | Pri | Cómo verificarlo con test |
|---|---|---|---|---|---|
| ANI-01 | El arquero con balón en manos tiene posesión y altura fija (`KEEPER_HOLD_HEIGHT`), pero no hay pose ni cuenta visible [V código; I]. | 8 s de retención máxima (Ley 12.2) [V]. | Pose de sostener con ambas manos + cuenta regresiva en el HUD + transición a saque. | P2 | En partido guionado, el arquero mantiene la pose y la cuenta baja; al llegar a 0, córner. |
| ANI-02 | La estirada se apoya en `dive_timer` (0.4-0.45 s) [V]; `docs/REFERENCIAS_VISUALES.md` (R7) marca que no hay aterrizaje ni recuperación [V doc, puede estar desactualizado]. | En un penal o remate, el arquero cae y debe levantarse (Ley 14) [I]. | Estados `dive → land → recover → set`, con tiempo según potencia. | P2 | Test de máquina de estados: nunca queda "en el aire" al terminar el gesto; vuelve a `set`. |
| ANI-03 | `docs/REFERENCIAS_VISUALES.md` marca que el remate arranca sin preparación visible [V doc]. | El gesto de remate real tiene armado, golpe y seguimiento (Ley 12/14) [I]. | Wind-up corto, contacto y follow-through con variación por potencia y tipo de remate. | P2 | Snapshot de poses por fase: `windup → strike → follow`; no se repite la misma pose en todo el gesto. |
| ANI-04 | No hay jueces de línea (búsqueda de `linesman`/`assistant_referee` sólo devuelve banderines de córner) [V]. | Los árbitros asistentes señalizan offside y salida (Ley 6) [I]. | Agregar dos jueces de línea opcionales con banderín y animación de señal (offside, lateral, córner). | P2 | Escena de offside: el banderín se levanta y el árbitro cobra; sin asistentes, el árbitro lo hace. |
| ANI-05 | `presentation.rs` dibuja tarjeta con `draw_card` [V]. | Segunda amarilla → roja: primero amarilla y después roja (Ley 12) [V]. | Secuencia de dos cartas con pausa; no mostrar sólo roja. | P2 | Test de presentación: segundo amarilla emite dos eventos (amarilla y roja) en orden. |
| ANI-06 | `docs/REFERENCIAS_VISUALES.md` observa dos estilos de festejo aplicados al sprite 2D [V doc]. | El festejo es válido, pero no "excesivo" (Ley 12) [V]. | Variantes de festejo con duración variable y regreso a la posición. | P3 | Con el mismo seed, el estilo elegido es estable; el festejo dura N segundos y suma N al descuento. |
| ANI-07 | Hay lesiones y sustitución forzada [V README], pero no verifiqué animación de camilla. | El árbitro detiene por lesión grave (Ley 5/7) [I]. | Animación breve de atención/camilla y sustitución. | P3 | Lesión grave → secuencia de salida y cambio sin romper el reinicio. |
| ANI-08 | La tanda es interactiva [V README]. | El arquero puede intentar distraer sin salir de la línea (Ley 10/14) [V]. | Amagues del arquero sobre la línea (sin mover el pie de apoyo) antes del remate. | P3 | El arquero no se adelanta antes del golpe; la animación de amague no altera la regla de retoma. |

### 5.4 Presentación (10 detalles)

| ID | Detalle observado | Comportamiento real (Ley) | Qué implementar | Pri | Cómo verificarlo con test |
|---|---|---|---|---|---|
| PRE-01 | No se dibuja la línea de offside (búsqueda de `offside` en `rb-render` sin resultados) [V]. | La posición se juzga con la línea del segundo último rival (Ley 11) [V]. | Overlay opcional en repetición/radar: línea del offside + marca del jugador. | P2 | Snapshot: en una repetición de offside aparece la línea; en juego normal no. |
| PRE-02 | Se dibujan tarjetas sueltas (`draw_card`) [V]; el HUD de tarjetas acumuladas no está evidenciado [I]. | Tarjetas por jugador y segunda amarilla → roja (Ley 12) [V]. | Acumular amarillas por jugador y mostrar placa combinada amarilla+roja en la expulsión. | P2 | Snapshot del HUD: 1 amarilla, 2 amarillas, amarilla+roja. |
| PRE-03 | El HUD muestra el descuento (`descuento anunciado` en `pitch.rs:1645`) [V]. | El cuarto árbitro anuncia el tiempo añadido al final de cada mitad (Ley 7) [I]. | Mostrar el cartel sólo en el último minuto de cada mitad, no durante toda la mitad. | P3 | Test de HUD: el cartel aparece en 45+0 y 90+0, no en el minuto 60. |
| PRE-04 | Hay cartel de gol y feed de eventos, y el resumen final [V README]; la secuencia de gol anulado no está evidenciada [I]. | Gol anulado por offside/mano se comunica al público (Ley 10) [I]. | Secuencia corta: cartel "gol anulado", motivo, banderín/gesto y repetición congelada. | P2 | Evento `GoalDisallowed` dispara 3 pasos en orden y vuelve al juego sin bloquear. |
| PRE-05 | No hay aviso de los 8 s del arquero [I]. | La sanción por retención existe (Ley 12.2) [V]. | Cuenta regresiva sobre el arquero cuando quedan 5 s (semáforo 5-4-3-2-1) y cartel de "córner" al excederse. | P2 | Test de HUD: a los 3 s restantes aparece el aviso; al excederse, "córner". |
| PRE-06 | No hay cartel del tipo de reanudación más allá del HUD/evento [I]. | Cada reinicio tiene nombre y procedimiento (Leyes 8, 13-17) [V]. | Banner corto: "Tiro libre indirecto", "Saque de arco", "Lateral", "Córner", "Penal", "Balón a tierra". | P3 | Cada evento de reinicio emite su etiqueta correcta (test de mapeo). |
| PRE-07 | Hay estadísticas de offsides, córners, laterales y tarjetas en `Stats` [V código], pero no verifiqué que se muestren todas en el resumen [I]. | Las estadísticas no son reglamento, pero comunican reglas (Ley 10/12) [I]. | Mostrar faltas, offsides, córners, laterales, amarillas, rojas y retención del arquero en el resumen. | P2 | Snapshot del resumen con todas las columnas; si un valor es 0 igual se muestra. |
| PRE-08 | Hay subtítulos/comentario en `docs/media` [V] pero no verifiqué mensajes de eventos de regla [I]. | La presentación de TV explica las decisiones (Ley 5) [I]. | Comentario corto para offside, mano, tarjeta, penal y 8 s. | P3 | Cada evento de regla tiene una frase asociada y no se repite en el mismo segundo. |
| PRE-09 | Hay repetición del gol [V README]. | Las decisiones dudosas se revisan (VAR opcional) (Ley 5/6) [I]. | Repetición congelada con marca de balón/línea/jugador para offside y mano. | P2 | Snapshot: la repetición de offside muestra la línea; la de mano muestra el punto de contacto. |
| PRE-10 | El árbitro dibuja tarjeta [V `presentation.rs`] y existe en cancha [V `pitch.rs`]. | El árbitro señala directo/indirecto, ventaja y tarjetas (Leyes 5, 12, 13) [V/I]. | Gestos: brazo alto = indirecto, brazo horizontal = directo, gesto de ventaja y de tarjeta. | P2 | Test de presentación: cada tipo de tiro libre mapea a su gesto; la ventaja tiene gesto propio. |

### 5.5 Los 10 P0

| # | ID | Regla | Por qué es P0 | Test mínimo |
|---|---|---|---|---|
| 1 | REG-01 | Balón fuera: cruce completo | Hoy se usa el centro; decisiones de lateral/córner/saque de arco equivocadas por 0.11 m | Centro 0.05 dentro → en juego; 0.12 fuera |
| 2 | REG-02 | Gol: cruce completo y altura | Un balón que no cruzó del todo puede contarse como gol | Altura 2.40 → no gol; 2.30 → gol |
| 3 | REG-03 | Palo/travesaño | La heurística de 0.25 m decide mal goles y rebotes | Tiro al poste rebota y no es gol |
| 4 | REG-04 | Mano: límite axila/hombro | Hoy cualquier zona alta del brazo puede evaluarse como mano | Brazo natural a altura de hombro → incidental |
| 5 | REG-05 | Mano: desvíos y "cuerpo más grande" | Faltan exenciones y sobra sanción en toques inevitables | Desvío del muslo al brazo pegado → no falta |
| 6 | REG-06 | Gol con mano siempre anulado | Un gol ilegal puede quedar en pie | Gol con mano accidental → anulado |
| 7 | REG-07 | Mano en área + DOGSO | Penales y rojas incorrectas en el momento más decisivo | Mano en la línea → penal + roja; arquero → penal sin roja |
| 8 | REG-08 | Arquero 8 s → córner | Hoy se resuelve forzando el saque, no aplicando la Ley 12.2 | 8.01 s → córner rival |
| 9 | REG-09 | Propia puerta desde reinicios | Un gol propio desde saque de arco/córner puede valer | Por cada reinicio → córner |
| 10 | IA-01 | Offside por interferir sin tocar | Falta una infracción frecuente en la Ley 11 | Jugador en offside tapa al arquero → offside |

---

## 6. Cobertura actual por ley (vista rápida)

| Ley | Cubierta en Rustball | Evidencia | Falta (checklist) |
|---|---|---|---|
| 1 | Sí (geometría) | `geometry.rs` [V] | Marcas opcionales, tolerancias (P3) |
| 2 | Parcial (radio sólo para rotación) | `ball.rs` [V] | Usar radio para límites (REG-01) |
| 3 | Sí (expulsiones, cambios) | `player.rs`, `engine.rs` [V] | Tope de cambios y abandono (REG-10, REG-23) |
| 4 | Sí (visual) | `rb-render` [V] | Equipamiento validado (P3) |
| 5 | Sí (ventaja, tarjetas) | `engine.rs` [V] | Gestos y secuencias (PRE-10) |
| 6 | Parcial (árbitro, sin jueces de línea) | búsqueda `linesman` sin resultados [V] | Asistentes (ANI-04, PRE-01) |
| 7 | Sí (reloj y descuento) | `engine.rs:1941-1968` [V] | Causas faltantes (REG-20) |
| 8 | Sí (saque inicial, balón a tierra) | tests [V] | Propia desde saque inicial (REG-17) |
| 9 | **No** (cruce por centro) | `engine.rs:7859` [V] | REG-01 |
| 10 | Parcial (gol por centro, tanda) | `engine.rs:7871`, tanda [V] | REG-02, REG-03, REG-06, REG-09, REG-19 |
| 11 | Sí (profunda) | tests de offside [V] | IA-01, IA-02, IA-03 |
| 12 | Parcial (mano, DOGSO, tarjetas) | `rules.rs`, `engine.rs` [V] | REG-04 a REG-08, REG-11, REG-12, REG-21 |
| 13 | Parcial (barrera, 9.15 m sin verificar) | tests de FK [V] | REG-13 |
| 14 | Sí (retomas) | tests de penal [V] | REG-19 |
| 15 | Sí | tests de lateral [V] | REG-15 |
| 16 | Sí | tests de saque de arco [V] | REG-14 |
| 17 | Sí | tests de córner [V] | REG-16 |

---

## 7. Anexos

### A. Glosario

| Término | Significado |
|---|---|
| IFAB | International Football Association Board: administra las Leyes. |
| DOGSO | *Denying an Obvious Goal-Scoring Opportunity*: negar una ocasión manifiesta de gol. |
| SPA | *Stopping a Promising Attack*: detener un ataque prometedor. |
| VAR | Video Assistant Referee. |
| GLT | Goal-Line Technology. |
| AR | Assistant Referee (juez de línea). |
| "Todo el balón, toda la línea" | Criterio de salida: el balón está fuera sólo si cruzó por completo la línea. |
| Reduce to equate | Igualar la cantidad de pateadores si un equipo tiene menos jugadores en la tanda. |

### B. Índice de tests existentes citados

Los nombres son los del código al momento de esta investigación y pueden cambiar.

`crates/rb-sim/src/rules.rs`: `natural_low_arm_is_not_an_offense`,
`extended_arm_moving_to_the_ball_is_deliberate`,
`more_extension_never_lowers_the_offense_probability`,
`ball_out_of_reach_or_too_high_never_touches_the_hand`,
`point_blank_fast_ball_is_presumed_involuntary`,
`sliding_hand_has_a_lower_top_reach`,
`clear_one_on_one_is_an_obvious_goal_chance`,
`a_covering_defender_takes_the_chance_away`,
`without_control_or_running_away_there_is_no_dogso`,
`a_bad_angle_is_less_obvious_than_straight_on`,
`far_away_is_not_an_obvious_chance`,
`high_foot_near_a_rival_is_dangerous_play`.

`crates/rb-sim/src/engine.rs` (offside): `offside_is_judged_at_the_moment_of_the_pass`,
`the_goalkeeper_counts_for_the_offside_line`,
`no_offside_directly_from_throw_in_goal_kick_or_corner`,
`a_goalkeeper_parry_does_not_reset_offside`,
`offside_does_not_cancel_a_goal_by_another_player`,
`a_pass_to_an_offside_teammate_is_called`,
`offside_trap_steps_up_and_catches_the_runner`,
`an_offside_player_heading_the_ball_is_called_offside`.

`crates/rb-sim/src/engine.rs` (disciplina y ventaja):
`a_second_yellow_sends_the_player_off`, `dogso_foul_is_a_red_card`,
`dissent_close_to_the_referee_is_a_yellow`, `advantage_keeps_play_for_the_fouled_team`,
`a_card_is_shown_at_the_next_stoppage_after_the_advantage`.

`crates/rb-sim/src/engine.rs` (reinicios):
`penalty_retake_rules_follow_law_14`,
`a_penalty_is_retaken_when_the_keeper_is_off_his_line`,
`an_attacker_invading_the_area_retakes_a_scored_penalty`,
`an_attacker_invasion_does_not_retake_a_missed_penalty`,
`a_keeper_off_his_line_retakes_a_missed_penalty`,
`a_retaken_penalty_is_taken_again_and_can_be_scored`,
`a_dropped_ball_restarts_with_the_last_team_and_keeps_rivals_away`,
`a_throw_in_leaves_the_hands_and_not_the_foot`,
`a_throw_in_is_not_a_backpass_nor_an_offside_kick`,
`a_direct_throw_in_goal_does_not_count`,
`kickoff_respects_the_centre_circle_and_halves`,
`ai_corner_is_a_real_cross`,
`an_ai_goal_kick_is_a_real_lofted_clearance`,
`rival_goal_kick_presses_high_and_stays_out_of_the_box`.

`crates/rb-sim/src/engine.rs` (arquero y tiempo):
`added_time_counts_each_half_and_is_announced`,
`a_full_match_announces_added_time`,
`goalkeeper_holds_briefly_then_releases_the_ball`,
`goalkeeper_hold_is_bounded_in_a_match`,
`a_keeper_plays_a_foot_backpass_with_his_feet`,
`an_aerial_foot_backpass_taken_by_hand_is_an_indirect_free_kick`.

### C. Próximos pasos sugeridos

1. Resolver los 10 P0 en una sola oleada de reglas (tests primero).
2. Recién después, P1 (SPA, tarjetas, 9.15 m, saques) y la presentación asociada.
3. Las comparaciones [NV] con otros juegos no deberían convertirse en requisitos
   sin antes verificar el comportamiento real.
4. Revisar la edición vigente 2026/27 en IFAB cuando haya acceso al PDF oficial.
