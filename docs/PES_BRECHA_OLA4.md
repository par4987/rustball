# PES 2017 → Rustball · Brechas de la ola 4

> **Documento histórico (18/12/2026).** Es el diagnóstico de brechas al momento
> de escribirse; varias ya se cerraron (selecciones, agentes libres, moral,
> entrenamiento individual, equipaciones, festejos, 4v4, HUD). Se conserva como
> registro de la investigación. El estado actual está en [STATUS.md](../STATUS.md).

> Investigación con método **leanrea** (evidencia primero) sobre la instalación
> local de **PES 2017 (PC)** en `E:\Projects\PES\PES 2017` (solo lectura) y
> comparación contra lo ya implementado en Rustball (`E:\Projects\PES\PES 2017\rustball`).
>
> **Objetivo:** encontrar mecánicas de PES 2017 que Rustball todavía no cubre,
> priorizarlas y dejar escrito cómo verificarlas, sin inventar y sin copiar
> assets, textos largos ni código de Konami.
>
> **Alcance de escritura:** sólo este documento en `docs/`. La instalación de PES
> no se modificó: todo el análisis es estático y de lectura.

## Leyenda de estado

| Marca | Significado |
|---|---|
| **[V] VERIFICADA** | Leído en bytes, texto de configuración o tabla real del juego, o confirmado en el código de Rustball. Se cita ruta y offset/línea. |
| **[I] INFERIDA** | Interpretación razonable a partir de lo verificado, sin confirmación del consumidor. |
| **[?] DESCONOCIDA** | Se buscó y no se pudo determinar. No significa que no exista. |

**Prioridades** (definidas para esta ola):

| Prioridad | Criterio |
|---|---|
| **P0** | Mayor impacto en el feel del partido **y** habilita otras brechas (cambio estructural de datos). |
| **P1** | Impacto directo alto y alcance acotado. |
| **P2** | Profundidad media: se nota, pero no bloquea. |
| **P3** | Pulido, opciones o contenido. |

