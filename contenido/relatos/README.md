# Paquete de relatos para Rustball

Contenido original listo para integrar al sistema de relato del partido. **No
se modificó ningún archivo del juego** (`crates/` quedó intacto): todo vive en
`contenido/relatos/`.

## Qué hay

| Archivo | Contenido | Líneas |
|---|---|---:|
| `eventos.json` | Relato en caliente para los 14 `StadiumEvent` actuales | 292 |
| `contexto.json` | Plantillas para las categorías de `NarrativeCategory` y cierres de partido | 190 |
| `extendido.json` | Eventos que el motor ya produce pero hoy no relata, o que piden nombre de jugador | 108 |
| **Total** | | **590** |

- `validar.py`: control de calidad sin dependencias (JSON, placeholders,
  duplicados, cifras crudas, signos y largos).
- `generar_muestras.py`: regenera las muestras de voz con el Piper ya instalado
  en `tools/tts/`.
- `muestras/*.wav`: seis frases del paquete leídas con `es_AR-daniela-high`
  (22.050 Hz, mono, 16 bits).

### Cantidad de variantes por grupo

- **Eventos**: `goal_home` 28, `goal_away` 28, `shot_on_target` 22,
  `shot_off_target` 22, `save` 22, `foul` 20, `penalty` 20, `yellow_card` 20,
  `red_card` 20, `full_time` 20, `offside` 18, `free_kick` 18, `corner` 18,
  `added_time` 16.
- **Contexto**: `momentum` 14, `possession` 14, `roughness` 14,
  `passing_low` 12, `passing_high` 12, `boredom` 12, `cierre_local` 12,
  `cierre_visitante` 12, `cierre_empate` 12, `style_presion` 10,
  `style_posesion` 10, `style_pelotazo` 10, `style_contraataque` 10,
  `tournament_table` 10, `tournament_form` 10, `tournament_round` 8,
  `tournament_streak` 8.
- **Extendido**: `kickoff` 10, `halftime` 10, `substitution` 10,
  `gol_con_autor_local` 10, `gol_con_autor_visitante` 10,
  `amarilla_con_jugador` 10, `woodwork` 8, `penalty_missed` 8, `injury` 8,
  `disallowed_goal` 8, `roja_con_jugador` 8, `gol_en_contra` 8.

## Tono y reglas editoriales

- Relator rioplatense, dinámico y teatral, sin copiar transmisiones reales ni
  frases de locutores conocidos.
- Frases cortas, pensadas para subtítulo y para TTS: 18 a 190 caracteres,
  signos `¡!` y `¿?` balanceados.
- **Nunca cifras crudas**: los números van en palabras. El marcador se inserta
  con `{score}` ya armado ("dos a uno") y los porcentajes con `{pct}`
  ("sesenta y dos por ciento").
- Sin nombres reales de clubes, jugadores ni patrocinadores en el texto base
  (solo placeholders). Los equipos de las muestras de voz, Río Plate y Boca del
  Sur, son ficticios.
- Sin insultos, apuestas ni referencias discriminatorias.
- Cada variante usa solo datos que el evento garantiza: por ejemplo, un remate
  al arco no afirma que fue gol ni que hubo atajada; un córner no adelanta el
  resultado del centro.

## Mapeo con el código actual

### `eventos.json` ↔ `StadiumEvent` (`rb-audio/src/stadium.rs`)

| Clave JSON | Variante de `StadiumEvent` | Placeholders |
|---|---|---|
| `goal_home` | `Goal { home: true }` | `{home}`, `{score}` |
| `goal_away` | `Goal { home: false }` | `{home}`, `{away}`, `{score}` |
| `shot_on_target` | `Shot { on_target: true }` | — |
| `shot_off_target` | `Shot { on_target: false }` | — |
| `save` | `Save` | — |
| `foul` | `Foul` | — |
| `offside` | `Offside` | — |
| `free_kick` | `FreeKick` | — |
| `corner` | `Corner` | — |
| `penalty` | `Penalty` | — |
| `yellow_card` | `Card { red: false }` | — |
| `red_card` | `Card { red: true }` | — |
| `added_time` | `AddedTime` | — |
| `full_time` | `FullTime` | `{home}`, `{away}`, `{score}` |

