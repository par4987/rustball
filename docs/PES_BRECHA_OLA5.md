# PES 2017 → Rustball · Brechas de la ola 5

> **Documento histórico (18/12/2026).** Es el diagnóstico de brechas al momento
> de escribirse; varias ya se cerraron (arquero, juego aéreo, línea defensiva,
> pelota parada). Se conserva como registro de la investigación. El estado
> actual está en [STATUS.md](../STATUS.md).

> Investigación con método **leanrea** (evidencia primero) sobre la instalación
> local de **PES 2017 (PC)** en `E:\Projects\PES\PES 2017` (solo lectura) y
> comparación contra lo ya implementado en Rustball (`E:\Projects\PES\PES 2017\rustball`).
>
> **Foco de esta ola:** arquero, juego aéreo, línea defensiva/offside y
> presentación de la pelota parada.
>
> **Alcance de escritura:** sólo este documento en `docs/`. La instalación de PES
> no se modificó: todo el análisis es estático y de lectura.

## Leyenda de estado

| Marca | Significado |
|---|---|
| **[V]** VERIFICADA | Leído en bytes, texto de configuración o tabla real del juego, o confirmado en el código de Rustball. Se cita ruta y offset/línea. |
| **[I]** INFERIDA | Interpretación razonable a partir de lo verificado, sin confirmación del consumidor. |
| **[?]** DESCONOCIDA | Se buscó y no se pudo determinar. No significa que no exista. |

**Prioridades** (mismo criterio que la ola 4):

| Prioridad | Criterio |
|---|---|
| **P0** | Mayor impacto en el feel del partido **y** habilita otras brechas (cambio estructural de datos). |
| **P1** | Impacto directo alto y alcance acotado. |
| **P2** | Profundidad media: se nota, pero no bloquea. |
| **P3** | Pulido, opciones o contenido. |