**Convención de rutas:** `S` = `strings\spa_all.str.dec`, `E` = `strings\eng_all.str.dec`,
`R` = `real_db_dec\`, `D18` = `game\app\Data\dt18_win.cpk`. Los offsets `@N` son
bytes desde el inicio del `.str.dec`. Las rutas de Rustball son relativas a
`rustball\`.

---

## 0. Resumen ejecutivo

Se documentaron **22 brechas**: **2 P0**, **6 P1**, **12 P2** y **2 P3**.

Las dos P0 son de modelo de datos y habilitan media docena de las demás:

1. **BRE-07 · Habilidades de jugador (Player Skills).** PES tiene un catálogo de
   decenas de skills con efecto real (tiro, pase, regate, arquero, capitanía) que
   además son requisito de las fintas. Rustball no tiene ninguna.
2. **BRE-12 · Modelo de atributos.** PES nombra ~52 atributos (pie malo, forma,
   resistencia a lesiones, regularidad, mentalidad, trabajo en equipo,
   conciencia ofensiva/defensiva…). Rustball tiene 14 genéricos.

Las seis P1 son las que más se notarían jugando o gestionando:

3. **BRE-08 · Estilos COM por jugador** (arquetipos que cambian cómo se mueve y
   decide cada IA en cancha).
4. **BRE-11 · Condición, forma, motivación y fatiga persistentes** (hoy la
   condición sólo fija la stamina inicial y la forma sólo influye en el mercado).
5. **BRE-01 · Comandos humanos sin balón** (pedir pase, activar desmarque,
   orientar la corrida, elegir receptor).
6. **BRE-14 · Nivel de ataque/defensa de 5 niveles**, manual y automático.
7. **BRE-15 · Tres Tácticas Favoritas** con cambio en vivo y automatismos.
8. **BRE-19 · Espíritu de equipo (química)** que conecte plantel, táctica y
   rendimiento.

El resto (12 P2 y 2 P3) cubre arquero manual, rutinas de córner y tiro libre,
parámetros de árbitro, dificultad por permisos, moral por eventos, lesiones,
asistencias de control, estado del terreno y entrenamiento de habilidades.

**Relación con investigaciones previas:** varias filas ya tenían una propuesta
en otro documento (se indica en la columna de estado de Rustball). Lo nuevo de
esta ola son, entre otras, las filas de comandos sin balón, cursor y arquero
manual, estrategias de córner, rutinas de tiro libre, nivel de ataque/defensa,
Tácticas Favoritas, espíritu de equipo, roles/personalidad, cuerpo técnico,
asistencias de control, condición y opciones de partido.

**Top 10** (orden de la §6): BRE-07, BRE-12, BRE-08, BRE-11, BRE-01, BRE-14,
BRE-15, BRE-19, BRE-05, BRE-10.

---

## 1. Método y fuentes

### 1.1 Fuentes de PES (solo lectura)

| Fuente | Qué se usó |
|---|---|
| `S`, `E` | Textos de UI y ayuda: controles, habilidades, tácticas, gestión, opciones de partido. Se extrajeron por entrada de la tabla STR y se buscaron subcadenas exactas dentro del blob para calcular el offset absoluto. |
| `R\dt18_constant_{match,player,team}.bin.dec` | Módulos de constantes por nombre (`teamEmotion.o`, `motivation.o`, `playStyle.o`, `feint.o`, `gk.o`, …) y sus valores. |
| `R\dt18_selector_*.bin.dec` | Selectores de IA (arquero, contra, chance, presión…). |
| `D18` | Configuración de IA en texto plano (`cpuLevel.json`, `spaceRun.json`, `defence.json`, …) ya documentada en olas previas. |
| `PES2017.exe` (vía documentos previos) | Enumeraciones, nombres de funciones y parámetros del motor. |
| `flow_dt16`, `backup-*`, `edit-dec\data.dat` | Flujos de menú, saves y datos de edición (usados por los documentos previos que se citan). |

Los offsets de `S`/`E` se calcularon en esta sesión con un script de lectura
(Anexo §8). Cada cita `S@N` significa: el string UTF-8 exacto empieza en el byte
`N` del archivo.

### 1.2 Fuentes de Rustball

- Documentos leídos: `REGLAS_Y_REFERENCIAS.md`, `PES_INTELIGENCIA.md`,
  `PES_INTELIGENCIA_2.md`, `PES_HABILIDADES_IA.md`,
  `PES_FORMACIONES_TRANSICIONES.md`, `PES_GESTION_PLANTEL.md`,
  `ESTRATEGIAS.md`, más `../STATUS.md`/`../DESIGN.md`.
- Código: `crates/rb-sim` (motor, reglas, tácticas, IA sin balón, arquero,
  entrenamiento), `crates/rb-data` (modelo), `crates/rb-ui` (Game Plan,
  contratos, carrera, leyenda), `crates/rb-app` (controles, animación).

### 1.3 Límites

- Todo es análisis estático: no se ejecutó el juego de PES.
- La semántica fina de muchos módulos `dt18` es desconocida (los valores no
  tienen nombres de campo); se marca `[?]` cuando corresponde.
- Los documentos previos pueden estar desactualizados respecto del código. En
  cada fila se verificó el estado actual en el código cuando importa; si un
  documento previo decía "falta" y el código ya lo tiene, no se propone de nuevo.
- No se copiaron textos largos: se citan fragmentos cortos como identificadores
  técnicos (nombres de controles, módulos y etiquetas).

---

## 2. Lo que Rustball ya cubre (para no re-proponerlo)

Verificado en código en esta sesión:

- **Formación contextual**: `Formation.contexts` con inicio/con balón/sin balón
  y editor visual (`rb-data/src/formation.rs`, `rb-ui/src/formation_editor.rs`).
- **Instrucciones de equipo**: presión, línea, amplitud, ritmo, estilo,
  marcaje, trampa de offside, agresividad, apoyo al ataque y fluidez
  (`rb-sim/src/tactics.rs:172-194`), más órdenes por jugador y roles de balón
  parado (`TeamOrders`, `SetPieceRole`).
- **Dificultad**: 6 niveles con los nombres de PES y parámetros numéricos de
  reacción, precisión, agresividad, arquero, visión, anticipación
  (`rb-data/src/model.rs:845`, `rb-sim/src/ai.rs:32-131`).
- **Momentum**: estado por equipo que sube con el gol y decae
  (`rb-sim/src/engine.rs:790`, `:9264`, `:9364-9377`).
- **Arquero**: reparto con manos/pie y salida del arco
  (`rb-sim/src/input.rs:37`, `rb-sim/src/engine_actions.rs:692`), estirada
  automática (`rb-sim/src/engine_realism.rs`).
- **Reglas**: ventaja con temporizador, tarjetas, disidencia, DOGSO, SPA, mano
  con axila/desvío propio, fuerza excesiva (`rb-sim/src/rules.rs`,
  `rb-sim/src/engine.rs`).
- **Balón parado**: barrera, plan de córner con roles y selección automática,
  ventana de apuntado/potencia, tanda interactiva (`rb-sim/src/engine.rs:2840`,
  `:3424`; `rb-ui/src/setpiece.rs`).
- **Carrera**: contratos, cláusula de rescisión, presupuesto salarial, cesiones,
  ventanas de mercado, negociación, objetivos de dirigencia, contrato del DT
  (`rb-ui/src/career.rs`, `rb-ui/src/contracts.rs`, `rb-ui/src/transfers.rs`).
- **Entrenamiento jugable**: 6 drills (`rb-sim/src/training.rs:17-25`).
- **Clima y presentación**: clima con efecto visual/físico, cámara, HUD,
  repetición, tanda y entrenamiento.

Lo que sigue son las brechas que quedan abiertas.

---

## 3. Tabla A · Brechas de partido

| ID | Brecha | Evidencia en PES (estado) | Estado en Rustball hoy | Impacto esperado | Pri | Cómo verificarlo |
|---|---|---|---|---|---|---|
| **BRE-01** | Comandos humanos sin balón: pedir pase, activar movimiento, orientar el desmarque, elegir/cambiar receptor, controlar compañero (asistido/manual). | **[V]** `S@172349` «Controles sin balón»; `S@172994` «Pedir un pase»; `S@173076` «Activar movimiento»; `S@172485` «Orientar el desmarque»; `S@173008` «Seleccionar destinatario del balón»; `S@803711`/`S@803746` «Controles de compañero (Asistido/Manual)»; categoría `G8W` de controles (PES_INTELIGENCIA_2 C11). | **[V código]** La IA sin balón es automática: 8 `AttackIntent` en `crates/rb-sim/src/offball.rs:588-606`. La única orden al compañero es `second_press` (`engine_actions.rs:611`). `ControlAction` (`rb-app/src/controls.rs`) no tiene pedir pase ni desmarque. | El jugador deja de ser pasajero: dirige la corrida y elige receptor. Sube el techo de expresión en ataque y la sensación de control. | **P1** | Test de input+engine: `request_pass` hace arrancar al compañero elegido y devuelve el balón; `trigger_run` fuerza un `AttackIntent`; comparar `offball_report` con y sin comandos. |
| **BRE-02** | Modos de cursor y control de compañeros: cursor fijo/manual/semiautomático, cambio dirigido, cambio al arquero. | **[V]** `S@172947` y `S@174415` «Solo cuando el cursor está fijo en el portero»; `Op6T` describe «Cambio de Cursor Manual»; `cursor.o` = `8, 15, 0.5, 0.5` (`R\dt18_constant_match.bin.dec`); **[V]** PES_INTELIGENCIA_2 C12. | **[V código]** Hay cambio dirigido (`switch` + dirección, `engine_actions.rs:25`), `lock_human_player`/`unlock_human_player` y slots humanos (`engine.rs`). No hay modo de cursor configurable; el cambio al arquero no es una acción de control (sólo la API de slots puede fijar un jugador). | Menos frustración al defender y al manejar al PT; base para el modo «cursor fijo» tipo Ser leyenda. | **P2** | Test de selección: con cursor fijo el switch no cambia de jugador; con manual elige al más cercano a la dirección; `switch_to_keeper` entrega el PT. |
| **BRE-03** | Control manual del arquero en juego abierto: tirarse, blocar, parar con el pie, colocarse, y dar órdenes a compañeros con cursor fijo en el PT. | **[V]** `S@171857`/`S@171890` «Controles del PT (sin/con el balón)»; `S@171813` «Parar con el pie»; `S@171830` «Tirarse»; `S@173281` «Blocar»; `S@173304` «Ordenar presionar»; `S@173322` «Pedir salir al portero»; `S@173759` «Colocación del PT». | **[V código]** `KeeperAction` tiene sólo `Punt`, `ThrowShort`, `ThrowThrough`, `Roll` y `Rush` (`rb-sim/src/input.rs:37-55`; ejecución en `engine_actions.rs:692-757`). La estirada es automática (`dive_timer`). No hay input de atajada manual. | El arquero humano tendría skill expression; hoy sólo reparte. | **P2** | Test: con PT controlado, un input `Dive` lo mueve hacia el balón y puede atajar; `Block` se queda; `SaveFoot` sólo funciona con balones bajos. |
| **BRE-04** | Árbitro con parámetros y estados: tres tasas de ventaja, demoras de tarjeta, umbrales de roja, árbitros asistentes. | **[V]** PES_INTELIGENCIA_2 R6-R9: `advantageousRateClassical/Normal/Offensive`, `redMultiplier`, `redOffset`, `yellow_delay`, `red_delay`, `yellow_loss`, `red_loss`, placas `y1r1`; **[V]** R1 enums `FoulKind`, `FoulJudgeKind`, `AdvantageKind`; **[I]** jueces de línea por los eventos de offside de R10-R11. | **[V código]** Ya hay ventaja con temporizador de 3 s (`ADVANTAGE_SECONDS`, `engine.rs:534`), tarjetas, disidencia, DOGSO y SPA (`rules.rs`, `engine.rs`). No hay tasas/parámetros configurables ni asistentes. | Más variedad de árbitros y decisiones; menos sensación de árbitro único. | **P2** | Test de ventaja: tasa alta deja jugar, tasa baja vuelve a la falta; test de tarjeta diferida: se muestra al detenerse la jugada. |
| **BRE-05** | Estrategias de córner en vivo: 4 de ataque (carrera al espacio, área pequeña, tren, segundo palo) y 3 de defensa (mixta, hombre a hombre, zonal). | **[V]** `S@174879` «Estrategias de córner»; `S@162992` «Carrera al espacio»; `S@163015` «Área pequeña»; `S@163043` «Segundo palo»; `S@163217` «Mixta»; `S@163227` «Hombre a hombre»; `S@163247` «Zonal»; `Tip1C` declara 4 para atacar y 3 para defender. | **[V código]** Hay roles por jugador (`SetPieceRole`) y plan automático (`corner_plan`, `engine.rs:2840`), pero no hay elección de estrategia antes del córner ni esquema defensivo: los defensores se asignan por marcador. | El córner deja de ser siempre lo mismo: rutinas reconocibles y contra-rutinas defensivas. | **P2** | Test: cada estrategia produce reparto distinto de jugadores/zonas (`corner_plan` snapshot); la defensa zonal no asigna marcador individual. |
| **BRE-06** | Rutinas de tiro libre y barrera: lanzador falso y secundario, pase en corto, salir/saltar de la barrera, colocación del PT. | **[V]** `S@173688` «Lanzador falso»; `S@173703` «Pase en corto de tiro libre»; `S@173731` «Barrera»; `S@173739` «Salir de la barrera»; `S@173759` «Colocación del PT»; `S@95119` «Lanzador secundario». | **[V código]** Hay barrera automática (`setup_wall`, `engine.rs:3424`), tiro libre con apuntado/potencia (`rb-ui/src/setpiece.rs`) y ejecutante por rol simple (`SetPieceRole::Taker`). No hay lanzador falso/secundario, pase corto, salto/salida de barrera ni colocación manual del PT. | Más riqueza y sorpresa en balón parado, y contrajuego defensivo real. | **P2** | Test: `fake_kicker` retiene al segundo; `short_fk` habilita el pase; `wall_jump` mueve la barrera y el balón pasa por debajo. |
| **BRE-07** | Habilidades de jugador (Player Skills) como datos con efecto real: tiro (knuckle, acrobático, primer toque), pase (ponderado, pin-point, un toque, exterior), regate (marsellesa, sombrero, bicicleta), arquero (saque largo, despeje acrobático), capitanía; y requisitos para fintas. | **[V]** `E` entrada `E15W` lista ~41 nombres (`Goal Poacher` … `Captaincy`) y `E18T` más skills; `S@34958` «Habilidades de jugador»; `S@34998` «Estilos de juego COM (con el balón)»; `S@157029` «* Habilidad requerida: Bicicleta»; `S@471645` «Puedes aprender hasta 10 habilidades»; **[V]** catálogo en PES_HABILIDADES_IA A4. | **[V código]** `rb_data::Player` no tiene skills (`rb-data/src/model.rs:283-301`); las fintas son animación (`FeintKind`, `rb-app/src/player_layers.rs:327`) y el motor sólo tiene 3 filigranas (`SkillMove`, `engine_actions.rs:58`). | Es la mayor fuente de individualidad de PES: diferencia a un delantero de otro y ata las fintas a la calidad del jugador. | **P0** | Agregar `skills` al modelo con JSON; tests: (1) `KnuckleShot` produce remate sin rotación; (2) `MarseilleTurn` sólo con la skill; (3) `OneTouchPass` sube la precisión al primer toque; (4) partido IA vs IA con/sin skills cambia el reporte de stats. |
| **BRE-08** | Estilos COM por jugador: cazagoles, hombre de área, señuelo, creador clásico, trickster, lateral ofensivo, destructor, portero ofensivo/defensivo… | **[V]** `S@34998` «Estilos de juego COM (con el balón)»; `E15W` lista arquetipos (`Classic No. 10`, `Trickster`, `Goal Poacher`, `Fox in the Box`, `Anchor Man`, `Extra Frontman`, `Track Back`…); descripciones en `E18T`: `E@35246` «A predatory striker who plays off the shoulders of the last defender.», `E@35490` «A striker who lurks in the opposition 18 yard box…», `E@35736` «A deep sitting defensive midfielder protecting the backline.»; `Tip1C`: «Algunos jugadores poseen habilidades únicas que solo se activan cuando los controla la COM»; **[V existencia]** `playStyle.o` (1.872 B) en `R\dt18_constant_player.bin.dec` (PES_HABILIDADES_IA A5/S23); **[?]** el mapa estilo→parámetro. | **[V código]** IA por posición (`AiRole`, `rb-sim/src/ai.rs:7-26`) y rasgos genéricos derivados de atributos (`OffBallTrait`, `offball.rs:99-134`). No hay estilo por jugador ni skills COM-only. | Los equipos COM dejan de ser clones: cada once tiene motivos y movimientos propios. | **P1** | Enum `ComStyle` en `Player`; test de posicionamiento: `GoalPoacher` pisa más el área que `AnchorMan`; reporte `offball_report` por estilo. |
| **BRE-09** | Dificultad como permisos y latencia (no sólo multiplicadores) y «Nivel de partido» como eje aparte. | **[V]** PES_HABILIDADES_IA S16: `cpuLevel.json` tiene 6 columnas que activan/desactivan `dfMark`, `dfPress`, `dfSand`, `obSpaceRun`, `obCounterRun`, `obLineBreak`, `obDiagonalRun` y suman retardos `dfKickReactionAddWait [12, 8, 4, 3, 0, 0]`; `S@72675` «Elige el nivel de dificultad de partidos contra COM. Aumenta en orden desde Alevín hasta Leyenda»; `S@9180` «Nivel de partido». | **[V código]** `Difficulty` de 6 niveles (`model.rs:845`) con `DifficultyParams` numéricos (`ai.rs:32-131`): reacción, error de pase/remate, agresividad, arquero, error, apoyo, visión, anticipación. No hay toggles de comportamiento ni nivel de partido. | Los niveles se sentirían distintos cualitativamente (no sólo más rápidos o precisos) y la carrera tendría progresión de rival. | **P2** | Test por nivel: en Beginner no se activa doble marcaje ni ruptura de línea; medir latencia de decisión en frames; `Nivel de partido` escala la fuerza de los equipos COM. |
| **BRE-10** | Moral/motivación por eventos y persistente (no sólo momentum por gol). | **[V]** `teamEmotion.o` (`R\dt18_constant_match.bin.dec`) tiene 21 eventos de equipo (`GOAL`, `GOAL_OWN`, `SHOOT`, `FOUL`, `OFFSIDE_OFFENCE`, `CHANCE_DEFENCE`, `DEFENCE_CATCH`, `COUNTER`, `PRESS`…) y seis deltas enteros leídos en el módulo: −50, −40, −20, 20, 40, 50; `motivation.o` tiene 32 B con floats 0,95/1,05 **[I]** multiplicadores; **[V]** `S@75421` «Motivación», `S@75452` «Motivación: visitante» y `Envs1T` «Elige si los niveles de motivación afectarán al rendimiento». | **[V código]** `momentum: [f32; 2]` (`engine.rs:790`) sólo cambia con goles (`bump_momentum`, `engine.rs:9264`) y decae (`update_momentum`, `:9364`); afecta remate/pase ±0,12. No hay moral por evento ni motivación previa. | Reacciones más humanas: una atajada o un palo cambian el partido; base para el «momentum» de PES. | **P2** | Test por evento: `GOAL` suma al que convierte y resta al rival; decaimiento; efecto medible en presión/riesgo. Los valores exactos por evento quedan **[?]** hasta mapear `teamEmotion.o`. |
| **BRE-11** | Condición y forma con efecto en el partido, motivación previa y fatiga acumulada entre partidos (con recuperación por descanso/minutos). | **[V]** `S@289387` «Valorac. de forma física» A-E; `S@75206`/`S@75228` «Forma física (local/visitante)»; `S@75046` «Cansancio acumulado»; `S@296377` «Cansancio acumulado y recuperación»; PES_GESTION_PLANTEL RES-03..08 y LES-01/02. | **[V código]** `Player.condition: u8` y `form: i8` (`model.rs:298-300`) sólo se usan como stamina inicial (`rb-sim/src/player.rs:117`) y valor de mercado/contrato (`rb-ui/src/transfers.rs:775`). No existe `fatigue` persistente ni selectores previos al partido. | Rotación y gestión de plantilla con consecuencias reales; el estado de un jugador se nota en la cancha. | **P1** | Test: condición 50 vs 100 cambia velocidad de sprint y drenaje; forma +5 vs −5 cambia error de pase; carrera: tras 3 partidos sube la fatiga y un partido de descanso la baja. |
| **BRE-12** | Modelo de atributos PES (~52 nombres) frente a 14 genéricos: pie malo (uso/precisión), forma (máx 8), resistencia a lesiones (máx 3), regularidad, mentalidad, trabajo en equipo, conciencia ofensiva/defensiva, etc. | **[V]** `E5W`: `S@63634` «Juego en equipo», `S@63650` «Uso de pie malo», `S@63666` «Precisión pie malo», `S@63686` «Regularidad», `S@63807` «Act. ofensiva», `S@63821` «Act. defensiva», `S@63957` «Resist. a lesiones»; `E6T` «…forma… máximo 8»; PES_HABILIDADES_IA A1/A2. | **[V código]** `Attributes` tiene 14 campos (`rb-data/src/model.rs:162-177`). Hay `Foot` (Left/Right/Both) pero no uso/precisión de pie malo, regularidad, mentalidad, awareness ni resistencia a lesiones. | Perfiles de jugador más ricos y base para skills, condición, lesiones y estilo COM. | **P0** | Migración JSON con defaults; test de `overall` por posición; test de que un atributo nuevo cambia una decisión (p. ej. `weak_foot_accuracy` baja la precisión al usar el pie malo). |
| **BRE-13** | Lesiones más completas: resistencia a lesiones, cinco tipos, semanas de baja, lesión en entrenamiento, toggle por partido. | **[V]** PES_GESTION_PLANTEL LES-01..13: `S@65637` «Nivel de resistencia del jugador a las lesiones. El valor máximo es 3»; `S@496746` bloque de cinco tipos (contusión, esguince, rotura de ligamentos, tirón muscular, fractura ósea); `S@373485` semanas de recuperación; `S@373609` lesión en entrenamiento; `S@529803` toggle. | **[V código]** `InjuryKind` tiene 4 valores (`Knock/Muscle/Ligament/Fracture`, `rb-ui/src/contracts.rs:265-271`) y `matches_out` (`:286-289`); no hay resistencia, semanas, lesión de entrenamiento ni toggle. | Gestión de plantel más realista y conectada con condición y atributos. | **P2** | Test: resistencia alta baja la probabilidad; con el toggle apagado un partido no lesiona; `weeks_out` se muestra en el parte médico. |
| **BRE-14** | Nivel de ataque/defensa de 5 niveles, manual y automático, que cambia cuántos suben y la colocación. | **[V]** `S@174847` «Cambiar nivel de ataque/defensa»; `S@82368` «Nivel de ataque/defensa… Hay 5 niveles»; `auto_attack_level` en `formation_data` (PES_FORMACIONES_TRANSICIONES §2.2); `adjustXFromAttackAwareness3/4 = 2.5/5.0 m` **[V valores]**. | **[V código]** No existe `attack_level` en el motor (búsqueda sin resultados); `TeamInstructions` (`rb-sim/src/tactics.rs:172-194`) no tiene ese campo. | Control táctico en vivo muy visible (más/menos gente arriba) y alimenta el cambio automático del entrenador. | **P1** | Test: nivel 0 vs 4 cambia la distancia FW-DF y la cantidad de jugadores que suben a un córner; el modo auto cambia con marcador/tiempo como `CoachAttackLevelChange.xml`. |
| **BRE-15** | Tres Tácticas Favoritas por plantilla con cambio en vivo y automatismos (cambio de táctica, nivel de ataque, trampa de offside, cambio de jugadores). | **[V]** `S@83477` «Tácticas Favoritas %d»; `F15T` «…hasta tres Tácticas Favoritas… cambiar de táctica en función de la situación»; `F11W` «Cambio de Tácticas Favoritas auto.» y «Cambio de Nivel de ataque/defensa auto.»; `formation_data` con `auto_plan_change`, `auto_offside_trap`, `auto_member_change` (PES_FORMACIONES_TRANSICIONES §2.2). | **[V código]** `GamePlanBook` guarda **un** `SavedGamePlan` por equipo en `BTreeMap<TeamId, SavedGamePlan>` (`rb-ui/src/gameplan.rs:1429-1446`); no hay tres sets, ni cambio rápido en partido, ni automatismos. | Los equipos (y el jugador) tendrían identidad táctica y reacción al marcador, como en PES. | **P1** | Test UI: guardar 3 planes y alternarlos con un atajo en el partido cambia `engine.instructions`; test de auto-cambio al ir ganando 2-0 al minuto 80. |
| **BRE-16** | Niveles de asistencia y opciones de control: 5 niveles de pase, tiro básico/avanzado/manual, controles de habilidades auto/semi/manual, guías de dirección, frecuencia de entradas. | **[V]** `S@745984` «Elige uno de los 5 niveles de automatización de los pases»; `S@746968` «Controles normales. Cambia Nv. de ayuda en pases»; `S@747346` «Las guías de dirección se muestran…»; `S@747779`/`S@747976` controles de habilidades auto vs manual; `S@746718`/`S@746894` frecuencia de entradas; PES_INTELIGENCIA_2 C23. | **[V código]** El mapeo es fijo (`rb-app/src/controls.rs`); `GameSettings` sólo tiene idioma, dificultad, minutos, sonido, música, pantalla, resolución, cámara y autoguardado (`rb-data/src/model.rs:876-901`). No hay niveles de asistencia. | Accesibilidad y techo de habilidad: cada jugador ajusta cuánto ayuda la IA sin tocar la simulación. | **P2** | Test: con asistencia 0 el pase va a la dirección del input; con 4 busca al compañero; el perfil se guarda en `GameSettings` y se aplica al crear `MatchEngine`. |
| **BRE-17** | Estado del terreno y opciones de partido: altura/estado del césped, hora/día-noche, estación, clima, posesión al salir el balón, lesiones on/off. | **[V]** `S@75589` «Altura del césped»; `S@75608` «Estado del terreno de juego»; `S@75641` «Húmedo»; `S@74775` «Duración del partido»; `S@74878` «Número de sustituciones»; `S@75151` «S. pta./córner/banda»; entrada `Envs1W` con «Día/Noche/Estación/Verano/Invierno/Tiempo/Despejado/Lluvioso»; `Envs1T` «…qué equipo obtiene la posesión cuando el balón sale del terreno de juego». | **[V código]** Hay clima (`Weather`) y su efecto visual/físico (`rb-render/src/weather.rs`, `rb-core/src/weather.rs`); `GameSettings` no tiene césped/estado/hora ni regla de posesión al salir el balón. | Variedad de condiciones y reglas caseras; el estado del césped puede afectar el bote. | **P3** | Test: césped húmedo baja la fricción del balón; la opción de posesión cambia al equipo; el menú de amistoso expone los campos. |
| **BRE-18** | Entrenamiento de habilidades con tutoriales progresivos (23 tutoriales, 4 niveles), entrenamiento libre y entrenamiento de balón parado (penales, córneres de ambos lados). | **[V]** `S@182545` «Entrenamiento libre»; `S@182569` «Entrenamiento de habilidades»; `S@798815` «Hay 23 tutoriales… agrupados en 4 niveles: Básico, Intermedio, Avanzado y Experto»; `Helpbody1C` describe práctica de tiros libres, penales y córneres por la derecha e izquierda. | **[V código]** `TrainingDrill` tiene 6 variantes de mini-juego (`rb-sim/src/training.rs:17-25`): remate, tiro libre, pases, gambeta, velocidad, arquero. No hay tutoriales ni drills de córner/penal defensivo. | Onboarding y práctica dirigida; hoy el entrenamiento es un mini-juego suelto. | **P3** | Test de progresión: completar un tutorial lo marca como hecho y desbloquea el siguiente; exportar el resultado al perfil de carrera. |

---

## 4. Tabla B · Brechas de gestión y carrera

| ID | Brecha | Evidencia en PES (estado) | Estado en Rustball hoy | Impacto esperado | Pri | Cómo verificarlo |
|---|---|---|---|---|---|---|
| **BRE-19** | Espíritu de equipo (química, máx 99) que integra afinidad jugador-instrucciones, puesto, familiaridad, condición, capitán, roles y estilos, con efecto en el rendimiento. | **[V]** `S@231325` «Espíritu de equipo»; `S@652720` «El valor máximo del Espíritu de equipo es 99»; `Helpbody1C` lo conecta con afinidad a instrucciones, estilos de juego, adecuación a posiciones, familiaridad del DT, condición, capitán y roles; `Lcm15T`: «Si los jugadores están en buena forma física, el Espíritu de equipo aumentará». | **[V código]** No existe (búsqueda de `spirit/chemistr/affinit/familiar` sin resultados en `rb-sim` y `rb-ui`). | Da sentido a fichar jugadores que encajen y a mantener un bloque; conecta plantel, táctica y partido. | **P1** | Función pura `team_spirit(world, team, instructions) -> u8` con tests de monotonicidad (afinidad sube, condición mala baja, capitán suma) y efecto en error de pase/posicionamiento. |
| **BRE-20** | Roles de equipo y personalidad: tipos de personalidad, roles con nivel y efectos (forma, entrenamiento, ingresos, espíritu), capitanía. | **[V]** `S@251392` «Rol en el equipo»; `S@263164` «Cada jugador tiene su propia personalidad»; `S@297105` «Entrenamiento: Personalidad»; `Lcm15T`: los roles mejoran forma física, entrenamiento e ingresos y aumentan el Espíritu de equipo; capitán documentado en PES_GESTION_PLANTEL RES-09. | **[V código]** `Player` no tiene personalidad ni rol (`model.rs:283-301`); la capitanía no existe como campo. | Los jugadores dejan de ser sólo atributos: liderazgo, ego y jerarquías de vestuario. | **P2** | Enum `Personality` y `TeamRole`; test: un rol mejora el entrenamiento de sus compañeros; la personalidad limita qué rol puede asumir. |
| **BRE-21** | Cuerpo técnico con atributos: Liderazgo, Adaptabilidad, Organización (máx 1200), familiaridad con el club, instrucciones y Tácticas Favoritas propias; entrenadores asistentes. | **[V]** `S@141592` «Organización»; `S@237629` Organización; `S@237893` «Familiaridad»; `Onml1W` «Liderazgo/Adaptabilidad»; `Helpbody1C`: máximo 1200 de Organización y hasta 15 entrenadores en myClub. | **[V código]** La carrera sólo guarda `manager_years` y `manager_wage` (`rb-ui/src/career.rs:333-337`); existe `AiCoach` de partido (`rb-sim/src/coach.rs`) pero no atributos de DT ni familiaridad. | La carrera de técnico gana progresión y decisiones de conducción. | **P2** | Test: Organización alta sube Espíritu de equipo; Familiaridad crece con partidos y cae al cambiar de club. |
| **BRE-22** | Desarrollo del jugador y estructura de club: entrenamiento de habilidades (máx 10), maestría, entrenamiento de posiciones, equipo filial (32 juveniles de 16-20), ojeadores. | **[V]** `S@471645` «Puedes aprender hasta 10 habilidades»; `S@180335` «El equipo filial consta de 32 jugadores de entre 16 y 20 años»; `S@133700` «Ojeador»; `Helpbody1C` describe entrenamiento de posiciones y skills. | **[V código]** La carrera tiene mercado, cesiones, contratos y cláusulas; no hay filial, ojeadores ni aprendizaje de skills/posiciones (el desarrollo de Ser leyenda sube atributos, `rb-ui/src/legend.rs:1861-1879`). | Cierra el ciclo de gestión: detectar, desarrollar y promover talentos. | **P2** | Test de temporada: el filial genera juveniles, un ojeador los sugiere y un jugador entrenado aprende una skill; el plantel del primer equipo se beneficia. |

---

## 5. Detalle de las brechas P0/P1

### 5.1 BRE-07 · Habilidades de jugador (P0)

PES separa tres capas: **atributos numéricos**, **estilos de juego**
(modificadores de comportamiento) y **Player Skills** (habilidades booleanas con
efecto concreto). Rustball hoy sólo tiene la primera capa de datos (14
atributos) más un catálogo de animaciones de finta: no hay skills ni estilos.
Las skills no son cosméticas: la propia ayuda del juego las usa como requisito
de controles (`S@157029` «* Habilidad requerida: Bicicleta»), el desarrollo de
carrera permite aprender hasta 10 (`S@471645`) y las descripciones inglesas
explican su efecto (`E@37405` «Enables players to execute the Marseille Turn.»;
`E@37940` «…apply back-spin when playing lofted passes…»).

Evidencia del catálogo: `E15W` (lista de etiquetas del editor) y `E18T` (ayudas)
nombran decenas de skills; `Tip1C` documenta que algunas son exclusivas de la
COM («habilidades únicas que solo se activan cuando los controla la COM»). El
detalle exacto de cada efecto en el motor es **[?]**: lo verificado es el
catálogo, su presencia en el modelo de datos y su uso como requisito.

Propuesta mínima para Rustball:

1. `PlayerSkills` como bitflags con nombre en `rb-data` (serialización JSON por
   nombre, no por bit) y defaults vacíos para saves viejos.
2. Un puñado inicial de skills con efecto medible: `KnuckleShot` (remate sin
   rotación), `AcrobaticFinishing` (remate en poses difíciles),
   `FirstTimeShot` (remate al primer toque), `OneTouchPass`, `WeightedPass`,
   `PinpointCrossing`, `OutsideCurler`, `MarseilleTurn`, `Sombrero`,
   `Captaincy`, `GKLongThrow`, `AcrobaticClear`.
3. Puerta de fintas: `SkillMove` sólo disponible si el jugador tiene la skill.
4. La IA pondera skills al elegir acción (no sólo al ejecutar).

Criterio de aceptación: 4 tests nombrados en la tabla A + un reporte de partido
IA vs IA que muestre que las skills cambian el conteo de acciones (remates,
pases filtrados, fintas) sin romper la determinación por semilla.

### 5.2 BRE-12 · Modelo de atributos (P0)

Rustball tiene 14 atributos y un enum `Foot`; PES nombra ~52 campos. No hace
falta copiar los 52, pero sí los ejes que hoy no existen y que otras brechas
consumen:

- **Pie malo**: uso y precisión (máx 4) además de pie hábil.
- **Forma** (máx 8) como atributo de temporada, distinta de la forma del partido.
- **Resistencia a lesiones** (máx 3) para BRE-13.
- **Regularidad/consistencia** (varianza por partido).
- **Mentalidad/tenacidad** (sostener presión y cansancio).
- **Trabajo en equipo** (sincronía de coberturas; hoy `OffBallTrait::Teamwork`
  es una mezcla derivada de otros atributos, no un atributo editable).
- **Conciencia ofensiva/defensiva** (hoy se aproximan con visión/defensa).

Evidencia de las etiquetas y rangos: `E5W` offsets de §3 y PES_HABILIDADES_IA
A1/A2. La atribución exacta de cada etiqueta al campo empaquetado de `Player.bin`
sigue **[?]** (PES_HABILIDADES_IA §7), así que la propuesta es de *diseño*, no de
copia de layout.

Criterio de aceptación: migración con defaults, `overall` por posición sin
regresiones y un test por atributo que pruebe que cambia una decisión del motor.

### 5.3 BRE-08 · Estilos COM (P1)

`playStyle.o` es el módulo de jugador más grande de las constantes (1.872 B) y
la lista de etiquetas `E15W` muestra ~20 arquetipos de COM. La semántica
estilo→parámetro es **[?]**, pero la existencia y el tamaño están verificados
(PES_HABILIDADES_IA A5/S23).

Diseño sugerido: `ComStyle` por jugador (opcional; `None` = comportamiento por
posición actual) y un mapa estilo→modificadores de decisión en
`rb-sim/src/offball.rs`: altura base, preferencia de ruptura vs apoyo, riesgo de
remate, agresividad defensiva, tendencia a seguir al portador. Los estilos se
usan tanto para COM como para compañeros IA del humano.

Criterio de aceptación: tests comparativos por estilo sobre `offball_report`
(posición media, corridas, pases pedidos) y un partido IA vs IA por par de
estilos que muestre diferencias estables con la misma semilla.

### 5.4 BRE-11 · Condición, forma, motivación y fatiga (P1)

Hoy `condition` sólo escala la stamina inicial (`player.rs:117`) y `form` sólo
entra en la valuación de contrato (`transfers.rs:775`). PES, en cambio, trata la
forma como un estado A-E que afecta el partido (`S@289387`), permite elegir
condición y motivación antes de jugar (`S@75206`, `S@75421`) y acumula cansancio
entre partidos (`S@75046`, PES_GESTION_PLANTEL RES-03..08).

Propuesta:
1. `MatchPlayer::condition_effect()`: la condición modula velocidad, precisión y
   recuperación de stamina; no sólo el punto de partida.
2. `Player::form_effect()`: ±x % a los atributos efectivos según forma.
3. `fatigue: u8` persistente en carrera, que sube por minutos jugados y baja por
   descanso, con efecto en lesión y forma.
4. `motivation` previa (local/visitante) con toggle de efecto.

Criterio de aceptación: tests cuantitativos (condición 50 vs 100, forma ±5,
fatiga tras 3 partidos) y un reporte de temporada que muestre rotación.

### 5.5 BRE-01 · Comandos sin balón (P1)

La ayuda de PES documenta seis comandos que el humano puede dar cuando no tiene
el balón (`S@172349`, `S@172994`, `S@173076`, `S@172485`, `S@173008`,
`S@803711`). Rustball sólo tiene presión del segundo jugador.

Propuesta mínima:
- `PlayerInput { request_pass: bool, trigger_run: Vec2, switch_target: i32 }`.
- `request_pass` hace que el compañero mejor ubicado pida el balón y arranque;
  `trigger_run` fuerza por un instante un `AttackIntent` (ruptura, apoyo,
  desmarque) para el jugador señalado; `switch_target` cambia el receptor elegido.
- Controles: modificador + stick, mapeable igual que el resto.

Criterio de aceptación: test de input→engine y un `offball_report` comparativo
con/sin comandos (más corridas dirigidas, menos pases a nadie).

### 5.6 BRE-14 y BRE-15 · Táctica en vivo (P1)

Las dos brechas comparten la misma infraestructura de estado del equipo:

- **Nivel de ataque/defensa** (BRE-14): 5 niveles, anclas verificadas de 2,5 m
  (nivel 3) y 5,0 m (nivel 4), cambio manual con doble toque y automático por
  `CoachAttackLevelChange.xml` (PES_FORMACIONES_TRANSICIONES §5.2-5.3).
- **Tácticas Favoritas** (BRE-15): hasta 3 sets (principal ofensiva, defensiva,
  personalizada) con cambio en partido por stick, y automatismos
  (`auto_plan_change`, `auto_offside_trap`, `auto_member_change`).

Rustball ya tiene el editor de Game Plan completo y una formación contextual por
equipo; lo que falta es el *runtime*: un `TeamPlanSet` con 3 planes y un
`PlanState` que elija cuál está activo por marcador/minuto, más el nivel de
ataque como modificador global.

Criterio de aceptación: test de alternancia en partido, test de auto-cambio con
histéresis (no oscilar en cada gol) y comparación de métricas de línea con los
valores PES (ataque FW-DF 40 m vs defensa 25 m, ya documentados en
PES_FORMACIONES_TRANSICIONES H17).

### 5.7 BRE-19 · Espíritu de equipo (P1)

Es la pieza que convierte la gestión en decisiones: PES lo define como una
química de 0 a 99 que depende de afinidades jugador-instrucciones, posición,
estilos, familiaridad del DT, condición, capitán y roles, y que afecta el
rendimiento del equipo (`S@231325`, `S@652720`, `Helpbody1C`, `Lcm15T`).

Rustball tiene todas las piezas de entrada menos una: instrucciones ricas
(`TeamInstructions`), órdenes por jugador, formación contextual, condición y
dificultad. Falta el cálculo y su consumo:

```text
team_spirit = base 50
            + afinidad(jugador, instrucciones)      // por jugador, acotada
            + adecuación_posición(jugador, slot)
            + familiaridad_dt
            + capitán + roles
            + condición_promedio - penalización