Hoy `commentary.rs::phrase` rota entre 5 frases fijas con el contador de
eventos. Con este paquete conviene elegir variante con el RNG determinista del
relato y evitar las últimas usadas (el historial actual de 4 textos queda
corto para pools de 16 a 28: al integrar, ampliarlo o usar una permutación
determinista por evento y partido).

### `contexto.json` ↔ `NarrativeCategory` (`rb-audio/src/narrative.rs`)

| Clave JSON | Disparo actual |
|---|---|
| `momentum` | `NarrativeCategory::Momentum` |
| `possession` | `NarrativeCategory::Possession` |
| `passing_low` / `passing_high` | `NarrativeCategory::Passing` (bajo `PASS_ACCURACY_LOW` o ambos sobre `PASS_ACCURACY_HIGH`) |
| `style_presion` / `style_posesion` / `style_pelotazo` / `style_contraataque` | `NarrativeCategory::Style` según `TeamStyle` |
| `tournament_round` | `NarrativeCategory::Tournament` sin forma ni tabla, solo con ronda |
| `tournament_table` | `Tournament` con posición o puntos |
| `tournament_form` | `Tournament` con últimos resultados |
| `tournament_streak` | `Tournament` con racha |
| `roughness` | `NarrativeCategory::Roughness` |
| `boredom` | `NarrativeCategory::Boredom` |
| `cierre_local` / `cierre_visitante` / `cierre_empate` | Ampliación opcional de `FullTime`: elegir según el marcador |

### Contrato de placeholders

| Placeholder | Valor esperado |
|---|---|
| `{home}`, `{away}` | Nombres de local y visitante tal cual figuran en el partido |
| `{name}`, `{rival}` | Equipo protagonista y el otro equipo |
| `{score}` | `scoreline_to_words`: "dos a uno" |
| `{pct}` | `percent_number_to_words`: "sesenta y dos por ciento" |
| `{completed}`, `{attempts}` | `counted`: "doscientos pases", "un pase", "doscientos cuarenta intentos" |
| `{fouls}`, `{cards}`, `{shots}` | `counted`: "catorce faltas", "tres tarjetas", "dos remates" |
| `{home_fouls}`, `{away_fouls}` | `counted` por equipo: "ocho faltas" |
| `{minute}` | `number_to_words`: "veintitrés" |
| `{round}` | Nombre de ronda o fecha: "la fecha cinco" |
| `{round_prefix}` | `""` o `"En la fecha cinco, "` (incluye coma y espacio) |
| `{table_clause}` | Cláusula conjugada: "marcha tercero con diez puntos", "suma diez puntos", "está tercero en la tabla" |
| `{form}` | Últimos resultados **con artículos**: "una victoria, un empate y una derrota" |
| `{streak_clause}` | Cláusula verbal: "viene de tres victorias seguidas", "carga con tres derrotas al hilo" |
| `{team}` | Equipo del evento (extendido) |
| `{player}`, `{scorer}` | Nombre del jugador (extendido) |
| `{player_in}`, `{player_out}` | Nombres del que entra y del que sale (extendido) |

Notas para la integración:

- `{form}` pide artículos ("una victoria, un empate y una derrota"), a
  diferencia del `form_words` actual que devuelve "victoria, empate y derrota";
  es un ajuste chico en el helper al integrar.
- `tournament_*` asume que `round_prefix` ya viene armado; si no hay ronda,
  `round_prefix` es vacío y la plantilla arranca con el nombre del equipo.
- `cierre_*` necesita saber quién ganó; hoy `StadiumEvent::FullTime` no trae el
  resultado, pero `NarrativeContext.scoreline` sí lo tiene.

### `extendido.json` ↔ `MatchEventKind` (`rb-sim/src/events.rs`)