**Convención de rutas:** `S` = `strings\spa_all.str.dec`, `E` =
`strings\eng_all.str.dec`, `R` = `real_db_dec\`, `D18` =
`game\app\Data\dt18_win.cpk`. Los offsets `@N` son bytes desde el inicio del
`.str.dec`. Las rutas de Rustball son relativas a `rustball\`.

---

## 0. Resumen ejecutivo

Se documentaron **27 detalles** en cinco áreas: **9 P1**, **13 P2** y **5 P3**.
Esta ola no agrega P0: las dos P0 estructurales siguen siendo las de la ola 4
(BRE-07 habilidades de jugador y BRE-12 modelo de atributos), y casi todo lo de
acá se apoya en ellas.

Los hallazgos que más cambian el juego:

1. **ARQ-01 · Jerarquía de decisión del arquero.** PES no tiene "una" atajada: el
   árbol `defenceGkAI.xml` elige entre *base position*, *press* (salida),
   *block*, *block-late*, *saving move* y *move free kick* según la posición
   futura del balón medida en los ejes del cuerpo, la velocidad y el ángulo del
   cuerpo. Rustball sólo distingue quedarse, puños o atrapar.
2. **AER-01 · Duelo aéreo como contienda.** `pairAnime.json` define un modelo de
   duelo con diferencia de parámetro máxima 20, ajustes por parámetro/posición y
   un margen de primer contacto de 10. Rustball elige al más cercano y
   multiplica una probabilidad.
3. **LIN-01 · Control manual de la línea y trampa de offside.** PES deja
   adelantar/retrasar la línea y ejecutar la trampa con doble toque; Rustball lo
   tiene como instrucción, no como control.
4. **BAL-01 · Presentación de la pelota parada.** PES muestra mira, altura de
   trayectoria (rasa/alta), efecto (izquierda/derecha), barra de fuerza,
   trayectoria prevista y ayudas activables. Rustball tiene apuntado 2D y
   potencia.
5. **BAL-02/BAL-03 · Ejecutores y barrera.** PES permite minimenú de lanzador,
   lanzador secundario/falso, toque corto, reanudación rápida, salto/salida de
   barrera y colocación del PT. Rustball tiene un ejecutor por rol y una barrera
   de 3 jugadores a 9,15 m.

**Top 10** (orden de la §6): ARQ-01, AER-01, LIN-01, BAL-01, BAL-02, BAL-03,
ARQ-03, GEN-01, AER-02, LIN-02.

---

## 1. Método y fuentes

### 1.1 Fuentes de PES (solo lectura)

| Fuente | Qué se usó |
|---|---|
| `S` | Textos de UI y ayuda: controles, consejos de control, descripciones de atributos y habilidades, eventos de partido. Se buscaron subcadenas exactas en el blob y se citan offsets absolutos. |
| `D18` | Árbol del CPK de datos de partido (**415 entradas**). Se leyeron los XML/JSON de IA: `common/match/ai/player/defence/defenceGkAI.xml`, `defenceGkAuto.xml`, `defenceGkAutoPk.xml`, `offenceGk.xml`, `common/match/ai/team/defence/defence.json`, `defenceMark.json`, `defenceCover.json`, `press.json`, `common/match/ai/team/offence/spaceRun.json`, `lineBreak.json`, `common/match/ai/player/offence/{goalKick,freekick,penaltykick,centering,pairAnime,avoid,combination}.json`, `common/match/ai/rating.json`, y los `positionCK*.fox` / `positionPK.fox`. |
| `R\dt18_constant_{match,player,team}.bin.dec` | Módulos por nombre y parámetros empaquetados: `gk.o`, `goalKick.o`, `penaltykick.o`, `freekick.o`, `trap.o`, `ballplayerGk.o`, `ballplayerSetplay.o`, `flypass.o`, `contact.o`, `pairAnime.o`, `defence.o`, `defenceMark.o`, `defenceCover.o`, `setplayGuide*.o`, `modeMatchup.o`, `cursor.o`, `throwin.o`, `ball.o`, `teamEmotion.o`, `motivation.o`. |
| `cpk\dt90\test\debugData\anime\animeAutoMoveGk.json` | Modos de movimiento automático del PT (GK normal/GK adelante/GK atrás/GK con balón) con frames y tipos de velocidad. |
| Documentos previos de Rustball | `docs/PES_BRECHA_OLA4.md`, `docs/PES_HABILIDADES_IA.md`, `docs/PES_INTELIGENCIA*.md`, `docs/REGLAS_Y_REFERENCIAS.md` (para no re-proponer lo ya cubierto). |

El árbol `D18` se extrajo del CPK en un directorio temporal de trabajo (415
archivos, ~13,2 MB). Las rutas que se citan son las **rutas internas del CPK**,
que es lo reproducible con cualquier extractor de CPK v2 del propio workspace.

### 1.2 Fuentes de Rustball

- Código: `crates/rb-sim` (`engine.rs`, `engine_actions.rs`,
  `engine_realism.rs`, `decisions.rs`, `offball.rs`, `positioning.rs`,
  `tactics.rs`, `player.rs`, `rules.rs`, `input.rs`), `crates/rb-ui`
  (`setpiece.rs`, `gameplan.rs`), `crates/rb-app` (`controls.rs`,
  `window_ui.rs`, `hud_rules.rs`), `crates/rb-data` (`model.rs`).
- Se verificó el estado **actual** del código para cada fila: si una propuesta
  previa ya estaba implementada, no se vuelve a proponer.

### 1.3 Límites

- Todo es análisis estático: no se ejecutó PES.
- Los módulos `dt18` empaquetan parámetros sin nombres de campo. Se citan los
  valores y se marca **[I]** o **[?]** la semántica.
- El código del motor de PES (`PES2017.exe`) no se decompiló en esta ola: las
  conclusiones de comportamiento salen de los árboles de IA, los JSON/XML y los
  textos de ayuda del juego.
- No se copiaron textos largos ni assets: sólo fragmentos cortos como
  identificadores técnicos.

---

## 2. Lo que Rustball ya cubre (para no re-proponerlo)

Verificado en código en esta sesión:

- **Offside completo (Ley 11):** foto al momento del toque, tacto deliberado vs
  rebote vs atajada, interferencia sin toque, exención de lateral/saque de arco/
  córner, línea que incluye al arquero, cuerpo del defensor deslizándose
  (`rb-sim/src/engine.rs:8661-8943`, tests `:10373-10788`, `:13048-13101`).
- **Trampa de offside con coordinación de línea** (`engine.rs:8784-8828`).
- **Arquero con Ley 12:** cesión con pie de compañero, excepciones de cabeza y
  lateral, retención máxima de 8 s con córner para el rival, ventana de
  liberación de 0,8-1 s (`engine.rs:5952-6012`, `:6534-6538`, tests
  `:16752-16868`).
- **Distribución del arquero:** volea, mano corta, mano al hueco, rodar y salida
  del arco (`rb-sim/src/input.rs:37-55`, `engine_actions.rs:692-1042`).
- **Atajadas:** estirada automática con predicción de remate y atrapada de
  centros (`engine_realism.rs:177-455`).
- **Pelota parada:** mira + potencia + temporizador, barrera de 3 a 9,15 m,
  roles por jugador, plan de córner automático, penal con PT humano
  (`engine.rs:532-548`, `:2840`, `:2954`, `:3538`, `rb-ui/src/setpiece.rs`).
- **Instrucciones de equipo:** presión, altura de línea, amplitud, ritmo, estilo,
  marcaje, trampa, agresividad, apoyo y fluidez (`rb-sim/src/tactics.rs:172-194`).
- **Calificación de jugador y MVP** (`rb-sim/src/player.rs:252-269`,
  `engine.rs:1069-1107`).

Lo que sigue son brechas y matices nuevos, con foco en las cuatro áreas de la ola.

---

## 3. Tabla A · Arquero

| ID | Detalle | Evidencia en PES | Estado en Rustball hoy | Qué implementar | Pri | Cómo verificarlo |
|---|---|---|---|---|---|---|
| **ARQ-01** | Jerarquía de decisión del PT: base position / press (salida) / block / block-late / saving move / move free kick, con umbrales por posición futura del balón, velocidad y ángulo del cuerpo. | **[V]** `D18:common/match/ai/player/defence/defenceGkAI.xml`: respuestas `KP_BASE_POSITION`, `KP_PRESS`, `KP_BLOCK`, `KP_BLOCK_LATE`, `KP_SAVING_MOVE`, `KP_MOVE_FREE_KICK`; condiciones `CheckUseHand`, `CheckDistFlyBallGetPosition ≤ 7`, `CheckInPenaltyAreaFlyBallGetPosition`, `CheckMostNearFlyBallGetPosition`, `CheckFlyBallGetPositionY ≥ 2`, `CheckInterceptFlyBallGetPosition`, `CheckBallDist ≤ 3` y `≤ 5`, `CheckBodyAngleToBoalAngle ≤ 60°`. **[V]** `defenceGkAuto.xml`: ejes del cuerpo con umbrales 0,4/0,5/0,6/0,9/1/2/2,5/3/4 m; velocidad de balón ≤ 10/≤ 60/≤ 90; `CheckShootInFrame`. **[V]** `defenceGkAutoPk.xml`: variante penal, lateral ≤ 0,9 m, altura ≤ 2,5 m, velocidad ≤ 60. | **[V código]** `keeper_choice` sólo devuelve `Stay`/`Punch`/`Claim` a partir de altura, distancia, rival y cesión (`rb-sim/src/decisions.rs:84-103`); la estirada es automática (`engine_realism.rs:308-330`). No hay estados block/block-late ni ángulo del cuerpo. | Enum `KeeperDecision` de 6 estados con la misma información de entrada (posición futura del balón en ejes del cuerpo, velocidad, altura, ángulo). Mantener `Stay/Punch/Claim` como casos del nuevo enum para no romper la API. | **P1** | Tests unitarios por rama: balón a 0,5 m del eje paralelo y velocidad 8 → block; a 3 m de altura → no sale; ángulo de cuerpo > 60° → base. Test de partido: los centros al área se resuelven con la misma distribución de salidas que PES (medir `keeper_claims`/`keeper_parries`/`keeper_rushes`). |
| **ARQ-02** | Control manual del cuerpo del PT: bajar centro de gravedad y avanzar, poner cuerpo, blocar, parar con el pie, saltar. | **[V]** `S@825067` (stick controla al PT; con botón mantenido baja el centro de gravedad y avanza al rival), `S@828432` (doble toque para poner el cuerpo en la trayectoria), `S@828320` (botón + dirección para lanzarse y blocar), `S@828579` (botón de salto antes de que el balón entre al área para parar con el pie), `S@150135` `<Blocar>`, `S@150405` `<Blocar>` (lanzarse), `S@150487` `<Poner cuerpo con PT>`, `S@146889` `<Parar con el pie>`, `S@146727` `<Saltar>`. | **[V código]** `KeeperAction` sólo tiene `Punt`, `ThrowShort`, `ThrowThrough`, `Roll`, `Rush` (`rb-sim/src/input.rs:37-55`); la estirada la decide el motor. No hay input de atajada manual ni de cuerpo. | Acciones `Dive`/`Block`/`Body`/`FootSave`/`Jump` con ventana temporal y coste (quedar fuera de posición si falla). La cobertura de alcance la da `keeper_target` + atributos. | **P2** | Test: `Dive` hacia el balón ataja más que quedarse; `Body` achica el ángulo pero no atrapa; `FootSave` sólo funciona con altura < 1 m; `Jump` gana un balón a 2,5 m. |
| **ARQ-03** | Distribución con pedidos: saques de mano (corto/al hueco/rodar) y de pie, potencia por tiempo de pulsación, selector de receptor, pedir el balón, hacer correr al receptor, pedir disparo/despeje/ presión a los compañeros y tomar el PT como jugador de campo. | **[V]** `S@825255` (mano: más tiempo = más lejos), `S@825404` (mano al hueco), `S@825570` (volea: más tiempo = más lejos), `S@825864` (seleccionar receptor con `li`+stick), `S@826156` (pedir a compañeros que envíen el balón; sin receptor la COM elige), `S@826456` (pedir que te pasen, sólo en tu mitad), `S@826708` (hacer correr al receptor elegido), `S@826901` (pedir pase en profundidad), `S@827206` (ordenar disparar), `S@827257` (ordenar despejar), `S@828723` (ordenar presionar), `S@830180` (tomar el control del PT y volver al jugador de campo). **[V]** `offenceGk.xml`: con balón decide `LONG_PASS` / `KP_AFTER_CATCH_MOVE` / `DRIBBLE` / `PRESS`; `CheckKeepTime ≤ 5` (umbral de la IA, no de la ley). **[V]** `R\dt18_constant_player.bin.dec` → `ballplayerGk.o` (96 B): 5, 3, 15, 3, 60, 35, 40, 80, 30, 35, 6, 10 **[I]** parámetros de distribución. | **[V código]** `keeper_action` ejecuta las 5 acciones con dirección y `input.shot_power` (`engine_actions.rs:692-757`, `engine.rs:2064-2077`); `keeper_distribute` elige receptor automáticamente (`engine.rs:6015-6039`); `keeper_hand_action` decide el tipo de saque de mano solo (`engine_actions.rs:1022-1042`). No hay selector de receptor ni pedidos a compañeros. | Añadir `selected_receiver: Option<usize>` al input del PT y los pedidos (`AskPass`, `AskShoot`, `AskClear`, `AskPress`) como acciones del equipo; el saque usa el receptor elegido si existe. | **P1** | Test de selector: elegir receptor hace que el saque vaya a él; sin selector se mantiene la elección automática. Test de pedido: `AskShoot` termina en remate del compañero en ≤ 2 s. Test de potencia: a igual dirección, 0,2 s y 1,0 s de pulsación dan distancias distintas. |
| **ARQ-04** | Regla de cesión y retención aplicada al PT: manos prohibidas tras pie de compañero, permitidas tras cabeza/pecho, lateral exento, 8 s de retención → córner, no retoma al soltar. | **[V]** `defenceGkAI.xml` tiene `CheckUseHand` («GKが手が使える状況かチェック»), prueba de que el motor consulta si el PT puede usar las manos; **[V]** `offenceGk.xml` `CheckKeepTime ≤ 5`; **[I]** las excepciones de cabeza/pecho y lateral son de reglamento y no se pudieron confirmar en strings. | **[V código]** Completo: `keeper_backpass` (`engine.rs:879`), `keeper_hands_allowed` (`:5994`), `commit_keeper_backpass` (`:6000`), retención de 8 s (`:5952-5969`), exención del lateral (`:6534-6538`), aviso de retención en HUD (`draw_keeper_hold_warning`, importado en `rb-app/src/window_ui.rs:53`), tests `:16752-16868`. | Nada de regla. Pulido opcional: mostrar en el HUD el temporizador de retención y el motivo (cesión / tiempo) con los mismos textos que ya usa el aviso. | **P3** | Ya cubierto por tests; añadir test de HUD con texto para cesión y para tiempo. |
| **ARQ-05** | Saque de arco: distancia mínima/máxima con delta, ángulo, modo manual, alcance por habilidad y orden de adelantar/retrasar al equipo. | **[V]** `D18:common/match/ai/player/offence/goalKick.json`: `distMinBase 20`, `distMinDelta 35`, `distMaxBase 30`, `distMaxDelta 35`, `angleBase 10`, `angleDelta 2`, `distManualBase 25`, `distManualDelta 35`. **[V]** `goalKick.o` = 10, 2, 25, 35, 30, 35, 20, 35 (8 floats; se corresponden con el JSON en otro orden) **[I]**. **[V]** `S@835577` (al sacar de puerta se puede hacer que todo el equipo se adelante o retroceda), `S@37236` (habilidad que aumenta el alcance de los saques de portería), `S@146419` `<Saque de puerta>`. | **[V código]** El saque de arco es un reinicio con el arquero como ejecutor (`engine.rs:3204`, `:3305`) y usa la mira/potencia genérica de pelota parada (`engine.rs:532-548`). No hay orden de adelantar/retrasar al equipo ni alcance ligado a atributo. | Rango de potencia por distancia base+delta y ángulo; acción de equipo `PushUp`/`DropBack` durante el saque; modificador por habilidad. | **P2** | Test: con potencia mínima la distancia cae en [20, 30] m y con máxima en [55, 65] m; `PushUp` mueve la línea rival/Propia N m; subir el atributo sube la distancia máxima. |
| **ARQ-06** | Penal: potencia vs colocación, vaselina, PT que coloca/adivina/se lanza después del golpeo y árbol específico del PT en penal. | **[V]** `S@835672` (la potencia depende de la carga; menos fuerza suele ir mejor colocado), `S@835952` (vaselina con botón), `S@836109` (el PT ajusta posición hasta el golpeo), `S@817356` (adivinar dirección), `S@817429` (lanzarse después de que se golpee), `S@817322` `<Pen. (control de PT): Colocación>`. **[V]** `penaltykick.json`: 75-95 km/h; `penaltykick.o` = 95, 75 **[I]** (máx/mín). **[V]** `defenceGkAutoPk.xml` (0,9 m lateral / 2,5 m altura / velocidad ≤ 60). | **[V código]** Mira + potencia + estirada del PT (`engine.rs:3270-3274`; ejecución `:3898-3903`; `penalty_save_chance` `:10272`). No hay vaselina ni restricción de "lanzarse después del golpeo". | `PenaltyShotKind::{Normal, Chip}`; ventana de estirada del PT (antes/después del golpeo con penalización si se adelanta); colocación del PT por eje. | **P2** | Test: vaselina supera al PT lanzado al piso y es atajada si el PT no se lanzó; lanzarse antes del golpeo penaliza; la colocación mueve el punto de partida de la estirada. |

---

## 4. Tabla B · Juego aéreo

| ID | Detalle | Evidencia en PES | Estado en Rustball hoy | Qué implementar | Pri | Cómo verificarlo |
|---|---|---|---|---|---|---|
| **AER-01** | Duelo aéreo como contienda paramétrica: diferencia de parámetro acotada, ajustes por parámetro/posición, primer contacto y frames de decisión. | **[V]** `D18:common/match/ai/player/offence/pairAnime.json`: `highballEnable true`, `stopDecideFrame 90`, `moveDecideFrame 50`, `paramDiffMax 20.0`, `adjustRateHighFromParam 0.125`, `adjustRateFromParam 0.25`, `adjustRateFromPosition 0.2`, `firstContactMargin 10`. **[V]** `R\dt18_constant_team.bin.dec` → `pairAnime.o` (208 B) con valores empaquetados (0,8; 0,3; 5; 40; 30; 15; 0,15; 5; 5; 0,5; 0,8; 0,2; 110…) **[I]** duración/ventaja de la animación de duelo. | **[V código]** `try_header` elige al jugador más cercano dentro del alcance y calcula una única probabilidad: `0.32 + physical/240`, multiplicada por `physical/(physical+other)` si el rival está a < 0,7 m (`engine.rs:6899-6947`). No hay margen de primer contacto, ni pesos por tipo de balón, ni frames de decisión. | Modelo `AerialDuel`: parámetro de cada jugador (poderío aéreo + salto + posición), `diff = clamp(a-b, -20, 20)`, probabilidad `0.5 + diff * rate` con `rate` distinto para balón alto (0,125) y normal (0,25), ajuste por posición (0,2) y resolución al primer contacto si la diferencia supera 10. | **P1** | Test estadístico con 10.000 duelos sintéticos: igualdad → 45-55 %; `diff = +20` → > 80 %; posición adelantada cambia el signo; con margen de primer contacto el ganador se decide antes. Test de partido: los córners reparten cabezazos entre ambos equipos según sus planteles. |
| **AER-02** | Atributos del cabezazo: poderío aéreo, salto, precisión de cabeza, potencia de cabeza y precisión de remate. | **[V]** `S@64111` «Poderío aéreo», `S@67100` «Capacidad física… balones aéreos», `S@63992` «Cabeza», `S@65162` «Indicador de la capacidad de salto», `S@66471` «Capacidad… rematar de cabeza de forma precisa», `S@65104` «Capacidad de rematar de cabeza con precisión y potencia», `S@64170` «Contr. balones altos». Habilidades: `S@35095` «Cabeceador», `S@34772` «Finaliz. acrobática», `S@34793` «Remate primer toque». | **[V código]** `header_rating(height_cm, physical, finishing)` (`rb-sim/src/tactics.rs:585-592`, usada en `player.rs:229-231`) y `Attributes` de 14 campos sin salto, poderío aéreo ni precisión de cabeza (`rb-data/src/model.rs:162-177`). El alcance del cabezazo depende de la altura del balón (`engine.rs:6914`). | Añadir `jump`, `aerial`, `header_accuracy` al modelo de atributos (o derivarlos por posición) y usarlos en `header_rating`, en el alcance vertical y en la dispersión del remate. | **P1** | Tests: más salto = llega a balones más altos; más precisión = menos dispersión en `y` del arco; «Cabeceador» sube la frecuencia de cabezazo picado. |
| **AER-03** | Control del balón en el aire: pecho, cabeza y pie, recepción perfecta, control y elevar. | **[V]** `S@848211` («Cuando el balón esté por el aire… usa el stick para controlar al jugador situado cerca de la caída: ganarle la posición a un jugador más alto o dar un paso atrás para ejecutar una volea»), `S@147851` `<Recepción de balón perfecta>`, `S@147935` `<Control y elevar el balón>`, `S@147818` `<Control en corto>`. **[V]** `R\dt18_constant_player.bin.dec` → `trap.o` (448 B) con una tabla de parámetros empaquetados (0,4; 0,33; 100; 2; 0,5; 1,7; 2,75; 1,2; 0,25; 0,3…) **[I]** umbrales de control por altura/velocidad. **[?]** El mapeo altura→parte del cuerpo no está confirmado en bytes. | **[V código]** `reception_choice`/`reception_direction` deciden el primer toque sólo para pases rasos: proteger, atacar o abrir (`decisions.rs:117-140`, `engine_realism.rs:132-153`). `try_header` es la única acción aérea; no hay control con el pecho, ni amortiguación, ni volea. | `AirControlKind::{Chest, Head, Foot, Volley}` elegido por altura y velocidad, con calidad según `ball_control` y presión; la amortiguación perfecta (botón en el momento) mejora el primer toque. | **P2** | Test por altura: 0,8 m → pie, 1,5 m → pecho, 2,5 m → cabeza; con timing perfecto la velocidad del balón baja y el siguiente toque tiene más precisión; con presión alta el control falla más. |
| **AER-04** | Cabezazo dirigido y cabezazo bajo (elegir altura del remate). | **[V]** `S@822406` («Para cabecear el balón al suelo, pulsa disparo, seguido de pase cuando estés a punto de golpear de cabeza»), `S@148666` `<Disparo bajo>` (`ld` cuando chuta o remata de cabeza). | **[V código]** `try_header`: si ataca, remata al arco con `y` aleatorio dentro del arco y siempre con velocidad vertical negativa (`engine.rs:6978-7012`); si defiende, despeja. El jugador no elige dirección ni altura. | Input de remate bajo/dirigido en el instante del contacto; usar `header_accuracy` para la dispersión y la altura del remate. | **P2** | Test: con `LowHeader` el balón sale con `y` bajo y velocidad vertical negativa; sin él se elige una altura; la precisión reduce la dispersión. |
| **AER-05** | Remates acrobáticos: volea, chilena y tijera, con eventos de partido y skills asociadas. | **[V]** Eventos: `S@770186` «Marcó gol de volea», `S@769773` «Intentó una chilena», `S@770206` «Marcó gol de chilena». Habilidades: `S@34772` «Finaliz. acrobática», `S@34793` «Remate primer toque». **[V]** `pairAnime.json` `highballEnable` y `pairAnime.o` **[I]** animaciones de duelo alto. | **[V código]** No hay `MatchEventKind` de volea/chilena (`rb-sim/src/events.rs`) ni acción; `try_header` es el único remate aéreo. | `MatchEventKind::{Volley, BicycleKick}` y una acción de remate acrobático con timing y skill requerida. | **P3** | Test: el evento aparece sólo con la skill y el timing; la chilena falla más que la volea. |

---

## 5. Tabla C · Línea defensiva y offside

| ID | Detalle | Evidencia en PES | Estado en Rustball hoy | Qué implementar | Pri | Cómo verificarlo |
|---|---|---|---|---|---|---|
| **LIN-01** | Control manual de la línea en partido: adelantar/retrasar y trampa del offside con doble toque; el PT también puede manejar la línea. | **[V]** `S@150588` `<Control de línea defensiva>` (adelantar/retrasar), `S@150759` `<Trampa del fuera de juego>` (`lm` ×2), `S@829148` (pedir a la defensa que se adelante o retroceda), `S@829283` (doble toque hacia el arco rival para adelantar momentáneamente), `S@173345` «Control de línea defensiva», `S@173373` «Retroceder defendiendo», `S@815731` «Control de PT: Controlar la línea defensiva», `S@893432`/`S@893684` (GP por controlar la línea / provocar fuera de juego). | **[V código]** `defensive_line` existe como instrucción (`tactics.rs:176`) y `offside_trap` como instrucción que se dispara al pasar (`engine.rs:8784`); el input humano no tiene acciones de línea (`rb-app/src/controls.rs:111-168`) y la trampa se intenta sola cuando está activada. | Acciones de input `LineAdvance`/`LineRetreat` (sostenidas) y `OffsideTrap` (doble toque) que muevan la línea durante N segundos con coste (línea rota = mano a mano). | **P1** | Test de input+engine: `LineAdvance` durante 1 s sube la línea X m; `OffsideTrap` activa la ventana de trampa; si el rival rompe la línea, `trap_broken` queda en 1,5 s y la defensa retrocede. |
| **LIN-02** | Altura de línea y compactación como instrucciones separadas, y Tácticas Favoritas que fijan la línea. | **[V]** `S@128209` («Cuanto mayor sea el nivel, más adelantada estará la línea defensiva»), `S@842824` («determina la posición más retrasada que tomará la línea defensiva»), `S@843064` («determina lo compacta que se mantendrá la línea defensiva»), `S@839951` (opción de Tácticas Favoritas para fijar la línea). | **[V código]** Sólo `TeamInstructions::defensive_line` (`tactics.rs:176`); existe `Shape.compact` por situación (`positioning.rs:198`) pero no es una instrucción de equipo ni hay "cierre de filas". | Campo `defensive_compactness: u8` en `TeamInstructions` y su uso en `shape_for`/`tactical_base`; guardar ambos en Tácticas Favoritas. | **P2** | Test: dos instrucciones independientes cambian altura y distancia entre líneas por separado (métricas `positioning.rs:349-417`). |
| **LIN-03** | Sistema de match-up y coberturas: cupos por zona de formación, límites por grupo, doble marcaje ("sand") y espera por conexión. | **[V]** `D18:common/match/ai/team/defence/defence.json`: `predictionFrame 40`, `beginCutBaseDist 20`, `beginCutCurrentDist 15`, `courseCutDist 15`, `courseCutTargetDistOver/Under 20/5`, `courseCutTargetAngle 120`, `restrictAngle 90`, `matchUpStartLine 10`, `matchUpStartLineMax 40`, `matchUpBallFutureFrame 20`, `matchUpZLimit 5`, `matchUpDfXLimit 10`, `matchUpMfXLimit 10`, `matchUpFwXLimit 4`, `matchUpBackFollowAngle 70`, `maxSandDist 14`, `adjustSandDist 10`, `adjustDribbleWaitTimer 10`, `upperConnectionParam 70`, `lowerConnectionParam 50`, `maxWaitTime 30`. **[V]** `R\dt18_constant_team.bin.dec` → `defence.o` (144 B), `defenceMark.o` (320 B, con 22,5; 20; 5; 50; 30; 67,5; 0,7; 90; 25; 135…), `defenceCover.o` (144 B, con 20; 50; 165; 240; 300; 120; 42; 55…). **[I]** Semántica de los campos empaquetados. | **[V código]** Líneas y estructura de posicionamiento (`positioning.rs`), esquema de marcaje (`tactics.rs:184`) y coberturas por `DefenceIntent` (`offball.rs`). No hay cupo de match-up por zona, ni doble marcaje paramétrico, ni espera por conexión. | Añadir un `MatchUpPlan` por zona con cupo 0/1/2, límite de distancia por grupo, doble marcaje con `maxSandDist` y espera por conexión. | **P2** | Test de cupo: en zona media 1 solo jugador va al portador; `sand` se activa con 2 rivales a < 14 m; `wait` retrasa la cobertura cuando la conexión es baja. |
| **LIN-04** | Delanteros rivales respecto de la línea: correr al espacio con umbrales de línea/balón/ángulo, ruptura de línea y rasgo «buscar la espalda del último defensa». | **[V]** `D18:common/match/ai/team/offence/spaceRun.json` (chequeo de última línea 10/15 m, distancia al balón 12/15 m, `angleDiff` 40/100, puntos de cruce 5/6/7 m, `chanceScore` 100/90). **[V]** `lineBreak.json` (última línea 7/10 m, balón 30/35 m, ángulo 60/100, distancia del portador 1/1,5 m). **[V]** `S@36504` rasgo «Jugador al que le gusta buscar la espalda del último defensa para romper el fuera de juego». | **[V código]** `offside_line` (`engine.rs:8693`), `most_advanced_opponent_x` (`:5645`), disciplina de offside en IA sin balón (`offball.rs:1065`, `engine.rs:4574-4580`), `AttackIntent` (`offball.rs:588-606`). No hay rasgo por jugador ni umbrales de ruptura de línea con nombre propio. | `OffBallTrait::LineBreaker` derivado de atributos + chequeos de línea/balón/ángulo para decidir la corrida a la espalda. | **P2** | Test: con la línea adelantada el delantero espera habilitado; cuando la línea queda alta y el balón está a tiro, corre a la espalda; el rasgo cambia la frecuencia. |
| **LIN-05** | Trampa de offside: costo de la trampa rota, coordinación y calificación del jugador por provocar/estar en offside. | **[V]** `S@150759`; **[V]** `D18:common/match/ai/rating.json`: `offsideRate -1.0`, `offsideGetRate 1.0` (calificación del jugador que cae en offside / que lo provoca). | **[V código]** `trap_broken` 1,5 s (`engine.rs:8824`), estadísticas `trap_offsides`/`trap_breaks` (`:276-279`), coordinación de línea (`:4598-4610`, `offball.rs:383-431`), tests `:13048-13101`. Falta que el evento de offside afecte la calificación individual (existe `match_rating` en `player.rs:252` pero sin peso por offside). | Pesar el offside en `match_rating` (-1 para el que cae, +1 para el que lo provoca) y mostrarlo en el resumen. | **P3** | Test de rating: un offside baja la nota del atacante y sube la del defensor que lo provocó. |
| **LIN-06** | Saltos de presión y marcador: llamar a presionar, presión en grupo, apartar a marcador y parámetros de presión. | **[V]** `S@174297` «Ordenar presionar en grupo», `S@173477` «Llamar a presionar», `S@173304` «Ordenar presionar», `S@174324` «Apartar a marcador», `S@146190` `<Ordenar presionar>`, `S@828723` (pedir a los compañeros que presionen al rival con balón). **[V]** `press.json` (`frontDist 1.5`, `frontDistWidth 1.5`, `delayType 0`). | **[V código]** `second_press` (`engine_actions.rs:611`) y `request_second_press` (`engine.rs:2060`); no hay llamada de presión en grupo ni acción de «apartar a marcador». | Acciones `GroupPress` (2-3 compañeros presionan durante N s) y `PullAway` (el jugador se libera del marcador), con coste de stamina. | **P2** | Test: `GroupPress` mueve a 2+ jugadores al portador; `PullAway` cambia el objetivo del marcador; la stamina baja. |

---

## 6. Tabla D · Presentación de la pelota parada

| ID | Detalle | Evidencia en PES | Estado en Rustball hoy | Qué implementar | Pri | Cómo verificarlo |
|---|---|---|---|---|---|---|
| **BAL-01** | Presentación y ajuste del tiro: mira, trayectoria rasa/alta, efecto izquierda/derecha, barra de fuerza, trayectoria prevista, prefijar dirección/trayectoria y ayudas on/off. | **[V]** `S@152096` (`<Mostrar/ajustar ayudas>`: con disparo o pase pulsado, stick derecho = trayectoria rasa/alta/efecto izq./der.; soltar el stick y volver a pulsar disparo al golpear = empeine), `S@152355`/`S@154523` (fijar dirección y trayectoria), `S@154355` (ajustar trayectoria sólo con pase alto), `S@831640` (ver trayectoria prevista), `S@831771`/`S@832056`/`S@832334`/`S@832556` (rasa/alta/rosca izq./der. mientras carga), `S@832776` (prefijar dirección y trayectoria), `S@152628` (menos fuerza = más preciso), `S@743895` (mostrar u ocultar ayudas en ABP), `S@173496` «Mostrar ayudas», `S@747346` (guías de dirección en pase/tiro manual y avanzados), `S@786556` (entrenamiento: precisión y potencia + dirección + trayectoria + ayudas). | **[V código]** `SetPieceState` guarda `aim` 2D, `power` y `keeper_dive` (`engine.rs:532-548`); el HUD muestra tipo de jugada, temporizador, mira, potencia y zona (`rb-ui/src/setpiece.rs:60-230`); el apuntado se maneja por teclado o mouse (`rb-app/src/window_ui.rs:7294-7505`). No hay altura, efecto, trayectoria prevista, prefijado ni toggle de ayudas. | Añadir al estado `trajectory: f32` (rasa..alta) y `curl: f32` (-1..1), aplicarlos al vuelo del balón; dibujar trayectoria prevista con un botón; `toggle_aids` y `lock_aim` como opciones de input. | **P1** | Test: mismo `aim` con trayectoria alta vs rasa produce alturas distintas en el vuelo; `curl` desvía el balón lateralmente; la trayectoria prevista del HUD coincide con la simulación dentro de una tolerancia; `lock_aim` ignora el input posterior. |
| **BAL-02** | Ejecutores: minimenú, lanzador secundario, alineación de ambos, lanzador falso, toque hacia delante corto, intercambio de papeles y reanudación rápida. | **[V]** `S@151810`/`S@154780` (minimenú de lanzador), `S@831469` (cambiar lanzador sin abrir el menú de pausa), `S@153500` (secundario junto al balón o alineado con el primario), `S@153718` (falso: primario disparo→pase; secundario con botón extra), `S@153897` (toque hacia delante corto del primario/secundario), `S@833747` (dos lanzadores según pierna buena), `S@833997` (amago del primero o del segundo), `S@834258` (el primero adelanta el balón y el segundo dispara; intercambiar papeles con botón), `S@834567` (reanudación rápida), `S@803607` «Tiro libre con dos lanzadores». | **[V código]** `SetPieceRole` (`tactics.rs:595-654`) elegido en el Game Plan (`rb-ui/src/gameplan.rs:698`); el motor usa un solo ejecutor (`SetPieceState.taker`, `engine.rs:534-535`). No hay minimenú en partido ni secundario/falso/toque corto. | Estado de ABP con `taker_primary`, `taker_secondary`, `fake_kicker` y `short_touch`; minimenú de selección en el HUD; intercambio de papeles. | **P1** | Test de UI: el minimenú lista los dos lanzadores y cambia el ejecutor; `secondary` se coloca alineado; `fake` retiene al primero y el segundo golpea; `short_touch` habilita el pase corto. |
| **BAL-03** | Defensa del tiro libre: salto de barrera, salida/avance de barrera y colocación del PT. | **[V]** `S@834765` (saltar la barrera al golpear), `S@834902` (correr hacia el lanzador), `S@154207` `<Adelantarse a la barrera>`, `S@835043` (colocar al PT durante el tiro libre), `S@154278` `<Colocación del PT>` (`lh` + stick), `S@173731` «Barrera», `S@173739` «Salir de la barrera», `S@173759` «Colocación del PT». | **[V código]** `setup_wall` arma 3 jugadores a 9,15 m (`engine.rs:3538-3565`) y `keep_attackers_off_wall` los separa 1 m (`:3612-3631`). No hay salto, salida ni colocación manual del PT. | Inputs `WallJump`, `WallRush`, `KeeperPlace` durante la ejecución del tiro libre; el salto deja pasar el balón raso y el avance presiona al lanzador. | **P1** | Test: con `WallJump` el balón raso pasa por debajo de la barrera; con `WallRush` la barrera se mueve al lanzador; `KeeperPlace` mueve al PT dentro de un rango. |
| **BAL-04** | Guías específicas por tipo de jugada (córner, tiro libre cerca/medio/lejos, saque de arco) además de la común. | **[V]** `R\dt18_constant_match.bin.dec` → `setplayGuideCommon.o` (32 B: 50; 25), `setplayGuideCornerKick.o`, `setplayGuideFreeKickFar.o`, `setplayGuideFreeKickMiddle.o`, `setplayGuideFreeKickNear.o`, `setplayGuideGoalKick.o` (176 B cada uno; p. ej. CornerKick: 0,8; 5; 50; 30; 2; 5; 14; 8; 10; 25; 99; 40; 70; 3; 5; 2,5; 4; 0,6; 0,2) **[I]** parámetros de la mira/guía. | **[V código]** Hay una sola mira genérica y la zona del arco para el penal (`rb-ui/src/setpiece.rs:108-142`); no hay guía por tipo ni por distancia. | `SetPieceGuide` por `RestartKind` y por distancia del tiro libre (cerca/medio/lejos), con la mira y el rango de potencia correspondientes. | **P2** | Test de layout: la mira del tiro libre cercano difiere de la del lejano; el córner usa su guía; el saque de arco usa la suya. |
| **BAL-05** | Estrategias de córner ofensivas (4) y defensivas (3) con ventana en partido y posicionamiento dedicado. | **[V]** `S@162753`/`S@162829` (ventana de estrategias; ofensivas: carrera al espacio, área pequeña, tren, segundo palo), `S@163059` (defensivas: mixta, hombre a hombre, zonal), `S@574363`, `S@854876` (el tren forma una fila en el área), `S@174879` «Estrategias de córner». **[V]** `D18:common/match/ai/team/positionCK/positionCK_4_1.fox` … `positionCK_6_3.fox` y `positionCK.fox` son XML FOX (`formatVersion="2"`) con entidades `SituationPlayerData` (posición por jugador). | **[V código]** `corner_plan` automático (`engine.rs:2954`), `corner_runners` según apoyo (`tactics.rs:260`), roles manuales (`SetPieceRole`). No hay elección de estrategia en partido ni esquema defensivo. | `CornerStrategy` ofensiva (4) y defensiva (3) seleccionable con la ventana del HUD; el plan de córner y la asignación de marcadores dependen de la estrategia. | **P2** | Test: cada estrategia produce un reparto distinto de posiciones (`corner_plan` snapshot); la defensa zonal no asigna marcador individual; la mixta asigna los del área chica. |
| **BAL-06** | Córner en corto y control sin balón durante la jugada a balón parado. | **[V]** `S@146636` `<Córner en corto>` (pedir a otro jugador que se acerque al que saca), `S@835213` (lanzar un córner en corto), `S@153999`/`S@154865` (cursor sobre el receptor; control total; pasar al pie o al hueco), `S@833223` (tomar el control de un jugador sin balón en ABP moviendo stick + botón). | **[V código]** `SetPieceState` sólo maneja al ejecutor y, en penal, al PT (`engine.rs:532-548`); no hay llamada de corto ni selección de receptor sin balón. | `call_short_corner()` que acerque a un compañero, y `select_off_ball_receiver()` durante ABP para moverlo y pasarle. | **P2** | Test: `short_corner` acerca a un compañero y habilita el pase; `off_ball_select` mueve otro jugador durante la ABP y el pase va a él. |

---

## 7. Tabla E · Mecánicas generales que faltan

| ID | Detalle | Evidencia en PES | Estado en Rustball hoy | Qué implementar | Pri | Cómo verificarlo |
|---|---|---|---|---|---|---|
| **GEN-01** | Atributos específicos del PT: respuesta al balón, pies, atajada, despeje, reflejos, cobertura/extensión. | **[V]** `S@63863` «Capac. de portero»; `S@65606` (respuesta al balón como portero); `S@67432` (pies, sólo portero); `S@67688` (atajada: potencia de tiro atajable); `S@67833` (despeje); `S@67905` (reflejos); `S@67990` (cobertura y extensión de la zona de paradas); `S@65752` (control de balón influye en paradas con el pie y regates). | **[V código]** `Attributes` tiene `gk_reflexes` y `gk_handling` (`rb-data/src/model.rs:175-176`); faltan respuesta, pies, despeje y cobertura. `keeper_choice` y `keeper_target` usan altura/distancia, no atributos específicos (`engine_realism.rs:177-330`). | Añadir `gk_response`, `gk_footwork`, `gk_clear`, `gk_coverage` (o derivarlos) y usarlos en salida, parada con pie, despeje y alcance de estirada. | **P1** | Test por atributo: más cobertura = más alcance; más pies = mejor parada baja; más despeje = el puñetazo aleja más; más respuesta = menos latencia de reacción. |
| **GEN-02** | Habilidades de jugador que tocan estas áreas (cabecero, despeje acrobático, rosca, remate de primer toque, etc.). | **[V]** `S@35095` «Cabeceador», `S@35150` «Despeje acrobático», `S@34884` «Trayect. en picado», `S@34867` «Centro con rosca», `S@35121` «Pase bombeado bajo», `S@34772` «Finaliz. acrobática», `S@34793` «Remate primer toque», `S@34813` «Pase al primer toque», `S@34834` «Pase en profundidad», `S@34854` «Pase cruzado», `S@34903` «Capitanía». | **[V código]** No hay sistema de skills (`rb-data/src/model.rs:283-301`); ya propuesto en OLA4 BRE-07 (P0). | Se implementa junto con BRE-07; en esta ola se listan las skills que afectan arquero/aéreo/ABP para que el catálogo tenga efecto. | **P2** | Con la skill activa el cabezazo/despeje/rosca mejora; sin skill la acción especial no aparece. |
| **GEN-03** | Charla en el juego e instrucciones secundarias en vivo. | **[V]** `S@147187` `<Charla en el juego>` (`ll`+stick, sin posesión), `S@848589` (las instrucciones secundarias dependen de las Instrucciones del equipo y del Espíritu de equipo), `S@151407` (instrucciones defensivas en vivo: evitar verticales, llevar a bandas, desactivar). | **[V código]** No hay charla ni instrucciones secundarias en vivo; `TeamInstructions` se fija antes del partido (`tactics.rs:172-194`) y sólo existe `second_press` en el input (`engine_actions.rs:611`). | Rueda de charla (4 mensajes) que cambie por N s agresividad/línea/presión; instrucciones defensivas en vivo. | **P3** | Test: un mensaje sube la presión X puntos durante 20 s y luego vuelve; el estado se refleja en `TeamInstructions` efectivas. |
| **GEN-04** | Tiempos de transición y reanudación (referencia de presentación). | **[V]** `D18:common/match/ai/player/offence/avoid.json`: `kickOffTime 3.0`, `throwInTime 5.0`, `goalKickTime 8.0`, `cornerKickTime 8.0`, `freeKickTime 8.0`, `penaltyKickTime 8.0`, `offenceSwitchTime 5.0`. | **[V código]** Ventanas de decisión del humano: lateral 6 s, saque de arco 7 s, tiro libre/córner/penal 8 s (`engine.rs:573-579`; `rb-ui/src/setpiece.rs:28-45`). **[I]** No son el mismo concepto (PES mide la transición de los jugadores; Rustball la decisión del humano). | Nada obligatorio: sirve de referencia de ritmo. Si se quiere igualar la sensación, ajustar la ventana del lateral a 5 s. | **P3** | Test de temporizador: la ventana vence y la IA ejecuta.

---

## 8. Detalle de los P1

### 8.1 ARQ-01 · Jerarquía de decisión del arquero

PES separa tres cosas que Rustball hoy mezcla: **dónde pararse** (base
position), **a qué balón salir** (press) y **cómo detenerlo** (block,
block-late, saving move). El árbol de `defenceGkAI.xml` muestra que la salida a
un balón volado exige:

- que el PT pueda usar las manos (`CheckUseHand`);
- que el punto de recepción esté a ≤ 7 m de su posición;
- que caiga dentro del área (`CheckInPenaltyAreaFlyBallGetPosition`);
- que sea él el más cercano (`CheckMostNearFlyBallGetPosition`);
- que la altura del punto de recepción sea ≥ 2 m (`CheckFlyBallGetPositionY`);
- que nadie lo intercepte antes (`CheckInterceptFlyBallGetPosition`).

`defenceGkAuto.xml` afina el bloqueo con la posición futura del balón en tres
ejes relativos al cuerpo (paralelo, vertical, arriba) y umbrales de 0,4 a 4 m,
más velocidad de balón (10/60/90) y ángulo cuerpo-balón ≤ 60°. La versión de
penal cambia los umbrales (0,9 m lateral, 2,5 m de altura) porque el arquero no
tiene que cubrir un campo abierto.

Rustball ya tiene la geometría (predicción del remate, alcance, estirada), así
que la implementación es un enum de decisión y sus umbrales, no un motor nuevo.

### 8.2 AER-01 · Duelo aéreo como contienda

`pairAnime.json` describe un duelo que se resuelve por **diferencia de
parámetro** (máx. 20), con ajustes distintos para balón alto (0,125) y normal
(0,25), un ajuste por posición (0,2), un margen de primer contacto (10) y dos
ventanas de decisión (90 frames quieto, 50 en movimiento). En Rustball hoy el
más cercano gana el acceso y el rival sólo multiplica la probabilidad si está a
menos de 0,7 m, así que no hay contienda real ni ventaja de posición.

Con el modelo propuesto, el cabezazo deja de ser "quien llega primero" y pasa a
ser "quien llega mejor": un central alto puede ganarle a un delantero chico,
pero un delantero bien posicionado puede compensar la diferencia de físico.

### 8.3 LIN-01 · Control manual de la línea

PES da el control de la línea al humano y lo separa de la táctica:

- sostener el stick mueve la línea adelante/atrás;
- doble toque hacia el arco rival ejecuta la trampa de offside;
- el PT también puede manejar la línea (cursor fijo);
- la cámara detrás del arco invierte el eje;
- se gana GP por usarlo y por provocar un fuera de juego.

Rustball ya intenta la trampa automáticamente cuando la instrucción está
activa y penaliza el error con `trap_broken = 1,5 s`. Falta que el humano pueda
tomar esa decisión, que es justamente donde está la habilidad.

### 8.4 BAL-01 · Presentación de la pelota parada

PES presenta tres capas simultáneas:

1. **Mira y trayectoria:** stick derecho elige altura (rasa/alta) y efecto
   (izquierda/derecha); las ayudas se pueden mostrar u ocultar; un botón las
   fija antes de patear; en el disparo avanzado el stick derecho apunta a las
   cuatro esquinas del arco.
2. **Barra de fuerza:** menos fuerza = más precisión, más fuerza = más
   velocidad; el PT del penal carga igual.
3. **Trayectoria prevista:** se puede visualizar el vuelo antes de patear.

Rustball tiene la mira 2D y la barra de fuerza, pero no altura, efecto,
trayectoria prevista ni prefijado. Los módulos `setplayGuide*` del `dt18`
confirman que PES además cambia la guía según el tipo de jugada y la distancia
del tiro libre.

### 8.5 BAL-02 / BAL-03 · Ejecutores y barrera

PES convierte el tiro libre en un pequeño sistema de piezas: dos lanzadores que
se pueden alinear o separar, un falso lanzador, un toque corto, un pase corto y
la posibilidad de reanudar rápido. En defensa, la barrera puede saltar, salir al
lanzador y el PT se puede recolocar. Rustball tiene un ejecutor por rol y una
barrera estática de tres: la brecha es de interacción, no de simulación.

### 8.6 ARQ-03 · Distribución con pedidos

El PT de PES no reparte en automático: el humano puede elegir receptor, hacerlo
correr, pedirle un pase, un disparo, un despeje o una presión, y además jugar
como un jugador de campo (tomar el PT con dos botones y volver al jugador de
campo con uno). Rustball reparte bien (5 acciones) pero sin intención del
usuario sobre el receptor ni pedidos.

### 8.7 GEN-01 · Atributos del arquero

PES describe seis capacidades del PT (respuesta, pies, atajada, despeje,
reflejos, cobertura) y Rustball tiene dos (reflejos, atajada). Es la fila que
más conecta esta ola con BRE-12 (modelo de atributos) y con BRE-07 (skills).

### 8.8 AER-02 · Atributos del cabezazo

PES separa poderío aéreo, salto, precisión de cabeza y potencia de cabeza.
Rustball calcula todo con altura, físico y definición. Añadir salto y precisión
cambia la selección del córner (`corner_plan` elige por `header_rating`) y la
dispersión del remate.

### 8.9 LIN-02 · Altura y compactación

PES distingue la **posición más retrasada** de la línea (altura) de su
**compactación** (cierre de filas). Rustball sólo tiene altura; `Shape.compact`
existe por situación pero no se puede instruir. Separar las dos perillas hace
que una defensa pueda ser alta y compacta o alta y ancha, que son estados
tácticos distintos.

---

## 9. Desconocidas y límites

- **[?]** Semántica exacta de los campos empaquetados de `gk.o`,
  `ballplayerGk.o`, `trap.o`, `pairAnime.o`, `defence.o`, `defenceMark.o`,
  `defenceCover.o` y `setplayGuide*.o`: se conocen los valores, no el nombre de
  cada campo.
- **[?]** Mapeo altura→parte del cuerpo del control aéreo: los textos lo
  insinúan (pecho/cabeza/volea) pero no hay una tabla confirmada.
- **[?]** Efecto numérico exacto de los atributos de PES en el motor (el texto
  declara la dirección, no la magnitud).
- **[?]** Si PES aplica la excepción de cabeza/pecho a la cesión: es regla de
  FIFA, no se pudo confirmar desde los strings.
- **[?]** Diferencia entre `positionCK_4_1.fox` … `6_3.fox`: se confirmó que son
  XML FOX con `SituationPlayerData`, no la estrategia concreta de cada uno.
- **[I]** Los tiempos de `avoid.json` se interpretan como transición de
  jugadores, no como ventana de decisión.

---

## 10. Hoja de ruta priorizada

| Orden | ID | Detalle | Pri | Por qué ahora |
|---|---|---|---|---|
| 1 | ARQ-01 | Jerarquía de decisión del PT | P1 | Cambia todas las atajadas y habilita ARQ-02/ARQ-06. |
| 2 | AER-01 | Duelo aéreo como contienda | P1 | Afecta centros y córners; habilita AER-02/AER-04. |
| 3 | LIN-01 | Control de línea y trampa | P1 | Da control real en defensa sobre algo que ya existe. |
| 4 | BAL-01 | Mira/trayectoria/efecto/potencia | P1 | Es la presentación de toda la pelota parada. |
| 5 | BAL-02 | Ejecutores y falso lanzador | P1 | Convierte el tiro libre en un sistema. |
| 6 | BAL-03 | Barrera y PT en tiro libre | P1 | Contraparte defensiva de BAL-02. |
| 7 | ARQ-03 | Distribución con pedidos | P1 | El PT pasa de repartidor a jugador. |
| 8 | GEN-01 | Atributos del PT | P1 | Conecta con el modelo de atributos de la ola 4. |
| 9 | AER-02 | Atributos del cabezazo | P1 | Mejora selección y dispersión del remate. |
| 10 | LIN-02 | Altura y compactación | P2 | Perillas tácticas separadas. |
| 11 | ARQ-05 | Saque de arco | P2 | Distancias y orden de equipo. |
| 12 | ARQ-06 | Penal y PT | P2 | Vaselina y timing de estirada. |
| 13 | ARQ-02 | Control manual del cuerpo del PT | P2 | Skill expression en la atajada. |
| 14 | AER-03 | Control en el aire | P2 | Recepción aérea y volea. |
| 15 | AER-04 | Cabezazo dirigido/bajo | P2 | Elección de altura del remate. |
| 16 | LIN-03 | Match-up y coberturas | P2 | Comportamiento defensivo más rico. |
| 17 | LIN-04 | Delanteros vs línea | P2 | Corridas a la espalda con umbrales. |
| 18 | LIN-06 | Presión en grupo y apartar marcador | P2 | Órdenes defensivas en vivo. |
| 19 | BAL-04 | Guías por tipo de ABP | P2 | Mira distinta por distancia. |
| 20 | BAL-05 | Estrategias de córner | P2 | Extiende BRE-05 de la ola 4. |
| 21 | BAL-06 | Córner en corto y control sin balón | P2 | Interacción en la ABP. |
| 22 | GEN-02 | Skills en estas áreas | P2 | Depende de BRE-07. |
| 23 | ARQ-04 | Pulido de cesión/retención | P3 | Regla ya completa. |
| 24 | AER-05 | Volea, chilena, tijera | P3 | Contenido y animación. |
| 25 | LIN-05 | Rating de offside | P3 | Detalle de calificación. |
| 26 | GEN-03 | Charla e instrucciones secundarias | P3 | Profundidad de control. |
| 27 | GEN-04 | Tiempos de reanudación | P3 | Referencia de ritmo. |

---

## 11. Reproducción

```powershell
# 1) Offset exacto de un string en la localización (S)
@'
import struct
p = r"E:\Projects\PES\PES 2017\strings\spa_all.str.dec"
d = open(p, "rb").read()
for needle in ["Control de línea defensiva", "Lanzador secundario", "Disputar un balón aéreo"]:
    nb = needle.encode("utf-8")
    hits = []
    i = d.find(nb)
    while i >= 0 and len(hits) < 4:
        s = d.rfind(b"\x00", 0, i) + 1
        e = d.find(b"\x00", i)
        hits.append((s, d[s:e].decode("utf-8", "replace")[:90]))
        i = d.find(nb, e + 1)
    print(needle, hits)
