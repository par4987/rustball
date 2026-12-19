//! Frontend de ventana: dibuja las pantallas de `rb-ui` y corre partidos
//! jugables con control humano sobre el motor de `rb-sim`.

use std::collections::{HashSet, VecDeque};
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rb_audio::{
    AmbienceKind, AudioBus, AudioEngine, CrowdMood, CrowdReaction, MatchOutcome, Scoreline, Sound,
    StadiumEvent, StandVoice, TournamentNarrative,
};
use rb_comp::{Season, SeasonConfig, SeasonMatch};
use rb_core::json::Json;
use rb_core::math::Vec2;
use rb_core::time::GameDate;
use rb_core::weather::Weather;
use rb_data::{CompetitionId, CompetitionKind, CompetitionRules, PlayerId, TeamId, World};
use rb_render::menu as vmenu;
use rb_render::model3d::{goal_frame_mesh, PLAYER_HEIGHT};
use rb_render::{
    apply_camera_fx, apply_edge_aa, apply_edge_aa_in, apply_post, draw_background, draw_ball_trail,
    draw_footer,
    draw_header, draw_hud, draw_hud_modern, draw_lines, draw_match_view, draw_match_view_at,
    draw_match_view_full_without_referee_or_flags, draw_menu, draw_message, draw_overlay,
    draw_panel,
    draw_prompt, draw_weather, text, BallTrailStyle, Camera, CelebrationAnim, CelebrationPlan,
    CelebrationShot, Color, Framebuffer, GamepadButtons, GoalFacts, GoalSituation, HudState,
    InputEvent, Key, MouseButton, PlayerSprite, PostStyle, RefereeLook, StadiumStyle, Theme,
    WeatherStyle, Window,
};
use rb_sim::geometry::{PITCH_LENGTH, PITCH_WIDTH};
use rb_sim::{
    KeeperAction, MatchConfig, MatchEngine, MatchEvent, MatchEventKind, MatchPlayer, MatchScore,
    PlayInstruction, PlayKey, PlayKind, PlayRole, PlayerInput, RestartKind, SetPlay,
};
// La tarjeta del partido no es la tarjeta de los menús (`rb_ui::hub::CardKind`).
use rb_sim::{CardKind as MatchCardKind, CardReason};
use rb_ui::hub::{CardKind, MenuCard};
use rb_ui::main_menu::{
    ControlProfile as MenuControlProfile, Device, HintGroup, MainMenuLayout, ScreenInfo, StatusTone,
};
use rb_ui::{
    Action, AppState, CoachMode, CoachWatcher, Command, FormationHit, FormationInput,
    FormationOutcome, GamePlanBook, GamePlanLayout, GamePlanState, MatchReport, MenuItem, Message,
    PlanField, PlanHit, PlanInput, PlanMenu, PlanOutcome, PlanRow, PlanSource, PlayField,
    PlaybookBook, PlaybookEditor, PlaybookInput, PlaybookOutcome, PlaybookPage, PlaybookRow,
    PromptTarget, RoleField, Screen, TeamField,
};

use crate::assist::AssistSettings;
use crate::formation_screen::FormationScreen;
use crate::input_buffer::{InputBuffer, IntentKind, INPUT_BUFFER_WINDOW};

use crate::controls::{
    action_key_block, numpad_actions, ActionSet, ControlAction, ControlProfile, KeyContext,
    MoveAxes, PadState, TapTracker, NUMPAD_PASS, NUMPAD_SHOOT, NUMPAD_SPRINT,
};
use crate::display::{DisplayConfig, DisplayMenu, DisplayOption};
use crate::hud_rules::{
    added_time_banner, clock_added_time, draw_event_banner, draw_event_feed,
    draw_keeper_hold_warning, draw_penalty_execution, draw_penalty_result,
    draw_set_piece_hud_with_devices, goal_disallowed_reason_label, set_piece_hint, FEED_LIFETIME,
    FEED_LINES,
};
use crate::kit_setup::{KitPreferences, KitRow, PreviewTarget};
use crate::match_wire::{
    apply_commentary_audio, classify_restart, draw_kit_swatches, draw_restart_card, draw_subtitles,
    draw_voice_badge, narrative_context, outcome_for, render_color, restart_stadium_event,
    round_label, sync_referee_kits, CommentarySettings, MatchKitColors, MatchNarrative,
    NarrativeSession, RestartCards, RestartNotice, SubtitleFeed, TeamForm, VoiceStatus,
};
use crate::player_anim::{apply_pose, PoseAnimator, PoseContext};
use crate::player_rig::{celebration_rig, rig_from_context, CelebrationGait};
use crate::scene3d::{Figure3D, Scene3D};
use crate::setpiece_ui::{
    self, SetPieceAction, SetPieceDevices, SetPieceHit, SetPieceRoleView, SetPieceView,
};

/// Fuerza del anti-aliasing de borde que se aplica a las vistas 3D antes del HUD.
///
/// La silueta de los jugadores y el borde del kit son lo que más escalones
/// duros deja el rasterizador por software; 0.6 suaviza sin borronear la
/// textura de la cancha. Se aplica sólo al bloque 3D (nunca encima del texto).
const EDGE_AA: f32 = 0.6;

/// Opciones de lanzamiento de un partido desde los menús.
#[derive(Debug, Clone, Copy)]
struct LaunchOptions {
    /// Bloquea el control a un solo jugador (estilo "Ser leyenda").
    player_lock: bool,
    /// Modo y resolución de pantalla para el panel de estado del menú.
    screen: ScreenInfo,
    /// Fondo de fútbol animado en el menú (se apaga desde Ajustes).
    menu_animation: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            player_lock: false,
            screen: ScreenInfo::default(),
            menu_animation: true,
        }
    }
}

/// Abre la ventana y corre el juego hasta que el usuario salga.
/// `max_frames` sirve para pruebas automáticas (se cierra solo).
pub fn run(world: World, max_frames: Option<u32>) -> io::Result<()> {
    let sound_enabled = world.settings.sound_enabled;
    let music_enabled = world.settings.music_enabled;
    let mut state = AppState::new(world);
    state.lineups = rb_ui::LineupBook::load(&state.save_dir);
    // Perfil local único: se carga al iniciar y se guarda al cerrar o después
    // de cada actividad que lo modifique.
    state.load_profile();
    // Modo y resolución de pantalla: archivo propio de la app. Sin archivo
    // arranca a pantalla completa en 720p (el juego está pensado para jugarse
    // así; F11 lo devuelve a ventana).
    let mut display = DisplayConfig::load(&state.save_dir).unwrap_or_default();
    // Las equipaciones elegidas valen para todos los partidos de esta sesión.
    crate::kit_setup::set_active_preferences(display.kits);
    // El entrenador dinámico del rival se configura en Ajustes y se persiste
    // con la configuración de la app.
    state.coach = display.coach;
    let mut window = Window::open(display.width, display.height, "Rustball · Modo offline")?;
    // RUSTBALL_NO_GPU=1 fuerza el camino por software (para comparar rendimiento).
    if std::env::var("RUSTBALL_NO_GPU").ok().as_deref() != Some("1") {
        window.enable_gpu();
    }
    display.apply(&mut window);
    // El framebuffer lógico es la resolución elegida: la ventana lo escala con
    // aspecto preservado al maximizar o entrar a pantalla completa.
    let mut fb = Framebuffer::new(display.width as usize, display.height as usize);
    let theme = menu_theme();
    let mut prompt_buffer = String::new();
    let mut shift = false;
    let mut frames = 0u32;
    let mut launch = LaunchOptions::default();
    let mut pad_buttons = [GamepadButtons::NONE; 2];
    let mut menu_hits: Vec<MenuHit> = Vec::new();
    let mut display_overlay: Option<DisplayOverlay> = None;
    // Editor de equipaciones del amistoso (overlay propio, tecla F4).
    let mut kits_overlay: Option<crate::kit_setup::KitSetupState> = None;
    let mut kit_hits = crate::kit_setup::KitHits::default();
    // Arrastre del mouse sobre una figura de la vista previa: figura y última x.
    let mut kit_drag: Option<(PreviewTarget, i32)> = None;
    // Los Ajustes del mundo también traen campos de pantalla: se aplican en
    // vivo solo cuando el usuario los cambia (no en el arranque).
    let mut last_settings_display = settings_display_key(&state.world.settings);
    let mut audio = AudioEngine::default();
    audio.set_muted(max_frames.is_some() || !sound_enabled);
    // Opciones de sonido guardadas (volumen y mute por bus): se aplican antes
    // que los ajustes del relato, que mandan sobre el bus de voz.
    let mut audio_config = crate::audio_settings::load(&state.save_dir);
    audio.apply_config(&audio_config);
    // Los ajustes guardados del relato (incluida la voz) valen desde el menú.
    apply_commentary_audio(display.commentary, &mut audio);
    if music_enabled {
        audio.start_menu_music();
    }

    // Smoke opcional: entrar directo a un partido (1 = un jugador, 2 = dos).
    let autoplay = std::env::var("RUSTBALL_AUTOPLAY").ok();
    if matches!(autoplay.as_deref(), Some("1") | Some("2")) {
        let two_player_match = autoplay.as_deref() == Some("2");
        let setup = rb_ui::MultiplayerSetup::new(if two_player_match {
            rb_ui::MatchMode::TwoPlayers
        } else {
            rb_ui::MatchMode::OneVsCpu
        });
        let ids: Vec<TeamId> = state.world.teams.keys().copied().collect();
        if ids.len() >= 2 {
            let rules = CompetitionRules::standard();
            let score = play_match(
                &mut window,
                &mut fb,
                &state.world,
                &state.lineups,
                ids[0],
                ids[1],
                &rules,
                rb_sim::MatchFormat::default(),
                7,
                setup.seats(),
                &setup,
                false,
                state.coach.enabled(CoachMode::Friendly),
                &MatchNarrative::friendly(),
                &mut audio,
            )?;
            state.record_friendly_result(score.home_goals, score.away_goals);
            state.flush_profile();
            return Ok(());
        }
    }

    // Smoke opcional: entrar directo a un entrenamiento.
    if std::env::var("RUSTBALL_TRAINING").ok().as_deref() == Some("1") {
        if let Some(team) = state.world.teams.keys().next().copied() {
            let player_color = kit_color(&state.world, team, false);
            let gk_color = kit_color(&state.world, team, true);
            let engine = run_training_window(
                &mut window,
                &mut fb,
                &state.world,
                team,
                rb_sim::TrainingDrill::Shooting,
                None,
                7,
                &mut audio,
                player_color,
                gk_color,
            )?;
            state.record_training_result(engine.drill.label(), engine.score, engine.successes > 0);
            state.flush_profile();
            return Ok(());
        }
    }

    let started = Instant::now();
    let mut transition = rb_ui::MenuTransition::new(state.screen, 0.0);
    loop {
        frames += 1;
        if max_frames.map(|max| frames > max).unwrap_or(false) {
            break;
        }
        // Reloj de la pantalla: también lo usan las vistas previas de
        // equipaciones para girar (o congelarse al girarlas a mano).
        let now = started.elapsed().as_secs_f32();
        let mut overlay_apply = false;
        for event in window.poll_events() {
            // La pantalla de equipaciones se come los eventos mientras está abierta.
            if let Some(overlay) = &mut kits_overlay {
                match event {
                    InputEvent::Close => window.close(),
                    InputEvent::KeyDown(Key::Up) | InputEvent::KeyDown(Key::W) => {
                        overlay.move_cursor(-1)
                    }
                    InputEvent::KeyDown(Key::Down) | InputEvent::KeyDown(Key::S) => {
                        overlay.move_cursor(1)
                    }
                    // A/D (y Enter/Espacio) recorren las opciones de la fila.
                    InputEvent::KeyDown(Key::A) => overlay.cycle(&state.world, -1),
                    InputEvent::KeyDown(Key::D)
                    | InputEvent::KeyDown(Key::Enter)
                    | InputEvent::KeyDown(Key::Space) => overlay.cycle(&state.world, 1),
                    // Las flechas izquierda/derecha giran la figura activa.
                    InputEvent::KeyDown(Key::Left) => overlay.rotate_active(-15.0, now),
                    InputEvent::KeyDown(Key::Right) => overlay.rotate_active(15.0, now),
                    // Tab recorre las cinco figuras y R las devuelve al giro solo.
                    InputEvent::KeyDown(Key::Tab) => overlay.cycle_preview(1),
                    InputEvent::KeyDown(Key::R) => overlay.resume_auto_all(),
                    InputEvent::KeyDown(Key::Escape)
                    | InputEvent::KeyDown(Key::Backspace)
                    | InputEvent::KeyDown(Key::F4) => {
                        kits_overlay = None;
                        kit_drag = None;
                    }
                    InputEvent::MouseMove { x, y } => {
                        if let Some((target, last_x)) = kit_drag {
                            // Arrastre: cada píxel horizontal gira medio grado.
                            overlay.rotate_preview(target, (x - last_x) as f32 * 0.5, now);
                            kit_drag = Some((target, x));
                        } else if let Some(row) = crate::kit_setup::hit_row(&kit_hits.rows, x, y) {
                            overlay.set_cursor(row);
                        }
                    }
                    InputEvent::MouseDown {
                        button: rb_render::MouseButton::Left,
                        x,
                        y,
                    } => {
                        if let Some(target) =
                            crate::kit_setup::hit_preview(&kit_hits.previews, x, y)
                        {
                            // Clic en una figura: la activa y empieza el arrastre.
                            overlay.set_active_preview(target);
                            kit_drag = Some((target, x));
                        } else if let Some(row) =
                            crate::kit_setup::hit_row(&kit_hits.rows, x, y)
                        {
                            overlay.set_cursor(row);
                            overlay.cycle(&state.world, 1);
                        }
                    }
                    InputEvent::MouseUp { .. } => kit_drag = None,
                    _ => {}
                }
                continue;
            }
            // El menú de pantalla (F10) se come los eventos mientras está abierto.
            if let Some(overlay) = &mut display_overlay {
                match event {
                    InputEvent::Close => window.close(),
                    InputEvent::KeyDown(Key::Up) | InputEvent::KeyDown(Key::W) => {
                        overlay.menu.step(-1)
                    }
                    InputEvent::KeyDown(Key::Down) | InputEvent::KeyDown(Key::S) => {
                        overlay.menu.step(1)
                    }
                    InputEvent::KeyDown(Key::Enter) | InputEvent::KeyDown(Key::Space) => {
                        overlay_apply = true
                    }
                    InputEvent::KeyDown(Key::Escape)
                    | InputEvent::KeyDown(Key::F10)
                    | InputEvent::KeyDown(Key::Backspace) => display_overlay = None,
                    InputEvent::MouseMove { x, y } => {
                        if let Some(index) = overlay_hit_test(&overlay.hits, x, y) {
                            overlay.menu.cursor = index;
                        }
                    }
                    InputEvent::MouseDown {
                        button: rb_render::MouseButton::Left,
                        x,
                        y,
                    } => {
                        if let Some(index) = overlay_hit_test(&overlay.hits, x, y) {
                            overlay.menu.cursor = index;
                            overlay_apply = true;
                        }
                    }
                    _ => {}
                }
                continue;
            }
            match event {
                InputEvent::Close => window.close(),
                // La ventana escala la imagen: el framebuffer lógico no cambia
                // de tamaño al maximizar ni al entrar a pantalla completa.
                InputEvent::Resize { .. } => {}
                InputEvent::KeyDown(Key::Shift) => shift = true,
                InputEvent::KeyUp(Key::Shift) => shift = false,
                // F10: menú de pantalla (modo y resolución). F11/Alt+Enter los
                // maneja la ventana para que funcionen en cualquier pantalla.
                InputEvent::KeyDown(Key::F10) => {
                    display_overlay = Some(DisplayOverlay::open(&display, &window));
                }
                // F4 abre las equipaciones desde la pantalla de amistoso.
                InputEvent::KeyDown(Key::F4) if state.screen == Screen::FriendlySetup => {
                    let (home, away) = friendly_teams(&state);
                    kits_overlay = Some(crate::kit_setup::KitSetupState::new(
                        display.kits,
                        home,
                        away,
                    ));
                    audio.play(Sound::UiSelect);
                }
                InputEvent::MouseMove { x, y } => {
                    if state.pending_prompt.is_none() {
                        if let Some(index) = menu_hit_test(&menu_hits, x, y) {
                            if index < state.menu_items().len() && state.cursor != index {
                                state.set_cursor(index);
                                audio.play(Sound::UiMove);
                            }
                        }
                    }
                }
                InputEvent::MouseDown {
                    button: rb_render::MouseButton::Left,
                    x,
                    y,
                } => {
                    if state.pending_prompt.is_none() {
                        if let Some(index) = menu_hit_test(&menu_hits, x, y) {
                            if index == MENU_SCROLL_UP || index == MENU_SCROLL_DOWN {
                                let steps = 5;
                                for _ in 0..steps {
                                    if index == MENU_SCROLL_UP {
                                        state.cursor_up();
                                    } else {
                                        state.cursor_down();
                                    }
                                }
                                audio.play(Sound::UiMove);
                            } else if index == MENU_OPEN_DISPLAY {
                                // El chip de pantalla del menú principal abre el
                                // mismo overlay que F10.
                                display_overlay = Some(DisplayOverlay::open(&display, &window));
                                audio.play(Sound::UiSelect);
                            } else if index == MENU_OPEN_KITS {
                                // Botón de equipaciones del amistoso.
                                let (home, away) = friendly_teams(&state);
                                kits_overlay = Some(crate::kit_setup::KitSetupState::new(
                                    display.kits,
                                    home,
                                    away,
                                ));
                                audio.play(Sound::UiSelect);
                            } else {
                                state.set_cursor(index);
                                audio.play(Sound::UiSelect);
                                activate_current(
                                    &mut state,
                                    &mut window,
                                    &mut fb,
                                    &theme,
                                    &mut audio,
                                    launch,
                                )?;
                                if music_enabled {
                                    audio.start_menu_music();
                                }
                            }
                        }
                    }
                }
                InputEvent::KeyDown(key) => {
                    let before = state.cursor;
                    if navigate_main_menu(&mut state, &fb, key) {
                        if state.cursor != before {
                            audio.play(Sound::UiMove);
                        }
                        continue;
                    }
                    let cursor_before = state.cursor;
                    handle_key(
                        &mut state,
                        key,
                        shift,
                        &mut prompt_buffer,
                        &mut window,
                        &mut fb,
                        &theme,
                        &mut audio,
                        &mut launch,
                    )?;
                    if state.cursor != cursor_before {
                        audio.play(Sound::UiMove);
                    }
                    // Si se volvió de un partido/entrenamiento, retoma la música.
                    if music_enabled {
                        audio.start_menu_music();
                    }
                }
                _ => {}
            }
        }
        // El perfil se persiste apenas cambia: entrenamiento, partido,
        // escenario, escalera o serie.
        state.flush_profile();
        if !window.is_open() || state.quit_requested {
            break;
        }

        // Las equipaciones editadas se guardan al instante y valen para los
        // próximos partidos (el estado activo lo consulta la resolución de kits).
        if let Some(overlay) = &kits_overlay {
            if overlay.preferences != display.kits {
                display.kits = overlay.preferences;
                let _ = display.save(&state.save_dir);
                crate::kit_setup::set_active_preferences(display.kits);
            }
        }

        // Gamepad en menús: dpad para moverse, A confirmar, B volver.
        let pads = window.poll_gamepads();
        // Sólo se ofrecen los mandos realmente conectados: sin pad, la
        // configuración de controles muestra teclados y un aviso.
        state
            .multiplayer
            .set_gamepads_available([pads[0].is_some(), pads[1].is_some()]);
        if let Some(pad) = pads[0] {
            let previous = pad_buttons[0];
            let buttons = pad.buttons;
            let kits_open = kits_overlay.is_some();
            let edge = if buttons.a && !previous.a {
                Some(Key::Enter)
            } else if buttons.b && !previous.b {
                Some(Key::Escape)
            } else if kits_open && buttons.y && !previous.y {
                // Con las equipaciones abiertas: Y cambia de figura y X vuelve
                // al giro automático.
                Some(Key::Tab)
            } else if kits_open && buttons.x && !previous.x {
                Some(Key::R)
            } else if buttons.dpad_up && !previous.dpad_up {
                Some(Key::Up)
            } else if buttons.dpad_down && !previous.dpad_down {
                Some(Key::Down)
            } else if buttons.dpad_left && !previous.dpad_left {
                Some(Key::Left)
            } else if buttons.dpad_right && !previous.dpad_right {
                Some(Key::Right)
            } else {
                None
            };
            pad_buttons[0] = buttons;
            if let Some(overlay) = &mut kits_overlay {
                // D-pad: arriba/abajo mueve la fila, izquierda/derecha gira la
                // figura activa; A recorre opciones, B cierra, Y cambia figura,
                // X vuelve al giro solo. El stick izquierdo gira de forma
                // continua mientras se lo mantiene.
                let mut close = false;
                match edge {
                    Some(Key::Up) => overlay.move_cursor(-1),
                    Some(Key::Down) => overlay.move_cursor(1),
                    Some(Key::Left) => overlay.rotate_active(-15.0, now),
                    Some(Key::Right) => overlay.rotate_active(15.0, now),
                    Some(Key::Enter) => overlay.cycle(&state.world, 1),
                    Some(Key::Tab) => overlay.cycle_preview(1),
                    Some(Key::R) => overlay.resume_auto_all(),
                    Some(Key::Escape) => close = true,
                    _ => {}
                }
                if !close && pad.left_stick.0.abs() > 0.5 {
                    overlay.rotate_active(pad.left_stick.0 * 3.0, now);
                }
                if close {
                    kits_overlay = None;
                    kit_drag = None;
                }
            } else if let Some(key) = edge {
                if let Some(overlay) = &mut display_overlay {
                    match key {
                        Key::Up => overlay.menu.step(-1),
                        Key::Down => overlay.menu.step(1),
                        Key::Enter => overlay_apply = true,
                        Key::Escape => display_overlay = None,
                        _ => {}
                    }
                } else {
                    let before = state.cursor;
                    if navigate_main_menu(&mut state, &fb, key) {
                        if state.cursor != before {
                            audio.play(Sound::UiMove);
                        }
                    } else {
                        let cursor_before = state.cursor;
                        handle_key(
                            &mut state,
                            key,
                            false,
                            &mut prompt_buffer,
                            &mut window,
                            &mut fb,
                            &theme,
                            &mut audio,
                            &mut launch,
                        )?;
                        if state.cursor != cursor_before {
                            audio.play(Sound::UiMove);
                        }
                        if music_enabled {
                            audio.start_menu_music();
                        }
                    }
                }
            }
        }
        if overlay_apply {
            let audio_changed = apply_display_overlay(
                &mut display_overlay,
                &mut display,
                &mut audio_config,
                &mut window,
                &mut fb,
                &state.save_dir,
            );
            if audio_changed {
                audio.apply_config(&audio_config);
            }
            // F10 también manda al bus de voz: el volumen y el interruptor
            // tienen que sonar, no quedar sólo guardados.
            apply_commentary_audio(display.commentary, &mut audio);
        }
        // F11/Alt+Enter cambian el modo dentro de la ventana: se persiste.
        if window.is_fullscreen() != display.fullscreen {
            display.fullscreen = window.is_fullscreen();
            let _ = display.save(&state.save_dir);
        }
        // Cambiar el entrenador rival desde Ajustes se guarda al instante.
        if state.coach != display.coach {
            display.coach = state.coach;
            let _ = display.save(&state.save_dir);
        }
        // Editar pantalla desde los Ajustes del juego se aplica en vivo.
        let settings_display = settings_display_key(&state.world.settings);
        if settings_display != last_settings_display {
            last_settings_display = settings_display;
            let next = DisplayConfig {
                coach: display.coach,
                menu_animation: display.menu_animation,
                ..DisplayConfig::from_settings(&state.world.settings)
            };
            if next != display {
                display = next;
                fb.resize(display.width as usize, display.height as usize);
                display.apply(&mut window);
                let _ = display.save(&state.save_dir);
            }
        }
        audio.update();
        // Reloj de animación y transición entre pantallas: la entrada se
        // reinicia cada vez que cambia la pantalla.
        launch.screen = ScreenInfo::new(display.fullscreen, display.width, display.height);
        launch.menu_animation = display.menu_animation;
        let _ = transition.update(state.screen, now);
        let motion = rb_render::Motion::entering(now, transition.progress(now, 0.28));
        menu_hits = render_screen(&mut fb, &state, &theme, &prompt_buffer, launch, motion);
        if let Some(overlay) = &mut display_overlay {
            let voice = VoiceStatus::from_audio(&audio);
            let hits = draw_display_overlay(
                &mut fb,
                &theme,
                &overlay.menu,
                &display,
                &audio_config,
                Some(&voice),
            );
            overlay.hits = hits;
        }
        if let Some(overlay) = &kits_overlay {
            let (home, away) = friendly_teams(&state);
            let home_name = team_name(&state.world, home);
            let away_name = team_name(&state.world, away);
            kit_hits = crate::kit_setup::draw_at(
                &mut fb,
                &theme,
                &state.world,
                overlay,
                (&home_name, &away_name),
                now,
            );
        }
        window.present(&fb);
        std::thread::sleep(Duration::from_millis(16));
    }
    state.flush_profile();
    Ok(())
}

// ---------------------------------------------------------------------------
// Entrada de la UI
// ---------------------------------------------------------------------------

/// Eje de navegación del menú principal según la tecla.
fn main_menu_axis(key: Key) -> Option<(isize, isize)> {
    match key {
        Key::Up | Key::W => Some((0, -1)),
        Key::Down | Key::S => Some((0, 1)),
        Key::Left | Key::A => Some((-1, 0)),
        Key::Right | Key::D => Some((1, 0)),
        _ => None,
    }
}

/// En el menú principal la grilla tiene dos columnas: las flechas se mueven en
/// dos ejes en vez de recorrer la lista lineal. Devuelve `true` si consumió la
/// tecla (aunque el cursor no se haya movido).
fn navigate_main_menu(state: &mut AppState, fb: &Framebuffer, key: Key) -> bool {
    if state.screen != Screen::MainMenu || state.pending_prompt.is_some() {
        return false;
    }
    let Some((dx, dy)) = main_menu_axis(key) else {
        return false;
    };
    let cards = rb_ui::cards_from_menu(&state.menu_items());
    let layout = MainMenuLayout::for_size(fb.width() as i32, fb.height() as i32, cards.len());
    layout.step_cursor(state, dx, dy);
    true
}

fn handle_key(
    state: &mut AppState,
    key: Key,
    shift: bool,
    prompt_buffer: &mut String,
    window: &mut Window,
    fb: &mut Framebuffer,
    theme: &Theme,
    audio: &mut AudioEngine,
    launch: &mut LaunchOptions,
) -> io::Result<()> {
    // Entrada de texto de un prompt pendiente.
    if state.pending_prompt.is_some() {
        match key {
            Key::Backspace => {
                prompt_buffer.pop();
            }
            Key::Enter => {
                let value = std::mem::take(prompt_buffer);
                audio.play(Sound::UiSelect);
                let _ = state.submit_prompt(&value);
            }
            Key::Escape => {
                state.cancel_prompt();
                prompt_buffer.clear();
            }
            other => {
                if let Some(c) = key_char(other, shift) {
                    prompt_buffer.push(c);
                }
            }
        }
        return Ok(());
    }

    match key {
        Key::Up | Key::W => state.cursor_up(),
        Key::Down | Key::S => state.cursor_down(),
        Key::Enter | Key::Space => {
            audio.play(Sound::UiSelect);
            activate_current(state, window, fb, theme, audio, *launch)?;
        }
        Key::Backspace | Key::B => state.back(),
        Key::H => state.home(),
        Key::M => audio.set_muted(!audio.is_muted()),
        Key::F2 => state.multiplayer.cycle_mode(),
        Key::F3 => launch.player_lock = !launch.player_lock,
        Key::Escape => {
            if state.screen == Screen::MainMenu {
                state.quit_requested = true;
            } else {
                state.back();
            }
        }
        Key::Q => state.quit_requested = true,
        Key::Num1 => shortcut(state, 0, window, fb, theme, audio, *launch)?,
        Key::Num2 => shortcut(state, 1, window, fb, theme, audio, *launch)?,
        Key::Num3 => shortcut(state, 2, window, fb, theme, audio, *launch)?,
        Key::Num4 => shortcut(state, 3, window, fb, theme, audio, *launch)?,
        Key::Num5 => shortcut(state, 4, window, fb, theme, audio, *launch)?,
        Key::Num6 => shortcut(state, 5, window, fb, theme, audio, *launch)?,
        Key::Num7 => shortcut(state, 6, window, fb, theme, audio, *launch)?,
        Key::Num8 => shortcut(state, 7, window, fb, theme, audio, *launch)?,
        Key::Num9 => shortcut(state, 8, window, fb, theme, audio, *launch)?,
        _ => {}
    }
    Ok(())
}

fn shortcut(
    state: &mut AppState,
    index: usize,
    window: &mut Window,
    fb: &mut Framebuffer,
    theme: &Theme,
    audio: &mut AudioEngine,
    launch: LaunchOptions,
) -> io::Result<()> {
    let count = state.menu_items().len();
    if index < count {
        state.set_cursor(index);
        activate_current(state, window, fb, theme, audio, launch)?;
    }
    Ok(())
}

fn activate_current(
    state: &mut AppState,
    window: &mut Window,
    fb: &mut Framebuffer,
    theme: &Theme,
    audio: &mut AudioEngine,
    launch: LaunchOptions,
) -> io::Result<()> {
    let action = state
        .menu_items()
        .get(state.cursor)
        .map(|item| item.action.clone());
    if let Some(Action::Prompt(PromptTarget::Team(team, TeamField::Formation))) = &action {
        let team = *team;
        if formation_editor(window, fb, &mut state.world, team, theme, audio)? {
            // La alineación guardada era para la formación anterior: se
            // descarta y el próximo uso la recalcula sola.
            state.lineups.remove(team);
            let _ = state.lineups.save(&state.save_dir);
            let team_name = team_name(&state.world, team);
            let formation = state
                .world
                .team(team)
                .map(|team| team.tactics.formation.name.clone())
                .unwrap_or_default();
            state.message = Some(Message::info(format!(
                "formación de {team_name}: {formation}"
            )));
        }
        return Ok(());
    }
    if let Some(Action::Prompt(PromptTarget::Lineup(team))) = &action {
        let team = *team;
        let changed = {
            let world = &mut state.world;
            let lineups = &mut state.lineups;
            lineup_editor(window, fb, world, lineups, team, theme, audio)?
        };
        if changed {
            let _ = state.lineups.save(&state.save_dir);
            let lineup = state.lineup(team);
            let team_name = team_name(&state.world, team);
            state.message = Some(Message::info(format!(
                "alineación de {team_name}: {}",
                lineup.summary(&state.world)
            )));
        }
        return Ok(());
    }
    if let Some(Action::Run(Command::RunTraining(drill))) = &action {
        training_mode(state, window, fb, theme, audio, *drill)?;
        return Ok(());
    }
    if let Some(Action::Run(Command::AdvanceLegendRound)) = &action {
        if play_legend_round(state, window, fb, audio)? {
            return Ok(());
        }
    }
    if let Some(Action::Run(Command::AdvanceCareerRound)) = &action {
        if play_career_round(state, window, fb, theme, audio)? {
            return Ok(());
        }
    }
    if let Some(Action::Run(Command::PlayCompetition(competition))) = action {
        play_competition_mode(state, window, fb, theme, audio, competition)?;
    } else if let Some(Action::Run(Command::PlayFriendly)) = action {
        launch_friendly(state, window, fb, theme, audio, launch)?;
    } else {
        state.activate();
    }
    Ok(())
}

/// Juega en la ventana el partido del club de la leyenda y devuelve el
/// resultado a la carrera. Devuelve false si no hay partido que jugar.
fn play_legend_round(
    state: &mut AppState,
    window: &mut Window,
    fb: &mut Framebuffer,
    audio: &mut AudioEngine,
) -> io::Result<bool> {
    let fixture = state.legend.as_ref().and_then(|legend| {
        legend
            .next_club_fixture()
            .map(|(competition, _, scheduled)| (legend.club, competition, scheduled))
    });
    let Some((club, competition, scheduled)) = fixture else {
        return Ok(false);
    };
    let rules = state
        .world
        .competition(competition)
        .map(|c| c.rules.clone())
        .unwrap_or_else(CompetitionRules::standard);
    let human_side = if scheduled.home == club { 0 } else { 1 };
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    // Contexto de torneo para el relato: ronda, puesto y últimos resultados
    // del club tomados de la carrera de la leyenda.
    let narrative = {
        let legend = state.legend.as_ref().expect("leyenda activa");
        let position = legend.position(&state.world);
        let results: Vec<MatchOutcome> = legend
            .matches
            .iter()
            .filter(|played| played.home == club || played.away == club)
            .map(|played| {
                outcome_for(
                    &rb_comp::MatchResult::new(played.home_goals, played.away_goals),
                    played.home,
                    club,
                )
            })
            .collect();
        let form = TeamForm::from_played((position > 0).then_some(position as u8), None, results);
        let competition_name = state
            .world
            .competition(competition)
            .map(|competition| competition.name.clone())
            .unwrap_or_default();
        MatchNarrative {
            tournament: Some(
                TournamentNarrative::new(round_label(&scheduled)).with_name(competition_name),
            ),
            home_form: if scheduled.home == club {
                form.clone()
            } else {
                TeamForm::default()
            },
            away_form: if scheduled.home == club {
                TeamForm::default()
            } else {
                form
            },
        }
    };
    let score = play_match(
        window,
        fb,
        &state.world,
        &state.lineups,
        scheduled.home,
        scheduled.away,
        &rules,
        rb_sim::MatchFormat::default(),
        seed,
        &[rb_ui::Seat::new(0, human_side)],
        &rb_ui::MultiplayerSetup::default(),
        false,
        state.coach.enabled(CoachMode::Career),
        &narrative,
        audio,
    )?;
    let _ = state.advance_legend_round_with(Some(score.to_result()));
    Ok(true)
}

/// Juega en la ventana el próximo partido del club de la carrera (o de la
/// selección dirigida, en ventana internacional) y aplica el resultado a la
/// fecha. Devuelve false si no hay partido que jugar en la fecha en curso
/// (entonces el comando avanza la jornada simulando).
fn play_career_round(
    state: &mut AppState,
    window: &mut Window,
    fb: &mut Framebuffer,
    theme: &Theme,
    audio: &mut AudioEngine,
) -> io::Result<bool> {
    let fixture = state
        .career
        .as_ref()
        .and_then(|career| career.next_window_fixture());
    let Some((user_team, competition, _, scheduled)) = fixture else {
        return Ok(false);
    };
    let human_side = if scheduled.home == user_team { 0 } else { 1 };
    let rules = {
        let career = state.career.as_ref().expect("carrera activa");
        career_match_rules(&state.world, career, &scheduled)
    };
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    // Contexto del torneo para el relato (ronda, tabla, racha y últimos
    // resultados del equipo en la temporada de la carrera).
    let narrative = {
        let career = state.career.as_ref().expect("carrera activa");
        let competition_name = state
            .world
            .competition(competition)
            .map(|competition| competition.name.clone())
            .unwrap_or_default();
        MatchNarrative::from_season(
            career.season_state(),
            competition,
            scheduled.home,
            scheduled.away,
            round_label(&scheduled),
            competition_name,
        )
    };
    let mut info = PreMatchInfo {
        title: "Previa de la jornada".into(),
        breadcrumb: String::new(),
        context: String::new(),
        home: scheduled.home,
        away: scheduled.away,
        human_side,
        rules,
        seed,
        // Igual que en competición: se puede jugar el partido o simularlo.
        allow_simulate: true,
    };
    info.breadcrumb = {
        let career = state.career.as_ref().expect("carrera activa");
        format!(
            "Carrera · temporada {} · fecha {} · vs {}",
            career.season,
            career.round + 1,
            team_name(&state.world, info.rival_team())
        )
    };
    info.context = if info.human_side() == 0 {
        "LOCAL".into()
    } else {
        "VISITANTE".into()
    };
    let choice = pre_match_screen(
        window,
        fb,
        &state.world,
        &state.lineups,
        &info,
        state.coach.enabled(CoachMode::Career),
        theme,
        audio,
    )?;
    let score = match choice {
        PreMatchChoice::Back => return Ok(true),
        PreMatchChoice::Play => play_match(
            window,
            fb,
            &state.world,
            &state.lineups,
            scheduled.home,
            scheduled.away,
            &info.rules,
            rb_sim::MatchFormat::default(),
            seed,
            &[rb_ui::Seat::new(0, human_side)],
            &rb_ui::MultiplayerSetup::default(),
            false,
            state.coach.enabled(CoachMode::Career),
            &narrative,
            audio,
        )?,
        PreMatchChoice::Simulate(score) => score,
    };
    // La carrera lee el libro de planes al jugar la fecha.
    state.gameplans = GamePlanBook::load(&state.save_dir);
    let _ = state.advance_career_round_with_team(Some((user_team, score.to_result())));
    Ok(true)
}

fn launch_friendly(
    state: &mut AppState,
    window: &mut Window,
    fb: &mut Framebuffer,
    _theme: &Theme,
    audio: &mut AudioEngine,
    launch: LaunchOptions,
) -> io::Result<()> {
    let (Some(home), Some(away)) = (state.friendly_home, state.friendly_away) else {
        state.message = Some(Message::err("elegí local y visitante"));
        return Ok(());
    };
    if home == away {
        state.message = Some(Message::err("local y visitante deben ser distintos"));
        return Ok(());
    }
    let mut rules = CompetitionRules::standard();
    rules.match_minutes = state.world.settings.half_minutes.saturating_mul(2).max(2);
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let setup = state.multiplayer;
    let score = play_match(
        window,
        fb,
        &state.world,
        &state.lineups,
        home,
        away,
        &rules,
        state.friendly_format,
        seed,
        setup.seats(),
        &setup,
        launch.player_lock,
        state.coach.enabled(CoachMode::Friendly),
        &MatchNarrative::friendly(),
        audio,
    )?;
    state.last_match = Some(MatchReport {
        home,
        away,
        home_goals: score.home_goals,
        away_goals: score.away_goals,
        home_penalties: score.home_penalties,
        away_penalties: score.away_penalties,
        from_sim: true,
        seed,
    });
    state.record_friendly_result(score.home_goals, score.away_goals);
    state.navigate(Screen::MatchResult);
    state.message = Some(Message::info("amistoso jugado"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Capturas para QA visual (sin abrir ventana)
// ---------------------------------------------------------------------------

/// Renderiza el menú principal y un frame de partido a BMP en `dir`.
pub fn snapshot(world: World, dir: &str) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let theme = menu_theme();
    let mut state = AppState::new(world.clone());
    let menu_launch = LaunchOptions {
        screen: ScreenInfo::new(true, 1280, 720),
        ..LaunchOptions::default()
    };
    let mut fb = Framebuffer::new(1280, 720);
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        menu_launch,
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/menu.bmp"))?;
    // Foco en otra tarjeta: el héroe y la tarjeta cambian con la selección.
    state.set_cursor(3);
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        menu_launch,
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/menu_focus.bmp"))?;
    state.set_cursor(0);
    // Modo ventana: el panel de estado muestra el modo y la resolución reales.
    let windowed = LaunchOptions {
        screen: ScreenInfo::new(false, 1280, 720),
        ..LaunchOptions::default()
    };
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        windowed,
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/menu_windowed.bmp"))?;
    // Ventana angosta: una sola columna de tarjetas y pie en dos filas.
    let mut compact = Framebuffer::new(800, 600);
    let _ = render_screen(
        &mut compact,
        &state,
        &theme,
        "",
        LaunchOptions::default(),
        rb_render::Motion::settled(),
    );
    write_bmp(&compact, &format!("{dir}/menu_compact.bmp"))?;
    // Cuadro a mitad de la transición de entrada: evidencia de la animación
    // de aparición (las capturas normales usan el estado ya asentado).
    let mut transition_fb = Framebuffer::new(1280, 720);
    let _ = render_screen(
        &mut transition_fb,
        &state,
        &theme,
        "",
        menu_launch,
        rb_render::Motion::entering(0.9, 0.55),
    );
    write_bmp(&transition_fb, &format!("{dir}/menu_transition.bmp"))?;

    // Fondo de fútbol animado: un cuadro por escena, uno en plena transición
    // entre escenas y el mismo menú con la animación apagada desde Ajustes.
    for (name, time) in [
        ("menu_match_counter", 6.0f32),
        ("menu_match_free_kick", 18.0),
        ("menu_match_penalty", 30.0),
        ("menu_match_transition", 12.7),
    ] {
        let _ = render_screen(
            &mut fb,
            &state,
            &theme,
            "",
            menu_launch,
            rb_render::Motion::at(time),
        );
        write_bmp(&fb, &format!("{dir}/{name}.bmp"))?;
    }
    let static_launch = LaunchOptions {
        menu_animation: false,
        ..menu_launch
    };
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        static_launch,
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/menu_static.bmp"))?;

    // Menú de pantalla (F10): modo y resoluciones típicas del monitor.
    let display = DisplayConfig {
        fullscreen: true,
        width: 1280,
        height: 720,
        ..DisplayConfig::default()
    };
    let native = (1920, 1080);
    let mut display_menu = DisplayMenu::new(
        &display,
        &[(1920, 1080), (1600, 900), (1366, 768), (1280, 720)],
        native,
    );
    let audio_config = rb_audio::AudioConfig::default();
    let _ = draw_display_overlay(
        &mut fb,
        &theme,
        &display_menu,
        &display,
        &audio_config,
        None,
    );
    write_bmp(&fb, &format!("{dir}/display_menu.bmp"))?;
    // Con el cursor sobre la opción del fondo animado: así se ve el ajuste
    // que prende o apaga la escena de fútbol del menú.
    if let Some(index) = display_menu
        .options
        .iter()
        .position(|option| *option == DisplayOption::MenuAnimation)
    {
        display_menu.cursor = index;
        let _ = draw_display_overlay(
            &mut fb,
            &theme,
            &display_menu,
            &display,
            &audio_config,
            None,
        );
        write_bmp(&fb, &format!("{dir}/display_menu_animation.bmp"))?;
    }
    // El mismo cuadro 16:9 escalado a una ventana 4:3 (letterbox) y a 1080p
    // (sin barras): el aspecto se preserva y las barras quedan negras.
    let mut letterbox = Framebuffer::new(1024, 768);
    rb_render::scale_into(&mut letterbox, &fb);
    write_bmp(&letterbox, &format!("{dir}/display_letterbox.bmp"))?;
    let mut fullscreen = Framebuffer::new(1920, 1080);
    rb_render::scale_into(&mut fullscreen, &fb);
    write_bmp(&fullscreen, &format!("{dir}/display_fullscreen.bmp"))?;

    // Pantalla de amistoso (pre-partido estilo PES).
    let mut world_ids: Vec<TeamId> = world.teams.keys().copied().collect();
    world_ids.sort();
    if world_ids.len() >= 2 {
        state.friendly_home = Some(world_ids[0]);
        state.friendly_away = Some(world_ids[1]);
    }
    state.navigate(Screen::FriendlySetup);
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        LaunchOptions::default(),
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/friendly.bmp"))?;
    // Modos conectados: amistoso 4v4, draft, escalera y torneo local.
    snapshot_connected_modes(&mut fb, &mut state, &theme, dir)?;

    // Pantalla de equipaciones: automática, árbitro manual y un choque de
    // colores a propósito (la validación se ve en rojo).
    {
        let (home, away) = friendly_teams(&state);
        let home_name = team_name(&state.world, home);
        let away_name = team_name(&state.world, away);
        let setups = [
            ("kits_auto", KitPreferences::default(), KitRow::HomeField),
            (
                "kits_referee_manual",
                KitPreferences {
                    referee_mode: crate::kit_setup::RefereeMode::Manual,
                    ..KitPreferences::default()
                },
                KitRow::RefereeColor,
            ),
            (
                "kits_clash",
                KitPreferences {
                    home_field: Some(rb_ui::Rgb::RED),
                    away_field: Some(rb_ui::Rgb::RED),
                    ..KitPreferences::default()
                },
                KitRow::AwayField,
            ),
        ];
        for (name, preferences, cursor) in setups {
            let mut kit_state = crate::kit_setup::KitSetupState::new(preferences, home, away);
            kit_state.set_cursor(cursor);
            let _ = crate::kit_setup::draw_at(
                &mut fb,
                &theme,
                &state.world,
                &kit_state,
                (&home_name, &away_name),
                1.1,
            );
            write_bmp(&fb, &format!("{dir}/{name}.bmp"))?;
        }
    }

    // Controles multijugador: 2v2 con dos teclados y dos gamepads.
    state.navigate(Screen::ControlsSetup);
    state.multiplayer.set_mode(rb_ui::MatchMode::TwoVsTwo);
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        LaunchOptions::default(),
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/controls_multiplayer.bmp"))?;
    // Sin mando detectado no se ofrece gamepad: el modo 2v2 baja a 1v1 y la
    // pantalla avisa que sólo hay teclados.
    state.multiplayer.set_gamepads_available([false, false]);
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        LaunchOptions::default(),
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/controls_no_gamepad.bmp"))?;
    state.multiplayer = rb_ui::MultiplayerSetup::default();
    state.back();

    // Selector de equipos dentro del flujo del juego.
    state.set_cursor(0);
    state.activate();
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        LaunchOptions::default(),
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/team_select.bmp"))?;
    state.back();

    // Selector de equipos jerárquico (país -> división -> equipo).
    let ids: Vec<TeamId> = world.teams.keys().copied().collect();
    let mut path = rb_ui::TeamPickerPath::new();
    let rows = team_pick_rows(&world, &ids, &path);
    let _ = render_team_picker(&mut fb, &world, &rows, 0, "Elegí tu equipo", &theme);
    write_bmp(&fb, &format!("{dir}/team_picker_country.bmp"))?;
    let first = rows.first().cloned();
    if let Some(TeamPickRow::Country { scope, .. }) = first {
        path.enter_scope(scope);
        let rows = team_pick_rows(&world, &ids, &path);
        let subtitle = format!("Elegí tu equipo › {}", path.breadcrumb());
        let _ = render_team_picker(&mut fb, &world, &rows, 0, &subtitle, &theme);
        write_bmp(&fb, &format!("{dir}/team_picker_division.bmp"))?;
        let first = rows.first().cloned();
        if let Some(TeamPickRow::Division { name, .. }) = first {
            path.enter_division(name);
            let rows = team_pick_rows(&world, &ids, &path);
            let subtitle = format!("Elegí tu equipo › {}", path.breadcrumb());
            let _ = render_team_picker(&mut fb, &world, &rows, 0, &subtitle, &theme);
            write_bmp(&fb, &format!("{dir}/team_picker_team.bmp"))?;
        }
    }
    if let Some(team) = ids.first().copied() {
        let formation = rb_ui::formation_of(&world, team);
        let lineup = rb_ui::Lineup::auto(&world, team, &formation);
        let kit = kit_color(&world, team, false);
        let _ = render_lineup_editor(
            &mut fb,
            &world,
            team,
            &formation,
            rb_data::FormationContext::Kickoff,
            &lineup,
            LineupFocus::Pitch,
            0,
            0,
            None,
            None,
            kit,
            &theme,
            None,
        );
        write_bmp(&fb, &format!("{dir}/lineup.bmp"))?;
        // El once inicial unificado en modo formación: pestañas de contexto,
        // puesto elegido y ficha del jugador debajo de la cancha.
        for (name, context, slot) in [
            (
                "lineup_formation",
                rb_data::FormationContext::WithBall,
                6usize,
            ),
            (
                "lineup_formation_defense",
                rb_data::FormationContext::WithoutBall,
                4,
            ),
        ] {
            let mut display = formation.clone();
            let context_slots = display.context_slots(context).to_vec();
            display.slots = context_slots;
            let _ = render_lineup_editor(
                &mut fb,
                &world,
                team,
                &display,
                context,
                &lineup,
                LineupFocus::Formation,
                slot,
                0,
                None,
                None,
                kit,
                &theme,
                None,
            );
            write_bmp(&fb, &format!("{dir}/{name}.bmp"))?;
        }
    }

    // Pantallas del editor para QA visual.
    if let Some(team) = world.teams.keys().next().copied() {
        state.selected_team = Some(team);
        state.navigate(Screen::TeamEditor);
        let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        LaunchOptions::default(),
        rb_render::Motion::settled(),
    );
        write_bmp(&fb, &format!("{dir}/editor.bmp"))?;
    }
    if let Some(competition) = world.competitions.keys().next().copied() {
        state.selected_competition = Some(competition);
        state.navigate(Screen::CompetitionRules);
        let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        LaunchOptions::default(),
        rb_render::Motion::settled(),
    );
        write_bmp(&fb, &format!("{dir}/competition.bmp"))?;
    }
    state.navigate(Screen::CustomCompetitionEditor);
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        LaunchOptions::default(),
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/custom.bmp"))?;

    // Ajustes: campos del mundo + entrenador dinámico del rival por modo.
    state.navigate(Screen::Settings);
    state.coach.toggle(rb_ui::CoachMode::Friendly);
    let _ = render_screen(
        &mut fb,
        &state,
        &theme,
        "",
        LaunchOptions::default(),
        rb_render::Motion::settled(),
    );
    write_bmp(&fb, &format!("{dir}/settings_coach.bmp"))?;

    // Progreso: perfil local con medallas, récords, estadísticas y barras.
    {
        let mut profile_state = AppState::new(world.clone());
        for (goals_for, goals_against) in [(3u8, 0u8), (1, 1), (0, 2), (2, 1), (4, 3)] {
            profile_state.record_friendly_result(goals_for, goals_against);
        }
        for (drill, points, success) in [
            ("Remate", 46u32, true),
            ("Remate", 18, false),
            ("Pases", 38, true),
            ("Gambeta", 27, true),
        ] {
            profile_state.record_training_result(drill, points, success);
        }
        profile_state.record_scenario_result("Liga Nacional de Ejemplo", 20, true);
        profile_state.record_scenario_result("Copa de Ejemplo", 12, true);
        profile_state.record_ladder_result(2, 2, 1, false);
        profile_state.record_series_result(2, 24, 15, 1);
        profile_state.navigate(Screen::Profile);
        let _ = render_screen(
            &mut fb,
            &profile_state,
            &theme,
            "",
            LaunchOptions::default(),
            rb_render::Motion::settled(),
        );
        write_bmp(&fb, &format!("{dir}/profile.bmp"))?;
        // Confirmación del borrado del progreso (prompt de texto).
        let _ = profile_state.begin_prompt(rb_ui::PromptTarget::ProfileReset);
        let _ = render_screen(
            &mut fb,
            &profile_state,
            &theme,
            "",
            LaunchOptions::default(),
            rb_render::Motion::settled(),
        );
        write_bmp(&fb, &format!("{dir}/profile_prompt.bmp"))?;
    }

    // Editor visual de formación: tres contextos, con "con pelota" editado
    // para que la captura muestre la pestaña marcada y el token movido.
    if let Some(team) = world.teams.values().next() {
        let kit = Color::from_hex(&team.colors.primary).unwrap_or(theme.accent);
        let mut formation_fb = Framebuffer::new(1280, 720);
        let mut screen = FormationScreen::for_team(&world, team.id, 1280, 720);
        screen.set_context(rb_data::FormationContext::WithBall);
        screen.input(FormationInput::Right);
        render_formation_editor(&mut formation_fb, &screen, &team.name, kit, &theme);
        write_bmp(&formation_fb, &format!("{dir}/formation.bmp"))?;
    }

    // Entrenamiento jugable.
    if let Some(team) = world.teams.keys().next().copied() {
        let mut training =
            rb_sim::TrainingEngine::new(&world, team, rb_sim::TrainingDrill::Shooting, None, 3);
        for _ in 0..120 {
            training.step(1.0 / 60.0, PlayerInput::default());
        }
        let mut training_fb = Framebuffer::new(1280, 720);
        let mut training_animator = PoseAnimator::new();
        render_training(
            &mut training_fb,
            &training,
            kit_color(&world, team, false),
            kit_color(&world, team, true),
            0.0,
            &mut training_animator,
            0.0,
            None,
        );
        write_bmp(&training_fb, &format!("{dir}/training.bmp"))?;
    }

    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    // Para QA, usar equipos con plantel completo.
    ids.sort_by_key(|id| std::cmp::Reverse(world.players_of(*id).len()));
    if ids.len() >= 2 {
        // Camisetas sin choque: todas las capturas del partido usan los
        // colores que rb-ui resuelve para estos dos equipos.
        let kit_colors = MatchKitColors::for_match(&world, ids[0], ids[1]);
        let home_color = kit_colors.home;
        let away_color = kit_colors.away;
        let home_gk = kit_colors.home_goalkeeper;
        let away_gk = kit_colors.away_goalkeeper;
        let config = MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: 7,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_human_team(Some(0));
        engine.set_time_scale(20.0);
        engine.set_weather(Weather::Rain);
        // Las capturas dibujan los kits que resolvió rb-ui: el árbitro se
        // elige contra esos cuatro colores, no contra los titulares crudos.
        sync_referee_kits(&mut engine, &kit_colors);
        let mut match_fb = Framebuffer::new(1280, 720);
        // Varios momentos del partido para QA visual.
        let mut elapsed = 0usize;
        for (name, frames) in [
            ("match_kickoff", 0usize),
            ("match_play", 120),
            ("match_attack", 240),
            ("match_late", 480),
            ("match", 900),
        ] {
            for _ in 0..frames {
                engine.step(1.0 / 60.0);
            }
            elapsed += frames;
            let mut animator = PoseAnimator::new();
            // Captura estática: se asienta la zancada unos cuadros para que la
            // pose no salga en el instante inicial.
            warm_up_animator(&mut animator, &engine, 45);
            render_match(
                &mut match_fb,
                &engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                kit_colors,
                CameraMode::Broadcast,
                world.settings.camera_height,
                engine.ball.pos,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                elapsed as f32 * 0.6,
                &[],
                &mut animator,
                1.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            write_bmp(&match_fb, &format!("{dir}/{name}.bmp"))?;
        }

        // Un mismo momento del partido visto con cada cámara, para comparar
        // encuadres (jugadores en pantalla, horizonte, cancha visible).
        // La última captura es una transición a mitad de camino entre dos
        // cámaras: evidencia de que el cambio de plano se funde.
        // En pelota parada el encuadre dedicado tapa las diferencias entre
        // cámaras: se avanza hasta que el juego esté abierto.
        for _ in 0..600 {
            if engine.set_piece_kind().is_none() {
                break;
            }
            engine.step(1.0 / 60.0);
        }
        let mut shots: Vec<(String, CameraShot)> = CameraMode::ALL
            .iter()
            .map(|mode| (format!("camera_{}", mode.slug()), CameraShot::new(*mode)))
            .collect();
        let mut blend = CameraShot::switching(CameraMode::Broadcast, CameraMode::Blimp);
        blend.update(CameraShot::DURATION * 0.5);
        shots.push(("camera_transition".to_string(), blend));
        for (name, shot) in shots {
            let mut animator = PoseAnimator::new();
            warm_up_animator(&mut animator, &engine, 45);
            render_match(
                &mut match_fb,
                &engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                kit_colors,
                shot,
                world.settings.camera_height,
                engine.ball.pos,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                elapsed as f32 * 0.6,
                &[],
                &mut animator,
                1.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            write_bmp(&match_fb, &format!("{dir}/{name}.bmp"))?;
        }
        // Amonestado: el estado de la tarjeta vive en la placa del nombre y en
        // el HUD (y en el aviso breve del momento), no como tarjeta flotante
        // permanente sobre la cabeza.
        if let Some(player) = engine.teams[0]
            .players
            .iter_mut()
            .find(|player| player.on_pitch && !player.sent_off)
        {
            player.yellow_cards = 1;
        }
        let mut booked_animator = PoseAnimator::new();
        warm_up_animator(&mut booked_animator, &engine, 45);
        render_match(
            &mut match_fb,
            &engine,
            &engine.teams[0].name,
            &engine.teams[1].name,
            kit_colors,
            CameraMode::Broadcast,
            world.settings.camera_height,
            engine.ball.pos,
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
            elapsed as f32 * 0.6,
            &[],
            &mut booked_animator,
            1.0 / 60.0,
            0.0,
            0.0,
            None,
        );
        write_bmp(&match_fb, &format!("{dir}/match_booked.bmp"))?;

        // Banco de suplentes: la estructura de banda no puede tapar la cancha
        // en ninguna cámara. Se repite el cuadro con el foco sobre el banco y
        // la altura de cámara al mínimo (el peor caso: ojo casi a ras de la
        // estructura).
        for mode in CameraMode::ALL {
            let mut animator = PoseAnimator::new();
            warm_up_animator(&mut animator, &engine, 45);
            render_match(
                &mut match_fb,
                &engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                kit_colors,
                mode,
                6.0,
                Vec2::new(39.5, PITCH_WIDTH * 0.5),
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                elapsed as f32 * 0.6,
                &[],
                &mut animator,
                1.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            write_bmp(
                &match_fb,
                &format!("{dir}/bench_camera_{}.bmp", mode.slug()),
            )?;
        }

        // Primer plano del árbitro: mismo cuadro del partido con la cámara
        // centrada en él, para revisar de cerca la figura, el kit y la postura.
        let mut referee_animator = PoseAnimator::new();
        warm_up_animator(&mut referee_animator, &engine, 45);
        render_match(
            &mut match_fb,
            &engine,
            &engine.teams[0].name,
            &engine.teams[1].name,
            kit_colors,
            CameraMode::Close,
            world.settings.camera_height,
            engine.referee_position().0,
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
            elapsed as f32 * 0.6,
            &[],
            &mut referee_animator,
            1.0 / 60.0,
            0.0,
            0.0,
            None,
        );
        write_bmp(&match_fb, &format!("{dir}/referee.bmp"))?;

        // Árbitro mostrando una tarjeta sobre el mismo cuadro: la figura
        // humana sigue leyéndose como árbitro cuando levanta la amarilla.
        draw_referee_card(
            &mut match_fb,
            &match_camera(
                CameraMode::Close,
                engine.referee_position().0,
                world.settings.camera_height,
            ),
            &engine,
            rb_render::CardKind::Yellow.color(),
            0.85,
        );
        write_bmp(&match_fb, &format!("{dir}/referee_card.bmp"))?;

        // Primer plano del árbitro: indumentaria y postura de cerca.
        let mut closeup_animator = PoseAnimator::new();
        warm_up_referee(&mut closeup_animator, &engine, 45);
        render_referee_closeup(&mut match_fb, &engine, &mut closeup_animator, 1.0 / 60.0);
        write_bmp(&match_fb, &format!("{dir}/referee_closeup.bmp"))?;

        // Pantalla de estrategia: panel rápido de pausa y Game Plan completo
        // (con y sin el menú de roles de balón parado abierto).
        let mut tactics_fb = Framebuffer::new(1280, 720);
        let mut pause_menu = PauseMenu::new();
        pause_menu.view = PauseView::Tactics;
        draw_pause_menu(
            &mut tactics_fb,
            &engine,
            &pause_menu,
            &theme,
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
        );
        write_bmp(&tactics_fb, &format!("{dir}/tactics_quick.bmp"))?;

        pause_menu.open_plan(&engine);
        if let Some(plan) = pause_menu.plan.as_mut() {
            plan.select_player(6);
            plan.focus_on_row(PlanRow::Duty);
        }
        draw_pause_menu(
            &mut tactics_fb,
            &engine,
            &pause_menu,
            &theme,
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
        );
        write_bmp(&tactics_fb, &format!("{dir}/tactics_plan.bmp"))?;

        if let Some(plan) = pause_menu.plan.as_mut() {
            plan.menu = Some(PlanMenu::CornerRole);
            plan.menu_cursor = 2;
        }
        draw_pause_menu(
            &mut tactics_fb,
            &engine,
            &pause_menu,
            &theme,
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
        );
        write_bmp(&tactics_fb, &format!("{dir}/tactics_plan_roles.bmp"))?;

        // Menú de pausa dibujado encima del cuadro del partido, como se ve en
        // juego: la capa de ventana recorta las mallas 3D a este panel
        // (`match_overlay_rects`). Se capturan todas las páginas del menú.
        {
            let mut pause_animator = PoseAnimator::new();
            warm_up_animator(&mut pause_animator, &engine, 45);
            render_match(
                &mut match_fb,
                &engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                kit_colors,
                CameraMode::Broadcast,
                world.settings.camera_height,
                engine.ball.pos,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                elapsed as f32 * 0.6,
                &[],
                &mut pause_animator,
                1.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            let team = engine.human_team_slot(0).unwrap_or(0);
            let out = engine.teams[team]
                .players
                .iter()
                .position(|player| player.on_pitch && !player.sent_off)
                .unwrap_or(0);
            let mut pause_menu = PauseMenu::new();
            pause_menu.attach_positions(&world, &engine);
            let bench = engine.teams[team].bench_indices();
            let keeper_row = bench
                .iter()
                .position(|index| engine.teams[team].players[*index].is_goalkeeper());
            let field_out = engine.teams[team]
                .players
                .iter()
                .position(|player| {
                    player.on_pitch && !player.sent_off && !player.is_goalkeeper()
                })
                .unwrap_or(out);
            let mut pages = vec![
                ("pause_main", PauseView::Main, 0usize),
                ("pause_subs_out", PauseView::SubsOut, 0),
                ("pause_subs_in", PauseView::SubsIn { out }, 0),
                ("pause_lineup", PauseView::Lineup, 0),
                ("pause_tactics", PauseView::Tactics, 1),
                ("pause_controls", PauseView::Controls, 0),
                ("pause_data", PauseView::Data, 0),
            ];
            // Arquero del banco elegido para reemplazar a un jugador de campo:
            // la captura del aviso de cambio inválido.
            if let Some(row) = keeper_row {
                pages.push((
                    "pause_subs_in_gk",
                    PauseView::SubsIn { out: field_out },
                    row,
                ));
            }
            for (name, view, cursor) in pages {
                pause_menu.view = view;
                pause_menu.cursor = cursor;
                draw_pause_menu(
                    &mut match_fb,
                    &engine,
                    &pause_menu,
                    &theme,
                    ControlProfile::default(),
                    &rb_ui::MultiplayerSetup::default(),
                );
                write_bmp(&match_fb, &format!("{dir}/{name}.bmp"))?;
            }
            // Entretiempo: resumen de datos y charla antes de reanudar, con
            // "Empuje" resaltado y una charla ya elegida.
            let mut halftime_menu = PauseMenu::halftime();
            halftime_menu.cursor = 1;
            halftime_menu.talk = Some(crate::match_data::TeamTalk::Push);
            draw_pause_menu(
                &mut match_fb,
                &engine,
                &halftime_menu,
                &theme,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
            );
            write_bmp(&match_fb, &format!("{dir}/halftime.bmp"))?;
        }

        // Previa del partido: resumen táctico del rival, plan de cada equipo y
        // la estrategia abierta desde la previa (mismo dibujo, otro origen).
        let mut preview_engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 5,
            },
        );
        preview_engine.set_human_team(Some(0));
        let mut preview_menu = PauseMenu::new();
        let sources = rb_ui::apply_match_plans(
            &mut preview_engine,
            &world,
            &preview_menu.plan_book,
            &[ids[0]],
        );
        let mut preview_info = PreMatchInfo {
            title: "Previa del partido".into(),
            breadcrumb: format!("Competición · vs {}", preview_engine.teams[1].name),
            context: "LOCAL".into(),
            home: ids[0],
            away: ids[1],
            human_side: 0,
            rules: CompetitionRules::standard(),
            seed: 5,
            allow_simulate: true,
        };
        let _ = draw_pre_match(
            &mut tactics_fb,
            &world,
            &preview_engine,
            &theme,
            &preview_info,
            0,
            sources,
            &pre_match_rows(true),
        );
        write_bmp(&tactics_fb, &format!("{dir}/prematch.bmp"))?;

        preview_menu.open_plan(&preview_engine);
        if let Some(plan) = preview_menu.plan.as_mut() {
            plan.focus_on_row(PlanRow::Field(PlanField::Pressing));
        }
        draw_game_plan_with_origin(
            &mut tactics_fb,
            &preview_engine,
            &preview_menu,
            &theme,
            "PREVIA",
        );
        write_bmp(&tactics_fb, &format!("{dir}/prematch_strategy.bmp"))?;

        // Variante de carrera: misma previa con el contexto del modo carrera.
        preview_info.title = "Previa de la jornada".into();
        preview_info.breadcrumb = format!("Carrera · temporada {} · fecha 1", world.meta.season);
        preview_info.context = "TU EQUIPO".into();
        let _ = draw_pre_match(
            &mut tactics_fb,
            &world,
            &preview_engine,
            &theme,
            &preview_info,
            1,
            sources,
            &pre_match_rows(false),
        );
        write_bmp(&tactics_fb, &format!("{dir}/prematch_career.bmp"))?;

        // Entrenador dinámico: la previa con el DT del rival enganchado sobre el
        // plan que ya jugaba el equipo.
        let coach_sources = rb_ui::apply_match_plans(
            &mut preview_engine,
            &world,
            &preview_menu.plan_book,
            &[ids[0]],
        );
        rb_ui::attach_coach_to_opponents(&mut preview_engine, &world, &[ids[0]]);
        preview_info.title = "Previa del partido".into();
        preview_info.breadcrumb = format!("Competición · vs {}", preview_engine.teams[1].name);
        preview_info.context = "LOCAL".into();
        let _ = draw_pre_match(
            &mut tactics_fb,
            &world,
            &preview_engine,
            &theme,
            &preview_info,
            2,
            coach_sources,
            &pre_match_rows(true),
        );
        write_bmp(&tactics_fb, &format!("{dir}/prematch_coach.bmp"))?;

        // Cartel de un ajuste: el rival va perdiendo al 81' y el DT manda todo
        // al ataque. Se dibuja sobre un cuadro real del partido.
        let mut coach_animator = PoseAnimator::new();
        warm_up_animator(&mut coach_animator, &preview_engine, 45);
        preview_engine.teams[1].score = 0;
        preview_engine.teams[0].score = 1;
        preview_engine.clock.elapsed = 81.0 * 60.0;
        if let Some(decision) = preview_engine.force_coach_update(1) {
            let notice = rb_ui::coach_change_text(&decision);
            render_match(
                &mut match_fb,
                &preview_engine,
                &preview_engine.teams[0].name,
                &preview_engine.teams[1].name,
                kit_colors,
                CameraMode::Broadcast,
                world.settings.camera_height,
                preview_engine.ball.pos,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                3.0,
                &[],
                &mut coach_animator,
                1.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            draw_event_banner(&mut match_fb, &notice);
            draw_event_feed(
                &mut match_fb,
                &[
                    (notice.clone(), 0.4),
                    ("Amarilla: J. Pérez".to_string(), 2.0),
                ],
            );
            write_bmp(&match_fb, &format!("{dir}/coach_banner.bmp"))?;
        }

        // Multijugador local: 2v2 con cuatro ranuras humanas y su HUD.
        let mut multi_engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 11,
            },
        );
        let multiplayer = rb_ui::MultiplayerSetup::new(rb_ui::MatchMode::TwoVsTwo);
        for seat in multiplayer.seats() {
            multi_engine.set_human_slot(seat.slot, seat.team, None);
        }
        multi_engine.set_time_scale(20.0);
        for _ in 0..120 {
            multi_engine.step(1.0 / 60.0);
        }
        let mut multi_animator = PoseAnimator::new();
        warm_up_animator(&mut multi_animator, &multi_engine, 45);
        render_match(
            &mut match_fb,
            &multi_engine,
            &multi_engine.teams[0].name,
            &multi_engine.teams[1].name,
            kit_colors,
            CameraMode::Broadcast,
            world.settings.camera_height,
            multi_engine.ball.pos,
            ControlProfile::default(),
            &multiplayer,
            elapsed as f32 * 0.6,
            &[],
            &mut multi_animator,
            1.0 / 60.0,
            0.0,
            0.0,
            None,
        );
        write_bmp(&match_fb, &format!("{dir}/multiplayer_hud.bmp"))?;

        // Secuencia animada corta para la demo (el GIF se arma fuera del juego).
        let motion_dir = format!("{dir}/motion");
        std::fs::create_dir_all(&motion_dir)?;
        // El animador se conserva entre cuadros: la secuencia muestra la
        // marcha avanzando, no una pose reiniciada en cada captura.
        let mut motion_animator = PoseAnimator::new();
        warm_up_animator(&mut motion_animator, &engine, 45);
        for frame in 0..40u32 {
            for _ in 0..3 {
                engine.step(1.0 / 60.0);
            }
            render_match(
                &mut match_fb,
                &engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                kit_colors,
                CameraMode::Broadcast,
                world.settings.camera_height,
                engine.ball.pos,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                frame as f32 * 0.12,
                &[],
                &mut motion_animator,
                3.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            write_bmp(&match_fb, &format!("{motion_dir}/frame_{frame:03}.bmp"))?;
        }

        // Indicadores de reglas en el HUD: el reloj con el tiempo añadido
        // estilo PES, el cartel del 4º árbitro y el feed de eventos nuevos.
        // Se avanza el partido hasta el descuento de la primera mitad para que
        // el reloj ya muestre la indicación.
        let mut guard = 0;
        while engine.clock.elapsed < 45.0 * 60.0 + 1.0 && guard < 20_000 {
            engine.step(1.0 / 60.0);
            guard += 1;
        }
        let mut rules_animator = PoseAnimator::new();
        warm_up_animator(&mut rules_animator, &engine, 45);
        render_match(
            &mut match_fb,
            &engine,
            &engine.teams[0].name,
            &engine.teams[1].name,
            kit_colors,
            CameraMode::Broadcast,
            world.settings.camera_height,
            engine.ball.pos,
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
            elapsed as f32 * 0.6,
            &[],
            &mut rules_animator,
            1.0 / 60.0,
            0.0,
            0.0,
            None,
        );
        let added = engine.added_time_seconds();
        draw_event_banner(&mut match_fb, &added_time_banner(added));
        draw_event_feed(
            &mut match_fb,
            &[
                ("Balón a tierra: NORTE".to_string(), 5.4),
                ("Amarilla: J. Pérez".to_string(), 4.2),
                ("Penal repetido: SUR".to_string(), 3.0),
                ("Gol anulado: SUR (mano)".to_string(), 1.8),
                (added_time_banner(added), 0.3),
            ],
        );
        write_bmp(&match_fb, &format!("{dir}/hud_rules.bmp"))?;

        // Fases del partido en el HUD: 2T en juego (sin el cartel del
        // entretiempo), entretiempo, y el alargue con sus dos descansos
        // (fin del tiempo reglamentario y descanso entre partes) y el reloj
        // con las bases 45 / 90 / 105 / 120.
        let mut phase_engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules {
                    extra_time: true,
                    ..CompetitionRules::standard()
                },
                physics: world.physics,
                seed: 31,
            },
        );
        phase_engine.set_time_scale(20.0);
        // Descuento anunciado de cada mitad: el reloj lo descuenta al pasar de
        // mitad en vez de acumularlo en la siguiente.
        for seconds in [120u16, 180, 60] {
            phase_engine.events.push(MatchEvent {
                minute: 0.0,
                kind: MatchEventKind::AddedTime { seconds },
            });
        }
        let mut phase_animator = PoseAnimator::new();
        for (name, half, elapsed, phase) in [
            (
                "phase_second_half",
                2u8,
                45.0 * 60.0 + 120.0 + 7.0 * 60.0,
                rb_sim::MatchPhase::Playing,
            ),
            (
                "phase_half_time",
                2,
                45.0 * 60.0 + 120.0,
                rb_sim::MatchPhase::HalfTime,
            ),
            (
                "phase_extra_time_break",
                3,
                90.0 * 60.0 + 300.0,
                rb_sim::MatchPhase::ExtraTimeBreak,
            ),
            (
                "phase_extra_time_break_2",
                4,
                105.0 * 60.0 + 360.0,
                rb_sim::MatchPhase::ExtraTimeBreak,
            ),
            (
                "phase_extra_time",
                3,
                90.0 * 60.0 + 300.0 + 10.0 * 60.0,
                rb_sim::MatchPhase::Playing,
            ),
            (
                "phase_extra_time_2",
                4,
                105.0 * 60.0 + 360.0 + 15.0 * 60.0 + 95.0,
                rb_sim::MatchPhase::Playing,
            ),
        ] {
            phase_engine.clock.half = half;
            phase_engine.clock.elapsed = elapsed;
            phase_engine.phase = phase;
            warm_up_animator(&mut phase_animator, &phase_engine, 45);
            render_match(
                &mut match_fb,
                &phase_engine,
                &phase_engine.teams[0].name,
                &phase_engine.teams[1].name,
                kit_colors,
                CameraMode::Broadcast,
                world.settings.camera_height,
                phase_engine.ball.pos,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                0.0,
                &[],
                &mut phase_animator,
                1.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            write_bmp(&match_fb, &format!("{dir}/{name}.bmp"))?;
        }

        // HUD de momentos destacados y velo de transición sobre el mismo cuadro.
        // El cartel grande anuncia la atajada y la barra sólo muestra los
        // momentos anteriores: el mismo evento no se dibuja dos veces y la
        // barra (tres entradas) no se pisa con el cartel.
        // El más nuevo va primero, como en el partido.
        let moments = [
            rb_render::Moment::new(rb_render::MomentKind::Save, "R. Gómez"),
            rb_render::Moment::new(rb_render::MomentKind::Goal, "63' J. Pérez"),
            rb_render::Moment::new(rb_render::MomentKind::Foul, "NORTE"),
            rb_render::Moment::new(rb_render::MomentKind::Offside, "J. Díaz"),
        ];
        let moments_banner =
            Banner::moment(Some(rb_render::MomentKind::Save), "ATAJADA · R. Gómez", 0.5);
        rb_render::draw_moment_banner(
            &mut match_fb,
            rb_render::MomentKind::Save,
            "ATAJADA · R. Gómez",
            0.5,
        );
        let moments_x = match_fb.width() as i32 - 450;
        rb_render::draw_moment_bar(
            &mut match_fb,
            &moments_for_bar(&moments, Some(&moments_banner)),
            moments_x,
            64,
        );
        write_bmp(&match_fb, &format!("{dir}/moments.bmp"))?;
        let mut transition = rb_render::SceneTransition::new();
        transition.trigger(0.8);
        transition.update(0.2);
        transition.draw(&mut match_fb, Color::BLACK);
        write_bmp(&match_fb, &format!("{dir}/transition.bmp"))?;

        // Pantallas de presentación del partido: intro con escudos, VS,
        // formaciones, estadio y clima.
        let stadium = world
            .team(ids[0])
            .map(|team| team.stadium.clone())
            .unwrap_or_default();
        let intro = rb_render::MatchIntro {
            home_name: engine.teams[0].name.as_str(),
            away_name: engine.teams[1].name.as_str(),
            home_color,
            away_color,
            home_formation: engine.teams[0].formation.name.as_str(),
            away_formation: engine.teams[1].formation.name.as_str(),
            stadium: stadium.as_str(),
            weather: engine.weather(),
        };
        rb_render::draw_match_intro(&mut match_fb, &intro, 1.0);
        write_bmp(&match_fb, &format!("{dir}/intro.bmp"))?;
        rb_render::draw_match_intro(&mut match_fb, &intro, 0.35);
        write_bmp(&match_fb, &format!("{dir}/intro_entrance.bmp"))?;

        // Festejos de gol: un cuadro por situación en dos momentos (primer
        // plano del goleador y plano del grupo) para comparar animaciones,
        // compañeros que se acercan y cámara.
        let teammates: Vec<(u8, Vec2)> = engine.teams[0]
            .players
            .iter()
            .filter(|player| player.on_pitch && !player.sent_off && !player.is_goalkeeper())
            .map(|player| (player.number, player.pos))
            .collect();
        let scorer = engine.teams[0]
            .players
            .iter()
            .find(|player| player.on_pitch && !player.sent_off && !player.is_goalkeeper())
            .map(|player| (player.name.clone(), player.number, player.pos))
            .unwrap_or_else(|| ("Julián Pérez".to_string(), 10, engine.ball.pos));
        let play_frame = capture_frame(&engine);
        let celebration_shot = |plan: CelebrationPlan, fraction: f32| Celebration {
            team_name: engine.teams[0].name.clone(),
            color: home_color,
            scorer: scorer.0.clone(),
            minute: 63.0,
            timer: plan.duration * (1.0 - fraction),
            duration: plan.duration,
            team_index: 0,
            scorer_pos: scorer.2,
            scorer_number: Some(scorer.1),
            plan,
            frame: play_frame.clone(),
        };
        for situation in GoalSituation::ALL {
            let plan = CelebrationPlan::for_goal(situation.example_facts(), scorer.2, &teammates);
            for (moment, fraction) in [("close", 0.15f32), ("group", 0.42)] {
        render_celebration(
            &mut match_fb,
            &engine,
                    &celebration_shot(plan.clone(), fraction),
            kit_colors,
            world.settings.camera_height,
            6.0,
            None,
        );
                write_bmp(
                    &match_fb,
                    &format!("{dir}/celebration_{}_{}.bmp", situation.slug(), moment),
                )?;
            }
        }
        // Plano de tribuna: la cámara deja la cancha y muestra al público.
        let stands_plan = CelebrationPlan::for_goal(
            GoalSituation::LateWinner.example_facts(),
            scorer.2,
            &teammates,
        );
        render_celebration(
            &mut match_fb,
            &engine,
            &celebration_shot(stands_plan, 0.65),
            kit_colors,
            world.settings.camera_height,
            9.0,
            None,
        );
        write_bmp(&match_fb, &format!("{dir}/celebration_stands.bmp"))?;

        // Repetición del gol: cámara cercana al autor, ángulo, velocidad y REP.
        // Motor propio en juego activo: el del partido ya está en el descuento y
        // la jugada quedaría lejos del encuadre.
        let mut replay_engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 23,
            },
        );
        replay_engine.set_time_scale(20.0);
        replay_engine.set_weather(Weather::Rain);
        // Avanzar hasta una jugada en mitad de cancha: la repetición de QA
        // muestra el grupo de jugadores, no un saque contra una banda.
        let mut steps = 0;
        while (replay_engine.ball.pos.x < 30.0 || replay_engine.ball.pos.x > 75.0) && steps < 2400 {
            replay_engine.step(1.0 / 60.0);
            steps += 1;
        }
        let replay_scorer = replay_engine.teams[0]
            .players
            .iter()
            .find(|player| player.on_pitch && !player.sent_off && !player.is_goalkeeper())
            .map(|player| (player.name.clone(), player.number));
        let replay = ReplayState {
            // Dos cuadros iguales con índice 1: progreso 0.5 para la captura.
            frames: vec![capture_frame(&replay_engine), capture_frame(&replay_engine)],
            index: 1,
            timer: 0.0,
            scorer: replay_scorer
                .as_ref()
                .map(|(name, _)| name.clone())
                .unwrap_or_default(),
            team_name: replay_engine.teams[0].name.clone(),
            team_color: home_color,
            minute: replay_engine.clock.elapsed / 60.0,
            scorer_team: 0,
            scorer_number: replay_scorer.map(|(_, number)| number),
            kind: ReplayKind::Goal,
            note: String::new(),
            note_color: Color::rgb(255, 210, 60),
        };
        render_replay(
            &mut match_fb,
            &replay,
            &replay_engine.teams[0].name,
            &replay_engine.teams[1].name,
            home_color,
            away_color,
            home_gk,
            away_gk,
            &replay_engine,
            8.0,
            None,
        );
        write_bmp(&match_fb, &format!("{dir}/replay.bmp"))?;
        // Repetición encuadrada en el árbitro: evidencia de que se dibuja con
        // la malla 3D del partido y en su posición real de la simulación.
        render_replay_framed(
            &mut match_fb,
            &replay,
            &replay_engine.teams[0].name,
            &replay_engine.teams[1].name,
            home_color,
            away_color,
            home_gk,
            away_gk,
            &replay_engine,
            8.0,
            None,
            Some((replay_engine.referee_position().0, 5.0)),
        );
        write_bmp(&match_fb, &format!("{dir}/replay_referee.bmp"))?;
        // Repetición de tarjetas: el mismo sistema con el motivo y el jugador
        // sancionado en el cartel (amarilla y roja).
        let carded = replay_engine.teams[1]
            .players
            .iter()
            .find(|player| player.on_pitch && !player.sent_off && !player.is_goalkeeper());
        let carded_name = carded
            .map(|player| format!("Nº {} {}", player.number, player.name))
            .unwrap_or_default();
        let carded_number = carded.map(|player| player.number);
        for (card, reason, slug) in [
            (MatchCardKind::Yellow, CardReason::Foul, "yellow"),
            (MatchCardKind::Red, CardReason::SeriousFoulPlay, "red"),
        ] {
            let mut card_replay = replay.clone();
            card_replay.kind = ReplayKind::Card {
                card,
                second_yellow: false,
            };
            card_replay.note = format!(
                "{} · {}",
                match card {
                    MatchCardKind::Yellow => "AMARILLA",
                    MatchCardKind::Red => "ROJA",
                },
                reason.label()
            );
            card_replay.note_color = card_replay_color(card);
            card_replay.scorer = carded_name.clone();
            card_replay.team_name = replay_engine.teams[1].name.clone();
            card_replay.team_color = away_color;
            card_replay.minute = 41.0;
            card_replay.scorer_team = 1;
            card_replay.scorer_number = carded_number;
            render_replay(
                &mut match_fb,
                &card_replay,
                &replay_engine.teams[0].name,
                &replay_engine.teams[1].name,
                home_color,
                away_color,
                home_gk,
                away_gk,
                &replay_engine,
                8.0,
                None,
            );
            write_bmp(&match_fb, &format!("{dir}/replay_card_{slug}.bmp"))?;
        }
        // Secuencia completa de la repetición: ocho cuadros repartidos en el
        // clip con el fundido de entrada del partido. Ninguno queda negro y la
        // cancha se ve en los cuatro planos de cámara.
        let mut sequence_history: VecDeque<ReplayFrame> = VecDeque::new();
        for _ in 0..CARD_REPLAY_FRAMES {
            sequence_history.push_back(capture_frame(&replay_engine));
            replay_engine.step(1.0 / 60.0);
        }
        let sequence = ReplayState {
            frames: sequence_history.into_iter().collect(),
            index: 0,
            timer: 0.5,
            scorer: replay.scorer.clone(),
            team_name: replay.team_name.clone(),
            team_color: replay.team_color,
            minute: replay.minute,
            scorer_team: replay.scorer_team,
            scorer_number: replay.scorer_number,
            kind: ReplayKind::Goal,
            note: String::new(),
            note_color: Color::rgb(255, 210, 60),
        };
        let sequence_frames = sequence.frames.len();
        for step in 0..8usize {
            let index = (sequence_frames * step / 8).min(sequence_frames.saturating_sub(1));
            let mut shot = sequence.clone();
            shot.index = index;
            shot.timer = 0.5;
            // Tiempo transcurrido dentro del clip: la repetición anda a ~30 fps.
            let mut veil = replay_entry_transition(REPLAY_ENTRY_FADE);
            veil.update(index as f32 / 30.0);
            render_replay(
                &mut match_fb,
                &shot,
                &replay_engine.teams[0].name,
                &replay_engine.teams[1].name,
                home_color,
                away_color,
                home_gk,
                away_gk,
                &replay_engine,
                8.0 + index as f32 / 30.0,
                None,
            );
            veil.draw(&mut match_fb, Color::BLACK);
            write_bmp(&match_fb, &format!("{dir}/replay_sequence_{step}.bmp"))?;
        }
        // Repetición de falta con contacto: se juega hasta un choque real y se
        // guardan los cuadros alrededor. Tres instantes del mismo clip (entrada,
        // impacto y separación) muestran a los dos cuerpos acercarse y chocar.
        let mut contact_engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 29,
            },
        );
        // Escala moderada: los cuadros quedan a menos de 0.1 s del choque, así
        // el clip muestra la entrada, el impacto y la separación de verdad.
        contact_engine.set_time_scale(5.0);
        let mut contact_history: VecDeque<ReplayFrame> = VecDeque::new();
        let mut foul_contact = None;
        let mut any_contact = None;
        for _ in 0..20000 {
            contact_history.push_back(capture_frame(&contact_engine));
            if contact_history.len() > CARD_REPLAY_FRAMES {
                contact_history.pop_front();
            }
            contact_engine.step(1.0 / 60.0);
            if let Some(last) = contact_engine.last_contact() {
                any_contact = Some(last);
            }
            // Se busca una falta (contacto marcado como tal), no un roce.
            if let Some(found) = contact_engine
                .contacts()
                .iter()
                .rev()
                .find(|contact| contact.foul)
                .copied()
            {
                foul_contact = Some(found);
                break;
            }
        }
        // La falta es lo ideal; si el partido no cobró ninguna en la ventana,
        // el choque más reciente igual sirve para mostrar el contacto.
        let found_contact = foul_contact.or(any_contact);
        if let (Some(found), Some(stored)) = (
            found_contact,
            found_contact.and_then(|contact| replay_contact_of(&contact_engine, &contact)),
        ) {
            // Unos cuadros después del choque: la separación posterior.
            for _ in 0..36 {
                contact_history.push_back(capture_frame(&contact_engine));
                if contact_history.len() > CARD_REPLAY_FRAMES {
                    contact_history.pop_front();
                }
                contact_engine.step(1.0 / 60.0);
            }
            let mut contact_frames: Vec<ReplayFrame> = contact_history.into_iter().collect();
            let base = stored;
            // Posición de los dos participantes en un cuadro del clip.
            let pair_at = |frame: &ReplayFrame| -> Option<(Vec2, Vec2)> {
                let at = |actor: ReplayActor| {
                    frame
                        .players
                        .iter()
                        .find(|player| player.team == actor.team && player.number == actor.number)
                        .map(|player| player.pos)
                };
                Some((at(base.attacker)?, at(base.victim)?))
            };
            // Cuadro donde los dos cuerpos están más cerca: es el impacto real
            // del clip (el motor registra el contacto unos cuadros después).
            let impact = (0..contact_frames.len())
                .min_by(|a, b| {
                    let distance = |index: usize| {
                        pair_at(&contact_frames[index])
                            .map(|(one, other)| (one - other).length())
                            .unwrap_or(f32::MAX)
                    };
                    distance(*a)
                        .partial_cmp(&distance(*b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap_or(contact_frames.len() / 2);
            // El reloj del contacto se alinea con ese cuadro: la pose dibujada
            // es la del impacto y no una de separación.
            let stored = ReplayContact {
                minute: contact_frames[impact].minute,
                ..base
            };
            // El clip entero es de esa falta: mismo contacto en todos los
            // cuadros (el motor lo registra recién en el impacto).
            for frame in contact_frames.iter_mut() {
                frame.contact = Some(stored);
            }
            let focus = pair_at(&contact_frames[impact])
                .map(|(one, other)| (one + other) * 0.5)
                .unwrap_or(stored.position);
            let involved = stored.victim;
            let involved_name = contact_engine.teams[involved.team]
                .players
                .iter()
                .find(|player| player.number == involved.number)
                .map(|player| format!("Nº {} {}", player.number, player.name))
                .unwrap_or_default();
            for (slug, offset) in [("before", -18i32), ("hit", 0), ("after", 18)] {
                let index =
                    (impact as i32 + offset).clamp(0, contact_frames.len() as i32 - 1) as usize;
                let state = ReplayState {
                    frames: contact_frames.clone(),
                    index,
                    timer: 0.5,
                    scorer: involved_name.clone(),
                    team_name: contact_engine.teams[involved.team].name.clone(),
                    team_color: if involved.team == 0 {
                        home_color
                    } else {
                        away_color
                    },
                    minute: stored.minute,
                    scorer_team: involved.team,
                    scorer_number: Some(involved.number),
                    kind: ReplayKind::Card {
                        card: MatchCardKind::Yellow,
                        second_yellow: false,
                    },
                    note: if found.foul {
                        "AMARILLA · falta".to_string()
                    } else {
                        "AMARILLA · contacto".to_string()
                    },
                    note_color: card_replay_color(MatchCardKind::Yellow),
                };
                // Encuadre sobre el choque: la cámara sigue el contacto, no el
                // grupo entero, así se ven los dos cuerpos.
                render_replay_framed(
                    &mut match_fb,
                    &state,
                    &contact_engine.teams[0].name,
                    &contact_engine.teams[1].name,
                    home_color,
                    away_color,
                    home_gk,
                    away_gk,
                    &contact_engine,
                    9.0 + index as f32 / 30.0,
                    None,
                    Some((focus, 5.0)),
                );
                write_bmp(
                    &match_fb,
                    &format!("{dir}/replay_contact_{slug}.bmp"),
                )?;
            }
        }

        // Captura de la tanda de penales interactiva.
        let mut shootout_engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::cup(),
                physics: world.physics,
                seed: 13,
            },
        );
        shootout_engine.set_human_team(Some(0));
        shootout_engine.start_shootout();
        shootout_engine.step(1.0 / 60.0);
        if let Some(info) = shootout_engine.shootout_info() {
            let mut shootout_fb = Framebuffer::new(1280, 720);
            let mut shootout_animator = PoseAnimator::new();
            render_shootout(
                &mut shootout_fb,
                &info,
                &shootout_engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                home_color,
                away_color,
                home_gk,
                away_gk,
                Vec2::new(0.0, 0.35),
                Vec2::ZERO,
                Some(0),
                ControlProfile::default(),
                &mut shootout_animator,
                0.0,
                None,
            );
            write_bmp(&shootout_fb, &format!("{dir}/shootout.bmp"))?;
        }

        let mut summary_engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 9,
            },
        );
        summary_engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
        summary_engine.simulate_to_end();
        // Una captura por pestaña del resumen: general, valoraciones, goles y
        // asistencias, y estadísticas detalladas.
        for (index, slug) in ["general", "valoraciones", "goles", "estadisticas"]
            .iter()
            .enumerate()
        {
            draw_match_summary(
                &mut match_fb,
                &summary_engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                home_color,
                away_color,
                &theme,
                index,
            );
            write_bmp(&mut match_fb, &format!("{dir}/summary_{slug}.bmp"))?;
            if index == 0 {
                write_bmp(&mut match_fb, &format!("{dir}/summary.bmp"))?;
            }
        }

        // Captura de una set piece humana, si ocurre en un partido simulado.
        let mut set_piece_engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 11,
            },
        );
        set_piece_engine.set_human_team(Some(0));
        set_piece_engine.set_time_scale(40.0);
        let mut captured = false;
        for _ in 0..30_000 {
            set_piece_engine.step(1.0 / 60.0);
            if set_piece_engine.set_piece_state().is_some() {
                captured = true;
                break;
            }
            if set_piece_engine.finished() {
                break;
            }
        }
        // Bloque de QA del modelo 3D. Sólo la captura de `setpiece.bmp` depende
        // de que el partido de muestra llegue a un balón parado; las hojas de
        // jugadores, caras, expresiones, manos y cámara se generan siempre.
        {
            if captured {
            let mut set_piece_fb = Framebuffer::new(1280, 720);
            let mut set_piece_animator = PoseAnimator::new();
            render_match(
                &mut set_piece_fb,
                &set_piece_engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                kit_colors,
                CameraMode::Broadcast,
                world.settings.camera_height,
                set_piece_engine.ball.pos,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                0.0,
                &[],
                &mut set_piece_animator,
                0.0,
                0.0,
                0.0,
                None,
            );
            write_bmp(&set_piece_fb, &format!("{dir}/setpiece.bmp"))?;
            }

            // Jugadores 3D sobre la cancha (QA del rasterizador).
            let mut players3d = Framebuffer::new(1280, 720);
            let mut depth3d = rb_render::DepthBuffer::new(1280, 720);
            let camera3d = match_camera(
                CameraMode::Close,
                Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5),
                world.settings.camera_height,
            );
            rb_render::draw_match_view_at(&mut players3d, &camera3d, &StadiumStyle::default(), 0.0);
            // Todas las poses de simulación armadas con el rig, en una grilla para
            // comparar visualmente que se distinguen entre sí.
            let qa_poses = [
                rb_sim::PlayerPose::Idle,
                rb_sim::PlayerPose::Jog,
                rb_sim::PlayerPose::Run,
                rb_sim::PlayerPose::Sprint,
                rb_sim::PlayerPose::Brake,
                rb_sim::PlayerPose::Turn,
                rb_sim::PlayerPose::Kick,
                rb_sim::PlayerPose::Header,
                rb_sim::PlayerPose::Slide,
                rb_sim::PlayerPose::Dive,
            ];
            // Contexto común de QA: jugador lanzado, con giro y acción intensa.
            let qa_gait =
                |index: usize, sim_pose: rb_sim::PlayerPose| crate::player_rig::GaitInput {
                    speed: 6.0,
                    max_speed: 8.0,
                    lateral: 0.7,
                    dive_side: 0.9,
                    // Fase media del gesto: cada acción se ve desplegada.
                    action: 0.60,
                    action_weight: 1.0,
                    keeper: sim_pose == rb_sim::PlayerPose::Dive,
                    // Fase distinta por pose para ver el ciclo de zancada de cada una.
                    phase: index as f32 * 1.7,
                    time: index as f32 * 0.3,
                    ..crate::player_rig::GaitInput::default()
                };
            // Contextura distinta por pose: la hoja de QA muestra la variedad.
            let qa_build = |index: usize, sim_pose: rb_sim::PlayerPose| {
                let mut build = crate::player_model::PlayerBuild::for_player(
                    index as u8 * 3 + 1,
                    55 + index as u8 * 7,
                    50 + index as u8 * 9,
                    sim_pose == rb_sim::PlayerPose::Dive,
                );
                // La hoja también es QA de indumentaria: nombre en la espalda,
                // brazalete, parche, venda, tobillera, barro y sudor crecientes.
                const NAMES: [&str; 10] = [
                    "GOMEZ", "RUIZ", "SOSA", "PERALTA", "AGUIRRE", "MOLINA", "CABRAL", "VERA",
                    "NUNEZ", "PAZ",
                ];
                build.name = crate::player_model::ShirtName::new(NAMES[index % NAMES.len()]);
                build.captain = index == 0;
                build.patch = true;
                build.bandage = index % 3 == 1;
                build.ankle_tape = index % 2 == 0;
                build.dirt = index as f32 / 9.0;
                build.sweat = 0.30 + 0.50 * (index as f32 / 9.0);
                build
            };
            for (index, sim_pose) in qa_poses.into_iter().enumerate() {
                let px = 44.0 + (index % 5) as f32 * 4.0;
                let py = 30.0 + (index / 5) as f32 * 7.0;
                let rig = crate::player_rig::rig_for(sim_pose, &qa_gait(index, sim_pose));
                let color = if index % 2 == 0 {
                    home_color
                } else {
                    away_color
                };
                let mesh = crate::player_model::player_mesh(
                    &rig,
                    color,
                    rb_render::DEFAULT_SKIN_TONE,
                    &qa_build(index, sim_pose),
                    crate::player_model::PlayerDetail::High,
                );
                let transform = rb_render::Transform3::at(rb_render::Vec3::new(px, py, 0.0));
                rb_render::draw_mesh(
                    &mut players3d,
                    &mut depth3d,
                    &camera3d,
                    &mesh,
                    &transform,
                    &rb_render::Lighting::default(),
                );
            }
            apply_edge_aa(&mut players3d, EDGE_AA);
            write_bmp(&players3d, &format!("{dir}/players3d.bmp"))?;

            // Hoja de poses: cada pose de simulación, de cerca y rotulada, para
            // comparar visualmente que se distinguen entre sí.
            let mut poses_fb = Framebuffer::new(1280, 720);
            let mut poses_depth = rb_render::DepthBuffer::new(1280, 720);
            let poses_camera = Camera::new(
                rb_render::Vec3::new(PITCH_LENGTH * 0.5, 8.0, 5.5),
                rb_render::Vec3::new(PITCH_LENGTH * 0.5, 34.0, 1.0),
                32f32.to_radians(),
            );
            rb_render::draw_match_view_at(
                &mut poses_fb,
                &poses_camera,
                &StadiumStyle::default(),
                0.0,
            );
            let pose_labels = [
                "Idle", "Jog", "Run", "Sprint", "Brake", "Turn", "Kick", "Header", "Slide", "Dive",
            ];
            let poses_viewport = (poses_fb.width() as u32, poses_fb.height() as u32);
            let mut pose_labels_anchor = Vec::new();
            for (index, sim_pose) in qa_poses.into_iter().enumerate() {
                let px = 45.5 + (index % 5) as f32 * 3.5;
                let py = 30.0 + (index / 5) as f32 * 6.0;
                let rig = crate::player_rig::rig_for(sim_pose, &qa_gait(index, sim_pose));
                let color = if index % 2 == 0 {
                    home_color
                } else {
                    away_color
                };
                let mesh = crate::player_model::player_mesh(
                    &rig,
                    color,
                    rb_render::DEFAULT_SKIN_TONE,
                    &qa_build(index, sim_pose),
                    crate::player_model::PlayerDetail::High,
                );
                let transform = rb_render::Transform3::at(rb_render::Vec3::new(px, py, 0.0));
                rb_render::draw_mesh(
                    &mut poses_fb,
                    &mut poses_depth,
                    &poses_camera,
                    &mesh,
                    &transform,
                    &rb_render::Lighting::default(),
                );
                pose_labels_anchor.push((index, px, py));
            }
            // AA sobre las figuras y recién después los rótulos, que quedan
            // nítidos.
            apply_edge_aa(&mut poses_fb, EDGE_AA);
            for (index, px, py) in pose_labels_anchor {
                if let Some(projected) =
                    poses_camera.project(Vec2::new(px, py - 1.4), poses_viewport)
                {
                    let label = pose_labels[index];
                    text::draw_text(
                        &mut poses_fb,
                        projected.x as i32 - text::text_width(label, 1) / 2,
                        projected.y as i32,
                        label,
                        Color::rgb(240, 240, 220),
                        1,
                    );
                }
            }
            write_bmp(&poses_fb, &format!("{dir}/poses3d.bmp"))?;

            // Hoja de cuerpos en primer plano: jugadores de campo de distintas
            // contexturas, perfil, espalda y arquero con guantes, para comparar
            // silueta, proporciones y variedad del modelo.
            let mut bodies_fb = Framebuffer::new(1280, 720);
            let mut bodies_depth = rb_render::DepthBuffer::new(1280, 720);
            let bodies_center_x = PITCH_LENGTH * 0.5;
            let bodies_camera = Camera::new(
                rb_render::Vec3::new(bodies_center_x, 29.0, 1.35),
                rb_render::Vec3::new(bodies_center_x, 34.0, 0.95),
                32f32.to_radians(),
            );
            rb_render::draw_match_view_at(
                &mut bodies_fb,
                &bodies_camera,
                &StadiumStyle::default(),
                0.0,
            );
            let bodies_viewport = (bodies_fb.width() as u32, bodies_fb.height() as u32);
            // (dorsal, físico, ritmo, arquero, giro, etiqueta)
            let bodies: [(u8, u8, u8, bool, f32, &str); 6] = [
                (9, 40, 62, false, -std::f32::consts::FRAC_PI_2, "Delantero"),
                (5, 68, 76, false, -std::f32::consts::FRAC_PI_2, "Medio"),
                (4, 92, 44, false, -std::f32::consts::FRAC_PI_2, "Defensa"),
                (1, 58, 52, true, -std::f32::consts::FRAC_PI_2, "Arquero"),
                (2, 55, 80, false, 0.0, "Perfil"),
                (7, 62, 70, false, std::f32::consts::FRAC_PI_2, "Espalda"),
            ];
            let mut body_labels_anchor = Vec::new();
            for (index, (number, physical, pace, keeper, yaw, label)) in
                bodies.into_iter().enumerate()
            {
                let px = bodies_center_x - 1.9 + index as f32 * 0.76;
                let py = 34.0;
                let mut build =
                    crate::player_model::PlayerBuild::for_player(number, physical, pace, keeper);
                // Nombre, accesorios y marcas para revisar de cerca la
                // indumentaria: la espalda muestra el nombre sobre el dorsal.
                build.name = crate::player_model::ShirtName::new(match label {
                    "Delantero" => "SOSA",
                    "Medio" => "RUIZ",
                    "Defensa" => "PAZ",
                    "Arquero" => "CABRAL",
                    "Perfil" => "MOLINA",
                    _ => "AGUIRRE",
                });
                build.captain = index == 2;
                build.patch = true;
                build.bandage = index == 1;
                build.ankle_tape = index == 3 || index == 4;
                build.dirt = 0.12 * index as f32;
                build.sweat = 0.20 + 0.10 * index as f32;
                let rig = crate::player_rig::rig_for(
                    rb_sim::PlayerPose::Idle,
                    &crate::player_rig::GaitInput {
                        speed: 0.25,
                        keeper,
                        time: index as f32 * 0.7,
                        ..crate::player_rig::GaitInput::default()
                    },
                );
                let kit = if index % 2 == 0 {
                    home_color
                } else {
                    away_color
                };
                let mesh = crate::player_model::player_mesh(
                    &rig,
                    kit,
                    crate::player_model::skin_tone(number, index as u32),
                    &build,
                    // Hoja de cuerpos en primer plano: usa el nivel de close-up
                    // (cráneo con más anillos y rasgos faciales finos).
                    crate::player_model::PlayerDetail::CloseUp,
                );
                let transform =
                    rb_render::Transform3::new(rb_render::Vec3::new(px, py, 0.0), yaw, 1.0);
                rb_render::draw_mesh(
                    &mut bodies_fb,
                    &mut bodies_depth,
                    &bodies_camera,
                    &mesh,
                    &transform,
                    &rb_render::Lighting::default(),
                );
                body_labels_anchor.push((label, px, py));
            }
            // AA sobre las figuras y después los rótulos, que quedan nítidos.
            apply_edge_aa(&mut bodies_fb, EDGE_AA);
            for (label, px, py) in body_labels_anchor {
                if let Some(projected) =
                    bodies_camera.project(Vec2::new(px, py - 0.9), bodies_viewport)
                {
                    text::draw_text(
                        &mut bodies_fb,
                        projected.x as i32 - text::text_width(label, 1) / 2,
                        projected.y as i32,
                        label,
                        Color::rgb(240, 240, 220),
                        1,
                    );
                }
            }
            write_bmp(&bodies_fb, &format!("{dir}/bodies3d.bmp"))?;

            // Jumbotrón con marcador: cámara de transmisión centrada en la
            // cancha para leer el resultado y el minuto en la platea alta.
            let mut jumbo_fb = Framebuffer::new(1280, 720);
            let jumbo_camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
            let jumbo_style = StadiumStyle {
                scoreboard: Some(rb_render::Scoreboard::new(2, 1, 67)),
                camera_flash: 0.6,
                ..StadiumStyle::default()
            };
            rb_render::draw_match_view_at(&mut jumbo_fb, &jumbo_camera, &jumbo_style, 1.0);
            write_bmp(&jumbo_fb, &format!("{dir}/jumbotron.bmp"))?;

            // Viento en red y banderín: tres copias lado a lado (calma, viento,
            // viento en otro instante) para comparar la deformación de la tela.
            let mut wind_fb = Framebuffer::new(1280, 720);
            let mut wind_depth = rb_render::DepthBuffer::new(1280, 720);
            let wind_camera = Camera::new(
                rb_render::Vec3::new(9.0, -13.0, 5.2),
                rb_render::Vec3::new(9.0, 4.0, 1.2),
                46f32.to_radians(),
            );
            rb_render::draw_pitch(&mut wind_fb, &wind_camera);
            let windy = rb_render::Wind::new(0.95, 0.4);
            let lighting = rb_render::Lighting::default();
            for (x, wind, at) in [
                (2.0f32, rb_render::Wind::CALM, 0.9f32),
                (11.0, windy, 0.9),
                (20.0, windy, 2.4),
            ]
            .into_iter()
            {
                let net = rb_render::goal_net_mesh_wind(at, wind);
                let net_transform =
                    rb_render::Transform3::new(rb_render::Vec3::new(x, 6.0, 0.0), 0.0, 1.0);
                rb_render::draw_mesh(
                    &mut wind_fb,
                    &mut wind_depth,
                    &wind_camera,
                    &net,
                    &net_transform,
                    &lighting,
                );
                let flag = rb_render::corner_flag_mesh_wind(at, wind);
                let flag_transform = rb_render::Transform3::at(rb_render::Vec3::new(x, 0.0, 0.0));
                rb_render::draw_mesh(
                    &mut wind_fb,
                    &mut wind_depth,
                    &wind_camera,
                    &flag,
                    &flag_transform,
                    &lighting,
                );
            }
            write_bmp(&wind_fb, &format!("{dir}/wind_net_flags.bmp"))?;

            // Primer plano de caras: seis contexturas distintas a distancia
            // corta para comparar rasgos, peinados y barbas.
            let mut faces_fb = Framebuffer::new(1280, 720);
            let mut faces_depth = rb_render::DepthBuffer::new(1280, 720);
            let faces_center_x = PITCH_LENGTH * 0.5;
            let faces_camera = Camera::new(
                rb_render::Vec3::new(faces_center_x, 32.20, 1.60),
                rb_render::Vec3::new(faces_center_x, 34.0, 1.58),
                32f32.to_radians(),
            );
            rb_render::draw_match_view_at(
                &mut faces_fb,
                &faces_camera,
                &StadiumStyle::default(),
                0.0,
            );
            // (dorsal, físico, ritmo, arquero, giro, etiqueta)
            let faces: [(u8, u8, u8, bool, f32, &str); 6] = [
                (9, 40, 62, false, -std::f32::consts::FRAC_PI_2, "Delantero"),
                (5, 68, 76, false, -std::f32::consts::FRAC_PI_2, "Medio"),
                (4, 92, 44, false, -std::f32::consts::FRAC_PI_2, "Defensa"),
                (1, 58, 52, true, -std::f32::consts::FRAC_PI_2, "Arquero"),
                (12, 55, 80, false, -std::f32::consts::FRAC_PI_2, "Extremo"),
                (6, 74, 52, false, -std::f32::consts::FRAC_PI_2, "Central"),
            ];
            let faces_viewport = (faces_fb.width() as u32, faces_fb.height() as u32);
            let mut faces_labels = Vec::new();
            for (index, (number, physical, pace, keeper, yaw, label)) in
                faces.into_iter().enumerate()
            {
                let px = faces_center_x - 0.75 + index as f32 * 0.30;
                let py = 34.0;
                let build =
                    crate::player_model::PlayerBuild::for_player(number, physical, pace, keeper);
                let rig = crate::player_rig::rig_for(
                    rb_sim::PlayerPose::Idle,
                    &crate::player_rig::GaitInput {
                        speed: 0.2,
                        keeper,
                        time: index as f32 * 0.9,
                        ..crate::player_rig::GaitInput::default()
                    },
                );
                let kit = if index % 3 == 0 {
                    home_color
                } else if index % 3 == 1 {
                    away_color
                } else {
                    home_gk
                };
                let mesh = crate::player_model::player_mesh(
                    &rig,
                    kit,
                    crate::player_model::skin_tone(number, index as u32),
                    &build,
                    // Hoja de caras: es un primer plano, así que usa el nivel
                    // facial fino (párpados, iris, fosas nasales, labios).
                    crate::player_model::PlayerDetail::CloseUp,
                );
                let transform =
                    rb_render::Transform3::new(rb_render::Vec3::new(px, py, 0.0), yaw, 1.0);
                rb_render::draw_mesh(
                    &mut faces_fb,
                    &mut faces_depth,
                    &faces_camera,
                    &mesh,
                    &transform,
                    &rb_render::Lighting::default(),
                );
                faces_labels.push((label, px, py));
            }
            // AA sobre las figuras y después los rótulos, que quedan nítidos.
            apply_edge_aa(&mut faces_fb, EDGE_AA);
            for (label, px, py) in faces_labels {
                if let Some(projected) =
                    faces_camera.project(Vec2::new(px, py - 0.6), faces_viewport)
                {
                    text::draw_text(
                        &mut faces_fb,
                        projected.x as i32 - text::text_width(label, 1) / 2,
                        projected.y as i32,
                        label,
                        Color::rgb(240, 240, 220),
                        1,
                    );
                }
            }
            write_bmp(&faces_fb, &format!("{dir}/faces3d.bmp"))?;

            // Hoja de expresiones: la misma cara con cada estado del partido
            // (neutro, error, gol, cansancio) para comparar cejas, párpados y
            // boca sin que cambie la contextura.
            let mut expressions_fb = Framebuffer::new(1280, 720);
            let mut expressions_depth = rb_render::DepthBuffer::new(1280, 720);
            let expressions_center_x = PITCH_LENGTH * 0.5;
            let expressions_camera = Camera::new(
                rb_render::Vec3::new(expressions_center_x, 32.60, 1.55),
                rb_render::Vec3::new(expressions_center_x, 34.0, 1.55),
                34f32.to_radians(),
            );
            rb_render::draw_match_view_at(
                &mut expressions_fb,
                &expressions_camera,
                &StadiumStyle::default(),
                0.0,
            );
            let expressions_viewport = (
                expressions_fb.width() as u32,
                expressions_fb.height() as u32,
            );
            let mut expression_labels = Vec::new();
            for (index, expression) in crate::player_model::Expression::ALL.into_iter().enumerate()
            {
                let px = expressions_center_x - 0.45 + index as f32 * 0.30;
                let py = 34.0;
                let build = crate::player_model::PlayerBuild {
                    expression,
                    beard: 2,
                    ..crate::player_model::PlayerBuild::for_player(5, 68, 76, false)
                };
                let rig = crate::player_rig::rig_for(
                    rb_sim::PlayerPose::Idle,
                    &crate::player_rig::GaitInput {
                        speed: 0.2,
                        time: index as f32 * 0.9,
                        ..crate::player_rig::GaitInput::default()
                    },
                );
                let mesh = crate::player_model::player_mesh(
                    &rig,
                    home_color,
                    crate::player_model::skin_tone(5, index as u32),
                    &build,
                    // Hoja de expresiones: mismo primer plano que las caras.
                    crate::player_model::PlayerDetail::CloseUp,
                );
                let transform = rb_render::Transform3::new(
                    rb_render::Vec3::new(px, py, 0.0),
                    -std::f32::consts::FRAC_PI_2,
                    1.0,
                );
                rb_render::draw_mesh(
                    &mut expressions_fb,
                    &mut expressions_depth,
                    &expressions_camera,
                    &mesh,
                    &transform,
                    &rb_render::Lighting::default(),
                );
                expression_labels.push((expression.label(), px, py));
            }
            apply_edge_aa(&mut expressions_fb, EDGE_AA);
            let label_y = expressions_fb.height() as i32 - 20;
            for (label, px, py) in expression_labels {
                // Rótulo abajo: la cara ocupa el centro y el cuerpo tapa el
                // borde inferior de la figura, no la franja del pie.
                if let Some(projected) =
                    expressions_camera.project(Vec2::new(px, py), expressions_viewport)
                {
                    text::draw_text(
                        &mut expressions_fb,
                        projected.x as i32 - text::text_width(label, 1) / 2,
                        label_y,
                        label,
                        Color::rgb(240, 240, 220),
                        1,
                    );
                }
            }
            write_bmp(&expressions_fb, &format!("{dir}/expressions3d.bmp"))?;

            // Primer plano de manos: la mano colgada (relajada), corriendo,
            // rematando, con los brazos arriba (cabezazo), en guante de arquero
            // y en un giro. Se comparan entre sí para leer la apertura y el
            // recogimiento de los dedos.
            let mut hands_fb = Framebuffer::new(1280, 720);
            let mut hands_depth = rb_render::DepthBuffer::new(1280, 720);
            let hands_center_x = PITCH_LENGTH * 0.5;
            let hands_camera = Camera::new(
                rb_render::Vec3::new(hands_center_x, 30.0, 1.35),
                rb_render::Vec3::new(hands_center_x, 34.0, 1.15),
                34f32.to_radians(),
            );
            rb_render::draw_match_view_at(
                &mut hands_fb,
                &hands_camera,
                &StadiumStyle::default(),
                0.0,
            );
            // (pose, acción, arquero, lateral, etiqueta)
            let hands: [(rb_sim::PlayerPose, f32, bool, f32, &str); 6] = [
                (rb_sim::PlayerPose::Idle, 0.0, false, 0.0, "Relajada"),
                (rb_sim::PlayerPose::Sprint, 0.0, false, 0.0, "Carrera"),
                (rb_sim::PlayerPose::Kick, 1.0, false, 0.0, "Remate"),
                (rb_sim::PlayerPose::Header, 1.0, false, 0.0, "Cabezazo"),
                (rb_sim::PlayerPose::Turn, 0.0, false, 0.9, "Giro"),
                (rb_sim::PlayerPose::Dive, 0.5, true, 0.8, "Guante"),
            ];
            let hands_viewport = (hands_fb.width() as u32, hands_fb.height() as u32);
            let mut hands_labels = Vec::new();
            for (index, (pose, action, keeper, lateral, label)) in hands.into_iter().enumerate() {
                let px = hands_center_x - 1.375 + index as f32 * 0.55;
                let py = 34.0;
                let build =
                    crate::player_model::PlayerBuild::for_player(index as u8 + 1, 60, 60, keeper);
                let rig = crate::player_rig::rig_for(
                    pose,
                    &crate::player_rig::GaitInput {
                        speed: if pose == rb_sim::PlayerPose::Idle {
                            0.2
                        } else {
                            6.0
                        },
                        max_speed: 8.0,
                        lateral,
                        dive_side: lateral,
                        action,
                        action_weight: if action > 0.0 { 1.0 } else { 0.0 },
                        keeper,
                        phase: index as f32 * 1.3,
                        time: index as f32 * 0.4,
                        ..crate::player_rig::GaitInput::default()
                    },
                );
                let kit = if keeper {
                    home_gk
                } else if index % 2 == 0 {
                    home_color
                } else {
                    away_color
                };
                let mesh = crate::player_model::player_mesh(
                    &rig,
                    kit,
                    crate::player_model::skin_tone(index as u8 + 1, index as u32),
                    &build,
                    crate::player_model::PlayerDetail::High,
                );
                let transform = rb_render::Transform3::new(
                    rb_render::Vec3::new(px, py, 0.0),
                    -std::f32::consts::FRAC_PI_2,
                    1.0,
                );
                rb_render::draw_mesh(
                    &mut hands_fb,
                    &mut hands_depth,
                    &hands_camera,
                    &mesh,
                    &transform,
                    &rb_render::Lighting::default(),
                );
                hands_labels.push((label, px, py));
            }
            // AA sobre las figuras y después los rótulos, que quedan nítidos.
            apply_edge_aa(&mut hands_fb, EDGE_AA);
            for (label, px, py) in hands_labels {
                if let Some(projected) =
                    hands_camera.project(Vec2::new(px, py - 1.6), hands_viewport)
                {
                    text::draw_text(
                        &mut hands_fb,
                        projected.x as i32 - text::text_width(label, 1) / 2,
                        projected.y as i32,
                        label,
                        Color::rgb(240, 240, 220),
                        1,
                    );
                }
            }
            write_bmp(&hands_fb, &format!("{dir}/hands3d.bmp"))?;
        }

        // Penal jugable: escenas del pateador y del arquero humanos, el remate
        // en ejecución y los carteles de resultado.
        let penalty_engine = |human_team: usize, seed: u64| {
            let mut engine = MatchEngine::new(
                &world,
                MatchConfig {
                    home: ids[0],
                    away: ids[1],
                    rules: CompetitionRules::standard(),
                    physics: world.physics,
                    seed,
                },
            );
            engine.set_human_team(Some(human_team));
            engine.begin_penalty(0);
            for _ in 0..600 {
                engine.step(1.0 / 60.0);
                if engine.set_piece_kind() == Some(RestartKind::Penalty) {
                    break;
                }
            }
            engine
        };
        let render_penalty_frame = |engine: &MatchEngine,
                                    animator: &mut PoseAnimator,
                                    result: Option<rb_ui::PenaltyResultKind>,
                                    path: &str|
         -> io::Result<()> {
            let mut penalty_fb = Framebuffer::new(1280, 720);
            render_match(
                &mut penalty_fb,
                engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                kit_colors,
                CameraMode::Broadcast,
                world.settings.camera_height,
                engine.ball.pos,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                0.0,
                &[],
                animator,
                1.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            draw_penalty_execution(&mut penalty_fb, engine);
            if let Some(kind) = result {
                draw_penalty_result(&mut penalty_fb, kind, 0.4);
            }
            write_bmp(&penalty_fb, path)
        };
        // Pateador humano: apuntado al palo y potencia cargada.
        let mut penalty_shooter = penalty_engine(0, 21);
        for _ in 0..24 {
            penalty_shooter.apply_input(PlayerInput::move_towards(Vec2::new(1.0, 0.9)));
            penalty_shooter.step(1.0 / 60.0);
        }
        let mut penalty_animator = PoseAnimator::new();
        warm_up_animator(&mut penalty_animator, &penalty_shooter, 20);
        render_penalty_frame(
            &penalty_shooter,
            &mut penalty_animator,
            None,
            &format!("{dir}/setpiece_penalty_shooter.bmp"),
        )?;
        // Arquero humano: elige el palo antes del remate.
        let mut penalty_keeper = penalty_engine(1, 23);
        for _ in 0..30 {
            penalty_keeper.apply_input(PlayerInput::move_towards(Vec2::new(0.0, 1.0)));
            penalty_keeper.step(1.0 / 60.0);
        }
        let mut keeper_animator = PoseAnimator::new();
        warm_up_animator(&mut keeper_animator, &penalty_keeper, 20);
        render_penalty_frame(
            &penalty_keeper,
            &mut keeper_animator,
            None,
            &format!("{dir}/setpiece_penalty_keeper.bmp"),
        )?;
        // Remate en curso: la escena sigue cerca del arco hasta el resultado.
        penalty_shooter.apply_input(PlayerInput {
            shoot: true,
            shot_power: 0.85,
            move_dir: Vec2::new(1.0, 0.5),
            ..Default::default()
        });
        for _ in 0..8 {
            penalty_shooter.step(1.0 / 60.0);
        }
        render_penalty_frame(
            &penalty_shooter,
            &mut penalty_animator,
            None,
            &format!("{dir}/setpiece_penalty_shot.bmp"),
        )?;
        // Carteles del resultado que puede mostrar el partido.
        for (slug, kind) in [
            ("goal", rb_ui::PenaltyResultKind::Goal),
            ("saved", rb_ui::PenaltyResultKind::Saved),
            ("missed", rb_ui::PenaltyResultKind::Missed),
            ("retake", rb_ui::PenaltyResultKind::Retake),
        ] {
            render_penalty_frame(
                &penalty_shooter,
                &mut penalty_animator,
                Some(kind),
                &format!("{dir}/setpiece_penalty_{slug}.bmp"),
            )?;
        }

        // Tiras de zancada: el mismo jugador a lo largo del ciclo, en vista
        // lateral, para verificar el plantado de pies (apoyo quieto, vuelo,
        // arranque, frenada, arquero y estirada).
        let gait_rows: [(&str, &str, rb_sim::PlayerPose, f32, f32, bool); 8] = [
            ("walk", "Caminar", rb_sim::PlayerPose::Jog, 1.3, 0.0, false),
            ("jog", "Trotar", rb_sim::PlayerPose::Run, 3.2, 0.0, false),
            ("run", "Correr", rb_sim::PlayerPose::Sprint, 5.5, 0.0, false),
            (
                "sprint",
                "Sprint",
                rb_sim::PlayerPose::Sprint,
                8.0,
                0.0,
                false,
            ),
            (
                "brake",
                "Frenada",
                rb_sim::PlayerPose::Brake,
                3.0,
                -7.0,
                false,
            ),
            (
                "start",
                "Arranque",
                rb_sim::PlayerPose::Jog,
                1.0,
                7.0,
                false,
            ),
            (
                "keeper",
                "Arquero",
                rb_sim::PlayerPose::Idle,
                0.4,
                0.0,
                true,
            ),
            ("dive", "Estirada", rb_sim::PlayerPose::Dive, 3.0, 0.0, true),
        ];
        for (slug, label, pose, speed, accel, keeper) in gait_rows {
            let mut row_fb = rig_strip_background(label);
            let rigs: Vec<(
                crate::player_rig::PlayerRig,
                Color,
                crate::player_model::PlayerBuild,
            )> = (0..6)
                .map(|column| {
                    let gait = crate::player_rig::GaitInput {
                        speed,
                        max_speed: 8.0,
                        accel,
                        keeper,
                        // Fase media de la estirada para la tira del arquero.
                        action: 0.55,
                        action_weight: 1.0,
                        dive_side: 0.85,
                        phase: column as f32 / 6.0 * std::f32::consts::TAU,
                        time: column as f32 * 0.11,
                        ..crate::player_rig::GaitInput::default()
                    };
                    let color = if column % 2 == 0 {
                        home_color
                    } else {
                        away_color
                    };
                    let build = crate::player_model::PlayerBuild::for_player(
                        column as u8 * 5 + 2,
                        40 + column as u8 * 9,
                        35 + column as u8 * 11,
                        keeper,
                    );
                    (crate::player_rig::rig_for(pose, &gait), color, build)
                })
                .collect();
            draw_rig_row(&mut row_fb, &rig_strip_camera(), &rigs, 0.0);
            write_bmp(&row_fb, &format!("{dir}/gait_{slug}.bmp"))?;
        }
        // Tiras de balón: conducción (el pie toca la pelota en cada paso) y
        // recepción (cuerpo agachado y pie que amortigua).
        let ball_rows: [(&str, &str, f32, f32, f32); 2] = [
            ("dribble", "Conducción", 4.5, 0.42, 0.0),
            ("receive", "Recepción", 2.0, 0.40, 1.0),
        ];
        for (slug, label, speed, ball_x, close) in ball_rows {
            let mut row_fb = rig_strip_background(label);
            let rigs: Vec<(
                crate::player_rig::PlayerRig,
                Color,
                crate::player_model::PlayerBuild,
            )> = (0..6)
                .map(|column| {
                    let phase = column as f32 / 6.0 * std::f32::consts::TAU;
                    let gait = crate::player_rig::GaitInput {
                        speed,
                        max_speed: 8.0,
                        ball: Vec2::new(ball_x, 0.06),
                        close_control: close,
                        dribble_phase: phase,
                        phase,
                        time: column as f32 * 0.11,
                        ..crate::player_rig::GaitInput::default()
                    };
                    let color = if column % 2 == 0 {
                        home_color
                    } else {
                        away_color
                    };
                    let build = crate::player_model::PlayerBuild::for_player(
                        column as u8 * 5 + 4,
                        50 + column as u8 * 8,
                        45 + column as u8 * 10,
                        false,
                    );
                    (
                        crate::player_rig::rig_for(rb_sim::PlayerPose::Run, &gait),
                        color,
                        build,
                    )
                })
                .collect();
            draw_rig_row(&mut row_fb, &rig_strip_camera(), &rigs, 0.0);
            write_bmp(&row_fb, &format!("{dir}/ball_{slug}.bmp"))?;
        }
        // Tira de acciones: intensidad creciente de remate, cabezazo, barrida y
        // estirada, para verificar que cada una tiene una silueta propia.
        let action_rows: [(&str, &str, rb_sim::PlayerPose, bool, f32); 4] = [
            ("kick", "Remate", rb_sim::PlayerPose::Kick, false, 0.0),
            ("header", "Cabezazo", rb_sim::PlayerPose::Header, false, 0.0),
            (
                "slide",
                "Barrida",
                rb_sim::PlayerPose::Slide,
                false,
                -std::f32::consts::FRAC_PI_2,
            ),
            (
                "dive",
                "Estirada",
                rb_sim::PlayerPose::Dive,
                true,
                -std::f32::consts::FRAC_PI_2,
            ),
        ];
        for (slug, label, pose, keeper, yaw) in action_rows {
            let mut row_fb = rig_strip_background(label);
            let rigs: Vec<(
                crate::player_rig::PlayerRig,
                Color,
                crate::player_model::PlayerBuild,
            )> = (0..5)
                .map(|column| {
                    // Columnas de anticipación a recuperación del gesto
                    // (`action` es el tiempo restante: 1 al empezar, 0 al final).
                    let intensity = 1.0 - (column as f32 + 0.5) / 5.0;
                    let gait = crate::player_rig::GaitInput {
                        speed: 4.0,
                        max_speed: 8.0,
                        action: intensity,
                        action_weight: 1.0,
                        keeper,
                        dive_side: 0.85,
                        phase: 0.7,
                        ..crate::player_rig::GaitInput::default()
                    };
                    let color = if column % 2 == 0 {
                        home_color
                    } else {
                        away_color
                    };
                    let build = crate::player_model::PlayerBuild::for_player(
                        column as u8 * 6 + 3,
                        45 + column as u8 * 10,
                        40 + column as u8 * 12,
                        keeper,
                    );
                    (crate::player_rig::rig_for(pose, &gait), color, build)
                })
                .collect();
            draw_rig_row(&mut row_fb, &rig_strip_camera(), &rigs, yaw);
            write_bmp(&row_fb, &format!("{dir}/action_{slug}.bmp"))?;
        }
        // Barrida cuadro a cuadro: entrada (desplome), sostén en el piso y
        // recuperación (levantarse), de perfil para leer la silueta del cuerpo.
        // Es la tira que se compara antes/después al retocar la pose.
        let mut slide_fb = rig_strip_background("Barrida · fases");
        let slide_rigs: Vec<(
            crate::player_rig::PlayerRig,
            Color,
            crate::player_model::PlayerBuild,
        )> = (0..7)
            .map(|column| {
                let phase = column as f32 / 6.0;
                let gait = crate::player_rig::GaitInput {
                    speed: 6.0,
                    max_speed: 8.0,
                    // `action` es el tiempo restante: 1 al empezar, 0 al final.
                    action: 1.0 - phase,
                    action_weight: 1.0,
                    dive_side: 0.85,
                    phase: 0.7,
                    ..crate::player_rig::GaitInput::default()
                };
                let color = if column % 2 == 0 {
                    home_color
                } else {
                    away_color
                };
                let build = crate::player_model::PlayerBuild::for_player(
                    column as u8 * 4 + 1,
                    45 + column as u8 * 8,
                    60 + column as u8 * 5,
                    false,
                );
                (
                    crate::player_rig::rig_for(rb_sim::PlayerPose::Slide, &gait),
                    color,
                    build,
                )
            })
            .collect();
        draw_rig_row(
            &mut slide_fb,
            &rig_strip_camera(),
            &slide_rigs,
            std::f32::consts::PI,
        );
        write_bmp(&mut slide_fb, &format!("{dir}/action_slide_phases.bmp"))?;

        // Ola 3: HUD por widgets, cámaras y animación en capas, con costos.
        snapshot_wave3(dir, &world, &engine, &mut match_fb, home_color, away_color)?;
        // Relato en pantalla, carteles de reglamento y kits sin choque.
        snapshot_commentary(dir, &world, &engine, &mut match_fb)?;
        // HUD híbrido moderno, cámara del último tercio y sus costos.
        snapshot_hud_modern(dir, &world, &engine, &mut match_fb, home_color, away_color)?;
        // Overlay de equipaciones (F4) encima del HUD: muestra que es un panel
        // que se abre sobre el partido y no una pantalla aparte.
        let (home, away) = friendly_teams(&state);
        let mut kit_state = crate::kit_setup::KitSetupState::new(
            KitPreferences::default(),
            home,
            away,
        );
        kit_state.set_cursor(KitRow::HomeField);
        let _ = crate::kit_setup::draw(
            &mut match_fb,
            &theme,
            &world,
            &kit_state,
            (&team_name(&state.world, home), &team_name(&state.world, away)),
        );
        write_bmp(&match_fb, &format!("{dir}/kits_overlay.bmp"))?;
    }
    // Ola 5 UI: una captura por tipo de pelota parada con el panel nuevo.
    snapshot_set_piece_ui(dir, &world, &ids)?;
    snapshot_playbook(dir, &world, &ids)?;
    // Vistas de carrera armadas con una carrera de ejemplo sobre el mismo mundo.
    snapshot_career(dir, &world, &theme)?;
    Ok(())
}

/// Capturas y costos de la ola 3 de presentación/animación.
///
/// Deja en `dir` el HUD por widgets antes/después, las variantes de tarjetas,
/// tiempo añadido y stamina, la matriz de locomoción 4x2 con y sin capas, las
/// fintas con su blending por partes y un `costs.txt` con el costo por cuadro
/// medido de cada pieza.
fn snapshot_wave3(
    dir: &str,
    world: &World,
    engine: &MatchEngine,
    fb: &mut Framebuffer,
    home_color: Color,
    away_color: Color,
) -> io::Result<()> {
    use crate::player_layers::{
        blend_layers, layered_rig, BodyPart, FeintKind, FeintMotion, LayerWeights, LocomotionSpeed,
        LocomotionState,
    };
    use crate::player_model::{player_mesh, PlayerBuild, PlayerDetail};
    use crate::player_rig::{rig_for, GaitInput, PlayerRig};
    use rb_sim::PlayerPose as SimPose;

    type RigFigure = (PlayerRig, Color, PlayerBuild);

    let ball = engine.ball.pos;
    let camera_height = world.settings.camera_height;
    let camera = match_camera(CameraMode::Broadcast, ball, camera_height);
    let sprites: Vec<PlayerSprite> = engine
        .teams
        .iter()
        .enumerate()
        .flat_map(|(team, squad)| {
            squad
                .players
                .iter()
                .filter(|player| player.on_pitch && !player.sent_off)
                .map(move |player| {
                    PlayerSprite::new(
                        player.pos,
                        player.number,
                        if team == 0 { home_color } else { away_color },
                    )
                    .with_facing(player.facing)
                })
        })
        .collect();
    let figure_build = |column: usize, keeper: bool| {
        PlayerBuild::for_player(
            column as u8 * 5 + 3,
            45 + column as u8 * 9,
            40 + column as u8 * 11,
            keeper,
        )
    };
    let figure_color = |column: usize| {
        if column % 2 == 0 {
            home_color
        } else {
            away_color
        }
    };

    // ---- HUD: antes (marcador y reloj) vs después (widgets ricos) ----
    let mut legacy = HudState::new(engine.teams[0].name.clone(), engine.teams[1].name.clone());
    legacy.home_color = home_color;
    legacy.away_color = away_color;
    legacy.home_score = engine.teams[0].score;
    legacy.away_score = engine.teams[1].score;
    let (half, clock) = crate::hud_rules::hud_clock(engine);
    legacy.half = half;
    legacy.clock_seconds = clock;
    legacy.stoppage_seconds = clock_added_time(engine);
    let mut rich = legacy.clone();
    crate::hud_rules::fill_hud(&mut rich, engine);
    if rich.controlled.is_none() {
        // Partido de QA sin control humano: la placa muestra al jugador de
        // cancha más cercano al balón, que es el que la cámara seguiría.
        let nearest = engine
            .teams
            .iter()
            .flat_map(|squad| squad.players.iter())
            .filter(|player| player.on_pitch && !player.sent_off)
            .min_by(|a, b| a.pos.distance_sq(ball).total_cmp(&b.pos.distance_sq(ball)));
        if let Some(player) = nearest {
            rich.controlled = Some(rb_render::ControlledPlayer {
                number: player.number,
                name: player.short_name.clone(),
                stamina: player.stamina.clamp(0.0, 1.0),
                color: home_color,
            });
        }
    }
    for (name, hud) in [("hud_before", &legacy), ("hud_after", &rich)] {
        fb.clear(Color::rgb(18, 70, 34));
        draw_match_view_at(fb, &camera, &StadiumStyle::default(), 0.0);
        draw_hud(fb, hud, &sprites, Some(ball));
        write_bmp(fb, &format!("{dir}/{name}.bmp"))?;
    }
    // Variantes del HUD: tarjetas combinadas, tiempo añadido y stamina baja.
    let variants: [(&str, fn(&mut HudState)); 4] = [
        ("hud_cards", |hud| {
            hud.cards[0] = rb_render::CardTally {
                yellows: 2,
                red: false,
            };
            hud.cards[1] = rb_render::CardTally {
                yellows: 1,
                red: true,
            };
        }),
        // El descuento no se anuncia a mitad de la mitad: sin cartel.
        ("hud_added_time_hidden", |hud| {
            hud.half = 2;
            hud.clock_seconds = 30 * 60;
            hud.stoppage_seconds = 180;
        }),
        // Al final de la mitad (y del partido) el cartel aparece.
        ("hud_added_time", |hud| {
            hud.half = 2;
            hud.clock_seconds = 45 * 60;
            hud.stoppage_seconds = 180;
        }),
        ("hud_stamina", |hud| {
            if let Some(controlled) = hud.controlled.as_mut() {
                controlled.stamina = 0.12;
            }
            hud.event = Some(rb_render::HudEvent::new("Gol de Local", 0.6));
        }),
    ];
    for (name, tweak) in variants {
        let mut hud = rich.clone();
        tweak(&mut hud);
        fb.clear(Color::rgb(18, 70, 34));
        draw_match_view_at(fb, &camera, &StadiumStyle::default(), 0.0);
        draw_hud(fb, &hud, &sprites, Some(ball));
        write_bmp(fb, &format!("{dir}/{name}.bmp"))?;
    }

    // Aviso de los ocho segundos del arquero (Ley 12.2): normal y urgente.
    for (name, held) in [("hud_keeper_hold", 3.0f32), ("hud_keeper_hold_urgent", 7.5)] {
        fb.clear(Color::rgb(18, 70, 34));
        draw_match_view_at(fb, &camera, &StadiumStyle::default(), 0.0);
        draw_hud(fb, &rich, &sprites, Some(ball));
        if let Some(warning) =
            crate::hud_rules::keeper_hold_warning_for(0, &engine.teams[0].name, held)
        {
            crate::hud_rules::draw_keeper_hold_card(fb, &warning);
        }
        write_bmp(fb, &format!("{dir}/{name}.bmp"))?;
    }

    // ---- Animación en capas: matriz de locomoción 4x2 ----
    let gait_for = |state: LocomotionState, phase: f32| GaitInput {
        speed: state.speed.speed_fraction() * 8.0,
        max_speed: 8.0,
        phase,
        ball: if state.has_ball {
            Vec2::new(0.45, 0.06)
        } else {
            Vec2::new(20.0, 0.0)
        },
        dribble_phase: phase * 1.4,
        close_control: if state.has_ball { 0.35 } else { 0.0 },
        time: phase * 0.1,
        ..GaitInput::default()
    };
    let clips = LocomotionState::all();
    let mut matrix_before: Vec<RigFigure> = Vec::with_capacity(clips.len());
    let mut matrix_after: Vec<RigFigure> = Vec::with_capacity(clips.len());
    for (column, state) in clips.iter().enumerate() {
        let phase = column as f32 / clips.len() as f32 * std::f32::consts::TAU;
        let gait = gait_for(*state, phase);
        matrix_before.push((
            rig_for(SimPose::Run, &gait),
            figure_color(column),
            figure_build(column, false),
        ));
        matrix_after.push((
            layered_rig(SimPose::Run, &gait, None),
            figure_color(column),
            figure_build(column, false),
        ));
    }
    let matrix_labels = |row: &mut Framebuffer| {
        for (column, state) in clips.iter().enumerate() {
            let x = 10 + column as i32 * 158;
            text::draw_text(
                row,
                x,
                332,
                &format!("#{} {}", state.clip_index(), state.label()),
                Color::rgb(235, 244, 240),
                1,
            );
            // Nombre de la velocidad una vez por par de columnas (con/sin balón).
            if column % 2 == 0 {
                text::draw_text(
                    row,
                    x,
                    344,
                    state.speed.label(),
                    Color::rgb(150, 168, 190),
                    1,
                );
            }
        }
    };
    for (slug, title, figures) in [
        (
            "anim_matrix_before",
            "Locomoción 4×2 · antes (marcha)",
            &matrix_before,
        ),
        (
            "anim_matrix_after",
            "Locomoción 4×2 · después (capas)",
            &matrix_after,
        ),
    ] {
        let mut row = rig_strip_background(title);
        draw_rig_row_at(&mut row, &rig_strip_camera(), figures, 0.0, 1.15, 10.0);
        matrix_labels(&mut row);
        write_bmp(&row, &format!("{dir}/{slug}.bmp"))?;
    }

    // ---- Fintas: cada gesto en cinco instantes ----
    let dribble_gait = gait_for(
        LocomotionState {
            speed: LocomotionSpeed::Normal,
            has_ball: true,
        },
        1.3,
    );
    for kind in FeintKind::ALL {
        let mut row = rig_strip_background(kind.label());
        let mut feint = FeintMotion::new(kind, 1.0);
        let figures: Vec<RigFigure> = (0..5)
            .map(|column| {
                if column > 0 && !feint.done() {
                    // Avance real del gesto: la duración de cada finta manda.
                    feint.advance(kind.duration() / 4.0);
                }
                (
                    layered_rig(SimPose::Run, &dribble_gait, Some(&feint)),
                    figure_color(column),
                    figure_build(column, false),
                )
            })
            .collect();
        draw_rig_row(&mut row, &rig_strip_camera(), &figures, 0.0);
        write_bmp(&row, &format!("{dir}/feint_{}.bmp", kind.slug()))?;
    }

    // ---- Blending por partes: la finta entra capa por capa ----
    let base = layered_rig(SimPose::Run, &dribble_gait, None);
    let feint = FeintMotion::at(FeintKind::StepOver, 1.0, 0.5);
    let target = crate::player_layers::feint_rig(&base, &feint);
    let mut layers: Vec<(String, RigFigure)> = vec![(
        "base".to_string(),
        (base, home_color, figure_build(0, false)),
    )];
    let mut weights = LayerWeights::all(0.0);
    for (part, weight, half) in [
        (BodyPart::Arms, 0.5, true),
        (BodyPart::Arms, 1.0, false),
        (BodyPart::Torso, 1.0, false),
        (BodyPart::Head, 0.8, false),
        (BodyPart::Legs, 0.35, false),
    ] {
        match part {
            BodyPart::Legs => weights.legs = weight,
            BodyPart::Torso => weights.torso = weight,
            BodyPart::Arms => weights.arms = weight,
            BodyPart::Head => weights.head = weight,
        }
        let composed = blend_layers(&base, &[target; 4], weights);
        layers.push((
            format!("+{}{}", part.label(), if half { " ½" } else { "" }),
            (composed, away_color, figure_build(1, false)),
        ));
    }
    let mut row = rig_strip_background("Finta por capas · paso por encima");
    let figures: Vec<RigFigure> = layers.iter().map(|(_, figure)| *figure).collect();
    draw_rig_row_at(&mut row, &rig_strip_camera(), &figures, 0.0, 1.35, 10.0);
    for (column, (label, _)) in layers.iter().enumerate() {
        text::draw_text(
            &mut row,
            12 + column as i32 * 210,
            332,
            label,
            Color::rgb(235, 244, 240),
            1,
        );
    }
    write_bmp(&row, &format!("{dir}/anim_layers.bmp"))?;

    // ---- Costo por cuadro medido (antes vs después) ----
    fn measure(iterations: u32, mut run: impl FnMut()) -> f64 {
        for _ in 0..5 {
            run();
        }
        // Tres rondas y mediana: el escritorio puede estar ocupado por otros
        // procesos y el mínimo/mediana mide el costo real, no la pausa.
        let mut samples = Vec::with_capacity(3);
        for _ in 0..3 {
            let start = Instant::now();
            for _ in 0..iterations {
                run();
            }
            samples.push(start.elapsed().as_secs_f64() * 1e6 / f64::from(iterations));
        }
        samples.sort_by(f64::total_cmp);
        samples[1]
    }
    let frames = 90u32;
    let on_pitch: Vec<&MatchPlayer> = engine
        .teams
        .iter()
        .flat_map(|squad| squad.players.iter())
        .filter(|player| player.on_pitch && !player.sent_off)
        .collect();
    let gaits: Vec<(SimPose, GaitInput)> = on_pitch
        .iter()
        .enumerate()
        .map(|(index, player)| {
            let context = PoseContext::from_player(player, ball);
            (
                player.pose(),
                GaitInput {
                    speed: context.speed,
                    max_speed: context.max_speed,
                    lateral: context.lateral,
                    move_dir: context.move_dir,
                    dive_side: context.dive_side,
                    action: context.action,
                    action_weight: 0.0,
                    keeper: context.keeper,
                    ball: context.ball,
                    close_control: context.close_control,
                    dribble_phase: context.dribble_phase,
                    phase: index as f32 * 0.37,
                    time: index as f32 * 0.11,
                    ..GaitInput::default()
                },
            )
        })
        .collect();
    let live_feints: Vec<FeintMotion> = gaits
        .iter()
        .enumerate()
        .map(|(index, _)| {
            FeintMotion::at(
                FeintKind::ALL[index % FeintKind::ALL.len()],
                if index % 2 == 0 { 1.0 } else { -1.0 },
                0.45,
            )
        })
        .collect();
    let rig_before = measure(frames, || {
        for (pose, gait) in &gaits {
            std::hint::black_box(rig_for(*pose, gait));
        }
    });
    let rig_after = measure(frames, || {
        for (index, (pose, gait)) in gaits.iter().enumerate() {
            std::hint::black_box(layered_rig(*pose, gait, Some(&live_feints[index])));
        }
    });
    let rig_layers = measure(frames, || {
        for (pose, gait) in &gaits {
            std::hint::black_box(layered_rig(*pose, gait, None));
        }
    });
    let mut animator = PoseAnimator::new();
    for player in &on_pitch {
        let context = PoseContext::from_player(player, ball);
        animator.sample_rig(player.player_id.0, player.pose(), context, 1.0 / 60.0);
    }
    let rig_live = measure(frames, || {
        for player in &on_pitch {
            let context = PoseContext::from_player(player, ball);
            animator.sample_rig(player.player_id.0, player.pose(), context, 1.0 / 60.0);
        }
    });
    let mesh_rig = layered_rig(
        SimPose::Run,
        &dribble_gait,
        Some(&FeintMotion::at(FeintKind::Roulette, 1.0, 0.5)),
    );
    let mesh_low = measure(frames, || {
        std::hint::black_box(player_mesh(
            &mesh_rig,
            home_color,
            rb_render::DEFAULT_SKIN_TONE,
            &PlayerBuild::neutral(),
            PlayerDetail::Low,
        ));
    });
    let mesh_high = measure(frames, || {
        std::hint::black_box(player_mesh(
            &mesh_rig,
            home_color,
            rb_render::DEFAULT_SKIN_TONE,
            &PlayerBuild::neutral(),
            PlayerDetail::High,
        ));
    });
    let hud_before = measure(frames, || {
        draw_hud(fb, &legacy, &sprites, Some(ball));
    });
    let hud_after = measure(frames, || {
        draw_hud(fb, &rich, &sprites, Some(ball));
    });
    let camera_single = measure(frames, || {
        std::hint::black_box(match_camera(CameraMode::Broadcast, ball, camera_height));
    });
    let mut transition = CameraShot::switching(CameraMode::Broadcast, CameraMode::Blimp);
    let camera_blend = measure(frames, || {
        transition.update(1.0 / 60.0);
        if transition.blend >= 1.0 {
            transition = CameraShot::switching(CameraMode::Blimp, CameraMode::Broadcast);
        }
        std::hint::black_box(transition.camera(ball, camera_height));
    });
    // Presupuesto de triángulos de toda la matriz x fintas.
    let mut max_low = 0;
    let mut max_high = 0;
    for state in LocomotionState::all() {
        let gait = gait_for(state, 1.1);
        for kind in FeintKind::ALL {
            for progress in [0.0f32, 0.5, 1.0] {
                let rig = layered_rig(
                    SimPose::Run,
                    &gait,
                    Some(&FeintMotion::at(kind, 1.0, progress)),
                );
                for (detail, max) in [
                    (PlayerDetail::Low, &mut max_low),
                    (PlayerDetail::High, &mut max_high),
                ] {
                    let triangles = player_mesh(
                        &rig,
                        home_color,
                        rb_render::DEFAULT_SKIN_TONE,
                        &PlayerBuild::neutral(),
                        detail,
                    )
                    .triangle_count();
                    *max = (*max).max(triangles);
                }
            }
        }
    }
    let percent = |before: f64, after: f64| {
        if before > 0.0 {
            (after - before) / before * 100.0
        } else {
            0.0
        }
    };
    let mut lines = vec![
        "Rustball · Ola 3 presentación · costo por cuadro (μs, promedio)".to_string(),
        format!("Rig de 22 jugadores · antes (rig_for):      {rig_before:8.2}"),
        format!(
            "Rig de 22 jugadores · capas + finta (peor caso): {rig_after:8.2}  ({:+.1}%)",
            percent(rig_before, rig_after)
        ),
        format!("Rig de 22 jugadores · capas sin finta:       {rig_layers:8.2}"),
        format!("Rig en vivo (PoseAnimator, 22 jugadores):   {rig_live:8.2}"),
        format!("Malla de jugador · LOD bajo:                 {mesh_low:8.2}"),
        format!("Malla de jugador · LOD alto:                 {mesh_high:8.2}"),
        format!("HUD por cuadro · antes (marcador+reloj):     {hud_before:8.2}"),
        format!(
            "HUD por cuadro · widgets:                    {hud_after:8.2}  ({:+.1}%)",
            percent(hud_before, hud_after)
        ),
        format!("Cámara por cuadro · modo simple:             {camera_single:8.2}"),
        format!("Cámara por cuadro · con transición:          {camera_blend:8.2}"),
        format!("Triángulos máx. (matriz × fintas): LOD bajo {max_low} / presupuesto 620 · LOD alto {max_high} / presupuesto 1800"),
    ];
    std::fs::write(format!("{dir}/costs.txt"), lines.join("\n"))?;
    for line in lines.drain(..) {
        println!("{line}");
    }
    Ok(())
}

/// Capturas y costos del HUD híbrido moderno y de la cámara con zoom de tercio.
///
/// Deja en `dir` el partido con clima cálido y con lluvia fría, el plano del
/// último tercio y un `costs_hudmodern.txt` con el costo por cuadro medido de
/// cada pieza (HUD clásico vs. moderno, cursor, modulación de franjas, grado de
/// clima y cuadro completo).
fn snapshot_hud_modern(
    dir: &str,
    world: &World,
    reference: &MatchEngine,
    fb: &mut Framebuffer,
    home_color: Color,
    away_color: Color,
) -> io::Result<()> {
    use std::time::Instant;

    // Partido propio en juego abierto: la captura muestra la cámara de
    // transmisión y el radar completos (el partido de referencia puede haber
    // quedado en una pelota parada con la cámara cerrada).
    let config = MatchConfig {
        home: reference.teams[0].team_id,
        away: reference.teams[1].team_id,
        rules: CompetitionRules::standard(),
        physics: world.physics,
        seed: 7,
    };
    let mut engine = MatchEngine::new(world, config);
    engine.set_human_team(Some(0));
    engine.set_time_scale(20.0);
    for _ in 0..300 {
        engine.step(1.0 / 60.0);
    }
    let kits = MatchKitColors::for_match(world, engine.teams[0].team_id, engine.teams[1].team_id);
    let ball = engine.ball.pos;
    let camera_height = world.settings.camera_height;
    let mut animator = PoseAnimator::new();
    warm_up_animator(&mut animator, &engine, 45);

    // Sprites en el mismo orden que el partido: primero el local.
    let sprites: Vec<PlayerSprite> = engine
        .teams
        .iter()
        .enumerate()
        .flat_map(|(team, squad)| {
            squad
                .players
                .iter()
                .filter(|player| player.on_pitch && !player.sent_off)
                .map(move |player| {
                    PlayerSprite::new(
                        player.pos,
                        player.number,
                        if team == 0 { home_color } else { away_color },
                    )
                    .with_facing(player.facing)
                })
        })
        .collect();
    let home_count = engine.teams[0]
        .players
        .iter()
        .filter(|player| player.on_pitch && !player.sent_off)
        .count();
    let mut hud = HudState::new(engine.teams[0].name.clone(), engine.teams[1].name.clone());
    hud.home_color = home_color;
    hud.away_color = away_color;
    hud.home_score = engine.teams[0].score;
    hud.away_score = engine.teams[1].score;
    let (half, clock) = crate::hud_rules::hud_clock(&engine);
    hud.half = half;
    hud.clock_seconds = clock;
    hud.stoppage_seconds = clock_added_time(&engine);
    hud.attack_direction = if engine.teams[0].attacking_dir > 0.0 {
        1
    } else {
        -1
    };
    crate::hud_rules::fill_hud(&mut hud, &engine);

    // Estela sintética de balón (más vieja primero) para el radar moderno.
    let trail: Vec<Vec2> = (0..8)
        .rev()
        .map(|i| ball - Vec2::new(i as f32 * 0.9, i as f32 * 0.15))
        .collect();
    // Foco sobre el jugador controlado: el cursor y la barra de potencia se ven
    // enteros en la captura (sobre el balón pueden quedar al borde).
    let player_focus = engine
        .human_team()
        .and_then(|team| {
            engine
                .controlled_index()
                .map(|index| engine.teams[team].players[index].pos)
        })
        .unwrap_or(ball);

    let shot = |fb: &mut Framebuffer,
                    engine: &MatchEngine,
                    animator: &mut PoseAnimator,
                    power: f32,
                    focus: Vec2| {
        render_match(
            fb,
            engine,
            &engine.teams[0].name,
            &engine.teams[1].name,
            kits,
            CameraMode::Broadcast,
            camera_height,
            focus,
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
            3.0,
            &trail,
            animator,
            1.0 / 60.0,
            0.0,
            power,
            None,
        );
    };

    // Despejado cálido y lluvia fría: el mismo cuadro con dos atmósferas.
    engine.set_weather(Weather::Clear);
    shot(fb, &engine, &mut animator, 0.35, player_focus);
    write_bmp(fb, &format!("{dir}/hud_warm_clear.bmp"))?;
    engine.set_weather(Weather::Rain);
    shot(fb, &engine, &mut animator, 0.85, ball);
    write_bmp(fb, &format!("{dir}/hud_cold_rain.bmp"))?;
    // Último tercio: la cámara de transmisión se cierra apenas.
    let saved_ball = engine.ball.pos;
    let controlled = engine.human_team().zip(engine.controlled_index());
    let saved_player = controlled.map(|(team, index)| engine.teams[team].players[index].pos);
    engine.ball.pos = Vec2::new(PITCH_LENGTH * 0.88, PITCH_WIDTH * 0.5);
    if let Some((team, index)) = controlled {
        engine.teams[team].players[index].pos = engine.ball.pos - Vec2::new(3.0, -2.0);
    }
    shot(
        fb,
        &engine,
        &mut animator,
        1.0,
        Vec2::new(PITCH_LENGTH * 0.88, PITCH_WIDTH * 0.5),
    );
    write_bmp(fb, &format!("{dir}/hud_final_third.bmp"))?;
    engine.ball.pos = saved_ball;
    if let (Some((team, index)), Some(position)) = (controlled, saved_player) {
        engine.teams[team].players[index].pos = position;
    }

    // ---- Costo por cuadro ----
    fn measure(iterations: u32, mut run: impl FnMut()) -> f64 {
        for _ in 0..5 {
            run();
        }
        let mut samples = Vec::with_capacity(3);
        for _ in 0..3 {
            let start = Instant::now();
            for _ in 0..iterations {
                run();
            }
            samples.push(start.elapsed().as_secs_f64() * 1e6 / f64::from(iterations));
        }
        samples.sort_by(f64::total_cmp);
        samples[1]
    }

    let camera = match_camera(CameraMode::Broadcast, ball, camera_height);
    let (cursor_pos, cursor_facing, cursor_number) = match engine.human_team().and_then(|team| {
            engine
                .controlled_index()
                .map(|index| &engine.teams[team].players[index])
        }) {
        Some(player) => (player.pos, player.facing, player.number),
        None => sprites
            .first()
            .map(|sprite| (sprite.position, sprite.facing, sprite.number))
            .unwrap_or((ball, Vec2::new(1.0, 0.0), 10)),
    };
    let marker = rb_render::CursorMarker::new(cursor_pos, home_color, "Jugador")
        .with_facing(cursor_facing)
        .with_number(cursor_number)
        .with_power(0.7);

    let classic_hud = measure(60, || draw_hud(fb, &hud, &sprites, Some(ball)));
    let modern_hud = measure(60, || {
        draw_hud_modern(fb, &hud, &sprites, Some(ball), &trail, home_count)
    });
    let cursor = measure(60, || rb_render::draw_player_cursor(fb, &camera, &marker));
    let mowing = measure(60, || {
        rb_render::draw_mowing_modulation(fb, &camera, &rb_render::MowingStyle::default());
    });
    let mood_clear = measure(60, || rb_render::draw_weather_mood(fb, Weather::Clear, 2.0));
    let mood_rain = measure(60, || rb_render::draw_weather_mood(fb, Weather::Rain, 2.0));
    let frame = measure(20, || shot(fb, &engine, &mut animator, 0.5, ball));

    let percent = |before: f64, after: f64| {
        if before > 0.0 {
            (after - before) / before * 100.0
        } else {
            0.0
        }
    };
    let lines = vec![
        "Rustball · HUD híbrido moderno · costo por cuadro (μs, mediana)".to_string(),
        format!("HUD clásico (marcador, placa, radar):        {classic_hud:8.2}"),
        format!(
            "HUD moderno (radar triángulos/estela):        {modern_hud:8.2}  ({:+.1}%)",
            percent(classic_hud, modern_hud)
        ),
        format!("Cursor + aro + barra de potencia:             {cursor:8.2}"),
        format!("Modulación de franjas (albedo/rugosidad):     {mowing:8.2}"),
        format!("Grado de clima · despejado cálido:            {mood_clear:8.2}"),
        format!("Grado de clima · lluvia fría:                 {mood_rain:8.2}"),
        format!("Cuadro completo 1280x720 (escena + HUD):      {frame:8.2}"),
        format!(
            "Presupuesto HUD moderno: {:.1}% del cuadro",
            modern_hud / frame.max(1e-9) * 100.0
        ),
    ];
    std::fs::write(format!("{dir}/costs_hudmodern.txt"), lines.join("\n"))?;
    for line in &lines {
        println!("{line}");
    }
    Ok(())
}

/// Capturas de QA del relato en pantalla, los carteles de reinicio y los kits
/// elegidos para el partido. Se dibujan sin ventana, con el mismo código que
/// usa el partido jugable.
fn snapshot_commentary(
    dir: &str,
    world: &World,
    engine: &MatchEngine,
    fb: &mut Framebuffer,
) -> io::Result<()> {
    let home = engine.teams[0].team_id;
    let away = engine.teams[1].team_id;
    let theme = menu_theme();

    // Kits del partido lado a lado, con origen y distancia perceptual.
    let mut kits_fb = Framebuffer::new(1280, 720);
    draw_kit_swatches(&mut kits_fb, world, home, away);
    write_bmp(&kits_fb, &format!("{dir}/kits_swatches.bmp"))?;

    // Ajustes del relato tal como se editan desde el menú de pantalla (F10).
    let display = DisplayConfig::default();
    let mut settings_menu = DisplayMenu::new(&display, &[(1920, 1080), (1280, 720)], (1920, 1080));
    if let Some(index) = settings_menu
        .options
        .iter()
        .position(|option| matches!(option, DisplayOption::CommentaryEnabled))
    {
        settings_menu.cursor = index;
    }
    let mut settings_fb = Framebuffer::new(1280, 720);
    draw_menu_background(&mut settings_fb, &theme);
    let audio_config = rb_audio::AudioConfig::default();
    draw_display_overlay(
        &mut settings_fb,
        &theme,
        &settings_menu,
        &display,
        &audio_config,
        None,
    );
    write_bmp(&settings_fb, &format!("{dir}/commentary_settings.bmp"))?;

    // Cuadro de partido con los kits elegidos: base de las capturas del relato.
    let kit_colors = MatchKitColors::for_match(world, home, away);
    let mut animator = PoseAnimator::new();
    warm_up_animator(&mut animator, engine, 45);
    render_match(
        fb,
        engine,
        &engine.teams[0].name,
        &engine.teams[1].name,
        kit_colors,
        CameraMode::Broadcast,
        world.settings.camera_height,
        engine.ball.pos,
        ControlProfile::default(),
        &rb_ui::MultiplayerSetup::default(),
        3.0,
        &[],
        &mut animator,
        1.0 / 60.0,
        0.0,
        0.0,
        None,
    );
    let base: Vec<u32> = fb.pixels().to_vec();

    // Relato: contexto de torneo y estadísticas del partido pasados por el
    // mismo motor que en juego.
    let narrative = MatchNarrative {
        tournament: Some(TournamentNarrative::new("Fecha 7").with_name("Liga Nacional de Ejemplo")),
        home_form: TeamForm::from_played(
            Some(3),
            Some(14),
            [MatchOutcome::Win, MatchOutcome::Win, MatchOutcome::Draw],
        ),
        away_form: TeamForm::from_played(
            Some(8),
            Some(9),
            [MatchOutcome::Loss, MatchOutcome::Draw],
        ),
    };
    let mut audio = AudioEngine::silent();
    let settings = CommentarySettings::default();
    audio.narrative_mut().set_max_lines(settings.max_lines());
    let context = narrative_context(
        engine,
        &narrative,
        vec![StadiumEvent::Goal { home: true }, StadiumEvent::Corner],
    );
    let lines = audio.observe_narrative(&context);
    let mut feed = SubtitleFeed::default();
    for line in &lines {
        feed.push_line(line);
    }
    feed.tick(0.3);
    draw_subtitles(fb, &feed, settings, false);
    write_bmp(fb, &format!("{dir}/commentary_subtitles.bmp"))?;

    // Con el relato apagado no queda ningún subtítulo sobre el mismo cuadro.
    fb.pixels_mut().copy_from_slice(&base);
    draw_subtitles(
        fb,
        &feed,
        CommentarySettings {
            enabled: false,
            ..settings
        },
        false,
    );
    write_bmp(fb, &format!("{dir}/commentary_off.bmp"))?;

    // Carteles de reglamento: cada tipo sobre el mismo cuadro del partido.
    let team = engine.teams[0].team_id;
    let player = engine.teams[0]
        .players
        .first()
        .map(|player| player.player_id)
        .unwrap_or(PlayerId(0));
    let minute = engine.clock.elapsed / 60.0;
    let cases: [(&str, RestartKind, Option<MatchEventKind>); 7] = [
        (
            "kickoff",
            RestartKind::Kickoff,
            Some(MatchEventKind::Kickoff { team }),
        ),
        (
            "throw_in",
            RestartKind::ThrowIn,
            Some(MatchEventKind::ThrowIn { team }),
        ),
        (
            "corner",
            RestartKind::Corner,
            Some(MatchEventKind::Corner { team }),
        ),
        (
            "foul",
            RestartKind::FreeKick,
            Some(MatchEventKind::Foul { team, player }),
        ),
        (
            "yellow",
            RestartKind::FreeKick,
            Some(MatchEventKind::YellowCard { team, player }),
        ),
        (
            "offside",
            RestartKind::FreeKick,
            Some(MatchEventKind::Offside { team, player }),
        ),
        (
            "penalty",
            RestartKind::Penalty,
            Some(MatchEventKind::PenaltyAwarded { team }),
        ),
    ];
    for (slug, restart, cause) in cases {
        fb.pixels_mut().copy_from_slice(&base);
        let events: Vec<MatchEvent> = cause
            .map(|kind| MatchEvent { minute, kind })
            .into_iter()
            .collect();
        let classification = classify_restart(restart, &events, engine.clock.elapsed);
        let notice = RestartNotice {
            kind: classification.kind,
            title: classification.kind.label(),
            detail: engine.teams[0].short_name.clone(),
            remaining: 1.1,
            duration: 2.2,
        };
        draw_restart_card(fb, &notice);
        write_bmp(fb, &format!("{dir}/restart_{slug}.bmp"))?;
    }
    Ok(())
}

/// Nombre corto de cada reinicio para los archivos de captura.
fn restart_slug(kind: RestartKind) -> &'static str {
    match kind {
        RestartKind::Kickoff => "kickoff",
        RestartKind::ThrowIn => "throw_in",
        RestartKind::GoalKick => "goal_kick",
        RestartKind::Corner => "corner",
        RestartKind::FreeKick => "free_kick",
        RestartKind::Penalty => "penalty",
    }
}

/// Capturas de QA de la UI de pelota parada (Ola 5): una por tipo de jugada,
/// con mira, potencia, opciones, destinos, teclas y temporizador.
///
/// Las jugadas de campo (lateral, saque de arco, córner y tiro libre) se
/// consiguen simulando partidos acelerados hasta que el equipo humano entra en
/// la ventana de decisión; el penal se arma con la API pública del motor.
fn snapshot_set_piece_ui(dir: &str, world: &World, ids: &[TeamId]) -> io::Result<()> {
    let profile = ControlProfile::default();
    let controls = rb_ui::MultiplayerSetup::default();
    let kit = MatchKitColors::for_match(world, ids[0], ids[1]);
    let mut animator = PoseAnimator::new();
    let render = |engine: &MatchEngine,
                  animator: &mut PoseAnimator,
                  controls: &rb_ui::MultiplayerSetup,
                  path: &str,
                  charge: f32|
     -> io::Result<()> {
        let mut fb = Framebuffer::new(1280, 720);
        render_match(
            &mut fb,
            engine,
            &engine.teams[0].name,
            &engine.teams[1].name,
            kit,
            CameraMode::Broadcast,
            world.settings.camera_height,
            engine.ball.pos,
            profile,
            controls,
            0.0,
            &[],
            animator,
            1.0 / 60.0,
            charge,
            0.0,
            None,
        );
        write_bmp(&fb, path)
    };

    // Cuatro jugadas de campo: se acumulan entre partidos hasta tenerlas todas.
    let field_kinds = [
        RestartKind::ThrowIn,
        RestartKind::GoalKick,
        RestartKind::Corner,
        RestartKind::FreeKick,
    ];
    let mut captured: Vec<RestartKind> = Vec::new();
    for seed in [11u64, 23, 37, 41, 53, 67, 79] {
        if captured.len() == field_kinds.len() {
            break;
        }
        let mut engine = MatchEngine::new(
            world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed,
            },
        );
        engine.set_human_team(Some(0));
        engine.set_time_scale(40.0);
        for _ in 0..40_000 {
            engine.step(1.0 / 60.0);
            let Some(kind) = engine.set_piece_kind() else {
                if engine.finished() {
                    break;
                }
                continue;
            };
            if field_kinds.contains(&kind) && !captured.contains(&kind) {
                // Mira y potencia "en uso" para que la captura muestre la UI
                // viva (flecha girada, barra cargada, destino resaltado).
                // Apuntado relativo al ataque y al centro: la captura muestra
                // la mira hacia adelante sin importar el lado de la cancha.
                let attack = engine.attacking_dir(0);
                let to_center = if engine.ball.pos.y > PITCH_WIDTH / 2.0 {
                    -1.0
                } else {
                    1.0
                };
                let aim = match kind {
                    RestartKind::Corner => Vec2::new(attack * 0.25, to_center * 0.85),
                    RestartKind::FreeKick => Vec2::new(attack * 0.75, to_center * 0.45),
                    RestartKind::GoalKick => Vec2::new(attack * 0.85, to_center * 0.35),
                    _ => Vec2::new(attack * 0.55, to_center * 0.8),
                };
                for _ in 0..12 {
                    engine.apply_input(PlayerInput::move_towards(aim));
                    engine.step(1.0 / 60.0);
                }
                engine.apply_input(PlayerInput {
                    shot_power: 0.78,
                    ..Default::default()
                });
                engine.step(1.0 / 60.0);
                // Jugadas preparadas cargadas: el HUD muestra los botones
                // asignados al contexto de esta pelota parada.
                seed_playbook(&mut engine, 0);
                render(
                    &engine,
                    &mut animator,
                    &controls,
                    &format!("{dir}/setpiece_ui_{}.bmp", restart_slug(kind)),
                    0.62,
                )?;
                captured.push(kind);
            }
            // Ejecutar para que el partido siga y aparezcan las otras jugadas.
            engine.apply_input(PlayerInput {
                shoot: true,
                shot_power: 0.7,
                ..Default::default()
            });
            engine.step(1.0 / 60.0);
            if captured.len() == field_kinds.len() {
                break;
            }
        }
    }

    // Penal: pateador y arquero humanos, cada uno con sus controles.
    let penalty_engine = |human_team: usize, seed: u64| -> MatchEngine {
        let mut engine = MatchEngine::new(
            world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed,
            },
        );
        engine.set_human_team(Some(human_team));
        engine.begin_penalty(0);
        for _ in 0..600 {
            engine.step(1.0 / 60.0);
            if engine.set_piece_kind() == Some(RestartKind::Penalty) {
                break;
            }
        }
        engine
    };
    let mut shooter = penalty_engine(0, 21);
    for _ in 0..24 {
        shooter.apply_input(PlayerInput::move_towards(Vec2::new(1.0, 0.9)));
        shooter.step(1.0 / 60.0);
    }
    shooter.apply_input(PlayerInput {
        shot_power: 0.82,
        ..Default::default()
    });
    shooter.step(1.0 / 60.0);
    render(
        &shooter,
        &mut animator,
        &controls,
        &format!("{dir}/setpiece_ui_penalty_shooter.bmp"),
        0.55,
    )?;
    // Variante con otro ejecutor elegido: la tira marca al nuevo y el balón
    // queda a su pie.
    if let Some(other) = shooter
        .set_piece_takers()
        .into_iter()
        .find(|taker| !taker.is_current)
        .map(|taker| taker.index)
    {
        if shooter.select_set_piece_taker(other) {
            render(
                &shooter,
                &mut animator,
                &controls,
                &format!("{dir}/setpiece_ui_taker.bmp"),
                0.55,
            )?;
        }
    }
    // Variante con teclado y gamepad conectados: se ven las tres ayudas.
    let mut both_devices = rb_ui::MultiplayerSetup::new(rb_ui::MatchMode::TwoPlayers);
    both_devices.set_device(0, rb_ui::SlotDevice::Keyboard(rb_ui::KeyboardBlock::Main));
    both_devices.set_device(1, rb_ui::SlotDevice::Gamepad(0));
    render(
        &shooter,
        &mut animator,
        &both_devices,
        &format!("{dir}/setpiece_ui_devices.bmp"),
        0.4,
    )?;

    let mut keeper = penalty_engine(1, 23);
    for _ in 0..30 {
        keeper.apply_input(PlayerInput::move_towards(Vec2::new(0.0, 1.0)));
        keeper.step(1.0 / 60.0);
    }
    keeper.apply_input(PlayerInput {
        shot_power: 0.5,
        ..Default::default()
    });
    keeper.step(1.0 / 60.0);
    render(
        &keeper,
        &mut animator,
        &controls,
        &format!("{dir}/setpiece_ui_penalty_keeper.bmp"),
        0.0,
    )?;
    Ok(())
}

/// Carga una biblioteca de ejemplo y asigna jugadas a todos los contextos, para
/// que las capturas del editor y el HUD del partido muestren datos reales.
fn seed_playbook(engine: &mut MatchEngine, team: usize) {
    let plays = [
        (
            22u16,
            "Córner 22",
            PlayKind::Corner,
            vec![PlayRole::NearPost, PlayRole::FarPost, PlayRole::Decoy],
        ),
        (
            23,
            "Córner 23",
            PlayKind::Corner,
            vec![PlayRole::Block, PlayRole::NearPost, PlayRole::SecondWave],
        ),
        (
            24,
            "Libre 24",
            PlayKind::FreeKick,
            vec![PlayRole::FarPost, PlayRole::ShortPass, PlayRole::CheckBack],
        ),
    ];
    for (id, name, kind, roles) in plays {
        let instructions: Vec<PlayInstruction> = roles
            .into_iter()
            .enumerate()
            .map(|(index, role)| PlayInstruction::new(role).with_delay(index as f32 * 0.15))
            .collect();
        let _ = engine.add_play(
            team,
            SetPlay::new(id, name, kind).with_instructions(instructions),
        );
    }
    for context in rb_ui::assignment_contexts() {
        for button in 1..=rb_sim::MAX_PLAY_BUTTONS {
            let play = match (context.kind, button) {
                (PlayKind::Corner, 1) => 22,
                (PlayKind::Corner, _) => 23,
                (_, 1) => 24,
                (_, 2) => 22,
                _ => 23,
            };
            let key = PlayKey {
                kind: context.kind,
                side: context.side,
                sector: context.sector,
                button,
            };
            let _ = engine.set_play_assignment(team, key, play);
        }
    }
    engine.set_play_button(team, 1);
}

/// Capturas de QA del editor de jugadas preparadas: biblioteca, movimiento
/// enfocado y matriz de asignación.
fn snapshot_playbook(dir: &str, world: &World, ids: &[TeamId]) -> io::Result<()> {
    if ids.len() < 2 {
        return Ok(());
    }
    let mut engine = MatchEngine::new(
        world,
        MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: 5,
        },
    );
    engine.set_human_team(Some(0));
    seed_playbook(&mut engine, 0);
    let editor = PlaybookEditor::from_engine(&engine, 0);
    let theme = menu_theme();
    let mut fb = Framebuffer::new(1280, 720);

    let render = |fb: &mut Framebuffer, editor: PlaybookEditor| {
        let mut menu = PauseMenu::new();
        menu.playbook = Some(editor);
        draw_playbook(fb, &menu, &theme);
    };

    render(&mut fb, editor.clone());
    write_bmp(&fb, &format!("{dir}/playbook_library.bmp"))?;
    // Foco en un movimiento del área: se resalta el token y su fila.
    let mut focused = editor.clone();
    focused.row = focused.plays().len() + PlayField::ALL.len();
    render(&mut fb, focused);
    write_bmp(&fb, &format!("{dir}/playbook_movement.bmp"))?;
    // Matriz de asignación con el botón 1 enfocado.
    let mut matrix = editor;
    matrix.page = PlaybookPage::Assignments;
    matrix.row = 0;
    matrix.matrix_button = 0;
    render(&mut fb, matrix);
    write_bmp(&fb, &format!("{dir}/playbook_assignment.bmp"))?;
    Ok(())
}

/// Semilla fija de la carrera de ejemplo usada por las capturas de QA.
const CAREER_SNAPSHOT_SEED: u64 = 0x2017_CAFE;

/// Estado de carrera determinista para las capturas de QA.
///
/// Elige el primer equipo de club (por id) que puede iniciar carrera, le asigna
/// una selección nacional y le carga actividad de mercado y contratos. No lee
/// nada del disco ni de la ventana: el mismo mundo produce siempre el mismo
/// estado.
fn career_snapshot_state(world: &World) -> Option<AppState> {
    let mut state = AppState::new(world.clone());
    // Las capturas no deben depender de los guardados que haya en la máquina.
    state.saves.clear();
    state.career_saves.clear();
    let mut teams: Vec<TeamId> = world.teams.keys().copied().collect();
    teams.sort();
    let is_club = |team: TeamId| !rb_data::international::is_national_team(world, team);
    let team = teams
        .iter()
        .copied()
        .find(|team| is_club(*team) && rb_ui::Career::new(world, *team, CAREER_SNAPSHOT_SEED).is_ok())?;
    let mut career = rb_ui::Career::new(world, team, CAREER_SNAPSHOT_SEED).ok()?;

    // Selección asignada: la pantalla de convocatoria muestra el plantel y los
    // elegibles en vez del aviso de "todavía no dirigís ninguna selección".
    if let Some(national) = rb_data::international::national_teams(world).first() {
        career.national_team = Some(national.team);
    }

    // Mercado con una oferta entrante, una renovación pedida y noticias.
    let squad = career.squad_players(world);
    if let Some(player) = squad.first().copied() {
        if let Some(footballer) = world.player(player) {
            if let Some(club) = teams
                .iter()
                .copied()
                .find(|club| *club != team && is_club(*club))
            {
                let fee = rb_ui::player_value(footballer).saturating_mul(3) / 2;
                career.market.incoming.push(rb_ui::MarketOffer {
                    player,
                    club,
                    fee: fee.max(1),
                    wage: rb_ui::player_wage(footballer),
                    years: 3,
                    kind: rb_ui::OfferKind::Transfer,
                    status: rb_ui::OfferStatus::Pending,
                    counter_fee: 0,
                });
                career.market.push_news(format!(
                    "{} preguntó por {}",
                    rb_ui::text::team_name(world, club),
                    footballer.name
                ));
            }
            career.market.pending_renewals.push(rb_ui::PendingRenewal {
                player,
                demand: rb_ui::ContractDemand::for_player(footballer, team, world, 1),
                round: 0,
            });
        }
    }

    state.career_team = Some(team);
    state.selected_team = Some(team);
    state.career = Some(career);
    Some(state)
}

/// Capturas de los modos conectados al hub: amistoso reducido, draft,
/// escalera y torneo local. Cada pantalla se captura con estado real jugado
/// (picks hechos, temporada cerrada, partidos registrados), no vacía.
fn snapshot_connected_modes(
    fb: &mut Framebuffer,
    state: &mut AppState,
    theme: &Theme,
    dir: &str,
) -> io::Result<()> {
    fn shot(
        fb: &mut Framebuffer,
        state: &AppState,
        theme: &Theme,
        dir: &str,
        name: &str,
    ) -> io::Result<()> {
        let _ = render_screen(
            fb,
            state,
            theme,
            "",
            LaunchOptions::default(),
            rb_render::Motion::settled(),
        );
        write_bmp(fb, &format!("{dir}/{name}.bmp"))
    }

    // Amistoso en 4v4: formato reducido con cancha escalada.
    state.home();
    state.navigate(Screen::FriendlySetup);
    state.friendly_format = rb_sim::MatchFormat::rush();
    shot(fb, state, theme, dir, "friendly_rush")?;
    state.friendly_format = rb_sim::MatchFormat::default();

    // Draft: configuración, tablero a medio armar y torneo posterior.
    state.home();
    state.navigate(Screen::DraftSetup);
    shot(fb, state, theme, dir, "draft_setup")?;
    let _ = state.draft.start(&state.world, 2017);
    state.navigate(Screen::DraftBoard);
    shot(fb, state, theme, dir, "draft_board")?;
    for _ in 0..6 {
        let _ = state.draft.pick_best();
    }
    shot(fb, state, theme, dir, "draft_board_mid")?;
    while !state.draft.is_finished() {
        if state.draft.pick_best().is_err() {
            break;
        }
    }
    let _ = state.draft.build_tournament(4);
    state.navigate(Screen::DraftTournament);
    shot(fb, state, theme, dir, "draft_tournament")?;

    // Escalera: hub con el calendario y el historial después de cerrar la
    // primera temporada.
    state.home();
    state.navigate(Screen::LadderHub);
    let _ = state.ladder.start(&state.world, None, 2017);
    for _ in 0..4 {
        let _ = state.ladder.play_next(&state.world);
    }
    shot(fb, state, theme, dir, "ladder_hub")?;
    while !state.ladder.season_complete() {
        if state.ladder.play_next(&state.world).is_err() {
            break;
        }
    }
    let _ = state.ladder.close_season();
    shot(fb, state, theme, dir, "ladder_history")?;

    // Torneo local: configuración y tabla con partidos jugados.
    state.home();
    state.navigate(Screen::LocalSetup);
    shot(fb, state, theme, dir, "local_setup")?;
    let _ = state.local.start(&state.world);
    for _ in 0..6 {
        let _ = state.local.play_next(&state.world, 7);
    }
    state.navigate(Screen::LocalTable);
    shot(fb, state, theme, dir, "local_table")?;
    // El resto de las capturas sigue asumiendo el flujo del amistoso: se deja
    // la navegación como estaba (si no, el siguiente `activate` elegiría una
    // fila del torneo).
    state.home();
    state.navigate(Screen::FriendlySetup);
    Ok(())
}

/// Capturas de QA de las vistas de carrera que no dependen de jugar partidos:
/// cantera, selección nacional, mercado y contratos.
fn snapshot_career(dir: &str, world: &World, theme: &Theme) -> io::Result<()> {    let Some(mut state) = career_snapshot_state(world) else {
        return Ok(());
    };
    let mut fb = Framebuffer::new(1280, 720);
    for (name, screen) in [
        ("career_academy", Screen::CareerAcademy),
        ("career_national", Screen::CareerNational),
        ("career_market", Screen::CareerMarket),
        ("career_contracts", Screen::CareerContracts),
    ] {
        state.navigate(screen);
        let _ = render_screen(
            &mut fb,
            &state,
            theme,
            "",
            LaunchOptions::default(),
            rb_render::Motion::settled(),
        );
        write_bmp(&fb, &format!("{dir}/{name}.bmp"))?;
    }
    Ok(())
}

fn write_bmp(fb: &Framebuffer, path: &str) -> io::Result<()> {
    let width = fb.width() as u32;
    let height = fb.height() as u32;
    let row_bytes = width * 4;
    let image_size = row_bytes * height;
    let file_size = 54 + image_size;

    let mut out = Vec::with_capacity(file_size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&image_size.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for y in (0..height).rev() {
        for x in 0..width {
            let color = Color(fb.pixels()[(y * width + x) as usize]);
            out.push(color.b());
            out.push(color.g());
            out.push(color.r());
            out.push(0);
        }
    }
    std::fs::write(path, out)
}

// ---------------------------------------------------------------------------
// Dibujo de pantallas
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Estilo visual de los menús (inspirado en PES/FIFA, dibujado por el proyecto)
// ---------------------------------------------------------------------------

/// Dorado de selección, como el resaltado de las listas de PES.
const GOLD: Color = Color::rgb(255, 205, 72);
/// Verde de acento para acciones positivas.
const MINT: Color = Color::rgb(78, 232, 164);

/// Paleta de menús: azul profundo, cian de acento y dorado para lo elegido.
fn menu_theme() -> Theme {
    Theme {
        background: Color::rgb(7, 12, 24),
        panel: Color::rgb(13, 23, 41),
        panel_border: Color::rgb(36, 62, 102),
        accent: Color::rgb(0, 208, 255),
        text: Color::rgb(238, 245, 253),
        dim: Color::rgb(134, 156, 184),
        error: Color::rgb(255, 96, 96),
        success: Color::rgb(76, 222, 152),
    }
}

/// Relleno con degradado vertical entre dos colores.
fn gradient_rect(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, top: Color, bottom: Color) {
    if h <= 0 || w <= 0 {
        return;
    }
    for row in 0..h {
        let t = row as f32 / h as f32;
        fb.fill_rect(x, y + row, w, 1, top.lerp(bottom, t));
    }
}

/// Fondo de menú: degradado, halo de acento y una cancha tenue de marca.
fn draw_menu_background(fb: &mut Framebuffer, theme: &Theme) {
    vmenu::draw_stadium_backdrop(fb, theme, rb_render::Motion::settled());
}

/// Igual que [`draw_menu_background`] con animación explícita.
///
/// Con `menu_animation` (Ajustes) se dibuja la escena de fútbol en vivo:
/// cancha en perspectiva, jugadores en movimiento y tribuna animada. Apagada,
/// queda el fondo de estadio estático de siempre.
fn draw_menu_background_motion(
    fb: &mut Framebuffer,
    theme: &Theme,
    motion: rb_render::Motion,
    menu_animation: bool,
) {
    if menu_animation {
        rb_render::menu_match::draw_match_backdrop(fb, theme, motion);
    } else {
        vmenu::draw_stadium_backdrop(fb, theme, motion);
    }
}

/// Encabezado del menú: barra de acento, título grande y chip de contexto.
fn draw_pes_header(
    fb: &mut Framebuffer,
    theme: &Theme,
    title: &str,
    breadcrumb: &str,
    context: &str,
) -> i32 {
    draw_pes_header_motion(
        fb,
        theme,
        title,
        breadcrumb,
        context,
        rb_render::Motion::settled(),
    )
}

/// Encabezado animado: marca, título, migas como chips y contexto a la derecha.
fn draw_pes_header_motion(
    fb: &mut Framebuffer,
    theme: &Theme,
    title: &str,
    breadcrumb: &str,
    context: &str,
    motion: rb_render::Motion,
) -> i32 {
    let width = fb.width() as i32;
    let height = 96;
    vmenu::draw_vertical_gradient(
        fb,
        0,
        0,
        width,
        height,
        Color::rgb(14, 26, 48),
        Color::rgb(6, 11, 22),
    );
    fb.fill_rect(0, 0, width, 2, theme.accent);
    fb.fill_rect(0, height - 2, width, 2, theme.panel_border);
    vmenu::draw_brand(fb, theme, 36, 20);
    fb.fill_rect(232, 22, 1, 52, theme.panel_border);

    // Chip de contexto (modo) arriba a la derecha.
    let mut title_right = width - 40;
    if !context.is_empty() {
        let label = context.to_uppercase();
        let chip_w = text::text_width(&label, 1) + 22;
        let chip_x = width - 40 - chip_w;
        vmenu::draw_chip(fb, chip_x, 24, &label, theme.text, theme.accent.shade(0.30));
        title_right = chip_x - 24;
    }

    // La marca ya muestra "Rustball": no se repite en el título.
    let title = match title.split_once(" · ") {
        Some((first, rest)) if first.eq_ignore_ascii_case("rustball") => rest,
        _ => title,
    };
    let title = title.to_uppercase();
    let title = text::truncate(&title, title_right - 252, 2);
    text::draw_text(fb, 252, 20, &title, theme.text, 2);

    // Migas de pan como chips.
    if !breadcrumb.is_empty() {
        let mut cx = 252;
        let max_x = width - 40;
        for (index, part) in breadcrumb.split(" › ").take(4).enumerate() {
            if cx > max_x - 40 {
                break;
            }
            let label = text::truncate(&part.to_uppercase(), max_x - cx - 8, 1);
            let background = theme.panel.lerp(theme.panel_border, 0.45);
            let used = vmenu::draw_chip(
                fb,
                cx,
                50,
                &label,
                if index == 0 { theme.text } else { theme.dim },
                background,
            );
            cx += used + 6;
        }
    }

    // Barra de acento que respira bajo el encabezado.
    let glow = 0.35 + 0.65 * motion.pulse(1.4);
    fb.blend_rect(
        0,
        height - 3,
        ((width as f32) * glow) as i32,
        1,
        theme.accent,
        0.55,
    );
    height + 12
}

/// Panel con borde y franja superior opcional.
fn draw_pes_panel(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    title: Option<&str>,
) {
    vmenu::draw_glass_panel(fb, x, y, w, h, 12, theme.panel, theme.panel_border, 0.35);
    if let Some(title) = title {
        fb.blend_rect(x + 1, y + 1, w - 2, 32, theme.accent, 0.12);
        vmenu::draw_section_title(fb, theme, x + 14, y + 12, title, theme.accent);
        fb.fill_rect(x + 1, y + 33, w - 2, 1, theme.panel_border);
    }
}

/// Barra inferior con chips de teclas: `[("W/S", "MOVER"), ...]`.
fn draw_hint_bar(fb: &mut Framebuffer, theme: &Theme, hints: &[(&str, &str)]) {
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let y = height - 40;
    vmenu::draw_vertical_gradient(
        fb,
        0,
        y,
        width,
        40,
        Color::rgb(8, 15, 28),
        Color::rgb(3, 6, 12),
    );
    fb.fill_rect(0, y, width, 1, theme.panel_border);
    vmenu::draw_hints(fb, theme, 40, y + 11, hints);
    vmenu::draw_icon(fb, width - 96, y + 11, 18, vmenu::Icon::Controls, theme.dim);
    text::draw_text(fb, width - 72, y + 17, "PAD", theme.dim, 1);
}

/// Menú vertical estilo PES con barra de selección y numeración.
#[allow(clippy::too_many_arguments)]
fn draw_pes_menu(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    width: i32,
    line_height: i32,
    items: &[String],
    cursor: usize,
    max_visible: usize,
    scale: i32,
) -> rb_render::MenuLayout {
    let cards: Vec<MenuCard> = items
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let label = label
                .trim_start()
                .trim_start_matches('>')
                .trim_start()
                .to_string();
            MenuCard {
                index,
                kind: card_kind_for_label(&label),
                hint: String::new(),
                label,
            }
        })
        .collect();
    let _ = scale;
    draw_nav_cards(
        fb,
        theme,
        x,
        y,
        width,
        line_height,
        &cards,
        cursor,
        max_visible,
        rb_render::Motion::settled(),
    )
}

/// Tipo visual aproximado a partir del texto de un ítem.
fn card_kind_for_label(label: &str) -> CardKind {
    let lower = label.to_lowercase();
    if lower.contains("volver") || lower.contains("atrás") || lower.contains("atras") {
        CardKind::Back
    } else if lower.contains("jugar") || lower.contains("modo") || lower.contains("partido") {
        CardKind::Play
    } else if lower.contains("formación")
        || lower.contains("formacion")
        || lower.contains("alineación")
        || lower.contains("alineacion")
    {
        CardKind::Editor
    } else if lower.contains("control")
        || lower.contains("dispositivo")
        || lower.contains("teclado")
        || lower.contains("gamepad")
    {
        CardKind::Controls
    } else if lower.contains("equipo") {
        CardKind::Team
    } else if lower.contains("jugador") {
        CardKind::Player
    } else if lower.contains("guardar") || lower.contains("cargar") {
        CardKind::Save
    } else if lower.contains("salir") {
        CardKind::Exit
    } else if lower.contains("ajuste")
        || lower.contains("sonido")
        || lower.contains("música")
        || lower.contains("musica")
        || lower.contains("pantalla")
    {
        CardKind::Settings
    } else {
        CardKind::Generic
    }
}

/// Lista de navegación como tarjetas con ícono, foco animado y entrada
/// escalonada. Devuelve las zonas clickeables de las filas visibles.
#[allow(clippy::too_many_arguments)]
fn draw_nav_cards(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    width: i32,
    line_height: i32,
    cards: &[MenuCard],
    cursor: usize,
    max_visible: usize,
    motion: rb_render::Motion,
) -> rb_render::MenuLayout {
    if cards.is_empty() {
        return rb_render::MenuLayout {
            next_y: y,
            hits: Vec::new(),
        };
    }
    let visible = max_visible.clamp(1, cards.len());
    let start = menu_window_start(cards.len(), cursor, visible);
    let mut cursor_y = y;
    let mut hits = Vec::with_capacity(visible);
    for row in 0..visible {
        let index = start + row;
        let card = &cards[index];
        let row_h = (line_height - 6).max(12);
        let entry = motion.entry_at(row, 0.045);
        let slide = ((1.0 - entry) * 28.0) as i32;
        let rect_y = cursor_y + slide;
        let focused = index == cursor;
        if card.is_heading() {
            let label = card.label.to_uppercase();
            text::draw_text(fb, x + 6, rect_y + row_h / 2 - 4, &label, theme.dim, 1);
            let line_x = x + 6 + text::text_width(&label, 1) + 10;
            fb.fill_rect(
                line_x,
                rect_y + row_h / 2,
                (width - (line_x - x) - 6).max(1),
                1,
                theme.panel_border,
            );
            hits.push((x, rect_y, width, row_h));
            cursor_y += line_height;
            continue;
        }
        let accent = accent_for_card(card.kind, theme);
        let focus = if focused {
            0.72 + 0.28 * motion.pulse(2.0)
        } else {
            0.0
        };
        vmenu::draw_menu_card(
            fb,
            theme,
            x,
            rect_y,
            width,
            row_h,
            vmenu::CardStyle::new(accent).focused(focus),
        );
        // Placa del ícono.
        let icon_size = (row_h - 14).clamp(12, 26);
        let plaque = icon_size + 10;
        let plaque_y = rect_y + (row_h - plaque) / 2;
        vmenu::blend_rounded_rect(
            fb,
            x + 14,
            plaque_y,
            plaque,
            plaque,
            6,
            accent,
            if focused { 0.30 } else { 0.14 },
        );
        vmenu::draw_icon(
            fb,
            x + 14 + (plaque - icon_size) / 2,
            plaque_y + (plaque - icon_size) / 2,
            icon_size,
            icon_for_card(card.kind),
            if focused { Color::WHITE } else { accent },
        );
        let text_x = x + 14 + plaque + 12;
        let label = text::truncate(&card.label, width - (text_x - x) - 40, 2);
        text::draw_text(
            fb,
            text_x,
            rect_y + 7,
            &label,
            if focused {
                theme.text
            } else {
                theme.text.lerp(theme.dim, 0.30)
            },
            2,
        );
        if row_h >= 38 && !card.hint.is_empty() {
            let hint = text::truncate(&card.hint, width - (text_x - x) - 36, 1);
            text::draw_text(fb, text_x, rect_y + 25, &hint, theme.dim, 1);
        }
        if focused {
            vmenu::draw_arrow(
                fb,
                x + width - 24,
                rect_y + row_h / 2 - 5,
                10,
                vmenu::Arrow::Right,
                GOLD,
            );
        }
        hits.push((x, rect_y, width, row_h));
        cursor_y += line_height;
    }
    if start > 0 {
        vmenu::draw_scroll_markers(fb, x + width - 12, y - 11, true, false, theme.dim);
    }
    if start + visible < cards.len() {
        vmenu::draw_scroll_markers(fb, x + width - 12, cursor_y + 2, false, true, theme.dim);
    }
    rb_render::MenuLayout {
        next_y: cursor_y,
        hits,
    }
}

/// Ícono del lenguaje visual para cada tipo de tarjeta.
fn icon_for_card(kind: CardKind) -> vmenu::Icon {
    use vmenu::Icon;
    match kind {
        CardKind::Play => Icon::Play,
        CardKind::Team => Icon::Team,
        CardKind::Player => Icon::Player,
        CardKind::Competition => Icon::Competition,
        CardKind::Career => Icon::Career,
        CardKind::Legend => Icon::Legend,
        CardKind::Training => Icon::Training,
        CardKind::Editor => Icon::Editor,
        CardKind::Settings => Icon::Settings,
        CardKind::Save => Icon::Save,
        CardKind::Exit => Icon::Exit,
        CardKind::Back => Icon::Back,
        CardKind::Home => Icon::Home,
        CardKind::Market => Icon::Market,
        CardKind::Contract => Icon::Contract,
        CardKind::Stats => Icon::Stats,
        CardKind::Calendar => Icon::Calendar,
        CardKind::Controls => Icon::Controls,
        CardKind::Display => Icon::Display,
        CardKind::Audio => Icon::Audio,
        CardKind::Search => Icon::Search,
        CardKind::Sort => Icon::Sort,
        CardKind::Edit => Icon::Editor,
        CardKind::Confirm => Icon::Confirm,
        CardKind::Generic => Icon::Generic,
        CardKind::Heading => Icon::Heading,
    }
}

/// Color de acento por tipo de tarjeta.
fn accent_for_card(kind: CardKind, theme: &Theme) -> Color {
    match kind {
        CardKind::Play => MINT,
        CardKind::Competition => GOLD,
        CardKind::Career => theme.accent,
        CardKind::Legend => Color::rgb(186, 140, 255),
        CardKind::Training => Color::rgb(255, 150, 80),
        CardKind::Editor => Color::rgb(110, 170, 255),
        CardKind::Settings | CardKind::Display | CardKind::Audio => Color::rgb(150, 170, 200),
        CardKind::Save => Color::rgb(90, 220, 210),
        CardKind::Exit => Color::rgb(255, 110, 110),
        CardKind::Team | CardKind::Player => Color::rgb(120, 220, 255),
        CardKind::Market | CardKind::Contract => Color::rgb(255, 190, 120),
        CardKind::Stats => Color::rgb(120, 230, 170),
        CardKind::Calendar => Color::rgb(170, 200, 255),
        CardKind::Controls => Color::rgb(200, 160, 255),
        CardKind::Search | CardKind::Sort => theme.dim,
        CardKind::Back | CardKind::Home => theme.dim,
        CardKind::Edit | CardKind::Confirm => GOLD,
        CardKind::Generic | CardKind::Heading => theme.accent,
    }
}

/// Chip pequeño estilo botón, con estado seleccionado.
fn draw_button(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    label: &str,
    selected: bool,
    primary: bool,
) {
    let accent = if primary { GOLD } else { theme.accent };
    let focus = if selected { 1.0 } else { 0.0 };
    vmenu::draw_menu_card(
        fb,
        theme,
        x,
        y,
        w,
        h,
        vmenu::CardStyle::new(accent).focused(focus),
    );
    if selected {
        vmenu::blend_rounded_rect(fb, x + 1, y + 1, w - 2, h - 2, 7, accent, 0.18);
    }
    let scale = if h >= 28 { 2 } else { 1 };
    let label = text::truncate(label, w - 16, scale);
    text::draw_text(
        fb,
        x + (w - text::text_width(&label, scale)) / 2,
        y + (h - text::text_height(scale)) / 2,
        &label,
        if selected {
            Color::WHITE
        } else if primary {
            GOLD
        } else {
            theme.text
        },
        scale,
    );
}

fn render_screen(
    fb: &mut Framebuffer,
    state: &AppState,
    theme: &Theme,
    prompt_buffer: &str,
    launch: LaunchOptions,
    motion: rb_render::Motion,
) -> Vec<MenuHit> {
    let view = state.view();
    if state.screen == Screen::MainMenu {
        return render_main_menu(fb, state, &view, theme, launch, motion);
    }
    if state.screen == Screen::FriendlySetup {
        return render_friendly_setup(fb, state, &view, theme, prompt_buffer, launch, motion);
    }
    if state.screen == Screen::ControlsSetup {
        return render_controls_setup(fb, state, &view, theme, launch, motion);
    }
    if state.screen == Screen::TeamPicker {
        return render_team_picker_screen(fb, state, &view, theme, launch, motion);
    }
    render_generic_screen(fb, state, &view, theme, prompt_buffer, launch, motion)
}

fn render_generic_screen(
    fb: &mut Framebuffer,
    state: &AppState,
    view: &rb_ui::ScreenView,
    theme: &Theme,
    prompt_buffer: &str,
    launch: LaunchOptions,
    motion: rb_render::Motion,
) -> Vec<MenuHit> {
    let mut menu_hits: Vec<MenuHit> = Vec::new();
    draw_menu_background_motion(fb, theme, motion, launch.menu_animation);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let context = view.mode.label().to_uppercase();
    let header_y =
        draw_pes_header_motion(fb, theme, &view.title, &view.breadcrumb, &context, motion);
    let panel_x = 40;
    let panel_y = header_y;
    let panel_w = (width - 80).max(160);
    let panel_h = (height - panel_y - 52).max(80);
    let menu_w = ((panel_w * 46) / 100).clamp(320, 620).min(panel_w - 160);
    let hero_x = panel_x + menu_w + 16;
    let hero_w = (panel_x + panel_w - hero_x).max(120);

    // Columna izquierda: menú visual de tarjetas.
    draw_pes_panel(fb, theme, panel_x, panel_y, menu_w, panel_h, Some("MENÚ"));
    let content_x = panel_x + 16;
    let content_w = menu_w - 32;
    let y = panel_y + 44;
    let prompt_height = if view.prompt.is_some() {
        text::text_height(2) * 3 + 26
    } else {
        0
    };
    let message_height = if view.message.is_some() { 52 } else { 0 };
    let bottom = panel_y + panel_h - 14;
    let list_bottom = bottom - prompt_height - message_height - 8;
    let line_height = 48;
    let max_visible = (((list_bottom - y) / line_height).max(1) as usize).min(12);
    let cards = rb_ui::cards_from_menu(&state.menu_items());
    let layout = draw_nav_cards(
        fb,
        theme,
        content_x,
        y,
        content_w,
        line_height,
        &cards,
        state.cursor,
        max_visible,
        motion,
    );
    // Las zonas clickeables se indexan por ítem absoluto del menú y no incluyen
    // encabezados: clickear un encabezado no elige el equipo que sigue.
    let start = menu_window_start(cards.len(), state.cursor, max_visible);
    for (row, rect) in layout.hits.into_iter().enumerate() {
        let index = start + row;
        if cards
            .get(index)
            .map(|card| card.is_heading())
            .unwrap_or(true)
        {
            continue;
        }
        menu_hits.push(MenuHit { index, rect });
    }

    let mut cursor_bottom = bottom;
    if let Some(message) = &view.message {
        draw_message(
            fb,
            theme,
            content_x,
            cursor_bottom - message_height + 8,
            content_w,
            Some((&message.text, message.error)),
            1,
        );
        cursor_bottom -= message_height;
    }
    if let Some(prompt) = &view.prompt {
        let hint = format!("actual: {} · {}", prompt.current, prompt.hint);
        draw_prompt(
            fb,
            theme,
            content_x,
            cursor_bottom - prompt_height,
            content_w,
            &prompt.label,
            prompt_buffer,
            &hint,
            2,
        );
    }

    // Columna derecha: héroe contextual (equipo, modo, competencia).
    draw_hero_panel(
        fb, theme, hero_x, panel_y, hero_w, panel_h, state, view, &cards, motion,
    );

    let mut hints: Vec<(&str, &str)> = if view.prompt.is_some() {
        vec![
            ("ENTER", "CONFIRMAR"),
            ("ESC", "CANCELAR"),
            ("BACKSPACE", "BORRAR"),
        ]
    } else {
        vec![
            ("W/S", "MOVER"),
            ("ENTER", "ELEGIR"),
            ("1-9", "ATAJO"),
            ("B", "VOLVER"),
            ("MOUSE", "CLIC"),
        ]
    };
    if state.multiplayer.human_count() > 1 {
        hints.push(("F2", "MODO"));
    }
    if launch.player_lock {
        hints.push(("F3", "JUGADOR"));
    }
    draw_hint_bar(fb, theme, &hints);
    menu_hits
}

// ---------------------------------------------------------------------------
// Menú principal
// ---------------------------------------------------------------------------

/// Dibuja el menú principal: encabezado de marca, grilla de tarjetas grandes,
/// panel de estado del mundo y pie de teclas por dispositivo.
fn render_main_menu(
    fb: &mut Framebuffer,
    state: &AppState,
    view: &rb_ui::ScreenView,
    theme: &Theme,
    launch: LaunchOptions,
    motion: rb_render::Motion,
) -> Vec<MenuHit> {
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let cards = rb_ui::cards_from_menu(&state.menu_items());
    let layout = MainMenuLayout::for_size(width, height, cards.len());
    draw_menu_background_motion(fb, theme, motion, launch.menu_animation);
    let display_hit = draw_main_header(fb, theme, state, view, launch.screen, &layout, motion);
    let mut hits = draw_main_cards(fb, theme, state, &cards, &layout, motion);
    if let Some(hit) = display_hit {
        hits.push(hit);
    }
    if let Some(status) = layout.status {
        draw_main_status(
            fb,
            theme,
            status,
            state,
            &cards,
            state.cursor,
            launch.screen,
            motion,
        );
    }
    let profile = MenuControlProfile::from_setup(&state.multiplayer);
    draw_main_footer(
        fb,
        theme,
        layout.footer,
        &rb_ui::footer_groups(profile),
        layout.footer_stacked(),
    );
    hits
}

/// Encabezado: marca, título, subtítulo, migas y chips de contexto a la
/// derecha (versión, temporada, mundo y pantalla).
fn draw_main_header(
    fb: &mut Framebuffer,
    theme: &Theme,
    state: &AppState,
    view: &rb_ui::ScreenView,
    screen: ScreenInfo,
    layout: &MainMenuLayout,
    motion: rb_render::Motion,
) -> Option<MenuHit> {
    let width = layout.header.w;
    let height = layout.header.h;
    if width <= 0 || height <= 0 {
        return None;
    }
    vmenu::draw_vertical_gradient(
        fb,
        0,
        0,
        width,
        height,
        Color::rgb(14, 26, 48),
        Color::rgb(6, 11, 22),
    );
    fb.fill_rect(0, 0, width, 2, theme.accent);
    fb.fill_rect(0, height - 2, width, 2, theme.panel_border);

    let wide = width >= 720;
    vmenu::draw_brand(
        fb,
        theme,
        if wide { 36 } else { 12 },
        if wide { 20 } else { 8 },
    );
    if wide {
        fb.fill_rect(232, 22, 1, 52, theme.panel_border);
    }

    // Chips de la derecha: versión, temporada, mundo y pantalla.
    let mut right_w = 0;
    let mut display_hit = None;
    if wide {
        let version = format!("v{}", env!("CARGO_PKG_VERSION"));
        let display = screen.label().to_uppercase();
        let headline = rb_ui::world_headline(state);
        right_w = (text::text_width(&version, 1) + 16)
            .max(text::text_width(&display, 1) + 16)
            .max(text::text_width(&headline, 1));

        vmenu::draw_chip(
            fb,
            width - 40 - text::text_width(&version, 1) - 16,
            14,
            &version,
            theme.dim,
            theme.panel.lerp(theme.panel_border, 0.35),
        );
        text::draw_text(
            fb,
            width - 40 - text::text_width(&headline, 1),
            42,
            &headline,
            theme.dim,
            1,
        );
        let chip_x = width - 40 - text::text_width(&display, 1) - 16;
        let chip_w = vmenu::draw_chip(
            fb,
            chip_x,
            56,
            &display,
            theme.text,
            theme.panel.lerp(theme.accent, 0.22),
        );
        display_hit = Some(MenuHit {
            index: MENU_OPEN_DISPLAY,
            rect: (chip_x, 56, chip_w, 18),
        });
    }

    // Título de la pantalla (la marca ya dice "Rustball").
    let title = match view.title.split_once(" · ") {
        Some((first, rest)) if first.eq_ignore_ascii_case("rustball") => rest,
        _ => view.title.as_str(),
    }
    .to_uppercase();
    let title_x = if wide { 252 } else { 12 };
    let title_y = if wide { 16 } else { 34 };
    let available = (width - 40 - right_w - 24 - title_x).max(60);
    let title = text::truncate(&title, available, 2);
    text::draw_text(fb, title_x, title_y, &title, theme.text, 2);
    if wide {
        let subtitle = text::truncate(state.screen.help(), available, 1);
        text::draw_text(fb, title_x, 40, &subtitle, theme.dim, 1);
        // Migas de pan: inicio › menú principal.
        let mut cx = title_x;
        let max_x = width - 40 - right_w - 24;
        for (index, part) in ["INICIO", "MENÚ PRINCIPAL"].iter().enumerate() {
            if cx > max_x - 40 {
                break;
            }
            let label = text::truncate(part, max_x - cx - 8, 1);
            let background = theme.panel.lerp(theme.panel_border, 0.45);
            let used = vmenu::draw_chip(
                fb,
                cx,
                56,
                &label,
                if index == 0 { theme.text } else { theme.dim },
                background,
            );
            cx += used + 6;
            if index == 0 {
                vmenu::draw_arrow(fb, cx, 62, 6, vmenu::Arrow::Right, theme.dim);
                cx += 12;
            }
        }
    }

    // Barra de acento que respira bajo el encabezado.
    let glow = 0.35 + 0.65 * motion.pulse(1.4);
    fb.blend_rect(
        0,
        height - 3,
        ((width as f32) * glow) as i32,
        1,
        theme.accent,
        0.55,
    );
    display_hit
}

/// Grilla de tarjetas grandes con ícono, color, descripción y atajo. Devuelve
/// las zonas clickeables de cada tarjeta.
fn draw_main_cards(
    fb: &mut Framebuffer,
    theme: &Theme,
    state: &AppState,
    cards: &[MenuCard],
    layout: &MainMenuLayout,
    motion: rb_render::Motion,
) -> Vec<MenuHit> {
    let mut hits = Vec::new();
    let mut position = 0;
    for (index, card) in cards.iter().enumerate() {
        let Some(rect) = layout.card(index) else {
            continue;
        };
        if card.is_heading() {
            continue;
        }
        let entry = motion.entry_at(index, 0.05);
        let x = rect.x - ((1.0 - entry) * 14.0) as i32;
        let y = rect.y + ((1.0 - entry) * 24.0) as i32;
        let focused = card.index == state.cursor;
        let accent = accent_for_card(card.kind, theme);
        let focus = if focused {
            0.72 + 0.28 * motion.pulse(2.2)
        } else {
            0.0
        };
        if focused {
            vmenu::blend_rounded_rect(fb, x - 3, y - 3, rect.w + 6, rect.h + 6, 11, accent, 0.12);
        }
        vmenu::draw_menu_card(
            fb,
            theme,
            x,
            y,
            rect.w,
            rect.h,
            vmenu::CardStyle::new(accent).focused(focus),
        );
        if focused {
            draw_focus_corners(fb, (x, y, rect.w, rect.h), accent, 10);
        }
        // Placa del ícono.
        let compact = rect.h < 56;
        let icon = if compact {
            (rect.h - 12).clamp(12, 26)
        } else {
            (rect.h - 40).clamp(24, 52)
        };
        let plaque = icon + if compact { 8 } else { 16 };
        let plaque_x = x + 14;
        let plaque_y = y + (rect.h - plaque) / 2;
        vmenu::blend_rounded_rect(
            fb,
            plaque_x,
            plaque_y,
            plaque,
            plaque,
            7,
            accent,
            if focused { 0.32 } else { 0.14 },
        );
        vmenu::draw_icon(
            fb,
            plaque_x + (plaque - icon) / 2,
            plaque_y + (plaque - icon) / 2,
            icon,
            icon_for_card(card.kind),
            if focused { Color::WHITE } else { accent },
        );
        let text_x = plaque_x + plaque + 14;
        let right = if compact { 14 } else { 88 };
        let text_w = (x + rect.w - text_x - right).max(24);
        let label_color = if focused {
            theme.text
        } else {
            theme.text.lerp(theme.dim, 0.30)
        };
        if compact {
            let label = text::truncate(&card.label, text_w, 1);
            text::draw_text(
                fb,
                text_x,
                y + (rect.h - text::text_height(1)) / 2,
                &label,
                label_color,
                1,
            );
        } else {
            let label = text::truncate(&card.label, text_w, 2);
            text::draw_text(fb, text_x, y + rect.h / 2 - 18, &label, label_color, 2);
            if rect.h >= 56 {
                let hint = text::truncate(&card.hint, text_w, 1);
                text::draw_text(fb, text_x, y + rect.h / 2 + 4, &hint, theme.dim, 1);
            }
            if let Some(shortcut) = rb_ui::shortcut_label(position) {
                vmenu::draw_shortcut_badge(fb, theme, x + rect.w - 34, y + 10, &shortcut, accent);
            }
            if focused {
                vmenu::draw_arrow(
                    fb,
                    x + rect.w - 26,
                    y + rect.h - 24,
                    10,
                    vmenu::Arrow::Right,
                    GOLD,
                );
            }
        }
        hits.push(MenuHit {
            index: card.index,
            rect: (x, y, rect.w, rect.h),
        });
        position += 1;
    }
    hits
}

/// Esquinas en L del foco: refuerzan la tarjeta activa sin recargar el cuadro.
fn draw_focus_corners(fb: &mut Framebuffer, rect: (i32, i32, i32, i32), color: Color, len: i32) {
    // Se dibujan por dentro del borde redondeado para no quedar flotando.
    let (x, y, w, h) = (rect.0 + 3, rect.1 + 3, rect.2 - 6, rect.3 - 6);
    let len = len.min(w / 3).min(h / 3).max(2);
    if w < 8 || h < 8 {
        return;
    }
    // Superior izquierda y derecha.
    fb.fill_rect(x, y, len, 2, color);
    fb.fill_rect(x, y, 2, len, color);
    fb.fill_rect(x + w - len, y, len, 2, color);
    fb.fill_rect(x + w - 2, y, 2, len, color);
    // Inferior izquierda y derecha.
    fb.fill_rect(x, y + h - 2, len, 2, color);
    fb.fill_rect(x, y + h - len, 2, len, color);
    fb.fill_rect(x + w - len, y + h - 2, len, 2, color);
    fb.fill_rect(x + w - 2, y + h - len, 2, len, color);
}

/// Panel de estado: foco actual como emblema, club activo y datos del mundo.
#[allow(clippy::too_many_arguments)]
fn draw_main_status(
    fb: &mut Framebuffer,
    theme: &Theme,
    rect: rb_ui::hub::Rect,
    state: &AppState,
    cards: &[MenuCard],
    cursor: usize,
    screen: ScreenInfo,
    motion: rb_render::Motion,
) {
    let (x, y, w, h) = (rect.x, rect.y, rect.w, rect.h);
    if w < 120 || h < 220 {
        return;
    }
    let x = x + ((1.0 - motion.entry()) * 24.0) as i32;
    vmenu::draw_glass_panel(
        fb,
        x,
        y,
        w,
        h,
        12,
        theme.panel,
        theme.panel_border,
        0.45 + 0.25 * motion.pulse(1.6),
    );
    vmenu::draw_section_title(fb, theme, x + 16, y + 14, "ESTADO DEL MUNDO", theme.accent);

    let focused = cards
        .get(cursor)
        .filter(|card| !card.is_heading())
        .or_else(|| cards.iter().find(|card| !card.is_heading()));
    let kind = focused.map(|card| card.kind).unwrap_or(CardKind::Generic);
    let accent = accent_for_card(kind, theme);
    let cx = x + w / 2;
    let emblem_r = (w / 10).clamp(26, 42);
    let cy = y + 60 + emblem_r;
    vmenu::draw_mode_emblem(fb, cx, cy, emblem_r, icon_for_card(kind), accent, motion);
    let title = focused
        .map(|card| card.label.to_uppercase())
        .unwrap_or_default();
    let title = text::truncate(&title, w - 40, 2);
    text::draw_text_centered(fb, cx, cy + emblem_r + 12, &title, theme.text, 2);
    if let Some(card) = focused {
        let hint = text::truncate(&card.hint, w - 40, 1);
        text::draw_text_centered(fb, cx, cy + emblem_r + 32, &hint, theme.dim, 1);
    }
    let divider_y = cy + emblem_r + 46;
    vmenu::draw_divider(fb, x + 16, divider_y, w - 32, theme.panel_border, accent);

    // Club activo con escudo.
    let mut row_y = divider_y + 12;
    if let Some(team_id) = rb_ui::featured_team(state) {
        if let Some(team) = state.world.team(team_id) {
            let primary = Color::from_hex(&team.colors.primary).unwrap_or(accent);
            let secondary = Color::from_hex(&team.colors.secondary).unwrap_or(Color::WHITE);
            vmenu::draw_team_badge(fb, x + 16, row_y, 46, &team.name, primary, secondary, None);
            let info_x = x + 74;
            let info_w = (x + w - info_x - 16).max(24);
            text::draw_text(
                fb,
                info_x,
                row_y + 2,
                &text::truncate(&team.name, info_w, 2),
                theme.text,
                2,
            );
            let league = rb_ui::picker::team_league(&state.world, team_id);
            let sub = if league.is_empty() {
                team.code.clone()
            } else {
                league
            };
            text::draw_text(
                fb,
                info_x,
                row_y + 22,
                &text::truncate(&sub, info_w, 1),
                theme.dim,
                1,
            );
            row_y += 58;
        }
    }

    // Filas de estado (EQUIPO ya se muestra arriba con el escudo).
    let lines = rb_ui::status_lines(state, screen);
    let rows = lines.len().saturating_sub(1) as i32;
    let dock_y = y + h - 56;
    let row_step = if rows > 0 {
        ((dock_y - 24 - row_y) / rows).clamp(24, 40)
    } else {
        24
    };
    for line in lines.iter().skip(1) {
        vmenu::draw_status_row(
            fb,
            theme,
            x + 16,
            row_y,
            w - 32,
            line.label,
            &line.value,
            status_tone_color(line.tone, theme),
        );
        row_y += row_step;
    }

    // Muelle de íconos y medidor de foco al pie del panel.
    if dock_y > row_y {
        text::draw_text(
            fb,
            x + 16,
            dock_y - 14,
            &format!("{:02} / {:02}", cursor + 1, cards.len()),
            theme.dim,
            1,
        );
        vmenu::draw_meter(
            fb,
            x + 72,
            dock_y - 8,
            w - 88,
            4,
            (cursor as f32 + 1.0) / cards.len().max(1) as f32,
            GOLD,
            theme.panel_border,
        );
        draw_menu_dock(fb, theme, x + 16, dock_y, w - 32, cards, cursor, accent);
    }
}

/// Color del valor de una fila de estado según su tono.
fn status_tone_color(tone: StatusTone, theme: &Theme) -> Color {
    match tone {
        StatusTone::Normal => theme.text,
        StatusTone::Accent => theme.accent,
        StatusTone::Good => MINT,
        StatusTone::Muted => theme.dim,
    }
}

/// Pie de teclas: agrupado por dispositivo. En ventanas angostas cada grupo va
/// en su propia fila.
fn draw_main_footer(
    fb: &mut Framebuffer,
    theme: &Theme,
    rect: rb_ui::hub::Rect,
    groups: &[HintGroup],
    stacked: bool,
) {
    if rect.w <= 0 || rect.h <= 0 {
        return;
    }
    vmenu::draw_vertical_gradient(
        fb,
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        Color::rgb(8, 15, 28),
        Color::rgb(3, 6, 12),
    );
    fb.fill_rect(rect.x, rect.y, rect.w, 1, theme.panel_border);
    let margin = (rect.w / 32).clamp(12, 40);
    if stacked {
        let mut y = rect.y + 8;
        for group in groups {
            draw_hint_group(fb, theme, margin, y, rect.w - margin * 2, group);
            y += 24;
        }
    } else {
        let keyboard = groups.iter().find(|group| group.device == Device::Keyboard);
        let pad = groups.iter().find(|group| group.device == Device::Pad);
        let pad_w = pad.map(hint_group_width).unwrap_or(0);
        if let Some(group) = keyboard {
            let keyboard_max = (rect.w - margin * 2 - pad_w - 24).max(120);
            draw_hint_group(fb, theme, margin, rect.y + 14, keyboard_max, group);
        }
        if let Some(group) = pad {
            let wanted = hint_group_width(group);
            let x = (rect.w - margin - wanted).max(margin);
            draw_hint_group(fb, theme, x, rect.y + 14, rect.w - margin - x, group);
        }
    }
}

/// Ancho que necesita un grupo del pie ya dibujado.
fn hint_group_width(group: &HintGroup) -> i32 {
    let mut width = text::text_width(group.device.label(), 1) + 16 + 10;
    for (key, label) in &group.hints {
        width += text::text_width(key, 1) + 12 + 6 + text::text_width(label, 1) + 20;
    }
    width
}

/// Dibuja un grupo de teclas y devuelve el ancho usado, recortando lo que no
/// entra en `max_w`.
fn draw_hint_group(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    max_w: i32,
    group: &HintGroup,
) -> i32 {
    let accent = if group.device == Device::Pad {
        GOLD
    } else {
        theme.accent
    };
    let mut cx = x;
    cx += vmenu::draw_chip(
        fb,
        cx,
        y,
        group.device.label(),
        theme.text,
        theme.panel.lerp(accent, 0.25),
    ) + 10;
    for (key, label) in &group.hints {
        let item_w = text::text_width(key, 1) + 12 + 6 + text::text_width(label, 1) + 20;
        if cx + item_w > x + max_w {
            break;
        }
        cx += vmenu::draw_keycap(fb, theme, cx, y, key) + 6;
        text::draw_text(fb, cx, y + 6, label, theme.dim, 1);
        cx += text::text_width(label, 1) + 20;
    }
    cx - x
}

/// Equipo que conviene mostrar en el héroe según la pantalla actual.
fn hero_team(state: &AppState) -> Option<TeamId> {
    let candidate = match state.screen {
        Screen::FriendlySetup | Screen::ControlsSetup => {
            state.friendly_home.or(state.friendly_away)
        }
        // La pantalla de selección muestra a la selección dirigida.
        Screen::CareerNational => state
            .career
            .as_ref()
            .and_then(|career| career.national_team)
            .or(state.career_team)
            .or(state.selected_team),
        Screen::CareerHub
        | Screen::CareerTable
        | Screen::CareerMarket
        | Screen::CareerSquad
        | Screen::CareerContracts
        | Screen::CareerHistory
        | Screen::CareerJobs => state.career_team.or(state.selected_team),
        Screen::TeamEditor
        | Screen::TeamSquad
        | Screen::TeamList
        | Screen::PlayerList
        | Screen::PlayerEditor
        | Screen::PlayerAttributes
        | Screen::TeamPicker
        | Screen::PlayerPicker => state.selected_team,
        _ => None,
    };
    candidate.filter(|team| state.world.team(*team).is_some())
}

/// Panel del perfil de progreso: todas las líneas de medallas, récords,
/// estadísticas y barras, sin el emblema grande del héroe genérico.
fn draw_profile_hero(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    view: &rb_ui::ScreenView,
) {
    vmenu::draw_glass_panel(fb, x, y, w, h, 12, theme.panel, theme.panel_border, 0.6);
    text::draw_text(fb, x + 24, y + 20, "PROGRESO LOCAL", theme.accent, 2);
    text::draw_text(
        fb,
        x + 24,
        y + 44,
        "Medallas por actividad · récords · estadísticas acumuladas",
        theme.dim,
        1,
    );
    let line_height = text::text_height(1) + 5;
    let max_lines = (((h - 76) / line_height).max(1) as usize).min(view.lines.len());
    let lines: Vec<String> = view.lines.iter().take(max_lines).cloned().collect();
    draw_lines(fb, theme, x + 24, y + 68, w - 48, &lines, 1);
}

/// Panel derecho del menú genérico: arte contextual y datos reales.
#[allow(clippy::too_many_arguments)]
fn draw_hero_panel(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    state: &AppState,
    view: &rb_ui::ScreenView,
    cards: &[MenuCard],
    motion: rb_render::Motion,
) {
    if w < 120 || h < 100 {
        return;
    }
    let entry = motion.entry();
    let x = x + ((1.0 - entry) * 36.0) as i32;
    // El perfil de progreso usa todo el panel: medallas, récords, estadísticas
    // y barras no entran en el resumen de cinco líneas del héroe genérico.
    if state.screen == Screen::Profile {
        draw_profile_hero(fb, theme, x, y, w, h, view);
        return;
    }
    // Los modos con mucho detalle (calendario, historial, tablas, llaves) usan
    // el panel completo en vez del resumen de cinco líneas del héroe.
    if matches!(
        state.screen,
        Screen::LadderHub
            | Screen::LocalTable
            | Screen::DraftTournament
            | Screen::DraftBoard
    ) {
        draw_mode_lines_hero(fb, theme, x, y, w, h, view);
        return;
    }
    vmenu::draw_glass_panel(
        fb,
        x,
        y,
        w,
        h,
        12,
        theme.panel,
        theme.panel_border,
        0.45 + 0.25 * motion.pulse(1.6),
    );
    let focused = cards
        .get(state.cursor)
        .filter(|card| !card.is_heading())
        .or_else(|| cards.iter().find(|card| !card.is_heading()));
    let kind = focused.map(|card| card.kind).unwrap_or(CardKind::Generic);
    let accent = accent_for_card(kind, theme);
    // Marca de agua enorme del ícono del foco.
    let watermark = (w.min(h) / 4).clamp(48, 120);
    vmenu::draw_icon(
        fb,
        x + w - watermark - 24,
        y + h - watermark - 46,
        watermark,
        icon_for_card(kind),
        theme.panel.lerp(theme.panel_border, 0.35),
    );
    let team = hero_team(state);
    if let Some(team) = team {
        draw_team_hero(fb, theme, x, y, w, h, state, team, accent, motion);
    } else {
        draw_mode_hero(
            fb, theme, x, y, w, h, state, view, focused, kind, accent, motion,
        );
        draw_menu_dock(
            fb,
            theme,
            x + 24,
            y + h - 84,
            w - 48,
            cards,
            state.cursor,
            accent,
        );
    }
    // Medidor de posición dentro del menú.
    if cards.len() > 1 && team.is_none() {
        let value = (state.cursor as f32 + 1.0) / cards.len() as f32;
        text::draw_text(
            fb,
            x + 24,
            y + h - 42,
            &format!("{:02} / {:02}", state.cursor + 1, cards.len()),
            theme.dim,
            1,
        );
        vmenu::draw_meter(
            fb,
            x + 24,
            y + h - 28,
            w - 48,
            5,
            value,
            GOLD,
            theme.panel_border,
        );
    }
}

/// Panel derecho para pantallas de modo con mucho detalle: muestra todas las
/// líneas de la vista que entren en el panel (calendario, historial, tabla,
/// llaves) en lugar de recortar a las cinco del héroe genérico.
fn draw_mode_lines_hero(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    view: &rb_ui::ScreenView,
) {
    vmenu::draw_glass_panel(fb, x, y, w, h, 12, theme.panel, theme.panel_border, 0.6);
    let title = text::truncate(&view.title.to_uppercase(), w - 48, 2);
    text::draw_text(fb, x + 24, y + 20, &title, theme.accent, 2);
    let line_height = text::text_height(1) + 5;
    let max_lines = (((h - 80) / line_height).max(1) as usize).min(view.lines.len());
    let lines: Vec<String> = view.lines.iter().take(max_lines).cloned().collect();
    draw_lines(fb, theme, x + 24, y + 56, w - 48, &lines, 1);
}

/// Héroe de un equipo: escudo, nivel, medidores por línea y mini cancha.
#[allow(clippy::too_many_arguments)]
fn draw_team_hero(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    state: &AppState,
    team_id: TeamId,
    accent: Color,
    motion: rb_render::Motion,
) {
    let Some(team) = state.world.team(team_id) else {
        return;
    };
    let primary = Color::from_hex(&team.colors.primary).unwrap_or(accent);
    let secondary = Color::from_hex(&team.colors.secondary).unwrap_or(Color::WHITE);
    let overall = rb_ui::team_strength(&state.world, team_id);
    let crest = (h / 6).clamp(64, 96);
    vmenu::draw_team_badge(
        fb,
        x + 26,
        y + 24,
        crest,
        &team.name,
        primary,
        secondary,
        Some((overall / 10).clamp(1, 9)),
    );
    let info_x = x + 26 + crest + 16;
    let info_w = (w - (info_x - x) - 110).max(60);
    text::draw_text(
        fb,
        info_x,
        y + 28,
        &text::truncate(&team.name, info_w, 2),
        theme.text,
        2,
    );
    let sub = if team.country.is_empty() {
        team.code.clone()
    } else {
        format!("{} · {}", team.code, team.country)
    };
    text::draw_text(
        fb,
        info_x,
        y + 50,
        &text::truncate(&sub, info_w, 1),
        theme.dim,
        1,
    );
    let league = rb_ui::picker::team_league(&state.world, team_id);
    if !league.is_empty() {
        text::draw_text(
            fb,
            info_x,
            y + 64,
            &text::truncate(&league, info_w, 1),
            accent,
            1,
        );
    }
    let stars = ((overall.max(40) - 40) / 12).min(5) as usize;
    vmenu::draw_stars(fb, info_x, y + 80, 10, 5, stars, GOLD, theme.panel_border);
    text::draw_text(fb, x + w - 92, y + 24, &overall.to_string(), GOLD, 4);
    text::draw_text(fb, x + w - 66, y + 58, "OVR", theme.dim, 1);

    // Línea de acento que respira bajo el encabezado.
    let glow = 0.35 + 0.65 * motion.pulse(1.8);
    fb.blend_rect(
        x + 26,
        y + crest + 36,
        ((w - 52) as f32 * glow) as i32,
        1,
        accent,
        0.45,
    );

    // Medidores por línea.
    let averages = team_line_averages(&state.world, team_id);
    let gauge_w = (w * 52 / 100).max(150);
    let mut gauge_y = y + crest + 48;
    for (label, value) in averages {
        vmenu::draw_stat_row(
            fb,
            theme,
            x + 26,
            gauge_y,
            gauge_w,
            label,
            value,
            primary.lerp(accent, 0.45),
        );
        gauge_y += 30;
    }

    // Mini cancha vertical con la formación.
    let pitch_w = (w * 30 / 100).clamp(110, 190);
    let pitch_h = (h - crest - 210).clamp(110, 300);
    let pitch_x = x + w - pitch_w - 26;
    let pitch_y = y + crest + 48;
    if pitch_h > 100 && pitch_x > x + gauge_w + 40 {
        vmenu::draw_mini_pitch_vertical(
            fb,
            pitch_x,
            pitch_y,
            pitch_w,
            pitch_h,
            theme.panel_border.lerp(Color::WHITE, 0.35),
            Color::rgb(22, 76, 40),
            Color::rgb(12, 46, 24),
        );
        let formation = rb_ui::formation_of(&state.world, team_id);
        let dots: Vec<(f32, f32)> = formation
            .slots
            .iter()
            .take(11)
            .map(|slot| (slot.y, slot.x))
            .collect();
        vmenu::draw_formation_vertical(
            fb, pitch_x, pitch_y, pitch_w, pitch_h, &dots, primary, GOLD,
        );
        text::draw_text(
            fb,
            pitch_x,
            pitch_y + pitch_h + 8,
            &formation.name,
            theme.dim,
            1,
        );
    }

    // Pie: XI, capitán y colores del club.
    let lineup = state.lineup(team_id);
    let xi = lineup.overall(&state.world);
    let captain = lineup
        .captain
        .and_then(|id| state.world.player(id))
        .map(|player| format!("{} {}", player.number, player.shirt_name))
        .unwrap_or_else(|| "-".into());
    text::draw_text(
        fb,
        x + 26,
        y + h - 54,
        &format!("XI {xi} · CAP {captain}"),
        theme.text,
        1,
    );
    let mut swatch = x + 26;
    for color in [primary, secondary, kit_color(&state.world, team_id, true)] {
        fb.fill_rounded_rect(swatch, y + h - 36, 22, 14, 3, color);
        fb.draw_rect(swatch, y + h - 36, 22, 14, theme.panel_border);
        swatch += 28;
    }
}

/// Héroe de modo: emblema grande, título del foco, chips de datos y detalle
/// compacto. Menos texto que la lista plana anterior.
#[allow(clippy::too_many_arguments)]
fn draw_mode_hero(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    state: &AppState,
    view: &rb_ui::ScreenView,
    focused: Option<&MenuCard>,
    kind: CardKind,
    accent: Color,
    motion: rb_render::Motion,
) {
    let cx = x + w / 2;
    let emblem_r = (w.min(h) / 6).clamp(38, 76);
    let cy = y + (h / 2 - 130).max(24 + emblem_r);
    let icon = focused
        .map(|card| icon_for_card(card.kind))
        .unwrap_or_else(|| icon_for_card(kind));
    vmenu::draw_mode_emblem(fb, cx, cy, emblem_r, icon, accent, motion);
    // Clubes de muestra orbitando el emblema en el menú principal.
    if state.screen == Screen::MainMenu {
        let orbit = (emblem_r as f32 * 1.55) as i32;
        for (i, team) in state.world.teams.values().take(3).enumerate() {
            let angle = motion.time * 0.25 + i as f32 * 2.1;
            let ox = cx + (angle.cos() * orbit as f32) as i32;
            let oy = cy + (angle.sin() * orbit as f32 * 0.55) as i32;
            let primary = Color::from_hex(&team.colors.primary).unwrap_or(accent);
            let secondary = Color::from_hex(&team.colors.secondary).unwrap_or(Color::WHITE);
            rb_render::draw_team_crest(fb, ox - 14, oy - 14, 28, &team.name, primary, secondary);
        }
    }
    let title = focused
        .map(|card| card.label.clone())
        .unwrap_or_else(|| view.title.clone());
    let title = text::truncate(&title.to_uppercase(), w - 48, 3);
    text::draw_text_centered(fb, cx, cy + emblem_r + 20, &title, theme.text, 3);
    let hint = focused.map(|card| card.hint.as_str()).unwrap_or("");
    if !hint.is_empty() {
        text::draw_text_centered(
            fb,
            cx,
            cy + emblem_r + 48,
            &text::truncate(hint, w - 48, 1),
            theme.dim,
            1,
        );
    }

    // Chips con datos reales del mundo.
    let world = &state.world;
    let chips = [
        format!("{} EQUIPOS", world.teams.len()),
        format!(
            "{} TORNEO{}",
            world.competitions.len(),
            if world.competitions.len() == 1 {
                ""
            } else {
                "S"
            }
        ),
        format!("TEMP {}", world.meta.season),
    ];
    let chips_y = cy + emblem_r + 66;
    let total: i32 = chips
        .iter()
        .map(|chip| text::text_width(chip, 1) + 16)
        .sum::<i32>()
        + (chips.len() as i32 - 1) * 8;
    let mut chip_x = cx - total / 2;
    for chip in &chips {
        chip_x += vmenu::draw_chip(
            fb,
            chip_x,
            chips_y,
            chip,
            theme.text,
            theme.panel.lerp(accent, 0.20),
        ) + 8;
    }

    // Detalle textual compacto: solo unas líneas, en un panel tenue.
    if state.screen != Screen::MainMenu && !view.lines.is_empty() {
        let detail_y = chips_y + 30;
        let detail_h = (y + h - 104 - detail_y).max(0);
        if detail_h > 60 {
            vmenu::draw_glass_panel(
                fb,
                x + 20,
                detail_y,
                w - 40,
                detail_h,
                8,
                theme.panel.lerp(theme.background, 0.35),
                theme.panel_border,
                0.0,
            );
            let lines: Vec<String> = view.lines.iter().take(5).cloned().collect();
            draw_lines(fb, theme, x + 34, detail_y + 12, w - 68, &lines, 1);
        }
    }
}

/// Muelle inferior con un mosaico de íconos del menú: mapa visual del hub.
fn draw_menu_dock(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    cards: &[MenuCard],
    cursor: usize,
    accent: Color,
) {
    let navigable: Vec<&MenuCard> = cards.iter().filter(|card| !card.is_heading()).collect();
    if navigable.is_empty() || w < 80 {
        return;
    }
    let max_tiles = 12usize;
    let count = navigable.len().min(max_tiles);
    let cursor_pos = navigable
        .iter()
        .position(|card| card.index == cursor)
        .unwrap_or(0);
    let start = if navigable.len() <= max_tiles {
        0
    } else {
        cursor_pos
            .saturating_sub(max_tiles / 2)
            .min(navigable.len() - max_tiles)
    };
    let gap = 6;
    let tile = ((w - gap * (count as i32 - 1)) / count as i32).clamp(16, 44);
    let total = tile * count as i32 + gap * (count as i32 - 1);
    let mut tx = x + (w - total) / 2;
    for (offset, card) in navigable.iter().skip(start).take(count).enumerate() {
        let focused = start + offset == cursor_pos;
        let color = accent_for_card(card.kind, theme);
        vmenu::blend_rounded_rect(
            fb,
            tx,
            y,
            tile,
            tile,
            6,
            color,
            if focused { 0.50 } else { 0.12 },
        );
        if focused {
            fb.draw_rect(tx, y, tile, tile, GOLD);
        }
        let icon = (tile - 12).max(10);
        vmenu::draw_icon(
            fb,
            tx + (tile - icon) / 2,
            y + (tile - icon) / 2,
            icon,
            icon_for_card(card.kind),
            if focused { Color::WHITE } else { color },
        );
        tx += tile + gap;
    }
    let _ = accent;
}

/// Índice del ítem del menú cuyo texto empieza con `prefix`.
fn menu_index_of(items: &[MenuItem], prefix: &str) -> Option<usize> {
    items.iter().position(|item| item.label.starts_with(prefix))
}

/// Equipos del amistoso en curso (o los dos primeros del mundo) para la
/// pantalla de equipaciones.
fn friendly_teams(state: &AppState) -> (TeamId, TeamId) {
    let mut ids: Vec<TeamId> = state.world.teams.keys().copied().collect();
    ids.sort();
    let home = state
        .friendly_home
        .or_else(|| ids.first().copied())
        .unwrap_or(TeamId(0));
    let away = state
        .friendly_away
        .or_else(|| ids.iter().copied().find(|id| *id != home))
        .unwrap_or(home);
    (home, away)
}

/// Tarjeta de equipo del pre-partido: escudo, nivel, formación y alineación.
#[allow(clippy::too_many_arguments)]
fn draw_team_card(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    world: &World,
    team_id: TeamId,
    side: &str,
    lineup: &rb_ui::Lineup,
    selected: bool,
) {
    let Some(team) = world.team(team_id) else {
        return;
    };
    let primary = Color::from_hex(&team.colors.primary).unwrap_or(theme.accent);
    let secondary = Color::from_hex(&team.colors.secondary).unwrap_or(Color::WHITE);
    // Fondo de tarjeta con tinte del club.
    gradient_rect(fb, x, y, w, h, theme.panel.lerp(primary, 0.22), theme.panel);
    fb.draw_rect(x, y, w, h, if selected { GOLD } else { theme.panel_border });
    if selected {
        fb.draw_rect(x + 1, y + 1, w - 2, h - 2, GOLD.shade(0.8));
        fb.fill_rect(x, y, 5, h, GOLD);
    }
    // Franja del color del club.
    fb.fill_rect(x + 1, y + 1, w - 2, 5, primary);
    fb.fill_rect(x + 1, y + 6, w - 2, 2, secondary);

    // El equipo en foco se marca en la propia tarjeta: el editor que se abre
    // (formación o alineación) es siempre el de este equipo.
    let side_label = if selected {
        format!("{side} · EDITANDO")
    } else {
        side.to_string()
    };
    text::draw_text(
        fb,
        x + 18,
        y + 18,
        &side_label,
        if selected { GOLD } else { theme.dim },
        1,
    );
    let overall = rb_ui::team_strength(world, team_id);
    let overall_text = format!("{overall}");
    text::draw_text(
        fb,
        x + w - 64,
        y + 12,
        &overall_text,
        if selected { GOLD } else { theme.text },
        4,
    );
    text::draw_text(fb, x + w - 46, y + 46, "OVR", theme.dim, 1);

    vmenu::draw_team_badge(
        fb,
        x + 18,
        y + 34,
        72,
        &team.name,
        primary,
        secondary,
        Some((overall / 10).clamp(1, 9)),
    );
    let name = text::truncate(&team.name, w - 150, 2);
    text::draw_text(fb, x + 104, y + 34, &name, theme.text, 2);
    let sub = if team.country.is_empty() {
        team.code.clone()
    } else {
        format!("{} · {}", team.code, team.country)
    };
    text::draw_text(fb, x + 104, y + 54, &sub, theme.dim, 1);
    let league = rb_ui::picker::team_league(world, team_id);
    if !league.is_empty() {
        let league = text::truncate(&league, w - 150, 1);
        text::draw_text(fb, x + 104, y + 68, &league, theme.accent, 1);
    }

    // Estrellas de nivel (1..5) a partir del overall.
    let stars = ((overall.max(40) - 40) / 12).min(5) as usize;
    vmenu::draw_stars(fb, x + 18, y + 116, 12, 5, stars, GOLD, theme.panel_border);
    text::draw_text(fb, x + 116, y + 118, "NIVEL", theme.dim, 1);

    // Mini cancha con la formación.
    let pitch_x = x + 18;
    let pitch_y = y + 146;
    let pitch_w = w - 36;
    let pitch_h = h - 220;
    draw_formation_pitch(fb, pitch_x, pitch_y, pitch_w, pitch_h);
    if let Some(team_data) = world.team(team_id) {
        for (index, slot) in team_data
            .tactics
            .formation
            .slots
            .iter()
            .take(11)
            .enumerate()
        {
            let px = pitch_x + (slot.x * pitch_w as f32) as i32;
            let py = pitch_y + (slot.y * pitch_h as f32) as i32;
            let has_player = lineup.starters.get(index).is_some();
            fb.fill_circle(
                px,
                py,
                8,
                if has_player {
                    primary
                } else {
                    theme.panel_border
                },
            );
            fb.draw_circle(px, py, 8, Color::rgb(10, 10, 10));
            if has_player {
                fb.fill_circle(px, py, 3, secondary);
            }
        }
    }

    // Pie: once, capitán y equipación.
    let captain = lineup
        .captain
        .and_then(|id| world.player(id))
        .map(|player| format!("{} {}", player.number, player.shirt_name))
        .unwrap_or_else(|| "-".into());
    let xi = lineup.overall(world);
    text::draw_text(
        fb,
        x + 18,
        y + h - 58,
        &format!("XI {xi}  ·  CAP {captain}"),
        theme.text,
        1,
    );
    let mut swatch = x + 18;
    for color in [primary, secondary, kit_color(world, team_id, true)] {
        fb.fill_rounded_rect(swatch, y + h - 34, 22, 14, 3, color);
        fb.draw_rect(swatch, y + h - 34, 22, 14, theme.panel_border);
        swatch += 28;
    }
    text::draw_text(
        fb,
        x + 112,
        y + h - 32,
        &team.tactics.formation.name,
        theme.dim,
        1,
    );
}

/// Pantalla de amistoso: dos tarjetas de equipo, VS central y botones.
/// Pantalla de controles: quién controla cada ranura y con qué dispositivo.
///
/// La lista de ranuras es la del modo elegido (hasta 4) y cada una muestra su
/// color, su equipo y su dispositivo; el menú de la derecha rota dispositivos y
/// el modo, y vuelve al amistoso.
fn render_controls_setup(
    fb: &mut Framebuffer,
    state: &AppState,
    view: &rb_ui::ScreenView,
    theme: &Theme,
    launch: LaunchOptions,
    motion: rb_render::Motion,
) -> Vec<MenuHit> {
    let mut hits: Vec<MenuHit> = Vec::new();
    draw_menu_background_motion(fb, theme, motion, launch.menu_animation);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let header_y = draw_pes_header(
        fb,
        theme,
        "Amistoso · Controles",
        &view.breadcrumb,
        "PRE-PARTIDO",
    );
    let panel_y = header_y;
    let panel_h = height - panel_y - 52;
    let cards_w = (width - 80) / 2 - 12;

    // Columna izquierda: una tarjeta por ranura humana con su indicador.
    draw_pes_panel(fb, theme, 40, panel_y, cards_w, panel_h, None);
    text::draw_text(fb, 64, panel_y + 16, "RANURAS HUMANAS", theme.dim, 1);
    let mut y = panel_y + 44;
    for (seat, device) in state.multiplayer.active_slots() {
        let (r, g, b) = rb_ui::slot_color(seat.slot);
        let color = Color::rgb(r, g, b);
        vmenu::draw_menu_card(
            fb,
            theme,
            64,
            y,
            cards_w - 48,
            54,
            vmenu::CardStyle::new(color).focused(0.30),
        );
        text::draw_text(
            fb,
            80,
            y + 6,
            &format!("P{} · {}", seat.slot + 1, seat.team_label()),
            color,
            2,
        );
        text::draw_text(
            fb,
            80,
            y + 30,
            &format!("{} {}", device.indicator(), device.label()),
            theme.text,
            1,
        );
        y += 62;
    }

    // Resumen del modo elegido.
    let mode = state.multiplayer.mode();
    y += 8;
    text::draw_text(fb, 64, y, &format!("MODO · {}", mode.label()), GOLD, 2);
    for line in rb_ui::wrap(mode.description(), 46) {
        y += 24;
        text::draw_text(fb, 64, y, &line, theme.dim, 1);
    }
    // Mandos detectados: sin pad conectado no se ofrecen en las ranuras.
    y += 28;
    let pads: Vec<String> = (0..rb_ui::MAX_GAMEPADS)
        .filter(|index| state.multiplayer.gamepad_available(*index))
        .map(|index| format!("PAD {} conectado", index + 1))
        .collect();
    if pads.is_empty() {
        text::draw_text(
            fb,
            64,
            y,
            "SIN GAMEPAD · conectá un mando para habilitarlo",
            theme.error,
            1,
        );
        y += 20;
        text::draw_text(fb, 64, y, "Se ofrecen teclado 1 y teclado 2.", theme.dim, 1);
    } else {
        text::draw_text(fb, 64, y, &pads.join(" · "), theme.success, 1);
        y += 20;
        text::draw_text(
            fb,
            64,
            y,
            "A confirmar · B volver · cruceta mover · stick en el partido",
            theme.dim,
            1,
        );
    }

    // Columna derecha: el menú navegable (modo, ranuras y volver).
    let menu_x = 40 + cards_w + 24;
    let menu_w = width - menu_x - 40;
    draw_pes_panel(fb, theme, menu_x, panel_y, menu_w, panel_h, None);
    let line_height = 42;
    let max_visible = ((panel_h - 60) / line_height).clamp(1, 12) as usize;
    let start = menu_window_start(view.menu.len(), state.cursor, max_visible);
    let layout = draw_pes_menu(
        fb,
        theme,
        menu_x + 24,
        panel_y + 18,
        menu_w - 48,
        line_height,
        &view.menu,
        state.cursor,
        max_visible,
        2,
    );
    for (row, rect) in layout.hits.into_iter().enumerate() {
        hits.push(MenuHit {
            index: start + row,
            rect,
        });
    }
    draw_hint_bar(
        fb,
        theme,
        &[
            ("W/S", "MOVER"),
            ("ENTER", "CAMBIAR"),
            ("B", "VOLVER"),
            ("MOUSE", "CLIC"),
        ],
    );
    hits
}

fn render_friendly_setup(
    fb: &mut Framebuffer,
    state: &AppState,
    view: &rb_ui::ScreenView,
    theme: &Theme,
    prompt_buffer: &str,
    launch: LaunchOptions,
    motion: rb_render::Motion,
) -> Vec<MenuHit> {
    let mut hits: Vec<MenuHit> = Vec::new();
    draw_menu_background_motion(fb, theme, motion, launch.menu_animation);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let header_y = draw_pes_header(fb, theme, "Amistoso", &view.breadcrumb, "PRE-PARTIDO");

    let items = state.menu_items();
    let gap = 28;
    let card_w = (width - 80 - gap) / 2;
    // La altura de la tarjeta se ajusta para que todo entre también en ventanas
    // bajas (600px): tarjetas, botones por equipo, bloque general y acciones.
    let card_h = (height - 360).clamp(260, 336);
    let card_y = header_y + 4;
    // Columna de cada equipo: local a la izquierda, visitante a la derecha.
    for (side, prefix, team, column) in [
        ("LOCAL", "Local", state.friendly_home, 0),
        ("VISITANTE", "Visitante", state.friendly_away, 1),
    ] {
        let x = 40 + column * (card_w + gap);
        let team_prefix = format!("{prefix}:");
        let eleven_prefix = format!("Once inicial {}", prefix.to_lowercase());
        // Foco del equipo: el cursor está en su tarjeta o en su botón.
        let selected = [team_prefix.as_str(), eleven_prefix.as_str()]
            .iter()
            .any(|prefix| {
                menu_index_of(&items, prefix)
                    .map(|index| index == state.cursor)
                    .unwrap_or(false)
            });
        let Some(team) = team else {
            continue;
        };
        let lineup = state.lineup(team);
        draw_team_card(
            fb,
            theme,
            x,
            card_y,
            card_w,
            card_h,
            &state.world,
            team,
            side,
            &lineup,
            selected,
        );
        // El mouse puede clickear toda la tarjeta para cambiar el equipo.
        if let Some(index) = menu_index_of(&items, &team_prefix) {
            hits.push(MenuHit {
                index,
                rect: (x, card_y, card_w, card_h),
            });
        }

        // Editor único del once inicial de ESTE equipo, justo debajo de su tarjeta:
        // formación (3 contextos) + alineación + banco + capitán.
        let button_y = card_y + card_h + 8;
        let button_h = 28;
        if let Some(index) = menu_index_of(&items, &eleven_prefix) {
            let formation_name = state
                .world
                .team(team)
                .map(|team| team.tactics.formation.name.clone())
                .unwrap_or_else(|| "-".into());
            let label = format!(
                "ONCE INICIAL · {formation_name} · XI {}",
                state.lineup(team).overall(&state.world)
            );
            draw_button(
                fb,
                theme,
                x,
                button_y,
                card_w,
                button_h,
                &label,
                state.cursor == index,
                false,
            );
            hits.push(MenuHit {
                index,
                rect: (x, button_y, card_w, button_h),
            });
        }
    }

    // Medallón VS central.
    vmenu::draw_versus(fb, width / 2, card_y + 92, 34, GOLD);

    // Bloque general del partido: modo y controles, separado de los equipos.
    let team_button_y = card_y + card_h + 8;
    let general_y = team_button_y + 28 + 14;
    let general_h = 84;
    draw_pes_panel(
        fb,
        theme,
        40,
        general_y,
        width - 80,
        general_h,
        Some("PARTIDO"),
    );
    let general_buttons = 4;
    let general_button_w = ((width - 80) - 32 - (general_buttons - 1) * 16) / general_buttons;
    for (prefix, column) in [
        ("Modo de partido", 0),
        ("Formato", 1),
        ("Controles", 2),
    ] {
        if let Some(index) = menu_index_of(&items, prefix) {
            let bx = 40 + 16 + column * (general_button_w + 16);
            let by = general_y + 42;
            draw_button(
                fb,
                theme,
                bx,
                by,
                general_button_w,
                30,
                &items[index].label,
                state.cursor == index,
                false,
            );
            hits.push(MenuHit {
                index,
                rect: (bx, by, general_button_w, 30),
            });
        }
    }
    // Equipaciones: abre el editor de camisetas y árbitro (overlay propio).
    let kits_x = 40 + 16 + 3 * (general_button_w + 16);
    draw_button(
        fb,
        theme,
        kits_x,
        general_y + 42,
        general_button_w,
        30,
        "EQUIPACIONES",
        false,
        false,
    );
    hits.push(MenuHit {
        index: MENU_OPEN_KITS,
        rect: (kits_x, general_y + 42, general_button_w, 30),
    });

    // Jugar / volver.
    let play_index = menu_index_of(&items, "Jugar amistoso");
    let back_index = menu_index_of(&items, "Volver");
    let primary_w = 260;
    let primary_x = width - 40 - primary_w;
    let primary_y = general_y + general_h + 10;
    if let Some(index) = play_index {
        draw_button(
            fb,
            theme,
            primary_x,
            primary_y,
            primary_w,
            38,
            "JUGAR AMISTOSO",
            state.cursor == index,
            true,
        );
        hits.push(MenuHit {
            index,
            rect: (primary_x, primary_y, primary_w, 38),
        });
    }
    if let Some(index) = back_index {
        draw_button(
            fb,
            theme,
            primary_x - 180,
            primary_y,
            160,
            38,
            "VOLVER",
            state.cursor == index,
            false,
        );
        hits.push(MenuHit {
            index,
            rect: (primary_x - 180, primary_y, 160, 38),
        });
    }
    text::draw_text(
        fb,
        40,
        primary_y + 12,
        "MOUSE: clic en tarjetas y botones · ENTER: elegir · 1-9: atajo",
        theme.dim,
        1,
    );

    // Prompt y mensaje, si hay.
    let mut bottom = height - 52;
    if let Some(prompt) = &view.prompt {
        let prompt_h = text::text_height(2) * 3 + 26;
        let hint = format!("actual: {} · {}", prompt.current, prompt.hint);
        draw_prompt(
            fb,
            theme,
            40,
            bottom - prompt_h,
            width - 80,
            &prompt.label,
            prompt_buffer,
            &hint,
            2,
        );
        bottom -= prompt_h;
    }
    if let Some(message) = &view.message {
        draw_message(
            fb,
            theme,
            40,
            bottom - 46,
            width - 80,
            Some((&message.text, message.error)),
            1,
        );
    }

    let hints: &[(&str, &str)] = if view.prompt.is_some() {
        &[("ENTER", "CONFIRMAR"), ("ESC", "CANCELAR")]
    } else {
        &[
            ("W/S", "MOVER"),
            ("ENTER", "ELEGIR"),
            ("1-9", "ATAJO"),
            ("F4", "EQUIPACIONES"),
            ("B", "VOLVER"),
            ("MOUSE", "CLIC"),
        ]
    };
    let _ = launch;
    draw_hint_bar(fb, theme, hints);
    hits
}

/// Zona clickeable de un ítem del menú: índice absoluto del ítem y rectángulo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MenuHit {
    index: usize,
    rect: rb_render::MenuHit,
}

/// Índices centinela para las flechas de scroll clickeables: no son ítems del
/// menú, mueven el cursor. Se usan porque la capa de ventana no expone la rueda.
const MENU_SCROLL_UP: usize = usize::MAX - 1;
const MENU_SCROLL_DOWN: usize = usize::MAX - 2;
/// Chip de pantalla del menú principal: abre el overlay de F10 con el clic.
const MENU_OPEN_DISPLAY: usize = usize::MAX - 3;
/// Botón de equipaciones del amistoso: abre el editor de kits con el clic.
const MENU_OPEN_KITS: usize = usize::MAX - 4;

/// Índice del ítem de menú bajo el puntero.
fn menu_hit_test(hits: &[MenuHit], x: i32, y: i32) -> Option<usize> {
    hits.iter()
        .find(|hit| {
            let (rx, ry, rw, rh) = hit.rect;
            x >= rx && x < rx + rw && y >= ry && y < ry + rh
        })
        .map(|hit| hit.index)
}

// ---------------------------------------------------------------------------
// Menú de pantalla (F10): modo y resolución
// ---------------------------------------------------------------------------

/// Overlay del menú de pantalla con las zonas clickeables del último cuadro.
#[derive(Debug, Clone)]
struct DisplayOverlay {
    menu: DisplayMenu,
    hits: Vec<MenuHit>,
}

impl DisplayOverlay {
    /// Abre el menú con las resoluciones que reporta el monitor y la nativa.
    fn open(display: &DisplayConfig, window: &Window) -> DisplayOverlay {
        let native = window.desktop_size();
        let monitor = window.available_resolutions();
        DisplayOverlay {
            menu: DisplayMenu::new(display, &monitor, native),
            hits: Vec::new(),
        }
    }
}

/// Índice de la opción del overlay bajo el puntero.
fn overlay_hit_test(hits: &[MenuHit], x: i32, y: i32) -> Option<usize> {
    menu_hit_test(hits, x, y)
}

/// Aplica la opción elegida: cambia el tamaño lógico del framebuffer y/o el
/// modo de pantalla, y persiste la elección.
fn apply_display_overlay(
    overlay: &mut Option<DisplayOverlay>,
    display: &mut DisplayConfig,
    audio_config: &mut rb_audio::AudioConfig,
    window: &mut Window,
    fb: &mut Framebuffer,
    save_dir: &std::path::Path,
) -> bool {
    let Some(overlay) = overlay.as_mut() else {
        return false;
    };
    let audio_before = audio_config.clone();
    if !overlay.menu.activate(display, audio_config) {
        return false;
    }
    let audio_changed = *audio_config != audio_before;
    if audio_changed {
        let _ = crate::audio_settings::save(save_dir, audio_config);
    }
    if fb.width() != display.width as usize || fb.height() != display.height as usize {
        fb.resize(display.width as usize, display.height as usize);
    }
    display.apply(window);
    let _ = display.save(save_dir);
    audio_changed
}

/// Dibuja el menú de pantalla encima del cuadro actual y devuelve sus zonas.
fn draw_display_overlay(
    fb: &mut Framebuffer,
    theme: &Theme,
    menu: &DisplayMenu,
    display: &DisplayConfig,
    audio: &rb_audio::AudioConfig,
    voice: Option<&VoiceStatus>,
) -> Vec<MenuHit> {
    let mut hits = Vec::new();
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    // Velo oscuro sobre la pantalla de fondo.
    for pixel in fb.pixels_mut() {
        *pixel = Color(*pixel).lerp(Color::BLACK, 0.55).0;
    }
    let panel_w = (width - 160).clamp(360, 720);
    let panel_h = (height - 120).clamp(200, 560);
    let x = (width - panel_w) / 2;
    let y = (height - panel_h) / 2;
    draw_pes_panel(
        fb,
        theme,
        x,
        y,
        panel_w,
        panel_h,
        Some("PANTALLA, RELATO Y AUDIO"),
    );

    let row_h = 30;
    let list_top = y + 46;
    let footer_h = 34;
    let visible = (((panel_h - 46 - footer_h) / row_h).max(1)) as usize;
    let start = menu_window_start(menu.options.len(), menu.cursor, visible);
    for row in 0..visible {
        let index = start + row;
        if index >= menu.options.len() {
            break;
        }
        let row_y = list_top + row as i32 * row_h;
        let rect = (x + 16, row_y, panel_w - 32, row_h - 4);
        if index == menu.cursor {
            gradient_rect(
                fb,
                rect.0,
                rect.1,
                rect.2,
                rect.3,
                GOLD.shade(0.55),
                theme.panel,
            );
            fb.fill_rect(rect.0, rect.1, 5, rect.3, GOLD);
        } else if row % 2 == 0 {
            fb.fill_rounded_rect(
                rect.0,
                rect.1,
                rect.2,
                rect.3,
                4,
                theme.panel.lerp(theme.background, 0.3),
            );
        }
        let option_label = match voice {
            Some(status) => menu.label_with_voice(index, display, audio, Some(status)),
            None => menu.label(index, display, audio),
        };
        let label = text::truncate(&option_label, rect.2 - 28, 1);
        text::draw_text(
            fb,
            rect.0 + 14,
            row_y + 8,
            &label,
            if index == menu.cursor {
                Color::BLACK
            } else {
                theme.text
            },
            1,
        );
        hits.push(MenuHit { index, rect });
    }

    let hint = if display.fullscreen {
        "F11 / ALT+ENTER: VENTANA · ESC: CERRAR"
    } else {
        "F11 / ALT+ENTER: PANTALLA COMPLETA · ESC: CERRAR"
    };
    let current = format!("{} · {}", display.label(menu.native).to_uppercase(), hint);
    text::draw_text(fb, x + 16, y + panel_h - 26, &current, theme.dim, 1);
    hits
}

/// Campos de pantalla de los ajustes del mundo: se comparan para detectar
/// cuándo el usuario los editó desde la pantalla de Ajustes.
fn settings_display_key(settings: &rb_data::GameSettings) -> (bool, u32, u32) {
    (
        settings.fullscreen,
        settings.resolution_width,
        settings.resolution_height,
    )
}

// ---------------------------------------------------------------------------
// Partido jugable
// ---------------------------------------------------------------------------

fn kit_color(world: &World, team: TeamId, goalkeeper: bool) -> Color {
    world
        .team(team)
        .and_then(|t| {
            Color::from_hex(if goalkeeper {
                &t.colors.goalkeeper
            } else {
                &t.colors.primary
            })
        })
        .unwrap_or(Color::rgb(200, 48, 48))
}

/// Guarda los ajustes del relato junto a las preferencias de la app.
fn persist_commentary(settings: CommentarySettings) {
    let dir = rb_ui::saves_dir();
    let mut display = DisplayConfig::load(&dir).unwrap_or_default();
    display.commentary = settings;
    let _ = display.save(&dir);
}

fn team_name(world: &World, team: TeamId) -> String {
    world
        .team(team)
        .map(|t| t.name.clone())
        .unwrap_or_else(|| format!("Equipo {}", team.0))
}

// ---------------------------------------------------------------------------
// Menú de pausa del partido
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum PauseView {
    Main,
    SubsOut,
    SubsIn {
        out: usize,
    },
    Lineup,
    Tactics,
    GamePlan,
    /// Editor de jugadas preparadas (biblioteca y matriz de asignación).
    Playbook,
    Controls,
    /// Panel de datos del partido (estadísticas, fatiga y momento).
    Data,
    /// Resumen de entretiempo con la charla antes de reanudar.
    Halftime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PauseAction {
    Redraw,
    Resume,
    Quit,
    /// Abrir el editor visual de formación (modal, lo corre el bucle del partido).
    Formation,
}

#[derive(Debug, Clone)]
struct PauseMenu {
    view: PauseView,
    cursor: usize,
    message: Option<String>,
    /// Ranura de jugador humano cuyas sustituciones/tácticas se administran.
    team_slot: usize,
    /// Estrategia completa abierta: cancha, panel, deberes y balón parado.
    plan: Option<GamePlanState>,
    /// Editor de jugadas preparadas abierto desde la estrategia.
    playbook: Option<PlaybookEditor>,
    /// Planes guardados por equipo (persistencia con encode/decode).
    plan_book: GamePlanBook,
    /// Jugadas preparadas guardadas por equipo.
    playbook_book: PlaybookBook,
    /// Directorio de guardado; `None` en tests para no tocar el disco.
    save_dir: Option<PathBuf>,
    /// Última dirección del stick del gamepad, para repetir por cambio.
    pad_stick: (i32, i32),
    /// Jugador elegido en la alineación en partido (para intercambiar puestos).
    lineup_pick: Option<usize>,
    /// Charla elegida en el entretiempo.
    talk: Option<crate::match_data::TeamTalk>,
    /// Puestos secundarios por jugador del partido, copiados del mundo al abrir
    /// la pausa: `rb-data` los tiene y [`MatchPlayer`] no, y el menú de
    /// sustituciones los muestra con el puesto natural.
    secondary_positions: Vec<(PlayerId, Vec<rb_data::Position>)>,
}

/// Filas del panel rápido de pausa: las cinco clásicas y las instrucciones
/// avanzadas del Game Plan.
const TACTIC_ROWS: [&str; 11] = [
    "Ataque",
    "Presión",
    "Ritmo",
    "Amplitud",
    "Línea defensiva",
    "Estilo",
    "Marcaje",
    "Trampa offside",
    "Agresividad",
    "Apoyo al ataque",
    "Fluidez",
];

/// Suma `delta` a un valor 0..100 del panel clásico de tácticas.
fn step_tactic(value: &mut u8, delta: i32) {
    *value = (*value as i32 + delta).clamp(0, 100) as u8;
}

/// Atajo numérico de preset en la estrategia (1-5).
fn preset_from_key(key: Key) -> Option<usize> {
    match key {
        Key::Num1 => Some(0),
        Key::Num2 => Some(1),
        Key::Num3 => Some(2),
        Key::Num4 => Some(3),
        Key::Num5 => Some(4),
        _ => None,
    }
}

impl PauseMenu {
    fn new() -> Self {
        Self {
            view: PauseView::Main,
            cursor: 0,
            message: None,
            team_slot: 0,
            plan: None,
            playbook: None,
            plan_book: GamePlanBook::new(),
            playbook_book: PlaybookBook::new(),
            save_dir: None,
            pad_stick: (0, 0),
            lineup_pick: None,
            talk: None,
            secondary_positions: Vec::new(),
        }
    }

    /// Menú de pausa de un partido real: carga y guarda el Game Plan en
    /// `saves/gameplans.txt`.
    fn in_match(world: &World, engine: &MatchEngine) -> Self {
        let dir = rb_ui::saves_dir();
        let mut menu = Self::new();
        menu.plan_book = GamePlanBook::load(&dir);
        menu.playbook_book = PlaybookBook::load(&dir);
        menu.save_dir = Some(dir);
        menu.attach_positions(world, engine);
        menu
    }

    /// Copia los puestos secundarios de los jugadores del partido desde el
    /// mundo. Es un dato de `rb-data` que el motor de partido no guarda.
    fn attach_positions(&mut self, world: &World, engine: &MatchEngine) {
        self.secondary_positions.clear();
        for team in &engine.teams {
            for player in &team.players {
                if let Some(data) = world.player(player.player_id) {
                    self.secondary_positions
                        .push((player.player_id, data.secondary_positions.clone()));
                }
            }
        }
    }

    /// Puestos alternativos guardados de un jugador.
    fn secondary_of(&self, id: PlayerId) -> &[rb_data::Position] {
        self.secondary_positions
            .iter()
            .find(|(player, _)| *player == id)
            .map(|(_, positions)| positions.as_slice())
            .unwrap_or(&[])
    }

    /// Panel de entretiempo: datos del partido y charla antes de reanudar.
    ///
    /// No necesita el Game Plan en disco: desde el entretiempo se elige la
    /// charla o se reanuda.
    fn halftime() -> Self {
        let mut menu = Self::new();
        menu.view = PauseView::Halftime;
        menu.cursor = 0;
        menu
    }

    fn main_items() -> [&'static str; 9] {
        [
            "Continuar",
            "Sustituciones",
            "Táctica rápida",
            "Estrategia completa",
            "Controles",
            "Formación",
            "Alineación",
            "Datos",
            "Salir del partido",
        ]
    }

    fn list_len(&self, engine: &MatchEngine) -> usize {
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        match self.view {
            PauseView::Main => Self::main_items().len(),
            PauseView::SubsOut => subs_out_indices(engine, team).len(),
            PauseView::SubsIn { .. } => engine.teams[team].bench_indices().len(),
            PauseView::Lineup => lineup_rows(engine, team).len(),
            PauseView::Tactics => TACTIC_ROWS.len(),
            PauseView::GamePlan => self
                .plan
                .as_ref()
                .map(|plan| plan.targets().len())
                .unwrap_or(0),
            PauseView::Playbook => 0,
            PauseView::Controls => 0,
            // El panel de datos es informativo: no hay lista que recorrer.
            PauseView::Data => 0,
            // Tres charlas + continuar.
            PauseView::Halftime => crate::match_data::TeamTalk::ALL.len() + 1,
        }
    }

    fn up(&mut self, engine: &MatchEngine) {
        let len = self.list_len(engine);
        if len == 0 {
            return;
        }
        self.cursor = if self.cursor == 0 {
            len - 1
        } else {
            self.cursor - 1
        };
    }

    fn down(&mut self, engine: &MatchEngine) {
        let len = self.list_len(engine);
        if len == 0 {
            return;
        }
        self.cursor = (self.cursor + 1) % len;
    }

    fn activate(&mut self, engine: &mut MatchEngine) -> PauseAction {
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        match self.view.clone() {
            PauseView::Main => match self.cursor {
                0 => PauseAction::Resume,
                1 => {
                    if !engine.substitutions_allowed() {
                        self.message = Some("Sólo se puede cambiar con el juego detenido.".into());
                    } else if engine.remaining_substitutions(team) == 0 {
                        self.message = Some("No quedan sustituciones.".into());
                    } else if engine.teams[team].bench_indices().is_empty() {
                        self.message = Some("No hay jugadores en el banco.".into());
                    } else {
                        self.view = PauseView::SubsOut;
                        self.cursor = 0;
                        self.message = None;
                    }
                    PauseAction::Redraw
                }
                2 => {
                    self.view = PauseView::Tactics;
                    self.cursor = 0;
                    self.message = None;
                    PauseAction::Redraw
                }
                3 => {
                    self.open_plan(engine);
                    PauseAction::Redraw
                }
                4 => {
                    self.view = PauseView::Controls;
                    self.cursor = 0;
                    self.message = None;
                    PauseAction::Redraw
                }
                5 => PauseAction::Formation,
                6 => {
                    self.view = PauseView::Lineup;
                    self.cursor = 0;
                    self.lineup_pick = None;
                    self.message = None;
                    PauseAction::Redraw
                }
                7 => {
                    self.view = PauseView::Data;
                    self.cursor = 0;
                    self.message = None;
                    PauseAction::Redraw
                }
                _ => PauseAction::Quit,
            },
            PauseView::SubsOut => {
                self.open_subs_in(engine);
                PauseAction::Redraw
            }
            PauseView::SubsIn { out } => {
                let bench: Vec<usize> = engine.teams[team].bench_indices();
                if let Some(incoming) = bench.get(self.cursor).copied() {
                    // El mismo chequeo que hace el motor, adelantado para
                    // avisar antes de intentar el cambio.
                    let verdict = rb_ui::evaluate(
                        &subs_player(engine, team, out, self),
                        &subs_player(engine, team, incoming, self),
                        covered_slot(engine, team, out),
                    );
                    if !verdict.valid() {
                        self.message = Some(verdict.label());
                        return PauseAction::Redraw;
                    }
                    let out_id = engine.teams[team].players[out].player_id;
                    let in_id = engine.teams[team].players[incoming].player_id;
                    match engine.substitute(team, out_id, in_id) {
                        Ok(()) => {
                            self.message = Some("Cambio realizado.".into());
                            self.view = PauseView::Main;
                            self.cursor = 1;
                        }
                        Err(error) => self.message = Some(error),
                    }
                }
                PauseAction::Redraw
            }
            PauseView::Tactics => {
                // Enter desde la táctica rápida abre la estrategia completa.
                self.open_plan(engine);
                PauseAction::Redraw
            }
            PauseView::Lineup => {
                // Lista mixta: titulares (intercambiar puestos), banco (entra
                // por un cambio) y reordenado automático. Dos pasos: elegir el
                // origen y después el destino.
                let rows = lineup_rows(engine, team);
                let Some(row) = rows.get(self.cursor).copied() else {
                    return PauseAction::Redraw;
                };
                match row {
                    LineupRow::Auto => {
                        auto_lineup(engine, team);
                        self.lineup_pick = None;
                        self.message = Some("Once reacomodado por puesto.".into());
                    }
                    LineupRow::Starter(target) => match self.lineup_pick {
                        None => {
                            self.lineup_pick = Some(self.cursor);
                            self.message = Some(
                                "Elegí destino: otro puesto del once o un jugador del banco (cambio)."
                                    .into(),
                            );
                        }
                        Some(pick) if pick == self.cursor => {
                            self.lineup_pick = None;
                            self.message = None;
                        }
                        Some(pick) => {
                            let result = match rows.get(pick).copied() {
                                Some(LineupRow::Starter(first)) => {
                                    swap_lineup_slots(engine, team, first, target)
                                }
                                Some(LineupRow::Bench(bench)) => {
                                    lineup_substitute(engine, team, target, bench)
                                }
                                _ => Err("Elegí un puesto del once o del banco.".into()),
                            };
                            self.lineup_pick = None;
                            self.message = Some(match result {
                                Ok(()) => "Alineación actualizada.".into(),
                                Err(error) => error,
                            });
                            // El cambio reordena cancha y banco: el cursor
                            // vuelve arriba para no quedar fuera de la lista.
                            self.cursor = 0;
                        }
                    },
                    LineupRow::Bench(_) => match self.lineup_pick {
                        Some(pick) => {
                            if let Some(LineupRow::Starter(target)) = rows.get(pick).copied() {
                                let bench = self.cursor - on_pitch_ordered(engine, team).len();
                                let result = lineup_substitute(engine, team, target, bench);
                                self.lineup_pick = None;
                                self.message = Some(match result {
                                    Ok(()) => "Cambio realizado.".into(),
                                    Err(error) => error,
                                });
                                self.cursor = 0;
                            } else {
                                self.message =
                                    Some("Elegí un titular del once para cambiarlo.".into());
                            }
                        }
                        None => {
                            self.message = Some(
                                "El banco entra sólo por un titular (elegí primero el titular)."
                                    .into(),
                            );
                        }
                    },
                }
                PauseAction::Redraw
            }
            PauseView::GamePlan => PauseAction::Redraw,
            PauseView::Playbook => PauseAction::Redraw,
            PauseView::Controls => PauseAction::Redraw,
            PauseView::Data => PauseAction::Redraw,
            PauseView::Halftime => {
                // La última fila reanuda; las tres primeras son la charla.
                let talks = crate::match_data::TeamTalk::ALL;
                match talks.get(self.cursor).copied() {
                    Some(talk) => {
                        self.talk = Some(talk);
                        // El motor todavía no expone un ajuste de momento:
                        // se registra la charla y se avisa qué falta.
                        self.message = Some(talk.unavailable_message());
                        PauseAction::Redraw
                    }
                    None => PauseAction::Resume,
                }
            }
        }
    }

    fn adjust(&mut self, engine: &mut MatchEngine, delta: i32) {
        // En sustituciones las flechas laterales cambian de lado: sale ↔ entra.
        match self.view.clone() {
            PauseView::SubsOut if delta > 0 => {
                self.open_subs_in(engine);
                return;
            }
            PauseView::SubsIn { .. } if delta < 0 => {
                self.back_to_subs_out(engine);
                return;
            }
            _ => {}
        }
        if self.view != PauseView::Tactics {
            return;
        }
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        match self.cursor {
            0 => step_tactic(&mut engine.teams[team].tactics.attacking, delta),
            1 => step_tactic(&mut engine.teams[team].tactics.pressing, delta),
            2 => step_tactic(&mut engine.teams[team].tactics.tempo, delta),
            3 => step_tactic(&mut engine.teams[team].tactics.width, delta),
            4 => step_tactic(&mut engine.teams[team].tactics.defensive_line, delta),
            5..=10 => {
                // Las instrucciones avanzadas viven en `TeamInstructions` y el
                // motor las superpone al panel clásico.
                let mut instructions = engine.instructions(team);
                let clicks = delta.signum();
                match self.cursor {
                    5 => {
                        PlanField::Style.step(&mut instructions, clicks);
                    }
                    6 => {
                        PlanField::Marking.step(&mut instructions, clicks);
                    }
                    7 => {
                        PlanField::OffsideTrap.step(&mut instructions, clicks);
                    }
                    8 => {
                        PlanField::TackleAggression.step(&mut instructions, clicks);
                    }
                    9 => {
                        PlanField::AttackSupport.step(&mut instructions, clicks);
                    }
                    _ => {
                        PlanField::Fluidity.step(&mut instructions, clicks);
                    }
                }
                engine.set_instructions(team, instructions);
            }
            _ => {}
        }
    }

    /// Abre la pantalla de estrategia completa con el equipo que se administra.
    fn open_plan(&mut self, engine: &MatchEngine) {
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        self.plan = Some(GamePlanState::from_engine(engine, team));
        self.view = PauseView::GamePlan;
        self.cursor = 0;
        self.message = None;
    }

    /// Pasa de elegir quién sale a elegir quién entra por el jugador del cursor.
    fn open_subs_in(&mut self, engine: &MatchEngine) -> bool {
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        let outfield = subs_out_indices(engine, team);
        match outfield.get(self.cursor).copied() {
            Some(out) => {
                self.view = PauseView::SubsIn { out };
                self.cursor = 0;
                self.message = None;
                true
            }
            None => false,
        }
    }

    /// Vuelve a elegir quién sale, con el cursor sobre el jugador elegido.
    fn back_to_subs_out(&mut self, engine: &MatchEngine) {
        let PauseView::SubsIn { out } = self.view.clone() else {
            return;
        };
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        let outfield = subs_out_indices(engine, team);
        self.cursor = outfield.iter().position(|index| *index == out).unwrap_or(0);
        self.view = PauseView::SubsOut;
        self.message = None;
    }

    /// Clic del mouse en las listas de sustitución: elige la fila bajo el
    /// cursor y, si ya estaba elegida, la confirma. La zona se calcula con el
    /// mismo reparto que dibuja [`draw_subs_view`].
    fn subs_click(
        &mut self,
        engine: &mut MatchEngine,
        width: i32,
        height: i32,
        x: i32,
        y: i32,
    ) {
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        let rows = match self.view {
            PauseView::SubsOut => subs_out_indices(engine, team).len(),
            PauseView::SubsIn { .. } => engine.teams[team].bench_indices().len(),
            _ => return,
        };
        let (panel_x, panel_y, panel_w, panel_h) = pause_panel_rect_for(width, height);
        let layout = rb_ui::SubsLayout::new(
            rb_ui::SubsRect::new(panel_x + 32, panel_y + 100, panel_w - 64, panel_h - 170),
            rows.max(1),
        );
        if let Some(rb_ui::SubsHit::Row(row)) = layout.hit(x, y, rows) {
            let index = layout.window_start(self.cursor, rows) + row;
            if index == self.cursor {
                self.activate(engine);
            } else {
                self.cursor = index;
            }
        }
    }

    /// Procesa una acción del Game Plan y sincroniza el motor.
    fn plan_input(&mut self, engine: &mut MatchEngine, input: PlanInput) {
        let outcome = match self.plan.as_mut() {
            Some(plan) => {
                let outcome = plan.input(input);
                plan.apply_to_engine(engine);
                outcome
            }
            None => PlanOutcome::None,
        };
        self.handle_plan_outcome(engine, outcome);
    }

    /// Clic del mouse en la pantalla de estrategia.
    fn plan_click(&mut self, engine: &mut MatchEngine, width: i32, height: i32, x: i32, y: i32) {
        let outcome = {
            let Some(plan) = self.plan.as_mut() else {
                return;
            };
            let hit = GamePlanLayout::new(width, height, plan).hit(x, y);
            let Some(hit) = hit else {
                return;
            };
            let outcome = plan.click(hit);
            plan.apply_to_engine(engine);
            outcome
        };
        self.handle_plan_outcome(engine, outcome);
    }

    /// Hover del mouse: resalta la fila o el token bajo el cursor.
    fn plan_hover(&mut self, width: i32, height: i32, x: i32, y: i32) {
        let Some(plan) = self.plan.as_mut() else {
            return;
        };
        let layout = GamePlanLayout::new(width, height, plan);
        plan.hover_at(&layout, x, y);
    }

    /// Arrastre de un slider con el botón izquierdo apretado.
    fn plan_drag(&mut self, engine: &mut MatchEngine, width: i32, height: i32, x: i32, y: i32) {
        let Some(plan) = self.plan.as_mut() else {
            return;
        };
        let layout = GamePlanLayout::new(width, height, plan);
        plan.drag_to(&layout, x, y);
        plan.apply_to_engine(engine);
    }

    fn plan_end_drag(&mut self) {
        if let Some(plan) = self.plan.as_mut() {
            plan.end_drag();
        }
    }

    /// Aplica el preset `index` desde un atajo de teclado (1-5).
    fn plan_apply_preset(&mut self, engine: &mut MatchEngine, index: usize) {
        let Some(plan) = self.plan.as_mut() else {
            return;
        };
        if let Some(preset) = rb_sim::TacticalPreset::ALL.get(index) {
            plan.apply_preset(*preset);
            plan.apply_to_engine(engine);
        }
    }

    fn handle_plan_outcome(&mut self, engine: &mut MatchEngine, outcome: PlanOutcome) {
        match outcome {
            PlanOutcome::None => {}
            PlanOutcome::Save => self.plan_save(),
            PlanOutcome::Load => self.plan_load(engine),
            PlanOutcome::Close => {
                self.plan_save();
                self.plan = None;
                self.view = PauseView::Main;
                self.cursor = 3;
            }
        }
    }

    /// Persiste instrucciones y órdenes del equipo con `encode`/`decode`.
    fn plan_save(&mut self) {
        let Some(plan) = self.plan.as_ref() else {
            return;
        };
        let team = plan.team_id;
        let saved = plan.to_saved();
        self.plan_book.set(team, saved);
        let message = match &self.save_dir {
            Some(dir) => match self.plan_book.save(dir) {
                Ok(_) => "Plan guardado.".to_string(),
                Err(error) => error,
            },
            None => "Plan actualizado en memoria.".to_string(),
        };
        if let Some(plan) = self.plan.as_mut() {
            plan.message = Some(message);
        }
    }

    /// Recupera el plan guardado del equipo y lo aplica al motor.
    fn plan_load(&mut self, engine: &mut MatchEngine) {
        let Some(plan) = self.plan.as_mut() else {
            return;
        };
        let Some(saved) = self.plan_book.get(plan.team_id).cloned() else {
            plan.message = Some("No hay plan guardado para este equipo.".into());
            return;
        };
        plan.apply_saved(&saved);
        plan.message = Some("Plan cargado.".into());
        plan.apply_to_engine(engine);
    }

    /// Abre el editor de jugadas preparadas del equipo administrado, con lo
    /// guardado en disco si hay algo mejor que lo que trae el motor.
    fn open_playbook(&mut self, engine: &MatchEngine) {
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        let mut editor = PlaybookEditor::from_engine(engine, team);
        if let Some(saved) = self.playbook_book.get(editor.team_id) {
            editor.apply_saved(saved);
        }
        self.playbook = Some(editor);
        self.view = PauseView::Playbook;
        self.message = None;
    }

    /// Procesa una acción del editor de jugadas y sincroniza el motor.
    fn playbook_input(&mut self, engine: &mut MatchEngine, input: PlaybookInput) {
        let outcome = match self.playbook.as_mut() {
            Some(editor) => {
                let outcome = editor.input(input);
                editor.apply_to_engine(engine);
                outcome
            }
            None => PlaybookOutcome::None,
        };
        match outcome {
            PlaybookOutcome::None => {}
            PlaybookOutcome::Save => self.playbook_save(),
            PlaybookOutcome::Load => self.playbook_load(engine),
            PlaybookOutcome::Close => {
                self.playbook = None;
                self.view = PauseView::GamePlan;
            }
        }
    }

    /// Clic del mouse en el editor de jugadas.
    fn playbook_click(
        &mut self,
        engine: &mut MatchEngine,
        width: i32,
        height: i32,
        x: i32,
        y: i32,
    ) {
        let Some(editor) = self.playbook.as_mut() else {
            return;
        };
        let layout = rb_ui::PlaybookLayout::new(width, height, editor);
        layout.click(editor, x, y);
        editor.apply_to_engine(engine);
    }

    /// Persiste la biblioteca y las asignaciones del equipo en
    /// `saves/playbooks.txt`.
    fn playbook_save(&mut self) {
        let Some(editor) = self.playbook.as_ref() else {
            return;
        };
        let team = editor.team_id;
        let saved = editor.to_saved();
        self.playbook_book.set(team, saved);
        let message = match &self.save_dir {
            Some(dir) => match self.playbook_book.save(dir) {
                Ok(_) => "Jugadas guardadas.".to_string(),
                Err(error) => error,
            },
            None => "Jugadas actualizadas en memoria.".to_string(),
        };
        if let Some(editor) = self.playbook.as_mut() {
            editor.message = Some(message);
            editor.dirty = false;
        }
    }

    /// Recupera lo guardado del equipo y lo aplica al editor y al motor.
    fn playbook_load(&mut self, engine: &mut MatchEngine) {
        let Some(editor) = self.playbook.as_mut() else {
            return;
        };
        let Some(saved) = self.playbook_book.get(editor.team_id).cloned() else {
            editor.message = Some("No hay jugadas guardadas para este equipo.".into());
            return;
        };
        editor.apply_saved(&saved);
        editor.message = Some("Jugadas cargadas.".into());
        editor.apply_to_engine(engine);
    }

    /// Alterna la ranura administrada cuando hay más de un jugador humano.
    fn cycle_team_slot(&mut self, engine: &MatchEngine) {
        let slots: Vec<usize> = engine.human_slots().iter().map(|slot| slot.slot).collect();
        if slots.len() > 1 {
            self.team_slot = slots
                .iter()
                .position(|slot| *slot == self.team_slot)
                .map(|index| slots[(index + 1) % slots.len()])
                .unwrap_or(slots[0]);
            // El entretiempo conserva su panel: cambiar de equipo no debe
            // tirar al jugador a la pausa común.
            if self.view != PauseView::Halftime {
                self.view = PauseView::Main;
                self.cursor = 0;
            }
            self.message = None;
        }
    }

    /// Vuelve atrás. Devuelve true si hay que cerrar la pausa.
    fn back(&mut self) -> bool {
        self.message = None;
        self.lineup_pick = None;
        // El entretiempo se cierra para volver al juego: no tiene sentido
        // caer en la pausa común estando entre tiempos.
        if matches!(self.view, PauseView::Main | PauseView::Halftime) {
            true
        } else {
            self.view = PauseView::Main;
            self.cursor = 0;
            false
        }
    }
}

/// Índices de los jugadores en cancha, ordenados por puesto de formación.
///
/// Es el orden que muestran la alineación de la pausa y el intercambio de
/// puestos: estable entre cuadros y por número si dos comparten puesto.
fn on_pitch_ordered(engine: &MatchEngine, team: usize) -> Vec<usize> {
    let mut list = engine.teams[team].on_pitch_indices();
    list.sort_by_key(|index| {
        let player = &engine.teams[team].players[*index];
        (player.formation_slot, player.number)
    });
    list
}

/// Intercambia el puesto de dos jugadores en cancha sin cambiar el once.
///
/// Los índices son posiciones dentro de [`on_pitch_ordered`]. El arquero no se
/// mueve: para cambiarlo se usa la sustitución.
fn swap_lineup_slots(
    engine: &mut MatchEngine,
    team: usize,
    first: usize,
    second: usize,
) -> Result<(), String> {
    let ordered = on_pitch_ordered(engine, team);
    let (Some(&a), Some(&b)) = (ordered.get(first), ordered.get(second)) else {
        return Err("Puesto fuera de la alineación.".into());
    };
    if a == b {
        return Err("Elegí dos jugadores distintos.".into());
    }
    if engine.teams[team].players[a].is_goalkeeper()
        || engine.teams[team].players[b].is_goalkeeper()
    {
        return Err("El arquero no se mueve de la alineación.".into());
    }
    let slot_a = engine.teams[team].players[a].formation_slot;
    let slot_b = engine.teams[team].players[b].formation_slot;
    let position_a = engine.teams[team].players[a].position;
    let position_b = engine.teams[team].players[b].position;
    let role_a = engine.teams[team].players[a].role;
    let role_b = engine.teams[team].players[b].role;
    engine.teams[team].players[a].formation_slot = slot_b;
    engine.teams[team].players[a].position = position_b;
    engine.teams[team].players[a].role = role_b;
    engine.teams[team].players[b].formation_slot = slot_a;
    engine.teams[team].players[b].position = position_a;
    engine.teams[team].players[b].role = role_a;
    engine.teams[team].normalize_goalkeepers();
    Ok(())
}

/// Fila de la lista de alineación en partido.
///
/// La lista mezcla lo que se puede tocar desde la pausa: los once en cancha
/// (intercambiar puestos), el banco (entra sólo por un cambio) y el reordenado
/// automático.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineupRow {
    /// Índice dentro de [`on_pitch_ordered`].
    Starter(usize),
    /// Índice dentro de `bench_indices`.
    Bench(usize),
    /// Reacomodar a los once por encaje con la formación activa.
    Auto,
}

/// Filas de la alineación en partido, en orden de dibujo.
fn lineup_rows(engine: &MatchEngine, team: usize) -> Vec<LineupRow> {
    let mut rows: Vec<LineupRow> = (0..on_pitch_ordered(engine, team).len())
        .map(LineupRow::Starter)
        .collect();
    rows.extend((0..engine.teams[team].bench_indices().len()).map(LineupRow::Bench));
    rows.push(LineupRow::Auto);
    rows
}

/// Cambio entre un titular (fila de cancha) y un jugador del banco.
///
/// Usa la misma vía que la pantalla de sustituciones del motor, así que
/// respeta el límite de cambios y las ventanas.
fn lineup_substitute(
    engine: &mut MatchEngine,
    team: usize,
    starter_row: usize,
    bench_row: usize,
) -> Result<(), String> {
    let ordered = on_pitch_ordered(engine, team);
    let bench = engine.teams[team].bench_indices();
    let (Some(&out), Some(&incoming)) = (ordered.get(starter_row), bench.get(bench_row)) else {
        return Err("Jugador fuera de la alineación.".into());
    };
    let out_id = engine.teams[team].players[out].player_id;
    let in_id = engine.teams[team].players[incoming].player_id;
    engine.substitute(team, out_id, in_id)
}

/// Contexto de formación del motor traducido al de los datos.
///
/// El motor usa `Kickoff/Attack/Defence` y la formación guardada del equipo
/// `Kickoff/WithBall/WithoutBall`: son los mismos tres grupos de PES.
fn data_formation_context(context: rb_sim::offball::FormationContext) -> rb_data::FormationContext {
    match context {
        rb_sim::offball::FormationContext::Kickoff => rb_data::FormationContext::Kickoff,
        rb_sim::offball::FormationContext::Attack => rb_data::FormationContext::WithBall,
        rb_sim::offball::FormationContext::Defence => rb_data::FormationContext::WithoutBall,
    }
}

/// Rango de la línea de un puesto: 0 arquero, 1 defensa, 2 medio, 3 ataque.
fn position_line_rank(position: rb_data::Position) -> i32 {
    if position.is_goalkeeper() {
        0
    } else if position.is_defender() {
        1
    } else if position.is_midfielder() {
        2
    } else {
        3
    }
}

/// Reacomoda a los once en cancha por encaje con los puestos de la formación
/// activa, sin cambiar quién juega.
///
/// Es la "alineación automática" en partido: el arquero siempre va al arco y
/// el resto se asigna al puesto libre más parecido (misma posición, después
/// misma línea, y la distancia al puesto viejo desempata).
fn auto_lineup(engine: &mut MatchEngine, team: usize) {
    let context = data_formation_context(engine.formation_context(team));
    let slots = engine.teams[team].formation.context_slots(context).to_vec();
    if slots.is_empty() {
        return;
    }
    let players: Vec<usize> = on_pitch_ordered(engine, team);
    let mut used = vec![false; slots.len()];
    let mut assignment: Vec<(usize, usize)> = Vec::new();
    // Primero el arquero, para que ningún jugador de campo le saque el arco.
    let mut order: Vec<usize> = players
        .iter()
        .copied()
        .filter(|index| engine.teams[team].players[*index].is_goalkeeper())
        .collect();
    order.extend(
        players
            .iter()
            .copied()
            .filter(|index| !engine.teams[team].players[*index].is_goalkeeper()),
    );
    for index in order {
        let player = &engine.teams[team].players[index];
        let old_slot = engine.teams[team]
            .formation
            .slots
            .get(player.formation_slot)
            .map(|slot| (slot.x, slot.y))
            .unwrap_or((0.5, 0.5));
        let best = (0..slots.len()).filter(|slot| !used[*slot]).min_by(|a, b| {
                let cost = |slot: usize| {
                    let target = &slots[slot];
                    let gk = if target.position.is_goalkeeper() != player.is_goalkeeper() {
                        50
                    } else {
                        0
                    };
                let line = (position_line_rank(target.position)
                    - position_line_rank(player.position))
                            .abs();
                    let exact = if target.position == player.position {
                        0
                    } else {
                        1
                    };
                    let dx = target.x - old_slot.0;
                    let dy = target.y - old_slot.1;
                    // El costo entero manda; la distancia desempata sin
                    // superar nunca un escalón de posición (1 unidad).
                gk * 100 + line * 10 + exact * 2 + if dx * dx + dy * dy > 0.5 { 1 } else { 0 }
                };
                cost(*a).cmp(&cost(*b))
            });
        if let Some(best) = best {
            used[best] = true;
            assignment.push((index, best));
        }
    }
    for (index, slot) in assignment {
        engine.teams[team].players[index].formation_slot = slot;
    }
    engine.teams[team].normalize_goalkeepers();
}

/// Lado del menú de sustituciones que se está mostrando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubsSide {
    /// Eligiendo quién sale.
    Out,
    /// Eligiendo quién entra por el jugador `out` (índice en el equipo).
    In { out: usize },
}

/// Índices de los jugadores en cancha que pueden salir (mismo filtro que usa
/// la lista de la pausa).
fn subs_out_indices(engine: &MatchEngine, team: usize) -> Vec<usize> {
    engine.teams[team]
        .players
        .iter()
        .enumerate()
        .filter(|(_, p)| p.on_pitch && !p.sent_off)
        .map(|(index, _)| index)
        .collect()
}

/// Puestos de la formación activa (el contexto que juega el equipo ahora).
fn active_formation_slots<'a>(
    engine: &'a MatchEngine,
    team: usize,
) -> &'a [rb_data::FormationSlot] {
    let context = data_formation_context(engine.formation_context(team));
    engine.teams[team].formation.context_slots(context)
}

/// Puesto que cubre un jugador: el de su slot en la formación activa.
fn covered_slot(engine: &MatchEngine, team: usize, index: usize) -> rb_data::Position {
    let player = &engine.teams[team].players[index];
    active_formation_slots(engine, team)
        .get(player.formation_slot)
        .map(|slot| slot.position)
        .unwrap_or(player.position)
}

/// Ficha de un jugador para el menú de sustituciones: lo del motor más los
/// puestos secundarios que guarda el mundo.
fn subs_player(
    engine: &MatchEngine,
    team: usize,
    index: usize,
    menu: &PauseMenu,
) -> rb_ui::SubsPlayer {
    let player = &engine.teams[team].players[index];
    rb_ui::SubsPlayer {
        number: player.number,
        name: player.short_name.clone(),
        position: player.position,
        secondary: menu.secondary_of(player.player_id).to_vec(),
        overall: player.overall(),
        stamina: player.stamina,
        yellow: player.yellow_cards > 0,
        injury: player.injury,
        slot: if player.on_pitch {
            Some(player.formation_slot)
        } else {
            None
        },
    }
}

/// Dibuja el menú de sustituciones: lista a la izquierda, mini cancha con el
/// puesto que se cubre y veredicto del cambio a la derecha.
#[allow(clippy::too_many_arguments)]
fn draw_subs_view(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    menu: &PauseMenu,
    theme: &Theme,
    side: SubsSide,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    let team = engine.human_team_slot(menu.team_slot).unwrap_or(0);
    let outfield = subs_out_indices(engine, team);
    let bench = engine.teams[team].bench_indices();
    let rows = match side {
        SubsSide::Out => outfield.len(),
        SubsSide::In { .. } => bench.len(),
    };
    let layout = rb_ui::SubsLayout::new(rb_ui::SubsRect::new(x, y, w, h), rows.max(1));

    let out_index = match side {
        SubsSide::Out => outfield.get(menu.cursor).copied(),
        SubsSide::In { out } => Some(out),
    };
    let in_index = match side {
        SubsSide::In { .. } => bench.get(menu.cursor).copied(),
        SubsSide::Out => None,
    };
    let slot = out_index.map(|index| covered_slot(engine, team, index));
    let out_player = out_index.map(|index| subs_player(engine, team, index, menu));
    let in_player = in_index.map(|index| subs_player(engine, team, index, menu));
    let verdict = match (&out_player, &in_player, slot) {
        (Some(out), Some(incoming), Some(slot)) => Some(rb_ui::evaluate(out, incoming, slot)),
        _ => None,
    };

    let subtitle = match side {
        SubsSide::Out => "Elegí quién sale · ENTER pasa a elegir quién entra".to_string(),
        SubsSide::In { .. } => {
            "Elegí quién entra · arquero sólo por arquero · <-/-> cambia de lado".to_string()
        }
    };
    text::draw_text(
        fb,
        x,
        y - 12,
        &text::truncate(&subtitle, w, 1),
        theme.dim,
        1,
    );

    // Encabezado de columnas: el doble de ancho que la fila (escala 1 contra 2).
    // El doble de ancho por columna: la fila se dibuja a escala 2 y el
    // encabezado a escala 1.
    let header = format!(
        "{:<8}{:<20}{:<14}{:<4}{:<8}{:<6}{}",
        "#", "JUGADOR", "PUESTO", "OVR", "ENERGIA", "ENCAJE", "AVISOS"
    );
    text::draw_text(
        fb,
        layout.header.x,
        layout.header.y,
        &text::truncate(&header, layout.header.w, 1),
        theme.dim,
        1,
    );

    let start = layout.window_start(menu.cursor, rows);
    let visible = layout.visible_rows.min(rows);
    for row in 0..visible {
        let index = start + row;
        let rect = layout.row(row);
        let selected = index == menu.cursor;
        let (player, row_verdict) = match side {
            SubsSide::Out => (
                outfield.get(index).map(|i| subs_player(engine, team, *i, menu)),
                None,
            ),
            SubsSide::In { .. } => {
                let incoming = bench.get(index).map(|i| subs_player(engine, team, *i, menu));
                let verdict = match (&incoming, &out_player, slot) {
                    (Some(incoming), Some(out), Some(slot)) => {
                        Some(rb_ui::evaluate(out, incoming, slot))
                    }
                    _ => None,
                };
                (incoming, verdict)
            }
        };
        let Some(player) = player else {
            continue;
        };
        let invalid = row_verdict.map(|verdict| !verdict.valid()).unwrap_or(false);
        if selected {
            fb.fill_rounded_rect(
                rect.x - 10,
                rect.y - 3,
                rect.w + 20,
                rect.h - 4,
                6,
                theme.accent.shade(0.28),
            );
            fb.fill_rect(rect.x - 10, rect.y - 3, 4, rect.h - 4, theme.accent);
        }
        let color = if invalid {
            theme.error
        } else if selected {
            theme.text
        } else {
            theme.dim
        };
        text::draw_text(
            fb,
            rect.x,
            rect.y + 6,
            &rb_ui::row_text(&player, row_verdict),
            color,
            2,
        );
    }
    if start > 0 {
        text::draw_text(fb, layout.list.x - 2, layout.list.y - 12, "^", theme.dim, 2);
    }
    if start + visible < rows {
        text::draw_text(
            fb,
            layout.list.x - 2,
            layout.list.y + visible as i32 * layout.row_height,
            "v",
            theme.dim,
            2,
        );
    }

    draw_subs_pitch(
        fb,
        engine,
        team,
        &layout,
        out_index,
        in_index,
        verdict.map(|verdict| verdict.valid()).unwrap_or(true),
    );
    text::draw_text(
        fb,
        layout.legend.x,
        layout.legend.y,
        "rojo: sale · verde: entra",
        theme.dim,
        1,
    );
    draw_subs_card(
        fb,
        theme,
        layout.out_card,
        "SALE",
        out_player.as_ref(),
        Color::rgb(230, 80, 70),
    );
    draw_subs_card(
        fb,
        theme,
        layout.in_card,
        "ENTRA",
        in_player.as_ref(),
        Color::rgb(90, 200, 120),
    );
    draw_subs_verdict(
        fb,
        theme,
        layout.verdict,
        verdict,
        out_player.as_ref(),
        in_player.as_ref(),
        slot,
    );
}

/// Mini cancha del menú de sustituciones: formación activa tenue, el puesto que
/// se cubre en rojo y el que entra en verde (rojo si el cambio es inválido).
fn draw_subs_pitch(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    team: usize,
    layout: &rb_ui::SubsLayout,
    out: Option<usize>,
    incoming: Option<usize>,
    valid: bool,
) {
    let pitch = layout.pitch;
    draw_formation_pitch(fb, pitch.x, pitch.y, pitch.w, pitch.h);
    let slots = active_formation_slots(engine, team);
    for slot in slots.iter().take(11) {
        let (px, py) = layout.pitch_point(slot.x, slot.y);
        fb.fill_circle(px, py, 2, Color::rgb(210, 230, 210));
    }
    let out_slot = out.and_then(|index| {
        let player = &engine.teams[team].players[index];
        slots
            .get(player.formation_slot)
            .map(|slot| (player.number, slot.x, slot.y))
    });
    let Some((out_number, slot_x, slot_y)) = out_slot else {
        return;
    };
    let (px, py) = layout.pitch_point(slot_x, slot_y);
    fb.fill_circle(px, py, 5, Color::rgb(230, 80, 70));
    fb.draw_circle(px, py, 6, Color::rgb(255, 220, 210));
    let out_label = format!("#{out_number}");
    text::draw_text(
        fb,
        px - text::text_width(&out_label, 1) / 2,
        py - 14,
        &out_label,
        Color::rgb(255, 170, 160),
        1,
    );
    if let Some(index) = incoming {
        let player = &engine.teams[team].players[index];
        let color = if valid {
            Color::rgb(90, 200, 120)
        } else {
            Color::rgb(240, 90, 80)
        };
        fb.draw_circle(px, py, 10, color);
        fb.draw_circle(px, py, 11, color);
        let in_label = format!("#{}", player.number);
        text::draw_text(
            fb,
            px - text::text_width(&in_label, 1) / 2,
            py + 12,
            &in_label,
            color,
            1,
        );
    }
}

/// Ficha de una línea del menú de sustituciones (quién sale o quién entra).
fn draw_subs_card(
    fb: &mut Framebuffer,
    theme: &Theme,
    rect: rb_ui::SubsRect,
    title: &str,
    player: Option<&rb_ui::SubsPlayer>,
    accent: Color,
) {
    if rect.is_empty() {
        return;
    }
    fb.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, 5, Color::rgb(16, 26, 22));
    fb.draw_rect(rect.x, rect.y, rect.w, rect.h, accent.shade(0.6));
    text::draw_text(fb, rect.x + 8, rect.y + 5, title, accent, 1);
    let Some(player) = player else {
        text::draw_text(fb, rect.x + 8, rect.y + 16, "sin elegir", theme.dim, 1);
        return;
    };
    let line = format!(
        "#{} {} · {}",
        player.number,
        player.name,
        player.positions_label()
    );
    text::draw_text(
        fb,
        rect.x + 8,
        rect.y + 15,
        &text::truncate(&line, rect.w - 16, 1),
        theme.text,
        1,
    );
    let marks = player.marks();
    let detail = format!(
        "OVR {} · {}%{}",
        player.overall,
        player.stamina_percent(),
        if marks.is_empty() {
            String::new()
        } else {
            format!(" · {marks}")
        }
    );
    text::draw_text(
        fb,
        rect.x + 8,
        rect.y + 24,
        &text::truncate(&detail, rect.w - 16, 1),
        theme.dim,
        1,
    );
}

/// Veredicto del cambio: validez, mejora del encaje y ayuda de navegación.
fn draw_subs_verdict(
    fb: &mut Framebuffer,
    theme: &Theme,
    rect: rb_ui::SubsRect,
    verdict: Option<rb_ui::SubsVerdict>,
    out: Option<&rb_ui::SubsPlayer>,
    incoming: Option<&rb_ui::SubsPlayer>,
    slot: Option<rb_data::Position>,
) {
    if rect.is_empty() {
        return;
    }
    fb.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, 5, Color::rgb(14, 22, 20));
    let text_w = (rect.w - 16).max(20);
    let mut line_y = rect.y + 6;
    let line_h = 11;
    let mut line = |fb: &mut Framebuffer, value: &str, color: Color| {
        for part in rb_ui::text::wrap(value, (text_w / 6).max(4) as usize) {
            if line_y + line_h > rect.bottom() {
                return;
            }
            text::draw_text(fb, rect.x + 8, line_y, &part, color, 1);
            line_y += line_h;
        }
    };
    match verdict {
        Some(verdict) => {
            let color = if !verdict.valid() {
                theme.error
            } else if verdict.delta() > 0 {
                theme.success
            } else if verdict.delta() < 0 {
                theme.error
            } else {
                theme.text
            };
            line(fb, &verdict.label(), color);
            if let (Some(out), Some(incoming), Some(slot)) = (out, incoming, slot) {
                line(
                    fb,
                    &format!(
                        "Encaje en {}: {} -> {} (puesto natural {})",
                        slot.short(),
                        out.fit(slot),
                        incoming.fit(slot),
                        incoming.positions_label()
                    ),
                    theme.dim,
                );
            }
            if incoming.map(|p| p.is_goalkeeper()).unwrap_or(false) {
                line(fb, "Arquero: sólo puede entrar por el arquero.", theme.dim);
            }
        }
        None => {
            line(fb, "Elegí un jugador de la lista.", theme.text);
            line(fb, "ENTER confirma · <-/-> cambia de lado.", theme.dim);
            line(fb, "ESC vuelve a la pausa.", theme.dim);
        }
    }
}

fn draw_pause_menu(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    menu: &PauseMenu,
    theme: &Theme,
    profile: ControlProfile,
    controls: &rb_ui::MultiplayerSetup,
) {
    // La estrategia completa ocupa toda la pantalla y tiene su propio dibujo.
    if menu.view == PauseView::GamePlan {
        draw_game_plan(fb, engine, menu, theme);
        return;
    }
    // El editor de jugadas también ocupa toda la pantalla.
    if menu.view == PauseView::Playbook {
        draw_playbook(fb, menu, theme);
        return;
    }
    let (x, y, w, h) = pause_panel_rect(fb);
    fb.fill_rounded_rect(x, y, w, h, 10, Color::rgb(8, 16, 14));
    fb.draw_rect(x, y, w, h, theme.accent);
    text::draw_text(fb, x + 28, y + 20, "PAUSA", theme.accent, 3);

    let team = engine.human_team_slot(menu.team_slot).unwrap_or(0);
    let owner = if engine.human_count() > 1 {
        format!("Jugador {} · ", menu.team_slot + 1)
    } else {
        String::new()
    };
    text::draw_text(
        fb,
        x + 28,
        y + 56,
        &text::truncate(
            &format!(
                "{owner}{} · quedan {} cambios{}",
                engine.teams[team].name,
                engine.remaining_substitutions(team),
                if engine.human_count() > 1 {
                    " · Tab cambia equipo"
                } else {
                    ""
                }
            ),
            w - 56,
            1,
        ),
        theme.dim,
        1,
    );

    // Momentum de cada equipo: flechas de confianza.
    let arrow = |value: f32| {
        if value > 0.08 {
            "▲"
        } else if value < -0.08 {
            "▼"
        } else {
            "-"
        }
    };
    text::draw_text(
        fb,
        x + 28,
        y + 72,
        &text::truncate(
            &format!(
                "Momento: {} {} · {} {} · Posesión {:.0}/{:.0} · Tiros {}/{}",
                engine.teams[0].short_name,
                arrow(engine.momentum(0)),
                engine.teams[1].short_name,
                arrow(engine.momentum(1)),
                engine.stats().possession_percent()[0],
                engine.stats().possession_percent()[1],
                engine.stats().shots[0],
                engine.stats().shots[1]
            ),
            w - 56,
            1,
        ),
        theme.text,
        1,
    );

    let content_x = x + 32;
    let content_y = y + 100;
    let line_height = text::text_height(2) + 12;

    match menu.view {
        PauseView::Main => {
            let items: Vec<String> = PauseMenu::main_items()
                .iter()
                .map(|item| item.to_string())
                .collect();
            draw_menu(
                fb,
                theme,
                content_x,
                content_y,
                w - 64,
                line_height,
                &items,
                menu.cursor,
                items.len(),
                2,
            );
        }
        PauseView::SubsOut => draw_subs_view(
            fb,
            engine,
            menu,
            theme,
            SubsSide::Out,
            content_x,
            content_y,
            w - 64,
            h - 170,
        ),
        PauseView::SubsIn { out } => draw_subs_view(
            fb,
            engine,
            menu,
            theme,
            SubsSide::In { out },
            content_x,
            content_y,
            w - 64,
            h - 170,
        ),
        PauseView::Lineup => {
            text::draw_text(
                fb,
                content_x,
                content_y - 12,
                "Alineación · once, banco y auto · Enter elige origen y destino",
                theme.dim,
                1,
            );
            let ordered = on_pitch_ordered(engine, team);
            let bench = engine.teams[team].bench_indices();
            let rows = lineup_rows(engine, team);
            let mut cards = Vec::new();
            let items: Vec<String> = rows
                .iter()
                .enumerate()
                .map(|(row_index, row)| {
                    let marker = if menu.lineup_pick == Some(row_index) {
                        "* "
                    } else {
                        "  "
                    };
                    match row {
                        LineupRow::Starter(index) => {
                            let player = &engine.teams[team].players[ordered[*index]];
                            cards.push(player.yellow_cards > 0);
                            format!(
                                "{marker}#{:>2} {:<14} {:<3} OVR {:>2}  ENERGÍA {:>3}%",
                                player.number,
                                player.short_name,
                                player.position.short(),
                                player.overall(),
                                (player.stamina * 100.0) as u32
                            )
                        }
                        LineupRow::Bench(index) => {
                            let player = &engine.teams[team].players[bench[*index]];
                            cards.push(player.yellow_cards > 0);
                            format!(
                                "{marker}BANCO #{:>2} {:<10} {:<3} OVR {:>2}",
                                player.number,
                                player.short_name,
                                player.position.short(),
                                player.overall()
                            )
                        }
                        LineupRow::Auto => {
                            cards.push(false);
                            format!("{marker}AUTO · reacomodar el once por puesto")
                        }
                    }
                })
                .collect();
            draw_menu(
                fb,
                theme,
                content_x,
                content_y,
                w - 64,
                line_height,
                &items,
                menu.cursor,
                12,
                1,
            );
            draw_menu_card_marks(
                fb,
                content_x,
                w - 64,
                content_y,
                line_height,
                items.len(),
                menu.cursor,
                12,
                &cards,
            );
        }
        PauseView::Tactics => {
            for (index, (label, value, bar)) in quick_tactic_rows(engine, team).iter().enumerate() {
                let selected = index == menu.cursor;
                let line = match bar {
                    Some(fill) => {
                        let filled = (*fill as usize / 5).min(20);
                        format!(
                            "{:<18} {:>3}  [{}{}]",
                            label,
                            value,
                            "#".repeat(filled),
                            "·".repeat(20 - filled)
                        )
                    }
                    None => format!("{:<18} {}", label, value),
                };
                if selected {
                    fb.fill_rounded_rect(
                        content_x - 10,
                        content_y + index as i32 * line_height - 5,
                        w - 84,
                        line_height,
                        6,
                        theme.accent.shade(0.25),
                    );
                }
                text::draw_text(
                    fb,
                    content_x,
                    content_y + index as i32 * line_height,
                    &line,
                    if selected { theme.accent } else { theme.text },
                    2,
                );
            }
        }
        PauseView::Data => {
            let data = crate::match_data::snapshot(engine);
            let row_w = w - 64;
            text::draw_text(
                fb,
                content_x,
                content_y - 12,
                &text::truncate(&data.context_line(), row_w, 1),
                theme.dim,
                1,
            );
            let mut row_y = content_y + 6;
            for row in &data.rows {
                summary_stat_row(
                    fb, theme, content_x, row_y, row_w, row.label, &row.home, &row.away,
                );
                row_y += 24;
            }
            row_y += 8;
            for (index, best) in data.best.iter().enumerate() {
                let Some(best) = best else { continue };
                let line = format!(
                    "MVP {}: #{} {} · {:.1}",
                    if index == 0 {
                        &data.home_name
                    } else {
                        &data.away_name
                    },
                    best.number,
                    best.name,
                    best.rating
                );
                text::draw_text(
                    fb,
                    content_x,
                    row_y,
                    &text::truncate(&line, row_w, 1),
                    theme.accent,
                    1,
                );
                row_y += 16;
            }
        }
        PauseView::Halftime => {
            use crate::match_data::TeamTalk;
            let data = crate::match_data::snapshot(engine);
            text::draw_text(
                fb,
                content_x,
                content_y,
                &format!("ENTRETIEMPO · {}", data.score_line()),
                theme.accent,
                2,
            );
            // Columna izquierda: los mismos datos que la pestaña "Datos".
            let column_w = (w - 64) / 2 - 16;
            let mut row_y = content_y + 20;
            for row in &data.rows {
                summary_stat_row(
                    fb, theme, content_x, row_y, column_w, row.label, &row.home, &row.away,
                );
                row_y += 22;
            }
            for (index, best) in data.best.iter().enumerate() {
                let Some(best) = best else { continue };
                let line = format!(
                    "MVP {}: #{} {} · {:.1}",
                    if index == 0 {
                        &data.home_name
                    } else {
                        &data.away_name
                    },
                    best.number,
                    best.name,
                    best.rating
                );
                text::draw_text(
                    fb,
                    content_x,
                    row_y,
                    &text::truncate(&line, column_w, 1),
                    theme.dim,
                    1,
                );
                row_y += 14;
            }
            // Columna derecha: la charla.
            let talk_x = content_x + column_w + 32;
            text::draw_text(
                fb,
                talk_x,
                content_y + 20,
                "CHARLA DE ENTRETIEMPO",
                theme.accent,
                1,
            );
            let options: Vec<(String, &str)> = TeamTalk::ALL
                .iter()
                .map(|talk| (talk.label().to_string(), talk.description()))
                .chain(std::iter::once((
                    "Continuar".to_string(),
                    "Reanudar el segundo tiempo.",
                )))
                .collect();
            for (index, (label, description)) in options.iter().enumerate() {
                let y = content_y + 44 + index as i32 * 36;
                if index == menu.cursor {
                    fb.fill_rounded_rect(
                        talk_x - 8,
                        y - 6,
                        column_w + 8,
                        32,
                        5,
                        theme.accent.shade(0.25),
                    );
                }
                text::draw_text(
                    fb,
                    talk_x,
                    y,
                    label,
                    if index == menu.cursor {
                        theme.accent
                    } else {
                        theme.text
                    },
                    2,
                );
                text::draw_text(
                    fb,
                    talk_x,
                    y + 17,
                    &text::truncate(description, column_w, 1),
                    theme.dim,
                    1,
                );
            }
            if let Some(talk) = menu.talk {
                let y = content_y + 44 + options.len() as i32 * 36 + 6;
                text::draw_text(
                    fb,
                    talk_x,
                    y,
                    &text::truncate(
                        &format!(
                            "Elegida: {} · pediría {:+.2} de momento",
                            talk.label(),
                            talk.momentum_delta()
                        ),
                        column_w,
                        1,
                    ),
                    theme.success,
                    1,
                );
            }
        }
        PauseView::GamePlan => {}
        PauseView::Playbook => {}
        PauseView::Controls => {
            text::draw_text(
                fb,
                content_x,
                content_y - 12,
                "Controles del perfil activo · dispositivos por ranura",
                theme.dim,
                1,
            );
            let line_height = text::text_height(1) + 10;
            // La ayuda del perfil es larga: se recorta al ancho del panel para
            // que ninguna línea se salga de la pausa.
            let text_w = w - 72;
            for (index, line) in profile.help_lines().iter().enumerate() {
                text::draw_text(
                    fb,
                    content_x,
                    content_y + index as i32 * line_height,
                    &text::truncate(line, text_w, 1),
                    theme.text,
                    1,
                );
            }
            let offset = profile.help_lines().len() as i32 + 1;
            let active = controls.active_slots();
            for (index, line) in controls.help_lines().iter().enumerate() {
                let slot = active
                    .get(index)
                    .map(|(seat, _)| seat.slot)
                    .unwrap_or(index);
                let (r, g, b) = rb_ui::slot_color(slot);
                text::draw_text(
                    fb,
                    content_x,
                    content_y + (offset + index as i32) * line_height,
                    &text::truncate(line, text_w, 1),
                    Color::rgb(r, g, b),
                    1,
                );
            }
            // Teclas del relato en pantalla, junto al resto de controles.
            text::draw_text(
                fb,
                content_x,
                content_y + (offset + active.len() as i32 + 1) * line_height,
                &text::truncate(
                    "Relato: N prende/apaga · V subtítulos · F6/F7 volumen · F8 voz",
                    text_w,
                    1,
                ),
                theme.dim,
                1,
            );
        }
    }

    if let Some(message) = &menu.message {
        text::draw_text(fb, content_x, y + h - 64, message, theme.success, 2);
    }
    let footer = match menu.view {
        PauseView::Lineup => {
            "W/S elegir · Enter origen y destino (puesto o banco) · AUTO reordena · Esc volver"
                .to_string()
        }
        PauseView::Tactics => format!(
            "Perfil {} (P/Back cambia) · W/S elegir · A/D ajustar · Enter estrategia completa · Esc volver",
            profile.label()
        ),
        PauseView::Controls => format!(
            "Perfil {} (P/Back cambia) · Esc volver",
            profile.label()
        ),
        PauseView::Data => "Datos del partido · Esc vuelve a la pausa".to_string(),
        PauseView::Halftime => {
            "W/S elegir charla · Enter confirmar · Esc reanudar".to_string()
        }
        PauseView::SubsOut => {
            "W/S elegir quién sale · Enter pasa a quién entra · → entra directo · Esc volver"
                .to_string()
        }
        PauseView::SubsIn { .. } => {
            "W/S elegir quién entra · Enter confirmar · <-/-> cambia de lado · Esc volver"
                .to_string()
        }
        _ => format!(
            "Perfil {} (P/Back cambia) · W/S mover · Enter elegir · Esc volver",
            profile.label()
        ),
    };
    text::draw_text(fb, content_x, y + h - 36, &footer, theme.dim, 1);
}

/// Rectángulo opaco del menú de pausa `(x, y, ancho, alto)`.
///
/// Es la misma zona que pinta [`draw_pause_menu`]: la capa de ventana la usa
/// para recortar las mallas 3D y que los jugadores no tapen el panel.
fn pause_panel_rect(fb: &Framebuffer) -> (i32, i32, i32, i32) {
    pause_panel_rect_for(fb.width() as i32, fb.height() as i32)
}

/// Rectángulo opaco del menú de pausa para un tamaño de pantalla dado.
fn pause_panel_rect_for(width: i32, height: i32) -> (i32, i32, i32, i32) {
    let w = (width * 7) / 10;
    let h = (height * 7) / 10;
    ((width - w) / 2, (height - h) / 2, w, h)
}

/// Carteles del HUD que se dibujan sobre la escena 3D.
#[derive(Debug, Clone, Copy, Default)]
struct HudNotices<'a> {
    /// Cartel grande de evento (centrado arriba).
    banner: Option<&'a Banner>,
    /// Entradas visibles de la barra de momentos.
    moment_chips: usize,
}

impl HudNotices<'_> {
    /// Zonas que ocupan los carteles, para recortar las mallas 3D.
    fn rects(&self, fb: &Framebuffer) -> Vec<rb_render::gpu::OverlayRect> {
        let mut rects = Vec::new();
        // El cartel grande se dibuja a escala 3 en la altura 150
        // (`draw_event_banner` y `draw_moment_banner` usan la misma caja).
        if let Some(banner) = self.banner {
            let width = text::text_width(&banner.text, 3);
            let x = (fb.width() as i32 - width) / 2;
            rects.push((x - 18, 140, width + 36, text::text_height(3) + 20));
        }
        // Barra de momentos: arranca en (ancho - 450, 64) y apila 24 px por chip.
        if self.moment_chips > 0 {
            let x = (fb.width() as i32 - 450).max(0);
            let width = (fb.width() as i32 - x - 30).max(20);
            rects.push((x, 64, width, self.moment_chips as i32 * 24));
        }
        rects
    }
}

/// Zonas opacas de UI dibujadas encima de la escena 3D en el cuadro actual.
///
/// En el camino GPU las mallas 3D se presentan después del framebuffer 2D: sin
/// este recorte un jugador podía quedar dibujado encima del menú de pausa, de la
/// estrategia, de los cambios o del panel de pelota parada.
fn match_overlay_rects(
    fb: &Framebuffer,
    engine: &MatchEngine,
    pause: Option<&PauseMenu>,
    notices: HudNotices,
    extra: &[rb_render::gpu::OverlayRect],
    profile: ControlProfile,
    controls: &rb_ui::MultiplayerSetup,
) -> Vec<rb_render::gpu::OverlayRect> {
    let mut rects = Vec::new();
    if let Some(menu) = pause {
        if matches!(menu.view, PauseView::GamePlan | PauseView::Playbook) {
            rects.push((0, 0, fb.width() as i32, fb.height() as i32));
        } else {
            rects.push(pause_panel_rect(fb));
        }
    } else if engine.finished() {
        // Resumen final: ocupa toda la pantalla.
        rects.push((0, 0, fb.width() as i32, fb.height() as i32));
    }
    if let Some(panel) = crate::hud_rules::set_piece_panel_rect(
        engine,
        profile,
        SetPieceDevices::from_setup(controls),
        fb.width() as i32,
        fb.height() as i32,
    ) {
        rects.push(panel);
    }
    // Cartel de "PENAL EN JUEGO": también es UI opaca sobre la escena.
    if engine.penalty_in_play() {
        let label = "PENAL EN JUEGO";
        let width = text::text_width(label, 2);
        let x = (fb.width() as i32 - width) / 2;
        rects.push((x - 16, 92, width + 32, 30));
    }
    // Cartel de evento y barra de momentos: texto que las figuras 3D no deben tapar.
    rects.extend(notices.rects(fb));
    // Carteles transitorios (reinicio, penal, subtítulos, feed y barras de
    // potencia): también se dibujan sobre la escena 3D.
    rects.extend_from_slice(extra);
    rects
}

/// Filas del panel rápido de pausa: (etiqueta, valor visible, relleno 0..100 de
/// la barra). Las filas sin barra son elecciones de texto (estilo, marcaje,
/// trampa).
fn quick_tactic_rows(engine: &MatchEngine, team: usize) -> Vec<(String, String, Option<u8>)> {
    let tactics = &engine.teams[team].tactics;
    let instructions = engine.instructions(team);
    let support = instructions.support_level();
    vec![
        (
            TACTIC_ROWS[0].into(),
            tactics.attacking.to_string(),
            Some(tactics.attacking),
        ),
        (
            TACTIC_ROWS[1].into(),
            tactics.pressing.to_string(),
            Some(tactics.pressing),
        ),
        (
            TACTIC_ROWS[2].into(),
            tactics.tempo.to_string(),
            Some(tactics.tempo),
        ),
        (
            TACTIC_ROWS[3].into(),
            tactics.width.to_string(),
            Some(tactics.width),
        ),
        (
            TACTIC_ROWS[4].into(),
            tactics.defensive_line.to_string(),
            Some(tactics.defensive_line),
        ),
        (
            TACTIC_ROWS[5].into(),
            instructions.style.label().to_string(),
            None,
        ),
        (
            TACTIC_ROWS[6].into(),
            instructions.marking.label().to_string(),
            None,
        ),
        (
            TACTIC_ROWS[7].into(),
            if instructions.offside_trap {
                "sí"
            } else {
                "no"
            }
            .to_string(),
            None,
        ),
        (
            TACTIC_ROWS[8].into(),
            instructions.tackle_aggression.to_string(),
            Some(instructions.tackle_aggression),
        ),
        (
            TACTIC_ROWS[9].into(),
            support.to_string(),
            Some((support - 1) * 50),
        ),
        (
            TACTIC_ROWS[10].into(),
            instructions.fluidity.min(100).to_string(),
            Some(instructions.fluidity.min(100)),
        ),
    ]
}

// ---------------------------------------------------------------------------
// Pantalla de estrategia completa (Game Plan)
// ---------------------------------------------------------------------------

/// ¿El mouse está sobre la fila?
fn plan_hover_row(plan: &GamePlanState, row: PlanRow) -> bool {
    match plan.hover {
        Some(PlanHit::Row(hit)) => hit == row,
        Some(PlanHit::Slider { field, .. }) => row == PlanRow::Field(field),
        _ => false,
    }
}

/// Fondo de una fila del panel: resaltada si tiene foco o hover.
fn draw_plan_row_frame(
    fb: &mut Framebuffer,
    theme: &Theme,
    rect: rb_core::math::Rect,
    focused: bool,
    hovered: bool,
) {
    let x = rect.min.x as i32;
    let y = rect.min.y as i32;
    let w = rect.width() as i32;
    let h = rect.height() as i32;
    let fill = if focused {
        theme.accent.shade(0.28)
    } else if hovered {
        theme.panel.lerp(theme.accent, 0.20)
    } else {
        theme.panel.lerp(theme.background, 0.35)
    };
    fb.fill_rounded_rect(x, y, w, h, 5, fill);
    if focused {
        fb.fill_rect(x, y, 4, h, GOLD);
    }
}

/// Pantalla completa de estrategia: cancha con el once, panel de instrucciones,
/// ficha del jugador, menú contextual y ayuda de controles.
fn draw_game_plan(fb: &mut Framebuffer, engine: &MatchEngine, menu: &PauseMenu, theme: &Theme) {
    draw_game_plan_with_origin(fb, engine, menu, theme, "PAUSA");
}

/// Igual que [`draw_game_plan`], con el origen en el camino de la cabecera
/// (`PAUSA`, `PREVIA`, `CARRERA`), para que el jugador sepa de dónde abrió la
/// estrategia.
fn draw_game_plan_with_origin(
    fb: &mut Framebuffer,
    _engine: &MatchEngine,
    menu: &PauseMenu,
    theme: &Theme,
    origin: &str,
) {
    let Some(plan) = menu.plan.as_ref() else {
        return;
    };
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let layout = GamePlanLayout::new(width, height, plan);
    draw_menu_background(fb, theme);

    let context = plan
        .active_preset()
        .map(|preset| preset.label().to_string())
        .unwrap_or_else(|| "personalizado".into());
    let breadcrumb = format!(
        "{} · ESTRATEGIA · {} · {}",
        origin,
        if plan.team == 0 { "LOCAL" } else { "VISITANTE" },
        plan.team_name
    );
    draw_pes_header(fb, theme, "Estrategia", &breadcrumb, &context);

    // Cancha con el once y los que suben al área.
    let pitch = layout.pitch;
    draw_pes_panel(
        fb,
        theme,
        pitch.min.x as i32 - 10,
        pitch.min.y as i32 - 10,
        pitch.width() as i32 + 20,
        pitch.height() as i32 + 20,
        None,
    );
    draw_vertical_pitch(
        fb,
        pitch.min.x as i32,
        pitch.min.y as i32,
        pitch.width() as i32,
        pitch.height() as i32,
    );
    // Rótulo sobre la cancha, sin tapar las líneas del arco.
    let title = "ONCE EN CANCHA";
    let title_x = pitch.min.x as i32 + 8;
    let title_y = pitch.min.y as i32 + 8;
    fb.fill_rounded_rect(
        title_x - 5,
        title_y - 4,
        text::text_width(title, 1) + 12,
        15,
        4,
        Color::rgb(6, 12, 22),
    );
    text::draw_text(fb, title_x, title_y, title, theme.text, 1);
    draw_plan_tokens(fb, theme, plan, &layout);

    // Panel de instrucciones y ficha del jugador.
    let panel = layout.panel;
    draw_pes_panel(
        fb,
        theme,
        panel.min.x as i32,
        panel.min.y as i32,
        panel.width() as i32,
        panel.height() as i32,
        None,
    );
    draw_plan_panel(fb, theme, plan, &layout);

    // Ayuda en pantalla según el contexto.
    let hints: &[(&str, &str)] = if plan.menu.is_some() {
        &[
            ("W/S", "ELEGIR"),
            ("ENTER", "CONFIRMAR"),
            ("ESC", "CANCELAR"),
            ("MOUSE", "CLIC"),
        ]
    } else if plan.focus_pitch {
        &[
            ("FLECHAS", "ELEGIR JUGADOR"),
            ("TAB", "PANEL"),
            ("ENTER", "FICHA"),
            ("1-5", "PRESET"),
            ("J", "JUGADAS"),
            ("G/L", "GUARDAR/CARGAR"),
            ("ESC", "VOLVER"),
        ]
    } else {
        &[
            ("W/S", "MOVER"),
            ("A/D", "AJUSTAR"),
            ("ENTER", "ABRIR"),
            ("TAB", "CANCHA"),
            ("1-5", "PRESET"),
            ("J", "JUGADAS"),
            ("G/L", "GUARDAR/CARGAR"),
            ("ESC", "VOLVER"),
        ]
    };
    draw_hint_bar(fb, theme, hints);
}

// ---------------------------------------------------------------------------
// Editor de jugadas preparadas
// ---------------------------------------------------------------------------

/// Carácter que representa una tecla para escribir el nombre de una jugada.
fn playbook_key_char(key: Key) -> Option<char> {
    let digits = [
        Key::Num0,
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    if let Some(index) = digits.iter().position(|digit| *digit == key) {
        return Some((b'0' + index as u8) as char);
    }
    if key == Key::Space {
        return Some(' ');
    }
    // Las letras sueltas se leen de su nombre de variante ("A".."Z").
    let name = format!("{key:?}");
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_uppercase() => Some(c),
        _ => None,
    }
}

/// Traduce una tecla a la acción del editor de jugadas, según la fila enfocada.
fn playbook_input_for_key(key: Key, editor: &PlaybookEditor) -> Option<PlaybookInput> {
    use PlaybookInput as Input;
    let name_focus = matches!(editor.focused(), Some(PlaybookRow::Field(PlayField::Name)));
    match key {
        Key::Up => Some(Input::Up),
        Key::Down => Some(Input::Down),
        Key::Left => Some(Input::Left),
        Key::Right => Some(Input::Right),
        Key::Enter => Some(Input::Confirm),
        Key::Escape => Some(Input::Back),
        Key::Tab => Some(Input::Tab),
        Key::Backspace => Some(if name_focus {
            Input::Backspace
        } else {
            Input::Delete
        }),
        Key::A if !name_focus => Some(Input::Add),
        Key::Space if !name_focus => Some(Input::ToggleActive),
        Key::G | Key::F5 if !name_focus => Some(Input::Save),
        Key::L | Key::F9 if !name_focus => Some(Input::Load),
        Key::B if !name_focus => Some(Input::Back),
        other => {
            if name_focus {
                playbook_key_char(other).map(Input::Char)
            } else {
                None
            }
        }
    }
}

/// Color de un rol de jugada preparada.
fn play_role_color(role: PlayRole) -> Color {
    match role {
        PlayRole::Block => Color::rgb(120, 170, 220),
        PlayRole::NearPost => Color::rgb(250, 200, 70),
        PlayRole::FarPost => Color::rgb(250, 150, 60),
        PlayRole::CheckBack => Color::rgb(140, 220, 160),
        PlayRole::Decoy => Color::rgb(230, 120, 160),
        PlayRole::ShortPass => Color::rgb(130, 210, 230),
        PlayRole::SecondWave => Color::rgb(200, 160, 250),
    }
}

/// Dibuja el editor completo de jugadas preparadas (biblioteca o matriz).
fn draw_playbook(fb: &mut Framebuffer, menu: &PauseMenu, theme: &Theme) {
    let Some(editor) = menu.playbook.as_ref() else {
        return;
    };
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let layout = rb_ui::PlaybookLayout::new(width, height, editor);
    draw_menu_background(fb, theme);
    let breadcrumb = format!("PAUSA · ESTRATEGIA · JUGADAS · {}", editor.team_name);
    let context = if editor.dirty {
        format!("{} · SIN GUARDAR", editor.page.label())
    } else {
        editor.page.label().to_string()
    };
    draw_pes_header(fb, theme, "Jugadas preparadas", &breadcrumb, &context);

    for (index, page) in [PlaybookPage::Library, PlaybookPage::Assignments]
        .iter()
        .enumerate()
    {
        let rect = layout.tabs[index];
        let active = editor.page == *page;
        draw_button(
            fb,
            theme,
            rect.min.x as i32,
            rect.min.y as i32,
            rect.width() as i32,
            rect.height() as i32,
            page.label(),
            active,
            active,
        );
    }

    match editor.page {
        PlaybookPage::Library => draw_playbook_library(fb, theme, editor, &layout),
        PlaybookPage::Assignments => draw_playbook_matrix(fb, theme, editor, &layout),
    }

    if let Some(message) = &editor.message {
        let y = layout.footer.min.y as i32 - 14;
        text::draw_text(
            fb,
            layout.footer.min.x as i32,
            y,
            &text::truncate(message, width - 40, 1),
            GOLD,
            1,
        );
    }

    let hints: &[(&str, &str)] = match editor.page {
        PlaybookPage::Library => &[
            ("↑↓", "MOVER"),
            ("←→", "AJUSTAR"),
            ("ENTER", "CONFIRMAR"),
            ("A", "AGREGAR"),
            ("RETROCESO", "BORRAR"),
            ("ESPACIO", "ACTIVAR"),
            ("TAB", "ASIGNACIÓN"),
            ("G/L", "GUARDAR/CARGAR"),
            ("ESC", "VOLVER"),
        ],
        PlaybookPage::Assignments => &[
            ("↑↓", "FILA"),
            ("←→", "BOTÓN"),
            ("ENTER", "ASIGNAR"),
            ("RETROCESO", "QUITAR"),
            ("TAB", "BIBLIOTECA"),
            ("G/L", "GUARDAR/CARGAR"),
            ("ESC", "VOLVER"),
        ],
    };
    draw_hint_bar(fb, theme, hints);
}

/// Página de biblioteca: lista de jugadas, cancha con movimientos y detalle.
fn draw_playbook_library(
    fb: &mut Framebuffer,
    theme: &Theme,
    editor: &rb_ui::PlaybookEditor,
    layout: &rb_ui::PlaybookLayout,
) {
    let plays = editor.plays();
    // Lista de jugadas.
    draw_pes_panel(
        fb,
        theme,
        layout.list.min.x as i32,
        layout.list.min.y as i32,
        layout.list.width() as i32,
        layout.list.height() as i32,
        None,
    );
    text::draw_text(
        fb,
        layout.list.min.x as i32 + 10,
        layout.list.min.y as i32 + 6,
        &format!("BIBLIOTECA ({}/{})", plays.len(), rb_ui::MAX_EDITOR_PLAYS),
        theme.dim,
        1,
    );
    if plays.is_empty() {
        text::draw_text(
            fb,
            layout.list.min.x as i32 + 10,
            layout.list.min.y as i32 + 26,
            "A: crear la primera jugada",
            theme.text,
            1,
        );
    }
    for (index, play) in plays.iter().enumerate() {
        let Some(rect) = layout.list_rows.get(index) else {
            continue;
        };
        let focused = editor.row == index;
        let active = editor.library.is_active(play.id);
        let (x, y) = (rect.min.x as i32, rect.min.y as i32);
        let (w, h) = (rect.width() as i32, rect.height() as i32);
        fb.fill_rounded_rect(
            x,
            y,
            w,
            h,
            4,
            if focused {
                theme.accent.shade(0.30)
            } else {
                theme.panel.lerp(theme.background, 0.35)
            },
        );
        if focused {
            fb.fill_rect(x, y, 4, h, GOLD);
        }
        let marker = if active { "●" } else { "○" };
        let label = text::truncate(
            &format!("{marker} {:>2}  {}", play.id, play.name),
            w - 12,
            1,
        );
        text::draw_text(fb, x + 8, y + 7, &label, theme.text, 1);
    }

    // Cancha con los movimientos de la jugada elegida.
    draw_pes_panel(
        fb,
        theme,
        layout.pitch.min.x as i32 - 10,
        layout.pitch.min.y as i32 - 10,
        layout.pitch.width() as i32 + 20,
        layout.pitch.height() as i32 + 20,
        None,
    );
    let (px, py) = (layout.pitch.min.x as i32, layout.pitch.min.y as i32);
    let (pw, ph) = (layout.pitch.width() as i32, layout.pitch.height() as i32);
    fb.fill_rect(px, py, pw, ph, Color::rgb(16, 52, 28));
    for stripe in 0..6 {
        if stripe % 2 == 0 {
            fb.fill_rect(px + stripe * pw / 6, py, pw / 6, ph, Color::rgb(20, 62, 34));
        }
    }
    let line = Color::rgb(190, 220, 200);
    fb.draw_rect(px, py, pw, ph, line);
    fb.draw_line(px + pw / 2, py, px + pw / 2, py + ph, line);
    // Área grande y chica sobre el arco rival (derecha), más el arco.
    let area_w = pw * 16 / 100;
    let area_h = ph * 55 / 100;
    fb.draw_rect(
        px + pw - area_w,
        py + (ph - area_h) / 2,
        area_w,
        area_h,
        line,
    );
    let small_w = pw * 6 / 100;
    let small_h = ph * 28 / 100;
    fb.draw_rect(
        px + pw - small_w,
        py + (ph - small_h) / 2,
        small_w,
        small_h,
        line,
    );
    fb.fill_rect(
        px + pw - 2,
        py + ph * 38 / 100,
        2,
        ph * 24 / 100,
        Color::rgb(240, 240, 240),
    );
    text::draw_text(fb, px + 8, py + 8, "ARCO RIVAL →", theme.dim, 1);

    // Movimientos repartidos en la cancha.
    let tokens = rb_ui::pitch_tokens(editor);
    for token in &tokens {
        let Some((_, rect)) = layout
            .tokens
            .iter()
            .find(|(index, _)| *index == token.instruction)
        else {
            continue;
        };
        let cx = rect.center().x as i32;
        let cy = rect.center().y as i32;
        let color = play_role_color(token.role);
        let focused = matches!(
            editor.rows().get(editor.row),
            Some(PlaybookRow::Instruction(index)) if *index == token.instruction
        );
        if focused {
            fb.draw_circle(cx, cy, 10, GOLD);
        }
        fb.fill_circle(cx, cy, 7, color);
        fb.draw_circle(cx, cy, 7, Color::rgb(8, 12, 20));
        let label = token.role.label();
        fb.fill_rounded_rect(
            cx - text::text_width(label, 1) as i32 / 2 - 3,
            cy + 9,
            text::text_width(label, 1) as i32 + 6,
            11,
            2,
            Color::rgb(8, 14, 20),
        );
        text::draw_text(
            fb,
            cx - text::text_width(label, 1) as i32 / 2,
            cy + 11,
            label,
            color,
            1,
        );
        if let Some(player) = token
            .player
            .and_then(|index| editor.players.iter().find(|player| player.index == index))
        {
            let number = player.number.to_string();
            text::draw_text(fb, cx - 4, cy - 3, &number, Color::BLACK, 1);
        }
    }

    // Detalle de la jugada.
    draw_pes_panel(
        fb,
        theme,
        layout.detail.min.x as i32,
        layout.detail.min.y as i32,
        layout.detail.width() as i32,
        layout.detail.height() as i32,
        None,
    );
    let Some(play) = editor.selected_play() else {
        return;
    };
    let player_label = |index: usize| {
        editor
            .players
            .iter()
            .find(|player| player.index == index)
            .map(|player| player.label())
            .unwrap_or_else(|| format!("#{index}"))
    };
    let field_values: Vec<(PlayField, String)> = vec![
        (PlayField::Id, play.id.to_string()),
        (PlayField::Name, play.name.clone()),
        (PlayField::Kind, play.kind.label().to_string()),
        (PlayField::Timing, format!("{:.2}", play.timing)),
        (
            PlayField::TargetRole,
            play.target_role
                .map(|role| role.label().to_string())
                .unwrap_or_else(|| "mejor del área".into()),
        ),
        (
            PlayField::TargetPlayer,
            play.preferred_target
                .map(player_label)
                .unwrap_or_else(|| "automático".into()),
        ),
    ];
    text::draw_text(
        fb,
        layout.detail.min.x as i32 + 10,
        layout.detail.min.y as i32 + 6,
        "DETALLE DE LA JUGADA",
        theme.dim,
        1,
    );
    for (index, (field, value)) in field_values.iter().enumerate() {
        let Some(rect) = layout.detail_rows.get(index) else {
            continue;
        };
        let focused = matches!(
            editor.rows().get(editor.row),
            Some(PlaybookRow::Field(f)) if f == field
        );
        let (x, y, w, h) = (
            rect.min.x as i32,
            rect.min.y as i32,
            rect.width() as i32,
            rect.height() as i32,
        );
        fb.fill_rounded_rect(
            x,
            y,
            w,
            h,
            4,
            if focused {
                theme.accent.shade(0.30)
            } else {
                theme.panel.lerp(theme.background, 0.35)
            },
        );
        if focused {
            fb.fill_rect(x, y, 4, h, GOLD);
        }
        text::draw_text(fb, x + 8, y + 7, field.label(), theme.text, 1);
        let value = text::truncate(value, w - text::text_width(field.label(), 1) - 24, 1);
        text::draw_text(
            fb,
            x + w - text::text_width(&value, 1) - 8,
            y + 7,
            &value,
            if focused { GOLD } else { theme.dim },
            1,
        );
    }
    for (index, instruction) in play.instructions.iter().enumerate() {
        let Some(rect) = layout.detail_rows.get(PlayField::ALL.len() + index) else {
            continue;
        };
        let focused = matches!(
            editor.rows().get(editor.row),
            Some(PlaybookRow::Instruction(i)) if *i == index
        );
        let (x, y, w, h) = (
            rect.min.x as i32,
            rect.min.y as i32,
            rect.width() as i32,
            rect.height() as i32,
        );
        fb.fill_rounded_rect(
            x,
            y,
            w,
            h,
            4,
            if focused {
                theme.accent.shade(0.30)
            } else {
                theme.panel.lerp(theme.background, 0.55)
            },
        );
        let who = instruction
            .player
            .map(player_label)
            .unwrap_or_else(|| "automático".into());
        let label = format!(
            "{} · {} · retardo {:.2}",
            who,
            instruction.role.label(),
            instruction.delay
        );
        text::draw_text(
            fb,
            x + 10,
            y + 7,
            &text::truncate(&label, w - 16, 1),
            play_role_color(instruction.role),
            1,
        );
    }
}

/// Página de asignación: matriz tipo × lado × sector × botón.
fn draw_playbook_matrix(
    fb: &mut Framebuffer,
    theme: &Theme,
    editor: &rb_ui::PlaybookEditor,
    layout: &rb_ui::PlaybookLayout,
) {
    draw_pes_panel(
        fb,
        theme,
        layout.matrix.min.x as i32,
        layout.matrix.min.y as i32,
        layout.matrix.width() as i32,
        layout.matrix.height() as i32,
        None,
    );
    let rows = rb_ui::assignment_contexts();
    let assigned = rows
        .iter()
        .enumerate()
        .map(|(row, _)| {
            editor
                .row_assignments(row)
                .iter()
                .filter(|(_, play)| play.is_some())
                .count()
        })
        .sum::<usize>();
    let total = rows.len() * rb_sim::MAX_PLAY_BUTTONS as usize;
    text::draw_text(
        fb,
        layout.matrix.min.x as i32 + 10,
        layout.matrix.min.y as i32 + 6,
        &format!(
            "MATRIZ DE ASIGNACIÓN · {assigned}/{total} combinaciones · Enter cicla sin asignar → jugadas activas"
        ),
        theme.dim,
        1,
    );
    for (button, rect) in layout.matrix_headers.iter().enumerate() {
        let label = rb_ui::trigger_label(button as u8 + 1);
        let selected = editor.matrix_button == button;
        text::draw_text(
            fb,
            rect.center().x as i32 - text::text_width(label, 1) as i32 / 2,
            rect.min.y as i32,
            label,
            if selected { GOLD } else { theme.dim },
            1,
        );
    }
    for (row, context) in rows.iter().enumerate() {
        let Some(rect) = layout.matrix_rows.get(row) else {
            continue;
        };
        let focused_row = editor.row == row;
        let (x, y) = (rect.min.x as i32, rect.min.y as i32);
        let (w, h) = (rect.width() as i32, rect.height() as i32);
        fb.fill_rounded_rect(
            x,
            y,
            w,
            h,
            3,
            if focused_row {
                theme.panel.lerp(theme.accent, 0.16)
            } else {
                theme.panel.lerp(theme.background, 0.45)
            },
        );
        text::draw_text(fb, x + 8, y + 6, &context.label(), theme.text, 1);
        for (button, play) in editor.row_assignments(row) {
            let cell = layout.matrix_cells
                [row * rb_sim::MAX_PLAY_BUTTONS as usize + (button - 1) as usize];
            let (cx, cy) = (cell.min.x as i32, cell.min.y as i32);
            let (cw, ch) = (cell.width() as i32, cell.height() as i32);
            let focused = focused_row && editor.matrix_button == (button - 1) as usize;
            let (bg, border, color, label) = match play {
                Some(play) => (
                    Color::rgb(20, 58, 40),
                    if focused {
                        GOLD
                    } else {
                        Color::rgb(70, 170, 110)
                    },
                    Color::rgb(150, 240, 180),
                    format!("{play}"),
                ),
                None => (
                    Color::rgb(14, 20, 26),
                    if focused {
                        GOLD
                    } else {
                        Color::rgb(42, 54, 64)
                    },
                    theme.dim,
                    "--".to_string(),
                ),
            };
            fb.fill_rounded_rect(cx, cy, cw, ch, 3, bg);
            fb.draw_rect(cx, cy, cw, ch, border);
            text::draw_text_centered(
                fb,
                cx + cw / 2,
                cy + ch / 2 - text::text_height(1) / 2,
                &label,
                color,
                1,
            );
        }
    }
    // Leyenda de la biblioteca activa, para saber qué ids se pueden asignar.
    let active: Vec<String> = editor
        .library
        .active_plays()
        .iter()
        .map(|play| format!("{} {}", play.id, play.name))
        .collect();
    text::draw_text(
        fb,
        layout.matrix.min.x as i32 + 10,
        layout.matrix.max.y as i32 - 13,
        &text::truncate(
            &format!(
                "Activas: {}",
                if active.is_empty() {
                    "ninguna (activá una en la biblioteca)".to_string()
                } else {
                    active.join(" · ")
                }
            ),
            layout.matrix.width() as i32 - 20,
            1,
        ),
        theme.dim,
        1,
    );
}

/// Indicador breve del HUD del partido: contexto de pelota parada, botones
/// disparadores asignados y jugada activa.
fn draw_playbook_hud(fb: &mut Framebuffer, engine: &MatchEngine) {
    let Some(team) = engine
        .human_team()
        .or_else(|| engine.human_slots().first().map(|slot| slot.team))
    else {
        return;
    };
    let Some(hud) = rb_ui::PlaybookHud::from_engine(engine, team) else {
        return;
    };
    let active_line = hud.active_line();
    let x = 16;
    // Debajo del marcador y del reloj, para no pisar el HUD superior.
    let y = 150;
    let width = (560).min(fb.width() as i32 - 32);
    let height = if active_line.is_some() { 34 } else { 20 };
    fb.fill_rounded_rect(x, y, width, height, 4, Color::rgb(8, 14, 20));
    fb.draw_rect(x, y, width, height, Color::rgb(52, 76, 92));
    fb.fill_rect(x, y, 3, height, GOLD);
    text::draw_text(
        fb,
        x + 8,
        y + 5,
        &text::truncate(&hud.line(), width - 14, 1),
        Color::rgb(214, 228, 236),
        1,
    );
    if let Some(active) = active_line {
        text::draw_text(
            fb,
            x + 8,
            y + 18,
            &text::truncate(&active, width - 14, 1),
            GOLD,
            1,
        );
    }
}

/// Tokens del once: dorsal, nombre, selección, hover, marca al hombre y
/// triángulo de "sube al área" en córner.
fn draw_plan_tokens(
    fb: &mut Framebuffer,
    theme: &Theme,
    plan: &GamePlanState,
    layout: &GamePlanLayout,
) {
    let runners = plan.box_runners();
    for (index, player) in plan.players.iter().enumerate() {
        let Some(rect) = layout.tokens.get(index) else {
            continue;
        };
        let cx = rect.center().x as i32;
        let cy = rect.center().y as i32;
        let selected = index == plan.selected;
        let hovered = plan.hover == Some(PlanHit::Token(index));
        if selected {
            fb.draw_circle(cx, cy, 21, GOLD);
        } else if hovered {
            fb.draw_circle(cx, cy, 21, theme.accent);
        }
        let base = if player.is_goalkeeper() {
            Color::rgb(236, 190, 48)
        } else if selected {
            GOLD
        } else {
            theme.accent.shade(0.55)
        };
        fb.fill_circle(cx, cy, 16, base);
        fb.draw_circle(cx, cy, 16, Color::rgb(8, 12, 20));
        let number = player.number.to_string();
        text::draw_text(
            fb,
            cx - text::text_width(&number, 1) / 2,
            cy - 3,
            &number,
            Color::BLACK,
            1,
        );
        let name = text::truncate(&player.name, 68, 1);
        text::draw_text(
            fb,
            cx - text::text_width(&name, 1) / 2,
            cy + 20,
            &name,
            if selected { GOLD } else { theme.text },
            1,
        );
        if runners.contains(&index) {
            fb.fill_polygon(&[(cx, cy - 32), (cx - 5, cy - 25), (cx + 5, cy - 25)], GOLD);
        }
        if matches!(plan.orders.duty(player.id), rb_sim::PlayerDuty::ManMark(_)) {
            fb.fill_circle(cx + 15, cy - 12, 7, Color::rgb(226, 72, 72));
            text::draw_text(fb, cx + 13, cy - 15, "M", Color::WHITE, 1);
        }
    }
}

/// Panel lateral: sliders, elecciones, presets, ficha del jugador, menú
/// contextual y botones.
fn draw_plan_panel(
    fb: &mut Framebuffer,
    theme: &Theme,
    plan: &GamePlanState,
    layout: &GamePlanLayout,
) {
    let panel = layout.panel;
    let px = panel.min.x as i32 + 16;
    let py = panel.min.y as i32 + 16;
    text::draw_text(fb, px, py, "INSTRUCCIONES DE EQUIPO", theme.dim, 1);
    let focused_row = if plan.focus_pitch {
        None
    } else {
        Some(plan.focused())
    };

    for field in PlanField::ALL {
        let Some(rect) = layout.field(field) else {
            continue;
        };
        let row = PlanRow::Field(field);
        let focused = focused_row == Some(row);
        let hovered = plan_hover_row(plan, row);
        draw_plan_row_frame(fb, theme, rect, focused, hovered);
        text::draw_text(
            fb,
            rect.min.x as i32 + 8,
            rect.min.y as i32 + 9,
            field.label(),
            theme.text,
            1,
        );
        let mut value = field.value_text(&plan.instructions);
        if field.is_slider() {
            value = text::truncate(&value, 70, 1);
        }
        let value_x =
            (rect.max.x as i32 - 8 - text::text_width(&value, 1)).max(rect.min.x as i32 + 8);
        text::draw_text(
            fb,
            value_x,
            rect.min.y as i32 + 9,
            &value,
            if focused { GOLD } else { theme.dim },
            1,
        );
        if let Some(bar) = layout.slider_bar(field) {
            let bar_x = bar.min.x as i32;
            let bar_y = bar.min.y as i32;
            let bar_w = bar.width() as i32;
            let bar_h = bar.height() as i32;
            fb.fill_rounded_rect(bar_x, bar_y, bar_w, bar_h, 3, Color::rgb(6, 12, 22));
            let fill = (bar_w as f32 * field.fraction(&plan.instructions)) as i32;
            if fill > 0 {
                fb.fill_rounded_rect(
                    bar_x,
                    bar_y,
                    fill.max(3),
                    bar_h,
                    3,
                    if focused { GOLD } else { theme.accent },
                );
            }
            fb.draw_rect(bar_x, bar_y, bar_w, bar_h, theme.panel_border);
        }
    }

    // Chips de preset: el activo se resalta; al editar deja de estarlo.
    for (index, preset) in rb_sim::TacticalPreset::ALL.iter().enumerate() {
        let row = PlanRow::Preset(index);
        let Some(rect) = layout.row(row) else {
            continue;
        };
        let focused = focused_row == Some(row);
        let hovered = plan_hover_row(plan, row);
        let active = plan.active_preset() == Some(*preset);
        draw_button(
            fb,
            theme,
            rect.min.x as i32,
            rect.min.y as i32,
            rect.width() as i32,
            rect.height() as i32,
            preset.label(),
            focused || hovered || active,
            active,
        );
    }

    // Resumen y leyenda en el espacio libre de la columna izquierda.
    let summary_y = layout
        .field(PlanField::Fluidity)
        .map(|rect| rect.max.y as i32 + 14)
        .unwrap_or(0);
    let limit = layout
        .row(PlanRow::Save)
        .map(|rect| rect.min.y as i32 - 8)
        .unwrap_or(summary_y);
    if summary_y > 0 && limit - summary_y >= 30 {
        text::draw_text(fb, px, summary_y, "RESUMEN", theme.dim, 1);
        text::draw_text(
            fb,
            px,
            summary_y + 16,
            &format!(
                "Acompañan al ataque: {} · Al área en córner: {}",
                plan.instructions.support_joiners(),
                plan.box_runners().len()
            ),
            theme.text,
            1,
        );
        if limit - summary_y >= 50 {
            text::draw_text(
                fb,
                px,
                summary_y + 32,
                &format!(
                    "Presión {} · Línea {} · Fluidez {} · Apoyo {}",
                    plan.instructions.pressing.label(),
                    plan.instructions.defensive_line,
                    plan.instructions.fluidity,
                    plan.instructions.support_level()
                ),
                theme.dim,
                1,
            );
        }
        if limit - summary_y >= 68 {
            text::draw_text(
                fb,
                px,
                summary_y + 48,
                "▲ sube al área en córner · M marca al hombre",
                theme.dim,
                1,
            );
        }
    }

    // Ficha del jugador elegido.
    let detail = layout.detail;
    let dx = detail.min.x as i32;
    let dy = detail.min.y as i32;
    text::draw_text(fb, dx, dy, "JUGADOR ELEGIDO", theme.dim, 1);
    if let Some(player) = plan.selected_player() {
        text::draw_text(
            fb,
            dx,
            dy + 16,
            &text::truncate(
                &format!("#{} {}", player.number, player.name),
                detail.width() as i32,
                2,
            ),
            theme.text,
            2,
        );
        text::draw_text(
            fb,
            dx,
            dy + 34,
            &format!(
                "{} · juego aéreo {:.0}",
                player.position.short(),
                player.aerial
            ),
            theme.dim,
            1,
        );
    }
    let player_rows = [
        (PlanRow::Duty, "Deber", plan.duty_text()),
        (
            PlanRow::CornerRole,
            "Córner",
            plan.role_text(RoleField::Corner),
        ),
        (
            PlanRow::FreeKickRole,
            "Tiro libre",
            plan.role_text(RoleField::FreeKick),
        ),
    ];
    for (row, label, value) in player_rows {
        let Some(rect) = layout.row(row) else {
            continue;
        };
        let focused = focused_row == Some(row);
        let hovered = plan_hover_row(plan, row);
        draw_plan_row_frame(fb, theme, rect, focused, hovered);
        text::draw_text(
            fb,
            rect.min.x as i32 + 8,
            rect.min.y as i32 + 9,
            label,
            theme.text,
            1,
        );
        let value = text::truncate(&value, rect.width() as i32 - 80, 1);
        text::draw_text(
            fb,
            rect.max.x as i32 - 8 - text::text_width(&value, 1),
            rect.min.y as i32 + 9,
            &value,
            if focused { GOLD } else { theme.dim },
            1,
        );
    }

    // Menú contextual modal encima de la ficha.
    if let Some(menu_rect) = layout.menu {
        let mx = menu_rect.min.x as i32;
        let my = menu_rect.min.y as i32;
        let mw = menu_rect.width() as i32;
        let mh = menu_rect.height() as i32;
        fb.fill_rounded_rect(mx, my, mw, mh, 8, Color::rgb(6, 12, 22));
        fb.draw_rect(mx, my, mw, mh, theme.accent);
        let options = plan.menu_options();
        for (index, rect) in layout.menu_options.iter().enumerate() {
            let selected = index == plan.menu_cursor;
            let hovered = plan.hover == Some(PlanHit::MenuOption(index));
            if selected || hovered {
                fb.fill_rounded_rect(
                    rect.min.x as i32,
                    rect.min.y as i32,
                    rect.width() as i32,
                    rect.height() as i32,
                    4,
                    if selected {
                        theme.accent.shade(0.35)
                    } else {
                        theme.panel_border
                    },
                );
            }
            let label = options.get(index).cloned().unwrap_or_default();
            text::draw_text(
                fb,
                rect.min.x as i32 + 8,
                rect.min.y as i32 + 8,
                &text::truncate(&label, rect.width() as i32 - 20, 1),
                if selected { GOLD } else { theme.text },
                1,
            );
        }
    }

    // Botones de persistencia y salida.
    for (row, label) in [
        (PlanRow::Save, "GUARDAR (G)"),
        (PlanRow::Load, "CARGAR (L)"),
        (PlanRow::Close, "VOLVER (ESC)"),
    ] {
        let Some(rect) = layout.row(row) else {
            continue;
        };
        let focused = focused_row == Some(row);
        let hovered = plan_hover_row(plan, row);
        draw_button(
            fb,
            theme,
            rect.min.x as i32,
            rect.min.y as i32,
            rect.width() as i32,
            rect.height() as i32,
            label,
            focused || hovered,
            row == PlanRow::Close,
        );
    }

    if let Some(message) = &plan.message {
        let y = layout
            .row(PlanRow::Save)
            .map(|rect| rect.min.y as i32 - 18)
            .unwrap_or(panel.max.y as i32 - 60);
        text::draw_text(
            fb,
            px,
            y,
            &text::truncate(message, panel.width() as i32 - 32, 1),
            theme.success,
            1,
        );
    }
}

// ---------------------------------------------------------------------------
// Previa del partido: estrategia, plan rival y resumen táctico
// ---------------------------------------------------------------------------

/// Fila activable de la previa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreMatchRow {
    /// Abre la pantalla completa de estrategia del equipo humano.
    Strategy,
    /// Empieza el partido jugable.
    Play,
    /// Resuelve el partido con el motor sin jugarlo.
    Simulate,
    /// Vuelve a la pantalla del modo.
    Back,
}

/// Filas de la previa según el modo: sólo la competición puede simular el
/// partido, porque en carrera la jornada la resuelve la propia carrera.
fn pre_match_rows(allow_simulate: bool) -> Vec<PreMatchRow> {
    let mut rows = vec![PreMatchRow::Strategy, PreMatchRow::Play];
    if allow_simulate {
        rows.push(PreMatchRow::Simulate);
    }
    rows.push(PreMatchRow::Back);
    rows
}

fn pre_match_label(row: PreMatchRow) -> &'static str {
    match row {
        PreMatchRow::Strategy => "ESTRATEGIA DEL EQUIPO",
        PreMatchRow::Play => "JUGAR PARTIDO",
        PreMatchRow::Simulate => "SIMULAR PARTIDO",
        PreMatchRow::Back => "VOLVER",
    }
}

/// Datos de la previa de un partido de competición o carrera.
#[derive(Debug, Clone)]
struct PreMatchInfo {
    /// Título de la pantalla.
    title: String,
    /// Camino: competición o carrera, fecha y rival.
    breadcrumb: String,
    /// Chip de contexto (`LOCAL`, `VISITANTE`, `TU EQUIPO`).
    context: String,
    home: TeamId,
    away: TeamId,
    /// 0 si el equipo humano es local, 1 si es visitante.
    human_side: usize,
    rules: CompetitionRules,
    seed: u64,
    allow_simulate: bool,
}

impl PreMatchInfo {
    fn human_side(&self) -> usize {
        self.human_side.min(1)
    }

    fn rival_side(&self) -> usize {
        1 - self.human_side()
    }

    fn human_team(&self) -> TeamId {
        if self.human_side() == 0 {
            self.home
        } else {
            self.away
        }
    }

    fn rival_team(&self) -> TeamId {
        if self.human_side() == 0 {
            self.away
        } else {
            self.home
        }
    }
}

/// Reglas del partido de la carrera: las de la competición que lo programa
/// (liga, copa o supercopa); si no se encuentra, las estándar.
fn career_match_rules(
    world: &World,
    career: &rb_ui::Career,
    scheduled: &SeasonMatch,
) -> CompetitionRules {
    career
        .season_state()
        .competitions
        .iter()
        .find(|competition| {
            competition.matches.iter().any(|m| {
                m.date == scheduled.date && m.home == scheduled.home && m.away == scheduled.away
            })
        })
        .and_then(|competition| world.competition(competition.id))
        .map(|competition| competition.rules.clone())
        .unwrap_or_else(CompetitionRules::standard)
}

/// Resultado de la previa.
#[derive(Debug, Clone, Copy, PartialEq)]
enum PreMatchChoice {
    Play,
    Simulate(MatchScore),
    Back,
}

/// Motor de la previa: mismo armado que el partido jugable (alineaciones
/// elegidas y una ranura humana) para que la estrategia muestre el once real.
fn pre_match_engine(
    world: &World,
    lineups: &rb_ui::LineupBook,
    info: &PreMatchInfo,
) -> MatchEngine {
    let config = MatchConfig {
        home: info.home,
        away: info.away,
        rules: info.rules.clone(),
        physics: world.physics,
        seed: info.seed,
    };
    let mut engine = MatchEngine::new(world, config);
    for slot in 0..2 {
        let team_id = engine.teams[slot].team_id;
        if let Some(lineup) = lineups.get(team_id) {
            apply_lineup(&mut engine, slot, world, lineup);
        }
    }
    engine.set_human_slot(0, info.human_side(), None);
    place_kickoff_kicker(&mut engine, 0);
    engine.set_difficulty(world.settings.difficulty);
    engine
}

/// Guarda el libro de planes si la previa tiene un directorio real.
fn save_plan_book(menu: &PauseMenu) {
    if let Some(dir) = &menu.save_dir {
        let _ = menu.plan_book.save(dir);
    }
}

/// Previa de un partido: estrategia del equipo, plan del rival y salida.
///
/// Devuelve qué hacer después: jugar, simular (con el marcador) o volver.
#[allow(clippy::too_many_arguments)]
fn pre_match_screen(
    window: &mut Window,
    fb: &mut Framebuffer,
    world: &World,
    lineups: &rb_ui::LineupBook,
    info: &PreMatchInfo,
    coach: bool,
    theme: &Theme,
    audio: &mut AudioEngine,
) -> io::Result<PreMatchChoice> {
    let mut engine = pre_match_engine(world, lineups, info);
    // La pausa en partido ya administra el libro de planes del usuario.
    let mut menu = PauseMenu::in_match(world, &engine);
    let mut sources =
        rb_ui::apply_match_plans(&mut engine, world, &menu.plan_book, &[info.human_team()]);
    // Entrenador dinámico del rival: se engancha sobre el plan ya aplicado,
    // así la previa muestra el plan que va a jugar y el "simular" lo respeta.
    if coach {
        rb_ui::attach_coach_to_opponents(&mut engine, world, &[info.human_team()]);
    }
    let rows = pre_match_rows(info.allow_simulate);
    let mut cursor = 0usize;
    let mut profile = ControlProfile::default();
    let controls = rb_ui::MultiplayerSetup::default();

    loop {
        let hits = draw_pre_match(fb, world, &engine, theme, info, cursor, sources, &rows);
        window.present(fb);
        for event in window.poll_events() {
            match event {
                InputEvent::Close => window.close(),
                InputEvent::KeyDown(key) => match key {
                    Key::Up | Key::W => {
                        cursor = if cursor == 0 {
                            rows.len() - 1
                        } else {
                            cursor - 1
                        };
                        audio.play(Sound::UiMove);
                    }
                    Key::Down | Key::S => {
                        cursor = (cursor + 1) % rows.len();
                        audio.play(Sound::UiMove);
                    }
                    Key::Enter | Key::Space => {
                        audio.play(Sound::UiSelect);
                        let row = rows[cursor.min(rows.len() - 1)];
                        if let Some(choice) = activate_pre_match_row(
                            row,
                            window,
                            fb,
                            &mut menu,
                            &mut engine,
                            info,
                            theme,
                            audio,
                            &profile,
                            &controls,
                            &mut sources,
                        )? {
                            return Ok(choice);
                        }
                    }
                    Key::Escape | Key::Backspace | Key::B => {
                        save_plan_book(&menu);
                        return Ok(PreMatchChoice::Back);
                    }
                    Key::M => audio.set_muted(!audio.is_muted()),
                    Key::P => profile = profile.next(),
                    _ => {}
                },
                InputEvent::MouseMove { x, y } => {
                    if let Some(index) = menu_hit_test(&hits, x, y) {
                        cursor = index;
                    }
                }
                InputEvent::MouseDown {
                    button: MouseButton::Left,
                    x,
                    y,
                } => {
                    if let Some(index) = menu_hit_test(&hits, x, y) {
                        cursor = index;
                        let row = rows[cursor.min(rows.len() - 1)];
                        if let Some(choice) = activate_pre_match_row(
                            row,
                            window,
                            fb,
                            &mut menu,
                            &mut engine,
                            info,
                            theme,
                            audio,
                            &profile,
                            &controls,
                            &mut sources,
                        )? {
                            return Ok(choice);
                        }
                    }
                }
                _ => {}
            }
        }
        if !window.is_open() {
            return Ok(PreMatchChoice::Back);
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Ejecuta la fila elegida en la previa. Devuelve `Some` cuando hay que salir.
#[allow(clippy::too_many_arguments)]
fn activate_pre_match_row(
    row: PreMatchRow,
    window: &mut Window,
    fb: &mut Framebuffer,
    menu: &mut PauseMenu,
    engine: &mut MatchEngine,
    info: &PreMatchInfo,
    theme: &Theme,
    audio: &mut AudioEngine,
    profile: &ControlProfile,
    controls: &rb_ui::MultiplayerSetup,
    sources: &mut [PlanSource; 2],
) -> io::Result<Option<PreMatchChoice>> {
    match row {
        PreMatchRow::Strategy => {
            run_game_plan_overlay(
                window, fb, menu, engine, theme, audio, profile, controls, "PREVIA",
            )?;
            // Al cerrar la estrategia el plan del equipo queda guardado.
            if menu.plan_book.get(info.human_team()).is_some() {
                sources[info.human_side()] = PlanSource::Saved;
            }
            Ok(None)
        }
        PreMatchRow::Play => {
            save_plan_book(menu);
            Ok(Some(PreMatchChoice::Play))
        }
        PreMatchRow::Simulate => {
            save_plan_book(menu);
            // El reloj del motor corre comprimido: se simula hasta el final en
            // vez de cortar por cantidad de pasos (cortaba a los 36 minutos de
            // juego y devolvía un 0-0 por defecto).
            engine.simulate_to_end();
            Ok(Some(PreMatchChoice::Simulate(
                engine.result().unwrap_or_default(),
            )))
        }
        PreMatchRow::Back => {
            save_plan_book(menu);
            Ok(Some(PreMatchChoice::Back))
        }
    }
}

/// Corre la pantalla de estrategia sobre un partido todavía no jugado y vuelve
/// a la previa al cerrarla (Esc/B). También responde al mouse y a los presets.
#[allow(clippy::too_many_arguments)]
fn run_game_plan_overlay(
    window: &mut Window,
    fb: &mut Framebuffer,
    menu: &mut PauseMenu,
    engine: &mut MatchEngine,
    theme: &Theme,
    audio: &mut AudioEngine,
    _profile: &ControlProfile,
    _controls: &rb_ui::MultiplayerSetup,
    origin: &str,
) -> io::Result<()> {
    menu.open_plan(engine);
    let mut mouse_left_down = false;
    while window.is_open() {
        draw_game_plan_with_origin(fb, engine, menu, theme, origin);
        window.present(fb);
        for event in window.poll_events() {
            match event {
                InputEvent::Close => window.close(),
                InputEvent::KeyDown(key) => {
                    if key == Key::J {
                        run_playbook_overlay(window, fb, menu, engine, theme)?;
                        continue;
                    }
                    let plan_input = match key {
                        Key::Up | Key::W => Some(PlanInput::Up),
                        Key::Down | Key::S => Some(PlanInput::Down),
                        Key::Left | Key::A => Some(PlanInput::Left),
                        Key::Right | Key::D => Some(PlanInput::Right),
                        Key::Enter | Key::Space => Some(PlanInput::Confirm),
                        Key::Escape | Key::Backspace | Key::B => Some(PlanInput::Back),
                        Key::Tab => Some(PlanInput::Tab),
                        _ => None,
                    };
                    if let Some(input) = plan_input {
                        menu.plan_input(engine, input);
                        if menu.view != PauseView::GamePlan {
                            return Ok(());
                        }
                        continue;
                    }
                    if let Some(index) = preset_from_key(key) {
                        menu.plan_apply_preset(engine, index);
                    } else {
                        match key {
                            Key::G | Key::F5 => menu.plan_save(),
                            Key::L | Key::F9 => menu.plan_load(engine),
                            Key::M => audio.set_muted(!audio.is_muted()),
                            _ => {}
                        }
                    }
                }
                InputEvent::MouseMove { x, y } => {
                    if mouse_left_down {
                        menu.plan_drag(engine, fb.width() as i32, fb.height() as i32, x, y);
                    } else {
                        menu.plan_hover(fb.width() as i32, fb.height() as i32, x, y);
                    }
                }
                InputEvent::MouseDown {
                    button: MouseButton::Left,
                    x,
                    y,
                } => {
                    mouse_left_down = true;
                    menu.plan_click(engine, fb.width() as i32, fb.height() as i32, x, y);
                    if menu.view != PauseView::GamePlan {
                        return Ok(());
                    }
                }
                InputEvent::MouseUp {
                    button: MouseButton::Left,
                    ..
                } => {
                    mouse_left_down = false;
                    menu.plan_end_drag();
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    Ok(())
}

/// Corre el editor de jugadas preparadas encima de la estrategia hasta volver
/// (Esc/B). Los cambios se aplican al motor al cerrar y se guardan con G.
fn run_playbook_overlay(
    window: &mut Window,
    fb: &mut Framebuffer,
    menu: &mut PauseMenu,
    engine: &mut MatchEngine,
    theme: &Theme,
) -> io::Result<()> {
    while window.is_open() {
        draw_playbook(fb, menu, theme);
        window.present(fb);
        for event in window.poll_events() {
            match event {
                InputEvent::Close => window.close(),
                InputEvent::KeyDown(key) => {
                    let action = menu
                        .playbook
                        .as_ref()
                        .and_then(|editor| playbook_input_for_key(key, editor));
                    if let Some(input) = action {
                        menu.playbook_input(engine, input);
                        if menu.view != PauseView::Playbook {
                            return Ok(());
                        }
                    }
                }
                InputEvent::MouseDown {
                    button: MouseButton::Left,
                    x,
                    y,
                } => {
                    menu.playbook_click(engine, fb.width() as i32, fb.height() as i32, x, y);
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    Ok(())
}

/// Dibuja la previa completa y devuelve las zonas clickeables de los botones.
#[allow(clippy::too_many_arguments)]
fn draw_pre_match(
    fb: &mut Framebuffer,
    world: &World,
    engine: &MatchEngine,
    theme: &Theme,
    info: &PreMatchInfo,
    cursor: usize,
    sources: [PlanSource; 2],
    rows: &[PreMatchRow],
) -> Vec<MenuHit> {
    draw_menu_background(fb, theme);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let header_y = draw_pes_header(fb, theme, &info.title, &info.breadcrumb, &info.context);

    // Fichas de los dos equipos, con el plan que juega cada uno.
    let gap = 24;
    let card_w = (width - 80 - gap) / 2;
    let card_h = 112;
    let card_y = header_y + 2;
    for side in 0..2 {
        let team = if side == 0 { info.home } else { info.away };
        let x = 40 + side as i32 * (card_w + gap);
        draw_pre_match_team_card(
            fb,
            theme,
            world,
            x,
            card_y,
            card_w,
            card_h,
            team,
            if side == 0 { "LOCAL" } else { "VISITANTE" },
            side == info.human_side(),
            sources[side],
            engine.has_ai_coach(side),
        );
    }

    // Informe táctico del rival + su formación.
    let brief_y = card_y + card_h + 14;
    let brief_h = (height - brief_y - 104).max(120);
    let brief_w = (width - 80) * 58 / 100;
    draw_pes_panel(
        fb,
        theme,
        40,
        brief_y,
        brief_w,
        brief_h,
        Some("INFORME DEL RIVAL"),
    );
    let rival_side = info.rival_side();
    let brief = rb_ui::TacticalBrief::from_engine(engine, rival_side, sources[rival_side]);
    let coach_line = rb_ui::coach_status_line(engine, rival_side);
    let mut y = brief_y + 42;
    text::draw_text(
        fb,
        60,
        y,
        &format!("{} · {}", brief.team_name, brief.formation),
        theme.accent,
        2,
    );
    y += 30;
    if let Some(line) = &coach_line {
        text::draw_text(
            fb,
            60,
            y,
            &text::truncate(line, brief_w - 40, 1),
            theme.accent,
            1,
        );
        y += 18;
    }
    for line in brief.lines() {
        if y + 16 > brief_y + brief_h - 8 {
            break;
        }
        text::draw_text(
            fb,
            60,
            y,
            &text::truncate(&line, brief_w - 40, 1),
            theme.text,
            1,
        );
        y += 18;
    }

    let pitch_x = 40 + brief_w + 20;
    let pitch_w = width - 80 - brief_w - 20;
    draw_pes_panel(
        fb,
        theme,
        pitch_x,
        brief_y,
        pitch_w,
        brief_h,
        Some("FORMACIÓN RIVAL"),
    );
    if let Some(club) = world.team(brief.team) {
        draw_brief_pitch(
            fb,
            theme,
            pitch_x + 18,
            brief_y + 40,
            pitch_w - 36,
            brief_h - 58,
            &club.tactics.formation,
        );
    }

    // Botones de la previa.
    let button_y = height - 88;
    let button_h = 34;
    let button_gap = 14;
    let button_w = (width - 80 - button_gap * (rows.len() as i32 - 1)) / rows.len() as i32;
    let mut hits = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let x = 40 + index as i32 * (button_w + button_gap);
        draw_button(
            fb,
            theme,
            x,
            button_y,
            button_w,
            button_h,
            pre_match_label(*row),
            index == cursor,
            *row == PreMatchRow::Play,
        );
        hits.push(MenuHit {
            index,
            rect: (x, button_y, button_w, button_h),
        });
    }

    draw_hint_bar(
        fb,
        theme,
        &[
            ("W/S", "ELEGIR"),
            ("ENTER", "ABRIR"),
            ("ESC", "VOLVER"),
            ("MOUSE", "CLIC"),
        ],
    );
    hits
}

/// Ficha compacta de un equipo en la previa: colores, escudo, overall,
/// formación y el plan que juega.
#[allow(clippy::too_many_arguments)]
fn draw_pre_match_team_card(
    fb: &mut Framebuffer,
    theme: &Theme,
    world: &World,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    team: TeamId,
    side: &str,
    selected: bool,
    source: PlanSource,
    coach: bool,
) {
    let Some(club) = world.team(team) else {
        return;
    };
    let primary = Color::from_hex(&club.colors.primary).unwrap_or(theme.accent);
    let secondary = Color::from_hex(&club.colors.secondary).unwrap_or(Color::WHITE);
    gradient_rect(fb, x, y, w, h, theme.panel.lerp(primary, 0.22), theme.panel);
    fb.draw_rect(x, y, w, h, if selected { GOLD } else { theme.panel_border });
    fb.fill_rect(x + 1, y + 1, w - 2, 5, primary);
    fb.fill_rect(x + 1, y + 6, w - 2, 2, secondary);
    text::draw_text(fb, x + 16, y + 16, side, theme.dim, 1);

    let overall = rb_ui::team_strength(world, team);
    text::draw_text(
        fb,
        x + w - 58,
        y + 12,
        &overall.to_string(),
        if selected { GOLD } else { theme.text },
        3,
    );
    text::draw_text(fb, x + w - 44, y + 40, "OVR", theme.dim, 1);

    rb_render::draw_team_crest(fb, x + 16, y + 30, 52, &club.name, primary, secondary);
    let name = text::truncate(&club.name, w - 120, 2);
    text::draw_text(fb, x + 78, y + 30, &name, theme.text, 2);
    let sub = if club.country.is_empty() {
        club.code.clone()
    } else {
        format!("{} · {}", club.code, club.country)
    };
    text::draw_text(fb, x + 78, y + 52, &sub, theme.dim, 1);
    text::draw_text(
        fb,
        x + 78,
        y + 68,
        &format!("Formación {}", club.tactics.formation.name),
        theme.accent,
        1,
    );

    let (plan_label, plan_color) = match source {
        PlanSource::Saved => ("PLAN GUARDADO", theme.success),
        PlanSource::Generated => ("PLAN IA", theme.accent),
        PlanSource::Base => ("TÁCTICAS BASE", theme.dim),
    };
    let plan_label = if coach {
        format!("{plan_label} + DT")
    } else {
        plan_label.to_string()
    };
    text::draw_text(fb, x + 16, y + h - 20, &plan_label, plan_color, 1);
}

/// Mini cancha vertical con la formación, para el panel del rival.
fn draw_brief_pitch(
    fb: &mut Framebuffer,
    _theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    formation: &rb_data::Formation,
) {
    if w < 40 || h < 60 {
        return;
    }
    draw_vertical_pitch(fb, x, y, w, h);
    for slot in formation.slots.iter().take(11) {
        let px = x + (slot.y * w as f32) as i32;
        let py = y + h - (slot.x * h as f32) as i32;
        let color = if slot.position.is_goalkeeper() {
            Color::rgb(236, 190, 48)
        } else if slot.position.is_defender() {
            Color::rgb(88, 144, 220)
        } else if slot.position.is_midfielder() {
            Color::rgb(88, 190, 120)
        } else {
            Color::rgb(220, 96, 96)
        };
        fb.fill_circle(px, py, 6, color);
        fb.draw_circle(px, py, 6, Color::rgb(8, 12, 20));
        let label = slot.position.short();
        text::draw_text(
            fb,
            px - text::text_width(label, 1) / 2,
            py - 3,
            label,
            Color::BLACK,
            1,
        );
    }
}

/// Traduce el estado del gamepad a acciones del menú de pausa.
fn pause_pad_action(
    menu: &mut PauseMenu,
    engine: &mut MatchEngine,
    pad: &rb_render::GamepadState,
    previous: GamepadButtons,
) -> PauseAction {
    let buttons = pad.buttons;
    // En el editor de jugadas el gamepad navega y edita como el teclado.
    if menu.view == PauseView::Playbook {
        let mut input = None;
        if buttons.dpad_up && !previous.dpad_up {
            input = Some(PlaybookInput::Up);
        } else if buttons.dpad_down && !previous.dpad_down {
            input = Some(PlaybookInput::Down);
        } else if buttons.dpad_left && !previous.dpad_left {
            input = Some(PlaybookInput::Left);
        } else if buttons.dpad_right && !previous.dpad_right {
            input = Some(PlaybookInput::Right);
        }
        if buttons.a && !previous.a {
            input = Some(PlaybookInput::Confirm);
        }
        if buttons.b && !previous.b {
            input = Some(PlaybookInput::Back);
        }
        if buttons.left_shoulder && !previous.left_shoulder {
            input = Some(PlaybookInput::Tab);
        }
        if buttons.right_shoulder && !previous.right_shoulder {
            input = Some(PlaybookInput::Tab);
        }
        if buttons.x && !previous.x {
            input = Some(PlaybookInput::Add);
        }
        if buttons.y && !previous.y {
            input = Some(PlaybookInput::ToggleActive);
        }
        if let Some(input) = input {
            menu.playbook_input(engine, input);
        }
        return PauseAction::Redraw;
    }
    // En la estrategia completa el gamepad navega el Game Plan: D-pad/stick
    // mueven, A confirma, B vuelve y LB/RB cambian de preset.
    if menu.view == PauseView::GamePlan {
        let mut input = None;
        if buttons.dpad_up && !previous.dpad_up {
            input = Some(PlanInput::Up);
        } else if buttons.dpad_down && !previous.dpad_down {
            input = Some(PlanInput::Down);
        } else if buttons.dpad_left && !previous.dpad_left {
            input = Some(PlanInput::Left);
        } else if buttons.dpad_right && !previous.dpad_right {
            input = Some(PlanInput::Right);
        }
        // Stick izquierdo: se repite sólo cuando cambia de dirección.
        let stick = (
            if pad.left_stick.0 > 0.5 {
                1
            } else if pad.left_stick.0 < -0.5 {
                -1
            } else {
                0
            },
            if pad.left_stick.1 > 0.5 {
                1
            } else if pad.left_stick.1 < -0.5 {
                -1
            } else {
                0
            },
        );
        if input.is_none() && stick != menu.pad_stick && stick != (0, 0) {
            input = match stick {
                (0, -1) => Some(PlanInput::Up),
                (0, 1) => Some(PlanInput::Down),
                (-1, 0) => Some(PlanInput::Left),
                (1, 0) => Some(PlanInput::Right),
                _ => None,
            };
        }
        menu.pad_stick = stick;
        if buttons.a && !previous.a {
            input = Some(PlanInput::Confirm);
        }
        if buttons.b && !previous.b {
            input = Some(PlanInput::Back);
        }
        if buttons.left_shoulder && !previous.left_shoulder {
            input = Some(PlanInput::PresetPrev);
        }
        if buttons.right_shoulder && !previous.right_shoulder {
            input = Some(PlanInput::PresetNext);
        }
        if let Some(input) = input {
            menu.plan_input(engine, input);
        }
        return PauseAction::Redraw;
    }
    if buttons.dpad_up && !previous.dpad_up {
        menu.up(engine);
    }
    if buttons.dpad_down && !previous.dpad_down {
        menu.down(engine);
    }
    if buttons.dpad_left && !previous.dpad_left {
        menu.adjust(engine, -5);
    }
    if buttons.dpad_right && !previous.dpad_right {
        menu.adjust(engine, 5);
    }
    if buttons.a && !previous.a {
        return menu.activate(engine);
    }
    if buttons.b && !previous.b && menu.back() {
        return PauseAction::Resume;
    }
    if buttons.start && !previous.start {
        return PauseAction::Resume;
    }
    PauseAction::Redraw
}

/// Reemplaza la alineación automática del motor por la elegida en el menú:
/// titulares en orden de puesto, banco en orden de preferencia. Se hace justo
/// después de crear el motor y antes del primer paso, cuando todavía no hay
/// referencias a índices de jugadores.
fn apply_lineup(engine: &mut MatchEngine, slot: usize, world: &World, lineup: &rb_ui::Lineup) {
    if slot >= engine.teams.len() {
        return;
    }
    let formation = engine.teams[slot].formation.clone();
    let direction = engine.teams[slot].attacking_dir;
    let bench_size = engine.teams[slot].bench_size as usize;
    let slots = formation.slots.clone();
    let mut players: Vec<MatchPlayer> = Vec::new();
    let mut used: Vec<PlayerId> = Vec::new();

    for (index, id) in lineup.starters.iter().take(11).enumerate() {
        let Some(data) = world.player(*id) else {
            continue;
        };
        if used.contains(id) {
            continue;
        }
        used.push(*id);
        let mut player = MatchPlayer::from_data(data, index);
        let slot = slots.get(index).or_else(|| slots.last());
        let mut pos = slot
            .map(|slot| Vec2::new(slot.x * PITCH_LENGTH, slot.y * PITCH_WIDTH))
            .unwrap_or(rb_sim::geometry::CENTER);
        if direction < 0.0 {
            pos = rb_sim::geometry::mirror(pos);
        }
        player.pos = pos;
        player.target = pos;
        player.on_pitch = true;
        player.facing = if direction > 0.0 { Vec2::X } else { -Vec2::X };
        players.push(player);
    }

    // Robustez: si la alineación venía incompleta, completar con los titulares
    // automáticos que no se hayan usado.
    for original in engine.teams[slot].players.iter().filter(|p| p.on_pitch) {
        if players.len() >= 11 {
            break;
        }
        if used.contains(&original.player_id) {
            continue;
        }
        used.push(original.player_id);
        let mut player = original.clone();
        player.formation_slot = players.len();
        players.push(player);
    }

    let mut on_bench = 0usize;
    for id in lineup.bench.iter() {
        if on_bench >= bench_size {
            break;
        }
        if used.contains(id) {
            continue;
        }
        let Some(data) = world.player(*id) else {
            continue;
        };
        used.push(*id);
        let mut player = MatchPlayer::from_data(data, 0);
        player.pos = Vec2::new(-10.0 - on_bench as f32, -10.0);
        player.target = player.pos;
        players.push(player);
        on_bench += 1;
    }
    for original in engine.teams[slot].players.iter().filter(|p| !p.on_pitch) {
        if on_bench >= bench_size {
            break;
        }
        if used.contains(&original.player_id) {
            continue;
        }
        used.push(original.player_id);
        players.push(original.clone());
        on_bench += 1;
    }

    engine.teams[slot].players = players;
}

/// Deja al pateador del saque inicial cerca del balón, como hace el motor
/// antes de que se reemplace la alineación.
fn place_kickoff_kicker(engine: &mut MatchEngine, kicking: usize) {
    if kicking >= engine.teams.len() {
        return;
    }
    let direction = engine.teams[kicking].attacking_dir;
    if let Some(index) = engine.teams[kicking]
        .players
        .iter()
        .position(|player| player.on_pitch && !player.is_goalkeeper())
    {
        let pos = rb_sim::geometry::CENTER - Vec2::new(direction * 0.6, 0.0);
        let player = &mut engine.teams[kicking].players[index];
        player.pos = pos;
        player.target = pos;
    }
}

/// Ranura humana que usa el bloque de teclado `block`, si hay alguna.
fn keyboard_slot(controls: &rb_ui::MultiplayerSetup, block: rb_ui::KeyboardBlock) -> Option<usize> {
    controls
        .active_slots()
        .into_iter()
        .find_map(|(seat, device)| (device.keyboard_block() == Some(block)).then_some(seat.slot))
}

/// Índice de gamepad de una ranura, si su dispositivo es un pad.
fn slot_pad(controls: &rb_ui::MultiplayerSetup, slot: usize) -> Option<usize> {
    controls
        .device_for_slot(slot)
        .and_then(|device| device.gamepad_index())
}

/// Contexto de control de la ranura `slot`: posesión del equipo humano, si el
/// jugador controlado es arquero y si ese arquero tiene el balón.
///
/// El perfil PES usa el contexto para resolver `LB` y el stick derecho
/// (modificadores atacando, cambio de jugador defendiendo) y para cambiar los
/// botones del arquero.
fn key_context(engine: &MatchEngine, slot: usize) -> KeyContext {
    let team = engine.human_team_slot(slot);
    let controlled = engine.controlled_index_slot(slot);
    let keeper = match (team, controlled) {
        (Some(team), Some(index)) => engine.teams[team].players[index].is_goalkeeper(),
        _ => false,
    };
    let human_has_ball = match (team, engine.ball.owner) {
        (Some(team), Some(owner)) => owner.team == team,
        _ => false,
    };
    // En una pelota parada manda el ejecutor: los botones de arquero no aplican.
    if engine.set_piece_state().is_some() {
        return KeyContext::from_possession(human_has_ball);
    }
    let keeper_has_ball = match (team, controlled, engine.ball.owner) {
        (Some(team), Some(index), Some(owner)) => owner.team == team && owner.player == index,
        _ => false,
    };
    KeyContext::from_match(human_has_ball, keeper, keeper_has_ball)
}

/// Traduce un [`ActionSet`] al [`PlayerInput`] que consume el motor.
///
/// El remate no se manda acá: se carga mientras se mantiene la tecla y se
/// dispara al soltarla (ver el bucle del partido). La dirección del stick
/// derecho se usa como `skill_dir`; si pide un cambio de jugador dirigido, se
/// encola para aplicarlo después del movimiento del frame.
fn action_input(actions: ActionSet, move_dir: Vec2, switch_dir: &mut MoveAxes) -> PlayerInput {
    let dir = Vec2::new(actions.dir.x as f32, actions.dir.y as f32);
    let mut switch = actions.switch;
    if switch && !actions.dir.is_zero() {
        *switch_dir = actions.dir;
        switch = false;
    }
    PlayerInput {
        move_dir,
        pass: actions.pass,
        through: actions.through,
        tackle: actions.tackle,
        switch,
        skill: actions.skill,
        one_two: actions.one_two,
        fake: actions.fake,
        super_cancel: actions.super_cancel,
        second_press: actions.second_press,
        manual_aim: actions.manual_aim,
        closed_control: actions.closed_control,
        stop: actions.stop,
        pass_kind: actions.pass_kind,
        keeper_action: actions.keeper,
        skill_dir: dir,
        ..Default::default()
    }
}

/// Jugador controlado de `slot` y su equipo, si hay alguno.
fn controlled_player(engine: &MatchEngine, slot: usize) -> Option<(usize, usize)> {
    Some((
        engine.human_team_slot(slot)?,
        engine.controlled_index_slot(slot)?,
    ))
}

/// ¿El jugador controlado está en medio de una animación?
///
/// Mientras dure, una acción nueva se guarda en el buffer en vez de perderse.
fn animating(player: &MatchPlayer) -> bool {
    player.action_cooldown > 0.0
        || player.kick_timer > 0.0
        || player.dive_timer > 0.0
        || player.slide_timer > 0.0
}

/// Intención bufferizable que pide una entrada.
///
/// Sólo se guarda si la acción está bloqueada ahora mismo: sin animación ni
/// cooldown la entrada se aplica en el acto como siempre. El pase, el hueco y
/// el remate se guardan cuando el equipo tiene la pelota; el quite, cuando no
/// la tiene y está en barrida o cooldown.
fn bufferable_intent(engine: &MatchEngine, slot: usize, input: &PlayerInput) -> Option<IntentKind> {
    let (team, index) = controlled_player(engine, slot)?;
    let player = &engine.teams[team].players[index];
    if !player.on_pitch || player.sent_off {
        return None;
    }
    let owner = engine.ball.owner;
    let has_ball = owner
        .map(|owner| owner.team == team && owner.player == index)
        .unwrap_or(false);
    let team_has_ball = owner.map(|owner| owner.team == team).unwrap_or(false);
    let busy = animating(player);
    if input.shoot && (has_ball || team_has_ball) && busy {
        return Some(IntentKind::Shoot);
    }
    if input.through && (has_ball || team_has_ball) && busy {
        return Some(IntentKind::Through);
    }
    if input.pass && (has_ball || team_has_ball) && busy {
        return Some(IntentKind::Pass);
    }
    if input.tackle && !has_ball && (busy || player.tackle_cooldown > 0.0) {
        return Some(IntentKind::Tackle);
    }
    None
}

/// La acción bufferizada, recortada a los campos que le corresponden.
fn intent_payload(kind: IntentKind, input: &PlayerInput) -> PlayerInput {
    let mut payload = PlayerInput {
        move_dir: input.move_dir,
        manual_aim: input.manual_aim,
        ..Default::default()
    };
    match kind {
        IntentKind::Pass => {
            payload.pass = true;
            payload.pass_kind = input.pass_kind;
        }
        IntentKind::Through => payload.through = true,
        IntentKind::Shoot => {
            payload.shoot = true;
            payload.shot_power = input.shot_power;
            payload.shot_kind = input.shot_kind;
        }
        IntentKind::Tackle => payload.tackle = true,
    }
    payload
}

/// Quita de la entrada inmediata las acciones que quedaron en el buffer.
fn strip_buffered_actions(input: &mut PlayerInput) {
    input.pass = false;
    input.through = false;
    input.shoot = false;
    input.tackle = false;
    input.pass_kind = rb_sim::PassKind::Auto;
}

/// Manda la entrada al motor guardando en el buffer lo que todavía no puede
/// ejecutarse.
fn route_input(
    engine: &mut MatchEngine,
    buffer: &mut InputBuffer,
    slot: usize,
    mut input: PlayerInput,
    now: f32,
) {
    if let Some(kind) = bufferable_intent(engine, slot, &input) {
        let payload = intent_payload(kind, &input);
        buffer.request(slot, kind, payload, now);
        strip_buffered_actions(&mut input);
    }
    engine.apply_input_slot(slot, input);
}

/// ¿La intención ya se puede ejecutar?
fn intent_available(engine: &MatchEngine, slot: usize, kind: IntentKind) -> bool {
    let Some((team, index)) = controlled_player(engine, slot) else {
        return false;
    };
    let player = &engine.teams[team].players[index];
    if !player.on_pitch || player.sent_off {
        return false;
    }
    let animating = player.action_cooldown > 0.0
        || player.kick_timer > 0.0
        || player.dive_timer > 0.0
        || player.slide_timer > 0.0;
    let owner = engine.ball.owner;
    let has_ball = owner
        .map(|owner| owner.team == team && owner.player == index)
        .unwrap_or(false);
    match kind {
        IntentKind::Pass | IntentKind::Through | IntentKind::Shoot => !animating && has_ball,
        IntentKind::Tackle => !animating && player.tackle_cooldown <= 0.0 && !has_ball,
    }
}

/// Consume las intenciones pendientes que ya se pueden ejecutar.
fn drain_input_buffer(engine: &mut MatchEngine, buffer: &mut InputBuffer, now: f32) {
    for slot in 0..rb_sim::MAX_HUMAN_SLOTS {
        let ready = buffer.poll(slot, now, INPUT_BUFFER_WINDOW, |kind| {
            intent_available(engine, slot, kind)
        });
        if let Some(input) = ready {
            engine.apply_input_slot(slot, input);
        }
    }
}

/// Dispara la vibración de un evento en todos los mandos.
fn start_rumble(states: &mut [rb_render::RumbleState], event: rb_render::RumbleEvent) {
    for state in states.iter_mut() {
        state.start(event);
    }
}

/// Avanza las vibraciones en curso y aplica los motores a cada mando.
fn tick_rumble(states: &mut [rb_render::RumbleState], active: &mut [bool], dt: Duration) {
    for (index, state) in states.iter_mut().enumerate() {
        match state.tick(dt) {
            Some((left, right)) => {
                rb_render::set_gamepad_vibration(index, left, right);
                active[index] = true;
            }
            None if active[index] => {
                rb_render::set_gamepad_vibration(index, 0, 0);
                active[index] = false;
            }
            None => {}
        }
    }
}

/// Estado local de las decisiones de pelota parada por ranura: apuntado,
/// palo del arquero, carga de potencia y potencia fijada con el mouse.
#[derive(Debug, Clone)]
struct SetPieceControls {
    active: bool,
    aim: [Vec2; 2],
    /// Offset lateral del penal (-1..1), separado para no perderlo al
    /// normalizar la dirección.
    lateral: [f32; 2],
    dive: [Vec2; 2],
    hold: [f32; 2],
    manual_power: [Option<f32>; 2],
    prev_pass: [bool; 2],
    /// Destino elegido (compañero, zona del arco o palo del arquero).
    target: [Option<usize>; 2],
    /// Flanco anterior del ciclo de destinos (Q/E o D-pad).
    prev_cycle: [(bool, bool); 2],
    /// Flanco anterior del cambio de ejecutor (R/F o LB/RB).
    prev_taker: [(bool, bool); 2],
    /// Flanco anterior de los botones disparadores de jugadas (F1..F4).
    prev_play: [bool; 4],
}

impl Default for SetPieceControls {
    fn default() -> Self {
        SetPieceControls {
            active: false,
            aim: [Vec2::X; 2],
            lateral: [0.0; 2],
            dive: [Vec2::ZERO; 2],
            hold: [0.0; 2],
            manual_power: [None; 2],
            prev_pass: [false; 2],
            target: [None; 2],
            prev_cycle: [(false, false); 2],
            prev_taker: [(false, false); 2],
            prev_play: [false; 4],
        }
    }
}

impl SetPieceControls {
    /// Sincroniza al entrar a una jugada nueva (toma el apuntado del motor) y
    /// limpia la carga al salir.
    fn sync(&mut self, engine: &MatchEngine) {
        let active = engine.set_piece_state().is_some();
        if active && !self.active {
            let aim = engine
                .set_piece_state()
                .map(|(_, aim, _)| aim)
                .unwrap_or(Vec2::X);
            let dive = engine.set_piece_keeper_dive().unwrap_or(Vec2::ZERO);
            for slot in 0..2 {
                self.aim[slot] = aim;
                self.lateral[slot] = aim.y;
                self.dive[slot] = dive;
                self.hold[slot] = 0.0;
                self.manual_power[slot] = None;
                self.prev_pass[slot] = false;
                self.target[slot] = None;
                self.prev_cycle[slot] = (false, false);
                self.prev_taker[slot] = (false, false);
            }
            self.prev_play = [false; 4];
        }
        if !active {
            for slot in 0..2 {
                self.hold[slot] = 0.0;
                self.manual_power[slot] = None;
                self.prev_pass[slot] = false;
                self.target[slot] = None;
                self.prev_cycle[slot] = (false, false);
                self.prev_taker[slot] = (false, false);
            }
            self.prev_play = [false; 4];
        }
        self.active = active;
    }

    /// Potencia a mostrar en el HUD: la fijada con el mouse, la que se está
    /// cargando, o 0 (el HUD usa la última confirmada por el motor).
    fn charge(&self, slot: usize) -> f32 {
        if let Some(power) = self.manual_power[slot] {
            return power;
        }
        if self.hold[slot] > 0.0 {
            return rb_ui::power_from_hold(self.hold[slot]);
        }
        0.0
    }

    /// Pasa al destino anterior/siguiente de la lista visible.
    fn cycle_target(&mut self, slot: usize, delta: isize, count: usize) {
        if count == 0 {
            self.target[slot] = None;
            return;
        }
        let current = self.target[slot].unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(count as isize);
        self.target[slot] = Some(next as usize);
    }

    /// Aplica el destino elegido al apuntado (o al palo, en el penal).
    fn apply_target(&mut self, slot: usize, index: usize, view: &SetPieceView) {
        let Some(target) = view.targets.get(index) else {
            return;
        };
        if let Some(lateral) = target.lateral {
            if view.role == SetPieceRoleView::Keeper {
                self.dive[slot].y = lateral;
            } else if view.kind == RestartKind::Penalty {
                self.lateral[slot] = lateral;
                self.aim[slot] = rb_ui::penalty_aim(view.attacking_dir, lateral);
            } else {
                self.aim[slot] = Vec2::new(view.attacking_dir, lateral)
                    .normalized_or(Vec2::new(view.attacking_dir, 0.0));
            }
        } else {
            self.aim[slot] = (target.world - view.ball).normalized_or(self.aim[slot]);
        }
    }
}

/// Resuelve las decisiones de una pelota parada humana con teclado, mouse y
/// gamepad. Se llama una vez por fotograma mientras dura la jugada.
#[allow(clippy::too_many_arguments)]
fn handle_set_piece_inputs(
    engine: &mut MatchEngine,
    profile: ControlProfile,
    pressed: &HashSet<Key>,
    pads: &[Option<rb_render::GamepadState>; 2],
    pad_states: &mut [PadState; 2],
    controls: &mut SetPieceControls,
    dt: f32,
    mouse: (i32, i32),
    mouse_click: Option<MouseButton>,
    mouse_held: bool,
    viewport: (i32, i32),
    controls_setup: &rb_ui::MultiplayerSetup,
    assist: AssistSettings,
) {
    controls.sync(engine);
    let Some(kind) = engine.set_piece_kind() else {
        return;
    };
    let taking_team = engine.ball.owner.map(|owner| owner.team);
    let attacking_dir = taking_team
        .map(|team| engine.attacking_dir(team))
        .unwrap_or(1.0);

    for (seat, device) in controls_setup.active_slots() {
        let slot = seat.slot;
        let Some(team) = engine.human_team_slot(slot) else {
            continue;
        };
        // En un penal el humano puede ser el pateador o el arquero rival.
        let keeper_role = kind == RestartKind::Penalty && taking_team != Some(team);
        let pad_index = device.gamepad_index();
        let pad = pad_index
            .and_then(|index| pads[index].as_ref())
            .map(PadState::from_gamepad)
            .unwrap_or(PadState::NEUTRAL);
        // Fuera del penal sólo participa el equipo que ejecuta.
        let involved = taking_team == Some(team) || kind == RestartKind::Penalty;
        if !involved {
            if let Some(index) = pad_index {
                pad_states[index] = pad;
            }
            continue;
        }
        let Some(view) = SetPieceView::from_engine(
            engine,
            Some(team),
            controls.charge(slot),
            SetPieceDevices::from_setup(controls_setup),
        ) else {
            continue;
        };
        let actions: Vec<SetPieceAction> =
            view.options.iter().map(|option| option.action).collect();
        let layout = setpiece_ui::layout_with_takers(
            viewport.0,
            viewport.1,
            keeper_role,
            &actions,
            view.targets.len(),
            view.takers.len(),
            view.devices.lines(profile, view.role).len(),
        );

        // Ejes: teclado del bloque asignado + stick izquierdo del pad.
        let axes = match device.keyboard_block() {
            Some(block) => profile.key_move_block(pressed, block, controls_setup.two_keyboards()),
            None => MoveAxes::default(),
        };
        let mut direction = Vec2::new(axes.x as f32, axes.y as f32);
        // Stick del mando con la calibración configurada (zona muerta y
        // sensibilidad); las teclas ya son digitales.
        direction += assist.apply_stick(pad.left_stick.0, pad.left_stick.1);
        let direction = direction.clamp_length(1.0);

        let mut shoot_now = false;
        let mut pass_now = false;
        // Ejecutor elegido con el mouse: se aplica después de mandar la entrada.
        let mut select_taker: Option<usize> = None;
        // Mouse: sólo el panel dibujado (jugador 1) es clickeable.
        if slot == 0 {
            if mouse_held {
                if let Some(SetPieceHit::Power(fraction)) = layout.hit(mouse.0, mouse.1) {
                    controls.manual_power[slot] = Some(fraction);
                }
            }
            if mouse_click == Some(MouseButton::Left) {
                match layout.hit(mouse.0, mouse.1) {
                    Some(SetPieceHit::Zone(zone)) => {
                        let screen = rb_ui::setpiece::lateral_for_zone(zone);
                        let world = rb_ui::setpiece::world_lateral(screen, attacking_dir);
                        if keeper_role {
                            controls.dive[slot].y = world;
                        } else if kind == RestartKind::Penalty {
                            controls.lateral[slot] = world;
                        } else {
                            controls.aim[slot] = Vec2::new(attacking_dir, world)
                                .normalized_or(Vec2::new(attacking_dir, 0.0));
                        }
                        controls.target[slot] = None;
                    }
                    Some(SetPieceHit::Power(fraction)) => {
                        controls.manual_power[slot] = Some(fraction);
                    }
                    Some(SetPieceHit::Action(action)) => {
                        // Un botón deshabilitado se ve, pero no responde.
                        if view.action_enabled(action) {
                            match action {
                                SetPieceAction::Shoot => shoot_now = true,
                                SetPieceAction::Pass => pass_now = true,
                            }
                        }
                    }
                    Some(SetPieceHit::Target(index)) => controls.target[slot] = Some(index),
                    Some(SetPieceHit::Taker(index)) => {
                        if view.taker_can_change {
                            select_taker = view.takers.get(index).map(|taker| taker.index);
                        }
                    }
                    None => {}
                }
            }
        }

        // Destinos: Q/E o D-pad ciclan; mover el stick vuelve al apuntado libre.
        let (cycle_left_key, cycle_right_key) = match device.keyboard_block() {
            // El segundo teclado usa su bloque numérico.
            Some(rb_ui::KeyboardBlock::Numpad) => (Key::Num4, Key::Num6),
            _ => (Key::Q, Key::E),
        };
        let cycle_left = pressed.contains(&cycle_left_key) || pad.buttons.dpad_left;
        let cycle_right = pressed.contains(&cycle_right_key) || pad.buttons.dpad_right;
        if cycle_left && !controls.prev_cycle[slot].0 {
            controls.cycle_target(slot, -1, view.targets.len());
        }
        if cycle_right && !controls.prev_cycle[slot].1 {
            controls.cycle_target(slot, 1, view.targets.len());
        }
        controls.prev_cycle[slot] = (cycle_left, cycle_right);
        // Cambio de ejecutor: R/F en teclado, LB/RB en gamepad (por flanco).
        let taker_next = pressed.contains(&Key::R) || pad.buttons.right_shoulder;
        let taker_prev = pressed.contains(&Key::F) || pad.buttons.left_shoulder;
        let mut taker_step = (false, false);
        if !keeper_role && view.taker_can_change {
            taker_step = (
                taker_next && !controls.prev_taker[slot].0,
                taker_prev && !controls.prev_taker[slot].1,
            );
        }
        controls.prev_taker[slot] = (taker_next, taker_prev);
        if direction.length_sq() > 0.01 {
            controls.target[slot] = None;
        }
        if let Some(index) = controls.target[slot] {
            controls.apply_target(slot, index, &view);
        }

        let mut input = PlayerInput::default();
        if keeper_role {
            controls.dive[slot].y =
                rb_ui::step_lateral(controls.dive[slot].y, direction.y, dt, rb_ui::DIVE_SPEED);
            input.move_dir = Vec2::new(0.0, rb_ui::keeper_axis(controls.dive[slot].y));
        } else {
            // Apuntado: direcciones libres para tiros libres/córners/laterales,
            // offset lateral para el penal.
            if kind == RestartKind::Penalty {
                controls.lateral[slot] = rb_ui::step_lateral(
                    controls.lateral[slot],
                    direction.y,
                    dt,
                    rb_ui::LATERAL_SPEED,
                );
                controls.aim[slot] = rb_ui::penalty_aim(attacking_dir, controls.lateral[slot]);
            } else {
                controls.aim[slot] = rb_ui::step_direction(controls.aim[slot], direction, dt);
            }
            input.move_dir = controls.aim[slot];

            // Remate con carga: se mantiene el botón y se suelta para patear.
            let (shoot_held, pass_down) = match device {
                rb_ui::SlotDevice::Keyboard(block) => {
                    let shoot = match block {
                        rb_ui::KeyboardBlock::Main => profile.key_shoot_held(pressed),
                        rb_ui::KeyboardBlock::Numpad => pressed.contains(&NUMPAD_SHOOT),
                    };
                    let pass = match block {
                        rb_ui::KeyboardBlock::Main => pressed.contains(&profile.key_pass()),
                        rb_ui::KeyboardBlock::Numpad => pressed.contains(&NUMPAD_PASS),
                    };
                    (shoot, pass)
                }
                rb_ui::SlotDevice::Gamepad(_) => (
                    profile.pad_shoot_held(pad),
                    pad.buttons.a || (profile == ControlProfile::Pes && pad.buttons.b),
                ),
            };

            if shoot_now {
                input.shoot = true;
                input.shot_power = controls.manual_power[slot].unwrap_or(0.6);
                controls.hold[slot] = 0.0;
                controls.manual_power[slot] = None;
            } else if shoot_held {
                controls.hold[slot] = (controls.hold[slot] + dt).min(rb_ui::POWER_FULL_SECONDS);
            } else if controls.hold[slot] > 0.0 {
                input.shoot = true;
                input.shot_power = controls.manual_power[slot]
                    .unwrap_or_else(|| rb_ui::power_from_hold(controls.hold[slot]));
                controls.hold[slot] = 0.0;
                controls.manual_power[slot] = None;
            }
            if pass_now || (pass_down && !controls.prev_pass[slot]) {
                input.pass = true;
            }
            controls.prev_pass[slot] = pass_down;
            input.taker_next = taker_step.0;
            input.taker_prev = taker_step.1;
        }
        engine.apply_input_slot(slot, input);
        if let Some(index) = select_taker {
            engine.select_set_piece_taker(index);
        }
        // Botones disparadores de jugadas preparadas (F1..F4): eligen la jugada
        // asignada al contexto y la rearman, sin tocar remate ni pase.
        if !keeper_role && slot == 0 {
            let keys = [Key::F1, Key::F2, Key::F3, Key::F4];
            for (index, key) in keys.iter().enumerate() {
                let down = pressed.contains(key);
                if down && !controls.prev_play[index] {
                    if let Some(team) = engine.human_team_slot(slot) {
                        rb_ui::trigger_play(engine, team, index as u8 + 1);
                    }
                }
                controls.prev_play[index] = down;
            }
        }
        if let Some(index) = pad_index {
            pad_states[index] = pad;
        }
    }
}

/// Engancha el entrenador dinámico a los equipos de la IA y devuelve un
/// observador de sus decisiones por ranura. Deshabilitado no toca el motor.
fn attach_match_coaches(
    engine: &mut MatchEngine,
    world: &World,
    human_teams: &[TeamId],
    enabled: bool,
) -> Vec<(usize, CoachWatcher)> {
    if !enabled {
        return Vec::new();
    }
    rb_ui::attach_coach_to_opponents(engine, world, human_teams)
        .into_iter()
        .filter_map(|setup| {
            let watcher = engine.ai_coach(setup.slot).map(CoachWatcher::tracking)?;
            Some((setup.slot, watcher))
        })
        .collect()
}

fn play_match(
    window: &mut Window,
    fb: &mut Framebuffer,
    world: &World,
    lineups: &rb_ui::LineupBook,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    format: rb_sim::MatchFormat,
    seed: u64,
    seats: &[rb_ui::Seat],
    controls: &rb_ui::MultiplayerSetup,
    player_lock: bool,
    coach: bool,
    narrative: &MatchNarrative,
    audio: &mut AudioEngine,
) -> io::Result<MatchScore> {
    let config = MatchConfig {
        home,
        away,
        rules: rules.clone(),
        physics: world.physics,
        seed,
    };
    let mut engine = MatchEngine::new_with_format(world, config, format);
    // La alineación elegida en los menús reemplaza la automática del motor.
    // En fútbol reducido el once lo arma el motor para la formación reducida:
    // la alineación de once puestos no aplica.
    if !format.is_small_sided() {
        for slot in 0..2 {
            let team_id = engine.teams[slot].team_id;
            if let Some(lineup) = lineups.get(team_id) {
                apply_lineup(&mut engine, slot, world, lineup);
            }
        }
    }
    place_kickoff_kicker(&mut engine, 0);
    // Hasta 4 ranuras humanas; varias pueden compartir equipo (co-op / 2v2).
    for seat in seats {
        engine.set_human_slot(seat.slot, seat.team, None);
    }
    if player_lock {
        for seat in seats {
            engine.lock_human_player(seat.slot);
        }
    }
    // Estrategia por equipo: se carga del disco al crear el partido. El equipo
    // humano usa su plan guardado (o sus tácticas) y la IA rival recibe un plan
    // propio, así la previa y el partido arrancan con la misma idea de juego.
    let plan_book = GamePlanBook::load(&rb_ui::saves_dir());
    let human_teams: Vec<TeamId> = engine
        .human_slots()
        .iter()
        .map(|slot| engine.teams[slot.team].team_id)
        .collect();
    let _ = rb_ui::apply_match_plans(&mut engine, world, &plan_book, &human_teams);
    // Jugadas preparadas: la biblioteca y las asignaciones guardadas del equipo
    // humano se cargan en el motor para que los disparadores del HUD tengan algo.
    let playbook_book = PlaybookBook::load(&rb_ui::saves_dir());
    for slot in engine.human_slots() {
        let team = slot.team;
        let team_id = engine.teams[team].team_id;
        if let Some(saved) = playbook_book.get(team_id) {
            *engine.play_library_mut(team) = saved.library.clone();
            *engine.play_assignments_mut(team) = saved.assignments.clone();
        }
    }
    // Entrenador dinámico del rival: parte del plan recién aplicado y lo
    // reajusta durante el partido. Sus decisiones se avisan en el HUD.
    let mut coach_watchers = attach_match_coaches(&mut engine, world, &human_teams, coach);
    // El reloj comprimido del partido usa el valor por defecto del motor (los
    // segundos reales de las pelotas paradas no lo consumen).
    engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
    engine.set_difficulty(world.settings.difficulty);
    let match_weather = weather_for_seed(seed);
    engine.set_weather(match_weather);
    audio.set_weather_ambience(ambience_for_weather(match_weather));

    let home_name = team_name(world, home);
    let away_name = team_name(world, away);
    let home_stadium = world
        .team(home)
        .map(|team| team.stadium.clone())
        .unwrap_or_default();
    // Camisetas sin choque: rb-ui resuelve los cuatro colores del partido
    // (campo y arquero de cada equipo) en vez de usar los crudos del equipo.
    let kit_colors = MatchKitColors::for_match(world, home, away);
    let home_color = kit_colors.home;
    let away_color = kit_colors.away;
    let home_gk = kit_colors.home_goalkeeper;
    let away_gk = kit_colors.away_goalkeeper;
    // El árbitro se elige contra los cuatro kits que se dibujan: rb-ui ya
    // resolvió los choques, así que el motor recibe esos colores exactos.
    sync_referee_kits(&mut engine, &kit_colors);
    // Árbitro manual: la pantalla de equipaciones puede fijar su color; si no,
    // manda el quinto color que resolvió el motor contra los cuatro kits.
    let kit_preferences = crate::kit_setup::active_preferences();
    set_referee_override(match kit_preferences.referee_mode {
        crate::kit_setup::RefereeMode::Manual => {
            Some(crate::kit_setup::render_rgb(kit_preferences.referee_color))
        }
        crate::kit_setup::RefereeMode::Auto => None,
    });

    let theme = menu_theme();
    let mut pressed: HashSet<Key> = HashSet::new();
    let mut pause: Option<PauseMenu> = None;
    let mut camera_mode = if player_lock {
        CameraMode::FollowPlayer
    } else {
        CameraMode::Broadcast
    };
    // Foco suavizado de la cámara; arranca en el balón.
    let mut camera_rig = CameraRig::new(engine.ball.pos);
    // Plano activo con transición: al cambiar de cámara el plano se funde en
    // vez de cortar.
    let mut camera_shot = CameraShot::new(camera_mode);
    // Poses suavizadas de los jugadores: se conservan entre fotogramas.
    let mut pose_animator = PoseAnimator::new();
    let mut last = Instant::now();
    // Reparto de cuadros por deadline: duerme sólo lo que resta hasta el
    // próximo cuadro (y nada si el cuadro ya se pasó), en vez de 16 ms fijos.
    let pacer_start = Instant::now();
    let mut pacer = crate::frame_pacer::FramePacer::at_fps(crate::frame_pacer::MATCH_FPS);
    pacer.begin(pacer_start.elapsed());
    // Buffer de intención: pase/tiro/quite pedidos al final de una animación o
    // en cooldown se consumen cuando la acción vuelve a estar disponible.
    let mut input_buffer = InputBuffer::new();
    // Vibración del gamepad por evento: patrón en curso por mando.
    let mut pad_rumble = [rb_render::RumbleState::default(); 2];
    let mut pad_rumble_on = [false; 2];
    // Barrida en curso por ranura, para vibrar sólo al empezarla.
    let mut last_slide = [false; rb_sim::MAX_HUMAN_SLOTS];
    // Carga del remate por ranura humana con teclado.
    let mut shoot_hold = [0.0f32; rb_sim::MAX_HUMAN_SLOTS];
    // Un amague o una acción de arquero cancelan la carga del remate en curso.
    let mut shoot_cancelled = [false; rb_sim::MAX_HUMAN_SLOTS];
    // Doble toque del pase: centro raso. Uno por ranura de teclado y por pad.
    let mut keyboard_taps = [TapTracker::default(); rb_sim::MAX_HUMAN_SLOTS];
    let mut pad_taps = [TapTracker::default(); 2];
    // Cambio dirigido pedido con el stick derecho: se aplica al final del frame.
    let mut queued_switch_dir = [MoveAxes::default(); rb_sim::MAX_HUMAN_SLOTS];
    let mut pad_shoot_cancelled = [false; 2];
    let mut shootout_aim = Vec2::ZERO;
    let mut shootout_dive = Vec2::ZERO;
    let mut pad_states = [PadState::NEUTRAL; 2];
    // Perfil de control activo del partido (se rota con `P` o `Back`).
    let mut profile = ControlProfile::default();
    let mut pad_shoot_hold = [0.0f32; 2];
    let two_keyboards = controls.two_keyboards();
    let mut event_index = 0usize;
    let mut feed: Vec<(String, f32)> = Vec::new();
    let mut banner: Option<Banner> = None;
    let smoke_frames: Option<u32> = std::env::var("RUSTBALL_FRAMES")
        .ok()
        .and_then(|value| value.parse().ok());
    let mut frames = 0u32;
    let mut history: VecDeque<ReplayFrame> = VecDeque::new();
    // Polvo de césped de las barridas: (origen, dirección, edad).
    let mut dust: Vec<(Vec2, Vec2, f32)> = Vec::new();
    // Tarjeta mostrada por el árbitro: (0 amarilla / 1 roja, tiempo visible).
    let mut card_overlay: Option<(u8, f32)> = None;
    let mut replay: Option<ReplayState> = None;
    let mut celebration: Option<Celebration> = None;
    let mut pending_replay: Option<Vec<ReplayFrame>> = None;
    // Tarjeta que espera su repetición: se arranca al terminar el lote de eventos.
    let mut pending_card_replay: Option<CardReplayPlan> = None;
    // Momentos destacados recientes (gol, atajada, falta...) para la barra HUD.
    let mut moments: Vec<rb_render::Moment> = Vec::new();
    // Fundido entre juego, festejo y repetición.
    let mut transition = rb_render::SceneTransition::new();
    let mut intro_active = smoke_frames.is_none();
    let mut intro_timer = MATCH_INTRO_SECONDS;
    // La música de menú se retoma al salir del partido; la tribuna y los
    // cantos del partido arrancan acá y se apagan al final.
    let menu_music_was_playing = audio.is_menu_music_playing();
    audio.stop_menu_music();
    audio.set_commentary_teams(home_name.clone(), away_name.clone());
    let saved_display = DisplayConfig::load(&rb_ui::saves_dir());
    let mut commentary = saved_display
        .map(|display| display.commentary)
        .unwrap_or_default();
    // Asistencia del jugador (niveles y sticks) guardada con la config de
    // pantalla: el motor la consulta en cada acción y acá se aplica al input.
    let assist_settings = saved_display
        .map(|display| display.assist)
        .unwrap_or_default();
    engine.set_assist(assist_settings.to_config());
    let mut narrative_session = NarrativeSession::new(commentary);
    narrative_session.apply_audio(audio);
    audio.set_stand_voice(match engine.human_team() {
        Some(1) => StandVoice::Away,
        _ => StandVoice::Home,
    });
    audio.set_auto_chant(true);
    audio.set_crowd_mood(CrowdMood::Calm);
    audio.start_crowd();
    let mut restart_cards = RestartCards::default();
    // Último reinicio de escena visto: sólo se reacciona al cambio (tiro libre,
    // córner, penal...), no en cada cuadro de la pausa.
    let mut last_restart: Option<RestartKind> = None;
    let mut mood_timer = 0.0f32;
    let mut visual_time = 0.0f32;
    // Decisiones de pelota parada (apuntado, palo, potencia) y cartel del penal.
    let mut set_piece_controls = SetPieceControls::default();
    let mut penalty_result: Option<(rb_ui::PenaltyResultKind, f32)> = None;
    let mut last_penalty_save = false;
    // Pestaña activa del resumen final (cambia con Q/E o ←/→).
    let mut summary_tab = 0usize;
    let mut mouse = (0i32, 0i32);
    let mut mouse_click: Option<MouseButton> = None;
    let mut mouse_left_down = false;

    let final_score = 'match_loop: loop {
        frames += 1;
        if smoke_frames.map(|max| frames > max).unwrap_or(false) {
            break 'match_loop engine.result().unwrap_or_default();
        }
        for event in window.poll_events() {
            match event {
                InputEvent::Close => break 'match_loop engine.result().unwrap_or_default(),
                InputEvent::Resize { .. } => {}
                InputEvent::KeyDown(key) => {
                    // Las repeticiones de tecla de Windows no cuentan como toque nuevo.
                    let fresh = !pressed.contains(&key);
                    pressed.insert(key);
                    if intro_active {
                        match key {
                            Key::Enter | Key::Space | Key::Escape => {
                                intro_active = false;
                                // Vuelta al juego: velo parcial, sin pantalla negra.
                                transition.trigger_soft(0.45);
                            }
                            Key::Q => break 'match_loop engine.result().unwrap_or_default(),
                            _ => {}
                        }
                        continue;
                    }
                    if replay.is_some() {
                        if key == Key::Enter || key == Key::Escape {
                            replay = None;
                            transition.trigger_soft(0.4);
                        }
                        continue;
                    }
                    // La estrategia completa maneja sus propias teclas.
                    if pause
                        .as_ref()
                        .map(|menu| menu.view == PauseView::Playbook)
                        .unwrap_or(false)
                    {
                        let action = pause
                            .as_ref()
                            .and_then(|menu| menu.playbook.as_ref())
                            .and_then(|editor| playbook_input_for_key(key, editor));
                        if let Some(input) = action {
                            if let Some(menu) = pause.as_mut() {
                                menu.playbook_input(&mut engine, input);
                            }
                            continue;
                        }
                    }
                    if pause
                        .as_ref()
                        .map(|menu| menu.view == PauseView::GamePlan)
                        .unwrap_or(false)
                    {
                        if key == Key::J {
                            if let Some(menu) = pause.as_mut() {
                                menu.open_playbook(&engine);
                            }
                            continue;
                        }
                        let plan_input = match key {
                            Key::Up | Key::W => Some(PlanInput::Up),
                            Key::Down | Key::S => Some(PlanInput::Down),
                            Key::Left | Key::A => Some(PlanInput::Left),
                            Key::Right | Key::D => Some(PlanInput::Right),
                            Key::Enter | Key::Space => Some(PlanInput::Confirm),
                            Key::Escape | Key::Backspace | Key::B => Some(PlanInput::Back),
                            Key::Tab => Some(PlanInput::Tab),
                            Key::Q => break 'match_loop engine.result().unwrap_or_default(),
                            _ => None,
                        };
                        if let Some(input) = plan_input {
                            if let Some(menu) = pause.as_mut() {
                                menu.plan_input(&mut engine, input);
                            }
                            continue;
                        }
                        if let Some(index) = preset_from_key(key) {
                            if let Some(menu) = pause.as_mut() {
                                menu.plan_apply_preset(&mut engine, index);
                            }
                        } else {
                            match key {
                                Key::G | Key::F5 => {
                                    if let Some(menu) = pause.as_mut() {
                                        menu.plan_save();
                                    }
                                }
                                Key::L | Key::F9 => {
                                    if let Some(menu) = pause.as_mut() {
                                        menu.plan_load(&mut engine);
                                    }
                                }
                                Key::M => audio.set_muted(!audio.is_muted()),
                                Key::P => profile = profile.next(),
                                _ => {}
                            }
                        }
                        continue;
                    }
                    let pause_action = pause.as_mut().map(|menu| match key {
                        Key::Up | Key::W => {
                            menu.up(&engine);
                            PauseAction::Redraw
                        }
                        Key::Down | Key::S => {
                            menu.down(&engine);
                            PauseAction::Redraw
                        }
                        Key::Left | Key::A => {
                            menu.adjust(&mut engine, -5);
                            PauseAction::Redraw
                        }
                        Key::Right | Key::D => {
                            menu.adjust(&mut engine, 5);
                            PauseAction::Redraw
                        }
                        Key::Enter | Key::Space => menu.activate(&mut engine),
                        Key::Escape | Key::Backspace | Key::B => {
                            if menu.back() {
                                PauseAction::Resume
                            } else {
                                PauseAction::Redraw
                            }
                        }
                        Key::Q => PauseAction::Quit,
                        Key::Tab => {
                            menu.cycle_team_slot(&engine);
                            PauseAction::Redraw
                        }
                        Key::M => {
                            audio.set_muted(!audio.is_muted());
                            PauseAction::Redraw
                        }
                        Key::P => {
                            profile = profile.next();
                            PauseAction::Redraw
                        }
                        _ => PauseAction::Redraw,
                    });
                    if let Some(action) = pause_action {
                        match action {
                            PauseAction::Resume => pause = None,
                            PauseAction::Formation => {
                                // Editor de formación modal: edita los tres
                                // contextos y reubica al once en el motor.
                                if let Some(menu) = pause.as_ref() {
                                    let team = engine.human_team_slot(menu.team_slot).unwrap_or(0);
                                    match_formation_editor(
                                        window,
                                        fb,
                                        &mut engine,
                                        team,
                                        &theme,
                                        &mut *audio,
                                    )?;
                                }
                            }
                            PauseAction::Quit => {
                                break 'match_loop engine.result().unwrap_or_default()
                            }
                            PauseAction::Redraw => {}
                        }
                        continue;
                    }
                    // En pelota parada las acciones las resuelve el control
                    // dedicado (carga y suelta, mouse, stick): acá sólo quedan
                    // las teclas globales.
                    if engine.set_piece_state().is_some() {
                        match key {
                            Key::Escape => {
                                pause = Some(PauseMenu::in_match(world, &engine));
                                shoot_hold = [0.0; rb_sim::MAX_HUMAN_SLOTS];
                                input_buffer.clear_all();
                            }
                            Key::M => audio.set_muted(!audio.is_muted()),
                            Key::C => {
                                let next = camera_mode.next();
                                camera_shot = CameraShot::switching(camera_mode, next);
                                camera_mode = next;
                                banner = Some(Banner::new(
                                    format!("Cámara: {}", camera_mode.label()),
                                    1.2,
                                ));
                            }
                            Key::P => {
                                profile = profile.next();
                                banner = Some(Banner::new(
                                    format!("Perfil de control: {}", profile.label()),
                                    1.6,
                                ));
                            }
                            _ => {}
                        }
                        continue;
                    }
                    match key {
                        // Resumen final: las flechas (o Q/E) pasan de pestaña.
                        Key::Left | Key::Right | Key::Q | Key::E if engine.finished() => {
                            let count = SUMMARY_TABS.len();
                            summary_tab = match key {
                                Key::Left | Key::Q => (summary_tab + count - 1) % count,
                                _ => (summary_tab + 1) % count,
                            };
                        }
                        Key::Escape => {
                            if engine.finished() {
                                break 'match_loop engine.result().unwrap_or_default();
                            }
                            pause = Some(PauseMenu::in_match(world, &engine));
                            shoot_hold = [0.0; rb_sim::MAX_HUMAN_SLOTS];
                            input_buffer.clear_all();
                        }
                        Key::Enter => {
                            if engine.finished() {
                                break 'match_loop engine.result().unwrap_or_default();
                            }
                        }
                        Key::M => audio.set_muted(!audio.is_muted()),
                        Key::C => {
                            let next = camera_mode.next();
                            camera_shot = CameraShot::switching(camera_mode, next);
                            camera_mode = next;
                            banner =
                                Some(Banner::new(format!("Cámara: {}", camera_mode.label()), 1.2));
                        }
                        Key::P => {
                            profile = profile.next();
                            banner = Some(Banner::new(
                                format!("Perfil de control: {}", profile.label()),
                                1.6,
                            ));
                        }
                        // Relato en pantalla: prender/apagar, subtítulos,
                        // volumen y voz, sin salir del partido.
                        Key::N => {
                            commentary = commentary.toggled_enabled();
                            narrative_session.set_settings(commentary, audio);
                            persist_commentary(commentary);
                            let status = VoiceStatus::from_audio(audio);
                            banner = Some(Banner::new(
                                format!(
                                    "Relato: {} · voz: {}",
                                    if commentary.enabled {
                                        "activado"
                                    } else {
                                        "desactivado"
                                    },
                                    status.label()
                                ),
                                1.6,
                            ));
                        }
                        Key::V => {
                            commentary = commentary.toggled_subtitles();
                            narrative_session.set_settings(commentary, audio);
                            persist_commentary(commentary);
                            banner = Some(Banner::new(
                                format!(
                                    "Subtítulos: {}",
                                    if commentary.subtitles { "sí" } else { "no" }
                                ),
                                1.6,
                            ));
                        }
                        Key::F6 => {
                            commentary = commentary.stepped_volume(-1);
                            narrative_session.set_settings(commentary, audio);
                            persist_commentary(commentary);
                            banner = Some(Banner::new(
                                format!("Volumen del relato: {}%", commentary.volume_percent()),
                                1.4,
                            ));
                        }
                        Key::F7 => {
                            commentary = commentary.stepped_volume(1);
                            narrative_session.set_settings(commentary, audio);
                            persist_commentary(commentary);
                            banner = Some(Banner::new(
                                format!("Volumen del relato: {}%", commentary.volume_percent()),
                                1.4,
                            ));
                        }
                        Key::F8 => {
                            // La voz se apaga sin apagar el relato escrito.
                            commentary = commentary.toggled_voice();
                            narrative_session.set_settings(commentary, audio);
                            persist_commentary(commentary);
                            let status = VoiceStatus::from_audio(audio);
                            banner = Some(Banner::new(
                                format!(
                                    "Voz del relato: {} · {}",
                                    if commentary.voice { "sí" } else { "no" },
                                    status.label()
                                ),
                                1.6,
                            ));
                        }
                        other => {
                            // Cada tecla de acción pertenece a un bloque de
                            // teclado; el bloque lo controla la ranura que lo
                            // tenga asignado (puede ser P1..P4).
                            let block = action_key_block(other);
                            let Some(slot) = keyboard_slot(controls, block) else {
                                continue;
                            };
                            let context = key_context(&engine, slot);
                            let mut actions = match block {
                                rb_ui::KeyboardBlock::Numpad => {
                                    if other == NUMPAD_SPRINT {
                                        // El sprint se lee por frame; con el
                                        // arquero, Num4 suelta el balón.
                                        if context == KeyContext::Keeper {
                                            ActionSet {
                                                keeper: Some(KeeperAction::Roll),
                                                ..ActionSet::NONE
                                            }
                                        } else {
                                            ActionSet::NONE
                                        }
                                    } else {
                                        match numpad_actions(other, context) {
                                            Some(set) => set,
                                            None => continue,
                                        }
                                    }
                                }
                                rb_ui::KeyboardBlock::Main => {
                                    profile.key_combo_actions(other, &pressed, context)
                                }
                            };
                            // Doble toque del pase de esta ranura: centro raso.
                            let double_tap_key = match block {
                                rb_ui::KeyboardBlock::Main => profile.key_double_tap_key(),
                                rb_ui::KeyboardBlock::Numpad => NUMPAD_PASS,
                            };
                            let keeper_context = context == KeyContext::Keeper;
                            if fresh
                                && other == double_tap_key
                                && !(block == rb_ui::KeyboardBlock::Numpad && keeper_context)
                                && keyboard_taps[slot].tap(visual_time)
                            {
                                if block == rb_ui::KeyboardBlock::Numpad {
                                    actions.set(ControlAction::CrossLow);
                                } else {
                                    actions.pass = true;
                                    actions.pass_kind = profile.double_tap_pass_kind();
                                }
                            }
                            if !actions.is_empty() {
                                if actions.fake
                                    || actions.keeper.is_some()
                                    || actions.pass_kind != rb_sim::PassKind::Auto
                                {
                                    // Amague, saque del arquero o pase con
                                    // variante: no queda un remate cargado.
                                    shoot_hold[slot] = 0.0;
                                    shoot_cancelled[slot] = true;
                                }
                                let axes = profile.key_move_block(&pressed, block, two_keyboards);
                                let move_dir = Vec2::new(axes.x as f32, axes.y as f32);
                                let input =
                                    action_input(actions, move_dir, &mut queued_switch_dir[slot]);
                                route_input(
                                    &mut engine,
                                    &mut input_buffer,
                                    slot,
                                    input,
                                    visual_time,
                                );
                            }
                        }
                    }
                }
                InputEvent::KeyUp(key) => {
                    pressed.remove(&key);
                }
                InputEvent::MouseMove { x, y } => {
                    mouse = (x, y);
                    // En la estrategia el mouse hace hover y arrastra sliders.
                    if let Some(menu) = pause.as_mut() {
                        if menu.view == PauseView::GamePlan {
                            if mouse_left_down {
                                menu.plan_drag(
                                    &mut engine,
                                    fb.width() as i32,
                                    fb.height() as i32,
                                    x,
                                    y,
                                );
                            } else {
                                menu.plan_hover(fb.width() as i32, fb.height() as i32, x, y);
                            }
                        }
                    }
                }
                InputEvent::MouseDown { button, x, y } => {
                    mouse = (x, y);
                    if button == MouseButton::Left {
                        mouse_left_down = true;
                    }
                    mouse_click = Some(button);
                    if button == MouseButton::Left {
                        if let Some(menu) = pause.as_mut() {
                            if menu.view == PauseView::GamePlan {
                                menu.plan_click(
                                    &mut engine,
                                    fb.width() as i32,
                                    fb.height() as i32,
                                    x,
                                    y,
                                );
                            } else if menu.view == PauseView::Playbook {
                                menu.playbook_click(
                                    &mut engine,
                                    fb.width() as i32,
                                    fb.height() as i32,
                                    x,
                                    y,
                                );
                            } else if matches!(
                                menu.view,
                                PauseView::SubsOut | PauseView::SubsIn { .. }
                            ) {
                                menu.subs_click(
                                    &mut engine,
                                    fb.width() as i32,
                                    fb.height() as i32,
                                    x,
                                    y,
                                );
                            }
                        }
                    }
                }
                InputEvent::MouseUp { button, x, y } => {
                    mouse = (x, y);
                    if button == MouseButton::Left {
                        mouse_left_down = false;
                        if let Some(menu) = pause.as_mut() {
                            menu.plan_end_drag();
                        }
                    }
                }
            }
        }
        if !window.is_open() {
            break 'match_loop engine.result().unwrap_or_default();
        }

        // El gamepad también navega el menú de pausa.
        if pause.is_some() {
            let pads = window.poll_gamepads();
            if let Some(pad) = pads[0].as_ref() {
                let previous = pad_states[0];
                let action = {
                    let menu = pause.as_mut().unwrap();
                    pause_pad_action(menu, &mut engine, pad, previous.buttons)
                };
                let now = PadState::from_gamepad(pad);
                // `Back` rota el perfil de control desde la pausa.
                if now.buttons.back && !previous.buttons.back {
                    profile = profile.next();
                }
                pad_states[0] = now;
                match action {
                    PauseAction::Resume => pause = None,
                    PauseAction::Formation => {
                        let team = pause
                            .as_ref()
                            .map(|menu| engine.human_team_slot(menu.team_slot).unwrap_or(0))
                            .unwrap_or(0);
                        match_formation_editor(window, fb, &mut engine, team, &theme, &mut *audio)?;
                    }
                    PauseAction::Quit => break 'match_loop engine.result().unwrap_or_default(),
                    PauseAction::Redraw => {}
                }
            }
        }

        if intro_active {
            let progress = (1.0 - intro_timer / MATCH_INTRO_SECONDS).clamp(0.0, 1.0);
            rb_render::draw_match_intro(
                fb,
                &rb_render::MatchIntro {
                    home_name: home_name.as_str(),
                    away_name: away_name.as_str(),
                    home_color,
                    away_color,
                    home_formation: engine.teams[0].formation.name.as_str(),
                    away_formation: engine.teams[1].formation.name.as_str(),
                    stadium: home_stadium.as_str(),
                    weather: match_weather,
                },
                progress,
            );
            window.present(fb);
            pacer.pace(pacer_start.elapsed());
            intro_timer -= pacer.frame().as_secs_f32();
            if intro_timer <= 0.0 {
                intro_active = false;
                // Vuelta al juego desde la presentación: velo parcial.
                transition.trigger_soft(0.45);
            }
            continue;
        }

        if pause.is_none() && !engine.finished() && celebration.is_some() {
            let now = Instant::now();
            let dt = (now - last).as_secs_f32().min(0.05);
            last = now;
            let mut done = false;
            if let Some(current) = celebration.as_mut() {
                current.timer -= dt;
                done = current.timer <= 0.0;
            }
            if done {
                if let Some(current) = celebration.take() {
                    if let Some(frames) = pending_replay.take() {
                        replay = Some(ReplayState {
                            frames,
                            index: 0,
                            timer: 0.0,
                            scorer: current.scorer,
                            team_name: current.team_name,
                            team_color: current.color,
                            minute: current.minute,
                            scorer_team: current.team_index,
                            scorer_number: current.scorer_number,
                            kind: ReplayKind::Goal,
                            note: String::new(),
                            note_color: Color::rgb(255, 210, 60),
                        });
                    }
                    // La repetición entra con velo parcial: nunca desde negro
                    // pleno (el cuadro de la repetición ya es la imagen).
                    transition = replay_entry_transition(0.6);
                }
            }
        } else if pause.is_none() && !engine.finished() && replay.is_some() {
            let mut state = replay.take().unwrap();
            let now = Instant::now();
            let dt = (now - last).as_secs_f32().min(0.05);
            last = now;
            // La repetición frena hacia el gol y va cambiando de ángulo.
            state.timer += dt * rb_render::replay_speed(state.progress());
            while state.timer >= 1.0 / 30.0 {
                state.timer -= 1.0 / 30.0;
                state.index += 1;
            }
            if state.index < state.frames.len() {
                replay = Some(state);
            } else {
                // Fin de la repetición: se vuelve al juego en el círculo
                // central. Un velo suave alcanza; el negro pleno no aporta.
                transition.trigger_soft(0.5);
            }
        } else if pause.is_none() && !engine.finished() {
            let now = Instant::now();
            let dt = (now - last).as_secs_f32().min(0.05);
            last = now;
            if history.len() >= 240 {
                history.pop_front();
            }
            history.push_back(capture_frame(&engine));

            let pads = window.poll_gamepads();
            let pad_dir = |slot: usize| {
                pads[slot]
                    .as_ref()
                    // Zona muerta y sensibilidad configuradas para el stick
                    // izquierdo (las teclas ya son digitales).
                    .map(|pad| assist_settings.apply_stick(pad.left_stick.0, pad.left_stick.1))
                    .unwrap_or(Vec2::ZERO)
            };
            if engine.phase == rb_sim::MatchPhase::Shootout {
                if let Some(info) = engine.shootout_info() {
                    if info.waiting_human {
                        let ax = (pressed.contains(&Key::Right) as i32
                            - pressed.contains(&Key::Left) as i32)
                            as f32;
                        let ay = (pressed.contains(&Key::Up) as i32
                            - pressed.contains(&Key::Down) as i32)
                            as f32;
                        shootout_aim += Vec2::new(ax, ay) * (dt * 1.6);
                        shootout_aim = Vec2::new(
                            shootout_aim.x.clamp(-1.2, 1.2),
                            shootout_aim.y.clamp(-1.2, 1.2),
                        );
                        if profile.key_shoot_held(&pressed) {
                            shoot_hold[0] = (shoot_hold[0] + dt).min(1.0);
                        } else if shoot_hold[0] > 0.0 {
                            engine.submit_shootout(
                                shootout_aim,
                                (shoot_hold[0] / 0.8).clamp(0.2, 1.0),
                            );
                            shoot_hold[0] = 0.0;
                            shootout_aim = Vec2::ZERO;
                        }
                    } else if let Some(human_team) = engine.human_team() {
                        if info.team_turn != human_team {
                            if pressed.contains(&Key::A) || pressed.contains(&Key::Left) {
                                shootout_dive = Vec2::new(0.0, -1.0);
                            }
                            if pressed.contains(&Key::D) || pressed.contains(&Key::Right) {
                                shootout_dive = Vec2::new(0.0, 1.0);
                            }
                            if pressed.contains(&Key::W) || pressed.contains(&Key::Up) {
                                shootout_dive = Vec2::ZERO;
                            }
                            if profile.key_shoot_held(&pressed) {
                                engine.set_shootout_dive(shootout_dive);
                            }
                        }
                    }
                    if info.waiting_human || info.result.is_some() {
                        shootout_dive = Vec2::ZERO;
                    }
                }
            } else if engine.set_piece_state().is_some() {
                // Pelota parada humana: apuntado, palo del arquero, potencia y
                // confirmación con teclado, mouse o gamepad.
                // El ejecutor tiene su propio control: no hay buffer de campo.
                input_buffer.clear_all();
                handle_set_piece_inputs(
                    &mut engine,
                    profile,
                    &pressed,
                    &pads,
                    &mut pad_states,
                    &mut set_piece_controls,
                    dt,
                    mouse,
                    mouse_click,
                    mouse_left_down,
                    (fb.width() as i32, fb.height() as i32),
                    controls,
                    assist_settings,
                );
            } else {
                // Movimiento y carga de remate de cada ranura humana, según su
                // dispositivo (bloque de teclado o gamepad).
                let mut move_dirs = [Vec2::ZERO; rb_sim::MAX_HUMAN_SLOTS];
                for seat in seats {
                    let slot = seat.slot;
                    let device = controls.device_for_slot(slot).unwrap_or_default();
                    match device {
                        rb_ui::SlotDevice::Keyboard(block) => {
                            let axes = profile.key_move_block(&pressed, block, two_keyboards);
                            move_dirs[slot] = Vec2::new(axes.x as f32, axes.y as f32);
                            let sprint = match block {
                                rb_ui::KeyboardBlock::Main => profile.key_sprint(&pressed),
                                rb_ui::KeyboardBlock::Numpad => pressed.contains(&NUMPAD_SPRINT),
                            };
                            // Remate con carga: mantener la tecla del bloque y
                            // soltar. Un amague o una acción de arquero cancelan.
                            let shoot_held = match block {
                                rb_ui::KeyboardBlock::Main => profile.key_shoot_held(&pressed),
                                rb_ui::KeyboardBlock::Numpad => pressed.contains(&NUMPAD_SHOOT),
                            };
                            if shoot_held {
                                if !shoot_cancelled[slot] {
                                    shoot_hold[slot] = (shoot_hold[slot] + dt).min(1.0);
                                }
                            } else if shoot_hold[slot] > 0.0 {
                                if !shoot_cancelled[slot] {
                                    let shot_kind = match block {
                                        rb_ui::KeyboardBlock::Main => {
                                            profile.key_shot_kind(&pressed)
                                        }
                                        rb_ui::KeyboardBlock::Numpad => rb_sim::ShotKind::Normal,
                                    };
                                    route_input(
                                        &mut engine,
                                        &mut input_buffer,
                                        slot,
                                        PlayerInput {
                                            shoot: true,
                                            shot_power: (shoot_hold[slot] / 0.8).clamp(0.15, 1.0),
                                            shot_kind,
                                            manual_aim: block == rb_ui::KeyboardBlock::Main
                                                && profile.key_manual_aim(&pressed),
                                            ..Default::default()
                                        },
                                        visual_time,
                                    );
                                }
                                shoot_hold[slot] = 0.0;
                                shoot_cancelled[slot] = false;
                            } else {
                                shoot_cancelled[slot] = false;
                            }
                            engine.apply_input_slot(
                                slot,
                                PlayerInput {
                                    move_dir: move_dirs[slot],
                                    sprint,
                                    ..Default::default()
                                },
                            );
                        }
                        rb_ui::SlotDevice::Gamepad(index) => {
                            move_dirs[slot] = pad_dir(index);
                            let sprint = pads[index]
                                .as_ref()
                                .map(|pad| profile.pad_sprint(PadState::from_gamepad(pad)))
                                .unwrap_or(false);
                            engine.apply_input_slot(
                                slot,
                                PlayerInput {
                                    move_dir: move_dirs[slot],
                                    sprint,
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }

                // Acciones del gamepad según el perfil activo: base, combinaciones
                // y stick derecho. Cada pad alimenta la ranura que lo tenga asignado.
                for seat in seats {
                    let slot = seat.slot;
                    let Some(index) = slot_pad(controls, slot) else {
                        continue;
                    };
                    let Some(pad) = pads[index].as_ref() else {
                        continue;
                    };
                    let previous = pad_states[index];
                    let mut now = PadState::from_gamepad(pad);
                    // Los sticks pasan por la calibración configurada antes de
                    // disparar acciones (filigrana / cambio dirigido).
                    now.left_stick = assist_settings.apply_stick_axes(now.left_stick);
                    now.right_stick = assist_settings.apply_stick_axes(now.right_stick);
                    let context = key_context(&engine, slot);
                    let mut actions = profile.pad_action_set(now, previous, context);
                    actions.merge(profile.pad_stick_actions(now, previous, context));
                    // Doble toque del botón de pase: centro raso.
                    let double_button = profile.pad_double_tap_button();
                    if now.is_down(double_button)
                        && !previous.is_down(double_button)
                        && pad_taps[index].tap(visual_time)
                    {
                        actions.set(ControlAction::CrossLow);
                    }
                    if !actions.is_empty() {
                        if actions.fake
                            || actions.keeper.is_some()
                            || actions.pass_kind != rb_sim::PassKind::Auto
                        {
                            // Amague, saque del arquero o pase con variante: no
                            // queda un remate cargado pendiente.
                            pad_shoot_hold[index] = 0.0;
                            pad_shoot_cancelled[index] = true;
                        }
                        let input =
                            action_input(actions, move_dirs[slot], &mut queued_switch_dir[slot]);
                        route_input(&mut engine, &mut input_buffer, slot, input, visual_time);
                    }
                    if profile.pad_shoot_held(now) {
                        if !pad_shoot_cancelled[index] {
                            pad_shoot_hold[index] = (pad_shoot_hold[index] + dt).min(1.0);
                        }
                    } else if pad_shoot_hold[index] > 0.0 {
                        if !pad_shoot_cancelled[index] {
                            route_input(
                                &mut engine,
                                &mut input_buffer,
                                slot,
                                PlayerInput {
                                    shoot: true,
                                    shot_power: (pad_shoot_hold[index] / 0.8).clamp(0.15, 1.0),
                                    shot_kind: profile.pad_shot_kind(now),
                                    manual_aim: profile.pad_manual_aim(now),
                                    ..Default::default()
                                },
                                visual_time,
                            );
                        }
                        pad_shoot_hold[index] = 0.0;
                        pad_shoot_cancelled[index] = false;
                    } else {
                        pad_shoot_cancelled[index] = false;
                    }
                    // `Back` rota el perfil de control durante el partido.
                    if now.buttons.back && !previous.buttons.back {
                        profile = profile.next();
                        banner = Some(Banner::new(
                            format!("Perfil de control: {}", profile.label()),
                            1.6,
                        ));
                    }
                    // El botón de pausa de cualquier pad abre la pausa.
                    if now.buttons.start && !previous.buttons.start && pause.is_none() {
                        pause = Some(PauseMenu::in_match(world, &engine));
                        shoot_hold = [0.0; rb_sim::MAX_HUMAN_SLOTS];
                        input_buffer.clear_all();
                    }
                    pad_states[index] = now;
                }

                // Cambio dirigido con el stick derecho: se aplica al final para que
                // la dirección no la pise el movimiento del frame.
                for slot in 0..rb_sim::MAX_HUMAN_SLOTS {
                    let dir = queued_switch_dir[slot];
                    if !dir.is_zero() {
                        engine.apply_input_slot(
                            slot,
                            PlayerInput {
                                switch: true,
                                move_dir: Vec2::new(dir.x as f32, dir.y as f32),
                                ..Default::default()
                            },
                        );
                        queued_switch_dir[slot] = MoveAxes::default();
                    }
                }
            }
            // Las intenciones guardadas se consumen al final del cuadro, cuando
            // el estado del jugador ya refleja lo aplicado arriba.
            drain_input_buffer(&mut engine, &mut input_buffer, visual_time);
            engine.step(dt);
            // Barrida recién empezada por una ranura humana: vibra el mando
            // una sola vez por barrida (mientras el temporizador siga vivo).
            for slot in 0..rb_sim::MAX_HUMAN_SLOTS {
                let sliding = controlled_player(&engine, slot)
                    .map(|(team, index)| engine.teams[team].players[index].slide_timer > 0.0)
                    .unwrap_or(false);
                if sliding && !last_slide[slot] {
                    start_rumble(&mut pad_rumble, rb_render::RumbleEvent::Slide);
                }
                last_slide[slot] = sliding;
            }
            // Ajustes tácticos del rival: cartel breve y línea en el feed.
            for (slot, watcher) in coach_watchers.iter_mut() {
                let Some(coach) = engine.ai_coach(*slot) else {
                    continue;
                };
                if let Some(change) = watcher.poll(coach) {
                    banner = Some(Banner::new(change.text.clone(), 2.6));
                    feed.push((change.text, 0.0));
                }
            }
            // Polvo de las barridas en curso.
            for team in engine.teams.iter() {
                for player in team.players.iter() {
                    if player.on_pitch
                        && !player.sent_off
                        && player.slide_timer > 0.0
                        && dust.len() < 32
                    {
                        dust.push((player.pos, player.slide_dir, 0.0));
                    }
                }
            }
            for puff in dust.iter_mut() {
                puff.2 += dt;
            }
            dust.retain(|puff| puff.2 < 0.6);
            let mut clear_card = false;
            if let Some((_, age)) = card_overlay.as_mut() {
                *age += dt;
                clear_card = *age > 1.5;
            }
            if clear_card {
                card_overlay = None;
            }
            for event in &engine.events()[event_index..] {
                // Una atajada justo antes de un penal errado permite mostrar el
                // cartel como atajada y no como remate afuera.
                let saved_before = last_penalty_save;
                last_penalty_save = matches!(&event.kind, MatchEventKind::Save { .. });
                match &event.kind {
                    MatchEventKind::Kickoff { .. } => audio.play(Sound::Whistle),
                    MatchEventKind::HalfTime => {
                        audio.play(Sound::Whistle);
                        // Panel de entretiempo: datos y charla antes de reanudar.
                        // El motor queda congelado en `HalfTime` mientras la
                        // pausa siga abierta: su temporizador no corre y el
                        // segundo tiempo no arranca hasta cerrar el panel.
                        if pause.is_none() {
                            pause = Some(PauseMenu::halftime());
                            shoot_hold = [0.0; rb_sim::MAX_HUMAN_SLOTS];
                            input_buffer.clear_all();
                        }
                    }
                    MatchEventKind::FullTime => audio.play(Sound::FinalWhistle),
                    MatchEventKind::Goal {
                        team,
                        scorer,
                        own_goal,
                    } => {
                        audio.play(Sound::Goal);
                        audio.play(Sound::GoalHorn);
                        start_rumble(&mut pad_rumble, rb_render::RumbleEvent::Goal);
                        audio.set_crowd_mood(CrowdMood::Goal);
                        audio.react_crowd(if engine.human_team() == engine.team_index(*team) {
                            CrowdReaction::Ovation
                        } else {
                            CrowdReaction::Boo
                        });
                        mood_timer = 3.5;
                        start_celebration(
                            &engine,
                            *team,
                            scorer.as_ref(),
                            event.minute,
                            *own_goal,
                            false,
                            home_color,
                            away_color,
                            &mut celebration,
                            &mut pending_replay,
                            &history,
                        );
                        transition.trigger_soft(0.7);
                    }
                    MatchEventKind::PenaltyGoal { team } => {
                        audio.play(Sound::Goal);
                        audio.play(Sound::GoalHorn);
                        start_rumble(&mut pad_rumble, rb_render::RumbleEvent::Goal);
                        audio.set_crowd_mood(CrowdMood::Goal);
                        audio.react_crowd(if engine.human_team() == engine.team_index(*team) {
                            CrowdReaction::Ovation
                        } else {
                            CrowdReaction::Boo
                        });
                        mood_timer = 3.5;
                        start_celebration(
                            &engine,
                            *team,
                            None,
                            event.minute,
                            false,
                            true,
                            home_color,
                            away_color,
                            &mut celebration,
                            &mut pending_replay,
                            &history,
                        );
                        transition.trigger_soft(0.7);
                    }
                    MatchEventKind::Save { .. } => {
                        audio.play(Sound::Save);
                        audio.set_crowd_mood(CrowdMood::Attack);
                        start_rumble(&mut pad_rumble, rb_render::RumbleEvent::Save);
                        mood_timer = mood_timer.max(1.5);
                    }
                    MatchEventKind::PenaltyMiss { .. } => {
                        audio.play(Sound::Save);
                        audio.set_crowd_mood(CrowdMood::Attack);
                        start_rumble(&mut pad_rumble, rb_render::RumbleEvent::Save);
                        mood_timer = mood_timer.max(1.5);
                    }
                    MatchEventKind::YellowCard { .. } => {
                        audio.play(Sound::Card);
                        card_overlay = Some((0, 0.0));
                    }
                    MatchEventKind::RedCard { .. } => {
                        audio.play(Sound::RedCard);
                        card_overlay = Some((1, 0.0));
                    }
                    MatchEventKind::Offside { .. } => audio.play(Sound::Offside),
                    MatchEventKind::Substitution { .. } => audio.play(Sound::Substitution),
                    MatchEventKind::Shot { .. } => {
                        audio.play(Sound::Kick);
                        audio.set_crowd_mood(CrowdMood::Attack);
                        start_rumble(&mut pad_rumble, rb_render::RumbleEvent::Kick);
                        mood_timer = mood_timer.max(1.2);
                    }
                    MatchEventKind::Woodwork { .. } => {
                        audio.play(Sound::Woodwork);
                        audio.set_crowd_mood(CrowdMood::Attack);
                        start_rumble(&mut pad_rumble, rb_render::RumbleEvent::Woodwork);
                        mood_timer = mood_timer.max(1.5);
                    }
                    MatchEventKind::PenaltyAwarded { .. } => {
                        audio.play(Sound::PenaltyWhistle);
                        audio.set_crowd_mood(CrowdMood::Attack);
                        audio.react_crowd(CrowdReaction::Murmur);
                        mood_timer = mood_timer.max(2.0);
                    }
                    MatchEventKind::GoalDisallowed { .. }
                    | MatchEventKind::DroppedBall { .. }
                    | MatchEventKind::DoubleTouch { .. }
                    | MatchEventKind::Handball { .. } => audio.play(Sound::Whistle),
                    MatchEventKind::PenaltyRetake { .. } => {
                        audio.play(Sound::PenaltyWhistle);
                        audio.react_crowd(CrowdReaction::Murmur);
                        mood_timer = mood_timer.max(1.5);
                    }
                    _ => {}
                }
                // Cartel del penal: sale del mismo evento que resolvió el motor.
                if let Some(kind) = penalty_result_for_event(&event.kind, saved_before) {
                    penalty_result = Some((kind, 0.0));
                }
                // Garantía de escena: si un evento movió el marcador y no hay
                // festejo dibujado, se muestra al menos el cartel del evento.
                if rb_ui::score_change(&event.kind) && celebration.is_none() {
                    if let Some((description, _)) = describe_event(&engine, &event.kind) {
                        banner = Some(Banner::moment(
                            Some(rb_render::MomentKind::Goal),
                            description,
                            3.0,
                        ));
                    }
                }
                if let Some((description, important)) = describe_event(&engine, &event.kind) {
                    let moment_kind = moment_kind_for_event(&event.kind);
                    if important {
                        banner = Some(Banner::moment(moment_kind, description.clone(), 2.8));
                    }
                    if let Some(kind) = moment_kind {
                        moments.insert(
                            0,
                            rb_render::Moment::new(kind, moment_chip_text(kind, &description)),
                        );
                        moments.truncate(4);
                    }
                    // Los hitos de descanso los muestra el cartel de la fase:
                    // en el feed sobrevivirían al inicio de la mitad siguiente
                    // (el "Entretiempo" no puede verse en el segundo tiempo).
                    if !matches!(
                        event.kind,
                        MatchEventKind::HalfTime | MatchEventKind::ExtraTime
                    ) {
                        feed.push((description, 0.0));
                    }
                }
                // El relato con contexto recibe los hechos que tienen voz propia.
                narrative_session.push_event(&engine, &event.kind);
                // Tarjetas: se acumula el plan y la repetición arranca al
                // cerrar el lote (una doble amarilla emite amarilla y roja).
                if let Some(plan) = card_replay_plan(event) {
                    merge_card_replay_plan(&mut pending_card_replay, plan);
                }
            }
            event_index = engine.events().len();
            if let Some(state) = take_card_replay(
                &mut pending_card_replay,
                &engine,
                &history,
                home_color,
                away_color,
                celebration.is_some() || replay.is_some(),
            ) {
                replay = Some(state);
                // El cartel del árbitro ya está en el cartel de la repetición.
                card_overlay = None;
                transition = replay_entry_transition(REPLAY_ENTRY_FADE);
            }
            mood_timer = (mood_timer - dt).max(0.0);
            if mood_timer <= 0.0 {
                let attacking = engine.ball.pos.x < 35.0 || engine.ball.pos.x > 70.0;
                audio.set_crowd_mood(if attacking {
                    CrowdMood::Attack
                } else {
                    CrowdMood::Calm
                });
            }
            if feed.len() > FEED_LINES * 2 {
                let excess = feed.len() - FEED_LINES * 2;
                feed.drain(0..excess);
            }
        } else {
            last = Instant::now();
        }
        visual_time += 0.016;

        // Envejecer feed, cartel, momentos y transición.
        let frame_dt = 0.016;
        // Relato en pantalla: observa el partido cada tanto, drena la cola de
        // relato, expira subtítulos y ajusta la tribuna al volumen elegido.
        narrative_session.tick(audio, &engine, narrative, frame_dt);
        audio.set_scoreline(Scoreline::new(engine.teams[0].score, engine.teams[1].score));
        audio.set_bus_volume(
            AudioBus::Crowd,
            commentary.crowd_duck_gain(narrative_session.subtitle_active()),
        );
        for entry in feed.iter_mut() {
            entry.1 += frame_dt;
        }
        feed.retain(|(_, age)| *age < FEED_LIFETIME);
        if let Some(current) = banner.as_mut() {
            current.remaining -= frame_dt;
            if current.remaining <= 0.0 {
                banner = None;
            }
        }
        for moment in moments.iter_mut() {
            moment.tick(frame_dt);
        }
        moments.retain(|moment| moment.alive());
        // El cartel del penal se desvanece solo.
        if let Some((kind, age)) = penalty_result {
            let next = age + frame_dt;
            penalty_result = if next > kind.seconds() {
                None
            } else {
                Some((kind, next))
            };
        }
        // Un click del mouse dura un solo fotograma.
        mouse_click = None;
        transition.update(frame_dt);
        camera_shot.update(frame_dt);
        audio.update();

        // Foco de cámara suavizado: persigue al balón (o al jugador
        // controlado) sin saltos entre fotogramas.
        let controlled = engine.human_team().and_then(|team| {
            engine
                .controlled_index()
                .map(|index| engine.teams[team].players[index].pos)
        });
        camera_rig.update(
            camera_focus(camera_mode, engine.ball.pos, controlled),
            frame_dt,
        );
        let view_focus = camera_rig.focus;

        // Mallas 3D del partido para el pipeline GPU (si la ventana la usa).
        let mut gpu_meshes: Vec<rb_render::gpu::GpuVertex> = Vec::new();
        let collect_gpu = window.gpu_active();
        if let Some(info) = engine.shootout_info() {
            render_shootout(
                fb,
                &info,
                &engine,
                &home_name,
                &away_name,
                home_color,
                away_color,
                home_gk,
                away_gk,
                shootout_aim,
                shootout_dive,
                engine.human_team(),
                profile,
                &mut pose_animator,
                frame_dt,
                if collect_gpu {
                    Some(&mut gpu_meshes)
                } else {
                    None
                },
            );
        } else if let Some(current) = &celebration {
            render_celebration(
                fb,
                &engine,
                current,
                kit_colors,
                world.settings.camera_height,
                visual_time,
                if collect_gpu {
                    Some(&mut gpu_meshes)
                } else {
                    None
                },
            );
        } else if let Some(state) = &replay {
            render_replay(
                fb,
                state,
                &home_name,
                &away_name,
                home_color,
                away_color,
                home_gk,
                away_gk,
                &engine,
                visual_time,
                if collect_gpu {
                    Some(&mut gpu_meshes)
                } else {
                    None
                },
            );
        } else {
            let trail: Vec<Vec2> = history
                .iter()
                .rev()
                .skip(1)
                .take(8)
                .rev()
                .map(|frame| frame.ball)
                .collect();
            // Potencia que se muestra bajo el cursor: la carga de remate de la
            // ranura 1 (teclado o gamepad) o la de la pelota parada en curso.
            let hud_power = (shoot_hold[0] / 0.8)
                .clamp(0.0, 1.0)
                .max((pad_shoot_hold[0] / 0.8).clamp(0.0, 1.0))
                .max(set_piece_controls.charge(0));
            render_match(
                fb,
                &engine,
                &home_name,
                &away_name,
                kit_colors,
                camera_shot,
                world.settings.camera_height,
                view_focus,
                profile,
                controls,
                visual_time,
                &trail,
                &mut pose_animator,
                frame_dt,
                set_piece_controls.charge(0),
                hud_power,
                if collect_gpu {
                    Some(&mut gpu_meshes)
                } else {
                    None
                },
            );
            // Polvo de las barridas encima de la cancha.
            if !dust.is_empty() {
                let camera = camera_shot.camera(view_focus, world.settings.camera_height);
                for (origin, direction, age) in &dust {
                    let amount = (1.0 - age / 0.6).clamp(0.0, 1.0);
                    rb_render::draw_grass_dust(fb, &camera, *origin, *direction, amount, *age);
                }
            }
        }

        if let Some((kind, age)) = card_overlay {
            let camera = camera_shot.camera(view_focus, world.settings.camera_height);
            let progress = (age / 1.5).clamp(0.0, 1.0);
            let color = if kind == 0 {
                Color::rgb(250, 210, 40)
            } else {
                Color::rgb(230, 60, 50)
            };
            draw_referee_card(fb, &camera, &engine, color, progress);
        }

        // Cartel de gol/tarjeta, feed y barra de momentos. El cartel de
        // reglamento de la pausa de escena manda: no se pisan.
        let restart_card = if pause.is_none() && celebration.is_none() && replay.is_none() {
            restart_cards.update(&engine).cloned()
        } else {
            None
        };
        // Reacción al empezar un reinicio: los tiros libres llegan como
        // `RestartKind` (no como hecho del partido), así que se mapean acá a
        // `StadiumEvent` para que suenen y entren al relato.
        if pause.is_none() && celebration.is_none() && replay.is_none() {
            let restart_now = engine.restart_scene().map(|(kind, _)| kind);
            if restart_now != last_restart {
                last_restart = restart_now;
                if let Some(event) = restart_now.and_then(restart_stadium_event) {
                    audio.play_event(event);
                    narrative_session.push_stadium_event(event);
                }
            }
        }
        if let Some(current) = &banner {
            if restart_card.is_none() {
                match current.kind {
                    Some(kind) => {
                        rb_render::draw_moment_banner(fb, kind, &current.text, current.progress())
                    }
                    None => draw_event_banner(fb, &current.text),
                }
            }
        }
        draw_event_feed(fb, &feed);
        // Estado de la voz del relato: se ve siempre (Piper/SAPI/sin voz) y
        // recuerda que F8 la apaga.
        if replay.is_none() && celebration.is_none() {
            draw_voice_badge(fb, &VoiceStatus::from_audio(audio));
        }
        if replay.is_none() && celebration.is_none() {
            let moments_x = fb.width() as i32 - 450;
            let bar = moments_for_bar(&moments, banner.as_ref());
            rb_render::draw_moment_bar(fb, &bar, moments_x, 64);
        }
        if let Some(notice) = &restart_card {
            draw_restart_card(fb, notice);
        }
        // Subtítulos del relator: abajo y sin tapar el marcador.
        if pause.is_none() {
            draw_subtitles(
                fb,
                narrative_session.feed(),
                commentary,
                engine.set_piece_state().is_some(),
            );
        }

        // Barras de potencia de remate (una por ranura humana).
        if pause.is_none() {
            for (slot, hold) in shoot_hold.iter().enumerate() {
                if *hold <= 0.0 {
                    continue;
                }
                let (r, g, b) = rb_ui::slot_color(slot);
                let tint = Color::rgb(r, g, b);
                let width = 320;
                let height = 16;
                let x = (fb.width() as i32 - width) / 2;
                let y = fb.height() as i32 - 64 - slot as i32 * 24;
                fb.fill_rounded_rect(x, y, width, height, 4, Color::rgb(20, 24, 28));
                let fill = (*hold / 0.8).clamp(0.0, 1.0);
                let color = Color::rgb(20, 20, 20).lerp(tint, 0.35 + fill * 0.65);
                fb.fill_rect(
                    x + 3,
                    y + 3,
                    ((width - 6) as f32 * fill) as i32,
                    height - 6,
                    color,
                );
            }
        }

        // Fundido entre escenas (juego, festejo, repetición).
        transition.draw(fb, Color::BLACK);

        // Escena del penal: remate en curso y cartel del resultado que resolvió
        // el motor (nunca cambia el marcador sin una escena visible).
        draw_penalty_execution(fb, &engine);
        if let Some((kind, age)) = penalty_result {
            draw_penalty_result(fb, kind, age);
        }

        if let Some(menu) = &pause {
            draw_pause_menu(fb, &engine, menu, &theme, profile, controls);
        } else if engine.finished() {
            draw_match_summary(
                fb,
                &engine,
                &home_name,
                &away_name,
                home_color,
                away_color,
                &theme,
                summary_tab,
            );
        }

        if collect_gpu && !gpu_meshes.is_empty() {
            // Las mallas 3D se presentan después del framebuffer 2D: se
            // recortan fuera de los paneles de UI para que no los tapen.
            let chips = if replay.is_none() && celebration.is_none() {
                moments_for_bar(&moments, banner.as_ref()).len()
            } else {
                0
            };
            let notices = HudNotices {
                // El cartel de evento no se dibuja si manda el de reinicio.
                banner: if restart_card.is_none() {
                    banner.as_ref()
                } else {
                    None
                },
                moment_chips: chips,
            };
            let mut extra: Vec<rb_render::gpu::OverlayRect> = Vec::new();
            if let Some(notice) = &restart_card {
                extra.push(crate::match_wire::restart_card_rect(fb, notice));
            }
            if let Some((kind, age)) = penalty_result {
                if let Some(rect) = crate::hud_rules::penalty_result_rect(fb, kind, age) {
                    extra.push(rect);
                }
            }
            if pause.is_none() {
                if let Some(rect) = crate::match_wire::subtitles_rect(
                    fb,
                    narrative_session.feed(),
                    commentary,
                    engine.set_piece_state().is_some(),
                ) {
                    extra.push(rect);
                }
                if let Some(rect) = crate::hud_rules::event_feed_rect(fb, &feed) {
                    extra.push(rect);
                }
                // Barras de potencia de remate (una por ranura humana).
                for (slot, hold) in shoot_hold.iter().enumerate() {
                    if *hold > 0.0 {
                        extra.push((
                            (fb.width() as i32 - 320) / 2,
                            fb.height() as i32 - 64 - slot as i32 * 24,
                            320,
                            16,
                        ));
                    }
                }
            }
            // Aviso de los ocho segundos del arquero (se dibuja con el HUD).
            if replay.is_none() && celebration.is_none() {
                if let Some(rect) = crate::hud_rules::keeper_hold_rect(fb, &engine) {
                    extra.push(rect);
                }
            }
            let overlays = match_overlay_rects(
                fb,
                &engine,
                pause.as_ref(),
                notices,
                &extra,
                profile,
                controls,
            );
            // El post del cuadro (grade, viñeta y tinte del clima) viaja por
            // shader: la CPU no lo aplica cuando la GPU está activa.
            window.set_post(gpu_post_for_match(&engine));
            window.present_scene_with_overlays(fb, &gpu_meshes, &overlays);
        } else {
            if collect_gpu {
                // Sin mallas 3D igual hay que aplicar el post en el shader:
                // el camino de CPU se salteó.
                window.set_post(gpu_post_for_match(&engine));
            }
            window.present(fb);
        }
        // Vibración del mando: avanza el patrón en curso aunque el partido
        // esté en pausa o festejo, para que los motores no queden prendidos.
        tick_rumble(
            &mut pad_rumble,
            &mut pad_rumble_on,
            Duration::from_millis(16),
        );
        // Cierra el cuadro durmiendo sólo el resto del período; un cuadro
        // largo no acumula atraso ni encadena una ráfaga de catch-up.
        pacer.pace(pacer_start.elapsed());
    };

    audio.stop_crowd();
    audio.set_stand_chant(None);
    audio.set_bus_volume(AudioBus::Crowd, 1.0);
    audio.set_weather_ambience(None);
    // El color manual del árbitro vale sólo para este partido.
    set_referee_override(None);
    if menu_music_was_playing {
        audio.start_menu_music();
    }
    Ok(final_score)
}

/// Duración del cartel de presentación antes del partido, en segundos.
const MATCH_INTRO_SECONDS: f32 = 2.5;

/// Un frame guardado para la repetición de un gol.
#[derive(Debug, Clone)]
struct ReplayFrame {
    ball: Vec2,
    ball_height: f32,
    ball_rotation: f32,
    players: Vec<ReplayPlayer>,
    /// Árbitro del cuadro: la repetición lo dibuja con la misma malla 3D que el
    /// partido en vivo, en su posición y orientación reales.
    referee: ReplayReferee,
    /// Minuto de juego al capturar el cuadro: ubica el contacto en el tiempo.
    minute: f32,
    /// Último contacto real registrado por el motor al capturar el cuadro (si
    /// fue hace pocos segundos): la repetición de una falta lo dibuja como
    /// entrada, choque y separación.
    contact: Option<ReplayContact>,
}

/// Árbitro guardado en un cuadro de repetición.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ReplayReferee {
    pos: Vec2,
    facing: Vec2,
}

/// Jugador que participa de un contacto, por equipo y dorsal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReplayActor {
    team: usize,
    number: u8,
}

/// Contacto real del motor guardado en el cuadro: el choque que explica la falta.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ReplayContact {
    kind: rb_sim::ContactKind,
    position: Vec2,
    intensity: f32,
    attacker: ReplayActor,
    victim: ReplayActor,
    minute: f32,
}

impl ReplayContact {
    /// Distancia de contacto (m) del tipo de entrada: de pie, barrida o estirada.
    fn distance(&self) -> f32 {
        self.kind.contact_distance()
    }

    /// Segundos entre el contacto y el minuto dado (negativo = antes del choque).
    fn age_at(&self, minute: f32) -> f32 {
        if minute.is_finite() && self.minute.is_finite() {
            (minute - self.minute) * 60.0
        } else {
            0.0
        }
    }

    /// Rol del jugador en el choque: 0 no participa, 1 llega y 2 recibe.
    fn role_of(&self, team: usize, number: u8) -> u8 {
        let actor = ReplayActor { team, number };
        if actor == self.attacker {
            1
        } else if actor == self.victim {
            2
        } else {
            0
        }
    }
}

/// Ventana (minutos) en la que un contacto todavía explica la jugada repetida.
const CONTACT_REPLAY_WINDOW: f32 = 0.25;

/// Duración del fundido de entrada a una repetición de tarjeta.
const REPLAY_ENTRY_FADE: f32 = 0.45;

/// Fundido de entrada a una repetición: velo parcial, nunca negro pleno.
///
/// Lo usan el bucle del partido y el test de secuencia completa, así el test
/// mide exactamente la transición que corre en el juego.
fn replay_entry_transition(duration: f32) -> rb_render::SceneTransition {
    let mut transition = rb_render::SceneTransition::new();
    transition.trigger_soft(if duration.is_finite() {
        duration.max(0.0)
    } else {
        0.0
    });
    transition
}

/// Contacto reciente del motor, traducido a equipos y dorsales del cuadro.
fn replay_contact(engine: &MatchEngine) -> Option<ReplayContact> {
    let minute = engine.minute();
    // El más reciente dentro de la ventana: un choque viejo no se dibuja en una
    // repetición de otra jugada.
    let contact = engine.contacts().iter().rev().find(|contact| {
        contact.minute <= minute + 1.0e-3
            && (minute - contact.minute).abs() <= CONTACT_REPLAY_WINDOW
    })?;
    replay_contact_of(engine, contact)
}

/// Traduce un contacto del motor a equipos y dorsales del cuadro.
fn replay_contact_of(
    engine: &MatchEngine,
    contact: &rb_sim::PlayerContact,
) -> Option<ReplayContact> {
    let actor = |team: TeamId, player: PlayerId| {
        let index = engine.team_index(team)?;
        let number = engine.teams[index]
            .players
            .iter()
            .find(|candidate| candidate.player_id == player)?
            .number;
        Some(ReplayActor { team: index, number })
    };
    Some(ReplayContact {
        kind: contact.kind,
        position: contact.position,
        intensity: contact.intensity,
        attacker: actor(contact.team, contact.player)?,
        victim: actor(contact.victim_team, contact.victim)?,
        minute: contact.minute,
    })
}

/// Propaga el contacto del clip a los cuadros previos.
///
/// El motor lo registra recién cuando los cuerpos se chocan, así que los
/// cuadros anteriores no lo tienen: se copia el del primero que lo trae (si el
/// choque cae dentro de la ventana del clip) para que la repetición muestre la
/// entrada acercándose en vez de aparecer de golpe en el impacto.
fn backfill_contact(frames: &mut [ReplayFrame]) {
    let Some(contact) = frames.iter().find_map(|frame| frame.contact) else {
        return;
    };
    let first_minute = frames.first().map(|frame| frame.minute).unwrap_or(0.0);
    if contact.minute < first_minute - 0.01 {
        return;
    }
    for frame in frames.iter_mut() {
        if frame.contact.is_none() {
            frame.contact = Some(contact);
        }
    }
}

/// Jugador guardado en un frame de repetición: todo lo que hace falta para
/// reconstruir su rig 3D igual que en el partido, sin animador con estado.
#[derive(Debug, Clone)]
struct ReplayPlayer {
    team: usize,
    number: u8,
    pos: Vec2,
    keeper: bool,
    facing: Vec2,
    pose: rb_sim::PlayerPose,
    context: PoseContext,
    build: crate::player_model::PlayerBuild,
}

/// Qué jugada repite el clip: un gol o una tarjeta mostrada por el árbitro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplayKind {
    Goal,
    /// Tarjeta (amarilla o roja) con su motivo.
    Card {
        card: MatchCardKind,
        // Se conserva para el cartel de la doble amarilla.
        second_yellow: bool,
    },
}

#[derive(Debug, Clone)]
struct ReplayState {
    frames: Vec<ReplayFrame>,
    index: usize,
    timer: f32,
    scorer: String,
    team_name: String,
    team_color: Color,
    minute: f32,
    scorer_team: usize,
    scorer_number: Option<u8>,
    /// Jugada que se repite (gol o tarjeta).
    kind: ReplayKind,
    /// Motivo que muestra el cartel (vacío en un gol).
    note: String,
    /// Color del motivo: el de la tarjeta, dorado en un gol.
    note_color: Color,
}

impl ReplayState {
    /// Avance de la repetición 0..1 (1 = el gol).
    fn progress(&self) -> f32 {
        if self.frames.is_empty() {
            0.0
        } else {
            (self.index as f32 / self.frames.len() as f32).clamp(0.0, 1.0)
        }
    }
}

/// Festejo de gol antes de la repetición.
///
/// El plan de `rb-render` decide la animación según el contexto del gol, qué
/// compañeros se acercan y qué cámara se ve en cada tramo; acá sólo se guarda
/// el estado de la escena (reloj, equipo, goleador) y se dibuja.
#[derive(Debug, Clone)]
struct Celebration {
    team_name: String,
    color: Color,
    scorer: String,
    minute: f32,
    timer: f32,
    duration: f32,
    team_index: usize,
    scorer_pos: Vec2,
    scorer_number: Option<u8>,
    plan: CelebrationPlan,
    /// Cuadro de la jugada al momento del gol.
    ///
    /// El motor reacomoda a los jugadores para el saque de centro antes de que
    /// la UI vea el evento, así que el festejo se arma con este cuadro
    /// guardado: las posiciones reales de la jugada, no la formación del
    /// reinicio.
    frame: ReplayFrame,
}

impl Celebration {
    /// Tiempo transcurrido desde que empezó el festejo.
    fn elapsed(&self) -> f32 {
        (self.duration - self.timer).clamp(0.0, self.duration)
    }
}

/// Cartel de evento en pantalla: texto, tiempo restante y tipo de momento.
#[derive(Debug, Clone)]
struct Banner {
    text: String,
    remaining: f32,
    life: f32,
    kind: Option<rb_render::MomentKind>,
}

impl Banner {
    /// Cartel genérico (cámara, perfil de control...).
    fn new(text: impl Into<String>, remaining: f32) -> Self {
        Self {
            text: text.into(),
            remaining,
            life: remaining,
            kind: None,
        }
    }

    /// Cartel de un momento del partido, con el color de su tipo.
    fn moment(
        kind: Option<rb_render::MomentKind>,
        text: impl Into<String>,
        remaining: f32,
    ) -> Self {
        Self {
            text: text.into(),
            remaining,
            life: remaining,
            kind,
        }
    }

    /// Avance 0..1 del cartel, para animar el barrido.
    fn progress(&self) -> f32 {
        if self.life <= 1e-6 {
            0.0
        } else {
            (1.0 - self.remaining / self.life).clamp(0.0, 1.0)
        }
    }
}

/// Texto de un momento para la barra del HUD.
///
/// La barra dibuja la etiqueta del tipo antes del texto ("OFFSIDE ..."), así
/// que si la descripción ya empieza con esa palabra se quita para no leer
/// "OFFSIDE Offside: GUTI" dos veces.
fn moment_chip_text(kind: rb_render::MomentKind, description: &str) -> String {
    let label_word = kind.label().split_whitespace().next().unwrap_or_default();
    let mut parts = description.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or_default();
    let rest = parts
        .next()
        .unwrap_or_default()
        .trim_start_matches(|c: char| c == ':' || c == '-' || c == '·' || c.is_whitespace());
    let first: String = first
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>();
    if !rest.is_empty() && fold_label(&first) == fold_label(label_word) {
        rest.to_string()
    } else {
        description.to_string()
    }
}

/// Mayúsculas sin acentos para comparar etiquetas.
fn fold_label(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'Á' | 'À' | 'Ä' | 'Â' | 'Ã' => 'A',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'E',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'I',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => 'O',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'U',
            other => other.to_ascii_uppercase(),
        })
        .collect()
}

/// Momentos que van a la barra del HUD: sin el que ya muestra el cartel
/// grande y como mucho tres entradas.
///
/// El cartel se dibuja centrado a la altura 150 y la barra arranca en 64 con
/// 24 píxeles por entrada: con cuatro entradas la barra llegaba a 160 y se
/// pisaba con el cartel. Además, repetir el mismo texto en los dos lugares se
/// leía como un evento duplicado.
fn moments_for_bar(
    moments: &[rb_render::Moment],
    banner: Option<&Banner>,
) -> Vec<rb_render::Moment> {
    const MAX_CHIPS: usize = 3;
    // El cartel y el momento más nuevo salen del mismo evento: mientras el
    // cartel esté vivo, ese momento no se repite en la barra.
    let banner_kind = banner.and_then(|banner| banner.kind);
    let skip = usize::from(
        banner_kind.is_some() && moments.first().map(|moment| moment.kind) == banner_kind,
    );
    moments.iter().skip(skip).take(MAX_CHIPS).cloned().collect()
}

/// Prepara el festejo y la repetición de un gol.
///
/// `own_goal` y `penalty` vienen del evento del motor; el resto del contexto
/// (primer gol, empate, victoria agónica, arquero) se deduce del marcador y del
/// autor. El plan que arma `rb-render` es determinista: el mismo gol festeja
/// siempre igual.
#[allow(clippy::too_many_arguments)]
fn start_celebration(
    engine: &MatchEngine,
    team: TeamId,
    scorer: Option<&PlayerId>,
    minute: f32,
    own_goal: bool,
    penalty: bool,
    home_color: Color,
    away_color: Color,
    celebration: &mut Option<Celebration>,
    pending_replay: &mut Option<Vec<ReplayFrame>>,
    history: &VecDeque<ReplayFrame>,
) {
    if celebration.is_some() || pending_replay.is_some() || history.is_empty() {
        return;
    }
    let frames: Vec<ReplayFrame> = history.iter().rev().take(150).rev().cloned().collect();
    *pending_replay = Some(frames);
    let team_index = engine.team_index(team).unwrap_or(0);
    let team_name = engine.teams[team_index].name.clone();
    let color = if team_index == 0 {
        home_color
    } else {
        away_color
    };
    // Foto de la jugada: el último cuadro guardado es el estado previo al gol.
    let frame = history
        .back()
        .cloned()
        .unwrap_or_else(|| capture_frame(engine));
    let scorer_player = scorer.and_then(|id| {
        engine.teams[team_index]
            .players
            .iter()
            .find(|player| player.player_id == *id)
    });
    // Protagonista: el autor si es del equipo que festeja; en un gol en contra
    // o en un penal sin autor identificado, el jugador del equipo más cercano
    // a la jugada (el que la provocó o el que la ejecutó).
    let protagonist = scorer_player.or_else(|| {
        engine.teams[team_index]
            .players
            .iter()
            .filter(|player| player.on_pitch && !player.sent_off)
            .min_by(|a, b| {
                a.pos
                    .distance(frame.ball)
                    .partial_cmp(&b.pos.distance(frame.ball))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    let scorer_name = protagonist
        .map(|player| player.name.clone())
        .unwrap_or_default();
    let scorer_number = protagonist.map(|player| player.number);
    // Posición real en la jugada (no la del saque de centro posterior).
    let scorer_pos = scorer_number
        .and_then(|number| {
            frame
                .players
                .iter()
                .find(|spot| spot.team == team_index && spot.number == number)
                .map(|spot| spot.pos)
        })
        .or_else(|| protagonist.map(|player| player.pos))
        .unwrap_or(frame.ball);
    // Marcador ya actualizado por el motor cuando llega el evento.
    let scored = engine.teams[team_index].score;
    let conceded = engine.teams[1 - team_index].score;
    let total = scored + conceded;
    let facts = GoalFacts {
        own_goal,
        goalkeeper: scorer_player
            .map(|player| player.is_goalkeeper())
            .unwrap_or(false),
        penalty,
        first_goal: total == 1,
        equalizer: total > 0 && scored == conceded,
        late_winner: minute >= 85.0 && scored > conceded,
    };
    // Sólo los que estaban cerca en la jugada: el resto sigue en su puesto.
    // Se usan las posiciones del cuadro guardado, no las del reinicio.
    let teammates: Vec<(u8, Vec2)> = frame
        .players
        .iter()
        .filter(|spot| spot.team == team_index)
        .filter(|spot| Some(spot.number) != scorer_number)
        .map(|spot| (spot.number, spot.pos))
        .collect();
    let plan = CelebrationPlan::for_goal(facts, scorer_pos, &teammates);
    let duration = plan.duration;
    *celebration = Some(Celebration {
        team_name,
        color,
        scorer: scorer_name,
        minute,
        timer: duration,
        duration,
        team_index,
        scorer_pos,
        scorer_number,
        plan,
        frame,
    });
}

/// Cuadros que se repiten en un clip de tarjeta: más corto que el de un gol
/// (la falta se entiende en un par de segundos y no conviene cortar el juego).
const CARD_REPLAY_FRAMES: usize = 110;

/// Plan de repetición de una tarjeta, armado desde el evento del motor.
#[derive(Debug, Clone, PartialEq)]
struct CardReplayPlan {
    card: MatchCardKind,
    reason: CardReason,
    second_yellow: bool,
    team: TeamId,
    player: PlayerId,
    minute: f32,
}

/// Plan de repetición para un evento: sólo las tarjetas. El detalle
/// (`CardDetail`) llega junto al cartel clásico y trae motivo y jugador, así que
/// la repetición explica la sanción sin cruzar el log de tarjetas.
fn card_replay_plan(event: &MatchEvent) -> Option<CardReplayPlan> {
    let MatchEventKind::CardDetail {
        team,
        player,
        card,
        reason,
        second_yellow,
    } = &event.kind
    else {
        return None;
    };
    Some(CardReplayPlan {
        card: *card,
        reason: *reason,
        second_yellow: *second_yellow,
        team: *team,
        player: *player,
        minute: event.minute,
    })
}

/// Peso de una tarjeta para decidir cuál se repite si llegan dos juntas: la
/// roja manda sobre la amarilla y la roja directa sobre la doble amarilla.
fn card_replay_rank(card: MatchCardKind, second_yellow: bool) -> u8 {
    match (card, second_yellow) {
        (MatchCardKind::Yellow, _) => 1,
        (MatchCardKind::Red, true) => 2,
        (MatchCardKind::Red, false) => 3,
    }
}

/// Acumula el plan de la tarjeta más grave del lote de eventos: una doble
/// amarilla emite amarilla y roja en el mismo cuadro y se repite una sola vez.
fn merge_card_replay_plan(slot: &mut Option<CardReplayPlan>, plan: CardReplayPlan) {
    let replace = slot
        .as_ref()
        .map(|previous| {
            card_replay_rank(plan.card, plan.second_yellow)
                > card_replay_rank(previous.card, previous.second_yellow)
        })
        .unwrap_or(true);
    if replace {
        *slot = Some(plan);
    }
}

/// Texto del motivo para el cartel de la repetición.
fn card_replay_note(plan: &CardReplayPlan) -> String {
    let card = match (plan.card, plan.second_yellow) {
        (MatchCardKind::Red, true) => "ROJA · DOBLE AMARILLA",
        (MatchCardKind::Red, false) => "ROJA",
        (MatchCardKind::Yellow, _) => "AMARILLA",
    };
    format!("{card} · {}", plan.reason.label())
}

/// Color del cartel del motivo: el amarillo o el rojo de la tarjeta.
fn card_replay_color(card: MatchCardKind) -> Color {
    match card {
        MatchCardKind::Yellow => Color::rgb(250, 210, 40),
        MatchCardKind::Red => Color::rgb(230, 60, 50),
    }
}

/// Arma la repetición de una tarjeta desde los cuadros ya capturados.
fn card_replay_state(
    engine: &MatchEngine,
    plan: &CardReplayPlan,
    history: &VecDeque<ReplayFrame>,
    home_color: Color,
    away_color: Color,
) -> Option<ReplayState> {
    if history.is_empty() {
        return None;
    }
    let mut frames: Vec<ReplayFrame> = history
        .iter()
        .rev()
        .take(CARD_REPLAY_FRAMES)
        .rev()
        .cloned()
        .collect();
    backfill_contact(&mut frames);
    let team_index = engine.team_index(plan.team)?;
    let team_name = engine.teams[team_index].name.clone();
    let team_color = if team_index == 0 {
        home_color
    } else {
        away_color
    };
    let sanctioned = engine
        .teams
        .iter()
        .flat_map(|team| team.players.iter())
        .find(|player| player.player_id == plan.player);
    Some(ReplayState {
        frames,
        index: 0,
        timer: 0.0,
        scorer: sanctioned
            .map(|player| format!("Nº {} {}", player.number, player.name))
            .unwrap_or_default(),
        team_name,
        team_color,
        minute: plan.minute,
        scorer_team: team_index,
        scorer_number: sanctioned.map(|player| player.number),
        kind: ReplayKind::Card {
            card: plan.card,
            second_yellow: plan.second_yellow,
        },
        note: card_replay_note(plan),
        note_color: card_replay_color(plan.card),
    })
}

/// Consume el plan acumulado y arranca la repetición si no hay otra escena en
/// curso (un gol manda: su festejo y su repetición no se pisan).
fn take_card_replay(
    pending: &mut Option<CardReplayPlan>,
    engine: &MatchEngine,
    history: &VecDeque<ReplayFrame>,
    home_color: Color,
    away_color: Color,
    busy: bool,
) -> Option<ReplayState> {
    let plan = pending.take()?;
    if busy {
        return None;
    }
    card_replay_state(engine, &plan, history, home_color, away_color)
}

fn capture_frame(engine: &MatchEngine) -> ReplayFrame {
    let mut players = Vec::with_capacity(22);
    let captains = crate::match_wire::team_captains(engine);
    let wetness = rb_render::surface_for_weather(engine.weather()).wetness();
    for (team_index, team) in engine.teams.iter().enumerate() {
        for player in team.players.iter() {
            if player.on_pitch && !player.sent_off {
                let mut build = crate::player_model::PlayerBuild::for_player(
                    player.number,
                    player.attributes.physical,
                    player.attributes.pace,
                    player.is_goalkeeper(),
                );
                // Mismos detalles de indumentaria que el partido en vivo.
                build.name = crate::player_model::ShirtName::new(&player.short_name);
                build.captain = captains[team_index] == Some(player.player_id);
                build.patch = true;
                let (bandage, ankle_tape) =
                    crate::match_wire::wear_accessories(player.number, team_index, player.injury > 0);
                build.bandage = bandage;
                build.ankle_tape = ankle_tape;
                let (dirt, sweat) = crate::match_wire::wear_marks(player, wetness);
                build.dirt = dirt;
                build.sweat = sweat;
                players.push(ReplayPlayer {
                    team: team_index,
                    number: player.number,
                    pos: player.pos,
                    keeper: player.is_goalkeeper(),
                    facing: player.facing,
                    pose: player.pose(),
                    context: PoseContext::from_player(player, engine.ball.pos),
                    build,
                });
            }
        }
    }
    let (referee_pos, referee_facing) = engine.referee_position();
    ReplayFrame {
        ball: engine.ball.pos,
        ball_height: engine.ball.height,
        ball_rotation: engine.ball.rotation,
        players,
        referee: ReplayReferee {
            pos: referee_pos,
            facing: referee_facing.normalized_or(Vec2::X),
        },
        minute: engine.minute(),
        contact: replay_contact(engine),
    }
}

/// Centro de la jugada para encuadrar una repetición: promedio ponderado de los
/// jugadores cercanos al balón, mezclado con la posición del balón.
fn replay_focus(players: &[ReplayPlayer], ball: Vec2) -> Vec2 {
    const REACH: f32 = 16.0;
    let mut sum = Vec2::ZERO;
    let mut weight = 0.0f32;
    for player in players {
        let distance = (player.pos - ball).length();
        if distance < REACH {
            let w = 1.0 - distance / REACH;
            sum = sum + player.pos * w;
            weight += w;
        }
    }
    if weight <= 1e-4 {
        ball
    } else {
        ball.lerp(sum * (1.0 / weight), 0.5)
    }
}

/// Radio de la jugada alrededor del foco: percentil alto de las distancias de
/// los jugadores, para encuadrar el grupo sin que un arquero lejano abra de
/// más la cámara.
fn replay_spread(players: &[ReplayPlayer], focus: Vec2) -> f32 {
    let mut distances: Vec<f32> = players
        .iter()
        .map(|player| (player.pos - focus).length())
        .filter(|distance| distance.is_finite())
        .collect();
    if distances.is_empty() {
        return 8.0;
    }
    distances.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let index = ((distances.len() as f32 * 0.72) as usize).min(distances.len() - 1);
    distances[index].clamp(4.0, 30.0)
}

/// Figura 3D del árbitro para un cuadro de repetición.
///
/// Usa la misma malla y el mismo rig que el partido en vivo: la posición y la
/// orientación salen de la simulación guardada, y la marcha se mide con el
/// desplazamiento entre cuadros (la repetición no corre un animador con
/// estado, así que el trote se reconstruye de forma determinista).
fn replay_referee_figure(
    frame: &ReplayFrame,
    next: Option<&ReplayFrame>,
    mix: f32,
    ball: Vec2,
    shirt: Color,
    phase: f32,
) -> Figure3D {
    let following = next.map(|next| next.referee);
    let position = following
        .map(|referee| frame.referee.pos.lerp(referee.pos, mix))
        .unwrap_or(frame.referee.pos);
    let facing = following
        .map(|referee| {
            frame
                .referee
                .facing
                .lerp(referee.facing, mix)
                .normalized_or(frame.referee.facing)
        })
        .unwrap_or(frame.referee.facing);
    // Los cuadros se capturan a 60 por segundo: la distancia entre dos cuadros
    // consecutivos es la velocidad en m/s.
    let delta = following
        .map(|referee| referee.pos - frame.referee.pos)
        .unwrap_or(Vec2::ZERO);
    let speed = if delta.is_finite() {
        (delta.length() * 60.0).clamp(0.0, 8.0)
    } else {
        0.0
    };
    let pose = if speed < 0.6 {
        rb_sim::PlayerPose::Idle
    } else if speed < 3.2 {
        rb_sim::PlayerPose::Jog
    } else if speed < 6.2 {
        rb_sim::PlayerPose::Run
    } else {
        rb_sim::PlayerPose::Sprint
    };
    let move_world = delta.normalized_or(facing);
    let to_ball = ball - position;
    let context = PoseContext {
        speed,
        max_speed: 7.2,
        lateral: facing.cross(move_world).clamp(-1.0, 1.0),
        move_dir: Vec2::new(facing.dot(move_world), facing.perp().dot(move_world)),
        ball: Vec2::new(facing.dot(to_ball), facing.perp().dot(to_ball)),
        ..PoseContext::default()
    };
    let rig = crate::player_rig::rig_from_context(pose, &context, phase, 0.0);
    Figure3D::new(
        position,
        facing,
        shirt,
        crate::player_model::REFEREE_SKIN,
        crate::player_model::referee_build(),
        rig,
    )
    .with_referee(true)
}

/// Figura 3D del árbitro trotando para festejos y tandas: la misma malla y el
/// mismo rig que el partido, sin animador con estado.
fn running_referee_figure(
    position: Vec2,
    facing: Vec2,
    ball: Vec2,
    shirt: Color,
    phase: f32,
) -> Figure3D {
    let facing = facing.normalized_or(Vec2::X);
    let to_ball = ball - position;
    let context = PoseContext {
        speed: 2.2,
        max_speed: 7.2,
        ball: Vec2::new(facing.dot(to_ball), facing.perp().dot(to_ball)),
        ..PoseContext::default()
    };
    let rig = crate::player_rig::rig_from_context(rb_sim::PlayerPose::Jog, &context, phase, 0.0);
    Figure3D::new(
        position,
        facing,
        shirt,
        crate::player_model::REFEREE_SKIN,
        crate::player_model::referee_build(),
        rig,
    )
    .with_referee(true)
}

/// Peso de acción de una pose: las de gesto (remate, cabezazo, barrida,
/// estirada) necesitan la fase completa del movimiento.
fn pose_action_weight(pose: rb_sim::PlayerPose) -> f32 {
    if matches!(
        pose,
        rb_sim::PlayerPose::Kick
            | rb_sim::PlayerPose::Header
            | rb_sim::PlayerPose::Slide
            | rb_sim::PlayerPose::Dive
    ) {
        1.0
    } else {
        0.0
    }
}

/// Pose, posición y orientación de un jugador dentro del contacto guardado.
///
/// `age` son los segundos desde el choque (negativo = todavía se acerca): los
/// dos jugadores vienen al cruce, en el impacto el que llega barre o patea y el
/// otro frena seco, y después se separan. Devuelve posición, orientación, pose y
/// peso de acción.
fn contact_player_pose(
    contact: &ReplayContact,
    role: u8,
    age: f32,
    position: Vec2,
    facing: Vec2,
    rival: Option<Vec2>,
) -> (Vec2, Vec2, rb_sim::PlayerPose, f32) {
    let age = if age.is_finite() { age } else { 0.0 };
    let rival = rival.unwrap_or(contact.position);
    let toward = (rival - position)
        .normalized_or((contact.position - position).normalized_or(facing));
    // Cercanía al impacto 0..1: crece al acercarse y decae corta al separarse.
    let closeness = if age <= 0.0 {
        (1.0 + age / 0.45).clamp(0.0, 1.0)
    } else {
        (1.0 - age / 0.6).clamp(0.0, 1.0)
    };
    // Empujón visual hacia el punto de choque: chico, pero suficiente para que
    // en el cuadro del impacto las siluetas se crucen en vez de quedar justo
    // separadas por el radio del cuerpo. Escala con el tipo de entrada (la
    // barrida llega más lejos) y con la intensidad del choque.
    let intensity = if contact.intensity.is_finite() {
        contact.intensity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let base = contact.distance() * 0.12 * closeness * (0.7 + 0.6 * intensity);
    let pull = if role == 1 { base * 1.2 } else { base };
    let to_contact = contact.position - position;
    let distance = to_contact.length();
    let position = if distance > 1.0e-3 {
        position + to_contact * (pull / distance).min(1.0)
    } else {
        position
    };
    if age < -0.08 {
        // Entrada: el que llega corre al rival y el otro intenta eludirlo.
        (
            position,
            toward,
            if role == 1 {
                rb_sim::PlayerPose::Sprint
            } else {
                rb_sim::PlayerPose::Run
            },
            0.0,
        )
    } else if age <= 0.12 {
        // Impacto: barrida o remate del que llega; el que recibe frena seco.
        if role == 1 {
            let pose = match contact.kind {
                rb_sim::ContactKind::Sliding => rb_sim::PlayerPose::Slide,
                _ => rb_sim::PlayerPose::Kick,
            };
            (position, toward, pose, 1.0)
        } else {
            (position, -toward, rb_sim::PlayerPose::Brake, 1.0)
        }
    } else if role == 1 && age < 0.5 {
        // Separación: el que barrió sigue en el piso un instante.
        (position, toward, rb_sim::PlayerPose::Slide, 1.0)
    } else {
        // Se recompone; ya sin gesto.
        (position, facing, rb_sim::PlayerPose::Idle, 0.0)
    }
}

/// Figuras 3D y sprites de un cuadro de repetición.
///
/// Usa el mismo modelo 3D que el partido y, si el cuadro guarda un contacto, lo
/// dibuja: los dos jugadores se acercan, chocan con pose de entrada o barrida y
/// se separan. El árbitro entra exactamente una vez, con su malla 3D (nunca
/// como figura 2D además).
#[allow(clippy::too_many_arguments)]
fn replay_figures(
    frame: &ReplayFrame,
    next: Option<&ReplayFrame>,
    mix: f32,
    index: usize,
    home_color: Color,
    away_color: Color,
    home_gk: Color,
    away_gk: Color,
    engine: &MatchEngine,
    ball: Vec2,
) -> (Vec<Figure3D>, Vec<PlayerSprite>) {
    let minute = next
        .map(|next| frame.minute + (next.minute - frame.minute) * mix)
        .unwrap_or(frame.minute);
    // El contacto se registra al chocarse: para dibujar la entrada completa se
    // toma el del cuadro o el del siguiente (los previos lo reciben al armar el
    // clip, ver `card_replay_state`).
    let contact = frame.contact.or_else(|| next.and_then(|next| next.contact));
    // Posiciones y orientaciones interpoladas: el contacto necesita la del rival.
    let spots: Vec<(Vec2, Vec2)> = frame
        .players
        .iter()
        .map(|player| {
            let following = next.and_then(|next| {
                next.players
                    .iter()
                    .find(|other| other.team == player.team && other.number == player.number)
            });
            let position = following
                .map(|other| player.pos.lerp(other.pos, mix))
                .unwrap_or(player.pos);
            let facing = following
                .map(|other| {
                    player
                        .facing
                        .lerp(other.facing, mix)
                        .normalized_or(player.facing)
                })
                .unwrap_or(player.facing);
            (position, facing)
        })
        .collect();
    let mut figures: Vec<Figure3D> = Vec::with_capacity(frame.players.len() + 1);
    let sprites: Vec<PlayerSprite> = frame
        .players
        .iter()
        .enumerate()
        .map(|(player_index, player)| {
            let color = match (player.team, player.keeper) {
                (0, true) => home_gk,
                (0, false) => home_color,
                (_, true) => away_gk,
                (_, false) => away_color,
            };
            let following = next.and_then(|next| {
                next.players
                    .iter()
                    .find(|other| other.team == player.team && other.number == player.number)
            });
            let (mut position, mut facing) = spots[player_index];
            let mut pose = player.pose;
            let mut action_weight = pose_action_weight(pose);
            let mut in_contact = false;
            if let Some(contact) = contact {
                let role = contact.role_of(player.team, player.number);
                if role != 0 {
                    in_contact = true;
                    let age = contact.age_at(minute);
                    let rival = if role == 1 {
                        contact.victim
                    } else {
                        contact.attacker
                    };
                    let rival_pos = frame
                        .players
                        .iter()
                        .position(|other| other.team == rival.team && other.number == rival.number)
                        .map(|other| spots[other].0);
                    let (new_position, new_facing, new_pose, new_weight) =
                        contact_player_pose(&contact, role, age, position, facing, rival_pos);
                    position = new_position;
                    facing = new_facing;
                    pose = new_pose;
                    action_weight = new_weight;
                }
            }
            let context = following
                .map(|other| PoseContext {
                    speed: player.context.speed
                        + (other.context.speed - player.context.speed) * mix,
                    lateral: player.context.lateral
                        + (other.context.lateral - player.context.lateral) * mix,
                    move_dir: player.context.move_dir.lerp(other.context.move_dir, mix),
                    dive_side: player.context.dive_side
                        + (other.context.dive_side - player.context.dive_side) * mix,
                    action: player.context.action
                        + (other.context.action - player.context.action) * mix,
                    ball: player.context.ball.lerp(other.context.ball, mix),
                    close_control: player.context.close_control
                        + (other.context.close_control - player.context.close_control) * mix,
                    dribble_phase: player.context.dribble_phase
                        + (other.context.dribble_phase - player.context.dribble_phase) * mix,
                    ..player.context
                })
                .unwrap_or(player.context);
            let mut context = context;
            if in_contact {
                // La velocidad y la fase del gesto salen del momento del choque.
                let age = contact.map(|contact| contact.age_at(minute)).unwrap_or(0.0);
                context.speed = if age < 0.0 { 6.0 } else { 3.0 };
                context.action = if age < 0.0 {
                    0.0
                } else {
                    (age / 0.7).clamp(0.0, 1.0)
                };
            }
            let phase = index as f32 * 0.26 + player.number as f32 * 0.7;
            let mut rig = rig_from_context(pose, &context, phase, action_weight);
            // Transición entre cuadros: la pose del cuadro siguiente pesa como
            // la interpolación de posiciones, así un cambio de pose
            // (correr → remate) se funde en vez de cortar a 30 cuadros por
            // segundo. Es sólo matemática de rigs: no agrega mallas. En un
            // contacto manda la pose del choque, no la del cuadro guardado.
            if !in_contact {
                if let Some(other) = following {
                    let other_rig = rig_from_context(
                        other.pose,
                        &context,
                        phase + 0.26,
                        pose_action_weight(other.pose),
                    );
                    rig = crate::player_rig::lerp_rig(rig, other_rig, mix * 0.65);
                }
            }
            figures.push(Figure3D::new(
                position,
                facing,
                color,
                crate::player_model::skin_tone(player.number, player_index as u32),
                player.build,
                rig,
            ));
            // El marcador y el radar siguen usando el sprite plano.
            PlayerSprite::new(position, player.number, color).with_facing(facing)
        })
        .collect();
    // Árbitro: una sola figura, con la misma malla y rig 3D que el partido.
    figures.push(replay_referee_figure(
        frame,
        next,
        mix,
        ball,
        referee_shirt_color(engine),
        index as f32 * 0.26,
    ));
    (figures, sprites)
}

#[allow(clippy::too_many_arguments)]
fn render_replay(
    fb: &mut Framebuffer,
    state: &ReplayState,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
    home_gk: Color,
    away_gk: Color,
    engine: &MatchEngine,
    time: f32,
    mut gpu_meshes: Option<&mut Vec<rb_render::gpu::GpuVertex>>,
) {
    render_replay_framed(
        fb,
        state,
        home_name,
        away_name,
        home_color,
        away_color,
        home_gk,
        away_gk,
        engine,
        time,
        gpu_meshes.as_deref_mut(),
        None,
    );
}

/// Igual que [`render_replay`], pero con foco y radio de jugada opcionales:
/// sirve para las capturas de QA que necesitan encuadrar algo puntual (el
/// árbitro) dentro de la repetición.
#[allow(clippy::too_many_arguments)]
fn render_replay_framed(
    fb: &mut Framebuffer,
    state: &ReplayState,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
    home_gk: Color,
    away_gk: Color,
    engine: &MatchEngine,
    time: f32,
    mut gpu_meshes: Option<&mut Vec<rb_render::gpu::GpuVertex>>,
    focus_override: Option<(Vec2, f32)>,
) {
    let Some(frame) = state.frames.get(state.index) else {
        return;
    };
    // Con GPU activa el post y el AA van por shader y pipeline de mallas.
    let gpu_active = gpu_meshes.is_some();
    // Interpolación entre cuadros: la repetición se reproduce a 30 cuadros por
    // segundo sobre una pantalla de 60, así que mezclar el cuadro actual con el
    // siguiente da movimiento continuo en vez de saltos.
    let next = state.frames.get(state.index + 1);
    let mix = if next.is_some() {
        (state.timer * 30.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ball = match next {
        Some(next) => frame.ball.lerp(next.ball, mix),
        None => frame.ball,
    };
    let ball_height = match next {
        Some(next) => frame.ball_height + (next.ball_height - frame.ball_height) * mix,
        None => frame.ball_height,
    };
    let ball_rotation = match next {
        Some(next) => frame.ball_rotation + (next.ball_rotation - frame.ball_rotation) * mix,
        None => frame.ball_rotation,
    };
    let progress = state.progress();
    fb.clear(Color::rgb(18, 70, 34));
    // La cámara se acerca al autor del gol (o al balón si no se conoce).
    let scorer_pos = state.scorer_number.and_then(|number| {
        let current = frame
            .players
            .iter()
            .find(|player| player.team == state.scorer_team && player.number == number)?;
        let next_pos = next
            .and_then(|next| {
                next.players
                    .iter()
                    .find(|player| player.team == state.scorer_team && player.number == number)
            })
            .map(|player| player.pos)
            .unwrap_or(current.pos);
        Some(current.pos.lerp(next_pos, mix))
    });
    // Centro de la jugada: el balón pesa, pero los jugadores que lo rodean
    // arrastran el encuadre. Sin esto la cámara mira el balón y deja al grupo
    // afuera cuando la jugada se dispersa.
    // El goleador pesa un poco en el encuadre, pero manda el grupo.
    let group = replay_focus(&frame.players, ball);
    let focus = focus_override
        .map(|(point, _)| point)
        .unwrap_or_else(|| match scorer_pos {
            Some(scorer) => group.lerp(scorer, 0.20),
            None => group,
        });
    let spread = focus_override
        .map(|(_, spread)| spread)
        .unwrap_or_else(|| replay_spread(&frame.players, focus));
    let camera = rb_render::replay_camera_framed(focus, None, progress, spread);
    // Efectos de cámara de la repetición: DOF suave en el plano corto y estela
    // leve cuando la cámara barre rápido. Se hornean en el framebuffer, así el
    // camino software y el GPU (que sube esta misma textura) quedan iguales.
    let previous_camera = rb_render::replay_camera_framed(
        focus,
        None,
        (progress - 0.02).max(0.0),
        spread,
    );
    let camera_fx = replay_camera_fx(
        &camera,
        &previous_camera,
        focus,
        spread,
        fb.width() as u32,
        fb.height() as u32,
    );
    // Sin árbitro ni banderines 2D: la repetición los dibuja en 3D con el mismo
    // modelo que el partido (una sola representación por elemento).
    draw_match_view_full_without_referee_or_flags(
        fb,
        &camera,
        &StadiumStyle::default(),
        &rb_render::SurfaceStyle::default(),
        Weather::Clear,
        &WeatherStyle::default(),
        time,
    );

    // La repetición usa el mismo modelo 3D que el partido: nada de figuras 2D
    // deformes. El árbitro entra una sola vez, con su malla 3D.
    let (figures, sprites) = replay_figures(
        frame,
        next,
        mix,
        state.index,
        home_color,
        away_color,
        home_gk,
        away_gk,
        engine,
        ball,
    );
    let scene_bounds = {
        let mut scene = Scene3D::new(fb, camera, gpu_meshes.as_deref_mut())
            .with_lighting(rb_render::Lighting::for_weather(engine.weather()))
            .with_surface_wetness(rb_render::surface_for_weather(engine.weather()).wetness());
        scene.figures(&figures);
        // Arcos, red y banderines con el mismo modelo que el partido: las
        // escalas de la repetición coinciden con la escena en vivo.
        add_static_pitch_meshes(&mut scene);
        scene.ball_rotated(ball, ball_height, ball_rotation);
        scene.screen_bounds()
    };
    // Anti-aliasing de borde sólo sobre la escena; el HUD se dibuja después.
    if !gpu_active {
        if let Some((x0, y0, x1, y1)) = scene_bounds {
            apply_edge_aa_in(fb, EDGE_AA, Some((x0 - 2, y0 - 2, x1 + 2, y1 + 2)));
        }
    }
    draw_weather(fb, engine.weather(), &WeatherStyle::default(), time);

    // Post-proceso de la escena (antes del HUD para no tocar texto ni paneles):
    // primero los efectos de cámara y después el grade, el mismo orden que en
    // el shader del camino GPU.
    apply_camera_fx(fb, &camera_fx);
    if !gpu_active {
        apply_post(fb, &PostStyle::default());
    }

    // Marcador: abreviaturas cortas y únicas por equipo. El HUD no tiene ancho
    // para el nombre completo y dos clubes con el mismo prefijo se veían
    // idénticos ("DEPORTIVU DEPORTIVU").
    let (home_label, away_label) =
        rb_ui::match_names(home_name, away_name, rb_ui::SCOREBOARD_NAME_MAX);
    let mut hud = HudState::new(home_label, away_label);
    hud.home_color = home_color;
    hud.away_color = away_color;
    hud.home_score = engine.teams[0].score;
    hud.away_score = engine.teams[1].score;
    let (half, clock) = crate::hud_rules::hud_clock(engine);
    hud.half = half;
    hud.clock_seconds = clock;
    hud.stoppage_seconds = clock_added_time(engine);
    crate::hud_rules::fill_hud(&mut hud, engine);
    // El cartel de evento del HUD se apaga: la repetición ya tiene su propio
    // cartel con goleador y minuto, y el ticker duplicaba el texto encima.
    hud.event = None;
    draw_hud(fb, &hud, &sprites, Some(frame.ball));

    rb_render::draw_replay_badge(
        fb,
        &rb_render::ReplayBadge {
            scorer: &state.scorer,
            team: &state.team_name,
            team_color: state.team_color,
            minute: state.minute,
            angle: rb_render::replay_angle_index(progress),
            speed: rb_render::replay_speed(progress),
            note: &state.note,
            note_color: state.note_color,
        },
        time,
    );
    text::draw_text(
        fb,
        16,
        fb.height() as i32 - 19,
        "Enter para continuar",
        Color::rgb(230, 240, 235),
        1,
    );
}

/// Efectos de cámara para una repetición: DOF con el foco en el grupo y estela
/// según cuánto se desplazó el foco en pantalla entre dos instantes.
fn replay_camera_fx(
    camera: &Camera,
    previous: &Camera,
    focus: Vec2,
    spread: f32,
    width: u32,
    height: u32,
) -> rb_render::CameraFx {
    let viewport = (width.max(1), height.max(1));
    let Some(center) = camera.project(focus, viewport) else {
        return rb_render::CameraFx::OFF;
    };
    if !center.x.is_finite() || !center.y.is_finite() {
        return rb_render::CameraFx::OFF;
    }
    let focus_y = (center.y / height.max(1) as f32).clamp(0.0, 1.0);
    // Cuanto más desparramada la jugada, más alta la banda enfocada.
    let band = (spread / 28.0).clamp(0.10, 0.32);
    // Estela: desplazamiento del foco en pantalla en los últimos 2% del clip.
    // En un corte seco el salto es enorme: ahí no se difumina (sería un
    // fantasma duplicado en vez de una estela).
    let motion = previous
        .project(focus, viewport)
        .map(|before| {
            let dx = center.x - before.x;
            let dy = center.y - before.y;
            let length = (dx * dx + dy * dy).sqrt();
            if length > 160.0 {
                (0.0, 0.0, 0.0)
            } else {
                ((length / 45.0).clamp(0.0, 0.7), dx, dy)
            }
        })
        .unwrap_or((0.0, 0.0, 0.0));
    rb_render::CameraFx::dof(0.55, focus_y, band).with_motion(motion.0, motion.1, motion.2)
}

/// Animación de un festejo traducida al rig 3D del jugador.
fn celebration_gait(anim: &CelebrationAnim, phase: f32, time: f32) -> CelebrationGait {
    CelebrationGait {
        arm_raise: anim.pose.arm_raise,
        arms_wide: anim.arms_wide,
        arms_forward: anim.arms_forward,
        hop: anim.pose.hop,
        lean: anim.pose.lean,
        stride: anim.pose.stride,
        crouch: anim.crouch,
        phase,
        time,
    }
}

/// Festejo de gol: cámara broadcast, goleador en primer plano, compañeros
/// cercanos que se acercan y el resto quieto en su puesto.
#[allow(clippy::too_many_arguments)]
fn render_celebration(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    celebration: &Celebration,
    kits: MatchKitColors,
    camera_height: f32,
    time: f32,
    mut gpu_meshes: Option<&mut Vec<rb_render::gpu::GpuVertex>>,
) {
    let home_color = kits.home;
    let away_color = kits.away;
    let home_gk = kits.home_goalkeeper;
    let away_gk = kits.away_goalkeeper;
    // Con GPU activa el post y el AA van por shader y pipeline de mallas.
    let gpu_active = gpu_meshes.is_some();
    fb.clear(Color::rgb(18, 70, 34));
    let elapsed = celebration.elapsed();
    let plan = &celebration.plan;
    let scorer_number = celebration.scorer_number.unwrap_or(0);
    // Animación del goleador: puede correrse al banderín o deslizarse.
    let scorer_anim = plan.scorer_animation(elapsed, scorer_number);
    let scorer_now = celebration.scorer_pos + scorer_anim.pose.offset;
    let scorer_now = Vec2::new(
        scorer_now.x.clamp(0.0, PITCH_LENGTH),
        scorer_now.y.clamp(0.0, PITCH_WIDTH),
    );
    // Los abrazos acompañan al goleador animado (si se corre al banderín o se
    // desliza, el grupo lo sigue en vez de quedarse en el lugar original).
    let companion_positions = plan.companion_positions_around(elapsed, scorer_now);
    let group = rb_render::group_center(scorer_now, &companion_positions);
    // La cámara de transmisión se funde con la dirigida en medio segundo.
    let base = match_camera(CameraMode::Broadcast, celebration.scorer_pos, camera_height);
    let directed = plan.camera_at(elapsed, scorer_now, group);
    let blend = rb_render::smoothstep(elapsed / 0.45);
    let camera = base.lerp(&directed, blend);
    let shot = plan.shot_at(elapsed).shot;
    // Efectos de cámara del festejo: DOF corto sobre el grupo y una estela
    // apenas perceptible del movimiento orbital.
    let camera_fx = match camera.project(scorer_now, (fb.width() as u32, fb.height() as u32)) {
        Some(center) if center.y.is_finite() => rb_render::CameraFx::dof(
            0.55,
            (center.y / fb.height().max(1) as f32).clamp(0.0, 1.0),
            // Banda ancha: el plano es corto y el goleador ocupa media pantalla;
            // una banda angosta lo desenfocaría a él en vez del fondo.
            0.30,
        )
        .with_motion(0.22, 1.0, 0.0),
        _ => rb_render::CameraFx::OFF,
    };
    let captains = crate::match_wire::team_captains(engine);
    let wetness = rb_render::surface_for_weather(engine.weather()).wetness();
    let wind = rb_render::Wind::for_weather(engine.weather());
    // La tribuna del festejo: marcador en el jumbotrón, ráfaga de flashes al
    // gritar el gol y el viento del clima en banderas y tifo.
    let mut stadium_style = StadiumStyle::default();
    stadium_style.wind = wind.strength;
    stadium_style.camera_flash = (1.0 - elapsed / 2.5).clamp(0.0, 1.0);
    stadium_style.scoreboard = Some(rb_render::Scoreboard::new(
        engine.teams[0].score,
        engine.teams[1].score,
        celebration.minute.round().max(0.0) as u16,
    ));
    // El árbitro va en 3D como en el partido, no como figura 2D.
    draw_match_view_at(fb, &camera, &stadium_style, time);

    // Misma malla 3D que el partido: el festejo no cambia de modelo. El
    // goleador hace su animación, los compañeros cercanos corren a abrazarlo
    // y el resto del equipo sigue en su puesto; el rival queda con la pose de
    // la jugada.
    let mut figures: Vec<Figure3D> = Vec::with_capacity(22);
    let mut index = 0usize;
    for (team_index, team) in engine.teams.iter().enumerate() {
        for player in team.players.iter() {
            if !player.on_pitch || player.sent_off {
                continue;
            }
            let kit = match (team_index, player.is_goalkeeper()) {
                (0, true) => home_gk,
                (0, false) => home_color,
                (_, true) => away_gk,
                (_, false) => away_color,
            };
            let wear = kits.wear(team_index, player.is_goalkeeper());
            // Posición y pose reales en la jugada (el cuadro guardado antes de
            // que el motor reacomode para el saque de centro).
            let play_spot = celebration
                .frame
                .players
                .iter()
                .find(|spot| spot.team == team_index && spot.number == player.number);
            let play_pos = play_spot.map(|spot| spot.pos).unwrap_or(player.pos);
            let play_facing = play_spot.map(|spot| spot.facing).unwrap_or(player.facing);
            let play_pose = play_spot
                .map(|spot| spot.pose)
                .unwrap_or_else(|| player.pose());
            let context = PoseContext::from_player(player, celebration.frame.ball);
            let mut build = crate::player_model::PlayerBuild::for_player(
                player.number,
                player.attributes.physical,
                player.attributes.pace,
                player.is_goalkeeper(),
            );
            // El equipo que festeja sonríe; el rival que acaba de recibir el gol
            // muestra el gesto de la derrota (ceño fruncido, boca apretada) en
            // vez de la cara de cansancio.
            build.expression = if team_index == celebration.team_index {
                crate::player_model::Expression::Goal
            } else {
                crate::player_model::Expression::Error
            };
            // Parpadeo determinista: mismo reloj y dorsal dan el mismo cuadro.
            build.blink = crate::player_model::blink_at(
                elapsed + player.number as f32 * 0.11,
                player.number as u32 + team_index as u32 * 101,
            );
            build.name = crate::player_model::ShirtName::new(&player.short_name);
            build.captain = captains[team_index] == Some(player.player_id);
            build.patch = true;
            let (bandage, ankle_tape) =
                crate::match_wire::wear_accessories(player.number, team_index, player.injury > 0);
            build.bandage = bandage;
            build.ankle_tape = ankle_tape;
            let (dirt, sweat) = crate::match_wire::wear_marks(player, wetness);
            build.dirt = dirt;
            build.sweat = sweat;
            let (position, facing, rig) = if team_index == celebration.team_index {
                let companion = plan
                    .companions
                    .iter()
                    .position(|run| run.number == player.number);
                let is_scorer =
                    companion.is_none() && celebration.scorer_number == Some(player.number);
                let (position, anim) = if is_scorer {
                    (scorer_now, scorer_anim)
                } else if let Some(slot) = companion {
                    let run = plan.companions[slot];
                    (
                        run.position_toward(elapsed, scorer_now, plan.scorer),
                        rb_render::companion_animation(&run, elapsed, slot as u32),
                    )
                } else {
                    // No estaba cerca: se queda en su puesto y acompaña de lejos.
                    (
                        play_pos,
                        rb_render::idle_animation(elapsed, player.number as u32),
                    )
                };
                // En el primer plano el goleador mira a cámara; el resto mira
                // al goleador.
                let facing = if is_scorer && shot == CelebrationShot::ScorerCloseUp {
                    Vec2::new(camera.eye.x - position.x, camera.eye.y - position.y)
                        .normalized_or(anim.pose.facing)
                } else if is_scorer || companion.is_some() {
                    anim.pose.facing
                } else {
                    (celebration.scorer_pos - position).normalized_or(play_facing)
                };
                // El ciclo de piernas avanza con el reloj y el dorsal desfasa
                // a cada jugador: el grupo no corre al unísono.
                let phase = elapsed * 9.0 + player.number as f32 * 0.9;
                let motion = celebration_gait(&anim, phase, elapsed + player.number as f32 * 0.17);
                let rig = celebration_rig(&motion, player.is_goalkeeper());
                (position, facing, rig)
            } else {
                let action_weight = if matches!(
                    play_pose,
                    rb_sim::PlayerPose::Kick
                        | rb_sim::PlayerPose::Header
                        | rb_sim::PlayerPose::Slide
                        | rb_sim::PlayerPose::Dive
                ) {
                    1.0
                } else {
                    0.0
                };
                let phase = (time * 8.0 + player.number as f32 * 0.7) % std::f32::consts::TAU;
                let rig = rig_from_context(play_pose, &context, phase, action_weight);
                (play_pos, play_facing, rig)
            };
            figures.push(
                Figure3D::new(
                    position,
                    facing,
                    kit,
                    crate::player_model::skin_tone(player.number, index as u32),
                    build,
                    rig,
                )
                .with_wear(wear),
            );
            index += 1;
        }
    }
    // Árbitro con la misma malla 3D que el partido, trotando cerca de la jugada.
    let (referee_pos, referee_facing) = (
        celebration.frame.referee.pos,
        celebration.frame.referee.facing,
    );
    figures.push(running_referee_figure(
        referee_pos,
        referee_facing,
        celebration.frame.ball,
        referee_shirt_color(engine),
        elapsed * 6.0,
    ));
    let scene_bounds = {
        let mut scene = Scene3D::new(fb, camera, gpu_meshes.as_deref_mut())
            .with_lighting(rb_render::Lighting::for_weather(engine.weather()))
            .with_surface_wetness(rb_render::surface_for_weather(engine.weather()).wetness());
        scene.figures(&figures);
        // Arcos y banderines con el mismo modelo y escala que el partido, y la
        // red del arco donde entró el gol oscilando con el festejo: la misma
        // reacción elástica del dibujo 2D aplicada a los vértices de la malla 3D.
        let net_side = if celebration.frame.ball.x < PITCH_LENGTH * 0.5 {
            0
        } else {
            1
        };
        add_static_pitch_meshes_with_wind(
            &mut scene,
            Some((net_side, rb_render::pitch::NetReaction::new(1.0, elapsed))),
            wind,
            elapsed,
        );
        scene.ball(celebration.frame.ball, celebration.frame.ball_height);
        scene.screen_bounds()
    };
    if !gpu_active {
        if let Some((x0, y0, x1, y1)) = scene_bounds {
            apply_edge_aa_in(fb, EDGE_AA, Some((x0 - 2, y0 - 2, x1 + 2, y1 + 2)));
        }
    }
    draw_weather(fb, engine.weather(), &WeatherStyle::default(), time);
    apply_camera_fx(fb, &camera_fx);
    if !gpu_active {
        apply_post(fb, &PostStyle::default());
    }

    // Confeti y humo de bengalas del festejo: deterministas en el tiempo y
    // después del post para que los colores no se apaguen con el grado.
    let celebration_colors = [
        home_color,
        away_color,
        Color::WHITE,
        Color::rgb(240, 200, 64),
    ];
    rb_render::draw_confetti(fb, elapsed, 0.9, &celebration_colors);
    rb_render::draw_flare_smoke(fb, elapsed, 0.8, celebration.color);

    rb_render::draw_celebration_overlay(
        fb,
        &celebration.team_name,
        celebration.color,
        &celebration.scorer,
        celebration.minute,
        elapsed,
    );
    // Etiqueta de la situación: primer gol, empate, agónico, en contra,
    // arquero o penal.
    rb_render::draw_celebration_tag(fb, plan.label(), celebration.color, elapsed);
    // Flash de gol al entrar el festejo.
    rb_render::draw_goal_flash(fb, elapsed, 0.5, Color::WHITE);
    // Fundido de entrada y salida: el festejo aparece y se va sin cortes.
    let fade = plan.fade(elapsed);
    if fade > 0.001 {
        fb.blend_rect(
            0,
            0,
            fb.width() as i32,
            fb.height() as i32,
            Color::BLACK,
            fade,
        );
    }
}

/// Pestañas del resumen final del partido.
const SUMMARY_TABS: [&str; 4] = ["GENERAL", "VALORACIONES", "GOLES Y ASIST.", "ESTADÍSTICAS"];

/// Resumen final con pestañas: general, valoraciones de todos los jugadores,
/// goles y asistencias, y estadísticas detalladas.
///
/// Todo se dibuja dentro del panel y con las líneas recortadas al ancho
/// disponible: ningún texto se sale de pantalla, ni en ventanas chicas.
#[allow(clippy::too_many_arguments)]
fn draw_match_summary(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
    theme: &Theme,
    tab: usize,
) {
    draw_background(fb, theme);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let panel_w = (width as f32 * 0.82) as i32;
    let panel_h = (height as f32 * 0.84) as i32;
    let panel_x = (width - panel_w) / 2;
    let panel_y = (height - panel_h) / 2;
    draw_panel(fb, theme, panel_x, panel_y, panel_w, panel_h);

    let title = "FIN DEL PARTIDO";
    text::draw_text(
        fb,
        panel_x + (panel_w - text::text_width(title, 4)) / 2,
        panel_y + 18,
        title,
        theme.accent,
        4,
    );
    let score = format!(
        "{}  {} - {}  {}",
        home_name, engine.teams[0].score, engine.teams[1].score, away_name
    );
    let score = text::truncate(&score, panel_w - 260, 3);
    text::draw_text(
        fb,
        panel_x + (panel_w - text::text_width(&score, 3)) / 2,
        panel_y + 60,
        &score,
        theme.text,
        3,
    );
    if let (Some(home_pen), Some(away_pen)) =
        (engine.score.home_penalties, engine.score.away_penalties)
    {
        let line = format!("Penales: {home_pen} - {away_pen}");
        text::draw_text(
            fb,
            panel_x + (panel_w - text::text_width(&line, 1)) / 2,
            panel_y + 90,
            &line,
            theme.accent,
            1,
        );
    }
    rb_render::draw_team_crest(
        fb,
        panel_x + 40,
        panel_y + 50,
        52,
        home_name,
        home_color,
        Color::WHITE,
    );
    rb_render::draw_team_crest(
        fb,
        panel_x + panel_w - 92,
        panel_y + 50,
        52,
        away_name,
        away_color,
        Color::WHITE,
    );
    fb.fill_rect(panel_x + 40, panel_y + 108, panel_w - 80, 2, home_color);
    fb.fill_rect(panel_x + 40, panel_y + 110, panel_w - 80, 2, away_color);

    // Pestañas: la activa se resalta y las demás quedan como texto.
    let tab = tab.min(SUMMARY_TABS.len() - 1);
    let tab_y = panel_y + 122;
    let tabs_w = panel_w - 80;
    let tab_w = tabs_w / SUMMARY_TABS.len() as i32;
    for (index, label) in SUMMARY_TABS.iter().enumerate() {
        let x = panel_x + 40 + index as i32 * tab_w;
        let active = index == tab;
        if active {
            fb.fill_rounded_rect(x, tab_y, tab_w - 6, 24, 5, theme.accent.shade(0.25));
        }
        text::draw_text(
            fb,
            x + 10,
            tab_y + 8,
            label,
            if active { theme.accent } else { theme.dim },
            1,
        );
    }
    fb.fill_rect(panel_x + 40, tab_y + 28, tabs_w, 1, theme.panel_border);

    let x = panel_x + 48;
    let w = panel_w - 96;
    let top = tab_y + 40;
    let bottom = panel_y + panel_h - 44;
    match tab {
        0 => draw_summary_general(fb, engine, theme, x, top, w, bottom, home_color, away_color),
        1 => draw_summary_ratings(
            fb, engine, theme, x, top, w, bottom, home_name, away_name, home_color, away_color,
        ),
        2 => draw_summary_goals(fb, engine, theme, x, top, w, bottom, home_color, away_color),
        3 => draw_summary_stats(
            fb, engine, theme, x, top, w, bottom, home_name, away_name, home_color, away_color,
        ),
        _ => {}
    }

    let hint = format!(
        "Pestaña {}/{} · Q/E o ←/→ cambian · Enter para salir",
        tab + 1,
        SUMMARY_TABS.len()
    );
    text::draw_text(
        fb,
        panel_x + (panel_w - text::text_width(&hint, 1)) / 2,
        panel_y + panel_h - 28,
        &hint,
        theme.accent,
        1,
    );
}

/// Dibuja una línea de texto recortada al ancho disponible y devuelve lo que
/// se dibujó (los tests verifican que nunca se sale del ancho).
fn summary_line(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    value: &str,
    color: Color,
    scale: i32,
) -> String {
    let line = text::truncate(value, w.max(1), scale);
    text::draw_text(fb, x, y, &line, color, scale);
    line
}

/// Nombre de jugador en una columna fija de `width` caracteres.
///
/// La fuente del juego es monoespaciada: recortar y rellenar el nombre mantiene
/// alineadas las columnas de nota y aporte de las listas del resumen (si no, un
/// nombre largo corre el número y la nota de su fila).
fn summary_name_column(name: &str, width: usize) -> String {
    let mut out: String = name.chars().take(width).collect();
    for _ in out.chars().count()..width {
        out.push(' ');
    }
    out
}

/// Fila de estadística del resumen: etiqueta a la izquierda y un valor por
/// equipo a cada lado del centro.
fn summary_stat_row(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    label: &str,
    home: &str,
    away: &str,
) {
    let center = x + w / 2;
    summary_line(fb, x, y + 3, w / 2 - 80, label, theme.dim, 1);
    let home = text::truncate(home, w / 2 - 20, 2);
    let away = text::truncate(away, w / 2 - 20, 2);
    text::draw_text(
        fb,
        center - 12 - text::text_width(&home, 2),
        y,
        &home,
        theme.text,
        2,
    );
    text::draw_text(fb, center + 12, y, &away, theme.text, 2);
}

/// Pestaña General: marcador ya dibujado arriba, panorama del partido y MVP.
fn draw_summary_general(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    bottom: i32,
    _home_color: Color,
    _away_color: Color,
) {
    let stats = engine.stats();
    let possession = stats.possession_percent();
    let rows: Vec<(&str, String, String)> = vec![
        (
            "Posesión",
            format!("{:.0}%", possession[0]),
            format!("{:.0}%", possession[1]),
        ),
        (
            "Remates",
            stats.shots[0].to_string(),
            stats.shots[1].to_string(),
        ),
        (
            "Al arco",
            stats.shots_on_target[0].to_string(),
            stats.shots_on_target[1].to_string(),
        ),
        (
            "Córners",
            stats.corners[0].to_string(),
            stats.corners[1].to_string(),
        ),
        (
            "Faltas",
            stats.fouls[0].to_string(),
            stats.fouls[1].to_string(),
        ),
        // Amarillas y rojas en dos líneas: la tarjeta combinada no se leía de
        // un vistazo y el usuario pidió verlas separadas.
        (
            "Amarillas",
            stats.yellow_cards[0].to_string(),
            stats.yellow_cards[1].to_string(),
        ),
        (
            "Rojas",
            stats.red_cards[0].to_string(),
            stats.red_cards[1].to_string(),
        ),
        (
            "Cambios",
            engine.teams[0].subs_used.to_string(),
            engine.teams[1].subs_used.to_string(),
        ),
    ];
    let mut row_y = y;
    for (label, home, away) in rows {
        if row_y + 20 > bottom {
            break;
        }
        summary_stat_row(fb, theme, x, row_y, w, label, &home, &away);
        row_y += 30;
    }

    // MVP de cada equipo con su calificación y aporte.
    row_y += 4;
    let ratings = engine.player_ratings();
    for (team_index, team) in engine.teams.iter().enumerate() {
        if row_y + 14 > bottom {
            break;
        }
        let best = ratings
            .iter()
            .filter(|rating| rating.team == team.team_id)
            .max_by(|a, b| {
                a.rating
                    .partial_cmp(&b.rating)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.number.cmp(&b.number))
            });
        if let Some(best) = best {
            let line = format!(
                "MVP {}: #{} {} · {:.1} · {} goles · {} asistencias",
                if team_index == 0 {
                    "local"
                } else {
                    "visitante"
                },
                best.number,
                best.name,
                best.rating,
                best.goals,
                best.assists
            );
            summary_line(fb, x, row_y, w, &line, theme.accent, 1);
            row_y += 18;
        }
    }
}

/// ¿La valoración entra al resumen del partido?
///
/// El motor ya descarta a los suplentes que no ingresaron. Además, un jugador
/// que sumó menos de 10 minutos sólo se muestra si fue determinante (gol,
/// asistencia, atajadas o una nota alta): un cambio de dos minutos sin aporte
/// no merece una fila.
fn summary_rating_relevant(rating: &rb_sim::PlayerRating) -> bool {
    rating.minutes >= 10.0
        || rating.goals > 0
        || rating.assists > 0
        || rating.saves > 0
        || rating.rating >= 7.5
}

/// Pestaña Valoraciones: todos los jugadores que jugaron, uno al lado del otro.
fn draw_summary_ratings(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    bottom: i32,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
) {
    let ratings = engine.player_ratings();
    let column_w = (w - 24) / 2;
    for team in 0..2 {
        let cx = x + team as i32 * (column_w + 24);
        let color = if team == 0 { home_color } else { away_color };
        let name = if team == 0 { home_name } else { away_name };
        summary_line(fb, cx, y, column_w, &name.to_uppercase(), color, 1);
        fb.fill_rect(cx, y + 12, column_w, 1, color);
        let mut list: Vec<_> = ratings
            .iter()
            .filter(|rating| rating.team == engine.teams[team].team_id)
            .filter(|rating| summary_rating_relevant(rating))
            .collect();
        list.sort_by(|a, b| {
            b.rating
                .partial_cmp(&a.rating)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.number.cmp(&b.number))
        });
        let mut row_y = y + 20;
        for rating in list {
            if row_y + 12 > bottom {
                break;
            }
            let line = format!(
                "#{:>2} {} {:>4.1} {:>3.0}' {}G {}A",
                rating.number,
                summary_name_column(&rating.name, 16),
                rating.rating,
                rating.minutes,
                rating.goals,
                rating.assists
            );
            let tone = if rating.rating >= 7.5 {
                GOLD
            } else if rating.rating < 5.5 {
                Color::rgb(230, 90, 80)
            } else {
                theme.text
            };
            summary_line(fb, cx, row_y, column_w, &line, tone, 1);
            row_y += 14;
        }
    }
}

/// Pestaña Goles y asistencias: cronología de goles y aporte individual.
fn draw_summary_goals(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    bottom: i32,
    home_color: Color,
    away_color: Color,
) {
    let mut row_y = y;
    text::draw_text(fb, x, row_y, "GOLES", theme.accent, 1);
    row_y += 16;
    for event in engine.events() {
        if let rb_sim::MatchEventKind::Goal {
            team,
            scorer,
            own_goal,
        } = &event.kind
        {
            if row_y + 12 > bottom {
                break;
            }
            let team_index = engine
                .teams
                .iter()
                .position(|t| t.team_id == *team)
                .unwrap_or(0);
            let name = scorer
                .and_then(|id| {
                    engine
                        .teams
                        .iter()
                        .flat_map(|t| t.players.iter())
                        .find(|p| p.player_id == id)
                })
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "?".into());
            let suffix = if *own_goal { " (en propia puerta)" } else { "" };
            let line = format!(
                "{:.0}'  {}  {}{}",
                event.minute, engine.teams[team_index].short_name, name, suffix
            );
            let color = if team_index == 0 {
                home_color
            } else {
                away_color
            };
            summary_line(fb, x, row_y, w, &line, color, 1);
            row_y += 14;
        }
    }

    // Aporte individual: goleadores y asistentes desde las valoraciones.
    let ratings = engine.player_ratings();
    for (title, goals) in [("GOLEADORES", true), ("ASISTENCIAS", false)] {
        let mut list: Vec<_> = ratings
            .iter()
            .filter(|rating| {
                if goals {
                    rating.goals > 0
                } else {
                    rating.assists > 0
                }
            })
            .collect();
        list.sort_by(|a, b| {
            let value = |rating: &rb_sim::PlayerRating| {
                if goals {
                    rating.goals
                } else {
                    rating.assists
                }
            };
            value(b).cmp(&value(a)).then(a.number.cmp(&b.number))
        });
        row_y += 8;
        if row_y + 14 > bottom {
            break;
        }
        text::draw_text(fb, x, row_y, title, theme.accent, 1);
        row_y += 16;
        for rating in list {
            if row_y + 12 > bottom {
                break;
            }
            let count = if goals { rating.goals } else { rating.assists };
            let line = format!(
                "#{:>2} {} {}  {}",
                rating.number,
                summary_name_column(&rating.name, 16),
                count,
                engine
                    .teams
                    .iter()
                    .find(|t| t.team_id == rating.team)
                    .map(|t| t.short_name.clone())
                    .unwrap_or_default()
            );
            summary_line(fb, x, row_y, w, &line, theme.text, 1);
            row_y += 14;
        }
    }
}

/// Pestaña Estadísticas detalladas: números del motor, precisión real de
/// pases y reparto de la posesión por tercios del campo.
fn draw_summary_stats(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    bottom: i32,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
) {
    let stats = engine.stats();
    summary_line(
        fb,
        x,
        y,
        w / 2 - 20,
        &home_name.to_uppercase(),
        home_color,
        1,
    );
    let away = away_name.to_uppercase();
    summary_line(
        fb,
        x + w - text::text_width(&away, 1).min(w / 2),
        y,
        w / 2,
        &away,
        away_color,
        1,
    );
    let mut row_y = y + 18;
    let accuracy = stats.pass_accuracy();
    let mut rows: Vec<(&str, String, String)> = vec![
        (
            "Posesión",
            format!("{:.0}%", stats.possession_percent()[0]),
            format!("{:.0}%", stats.possession_percent()[1]),
        ),
        (
            "Precisión de pases",
            format!("{:.0}%", accuracy[0]),
            format!("{:.0}%", accuracy[1]),
        ),
        (
            "Pases (completos/total)",
            format!("{}/{}", stats.passes_completed[0], stats.passes[0]),
            format!("{}/{}", stats.passes_completed[1], stats.passes[1]),
        ),
        (
            "Remates",
            stats.shots[0].to_string(),
            stats.shots[1].to_string(),
        ),
        (
            "Al arco",
            stats.shots_on_target[0].to_string(),
            stats.shots_on_target[1].to_string(),
        ),
        (
            "Atajadas",
            stats.saves[0].to_string(),
            stats.saves[1].to_string(),
        ),
        (
            "Córners",
            stats.corners[0].to_string(),
            stats.corners[1].to_string(),
        ),
        (
            "Faltas",
            stats.fouls[0].to_string(),
            stats.fouls[1].to_string(),
        ),
        (
            "Amarillas",
            stats.yellow_cards[0].to_string(),
            stats.yellow_cards[1].to_string(),
        ),
        (
            "Rojas",
            stats.red_cards[0].to_string(),
            stats.red_cards[1].to_string(),
        ),
        (
            "Offsides",
            stats.offsides[0].to_string(),
            stats.offsides[1].to_string(),
        ),
        (
            "Quites",
            stats.tackles[0].to_string(),
            stats.tackles[1].to_string(),
        ),
        (
            "Duelos ganados",
            stats.duels_won[0].to_string(),
            stats.duels_won[1].to_string(),
        ),
        (
            "Recuperaciones",
            stats.recoveries[0].to_string(),
            stats.recoveries[1].to_string(),
        ),
        (
            "Presión alta",
            stats.high_recoveries[0].to_string(),
            stats.high_recoveries[1].to_string(),
        ),
    ];
    // Reparto de la posesión por tercios del campo (propio/medio/rival).
    let thirds = |team: usize| {
        let values = stats.third_time[team];
        let total: f32 = values.iter().sum();
        let total = if total > 0.0 { total } else { 1.0 };
        format!(
            "{:.0}/{:.0}/{:.0}%",
            values[0] / total * 100.0,
            values[1] / total * 100.0,
            values[2] / total * 100.0
        )
    };
    rows.push(("Tercios propio/medio/rival", thirds(0), thirds(1)));
    for (label, home, away) in rows {
        if row_y + 20 > bottom {
            break;
        }
        summary_stat_row(fb, theme, x, row_y, w, label, &home, &away);
        row_y += 22;
    }
}

#[allow(clippy::too_many_arguments)]
fn render_shootout(
    fb: &mut Framebuffer,
    info: &rb_sim::ShootoutInfo,
    engine: &MatchEngine,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
    home_gk: Color,
    away_gk: Color,
    aim: Vec2,
    dive: Vec2,
    human_team: Option<usize>,
    profile: ControlProfile,
    animator: &mut PoseAnimator,
    dt: f32,
    mut gpu_meshes: Option<&mut Vec<rb_render::gpu::GpuVertex>>,
) {
    // Con GPU activa el post y el AA van por shader y pipeline de mallas.
    let gpu_active = gpu_meshes.is_some();
    fb.clear(Color::rgb(18, 70, 34));
    // Cámara baja detrás del pateador: entran el jugador completo, el arco y el
    // arquero en un plano de penal de transmisión.
    let camera = Camera::new(
        rb_render::Vec3::new(85.0, 33.0, 2.6),
        rb_render::Vec3::new(103.0, 34.0, 1.5),
        42f32.to_radians(),
    );
    // El árbitro se dibuja en 3D con la malla del partido, no como figura 2D.
    draw_match_view_at(fb, &camera, &StadiumStyle::default(), 0.0);

    let shooting_team = info.team_turn;
    let shooter_kit = if shooting_team == 0 {
        home_color
    } else {
        away_color
    };
    let keeper_kit = if shooting_team == 0 { away_gk } else { home_gk };
    // Poses de la tanda derivadas del estado real del penal: el pateador carga
    // el remate y el arquero vuela hacia el palo elegido.
    let shooter_sim_pose = if info.power > 0.05 || info.result.is_some() {
        rb_sim::PlayerPose::Kick
    } else {
        rb_sim::PlayerPose::Idle
    };
    let shooter_context = PoseContext {
        speed: info.power * 4.0,
        max_speed: 8.0,
        // Fase del remate: cargando la pierna va atrás; resuelto el penal,
        // sigue el follow-through. `action` es el tiempo restante (1 = inicio).
        action: 1.0
            - if info.result.is_some() {
                0.55
            } else {
                0.10 * info.power.clamp(0.0, 1.0)
            },
        ..PoseContext::default()
    };
    let shooter_pose = animator.sample(0xFFFF_0001, shooter_sim_pose, shooter_context, dt);
    let shooter_rig = animator.sample_rig(0xFFFF_0001, shooter_sim_pose, shooter_context, dt);
    let dive_amount = dive.length().clamp(0.0, 1.0);
    let keeper_sim_pose = if dive_amount > 0.1 {
        rb_sim::PlayerPose::Dive
    } else {
        rb_sim::PlayerPose::Idle
    };
    let keeper_context = PoseContext {
        speed: dive_amount * 6.0,
        max_speed: 8.0,
        dive_side: dive.y.clamp(-1.0, 1.0),
        // La estirada llega a su máxima apertura con la fase media.
        action: 1.0 - 0.4 * dive_amount,
        keeper: true,
        ..PoseContext::default()
    };
    let keeper_pose = animator.sample(0xFFFF_0002, keeper_sim_pose, keeper_context, dt);
    let keeper_rig = animator.sample_rig(0xFFFF_0002, keeper_sim_pose, keeper_context, dt);
    let shooter = apply_pose(
        PlayerSprite::new(Vec2::new(94.0, 34.0), 10, shooter_kit).with_facing(Vec2::new(1.0, 0.0)),
        shooter_pose,
    );
    let keeper = apply_pose(
        PlayerSprite::new(Vec2::new(104.3, 34.0 + dive.y * 1.6), 1, keeper_kit)
            .with_facing(Vec2::new(-1.0, 0.0)),
        keeper_pose,
    );
    // Jugadores 3D en la tanda, con el mismo modelo y camino que el partido.
    let mut figures: Vec<Figure3D> = Vec::with_capacity(2);
    for (sprite, _pose, rig, mut build) in [
        (
            shooter,
            shooter_pose,
            shooter_rig,
            crate::player_model::PlayerBuild::for_player(10, 62, 70, false),
        ),
        (
            keeper,
            keeper_pose,
            keeper_rig,
            crate::player_model::PlayerBuild::for_player(1, 58, 52, true),
        ),
    ] {
        // La tanda también muestra la indumentaria completa: nombre, brazalete
        // del ejecutor y guantes del arquero.
        build.name = crate::player_model::ShirtName::new(if build.keeper {
            "CABRAL"
        } else {
            "SOSA"
        });
        build.captain = !build.keeper;
        build.patch = true;
        build.ankle_tape = !build.keeper;
        build.sweat = 0.35;
        build.dirt = 0.15;
        figures.push(Figure3D::new(
            sprite.position,
            sprite.facing,
            sprite.kit,
            rb_render::DEFAULT_SKIN_TONE,
            build,
            rig,
        ));
    }
    // Árbitro de la tanda con la misma malla 3D que el partido.
    let (referee_pos, referee_facing) = engine.referee_position();
    figures.push(running_referee_figure(
        referee_pos,
        referee_facing,
        engine.ball.pos,
        referee_shirt_color(engine),
        info.round as f32 * 1.7,
    ));
    let scene_bounds = {
        let mut scene = Scene3D::new(fb, camera, gpu_meshes.as_deref_mut());
        scene.figures(&figures);
        // Arcos y banderines con el mismo modelo y escala que el partido.
        add_static_pitch_meshes(&mut scene);
        // Balón quieto en el punto del penal, con la misma esfera 3D.
        scene.ball(Vec2::new(94.6, 34.0), 0.0);
        scene.screen_bounds()
    };
    if !gpu_active {
        if let Some((x0, y0, x1, y1)) = scene_bounds {
            apply_edge_aa_in(fb, EDGE_AA, Some((x0 - 2, y0 - 2, x1 + 2, y1 + 2)));
        }
    }

    // Mira sobre el arco.
    let viewport = (fb.width() as u32, fb.height() as u32);
    let target = Vec2::new(105.0, (34.0 + aim.y * 3.2).clamp(29.0, 39.0));
    if let Some(projected) = camera.project(target, viewport) {
        let color = Color::rgb(255, 220, 60);
        let (px, py) = (projected.x as i32, projected.y as i32);
        fb.draw_circle(px, py, 14, color);
        fb.draw_line(px - 20, py, px + 20, py, color);
        fb.draw_line(px, py - 20, px, py + 20, color);
    }

    // Post-proceso de la escena, antes del marcador en texto. Con GPU lo hace
    // el shader al presentar.
    if !gpu_active {
        apply_post(fb, &PostStyle::default());
    }

    let score = format!(
        "{}  {} - {}  {}",
        home_name, info.goals[0], info.goals[1], away_name
    );
    text::draw_text(fb, 20, 20, &score, Color::WHITE, 2);
    text::draw_text(
        fb,
        20,
        48,
        &format!(
            "Tanda de penales · ronda {} · patea: {} · arquero: {}",
            info.round, info.shooter_name, info.goalkeeper_name
        ),
        Color::rgb(200, 220, 210),
        1,
    );
    let human_defending = human_team
        .map(|team| team != info.team_turn)
        .unwrap_or(false);
    let instruction: String = match info.result {
        Some(rb_sim::ShootoutResult::Goal) => "¡GOL!".into(),
        Some(rb_sim::ShootoutResult::Saved) => "¡Atajada!".into(),
        Some(rb_sim::ShootoutResult::Missed) => "Afuera.".into(),
        // Las flechas apuntan en ambos perfiles; el remate usa la tecla del
        // perfil activo (PES por defecto).
        None if info.waiting_human => format!(
            "flechas apuntar · {} cargar y soltar para patear",
            profile.key_shoot_label()
        ),
        None if human_defending => format!(
            "Arquero: A/D elegir palo · W centrar · {} volar",
            profile.key_shoot_label()
        ),
        None => "Penal del rival...".into(),
    };
    text::draw_text(fb, 20, 72, &instruction, Color::rgb(255, 230, 60), 2);
}

/// Cámara de las tiras de QA: vista lateral cercana de una fila de jugadores.
fn rig_strip_camera() -> Camera {
    Camera::new(
        rb_render::Vec3::new(PITCH_LENGTH * 0.5, -2.0, 1.6),
        rb_render::Vec3::new(PITCH_LENGTH * 0.5, 10.0, 0.9),
        14f32.to_radians(),
    )
}

/// Fondo de una tira de QA: cancha, estadio y rótulo de la fila.
fn rig_strip_background(label: &str) -> Framebuffer {
    let mut fb = Framebuffer::new(1280, 360);
    rb_render::draw_match_view_at(&mut fb, &rig_strip_camera(), &StadiumStyle::default(), 0.0);
    text::draw_text(&mut fb, 16, 16, label, Color::rgb(240, 240, 220), 2);
    fb
}

/// Dibuja una fila de rigs de jugador sobre la cancha (QA visual de animación).
/// `yaw` orienta el modelo: 0 lo mira de perfil (marcha) y ±90° de frente
/// (estiradas y barridas, que se abren al costado).
fn draw_rig_row(
    fb: &mut Framebuffer,
    camera: &Camera,
    rigs: &[(
        crate::player_rig::PlayerRig,
        Color,
        crate::player_model::PlayerBuild,
    )],
    yaw: f32,
) {
    draw_rig_row_at(fb, camera, rigs, yaw, 1.6, 10.0);
}

/// Igual que [`draw_rig_row`] con separación entre columnas y distancia a la
/// cámara configurables: las tiras con más columnas se abren más y las filas
/// múltiples se separan en profundidad.
fn draw_rig_row_at(
    fb: &mut Framebuffer,
    camera: &Camera,
    rigs: &[(
        crate::player_rig::PlayerRig,
        Color,
        crate::player_model::PlayerBuild,
    )],
    yaw: f32,
    spacing: f32,
    depth_y: f32,
) {
    let mut depth = rb_render::DepthBuffer::new(fb.width(), fb.height());
    let half = (rigs.len() as f32 - 1.0) * 0.5;
    for (column, (rig, color, build)) in rigs.iter().enumerate() {
        let mesh = crate::player_model::player_mesh(
            rig,
            *color,
            rb_render::DEFAULT_SKIN_TONE,
            build,
            crate::player_model::PlayerDetail::High,
        );
        let transform = rb_render::Transform3::new(
            rb_render::Vec3::new(
                PITCH_LENGTH * 0.5 + (column as f32 - half) * spacing,
                depth_y,
                0.0,
            ),
            yaw,
            1.0,
        );
        rb_render::draw_mesh(
            fb,
            &mut depth,
            camera,
            &mesh,
            &transform,
            &rb_render::Lighting::default(),
        );
    }
}

/// Avanza los animadores de un partido sin dibujar: las capturas estáticas
/// muestran la zancada asentada en vez de la pose del primer cuadro.
fn warm_up_animator(animator: &mut PoseAnimator, engine: &MatchEngine, frames: u32) {
    let dt = 1.0 / 60.0;
    for _ in 0..frames {
        for team in engine.teams.iter() {
            for player in team.players.iter() {
                if player.on_pitch && !player.sent_off {
                    let context = PoseContext::from_player(player, engine.ball.pos);
                    let pose = player.pose();
                    animator.sample(player.player_id.0, pose, context, dt);
                    animator.sample_rig(player.player_id.0, pose, context, dt);
                }
            }
        }
    }
    warm_up_referee(animator, engine, frames);
}

/// Historial de trote sintético del árbitro para las capturas: alimenta el
/// animador con cuadros previos que llegan a su posición actual, así la pose
/// sale asentada. En el juego la velocidad sale del desplazamiento real de la
/// simulación, no de este historial.
fn warm_up_referee(animator: &mut PoseAnimator, engine: &MatchEngine, frames: u32) {
    let dt = 1.0 / 60.0;
    let (position, facing) = engine.referee_position();
    let facing = facing.normalized_or(Vec2::X);
    let speed = 3.2;
    for step in (0..frames).rev() {
        let behind = position - facing * (speed * dt * (step as f32 + 1.0));
        animator.sample_referee(behind, facing, engine.ball.pos, dt, 1.0);
    }
    animator.sample_referee(position, facing, engine.ball.pos, dt, 1.0);
}

thread_local! {
    /// Color de árbitro fijado a mano desde la pantalla de equipaciones.
    ///
    /// El motor elige el quinto color contra los kits en cancha y no expone un
    /// setter: cuando el jugador fuerza uno, la app lo superpone acá y tanto la
    /// malla 3D como la figura 2D lo consultan.
    static REFEREE_OVERRIDE: std::cell::Cell<Option<Color>> =
        const { std::cell::Cell::new(None) };
}

/// Fija (o limpia) el color manual del árbitro para este partido.
fn set_referee_override(color: Option<Color>) {
    REFEREE_OVERRIDE.with(|current| current.set(color));
}

/// Color de camiseta del árbitro resuelto por el motor, convertido al color del
/// render: la única fuente del quinto color, para la malla 3D y la figura 2D.
fn referee_shirt_color(engine: &MatchEngine) -> Color {
    REFEREE_OVERRIDE
        .with(|color| color.get())
        .unwrap_or_else(|| render_color(engine.referee_kit_color()))
}

/// Árbitro 2D de respaldo: en la posición y orientación de la simulación y con
/// la camiseta que resolvió el motor (la misma que viste la malla 3D).
///
/// El partido, la repetición, el festejo y la tanda dibujan al árbitro en 3D;
/// esto queda para las escenas 2D de presentación y las pruebas del respaldo.
#[allow(dead_code)]
fn referee_look(engine: &MatchEngine) -> RefereeLook {
    let (position, facing) = engine.referee_position();
    RefereeLook::new(
        position,
        facing.normalized_or(Vec2::X),
        referee_shirt_color(engine),
    )
}

/// Cámara del primer plano del árbitro: baja, de frente a su orientación y un
/// poco al costado, como una toma de cerca de la indumentaria.
fn referee_closeup_camera(engine: &MatchEngine) -> Camera {
    let (position, facing) = engine.referee_position();
    let facing = facing.normalized_or(Vec2::X);
    let side = facing.perp();
    Camera::new(
        rb_render::Vec3::new(
            position.x + facing.x * 3.8 + side.x * 1.4,
            position.y + facing.y * 3.8 + side.y * 1.4,
            1.9,
        ),
        rb_render::Vec3::new(position.x, position.y, 0.95),
        36f32.to_radians(),
    )
}

/// Primer plano del árbitro para QA visual: cancha de fondo y malla completa
/// del mismo rig que usan los jugadores. Devuelve la cámara usada.
fn render_referee_closeup(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    animator: &mut PoseAnimator,
    dt: f32,
) -> Camera {
    let camera = referee_closeup_camera(engine);
    rb_render::draw_pitch(fb, &camera);
    let (position, facing) = engine.referee_position();
    let facing = facing.normalized_or(Vec2::X);
    let rig = animator.sample_referee(position, facing, engine.ball.pos, dt, 1.0);
    let shirt = referee_shirt_color(engine);
    let mesh =
        crate::player_model::referee_mesh(&rig, shirt, crate::player_model::PlayerDetail::High);
    let mut depth = rb_render::DepthBuffer::new(fb.width(), fb.height());
    let lighting = rb_render::Lighting::default();
    rb_render::draw_projected_shadow(fb, &camera, position, PLAYER_HEIGHT * 0.9, 0.40, &lighting);
    let yaw = facing.y.atan2(facing.x);
    let transform =
        rb_render::Transform3::new(rb_render::Vec3::new(position.x, position.y, 0.0), yaw, 1.0);
    let stats = rb_render::draw_mesh(fb, &mut depth, &camera, &mesh, &transform, &lighting);
    // El primer plano del árbitro es la vista 3D más grande de las capturas:
    // acá el AA de borde es donde más se nota.
    if let Some((x0, y0, x1, y1)) = stats.bounds {
        apply_edge_aa_in(fb, EDGE_AA, Some((x0 - 2, y0 - 2, x1 + 2, y1 + 2)));
    }
    camera
}

/// Gesto de la tarjeta sobre el árbitro 3D: el cuerpo ya está en la escena, así
/// que solo se dibuja el brazo y la tarjeta, anclados al hombro proyectado del
/// árbitro real.
fn draw_referee_card(
    fb: &mut Framebuffer,
    camera: &Camera,
    engine: &MatchEngine,
    color: Color,
    progress: f32,
) {
    let (position, _) = engine.referee_position();
    let viewport = (fb.width() as u32, fb.height() as u32);
    let Some(shoulder) =
        camera.project_point(rb_render::Vec3::new(position.x, position.y, 1.45), viewport)
    else {
        return;
    };
    if !shoulder.x.is_finite() || !shoulder.y.is_finite() {
        return;
    }
    rb_render::draw_card_gesture(
        fb,
        (shoulder.x.round() as i32, shoulder.y.round() as i32),
        shoulder.scale,
        color,
        progress,
    );
}

/// Arcos (marco y red) y banderines de córner en 3D.
///
/// Es el mismo modelo y la misma escala en el partido, el festejo y la
/// repetición: así los elementos no humanos de la escena coinciden entre sí.
fn add_static_pitch_meshes(scene: &mut Scene3D<'_>) {
    add_static_pitch_meshes_with_net(scene, None);
}

/// Igual que [`add_static_pitch_meshes`] pero con la red de un arco reaccionando
/// al gol: `(lado, reacción)`, con `0` el arco de la izquierda del marcador.
///
/// La deformación es la misma [`rb_render::pitch::NetReaction`] del dibujo 2D:
/// la malla 3D hunde sus vértices con la fórmula compartida en vez de tener su
/// propia animación.
fn add_static_pitch_meshes_with_net(
    scene: &mut Scene3D<'_>,
    net: Option<(usize, rb_render::pitch::NetReaction)>,
) {
    add_static_pitch_meshes_with_wind(scene, net, rb_render::Wind::CALM, 0.0);
}

/// Igual que [`add_static_pitch_meshes_with_net`] pero con el viento de la
/// escena: la red del arco flamea y los banderines de córner ondean. La
/// deformación se hace en CPU, así el rasterizador por software y el pipeline
/// GPU reciben exactamente la misma malla.
fn add_static_pitch_meshes_with_wind(
    scene: &mut Scene3D<'_>,
    net: Option<(usize, rb_render::pitch::NetReaction)>,
    wind: rb_render::Wind,
    time: f32,
) {
    let goal_frame = goal_frame_mesh();
    let goal_y = PITCH_WIDTH / 2.0;
    for (index, gx) in [0.0, PITCH_LENGTH].into_iter().enumerate() {
        // La red cuelga detrás de la línea: el arco izquierdo la extiende hacia
        // -x y el derecho hacia +x (el marco es simétrico, así que el giro no
        // lo cambia).
        let yaw = if index == 0 {
            std::f32::consts::FRAC_PI_2
        } else {
            -std::f32::consts::FRAC_PI_2
        };
        let transform = rb_render::Transform3::new(rb_render::Vec3::new(gx, goal_y, 0.0), yaw, 1.0);
        scene.mesh_untracked(&goal_frame, &transform);
        let net_mesh = match net {
            Some((side, reaction)) if side == index => {
                rb_render::model3d::goal_net_mesh_reacting_wind(reaction, time, wind)
            }
            _ => rb_render::model3d::goal_net_mesh_wind(time, wind),
        };
        scene.mesh_untracked(&net_mesh, &transform);
    }
    let corner_flag = rb_render::model3d::corner_flag_mesh_wind(time, wind);
    for (cx, cy) in [
        (0.0, 0.0),
        (PITCH_LENGTH, 0.0),
        (0.0, PITCH_WIDTH),
        (PITCH_LENGTH, PITCH_WIDTH),
    ] {
        let transform = rb_render::Transform3::at(rb_render::Vec3::new(cx, cy, 0.0));
        scene.mesh_untracked(&corner_flag, &transform);
    }
}

#[allow(clippy::too_many_arguments)]
/// Post que el shader de la GPU aplica al cuadro del partido.
///
/// Reemplaza al post y al tinte del clima que antes se pintaban en CPU: mismo
/// grade y viñeta por defecto, y el tinte del clima como color de atmósfera.
fn gpu_post_for_match(engine: &MatchEngine) -> rb_render::gpu::GpuPostParams {
    let mood = rb_render::WeatherMood::for_weather(engine.weather());
    // Bloom suave: los brillos de torres, charcos y reflejos sangran un poco
    // en vez de quedar recortados a un píxel. Es una pasada de 8 muestras
    // sobre la textura ya presentada, sin textura intermedia.
    rb_render::gpu::GpuPostParams::for_scene(PostStyle::default(), mood.tint(), 0.0, 0.0)
        .with_bloom(0.35)
}

fn render_match(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    home_name: &str,
    away_name: &str,
    kits: MatchKitColors,
    // Un modo suelto o un plano con transición en curso (`CameraShot`).
    camera_mode: impl Into<CameraShot>,
    camera_height: f32,
    view_focus: Vec2,
    profile: ControlProfile,
    controls: &rb_ui::MultiplayerSetup,
    time: f32,
    trail: &[Vec2],
    animator: &mut PoseAnimator,
    dt: f32,
    // Potencia que se está cargando en una pelota parada (0 = la confirmada).
    set_piece_charge: f32,
    // Potencia que está cargando la ranura humana 1 en juego abierto (0 = nada).
    hud_power: f32,
    mut gpu_meshes: Option<&mut Vec<rb_render::gpu::GpuVertex>>,
) {
    // Los cuatro colores de camiseta y la indumentaria completa de cada uno
    // salen del mismo conjunto resuelto: el cuerpo usa kit, short, medias y
    // patrón reales; el HUD y los carteles siguen usando los colores.
    let home_color = kits.home;
    let away_color = kits.away;
    let home_gk = kits.home_goalkeeper;
    let away_gk = kits.away_goalkeeper;
    // Con GPU activa el post, el tinte del clima y el AA se hacen en el shader
    // o en el pipeline de mallas: aplicarlos también en CPU los duplicaría.
    let gpu_active = gpu_meshes.is_some();
    let camera_shot: CameraShot = camera_mode.into();
    let attack_direction = if engine.teams[0].attacking_dir > 0.0 {
        1
    } else {
        -1
    };
    fb.clear(Color::rgb(18, 70, 34));
    // Vista de la pelota parada: la comparten la cámara, la mira sobre la
    // cancha y el panel, así el encuadre y los destinos coinciden.
    let set_piece_view = SetPieceView::from_engine(
        engine,
        engine.human_team(),
        set_piece_charge,
        SetPieceDevices::from_setup(controls),
    );
    let set_piece_camera = |kind: rb_render::SetPieceKind| {
        let attacking_dir = set_piece_view
            .as_ref()
            .map(|view| view.attacking_dir)
            .unwrap_or(attack_direction as f32);
        let goal = crate::setpiece_ui::attacking_goal(attacking_dir);
        let targets: Vec<Vec2> = set_piece_view
            .as_ref()
            .map(|view| view.targets.iter().map(|target| target.world).collect())
            .unwrap_or_default();
        // La cámara encuadra balón, arco y destinos de la jugada.
        Camera::set_piece_action(engine.ball.pos, kind, goal, &targets)
    };
    // En pelota parada, encuadre dedicado (se mezcla con la cámara normal).
    let camera = match engine.set_piece_kind() {
        Some(kind) => {
            let base = camera_shot.camera_with_attack(view_focus, camera_height, attack_direction);
            let close = set_piece_camera(set_piece_kind(kind));
            base.lerp(&close, 0.85)
        }
        // El penal rematado conserva el encuadre cercano mientras la pelota
        // está en juego: el resultado se ve en escena, no sólo en el marcador.
        None if engine.penalty_in_play() => {
            let base = camera_shot.camera_with_attack(view_focus, camera_height, attack_direction);
            let close = set_piece_camera(rb_render::SetPieceKind::Penalty);
            base.lerp(&close, 0.85)
        }
        None => camera_shot.camera_with_attack(view_focus, camera_height, attack_direction),
    };
    let weather = engine.weather();
    // Estilo del estadio con el marcador del partido en el jumbotrón y la
    // ráfaga de flashes de cámara cuando se grita un gol.
    let mut stadium_style = StadiumStyle::for_weather(weather);
    stadium_style.scoreboard = Some(rb_render::Scoreboard::new(
        engine.teams[0].score,
        engine.teams[1].score,
        (engine.clock.elapsed / 60.0) as u16,
    ));
    stadium_style.camera_flash =
        crate::match_wire::goal_flash_intensity(engine.events(), engine.clock.elapsed);
    // El árbitro 2D queda afuera: se dibuja en 3D con la malla del jugador.
    draw_match_view_full_without_referee_or_flags(
        fb,
        &camera,
        &stadium_style,
        &rb_render::surface_for_weather(weather),
        weather,
        &WeatherStyle::default(),
        time,
    );

    let mut sprites = Vec::with_capacity(22);
    // Los sprites se arman equipo por equipo: los primeros son del local.
    let mut home_count = 0usize;
    let mut poses = Vec::with_capacity(22);
    let mut rigs = Vec::with_capacity(22);
    let mut builds = Vec::with_capacity(22);
    let mut wears = Vec::with_capacity(22);
    // Capitán de cada equipo y mojado de la cancha: alimentan los accesorios y
    // las marcas de suciedad/sudor de cada figura.
    let captains = crate::match_wire::team_captains(engine);
    let wetness = rb_render::surface_for_weather(engine.weather()).wetness();
    for t in 0..2 {
        let kit = if t == 0 { home_color } else { away_color };
        let gk_kit = if t == 0 { home_gk } else { away_gk };
        for player in engine.teams[t].players.iter() {
            if player.on_pitch && !player.sent_off {
                let color = if player.is_goalkeeper() { gk_kit } else { kit };
                // Pose de simulación (correr, frenar, girar, rematar...) traducida
                // a la pose continua del render y suavizada entre fotogramas.
                let context = PoseContext::from_player(player, engine.ball.pos);
                let pose = animator.sample(player.player_id.0, player.pose(), context, dt);
                let rig = animator.sample_rig(player.player_id.0, player.pose(), context, dt);
                let sprite = apply_pose(
                    PlayerSprite::new(player.pos, player.number, color).with_facing(player.facing),
                    pose,
                );
                sprites.push(sprite);
                poses.push(pose);
                rigs.push(rig);
                let mut build = crate::player_model::PlayerBuild::for_player(
                    player.number,
                    player.attributes.physical,
                    player.attributes.pace,
                    player.is_goalkeeper(),
                );
                // La cara sigue el estado: reacción a lo último que pasó
                // (remate desviado, gol en contra, falta...) y, si no hay
                // nada reciente, se le cae con el cansancio.
                let reaction = crate::match_wire::reaction_expression(
                    engine.events(),
                    engine.clock.elapsed,
                    engine.teams[t].team_id,
                    player.player_id,
                    6.0,
                );
                build.expression = reaction.unwrap_or_else(|| {
                    crate::player_model::Expression::for_player(player.stamina, false)
                });
                // Parpadeo determinista por jugador y reloj.
                build.blink = crate::player_model::blink_at(
                    time + player.number as f32 * 0.13,
                    player.number as u32 + t as u32 * 101,
                );
                // Nombre en la espalda además del dorsal.
                build.name = crate::player_model::ShirtName::new(&player.short_name);
                // Accesorios: brazalete del capitán, parche de competición y
                // venda/tobillera deterministas por dorsal.
                build.captain = captains[t] == Some(player.player_id);
                build.patch = true;
                let (bandage, ankle_tape) =
                    crate::match_wire::wear_accessories(player.number, t, player.injury > 0);
                build.bandage = bandage;
                build.ankle_tape = ankle_tape;
                // Suciedad y sudor deterministas por acciones, minutos y clima.
                let (dirt, sweat) = crate::match_wire::wear_marks(player, wetness);
                build.dirt = dirt;
                build.sweat = sweat;
                builds.push(build);
                // Indumentaria real del club (secundario, short, medias y
                // patrón) según sea jugador de campo o arquero.
                wears.push(kits.wear(t, player.is_goalkeeper()));
            }
        }
        if t == 0 {
            home_count = sprites.len();
        }
    }
    // Jugadores y árbitro en 3D: misma malla, mismo z-buffer y mismo LOD que
    // el resto de las escenas.
    let mut figures: Vec<Figure3D> = Vec::with_capacity(sprites.len() + 1);
    for (index, ((sprite, pose), rig)) in sprites
        .iter()
        .zip(poses.iter())
        .zip(rigs.iter())
        .enumerate()
    {
        let skin = crate::player_model::skin_tone(sprite.number, index as u32);
        let mut figure = Figure3D::new(
            sprite.position,
            sprite.facing,
            sprite.kit,
            skin,
            builds[index],
            *rig,
        );
        // La sombra acompaña el salto/estirada de la pose suavizada.
        figure.lift = pose.lift;
        figures.push(figure.with_wear(wears[index]));
    }
    // Árbitro: la misma malla y el mismo rig que un jugador, con camiseta
    // contrastante, short y medias negros. Su posición y orientación son las de
    // la simulación; la marcha sale del desplazamiento real entre cuadros.
    let (referee_pos, referee_facing) = engine.referee_position();
    let referee_facing = referee_facing.normalized_or(Vec2::X);
    let referee_rig = animator.sample_referee(
        referee_pos,
        referee_facing,
        engine.ball.pos,
        dt,
        engine.time_scale,
    );
    // El quinto color lo resuelve el motor contra los cuatro kits en cancha
    // (con ΔE00, no con distancia RGB): la app sólo lo convierte al render.
    let referee_shirt = referee_shirt_color(engine);
    figures.push(
        Figure3D::new(
        referee_pos,
        referee_facing,
        referee_shirt,
        crate::player_model::REFEREE_SKIN,
        crate::player_model::referee_build(),
        referee_rig,
    )
        .with_referee(true),
    );

    draw_ball_trail(fb, &camera, trail, &BallTrailStyle::default());
    let scene_bounds = {
        let mut scene = Scene3D::new(fb, camera, gpu_meshes.as_deref_mut())
            .with_lighting(rb_render::Lighting::for_weather(engine.weather()))
            .with_surface_wetness(rb_render::surface_for_weather(engine.weather()).wetness());
        scene.figures(&figures);
        // Arcos, red y banderines en 3D sobre las líneas de fondo y esquinas.
        add_static_pitch_meshes_with_wind(
            &mut scene,
            None,
            rb_render::Wind::for_weather(engine.weather()),
            time,
        );
        scene.ball_rotated(engine.ball.pos, engine.ball.height, engine.ball.rotation);
        scene.screen_bounds()
    };
    // Anti-aliasing de borde sobre la escena 3D, antes de rótulos y HUD. Con
    // GPU el suavizado lo hace el pipeline de mallas.
    if !gpu_active {
        if let Some((x0, y0, x1, y1)) = scene_bounds {
            apply_edge_aa_in(fb, EDGE_AA, Some((x0 - 2, y0 - 2, x1 + 2, y1 + 2)));
        }
    }
    let weather_label = engine.weather().label();
    let weather_width = text::text_width(weather_label, 1);
    text::draw_text(
        fb,
        fb.width() as i32 - weather_width - 16,
        16,
        weather_label,
        Color::rgb(200, 220, 230),
        1,
    );
    // Carácter del clima sobre la escena (cálido despejado / frío lluvioso),
    // antes de las capas de UI para no teñir el HUD. Con GPU el tinte va en el
    // shader (GpuPostParams) y no se pinta acá.
    if !gpu_active {
        rb_render::draw_weather_mood(fb, weather, time);
    }

    // Cursor de los jugadores controlados: triángulo del color del equipo con
    // el nombre flotante, aro direccional y barra de potencia. Un cursor por
    // ranura humana, con la etiqueta de su ranura (P1..P4).
    for slot in 0..rb_sim::MAX_HUMAN_SLOTS {
        let (Some(team), Some(index)) = (
            engine.human_team_slot(slot),
            engine.controlled_index_slot(slot),
        ) else {
            continue;
        };
        let player = &engine.teams[team].players[index];
        let team_color = if team == 0 { home_color } else { away_color };
        let label = if slot == 0 {
            player.short_name.clone()
        } else {
            format!("P{} {}", slot + 1, player.short_name)
        };
        let marker = rb_render::CursorMarker::new(player.pos, team_color, label)
            .with_facing(player.facing)
            .with_number(player.number)
            // La placa avisa si el jugador está amonestado: una segunda
            // amarilla lo expulsa.
            .with_card(if player.sent_off {
                2
            } else {
                player.yellow_cards.min(2)
            })
            .with_power(if slot == 0 { hud_power } else { 0.0 });
        rb_render::draw_player_cursor(fb, &camera, &marker);
    }
    // Vista previa del receptor del pase: anillo de destino sobre el compañero
    // al que iría el pase del jugador controlado. El raso y el filtrado usan
    // colores distintos (y el filtrado, anillo cortado).
    for slot in 0..rb_sim::MAX_HUMAN_SLOTS {
        for kind in [
            rb_sim::PassPreviewKind::Ground,
            rb_sim::PassPreviewKind::Through,
        ] {
            let Some(preview) = engine.pass_preview(slot, kind) else {
                continue;
            };
            let Some(receiver) = engine.teams[preview.team].players.get(preview.player) else {
                continue;
            };
            let target = match preview.kind {
                rb_sim::PassPreviewKind::Ground => rb_render::PassTargetKind::Ground,
                rb_sim::PassPreviewKind::Through => rb_render::PassTargetKind::Through,
            };
            let marker = rb_render::PassTargetMarker::new(receiver.pos, preview.number, target);
            rb_render::draw_pass_target_marker(fb, &camera, &marker);
        }
    }
    // Mira de la pelota parada sobre la cancha: flecha en la dirección actual,
    // retícula en el objetivo y destinos numerados (al arquero humano no se le
    // muestra la dirección del pateador: sería regalar el remate).
    if let Some(view) = &set_piece_view {
        setpiece_ui::draw_pitch_overlay(fb, &camera, (fb.width() as u32, fb.height() as u32), view);
    }

    // Marcador: abreviaturas cortas y únicas por equipo (ver el mismo criterio
    // en la repetición): con el nombre completo recortado dos equipos podían
    // quedar con la misma etiqueta.
    let (home_label, away_label) =
        rb_ui::match_names(home_name, away_name, rb_ui::SCOREBOARD_NAME_MAX);
    let mut hud = HudState::new(home_label, away_label);
    hud.home_color = home_color;
    hud.away_color = away_color;
    hud.home_score = engine.teams[0].score;
    hud.away_score = engine.teams[1].score;
    let (half, clock) = crate::hud_rules::hud_clock(engine);
    hud.half = half;
    hud.clock_seconds = clock;
    hud.stoppage_seconds = clock_added_time(engine);
    hud.attack_direction = if engine.teams[0].attacking_dir > 0.0 {
        1
    } else {
        -1
    };
    crate::hud_rules::fill_hud(&mut hud, engine);
    // El ticker de evento del HUD se apaga: el cartel grande de la app ya
    // anuncia el mismo evento (y se pisaban en la parte superior).
    hud.event = None;
    // Post-proceso de la escena, antes del HUD. Con GPU lo aplica el shader
    // sobre la imagen completa (fondo y mallas) al presentar.
    if !gpu_active {
        apply_post(fb, &PostStyle::default());
    }
    draw_hud_modern(fb, &hud, &sprites, Some(engine.ball.pos), trail, home_count);
    // Panel de la pelota parada: temporizador, zona elegida, potencia y teclas.
    draw_set_piece_hud_with_devices(
        fb,
        engine,
        profile,
        set_piece_charge,
        SetPieceDevices::from_setup(controls),
    );
    // Indicador breve de jugadas preparadas: contexto, botones asignados y
    // jugada activa (sólo aparece cuando hay pelota parada o jugada en curso).
    draw_playbook_hud(fb, engine);
    // Aviso de los ocho segundos del arquero (Ley 12.2) mientras retiene el balón.
    draw_keeper_hold_warning(fb, engine);

    // Lista de ranuras humanas: color, dispositivo y jugador controlado.
    // Arranca debajo de los widgets del HUD (tarjetas) para no pisarlos.
    let hud_layout = rb_render::HudLayout::for_framebuffer(fb);
    let mut slot_y = hud_layout.cards().1 + hud_layout.cards().3 + hud_layout.unit;
    for (seat, device) in controls.active_slots() {
        let (r, g, b) = rb_ui::slot_color(seat.slot);
        let color = Color::rgb(r, g, b);
        let player = match (
            engine.human_team_slot(seat.slot),
            engine.controlled_index_slot(seat.slot),
        ) {
            (Some(team), Some(index)) => {
                let player = &engine.teams[team].players[index];
                format!("#{} {}", player.number, player.short_name)
            }
            _ => "sin jugador".into(),
        };
        let line = format!(
            "P{} {} {} · {} · {}",
            seat.slot + 1,
            device.indicator(),
            device.short_label(),
            seat.team_label(),
            player
        );
        text::draw_text(fb, 16, slot_y, &line, color, 1);
        slot_y += 13;
    }

    // Ayuda del HUD: una sola línea corta con lo esencial. La lista larga de
    // controles vive en la pausa (Controles), no en el partido.
    let hint = match_hud_hint(engine, profile, controls);
    let bottom = fb.height() as i32 - 19;
    text::draw_text(fb, 16, bottom, &hint, Color::rgb(230, 240, 235), 1);
}

/// Línea corta de ayuda del HUD del partido.
///
/// Resume el dispositivo y las teclas globales (mover, cámara, perfil, pausa);
/// la explicación completa de controles queda en el menú de pausa.
fn match_hud_hint(
    engine: &MatchEngine,
    profile: ControlProfile,
    controls: &rb_ui::MultiplayerSetup,
) -> String {
    let p1_move = profile.move_label();
    let hint = if engine.set_piece_state().is_some() {
        set_piece_hint(engine, profile).unwrap_or_default()
    } else if engine.human_count() > 1 {
        let devices: Vec<String> = controls
            .active_slots()
            .iter()
            .map(|(seat, device)| format!("P{}:{}", seat.slot + 1, device.short_label()))
            .collect();
        format!(
            "{} · Esc pausa · Tab cambia de ranura en pausa",
            devices.join("  ")
        )
    } else if engine.fixed_human_player(0).is_some() {
        format!("Modo jugador: un solo jugador · {p1_move} mover · C cámara · P perfil · Esc pausa")
    } else {
        format!("{p1_move} mover · C cámara · P perfil · Esc pausa")
    };
    format!("[Perfil {}] {hint}", profile.label())
}

/// Texto para el feed del partido y si merece un cartel grande.
pub(crate) fn describe_event(
    engine: &MatchEngine,
    kind: &MatchEventKind,
) -> Option<(String, bool)> {
    let team_name = |team: TeamId| {
        engine
            .teams
            .iter()
            .find(|t| t.team_id == team)
            .map(|t| t.short_name.clone())
            .unwrap_or_else(|| "?".into())
    };
    let player_name = |id: PlayerId| {
        engine
            .teams
            .iter()
            .flat_map(|t| t.players.iter())
            .find(|p| p.player_id == id)
            .map(|p| p.short_name.clone())
            .unwrap_or_else(|| "?".into())
    };
    match kind {
        MatchEventKind::Goal {
            team,
            scorer,
            own_goal,
        } => Some((
            format!(
                "GOL {} {}{}",
                team_name(*team),
                scorer.map(&player_name).unwrap_or_default(),
                if *own_goal { " (e/p)" } else { "" }
            ),
            true,
        )),
        MatchEventKind::YellowCard { player, .. } => {
            Some((format!("Amarilla: {}", player_name(*player)), true))
        }
        MatchEventKind::RedCard { player, .. } => {
            Some((format!("Roja: {}", player_name(*player)), true))
        }
        MatchEventKind::Substitution { out, in_player, .. } => Some((
            format!(
                "Cambio: {} por {}",
                player_name(*in_player),
                player_name(*out)
            ),
            false,
        )),
        MatchEventKind::HalfTime => Some(("Entretiempo".into(), false)),
        MatchEventKind::FullTime => Some(("Final del partido".into(), false)),
        MatchEventKind::ExtraTime => Some(("Alargue".into(), false)),
        MatchEventKind::PenaltyGoal { team } => {
            Some((format!("Penal convertido: {}", team_name(*team)), true))
        }
        MatchEventKind::PenaltyMiss { team } => {
            Some((format!("Penal errado: {}", team_name(*team)), true))
        }
        MatchEventKind::Save { goalkeeper, .. } => {
            Some((format!("Atajada: {}", player_name(*goalkeeper)), false))
        }
        MatchEventKind::Offside { player, .. } => {
            Some((format!("Offside: {}", player_name(*player)), false))
        }
        MatchEventKind::Injury { player, severe, .. } => Some((
            format!(
                "Lesión{}: {}",
                if *severe { " grave" } else { "" },
                player_name(*player)
            ),
            true,
        )),
        MatchEventKind::AddedTime { seconds } => Some((added_time_banner(*seconds), true)),
        MatchEventKind::GoalDisallowed { team, reason } => Some((
            format!(
                "Gol anulado: {} ({})",
                team_name(*team),
                goal_disallowed_reason_label(*reason)
            ),
            true,
        )),
        MatchEventKind::PenaltyAwarded { team } => {
            Some((format!("Penal para {}", team_name(*team)), true))
        }
        MatchEventKind::PenaltyRetake { team } => {
            Some((format!("Penal repetido: {}", team_name(*team)), true))
        }
        MatchEventKind::DroppedBall { team } => {
            Some((format!("Balón a tierra: {}", team_name(*team)), false))
        }
        MatchEventKind::DoubleTouch { team } => {
            Some((format!("Doble toque: {}", team_name(*team)), false))
        }
        MatchEventKind::Handball { player, .. } => {
            Some((format!("Mano: {}", player_name(*player)), true))
        }
        _ => None,
    }
}

/// Momento destacado que corresponde a un evento del motor (si lo hay).
fn moment_kind_for_event(kind: &MatchEventKind) -> Option<rb_render::MomentKind> {
    use rb_render::MomentKind;
    match kind {
        MatchEventKind::Goal { .. } | MatchEventKind::PenaltyGoal { .. } => Some(MomentKind::Goal),
        MatchEventKind::Save { .. } | MatchEventKind::PenaltyMiss { .. } => Some(MomentKind::Save),
        MatchEventKind::Foul { .. } => Some(MomentKind::Foul),
        MatchEventKind::YellowCard { .. }
        | MatchEventKind::RedCard { .. }
        | MatchEventKind::Handball { .. } => Some(MomentKind::Card),
        MatchEventKind::Woodwork { .. } => Some(MomentKind::Woodwork),
        MatchEventKind::Offside { .. } => Some(MomentKind::Offside),
        MatchEventKind::PenaltyAwarded { .. } | MatchEventKind::PenaltyRetake { .. } => {
            Some(MomentKind::Penalty)
        }
        MatchEventKind::Substitution { .. } => Some(MomentKind::Substitution),
        MatchEventKind::Injury { .. } => Some(MomentKind::Injury),
        _ => None,
    }
}

/// Cartel de resultado del penal que corresponde a un evento del motor.
///
/// `saved_before` indica que el evento anterior fue una atajada: un penal
/// errado justo después se muestra como atajada y no como remate afuera.
fn penalty_result_for_event(
    kind: &MatchEventKind,
    saved_before: bool,
) -> Option<rb_ui::PenaltyResultKind> {
    match kind {
        MatchEventKind::PenaltyGoal { .. } => Some(rb_ui::PenaltyResultKind::Goal),
        MatchEventKind::PenaltyMiss { .. } => Some(if saved_before {
            rb_ui::PenaltyResultKind::Saved
        } else {
            rb_ui::PenaltyResultKind::Missed
        }),
        MatchEventKind::PenaltyRetake { .. } => Some(rb_ui::PenaltyResultKind::Retake),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Editor visual de formación
// ---------------------------------------------------------------------------

/// Corre el editor de formación hasta guardar o cancelar.
///
/// Devuelve la formación editada (ya validada y con los contextos podados) si
/// se guardó, o `None` si se canceló o se cerró la ventana. No escribe nada:
/// cada llamador decide dónde aplicarla (el equipo del mundo antes del partido
/// o el equipo del motor desde la pausa).
fn formation_editor_screen(
    window: &mut Window,
    fb: &mut Framebuffer,
    screen: &mut FormationScreen,
    team_name: &str,
    kit: Color,
    theme: &Theme,
    audio: &mut AudioEngine,
) -> io::Result<Option<rb_data::Formation>> {
    let mut pad_buttons = GamepadButtons::NONE;

    loop {
        render_formation_editor(fb, screen, team_name, kit, theme);
        window.present(fb);

        let mut save = false;
        let mut cancel = false;
        for event in window.poll_events() {
            match event {
                InputEvent::Close => {
                    window.close();
                    return Ok(None);
                }
                InputEvent::Resize { width, height } => screen.resize(width as i32, height as i32),
                InputEvent::MouseMove { x, y } => {
                    // Arrastre de tokens: el editor decide si hay uno en curso.
                    screen.mouse_move(x, y);
                }
                InputEvent::MouseDown {
                    button: rb_render::MouseButton::Left,
                    x,
                    y,
                } => match screen.mouse_down(x, y) {
                    FormationOutcome::SaveRequested => save = true,
                    FormationOutcome::CancelRequested => cancel = true,
                    outcome => {
                        if let Some(sound) = formation_sound(&outcome) {
                            audio.play(sound);
                        }
                    }
                },
                InputEvent::MouseUp {
                    button: rb_render::MouseButton::Left,
                    ..
                } => {
                    screen.mouse_up();
                }
                InputEvent::KeyDown(key) => {
                    if let Some(input) = formation_input(key) {
                        let outcome = screen.input(input);
                        if let Some(sound) = formation_sound(&outcome) {
                            audio.play(sound);
                        }
                    } else {
                        match key {
                            Key::Num1
                            | Key::Num2
                            | Key::Num3
                            | Key::Num4
                            | Key::Num5
                            | Key::Num6 => {
                                let index = match key {
                                    Key::Num1 => 0,
                                    Key::Num2 => 1,
                                    Key::Num3 => 2,
                                    Key::Num4 => 3,
                                    Key::Num5 => 4,
                                    _ => 5,
                                };
                                let outcome = screen.preset(index);
                                if let Some(sound) = formation_sound(&outcome) {
                                    audio.play(sound);
                                }
                            }
                            Key::Enter => save = true,
                            Key::Escape => cancel = true,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }

        // Gamepad: cruceta mueve el puesto, LB/RB cambia de puesto,
        // X/Y cambia de contexto, A guarda y B cancela.
        if let Some(pad) = window.poll_gamepads()[0] {
            let buttons = pad.buttons;
            let edge = |now: bool, before: bool| now && !before;
            let mut inputs: Vec<FormationInput> = Vec::new();
            if edge(buttons.right_shoulder, pad_buttons.right_shoulder) {
                inputs.push(FormationInput::NextSlot);
            }
            if edge(buttons.left_shoulder, pad_buttons.left_shoulder) {
                inputs.push(FormationInput::PrevSlot);
            }
            if edge(buttons.dpad_up, pad_buttons.dpad_up) {
                inputs.push(FormationInput::Up);
            }
            if edge(buttons.dpad_down, pad_buttons.dpad_down) {
                inputs.push(FormationInput::Down);
            }
            if edge(buttons.dpad_left, pad_buttons.dpad_left) {
                inputs.push(FormationInput::Left);
            }
            if edge(buttons.dpad_right, pad_buttons.dpad_right) {
                inputs.push(FormationInput::Right);
            }
            if edge(buttons.x, pad_buttons.x) {
                inputs.push(FormationInput::NextContext);
            }
            if edge(buttons.y, pad_buttons.y) {
                inputs.push(FormationInput::PrevContext);
            }
            for input in inputs {
                let outcome = screen.input(input);
                if let Some(sound) = formation_sound(&outcome) {
                    audio.play(sound);
                }
            }
            if edge(buttons.a, pad_buttons.a) {
                save = true;
            }
            if edge(buttons.b, pad_buttons.b) {
                cancel = true;
            }
            pad_buttons = buttons;
        }

        if save {
            if screen.editor().can_save() {
                audio.play(Sound::UiSelect);
                let mut formation = screen.editor().formation().clone();
                formation.prune_contexts();
                return Ok(Some(formation));
            }
            // Formación inválida: el editor deja el motivo en pantalla.
            audio.play(Sound::UiMove);
        }
        if cancel {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Abre el editor visual de formación de `team` y guarda en el mundo si se
/// confirma.
///
/// Devuelve `true` si el usuario guardó los cambios (Enter/A) y `false` si
/// canceló (Esc/B) o cerró la ventana.
fn formation_editor(
    window: &mut Window,
    fb: &mut Framebuffer,
    world: &mut World,
    team: TeamId,
    theme: &Theme,
    audio: &mut AudioEngine,
) -> io::Result<bool> {
    let Some(team_data) = world.team(team) else {
        return Ok(false);
    };
    let team_name = team_data.name.clone();
    let kit = Color::from_hex(&team_data.colors.primary).unwrap_or(theme.accent);
    let mut screen = FormationScreen::for_team(world, team, fb.width() as i32, fb.height() as i32);
    let Some(formation) =
        formation_editor_screen(window, fb, &mut screen, &team_name, kit, theme, audio)?
    else {
        return Ok(false);
    };
    match world.team_mut(team) {
        Some(team_data) => {
            team_data.tactics.formation = formation;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Abre la formación del equipo del partido y la aplica al motor si se guarda.
///
/// Es el mismo editor de tres contextos que antes del partido, pero sobre el
/// equipo en juego: desde la pausa se puede cambiar la forma sin salir.
fn match_formation_editor(
    window: &mut Window,
    fb: &mut Framebuffer,
    engine: &mut MatchEngine,
    team: usize,
    theme: &Theme,
    audio: &mut AudioEngine,
) -> io::Result<()> {
    let formation = engine.teams[team].formation.clone();
    let team_name = engine.teams[team].name.clone();
    let kit = engine
        .team_colors(team)
        .and_then(|colors| Color::from_hex(&colors.primary))
        .unwrap_or(theme.accent);
    let mut screen = FormationScreen::new(
        rb_ui::FormationEditor::new(formation),
        fb.width() as i32,
        fb.height() as i32,
    );
    if let Some(formation) =
        formation_editor_screen(window, fb, &mut screen, &team_name, kit, theme, audio)?
    {
        apply_formation_to_engine(engine, team, formation);
    }
    Ok(())
}

/// Escribe una formación en el equipo del partido y reubica al once en los
/// puestos nuevos por cercanía, sin cambiar quién juega.
///
/// El arquero siempre cae en un puesto de arquero (o el más cercano al arco si
/// la formación nueva no tiene uno) y después se normaliza la portería.
fn apply_formation_to_engine(engine: &mut MatchEngine, team: usize, formation: rb_data::Formation) {
    let previous: Vec<(usize, rb_data::Position, Vec2)> = engine.teams[team]
        .players
        .iter()
        .enumerate()
        .filter(|(_, player)| player.on_pitch && !player.sent_off)
        .map(|(index, player)| {
            let old = engine.teams[team]
                .formation
                .slots
                .get(player.formation_slot)
                .map(|slot| Vec2::new(slot.x, slot.y))
                .unwrap_or(Vec2::new(0.5, 0.5));
            (index, player.position, old)
        })
        .collect();
    engine.teams[team].formation = formation;
    let slots = engine.teams[team].formation.slots.clone();
    let mut used = vec![false; slots.len()];
    for (index, position, old) in previous {
        let goalkeeper = position.is_goalkeeper();
        let best = (0..slots.len()).filter(|slot| !used[*slot]).min_by(|a, b| {
                let score = |slot: usize| {
                    let slot = &slots[slot];
                    // Un arquero nunca cae en un puesto de campo si hay arco libre.
                    let gk_penalty = if slot.position.is_goalkeeper() != goalkeeper {
                        10.0
                    } else {
                        0.0
                    };
                    let dx = slot.x - old.x;
                    let dy = slot.y - old.y;
                    gk_penalty + dx * dx + dy * dy
                };
                score(*a)
                    .partial_cmp(&score(*b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some(best) = best {
            used[best] = true;
            engine.teams[team].players[index].formation_slot = best;
        }
    }
    engine.teams[team].normalize_goalkeepers();
}

/// Acción del editor de formación que corresponde a una tecla, si hay alguna.
fn formation_input(key: Key) -> Option<FormationInput> {
    match key {
        Key::W | Key::Up => Some(FormationInput::Up),
        Key::S | Key::Down => Some(FormationInput::Down),
        Key::A | Key::Left => Some(FormationInput::Left),
        Key::D | Key::Right => Some(FormationInput::Right),
        Key::Tab | Key::E => Some(FormationInput::NextContext),
        Key::Q => Some(FormationInput::PrevContext),
        Key::Z | Key::Other(0xDB) => Some(FormationInput::PrevSlot),
        Key::X | Key::Other(0xDD) => Some(FormationInput::NextSlot),
        _ => None,
    }
}

/// Sonido corto para el resultado de una acción del editor.
fn formation_sound(outcome: &FormationOutcome) -> Option<Sound> {
    match outcome {
        FormationOutcome::Selected(_)
        | FormationOutcome::Moved { .. }
        | FormationOutcome::ContextChanged(_) => Some(Sound::UiMove),
        FormationOutcome::PresetApplied(_) => Some(Sound::UiSelect),
        FormationOutcome::Blocked(_)
        | FormationOutcome::None
        | FormationOutcome::SaveRequested
        | FormationOutcome::CancelRequested => None,
    }
}

/// Dibuja el editor de formación de tres contextos.
///
/// Todo lo que se ve sale del layout de [`FormationScreen`] (el mismo que usa
/// el hit-test del mouse): pestañas, cancha con tokens, presets, validación y
/// botones de guardar/cancelar.
fn render_formation_editor(
    fb: &mut Framebuffer,
    screen: &FormationScreen,
    team_name: &str,
    kit: Color,
    theme: &Theme,
) {
    draw_menu_background(fb, theme);
    let editor = screen.editor();
    let layout = screen.layout();
    let hover = screen.hover();

    // Pestañas de contexto: Inicio / Con pelota / Sin pelota. El punto indica
    // que el contexto tiene una variante propia guardada.
    for (context, rect) in &layout.tabs {
        let (x, y) = (rect.min.x as i32, rect.min.y as i32);
        let (w, h) = (rect.width() as i32, rect.height() as i32);
        let active = *context == editor.context();
        let hovered = hover == Some(FormationHit::Tab(*context));
        let background = if active {
            GOLD
        } else if hovered {
            theme.panel_border
        } else {
            theme.panel.lerp(theme.background, 0.25)
        };
        fb.fill_rounded_rect(x, y, w, h, 6, background);
        if editor.formation().has_context_override(*context) {
            fb.fill_circle(
                x + w - 12,
                y + 9,
                4,
                if active { Color::BLACK } else { MINT },
            );
        }
        let label = editor.context_label(*context);
        text::draw_text(
            fb,
            x + (w - text::text_width(&label, 1)) / 2,
            y + (h - text::text_height(1)) / 2,
            &label,
            if active { Color::BLACK } else { theme.text },
            1,
        );
    }

    // Cancha vertical (arco propio abajo) con el token de cada puesto.
    let pitch = layout.pitch;
    draw_vertical_pitch(
        fb,
        pitch.min.x as i32,
        pitch.min.y as i32,
        pitch.width() as i32,
        pitch.height() as i32,
    );
    for (index, rect) in layout.tokens.iter().enumerate() {
        let center = rect.center();
        let (px, py) = (center.x as i32, center.y as i32);
        let selected = index == editor.selected();
        let hovered = hover == Some(FormationHit::Token(index));
        if selected || hovered {
            fb.draw_circle(px, py, 22, GOLD);
            fb.draw_circle(px, py, 23, GOLD.shade(0.7));
        }
        fb.fill_circle(px, py, 17, if selected { GOLD } else { kit });
        fb.draw_circle(px, py, 17, Color::rgb(12, 12, 12));
        let label = editor.slots()[index].position.short();
        text::draw_text(
            fb,
            px - text::text_width(label, 1) / 2,
            py - 3,
            &label,
            if selected { Color::BLACK } else { Color::WHITE },
            1,
        );
    }

    // Panel derecho: equipo, resumen, presets, puesto, validación y ayuda.
    let panel_x = layout
        .presets
        .first()
        .map(|(_, rect)| rect.min.x as i32)
        .unwrap_or(fb.width() as i32 - 340)
        - 16;
    let panel_y = layout
        .tabs
        .first()
        .map(|(_, rect)| rect.max.y as i32)
        .unwrap_or(48)
        + 14;
    let panel_right = layout.cancel.max.x as i32;
    let panel_bottom = layout.cancel.max.y as i32 + 12;
    let panel_w = panel_right - panel_x;
    draw_pes_panel(
        fb,
        theme,
        panel_x,
        panel_y,
        panel_w,
        panel_bottom - panel_y,
        Some("FORMACIÓN"),
    );
    // El nombre del equipo va en la franja del título, alineado a la derecha:
    // la lista de presets arranca justo debajo del panel (su posición fija el
    // layout de rb-ui, el mismo que usa el hit-test) y no se puede correr.
    let name = text::truncate(team_name, panel_w - 200, 2);
    text::draw_text(
        fb,
        panel_x + panel_w - 14 - text::text_width(&name, 2),
        panel_y + 8,
        &name,
        theme.text,
        2,
    );

    for (index, (name, rect)) in layout.presets.iter().enumerate() {
        let (x, y) = (rect.min.x as i32, rect.min.y as i32);
        let (w, h) = (rect.width() as i32, rect.height() as i32);
        let active = editor.formation().name == *name;
        let hovered = hover == Some(FormationHit::Preset(index));
        if active || hovered {
            fb.fill_rounded_rect(
                x,
                y,
                w,
                h,
                5,
                if active { GOLD } else { theme.panel_border },
            );
            fb.fill_rect(x, y, 4, h, GOLD);
        } else {
            fb.fill_rounded_rect(x, y, w, h, 5, theme.panel.lerp(theme.background, 0.3));
        }
        text::draw_text(
            fb,
            x + 12,
            y + 8,
            &format!("{}. {name}", index + 1),
            if active { Color::BLACK } else { theme.text },
            1,
        );
    }

    // Resumen del editor debajo de los presets: dice formación, contexto,
    // puesto elegido y si el contexto activo es válido.
    let summary_y = layout
        .presets
        .last()
        .map(|(_, rect)| rect.max.y as i32)
        .unwrap_or(panel_y + 140)
        + 3;
    text::draw_text(fb, panel_x + 16, summary_y, &editor.summary(), theme.dim, 1);

    let info_y = layout
        .presets
        .last()
        .map(|(_, rect)| rect.max.y as i32)
        .unwrap_or(panel_y + 140)
        + 26;
    text::draw_text(fb, panel_x + 16, info_y, "PUESTO ELEGIDO", theme.dim, 1);
    if let Some(slot) = editor.selected_slot() {
        text::draw_text(
            fb,
            panel_x + 16,
            info_y + 18,
            &format!(
                "{} · x {:.2} · y {:.2}",
                slot.position.short(),
                slot.x,
                slot.y
            ),
            theme.text,
            2,
        );
    }
    text::draw_text(
        fb,
        panel_x + 16,
        info_y + 42,
        &format!("{} de {}", editor.selected() + 1, editor.slots().len()),
        theme.dim,
        1,
    );

    // Validación: primero los problemas del contexto activo y el total.
    let issues = screen.issues();
    let all_issues = screen.all_issues();
    let mut y = info_y + 68;
    text::draw_text(
        fb,
        panel_x + 16,
        y,
        &format!("VALIDACIÓN · {} en total", all_issues.len()),
        if issues.is_empty() {
            theme.success
        } else {
            theme.error
        },
        1,
    );
    y += 16;
    if issues.is_empty() && all_issues.is_empty() {
        text::draw_text(
            fb,
            panel_x + 20,
            y,
            "· los tres contextos son válidos",
            theme.success,
            1,
        );
    } else {
        for issue in issues.iter().take(4) {
            let line = text::truncate(&format!("· {issue}"), panel_w - 40, 1);
            text::draw_text(fb, panel_x + 20, y, &line, theme.error, 1);
            y += 14;
        }
        for (context, issue) in all_issues.iter().take(3) {
            let line = text::truncate(
                &format!("· {}: {issue}", context.short_label()),
                panel_w - 40,
                1,
            );
            text::draw_text(fb, panel_x + 20, y, &line, theme.dim, 1);
            y += 14;
        }
    }

    if let Some(message) = editor.message() {
        let line = text::truncate(message, panel_w - 32, 1);
        text::draw_text(fb, panel_x + 16, y + 4, &line, theme.dim, 1);
    }

    // Ayuda de controles arriba de los botones.
    let help = editor.help_lines();
    let mut help_y = layout.save.min.y as i32 - 14 * help.len() as i32 - 12;
    for line in help {
        text::draw_text(fb, panel_x + 16, help_y, line, theme.dim, 1);
        help_y += 14;
    }

    draw_button(
        fb,
        theme,
        layout.save.min.x as i32,
        layout.save.min.y as i32,
        layout.save.width() as i32,
        layout.save.height() as i32,
        "GUARDAR",
        hover == Some(FormationHit::Save),
        true,
    );
    draw_button(
        fb,
        theme,
        layout.cancel.min.x as i32,
        layout.cancel.min.y as i32,
        layout.cancel.width() as i32,
        layout.cancel.height() as i32,
        "CANCELAR",
        hover == Some(FormationHit::Cancel),
        false,
    );
}

fn draw_formation_pitch(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32) {
    fb.fill_rect(x, y, w, h, Color::rgb(28, 96, 52));
    let line = Color::rgb(220, 230, 220);
    fb.draw_rect(x, y, w, h, line);
    fb.draw_line(x + w / 2, y, x + w / 2, y + h, line);
    fb.draw_circle(x + w / 2, y + h / 2, (h as f32 * 0.12) as i32, line);
    fb.fill_circle(x + w / 2, y + h / 2, 3, line);

    let area_w = (w as f32 * 16.5 / 105.0) as i32;
    let area_h = (h as f32 * 40.32 / 68.0) as i32;
    let area_y = y + (h - area_h) / 2;
    fb.draw_rect(x, area_y, area_w, area_h, line);
    fb.draw_rect(x + w - area_w, area_y, area_w, area_h, line);

    let small_w = (w as f32 * 5.5 / 105.0) as i32;
    let small_h = (h as f32 * 18.32 / 68.0) as i32;
    let small_y = y + (h - small_h) / 2;
    fb.draw_rect(x, small_y, small_w, small_h, line);
    fb.draw_rect(x + w - small_w, small_y, small_w, small_h, line);

    let goal_h = (h as f32 * 7.32 / 68.0) as i32;
    let goal_y = y + (h - goal_h) / 2;
    fb.draw_rect(x - 6, goal_y, 6, goal_h, line);
    fb.draw_rect(x + w, goal_y, 6, goal_h, line);
}

// ---------------------------------------------------------------------------
// Gestión de alineación (once, banco, capitán) con mouse, teclado y gamepad
// ---------------------------------------------------------------------------

/// Sección que tiene el foco en el editor de alineación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineupFocus {
    Pitch,
    List,
    /// Edición de la formación (mover puestos, contextos y presets).
    Formation,
}

/// Zona interactiva del editor de alineación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineupTarget {
    /// Puesto de la cancha (índice de slot).
    Pitch(usize),
    /// Fila del banco/reservas.
    List(usize),
    /// Flecha de scroll de la lista (-1 arriba, 1 abajo).
    ScrollList(isize),
    /// Chip de formación predefinida.
    Preset(usize),
    /// Pestaña de contexto de la formación (inicio/con pelota/sin pelota).
    Context(rb_data::FormationContext),
    Auto,
    Captain,
    Save,
    Cancel,
}

#[derive(Debug, Clone, Copy)]
struct LineupHitBox {
    target: LineupTarget,
    rect: rb_render::MenuHit,
}

fn hit_contains(rect: rb_render::MenuHit, x: i32, y: i32) -> bool {
    let (rx, ry, rw, rh) = rect;
    x >= rx && x < rx + rw && y >= ry && y < ry + rh
}

fn lineup_hit_test(hits: &[LineupHitBox], x: i32, y: i32) -> Option<LineupTarget> {
    hits.iter()
        .find(|hit| hit_contains(hit.rect, x, y))
        .map(|hit| hit.target)
}

/// Cancha vertical para el editor de alineación: arco propio abajo.
fn draw_vertical_pitch(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32) {
    let light = Color::rgb(38, 112, 62);
    let dark = Color::rgb(31, 96, 52);
    for row in 0..h {
        let band = (row / 26) % 2;
        fb.fill_rect(x, y + row, w, 1, if band == 0 { light } else { dark });
    }
    let line = Color::rgb(225, 236, 225);
    fb.draw_rect(x, y, w, h, line);
    fb.draw_line(x, y + h / 2, x + w, y + h / 2, line);
    fb.draw_circle(x + w / 2, y + h / 2, (w as f32 * 0.13) as i32, line);
    fb.fill_circle(x + w / 2, y + h / 2, 3, line);

    let area_w = (w as f32 * 0.58) as i32;
    let area_h = (h as f32 * 0.15) as i32;
    let area_x = x + (w - area_w) / 2;
    fb.draw_rect(area_x, y, area_w, area_h, line);
    fb.draw_rect(area_x, y + h - area_h, area_w, area_h, line);
    let small_w = (w as f32 * 0.28) as i32;
    let small_h = (h as f32 * 0.06) as i32;
    let small_x = x + (w - small_w) / 2;
    fb.draw_rect(small_x, y, small_w, small_h, line);
    fb.draw_rect(small_x, y + h - small_h, small_w, small_h, line);
    let goal_w = (w as f32 * 0.16) as i32;
    fb.draw_rect(x + (w - goal_w) / 2, y - 6, goal_w, 6, line);
    fb.draw_rect(x + (w - goal_w) / 2, y + h, goal_w, 6, line);
}

/// Posición en pantalla de un slot de formación dentro de la cancha vertical.
fn lineup_slot_xy(
    formation: &rb_data::Formation,
    index: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> (i32, i32) {
    let slot = formation
        .slots
        .get(index)
        .or_else(|| formation.slots.last());
    match slot {
        Some(slot) => (
            x + (slot.y * w as f32) as i32,
            y + h - (slot.x * h as f32) as i32,
        ),
        None => (x + w / 2, y + h / 2),
    }
}

/// Coordenadas normalizadas de formación `(x, y)` desde un punto de la cancha.
///
/// La cancha vertical dibuja `x` hacia arriba (arco rival arriba) e `y` hacia
/// la derecha, así que la conversión invierte la vertical de la pantalla.
fn pitch_fraction(pitch: (i32, i32, i32, i32), x: i32, y: i32) -> (f32, f32) {
    let (px, py, pw, ph) = pitch;
    let nx = ((py + ph - y) as f32 / ph.max(1) as f32).clamp(0.0, 1.0);
    let ny = ((x - px) as f32 / pw.max(1) as f32).clamp(0.0, 1.0);
    (nx, ny)
}

/// Puesto más cercano en la dirección `(dx, dy)` sobre la cancha.
fn step_pitch_slot(formation: &rb_data::Formation, current: usize, dx: isize, dy: isize) -> usize {
    let count = formation.slots.len().min(11);
    if count == 0 {
        return 0;
    }
    let current = current.min(count - 1);
    let origin = &formation.slots[current];
    let mut best: Option<(usize, f32)> = None;
    for (index, slot) in formation.slots.iter().take(count).enumerate() {
        if index == current {
            continue;
        }
        let delta_x = slot.x - origin.x;
        let delta_y = slot.y - origin.y;
        let forward = match (dx, dy) {
            (0, 1) => delta_x > 0.01,   // arriba en pantalla = ataque
            (0, -1) => delta_x < -0.01, // abajo = arco propio
            (1, 0) => delta_y > 0.01,   // derecha
            (-1, 0) => delta_y < -0.01, // izquierda
            _ => false,
        };
        if !forward {
            continue;
        }
        let primary = (delta_x * dx as f32 + delta_y * dy as f32).abs();
        let secondary = (delta_y * dx as f32 - delta_x * dy as f32).abs();
        let score = primary + secondary * 1.6;
        if best.map(|(_, s)| score < s).unwrap_or(true) {
            best = Some((index, score));
        }
    }
    best.map(|(index, _)| index).unwrap_or(current)
}

/// Jugador bajo el cursor según la sección activa.
fn lineup_current(
    lineup: &rb_ui::Lineup,
    focus: LineupFocus,
    pitch: usize,
    list: usize,
) -> Option<PlayerId> {
    match focus {
        LineupFocus::Pitch => lineup.starters.get(pitch).copied(),
        LineupFocus::List => lineup.bench.get(list).copied(),
        // En modo formación el puesto elegido sigue siendo un titular.
        LineupFocus::Formation => lineup.starters.get(pitch).copied(),
    }
}

/// Intercambia o elige un jugador, usando `picked` como portapapeles.
fn lineup_pick_or_swap(
    lineup: &mut rb_ui::Lineup,
    world: &World,
    team: TeamId,
    formation: &rb_data::Formation,
    picked: &mut Option<PlayerId>,
    target: PlayerId,
) -> bool {
    match *picked {
        None => {
            *picked = Some(target);
            false
        }
        Some(previous) if previous == target => {
            *picked = None;
            false
        }
        Some(previous) => {
            let swapped = lineup.swap(previous, target);
            if swapped {
                lineup.fix(world, team, formation);
            }
            *picked = None;
            swapped
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn lineup_editor(
    window: &mut Window,
    fb: &mut Framebuffer,
    world: &mut World,
    lineups: &mut rb_ui::LineupBook,
    team_id: TeamId,
    theme: &Theme,
    audio: &mut AudioEngine,
) -> io::Result<bool> {
    // Un solo editor del once inicial: formación (tres contextos, presets y
    // puestos) y alineación (titulares, banco y capitán) en la misma pantalla.
    let mut formation_editor = rb_ui::FormationEditor::new(rb_ui::formation_of(world, team_id));
    // Se recalcula del editor al inicio de cada cuadro (contexto activo).
    let mut formation;
    let mut lineup = lineups.get_or_auto(world, team_id);
    let mut focus = LineupFocus::Pitch;
    let mut pitch_cursor = 0usize;
    let mut list_cursor = 0usize;
    let mut picked: Option<PlayerId> = None;
    let mut hover: Option<LineupTarget> = None;
    let mut pad_buttons = GamepadButtons::NONE;
    // Arrastre de un puesto con el mouse en el modo formación.
    let mut dragging_slot = false;
    let kit = kit_color(world, team_id, false);

    loop {
        formation = formation_editor.formation().clone();
        // La cancha muestra el contexto activo (inicio/con pelota/sin pelota),
        // igual que el editor de formación del partido.
        let context_slots = formation.context_slots(formation_editor.context()).to_vec();
        formation.slots = context_slots;
        let LineupEditorLayout { hits, pitch } = render_lineup_editor(
            fb,
            world,
            team_id,
            &formation,
            formation_editor.context(),
            &lineup,
            focus,
            pitch_cursor,
            list_cursor,
            picked,
            hover,
            kit,
            theme,
            formation_editor.issues().first().cloned(),
        );
        window.present(fb);

        let mut save = false;
        let mut cancel = false;
        let mut list_len = lineup.bench.len();

        for event in window.poll_events() {
            match event {
                InputEvent::Close => {
                    window.close();
                    return Ok(false);
                }
                InputEvent::Resize { .. } => {}
                InputEvent::MouseMove { x, y } => {
                    if dragging_slot {
                        // Arrastre libre del puesto elegido dentro de la cancha.
                        let (nx, ny) = pitch_fraction(pitch, x, y);
                        formation_editor.place_selected(nx, ny);
                    } else {
                        hover = lineup_hit_test(&hits, x, y);
                    }
                }
                InputEvent::MouseUp { .. } => dragging_slot = false,
                InputEvent::MouseDown {
                    button: rb_render::MouseButton::Left,
                    x,
                    y,
                } => {
                    let Some(target) = lineup_hit_test(&hits, x, y) else {
                        continue;
                    };
                    hover = Some(target);
                    match target {
                        LineupTarget::Pitch(index) => {
                            if focus == LineupFocus::Formation {
                                pitch_cursor = index;
                                formation_editor.select(index);
                                dragging_slot = true;
                                audio.play(Sound::UiMove);
                            } else if let Some(id) = lineup.starters.get(index).copied() {
                                focus = LineupFocus::Pitch;
                                pitch_cursor = index;
                                if lineup_pick_or_swap(
                                    &mut lineup,
                                    world,
                                    team_id,
                                    &formation,
                                    &mut picked,
                                    id,
                                ) {
                                    audio.play(Sound::UiSelect);
                                } else {
                                    audio.play(Sound::UiMove);
                                }
                            } else {
                                focus = LineupFocus::Pitch;
                                pitch_cursor = index;
                            }
                        }
                        LineupTarget::List(index) => {
                            focus = LineupFocus::List;
                            list_cursor = index;
                            if let Some(id) = lineup.bench.get(index).copied() {
                                if lineup_pick_or_swap(
                                    &mut lineup,
                                    world,
                                    team_id,
                                    &formation,
                                    &mut picked,
                                    id,
                                ) {
                                    audio.play(Sound::UiSelect);
                                } else {
                                    audio.play(Sound::UiMove);
                                }
                            }
                        }
                        LineupTarget::ScrollList(dir) => {
                            list_cursor = scroll_index(list_cursor, list_len, dir * 4);
                            audio.play(Sound::UiMove);
                        }
                        LineupTarget::Preset(index) => {
                            if let Some(name) = rb_data::Formation::preset_names().get(index) {
                                formation_editor.apply_preset(name);
                                formation = formation_editor.formation().clone();
                                lineup.reassign_to_formation(world, &formation);
                                focus = LineupFocus::Formation;
                                audio.play(Sound::UiSelect);
                            }
                        }
                        LineupTarget::Context(context) => {
                            formation_editor.set_context(context);
                            focus = LineupFocus::Formation;
                            audio.play(Sound::UiMove);
                        }
                        LineupTarget::Auto => {
                            lineup = rb_ui::Lineup::auto(world, team_id, &formation);
                            picked = None;
                            audio.play(Sound::UiSelect);
                        }
                        LineupTarget::Captain => {
                            if let Some(id) =
                                lineup_current(&lineup, focus, pitch_cursor, list_cursor)
                            {
                                if lineup.set_captain(id) {
                                    audio.play(Sound::UiSelect);
                                }
                            }
                        }
                        LineupTarget::Save => save = true,
                        LineupTarget::Cancel => cancel = true,
                    }
                }
                InputEvent::KeyDown(key) => match key {
                    Key::Tab => {
                        focus = match focus {
                            LineupFocus::Pitch => LineupFocus::List,
                            LineupFocus::List => LineupFocus::Formation,
                            LineupFocus::Formation => LineupFocus::Pitch,
                        };
                        if focus == LineupFocus::Formation {
                            formation_editor
                                .select(pitch_cursor.min(formation.slots.len().saturating_sub(1)));
                        }
                        audio.play(Sound::UiMove);
                    }
                    Key::Up | Key::W => match focus {
                        LineupFocus::Pitch => {
                            pitch_cursor = step_pitch_slot(&formation, pitch_cursor, 0, 1);
                            audio.play(Sound::UiMove);
                        }
                        LineupFocus::List => {
                            list_cursor = scroll_index(list_cursor, list_len, -1);
                            audio.play(Sound::UiMove);
                        }
                        LineupFocus::Formation => {
                            formation_editor.move_selected(0.0, 0.02);
                            audio.play(Sound::UiMove);
                        }
                    },
                    Key::Down | Key::S => match focus {
                        LineupFocus::Pitch => {
                            pitch_cursor = step_pitch_slot(&formation, pitch_cursor, 0, -1);
                            audio.play(Sound::UiMove);
                        }
                        LineupFocus::List => {
                            list_cursor = scroll_index(list_cursor, list_len, 1);
                            audio.play(Sound::UiMove);
                        }
                        LineupFocus::Formation => {
                            formation_editor.move_selected(0.0, -0.02);
                            audio.play(Sound::UiMove);
                        }
                    },
                    Key::Left | Key::A => match focus {
                            LineupFocus::Pitch => {
                                pitch_cursor = step_pitch_slot(&formation, pitch_cursor, -1, 0);
                                audio.play(Sound::UiMove);
                            }
                            LineupFocus::Formation => {
                                formation_editor.move_selected(-0.02, 0.0);
                                audio.play(Sound::UiMove);
                            }
                            LineupFocus::List => {}
                    },
                    Key::Right | Key::D => match focus {
                            LineupFocus::Pitch => {
                                pitch_cursor = step_pitch_slot(&formation, pitch_cursor, 1, 0);
                                audio.play(Sound::UiMove);
                            }
                            LineupFocus::Formation => {
                                formation_editor.move_selected(0.02, 0.0);
                                audio.play(Sound::UiMove);
                            }
                            LineupFocus::List => {}
                    },
                    Key::Space | Key::X => {
                        match focus {
                            LineupFocus::Formation => {
                                // En formación, el botón rota el puesto del slot.
                                formation_editor.cycle_position(1);
                                audio.play(Sound::UiMove);
                            }
                            _ => {
                                if let Some(id) =
                                    lineup_current(&lineup, focus, pitch_cursor, list_cursor)
                                {
                                    if lineup_pick_or_swap(
                                        &mut lineup,
                                        world,
                                        team_id,
                                        &formation,
                                        &mut picked,
                                        id,
                                    ) {
                                        audio.play(Sound::UiSelect);
                                    } else {
                                        audio.play(Sound::UiMove);
                                    }
                                }
                            }
                        }
                    }
                    Key::C => {
                        if let Some(id) = lineup_current(&lineup, focus, pitch_cursor, list_cursor)
                        {
                            if lineup.set_captain(id) {
                                audio.play(Sound::UiSelect);
                            }
                        }
                    }
                    Key::Z => {
                        if focus == LineupFocus::Formation {
                            formation_editor.select(pitch_cursor.saturating_sub(1));
                            pitch_cursor = pitch_cursor.saturating_sub(1);
                            audio.play(Sound::UiMove);
                        } else {
                            lineup = rb_ui::Lineup::auto(world, team_id, &formation);
                            picked = None;
                            audio.play(Sound::UiSelect);
                        }
                    }
                    // En formación: Q/E cambian de contexto y P rota el puesto.
                    Key::Q | Key::E if focus == LineupFocus::Formation => {
                        formation_editor.cycle_context(if key == Key::Q { -1 } else { 1 });
                        audio.play(Sound::UiMove);
                    }
                    Key::P if focus == LineupFocus::Formation => {
                        formation_editor.cycle_position(1);
                        audio.play(Sound::UiMove);
                    }
                    Key::Enter => save = true,
                    Key::Escape | Key::Backspace | Key::B => cancel = true,
                    Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 => {
                        let index = match key {
                            Key::Num1 => 0,
                            Key::Num2 => 1,
                            Key::Num3 => 2,
                            Key::Num4 => 3,
                            Key::Num5 => 4,
                            _ => 5,
                        };
                        if let Some(name) = rb_data::Formation::preset_names().get(index) {
                            formation_editor.apply_preset(name);
                            formation = formation_editor.formation().clone();
                            lineup.reassign_to_formation(world, &formation);
                            audio.play(Sound::UiSelect);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        // Gamepad: cruceta navega, A elige/intercambia, B guarda y sale,
        // X auto, Y capitán, LB/RB cambia de sección.
        if let Some(pad) = window.poll_gamepads()[0] {
            let buttons = pad.buttons;
            let edge = |now: bool, before: bool| now && !before;
            if edge(buttons.dpad_up, pad_buttons.dpad_up) {
                match focus {
                    LineupFocus::Pitch => {
                        pitch_cursor = step_pitch_slot(&formation, pitch_cursor, 0, 1)
                    }
                    LineupFocus::List => list_cursor = scroll_index(list_cursor, list_len, -1),
                    LineupFocus::Formation => {
                        formation_editor.move_selected(0.0, 0.02);
                    }
                }
            }
            if edge(buttons.dpad_down, pad_buttons.dpad_down) {
                match focus {
                    LineupFocus::Pitch => {
                        pitch_cursor = step_pitch_slot(&formation, pitch_cursor, 0, -1)
                    }
                    LineupFocus::List => list_cursor = scroll_index(list_cursor, list_len, 1),
                    LineupFocus::Formation => {
                        formation_editor.move_selected(0.0, -0.02);
                    }
                }
            }
            if edge(buttons.dpad_left, pad_buttons.dpad_left) {
                match focus {
                    LineupFocus::Pitch => {
                        pitch_cursor = step_pitch_slot(&formation, pitch_cursor, -1, 0)
                    }
                    LineupFocus::Formation => {
                        formation_editor.move_selected(-0.02, 0.0);
                    }
                    LineupFocus::List => {}
                }
            }
            if edge(buttons.dpad_right, pad_buttons.dpad_right) {
                match focus {
                    LineupFocus::Pitch => {
                        pitch_cursor = step_pitch_slot(&formation, pitch_cursor, 1, 0)
                    }
                    LineupFocus::Formation => {
                        formation_editor.move_selected(0.02, 0.0);
                    }
                    LineupFocus::List => {}
                }
            }
            if edge(buttons.left_shoulder, pad_buttons.left_shoulder)
                || edge(buttons.right_shoulder, pad_buttons.right_shoulder)
            {
                focus = match focus {
                    LineupFocus::Pitch => LineupFocus::List,
                    LineupFocus::List => LineupFocus::Formation,
                    LineupFocus::Formation => LineupFocus::Pitch,
                };
            }
            if edge(buttons.a, pad_buttons.a) {
                if focus == LineupFocus::Formation {
                    formation_editor.cycle_position(1);
                } else if let Some(id) = lineup_current(&lineup, focus, pitch_cursor, list_cursor) {
                    let _ = lineup_pick_or_swap(
                        &mut lineup,
                        world,
                        team_id,
                        &formation,
                        &mut picked,
                        id,
                    );
                }
            }
            if edge(buttons.x, pad_buttons.x) {
                if focus == LineupFocus::Formation {
                    let next = (pitch_cursor + 1).min(formation.slots.len().saturating_sub(1));
                    pitch_cursor = next;
                    formation_editor.select(next);
                } else {
                    lineup = rb_ui::Lineup::auto(world, team_id, &formation);
                    picked = None;
                }
            }
            if edge(buttons.y, pad_buttons.y) {
                if let Some(id) = lineup_current(&lineup, focus, pitch_cursor, list_cursor) {
                    lineup.set_captain(id);
                }
            }
            if edge(buttons.b, pad_buttons.b) {
                save = true;
            }
            if edge(buttons.start, pad_buttons.start) {
                cancel = true;
            }
            pad_buttons = buttons;
            list_len = lineup.bench.len();
        }

        if save && formation_editor.can_save() {
            // La formación editada (tres contextos) se guarda en el equipo y
            // la alineación se repara contra la formación final.
            formation_editor.save_to(world, team_id);
            formation = formation_editor.formation().clone();
            lineup.fix(world, team_id, &formation);
            lineups.set(team_id, lineup);
            audio.play(Sound::UiSelect);
            return Ok(true);
        }
        if save {
            // Formación inválida: el motivo queda en pantalla y no se sale.
            audio.play(Sound::UiMove);
        }
        if cancel {
            return Ok(false);
        }
        pitch_cursor = pitch_cursor.min(formation.slots.len().saturating_sub(1));
        list_cursor = list_cursor.min(lineup.bench.len().saturating_sub(1));
        std::thread::sleep(Duration::from_millis(16));
    }
}

fn scroll_index(cursor: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    (cursor as isize + delta).clamp(0, len as isize - 1) as usize
}

/// Zonas interactivas y cancha del editor del once inicial.
#[derive(Debug, Clone, Default)]
struct LineupEditorLayout {
    hits: Vec<LineupHitBox>,
    /// Rectángulo de la cancha `(x, y, ancho, alto)`: el arrastre de puestos
    /// convierte el mouse a coordenadas normalizadas con esto.
    pitch: (i32, i32, i32, i32),
}

/// Dibuja el editor del once inicial y devuelve las zonas interactivas.
#[allow(clippy::too_many_arguments)]
fn render_lineup_editor(
    fb: &mut Framebuffer,
    world: &World,
    team_id: TeamId,
    formation: &rb_data::Formation,
    context: rb_data::FormationContext,
    lineup: &rb_ui::Lineup,
    focus: LineupFocus,
    pitch_cursor: usize,
    list_cursor: usize,
    picked: Option<PlayerId>,
    hover: Option<LineupTarget>,
    kit: Color,
    theme: &Theme,
    issue: Option<String>,
) -> LineupEditorLayout {
    let mut hits: Vec<LineupHitBox> = Vec::new();
    draw_menu_background(fb, theme);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let team = world.team(team_id);
    let team_name = team.map(|team| team.name.clone()).unwrap_or_default();
    let header_y = draw_pes_header(
        fb,
        theme,
        "Once inicial",
        &format!("{team_name} · formación y alineación"),
        &formation.name,
    );

    // Cancha.
    let pitch_x = 40;
    let pitch_y = header_y;
    let pitch_w = 640;
    let pitch_h = height - pitch_y - 150;
    draw_pes_panel(
        fb,
        theme,
        pitch_x - 12,
        pitch_y - 12,
        pitch_w + 24,
        pitch_h + 24,
        None,
    );
    draw_vertical_pitch(fb, pitch_x, pitch_y, pitch_w, pitch_h);

    for index in 0..formation.slots.len().min(11) {
        let (px, py) = lineup_slot_xy(formation, index, pitch_x, pitch_y, pitch_w, pitch_h);
        let px = px.clamp(pitch_x + 42, pitch_x + pitch_w - 42);
        let py = py.clamp(pitch_y + 30, pitch_y + pitch_h - 36);
        let id = lineup.starters.get(index).copied();
        let player = id.and_then(|id| world.player(id));
        // El puesto elegido se resalta tanto en modo alineación como formación.
        let selected =
            matches!(focus, LineupFocus::Pitch | LineupFocus::Formation) && pitch_cursor == index;
        let hovered = hover == Some(LineupTarget::Pitch(index));
        let is_picked = picked.is_some() && picked == id;
        let is_captain = lineup.captain.is_some() && lineup.captain == id;
        let token_kit = player
            .map(|player| {
                if player.position.is_goalkeeper() {
                    kit_color(world, team_id, true)
                } else {
                    kit
                }
            })
            .unwrap_or(theme.panel_border);
        let number = player.map(|player| player.number).unwrap_or(0);
        let name = player
            .map(|player| player.shirt_name.clone())
            .unwrap_or_else(|| "VACANTE".into());
        let overall = player.map(|player| player.overall()).unwrap_or(0);

        // Sombra y ficha.
        fb.fill_circle(px + 2, py + 3, 20, Color::rgb(8, 16, 10));
        fb.fill_circle(px, py, 19, token_kit);
        fb.draw_circle(px, py, 19, Color::rgb(12, 12, 12));
        if selected || hovered {
            fb.draw_circle(px, py, 22, GOLD);
            fb.draw_circle(px, py, 23, GOLD.shade(0.7));
        }
        if is_picked {
            fb.draw_circle(px, py, 26, Color::WHITE);
        }
        let label = format!("{number}");
        text::draw_text(
            fb,
            px - text::text_width(&label, 2) / 2,
            py - 7,
            &label,
            Color::WHITE,
            2,
        );
        // Placa con el nombre.
        let plate_w = 96;
        fb.fill_rounded_rect(
            px - plate_w / 2,
            py + 22,
            plate_w,
            18,
            4,
            Color::rgb(10, 16, 26),
        );
        let short = text::truncate(&name, plate_w - 10, 1);
        text::draw_text(
            fb,
            px - text::text_width(&short, 1) / 2,
            py + 27,
            &short,
            theme.text,
            1,
        );
        // Overall y capitán.
        fb.fill_circle(px + 20, py - 16, 10, Color::rgb(12, 20, 32));
        fb.draw_circle(px + 20, py - 16, 10, GOLD);
        let ov = format!("{overall}");
        text::draw_text(
            fb,
            px + 20 - text::text_width(&ov, 1) / 2,
            py - 20,
            &ov,
            GOLD,
            1,
        );
        if is_captain {
            fb.fill_circle(px - 20, py - 16, 9, GOLD);
            text::draw_text(fb, px - 23, py - 20, "C", Color::BLACK, 1);
        }
        // Posición del puesto.
        if let Some(slot) = formation.slots.get(index) {
            text::draw_text(
                fb,
                px - text::text_width(slot.position.short(), 1) / 2,
                py + 43,
                slot.position.short(),
                theme.dim,
                1,
            );
        }
        hits.push(LineupHitBox {
            target: LineupTarget::Pitch(index),
            rect: (px - 28, py - 28, 56, 76),
        });
    }

    // Panel derecho: banco y estadísticas.
    let panel_x = pitch_x + pitch_w + 36;
    let panel_y = header_y;
    let panel_w = width - panel_x - 40;
    let panel_h = pitch_h;
    draw_pes_panel(
        fb,
        theme,
        panel_x,
        panel_y,
        panel_w,
        panel_h,
        Some("BANCO / RESERVAS"),
    );

    // Ficha del equipo.
    if let Some(team) = team {
        let primary = Color::from_hex(&team.colors.primary).unwrap_or(theme.accent);
        let secondary = Color::from_hex(&team.colors.secondary).unwrap_or(Color::WHITE);
        rb_render::draw_team_crest(
            fb,
            panel_x + 16,
            panel_y + 38,
            56,
            &team.name,
            primary,
            secondary,
        );
        let name = text::truncate(&team.name, panel_w - 150, 2);
        text::draw_text(fb, panel_x + 84, panel_y + 40, &name, theme.text, 2);
        let captain = lineup
            .captain
            .and_then(|id| world.player(id))
            .map(|player| format!("{} {}", player.number, player.shirt_name))
            .unwrap_or_else(|| "-".into());
        text::draw_text(
            fb,
            panel_x + 84,
            panel_y + 64,
            &format!(
                "XI {} · BANCO {} · CAP {}",
                lineup.overall(world),
                lineup.bench_overall(world),
                captain
            ),
            theme.dim,
            1,
        );
    }

    // Pestañas de contexto de la formación: el mismo once dibujado para el
    // inicio, con pelota y sin pelota (los tres contextos de PES).
    let tab_y = panel_y + 92;
    let tab_gap = 8;
    let tab_w = (panel_w - 32 - tab_gap * 2) / 3;
    for (index, ctx) in rb_data::FormationContext::ALL.iter().enumerate() {
        let tx = panel_x + 16 + index as i32 * (tab_w + tab_gap);
        let active = *ctx == context;
        let hovered = hover == Some(LineupTarget::Context(*ctx));
        let fill = if active {
            GOLD
        } else if hovered {
            theme.accent.shade(0.40)
        } else {
            theme.panel_border
        };
        fb.fill_rounded_rect(tx, tab_y, tab_w, 24, 5, fill);
        let label = ctx.label();
        text::draw_text(
            fb,
            tx + (tab_w - text::text_width(label, 1)) / 2,
            tab_y + 8,
            label,
            if active { Color::BLACK } else { theme.text },
            1,
        );
        hits.push(LineupHitBox {
            target: LineupTarget::Context(*ctx),
            rect: (tx, tab_y, tab_w, 24),
        });
    }

    let list_top = panel_y + 130;
    let list_bottom = panel_y + panel_h - 116;
    let row_h = 30;
    let visible = (((list_bottom - list_top) / row_h).max(1)) as usize;
    let start = menu_window_start(lineup.bench.len(), list_cursor, visible);
    let list_x = panel_x + 16;
    let list_w = panel_w - 48;
    for row in 0..visible {
        let index = start + row;
        let Some(id) = lineup.bench.get(index) else {
            break;
        };
        let Some(player) = world.player(*id) else {
            continue;
        };
        let row_y = list_top + row as i32 * row_h;
        let selected = focus == LineupFocus::List && list_cursor == index;
        let hovered = hover == Some(LineupTarget::List(index));
        let is_picked = picked == Some(*id);
        if selected || hovered {
            fb.fill_rounded_rect(
                list_x,
                row_y,
                list_w,
                row_h - 4,
                5,
                if selected {
                    theme.accent.shade(0.30)
                } else {
                    theme.panel_border
                },
            );
            fb.fill_rect(list_x, row_y, 4, row_h - 4, GOLD);
        } else if row % 2 == 0 {
            fb.fill_rounded_rect(
                list_x,
                row_y,
                list_w,
                row_h - 4,
                5,
                theme.panel.lerp(theme.background, 0.3),
            );
        }
        if is_picked {
            fb.draw_rect(list_x, row_y, list_w, row_h - 4, Color::WHITE);
        }
        let number = format!("{}", player.number);
        fb.fill_rounded_rect(list_x + 8, row_y + 6, 26, 16, 4, theme.panel_border);
        text::draw_text(
            fb,
            list_x + 8 + (26 - text::text_width(&number, 1)) / 2,
            row_y + 11,
            &number,
            theme.text,
            1,
        );
        // Posiciones múltiples: la natural y las secundarias (`CMF/AMF`).
        let positions = rb_ui::positions_label(player);
        text::draw_text(
            fb,
            list_x + 42,
            row_y + 11,
            &text::truncate(&positions, 12, 1),
            theme.accent,
            1,
        );
        let name = text::truncate(&player.name, list_w - 175, 1);
        text::draw_text(fb, list_x + 122, row_y + 11, &name, theme.text, 1);
        let ov = format!("{}", player.overall());
        text::draw_text(
            fb,
            list_x + list_w - 28,
            row_y + 11,
            &ov,
            if selected { GOLD } else { theme.dim },
            1,
        );
        hits.push(LineupHitBox {
            target: LineupTarget::List(index),
            rect: (list_x, row_y, list_w, row_h - 4),
        });
    }
    // Flechas de scroll (la rueda del mouse no llega por la capa de ventana).
    if start > 0 {
        let rect = (list_x + list_w - 18, list_top - 18, 18, 16);
        fb.fill_rounded_rect(rect.0, rect.1, rect.2, rect.3, 3, theme.panel_border);
        text::draw_text(fb, rect.0 + 6, rect.1 + 4, "^", theme.text, 1);
        hits.push(LineupHitBox {
            target: LineupTarget::ScrollList(-1),
            rect,
        });
    }
    if start + visible < lineup.bench.len() {
        let rect = (list_x + list_w - 18, list_bottom - 18, 18, 16);
        fb.fill_rounded_rect(rect.0, rect.1, rect.2, rect.3, 3, theme.panel_border);
        text::draw_text(fb, rect.0 + 6, rect.1 + 4, "v", theme.text, 1);
        hits.push(LineupHitBox {
            target: LineupTarget::ScrollList(1),
            rect,
        });
    }
    // Barra de scroll.
    if lineup.bench.len() > visible {
        let track_h = (list_bottom - list_top - 20).max(10);
        let track_x = panel_x + panel_w - 18;
        fb.fill_rect(track_x, list_top, 4, track_h, theme.panel_border);
        let thumb_h = (track_h as f32 * visible as f32 / lineup.bench.len() as f32) as i32;
        let max_start = lineup.bench.len().saturating_sub(visible).max(1);
        let thumb_y =
            list_top + ((track_h - thumb_h) as f32 * start as f32 / max_start as f32) as i32;
        fb.fill_rect(track_x, thumb_y, 4, thumb_h.max(8), GOLD);
    }

    // Resumen del once por línea.
    let summary_y = panel_y + panel_h - 104;
    fb.fill_rect(
        panel_x + 16,
        summary_y - 10,
        panel_w - 32,
        1,
        theme.panel_border,
    );
    text::draw_text(
        fb,
        panel_x + 16,
        summary_y,
        "PROMEDIO DEL ONCE",
        theme.dim,
        1,
    );
    let mut sy = summary_y + 16;
    for (label, value) in lineup_line_averages(world, lineup, formation) {
        text::draw_text(fb, panel_x + 16, sy + 1, label, theme.dim, 1);
        let bar_x = panel_x + 56;
        let bar_w = panel_w - 110;
        fb.fill_rounded_rect(bar_x, sy, bar_w, 8, 3, theme.panel_border);
        let fill = (bar_w as f32 * value as f32 / 99.0) as i32;
        fb.fill_rounded_rect(bar_x, sy, fill.max(3), 8, 3, theme.accent);
        let ov = format!("{value}");
        text::draw_text(fb, bar_x + bar_w + 10, sy + 1, &ov, theme.text, 1);
        sy += 20;
    }

    // Fila de acciones: presets de formación y botones.
    let actions_y = panel_y + panel_h + 22;
    let mut x = 40;
    for (index, name) in rb_data::Formation::preset_names().iter().enumerate() {
        let w = 72;
        let active = formation.name.starts_with(name);
        let hovered = hover == Some(LineupTarget::Preset(index));
        let fill = if active {
            GOLD
        } else if hovered {
            theme.accent.shade(0.45)
        } else {
            theme.panel_border
        };
        fb.fill_rounded_rect(x, actions_y, w, 30, 6, fill);
        fb.draw_rect(x, actions_y, w, 30, theme.panel_border);
        text::draw_text(
            fb,
            x + (w - text::text_width(name, 1)) / 2,
            actions_y + 11,
            name,
            if active { Color::BLACK } else { theme.text },
            1,
        );
        hits.push(LineupHitBox {
            target: LineupTarget::Preset(index),
            rect: (x, actions_y, w, 30),
        });
        x += w + 8;
    }

    let button_specs = [
        ("AUTO", LineupTarget::Auto, "Z"),
        ("CAPITÁN", LineupTarget::Captain, "C"),
        ("GUARDAR", LineupTarget::Save, "ENTER"),
        ("CANCELAR", LineupTarget::Cancel, "ESC"),
    ];
    let mut bx = width - 40 - 4 * 116 - 3 * 8;
    for (label, target, _key) in button_specs {
        let hovered = hover == Some(target);
        let primary = matches!(target, LineupTarget::Save);
        draw_button(fb, theme, bx, actions_y, 116, 30, label, hovered, primary);
        hits.push(LineupHitBox {
            target,
            rect: (bx, actions_y, 116, 30),
        });
        bx += 116 + 8;
    }

    // Ayuda de la alineación actual.
    let picked_text = match picked.and_then(|id| world.player(id)) {
        Some(player) => format!(
            "ELEGIDO: {} {} · elegí otro jugador para intercambiar",
            player.number, player.shirt_name
        ),
        None => "SPACE/clic: elegir e intercambiar · C: capitán · Z: auto".to_string(),
    };
    text::draw_text(fb, 40, actions_y + 42, &picked_text, theme.dim, 1);
    // Ficha del jugador bajo el cursor: posiciones, físico, estado y encaje en
    // su puesto actual. Es el detalle que faltaba para decidir cambios.
    if let Some(player) =
        lineup_current(lineup, focus, pitch_cursor, list_cursor).and_then(|id| world.player(id))
    {
        let slot = formation
            .slots
            .get(match focus {
                LineupFocus::Pitch => pitch_cursor,
                LineupFocus::List => lineup
                    .starters
                    .iter()
                    .position(|id| Some(*id) == Some(player.id))
                    .unwrap_or(pitch_cursor),
                LineupFocus::Formation => pitch_cursor,
            })
            .cloned();
        let fit = slot
            .as_ref()
            .map(|slot| {
                format!(
                    " · en {} OVR {}",
                    slot.position.short(),
                    rb_ui::position_fit(player, slot.position)
                )
            })
            .unwrap_or_default();
        let detail = format!(
            "#{} {} · {} años · {} · pie {} · {}cm/{}kg · {} · OVR {} · condición {}% · forma {:+}{}",
            player.number,
            player.shirt_name,
            player.age,
            player.nationality,
            rb_ui::foot_options()[rb_ui::foot_index(player.foot)],
            player.height_cm,
            player.weight_kg,
            rb_ui::positions_label(player),
            player.overall(),
            player.condition,
            player.form,
            fit
        );
        text::draw_text(
            fb,
            40,
            actions_y + 60,
            &text::truncate(&detail, width - 80, 1),
            theme.text,
            1,
        );
    }

    // Problema de la formación en curso (puestos superpuestos, etc.).
    if let Some(issue) = &issue {
        text::draw_text(
            fb,
            40,
            actions_y + 76,
            &text::truncate(issue, width - 80, 1),
            theme.error,
            1,
        );
    }

    let hints: &[(&str, &str)] = match focus {
        LineupFocus::Formation => &[
            ("WASD", "MOVER PUESTO"),
            ("Z/X", "ELEGIR"),
            ("Q/E", "CONTEXTO"),
            ("1-6", "PRESET"),
            ("P", "POSICIÓN"),
            ("TAB", "SECCIÓN"),
            ("ENTER", "GUARDAR"),
            ("ESC", "CANCELAR"),
        ],
        LineupFocus::Pitch | LineupFocus::List => &[
            ("WASD", "MOVER"),
            ("SPACE", "CAMBIAR"),
            ("C", "CAPITÁN"),
            ("Z", "AUTO"),
            ("TAB", "SECCIÓN"),
            ("ENTER", "GUARDAR"),
            ("ESC", "CANCELAR"),
        ],
    };
    draw_hint_bar(fb, theme, hints);
    LineupEditorLayout {
        hits,
        pitch: (pitch_x, pitch_y, pitch_w, pitch_h),
    }
}

// ---------------------------------------------------------------------------
// Entrenamiento jugable
// ---------------------------------------------------------------------------

fn map_training_drill(drill: rb_ui::TrainingDrill) -> rb_sim::TrainingDrill {
    use rb_ui::TrainingDrill as Ui;
    match drill {
        Ui::Shooting => rb_sim::TrainingDrill::Shooting,
        Ui::Passing => rb_sim::TrainingDrill::Passing,
        Ui::Dribbling => rb_sim::TrainingDrill::Dribbling,
        Ui::FreeKick => rb_sim::TrainingDrill::FreeKick,
        Ui::Sprint => rb_sim::TrainingDrill::Sprint,
        Ui::Goalkeeping => rb_sim::TrainingDrill::Goalkeeping,
    }
}

fn training_mode(
    state: &mut AppState,
    window: &mut Window,
    fb: &mut Framebuffer,
    _theme: &Theme,
    audio: &mut AudioEngine,
    drill: rb_ui::TrainingDrill,
) -> io::Result<()> {
    let player_id = state.training.player;
    let team = player_id
        .and_then(|id| state.world.player(id))
        .and_then(|p| p.team)
        .or(state.selected_team)
        .or_else(|| state.world.teams.keys().next().copied());
    let Some(team) = team else {
        return Ok(());
    };
    // El entrenamiento corta la música de menú; al salir se retoma.
    let menu_music_was_playing = audio.is_menu_music_playing();
    audio.stop_menu_music();
    let player_color = kit_color(&state.world, team, false);
    let gk_color = kit_color(&state.world, team, true);
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;

    let engine = {
        let world = &state.world;
        run_training_window(
            window,
            fb,
            world,
            team,
            map_training_drill(drill),
            player_id,
            seed,
            audio,
            player_color,
            gk_color,
        )?
    };

    state.training.attempts += engine.attempts;
    state.training.score += engine.score;
    state.training.best = state.training.best.max(engine.score);
    state.training.last = Some(rb_ui::TrainingAttempt {
        success: engine.successes > 0,
        points: engine.score,
        text: engine.summary().join(" · "),
    });
    state.record_training_result(engine.drill.label(), engine.score, engine.successes > 0);
    state.message = Some(Message::ok(format!(
        "Entrenamiento {}: {} puntos",
        engine.drill.label(),
        engine.score
    )));
    if menu_music_was_playing {
        audio.start_menu_music();
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_training_window(
    window: &mut Window,
    fb: &mut Framebuffer,
    world: &World,
    team: TeamId,
    drill: rb_sim::TrainingDrill,
    player_id: Option<PlayerId>,
    seed: u64,
    audio: &mut AudioEngine,
    player_color: Color,
    gk_color: Color,
) -> io::Result<rb_sim::TrainingEngine> {
    let mut engine = rb_sim::TrainingEngine::new(world, team, drill, player_id, seed);
    let mut pressed: HashSet<Key> = HashSet::new();
    let mut shoot_hold = 0.0f32;
    let mut pending_pass = false;
    let mut pending_dive = false;
    let mut last = Instant::now();
    let max_frames: Option<u32> = std::env::var("RUSTBALL_FRAMES")
        .ok()
        .and_then(|value| value.parse().ok());
    let mut frames = 0u32;
    // Poses suavizadas de los jugadores del ejercicio: se conservan entre frames.
    let mut pose_animator = PoseAnimator::new();

    loop {
        frames += 1;
        if max_frames.map(|max| frames > max).unwrap_or(false) {
            return Ok(engine);
        }
        for event in window.poll_events() {
            match event {
                InputEvent::Close => {
                    window.close();
                    return Ok(engine);
                }
                InputEvent::Resize { .. } => {}
                InputEvent::KeyDown(key) => {
                    pressed.insert(key);
                    match key {
                        Key::Escape => return Ok(engine),
                        Key::Space => pending_pass = true,
                        Key::J => {
                            if engine.drill == rb_sim::TrainingDrill::Goalkeeping {
                                pending_dive = true;
                            }
                        }
                        Key::Enter if engine.finished() => return Ok(engine),
                        _ => {}
                    }
                }
                InputEvent::KeyUp(key) => {
                    pressed.remove(&key);
                }
                _ => {}
            }
        }
        if !window.is_open() {
            return Ok(engine);
        }

        let now = Instant::now();
        let dt = (now - last).as_secs_f32().min(0.05);
        last = now;

        let right = pressed.contains(&Key::D) || pressed.contains(&Key::Right);
        let left = pressed.contains(&Key::A) || pressed.contains(&Key::Left);
        let up = pressed.contains(&Key::W) || pressed.contains(&Key::Up);
        let down = pressed.contains(&Key::S) || pressed.contains(&Key::Down);
        let move_dir = Vec2::new(
            (right as i32 - left as i32) as f32,
            (up as i32 - down as i32) as f32,
        );

        let mut input = PlayerInput {
            move_dir,
            sprint: pressed.contains(&Key::Shift),
            ..Default::default()
        };
        if pending_pass {
            input.pass = true;
            pending_pass = false;
            audio.play(Sound::Kick);
        }
        if pending_dive {
            input.shoot = true;
            pending_dive = false;
            audio.play(Sound::Kick);
        }
        if drill != rb_sim::TrainingDrill::Goalkeeping {
            if pressed.contains(&Key::J) {
                shoot_hold = (shoot_hold + dt).min(1.0);
            } else if shoot_hold > 0.0 {
                input.shoot = true;
                input.shot_power = (shoot_hold / 0.8).clamp(0.15, 1.0);
                shoot_hold = 0.0;
                audio.play(Sound::Kick);
            }
        }

        engine.step(dt, input);
        audio.update();
        let mut gpu_meshes: Vec<rb_render::gpu::GpuVertex> = Vec::new();
        let collect_gpu = window.gpu_active();
        // Post del cuadro: con GPU lo aplica el shader (sin GPU no hace nada).
        window.set_post(rb_render::gpu::GpuPostParams::for_scene(
            PostStyle::default(),
            (Color::BLACK, 0.0),
            0.0,
            0.0,
        ));
        render_training(
            fb,
            &engine,
            player_color,
            gk_color,
            shoot_hold,
            &mut pose_animator,
            dt,
            if collect_gpu {
                Some(&mut gpu_meshes)
            } else {
                None
            },
        );

        if engine.finished() {
            draw_overlay(
                fb,
                &menu_theme(),
                "FIN DEL ENTRENAMIENTO",
                &engine.summary(),
                "Enter para salir",
                3,
            );
            if collect_gpu && !gpu_meshes.is_empty() {
                window.present_scene(fb, &gpu_meshes);
            } else {
                window.present(fb);
            }
            loop {
                for event in window.poll_events() {
                    match event {
                        InputEvent::Close => {
                            window.close();
                            return Ok(engine);
                        }
                        InputEvent::KeyDown(Key::Enter) | InputEvent::KeyDown(Key::Escape) => {
                            return Ok(engine);
                        }
                        InputEvent::Resize { .. } => {}
                        _ => {}
                    }
                }
                std::thread::sleep(Duration::from_millis(16));
            }
        }

        if collect_gpu && !gpu_meshes.is_empty() {
            window.present_scene(fb, &gpu_meshes);
        } else {
            window.present(fb);
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

#[allow(clippy::too_many_arguments)]
fn render_training(
    fb: &mut Framebuffer,
    engine: &rb_sim::TrainingEngine,
    player_color: Color,
    gk_color: Color,
    shoot_hold: f32,
    animator: &mut PoseAnimator,
    dt: f32,
    mut gpu_meshes: Option<&mut Vec<rb_render::gpu::GpuVertex>>,
) {
    fb.clear(Color::rgb(18, 70, 34));
    let focus = if engine.drill == rb_sim::TrainingDrill::Goalkeeping {
        engine.player.pos
    } else {
        engine.ball.pos
    };
    // Mismo encuadre bajo y cercano que el partido, acotado a la cancha.
    let fx = focus.x.clamp(0.0, PITCH_LENGTH);
    let fy = focus.y.clamp(-2.0, PITCH_WIDTH + 2.0);
    // Cámara pegada al punto de acción: en el entrenamiento importa ver el
    // cuerpo del jugador y el balón, con la tribuna asomando arriba.
    let camera = Camera::new(
        rb_render::Vec3::new(fx, fy - 10.0, 4.5),
        rb_render::Vec3::new(fx, fy, 1.0),
        38f32.to_radians(),
    );
    draw_match_view(fb, &camera, &StadiumStyle::default());

    // Aros / puertas del ejercicio.
    let viewport = (fb.width() as u32, fb.height() as u32);
    for gate in &engine.gates {
        if let Some(p) = camera.project(gate.pos, viewport) {
            let radius = (gate.radius * p.scale).clamp(8.0, 80.0) as i32;
            let color = if gate.passed {
                Color::rgb(60, 140, 90)
            } else {
                Color::rgb(255, 220, 60)
            };
            fb.draw_circle(p.x as i32, p.y as i32, radius, color);
            if !gate.passed {
                fb.fill_circle(p.x as i32, p.y as i32, 3, color);
            }
        }
    }

    let mut sprites = Vec::with_capacity(6);
    let mut poses = Vec::with_capacity(6);
    let mut rigs = Vec::with_capacity(6);
    let main_color = if engine.drill == rb_sim::TrainingDrill::Goalkeeping {
        gk_color
    } else {
        player_color
    };
    // Claves separadas por rol: el muro clona al jugador (mismo PlayerId).
    let player_context = PoseContext::from_player(&engine.player, engine.ball.pos);
    let player_pose = animator.sample(
        engine.player.player_id.0 * 8,
        engine.player.pose(),
        player_context,
        dt,
    );
    rigs.push(animator.sample_rig(
        engine.player.player_id.0 * 8,
        engine.player.pose(),
        player_context,
        dt,
    ));
    sprites.push(apply_pose(
        PlayerSprite::new(engine.player.pos, engine.player.number, main_color)
            .with_facing(engine.player.facing),
        player_pose,
    ));
    poses.push(player_pose);
    if let Some(gk) = &engine.goalkeeper {
        let context = PoseContext::from_player(gk, engine.ball.pos);
        let gk_pose = animator.sample(gk.player_id.0 * 8 + 1, gk.pose(), context, dt);
        rigs.push(animator.sample_rig(gk.player_id.0 * 8 + 1, gk.pose(), context, dt));
        sprites.push(apply_pose(
            PlayerSprite::new(gk.pos, gk.number, gk_color).with_facing(gk.facing),
            gk_pose,
        ));
        poses.push(gk_pose);
    }
    for (index, defender) in engine.wall.iter().enumerate() {
        let context = PoseContext::from_player(defender, engine.ball.pos);
        let pose = animator.sample(
            defender.player_id.0 * 8 + 2 + index as u32,
            defender.pose(),
            context,
            dt,
        );
        rigs.push(animator.sample_rig(
            defender.player_id.0 * 8 + 2 + index as u32,
            defender.pose(),
            context,
            dt,
        ));
        sprites.push(apply_pose(
            PlayerSprite::new(defender.pos, defender.number, Color::rgb(70, 90, 130))
                .with_facing(defender.facing),
            pose,
        ));
        poses.push(pose);
    }
    // Jugadores 3D también en el entrenamiento, con el mismo camino que el
    // partido: mismo modelo, mismo z-buffer y mismo LOD.
    let mut figures: Vec<Figure3D> = Vec::with_capacity(sprites.len());
    for (index, ((sprite, _pose), rig)) in sprites
        .iter()
        .zip(poses.iter())
        .zip(rigs.iter())
        .enumerate()
    {
        let build = crate::player_model::PlayerBuild::for_player(
            sprite.number,
            60,
            60,
            engine.drill == rb_sim::TrainingDrill::Goalkeeping && sprite.kit == gk_color,
        );
        figures.push(Figure3D::new(
            sprite.position,
            sprite.facing,
            sprite.kit,
            crate::player_model::skin_tone(sprite.number, index as u32),
            build,
            *rig,
        ));
    }
    let scene_bounds = {
        let mut scene = Scene3D::new(fb, camera, gpu_meshes.as_deref_mut());
        scene.figures(&figures);
        scene.ball_rotated(engine.ball.pos, engine.ball.height, engine.ball.rotation);
        scene.screen_bounds()
    };
    if let Some((x0, y0, x1, y1)) = scene_bounds {
        apply_edge_aa_in(fb, EDGE_AA, Some((x0 - 2, y0 - 2, x1 + 2, y1 + 2)));
    }

    // Post-proceso de la escena, antes del HUD del ejercicio. Con GPU lo
    // aplica el shader de la ventana al presentar.
    if gpu_meshes.is_none() {
        apply_post(fb, &PostStyle::default());
    }

    // HUD.
    text::draw_text(
        fb,
        20,
        20,
        &format!(
            "{} · {} pts · combo {}",
            engine.drill.label(),
            engine.score,
            engine.combo
        ),
        Color::WHITE,
        2,
    );
    text::draw_text(
        fb,
        20,
        48,
        &format!(
            "Tiempo {:.0}s · aciertos {} · intentos {}",
            engine.time_left.max(0.0),
            engine.successes,
            engine.attempts
        ),
        Color::rgb(200, 220, 210),
        1,
    );
    if let Some(message) = &engine.message {
        text::draw_text(fb, 20, 72, message, Color::rgb(255, 230, 60), 2);
    }

    if shoot_hold > 0.0 {
        let width = 260;
        let x = 20;
        let y = fb.height() as i32 - 48;
        fb.fill_rounded_rect(x, y, width, 14, 4, Color::rgb(20, 24, 28));
        let fill = (shoot_hold / 0.8).clamp(0.0, 1.0);
        fb.fill_rect(
            x + 3,
            y + 3,
            ((width - 6) as f32 * fill) as i32,
            8,
            Color::rgb(255, 220, 40),
        );
    }

    text::draw_text(
        fb,
        20,
        fb.height() as i32 - 19,
        "WASD mover · J rematar/dive (mantener) · Espacio pasar · Shift sprint · Esc salir",
        Color::rgb(230, 240, 235),
        1,
    );
}

// ---------------------------------------------------------------------------
// Cámara del partido
// ---------------------------------------------------------------------------

/// Modos de cámara del partido, alineados con la taxonomía de PES 2017
/// (`Normal`, `Wide`, `Long`, `Vertical`, `Zoom`, `Tailing Camera`
/// Player/Ball, `Pitch Side`, `Mid Range`, `Live Broadcast`, `Blimp`,
/// `Fan View`, `3D`).
///
/// La variante `Dynamic Wide Custom` no es un modo aparte: es el ajuste de
/// altura de cámara del editor (`world.settings.camera_height`) que todos los
/// modos respetan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CameraMode {
    /// `Normal`: plano general de transmisión, bajo y cercano al césped.
    Broadcast,
    /// `Wide`: plano ancho, la cancha entera entra en cuadro.
    Wide,
    /// `Long`: lente largo, jugadores grandes y campo comprimido.
    Long,
    /// `Vertical`: picada alta desde la banda.
    Vertical,
    /// `Zoom`: plano cerrado, pegado a la línea de banda.
    Close,
    /// `Tailing Camera` con sub-opción `Player`: sigue al jugador controlado.
    FollowPlayer,
    /// `Tailing Camera` con sub-opción `Ball`: sigue al balón.
    Dynamic,
    /// `Pitch Side`: cámara a ras del césped.
    PitchSide,
    /// `Mid Range`: distancia media.
    MidRange,
    /// `Live Broadcast`: transmisión en vivo, algo más alta.
    LiveBroadcast,
    /// `Blimp`: cámara aérea del dirigible.
    Blimp,
    /// `Fan View`: vista alta desde la tribuna.
    FanView,
    /// `3D`: gran angular bajo y dramático.
    ThreeD,
}

/// Qué punto persigue la cámara antes del suavizado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusTarget {
    Ball,
    Controlled,
}

/// Parámetros que distinguen a cada modo de cámara.
///
/// `eye_y` es la posición del ojo detrás de la banda (negativo = afuera de la
/// cancha), `height_factor` escala la altura configurada y `fov_degrees` es el
/// ángulo base del lente antes de la compensación por distancia.
#[derive(Debug, Clone, Copy, PartialEq)]
struct CameraParams {
    eye_y: f32,
    height_factor: f32,
    fov_degrees: f32,
}

impl CameraMode {
    /// Todas las cámaras del partido, en el orden del ciclo de la tecla `C`.
    const ALL: [CameraMode; 13] = [
        CameraMode::Broadcast,
        CameraMode::Wide,
        CameraMode::Long,
        CameraMode::Vertical,
        CameraMode::Close,
        CameraMode::FollowPlayer,
        CameraMode::Dynamic,
        CameraMode::PitchSide,
        CameraMode::MidRange,
        CameraMode::LiveBroadcast,
        CameraMode::Blimp,
        CameraMode::FanView,
        CameraMode::ThreeD,
    ];

    fn next(self) -> Self {
        let index = Self::ALL.iter().position(|mode| *mode == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    fn label(self) -> &'static str {
        match self {
            CameraMode::Broadcast => "Transmisión",
            CameraMode::Wide => "Amplia",
            CameraMode::Long => "Larga",
            CameraMode::Vertical => "Vertical",
            CameraMode::Close => "Cercana",
            CameraMode::FollowPlayer => "Seguir jugador",
            CameraMode::Dynamic => "Seguir balón",
            CameraMode::PitchSide => "Costado",
            CameraMode::MidRange => "Rango medio",
            CameraMode::LiveBroadcast => "Transmisión en vivo",
            CameraMode::Blimp => "Dirigible",
            CameraMode::FanView => "Vista de hincha",
            CameraMode::ThreeD => "3D",
        }
    }

    /// Nombre estable en ASCII (para archivos de captura y tests).
    fn slug(self) -> &'static str {
        match self {
            CameraMode::Broadcast => "broadcast",
            CameraMode::Wide => "wide",
            CameraMode::Long => "long",
            CameraMode::Vertical => "vertical",
            CameraMode::Close => "close",
            CameraMode::FollowPlayer => "follow",
            CameraMode::Dynamic => "dynamic",
            CameraMode::PitchSide => "pitch_side",
            CameraMode::MidRange => "mid_range",
            CameraMode::LiveBroadcast => "live_broadcast",
            CameraMode::Blimp => "blimp",
            CameraMode::FanView => "fan_view",
            CameraMode::ThreeD => "three_d",
        }
    }

    fn focus_target(self) -> FocusTarget {
        match self {
            CameraMode::FollowPlayer => FocusTarget::Controlled,
            _ => FocusTarget::Ball,
        }
    }

    /// Cámaras elevadas (aéreas o picadas): no comparten los límites de altura
    /// de las de banda.
    fn is_elevated(self) -> bool {
        matches!(
            self,
            CameraMode::Vertical | CameraMode::Blimp | CameraMode::FanView
        )
    }

    fn params(self) -> CameraParams {
        let (eye_y, height_factor, fov_degrees) = match self {
            CameraMode::Broadcast => (-9.5, 1.00, 27.0),
            CameraMode::Wide => (-12.5, 1.05, 31.0),
            CameraMode::Long => (-14.0, 1.00, 21.0),
            CameraMode::Vertical => (-5.0, 3.30, 30.0),
            CameraMode::Close => (-6.5, 0.72, 24.0),
            CameraMode::FollowPlayer => (-8.0, 0.80, 25.0),
            CameraMode::Dynamic => (-11.0, 0.90, 30.0),
            CameraMode::PitchSide => (-4.0, 0.55, 27.0),
            CameraMode::MidRange => (-10.0, 0.85, 26.0),
            CameraMode::LiveBroadcast => (-11.5, 1.15, 29.0),
            CameraMode::Blimp => (-18.0, 3.20, 38.0),
            CameraMode::FanView => (-15.0, 2.30, 35.0),
            CameraMode::ThreeD => (-7.0, 0.85, 32.0),
        };
        CameraParams {
            eye_y,
            height_factor,
            fov_degrees,
        }
    }
}

/// Plano de cámara activo con transición suave al cambiar de modo.
///
/// Al elegir otra cámara no se corta el plano: durante [`Self::DURATION`] la
/// vista anterior se funde con la nueva (interpolando ojo, objetivo y lente).
#[derive(Debug, Clone, Copy, PartialEq)]
struct CameraShot {
    mode: CameraMode,
    from: Option<CameraMode>,
    /// Avance de la transición 0..1.
    blend: f32,
}

impl CameraShot {
    /// Duración de la transición entre cámaras, en segundos.
    const DURATION: f32 = 0.45;

    fn new(mode: CameraMode) -> Self {
        Self {
            mode,
            from: None,
            blend: 1.0,
        }
    }

    /// Arranca una transición de `from` a `to`.
    fn switching(from: CameraMode, to: CameraMode) -> Self {
        Self {
            mode: to,
            from: Some(from),
            blend: 0.0,
        }
    }

    /// Avanza la transición `dt` segundos.
    fn update(&mut self, dt: f32) {
        if self.from.is_none() {
            return;
        }
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.blend = (self.blend + dt / Self::DURATION).min(1.0);
        if self.blend >= 1.0 {
            self.from = None;
        }
    }

    /// Curva de la transición: arranca y termina sin salto de velocidad.
    fn eased(&self) -> f32 {
        let t = self.blend.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Cámara del cuadro: la del modo activo, mezclada con la anterior si hay
    /// transición en curso.
    fn camera(&self, focus: Vec2, camera_height: f32) -> Camera {
        let target = match_camera(self.mode, focus, camera_height);
        match self.from {
            Some(from) if self.blend < 1.0 => {
                match_camera(from, focus, camera_height).lerp(&target, self.eased())
            }
            _ => target,
        }
    }

    /// Como [`Self::camera`] pero con el zoom dinámico del último tercio según
    /// el sentido de ataque (`1` a la derecha, `-1` a la izquierda).
    fn camera_with_attack(&self, focus: Vec2, camera_height: f32, attack_direction: i8) -> Camera {
        let target = match_camera_with_attack(self.mode, focus, camera_height, attack_direction);
        match self.from {
            Some(from) if self.blend < 1.0 => {
                match_camera_with_attack(from, focus, camera_height, attack_direction)
                    .lerp(&target, self.eased())
            }
            _ => target,
        }
    }
}

impl From<CameraMode> for CameraShot {
    fn from(mode: CameraMode) -> Self {
        Self::new(mode)
    }
}

/// Altura del ojo de cámara en metros para el ajuste del editor.
///
/// El ajuste (6..30, por defecto 20) se comprime a un rango bajo (3.8..8 m):
/// las cámaras de banda quedan a ras del césped, como en PES; los modos
/// elevados lo multiplican por su propio factor.
fn camera_height_meters(camera_height: f32) -> f32 {
    (3.8 + (camera_height.clamp(6.0, 30.0) - 10.0) * 0.21).clamp(3.8, 8.0)
}

/// Foco al que apunta cada cámara antes del suavizado.
fn camera_focus(mode: CameraMode, ball: Vec2, controlled: Option<Vec2>) -> Vec2 {
    match mode.focus_target() {
        FocusTarget::Controlled => controlled.unwrap_or(ball),
        FocusTarget::Ball => ball,
    }
}

/// Acota un punto al rectángulo de la cancha.
fn clamp_to_pitch(point: Vec2) -> Vec2 {
    Vec2::new(
        point.x.clamp(0.0, PITCH_LENGTH),
        point.y.clamp(0.0, PITCH_WIDTH),
    )
}

/// Seguimiento suave del foco de cámara entre fotogramas.
///
/// El foco persigue al objetivo con amortiguación exponencial: los cambios
/// bruscos (saques, reinicios, cambios de jugador) se suavizan y el plano se
/// siente continuo, sin saltos.
#[derive(Debug, Clone, Copy)]
struct CameraRig {
    focus: Vec2,
}

impl CameraRig {
    /// Tiempo característico de respuesta, en segundos.
    const RESPONSE: f32 = 0.12;

    fn new(focus: Vec2) -> Self {
        Self {
            focus: clamp_to_pitch(focus),
        }
    }

    /// Acerca el foco al objetivo `dt` segundos después del paso anterior.
    fn update(&mut self, target: Vec2, dt: f32) {
        let target = clamp_to_pitch(target);
        let t = 1.0 - (-dt.max(0.0) / Self::RESPONSE).exp();
        self.focus = self.focus.lerp(target, t);
    }
}

/// Cámara del partido: arma la vista según el modo con el foco ya suavizado.
///
/// Estilo PES: cámara baja pegada a la línea de banda, lente largo y
/// seguimiento del balón. La distancia al césped se compensa con el zoom para
/// que la jugada no se agrande ni se achique de más cuando se va de un costado
/// al otro.
fn match_camera(mode: CameraMode, focus: Vec2, camera_height: f32) -> Camera {
    let fx = focus.x.clamp(0.0, PITCH_LENGTH);
    let fy = focus.y.clamp(-2.0, PITCH_WIDTH + 2.0);
    let height = camera_height_meters(camera_height);
    let params = mode.params();
    // Desplazamiento lateral: la cámara acompaña al balón hacia su banda sin
    // meterse en la cancha.
    let lateral = ((fy - PITCH_WIDTH * 0.5) * 0.16).clamp(-4.5, 4.5);
    let eye_y = params.eye_y + lateral;
    let eye_z = (height * params.height_factor).max(1.2);
    // Lente dinámica: cuando la jugada se va al costado opuesto la cámara se
    // aleja, así que se cierra el ángulo para acercarla; cuando viene al
    // costado cercano se abre para no marear. La respuesta es suave porque el
    // foco ya viene amortiguado.
    let distance = (fy - eye_y).abs().max(6.0);
    let zoom = (distance / 40.0).powf(0.45).clamp(0.85, 1.45);
    // Las cámaras elevadas admiten lentes más abiertos: ven la cancha entera.
    let max_fov = if mode.is_elevated() { 52.0 } else { 40.0 };
    let fov = (params.fov_degrees / zoom).clamp(14.0, max_fov);
    Camera::new(
        rb_render::Vec3::new(fx, eye_y, eye_z),
        rb_render::Vec3::new(fx, fy, 0.0),
        fov.to_radians(),
    )
}

/// Como [`match_camera`] pero cerrando apenas el plano cuando la jugada entra
/// al último tercio de ataque (zoom dinámico leve, ver
/// [`rb_render::final_third_zoom`]).
fn match_camera_with_attack(
    mode: CameraMode,
    focus: Vec2,
    camera_height: f32,
    attack_direction: i8,
) -> Camera {
    let camera = match_camera(mode, focus, camera_height);
    if mode.is_elevated() {
        // Las cámaras aéreas ya encuadran toda la cancha: no se tocan.
        return camera;
    }
    camera.zoomed(rb_render::final_third_zoom(focus, attack_direction))
}

/// Clima determinista del partido según la semilla.
fn weather_for_seed(seed: u64) -> Weather {
    match seed % 10 {
        0..=6 => Weather::Clear,
        7 | 8 => Weather::Rain,
        _ => Weather::Snow,
    }
}

/// Ambiente sonoro que corresponde al clima.
fn ambience_for_weather(weather: Weather) -> Option<AmbienceKind> {
    match weather {
        Weather::Clear => None,
        Weather::Rain => Some(AmbienceKind::Rain),
        Weather::Snow => Some(AmbienceKind::Wind),
    }
}

/// Mapea un reinicio del motor a la jugada a pelota parada del render.
fn set_piece_kind(kind: rb_sim::RestartKind) -> rb_render::SetPieceKind {
    use rb_sim::RestartKind;
    match kind {
        RestartKind::Kickoff => rb_render::SetPieceKind::Kickoff,
        RestartKind::ThrowIn => rb_render::SetPieceKind::ThrowIn,
        RestartKind::Corner => rb_render::SetPieceKind::Corner,
        RestartKind::GoalKick => rb_render::SetPieceKind::GoalKick,
        RestartKind::FreeKick => rb_render::SetPieceKind::FreeKick,
        RestartKind::Penalty => rb_render::SetPieceKind::Penalty,
    }
}

// ---------------------------------------------------------------------------
// Modo competición jugable
// ---------------------------------------------------------------------------

/// Progreso guardado de una competición jugable.
#[derive(Debug, Clone, PartialEq)]
struct CompetitionProgress {
    competition: CompetitionId,
    human: TeamId,
    seed: u64,
    season: Season,
}

fn competition_progress_path(
    dir: &std::path::Path,
    competition: CompetitionId,
) -> std::path::PathBuf {
    dir.join("seasons")
        .join(format!("competition_{}.json", competition.0))
}

fn competition_progress_to_json(progress: &CompetitionProgress) -> Json {
    Json::Obj(vec![
        (
            "competition".into(),
            Json::Num(progress.competition.0 as f64),
        ),
        ("human".into(), Json::Num(progress.human.0 as f64)),
        ("seed".into(), Json::Num(progress.seed as f64)),
        ("season".into(), progress.season.to_json()),
    ])
}

fn competition_progress_from_json(json: &Json) -> Result<CompetitionProgress, String> {
    let number = |key: &str| {
        json.get(key)
            .and_then(Json::as_f64)
            .ok_or_else(|| format!("falta '{key}' en el progreso guardado"))
    };
    let season = json.get("season").ok_or("falta la temporada guardada")?;
    Ok(CompetitionProgress {
        competition: CompetitionId(number("competition")? as u32),
        human: TeamId(number("human")? as u32),
        seed: number("seed")? as u64,
        season: Season::from_json(season)?,
    })
}

fn save_competition_progress(
    dir: &std::path::Path,
    progress: &CompetitionProgress,
) -> Result<(), String> {
    let path = competition_progress_path(dir, progress.competition);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("no se pudo crear {}: {error}", parent.display()))?;
    }
    std::fs::write(
        &path,
        competition_progress_to_json(progress).to_string_pretty(),
    )
    .map_err(|error| format!("no se pudo guardar {}: {error}", path.display()))
}

fn load_competition_progress(
    dir: &std::path::Path,
    competition: CompetitionId,
) -> Option<CompetitionProgress> {
    let path = competition_progress_path(dir, competition);
    let text = std::fs::read_to_string(path).ok()?;
    let json = rb_core::json::parse(&text).ok()?;
    competition_progress_from_json(&json).ok()
}

fn clear_competition_progress(dir: &std::path::Path, competition: CompetitionId) {
    let _ = std::fs::remove_file(competition_progress_path(dir, competition));
}

/// Guarda la competición si sigue en curso, o borra el guardado si terminó.
fn persist_competition(
    dir: &std::path::Path,
    competition: CompetitionId,
    human: TeamId,
    seed: u64,
    season: &Season,
) {
    let complete = season
        .competition(competition)
        .map(|c| c.is_complete())
        .unwrap_or(false);
    if complete {
        clear_competition_progress(dir, competition);
    } else {
        let progress = CompetitionProgress {
            competition,
            human,
            seed,
            season: season.clone(),
        };
        if let Err(error) = save_competition_progress(dir, &progress) {
            eprintln!("aviso: {error}");
        }
    }
}

/// Pregunta si continuar una competición guardada.
/// Devuelve Some(true) continuar, Some(false) empezar de nuevo, None cancelar.
fn confirm_resume(
    window: &mut Window,
    fb: &mut Framebuffer,
    theme: &Theme,
    audio: &mut AudioEngine,
    competition_name: &str,
    detail: &str,
) -> io::Result<Option<bool>> {
    let items = ["Continuar", "Empezar de nuevo"];
    let mut cursor = 0usize;
    loop {
        draw_background(fb, theme);
        let width = fb.width() as i32;
        let height = fb.height() as i32;
        let header_y = draw_header(fb, theme, competition_name, "Competición en curso", 3);
        let panel_x = 40;
        let panel_y = header_y + 8;
        let panel_w = width - 80;
        let panel_h = height - panel_y - 56;
        draw_panel(fb, theme, panel_x, panel_y, panel_w, panel_h);
        text::draw_text(fb, panel_x + 24, panel_y + 20, detail, theme.text, 2);
        let line_height = 30;
        draw_menu(
            fb,
            theme,
            panel_x + 30,
            panel_y + 80,
            panel_w - 60,
            line_height,
            &items
                .iter()
                .map(|item| item.to_string())
                .collect::<Vec<_>>(),
            cursor,
            items.len(),
            2,
        );
        draw_footer(fb, theme, "W/S mover · Enter elegir · Esc cancelar", 2);
        window.present(fb);

        for event in window.poll_events() {
            match event {
                InputEvent::Close => {
                    window.close();
                    return Ok(None);
                }
                InputEvent::Resize { .. } => {}
                InputEvent::KeyDown(Key::Up) | InputEvent::KeyDown(Key::W) => {
                    cursor = cursor.saturating_sub(1);
                    audio.play(Sound::UiMove);
                }
                InputEvent::KeyDown(Key::Down) | InputEvent::KeyDown(Key::S) => {
                    cursor = (cursor + 1).min(items.len() - 1);
                    audio.play(Sound::UiMove);
                }
                InputEvent::KeyDown(Key::Enter) => {
                    audio.play(Sound::UiSelect);
                    return Ok(Some(cursor == 0));
                }
                InputEvent::KeyDown(Key::Escape) => return Ok(None),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

fn play_competition_mode(
    state: &mut AppState,
    window: &mut Window,
    fb: &mut Framebuffer,
    theme: &Theme,
    audio: &mut AudioEngine,
    competition_id: CompetitionId,
) -> io::Result<()> {
    let Some(competition) = state.world.competition(competition_id).cloned() else {
        state.message = Some(Message::err("competición inexistente"));
        return Ok(());
    };
    if competition.teams.len() < 2 {
        state.message = Some(Message::err("la competición necesita al menos 2 equipos"));
        return Ok(());
    }
    let rules = competition.rules.clone();
    let save_dir = state.save_dir.clone();
    let fresh_seed = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    };

    let (human, mut season, mut seed) = if let Some(saved) =
        load_competition_progress(&save_dir, competition_id)
    {
        let detail = format!(
            "{} · equipo {} · {} de {} partidos jugados",
            competition.name,
            team_name(&state.world, saved.human),
            saved.season.played_count(),
            saved.season.match_count()
        );
        match confirm_resume(window, fb, theme, audio, &competition.name, &detail)? {
            Some(true) => (saved.human, saved.season, saved.seed),
            Some(false) => {
                clear_competition_progress(&save_dir, competition_id);
                let Some(human) =
                    pick_team(window, fb, &state.world, &competition.teams, theme, audio)?
                else {
                    return Ok(());
                };
                let mut season = Season::new(state.world.meta.season, SeasonConfig::default());
                if let Err(error) = season.add_competition(&state.world, competition_id) {
                    state.message = Some(Message::err(error));
                    return Ok(());
                }
                (human, season, fresh_seed())
            }
            None => return Ok(()),
        }
    } else {
        let Some(human) = pick_team(window, fb, &state.world, &competition.teams, theme, audio)?
        else {
            return Ok(());
        };
        let mut season = Season::new(state.world.meta.season, SeasonConfig::default());
        if let Err(error) = season.add_competition(&state.world, competition_id) {
            state.message = Some(Message::err(error));
            return Ok(());
        }
        (human, season, fresh_seed())
    };
    let mut message = Some(format!("Equipo: {}", team_name(&state.world, human)));

    loop {
        let complete = season
            .competition(competition_id)
            .map(|c| c.is_complete())
            .unwrap_or(false);
        draw_competition_screen(
            fb,
            &season,
            competition_id,
            human,
            &state.world,
            message.as_deref(),
            complete,
        );
        window.present(fb);

        let mut enter = false;
        let mut simulate_all = false;
        for event in window.poll_events() {
            match event {
                InputEvent::Close => {
                    persist_competition(&save_dir, competition_id, human, seed, &season);
                    window.close();
                    return Ok(());
                }
                InputEvent::Resize { .. } => {}
                InputEvent::KeyDown(Key::Escape) => {
                    persist_competition(&save_dir, competition_id, human, seed, &season);
                    return Ok(());
                }
                InputEvent::KeyDown(Key::Enter) | InputEvent::KeyDown(Key::Space) => enter = true,
                InputEvent::KeyDown(Key::S) => simulate_all = true,
                _ => {}
            }
        }

        if complete {
            if enter || simulate_all {
                clear_competition_progress(&save_dir, competition_id);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }

        if enter {
            match next_human_match(&season, competition_id, human) {
                Some((index, scheduled)) => {
                    if let Some(error) = simulate_matches(
                        &mut season,
                        &state.world,
                        competition_id,
                        human,
                        &rules,
                        Some(scheduled.date),
                        &mut seed,
                    ) {
                        message = Some(error);
                        continue;
                    }
                    let human_side = if scheduled.home == human { 0 } else { 1 };
                    // Previa: estrategia del equipo, plan del rival y resumen
                    // táctico antes de jugar (o simular) el partido.
                    let mut info = PreMatchInfo {
                        title: "Previa del partido".into(),
                        breadcrumb: String::new(),
                        context: String::new(),
                        home: scheduled.home,
                        away: scheduled.away,
                        human_side,
                        rules: rules.clone(),
                        seed,
                        allow_simulate: true,
                    };
                    info.breadcrumb = format!(
                        "{} · {} · vs {}",
                        competition.name,
                        scheduled.date,
                        team_name(&state.world, info.rival_team())
                    );
                    info.context = if info.human_side() == 0 {
                        "LOCAL".into()
                    } else {
                        "VISITANTE".into()
                    };
                    // Contexto de torneo para el relato: ronda, tabla, racha y
                    // últimos resultados de los dos equipos en la temporada.
                    let narrative = MatchNarrative::from_season(
                        &season,
                        competition_id,
                        scheduled.home,
                        scheduled.away,
                        round_label(&scheduled),
                        competition.name.clone(),
                    );
                    let score = match pre_match_screen(
                        window,
                        fb,
                        &state.world,
                        &state.lineups,
                        &info,
                        state.coach.enabled(CoachMode::Competition),
                        theme,
                        audio,
                    )? {
                        PreMatchChoice::Play => play_match(
                            window,
                            fb,
                            &state.world,
                            &state.lineups,
                            scheduled.home,
                            scheduled.away,
                            &rules,
                            rb_sim::MatchFormat::default(),
                            seed,
                            &[rb_ui::Seat::new(0, human_side)],
                            &rb_ui::MultiplayerSetup::default(),
                            false,
                            state.coach.enabled(CoachMode::Competition),
                            &narrative,
                            audio,
                        )?,
                        PreMatchChoice::Simulate(score) => score,
                        PreMatchChoice::Back => {
                            message = Some("Partido postergado.".into());
                            continue;
                        }
                    };
                    seed = seed.wrapping_add(1);
                    let mut result = score.to_result();
                    match season.record_result(competition_id, index, result) {
                        Ok(()) => {
                            message = Some(format!(
                                "{} {} - {} {}",
                                team_name(&state.world, scheduled.home),
                                result.home_goals,
                                result.away_goals,
                                team_name(&state.world, scheduled.away)
                            ));
                        }
                        Err(first) => {
                            if result.home_penalties.is_none() {
                                let (hp, ap) =
                                    penalty_guess(&state.world, scheduled.home, scheduled.away);
                                result.home_penalties = Some(hp);
                                result.away_penalties = Some(ap);
                                message = Some(
                                    match season.record_result(competition_id, index, result) {
                                        Ok(()) => format!("Serie empatada: penales {hp}-{ap}"),
                                        Err(second) => format!("{first}; {second}"),
                                    },
                                );
                            } else {
                                message = Some(first);
                            }
                        }
                    }
                }
                None => {
                    message = simulate_matches(
                        &mut season,
                        &state.world,
                        competition_id,
                        human,
                        &rules,
                        None,
                        &mut seed,
                    );
                }
            }
        } else if simulate_all {
            message = simulate_matches(
                &mut season,
                &state.world,
                competition_id,
                human,
                &rules,
                None,
                &mut seed,
            );
        }

        if enter || simulate_all {
            persist_competition(&save_dir, competition_id, human, seed, &season);
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Fila del selector de equipos: una entrada de la jerarquía (país/división) o
/// un equipo.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TeamPickRow {
    Country {
        scope: rb_ui::PickerScope,
        teams: usize,
    },
    Division {
        name: String,
        teams: usize,
    },
    Team(TeamId),
}

impl TeamPickRow {
    /// Texto de la fila (los equipos muestran solo su nombre).
    fn label(&self, world: &World) -> String {
        match self {
            TeamPickRow::Country { scope, teams } => match scope {
                rb_ui::PickerScope::National => format!("SELECCIONES NACIONALES ({teams})"),
                rb_ui::PickerScope::Country(country) => {
                    format!("{} ({teams})", country.to_uppercase())
                }
            },
            TeamPickRow::Division { name, teams } => {
                if name.is_empty() {
                    format!("Sin división ({teams})")
                } else {
                    format!("{name} ({teams})")
                }
            }
            TeamPickRow::Team(team) => world
                .team(*team)
                .map(|team| team.name.clone())
                .unwrap_or_else(|| format!("Equipo {}", team.0)),
        }
    }
}

/// Filas del selector de equipos para la rama actual de la jerarquía.
///
/// En el primer nivel lista países y selecciones; después las divisiones del
/// país elegido y por último sus equipos. El orden interno lo fija
/// [`rb_ui::team_groups`] (que respeta el filtro/orden del selector).
fn team_pick_rows(
    world: &World,
    teams: &[TeamId],
    path: &rb_ui::TeamPickerPath,
) -> Vec<TeamPickRow> {
    use rb_ui::PickerStage;
    let mut rows = Vec::new();
    match path.stage {
        PickerStage::Country => {
            for entry in rb_ui::country_entries(world, teams) {
                rows.push(TeamPickRow::Country {
                    scope: entry.scope,
                    teams: entry.teams,
                });
            }
        }
        PickerStage::Division => {
            let scope = path.scope.clone().unwrap_or(rb_ui::PickerScope::National);
            for entry in rb_ui::division_entries(world, teams, &scope) {
                rows.push(TeamPickRow::Division {
                    name: entry.name,
                    teams: entry.teams,
                });
            }
        }
        PickerStage::Team => {
            let scope = path.scope.clone().unwrap_or(rb_ui::PickerScope::National);
            let division = path.division.clone().unwrap_or_default();
            rows.extend(
                rb_ui::scope_teams(world, teams, &scope, &division)
                    .into_iter()
                    .map(TeamPickRow::Team),
            );
        }
    }
    rows
}

/// Índice navegable `dir` pasos desde `cursor`, con vuelta al principio/fin.
fn step_team_row(rows: &[TeamPickRow], cursor: usize, dir: isize) -> usize {
    let len = rows.len();
    if len == 0 {
        return 0;
    }
    let index = cursor.min(len - 1) as isize;
    ((index + dir).rem_euclid(len as isize)) as usize
}

/// Primera fila de la ventana visible del menú (misma fórmula que el renderer).
fn menu_window_start(items: usize, cursor: usize, max_visible: usize) -> usize {
    let visible = max_visible.clamp(1, items.max(1));
    if items <= visible {
        0
    } else {
        cursor.saturating_sub(visible / 2).min(items - visible)
    }
}

/// Marca con una tarjeta amarilla las filas amonestadas de un menú ya dibujado.
///
/// Usa el mismo scroll que [`draw_menu`] y pinta la tarjeta en el margen
/// izquierdo (antes del texto), así no tapa el nombre ni la energía del jugador.
#[allow(clippy::too_many_arguments)]
fn draw_menu_card_marks(
    fb: &mut Framebuffer,
    x: i32,
    width: i32,
    y: i32,
    line_height: i32,
    total: usize,
    cursor: usize,
    max_visible: usize,
    cards: &[bool],
) {
    if total == 0 || cards.is_empty() {
        return;
    }
    let visible = max_visible.clamp(1, total);
    let start = menu_window_start(total, cursor, visible);
    let card_h = (line_height - 12).clamp(6, 12);
    for row in 0..visible {
        let index = start + row;
        if !cards.get(index).copied().unwrap_or(false) {
            continue;
        }
        let row_y = y + row as i32 * line_height;
        // Al costado derecho de la fila: el izquierdo lo ocupa la barra de
        // selección del menú.
        let card_x = x + width - 6;
        fb.fill_rounded_rect(card_x, row_y + 2, 5, card_h, 1, Color::rgb(250, 210, 56));
        fb.draw_rect(card_x, row_y + 2, 5, card_h, Color::rgb(20, 20, 20));
    }
}

/// Zona interactiva del selector de equipos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickerTarget {
    Team(TeamId),
    /// Fila de la jerarquía (país o división): entra al nivel siguiente.
    Row(usize),
    Scroll(isize),
}

#[derive(Debug, Clone, Copy)]
struct PickerHit {
    target: PickerTarget,
    rect: rb_render::MenuHit,
}

fn picker_hit_test(hits: &[PickerHit], x: i32, y: i32) -> Option<PickerTarget> {
    hits.iter()
        .find(|hit| hit_contains(hit.rect, x, y))
        .map(|hit| hit.target)
}

/// Promedio de overall por línea (arco, defensa, medio y ataque).
fn team_line_averages(world: &World, team: TeamId) -> [(&'static str, u8); 4] {
    use rb_data::PositionLine;
    let mut sums = [0u32; 4];
    let mut counts = [0u32; 4];
    for player in world.players_of(team) {
        let index = match player.position.line() {
            PositionLine::Goalkeeper => 0,
            PositionLine::Defense => 1,
            PositionLine::Midfield => 2,
            PositionLine::Attack => 3,
        };
        sums[index] += player.overall() as u32;
        counts[index] += 1;
    }
    [
        ("POR", (sums[0] / counts[0].max(1)) as u8),
        ("DEF", (sums[1] / counts[1].max(1)) as u8),
        ("MED", (sums[2] / counts[2].max(1)) as u8),
        ("ATA", (sums[3] / counts[3].max(1)) as u8),
    ]
}

/// Promedio de overall del once por línea, usando el puesto de cada slot.
fn lineup_line_averages(
    world: &World,
    lineup: &rb_ui::Lineup,
    formation: &rb_data::Formation,
) -> [(&'static str, u8); 4] {
    use rb_data::PositionLine;
    let mut sums = [0u32; 4];
    let mut counts = [0u32; 4];
    for (index, id) in lineup.starters.iter().enumerate() {
        let Some(player) = world.player(*id) else {
            continue;
        };
        let line = formation
            .slots
            .get(index)
            .map(|slot| slot.position.line())
            .unwrap_or_else(|| player.position.line());
        let index = match line {
            PositionLine::Goalkeeper => 0,
            PositionLine::Defense => 1,
            PositionLine::Midfield => 2,
            PositionLine::Attack => 3,
        };
        sums[index] += player.overall() as u32;
        counts[index] += 1;
    }
    [
        ("POR", (sums[0] / counts[0].max(1)) as u8),
        ("DEF", (sums[1] / counts[1].max(1)) as u8),
        ("MED", (sums[2] / counts[2].max(1)) as u8),
        ("ATA", (sums[3] / counts[3].max(1)) as u8),
    ]
}

fn draw_stat_bar(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    label: &str,
    value: u8,
) {
    text::draw_text(fb, x, y + 2, label, theme.dim, 1);
    let bar_x = x + 34;
    let bar_w = w - 70;
    fb.fill_rounded_rect(bar_x, y, bar_w, 12, 4, theme.panel_border);
    let fill = (bar_w as f32 * value as f32 / 99.0) as i32;
    let color = if value >= 78 {
        GOLD
    } else if value >= 64 {
        theme.accent
    } else {
        theme.dim
    };
    fb.fill_rounded_rect(bar_x, y, fill.max(4), 12, 4, color);
    let number = format!("{value}");
    text::draw_text(
        fb,
        x + w - text::text_width(&number, 1),
        y + 2,
        &number,
        theme.text,
        1,
    );
}

/// Panel de detalle del equipo resaltado.
fn draw_team_detail(
    fb: &mut Framebuffer,
    theme: &Theme,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    world: &World,
    team_id: TeamId,
) {
    draw_pes_panel(fb, theme, x, y, w, h, None);
    let Some(team) = world.team(team_id) else {
        return;
    };
    let primary = Color::from_hex(&team.colors.primary).unwrap_or(theme.accent);
    let secondary = Color::from_hex(&team.colors.secondary).unwrap_or(Color::WHITE);
    gradient_rect(
        fb,
        x + 1,
        y + 1,
        w - 2,
        74,
        primary.shade(0.55),
        theme.panel,
    );
    fb.fill_rect(x + 1, y + 75, w - 2, 2, secondary);

    rb_render::draw_team_crest(fb, x + 20, y + 18, 104, &team.name, primary, secondary);
    let name = text::truncate(&team.name, w - 160, 2);
    text::draw_text(fb, x + 144, y + 22, &name, theme.text, 2);
    let country = if team.country.is_empty() {
        team.code.clone()
    } else {
        format!("{} · {}", team.code, team.country)
    };
    text::draw_text(fb, x + 144, y + 44, &country, theme.dim, 1);
    let division = rb_ui::team_division(world, team_id)
        .map(|competition| competition.name.clone())
        .unwrap_or_else(|| "Sin división".into());
    let division = text::truncate(&division, w - 160, 1);
    text::draw_text(fb, x + 144, y + 58, &division, theme.accent, 1);

    // Nivel del equipo en estrellas.
    let overall = rb_ui::team_strength(world, team_id);
    let stars = ((overall.max(40) - 40) / 12).min(5) as usize;
    for star in 0..5 {
        fb.fill_circle(
            x + 24 + star as i32 * 20,
            y + 126,
            7,
            if star < stars {
                GOLD
            } else {
                theme.panel_border
            },
        );
    }
    let ov = format!("{overall}");
    text::draw_text(fb, x + w - 54, y + 92, &ov, GOLD, 3);
    text::draw_text(fb, x + w - 36, y + 116, "OVR", theme.dim, 1);

    // Líneas del equipo.
    let mut line_y = y + 152;
    for (label, value) in team_line_averages(world, team_id) {
        draw_stat_bar(fb, theme, x + 22, line_y, w - 44, label, value);
        line_y += 26;
    }

    // Jugadores destacados.
    let mut squad: Vec<&rb_data::Player> = world.players_of(team_id);
    squad.sort_by_key(|player| std::cmp::Reverse(player.overall()));
    let list_y = line_y + 12;
    text::draw_text(fb, x + 22, list_y, "JUGADORES DESTACADOS", theme.dim, 1);
    let mut row_y = list_y + 20;
    for player in squad.iter().take(5) {
        if row_y + 22 > y + h - 92 {
            break;
        }
        fb.fill_rounded_rect(
            x + 22,
            row_y,
            w - 44,
            22,
            4,
            theme.panel.lerp(theme.background, 0.25),
        );
        let number = format!("{}", player.number);
        text::draw_text(fb, x + 30, row_y + 7, &number, theme.accent, 1);
        text::draw_text(fb, x + 58, row_y + 7, player.position.short(), theme.dim, 1);
        let name = text::truncate(&player.name, w - 190, 1);
        text::draw_text(fb, x + 98, row_y + 7, &name, theme.text, 1);
        let ov = format!("{}", player.overall());
        text::draw_text(
            fb,
            x + w - 52,
            row_y + 7,
            &ov,
            if player.overall() >= 78 {
                GOLD
            } else {
                theme.dim
            },
            1,
        );
        row_y += 25;
    }

    // Pie: estadio, ciudad y colores.
    let mut swatch = x + 22;
    for color in [primary, secondary, kit_color(world, team_id, true)] {
        fb.fill_rounded_rect(swatch, y + h - 46, 26, 16, 4, color);
        fb.draw_rect(swatch, y + h - 46, 26, 16, theme.panel_border);
        swatch += 32;
    }
    let stadium = text::truncate(
        &format!(
            "{}{}",
            team.stadium,
            if team.city.is_empty() {
                String::new()
            } else {
                format!(" · {}", team.city)
            }
        ),
        w - 160,
        1,
    );
    text::draw_text(fb, x + 126, y + h - 42, &stadium, theme.dim, 1);
    text::draw_text(
        fb,
        x + 22,
        y + h - 24,
        &format!("{} jugadores en el plantel", team.squad.len()),
        theme.dim,
        1,
    );
}

/// Ayuda del selector jerárquico cuando todavía no hay un equipo resaltado.
fn draw_picker_help(fb: &mut Framebuffer, theme: &Theme, x: i32, y: i32, w: i32, h: i32) {
    draw_pes_panel(fb, theme, x, y, w, h, Some("CÓMO ELEGIR"));
    let mut line_y = y + 52;
    for line in [
        "1 · Elegí un país",
        "2 · Elegí una división",
        "3 · Elegí un equipo",
    ] {
        text::draw_text(fb, x + 22, line_y, line, theme.text, 2);
        line_y += 34;
    }
    text::draw_text(
        fb,
        x + 22,
        line_y + 12,
        "ENTER entra o elige · B sube un nivel",
        theme.dim,
        1,
    );
    text::draw_text(
        fb,
        x + 22,
        line_y + 30,
        "Las selecciones nacionales son una categoría propia.",
        theme.dim,
        1,
    );
}

/// Selector de equipos estilo PES: lista agrupada a la izquierda y ficha del
/// club (escudo, nivel, líneas y destacados) a la derecha.
fn render_team_picker(
    fb: &mut Framebuffer,
    world: &World,
    rows: &[TeamPickRow],
    cursor: usize,
    subtitle: &str,
    theme: &Theme,
) -> Vec<PickerHit> {
    let mut hits: Vec<PickerHit> = Vec::new();
    draw_menu_background(fb, theme);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let header_y = draw_pes_header(fb, theme, "Selección de equipo", subtitle, "EQUIPOS");

    let available = width - 80;
    let list_w = available * 58 / 100;
    let detail_x = 40 + list_w + 24;
    let detail_w = width - detail_x - 40;
    let panel_h = height - header_y - 52;
    let list_x = 40;
    let list_y = header_y;
    let team_count = rows
        .iter()
        .filter(|row| matches!(row, TeamPickRow::Team(_)))
        .count();
    draw_pes_panel(
        fb,
        theme,
        list_x,
        list_y,
        list_w,
        panel_h,
        Some(&format!("EQUIPOS · {team_count}")),
    );

    let row_h = 42;
    let list_top = list_y + 38;
    let list_h = panel_h - 54;
    let visible = (list_h / row_h).max(1) as usize;
    let start = menu_window_start(rows.len(), cursor, visible);
    for row in 0..visible {
        let index = start + row;
        let Some(entry) = rows.get(index) else {
            break;
        };
        let row_y = list_top + row as i32 * row_h;
        let row_x = list_x + 12;
        let row_w = list_w - 34;
        match entry {
            TeamPickRow::Country { .. } | TeamPickRow::Division { .. } => {
                let selected = index == cursor;
                let is_country = matches!(entry, TeamPickRow::Country { .. });
                let accent = if is_country { theme.accent } else { GOLD };
                vmenu::draw_menu_card(
                    fb,
                    theme,
                    row_x,
                    row_y,
                    row_w,
                    row_h - 6,
                    vmenu::CardStyle::new(accent).focused(if selected { 1.0 } else { 0.0 }),
                );
                // Insignia redonda con ícono de país o división.
                fb.fill_circle(row_x + 22, row_y + (row_h - 6) / 2, 12, accent.shade(0.22));
                vmenu::draw_icon(
                    fb,
                    row_x + 14,
                    row_y + (row_h - 6) / 2 - 8,
                    16,
                    if is_country {
                        vmenu::Icon::Flag
                    } else {
                        vmenu::Icon::Competition
                    },
                    accent,
                );
                let label = text::truncate(&entry.label(world), row_w - 80, 2);
                text::draw_text(fb, row_x + 44, row_y + 4, &label, theme.text, 2);
                text::draw_text(
                    fb,
                    row_x + 44,
                    row_y + 22,
                    if is_country { "PAÍS" } else { "DIVISIÓN" },
                    theme.dim,
                    1,
                );
                // Flecha: esta fila entra a otro nivel, no elige.
                vmenu::draw_arrow(
                    fb,
                    row_x + row_w - 22,
                    row_y + (row_h - 6) / 2 - 5,
                    10,
                    vmenu::Arrow::Right,
                    if selected { GOLD } else { theme.dim },
                );
                hits.push(PickerHit {
                    target: PickerTarget::Row(index),
                    rect: (row_x, row_y, row_w, row_h - 6),
                });
            }
            TeamPickRow::Team(team_id) => {
                let selected = index == cursor;
                let Some(team) = world.team(*team_id) else {
                    continue;
                };
                let primary = Color::from_hex(&team.colors.primary).unwrap_or(theme.accent);
                let secondary = Color::from_hex(&team.colors.secondary).unwrap_or(Color::WHITE);
                vmenu::draw_menu_card(
                    fb,
                    theme,
                    row_x,
                    row_y,
                    row_w,
                    row_h - 6,
                    vmenu::CardStyle::new(primary).focused(if selected { 1.0 } else { 0.0 }),
                );
                fb.fill_circle(row_x + 22, row_y + (row_h - 6) / 2, 13, primary.shade(0.25));
                rb_render::draw_team_crest(
                    fb,
                    row_x + 9,
                    row_y + (row_h - 6) / 2 - 13,
                    26,
                    &team.name,
                    primary,
                    secondary,
                );
                let name = text::truncate(&team.name, row_w - 110, 2);
                text::draw_text(fb, row_x + 44, row_y + 4, &name, theme.text, 2);
                let sub = if team.country.is_empty() {
                    team.short_name.clone()
                } else {
                    format!("{} · {}", team.short_name, team.country)
                };
                let sub = text::truncate(&sub, row_w - 110, 1);
                text::draw_text(fb, row_x + 44, row_y + 22, &sub, theme.dim, 1);
                let overall = format!("{}", rb_ui::team_strength(world, *team_id));
                fb.fill_rounded_rect(row_x + row_w - 40, row_y + 10, 28, 20, 4, GOLD.shade(0.75));
                text::draw_text(
                    fb,
                    row_x + row_w - 40 + (28 - text::text_width(&overall, 1)) / 2,
                    row_y + 17,
                    &overall,
                    Color::BLACK,
                    1,
                );
                hits.push(PickerHit {
                    target: PickerTarget::Team(*team_id),
                    rect: (row_x, row_y, row_w, row_h - 6),
                });
            }
        }
    }

    // Flechas de scroll: la capa de ventana no expone la rueda del mouse.
    if start > 0 {
        let rect = (list_x + list_w - 26, list_top - 22, 18, 16);
        fb.fill_rounded_rect(rect.0, rect.1, rect.2, rect.3, 3, theme.panel_border);
        text::draw_text(fb, rect.0 + 6, rect.1 + 4, "^", theme.text, 1);
        hits.push(PickerHit {
            target: PickerTarget::Scroll(-1),
            rect,
        });
    }
    if start + visible < rows.len() {
        let rect = (list_x + list_w - 26, list_y + panel_h - 24, 18, 16);
        fb.fill_rounded_rect(rect.0, rect.1, rect.2, rect.3, 3, theme.panel_border);
        text::draw_text(fb, rect.0 + 6, rect.1 + 4, "v", theme.text, 1);
        hits.push(PickerHit {
            target: PickerTarget::Scroll(1),
            rect,
        });
    }

    // Ficha del equipo resaltado.
    let selected = rows
        .get(cursor)
        .and_then(|row| match row {
            TeamPickRow::Team(team) => Some(*team),
            _ => None,
        })
        .or_else(|| {
            rows.iter().find_map(|row| match row {
                TeamPickRow::Team(team) => Some(*team),
                _ => None,
            })
        });
    if let Some(team) = selected {
        draw_team_detail(fb, theme, detail_x, list_y, detail_w, panel_h, world, team);
    } else {
        draw_picker_help(fb, theme, detail_x, list_y, detail_w, panel_h);
    }

    draw_hint_bar(
        fb,
        theme,
        &[
            ("W/S", "MOVER"),
            ("ENTER", "ENTRAR / ELEGIR"),
            ("B", "VOLVER"),
            ("MOUSE", "CLIC"),
        ],
    );
    hits
}

/// Selector de equipos de `rb-ui` (`Screen::TeamPicker`) dibujado como PES:
/// lista con controles, agrupamientos, equipos y ficha del club resaltado.
fn render_team_picker_screen(
    fb: &mut Framebuffer,
    state: &AppState,
    view: &rb_ui::ScreenView,
    theme: &Theme,
    launch: LaunchOptions,
    motion: rb_render::Motion,
) -> Vec<MenuHit> {
    let mut hits: Vec<MenuHit> = Vec::new();
    let items = state.menu_items();
    draw_menu_background_motion(fb, theme, motion, launch.menu_animation);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let header_y = draw_pes_header(
        fb,
        theme,
        "Selección de equipo",
        &view.breadcrumb,
        &state.pick_target.label().to_uppercase(),
    );

    let available = width - 80;
    let list_w = available * 58 / 100;
    let detail_x = 40 + list_w + 24;
    let detail_w = width - detail_x - 40;
    let panel_h = height - header_y - 52;
    let list_x = 40;
    let list_y = header_y;
    let team_count = state.picker_scope_count();
    draw_pes_panel(
        fb,
        theme,
        list_x,
        list_y,
        list_w,
        panel_h,
        Some(&format!("EQUIPOS · {team_count}")),
    );

    let row_h = 42;
    let list_top = list_y + 38;
    let list_h = panel_h - 56;
    let visible = (list_h / row_h).max(1) as usize;
    let start = menu_window_start(items.len(), state.cursor, visible);

    for row in 0..visible {
        let index = start + row;
        let Some(item) = items.get(index) else {
            break;
        };
        let row_y = list_top + row as i32 * row_h;
        let row_x = list_x + 12;
        let row_w = list_w - 34;
        match &item.action {
            Action::Heading => {
                vmenu::draw_section_title(
                    fb,
                    theme,
                    row_x + 4,
                    row_y + 14,
                    &item.label,
                    theme.accent,
                );
            }
            Action::PickTeam(team_id) => {
                let selected = index == state.cursor;
                if let Some(team) = state.world.team(*team_id) {
                    let primary = Color::from_hex(&team.colors.primary).unwrap_or(theme.accent);
                    let secondary = Color::from_hex(&team.colors.secondary).unwrap_or(Color::WHITE);
                    vmenu::draw_menu_card(
                        fb,
                        theme,
                        row_x,
                        row_y,
                        row_w,
                        row_h - 6,
                        vmenu::CardStyle::new(primary).focused(if selected { 1.0 } else { 0.0 }),
                    );
                    fb.fill_circle(row_x + 22, row_y + (row_h - 6) / 2, 13, primary.shade(0.25));
                    rb_render::draw_team_crest(
                        fb,
                        row_x + 9,
                        row_y + (row_h - 6) / 2 - 13,
                        26,
                        &team.name,
                        primary,
                        secondary,
                    );
                    let name = text::truncate(&team.name, row_w - 110, 2);
                    text::draw_text(fb, row_x + 44, row_y + 4, &name, theme.text, 2);
                    let sub = if team.country.is_empty() {
                        team.short_name.clone()
                    } else {
                        format!("{} · {}", team.short_name, team.country)
                    };
                    let sub = text::truncate(&sub, row_w - 110, 1);
                    text::draw_text(fb, row_x + 44, row_y + 22, &sub, theme.dim, 1);
                    let overall = format!("{}", rb_ui::team_strength(&state.world, *team_id));
                    fb.fill_rounded_rect(
                        row_x + row_w - 40,
                        row_y + 10,
                        28,
                        20,
                        4,
                        GOLD.shade(0.75),
                    );
                    text::draw_text(
                        fb,
                        row_x + row_w - 40 + (28 - text::text_width(&overall, 1)) / 2,
                        row_y + 17,
                        &overall,
                        Color::BLACK,
                        1,
                    );
                }
            }
            Action::PickerCountry(_) | Action::PickerDivision(_) => {
                // Entrada de la jerarquía: se destaca y muestra una flecha de
                // «entrar» para distinguirla de un equipo elegible.
                let selected = index == state.cursor;
                let is_country = matches!(&item.action, Action::PickerCountry(_));
                let accent = if is_country { theme.accent } else { GOLD };
                vmenu::draw_menu_card(
                    fb,
                    theme,
                    row_x,
                    row_y,
                    row_w,
                    row_h - 6,
                    vmenu::CardStyle::new(accent).focused(if selected { 1.0 } else { 0.0 }),
                );
                fb.fill_circle(row_x + 22, row_y + (row_h - 6) / 2, 12, accent.shade(0.22));
                vmenu::draw_icon(
                    fb,
                    row_x + 14,
                    row_y + (row_h - 6) / 2 - 8,
                    16,
                    if is_country {
                        vmenu::Icon::Flag
                    } else {
                        vmenu::Icon::Competition
                    },
                    accent,
                );
                let label = text::truncate(&item.label, row_w - 80, 2);
                text::draw_text(fb, row_x + 44, row_y + 4, &label, theme.text, 2);
                text::draw_text(
                    fb,
                    row_x + 44,
                    row_y + 22,
                    if is_country { "PAÍS" } else { "DIVISIÓN" },
                    theme.dim,
                    1,
                );
                vmenu::draw_arrow(
                    fb,
                    row_x + row_w - 22,
                    row_y + (row_h - 6) / 2 - 5,
                    10,
                    vmenu::Arrow::Right,
                    theme.dim,
                );
            }
            _ => {
                // Controles (buscar, orden, limpiar) y volver.
                let selected = index == state.cursor;
                let accent = match &item.action {
                    Action::Back => theme.dim,
                    _ => theme.accent,
                };
                let lower = item.label.to_lowercase();
                let icon = match &item.action {
                    Action::Back => vmenu::Icon::Back,
                    _ if lower.contains("buscar") => vmenu::Icon::Search,
                    _ if lower.contains("orden") => vmenu::Icon::Sort,
                    _ if lower.contains("limpiar") => vmenu::Icon::Editor,
                    _ => vmenu::Icon::Generic,
                };
                vmenu::draw_menu_card(
                    fb,
                    theme,
                    row_x,
                    row_y,
                    row_w,
                    row_h - 6,
                    vmenu::CardStyle::new(accent).focused(if selected { 1.0 } else { 0.0 }),
                );
                fb.fill_circle(row_x + 22, row_y + (row_h - 6) / 2, 12, accent.shade(0.18));
                vmenu::draw_icon(
                    fb,
                    row_x + 14,
                    row_y + (row_h - 6) / 2 - 8,
                    16,
                    icon,
                    accent,
                );
                let label = text::truncate(&item.label, row_w - 70, 2);
                text::draw_text(
                    fb,
                    row_x + 44,
                    row_y + (row_h - 6) / 2 - 7,
                    &label,
                    theme.text,
                    2,
                );
            }
        }
        hits.push(MenuHit {
            index,
            rect: (row_x, row_y, row_w, row_h - 6),
        });
    }

    // Flechas de scroll clickeables.
    if start > 0 {
        let rect = (list_x + list_w - 26, list_top - 22, 18, 16);
        fb.fill_rounded_rect(rect.0, rect.1, rect.2, rect.3, 3, theme.panel_border);
        text::draw_text(fb, rect.0 + 6, rect.1 + 4, "^", theme.text, 1);
        hits.push(MenuHit {
            index: MENU_SCROLL_UP,
            rect,
        });
    }
    if start + visible < items.len() {
        let rect = (list_x + list_w - 26, list_y + panel_h - 24, 18, 16);
        fb.fill_rounded_rect(rect.0, rect.1, rect.2, rect.3, 3, theme.panel_border);
        text::draw_text(fb, rect.0 + 6, rect.1 + 4, "v", theme.text, 1);
        hits.push(MenuHit {
            index: MENU_SCROLL_DOWN,
            rect,
        });
    }

    // Ficha del equipo resaltado (o del más cercano en la lista).
    let selected_team = items
        .get(state.cursor)
        .and_then(|item| match item.action {
            Action::PickTeam(team) => Some(team),
            _ => None,
        })
        .or_else(|| {
            items
                .iter()
                .skip(state.cursor)
                .find_map(|item| match item.action {
                    Action::PickTeam(team) => Some(team),
                    _ => None,
                })
        })
        .or_else(|| {
            items.iter().find_map(|item| match item.action {
                Action::PickTeam(team) => Some(team),
                _ => None,
            })
        });
    if let Some(team) = selected_team {
        draw_team_detail(
            fb,
            theme,
            detail_x,
            list_y,
            detail_w,
            panel_h,
            &state.world,
            team,
        );
    } else {
        // Sin equipo resaltado (niveles de país/división): guía de la jerarquía.
        draw_picker_help(fb, theme, detail_x, list_y, detail_w, panel_h);
    }

    draw_hint_bar(
        fb,
        theme,
        &[
            ("W/S", "MOVER"),
            ("ENTER", "ENTRAR / ELEGIR"),
            ("B", "VOLVER"),
            ("MOUSE", "CLIC"),
        ],
    );
    hits
}

/// Activa la fila del cursor en el selector jerárquico: entra a un país o a
/// una división y devuelve el equipo si la fila era un equipo.
fn enter_team_row(
    rows: &[TeamPickRow],
    cursor: usize,
    path: &mut rb_ui::TeamPickerPath,
) -> Option<TeamId> {
    match rows.get(cursor) {
        Some(TeamPickRow::Team(team)) => Some(*team),
        Some(TeamPickRow::Country { scope, .. }) => {
            path.enter_scope(scope.clone());
            None
        }
        Some(TeamPickRow::Division { name, .. }) => {
            path.enter_division(name.clone());
            None
        }
        _ => None,
    }
}

fn pick_team(
    window: &mut Window,
    fb: &mut Framebuffer,
    world: &World,
    teams: &[TeamId],
    theme: &Theme,
    audio: &mut AudioEngine,
) -> io::Result<Option<TeamId>> {
    // Flujo estilo PES: país -> división -> equipo. Escape/B sube un nivel y
    // sale del selector recién en el primer nivel.
    let mut path = rb_ui::TeamPickerPath::new();
    let mut cursor = 0usize;
    let mut pad_buttons = GamepadButtons::NONE;
    loop {
        let rows = team_pick_rows(world, teams, &path);
        let subtitle = if path.breadcrumb().is_empty() {
            "Elegí tu equipo".to_string()
        } else {
            format!("Elegí tu equipo › {}", path.breadcrumb())
        };
        let hits = render_team_picker(fb, world, &rows, cursor, &subtitle, theme);
        window.present(fb);

        let mut chosen: Option<Option<TeamId>> = None;
        for event in window.poll_events() {
            match event {
                InputEvent::Close => {
                    window.close();
                    return Ok(None);
                }
                InputEvent::Resize { .. } => {}
                InputEvent::KeyDown(Key::Up) | InputEvent::KeyDown(Key::W) => {
                    cursor = step_team_row(&rows, cursor, -1);
                    audio.play(Sound::UiMove);
                }
                InputEvent::KeyDown(Key::Down) | InputEvent::KeyDown(Key::S) => {
                    cursor = step_team_row(&rows, cursor, 1);
                    audio.play(Sound::UiMove);
                }
                InputEvent::KeyDown(Key::Enter) => {
                    if let Some(team) = enter_team_row(&rows, cursor, &mut path) {
                        audio.play(Sound::UiSelect);
                        chosen = Some(Some(team));
                    } else if path.stage != rb_ui::PickerStage::Country {
                        cursor = 0;
                        audio.play(Sound::UiSelect);
                    }
                }
                InputEvent::KeyDown(Key::Escape) | InputEvent::KeyDown(Key::Backspace) => {
                    if path.up() {
                        cursor = 0;
                        audio.play(Sound::UiMove);
                    } else {
                        chosen = Some(None);
                    }
                }
                InputEvent::MouseMove { x, y } => {
                    if let Some(target) = picker_hit_test(&hits, x, y) {
                        match target {
                            PickerTarget::Team(team) => {
                                if let Some(index) = rows.iter().position(
                                    |row| matches!(row, TeamPickRow::Team(id) if *id == team),
                                ) {
                                    cursor = index;
                                }
                            }
                            PickerTarget::Row(index) => cursor = index,
                            _ => {}
                        }
                    }
                }
                InputEvent::MouseDown {
                    button: rb_render::MouseButton::Left,
                    x,
                    y,
                } => match picker_hit_test(&hits, x, y) {
                    Some(PickerTarget::Team(team)) => {
                        audio.play(Sound::UiSelect);
                        chosen = Some(Some(team));
                    }
                    Some(PickerTarget::Row(index)) => {
                        cursor = index;
                        if enter_team_row(&rows, cursor, &mut path).is_none() {
                            cursor = 0;
                        }
                        audio.play(Sound::UiSelect);
                    }
                    Some(PickerTarget::Scroll(direction)) => {
                        for _ in 0..4 {
                            cursor = step_team_row(&rows, cursor, direction as isize);
                        }
                        audio.play(Sound::UiMove);
                    }
                    None => {}
                },
                _ => {}
            }
        }

        // Gamepad: cruceta para moverse, A entrar/elegir, B subir o cancelar.
        if let Some(pad) = window.poll_gamepads()[0] {
            let buttons = pad.buttons;
            let edge = |now: bool, before: bool| now && !before;
            if edge(buttons.dpad_up, pad_buttons.dpad_up) {
                cursor = step_team_row(&rows, cursor, -1);
                audio.play(Sound::UiMove);
            }
            if edge(buttons.dpad_down, pad_buttons.dpad_down) {
                cursor = step_team_row(&rows, cursor, 1);
                audio.play(Sound::UiMove);
            }
            if edge(buttons.a, pad_buttons.a) {
                if let Some(team) = enter_team_row(&rows, cursor, &mut path) {
                    audio.play(Sound::UiSelect);
                    chosen = Some(Some(team));
                } else if path.stage != rb_ui::PickerStage::Country {
                    cursor = 0;
                    audio.play(Sound::UiSelect);
                }
            }
            if edge(buttons.b, pad_buttons.b) {
                if path.up() {
                    cursor = 0;
                    audio.play(Sound::UiMove);
                } else {
                    chosen = Some(None);
                }
            }
            pad_buttons = buttons;
        }

        if let Some(choice) = chosen {
            return Ok(choice);
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

fn next_human_match(
    season: &Season,
    competition: CompetitionId,
    human: TeamId,
) -> Option<(usize, SeasonMatch)> {
    season
        .competition(competition)?
        .matches
        .iter()
        .enumerate()
        .filter(|(_, m)| m.result.is_none() && m.involves(human))
        .min_by_key(|(index, m)| (m.date, *index))
        .map(|(index, m)| (index, m.clone()))
}

/// Simula los partidos que no juega el humano, en orden de calendario.
/// Devuelve un mensaje de error si alguna serie no se pudo resolver.
#[allow(clippy::too_many_arguments)]
fn simulate_matches(
    season: &mut Season,
    world: &World,
    competition: CompetitionId,
    human: TeamId,
    rules: &CompetitionRules,
    before: Option<GameDate>,
    seed: &mut u64,
) -> Option<String> {
    loop {
        let next = season.competition(competition).and_then(|c| {
            c.matches
                .iter()
                .enumerate()
                .filter(|(_, m)| m.result.is_none() && !m.involves(human))
                .filter(|(_, m)| before.map(|date| m.date < date).unwrap_or(true))
                .min_by_key(|(index, m)| (m.date, *index))
                .map(|(index, m)| (index, m.home, m.away))
        });
        let Some((index, home, away)) = next else {
            break;
        };
        *seed = seed.wrapping_add(1);
        let score = rb_sim::quick_simulate(world, home, away, rules, *seed);
        let mut result = score.to_result();
        if let Err(first) = season.record_result(competition, index, result) {
            if result.home_penalties.is_none() {
                let (hp, ap) = penalty_guess(world, home, away);
                result.home_penalties = Some(hp);
                result.away_penalties = Some(ap);
                if let Err(second) = season.record_result(competition, index, result) {
                    return Some(format!("{first}; {second}"));
                }
            } else {
                return Some(first);
            }
        }
    }
    None
}

fn penalty_guess(world: &World, home: TeamId, away: TeamId) -> (u8, u8) {
    let home_strength = rb_sim::team_strength(world, home).overall;
    let away_strength = rb_sim::team_strength(world, away).overall;
    if home_strength >= away_strength {
        (4, 3)
    } else {
        (3, 4)
    }
}

fn team_short(world: &World, team: TeamId) -> String {
    world
        .team(team)
        .map(|t| {
            if t.short_name.is_empty() {
                t.name.chars().take(8).collect()
            } else {
                t.short_name.clone()
            }
        })
        .unwrap_or_else(|| format!("EQ{}", team.0))
}

fn draw_competition_screen(
    fb: &mut Framebuffer,
    season: &Season,
    competition_id: CompetitionId,
    human: TeamId,
    world: &World,
    message: Option<&str>,
    complete: bool,
) {
    let theme = menu_theme();
    draw_background(fb, &theme);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let title = season
        .competition(competition_id)
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "Competición".to_string());
    let header_y = draw_header(fb, &theme, &title, "Modo competición", 3);
    let panel_x = 40;
    let panel_y = header_y + 8;
    let panel_w = width - 80;
    let panel_h = height - panel_y - 56;
    draw_panel(fb, &theme, panel_x, panel_y, panel_w, panel_h);

    let x = panel_x + 24;
    let scale = 2;
    let line_height = text::text_height(scale) + 6;
    let mut y = panel_y + 18;

    text::draw_text(
        fb,
        x,
        y,
        &format!("Tu equipo: {}", team_name(world, human)),
        theme.accent,
        scale,
    );
    y += line_height * 2;

    if let Some(competition) = season.competition(competition_id) {
        let show_table = matches!(
            competition.kind,
            CompetitionKind::League | CompetitionKind::GroupsAndKnockout
        ) || competition.group_count > 0;

        if show_table {
            if let Some(group) = competition.groups.iter().position(|g| g.contains(&human)) {
                if let Some(table) = competition.table(group) {
                    text::draw_text(
                        fb,
                        x,
                        y,
                        "POS  EQUIPO                   PTS  PJ   DG",
                        theme.dim,
                        scale,
                    );
                    y += line_height;
                    for (position, entry) in table.sorted().iter().enumerate().take(14) {
                        let name: String = team_short(world, entry.team).chars().take(24).collect();
                        let line = format!(
                            "{:>3}  {:<24}  {:>3}  {:>3}  {:>4}",
                            position + 1,
                            name,
                            entry.points,
                            entry.played,
                            entry.goal_diff()
                        );
                        let color = if entry.team == human {
                            theme.accent
                        } else {
                            theme.text
                        };
                        text::draw_text(fb, x, y, &line, color, scale);
                        y += line_height;
                    }
                }
            }
            let form = competition.form_of(human, 5);
            let streak = competition.streak(human);
            text::draw_text(
                fb,
                x,
                y,
                &format!("Forma: {} · racha {}", form.display(), streak.label()),
                theme.accent,
                scale,
            );
            y += line_height;
        } else {
            let played = competition
                .matches
                .iter()
                .filter(|m| m.result.is_some())
                .count();
            text::draw_text(
                fb,
                x,
                y,
                &format!("Partidos jugados: {}/{}", played, competition.matches.len()),
                theme.text,
                scale,
            );
            y += line_height;
        }

        y += 10;
        if complete {
            match season.champion(competition_id) {
                Some(champion) => {
                    text::draw_text(
                        fb,
                        x,
                        y,
                        &format!("Campeón: {}", team_name(world, champion)),
                        theme.success,
                        scale,
                    );
                }
                None => {
                    text::draw_text(fb, x, y, "Competición terminada.", theme.success, scale);
                }
            }
            y += line_height;
        } else if let Some((_, scheduled)) = next_human_match(season, competition_id, human) {
            text::draw_text(
                fb,
                x,
                y,
                &format!(
                    "Próximo: {} vs {} · {}",
                    team_name(world, scheduled.home),
                    team_name(world, scheduled.away),
                    scheduled.date
                ),
                theme.text,
                scale,
            );
            y += line_height;
        } else {
            text::draw_text(
                fb,
                x,
                y,
                "Sin partidos pendientes de tu equipo: simulá el resto.",
                theme.dim,
                scale,
            );
            y += line_height;
        }

        // Últimos resultados del equipo humano.
        let mut recent: Vec<&SeasonMatch> = competition
            .matches
            .iter()
            .filter(|m| m.result.is_some() && m.involves(human))
            .collect();
        recent.sort_by_key(|m| (m.date, m.round));
        let recent: Vec<&SeasonMatch> = recent.into_iter().rev().take(5).collect();
        if !recent.is_empty() {
            y += 10;
            text::draw_text(fb, x, y, "Últimos resultados", theme.dim, scale);
            y += line_height;
            for m in recent.into_iter().rev() {
                if let Some(result) = m.result {
                    let line = format!(
                        "{}  {} {} - {} {}",
                        m.date,
                        team_short(world, m.home),
                        result.home_goals,
                        result.away_goals,
                        team_short(world, m.away)
                    );
                    text::draw_text(fb, x, y, &line, theme.text, scale);
                    y += line_height;
                }
            }
        }
    }

    if let Some(message) = message {
        draw_message(
            fb,
            &theme,
            x,
            panel_y + panel_h - 58,
            panel_w - 48,
            Some((message, false)),
            scale,
        );
    }
    draw_footer(
        fb,
        &theme,
        "Enter: jugar próximo · S: simular resto · Esc: salir",
        scale,
    );
}

// ---------------------------------------------------------------------------
// Teclado -> texto
// ---------------------------------------------------------------------------

fn key_char(key: Key, shift: bool) -> Option<char> {
    let letter = match key {
        Key::A => Some('a'),
        Key::B => Some('b'),
        Key::C => Some('c'),
        Key::D => Some('d'),
        Key::E => Some('e'),
        Key::F => Some('f'),
        Key::G => Some('g'),
        Key::H => Some('h'),
        Key::I => Some('i'),
        Key::J => Some('j'),
        Key::K => Some('k'),
        Key::L => Some('l'),
        Key::M => Some('m'),
        Key::N => Some('n'),
        Key::O => Some('o'),
        Key::P => Some('p'),
        Key::Q => Some('q'),
        Key::R => Some('r'),
        Key::S => Some('s'),
        Key::T => Some('t'),
        Key::U => Some('u'),
        Key::V => Some('v'),
        Key::W => Some('w'),
        Key::X => Some('x'),
        Key::Y => Some('y'),
        Key::Z => Some('z'),
        _ => None,
    };
    if let Some(c) = letter {
        return Some(if shift { c.to_ascii_uppercase() } else { c });
    }
    match key {
        Key::Space => Some(' '),
        Key::Num0 => Some(if shift { ')' } else { '0' }),
        Key::Num1 => Some(if shift { '!' } else { '1' }),
        Key::Num2 => Some(if shift { '@' } else { '2' }),
        Key::Num3 => Some(if shift { '#' } else { '3' }),
        Key::Num4 => Some(if shift { '$' } else { '4' }),
        Key::Num5 => Some(if shift { '%' } else { '5' }),
        Key::Num6 => Some(if shift { '^' } else { '6' }),
        Key::Num7 => Some(if shift { '&' } else { '7' }),
        Key::Num8 => Some(if shift { '*' } else { '8' }),
        Key::Num9 => Some(if shift { '(' } else { '9' }),
        Key::Other(0xBD) => Some(if shift { '_' } else { '-' }),
        Key::Other(0xBB) => Some(if shift { '+' } else { '=' }),
        Key::Other(0xDB) => Some(if shift { '{' } else { '[' }),
        Key::Other(0xDD) => Some(if shift { '}' } else { ']' }),
        Key::Other(0xBA) => Some(if shift { ':' } else { ';' }),
        Key::Other(0xDE) => Some(if shift { '"' } else { '\'' }),
        Key::Other(0xBC) => Some(if shift { '<' } else { ',' }),
        Key::Other(0xBE) => Some(if shift { '>' } else { '.' }),
        Key::Other(0xBF) => Some(if shift { '?' } else { '/' }),
        Key::Other(0xC0) => Some(if shift { '~' } else { '`' }),
        Key::Other(0xDC) => Some(if shift { '|' } else { '\\' }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Resolución de referencia para los tests de proyección de cámara.
    const VIEWPORT: (u32, u32) = (1280, 720);

    #[test]
    fn key_to_char_maps_letters_and_symbols() {
        assert_eq!(key_char(Key::A, false), Some('a'));
        assert_eq!(key_char(Key::A, true), Some('A'));
        assert_eq!(key_char(Key::Num3, true), Some('#'));
        assert_eq!(key_char(Key::Space, false), Some(' '));
        assert_eq!(key_char(Key::Enter, false), None);
    }

    #[test]
    fn formation_context_tab_marks_once_and_keeps_base_name() {
        // La pestaña marca el contexto con variante propia una sola vez:
        // editar de nuevo no acumula marcas ni cambia el nombre base.
        let mut editor = rb_ui::FormationEditor::new(rb_data::Formation::preset("4-4-2").unwrap());
        let with_ball = rb_data::FormationContext::WithBall;
        assert!(!editor.context_label(with_ball).ends_with('*'));
        editor.set_context(with_ball);
        editor.input(FormationInput::Right);
        assert!(editor.formation().has_context_override(with_ball));
        assert_eq!(editor.context_label(with_ball), "Con pelota *");
        editor.input(FormationInput::Right);
        assert_eq!(editor.context_label(with_ball), "Con pelota *");
        assert_eq!(editor.formation().name, "4-4-2");
    }

    #[test]
    fn formation_for_editor_completes_short_formations() {
        // El editor de la app abre la formación del equipo; una incompleta se
        // completa con el preset 4-3-3 y una válida se respeta tal cual.
        let mut world = World::sample();
        let team = *world.teams.keys().next().expect("el mundo tiene equipos");
        let mut short = rb_data::Formation::preset("4-3-3").unwrap();
        short.slots.truncate(5);
        world.team_mut(team).unwrap().tactics.formation = short;
        let screen = FormationScreen::for_team(&world, team, 1280, 720);
        assert_eq!(screen.editor().slots().len(), 11);

        let full = rb_data::Formation::preset("3-5-2").unwrap();
        world.team_mut(team).unwrap().tactics.formation = full.clone();
        let screen = FormationScreen::for_team(&world, team, 1280, 720);
        assert_eq!(screen.editor().formation(), &full);
    }

    #[test]
    fn formation_slot_moves_are_clamped() {
        // Las flechas mueven el puesto elegido y lo acotan a la cancha.
        let mut editor = rb_ui::FormationEditor::new(rb_data::Formation::preset("4-3-3").unwrap());
        for _ in 0..200 {
            editor.input(FormationInput::Up);
            editor.input(FormationInput::Right);
        }
        let slot = editor.slots()[0].clone();
        assert_eq!((slot.x, slot.y), (0.98, 0.98));
        for _ in 0..200 {
            editor.input(FormationInput::Down);
            editor.input(FormationInput::Left);
        }
        let slot = editor.slots()[0].clone();
        assert_eq!((slot.x, slot.y), (0.02, 0.02));
    }

    #[test]
    fn formation_presets_replace_slots_and_clamp_selection() {
        let mut editor = rb_ui::FormationEditor::new(rb_data::Formation::preset("4-3-3").unwrap());
        editor.select(10);
        assert!(editor.apply_preset("4-4-2"));
        assert_eq!(editor.formation().name, "4-4-2");
        assert_eq!(editor.slots().len(), 11);
        assert!(editor.selected() < editor.slots().len());
        assert!(!editor.apply_preset("9-9-9"));
        assert!(
            editor.message().is_some(),
            "el preset inválido deja el motivo"
        );
    }

    #[test]
    fn team_pick_rows_follow_the_hierarchy() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let mut path = rb_ui::TeamPickerPath::new();

        // Nivel país: solo entradas de país/selecciones, sin equipos.
        let rows = team_pick_rows(&world, &ids, &path);
        assert_eq!(rows.len(), rb_ui::country_entries(&world, &ids).len());
        assert!(rows
            .iter()
            .all(|row| matches!(row, TeamPickRow::Country { .. })));
        assert!(matches!(
            rows.last(),
            Some(TeamPickRow::Country {
                scope: rb_ui::PickerScope::National,
                ..
            })
        ));

        // Entrar al primer país: divisiones, todavía sin equipos.
        let first = match &rows[0] {
            TeamPickRow::Country { scope, .. } => scope.clone(),
            _ => unreachable!(),
        };
        path.enter_scope(first.clone());
        let rows = team_pick_rows(&world, &ids, &path);
        assert!(!rows.is_empty());
        assert!(rows
            .iter()
            .all(|row| matches!(row, TeamPickRow::Division { .. })));

        // Entrar a la primera división: exactamente sus equipos.
        let division = match &rows[0] {
            TeamPickRow::Division { name, .. } => name.clone(),
            _ => unreachable!(),
        };
        path.enter_division(division.clone());
        let rows = team_pick_rows(&world, &ids, &path);
        assert_eq!(
            rows.len(),
            rb_ui::scope_teams(&world, &ids, &first, &division).len()
        );
        assert!(rows.iter().all(|row| matches!(row, TeamPickRow::Team(_))));

        // step_team_row recorre con vuelta sin romper con listas chicas.
        let mut cursor = 0;
        for _ in 0..rows.len() * 2 {
            cursor = step_team_row(&rows, cursor, 1);
            assert!(cursor < rows.len());
        }

        // Subir dos niveles vuelve al primer nivel.
        assert!(path.up());
        assert!(path.up());
        assert!(!path.up());
    }

    #[test]
    fn enter_team_row_descends_and_returns_teams() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let mut path = rb_ui::TeamPickerPath::new();

        let rows = team_pick_rows(&world, &ids, &path);
        assert_eq!(enter_team_row(&rows, 0, &mut path), None);
        assert_eq!(path.stage, rb_ui::PickerStage::Division);

        let rows = team_pick_rows(&world, &ids, &path);
        assert_eq!(enter_team_row(&rows, 0, &mut path), None);
        assert_eq!(path.stage, rb_ui::PickerStage::Team);

        let rows = team_pick_rows(&world, &ids, &path);
        let expected = match &rows[0] {
            TeamPickRow::Team(team) => *team,
            _ => unreachable!(),
        };
        assert_eq!(enter_team_row(&rows, 0, &mut path), Some(expected));
    }

    #[test]
    fn menu_window_start_centers_cursor() {
        assert_eq!(menu_window_start(5, 2, 10), 0);
        assert_eq!(menu_window_start(100, 50, 10), 45);
        assert_eq!(menu_window_start(100, 99, 10), 90);
    }

    fn season_with_league() -> (World, Season, CompetitionId, TeamId) {
        let world = World::sample();
        let league = world
            .competitions
            .values()
            .find(|c| c.is_league())
            .expect("hay liga");
        let competition = league.id;
        let human = league.teams[0];
        let mut season = Season::new(2026, SeasonConfig::default());
        season.add_competition(&world, competition).unwrap();
        (world, season, competition, human)
    }

    #[test]
    fn next_human_match_is_scheduled_and_unplayed() {
        let (_world, season, competition, human) = season_with_league();
        let (index, scheduled) = next_human_match(&season, competition, human).unwrap();
        assert!(scheduled.involves(human));
        assert!(scheduled.result.is_none());
        assert!(season
            .competition(competition)
            .unwrap()
            .matches
            .get(index)
            .is_some());
    }

    #[test]
    fn simulating_others_leaves_human_matches_untouched() {
        let (world, mut season, competition, human) = season_with_league();
        let rules = CompetitionRules::standard();
        let mut seed = 7;
        let error = simulate_matches(
            &mut season,
            &world,
            competition,
            human,
            &rules,
            None,
            &mut seed,
        );
        assert!(error.is_none(), "{error:?}");
        let matches = &season.competition(competition).unwrap().matches;
        assert!(matches
            .iter()
            .filter(|m| m.involves(human))
            .all(|m| m.result.is_none()));
        assert!(matches
            .iter()
            .filter(|m| !m.involves(human))
            .all(|m| m.result.is_some()));
    }

    #[test]
    fn penalties_favor_the_stronger_team() {
        let world = World::sample();
        let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
        ids.sort();
        let strong = ids[0];
        let weak = *ids.last().unwrap();
        assert_eq!(penalty_guess(&world, strong, weak), (4, 3));
        assert_eq!(penalty_guess(&world, weak, strong), (3, 4));
    }

    #[test]
    fn competition_progress_roundtrip_and_storage() {
        let world = World::sample();
        let league = world.competitions.values().find(|c| c.is_league()).unwrap();
        let human = league.teams[0];
        let mut season = Season::new(2026, SeasonConfig::default());
        season.add_competition(&world, league.id).unwrap();
        let progress = CompetitionProgress {
            competition: league.id,
            human,
            seed: 99,
            season,
        };

        let json = competition_progress_to_json(&progress);
        let text = json.to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let back = competition_progress_from_json(&parsed).unwrap();
        assert_eq!(back, progress);

        let dir = std::env::temp_dir().join(format!(
            "rustball_progress_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        save_competition_progress(&dir, &progress).unwrap();
        let loaded = load_competition_progress(&dir, league.id).unwrap();
        assert_eq!(loaded, progress);
        clear_competition_progress(&dir, league.id);
        assert!(load_competition_progress(&dir, league.id).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn competition_progress_paths_are_per_competition() {
        let dir = std::path::Path::new("saves");
        let a = competition_progress_path(dir, CompetitionId(1));
        let b = competition_progress_path(dir, CompetitionId(2));
        assert_ne!(a, b);
        assert!(a.ends_with("competition_1.json"));
    }

    #[test]
    fn captures_replay_frames_with_both_lineups() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 3,
            },
        );
        let frame = capture_frame(&engine);
        assert_eq!(frame.players.len(), 22);
        assert_eq!(frame.ball, engine.ball.pos);
        assert!(frame.players.iter().filter(|p| p.keeper).count() == 2);
    }

    /// Captura de control, a demanda: rostros grandes para revisar a ojo el
    /// detalle de close-up contra el nivel alto. `cargo test -p rb-app
    /// --offline face_closeup_qa -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn face_closeup_qa() {
        // El test corre con el directorio del crate como cwd: las capturas van
        // al target del workspace.
        let out = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target");
        for (detail, name) in [
            (
                crate::player_model::PlayerDetail::High,
                "face_qa_high.bmp",
            ),
            (
                crate::player_model::PlayerDetail::CloseUp,
                "face_qa_closeup.bmp",
            ),
        ] {
            let file = format!("{out}/{name}");
            let mut fb = Framebuffer::new(960, 720);
            let mut depth = rb_render::DepthBuffer::new(960, 720);
            let camera = Camera::new(
                rb_render::Vec3::new(52.5, 32.55, 1.58),
                rb_render::Vec3::new(52.5, 34.0, 1.58),
                30f32.to_radians(),
            );
            for index in 0..3u8 {
                let mut build =
                    crate::player_model::PlayerBuild::for_player(5 + index, 68, 76, false);
                build.face = 0.15 + 0.35 * index as f32;
                build.expression =
                    crate::player_model::Expression::ALL[index as usize % 4];
                build.hair_style = [0u8, 5, 3][index as usize];
                build.beard = [0u8, 2, 6][index as usize];
                let rig = crate::player_rig::rig_for(
                    rb_sim::PlayerPose::Idle,
                    &crate::player_rig::GaitInput {
                        speed: 0.2,
                        time: index as f32 * 0.9,
                        ..crate::player_rig::GaitInput::default()
                    },
                );
                let mesh = crate::player_model::player_mesh(
                    &rig,
                    Color::RED,
                    crate::player_model::skin_tone(5, index as u32),
                    &build,
                    detail,
                );
                let transform = rb_render::Transform3::new(
                    rb_render::Vec3::new(52.5 - 0.24 + index as f32 * 0.24, 34.0, 0.0),
                    -std::f32::consts::FRAC_PI_2,
                    1.0,
                );
                rb_render::draw_mesh(
                    &mut fb,
                    &mut depth,
                    &camera,
                    &mesh,
                    &transform,
                    &rb_render::Lighting::default(),
                );
            }
            write_bmp(&fb, &file).unwrap();
            println!("escrito {file}");
        }
    }

    #[test]
    fn replay_draws_the_3d_figures_over_the_pitch() {
        // La repetición usa el mismo modelo 3D que el partido: cambiar el kit
        // tiene que cambiar píxeles en el centro de la cancha (donde están los
        // jugadores), no sólo en el HUD.
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let mut engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 8,
            },
        );
        engine.set_time_scale(20.0);
        for _ in 0..180 {
            engine.step(1.0 / 60.0);
        }
        let frame = capture_frame(&engine);
        let state = ReplayState {
            frames: vec![frame.clone(), frame],
            index: 1,
            timer: 0.0,
            scorer: String::new(),
            team_name: String::new(),
            team_color: Color::RED,
            minute: 12.0,
            scorer_team: 0,
            scorer_number: None,
            kind: ReplayKind::Goal,
            note: String::new(),
            note_color: Color::rgb(255, 210, 60),
        };
        let render = |home: Color, away: Color| {
            let mut fb = Framebuffer::new(640, 360);
            render_replay(
                &mut fb,
                &state,
                "LOCAL",
                "VISITANTE",
                home,
                away,
                Color::GREEN,
                Color::rgb(255, 136, 0),
                &engine,
                1.0,
                None,
            );
            fb.pixels().to_vec()
        };
        let red = render(Color::rgb(220, 30, 30), Color::rgb(30, 60, 220));
        let blue = render(Color::rgb(30, 60, 220), Color::rgb(220, 30, 30));
        // Zona de la cancha sin HUD: arriba queda el marcador y abajo la ayuda.
        let mut changed = 0usize;
        for y in 90..300 {
            for x in 0..640 {
                if red[y * 640 + x] != blue[y * 640 + x] {
                    changed += 1;
                }
            }
        }
        assert!(
            changed > 400,
            "la repetición no dibuja figuras 3D: {changed} píxeles cambiaron"
        );
    }

    #[test]
    fn replay_captures_the_referee_from_the_simulation() {
        let mut engine = engine_for_pause();
        engine.set_time_scale(20.0);
        for _ in 0..120 {
            engine.step(1.0 / 60.0);
        }
        let (position, facing) = engine.referee_position();
        let frame = capture_frame(&engine);
        assert_eq!(frame.referee.pos, position);
        assert_eq!(frame.referee.facing, facing.normalized_or(Vec2::X));

        let shirt = Color::rgb(240, 210, 52);
        let figure = replay_referee_figure(&frame, None, 0.0, engine.ball.pos, shirt, 0.5);
        // Misma malla y mismo kit de árbitro que en el partido, en su posición.
        assert_eq!(figure.position, position);
        assert_eq!(figure.kit, shirt);
        assert_eq!(figure.build, crate::player_model::referee_build());
        // El rig es un esqueleto animado: si el árbitro se desplaza entre
        // cuadros, la zancada cambia (no es una figura fija).
        let mut moving = frame.clone();
        moving.referee.pos = frame.referee.pos + Vec2::new(0.5, 0.0);
        let running =
            replay_referee_figure(&frame, Some(&moving), 0.5, engine.ball.pos, shirt, 0.5);
        assert_ne!(figure.rig.feet, running.rig.feet);
    }

    #[test]
    fn replay_referee_figure_renders_as_a_3d_mesh() {
        let mut engine = engine_for_pause();
        engine.set_time_scale(20.0);
        for _ in 0..90 {
            engine.step(1.0 / 60.0);
        }
        let frame = capture_frame(&engine);
        let referee = frame.referee.pos;
        // Cámara de cerca puesta sobre el árbitro.
        let camera = Camera::new(
            rb_render::Vec3::new(referee.x, referee.y - 9.0, 4.0),
            rb_render::Vec3::new(referee.x, referee.y, 1.0),
            34f32.to_radians(),
        );
        let render = |shirt: Color| {
            let mut fb = Framebuffer::new(320, 180);
            fb.clear(Color::BLACK);
            let mut scene = Scene3D::new(&mut fb, camera, None);
            let figure = replay_referee_figure(&frame, None, 0.0, engine.ball.pos, shirt, 0.7);
            scene.figures(&[figure]);
            drop(scene);
            fb.pixels().to_vec()
        };
        let red = render(Color::rgb(220, 30, 30));
        let blue = render(Color::rgb(30, 60, 220));
        let changed = red.iter().zip(blue.iter()).filter(|(a, b)| a != b).count();
        assert!(
            changed > 100,
            "el árbitro de la repetición no se dibuja como malla 3D: {changed} píxeles"
        );
        // Y la escena estática (arcos, red y banderines) también se dibuja.
        let mut fb = Framebuffer::new(320, 180);
        fb.clear(Color::BLACK);
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let mut scene = Scene3D::new(&mut fb, camera, None);
        add_static_pitch_meshes(&mut scene);
        drop(scene);
        assert!(fb.pixels().iter().any(|pixel| *pixel != 0));
        // La red reacciona al gol también en la escena 3D.
        let net_frame = |net: Option<(usize, rb_render::pitch::NetReaction)>| {
            let mut fb = Framebuffer::new(320, 180);
            fb.clear(Color::BLACK);
            // Cámara cerca del arco izquierdo: la malla ocupa píxeles suficientes.
            let camera = Camera::broadcast(Vec2::new(10.0, PITCH_WIDTH * 0.5));
            let mut scene = Scene3D::new(&mut fb, camera, None);
            add_static_pitch_meshes_with_net(&mut scene, net);
            drop(scene);
            fb.pixels().to_vec()
        };
        let rest = net_frame(None);
        let hit = net_frame(Some((0, rb_render::pitch::NetReaction::new(1.0, 0.10))));
        assert_ne!(rest, hit, "la red no reacciona en la escena 3D");
        // Determinista: misma reacción, mismo cuadro.
        assert_eq!(
            hit,
            net_frame(Some((0, rb_render::pitch::NetReaction::new(1.0, 0.10))))
        );
        // El viento deforma la red y los banderines de la escena 3D, también de
        // forma determinista.
        let windy_frame = |wind: rb_render::Wind, time: f32| {
            let mut fb = Framebuffer::new(320, 180);
            fb.clear(Color::BLACK);
            let camera = Camera::broadcast(Vec2::new(10.0, PITCH_WIDTH * 0.5));
            let mut scene = Scene3D::new(&mut fb, camera, None);
            add_static_pitch_meshes_with_wind(&mut scene, None, wind, time);
            drop(scene);
            fb.pixels().to_vec()
        };
        let calm = windy_frame(rb_render::Wind::CALM, 1.0);
        let windy = windy_frame(rb_render::Wind::new(0.9, 0.3), 1.0);
        assert_ne!(calm, windy, "el viento no mueve la red ni los banderines");
        assert_eq!(windy, windy_frame(rb_render::Wind::new(0.9, 0.3), 1.0));
    }

    #[test]
    fn card_events_plan_a_single_replay_with_reason() {
        let engine = engine_for_pause();
        let team = engine.teams[0].team_id;
        let player = engine.teams[0].players[0].player_id;
        let yellow = MatchEvent {
            minute: 23.5,
            kind: MatchEventKind::CardDetail {
                team,
                player,
                card: MatchCardKind::Yellow,
                reason: CardReason::Foul,
                second_yellow: false,
            },
        };
        let plan = card_replay_plan(&yellow).expect("la amarilla se repite");
        assert_eq!(plan.card, MatchCardKind::Yellow);
        assert_eq!(plan.reason, CardReason::Foul);
        assert_eq!(plan.team, team);
        assert_eq!(plan.player, player);
        assert_eq!(plan.minute, 23.5);
        let note = card_replay_note(&plan);
        assert!(note.contains("AMARILLA"), "{note}");
        assert!(note.contains("falta"), "{note}");

        // Otros eventos del partido no disparan una repetición.
        for kind in [
            MatchEventKind::Foul { team, player },
            MatchEventKind::Kickoff { team },
            MatchEventKind::YellowCard { team, player },
            MatchEventKind::Goal {
                team,
                scorer: Some(player),
                own_goal: false,
            },
        ] {
            assert!(
                card_replay_plan(&MatchEvent { minute: 1.0, kind }).is_none(),
                "sólo las tarjetas se repiten"
            );
        }

        // Doble amarilla: el lote trae amarilla y roja; queda una sola, la roja.
        let mut pending = None;
        merge_card_replay_plan(&mut pending, plan.clone());
        let red = CardReplayPlan {
            card: MatchCardKind::Red,
            reason: CardReason::SecondYellow,
            second_yellow: true,
            ..plan.clone()
        };
        merge_card_replay_plan(&mut pending, red);
        let chosen = pending.expect("hay plan");
        assert_eq!(chosen.card, MatchCardKind::Red);
        assert!(card_replay_note(&chosen).contains("DOBLE AMARILLA"));
        // Y al revés (roja primero) la amarilla posterior no la pisa.
        let mut pending = None;
        merge_card_replay_plan(&mut pending, chosen.clone());
        merge_card_replay_plan(&mut pending, plan);
        assert_eq!(pending.unwrap().card, MatchCardKind::Red);
        // Una roja directa pesa más que una doble amarilla.
        assert!(
            card_replay_rank(MatchCardKind::Red, false)
                > card_replay_rank(MatchCardKind::Red, true)
        );
        assert!(
            card_replay_rank(MatchCardKind::Red, true)
                > card_replay_rank(MatchCardKind::Yellow, false)
        );
    }

    #[test]
    fn card_replay_uses_history_and_consumes_its_plan_once() {
        let mut engine = engine_for_pause();
        for _ in 0..30 {
            engine.step(1.0 / 60.0);
        }
        let mut history = VecDeque::new();
        for _ in 0..CARD_REPLAY_FRAMES + 20 {
            history.push_back(capture_frame(&engine));
        }
        let team = engine.teams[0].team_id;
        let sanctioned = engine.teams[0].players[0].player_id;
        let plan = CardReplayPlan {
            card: MatchCardKind::Yellow,
            reason: CardReason::Spa,
            second_yellow: false,
            team,
            player: sanctioned,
            minute: 31.0,
        };
        let state = card_replay_state(&engine, &plan, &history, Color::RED, Color::BLUE)
            .expect("hay repetición");
        // Se repite sólo la ventana corta del clip, no toda la historia.
        assert_eq!(state.frames.len(), CARD_REPLAY_FRAMES);
        assert_eq!(state.index, 0);
        assert_eq!(state.minute, 31.0);
        assert_eq!(state.team_name, engine.teams[0].name);
        assert_eq!(state.team_color, Color::RED);
        assert_eq!(state.scorer_team, 0);
        assert_eq!(state.scorer_number, Some(engine.teams[0].players[0].number));
        assert!(
            state.scorer.contains(&engine.teams[0].players[0].name),
            "{}",
            state.scorer
        );
        assert!(state.note.starts_with("AMARILLA"), "{}", state.note);
        assert_eq!(state.note_color, card_replay_color(MatchCardKind::Yellow));
        assert!(matches!(
            state.kind,
            ReplayKind::Card {
                card: MatchCardKind::Yellow,
                second_yellow: false
            }
        ));

        // Sin cuadros guardados no hay repetición.
        assert!(
            card_replay_state(&engine, &plan, &VecDeque::new(), Color::RED, Color::BLUE).is_none()
        );
        // Con otra escena en curso el plan se descarta (el gol manda).
        let mut pending = Some(plan.clone());
        assert!(take_card_replay(
                &mut pending,
                &engine,
                &history,
                Color::RED,
                Color::BLUE,
                true
            )
        .is_none());
        assert!(pending.is_none(), "el plan se consume una sola vez");
        // Sin otra escena arranca la repetición.
        let mut pending = Some(plan);
        assert!(take_card_replay(
                &mut pending,
                &engine,
                &history,
                Color::RED,
                Color::BLUE,
                false
            )
        .is_some());
        assert!(pending.is_none());
    }

    #[test]
    fn replay_card_badge_draws_the_reason_over_the_pitch() {
        // Mismo cuadro con y sin motivo: cambia la franja del cartel (arriba a
        // la izquierda), no la cancha ni el HUD.
        let mut engine = engine_for_pause();
        for _ in 0..20 {
            engine.step(1.0 / 60.0);
        }
        let frame = capture_frame(&engine);
        let base = ReplayState {
            frames: vec![frame.clone(), frame],
            index: 1,
            timer: 0.0,
            scorer: "Nº 7 J. Pérez".to_string(),
            team_name: engine.teams[0].name.clone(),
            team_color: Color::RED,
            minute: 22.0,
            scorer_team: 0,
            scorer_number: Some(7),
            kind: ReplayKind::Goal,
            note: String::new(),
            note_color: Color::rgb(255, 210, 60),
        };
        let card = ReplayState {
            kind: ReplayKind::Card {
                card: MatchCardKind::Red,
                second_yellow: false,
            },
            note: "ROJA · juego brusco grave".to_string(),
            note_color: card_replay_color(MatchCardKind::Red),
            ..base.clone()
        };
        let render = |state: &ReplayState| {
            let mut fb = Framebuffer::new(640, 360);
            render_replay(
                &mut fb,
                state,
                "LOCAL",
                "VISITANTE",
                Color::RED,
                Color::BLUE,
                Color::GREEN,
                Color::rgb(255, 136, 0),
                &engine,
                2.0,
                None,
            );
            fb.pixels().to_vec()
        };
        let plain = render(&base);
        let with_note = render(&card);
        let mut changed = 0usize;
        for y in 90..160 {
            for x in 0..300 {
                if plain[y * 640 + x] != with_note[y * 640 + x] {
                    changed += 1;
                }
            }
        }
        assert!(changed > 150, "el motivo no se dibuja: {changed} píxeles");
        // Determinista: el mismo estado dibuja lo mismo.
        assert_eq!(render(&card), with_note);
    }

    /// Colores de kit de prueba para las escenas de repetición.
    const REPLAY_TEST_KITS: (Color, Color, Color, Color) = (
        Color::rgb(210, 40, 40),
        Color::rgb(40, 70, 210),
        Color::rgb(0, 170, 90),
        Color::rgb(255, 136, 0),
    );

    /// Figuras del cuadro con los kits de prueba.
    fn replay_test_figures(
        frame: &ReplayFrame,
        next: Option<&ReplayFrame>,
        mix: f32,
        index: usize,
        engine: &MatchEngine,
    ) -> Vec<Figure3D> {
        let (home, away, home_gk, away_gk) = REPLAY_TEST_KITS;
        replay_figures(
            frame,
            next,
            mix,
            index,
            home,
            away,
            home_gk,
            away_gk,
            engine,
            frame.ball,
        )
        .0
    }

    #[test]
    fn replay_stores_the_real_contact_and_draws_the_clash() {
        // Un choque real del motor: el cuadro guarda el evento y la repetición
        // lo dibuja como entrada, impacto y separación.
        let mut engine = engine_for_pause();
        engine.set_time_scale(20.0);
        let mut last = None;
        for _ in 0..4000 {
            engine.step(1.0 / 60.0);
            if let Some(contact) = engine.last_contact() {
                last = Some(contact);
                break;
            }
        }
        let contact = last.expect("el motor registra contactos en juego");
        let frame = capture_frame(&engine);
        let stored = frame
            .contact
            .expect("el cuadro guarda el contacto del motor");
        assert_eq!(stored.kind, contact.kind);
        assert_eq!(stored.minute, contact.minute);
        let number_of = |team: TeamId, player: PlayerId| {
            let index = engine.team_index(team).expect("equipo del motor");
            engine.teams[index]
                .players
                .iter()
                .find(|candidate| candidate.player_id == player)
                .expect("jugador del motor")
                .number
        };
        assert_eq!(
            stored.attacker.number,
            number_of(contact.team, contact.player)
        );
        assert_eq!(
            stored.victim.number,
            number_of(contact.victim_team, contact.victim)
        );
        let index_of = |actor: ReplayActor| {
            frame
                .players
                .iter()
                .position(|player| player.team == actor.team && player.number == actor.number)
                .expect("los dos participantes están en el cuadro")
        };
        let attacker = index_of(stored.attacker);
        let victim = index_of(stored.victim);
        // En el cuadro del impacto los cuerpos se cruzan: menos distancia que
        // el radio de contacto del tipo de entrada.
        let mut impact = frame.clone();
        impact.minute = contact.minute;
        let figures = replay_test_figures(&impact, None, 0.0, 0, &engine);
        let distance = figures[attacker].position.distance(figures[victim].position);
        assert!(
            distance < stored.distance(),
            "no hay contacto dibujado: {distance} >= {}",
            stored.distance()
        );
        // Antes vienen separados y después se sueltan: hay animación de entrada
        // y de separación, no una pose fija.
        let mut before = frame.clone();
        before.minute = contact.minute - 0.2 / 60.0;
        let mut after = frame.clone();
        after.minute = contact.minute + 0.9 / 60.0;
        let before_figures = replay_test_figures(&before, None, 0.0, 0, &engine);
        let after_figures = replay_test_figures(&after, None, 0.0, 0, &engine);
        let before_distance = before_figures[attacker]
            .position
            .distance(before_figures[victim].position);
        assert!(
            before_distance > distance,
            "la entrada no se acerca: {before_distance} <= {distance}"
        );
        assert_ne!(figures[attacker].rig, before_figures[attacker].rig);
        assert_ne!(figures[victim].rig, after_figures[victim].rig);
    }

    #[test]
    fn replay_draws_exactly_one_referee_with_the_3d_model() {
        let engine = engine_for_pause();
        let frame = capture_frame(&engine);
        for (index, mix) in [(0usize, 0.0f32), (0, 0.5), (1, 0.25)] {
            let figures =
                replay_test_figures(&frame, Some(&frame), mix, index, &engine);
            let referees: Vec<&Figure3D> =
                figures.iter().filter(|figure| figure.referee).collect();
            assert_eq!(referees.len(), 1, "un solo árbitro por cuadro");
            let referee = referees[0];
            // La representación es la malla 3D del partido, en su posición real.
            assert_eq!(referee.build, crate::player_model::referee_build());
            assert_eq!(referee.position, frame.referee.pos);
        }
    }

    #[test]
    fn full_replay_sequence_has_no_black_frames() {
        // Secuencia completa: todos los cuadros de un clip, con el fundido de
        // entrada del partido. Ningún plano puede quedar negro ni sin cancha.
        let mut engine = engine_for_pause();
        engine.set_time_scale(20.0);
        let mut steps = 0;
        while (engine.ball.pos.x < 30.0 || engine.ball.pos.x > 75.0) && steps < 2400 {
            engine.step(1.0 / 60.0);
            steps += 1;
        }
        let mut frames = Vec::with_capacity(CARD_REPLAY_FRAMES);
        for _ in 0..CARD_REPLAY_FRAMES {
            frames.push(capture_frame(&engine));
            engine.step(1.0 / 60.0);
        }
        let state = ReplayState {
            frames,
            index: 0,
            timer: 0.0,
            scorer: String::new(),
            team_name: engine.teams[0].name.clone(),
            team_color: Color::RED,
            minute: 30.0,
            scorer_team: 0,
            scorer_number: None,
            kind: ReplayKind::Goal,
            note: String::new(),
            note_color: Color::rgb(255, 210, 60),
        };
        let mut transition = replay_entry_transition(REPLAY_ENTRY_FADE);
        assert!(
            transition.peak() <= rb_render::SOFT_TRANSITION_PEAK + 1e-6,
            "la entrada a la repetición vuelve a fundir a negro pleno"
        );
        let mut fb = Framebuffer::new(320, 180);
        let mut angles = [false; 4];
        let mut worst = (0.0f32, 0usize);
        for index in 0..state.frames.len() {
            let mut current = state.clone();
            current.index = index;
            current.timer = 0.5;
            render_replay(
                &mut fb,
                &current,
                "LOCAL",
                "VISITANTE",
                Color::RED,
                Color::BLUE,
                Color::GREEN,
                Color::rgb(255, 136, 0),
                &engine,
                index as f32 / 30.0,
                None,
            );
            transition.update(0.016);
            transition.draw(&mut fb, Color::BLACK);
            angles[rb_render::replay_angle_index(current.progress())] = true;
            let mut dark = 0usize;
            let mut grass = 0usize;
            for pixel in fb.pixels() {
                let color = Color(*pixel);
                let luma = 0.2126 * color.r() as f32
                    + 0.7152 * color.g() as f32
                    + 0.0722 * color.b() as f32;
                if luma < 24.0 {
                    dark += 1;
                }
                if color.g() as i32 > color.r() as i32 + 18
                    && color.g() as i32 > color.b() as i32 + 18
                {
                    grass += 1;
                }
            }
            let total = fb.pixels().len() as f32;
            let dark_fraction = dark as f32 / total;
            if dark_fraction > worst.0 {
                worst = (dark_fraction, index);
            }
            assert!(
                dark_fraction < 0.95,
                "cuadro {index} casi negro: {:.1}% oscuro",
                dark_fraction * 100.0
            );
            assert!(
                grass as f32 / total > 0.02,
                "cuadro {index} sin cancha visible"
            );
        }
        assert!(
            angles.iter().all(|drawn| *drawn),
            "la secuencia no pasó por los cuatro planos de cámara"
        );
        assert!(
            worst.0 < 0.9,
            "peor cuadro {}: {:.1}% oscuro",
            worst.1,
            worst.0 * 100.0
        );
    }

    #[test]
    fn describe_event_covers_rule_events() {
        let engine = engine_for_pause();
        let team = engine.teams[0].team_id;
        let player = engine.teams[0].players[0].player_id;

        let (text_value, important) =
            describe_event(&engine, &MatchEventKind::AddedTime { seconds: 120 }).unwrap();
        assert!(text_value.contains("Tiempo añadido"), "{text_value}");
        assert!(text_value.contains("+2"), "{text_value}");
        assert!(important, "el anuncio del 4º árbitro merece cartel");

        for (reason, expected) in [
            (rb_sim::GoalDisallowedReason::Handball, "mano"),
            (rb_sim::GoalDisallowedReason::Foul, "falta"),
            (
                rb_sim::GoalDisallowedReason::IndirectFreeKick,
                "tiro libre indirecto",
            ),
        ] {
            let (text_value, important) =
                describe_event(&engine, &MatchEventKind::GoalDisallowed { team, reason }).unwrap();
            assert!(text_value.starts_with("Gol anulado"), "{text_value}");
            assert!(text_value.contains(expected), "{text_value}");
            assert!(important);
        }

        let (text_value, _) =
            describe_event(&engine, &MatchEventKind::PenaltyRetake { team }).unwrap();
        assert!(text_value.contains("Penal repetido"), "{text_value}");
        let (text_value, _) =
            describe_event(&engine, &MatchEventKind::DroppedBall { team }).unwrap();
        assert!(text_value.contains("Balón a tierra"), "{text_value}");
        let (text_value, _) =
            describe_event(&engine, &MatchEventKind::DoubleTouch { team }).unwrap();
        assert!(text_value.contains("Doble toque"), "{text_value}");
        let (text_value, important) =
            describe_event(&engine, &MatchEventKind::Handball { team, player }).unwrap();
        assert!(text_value.starts_with("Mano:"), "{text_value}");
        assert!(important);
    }

    fn engine_for_pause() -> MatchEngine {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let config = MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: 5,
        };
        let mut engine = MatchEngine::new(&world, config);
        engine.set_human_team(Some(0));
        engine
    }

    #[test]
    fn pause_menu_navigates_and_subs() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        assert_eq!(menu.view, PauseView::Main);
        menu.cursor = 1;
        assert_eq!(menu.activate(&mut engine), PauseAction::Redraw);
        assert_eq!(menu.view, PauseView::SubsOut);
        assert_eq!(menu.activate(&mut engine), PauseAction::Redraw);
        assert!(matches!(menu.view, PauseView::SubsIn { .. }));
        let subs_before = engine.teams[0].subs_used;
        menu.activate(&mut engine);
        assert_eq!(engine.teams[0].subs_used, subs_before + 1);
        assert_eq!(menu.view, PauseView::Main);
        assert!(menu.back());
    }

    #[test]
    fn pause_menu_refuses_subs_while_the_ball_is_in_play() {
        let mut engine = engine_for_pause();
        engine.phase = rb_sim::MatchPhase::Playing;
        let mut menu = PauseMenu::new();
        menu.cursor = 1;
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::Main, "no abre la lista de cambios");
        assert_eq!(
            menu.message.as_deref(),
            Some("Sólo se puede cambiar con el juego detenido.")
        );
    }

    #[test]
    fn pause_menu_allows_subs_at_a_stoppage() {
        let mut engine = engine_for_pause();
        // Entretiempo: interrupción del juego.
        engine.phase = rb_sim::MatchPhase::HalfTime;
        let mut menu = PauseMenu::new();
        menu.cursor = 1;
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::SubsOut);
        assert!(menu.message.is_none());
    }

    #[test]
    fn pause_menu_keeps_the_remaining_changes_count_after_one_sub() {
        let mut engine = engine_for_pause();
        let before = engine.remaining_substitutions(0);
        assert!(before >= 2);
        let out = subs_out_indices(&engine, 0)
            .into_iter()
            .find(|index| !engine.teams[0].players[*index].is_goalkeeper())
            .expect("hay jugadores de campo");
        let incoming = engine.teams[0]
            .bench_indices()
            .into_iter()
            .find(|index| !engine.teams[0].players[*index].is_goalkeeper())
            .expect("hay suplentes de campo");
        let mut menu = PauseMenu::new();
        menu.cursor = 1;
        menu.activate(&mut engine); // Main -> elegir quién sale
        menu.cursor = subs_out_indices(&engine, 0)
            .iter()
            .position(|index| *index == out)
            .unwrap();
        menu.activate(&mut engine); // elegir quién entra
        menu.cursor = engine.teams[0]
            .bench_indices()
            .iter()
            .position(|index| *index == incoming)
            .unwrap();
        let subs_before = engine.teams[0].subs_used;
        menu.activate(&mut engine); // cambio
        assert_eq!(engine.teams[0].subs_used, subs_before + 1);
        assert_eq!(engine.remaining_substitutions(0), before - 1);
        // Y todavía se puede volver a entrar al menú de cambios.
        menu.cursor = 1;
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::SubsOut);
    }

    #[test]
    fn pause_menu_adjusts_tactics() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.cursor = 2;
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::Tactics);
        let before = engine.teams[0].tactics.attacking;
        menu.cursor = 0;
        menu.adjust(&mut engine, -5);
        assert_eq!(engine.teams[0].tactics.attacking, before.saturating_sub(5));
        menu.adjust(&mut engine, 5);
        assert_eq!(engine.teams[0].tactics.attacking, before);
        for _ in 0..50 {
            menu.adjust(&mut engine, 5);
        }
        assert_eq!(engine.teams[0].tactics.attacking, 100);
    }

    #[test]
    fn pause_subs_switches_sides_with_left_and_right() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.view = PauseView::SubsOut;
        menu.cursor = 2;
        // Derecha entra a elegir quién entra; izquierda vuelve al mismo lugar.
        menu.adjust(&mut engine, 5);
        assert!(matches!(menu.view, PauseView::SubsIn { .. }));
        assert_eq!(menu.cursor, 0);
        menu.adjust(&mut engine, -5);
        assert_eq!(menu.view, PauseView::SubsOut);
        assert_eq!(menu.cursor, 2);
    }

    #[test]
    fn pause_subs_refuses_an_incoming_keeper_for_a_field_player() {
        let mut engine = engine_for_pause();
        let team = 0;
        let field_out = subs_out_indices(&engine, team)
            .into_iter()
            .find(|index| !engine.teams[team].players[*index].is_goalkeeper())
            .expect("hay jugadores de campo");
        let incoming = engine.teams[team].bench_indices()[0];
        engine.teams[team].players[incoming].position = rb_data::Position::Gk;
        let mut menu = PauseMenu::new();
        menu.view = PauseView::SubsIn { out: field_out };
        let subs_before = engine.teams[team].subs_used;
        menu.activate(&mut engine);
        assert_eq!(engine.teams[team].subs_used, subs_before, "no se hizo el cambio");
        assert!(
            menu.message
                .as_deref()
                .unwrap_or("")
                .to_lowercase()
                .contains("arquero"),
            "{:?}",
            menu.message
        );
    }

    #[test]
    fn pause_subs_rows_show_position_energy_and_marks() {
        let mut engine = engine_for_pause();
        let team = 0;
        let first = subs_out_indices(&engine, team)[0];
        engine.teams[team].players[first].yellow_cards = 1;
        engine.teams[team].players[first].injury = 1;
        engine.teams[team].players[first].stamina = 0.5;
        let menu = PauseMenu::new();
        let player = subs_player(&engine, team, first, &menu);
        assert!(player.yellow);
        assert!(player.is_injured());
        assert_eq!(player.stamina_percent(), 50);
        assert!(player.positions_label().starts_with(player.position.short()));
        let line = rb_ui::row_text(&player, None);
        assert!(line.contains("50%"), "{line}");
        assert!(line.contains(player.position.short()), "{line}");
        assert!(line.ends_with("YL"), "{line}");
    }

    #[test]
    fn pause_subs_uses_the_active_formation_slot() {
        let engine = engine_for_pause();
        let team = 0;
        let out = subs_out_indices(&engine, team)[0];
        let slot_index = engine.teams[team].players[out].formation_slot;
        let slots = active_formation_slots(&engine, team);
        assert_eq!(covered_slot(&engine, team, out), slots[slot_index].position);
    }

    #[test]
    fn pause_subs_click_selects_the_row_and_confirms_it() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.view = PauseView::SubsOut;
        let rows = subs_out_indices(&engine, 0).len();
        let (px, py, pw, ph) = pause_panel_rect_for(1280, 720);
        let layout = rb_ui::SubsLayout::new(
            rb_ui::SubsRect::new(px + 32, py + 100, pw - 64, ph - 170),
            rows,
        );
        let (x, y) = layout.row(2).center();
        menu.subs_click(&mut engine, 1280, 720, x, y);
        assert_eq!(menu.cursor, 2);
        // El segundo clic sobre la fila ya elegida la confirma.
        menu.subs_click(&mut engine, 1280, 720, x, y);
        assert!(matches!(menu.view, PauseView::SubsIn { .. }));
    }

    #[test]
    fn pause_subs_view_draws_the_list_and_the_pitch() {
        let engine = engine_for_pause();
        let team = 0;
        let out = subs_out_indices(&engine, team)[0];
        let mut menu = PauseMenu::new();
        menu.view = PauseView::SubsIn { out };
        menu.attach_positions(&World::sample(), &engine);
        let mut fb = Framebuffer::new(1280, 720);
        draw_pause_menu(
            &mut fb,
            &engine,
            &menu,
            &menu_theme(),
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
        );
        // El césped de la mini cancha se pintó: una esquina libre de líneas y
        // de fichas es verde cancha, no el fondo oscuro del panel.
        let rows = engine.teams[team].bench_indices().len();
        let (px, py, pw, ph) = pause_panel_rect_for(1280, 720);
        let layout = rb_ui::SubsLayout::new(
            rb_ui::SubsRect::new(px + 32, py + 100, pw - 64, ph - 170),
            rows,
        );
        let (cx, cy) = layout.pitch_point(0.05, 0.95);
        let pixel = fb.get_pixel(cx, cy).expect("pixel dentro de la cancha");
        assert_eq!(
            (pixel.r(), pixel.g(), pixel.b()),
            (28, 96, 52),
            "la esquina de la cancha es césped"
        );
        // Y la segunda fila de la lista dibujó texto sobre el fondo.
        if rows > 1 {
            let row = layout.row(1);
            let painted = (row.x..row.right()).step_by(3).any(|x| {
                fb.get_pixel(x, row.y + 8) != Some(Color::rgb(8, 16, 14))
            });
            assert!(painted, "la fila tiene texto dibujado");
        }
    }

    #[test]
    fn pause_menu_without_subs_reports_message() {
        let mut engine = engine_for_pause();
        engine.teams[0].max_subs = 0;
        let mut menu = PauseMenu::new();
        menu.cursor = 1;
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::Main);
        assert_eq!(
            menu.message.as_deref(),
            Some("No quedan sustituciones.")
        );
    }

    #[test]
    fn pause_menu_reports_no_subs_left_after_five_changes() {
        let mut engine = engine_for_pause();
        for expected_remaining in (0..5).rev() {
            let out = subs_out_indices(&engine, 0)
                .into_iter()
                .find(|index| !engine.teams[0].players[*index].is_goalkeeper())
                .expect("hay jugadores de campo");
            let incoming = engine.teams[0]
                .bench_indices()
                .into_iter()
                .find(|index| !engine.teams[0].players[*index].is_goalkeeper())
                .expect("hay suplentes de campo");
            engine
                .substitute(
                    0,
                    engine.teams[0].players[out].player_id,
                    engine.teams[0].players[incoming].player_id,
                )
                .unwrap();
            assert_eq!(engine.remaining_substitutions(0), expected_remaining);
        }
        let mut menu = PauseMenu::new();
        menu.cursor = 1;
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::Main);
        assert_eq!(
            menu.message.as_deref(),
            Some("No quedan sustituciones.")
        );
    }

    #[test]
    fn pause_menu_can_manage_both_teams() {
        let mut engine = engine_for_pause();
        assert!(engine.set_human_team_slot(1, Some(1)));
        let mut menu = PauseMenu::new();
        assert_eq!(menu.team_slot, 0);
        menu.cycle_team_slot(&engine);
        assert_eq!(menu.team_slot, 1);
        menu.view = PauseView::SubsOut;
        let expected = engine.teams[1]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            .count();
        assert_eq!(menu.list_len(&engine), expected);
        menu.cycle_team_slot(&engine);
        assert_eq!(menu.team_slot, 0);
        // Con un solo humano no cambia.
        assert!(!engine.set_human_team_slot(1, None));
        menu.cycle_team_slot(&engine);
        assert_eq!(menu.team_slot, 0);
    }

    #[test]
    fn pause_menu_opens_the_controls_page() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.cursor = 4;
        assert_eq!(menu.activate(&mut engine), PauseAction::Redraw);
        assert_eq!(menu.view, PauseView::Controls);
        // La página es sólo informativa: no tiene lista navegable.
        assert_eq!(menu.list_len(&engine), 0);
        menu.up(&engine);
        assert_eq!(menu.cursor, 0);
        assert!(!menu.back());
        assert_eq!(menu.view, PauseView::Main);
    }

    #[test]
    fn pause_data_view_shows_the_match_data() {
        let mut engine = engine_for_pause();
        engine.phase = rb_sim::MatchPhase::Playing;
        let mut menu = PauseMenu::new();
        // "Datos" es la fila 7 del menú principal (antes de salir).
        menu.cursor = 7;
        assert_eq!(menu.activate(&mut engine), PauseAction::Redraw);
        assert_eq!(menu.view, PauseView::Data);
        // Es informativo: no hay lista navegable.
        assert_eq!(menu.list_len(&engine), 0);
        // Se dibuja sin ventana y se vuelve a la pausa.
        let mut fb = Framebuffer::new(1280, 720);
        draw_pause_menu(
            &mut fb,
            &engine,
            &menu,
            &menu_theme(),
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
        );
        assert!(!menu.back(), "Datos vuelve a la pausa, no la cierra");
        assert_eq!(menu.view, PauseView::Main);
    }

    #[test]
    fn buffered_action_waits_for_the_cooldown_and_then_fires() {
        let mut engine = engine_for_pause();
        engine.phase = rb_sim::MatchPhase::Playing;
        engine.step(1.0 / 60.0);
        let (team, index) = controlled_player(&engine, 0).expect("hay jugador controlado");
        engine.ball.owner = Some(rb_sim::PlayerRef {
            team,
            player: index,
        });
        // Con el jugador en cooldown, el pase se guarda en vez de perderse.
        engine.teams[team].players[index].action_cooldown = 0.3;
        let mut buffer = InputBuffer::new();
        route_input(
            &mut engine,
            &mut buffer,
            0,
            PlayerInput {
                pass: true,
                ..Default::default()
            },
            0.0,
        );
        assert_eq!(
            buffer.pending(0).map(|intent| intent.kind),
            Some(IntentKind::Pass)
        );
        drain_input_buffer(&mut engine, &mut buffer, 0.04);
        assert!(buffer.pending(0).is_some(), "en cooldown no se consume");
        // Al liberarse el cooldown, la intención se consume.
        engine.teams[team].players[index].action_cooldown = 0.0;
        drain_input_buffer(&mut engine, &mut buffer, 0.05);
        assert!(buffer.pending(0).is_none(), "libre, se consume");
    }

    #[test]
    fn halftime_panel_records_the_talk_and_resumes() {
        let mut engine = engine_for_pause();
        engine.phase = rb_sim::MatchPhase::HalfTime;
        let mut menu = PauseMenu::halftime();
        assert_eq!(menu.view, PauseView::Halftime);
        assert_eq!(
            menu.list_len(&engine),
            crate::match_data::TeamTalk::ALL.len() + 1
        );
        // Elegir "Empuje": queda registrada y avisa qué le falta al motor.
        menu.cursor = 1;
        assert_eq!(menu.activate(&mut engine), PauseAction::Redraw);
        assert_eq!(menu.talk, Some(crate::match_data::TeamTalk::Push));
        let message = menu.message.as_deref().unwrap_or("");
        assert!(message.contains("Empuje"), "{message}");
        assert!(message.contains("apply_team_talk"), "{message}");
        // El panel completo se dibuja sin ventana.
        let mut fb = Framebuffer::new(1280, 720);
        draw_pause_menu(
            &mut fb,
            &engine,
            &menu,
            &menu_theme(),
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
        );
        // La última fila ("Continuar") reanuda el partido.
        menu.cursor = crate::match_data::TeamTalk::ALL.len();
        assert_eq!(menu.activate(&mut engine), PauseAction::Resume);
        // Esc también reanuda desde el entretiempo.
        menu.cursor = 0;
        assert!(menu.back());
    }

    #[test]
    fn pause_quick_tactics_edits_advanced_instructions() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.cursor = 2;
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::Tactics);
        assert_eq!(menu.list_len(&engine), TACTIC_ROWS.len());
        assert_eq!(quick_tactic_rows(&engine, 0).len(), TACTIC_ROWS.len());

        // Estilo, marcaje y trampa se eligen con A/D.
        menu.cursor = 5;
        let before = engine.instructions(0).style;
        menu.adjust(&mut engine, 5);
        assert_ne!(engine.instructions(0).style, before);
        menu.cursor = 6;
        let before = engine.instructions(0).marking;
        menu.adjust(&mut engine, 5);
        assert_ne!(engine.instructions(0).marking, before);
        menu.cursor = 7;
        let before = engine.instructions(0).offside_trap;
        menu.adjust(&mut engine, 5);
        assert_eq!(engine.instructions(0).offside_trap, !before);
        assert_eq!(engine.teams[0].tactics.offside_trap, !before);

        // Agresividad, apoyo y fluidez: valores acotados y visibles.
        menu.cursor = 8;
        let before = engine.instructions(0).tackle_aggression;
        menu.adjust(&mut engine, -5);
        assert_eq!(
            engine.instructions(0).tackle_aggression,
            before.saturating_sub(5)
        );
        menu.cursor = 9;
        menu.adjust(&mut engine, 5);
        assert!(engine.instructions(0).attack_support <= 3);
        menu.cursor = 10;
        for _ in 0..40 {
            menu.adjust(&mut engine, 5);
        }
        assert_eq!(engine.instructions(0).fluidity, 100);

        // Enter en la táctica rápida abre la estrategia completa.
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::GamePlan);
        assert!(menu.plan.is_some());
    }

    #[test]
    fn pause_opens_the_full_strategy_screen_and_closes_back_to_pause() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.cursor = 3;
        assert_eq!(menu.activate(&mut engine), PauseAction::Redraw);
        assert_eq!(menu.view, PauseView::GamePlan);
        let plan = menu.plan.as_ref().expect("plan abierto");
        assert_eq!(plan.team, 0);
        assert_eq!(plan.players.len(), 11);
        assert_eq!(plan.rivals.len(), 10);

        menu.plan_input(&mut engine, PlanInput::Back);
        assert_eq!(menu.view, PauseView::Main);
        assert!(menu.plan.is_none());
        assert_eq!(menu.cursor, 3);
    }

    #[test]
    fn strategy_keyboard_changes_reach_the_engine() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.open_plan(&engine);
        menu.plan
            .as_mut()
            .unwrap()
            .focus_on_row(PlanRow::Field(PlanField::Fluidity));
        let before = engine.instructions(0).fluidity;
        menu.plan_input(&mut engine, PlanInput::Right);
        assert_eq!(engine.instructions(0).fluidity, (before + 5).min(100));

        // Un preset se aplica con un atajo numérico y se escribe en el motor.
        menu.plan_apply_preset(&mut engine, 3);
        assert_eq!(
            engine.instructions(0),
            rb_sim::TacticalPreset::HighPress.instructions()
        );
        assert_eq!(
            menu.plan.as_ref().unwrap().active_preset(),
            Some(rb_sim::TacticalPreset::HighPress)
        );
    }

    #[test]
    fn strategy_mouse_hoveres_clicks_and_drags() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.open_plan(&engine);
        let layout = GamePlanLayout::new(1280, 720, menu.plan.as_ref().unwrap());

        // Hover sobre un token.
        let token = layout.tokens[0];
        menu.plan_hover(1280, 720, token.center().x as i32, token.center().y as i32);
        assert_eq!(menu.plan.as_ref().unwrap().hover, Some(PlanHit::Token(0)));

        // Clic y arrastre sobre la barra de un slider.
        let bar = layout.slider_bar(PlanField::DefensiveLine).unwrap();
        menu.plan_click(
            &mut engine,
            1280,
            720,
            bar.min.x as i32 + 4,
            bar.center().y as i32,
        );
        assert!(menu.plan.as_ref().unwrap().dragging.is_some());
        let x = (bar.min.x + bar.width() * 0.8) as i32;
        menu.plan_drag(&mut engine, 1280, 720, x, bar.center().y as i32);
        assert_eq!(engine.instructions(0).defensive_line, 80);
        menu.plan_end_drag();
        assert!(menu.plan.as_ref().unwrap().dragging.is_none());

        // Clic en la fila "Deber" abre el menú y una opción lo aplica.
        let duty = layout.row(PlanRow::Duty).unwrap();
        menu.plan_click(
            &mut engine,
            1280,
            720,
            duty.center().x as i32,
            duty.center().y as i32,
        );
        assert_eq!(menu.plan.as_ref().unwrap().menu, Some(PlanMenu::Duty));
        let layout = GamePlanLayout::new(1280, 720, menu.plan.as_ref().unwrap());
        let option = layout.menu_options[1];
        menu.plan_click(
            &mut engine,
            1280,
            720,
            option.center().x as i32,
            option.center().y as i32,
        );
        let plan = menu.plan.as_ref().unwrap();
        let id = plan.selected_id().unwrap();
        assert_eq!(engine.orders(0).duty(id), rb_sim::PlayerDuty::StayBack);
    }

    #[test]
    fn strategy_gamepad_navigates_and_adjusts() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.open_plan(&engine);

        let down = rb_render::GamepadState {
            buttons: GamepadButtons {
                dpad_down: true,
                ..GamepadButtons::NONE
            },
            ..Default::default()
        };
        pause_pad_action(&mut menu, &mut engine, &down, GamepadButtons::NONE);
        assert_eq!(
            menu.plan.as_ref().unwrap().focused(),
            PlanRow::Field(PlanField::DefensiveLine)
        );

        let before = engine.instructions(0).defensive_line;
        let right = rb_render::GamepadState {
            buttons: GamepadButtons {
                dpad_right: true,
                ..GamepadButtons::NONE
            },
            ..Default::default()
        };
        pause_pad_action(&mut menu, &mut engine, &right, GamepadButtons::NONE);
        assert_eq!(engine.instructions(0).defensive_line, (before + 5).min(100));

        // LB/RB cambian de preset.
        let shoulder = rb_render::GamepadState {
            buttons: GamepadButtons {
                right_shoulder: true,
                ..GamepadButtons::NONE
            },
            ..Default::default()
        };
        pause_pad_action(&mut menu, &mut engine, &shoulder, GamepadButtons::NONE);
        assert!(menu.plan.as_ref().unwrap().active_preset().is_some());
    }

    #[test]
    fn strategy_persists_instructions_and_orders_per_team() {
        let dir = std::env::temp_dir().join(format!(
            "rustball-plan-app-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.save_dir = Some(dir.clone());
        menu.open_plan(&engine);
        let (mark_id, corner_id) = {
            let plan = menu.plan.as_mut().unwrap();
            plan.instructions.fluidity = 77;
            plan.instructions.attack_support = 3;
            plan.orders
                .set_duty(plan.players[4].id, rb_sim::PlayerDuty::StayBack);
            plan.orders
                .set_corner_role(plan.players[7].id, Some(rb_sim::SetPieceRole::NearPost));
            (plan.players[4].id, plan.players[7].id)
        };
        menu.plan_save();
        assert!(GamePlanBook::path(&dir).exists());

        // Otra pausa carga el libro del disco y recupera el plan completo.
        let mut other = PauseMenu::new();
        other.save_dir = Some(dir.clone());
        other.plan_book = GamePlanBook::load(&dir);
        other.open_plan(&engine);
        other.plan_load(&mut engine);
        let plan = other.plan.as_ref().unwrap();
        assert_eq!(plan.instructions.fluidity, 77);
        assert_eq!(plan.instructions.attack_support, 3);
        assert_eq!(engine.instructions(0).fluidity, 77);
        assert_eq!(engine.orders(0).duty(mark_id), rb_sim::PlayerDuty::StayBack);
        assert_eq!(
            engine.orders(0).corner_role(corner_id),
            Some(rb_sim::SetPieceRole::NearPost)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strategy_screen_and_quick_panel_draw_without_a_window() {
        let engine = engine_for_pause();
        let theme = menu_theme();
        let mut menu = PauseMenu::new();
        menu.open_plan(&engine);
        if let Some(plan) = menu.plan.as_mut() {
            plan.orders
                .set_corner_role(plan.players[6].id, Some(rb_sim::SetPieceRole::NearPost));
        }
        let mut fb = Framebuffer::new(1280, 720);
        draw_game_plan(&mut fb, &engine, &menu, &theme);
        let first = fb.pixels()[0];
        assert!(
            fb.pixels().iter().any(|pixel| *pixel != first),
            "dibuja algo"
        );
        let layout = GamePlanLayout::new(1280, 720, menu.plan.as_ref().unwrap());
        assert_eq!(layout.tokens.len(), 11);
        assert!(layout.row(PlanRow::Save).is_some());

        menu.view = PauseView::Tactics;
        let mut quick = Framebuffer::new(1280, 720);
        draw_pause_menu(
            &mut quick,
            &engine,
            &menu,
            &theme,
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
        );
        let first = quick.pixels()[0];
        assert!(quick.pixels().iter().any(|pixel| *pixel != first));
    }

    #[test]
    fn pre_match_rows_cover_each_mode() {
        assert_eq!(
            pre_match_rows(true),
            vec![
                PreMatchRow::Strategy,
                PreMatchRow::Play,
                PreMatchRow::Simulate,
                PreMatchRow::Back
            ]
        );
        assert_eq!(
            pre_match_rows(false),
            vec![PreMatchRow::Strategy, PreMatchRow::Play, PreMatchRow::Back]
        );
        let mut labels: Vec<&str> = [
            PreMatchRow::Strategy,
            PreMatchRow::Play,
            PreMatchRow::Simulate,
            PreMatchRow::Back,
        ]
        .iter()
        .map(|row| pre_match_label(*row))
        .collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 4);
    }

    #[test]
    fn pre_match_info_knows_human_and_rival_sides() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let mut info = PreMatchInfo {
            title: "Previa".into(),
            breadcrumb: String::new(),
            context: String::new(),
            home: ids[0],
            away: ids[1],
            human_side: 0,
            rules: CompetitionRules::standard(),
            seed: 1,
            allow_simulate: true,
        };
        assert_eq!(info.human_side(), 0);
        assert_eq!(info.human_team(), ids[0]);
        assert_eq!(info.rival_team(), ids[1]);
        assert_eq!(info.rival_side(), 1);
        info.human_side = 1;
        assert_eq!(info.human_team(), ids[1]);
        assert_eq!(info.rival_team(), ids[0]);
        assert_eq!(info.rival_side(), 0);
        // Un índice fuera de rango se acota a visitante.
        info.human_side = 9;
        assert_eq!(info.human_side(), 1);
    }

    #[test]
    fn pre_match_engine_sets_the_human_slot_and_plan() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let info = PreMatchInfo {
            title: "Previa".into(),
            breadcrumb: String::new(),
            context: String::new(),
            home: ids[0],
            away: ids[1],
            human_side: 0,
            rules: CompetitionRules::standard(),
            seed: 5,
            allow_simulate: true,
        };
        let mut engine = pre_match_engine(&world, &rb_ui::LineupBook::new(), &info);
        assert_eq!(engine.human_team_slot(0), Some(0));
        assert_eq!(engine.human_count(), 1);
        // La estrategia ve el once completo del equipo humano.
        let plan = GamePlanState::from_engine(&engine, 0);
        assert_eq!(plan.players.len(), 11);
        // El plan rival se puede asignar antes de jugar.
        let source = rb_ui::assign_rival_plan(&mut engine, &world, 1);
        assert_eq!(source, PlanSource::Generated);
    }

    fn engine_pair(world: &World) -> MatchEngine {
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        MatchEngine::new(
            world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 3,
            },
        )
    }

    /// Luminancia media de un cuadro (0..255) sobre los canales RGB.
    fn mean_luma(fb: &Framebuffer) -> f32 {
        let total: u64 = fb
            .pixels()
            .iter()
            .map(|p| ((p & 0xFF) + ((p >> 8) & 0xFF) + ((p >> 16) & 0xFF)) as u64)
            .sum();
        total as f32 / (fb.pixels().len() as f32 * 3.0)
    }

    #[test]
    fn kickoff_frame_is_drawn_and_the_return_transition_is_soft() {
        // El reinicio desde el círculo central no debe quedar en negro: el
        // cuadro de kickoff dibuja cancha, jugadores y HUD.
        let world = World::sample();
        let mut engine = engine_pair(&world);
        engine.set_human_team(Some(0));
        place_kickoff_kicker(&mut engine, 0);
        let mut fb = Framebuffer::new(640, 360);
        let mut animator = PoseAnimator::new();
        warm_up_animator(&mut animator, &engine, 45);
        render_match(
            &mut fb,
            &engine,
            &engine.teams[0].name,
            &engine.teams[1].name,
            MatchKitColors::from_colors(
                Color::rgb(200, 48, 48),
                Color::rgb(48, 96, 200),
                Color::rgb(0, 170, 0),
                Color::rgb(255, 136, 0),
            ),
            CameraMode::Broadcast,
            world.settings.camera_height,
            engine.ball.pos,
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
            1.0,
            &[],
            &mut animator,
            1.0 / 60.0,
            0.0,
            0.0,
            None,
        );
        let luma = mean_luma(&fb);
        assert!(luma > 25.0, "cuadro de kickoff casi negro: luma {luma}");
        let black = fb
            .pixels()
            .iter()
            .filter(|p| ((**p & 0xFF) + ((**p >> 8) & 0xFF) + ((**p >> 16) & 0xFF)) < 24)
            .count();
        assert!(
            black * 20 < fb.pixels().len(),
            "demasiado negro en el kickoff: {black} de {}",
            fb.pixels().len()
        );

        // La transición de vuelta al juego es parcial: nunca tapa el cuadro.
        let mut transition = rb_render::SceneTransition::new();
        transition.trigger_soft(0.5);
        assert_eq!(transition.peak(), rb_render::SOFT_TRANSITION_PEAK);
        let mut peak = 0.0f32;
        for _ in 0..40 {
            transition.update(0.016);
            peak = peak.max(transition.factor());
        }
        assert!(
            peak <= rb_render::SOFT_TRANSITION_PEAK + 1e-6,
            "la vuelta al juego llegó a negro {peak}"
        );
    }

    #[test]
    fn match_hud_hint_is_one_short_line_without_the_full_controls_list() {
        let world = World::sample();
        let mut engine = engine_pair(&world);
        engine.set_human_team(Some(0));
        let controls = rb_ui::MultiplayerSetup::default();
        let hint = match_hud_hint(&engine, ControlProfile::default(), &controls);
        assert!(
            !hint.contains('\n'),
            "el HUD del partido no es multilínea: {hint}"
        );
        assert!(hint.len() <= 120, "ayuda del HUD demasiado larga: {hint}");
        // La lista larga de combinaciones ya no se dibuja en el partido.
        for family in [
            "pared",
            "bombeado",
            "amague",
            "supercancel",
            "segundo jugador",
            "apuntado manual",
        ] {
            assert!(!hint.contains(family), "{family:?} sigue en el HUD: {hint}");
        }
        // El perfil activo va en la línea, y por defecto es PES.
        assert!(hint.starts_with("[Perfil PES]"), "{hint}");
        // La explicación completa sigue disponible en la pausa.
        assert!(ControlProfile::default()
            .help_lines()
            .iter()
            .any(|line| line.contains("pared")));
    }

    /// Dos juegos de kits que obligan a camisetas de árbitro distintas: sirven
    /// para aislar la figura del árbitro por diferencia de cuadros.
    fn contrasting_kit_sets() -> [MatchKitColors; 2] {
        [
            MatchKitColors::from_colors(
                Color::rgb(200, 48, 48),
                Color::rgb(48, 96, 200),
                Color::rgb(0, 170, 0),
                Color::rgb(255, 136, 0),
            ),
            MatchKitColors::from_colors(
                Color::rgb(242, 210, 52),
                Color::rgb(40, 208, 220),
                Color::rgb(232, 64, 160),
                Color::rgb(18, 18, 22),
            ),
        ]
    }

    #[test]
    fn referee_closeup_is_deterministic_and_wears_the_engine_kit() {
        let world = World::sample();
        let mut engine = engine_pair(&world);
        for _ in 0..120 {
            engine.step(1.0 / 60.0);
        }
        let kit_sets = contrasting_kit_sets();
        sync_referee_kits(&mut engine, &kit_sets[0]);
        let shirt = referee_shirt_color(&engine);
        let render = |engine: &MatchEngine| {
            let mut fb = Framebuffer::new(480, 270);
            let mut animator = PoseAnimator::new();
            warm_up_referee(&mut animator, engine, 45);
            let camera = render_referee_closeup(&mut fb, engine, &mut animator, 1.0 / 60.0);
            (fb, camera)
        };
        let (first, camera) = render(&engine);
        let (second, _) = render(&engine);
        assert_eq!(
            first.pixels(),
            second.pixels(),
            "el primer plano del árbitro debe ser determinista"
        );
        // La camiseta del primer plano es exactamente la que resolvió el motor.
        assert_eq!(shirt, referee_shirt_color(&engine));
        let mut bare = Framebuffer::new(480, 270);
        rb_render::draw_pitch(&mut bare, &camera);
        assert_ne!(
            first.pixels(),
            bare.pixels(),
            "el árbitro debe dibujarse sobre la cancha"
        );
        // Otra camiseta de árbitro para el mismo cuadro: lo que cambia es la
        // indumentaria del árbitro, así se la puede contar sin adivinar tonos.
        sync_referee_kits(&mut engine, &kit_sets[1]);
        let other = referee_shirt_color(&engine);
        assert!(
            crate::match_wire::engine_rgb(shirt).delta_e2000(crate::match_wire::engine_rgb(other))
                > 20.0,
            "los dos kits de prueba deberían dar camisetas distintas: {shirt:?} vs {other:?}"
        );
        let (third, _) = render(&engine);
        let shirt_pixels = first
            .pixels()
            .iter()
            .zip(third.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            shirt_pixels > 20,
            "pocos píxeles de camiseta de árbitro: {shirt_pixels}"
        );
        let dark_pixels = first
            .pixels()
            .iter()
            .filter(|p| {
                let c = Color(**p);
                c.r() < 45 && c.g() < 45 && c.b() < 45
            })
            .count();
        assert!(
            dark_pixels > 20,
            "pocos píxeles de short/medias negros: {dark_pixels}"
        );
    }

    #[test]
    fn referee_appears_at_his_projected_position() {
        let world = World::sample();
        let mut engine = engine_pair(&world);
        for _ in 0..150 {
            engine.step(1.0 / 60.0);
        }
        let (position, _) = engine.referee_position();
        let viewport = (1280u32, 720u32);
        // Los mismos cuatro kits dibujados en los dos cuadros: lo único que
        // cambia entre ellos es la camiseta del árbitro, así que la diferencia
        // de píxeles es exactamente su figura.
        let drawn = [
            Color::rgb(200, 48, 48),
            Color::rgb(48, 96, 200),
            Color::rgb(0, 170, 0),
            Color::rgb(255, 136, 0),
        ];
        let kit_sets = contrasting_kit_sets();
        let render = |engine: &MatchEngine| {
            let mut fb = Framebuffer::new(1280, 720);
            let mut animator = PoseAnimator::new();
            warm_up_animator(&mut animator, engine, 45);
            render_match(
                &mut fb,
                engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                MatchKitColors::from_colors(drawn[0], drawn[1], drawn[2], drawn[3]),
                CameraMode::Close,
                world.settings.camera_height,
                position,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                1.0,
                &[],
                &mut animator,
                1.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            fb
        };
        sync_referee_kits(&mut engine, &kit_sets[0]);
        let first = render(&engine);
        sync_referee_kits(&mut engine, &kit_sets[1]);
        let second = render(&engine);
        let camera = match_camera(CameraMode::Close, position, world.settings.camera_height);
        let projected = camera
            .project(position, viewport)
            .expect("el árbitro debe caer dentro del cuadro");
        // Centro de la figura del árbitro: los píxeles que cambian entre las dos
        // camisetas.
        let mut sum = (0i64, 0i64);
        let mut count = 0i64;
        for y in 0..first.height() {
            for x in 0..first.width() {
                if first.get_pixel(x as i32, y as i32) != second.get_pixel(x as i32, y as i32) {
                    sum.0 += x as i64;
                    sum.1 += y as i64;
                    count += 1;
                }
            }
        }
        assert!(
            count > 40,
            "no se encontró la figura del árbitro: {count} píxeles"
        );
        let cx = sum.0 as f32 / count as f32;
        let cy = sum.1 as f32 / count as f32;
        assert!(
            (cx - projected.x).abs() < 40.0,
            "el árbitro se dibuja en x={cx}, su posición proyectada es {}",
            projected.x
        );
        assert!(
            cy < projected.y && projected.y - cy < 140.0,
            "el árbitro se dibuja en y={cy}, sus pies están en {}",
            projected.y
        );
    }

    #[test]
    fn the_rendered_referee_color_is_the_engine_color() {
        // Una única fuente de verdad: el color que se pasa a la malla 3D y a la
        // figura 2D es el que resolvió el motor, convertido al render.
        let world = World::sample();
        let engine = engine_pair(&world);
        let rgb = engine.referee_kit_color();
        let shirt = referee_shirt_color(&engine);
        assert_eq!(shirt, Color::rgb(rgb.r, rgb.g, rgb.b));
        let look = referee_look(&engine);
        assert_eq!(look.shirt, shirt);
        let (position, facing) = engine.referee_position();
        assert_eq!(look.position, position);
        assert!(look.facing.dot(facing.normalized_or(Vec2::X)) > 0.99);
    }

    #[test]
    fn the_2d_referee_fallback_is_drawn_with_the_engine_color() {
        let world = World::sample();
        let engine = engine_pair(&world);
        let look = referee_look(&engine);
        let camera = match_camera(
            CameraMode::Close,
            look.position,
            world.settings.camera_height,
        );
        let draw = |referee: Option<RefereeLook>| {
            let mut fb = Framebuffer::new(640, 360);
            rb_render::draw_match_view_at_with_referee(
                &mut fb,
                &camera,
                &StadiumStyle::default(),
                0.0,
                referee,
            );
            fb
        };
        let with = draw(Some(look));
        let without = draw(None);
        assert_ne!(
            with.pixels(),
            without.pixels(),
            "la figura 2D de respaldo del árbitro no se dibujó"
        );
        // Los píxeles que aporta la figura incluyen la camiseta pedida tal
        // cual: la app no tiene paleta propia.
        let figure_pixels: Vec<u32> = with
            .pixels()
            .iter()
            .zip(without.pixels())
            .filter(|(a, b)| a != b)
            .map(|(a, _)| *a)
            .collect();
        assert!(
            figure_pixels.contains(&look.shirt.0),
            "la camiseta {} no aparece en la figura 2D",
            look.shirt.to_hex()
        );
    }

    #[test]
    fn the_referee_never_looks_like_any_of_the_four_kits_of_a_world_match() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        assert!(ids.len() >= 8, "mundo de ejemplo chico: {}", ids.len());
        let mut worst = f32::INFINITY;
        let mut worst_case = String::new();
        let mut checked = 0usize;
        // Muestra acotada de pares del mundo: cubre familias cromáticas sin
        // crear un motor por cada par posible.
        let sample: Vec<TeamId> = ids.iter().copied().take(8).collect();
        for home in &sample {
            for away in &sample {
                if home == away {
                    continue;
                }
                let kits = MatchKitColors::for_match(&world, *home, *away);
                let mut engine = MatchEngine::new(
                    &world,
                    MatchConfig {
                        home: *home,
                        away: *away,
                        rules: CompetitionRules::standard(),
                        physics: world.physics,
                        seed: 5,
                    },
                );
                sync_referee_kits(&mut engine, &kits);
                // El color que dibuja el render es el que resolvió el motor.
                let shirt = referee_shirt_color(&engine);
                assert_eq!(shirt, render_color(engine.referee_kit_color()));
                let shirt_rgb = crate::match_wire::engine_rgb(shirt);
                for kit in crate::match_wire::on_pitch_rgb(&kits) {
                    let contrast = shirt_rgb.delta_e2000(kit);
                    if contrast < worst {
                        worst = contrast;
                        worst_case = format!(
                            "{} vs {}: árbitro {} contra {}",
                            kits.home.to_hex(),
                            kits.away.to_hex(),
                            shirt.to_hex(),
                            kit.to_hex()
                        );
                    }
                    assert!(
                        contrast >= rb_sim::kits::MIN_REFEREE_CONTRAST,
                        "árbitro a ΔE00 {contrast} de un kit: {worst_case}"
                    );
                }
                checked += 1;
            }
        }
        assert!(
            checked >= 50,
            "se esperaban decenas de pares, hubo {checked}"
        );
        assert!(
            worst >= rb_sim::kits::MIN_REFEREE_CONTRAST,
            "peor contraste: {worst} ({worst_case})"
        );
    }

    #[test]
    fn coach_attaches_only_to_ai_teams_and_respects_the_toggle() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let mut engine = engine_pair(&world);
        engine.set_human_slot(0, 0, None);
        let human = vec![ids[0]];

        // Desactivado no toca el motor.
        let off = rb_ui::CoachSettings::default();
        assert!(!off.enabled(CoachMode::Friendly));
        assert!(attach_match_coaches(
            &mut engine,
            &world,
            &human,
            off.enabled(CoachMode::Friendly)
        )
        .is_empty());
        assert!(!engine.has_ai_coach(0) && !engine.has_ai_coach(1));

        // Activado se engancha sólo al equipo de la IA.
        let on = rb_ui::CoachSettings::default();
        assert!(on.enabled(CoachMode::Competition));
        let watchers = attach_match_coaches(
            &mut engine,
            &world,
            &human,
            on.enabled(CoachMode::Competition),
        );
        assert_eq!(watchers.len(), 1);
        assert_eq!(watchers[0].0, 1);
        assert!(engine.has_ai_coach(1));
        assert!(!engine.has_ai_coach(0));
    }

    #[test]
    fn coach_watcher_announces_late_changes_once() {
        let world = World::sample();
        let mut engine = engine_pair(&world);
        let mut watchers = attach_match_coaches(&mut engine, &world, &[], true);
        assert_eq!(watchers.len(), 2, "sin humano maneja a los dos");

        // La decisión del enganche ya está aplicada: no se anuncia.
        let (slot, watcher) = &mut watchers[1];
        assert_eq!(watcher.poll(engine.ai_coach(*slot).unwrap()), None);

        // Perdiendo al 81' el entrenador manda todo al ataque.
        engine.teams[1].score = 0;
        engine.teams[0].score = 1;
        engine.clock.elapsed = 81.0 * 60.0;
        let decision = engine
            .force_coach_update(1)
            .expect("cambia de actitud al ir perdiendo");
        let change = watcher
            .poll(engine.ai_coach(1).unwrap())
            .expect("el cambio se anuncia");
        assert!(change.text.starts_with("RIVAL:"));
        assert!(change.text.contains(decision.reason.label()));
        assert_eq!(change.attitude, decision.attitude);
        assert_eq!(watcher.poll(engine.ai_coach(1).unwrap()), None);
    }

    #[test]
    fn pre_match_with_coach_draws_the_status() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let info = PreMatchInfo {
            title: "Previa del partido".into(),
            breadcrumb: "Competición · fecha 1".into(),
            context: "LOCAL".into(),
            home: ids[0],
            away: ids[1],
            human_side: 0,
            rules: CompetitionRules::standard(),
            seed: 5,
            allow_simulate: true,
        };
        let mut engine = pre_match_engine(&world, &rb_ui::LineupBook::new(), &info);
        let sources = rb_ui::apply_match_plans(
            &mut engine,
            &world,
            &GamePlanBook::new(),
            &[info.human_team()],
        );
        rb_ui::attach_coach_to_opponents(&mut engine, &world, &[info.human_team()]);
        assert!(engine.has_ai_coach(info.rival_side()));
        assert!(rb_ui::coach_status_line(&engine, info.rival_side()).is_some());

        let theme = menu_theme();
        let mut fb = Framebuffer::new(1280, 720);
        let hits = draw_pre_match(
            &mut fb,
            &world,
            &engine,
            &theme,
            &info,
            0,
            sources,
            &pre_match_rows(true),
        );
        assert_eq!(hits.len(), 4);
        let first = fb.pixels()[0];
        assert!(
            fb.pixels().iter().any(|pixel| *pixel != first),
            "dibuja algo"
        );
    }

    #[test]
    fn pre_match_draws_without_a_window() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let info = PreMatchInfo {
            title: "Previa del partido".into(),
            breadcrumb: "Competición · fecha 1".into(),
            context: "LOCAL".into(),
            home: ids[0],
            away: ids[1],
            human_side: 0,
            rules: CompetitionRules::standard(),
            seed: 5,
            allow_simulate: true,
        };
        let mut engine = pre_match_engine(&world, &rb_ui::LineupBook::new(), &info);
        let mut menu = PauseMenu::new();
        let sources = rb_ui::apply_match_plans(&mut engine, &world, &menu.plan_book, &[ids[0]]);
        let theme = menu_theme();
        let mut fb = Framebuffer::new(1280, 720);
        let hits = draw_pre_match(
            &mut fb,
            &world,
            &engine,
            &theme,
            &info,
            0,
            sources,
            &pre_match_rows(true),
        );
        assert_eq!(hits.len(), 4);
        let first = fb.pixels()[0];
        assert!(
            fb.pixels().iter().any(|pixel| *pixel != first),
            "dibuja algo"
        );

        // La estrategia abierta desde la previa usa su propio origen.
        menu.open_plan(&engine);
        draw_game_plan_with_origin(&mut fb, &engine, &menu, &theme, "PREVIA");
        assert!(fb.pixels().iter().any(|pixel| *pixel != first));
    }

    #[test]
    fn career_preview_finds_the_next_fixture() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let career = rb_ui::Career::new(&world, team, 2017).unwrap();
        let next = career.next_match().expect("hay próximo partido");
        assert!(next.involves(team));
        // Las reglas salen de la competición que programa el partido.
        let rules = career_match_rules(&world, &career, &next);
        assert!(rules.substitutions >= 3);
    }

    #[test]
    fn action_input_maps_combo_fields() {
        let mut queued = MoveAxes::default();
        let mut actions = ActionSet::NONE;
        actions.set(ControlAction::PassLofted);
        actions.set(ControlAction::Skill);
        actions.dir = MoveAxes { x: 1, y: 0 };
        let input = action_input(actions, Vec2::new(0.0, 1.0), &mut queued);
        assert!(input.pass);
        assert_eq!(input.pass_kind, rb_sim::PassKind::Lofted);
        assert!(input.skill);
        assert_eq!(input.skill_dir, Vec2::new(1.0, 0.0));
        assert_eq!(input.move_dir, Vec2::new(0.0, 1.0));
        assert!(!input.shoot, "el remate se dispara al soltar");
        // Un cambio dirigido se encola y no se manda en el acto.
        let mut actions = ActionSet::NONE;
        actions.switch = true;
        actions.dir = MoveAxes { x: 0, y: -1 };
        let input = action_input(actions, Vec2::ZERO, &mut queued);
        assert!(!input.switch);
        assert_eq!(queued, MoveAxes { x: 0, y: -1 });
    }

    #[test]
    fn camera_modes_cycle_through_all_views() {
        let mut mode = CameraMode::Broadcast;
        let mut seen = Vec::new();
        for _ in 0..CameraMode::ALL.len() {
            seen.push(mode);
            mode = mode.next();
        }
        assert_eq!(seen, CameraMode::ALL);
        assert_eq!(mode, CameraMode::Broadcast);
        // Etiquetas y slugs distintos para cada cámara.
        let mut labels: Vec<&str> = CameraMode::ALL.iter().map(|m| m.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), CameraMode::ALL.len());
        let mut slugs: Vec<&str> = CameraMode::ALL.iter().map(|m| m.slug()).collect();
        slugs.sort_unstable();
        slugs.dedup();
        assert_eq!(slugs.len(), CameraMode::ALL.len());
    }

    /// Alto aparente de un jugador de 1.8 m en el punto `at`, como fracción de
    /// la pantalla: mide qué tan grande se ve la acción.
    fn player_fraction(camera: &Camera, at: Vec2) -> f32 {
        let projected = camera
            .project(at, VIEWPORT)
            .unwrap_or_else(|| panic!("el jugador en {at:?} debe estar en pantalla"));
        1.8 * projected.scale / VIEWPORT.1 as f32
    }

    #[test]
    fn cameras_show_players_at_pes_scale() {
        let center = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        for mode in CameraMode::ALL {
            let camera = match_camera(mode, center, 20.0);
            let fraction = player_fraction(&camera, center);
            // Un jugador en el centro ocupa entre 5% y 12% del alto de la
            // pantalla: se lee la equipación sin que tape la cancha. Las
            // cámaras elevadas (dirigible, tribuna, picada) ven más cancha y
            // el jugador se achica, así que tienen su propio rango.
            let (min, max) = if mode.is_elevated() {
                (0.035, 0.08)
            } else {
                (0.05, 0.12)
            };
            assert!(
                (min..=max).contains(&fraction),
                "{mode:?}: fracción de pantalla {fraction:.3}"
            );
            // El foco queda proyectado en el centro del cuadro.
            let projected = camera.project(center, VIEWPORT).unwrap();
            assert!((projected.x - VIEWPORT.0 as f32 * 0.5).abs() < 1.0);
            assert!((projected.y - VIEWPORT.1 as f32 * 0.5).abs() < 1.0);
        }
        // La cámara cercana agranda al jugador respecto de la de transmisión,
        // y la de transmisión respecto de la dinámica (más ancha).
        let close = player_fraction(&match_camera(CameraMode::Close, center, 20.0), center);
        let broadcast = player_fraction(&match_camera(CameraMode::Broadcast, center, 20.0), center);
        let dynamic = player_fraction(&match_camera(CameraMode::Dynamic, center, 20.0), center);
        assert!(
            close > broadcast,
            "cercana {close} vs transmisión {broadcast}"
        );
        assert!(
            broadcast > dynamic,
            "transmisión {broadcast} vs dinámica {dynamic}"
        );
    }

    #[test]
    fn every_camera_keeps_the_ball_on_screen() {
        for mode in CameraMode::ALL {
            for x in [0.0, 20.0, 52.5, 85.0, 105.0] {
                for y in [0.0, 17.0, 34.0, 51.0, 68.0] {
                    let focus = Vec2::new(x, y);
                    let camera = match_camera(mode, focus, 20.0);
                    let projected = camera
                        .project(focus, VIEWPORT)
                        .unwrap_or_else(|| panic!("{mode:?} pierde el balón en {focus:?}"));
                    assert!(
                        projected.x >= 0.0
                            && projected.x <= VIEWPORT.0 as f32
                            && projected.y >= 0.0
                            && projected.y <= VIEWPORT.1 as f32,
                        "{mode:?} deja el balón fuera en {focus:?}: {projected:?}"
                    );
                }
            }
        }
    }

    /// Punto dentro de polígono por ray casting, para medir la silueta de la
    /// cancha contra lo que pinta el banco.
    fn screen_point_in_polygon(point: (f32, f32), poly: &[(f32, f32)]) -> bool {
        let (x, y) = point;
        let mut inside = false;
        let mut j = poly.len().wrapping_sub(1);
        for i in 0..poly.len() {
            let (xi, yi) = poly[i];
            let (xj, yj) = poly[j];
            if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
                inside = !inside;
            }
            j = i;
        }
        inside
    }

    #[test]
    fn bench_never_covers_the_pitch_in_any_camera() {
        // Fondo centinela: todo píxel que no sea el centinela lo pintó el banco.
        const SENTINEL: Color = Color::rgb(255, 0, 255);
        // Techo del banco: con cámaras bajas quedaría entre el ojo y la cancha.
        let roof = [
            rb_render::Vec3::new(35.0, -2.6, 2.4),
            rb_render::Vec3::new(44.0, -2.6, 2.4),
            rb_render::Vec3::new(44.0, -5.4, 2.4),
            rb_render::Vec3::new(35.0, -5.4, 2.4),
        ];
        // Cuántas combinaciones tendrían el techo encima de la cancha si no
        // se recortara: da sentido al test (no pasa por vacío).
        let mut would_cover = 0usize;
        // Foco sobre cada banco y en los extremos, con todas las cámaras y con
        // la altura de cámara al mínimo y en el valor por defecto.
        for mode in CameraMode::ALL {
            for x in [36.0, 39.5, 43.0, 62.0, 65.5, 69.0] {
                for camera_height in [6.0f32, 20.0] {
                    let focus = Vec2::new(x, PITCH_WIDTH * 0.5);
                    let camera = match_camera(mode, focus, camera_height);
                    let pitch =
                        rb_render::pitch_screen_polygon(&camera, VIEWPORT).unwrap_or_default();
                    if rb_render::polygon_covers_pitch(&camera, VIEWPORT, &pitch, &roof) {
                        would_cover += 1;
                    }
                    let mut fb = Framebuffer::new(VIEWPORT.0 as usize, VIEWPORT.1 as usize);
                    fb.clear(SENTINEL);
                    rb_render::pitch::draw_technical_area(&mut fb, &camera);
                    for y in 0..VIEWPORT.1 as i32 {
                        for px in 0..VIEWPORT.0 as i32 {
                            if fb.get_pixel(px, y) == Some(SENTINEL) {
                                continue;
                            }
                            assert!(
                                !screen_point_in_polygon((px as f32, y as f32), &pitch),
                                "{mode:?} (altura {camera_height}) dibuja el banco encima de la cancha en ({px},{y})"
                            );
                        }
                    }
                }
            }
        }
        assert!(
            would_cover > 0,
            "ninguna cámara baja pondría el banco sobre la cancha: el test no ejercita el recorte"
        );
    }

    #[test]
    fn every_camera_frames_the_goal_in_the_attacking_third() {
        for mode in CameraMode::ALL {
            for (focus_x, goal_x) in [
                (5.0, 0.0),
                (12.0, 0.0),
                (93.0, PITCH_LENGTH),
                (100.0, PITCH_LENGTH),
            ] {
                let camera = match_camera(mode, Vec2::new(focus_x, 34.0), 20.0);
                // Boca del arco: postes en el césped y esquinas del travesaño.
                let mouth = [
                    rb_render::Vec3::new(goal_x, 34.0 - 3.66, 0.0),
                    rb_render::Vec3::new(goal_x, 34.0 + 3.66, 0.0),
                    rb_render::Vec3::new(goal_x, 34.0 - 3.66, 2.44),
                    rb_render::Vec3::new(goal_x, 34.0 + 3.66, 2.44),
                    rb_render::Vec3::new(goal_x, 34.0, 0.0),
                ];
                for point in mouth {
                    let projected = camera.project_point(point, VIEWPORT).unwrap_or_else(|| {
                        panic!("{mode:?} no ve el arco en x={goal_x}: {point:?}")
                    });
                    assert!(
                        projected.x >= 0.0
                            && projected.x <= VIEWPORT.0 as f32
                            && projected.y >= 0.0
                            && projected.y <= VIEWPORT.1 as f32,
                        "{mode:?} deja el arco fuera en x={goal_x}: {projected:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn camera_height_setting_is_monotonic_and_bounded() {
        let low = camera_height_meters(6.0);
        let default = camera_height_meters(20.0);
        let high = camera_height_meters(30.0);
        assert_eq!(low, 3.8);
        assert!(default > low && high > default);
        assert_eq!(high, 8.0);
        // Valores fuera de rango no rompen la cámara.
        assert_eq!(camera_height_meters(-100.0), low);
        assert_eq!(camera_height_meters(1_000.0), high);
    }

    #[test]
    fn cameras_stay_low_with_a_long_lens() {
        // Estilo PES: el ojo queda a ras del césped y el lente es largo (ángulo
        // chico). Además la cámara no se aleja más de media cancha del balón.
        let center = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        for mode in CameraMode::ALL {
            if mode.is_elevated() {
                continue;
            }
            let camera = match_camera(mode, center, 20.0);
            assert!(camera.eye.z <= 8.0, "{mode:?} altura {}", camera.eye.z);
            assert!(
                camera.fov_y <= 33f32.to_radians(),
                "{mode:?} fov {}",
                camera.fov_y.to_degrees()
            );
            let distance = (camera.target - camera.eye).length();
            assert!(distance < 50.0, "{mode:?} distancia {distance}");
        }
    }

    #[test]
    fn elevated_cameras_look_down_from_above() {
        // Las cámaras aéreas no son cámaras de banda: ven el partido desde
        // arriba, con el balón igual de centrado y sin salirse de rango.
        let center = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
        let mut elevated = 0;
        for mode in CameraMode::ALL {
            if !mode.is_elevated() {
                continue;
            }
            elevated += 1;
            let camera = match_camera(mode, center, 20.0);
            assert!(camera.eye.z > 8.0, "{mode:?} altura {}", camera.eye.z);
            assert!(
                (14f32..=52f32).contains(&camera.fov_y.to_degrees()),
                "{mode:?} fov {}",
                camera.fov_y.to_degrees()
            );
            let distance = (camera.target - camera.eye).length();
            assert!(distance < 80.0, "{mode:?} distancia {distance}");
            let projected = camera.project(center, VIEWPORT).unwrap();
            assert!((projected.x - VIEWPORT.0 as f32 * 0.5).abs() < 1.0);
            assert!((projected.y - VIEWPORT.1 as f32 * 0.5).abs() < 1.0);
        }
        assert!(elevated >= 3, "faltan cámaras elevadas: {elevated}");
    }

    #[test]
    fn camera_transition_blends_between_modes() {
        let focus = Vec2::new(52.5, 34.0);
        let from = CameraMode::Broadcast;
        let to = CameraMode::Blimp;
        let a = match_camera(from, focus, 20.0);
        let b = match_camera(to, focus, 20.0);
        let mut shot = CameraShot::switching(from, to);
        // Al arrancar se ve exactamente la cámara anterior.
        assert_eq!(shot.camera(focus, 20.0), a);
        shot.update(CameraShot::DURATION * 0.5);
        assert!((shot.eased() - 0.5).abs() < 1e-3, "{}", shot.eased());
        let mid = shot.camera(focus, 20.0);
        assert!(
            mid.eye.z > a.eye.z && mid.eye.z < b.eye.z,
            "{:?}",
            mid.eye.z
        );
        // Terminada la transición es exactamente la cámara destino.
        shot.update(CameraShot::DURATION);
        assert_eq!(shot.camera(focus, 20.0), b);
        // Un modo suelto no transiciona.
        let direct = CameraShot::new(from);
        assert_eq!(direct.camera(focus, 20.0), a);
    }

    #[test]
    fn tailing_player_camera_follows_the_controlled_player() {
        let ball = Vec2::new(30.0, 20.0);
        let controlled = Vec2::new(70.0, 40.0);
        assert_eq!(
            camera_focus(CameraMode::FollowPlayer, ball, Some(controlled)),
            controlled
        );
        // Sin jugador controlado cae al balón.
        assert_eq!(camera_focus(CameraMode::FollowPlayer, ball, None), ball);
        // El resto de las cámaras sigue el balón aunque haya jugador.
        for mode in CameraMode::ALL {
            if mode.focus_target() == FocusTarget::Ball {
                assert_eq!(camera_focus(mode, ball, Some(controlled)), ball);
            }
        }
    }

    #[test]
    fn camera_follows_the_ball_laterally() {
        // La cámara acompaña al balón hacia su banda en vez de quedarse fija.
        for mode in CameraMode::ALL {
            let near = match_camera(mode, Vec2::new(52.5, 0.0), 20.0);
            let far = match_camera(mode, Vec2::new(52.5, PITCH_WIDTH), 20.0);
            assert!(
                far.eye.y > near.eye.y + 3.0,
                "{mode:?}: {:?} vs {:?}",
                near.eye.y,
                far.eye.y
            );
        }
    }

    #[test]
    fn camera_zoom_compensates_distance() {
        // Del costado cercano al lejano la distancia real crece mucho, pero el
        // lente se cierra: el jugador cambia de tamaño mucho menos que eso.
        let near = match_camera(CameraMode::Broadcast, Vec2::new(52.5, 0.0), 20.0);
        let far = match_camera(CameraMode::Broadcast, Vec2::new(52.5, PITCH_WIDTH), 20.0);
        assert!(
            far.fov_y < near.fov_y,
            "el lente lejano debe cerrarse: {} vs {}",
            far.fov_y.to_degrees(),
            near.fov_y.to_degrees()
        );
        // Ángulo acotado: nunca un teleobjetivo imposible ni un gran angular.
        for camera in [near, far] {
            assert!((14f32..=40f32).contains(&camera.fov_y.to_degrees()));
        }
        let size = |camera: &Camera| {
            camera
                .project(Vec2::new(52.5, 34.0), VIEWPORT)
                .map(|p| p.scale)
                .unwrap_or(0.0)
        };
        let near_scale = size(&near);
        let far_scale = size(&far);
        let raw_ratio = 69.0 / 9.0;
        let compensated = far_scale / near_scale;
        assert!(
            compensated > 0.25 && compensated < raw_ratio * 0.5,
            "sin compensar: {compensated} (crudo {raw_ratio})"
        );
    }

    #[test]
    fn camera_zoom_is_continuous_across_the_pitch() {
        // Barriendo el foco de un costado al otro, el ángulo del lente cambia de
        // a poco: no hay saltos que mareen.
        for mode in CameraMode::ALL {
            // Las cámaras elevadas usan lentes más abiertos: el ángulo cambia
            // algo más rápido con la distancia, pero siempre sin saltos.
            let limit: f32 = if mode.is_elevated() { 0.75 } else { 0.5 };
            let mut previous = match_camera(mode, Vec2::new(52.5, 0.0), 20.0).fov_y;
            for step in 1..=68 {
                let current = match_camera(mode, Vec2::new(52.5, step as f32), 20.0).fov_y;
                assert!(
                    (current - previous).abs() < limit.to_radians(),
                    "{mode:?} salto de {previous} a {current} en y={step}"
                );
                previous = current;
            }
        }
    }

    #[test]
    fn final_third_closes_the_broadcast_plan_slightly() {
        let focus = Vec2::new(52.5, 34.0);
        let middle = match_camera_with_attack(CameraMode::Broadcast, focus, 20.0, 1);
        let base = match_camera(CameraMode::Broadcast, focus, 20.0);
        // Fuera del último tercio el zoom es exactamente 1: mismo plano.
        assert!((middle.fov_y - base.fov_y).abs() < 1e-6);

        let deep = match_camera_with_attack(CameraMode::Broadcast, Vec2::new(96.0, 34.0), 20.0, 1);
        assert!(
            deep.fov_y < middle.fov_y,
            "en el último tercio el plano debería cerrarse: {} vs {}",
            deep.fov_y.to_degrees(),
            middle.fov_y.to_degrees()
        );
        // Leve: menos del 10% de cierre.
        assert!(deep.fov_y > middle.fov_y * 0.90, "zoom demasiado agresivo");

        // Espejado según el sentido de ataque.
        let mirrored = match_camera_with_attack(
            CameraMode::Broadcast,
            Vec2::new(PITCH_LENGTH - 96.0, 34.0),
            20.0,
            -1,
        );
        assert!((mirrored.fov_y - deep.fov_y).abs() < 1e-5);

        // Las cámaras elevadas ya ven toda la cancha: no se tocan.
        for mode in CameraMode::ALL
            .iter()
            .copied()
            .filter(|mode| mode.is_elevated())
        {
            let with = match_camera_with_attack(mode, Vec2::new(100.0, 34.0), 20.0, 1);
            let without = match_camera(mode, Vec2::new(100.0, 34.0), 20.0);
            assert_eq!(with.fov_y, without.fov_y, "{mode:?}");
        }
    }

    #[test]
    fn camera_rig_smooths_towards_target() {
        let start = Vec2::new(52.5, 34.0);
        let goal = Vec2::new(92.5, 34.0);
        let mut rig = CameraRig::new(start);
        rig.update(goal, 1.0 / 60.0);
        // Avanza hacia el objetivo pero sin saltar de golpe.
        assert!(rig.focus.x > start.x && rig.focus.x < goal.x);
        for _ in 0..600 {
            rig.update(goal, 1.0 / 60.0);
        }
        assert!((rig.focus.x - goal.x).abs() < 0.1, "{:?}", rig.focus);
        // Un dt enorme no se pasa del objetivo ni sale de la cancha.
        rig.update(Vec2::new(-500.0, 500.0), 10.0);
        assert!(rig.focus.x >= 0.0 && rig.focus.x <= PITCH_LENGTH);
        assert!(rig.focus.y >= 0.0 && rig.focus.y <= PITCH_WIDTH);
        // Un foco inicial fuera de la cancha se acota.
        let clamped = CameraRig::new(Vec2::new(-20.0, 200.0));
        assert_eq!(clamped.focus, Vec2::new(0.0, PITCH_WIDTH));
    }

    #[test]
    fn camera_rig_damping_is_exponential_and_frame_rate_independent() {
        // Dos pasos de 1/60 s equivalen a uno de 1/30 s: el amortiguado es
        // exponencial y no depende de los FPS.
        let start = Vec2::new(20.0, 20.0);
        let goal = Vec2::new(80.0, 50.0);
        let mut once = CameraRig::new(start);
        once.update(goal, 1.0 / 30.0);
        let mut twice = CameraRig::new(start);
        twice.update(goal, 1.0 / 60.0);
        twice.update(goal, 1.0 / 60.0);
        assert!((once.focus.x - twice.focus.x).abs() < 1e-4);
        assert!((once.focus.y - twice.focus.y).abs() < 1e-4);

        // El avance decae con el hueco restante: el primer paso recorre más
        // que el segundo (curva exponencial, no lineal).
        let mut rig = CameraRig::new(start);
        rig.update(goal, 1.0 / 60.0);
        let first = (rig.focus - start).length();
        let before = rig.focus;
        rig.update(goal, 1.0 / 60.0);
        let second = (rig.focus - before).length();
        assert!(first > second, "{first} vs {second}");
    }

    #[test]
    fn display_from_settings_uses_resolution_with_limits() {
        // El tamaño de ventana lógico sale de los ajustes del mundo, acotado
        // para que el layout del HUD nunca quede por debajo del mínimo.
        let mut settings = rb_data::GameSettings::default();
        let config = DisplayConfig::from_settings(&settings);
        assert_eq!((config.width, config.height), (1280, 720));
        settings.resolution_width = 1920;
        settings.resolution_height = 1080;
        let config = DisplayConfig::from_settings(&settings);
        assert_eq!((config.width, config.height), (1920, 1080));
        settings.resolution_width = 10;
        settings.resolution_height = 10;
        let config = DisplayConfig::from_settings(&settings);
        assert_eq!((config.width, config.height), (640, 360));
    }

    #[test]
    fn display_overlay_draws_every_option_with_hits() {
        let theme = menu_theme();
        let display = DisplayConfig {
            fullscreen: true,
            width: 1280,
            height: 720,
            ..DisplayConfig::default()
        };
        let mut menu = DisplayMenu::new(
            &display,
            &[(1920, 1080), (1600, 900), (1280, 720)],
            (1920, 1080),
        );
        let mut fb = Framebuffer::new(1280, 720);
        fb.clear(Color::rgb(10, 20, 30));
        let audio = rb_audio::AudioConfig::default();
        let hits = draw_display_overlay(&mut fb, &theme, &menu, &display, &audio, None);
        // El menú ya no entra de una vez: se dibuja una ventana con scroll.
        assert!(!hits.is_empty());
        assert!(hits.len() < menu.options.len(), "hay scroll");
        let first = hits[0].index;
        assert_eq!(
            hits.iter().map(|hit| hit.index).collect::<Vec<_>>(),
            (first..first + hits.len()).collect::<Vec<_>>(),
            "las filas dibujadas son consecutivas"
        );
        assert!(hits.iter().any(|hit| hit.index == menu.cursor));
        for hit in &hits {
            let (x, y, w, h) = hit.rect;
            assert_eq!(
                overlay_hit_test(&hits, x + w / 2, y + h / 2),
                Some(hit.index),
                "cada fila debe ser clickeable"
            );
        }
        assert_eq!(overlay_hit_test(&hits, -5, -5), None);

        // Con el cursor en la última opción, esa opción entra en la ventana.
        menu.cursor = menu.options.len() - 1;
        let hits = draw_display_overlay(&mut fb, &theme, &menu, &display, &audio, None);
        assert_eq!(
            hits.last().map(|hit| hit.index),
            Some(menu.options.len() - 1)
        );
    }

    #[test]
    fn settings_display_key_tracks_only_display_fields() {
        let mut settings = rb_data::GameSettings::default();
        let base = settings_display_key(&settings);
        settings.camera_height = 33.0;
        settings.half_minutes = 10;
        assert_eq!(
            settings_display_key(&settings),
            base,
            "otros ajustes no reconfiguran la pantalla"
        );
        settings.fullscreen = !settings.fullscreen;
        assert_ne!(settings_display_key(&settings), base);
        settings.resolution_width += 1;
        assert_ne!(settings_display_key(&settings), base);
    }

    #[test]
    fn menu_hit_test_maps_points_to_items() {
        let hits = [
            MenuHit {
                index: 3,
                rect: (10, 10, 100, 20),
            },
            MenuHit {
                index: 7,
                rect: (10, 40, 100, 20),
            },
        ];
        assert_eq!(menu_hit_test(&hits, 50, 15), Some(3));
        assert_eq!(menu_hit_test(&hits, 50, 45), Some(7));
        assert_eq!(menu_hit_test(&hits, 5, 15), None);
        assert_eq!(menu_hit_test(&hits, 50, 100), None);
    }

    #[test]
    fn main_menu_renders_cards_status_and_clickable_hits() {
        let state = AppState::sample();
        let theme = menu_theme();
        let view = state.view();
        let launch = LaunchOptions {
            screen: ScreenInfo::new(true, 1920, 1080),
            ..LaunchOptions::default()
        };
        let mut fb = Framebuffer::new(1280, 720);
        let hits = render_main_menu(
            &mut fb,
            &state,
            &view,
            &theme,
            launch,
            rb_render::Motion::settled(),
        );
        // Cada ítem del menú principal tiene su tarjeta clickeable, en orden.
        let items = state.menu_items();
        let item_hits: Vec<&MenuHit> = hits.iter().filter(|hit| hit.index < items.len()).collect();
        assert_eq!(item_hits.len(), items.len());
        assert_eq!(
            item_hits.iter().map(|hit| hit.index).collect::<Vec<_>>(),
            (0..items.len()).collect::<Vec<_>>()
        );
        // El chip de pantalla del encabezado abre el overlay con el clic.
        assert!(hits.iter().any(|hit| hit.index == MENU_OPEN_DISPLAY));
        for hit in &hits {
            let (x, y, w, h) = hit.rect;
            assert!(w > 0 && h > 0, "hit vacío: {hit:?}");
            assert_eq!(
                menu_hit_test(&hits, x + w / 2, y + h / 2),
                Some(hit.index),
                "la tarjeta {} no responde al clic",
                hit.index
            );
        }
        // El cuadro dibuja de verdad (fondo de estadio + paneles + texto).
        let first = fb.pixels()[0];
        assert!(fb.pixels().iter().any(|pixel| *pixel != first));
    }

    #[test]
    fn main_menu_focus_and_time_change_the_frame() {
        let mut state = AppState::sample();
        let theme = menu_theme();
        let view = state.view();
        let launch = LaunchOptions::default();
        let mut first = Framebuffer::new(1280, 720);
        render_main_menu(
            &mut first,
            &state,
            &view,
            &theme,
            launch,
            rb_render::Motion::settled(),
        );
        // Mover el foco cambia la tarjeta resaltada y el emblema del panel.
        state.set_cursor(3);
        let mut focused = Framebuffer::new(1280, 720);
        render_main_menu(
            &mut focused,
            &state,
            &view,
            &theme,
            launch,
            rb_render::Motion::settled(),
        );
        assert_ne!(first.pixels(), focused.pixels(), "el foco no se nota");
        // El reloj anima el fondo con la misma selección.
        let mut later = Framebuffer::new(1280, 720);
        render_main_menu(
            &mut later,
            &state,
            &view,
            &theme,
            launch,
            rb_render::Motion::at(2.6),
        );
        assert_ne!(focused.pixels(), later.pixels(), "el fondo no se anima");
    }

    #[test]
    fn menu_animation_setting_switches_the_live_backdrop() {
        let theme = menu_theme();
        let mut live = Framebuffer::new(1280, 720);
        draw_menu_background_motion(&mut live, &theme, rb_render::Motion::at(6.0), true);
        let mut off = Framebuffer::new(1280, 720);
        draw_menu_background_motion(&mut off, &theme, rb_render::Motion::at(6.0), false);
        assert_ne!(
            live.pixels(),
            off.pixels(),
            "la opción de Ajustes cambia el fondo"
        );
        // Con la animación prendida el fondo evoluciona con el tiempo (escenas).
        let mut later = Framebuffer::new(1280, 720);
        draw_menu_background_motion(&mut later, &theme, rb_render::Motion::at(18.0), true);
        assert_ne!(live.pixels(), later.pixels(), "el fondo en vivo no cambia");
    }

    #[test]
    fn main_menu_renders_compact_without_losing_hits() {
        let state = AppState::sample();
        let theme = menu_theme();
        let view = state.view();
        let mut fb = Framebuffer::new(800, 600);
        let hits = render_main_menu(
            &mut fb,
            &state,
            &view,
            &theme,
            LaunchOptions::default(),
            rb_render::Motion::settled(),
        );
        let item_hits = hits
            .iter()
            .filter(|hit| hit.index < state.menu_items().len())
            .count();
        assert_eq!(item_hits, state.menu_items().len());
        for hit in &hits {
            let (x, y, w, h) = hit.rect;
            assert!(x >= 0 && y >= 0 && x + w <= 800 && y + h <= 600, "{hit:?}");
        }
        // La ventana mínima del juego (640x360) también dibuja sin romper.
        let mut tiny = Framebuffer::new(640, 360);
        let tiny_hits = render_main_menu(
            &mut tiny,
            &state,
            &view,
            &theme,
            LaunchOptions::default(),
            rb_render::Motion::settled(),
        );
        let tiny_items = tiny_hits
            .iter()
            .filter(|hit| hit.index < state.menu_items().len())
            .count();
        assert_eq!(tiny_items, state.menu_items().len());
    }

    #[test]
    fn footer_groups_fit_the_hint_bar() {
        for profile in [
            MenuControlProfile::KeyboardMouse,
            MenuControlProfile::Gamepad,
            MenuControlProfile::Mixed,
        ] {
            for group in rb_ui::footer_groups(profile) {
                assert!(
                    hint_group_width(&group) <= 1280 - 80,
                    "{:?} no entra en el pie",
                    group.device
                );
            }
        }
    }

    #[test]
    fn main_menu_arrows_move_in_two_axes() {
        let mut state = AppState::sample();
        let fb = Framebuffer::new(1280, 720);
        assert!(navigate_main_menu(&mut state, &fb, Key::Right));
        assert_eq!(state.cursor, 1);
        assert!(navigate_main_menu(&mut state, &fb, Key::Down));
        assert_eq!(state.cursor, 3, "abajo baja de fila, no avanza lineal");
        assert!(navigate_main_menu(&mut state, &fb, Key::Left));
        assert_eq!(state.cursor, 2);
        assert!(navigate_main_menu(&mut state, &fb, Key::Up));
        assert_eq!(state.cursor, 0);
        // Otra pantalla: el helper no consume la tecla.
        state.navigate(Screen::Settings);
        assert!(!navigate_main_menu(&mut state, &fb, Key::Down));
        assert_eq!(main_menu_axis(Key::W), Some((0, -1)));
        assert_eq!(main_menu_axis(Key::A), Some((-1, 0)));
        assert_eq!(main_menu_axis(Key::Enter), None);
    }

    #[test]
    fn pause_menu_gamepad_navigates() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        let pad = |buttons: GamepadButtons| rb_render::GamepadState {
            buttons,
            ..Default::default()
        };

        let down = pad(GamepadButtons {
            dpad_down: true,
            ..GamepadButtons::NONE
        });
        assert_eq!(
            pause_pad_action(&mut menu, &mut engine, &down, GamepadButtons::NONE),
            PauseAction::Redraw
        );
        assert_eq!(menu.cursor, 1);

        let up = pad(GamepadButtons {
            dpad_up: true,
            ..GamepadButtons::NONE
        });
        pause_pad_action(&mut menu, &mut engine, &up, GamepadButtons::NONE);
        assert_eq!(menu.cursor, 0);

        let confirm = pad(GamepadButtons {
            a: true,
            ..GamepadButtons::NONE
        });
        assert_eq!(
            pause_pad_action(&mut menu, &mut engine, &confirm, GamepadButtons::NONE),
            PauseAction::Resume
        );

        let back = pad(GamepadButtons {
            b: true,
            ..GamepadButtons::NONE
        });
        assert_eq!(
            pause_pad_action(&mut menu, &mut engine, &back, GamepadButtons::NONE),
            PauseAction::Resume
        );
    }

    #[test]
    fn weather_for_seed_is_deterministic_and_varies() {
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..40u64 {
            let weather = weather_for_seed(seed);
            assert_eq!(weather, weather_for_seed(seed));
            seen.insert(weather.index());
        }
        assert_eq!(seen.len(), 3, "deben aparecer los tres climas: {seen:?}");
    }

    #[test]
    fn every_restart_maps_to_a_set_piece_kind() {
        use rb_sim::RestartKind;
        let kinds = [
            RestartKind::Kickoff,
            RestartKind::ThrowIn,
            RestartKind::Corner,
            RestartKind::GoalKick,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ];
        for kind in kinds {
            let mapped = set_piece_kind(kind);
            // El encuadre dedicado debe ser distinto del de transmisión.
            let focus = Vec2::new(52.5, 34.0);
            let dedicated = Camera::set_piece(focus, mapped);
            let broadcast = Camera::broadcast(focus);
            assert_ne!(dedicated, broadcast, "{kind:?} sin encuadre propio");
        }
    }

    #[test]
    fn apply_lineup_sets_chosen_eleven_and_bench() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let team_id = ids[0];
        let formation = rb_ui::formation_of(&world, team_id);
        let mut lineup = rb_ui::Lineup::auto(&world, team_id, &formation);
        let starter = lineup.starters[0];
        let sub = lineup.bench[0];
        assert!(lineup.swap(starter, sub));
        lineup.fix(&world, team_id, &formation);

        let config = MatchConfig {
            home: team_id,
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: 5,
        };
        let mut engine = MatchEngine::new(&world, config);
        apply_lineup(&mut engine, 0, &world, &lineup);
        let on_pitch: Vec<PlayerId> = engine.teams[0]
            .players
            .iter()
            .filter(|player| player.on_pitch)
            .map(|player| player.player_id)
            .collect();
        assert_eq!(on_pitch, lineup.starters);
        assert_eq!(on_pitch.len(), 11);
        assert!(engine.teams[0]
            .players
            .iter()
            .any(|player| !player.on_pitch && player.player_id == starter));
        // Cada titular queda en su puesto de la formación.
        for (index, player) in engine.teams[0]
            .players
            .iter()
            .filter(|player| player.on_pitch)
            .enumerate()
        {
            assert_eq!(player.formation_slot, index);
        }
    }

    #[test]
    fn render_team_picker_has_hierarchy_and_team_hits() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let mut fb = Framebuffer::new(1280, 720);
        let theme = menu_theme();
        let mut path = rb_ui::TeamPickerPath::new();

        // Nivel país: las filas de la jerarquía son clickeables.
        let rows = team_pick_rows(&world, &ids, &path);
        let hits = render_team_picker(&mut fb, &world, &rows, 0, "test", &theme);
        let row_hit = hits
            .iter()
            .find(|hit| matches!(hit.target, PickerTarget::Row(_)))
            .expect("hay filas de país");
        let (x, y, w, h) = row_hit.rect;
        assert_eq!(
            picker_hit_test(&hits, x + w / 2, y + h / 2),
            Some(row_hit.target)
        );

        // Nivel equipo: los equipos son clickeables.
        let first = match &rows[0] {
            TeamPickRow::Country { scope, .. } => scope.clone(),
            _ => unreachable!(),
        };
        path.enter_scope(first);
        let rows = team_pick_rows(&world, &ids, &path);
        let division = match &rows[0] {
            TeamPickRow::Division { name, .. } => name.clone(),
            _ => unreachable!(),
        };
        path.enter_division(division);
        let rows = team_pick_rows(&world, &ids, &path);
        let hits = render_team_picker(&mut fb, &world, &rows, 0, "test", &theme);
        let team_hit = hits
            .iter()
            .find(|hit| matches!(hit.target, PickerTarget::Team(_)))
            .expect("hay equipos");
        let (x, y, w, h) = team_hit.rect;
        assert_eq!(
            picker_hit_test(&hits, x + w / 2, y + h / 2),
            Some(team_hit.target)
        );
        assert_eq!(picker_hit_test(&hits, -10, -10), None);
    }

    #[test]
    fn render_lineup_editor_has_pitch_list_and_buttons() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let formation = rb_ui::formation_of(&world, team);
        let lineup = rb_ui::Lineup::auto(&world, team, &formation);
        let mut fb = Framebuffer::new(1280, 720);
        let theme = menu_theme();
        let kit = kit_color(&world, team, false);
        let layout = render_lineup_editor(
            &mut fb,
            &world,
            team,
            &formation,
            rb_data::FormationContext::Kickoff,
            &lineup,
            LineupFocus::Pitch,
            0,
            0,
            None,
            None,
            kit,
            &theme,
            None,
        );
        let hits = &layout.hits;
        assert!(hits
            .iter()
            .any(|hit| matches!(hit.target, LineupTarget::Pitch(_))));
        assert!(hits
            .iter()
            .any(|hit| matches!(hit.target, LineupTarget::List(_))));
        assert!(hits.iter().any(|hit| hit.target == LineupTarget::Auto));
        assert!(hits.iter().any(|hit| hit.target == LineupTarget::Save));
        // Las tres pestañas de contexto de la formación están en pantalla.
        assert_eq!(
            hits.iter()
                .filter(|hit| matches!(hit.target, LineupTarget::Context(_)))
                .count(),
            rb_data::FormationContext::ALL.len()
        );
        let pitch = hits
            .iter()
            .find(|hit| hit.target == LineupTarget::Pitch(0))
            .unwrap();
        let (x, y, w, h) = pitch.rect;
        assert_eq!(
            lineup_hit_test(hits, x + w / 2, y + h / 2),
            Some(LineupTarget::Pitch(0))
        );
        // La cancha informada sirve para convertir el mouse a coordenadas.
        let (px, py, pw, ph) = layout.pitch;
        assert!(px >= 0 && py >= 0 && pw > 0 && ph > 0);
    }

    #[test]
    fn formation_editor_draws_and_layout_hits_tokens_tabs_presets_and_buttons() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut fb = Framebuffer::new(1280, 720);
        let theme = menu_theme();
        let screen = FormationScreen::for_team(&world, team, 1280, 720);
        render_formation_editor(&mut fb, &screen, "Equipo", Color::rgb(200, 40, 40), &theme);

        // El dibujo usa el mismo layout que el hit-test del mouse: cada zona
        // interactiva se encuentra en su centro.
        let layout = screen.layout().clone();
        for (index, token) in layout.tokens.iter().enumerate() {
            let center = token.center();
            assert_eq!(
                layout.hit(center.x as i32, center.y as i32),
                Some(FormationHit::Token(index)),
                "token {index}"
            );
        }
        for (context, tab) in &layout.tabs {
            let center = tab.center();
            assert_eq!(
                layout.hit(center.x as i32, center.y as i32),
                Some(FormationHit::Tab(*context)),
                "{context:?}"
            );
        }
        for (index, (_, preset)) in layout.presets.iter().enumerate() {
            let center = preset.center();
            assert_eq!(
                layout.hit(center.x as i32, center.y as i32),
                Some(FormationHit::Preset(index)),
                "preset {index}"
            );
        }
        for (rect, expected) in [
            (layout.save, FormationHit::Save),
            (layout.cancel, FormationHit::Cancel),
        ] {
            let center = rect.center();
            assert_eq!(layout.hit(center.x as i32, center.y as i32), Some(expected));
        }
        // La cancha se dibujó con los tokens adentro.
        for token in &layout.tokens {
            assert!(layout.pitch.contains(token.center()));
        }
    }

    #[test]
    fn formation_editor_keys_map_to_the_editor_actions() {
        assert_eq!(formation_input(Key::W), Some(FormationInput::Up));
        assert_eq!(formation_input(Key::Down), Some(FormationInput::Down));
        assert_eq!(formation_input(Key::A), Some(FormationInput::Left));
        assert_eq!(formation_input(Key::Right), Some(FormationInput::Right));
        assert_eq!(formation_input(Key::Tab), Some(FormationInput::NextContext));
        assert_eq!(formation_input(Key::Q), Some(FormationInput::PrevContext));
        assert_eq!(formation_input(Key::Z), Some(FormationInput::PrevSlot));
        assert_eq!(formation_input(Key::X), Some(FormationInput::NextSlot));
        assert_eq!(formation_input(Key::Enter), None);
        assert_eq!(formation_input(Key::Escape), None);

        assert_eq!(
            formation_sound(&FormationOutcome::Moved {
                context: rb_data::FormationContext::WithBall,
                slot: 0,
            }),
            Some(Sound::UiMove)
        );
        assert_eq!(
            formation_sound(&FormationOutcome::PresetApplied("4-4-2".into())),
            Some(Sound::UiSelect)
        );
        assert_eq!(formation_sound(&FormationOutcome::SaveRequested), None);
        assert_eq!(formation_sound(&FormationOutcome::CancelRequested), None);
        assert_eq!(
            formation_sound(&FormationOutcome::Blocked("borde".into())),
            None
        );
    }

    #[test]
    fn lineup_pick_and_swap_uses_clipboard() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let formation = rb_ui::formation_of(&world, team);
        let mut lineup = rb_ui::Lineup::auto(&world, team, &formation);
        let starter = lineup.starters[0];
        let sub = lineup.bench[0];
        let mut picked = None;
        assert!(!lineup_pick_or_swap(
            &mut lineup,
            &world,
            team,
            &formation,
            &mut picked,
            starter,
        ));
        assert_eq!(picked, Some(starter));
        assert!(lineup_pick_or_swap(
            &mut lineup,
            &world,
            team,
            &formation,
            &mut picked,
            sub,
        ));
        assert_eq!(picked, None);
        assert!(lineup.starters.contains(&sub));
        assert!(lineup.bench.contains(&starter));
    }

    #[test]
    fn kickoff_kicker_is_placed_near_the_ball() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let config = MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: 5,
        };
        let mut engine = MatchEngine::new(&world, config);
        place_kickoff_kicker(&mut engine, 0);
        let nearest = engine.teams[0]
            .players
            .iter()
            .filter(|player| player.on_pitch)
            .map(|player| player.pos.distance_sq(rb_sim::geometry::CENTER))
            .fold(f32::INFINITY, f32::min);
        assert!(
            nearest < 4.0,
            "el pateador debe quedar cerca del centro: {nearest}"
        );
    }

    #[test]
    fn render_team_picker_screen_has_rows_and_scroll_hits() {
        let mut state = AppState::sample();
        state.navigate(Screen::FriendlySetup);
        state.set_cursor(0);
        state.activate();
        assert_eq!(state.screen, Screen::TeamPicker);
        let mut fb = Framebuffer::new(1280, 720);
        let theme = menu_theme();

        // Primer nivel: filas de país/selecciones clickeables.
        let view = state.view();
        let hits = render_team_picker_screen(
            &mut fb,
            &state,
            &view,
            &theme,
            LaunchOptions::default(),
            rb_render::Motion::settled(),
        );
        assert!(hits.iter().any(|hit| hit.index < state.menu_items().len()));

        // Con búsqueda la lista es larga: aparecen las flechas de scroll.
        state.picker_set_query("a");
        let view = state.view();
        let hits = render_team_picker_screen(
            &mut fb,
            &state,
            &view,
            &theme,
            LaunchOptions::default(),
            rb_render::Motion::settled(),
        );
        let item_count = state.menu_items().len();
        assert!(hits
            .iter()
            .any(|hit| hit.index < item_count && hit.index != state.cursor));
        assert!(hits.iter().any(|hit| hit.index == MENU_SCROLL_DOWN));
        // El centinela de scroll no colisiona con índices reales.
        assert!(MENU_SCROLL_UP >= item_count && MENU_SCROLL_DOWN >= item_count);
    }

    #[test]
    fn pitch_slot_stepping_moves_in_direction() {
        let formation = rb_data::Formation::preset("4-3-3").unwrap();
        let gk = 0;
        let up = step_pitch_slot(&formation, gk, 0, 1);
        assert!(formation.slots[up].x > formation.slots[gk].x);
        assert_eq!(step_pitch_slot(&formation, up, 0, -1), gk);
    }

    #[test]
    fn scroll_index_stays_in_bounds() {
        assert_eq!(scroll_index(0, 0, 1), 0);
        assert_eq!(scroll_index(0, 5, -3), 0);
        assert_eq!(scroll_index(4, 5, 10), 4);
        assert_eq!(scroll_index(2, 5, -1), 1);
    }

    #[test]
    fn moment_kind_for_event_maps_key_events() {
        use rb_render::MomentKind;
        let engine = engine_for_pause();
        let team = engine.teams[0].team_id;
        let player = engine.teams[0].players[0].player_id;
        let cases = [
            (
                MatchEventKind::Goal {
                    team,
                    scorer: Some(player),
                    own_goal: false,
                },
                MomentKind::Goal,
            ),
            (MatchEventKind::PenaltyGoal { team }, MomentKind::Goal),
            (
                MatchEventKind::Save {
                    team,
                    goalkeeper: player,
                },
                MomentKind::Save,
            ),
            (MatchEventKind::Foul { team, player }, MomentKind::Foul),
            (
                MatchEventKind::YellowCard { team, player },
                MomentKind::Card,
            ),
            (MatchEventKind::Woodwork { team }, MomentKind::Woodwork),
            (
                MatchEventKind::Offside { team, player },
                MomentKind::Offside,
            ),
            (MatchEventKind::PenaltyAwarded { team }, MomentKind::Penalty),
            (
                MatchEventKind::Substitution {
                    team,
                    out: player,
                    in_player: player,
                },
                MomentKind::Substitution,
            ),
            (
                MatchEventKind::Injury {
                    team,
                    player,
                    severe: false,
                },
                MomentKind::Injury,
            ),
        ];
        for (event, expected) in cases {
            assert_eq!(moment_kind_for_event(&event), Some(expected));
        }
        assert_eq!(moment_kind_for_event(&MatchEventKind::HalfTime), None);
        assert_eq!(
            moment_kind_for_event(&MatchEventKind::Kickoff { team }),
            None
        );
    }

    #[test]
    fn goal_starts_celebration_with_scorer_and_replay_history() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 3,
            },
        );
        let mut history = VecDeque::new();
        for _ in 0..12 {
            history.push_back(capture_frame(&engine));
        }
        let scorer = engine.teams[0].players[0].player_id;
        let mut celebration = None;
        let mut pending = None;
        start_celebration(
            &engine,
            engine.teams[0].team_id,
            Some(&scorer),
            63.0,
            false,
            false,
            Color::RED,
            Color::BLUE,
            &mut celebration,
            &mut pending,
            &history,
        );
        let festejo = celebration.expect("hay festejo");
        assert_eq!(festejo.scorer, engine.teams[0].players[0].name);
        assert_eq!(festejo.minute, 63.0);
        assert_eq!(festejo.team_index, 0);
        assert!((2.0..=4.0).contains(&festejo.duration));
        assert_eq!(festejo.duration, festejo.plan.duration);
        assert_eq!(festejo.elapsed(), 0.0);
        assert_eq!(festejo.scorer_pos, engine.teams[0].players[0].pos);
        // Sólo los compañeros cercanos entran en el festejo.
        assert!(festejo.plan.companions.len() <= rb_render::MAX_COMPANIONS);
        for run in &festejo.plan.companions {
            assert!(run.distance <= rb_render::NEARBY_RADIUS);
        }
        assert_eq!(pending.expect("hay repetición").len(), 12);

        // Un segundo gol no pisa el festejo en curso.
        let mut current = Some(festejo);
        let mut again = None;
        start_celebration(
            &engine,
            engine.teams[0].team_id,
            Some(&scorer),
            70.0,
            false,
            false,
            Color::RED,
            Color::BLUE,
            &mut current,
            &mut again,
            &history,
        );
        assert!(again.is_none());
        assert_eq!(current.as_ref().unwrap().minute, 63.0);

        // Sin historia no hay repetición ni festejo.
        let empty = VecDeque::new();
        let mut third = None;
        let mut fourth = None;
        start_celebration(
            &engine,
            engine.teams[0].team_id,
            Some(&scorer),
            80.0,
            false,
            false,
            Color::RED,
            Color::BLUE,
            &mut third,
            &mut fourth,
            &empty,
        );
        assert!(third.is_none());
        assert!(fourth.is_none());
    }

    #[test]
    fn celebration_context_varies_with_score_and_kind() {
        fn situation_of(
            engine: &MatchEngine,
            scorer: Option<&PlayerId>,
            minute: f32,
            own_goal: bool,
            penalty: bool,
            history: &VecDeque<ReplayFrame>,
        ) -> GoalSituation {
            let mut celebration = None;
            let mut pending = None;
            start_celebration(
                engine,
                engine.teams[0].team_id,
                scorer,
                minute,
                own_goal,
                penalty,
                Color::RED,
                Color::BLUE,
                &mut celebration,
                &mut pending,
                history,
            );
            celebration.expect("hay festejo").plan.situation
        }

        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let mut engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 5,
            },
        );
        let mut history = VecDeque::new();
        for _ in 0..12 {
            history.push_back(capture_frame(&engine));
        }
        let mate = engine.teams[0]
            .players
            .iter()
            .find(|player| !player.is_goalkeeper())
            .map(|player| player.player_id)
            .expect("hay jugador de campo");
        let keeper = engine.teams[0]
            .players
            .iter()
            .find(|player| player.is_goalkeeper())
            .map(|player| player.player_id)
            .expect("hay arquero");
        let rival = engine.teams[1].players[0].player_id;

        // Primer gol (1-0).
        engine.teams[0].score = 1;
        assert_eq!(
            situation_of(&engine, Some(&mate), 10.0, false, false, &history),
            GoalSituation::Opener
        );
        // Empate (1-1).
        engine.teams[1].score = 1;
        assert_eq!(
            situation_of(&engine, Some(&mate), 55.0, false, false, &history),
            GoalSituation::Equalizer
        );
        // Victoria agónica (2-1 al 89').
        engine.teams[0].score = 2;
        assert_eq!(
            situation_of(&engine, Some(&mate), 89.0, false, false, &history),
            GoalSituation::LateWinner
        );
        // Penal: manda sobre el agónico.
        assert_eq!(
            situation_of(&engine, None, 89.0, false, true, &history),
            GoalSituation::Penalty
        );
        // Gol del arquero.
        assert_eq!(
            situation_of(&engine, Some(&keeper), 30.0, false, false, &history),
            GoalSituation::Goalkeeper
        );
        // Gol en contra: manda sobre todo.
        assert_eq!(
            situation_of(&engine, Some(&rival), 90.0, true, true, &history),
            GoalSituation::OwnGoal
        );
        // Determinista: el mismo gol festeja igual.
        engine.teams[0].score = 1;
        engine.teams[1].score = 1;
        assert_eq!(
            situation_of(&engine, Some(&mate), 55.0, false, false, &history),
            situation_of(&engine, Some(&mate), 55.0, false, false, &history)
        );
    }

    #[test]
    fn celebration_uses_the_play_frame_not_the_kickoff_reset() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let mut engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 11,
            },
        );
        let mut history = VecDeque::new();
        for _ in 0..8 {
            history.push_back(capture_frame(&engine));
        }
        let index = engine.teams[0]
            .players
            .iter()
            .position(|player| player.on_pitch && !player.is_goalkeeper())
            .expect("hay jugador de campo");
        let scorer = engine.teams[0].players[index].player_id;
        let play_pos = engine.teams[0].players[index].pos;
        // El motor ya reacomodó para el saque de centro cuando la UI ve el gol.
        for team in engine.teams.iter_mut() {
            for player in team.players.iter_mut() {
                player.pos = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5);
            }
        }
        let mut celebration = None;
        let mut pending = None;
        start_celebration(
            &engine,
            engine.teams[0].team_id,
            Some(&scorer),
            20.0,
            false,
            false,
            Color::RED,
            Color::BLUE,
            &mut celebration,
            &mut pending,
            &history,
        );
        let festejo = celebration.expect("hay festejo");
        // El festejo se arma con la jugada, no con la formación del reinicio.
        assert_eq!(festejo.scorer_pos, play_pos);
        assert_ne!(festejo.scorer_pos, engine.teams[0].players[index].pos);
        let frame = history.back().expect("hay cuadro");
        assert_eq!(festejo.frame.ball, frame.ball);
        assert_eq!(festejo.frame.referee, frame.referee);
        // Los compañeros salen de las posiciones del cuadro.
        for run in &festejo.plan.companions {
            assert!(frame
                .players
                .iter()
                .any(|spot| spot.number == run.number && spot.pos == run.start));
        }
    }

    #[test]
    fn banner_progress_advances_as_time_runs_out() {
        let mut banner = Banner::moment(Some(rb_render::MomentKind::Goal), "GOL", 2.0);
        assert_eq!(banner.progress(), 0.0);
        banner.remaining = 1.0;
        assert!((banner.progress() - 0.5).abs() < 1e-6);
        banner.remaining = -1.0;
        assert_eq!(banner.progress(), 1.0);
    }

    #[test]
    fn moment_bar_skips_the_banner_event_and_caps_at_three() {
        let moments = [
            rb_render::Moment::new(rb_render::MomentKind::Save, "R. Gómez"),
            rb_render::Moment::new(rb_render::MomentKind::Goal, "63' J. Pérez"),
            rb_render::Moment::new(rb_render::MomentKind::Foul, "NORTE"),
            rb_render::Moment::new(rb_render::MomentKind::Offside, "J. Díaz"),
        ];
        // Sin cartel: los tres más nuevos (el más nuevo primero).
        let bar = moments_for_bar(&moments, None);
        assert_eq!(bar.len(), 3);
        assert_eq!(bar[0].text, "R. Gómez");
        assert_eq!(bar[2].text, "NORTE");
        // Con el cartel de la atajada, ese momento no se repite en la barra.
        let banner = Banner::moment(Some(rb_render::MomentKind::Save), "ATAJADA · R. Gómez", 2.0);
        let bar = moments_for_bar(&moments, Some(&banner));
        assert_eq!(bar.len(), 3);
        assert!(bar
            .iter()
            .all(|moment| moment.kind != rb_render::MomentKind::Save));
        assert_eq!(bar[0].text, "63' J. Pérez");
        // Un cartel que no es de un momento (cámara, perfil) no oculta nada.
        let notice = Banner::new("Cámara: Broadcast", 1.2);
        assert_eq!(moments_for_bar(&moments, Some(&notice)).len(), 3);
    }

    #[test]
    fn moment_chip_text_drops_a_repeated_label() {
        use rb_render::MomentKind;
        assert_eq!(
            moment_chip_text(MomentKind::Goal, "GOL SUR GUTI"),
            "SUR GUTI"
        );
        assert_eq!(
            moment_chip_text(MomentKind::Offside, "Offside: GUTIERREZ"),
            "GUTIERREZ"
        );
        assert_eq!(
            moment_chip_text(MomentKind::Save, "Atajada: R. Gómez"),
            "R. Gómez"
        );
        // Etiquetas con acento también se reconocen.
        assert_eq!(
            moment_chip_text(MomentKind::Injury, "Lesión grave: Molina"),
            "grave: Molina"
        );
        // Si la etiqueta no está repetida, el texto queda completo.
        assert_eq!(
            moment_chip_text(MomentKind::Card, "Amarilla: LEDESMA"),
            "Amarilla: LEDESMA"
        );
        assert_eq!(moment_chip_text(MomentKind::Penalty, "PENAL"), "PENAL");
    }

    // --- Pelota parada y penal -------------------------------------------

    fn penalty_engine(human_team: usize) -> MatchEngine {
        let mut engine = engine_for_pause();
        engine.set_human_team(Some(human_team));
        engine.begin_penalty(0);
        for _ in 0..600 {
            engine.step(1.0 / 60.0);
            if engine.set_piece_kind() == Some(RestartKind::Penalty) {
                break;
            }
        }
        engine
    }

    fn run_set_piece_frame(
        engine: &mut MatchEngine,
        controls: &mut SetPieceControls,
        pressed: &HashSet<Key>,
        mouse: (i32, i32),
        mouse_click: Option<MouseButton>,
        mouse_held: bool,
    ) {
        let mut pad_states = [PadState::NEUTRAL; 2];
        handle_set_piece_inputs(
            engine,
            ControlProfile::Classic,
            pressed,
            &[None, None],
            &mut pad_states,
            controls,
            0.05,
            mouse,
            mouse_click,
            mouse_held,
            (1280, 720),
            &rb_ui::MultiplayerSetup::default(),
            AssistSettings::default(),
        );
        engine.step(1.0 / 60.0);
    }

    #[test]
    fn set_piece_controls_aim_the_penalty_with_keyboard() {
        let mut engine = penalty_engine(0);
        let mut controls = SetPieceControls::default();
        let mut pressed = HashSet::new();
        pressed.insert(Key::Up);
        for _ in 0..20 {
            run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        }
        let (_, aim, timer) = engine.set_piece_state().expect("sigue el penal");
        assert!(aim.y > 0.3, "apuntó arriba: {aim:?}");
        assert!((aim.length() - 1.0).abs() < 1e-4);
        // La ventana de decisión la define el motor (configurable): el reloj
        // del penal corre dentro de ella.
        let window = engine.set_piece_decision_seconds();
        assert!(
            timer > 0.0 && timer < window,
            "timer {timer} fuera de {window}"
        );
        // Sin ejes el apuntado se conserva.
        let before = engine.set_piece_state().unwrap().1;
        run_set_piece_frame(
            &mut engine,
            &mut controls,
            &HashSet::new(),
            (0, 0),
            None,
            false,
        );
        let after = engine.set_piece_state().unwrap().1;
        assert!((before.y - after.y).abs() < 0.02);
    }

    #[test]
    fn set_piece_controls_charge_and_confirm_the_shot() {
        let mut engine = penalty_engine(0);
        let mut controls = SetPieceControls::default();
        let mut pressed = HashSet::new();
        pressed.insert(Key::J);
        for _ in 0..10 {
            run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        }
        assert!(controls.charge(0) > rb_ui::POWER_MIN + 0.1);
        pressed.remove(&Key::J);
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        assert!(
            engine.penalty_in_play(),
            "soltar el remate ejecuta el penal"
        );
        assert!(engine.set_piece_state().is_none());
    }

    #[test]
    fn set_piece_mouse_picks_post_power_and_confirm() {
        // Pateador: click en la zona derecha del arco.
        let mut engine = penalty_engine(0);
        let mut controls = SetPieceControls::default();
        let view =
            SetPieceView::from_engine(&engine, Some(0), 0.0, SetPieceDevices::keyboard_and_mouse())
        .expect("penal");
        let actions: Vec<SetPieceAction> =
            view.options.iter().map(|option| option.action).collect();
        let layout = setpiece_ui::layout_with_takers(
            1280,
            720,
            false,
            &actions,
            view.targets.len(),
            view.takers.len(),
            view.devices.lines(ControlProfile::Classic, view.role).len(),
        );
        let right = layout.zone(2);
        run_set_piece_frame(
            &mut engine,
            &mut controls,
            &HashSet::new(),
            (right.center().x as i32, right.center().y as i32),
            Some(MouseButton::Left),
            false,
        );
        let (_, aim, _) = engine.set_piece_state().expect("sigue el penal");
        assert!(
            rb_ui::screen_lateral(aim.y, engine.attacking_dir(0)) > 0.3,
            "apuntó al palo clickeado: {aim:?}"
        );
        // Arrastrar sobre la barra fija la potencia.
        let power = layout.power.center();
        run_set_piece_frame(
            &mut engine,
            &mut controls,
            &HashSet::new(),
            (power.x as i32, power.y as i32),
            None,
            true,
        );
        assert!(controls.manual_power[0].is_some());
        // Click en el botón de remate ejecuta.
        let shoot = layout
            .options
            .iter()
            .find(|(action, _)| *action == SetPieceAction::Shoot)
            .map(|(_, rect)| rect.center())
            .expect("botón de remate");
        run_set_piece_frame(
            &mut engine,
            &mut controls,
            &HashSet::new(),
            (shoot.x as i32, shoot.y as i32),
            Some(MouseButton::Left),
            false,
        );
        assert!(engine.penalty_in_play(), "el click en rematar ejecuta");
    }

    #[test]
    fn set_piece_target_cycle_selects_the_aimed_zone() {
        let mut engine = penalty_engine(0);
        let mut controls = SetPieceControls::default();
        let mut pressed = HashSet::new();
        pressed.insert(Key::E);
        // Primer toque: zona centro (índice 1).
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        assert_eq!(controls.target[0], Some(1));
        // Se suelta la tecla y se vuelve a tocar: zona derecha (índice 2).
        pressed.clear();
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        pressed.insert(Key::E);
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        assert_eq!(controls.target[0], Some(2));
        let (_, aim, _) = engine.set_piece_state().expect("sigue el penal");
        assert!(
            rb_ui::screen_lateral(aim.y, engine.attacking_dir(0)) > 0.4,
            "apuntó a la zona elegida: {aim:?}"
        );
        // Mover el stick vuelve al apuntado libre (se suelta el destino).
        pressed.clear();
        pressed.insert(Key::Down);
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        assert_eq!(controls.target[0], None);
    }

    #[test]
    fn set_piece_target_cycle_wraps_around() {
        let mut controls = SetPieceControls::default();
        controls.cycle_target(0, 1, 3);
        assert_eq!(controls.target[0], Some(1));
        controls.cycle_target(0, 1, 3);
        assert_eq!(controls.target[0], Some(2));
        controls.cycle_target(0, 1, 3);
        assert_eq!(controls.target[0], Some(0));
        controls.cycle_target(0, -1, 3);
        assert_eq!(controls.target[0], Some(2));
        // Sin destinos no queda nada elegido.
        controls.cycle_target(0, 1, 0);
        assert_eq!(controls.target[0], None);
    }

    #[test]
    fn set_piece_mouse_click_on_target_chip_aims_there() {
        let mut engine = penalty_engine(0);
        let mut controls = SetPieceControls::default();
        let view =
            SetPieceView::from_engine(&engine, Some(0), 0.0, SetPieceDevices::keyboard_and_mouse())
        .expect("penal");
        let actions: Vec<SetPieceAction> =
            view.options.iter().map(|option| option.action).collect();
        let layout = setpiece_ui::layout_with_takers(
            1280,
            720,
            false,
            &actions,
            view.targets.len(),
            view.takers.len(),
            view.devices.lines(ControlProfile::Classic, view.role).len(),
        );
        let chip = layout.targets[0].center();
        run_set_piece_frame(
            &mut engine,
            &mut controls,
            &HashSet::new(),
            (chip.x as i32, chip.y as i32),
            Some(MouseButton::Left),
            false,
        );
        assert_eq!(controls.target[0], Some(0));
    }

    #[test]
    fn human_keeper_changes_his_dive_before_the_shot() {
        let mut engine = penalty_engine(1);
        let mut controls = SetPieceControls::default();
        let mut pressed = HashSet::new();
        pressed.insert(Key::Up);
        for _ in 0..20 {
            run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        }
        assert!(engine.set_piece_keeper_dive().unwrap().y > 0.3);
        // El pateador es la IA: la ventana vence y el penal se ejecuta solo.
        for _ in 0..(8.0 * 60.0) as usize + 120 {
            engine.step(1.0 / 60.0);
            if engine.penalty_in_play() || engine.set_piece_state().is_none() {
                break;
            }
        }
        assert!(engine.penalty_in_play() || engine.set_piece_state().is_none());
    }

    #[test]
    fn set_piece_taker_rotates_with_r_and_f_on_key_edges() {
        let mut engine = penalty_engine(0);
        let before = engine.set_piece_taker().expect("ejecutor").index;
        let mut controls = SetPieceControls::default();
        let mut pressed = HashSet::new();
        pressed.insert(Key::R);
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        let after = engine.set_piece_taker().expect("ejecutor").index;
        assert_ne!(after, before, "R pasa al siguiente elegible");
        // Mantener R no sigue rotando: hace falta soltar y volver a tocar.
        for _ in 0..3 {
            run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        }
        assert_eq!(engine.set_piece_taker().expect("ejecutor").index, after);
        pressed.clear();
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        pressed.insert(Key::R);
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        assert_ne!(engine.set_piece_taker().expect("ejecutor").index, after);
        // F vuelve al anterior.
        pressed.clear();
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        pressed.insert(Key::F);
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        assert_eq!(engine.set_piece_taker().expect("ejecutor").index, after);
    }

    #[test]
    fn set_piece_mouse_click_on_taker_chip_selects_him() {
        let mut engine = penalty_engine(0);
        let view =
            SetPieceView::from_engine(&engine, Some(0), 0.0, SetPieceDevices::keyboard_and_mouse())
        .expect("penal");
        let actions: Vec<SetPieceAction> =
            view.options.iter().map(|option| option.action).collect();
        let layout = setpiece_ui::layout_with_takers(
            1280,
            720,
            false,
            &actions,
            view.targets.len(),
            view.takers.len(),
            view.devices.lines(ControlProfile::Classic, view.role).len(),
        );
        let index = view
            .takers
            .iter()
            .position(|taker| !taker.is_current)
            .expect("otro ejecutor");
        let wanted = view.takers[index].index;
        let chip = layout.takers[index].center();
        let mut controls = SetPieceControls::default();
        run_set_piece_frame(
            &mut engine,
            &mut controls,
            &HashSet::new(),
            (chip.x as i32, chip.y as i32),
            Some(MouseButton::Left),
            false,
        );
        assert_eq!(engine.set_piece_taker().expect("ejecutor").index, wanted);
    }

    // --- Jugadas preparadas ----------------------------------------------

    #[test]
    fn playbook_key_mapping_depends_on_the_focused_row() {
        let engine = engine_for_pause();
        let mut editor = PlaybookEditor::from_engine(&engine, 0);
        editor.add_play();
        // Con una fila de nombre enfocada, las letras se escriben.
        let name_row = editor.plays().len()
            + PlayField::ALL
                .iter()
                .position(|field| *field == PlayField::Name)
                .unwrap();
        editor.row = name_row;
        assert_eq!(
            playbook_input_for_key(Key::A, &editor),
            Some(PlaybookInput::Char('A'))
        );
        assert_eq!(
            playbook_input_for_key(Key::Space, &editor),
            Some(PlaybookInput::Char(' '))
        );
        assert_eq!(
            playbook_input_for_key(Key::Backspace, &editor),
            Some(PlaybookInput::Backspace)
        );
        // En una fila de jugada, las mismas teclas son acciones.
        editor.row = 0;
        assert_eq!(
            playbook_input_for_key(Key::A, &editor),
            Some(PlaybookInput::Add)
        );
        assert_eq!(
            playbook_input_for_key(Key::Space, &editor),
            Some(PlaybookInput::ToggleActive)
        );
        assert_eq!(
            playbook_input_for_key(Key::Backspace, &editor),
            Some(PlaybookInput::Delete)
        );
        assert_eq!(
            playbook_input_for_key(Key::Tab, &editor),
            Some(PlaybookInput::Tab)
        );
        assert_eq!(
            playbook_input_for_key(Key::Escape, &editor),
            Some(PlaybookInput::Back)
        );
        assert_eq!(playbook_input_for_key(Key::M, &editor), None);
    }

    #[test]
    fn pause_playbook_edits_assigns_and_persists() {
        let mut engine = engine_for_pause();
        engine.set_human_team(Some(0));
        let mut menu = PauseMenu::new();
        menu.open_playbook(&engine);
        assert_eq!(menu.view, PauseView::Playbook);
        // Crear una jugada desde el editor: llega al motor.
        menu.playbook_input(&mut engine, PlaybookInput::Add);
        assert_eq!(engine.play_library(0).len(), 1);
        let id = engine.play_library(0).active_ids()[0];
        // Página de asignación: Enter asigna la jugada activa al botón 1 de la
        // primera fila de la matriz.
        menu.playbook_input(&mut engine, PlaybookInput::Tab);
        assert_eq!(
            menu.playbook.as_ref().unwrap().page,
            PlaybookPage::Assignments
        );
        menu.playbook_input(&mut engine, PlaybookInput::Confirm);
        assert_eq!(engine.play_assignments(0).len(), 1);
        assert_eq!(
            engine
                .play_assignments(0)
                .get(PlayKey::corner(rb_sim::PlaySide::Left, 1)),
            Some(id)
        );
        // Guardar y cargar desde un directorio temporal.
        let dir = std::env::temp_dir().join(format!(
            "rustball-app-playbook-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        menu.save_dir = Some(dir.clone());
        menu.playbook_input(&mut engine, PlaybookInput::Save);
        assert!(PlaybookBook::path(&dir).exists());
        let loaded = PlaybookBook::load(&dir);
        assert!(loaded.get(engine.teams[0].team_id).is_some());
        // Borrar la asignación con retroceso y volver a la estrategia.
        menu.playbook_input(&mut engine, PlaybookInput::Delete);
        assert!(engine.play_assignments(0).is_empty());
        menu.playbook_input(&mut engine, PlaybookInput::Back);
        assert_eq!(menu.view, PauseView::GamePlan);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Motor con un córner a favor del equipo humano (slot 0), o `None` si el
    /// partido acelerado no llega a uno.
    fn corner_engine_for_human() -> Option<MatchEngine> {
        let mut engine = engine_for_pause();
        engine.set_human_team(Some(0));
        engine.set_time_scale(40.0);
        engine.configure_set_piece_decision(2.0);
        for _ in 0..80_000 {
            engine.step(1.0 / 60.0);
            if engine.set_piece_kind() == Some(RestartKind::Corner)
                && engine.ball.owner.map(|owner| owner.team) == Some(0)
            {
                return Some(engine);
            }
            if engine.set_piece_state().is_some() {
                engine.apply_input(PlayerInput {
                    shoot: true,
                    shot_power: 0.7,
                    ..Default::default()
                });
            }
        }
        None
    }

    #[test]
    fn play_trigger_keys_arm_the_assigned_play_and_draw_the_hud() {
        let Some(mut engine) = corner_engine_for_human() else {
            // Sin córner en el partido acelerado no hay nada que probar: el
            // resto de la lógica ya está cubierto en rb-ui.
            return;
        };
        seed_playbook(&mut engine, 0);
        let hud = rb_ui::PlaybookHud::from_engine(&engine, 0).expect("córner");
        assert!(hud.assigned().len() >= 2);
        let armed = engine.active_play_info().map(|info| info.play);
        let shots = engine.stats().shots[0];
        let mut controls = SetPieceControls::default();
        let mut pressed = HashSet::new();
        pressed.insert(Key::F2);
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        assert_eq!(engine.play_button(0), 2);
        let info = engine.active_play_info().expect("jugada rearmada");
        assert_eq!(info.button, 2);
        assert_eq!(info.play, 23);
        assert_ne!(armed, Some(info.play), "cambió de jugada");
        assert_eq!(engine.stats().shots[0], shots, "disparar no remata");
        // Mantener la tecla no vuelve a disparar.
        run_set_piece_frame(&mut engine, &mut controls, &pressed, (0, 0), None, false);
        assert_eq!(engine.play_button(0), 2);
        // El HUD dibuja el contexto y la jugada activa.
        let mut fb = Framebuffer::new(1280, 720);
        fb.clear(Color::BLACK);
        draw_playbook_hud(&mut fb, &engine);
        assert!(fb.pixels().iter().any(|pixel| *pixel != 0));
    }

    #[test]
    fn every_score_change_has_a_visible_scene() {
        let team = TeamId(0);
        for kind in [
            MatchEventKind::Goal {
                team,
                scorer: None,
                own_goal: false,
            },
            MatchEventKind::PenaltyGoal { team },
        ] {
            assert!(rb_ui::score_change(&kind), "{kind:?} mueve el marcador");
            assert_eq!(
                moment_kind_for_event(&kind),
                Some(rb_render::MomentKind::Goal),
                "todo gol tiene cartel o festejo"
            );
        }
        for kind in [
            MatchEventKind::PenaltyMiss { team },
            MatchEventKind::HalfTime,
            MatchEventKind::Kickoff { team },
        ] {
            assert!(!rb_ui::score_change(&kind));
            assert_ne!(
                moment_kind_for_event(&kind),
                Some(rb_render::MomentKind::Goal)
            );
        }
    }

    #[test]
    fn penalty_result_cartel_follows_the_engine_event() {
        use rb_ui::PenaltyResultKind;
        let team = TeamId(0);
        assert_eq!(
            penalty_result_for_event(&MatchEventKind::PenaltyGoal { team }, false),
            Some(PenaltyResultKind::Goal)
        );
        // Un penal errado tras una atajada se muestra como atajada.
        assert_eq!(
            penalty_result_for_event(&MatchEventKind::PenaltyMiss { team }, true),
            Some(PenaltyResultKind::Saved)
        );
        assert_eq!(
            penalty_result_for_event(&MatchEventKind::PenaltyMiss { team }, false),
            Some(PenaltyResultKind::Missed)
        );
        assert_eq!(
            penalty_result_for_event(&MatchEventKind::PenaltyRetake { team }, false),
            Some(PenaltyResultKind::Retake)
        );
        assert_eq!(
            penalty_result_for_event(&MatchEventKind::HalfTime, false),
            None
        );
    }

    #[test]
    fn multiplayer_devices_route_to_their_slots() {
        use rb_ui::{KeyboardBlock, MatchMode, MultiplayerSetup, SlotDevice};
        let mut setup = MultiplayerSetup::new(MatchMode::TwoVsTwo);
        setup.set_device(0, SlotDevice::Keyboard(KeyboardBlock::Main));
        setup.set_device(1, SlotDevice::Keyboard(KeyboardBlock::Numpad));
        setup.set_device(2, SlotDevice::Gamepad(0));
        setup.set_device(3, SlotDevice::Gamepad(1));
        assert_eq!(keyboard_slot(&setup, KeyboardBlock::Main), Some(0));
        assert_eq!(keyboard_slot(&setup, KeyboardBlock::Numpad), Some(1));
        assert_eq!(slot_pad(&setup, 0), None);
        assert_eq!(slot_pad(&setup, 2), Some(0));
        assert_eq!(slot_pad(&setup, 3), Some(1));
        // Un solo teclado: no hay bloque numérico y las flechas quedan libres.
        let single = MultiplayerSetup::new(MatchMode::OneVsCpu);
        assert_eq!(keyboard_slot(&single, KeyboardBlock::Main), Some(0));
        assert_eq!(keyboard_slot(&single, KeyboardBlock::Numpad), None);
        assert!(!single.two_keyboards());
        // Co-op: dos ranuras comparten equipo y cada una lleva un jugador.
        let coop = MultiplayerSetup::new(MatchMode::Coop);
        assert_eq!(coop.seats().iter().filter(|seat| seat.team == 0).count(), 2);
    }

    #[test]
    fn generic_menu_renders_every_screen_with_clickable_cards() {
        let mut state = AppState::sample();
        let theme = menu_theme();
        let ids: Vec<TeamId> = state.world.teams.keys().copied().collect();
        for screen in rb_ui::ALL_SCREENS {
            state.screen = screen;
            state.cursor = 0;
            state.friendly_home = ids.first().copied();
            state.friendly_away = ids.get(1).copied();
            state.selected_team = ids.first().copied();
            state.career_team = ids.first().copied();
            let view = state.view();
            let mut fb = Framebuffer::new(1280, 720);
            let hits = render_generic_screen(
                &mut fb,
                &state,
                &view,
                &theme,
                "",
                LaunchOptions::default(),
                rb_render::Motion::settled(),
            );
            let first = fb.pixels()[0];
            assert!(
                fb.pixels().iter().any(|pixel| *pixel != first),
                "{screen:?} no dibuja nada"
            );
            assert!(!hits.is_empty(), "{screen:?} sin zonas clickeables");
            for hit in &hits {
                let (x, y, w, h) = hit.rect;
                assert!(w > 0 && h > 0, "{screen:?} hit vacío");
                assert_eq!(
                    menu_hit_test(&hits, x + w / 2, y + h / 2),
                    Some(hit.index),
                    "{screen:?}: el hit {index} no responde al clic",
                    index = hit.index
                );
            }
        }
    }

    #[test]
    fn friendly_layout_groups_each_team_and_the_general_block() {
        let mut state = AppState::sample();
        let ids: Vec<TeamId> = state.world.teams.keys().copied().collect();
        state.friendly_home = Some(ids[0]);
        state.friendly_away = Some(ids[1]);
        state.navigate(Screen::FriendlySetup);
        let theme = menu_theme();
        let mut fb = Framebuffer::new(1280, 720);
        let hits = render_screen(
            &mut fb,
            &state,
            &theme,
            "",
            LaunchOptions::default(),
            rb_render::Motion::settled(),
        );
        let rect_of = |prefix: &str| -> (i32, i32, i32, i32) {
            let index = menu_index_of(&state.menu_items(), prefix)
                .unwrap_or_else(|| panic!("no hay ítem {prefix}"));
            hits.iter()
                .find(|hit| hit.index == index)
                .map(|hit| hit.rect)
                .unwrap_or_else(|| panic!("no hay zona para {prefix}"))
        };
        let home_card = rect_of("Local:");
        let away_card = rect_of("Visitante:");
        let home_eleven = rect_of("Once inicial local");
        let away_eleven = rect_of("Once inicial visitante");
        let mode = rect_of("Modo de partido");
        let controls = rect_of("Controles");

        // Local a la izquierda, visitante a la derecha.
        assert!(home_card.0 < away_card.0);
        // El editor del once inicial de cada equipo va debajo de SU tarjeta y
        // dentro de su columna.
        for (button, card) in [(home_eleven, home_card), (away_eleven, away_card)] {
            assert!(
                button.1 >= card.1 + card.3,
                "el botón {button:?} no está debajo de la tarjeta {card:?}"
            );
            assert!(
                button.0 >= card.0 && button.0 + button.2 <= card.0 + card.2,
                "el botón {button:?} se sale de la columna {card:?}"
            );
        }
        // El bloque general queda separado, debajo de los botones de equipos.
        assert!(mode.1 > home_eleven.1 + home_eleven.3);
        assert_eq!(mode.1, controls.1);
        for hit in &hits {
            let (x, y, w, h) = hit.rect;
            assert!(
                x >= 0 && y >= 0 && x + w <= fb.width() as i32 && y + h <= fb.height() as i32,
                "zona fuera de pantalla: {hit:?}"
            );
        }
    }

    #[test]
    fn pause_lineup_swaps_slots_and_blocks_the_goalkeeper() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.view = PauseView::Lineup;
        menu.cursor = 0;
        // El primer puesto es el arquero: no se mueve.
        menu.activate(&mut engine);
        menu.cursor = 1;
        menu.activate(&mut engine);
        assert!(menu.message.as_deref().unwrap_or("").contains("arquero"));
        assert!(menu.lineup_pick.is_none());

        // Dos jugadores de campo: se intercambian los puestos.
        let ordered = on_pitch_ordered(&engine, 0);
        let slot_first = engine.teams[0].players[ordered[1]].formation_slot;
        let slot_second = engine.teams[0].players[ordered[2]].formation_slot;
        menu.cursor = 1;
        menu.activate(&mut engine);
        assert_eq!(menu.lineup_pick, Some(1));
        menu.cursor = 2;
        menu.activate(&mut engine);
        assert_eq!(
            engine.teams[0].players[ordered[1]].formation_slot,
            slot_second
        );
        assert_eq!(
            engine.teams[0].players[ordered[2]].formation_slot,
            slot_first
        );
    }

    #[test]
    fn pause_lineup_lists_bench_and_auto_and_substitutes() {
        let mut engine = engine_for_pause();
        let rows = lineup_rows(&engine, 0);
        let bench_row = rows
            .iter()
            .position(|row| matches!(row, LineupRow::Bench(_)))
            .expect("hay banco");
        assert_eq!(rows.last(), Some(&LineupRow::Auto));
        assert_eq!(
            rows.len(),
            on_pitch_ordered(&engine, 0).len() + engine.teams[0].bench_indices().len() + 1
        );

        let mut menu = PauseMenu::new();
        menu.view = PauseView::Lineup;
        let subs_before = engine.teams[0].subs_used;
        // Titular de campo como origen y un jugador del banco como destino:
        // se hace un cambio real en el motor.
        menu.cursor = 1;
        menu.activate(&mut engine);
        assert_eq!(menu.lineup_pick, Some(1));
        menu.cursor = bench_row;
        menu.activate(&mut engine);
        assert_eq!(engine.teams[0].subs_used, subs_before + 1);
        assert!(menu.lineup_pick.is_none());
        assert!(menu.message.is_some());
    }

    #[test]
    fn auto_lineup_puts_the_goalkeeper_in_goal_and_keeps_slots_unique() {
        let mut engine = engine_for_pause();
        // Desordena: el primer delantero toma el puesto de un defensor.
        let ordered = on_pitch_ordered(&engine, 0);
        let defender = ordered
            .iter()
            .copied()
            .find(|index| engine.teams[0].players[*index].position.is_defender())
            .expect("hay defensores");
        let forward = ordered
            .iter()
            .copied()
            .find(|index| engine.teams[0].players[*index].position.is_forward())
            .expect("hay delanteros");
        let defender_slot = engine.teams[0].players[defender].formation_slot;
        let forward_slot = engine.teams[0].players[forward].formation_slot;
        engine.teams[0].players[defender].formation_slot = forward_slot;
        engine.teams[0].players[forward].formation_slot = defender_slot;

        auto_lineup(&mut engine, 0);

        let goalkeeper = engine.teams[0]
            .players
            .iter()
            .find(|player| player.on_pitch && player.is_goalkeeper())
            .expect("arquero en cancha");
        let slot = &engine.teams[0].formation.slots[goalkeeper.formation_slot];
        assert!(slot.position.is_goalkeeper(), "el arquero va al arco");
        let mut slots: Vec<usize> = engine.teams[0]
            .players
            .iter()
            .filter(|player| player.on_pitch && !player.sent_off)
            .map(|player| player.formation_slot)
            .collect();
        let total = slots.len();
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), total, "dos jugadores en el mismo puesto");
    }

    #[test]
    fn pause_lineup_view_draws_starters_bench_and_auto() {
        let engine = engine_for_pause();
        let rows = lineup_rows(&engine, 0);
        let mut menu = PauseMenu::new();
        menu.view = PauseView::Lineup;
        // Cursor en la última fila (AUTO): la lista tiene más filas que las
        // visibles y el dibujo tiene que desplazarse sin salirse del panel.
        menu.cursor = rows.len() - 1;
        let mut fb = Framebuffer::new(1280, 720);
        draw_pause_menu(
            &mut fb,
            &engine,
            &menu,
            &menu_theme(),
            ControlProfile::default(),
            &rb_ui::MultiplayerSetup::default(),
        );
        let first = fb.pixels()[0];
        assert!(
            fb.pixels().iter().any(|pixel| *pixel != first),
            "dibuja algo"
        );
        // Layout: las doce filas visibles entran en el panel de pausa.
        let (_, panel_y, _, panel_h) = pause_panel_rect(&fb);
        let line_height = text::text_height(2) + 12;
        assert!(
            panel_y + 100 + 12 * line_height <= panel_y + panel_h - 36,
            "la lista de alineación se sale del panel"
        );
        // Hit-test por cursor: la navegación recorre cancha, banco y auto y
        // vuelve al principio.
        menu.cursor = 0;
        menu.up(&engine);
        assert_eq!(menu.cursor, rows.len() - 1);
        menu.down(&engine);
        assert_eq!(menu.cursor, 0);
    }

    #[test]
    fn match_formation_edit_reassigns_every_pitch_slot() {
        let mut engine = engine_for_pause();
        let formation = rb_data::Formation::preset("3-5-2").unwrap();
        apply_formation_to_engine(&mut engine, 0, formation);
        assert_eq!(engine.teams[0].formation.name, "3-5-2");
        let slots: Vec<usize> = engine.teams[0]
            .players
            .iter()
            .filter(|player| player.on_pitch && !player.sent_off)
            .map(|player| player.formation_slot)
            .collect();
        let mut unique = slots.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            unique.len(),
            slots.len(),
            "dos jugadores en el mismo puesto"
        );
        assert!(unique.iter().all(|slot| *slot < 11));
        // El arquero sigue siendo arquero.
        assert_eq!(engine.teams[0].goalkeepers_on_pitch(), 1);
    }

    #[test]
    fn summary_tabs_draw_at_any_size() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let mut engine = MatchEngine::new(
            &world,
            MatchConfig {
                home: ids[0],
                away: ids[1],
                rules: CompetitionRules::standard(),
                physics: world.physics,
                seed: 9,
            },
        );
        engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
        engine.simulate_to_end();
        let theme = menu_theme();
        for (width, height) in [(1280, 720), (800, 600)] {
            let mut fb = Framebuffer::new(width, height);
            for tab in 0..SUMMARY_TABS.len() {
                draw_match_summary(
                    &mut fb,
                    &engine,
                    "Local",
                    "Visitante",
                    Color::RED,
                    Color::BLUE,
                    &theme,
                    tab,
                );
                let first = fb.pixels()[0];
                assert!(
                    fb.pixels().iter().any(|pixel| *pixel != first),
                    "la pestaña {tab} no dibuja nada a {width}x{height}"
                );
            }
        }
    }

    #[test]
    fn summary_lines_never_exceed_their_width() {
        let mut fb = Framebuffer::new(320, 200);
        for scale in [1, 2] {
            let drawn = summary_line(
                &mut fb,
                0,
                0,
                120,
                "Un texto larguísimo que no entra en el ancho disponible",
                Color::WHITE,
                scale,
            );
            assert!(rb_render::text::text_width(&drawn, scale) <= 120);
        }
    }

    #[test]
    fn overlay_rects_cover_pause_full_strategy_and_finished_summary() {
        let fb = Framebuffer::new(1280, 720);
        let mut engine = engine_for_pause();
        let controls = rb_ui::MultiplayerSetup::default();
        let profile = ControlProfile::default();
        let no_pause = match_overlay_rects(
            &fb,
            &engine,
            None,
            HudNotices::default(),
            &[],
            profile,
            &controls,
        );
        assert!(no_pause.is_empty());

        let mut menu = PauseMenu::new();
        let pause = match_overlay_rects(
            &fb,
            &engine,
            Some(&menu),
            HudNotices::default(),
            &[],
            profile,
            &controls,
        );
        assert_eq!(pause, vec![pause_panel_rect(&fb)]);

        menu.view = PauseView::GamePlan;
        let plan = match_overlay_rects(
            &fb,
            &engine,
            Some(&menu),
            HudNotices::default(),
            &[],
            profile,
            &controls,
        );
        assert_eq!(plan, vec![(0, 0, 1280, 720)]);

        // Cartel de evento y barra de momentos: también son UI sobre la escena.
        let banner = Banner::moment(Some(rb_render::MomentKind::Goal), "GOL 63'", 2.0);
        let notices = HudNotices {
            banner: Some(&banner),
            moment_chips: 3,
        };
        let hud_rects = match_overlay_rects(&fb, &engine, None, notices, &[], profile, &controls);
        assert_eq!(hud_rects.len(), 2);
        // El cartel queda centrado arriba y la barra a la derecha.
        let (bx, by, bw, _) = hud_rects[0];
        assert!(bx > 0 && by >= 130 && bx + bw < 1280);
        let (mx, my, _, mh) = hud_rects[1];
        assert_eq!((mx, my, mh), (830, 64, 72));
        // Sin carteles no se agrega nada.
        assert!(match_overlay_rects(
            &fb,
            &engine,
            None,
            HudNotices::default(),
            &[],
            profile,
            &controls
        )
        .is_empty());
        // Los carteles transitorios (reinicio, penal, subtítulos, feed) suman
        // sus propias zonas de recorte.
        let extra = [(10, 20, 30, 40), (100, 200, 300, 40)];
        let with_extra = match_overlay_rects(
            &fb,
            &engine,
            None,
            HudNotices::default(),
            &extra,
            profile,
            &controls,
        );
        assert_eq!(with_extra, extra.to_vec());

        // Resumen final: también ocupa toda la pantalla.
        engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
        engine.simulate_to_end();
        let finished = match_overlay_rects(
            &fb,
            &engine,
            None,
            HudNotices::default(),
            &[],
            profile,
            &controls,
        );
        assert_eq!(finished, vec![(0, 0, 1280, 720)]);
    }

    #[test]
    fn referee_override_wins_over_the_engine_color() {
        let engine = engine_for_pause();
        let engine_color = referee_shirt_color(&engine);
        let manual = Color::rgb(12, 34, 56);
        set_referee_override(Some(manual));
        assert_eq!(referee_shirt_color(&engine), manual);
        set_referee_override(None);
        assert_eq!(referee_shirt_color(&engine), engine_color);
    }

    #[test]
    fn kit_preferences_reach_the_match_colors() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let (home, away) = (ids[0], ids[1]);
        let auto = MatchKitColors::for_match(&world, home, away);
        let preferences = KitPreferences {
            home_field: Some(rb_ui::Rgb::new(1, 2, 3)),
            referee_mode: crate::kit_setup::RefereeMode::Manual,
            ..KitPreferences::default()
        };
        crate::kit_setup::set_active_preferences(preferences);
        let manual = MatchKitColors::for_match(&world, home, away);
        assert_eq!(manual.home, Color::rgb(1, 2, 3));
        crate::kit_setup::set_active_preferences(KitPreferences::default());
        assert_eq!(MatchKitColors::for_match(&world, home, away), auto);
    }

    #[test]
    fn booked_menu_rows_show_a_card_mark() {
        let yellow = Color::rgb(250, 210, 56);
        let mut fb = Framebuffer::new(640, 360);
        draw_menu_card_marks(&mut fb, 100, 200, 100, 30, 3, 0, 12, &[false, true, false]);
        assert!(fb.pixels().iter().any(|pixel| *pixel == yellow.0));
        // Sin amonestados no se dibuja nada.
        let mut empty = Framebuffer::new(640, 360);
        draw_menu_card_marks(&mut empty, 100, 200, 100, 30, 3, 0, 12, &[false; 3]);
        assert!(empty.pixels().iter().all(|pixel| *pixel == 0));
        // Lista vacía: tampoco dibuja.
        draw_menu_card_marks(&mut empty, 100, 200, 100, 30, 0, 0, 12, &[]);
    }

    #[test]
    fn booked_players_add_no_permanent_mark_over_the_head() {
        // La amonestación vive en la placa del nombre y en el aviso del
        // momento, no como tarjeta flotante permanente sobre el jugador: dos
        // cuadros idénticos salvo por `yellow_cards` deben dar los mismos
        // píxeles.
        let world = World::sample();
        let mut engine = engine_pair(&world);
        engine.set_human_team(Some(0));
        let kits = MatchKitColors::from_colors(
            Color::rgb(200, 48, 48),
            Color::rgb(48, 96, 200),
            Color::rgb(0, 170, 0),
            Color::rgb(255, 136, 0),
        );
        let render = |engine: &MatchEngine| {
            let mut fb = Framebuffer::new(640, 360);
            let mut animator = PoseAnimator::new();
            warm_up_animator(&mut animator, engine, 30);
            render_match(
                &mut fb,
                engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                kits,
                CameraMode::Broadcast,
                world.settings.camera_height,
                engine.ball.pos,
                ControlProfile::default(),
                &rb_ui::MultiplayerSetup::default(),
                1.0,
                &[],
                &mut animator,
                1.0 / 60.0,
                0.0,
                0.0,
                None,
            );
            fb.pixels().to_vec()
        };
        let clean = render(&engine);
        // Un jugador del equipo visitante: no es el controlado, así la placa del
        // cursor no cambia. La tarjeta del marcador vive arriba, en el HUD.
        let booked = engine.teams[1]
            .players
            .iter()
            .position(|player| player.on_pitch && !player.sent_off)
            .expect("hay jugador en cancha");
        engine.teams[1].players[booked].yellow_cards = 1;
        let booked_frame = render(&engine);
        // Se compara la cancha (sin las franjas del HUD): ahí es donde estaba la
        // tarjeta flotante sobre la cabeza.
        let pitch_area = |pixels: &[u32]| -> Vec<u32> {
            (90..300)
                .flat_map(|y| pixels[y * 640..(y + 1) * 640].iter().copied())
                .collect()
        };
        assert_eq!(
            pitch_area(&clean),
            pitch_area(&booked_frame),
            "la tarjeta se sigue dibujando de forma permanente sobre la cabeza"
        );
    }

    #[test]
    fn card_notice_in_the_feed_appears_and_fades_away() {
        // El aviso de la tarjeta es transitorio: entra al feed al mostrarse y se
        // apaga con el tiempo (no queda pegado al jugador).
        let engine = engine_for_pause();
        let team = engine.teams[0].team_id;
        let player = engine.teams[0].players[0].player_id;
        let (notice, important) =
            describe_event(&engine, &MatchEventKind::YellowCard { team, player })
                .expect("la tarjeta tiene texto");
        assert!(important, "la tarjeta merece cartel");
        let mut fresh = Framebuffer::new(320, 180);
        draw_event_feed(&mut fresh, &[(notice.clone(), 0.0)]);
        let mut old = Framebuffer::new(320, 180);
        draw_event_feed(&mut old, &[(notice, FEED_LIFETIME)]);
        assert_ne!(
            fresh.pixels(),
            old.pixels(),
            "el aviso del feed no se apaga con el tiempo"
        );
        // Y ya viejo no deja nada encendido.
        assert!(old.pixels().iter().all(|pixel| *pixel == 0));
    }

    #[test]
    fn summary_ratings_hide_short_cameos_unless_decisive() {
        let rating =
            |minutes: f32, goals: u8, assists: u8, saves: u16, rating: f32| rb_sim::PlayerRating {
                team: TeamId(0),
                player: PlayerId(0),
                name: "X".into(),
                number: 7,
                position: rb_data::Position::Cf,
                goals,
                assists,
                saves,
                tackles: 0,
                passes: 0,
                minutes,
                rating,
        };
        // Titular o cambio con minutos: entra.
        assert!(summary_rating_relevant(&rating(90.0, 0, 0, 0, 6.0)));
        assert!(summary_rating_relevant(&rating(10.0, 0, 0, 0, 6.0)));
        // Cambio de pocos minutos sin aporte: no entra.
        assert!(!summary_rating_relevant(&rating(4.0, 0, 0, 0, 6.0)));
        // Salvo que haya sido determinante.
        assert!(summary_rating_relevant(&rating(4.0, 1, 0, 0, 6.0)));
        assert!(summary_rating_relevant(&rating(4.0, 0, 1, 0, 6.0)));
        assert!(summary_rating_relevant(&rating(4.0, 0, 0, 3, 6.0)));
        assert!(summary_rating_relevant(&rating(4.0, 0, 0, 0, 8.0)));
    }

    #[test]
    fn pitch_fraction_maps_the_vertical_pitch() {
        let pitch = (40, 100, 640, 400);
        assert_eq!(pitch_fraction(pitch, 360, 300), (0.5, 0.5));
        // Arriba en pantalla = ataque (x 1); abajo = arco propio (x 0).
        let (top, _) = pitch_fraction(pitch, 360, 100);
        let (bottom, _) = pitch_fraction(pitch, 360, 500);
        assert!((top - 1.0).abs() < 1e-6, "{top}");
        assert!(bottom.abs() < 1e-6, "{bottom}");
        // Bordes laterales.
        let (_, left) = pitch_fraction(pitch, 40, 300);
        let (_, right) = pitch_fraction(pitch, 680, 300);
        assert!(left.abs() < 1e-6);
        assert!((right - 1.0).abs() < 1e-6);
        // Fuera de la cancha se acota al rango.
        assert_eq!(pitch_fraction(pitch, -500, 900), (0.0, 0.0));
    }

    #[test]
    fn career_snapshot_renders_the_documented_screens() {
        // El estado de captura arma una carrera de ejemplo con selección y
        // mercado, y cada pantalla se puede dibujar sin ventana ni panics.
        let world = World::sample();
        let mut state =
            career_snapshot_state(&world).expect("el mundo de ejemplo permite una carrera");
        let career = state.career.as_ref().expect("carrera cargada");
        assert!(career.national_team.is_some(), "hay selección asignada");
        assert!(
            !career.market.pending_offers().is_empty(),
            "hay ofertas entrantes"
        );

        let theme = menu_theme();
        let mut fb = Framebuffer::new(1280, 720);
        let screens = [
            Screen::CareerAcademy,
            Screen::CareerNational,
            Screen::CareerMarket,
            Screen::CareerContracts,
        ];
        let mut views = Vec::new();
        for screen in screens {
            state.navigate(screen);
            let view = state.view();
            assert_eq!(view.title, screen.title());
            assert!(!view.lines.is_empty(), "{} no tiene detalle", view.title);
            let _ = render_screen(
                &mut fb,
                &state,
                &theme,
                "",
                LaunchOptions::default(),
                rb_render::Motion::settled(),
            );
            views.push(view.to_text());
        }

        // Determinista: el mismo mundo arma otra vez las mismas vistas.
        let mut again =
            career_snapshot_state(&world).expect("el mundo de ejemplo permite una carrera");
        for (screen, expected) in screens.into_iter().zip(&views) {
            again.navigate(screen);
            assert_eq!(&again.view().to_text(), expected);
        }
    }
}