| Clave JSON | Evento del motor | Datos extra necesarios |
|---|---|---|
| `kickoff` | `Kickoff { team }` | — (solo `{home}`, `{away}`) |
| `halftime` | `HalfTime` | — |
| `woodwork` | `Woodwork { team }` | nombre del equipo |
| `penalty_missed` | `PenaltyMiss { team }` | nombre del equipo |
| `substitution` | `Substitution { team, out, in_player }` | nombres de jugadores |
| `injury` | `Injury { team, player, .. }` | nombre del jugador |
| `disallowed_goal` | `GoalDisallowed { team, .. }` | nombre del equipo |
| `gol_con_autor_local` / `gol_con_autor_visitante` | `Goal` / `PenaltyGoal` con `scorer` | nombre del goleador |
| `amarilla_con_jugador` / `roja_con_jugador` | `YellowCard` / `RedCard` | nombre del jugador |
| `gol_en_contra` | `Goal { own_goal: true }` | equipo que la mete y rival |

Para los que necesitan nombre de jugador hay que resolver el `PlayerId` desde
el motor y pasarlo al relato; el `StadiumEvent` actual no lleva nombres. Se
pueden usar como segunda etapa sin romper lo existente.

## Voz: Piper ya disponible

El proyecto ya tiene Piper TTS offline con la voz `es_AR-daniela-high`
(22.050 Hz, CC BY-SA 4.0; ver `tools/tts/README.md`). Las muestras del paquete
se generaron con ese binario y modelo, sin tocar `rb-audio`. Se evaluaron
voces alternativas y hay muestras en `muestras/voces_alt/`; ver
[`VOCES_ALTERNATIVAS.md`](VOCES_ALTERNATIVAS.md).

| Muestra | Duración |
|---|---:|
| `muestras/gol_local.wav` | 3,41 s |
| `muestras/atajada.wav` | 3,09 s |
| `muestras/penal.wav` | 2,44 s |
| `muestras/contexto_momentum.wav` | 4,94 s |
| `muestras/final.wav` | 2,00 s |
| `muestras/cierre_local.wav` | 3,52 s |

## Herramientas evaluadas

| Necesidad | Herramienta | Decisión |
|---|---|---|
| Redacción de variantes | LLM como curador/redactor (este paquete) + `validar.py` | Contenido fijo, revisable y determinista; cero costo en runtime |
| Escalar el borrador de texto | Ollama o llama.cpp con modelos locales (Qwen, Gemma, Llama, Mistral) | Útiles como herramienta de redacción **offline fuera del juego**; no incrustar en runtime por latencia, tamaño, no determinismo y regla de cero dependencias |
| Voz offline | Piper (MIT) + `es_AR-daniela-high` | **Ya integrado** en `rb-audio/src/voice.rs`; se usaron sus modelos para las muestras |
| Voz alternativa | Kokoro-82M (Apache-2.0, CPU) u otras voces Piper (`es_MX-claude-high`, etc.) | Opcionales si se quiere otro timbre; Kokoro sumaría un runtime ONNX o subproceso y revisar licencias de voces |
| Fallback de voz | SAPI de Windows | Ya existe como respaldo en `voice.rs` |
| TTS en la nube (ElevenLabs, Azure, etc.) | — | No encaja con offline/determinismo; solo viable para pre-renderizar audios estáticos revisando términos y licencias |
| Corpus de fútbol | SoccerNet-Caption, SoccerNet-Echoes, MatchTime | En inglés y orientados a video/captioning; no se copió texto. Sirven de referencia conceptual, no de contenido |
| Datos de eventos | StatsBomb open data | útil para estadística realista, no para relato en español |
| Formato | JSON UTF-8 | Legible y compatible con el parser del workspace (`rb-core::json::parse_file`); `rb-audio` hoy no depende de `rb-core`, así que al integrar se agrega la dependencia local o se copian los textos con `include_str!` y un parser mínimo |

## Cómo validar y regenerar

```powershell
python contenido\relatos\validar.py
python contenido\relatos\generar_muestras.py
```

`validar.py` devuelve `OK: 590 lineas en 3 archivos, sin duplicados ni cifras crudas.`