team_spirit.clamp(0, 99)
```

Criterio de aceptación: función pura con tests de monotonicidad, persistencia en
la carrera y un efecto medible (error de pase o sincronía de la línea) entre
espíritu alto y bajo.

---

## 6. Hoja de ruta priorizada

| Orden | ID | Brecha | Pri | Por qué ahora |
|---|---|---|---|---|
| 1 | BRE-07 | Player Skills | P0 | Habilita fintas, tiros especiales y diferenciación individual; toca datos y motor. |
| 2 | BRE-12 | Modelo de atributos | P0 | Base para skills, condición, lesiones y estilo COM; conviene antes de sumar sistemas. |
| 3 | BRE-08 | Estilos COM | P1 | Con skills y atributos ya hay de dónde derivar arquetipos. |
| 4 | BRE-11 | Condición, forma, fatiga | P1 | Conecta partido con carrera; hoy hay campos sin efecto. |
| 5 | BRE-01 | Comandos sin balón | P1 | Sube el techo de control del humano sin rehacer la simulación. |
| 6 | BRE-14 | Nivel ataque/defensa | P1 | Cambio táctico en vivo, simple y medible. |
| 7 | BRE-15 | Tácticas Favoritas + automatismos | P1 | Reusa el Game Plan ya existente. |
| 8 | BRE-19 | Espíritu de equipo | P1 | Pone en valor fichajes, roles y táctica en la carrera. |
| 9 | BRE-05 | Estrategias de córner | P2 | Contenido de balón parado visible y acotado. |
| 10 | BRE-10 | Moral/motivación | P2 | Profundiza el momentum que ya existe. |
| 11 | BRE-06 | Rutinas de tiro libre | P2 | Extiende el módulo de balón parado actual. |
| 12 | BRE-13 | Lesiones ampliadas | P2 | Depende de BRE-11/BRE-12. |
| 13 | BRE-09 | Dificultad por permisos + nivel de partido | P2 | Reusa `DifficultyParams`. |
| 14 | BRE-02 | Modos de cursor | P2 | Control y accesibilidad. |
| 15 | BRE-03 | Arquero manual | P2 | Skill expression en el PT. |
| 16 | BRE-04 | Árbitro parametrizable | P2 | Variedad de reglas y presentación. |
| 17 | BRE-16 | Asistencias y opciones de control | P2 | Accesibilidad transversal. |
| 18 | BRE-20 | Roles y personalidad | P2 | Profundidad de carrera. |
| 19 | BRE-21 | Cuerpo técnico | P2 | Progresión del DT en carrera. |
| 20 | BRE-22 | Desarrollo, filial y ojeadores | P2 | Ciclo largo de gestión. |
| 21 | BRE-17 | Terreno y opciones de partido | P3 | Variedad y reglas caseras. |
| 22 | BRE-18 | Entrenamiento de habilidades | P3 | Onboarding y práctica. |

---

## 7. Desconocidas y límites

- **[?]** Semántica campo a campo de `playStyle.o`, `motivation.o` y
  `teamEmotion.o`: se conocen nombres/valores, no el mapeo evento→delta ni
  estilo→parámetro.
- **[?]** Correspondencia exacta de los ~52 nombres de atributos de la UI con
  los campos empaquetados de `Player.bin` (PES_HABILIDADES_IA §7).
- **[?]** Efecto numérico exacto de cada Player Skill y de cada estilo COM en el
  motor: el catálogo está verificado, el efecto individual no.
- **[?]** Efecto de la condición A-E por partido y de la motivación: el texto del
  juego declara la dirección, no la magnitud.
- **[?]** Modo exacto que ignora contratos/lesiones/sanciones (PES_GESTION_PLANTEL LES-09).
- **[?]** Si los dos bloques de táctica por equipo son Tácticas Favoritas u otra
  cosa (PES_FORMACIONES_TRANSICIONES §2.6).
- **[?]** Contenido de `CoachAttackLevel.xml` y de las ramas de
  `CoachAttackLevelChange.xml`.
- **[?]** Save de Master League cifrado: no se pudo leer el estado de carrera
  real (PES_GESTION_PLANTEL DAT-13/14).

## 8. Reproducción

```powershell
# 1) Offsets exactos de un string en la localización (S/E)
@'
import struct
p = r"E:\Projects\PES\PES 2017\strings\spa_all.str.dec"
d = open(p, "rb").read()
count, _ = struct.unpack_from("<II", d, 0)
needle = "Controles sin balón".encode("utf-8")
for i in range(count):
    off, length, name_off = struct.unpack_from("<III", d, 8 + i * 12)
    key = d[name_off:d.find(b"\x00", name_off)].decode("utf-8", "replace")
    pos = d[off:off + length].find(needle)
    if pos >= 0:
        print(key, off + pos)
'@ | python -

# 2) Inventario de módulos de las constantes de partido
@'
import struct
p = r"E:\Projects\PES\PES 2017\real_db_dec\dt18_constant_match.bin.dec"
d = open(p, "rb").read()
count, _ = struct.unpack_from("<II", d, 0)
for i in range(count):
    off, size, name_off = struct.unpack_from("<III", d, 8 + i * 12)
    print(i, d[name_off:d.find(b"\x00", name_off)].decode(), size)
'@ | python -

# 3) Estado de Rustball (sin ejecutar el juego)
cd rustball
rg -n "AttackIntent|TeamInstructions|DifficultyParams|KeeperAction|SetPieceRole" crates/rb-sim/src
cargo test --workspace
```

---

*Documento de la ola 4 de investigación (`task-99`). Sólo se escribió este
archivo en `docs/`; la instalación de PES y el código no se modificaron.*
