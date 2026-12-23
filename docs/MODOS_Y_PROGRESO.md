# Modos y progreso

Mapa de los modos offline, el multijugador local y lo que se guarda entre
partidas. Es la vista de juego; la arquitectura de los crates está en
[ARQUITECTURA.md](ARQUITECTURA.md) y el motor en [PARTIDO.md](PARTIDO.md).

## 1. Amistoso y reglas party

El amistoso arma el partido desde la previa (`prematch`) y el Game Plan. Antes
de jugar se eligen los controles y, si se quiere, las **reglas party**
(`crates/rb-ui/src/party.rs`):

| Opción | Valores |
|---|---|
| Serie | al mejor de 1, 3, 5 o 7 partidos |
| Equipos | elegidos a mano o sorteados |
| Offside / faltas / tarjetas / laterales | se pueden desactivar por separado |
| Primero a N goles | sin límite (tiempo completo), 1, 2, 3 o 5 |
| Gol de oro | alargue que termina con el primer gol |
| Balón | preset de física del balón |

La serie lleva la cuenta de victorias con `SeriesState` de `rb-comp` y termina
cuando un lado llega a las victorias necesarias. Las mismas reglas alimentan los
`MatchModifiers` que recibe el motor de `rb-sim`.

Las reglas party valen tanto en el amistoso simulado como en el partido jugable
en ventana: la ventana prepara la serie (y el sorteo de equipos, si está activo)
con `AppState::prepare_friendly_window`, le pasa los `MatchModifiers` al motor y
registra el resultado en la serie con `AppState::finish_friendly_window`. Un
empate no define ganador y la serie no avanza; las lesiones del amistoso nunca
persisten.

## 2. Multijugador local (1 a 4 humanos)

`MAX_HUMAN_SLOTS = 4`. Cada ranura tiene su dispositivo (dos bloques de teclado
y hasta dos gamepads) y su color. Los modos son:

- **1P vs PC**.
- **1v1**.
- **Co-op (2 vs PC)**: dos humanos en el mismo equipo.
- **2v1**: dos humanos juntos contra uno.
- **2v2**: dos humanos por equipo.

La asignación de controles se hace en `ControlsSetup` y se valida contra los
dispositivos disponibles (un 2v2 pide cuatro dispositivos). Además existe el
**fútbol reducido 4v4** (`rush` en `rb-sim`): cancha escalada, cuatro por lado,
sin offside, reinicios rápidos, formación e IA propias.

## 3. Torneo local

Un torneo entre amigos en la misma máquina (`crates/rb-comp/src/local.rs`):

- De **2 a 4 humanos**, cada uno con su equipo; la grilla se completa hasta
  **8 equipos** con IA si se pide `ai_fill`.
- Formatos: **liga**, **eliminación directa** o **grupos + eliminación**.
- Una o dos ruedas (ida y vuelta) en liga, grupos y llave.
- Si una serie de la llave queda empatada se define con penales.
- Las lesiones de los equipos humanos se arrastran durante el torneo: un
  jugador lesionado no juega los partidos siguientes hasta cumplir su baja. El
  parte médico se guarda con el torneo, así al reanudarlo las bajas siguen
  descontándose.
- Se puede guardar y reanudar: el JSON guarda especificación, participantes y
  la temporada interna; tablas y llave se reconstruyen al cargar.
- Mismo mundo + misma semilla ⇒ mismo sorteo y mismo calendario.

## 4. Competiciones

Además de la temporada y de las competiciones personalizadas, el motor resuelve:

- **Draft** (`rb-comp/src/draft.rs`): draft serpentina entre dos mánagers.
- **Series** (`rb-comp/src/series.rs`): al mejor de X.
- **Escalera** (`rb-comp/src/ladder.rs`): ascenso y descenso por divisiones.

## 5. Carrera

Carrera de técnico multi-temporada (`crates/rb-ui/src/career.rs`): una jornada
es una fecha del calendario, el mercado usa el presupuesto del club, el plantel
respeta mínimos y máximos, y la dirigencia fija objetivos con premios.

La **semana de trabajo** (`CareerWeek`, `career_events`) agrega:

- **Decisiones semanales** y charla al plantel con tono y efecto (moral,
  confianza de la dirigencia).
- **Cuerpo técnico** (`CoachingStaff`): bonificaciones de desarrollo, de charla
  y de confianza.
- **Confianza de la dirigencia** acotada, que sube o baja con resultados y
  decisiones.
- **Ofertas de selecciones nacionales**: se aceptan en pretemporada y se
  dirigen en paralelo al club.
- **Entrenamiento individual**: por jugador se elige foco, habilidad,
  intensidad y se respetan cupos (`IndividualTrainingBook`); el plan se aplica
  semana a semana y tiene riesgo de lesión propio.
- **Cantera y retiro**: cada temporada egresa una camada juvenil y los veteranos
  se retiran de forma progresiva; la pantalla de academia de carrera muestra
  ambos movimientos.