'@ | python -

# 2) Parámetros de un módulo dt18 por nombre (R\dt18_constant_*.bin.dec)
@'
import struct
p = r"E:\Projects\PES\PES 2017\real_db_dec\dt18_constant_match.bin.dec"
d = open(p, "rb").read()
count, _ = struct.unpack_from("<II", d, 0)
for i in range(count):
    off, size, name_off = struct.unpack_from("<III", d, 8 + i * 12)
    name = d[name_off:d.find(b"\x00", name_off)].decode()
    if name.startswith("setplayGuide") or name in ("gk.o", "goalKick.o", "penaltykick.o"):
        body = d[off:off + size]
        floats = struct.unpack("<%df" % (len(body) // 4), body[:len(body) // 4 * 4])
        print(name, size, [round(v, 3) for v in floats])
'@ | python -

# 3) Extraer el árbol de IA de dt18_win.cpk y leer los JSON/XML citados
#    (usar cualquier extractor CPK v2 del workspace; las rutas internas son
#     common/match/ai/... como se citan en este documento)

# 4) Estado de Rustball (sin ejecutar PES)
cd rustball
rg -n "KeeperChoice|KeeperAction|try_header|header_rating|offside_trap|attempt_offside_trap|SetPieceRole|defensive_line" crates/rb-sim/src
cargo test --workspace
```

---

*Documento de la ola 5 de investigación (`task-102`). Sólo se escribió este
archivo en `docs/`; la instalación de PES y el código no se modificaron.*
