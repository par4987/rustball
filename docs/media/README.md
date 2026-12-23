# Media de Rustball

Capturas PNG del juego y GIFs cortos. Todo el contenido es propio: se genera
desde el binario del juego y no hay assets de terceros.

> **Aviso (22/12/2026):** los **PNG** de esta carpeta se regeneraron desde el
> snapshot actual: muestran el mundo de **938 equipos / 28 140 jugadores / 88
> competiciones** (`cargo run -p rb-app --offline -- demo`). Los **GIF**
> (`demo.gif` y `social/*.gif`) son clips armados sobre una captura anterior y
> todavía pueden mostrar el contador viejo; se rehacen a partir de los PNG
> nuevos.

## Mapeo PNG ← BMP del snapshot

69 imágenes tienen el mismo nombre que su BMP (`<nombre>.bmp` → `<nombre>.png`).
Las cinco restantes usan un alias histórico:

| PNG | BMP del snapshot |
|---|---|
| `celebration.png` | `celebration_opener_group.bmp` |
| `menu_friendly.png` | `friendly.bmp` |
| `menu_lineup.png` | `lineup.bmp` |
| `menu_main.png` | `menu.bmp` |
| `menu_team_select.png` | `team_select.bmp` |

## Cómo se regenera

```powershell
cd rustball
cargo run -p rb-app --offline -- snapshot target\shots_final
```

Los BMP de `target\shots_final` se convierten a PNG con Pillow; `demo.gif` y los
clips de `social/` se arman desde esos cuadros (y desde `motion/` para el
partido). La verificación de que cada GIF abre con `n_frames > 1` también se hace
con Pillow.

Para refrescar las capturas con el mundo actual (938 equipos / 88 competiciones)
se corre el mismo comando y se vuelven a convertir los BMP a PNG/GIF con Pillow.
El comando escribe 239 BMP en la raíz de `target\shots_final` y una secuencia de
40 cuadros en `motion/`.

## Capturas (`docs/media/*.png`)

| Grupo | Archivos |
|---|---|
| Menú y navegación | `menu_main.png`, `menu_friendly.png`, `menu_lineup.png`, `menu_team_select.png`, `menu_transition.png`, `display_menu.png`, `formation.png`, `training.png`, `profile.png`, `settings_coach.png`, `competition.png`, `editor.png`, `custom.png` |
| Previa y carrera | `prematch.png`, `prematch_strategy.png`, `prematch_coach.png`, `prematch_career.png`, `coach_banner.png`, `commentary_subtitles.png` |
| Partido | `match_play.png`, `match_attack.png`, `match_kickoff.png`, `match_late.png`, `camera_broadcast.png`, `moments.png`, `intro.png`, `multiplayer_hud.png`, `referee_card.png`, `replay.png`, `restart_offside.png`, `phase_extra_time.png` |
| HUD | `hud_rules.png`, `hud_warm_clear.png`, `hud_cold_rain.png` |
| Táctica y alineación | `tactics_quick.png`, `tactics_plan.png`, `tactics_plan_roles.png`, `lineup_formation.png`, `lineup_formation_defense.png`, `pause_tactics.png`, `pause_subs_in.png` |
| Playbook | `playbook_library.png`, `playbook_movement.png`, `playbook_assignment.png` |
| Pelota parada y resumen | `setpiece.png`, `setpiece_ui_corner.png`, `setpiece_ui_free_kick.png`, `shootout.png`, `summary.png`, `summary_general.png`, `summary_valoraciones.png` |
| Festejos | `celebration.png`, `celebration_stands.png` |
| Equipaciones | `kits_auto.png`, `kits_clash.png`, `kits_swatches.png`, `kits_referee_manual.png` |
| Controles | `pad_mapping.png` (lista de botones del joystick), `pad_mapping_capture.png` (esperando un botón) |
| 3D | `players3d.png` |
| Modos nuevos | `friendly_rush.png` (amistoso 4v4), `draft_setup.png`, `draft_board.png`, `draft_board_mid.png`, `draft_tournament.png` (draft), `ladder_hub.png`, `ladder_history.png` (escalera), `local_setup.png`, `local_table.png` (torneo local) |

## GIFs

- `demo.gif` — secuencia de 20 cuadros de partido a 1280×720, armada desde
  `target\shots_final\motion`.
- `social/menu.gif`, `social/tactics.gif`, `social/setpiece.gif`,
  `social/celebration.gif` — clips de 480×270 que alternan capturas relacionadas.
- `social/evolution_1.gif` — la secuencia de partido en 480×270.
- `social/draft.gif` — el draft en 480×270: configuración, tablero vacío, tablero a
  medio armar y torneo posterior.

## Vistas de carrera

El comando `snapshot` cubre menús, previa, partido, HUD, tácticas, playbook,
pelota parada, resumen, festejos, equipaciones, 3D y, desde la última ola, las
pantallas de carrera: `career_academy.png` (cantera y desarrollo),
`career_national.png` (selección nacional), `career_market.png` (mercado de
pases) y `career_contracts.png` (contratos), además de `kits_overlay.png` con el
panel de equipaciones sobre un cuadro de partido. Se arman con un estado de
carrera determinista sobre el mundo de ejemplo (ver `snapshot_career` en
`crates/rb-app/src/window_ui.rs:5674`, invocado desde `snapshot` en `:4072`), así
que se regeneran con el mismo comando. Los
modos nuevos (amistoso 4v4, draft, escalera y torneo local) salen del mismo
`snapshot` y viven en la tabla de capturas.