- **Mercado con agentes libres de la IA**: al cerrar la temporada la IA libera
  excedentes (`ai_release_surplus`) y ficha libres según necesidad y presupuesto
  (`ai_free_agent_round`), con noticias del mercado. El club del usuario queda
  siempre excluido de esas decisiones automáticas.

### Selecciones

La selección nacional se dirige en paralelo al club (`crates/rb-ui/src/national.rs`
y `rb-data/src/international.rs`):

- **Convocatoria de hasta 23** (`MAX_CALLUP`): convocar, quitar y
  auto-convocar desde la pantalla de selección o desde el editor; los jugadores
  convocados no cambian de club (`Player.team` sigue siendo el club).
- **Ciclo de 4 años**: Mundial, torneos continentales y eliminatorias se
  reparten por año, con ventanas internacionales para no pisar fechas de clubes.
- **Eliminatorias con cupos**: cuando una confederación tiene más selecciones
  que cupos se arma "Eliminatorias [Confederación]" y la fase final se recorta a
  los clasificados; los cupos salen de `InternationalConfig`.
- **Partidos internacionales en carrera**: se juegan con la convocatoria y la
  alineación guardada, con historial y títulos de selección separados de los del
  club; al quitar un convocado su alineación se poda.

Las carreras se guardan en `saves/careers/`.

## 6. Ser leyenda

Modo de carrera de un jugador creado por el usuario (`crates/rb-ui/src/legend.rs`):
progresión, estadísticas, mercado y premios del personaje, con la misma base de
temporadas que la carrera de técnico.

## 7. Entrenamiento y academia

El entrenamiento jugable usa la misma física y los mismos controles que el
partido: manda el `ControlProfile` activo (PES por defecto: flechas, `S` para
pasar, `A` para rematar —mantener carga—, `E` sprint; Clásico: WASD, Espacio,
`J`, Shift), se alterna con `P` y la ayuda en pantalla muestra las teclas del
perfil activo. En el ejercicio del arquero la tecla de remate dispara la
estirada. La escena dibuja sólo el estadio, la cancha y los jugadores que
participan del ejercicio (sin árbitro ni figuras de presentación). La
**academia**
(`crates/rb-ui/src/academy.rs` + `rb_sim::TrainingAcademy`) elige:

| Campo | Opciones |
|---|---|
| Ejercicio | Remate, Tiro libre, Pases, Gambeta, Velocidad, Arquero, Penal, Definición con presión y Arena libre |
| Dificultad | Beginner, Amateur, Regular, Professional, Top Player, Superstar |
| Duración | 30, 60, 90 o 120 segundos (la arena libre no tiene reloj) |

Cada ejercicio tiene umbrales de medalla (bronce/plata/oro) y estrellas. El
resultado se guarda en el perfil local.

## 8. Escenarios

Un escenario es un partido que arranca en un minuto y marcador a medida con un
objetivo (`rb-sim/src/scenario.rs`). El catálogo inicial tiene **10 desafíos**
(`SCENARIO_CATALOG`) con tres criterios de estrellas cada uno, desde remontadas
hasta mantener el arco en cero. Un escenario se puede compartir con un código
corto y pegar en el navegador de escenarios.

## 9. Perfil local

El perfil es único por instalación y vive en `saves/profile.json`
(`crates/rb-ui/src/profile.rs`). Guarda medallas, récords y estadísticas de:

| Actividad | Medallas (bronce/plata/oro) |
|---|---|
| Entrenamiento | 30 / 90 / 200 |
| Amistoso | 1 / 5 / 15 |
| Competición | 1 / 3 / 8 |
| Carrera | 2 / 5 / 12 |
| Leyenda | 2 / 5 / 12 |
| Desafíos | 1 / 5 / 15 |

Además lleva récords por ejercicio, escenario, academia, escalera y series. La carga
es tolerante: si el archivo falta o está corrupto se arranca con un perfil vacío,
y el guardado es atómico (`.tmp` + rename).

## 10. Archivos guardados

Todos cuelgan de `saves/`:

- Mundos y partidas de competición: `<nombre>.json`.
- Carreras: `careers/<nombre>.json`.
- Perfil local: `profile.json`.
- Libro de playbook por equipo: `playbooks.txt`.
- Preferencia de pantalla: `display.json` (`crates/rb-app/src/display.rs:36`,
  `DISPLAY_FILE`); también guarda las preferencias de equipaciones y la
  asistencia del jugador humano.
- Preferencias de audio: `audio.cfg` (`crates/rb-app/src/audio_settings.rs:13`,
  `AUDIO_FILE`).
- Botones del gamepad remapeados: `controls.json`
  (`crates/rb-app/src/controls_config.rs:24`, `CONTROLS_FILE`).
- Modos conectados: `draft.json`, `ladder.json` y `local.json`
  (`crates/rb-ui/src/modes.rs:38-42`).
- Planes de partido: `gameplans.txt` (`crates/rb-ui/src/gameplan.rs:1422`).
- Autoguardado de la consola: `autosave.json` (`crates/rb-app/src/cli.rs:392`).
- Progreso de competición en curso: `seasons/competition_<id>.json`
  (`crates/rb-app/src/window_ui.rs`).
