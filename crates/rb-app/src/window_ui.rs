//! Frontend de ventana: dibuja las pantallas de `rb-ui` y corre partidos
//! jugables con control humano sobre el motor de `rb-sim`.

use std::collections::{HashSet, VecDeque};
use std::io;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rb_audio::{AmbienceKind, AudioEngine, CrowdMood, CrowdReaction, Sound};
use rb_comp::{Season, SeasonConfig, SeasonMatch};
use rb_core::json::Json;
use rb_core::math::Vec2;
use rb_core::time::GameDate;
use rb_core::weather::Weather;
use rb_data::{CompetitionId, CompetitionKind, CompetitionRules, PlayerId, TeamId, World};
use rb_render::{
    apply_post, draw_background, draw_ball, draw_ball_trail, draw_footer, draw_header, draw_hud,
    draw_lines,
    draw_match_view,
    draw_match_view_at, draw_match_view_full, draw_menu,
    draw_menu_layout,
    draw_message, draw_overlay, draw_panel,
    draw_players, draw_prompt, draw_weather, text, BallSprite, BallTrailStyle, Camera, Color,
    Framebuffer,
    GamepadButtons, HudState, InputEvent, Key, PlayerSprite, PostStyle, StadiumStyle, Theme,
    WeatherStyle, Window,
};
use rb_render::model3d::{corner_flag_mesh, goal_frame_mesh, goal_net_mesh, PLAYER_HEIGHT};
use rb_sim::{MatchConfig, MatchEngine, MatchEventKind, MatchScore, PlayerInput};
use rb_sim::geometry::{PITCH_LENGTH, PITCH_WIDTH};
use rb_ui::{
    Action, AppState, Command, MatchReport, Message, PromptTarget, Screen, TeamField,
};

use crate::controls::{ControlProfile, PadState};

/// Opciones de lanzamiento de un partido desde los menús.
#[derive(Debug, Clone, Copy, Default)]
struct LaunchOptions {
    two_player: bool,
    /// Bloquea el control a un solo jugador (estilo "Ser leyenda").
    player_lock: bool,
}

/// Abre la ventana y corre el juego hasta que el usuario salga.
/// `max_frames` sirve para pruebas automáticas (se cierra solo).
pub fn run(world: World, max_frames: Option<u32>) -> io::Result<()> {
    let sound_enabled = world.settings.sound_enabled;
    let music_enabled = world.settings.music_enabled;
    let (window_width, window_height) = window_size(&world.settings);
    let mut window = Window::open(window_width, window_height, "Rustball · Modo offline")?;
    // RUSTBALL_NO_GPU=1 fuerza el camino por software (para comparar rendimiento).
    if std::env::var("RUSTBALL_NO_GPU").ok().as_deref() != Some("1") {
        window.enable_gpu();
    }
    let mut fb = Framebuffer::new(window_width as usize, window_height as usize);
    let mut state = AppState::new(world);
    let theme = Theme::default();
    let mut prompt_buffer = String::new();
    let mut shift = false;
    let mut frames = 0u32;
    let mut launch = LaunchOptions::default();
    let mut pad_buttons = [GamepadButtons::NONE; 2];
    let mut menu_hits: Vec<MenuHit> = Vec::new();
    let mut audio = AudioEngine::default();
    audio.set_muted(max_frames.is_some() || !sound_enabled);
    if music_enabled {
        audio.start_menu_music();
    }

    // Smoke opcional: entrar directo a un partido (1 = un jugador, 2 = dos).
    let autoplay = std::env::var("RUSTBALL_AUTOPLAY").ok();
    if matches!(autoplay.as_deref(), Some("1") | Some("2")) {
        let two_player_match = autoplay.as_deref() == Some("2");
        let ids: Vec<TeamId> = state.world.teams.keys().copied().collect();
        if ids.len() >= 2 {
            let rules = CompetitionRules::standard();
            let _ = play_match(
                &mut window,
                &mut fb,
                &state.world,
                ids[0],
                ids[1],
                &rules,
                7,
                [Some(0), if two_player_match { Some(1) } else { None }],
                false,
                &mut audio,
            );
            return Ok(());
        }
    }

    // Smoke opcional: entrar directo a un entrenamiento.
    if std::env::var("RUSTBALL_TRAINING").ok().as_deref() == Some("1") {
        if let Some(team) = state.world.teams.keys().next().copied() {
            let player_color = kit_color(&state.world, team, false);
            let gk_color = kit_color(&state.world, team, true);
            let _ = run_training_window(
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
            );
            return Ok(());
        }
    }

    loop {
        frames += 1;
        if max_frames.map(|max| frames > max).unwrap_or(false) {
            break;
        }
        for event in window.poll_events() {
            match event {
                InputEvent::Close => window.close(),
                InputEvent::Resize { width, height } => fb.resize(width, height),
                InputEvent::KeyDown(Key::Shift) => shift = true,
                InputEvent::KeyUp(Key::Shift) => shift = false,
                InputEvent::MouseMove { x, y } => {
                    if state.pending_prompt.is_none() {
                        if let Some(index) = menu_hit_test(&menu_hits, x, y) {
                            if state.cursor != index {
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
                InputEvent::KeyDown(key) => {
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
        if !window.is_open() || state.quit_requested {
            break;
        }

        // Gamepad en menús: dpad para moverse, A confirmar, B volver.
        let pads = window.poll_gamepads();
        if let Some(pad) = pads[0] {
            let previous = pad_buttons[0];
            let buttons = pad.buttons;
            let edge = if buttons.a && !previous.a {
                Some(Key::Enter)
            } else if buttons.b && !previous.b {
                Some(Key::Escape)
            } else if buttons.dpad_up && !previous.dpad_up {
                Some(Key::Up)
            } else if buttons.dpad_down && !previous.dpad_down {
                Some(Key::Down)
            } else {
                None
            };
            pad_buttons[0] = buttons;
            if let Some(key) = edge {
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
        audio.update();
        menu_hits = render_screen(&mut fb, &state, &theme, &prompt_buffer, launch);
        window.present(&fb);
        std::thread::sleep(Duration::from_millis(16));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Entrada de la UI
// ---------------------------------------------------------------------------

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
        Key::F2 => launch.two_player = !launch.two_player,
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
    let action = state.menu_items().get(state.cursor).map(|item| item.action.clone());
    if let Some(Action::Prompt(PromptTarget::Team(team, TeamField::Formation))) = &action {
        let team = *team;
        if formation_editor(window, fb, &mut state.world, team, theme, audio)? {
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
    if let Some(Action::Run(Command::RunTraining(drill))) = &action {
        training_mode(state, window, fb, theme, audio, *drill)?;
        return Ok(());
    }
    if let Some(Action::Run(Command::AdvanceLegendRound)) = &action {
        if play_legend_round(state, window, fb, audio)? {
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
    let score = play_match(
        window,
        fb,
        &state.world,
        scheduled.home,
        scheduled.away,
        &rules,
        seed,
        [Some(human_side), None],
        false,
        audio,
    )?;
    let _ = state.advance_legend_round_with(Some(score.to_result()));
    Ok(true)
}

fn launch_friendly(    state: &mut AppState,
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
    let human_teams = if launch.two_player {
        [Some(0), Some(1)]
    } else {
        [Some(0), None]
    };
    let score = play_match(
        window,
        fb,
        &state.world,
        home,
        away,
        &rules,
        seed,
        human_teams,
        launch.player_lock,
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
    let theme = Theme::default();
    let mut state = AppState::new(world.clone());
    let mut fb = Framebuffer::new(1280, 720);
    let _ = render_screen(&mut fb, &state, &theme, "", LaunchOptions::default());
    write_bmp(&fb, &format!("{dir}/menu.bmp"))?;

    // Pantallas del editor para QA visual.
    if let Some(team) = world.teams.keys().next().copied() {
        state.selected_team = Some(team);
        state.navigate(Screen::TeamEditor);
        let _ = render_screen(&mut fb, &state, &theme, "", LaunchOptions::default());
        write_bmp(&fb, &format!("{dir}/editor.bmp"))?;
    }
    if let Some(competition) = world.competitions.keys().next().copied() {
        state.selected_competition = Some(competition);
        state.navigate(Screen::CompetitionRules);
        let _ = render_screen(&mut fb, &state, &theme, "", LaunchOptions::default());
        write_bmp(&fb, &format!("{dir}/competition.bmp"))?;
    }
    state.navigate(Screen::CustomCompetitionEditor);
    let _ = render_screen(&mut fb, &state, &theme, "", LaunchOptions::default());
    write_bmp(&fb, &format!("{dir}/custom.bmp"))?;

    // Editor visual de formación.
    if let Some(team) = world.teams.values().next() {
        let kit = Color::from_hex(&team.colors.primary).unwrap_or(theme.accent);
        let mut formation_fb = Framebuffer::new(1280, 720);
        render_formation_editor(
            &mut formation_fb,
            &team.tactics.formation,
            9,
            &team.name,
            kit,
            &theme,
        );
        write_bmp(&formation_fb, &format!("{dir}/formation.bmp"))?;
    }

    // Entrenamiento jugable.
    if let Some(team) = world.teams.keys().next().copied() {
        let mut training = rb_sim::TrainingEngine::new(
            &world,
            team,
            rb_sim::TrainingDrill::Shooting,
            None,
            3,
        );
        for _ in 0..120 {
            training.step(1.0 / 60.0, PlayerInput::default());
        }
        let mut training_fb = Framebuffer::new(1280, 720);
        render_training(
            &mut training_fb,
            &training,
            kit_color(&world, team, false),
            kit_color(&world, team, true),
            0.0,
            None,
        );
        write_bmp(&training_fb, &format!("{dir}/training.bmp"))?;
    }

    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    // Para QA, usar equipos con plantel completo.
    ids.sort_by_key(|id| std::cmp::Reverse(world.players_of(*id).len()));
    if ids.len() >= 2 {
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
            render_match(
                &mut match_fb,
                &engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                Color::rgb(200, 48, 48),
                Color::rgb(48, 96, 200),
                Color::rgb(0, 170, 0),
                Color::rgb(255, 136, 0),
                CameraMode::Broadcast,
                world.settings.camera_height,
                engine.ball.pos,
                ControlProfile::default(),
                elapsed as f32 * 0.6,
                &[],
                None,
            );
            write_bmp(&match_fb, &format!("{dir}/{name}.bmp"))?;
        }

        // Un mismo momento del partido visto con cada cámara, para comparar
        // encuadres (jugadores en pantalla, horizonte, cancha visible).
        for mode in CameraMode::ALL {
            render_match(
                &mut match_fb,
                &engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                Color::rgb(200, 48, 48),
                Color::rgb(48, 96, 200),
                Color::rgb(0, 170, 0),
                Color::rgb(255, 136, 0),
                mode,
                world.settings.camera_height,
                engine.ball.pos,
                ControlProfile::default(),
                elapsed as f32 * 0.6,
                &[],
                None,
            );
            write_bmp(&match_fb, &format!("{dir}/camera_{}.bmp", mode.slug()))?;
        }

        // Secuencia animada corta para la demo (el GIF se arma fuera del juego).
        let motion_dir = format!("{dir}/motion");
        std::fs::create_dir_all(&motion_dir)?;
        for frame in 0..40u32 {
            for _ in 0..3 {
                engine.step(1.0 / 60.0);
            }
            render_match(
                &mut match_fb,
                &engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                Color::rgb(200, 48, 48),
                Color::rgb(48, 96, 200),
                Color::rgb(0, 170, 0),
                Color::rgb(255, 136, 0),
                CameraMode::Broadcast,
                world.settings.camera_height,
                engine.ball.pos,
                ControlProfile::default(),
                frame as f32 * 0.12,
                &[],
                None,
            );
            write_bmp(&match_fb, &format!("{motion_dir}/frame_{frame:03}.bmp"))?;
        }

        // Pantallas de presentación del partido.
        draw_match_intro(
            &mut match_fb,
            &engine.teams[0].name,
            &engine.teams[1].name,
            Color::rgb(200, 48, 48),
            Color::rgb(48, 96, 200),
            &engine.teams[0].formation.name,
            &engine.teams[1].formation.name,
            &theme,
        );
        write_bmp(&match_fb, &format!("{dir}/intro.bmp"))?;

        draw_goal_celebration(
            &mut match_fb,
            "Atlético del Sur",
            Color::rgb(200, 48, 48),
            "Julián Pérez",
            63.0,
            &theme,
        );
        write_bmp(&match_fb, &format!("{dir}/celebration.bmp"))?;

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
            render_shootout(
                &mut shootout_fb,
                &info,
                &engine.teams[0].name,
                &engine.teams[1].name,
                Color::rgb(200, 48, 48),
                Color::rgb(48, 96, 200),
                Color::rgb(0, 170, 0),
                Color::rgb(255, 136, 0),
                Vec2::new(0.0, 0.35),
                Vec2::ZERO,
                Some(0),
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
        summary_engine.set_time_scale(9.0);
        summary_engine.simulate_to_end();
        draw_match_summary(
            &mut match_fb,
            &summary_engine,
            &engine.teams[0].name,
            &engine.teams[1].name,
            Color::rgb(200, 48, 48),
            Color::rgb(48, 96, 200),
            &theme,
        );
        write_bmp(&match_fb, &format!("{dir}/summary.bmp"))?;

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
        if captured {
            let mut set_piece_fb = Framebuffer::new(1280, 720);
            render_match(
                &mut set_piece_fb,
                &set_piece_engine,
                &engine.teams[0].name,
                &engine.teams[1].name,
                Color::rgb(200, 48, 48),
                Color::rgb(48, 96, 200),
                Color::rgb(0, 170, 0),
                Color::rgb(255, 136, 0),
                CameraMode::Broadcast,
                world.settings.camera_height,
                set_piece_engine.ball.pos,
                ControlProfile::default(),
                0.0,
                &[],
                None,
            );
            write_bmp(&set_piece_fb, &format!("{dir}/setpiece.bmp"))?;

        // Jugadores 3D sobre la cancha (QA del rasterizador).
        let mut players3d = Framebuffer::new(1280, 720);
        let mut depth3d = rb_render::DepthBuffer::new(1280, 720);
        let camera3d = match_camera(
            CameraMode::Close,
            Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5),
            world.settings.camera_height,
        );
        rb_render::draw_match_view_at(&mut players3d, &camera3d, &StadiumStyle::default(), 0.0);
        let poses3d = [
            (52.0f32, 30.0f32, rb_render::PlayerPose::running(1.0), Color::rgb(200, 48, 48)),
            (56.0, 34.0, rb_render::PlayerPose { kick: 1.0, ..rb_render::PlayerPose::IDLE }, Color::rgb(48, 96, 200)),
            (60.0, 38.0, rb_render::PlayerPose { dive: 1.0, ..rb_render::PlayerPose::IDLE }, Color::rgb(0, 170, 0)),
        ];
        for (px, py, pose, color) in poses3d {
            let mesh = rb_render::model3d::player_mesh(&pose, color, rb_render::DEFAULT_SKIN_TONE);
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
        write_bmp(&players3d, &format!("{dir}/players3d.bmp"))?;
        }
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

fn render_screen(
    fb: &mut Framebuffer,
    state: &AppState,
    theme: &Theme,
    prompt_buffer: &str,
    launch: LaunchOptions,
) -> Vec<MenuHit> {
    let mut menu_hits: Vec<MenuHit> = Vec::new();
    let view = state.view();
    draw_background(fb, theme);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let title_scale = 3;
    let body_scale = 2;
    let small_scale = 1;

    let header_y = draw_header(fb, theme, &view.title, &view.breadcrumb, title_scale);
    let panel_x = 40;
    let panel_y = header_y + 8;
    let panel_w = width - 80;
    let panel_h = height - panel_y - 56;
    draw_panel(fb, theme, panel_x, panel_y, panel_w, panel_h);

    let content_x = panel_x + 24;
    let content_w = panel_w - 48;
    let mut y = panel_y + 18;
    y = draw_lines(fb, theme, content_x, y, content_w, &view.lines, body_scale);
    y += 10;

    let line_height = text::text_height(body_scale) + 10;
    let prompt_height = if view.prompt.is_some() {
        text::text_height(body_scale) * 3 + 26
    } else {
        0
    };
    let message_height = if view.message.is_some() { 60 } else { 0 };
    let reserved = prompt_height + message_height + 16;
    let bottom = panel_y + panel_h - 16;
    let max_visible = ((bottom - reserved - y) / line_height).clamp(1, 14) as usize;
    let start = menu_window_start(view.menu.len(), state.cursor, max_visible);
    let layout = draw_menu_layout(
        fb,
        theme,
        content_x + 6,
        y,
        content_w - 12,
        line_height,
        &view.menu,
        state.cursor,
        max_visible,
        body_scale,
    );
    // Las zonas clickeables se indexan por ítem absoluto del menú y no incluyen
    // encabezados: clickear un encabezado no elige el equipo que sigue.
    let actions: Vec<Action> = state
        .menu_items()
        .into_iter()
        .map(|item| item.action)
        .collect();
    for (row, rect) in layout.hits.into_iter().enumerate() {
        let index = start + row;
        if matches!(actions.get(index), Some(Action::Heading)) {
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
            cursor_bottom - message_height + 6,
            content_w,
            Some((&message.text, message.error)),
            small_scale,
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
            body_scale,
        );
    }

    draw_footer(fb, theme, &view.footer, small_scale);

    let mut labels: Vec<&str> = Vec::new();
    if launch.two_player {
        labels.push("2 JUGADORES · F2");
    }
    if launch.player_lock {
        labels.push("MODO JUGADOR · F3");
    }
    if !labels.is_empty() {
        let label = labels.join("   ");
        let label_w = text::text_width(&label, 2);
        text::draw_text(
            fb,
            fb.width() as i32 - label_w - 40,
            28,
            &label,
            Color::rgb(255, 220, 60),
            2,
        );
    }
    menu_hits
}

/// Zona clickeable de un ítem del menú: índice absoluto del ítem y rectángulo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MenuHit {
    index: usize,
    rect: rb_render::MenuHit,
}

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
    SubsIn { out: usize },
    Tactics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PauseAction {
    Redraw,
    Resume,
    Quit,
}

#[derive(Debug, Clone)]
struct PauseMenu {
    view: PauseView,
    cursor: usize,
    message: Option<String>,
    /// Ranura de jugador humano cuyas sustituciones/tácticas se administran.
    team_slot: usize,
}

const TACTIC_FIELDS: [&str; 5] = ["Ataque", "Presión", "Ritmo", "Amplitud", "Línea defensiva"];

impl PauseMenu {
    fn new() -> Self {
        Self {
            view: PauseView::Main,
            cursor: 0,
            message: None,
            team_slot: 0,
        }
    }

    fn main_items() -> [&'static str; 4] {
        ["Continuar", "Sustituciones", "Táctica", "Salir del partido"]
    }

    fn list_len(&self, engine: &MatchEngine) -> usize {
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        match self.view {
            PauseView::Main => Self::main_items().len(),
            PauseView::SubsOut => engine.teams[team]
                .players
                .iter()
                .filter(|p| p.on_pitch && !p.sent_off)
                .count(),
            PauseView::SubsIn { .. } => engine.teams[team].bench_indices().len(),
            PauseView::Tactics => TACTIC_FIELDS.len(),
        }
    }

    fn up(&mut self, engine: &MatchEngine) {
        let len = self.list_len(engine);
        if len == 0 {
            return;
        }
        self.cursor = if self.cursor == 0 { len - 1 } else { self.cursor - 1 };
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
                    if engine.remaining_substitutions(team) == 0 {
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
                _ => PauseAction::Quit,
            },
            PauseView::SubsOut => {
                let outfield: Vec<usize> = engine.teams[team]
                    .players
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.on_pitch && !p.sent_off)
                    .map(|(index, _)| index)
                    .collect();
                if let Some(out) = outfield.get(self.cursor).copied() {
                    self.view = PauseView::SubsIn { out };
                    self.cursor = 0;
                }
                PauseAction::Redraw
            }
            PauseView::SubsIn { out } => {
                let bench: Vec<usize> = engine.teams[team].bench_indices();
                if let Some(incoming) = bench.get(self.cursor).copied() {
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
            PauseView::Tactics => PauseAction::Redraw,
        }
    }

    fn adjust(&mut self, engine: &mut MatchEngine, delta: i32) {
        if self.view != PauseView::Tactics {
            return;
        }
        let team = engine.human_team_slot(self.team_slot).unwrap_or(0);
        let tactics = &mut engine.teams[team].tactics;
        let field: &mut u8 = match self.cursor {
            0 => &mut tactics.attacking,
            1 => &mut tactics.pressing,
            2 => &mut tactics.tempo,
            3 => &mut tactics.width,
            _ => &mut tactics.defensive_line,
        };
        *field = (*field as i32 + delta).clamp(0, 100) as u8;
    }

    /// Alterna el equipo administrado cuando hay dos jugadores humanos.
    fn cycle_team_slot(&mut self, engine: &MatchEngine) {
        if engine.human_count() > 1 {
            self.team_slot = 1 - self.team_slot;
            self.view = PauseView::Main;
            self.cursor = 0;
            self.message = None;
        }
    }

    /// Vuelve atrás. Devuelve true si hay que cerrar la pausa.
    fn back(&mut self) -> bool {
        self.message = None;
        if self.view == PauseView::Main {
            true
        } else {
            self.view = PauseView::Main;
            self.cursor = 0;
            false
        }
    }
}

fn draw_pause_menu(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    menu: &PauseMenu,
    theme: &Theme,
    profile: ControlProfile,
) {
    let w = (fb.width() as i32 * 7) / 10;
    let h = (fb.height() as i32 * 7) / 10;
    let x = (fb.width() as i32 - w) / 2;
    let y = (fb.height() as i32 - h) / 2;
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
        PauseView::SubsOut => {
            text::draw_text(fb, content_x, content_y - 28, "Elegí quién sale", theme.dim, 1);
            let items: Vec<String> = engine.teams[team]
                .players
                .iter()
                .filter(|p| p.on_pitch && !p.sent_off)
                .map(|p| {
                    let injury = match p.injury {
                        0 => "",
                        1 => " [LES]",
                        _ => " [LES GRAVE]",
                    };
                    format!(
                        "#{:>2} {:<14} OVR {:>2}  ENERGÍA {:>3}%{}",
                        p.number,
                        p.short_name,
                        p.overall(),
                        (p.stamina * 100.0) as u32,
                        injury
                    )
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
                2,
            );
        }
        PauseView::SubsIn { .. } => {
            text::draw_text(fb, content_x, content_y - 28, "Elegí quién entra", theme.dim, 1);
            let items: Vec<String> = engine.teams[team]
                .bench_indices()
                .into_iter()
                .map(|index| {
                    let p = &engine.teams[team].players[index];
                    format!(
                        "#{:>2} {:<14} OVR {:>2}",
                        p.number,
                        p.short_name,
                        p.overall()
                    )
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
                2,
            );
        }
        PauseView::Tactics => {
            let tactics = &engine.teams[team].tactics;
            let values = [
                tactics.attacking,
                tactics.pressing,
                tactics.tempo,
                tactics.width,
                tactics.defensive_line,
            ];
            for (index, (label, value)) in TACTIC_FIELDS.iter().zip(values.iter()).enumerate() {
                let selected = index == menu.cursor;
                let filled = (*value as usize) / 5;
                let line = format!(
                    "{:<16} {:>3}  [{}{}]",
                    label,
                    value,
                    "#".repeat(filled),
                    "·".repeat(20 - filled)
                );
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
    }

    if let Some(message) = &menu.message {
        text::draw_text(fb, content_x, y + h - 64, message, theme.success, 2);
    }
    let footer = match menu.view {
        PauseView::Tactics => format!(
            "Perfil {} (P/Back cambia) · W/S elegir · A/D ajustar · Esc volver",
            profile.label()
        ),
        _ => format!(
            "Perfil {} (P/Back cambia) · W/S mover · Enter elegir · Esc volver",
            profile.label()
        ),
    };
    text::draw_text(fb, content_x, y + h - 36, &footer, theme.dim, 1);
}

/// Traduce el estado del gamepad a acciones del menú de pausa.
fn pause_pad_action(
    menu: &mut PauseMenu,
    engine: &mut MatchEngine,
    pad: &rb_render::GamepadState,
    previous: GamepadButtons,
) -> PauseAction {
    let buttons = pad.buttons;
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

fn play_match(
    window: &mut Window,
    fb: &mut Framebuffer,
    world: &World,
    home: TeamId,
    away: TeamId,
    rules: &CompetitionRules,
    seed: u64,
    human_teams: [Option<usize>; 2],
    player_lock: bool,
    audio: &mut AudioEngine,
) -> io::Result<MatchScore> {
    let config = MatchConfig {
        home,
        away,
        rules: rules.clone(),
        physics: world.physics,
        seed,
    };
    let mut engine = MatchEngine::new(world, config);
    engine.set_human_team_slot(0, human_teams[0]);
    engine.set_human_team_slot(1, human_teams[1]);
    if player_lock {
        for slot in 0..2 {
            if human_teams[slot].is_some() {
                engine.lock_human_player(slot);
            }
        }
    }
    engine.set_time_scale(9.0);
    engine.set_difficulty(world.settings.difficulty);
    let match_weather = weather_for_seed(seed);
    engine.set_weather(match_weather);
    audio.set_weather_ambience(ambience_for_weather(match_weather));

    let home_name = team_name(world, home);
    let away_name = team_name(world, away);
    let home_color = kit_color(world, home, false);
    let away_color = kit_color(world, away, false);
    let home_gk = kit_color(world, home, true);
    let away_gk = kit_color(world, away, true);

    let theme = Theme::default();
    let mut pressed: HashSet<Key> = HashSet::new();
    let mut pause: Option<PauseMenu> = None;
    let mut camera_mode = if player_lock {
        CameraMode::FollowPlayer
    } else {
        CameraMode::Broadcast
    };
    // Foco suavizado de la cámara; arranca en el balón.
    let mut camera_rig = CameraRig::new(engine.ball.pos);
    let mut last = Instant::now();
    let mut shoot_hold = 0.0f32;
    let mut shoot_hold2 = 0.0f32;
    let mut shootout_aim = Vec2::ZERO;
    let mut shootout_dive = Vec2::ZERO;
    let mut pad_states = [PadState::NEUTRAL; 2];
    // Perfil de control activo del partido (se rota con `P` o `Back`).
    let mut profile = ControlProfile::default();
    let mut pad_shoot_hold = [0.0f32; 2];
    let two_player = human_teams[1].is_some();
    let mut event_index = 0usize;
    let mut feed: Vec<(String, f32)> = Vec::new();
    let mut banner: Option<(String, f32)> = None;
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
    let mut intro_active = smoke_frames.is_none();
    let mut intro_timer = 2.5f32;
    audio.stop_menu_music();
    audio.set_crowd_mood(CrowdMood::Calm);
    audio.start_crowd();
    let mut mood_timer = 0.0f32;
    let mut visual_time = 0.0f32;

    let final_score = 'match_loop: loop {
        frames += 1;
        if smoke_frames.map(|max| frames > max).unwrap_or(false) {
            break 'match_loop engine.result().unwrap_or_default();
        }
        for event in window.poll_events() {
            match event {
                InputEvent::Close => break 'match_loop engine.result().unwrap_or_default(),
                InputEvent::Resize { width, height } => fb.resize(width, height),
                InputEvent::KeyDown(key) => {
                    pressed.insert(key);
                    if intro_active {
                        match key {
                            Key::Enter | Key::Space | Key::Escape => intro_active = false,
                            Key::Q => break 'match_loop engine.result().unwrap_or_default(),
                            _ => {}
                        }
                        continue;
                    }
                    if replay.is_some() {
                        if key == Key::Enter || key == Key::Escape {
                            replay = None;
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
                            PauseAction::Quit => {
                                break 'match_loop engine.result().unwrap_or_default()
                            }
                            PauseAction::Redraw => {}
                        }
                        continue;
                    }
                    match key {
                        Key::Escape => {
                            if engine.finished() {
                                break 'match_loop engine.result().unwrap_or_default();
                            }
                            pause = Some(PauseMenu::new());
                            shoot_hold = 0.0;
                        }
                        Key::Enter => {
                            if engine.finished() {
                                break 'match_loop engine.result().unwrap_or_default();
                            }
                        }
                        Key::M => audio.set_muted(!audio.is_muted()),
                        Key::C => {
                            camera_mode = camera_mode.next();
                            banner = Some((format!("Cámara: {}", camera_mode.label()), 1.2));
                        }
                        Key::P => {
                            profile = profile.next();
                            banner = Some((format!("Perfil de control: {}", profile.label()), 1.6));
                        }
                        Key::Num0 => engine.apply_input_slot(1, PlayerInput {
                            pass: true,
                            ..Default::default()
                        }),
                        Key::Num2 => engine.apply_input_slot(1, PlayerInput {
                            through: true,
                            ..Default::default()
                        }),
                        Key::Num3 => engine.apply_input_slot(1, PlayerInput {
                            tackle: true,
                            ..Default::default()
                        }),
                        Key::Num5 => engine.apply_input_slot(1, PlayerInput {
                            switch: true,
                            ..Default::default()
                        }),
                        Key::Num6 => engine.apply_input_slot(1, PlayerInput {
                            skill: true,
                            ..Default::default()
                        }),
                        other => {
                            // Mapeo del jugador 1 según el perfil activo.
                            let actions = profile.key_actions(other);
                            if !actions.is_empty() {
                                engine.apply_input_slot(0, PlayerInput {
                                    pass: actions.pass,
                                    through: actions.through,
                                    tackle: actions.tackle,
                                    switch: actions.switch,
                                    skill: actions.skill,
                                    ..Default::default()
                                });
                            }
                        }
                    }
                }
                InputEvent::KeyUp(key) => {
                    pressed.remove(&key);
                }
                _ => {}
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
                    PauseAction::Quit => {
                        break 'match_loop engine.result().unwrap_or_default()
                    }
                    PauseAction::Redraw => {}
                }
            }
        }

        if intro_active {
            draw_match_intro(
                fb,
                &home_name,
                &away_name,
                home_color,
                away_color,
                &engine.teams[0].formation.name,
                &engine.teams[1].formation.name,
                &theme,
            );
            window.present(fb);
            std::thread::sleep(Duration::from_millis(16));
            intro_timer -= 0.016;
            if intro_timer <= 0.0 {
                intro_active = false;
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
                celebration = None;
                if let Some(frames) = pending_replay.take() {
                    replay = Some(ReplayState {
                        frames,
                        index: 0,
                        timer: 0.0,
                    });
                }
            }
        } else if pause.is_none() && !engine.finished() && replay.is_some() {
            let mut state = replay.take().unwrap();
            let now = Instant::now();
            let dt = (now - last).as_secs_f32().min(0.05);
            last = now;
            state.timer += dt;
            while state.timer >= 1.0 / 30.0 {
                state.timer -= 1.0 / 30.0;
                state.index += 1;
            }
            if state.index < state.frames.len() {
                replay = Some(state);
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
                    .map(|pad| Vec2::new(pad.left_stick.0, pad.left_stick.1))
                    .unwrap_or(Vec2::ZERO)
            };
            let pad_sprint = |slot: usize| {
                pads[slot]
                    .as_ref()
                    .map(|pad| profile.pad_sprint(PadState::from_gamepad(pad)))
                    .unwrap_or(false)
            };
            if engine.phase == rb_sim::MatchPhase::Shootout {
                if let Some(info) = engine.shootout_info() {
                    if info.waiting_human {
                        let ax = (pressed.contains(&Key::Right) as i32
                            - pressed.contains(&Key::Left) as i32) as f32;
                        let ay = (pressed.contains(&Key::Up) as i32
                            - pressed.contains(&Key::Down) as i32) as f32;
                        shootout_aim += Vec2::new(ax, ay) * (dt * 1.6);
                        shootout_aim = Vec2::new(
                            shootout_aim.x.clamp(-1.2, 1.2),
                            shootout_aim.y.clamp(-1.2, 1.2),
                        );
                        if pressed.contains(&Key::J) {
                            shoot_hold = (shoot_hold + dt).min(1.0);
                        } else if shoot_hold > 0.0 {
                            engine.submit_shootout(
                                shootout_aim,
                                (shoot_hold / 0.8).clamp(0.2, 1.0),
                            );
                            shoot_hold = 0.0;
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
                            if pressed.contains(&Key::J) {
                                engine.set_shootout_dive(shootout_dive);
                            }
                        }
                    }
                    if info.waiting_human || info.result.is_some() {
                        shootout_dive = Vec2::ZERO;
                    }
                }
            } else {
            let right = pressed.contains(&Key::D)
                || (!two_player && pressed.contains(&Key::Right));
            let left = pressed.contains(&Key::A)
                || (!two_player && pressed.contains(&Key::Left));
            let up = pressed.contains(&Key::W) || (!two_player && pressed.contains(&Key::Up));
            let down = pressed.contains(&Key::S)
                || (!two_player && pressed.contains(&Key::Down));
            let move_dir = (Vec2::new(
                (right as i32 - left as i32) as f32,
                (up as i32 - down as i32) as f32,
            ) + pad_dir(0))
                .clamp_length(1.0);

            // Remate con carga: mantener la tecla de tiro del perfil y soltar.
            if profile.key_shoot_held(&pressed) {
                shoot_hold = (shoot_hold + dt).min(1.0);
            } else if shoot_hold > 0.0 {
                let power = (shoot_hold / 0.8).clamp(0.15, 1.0);
                let shot_kind = profile.key_shot_kind(&pressed);
                engine.apply_input_slot(
                    0,
                    PlayerInput {
                        shoot: true,
                        shot_power: power,
                        shot_kind,
                        ..Default::default()
                    },
                );
                shoot_hold = 0.0;
            }

            engine.apply_input_slot(
                0,
                PlayerInput {
                    move_dir,
                    sprint: pressed.contains(&Key::Shift) || pad_sprint(0),
                    ..Default::default()
                },
            );

            if two_player {
                let move_dir2 = (Vec2::new(
                    (pressed.contains(&Key::Right) as i32
                        - pressed.contains(&Key::Left) as i32) as f32,
                    (pressed.contains(&Key::Up) as i32
                        - pressed.contains(&Key::Down) as i32) as f32,
                ) + pad_dir(1))
                    .clamp_length(1.0);
                // Remate del jugador 2 con carga.
                if pressed.contains(&Key::Num1) {
                    shoot_hold2 = (shoot_hold2 + dt).min(1.0);
                } else if shoot_hold2 > 0.0 {
                    engine.apply_input_slot(
                        1,
                        PlayerInput {
                            shoot: true,
                            shot_power: (shoot_hold2 / 0.8).clamp(0.15, 1.0),
                            ..Default::default()
                        },
                    );
                    shoot_hold2 = 0.0;
                }
                engine.apply_input_slot(
                    1,
                    PlayerInput {
                        move_dir: move_dir2,
                        sprint: pressed.contains(&Key::Num4) || pad_sprint(1),
                        ..Default::default()
                    },
                );
            }

            // Acciones del gamepad según el perfil activo.
            for slot in 0..2 {
                let Some(pad) = pads[slot].as_ref() else {
                    continue;
                };
                let previous = pad_states[slot];
                let now = PadState::from_gamepad(pad);
                let actions = profile.pad_actions(now, previous);
                let mut action = PlayerInput::default();
                if actions.pass {
                    action.pass = true;
                }
                if actions.through {
                    action.through = true;
                }
                if actions.tackle {
                    action.tackle = true;
                }
                if actions.switch {
                    action.switch = true;
                }
                if actions.skill {
                    action.skill = true;
                }
                if action != PlayerInput::default() {
                    engine.apply_input_slot(slot, action);
                }
                if profile.pad_shoot_held(now) {
                    pad_shoot_hold[slot] = (pad_shoot_hold[slot] + dt).min(1.0);
                } else if pad_shoot_hold[slot] > 0.0 {
                    engine.apply_input_slot(
                        slot,
                        PlayerInput {
                            shoot: true,
                            shot_power: (pad_shoot_hold[slot] / 0.8).clamp(0.15, 1.0),
                            shot_kind: profile.pad_shot_kind(now),
                            ..Default::default()
                        },
                    );
                    pad_shoot_hold[slot] = 0.0;
                }
                // `Back` rota el perfil de control durante el partido.
                if slot == 0 && now.buttons.back && !previous.buttons.back {
                    profile = profile.next();
                    banner = Some((format!("Perfil de control: {}", profile.label()), 1.6));
                }
                pad_states[slot] = now;
            }

            }
            engine.step(dt);
            // Polvo de las barridas en curso.
            for team in engine.teams.iter() {
                for player in team.players.iter() {
                    if player.on_pitch && !player.sent_off && player.slide_timer > 0.0
                        && dust.len() < 32 {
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
                match &event.kind {
                    MatchEventKind::Kickoff { .. } | MatchEventKind::HalfTime => {
                        audio.play(Sound::Whistle)
                    }
                    MatchEventKind::FullTime => audio.play(Sound::FinalWhistle),
                    MatchEventKind::Goal { team, scorer, .. } => {
                        audio.play(Sound::Goal);
                        audio.play(Sound::GoalHorn);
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
                            home_color,
                            away_color,
                            &mut celebration,
                            &mut pending_replay,
                            &history,
                        );
                    }
                    MatchEventKind::PenaltyGoal { team } => {
                        audio.play(Sound::Goal);
                        audio.play(Sound::GoalHorn);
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
                            home_color,
                            away_color,
                            &mut celebration,
                            &mut pending_replay,
                            &history,
                        );
                    }
                    MatchEventKind::Save { .. } | MatchEventKind::PenaltyMiss { .. } => {
                        audio.play(Sound::Save);
                        audio.set_crowd_mood(CrowdMood::Attack);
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
                        mood_timer = mood_timer.max(1.2);
                    }
                    MatchEventKind::Woodwork { .. } => {
                        audio.play(Sound::Woodwork);
                        audio.set_crowd_mood(CrowdMood::Attack);
                        mood_timer = mood_timer.max(1.5);
                    }
                    MatchEventKind::PenaltyAwarded { .. } => {
                        audio.play(Sound::PenaltyWhistle);
                        audio.set_crowd_mood(CrowdMood::Attack);
                        audio.react_crowd(CrowdReaction::Murmur);
                        mood_timer = mood_timer.max(2.0);
                    }
                    _ => {}
                }
                if let Some((description, important)) = describe_event(&engine, &event.kind) {
                    if important {
                        banner = Some((description.clone(), 2.8));
                    }
                    feed.push((description, 0.0));
                }
            }
            event_index = engine.events().len();
            mood_timer = (mood_timer - dt).max(0.0);
            if mood_timer <= 0.0 {
                let attacking =
                    engine.ball.pos.x < 35.0 || engine.ball.pos.x > 70.0;
                audio.set_crowd_mood(if attacking {
                    CrowdMood::Attack
                } else {
                    CrowdMood::Calm
                });
            }
            if feed.len() > 10 {
                let excess = feed.len() - 10;
                feed.drain(0..excess);
            }
        } else {
            last = Instant::now();
        }
        visual_time += 0.016;

        // Envejecer feed y cartel.
        let frame_dt = 0.016;
        for entry in feed.iter_mut() {
            entry.1 += frame_dt;
        }
        feed.retain(|(_, age)| *age < 9.0);
        if let Some((_, remaining)) = banner.as_mut() {
            *remaining -= frame_dt;
            if *remaining <= 0.0 {
                banner = None;
            }
        }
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
                &home_name,
                &away_name,
                home_color,
                away_color,
                home_gk,
                away_gk,
                shootout_aim,
                shootout_dive,
                engine.human_team(),
                if collect_gpu {
                    Some(&mut gpu_meshes)
                } else {
                    None
                },
            );
        } else if let Some(state) = &replay {
            if let Some(frame) = state.frames.get(state.index) {
                render_replay(
                    fb,
                    frame,
                    &home_name,
                    &away_name,
                    home_color,
                    away_color,
                    home_gk,
                    away_gk,
                    &engine,
                    camera_mode,
                    world.settings.camera_height,
                    visual_time,
                );
            }
        } else {
            let trail: Vec<Vec2> = history
                .iter()
                .rev()
                .skip(1)
                .take(8)
                .rev()
                .map(|frame| frame.ball)
                .collect();
            render_match(
                fb,
                &engine,
                &home_name,
                &away_name,
                home_color,
                away_color,
                home_gk,
                away_gk,
                camera_mode,
                world.settings.camera_height,
                view_focus,
                profile,
                visual_time,
                &trail,
                if collect_gpu {
                    Some(&mut gpu_meshes)
                } else {
                    None
                },
            );
            // Polvo de las barridas encima de la cancha.
            if !dust.is_empty() {
                let camera = match_camera(camera_mode, view_focus, world.settings.camera_height);
                for (origin, direction, age) in &dust {
                    let amount = (1.0 - age / 0.6).clamp(0.0, 1.0);
                    rb_render::draw_grass_dust(
                        fb, &camera, *origin, *direction, amount, *age,
                    );
                }
            }
        }

        if let Some((kind, age)) = card_overlay {
            let camera = match_camera(camera_mode, view_focus, world.settings.camera_height);
            let progress = (age / 1.5).clamp(0.0, 1.0);
            let color = if kind == 0 {
                Color::rgb(250, 210, 40)
            } else {
                Color::rgb(230, 60, 50)
            };
            rb_render::draw_card(fb, &camera, engine.referee_position().0, color, progress);
        }

        // Cartel de gol/tarjeta y feed de eventos.
        if let Some((text_value, _)) = &banner {
            let scale = 3;
            let tw = text::text_width(text_value, scale);
            let bx = (fb.width() as i32 - tw) / 2;
            let by = 108;
            fb.fill_rounded_rect(
                bx - 18,
                by - 10,
                tw + 36,
                text::text_height(scale) + 20,
                8,
                Color::rgb(8, 14, 18),
            );
            text::draw_text(fb, bx, by, text_value, Color::rgb(255, 220, 60), scale);
        }
        let mut feed_y = fb.height() as i32 - 48;
        for (text_value, age) in feed.iter().rev().take(5) {
            let fade = (1.0 - (age / 9.0)).clamp(0.0, 1.0);
            let color = Color::rgb(40, 70, 55).lerp(Color::rgb(235, 244, 240), fade);
            text::draw_text(fb, 16, feed_y, text_value, color, 1);
            feed_y -= 14;
        }

        // Barras de potencia de remate (jugador 1 y 2).
        if pause.is_none() {
            let bars = [
                (shoot_hold, Color::rgb(255, 220, 40)),
                (shoot_hold2, Color::rgb(80, 190, 255)),
            ];
            for (index, (hold, tint)) in bars.iter().enumerate() {
                if *hold <= 0.0 {
                    continue;
                }
                let width = 320;
                let height = 16;
                let x = (fb.width() as i32 - width) / 2;
                let y = fb.height() as i32 - 64 - index as i32 * 24;
                fb.fill_rounded_rect(x, y, width, height, 4, Color::rgb(20, 24, 28));
                let fill = (*hold / 0.8).clamp(0.0, 1.0);
                let color = Color::rgb(20, 20, 20).lerp(*tint, 0.35 + fill * 0.65);
                fb.fill_rect(
                    x + 3,
                    y + 3,
                    ((width - 6) as f32 * fill) as i32,
                    height - 6,
                    color,
                );
            }
        }

        if let Some(current) = &celebration {
            draw_goal_celebration(
                fb,
                &current.team_name,
                current.color,
                &current.scorer,
                current.minute,
                &theme,
            );
            // Flash de gol al entrar el festejo.
            rb_render::draw_goal_flash(fb, 2.2 - current.timer, 0.45, Color::WHITE);
        }

        if let Some(menu) = &pause {
            draw_pause_menu(fb, &engine, menu, &theme, profile);
        } else if engine.finished() {
            draw_match_summary(
                fb,
                &engine,
                &home_name,
                &away_name,
                home_color,
                away_color,
                &theme,
            );
        }

        if collect_gpu && !gpu_meshes.is_empty() {
            window.present_scene(fb, &gpu_meshes);
        } else {
            window.present(fb);
        }
        std::thread::sleep(Duration::from_millis(16));
    };

    audio.stop_crowd();
    audio.set_weather_ambience(None);
    Ok(final_score)
}

/// Un frame guardado para la repetición de un gol.
#[derive(Debug, Clone)]
struct ReplayFrame {
    ball: Vec2,
    ball_height: f32,
    ball_rotation: f32,
    /// (equipo, dorsal, posición, es arquero, orientación, velocidad)
    players: Vec<(usize, u8, Vec2, bool, Vec2, f32)>,
}

#[derive(Debug, Clone)]
struct ReplayState {
    frames: Vec<ReplayFrame>,
    index: usize,
    timer: f32,
}

/// Festejo de gol antes de la repetición.
#[derive(Debug, Clone)]
struct Celebration {
    team_name: String,
    color: Color,
    scorer: String,
    minute: f32,
    timer: f32,
}

/// Prepara el festejo y la repetición de un gol.
#[allow(clippy::too_many_arguments)]
fn start_celebration(
    engine: &MatchEngine,
    team: TeamId,
    scorer: Option<&PlayerId>,
    minute: f32,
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
    let scorer_name = scorer
        .and_then(|id| {
            engine
                .teams
                .iter()
                .flat_map(|t| t.players.iter())
                .find(|p| p.player_id == *id)
        })
        .map(|p| p.name.clone())
        .unwrap_or_default();
    *celebration = Some(Celebration {
        team_name,
        color,
        scorer: scorer_name,
        minute,
        timer: 2.2,
    });
}

fn capture_frame(engine: &MatchEngine) -> ReplayFrame {    let mut players = Vec::with_capacity(22);
    for (team_index, team) in engine.teams.iter().enumerate() {
        for player in team.players.iter() {
            if player.on_pitch && !player.sent_off {
                players.push((
                    team_index,
                    player.number,
                    player.pos,
                    player.is_goalkeeper(),
                    player.facing,
                    (player.vel.length() / 8.0).clamp(0.0, 1.0),
                ));
            }
        }
    }
    ReplayFrame {
        ball: engine.ball.pos,
        ball_height: engine.ball.height,
        ball_rotation: engine.ball.rotation,
        players,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_replay(
    fb: &mut Framebuffer,
    frame: &ReplayFrame,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
    home_gk: Color,
    away_gk: Color,
    engine: &MatchEngine,
    camera_mode: CameraMode,
    camera_height: f32,
    time: f32,
) {
    fb.clear(Color::rgb(18, 70, 34));
    let camera = match_camera(camera_mode, frame.ball, camera_height);
    draw_match_view_at(fb, &camera, &StadiumStyle::default(), time);

    let sprites: Vec<PlayerSprite> = frame
        .players
        .iter()
        .map(|(team, number, pos, goalkeeper, facing, speed)| {
            let color = match (team, goalkeeper) {
                (0, true) => home_gk,
                (0, false) => home_color,
                (_, true) => away_gk,
                (_, false) => away_color,
            };
            let stride = ((time * 9.0 + *number as f32).sin().abs()) * speed;
            PlayerSprite::new(*pos, *number, color)
                .with_facing(*facing)
                .with_stride(stride)
        })
        .collect();
    draw_players(fb, &camera, &sprites);
    draw_ball(
        fb,
        &camera,
        &BallSprite::new(frame.ball, frame.ball_height).with_rotation(frame.ball_rotation),
    );
    draw_weather(fb, engine.weather(), &WeatherStyle::default(), time);

    // Post-proceso de la escena (antes del HUD para no tocar texto ni paneles).
    apply_post(fb, &PostStyle::default());

    let mut hud = HudState::new(home_name.to_string(), away_name.to_string());
    hud.home_color = home_color;
    hud.away_color = away_color;
    hud.home_score = engine.teams[0].score;
    hud.away_score = engine.teams[1].score;
    hud.clock_seconds = engine.clock.elapsed as u32;
    hud.half = engine.clock.half;
    draw_hud(fb, &hud, &sprites, Some(frame.ball));

    text::draw_text(fb, 16, 22, "REPETICIÓN", Color::rgb(255, 230, 60), 2);
    text::draw_text(
        fb,
        16,
        fb.height() as i32 - 19,
        "Enter para continuar",
        Color::rgb(230, 240, 235),
        1,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_match_intro(
    fb: &mut Framebuffer,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
    home_formation: &str,
    away_formation: &str,
    theme: &Theme,
) {
    draw_background(fb, theme);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let band_y = height / 2 - 100;
    fb.fill_rect(0, band_y, width, 200, Color::rgb(12, 26, 22));
    fb.fill_rect(0, band_y, width, 4, theme.accent);
    fb.fill_rect(0, band_y + 196, width, 4, theme.accent);

    let big = 4;
    let mid = 3;
    let vs = "VS";
    let vs_w = text::text_width(vs, mid);
    text::draw_text(
        fb,
        width / 2 - vs_w / 2,
        height / 2 - text::text_height(mid) / 2,
        vs,
        theme.dim,
        mid,
    );

    let max_name = width / 3;
    let home = text::truncate(&home_name.to_uppercase(), max_name, big);
    let away = text::truncate(&away_name.to_uppercase(), max_name, big);
    let home_w = text::text_width(&home, big);
    let away_w = text::text_width(&away, big);
    text::draw_text(
        fb,
        width / 4 - home_w / 2,
        height / 2 - text::text_height(big) - 8,
        &home,
        theme.text,
        big,
    );
    text::draw_text(
        fb,
        width * 3 / 4 - away_w / 2,
        height / 2 - text::text_height(big) - 8,
        &away,
        theme.text,
        big,
    );

    fb.fill_rounded_rect(
        width / 4 - 80,
        height / 2 + 8,
        160,
        8,
        3,
        home_color,
    );
    fb.fill_rounded_rect(
        width * 3 / 4 - 80,
        height / 2 + 8,
        160,
        8,
        3,
        away_color,
    );
    text::draw_text(
        fb,
        width / 4 - text::text_width(home_formation, 2) / 2,
        height / 2 + 24,
        home_formation,
        theme.dim,
        2,
    );
    text::draw_text(
        fb,
        width * 3 / 4 - text::text_width(away_formation, 2) / 2,
        height / 2 + 24,
        away_formation,
        theme.dim,
        2,
    );

    let hint = "Enter para comenzar";
    text::draw_text(
        fb,
        width / 2 - text::text_width(hint, 2) / 2,
        band_y + 240,
        hint,
        theme.accent,
        2,
    );
}

fn draw_goal_celebration(
    fb: &mut Framebuffer,
    team_name: &str,
    color: Color,
    scorer: &str,
    minute: f32,
    theme: &Theme,
) {
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    for y in 0..height {
        let t = y as f32 / height.max(1) as f32;
        fb.fill_rect(0, y, width, 1, color.shade(0.30).lerp(Color::rgb(4, 8, 6), t));
    }
    let title = "¡GOL!";
    let title_scale = 8;
    let title_w = text::text_width(title, title_scale);
    text::draw_text(
        fb,
        width / 2 - title_w / 2,
        height / 2 - 120,
        title,
        Color::rgb(255, 230, 60),
        title_scale,
    );
    let team = text::truncate(&team_name.to_uppercase(), width - 80, 4);
    text::draw_text(
        fb,
        width / 2 - text::text_width(&team, 4) / 2,
        height / 2 + 10,
        &team,
        theme.text,
        4,
    );
    if !scorer.is_empty() {
        text::draw_text(
            fb,
            width / 2 - text::text_width(scorer, 3) / 2,
            height / 2 + 70,
            scorer,
            theme.accent,
            3,
        );
    }
    let minute_text = format!("{:.0}'", minute);
    text::draw_text(
        fb,
        width / 2 - text::text_width(&minute_text, 3) / 2,
        height / 2 + 120,
        &minute_text,
        theme.dim,
        3,
    );
}

fn draw_match_summary(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
    theme: &Theme,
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
        panel_y + 22,
        title,
        theme.accent,
        4,
    );

    let score = format!("{}  {} - {}  {}", home_name, engine.teams[0].score, engine.teams[1].score, away_name);
    let score = text::truncate(&score, panel_w - 60, 3);
    text::draw_text(
        fb,
        panel_x + (panel_w - text::text_width(&score, 3)) / 2,
        panel_y + 74,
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
            panel_x + (panel_w - text::text_width(&line, 2)) / 2,
            panel_y + 104,
            &line,
            theme.accent,
            2,
        );
    }

    rb_render::draw_team_crest(fb, panel_x + 40, panel_y + 58, 56, home_name, home_color, Color::WHITE);
    rb_render::draw_team_crest(fb, panel_x + panel_w - 96, panel_y + 58, 56, away_name, away_color, Color::WHITE);
    fb.fill_rect(panel_x + 40, panel_y + 116, panel_w - 80, 3, home_color);
    fb.fill_rect(panel_x + 40, panel_y + 119, panel_w - 80, 3, away_color);

    let stats = engine.stats();
    let possession = stats.possession_percent();
    let rows: Vec<(&str, String)> = vec![
        ("Posesión", format!("{:.0}%  /  {:.0}%", possession[0], possession[1])),
        ("Tiros", format!("{}  /  {}", stats.shots[0], stats.shots[1])),
        ("Al arco", format!("{}  /  {}", stats.shots_on_target[0], stats.shots_on_target[1])),
        ("Faltas", format!("{}  /  {}", stats.fouls[0], stats.fouls[1])),
        ("Lesiones", format!("{}  /  {}", stats.injuries[0], stats.injuries[1])),
        ("Córners", format!("{}  /  {}", stats.corners[0], stats.corners[1])),
        (
            "Tarjetas",
            format!(
                "{}  /  {}",
                stats.yellow_cards[0] + stats.red_cards[0],
                stats.yellow_cards[1] + stats.red_cards[1]
            ),
        ),
        (
            "Cambios",
            format!("{}  /  {}", engine.teams[0].subs_used, engine.teams[1].subs_used),
        ),
    ];
    let mut y = panel_y + 150;
    for (label, value) in rows {
        text::draw_text(fb, panel_x + 60, y, label, theme.dim, 2);
        let value_w = text::text_width(&value, 2);
        text::draw_text(fb, panel_x + panel_w - 60 - value_w, y, &value, theme.text, 2);
        y += 38;
    }

    // Mejor jugador de cada equipo.
    y += 2;
    let ratings = engine.player_ratings();
    for (team_index, team) in engine.teams.iter().enumerate() {
        let best = ratings
            .iter()
            .filter(|rating| rating.team == team.team_id)
            .max_by(|a, b| {
                a.rating
                    .partial_cmp(&b.rating)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some(best) = best {
            let line = format!(
                "MVP {}: #{} {} · {:.1} · {} goles · {} asist.",
                if team_index == 0 { "local" } else { "visitante" },
                best.number,
                best.name,
                best.rating,
                best.goals,
                best.assists
            );
            text::draw_text(fb, panel_x + 60, y, &line, theme.accent, 2);
            y += 28;
        }
    }

    // Goles del partido.
    y += 6;
    for event in engine.events() {
        if let rb_sim::MatchEventKind::Goal { team, scorer, own_goal } = &event.kind {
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
            let team_label = engine
                .teams
                .iter()
                .find(|t| t.team_id == *team)
                .map(|t| t.short_name.clone())
                .unwrap_or_default();
            let suffix = if *own_goal { " (e/p)" } else { "" };
            let line = format!("{:.0}'  {}  {}{}", event.minute, team_label, name, suffix);
            text::draw_text(fb, panel_x + 60, y, &line, theme.text, 1);
            y += 16;
        }
    }
    let hint = "Enter para salir";
    text::draw_text(
        fb,
        panel_x + (panel_w - text::text_width(hint, 2)) / 2,
        panel_y + panel_h - 40,
        hint,
        theme.accent,
        2,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_shootout(
    fb: &mut Framebuffer,
    info: &rb_sim::ShootoutInfo,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
    home_gk: Color,
    away_gk: Color,
    aim: Vec2,
    dive: Vec2,
    human_team: Option<usize>,
    mut gpu_meshes: Option<&mut Vec<rb_render::gpu::GpuVertex>>,
) {
    fb.clear(Color::rgb(18, 70, 34));
    let camera = Camera::new(
        rb_render::Vec3::new(94.0, -18.0, 9.0),
        rb_render::Vec3::new(103.0, 34.0, 1.5),
        50f32.to_radians(),
    );
    draw_match_view_at(fb, &camera, &StadiumStyle::default(), 0.0);

    let shooting_team = info.team_turn;
    let shooter_kit = if shooting_team == 0 {
        home_color
    } else {
        away_color
    };
    let keeper_kit = if shooting_team == 0 {
        away_gk
    } else {
        home_gk
    };
    let shooter = PlayerSprite::new(Vec2::new(94.0, 34.0), 10, shooter_kit)
        .with_facing(Vec2::new(1.0, 0.0));
    let keeper = PlayerSprite::new(Vec2::new(104.3, 34.0 + dive.y * 1.6), 1, keeper_kit)
        .with_facing(Vec2::new(-1.0, 0.0))
        .with_stride(0.3)
        .with_kick(if dive.length_sq() > 0.1 { 1.0 } else { 0.0 });
    // Jugadores 3D en la tanda.
    let mut depth3d = rb_render::DepthBuffer::new(fb.width(), fb.height());
    let lighting3d = rb_render::Lighting::default();
    let viewport3d = (fb.width() as u32, fb.height() as u32);
    // Con GPU activa se emiten vértices; si no, se dibuja por software.
    macro_rules! emit_mesh {
        ($mesh:expr, $transform:expr) => {
            match gpu_meshes.as_deref_mut() {
                Some(out) => out.extend(rb_render::gpu::mesh_to_gpu_vertices(
                    $mesh,
                    $transform,
                    &camera,
                    viewport3d,
                    &lighting3d,
                )),
                None => {
                    rb_render::draw_mesh(
                        fb,
                        &mut depth3d,
                        &camera,
                        $mesh,
                        $transform,
                        &lighting3d,
                    );
                }
            }
        };
    }
    for sprite in [shooter, keeper] {
        let pose = rb_render::PlayerPose {
            stride: sprite.stride,
            kick: sprite.kick,
            lift: sprite.lift,
            dive: sprite.dive,
            lean: sprite.lean,
            arm_raise: sprite.arm_raise,
        };
        let mesh = rb_render::model3d::player_mesh(&pose, sprite.kit, rb_render::DEFAULT_SKIN_TONE);
        let yaw = sprite.facing.y.atan2(sprite.facing.x);
        let transform = rb_render::Transform3::new(
            rb_render::Vec3::new(sprite.position.x, sprite.position.y, 0.0),
            yaw,
            1.0,
        );
        emit_mesh!(&mesh, &transform);
    }
    draw_ball(
        fb,
        &camera,
        &BallSprite::new(Vec2::new(94.6, 34.0), 0.0),
    );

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

    // Post-proceso de la escena, antes del marcador en texto.
    apply_post(fb, &PostStyle::default());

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
    let human_defending = human_team.map(|team| team != info.team_turn).unwrap_or(false);
    let instruction = match info.result {
        Some(rb_sim::ShootoutResult::Goal) => "¡GOL!",
        Some(rb_sim::ShootoutResult::Saved) => "¡Atajada!",
        Some(rb_sim::ShootoutResult::Missed) => "Afuera.",
        None if info.waiting_human => "WASD apuntar · J cargar y soltar para patear",
        None if human_defending => "Arquero: A/D elegir palo · W centrar · J volar",
        None => "Penal del rival...",
    };
    text::draw_text(fb, 20, 72, instruction, Color::rgb(255, 230, 60), 2);
}

fn render_match(
    fb: &mut Framebuffer,
    engine: &MatchEngine,
    home_name: &str,
    away_name: &str,
    home_color: Color,
    away_color: Color,
    home_gk: Color,
    away_gk: Color,
    camera_mode: CameraMode,
    camera_height: f32,
    view_focus: Vec2,
    profile: ControlProfile,
    time: f32,
    trail: &[Vec2],
    mut gpu_meshes: Option<&mut Vec<rb_render::gpu::GpuVertex>>,
) {
    fb.clear(Color::rgb(18, 70, 34));
    // En pelota parada, encuadre dedicado (se mezcla con la cámara normal).
    let camera = match engine.set_piece_kind() {
        Some(kind) => {
            let base = match_camera(camera_mode, view_focus, camera_height);
            let close = Camera::set_piece(engine.ball.pos, set_piece_kind(kind));
            base.lerp(&close, 0.85)
        }
        None => match_camera(camera_mode, view_focus, camera_height),
    };
    let weather = engine.weather();
    draw_match_view_full(
        fb,
        &camera,
        &StadiumStyle::default(),
        &rb_render::surface_for_weather(weather),
        weather,
        &WeatherStyle::default(),
        time,
        Some(engine.referee_position()),
    );

    let mut sprites = Vec::with_capacity(22);
    for t in 0..2 {
        let kit = if t == 0 { home_color } else { away_color };
        let gk_kit = if t == 0 { home_gk } else { away_gk };
        for player in engine.teams[t].players.iter() {
            if player.on_pitch && !player.sent_off {
                let color = if player.is_goalkeeper() { gk_kit } else { kit };
                let speed = (player.vel.length() / 8.0).clamp(0.0, 1.0);
                let stride =
                    ((time * 9.0 + player.number as f32).sin().abs()) * speed;
                let dive_amount = (player.dive_timer / 0.4).clamp(0.0, 1.0);
                let dive_side = if engine.ball.pos.y >= player.pos.y { 1.0 } else { -1.0 };
                // Barrida: se reutiliza la estirada lateral del sprite.
                let slide_amount = (player.slide_timer / 0.6).clamp(0.0, 1.0);
                let dive = if slide_amount > 0.0 {
                    player.slide_dir.y.signum() * slide_amount
                } else {
                    dive_side * dive_amount
                };
                let lean = (player.vel.dot(player.facing.perp()) / 8.0).clamp(-1.0, 1.0);
                sprites.push(
                    PlayerSprite::new(player.pos, player.number, color)
                        .with_facing(player.facing)
                        .with_stride(stride)
                        .with_kick((player.kick_timer / 0.3).clamp(0.0, 1.0))
                        .with_lift((player.jump_timer / 0.35).clamp(0.0, 1.0))
                        .with_lean(lean)
                        .with_dive(dive),
                );
            }
        }
    }
    // Jugadores en 3D: mallas low-poly con z-buffer sobre la cancha.
    let mut depth3d = rb_render::DepthBuffer::new(fb.width(), fb.height());
    let lighting3d = rb_render::Lighting::default();
    let viewport3d = (fb.width() as u32, fb.height() as u32);
    // Con GPU activa se emiten vértices para el pipeline 3D; si no, se dibuja
    // por software en el framebuffer con el mismo z-buffer.
    macro_rules! emit_mesh {
        ($mesh:expr, $transform:expr) => {
            match gpu_meshes.as_deref_mut() {
                Some(out) => out.extend(rb_render::gpu::mesh_to_gpu_vertices(
                    $mesh,
                    $transform,
                    &camera,
                    viewport3d,
                    &lighting3d,
                )),
                None => {
                    rb_render::draw_mesh(
                        fb,
                        &mut depth3d,
                        &camera,
                        $mesh,
                        $transform,
                        &lighting3d,
                    );
                }
            }
        };
    }
    for sprite in &sprites {
        let pose = rb_render::PlayerPose {
            stride: sprite.stride,
            kick: sprite.kick,
            lift: sprite.lift,
            dive: sprite.dive,
            lean: sprite.lean,
            arm_raise: sprite.arm_raise,
        };
        let skin = match sprite.number % 4 {
            0 => Color::rgb(214, 164, 124),
            1 => Color::rgb(160, 110, 74),
            2 => Color::rgb(110, 72, 46),
            _ => Color::rgb(240, 200, 170),
        };
        let mesh = rb_render::model3d::player_mesh(&pose, sprite.kit, skin);
        let yaw = sprite.facing.y.atan2(sprite.facing.x);
        let transform = rb_render::Transform3::new(
            rb_render::Vec3::new(sprite.position.x, sprite.position.y, 0.0),
            yaw,
            1.0,
        );
        // Sombra proyectada según la dirección de la luz del estadio, con la
        // misma iluminación que sombrea la malla 3D.
        rb_render::draw_projected_shadow(
            fb,
            &camera,
            sprite.position,
            PLAYER_HEIGHT * 0.9 * (1.0 + sprite.lift * 0.8),
            0.42,
            &lighting3d,
        );
        emit_mesh!(&mesh, &transform);
    }
    // Arcos y banderines en 3D sobre las líneas de fondo y esquinas.
    let goal_frame = goal_frame_mesh();
    let goal_y = PITCH_WIDTH / 2.0;
    let yaw = std::f32::consts::FRAC_PI_2;
    for gx in [0.0, PITCH_LENGTH] {
        let transform = rb_render::Transform3::new(
            rb_render::Vec3::new(gx, goal_y, 0.0),
            yaw,
            1.0,
        );
        emit_mesh!(&goal_frame, &transform);
    }
    // Red de los arcos en 3D.
    let goal_net = goal_net_mesh();
    for gx in [0.0, PITCH_LENGTH] {
        let transform = rb_render::Transform3::new(
            rb_render::Vec3::new(gx, goal_y, 0.0),
            yaw,
            1.0,
        );
        emit_mesh!(&goal_net, &transform);
    }
    let corner_flag = corner_flag_mesh();
    for (cx, cy) in [(0.0, 0.0), (PITCH_LENGTH, 0.0), (0.0, PITCH_WIDTH), (PITCH_LENGTH, PITCH_WIDTH)] {
        let transform = rb_render::Transform3::at(rb_render::Vec3::new(cx, cy, 0.0));
        emit_mesh!(&corner_flag, &transform);
    }
    draw_ball_trail(fb, &camera, trail, &BallTrailStyle::default());
    // Balón como esfera 3D en el mismo z-buffer que los jugadores.
    if let Some(projected) =
        camera.project(engine.ball.pos, (fb.width() as u32, fb.height() as u32))
    {
        let radius = 0.11f32.max(3.0 / projected.scale.max(1.0));
        let ball_mesh = rb_render::model3d::ball_mesh(radius);
        let transform = rb_render::Transform3::at(rb_render::Vec3::new(
            engine.ball.pos.x,
            engine.ball.pos.y,
            radius + engine.ball.height,
        ));
        emit_mesh!(&ball_mesh, &transform);
        // Sombra proyectada del balón según la luz del estadio.
        rb_render::draw_projected_shadow(
            fb,
            &camera,
            engine.ball.pos,
            engine.ball.height + radius,
            0.12,
            &lighting3d,
        );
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

    // Anillos de los jugadores controlados (P1 amarillo, P2 celeste).
    for slot in 0..2 {
        let (Some(team), Some(index)) = (
            engine.human_team_slot(slot),
            engine.controlled_index_slot(slot),
        ) else {
            continue;
        };
        let player = &engine.teams[team].players[index];
        if let Some(projected) =
            camera.project(player.pos, (fb.width() as u32, fb.height() as u32))
        {
            let radius = (1.1 * projected.scale).clamp(6.0, 32.0) as i32;
            let color = if slot == 0 {
                Color::rgb(255, 220, 40)
            } else {
                Color::rgb(80, 190, 255)
            };
            fb.draw_circle(projected.x as i32, projected.y as i32, radius, color);
            let name = &player.short_name;
            let name_w = text::text_width(name, 1);
            text::draw_text(
                fb,
                projected.x as i32 - name_w / 2,
                projected.y as i32 - radius - 12,
                name,
                color,
                1,
            );
        }
    }

    // Flecha de apuntado en tiros libres, córners y penales.
    if let Some((origin, aim, _timer)) = engine.set_piece_state() {
        let viewport = (fb.width() as u32, fb.height() as u32);
        let target = origin + aim.normalized_or(Vec2::X) * 18.0;
        if let (Some(from), Some(to)) = (
            camera.project(origin, viewport),
            camera.project(target, viewport),
        ) {
            let color = Color::rgb(255, 230, 60);
            for offset in -1..=1 {
                fb.draw_line(
                    from.x as i32 + offset,
                    from.y as i32,
                    to.x as i32 + offset,
                    to.y as i32,
                    color,
                );
            }
            fb.fill_circle(to.x as i32, to.y as i32, 7, color);
            fb.draw_circle(to.x as i32, to.y as i32, 7, Color::rgb(24, 20, 10));
        }
    }

    let mut hud = HudState::new(home_name.to_string(), away_name.to_string());
    hud.home_color = home_color;
    hud.away_color = away_color;
    hud.home_score = engine.teams[0].score;
    hud.away_score = engine.teams[1].score;
    hud.clock_seconds = engine.clock.elapsed as u32;
    hud.half = engine.clock.half;
    hud.stoppage_seconds = engine.stoppage_seconds().max(0.0) as u32;
    hud.attack_direction = if engine.teams[0].attacking_dir > 0.0 { 1 } else { -1 };
    // Post-proceso de la escena, antes del HUD.
    apply_post(fb, &PostStyle::default());
    draw_hud(fb, &hud, &sprites, Some(engine.ball.pos));

    // Ayuda del HUD: mapeo del perfil activo (se rota con P).
    let profile_keys = match profile {
        ControlProfile::Classic => {
            "Espacio pasar · L filtrado · J rematar (mantener; Shift+J bajo, Ctrl+J bombeado) · I gambeta · K quitar · Tab cambiar"
        }
        ControlProfile::Pes => {
            "Espacio pasar · L filtrado · J rematar/quitar (mantener; V raso, B bombeado) · Q gambeta · Tab cambiar"
        }
    };
    let hint = if engine.human_count() > 1 {
        format!(
            "P1: WASD · {profile_keys}  |  P2: flechas · Num0 pasar · Num1 rematar · Num3 quitar · Num5 cambiar · Esc pausa"
        )
    } else if engine.fixed_human_player(0).is_some() {
        format!(
            "Modo jugador: un solo jugador · WASD mover · {profile_keys} · C cámara · P perfil · Esc pausa"
        )
    } else if engine.set_piece_state().is_some() {
        "Set piece: WASD apuntar · Espacio pasar · J rematar (mantener) · P perfil · Esc pausa"
            .to_string()
    } else {
        format!("WASD mover · {profile_keys} · C cámara · P perfil · Esc pausa")
    };
    let hint = format!("[Perfil {}] {hint}", profile.label());
    text::draw_text(
        fb,
        16,
        fb.height() as i32 - 19,
        &hint,
        Color::rgb(230, 240, 235),
        1,
    );
}

/// Texto para el feed del partido y si merece un cartel grande.
fn describe_event(engine: &MatchEngine, kind: &MatchEventKind) -> Option<(String, bool)> {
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
            format!("Cambio: {} por {}", player_name(*in_player), player_name(*out)),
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
        MatchEventKind::Injury {
            player, severe, ..
        } => Some((
            format!(
                "Lesión{}: {}",
                if *severe { " grave" } else { "" },
                player_name(*player)
            ),
            true,
        )),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Editor visual de formación
// ---------------------------------------------------------------------------

/// Abre el editor visual de formación de `team`.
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
    let mut formation = formation_for_editor(&team_data.tactics.formation);
    let mut selected = 0usize;
    let mut pad_buttons = GamepadButtons::NONE;

    loop {
        let kit = world
            .team(team)
            .and_then(|t| Color::from_hex(&t.colors.primary))
            .unwrap_or(theme.accent);
        render_formation_editor(fb, &formation, selected, &team_name, kit, theme);
        window.present(fb);

        let mut save = false;
        let mut cancel = false;
        for event in window.poll_events() {
            match event {
                InputEvent::Close => {
                    window.close();
                    return Ok(false);
                }
                InputEvent::Resize { width, height } => fb.resize(width, height),
                InputEvent::KeyDown(key) => match key {
                    Key::Tab => {
                        selected = (selected + 1) % formation.slots.len();
                        audio.play(Sound::UiMove);
                    }
                    Key::W | Key::Up => shift_formation_slot(&mut formation, selected, 0.0, -0.02),
                    Key::S | Key::Down => shift_formation_slot(&mut formation, selected, 0.0, 0.02),
                    Key::A | Key::Left => shift_formation_slot(&mut formation, selected, -0.02, 0.0),
                    Key::D | Key::Right => shift_formation_slot(&mut formation, selected, 0.02, 0.0),
                    Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 => {
                        let preset_index = match key {
                            Key::Num1 => 0,
                            Key::Num2 => 1,
                            Key::Num3 => 2,
                            Key::Num4 => 3,
                            Key::Num5 => 4,
                            _ => 5,
                        };
                        if apply_formation_preset(&mut formation, &mut selected, preset_index) {
                            audio.play(Sound::UiSelect);
                        }
                    }
                    Key::Enter => save = true,
                    Key::Escape => cancel = true,
                    _ => {}
                },
                _ => {}
            }
        }

        // Gamepad: cruceta mueve el puesto, LB/RB cambia de puesto,
        // A guarda y B cancela.
        if let Some(pad) = window.poll_gamepads()[0] {
            let buttons = pad.buttons;
            let edge = |now: bool, before: bool| now && !before;
            if edge(buttons.right_shoulder, pad_buttons.right_shoulder) {
                selected = (selected + 1) % formation.slots.len();
                audio.play(Sound::UiMove);
            }
            if edge(buttons.left_shoulder, pad_buttons.left_shoulder) {
                selected = if selected == 0 {
                    formation.slots.len() - 1
                } else {
                    selected - 1
                };
                audio.play(Sound::UiMove);
            }
            if edge(buttons.dpad_up, pad_buttons.dpad_up) {
                shift_formation_slot(&mut formation, selected, 0.0, -0.02);
            }
            if edge(buttons.dpad_down, pad_buttons.dpad_down) {
                shift_formation_slot(&mut formation, selected, 0.0, 0.02);
            }
            if edge(buttons.dpad_left, pad_buttons.dpad_left) {
                shift_formation_slot(&mut formation, selected, -0.02, 0.0);
            }
            if edge(buttons.dpad_right, pad_buttons.dpad_right) {
                shift_formation_slot(&mut formation, selected, 0.02, 0.0);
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
            if let Some(team_data) = world.team_mut(team) {
                team_data.tactics.formation = edited_formation(&formation);
            }
            audio.play(Sound::UiSelect);
            return Ok(true);
        }
        if cancel {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Formación lista para editar: si viene incompleta se usa el preset 4-3-3.
fn formation_for_editor(formation: &rb_data::Formation) -> rb_data::Formation {
    if formation.slots.len() >= 11 {
        formation.clone()
    } else {
        rb_data::Formation::preset("4-3-3").unwrap_or_else(|| formation.clone())
    }
}

/// Copia de la formación marcada como editada, sin acumular el sufijo.
fn edited_formation(formation: &rb_data::Formation) -> rb_data::Formation {
    let mut saved = formation.clone();
    let base = saved
        .name
        .trim_end_matches(" (editada)")
        .trim()
        .to_string();
    saved.name = format!("{base} (editada)");
    saved
}

/// Mueve un puesto de la formación dentro de los límites de la cancha.
fn shift_formation_slot(
    formation: &mut rb_data::Formation,
    selected: usize,
    dx: f32,
    dy: f32,
) {
    if let Some(slot) = formation.slots.get_mut(selected) {
        slot.x = (slot.x + dx).clamp(0.02, 0.98);
        slot.y = (slot.y + dy).clamp(0.02, 0.98);
    }
}

/// Reemplaza la formación por el preset `index`. Devuelve `false` si no existe.
fn apply_formation_preset(
    formation: &mut rb_data::Formation,
    selected: &mut usize,
    index: usize,
) -> bool {
    let Some(preset) = rb_data::Formation::preset_names()
        .get(index)
        .and_then(|name| rb_data::Formation::preset(name))
    else {
        return false;
    };
    *formation = preset;
    *selected = (*selected).min(formation.slots.len().saturating_sub(1));
    true
}

fn render_formation_editor(
    fb: &mut Framebuffer,
    formation: &rb_data::Formation,
    selected: usize,
    team_name: &str,
    kit: Color,
    theme: &Theme,
) {
    draw_background(fb, theme);
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let header_y = draw_header(fb, theme, "Editor de formación", team_name, 3);
    let panel_x = 40;
    let panel_y = header_y + 8;
    let panel_w = width - 80;
    let panel_h = height - panel_y - 56;
    draw_panel(fb, theme, panel_x, panel_y, panel_w, panel_h);

    let margin = 40;
    let available_w = panel_w - margin * 2;
    let available_h = panel_h - margin * 2 - 70;
    let pitch_w = available_w.min((available_h as f32 * 105.0 / 68.0) as i32);
    let pitch_h = (pitch_w as f32 * 68.0 / 105.0) as i32;
    let pitch_x = panel_x + (panel_w - pitch_w) / 2;
    let pitch_y = panel_y + margin + 10;
    draw_formation_pitch(fb, pitch_x, pitch_y, pitch_w, pitch_h);

    for (index, slot) in formation.slots.iter().enumerate() {
        let px = pitch_x + (slot.x * pitch_w as f32) as i32;
        let py = pitch_y + (slot.y * pitch_h as f32) as i32;
        let is_selected = index == selected;
        if is_selected {
            fb.draw_circle(px, py, 23, theme.accent);
            fb.draw_circle(px, py, 22, theme.accent);
        }
        fb.fill_circle(px, py, 17, if is_selected { theme.accent } else { kit });
        fb.draw_circle(px, py, 17, Color::rgb(16, 16, 16));
        let label = slot.position.short();
        let label_w = text::text_width(label, 1);
        text::draw_text(
            fb,
            px - label_w / 2,
            py - 3,
            label,
            if is_selected {
                Color::BLACK
            } else {
                Color::WHITE
            },
            1,
        );
    }

    if let Some(slot) = formation.slots.get(selected) {
        let info = format!(
            "{} · x {:.2} · y {:.2} · puesto {} de {}",
            slot.position.short(),
            slot.x,
            slot.y,
            selected + 1,
            formation.slots.len()
        );
        text::draw_text(fb, panel_x + 24, panel_y + panel_h - 66, &info, theme.text, 2);
    }
    text::draw_text(
        fb,
        panel_x + 24,
        panel_y + panel_h - 40,
        "WASD/flechas mover · Tab puesto · 1-6 preset · Enter guardar · Esc cancelar · pad: cruceta, LB/RB, A/B",
        theme.dim,
        1,
    );
    draw_footer(fb, theme, "Enter guardar · Esc cancelar · A/B con gamepad", 1);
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
    state.message = Some(Message::ok(format!(
        "Entrenamiento {}: {} puntos",
        engine.drill.label(),
        engine.score
    )));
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
                InputEvent::Resize { width, height } => fb.resize(width, height),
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
        render_training(
            fb,
            &engine,
            player_color,
            gk_color,
            shoot_hold,
            if collect_gpu {
                Some(&mut gpu_meshes)
            } else {
                None
            },
        );

        if engine.finished() {
            draw_overlay(
                fb,
                &Theme::default(),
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
                        InputEvent::Resize { width, height } => fb.resize(width, height),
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

fn render_training(
    fb: &mut Framebuffer,
    engine: &rb_sim::TrainingEngine,
    player_color: Color,
    gk_color: Color,
    shoot_hold: f32,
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
    let camera = Camera::new(
        rb_render::Vec3::new(fx, -9.0, 7.0),
        rb_render::Vec3::new(fx, fy, 0.0),
        34f32.to_radians(),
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
    let main_color = if engine.drill == rb_sim::TrainingDrill::Goalkeeping {
        gk_color
    } else {
        player_color
    };
    sprites.push(
        PlayerSprite::new(engine.player.pos, engine.player.number, main_color)
            .with_facing(engine.player.facing)
            .with_stride((engine.player.vel.length() / 8.0).clamp(0.0, 1.0))
            .with_kick((engine.player.kick_timer / 0.3).clamp(0.0, 1.0))
            .with_lift((engine.player.jump_timer / 0.35).clamp(0.0, 1.0)),
    );
    if let Some(gk) = &engine.goalkeeper {
        sprites.push(
            PlayerSprite::new(gk.pos, gk.number, gk_color)
                .with_facing(gk.facing)
                .with_stride((gk.vel.length() / 8.0).clamp(0.0, 1.0)),
        );
    }
    for defender in &engine.wall {
        sprites.push(PlayerSprite::new(
            defender.pos,
            defender.number,
            Color::rgb(70, 90, 130),
        ));
    }
    // Jugadores 3D también en el entrenamiento.
    let mut depth3d = rb_render::DepthBuffer::new(fb.width(), fb.height());
    let lighting3d = rb_render::Lighting::default();
    let viewport3d = (fb.width() as u32, fb.height() as u32);
    // Con GPU activa se emiten vértices; si no, se dibuja por software.
    macro_rules! emit_mesh {
        ($mesh:expr, $transform:expr) => {
            match gpu_meshes.as_deref_mut() {
                Some(out) => out.extend(rb_render::gpu::mesh_to_gpu_vertices(
                    $mesh,
                    $transform,
                    &camera,
                    viewport3d,
                    &lighting3d,
                )),
                None => {
                    rb_render::draw_mesh(
                        fb,
                        &mut depth3d,
                        &camera,
                        $mesh,
                        $transform,
                        &lighting3d,
                    );
                }
            }
        };
    }
    for sprite in &sprites {
        let pose = rb_render::PlayerPose {
            stride: sprite.stride,
            kick: sprite.kick,
            lift: sprite.lift,
            dive: sprite.dive,
            lean: sprite.lean,
            arm_raise: sprite.arm_raise,
        };
        let mesh = rb_render::model3d::player_mesh(&pose, sprite.kit, rb_render::DEFAULT_SKIN_TONE);
        let yaw = sprite.facing.y.atan2(sprite.facing.x);
        let transform = rb_render::Transform3::new(
            rb_render::Vec3::new(sprite.position.x, sprite.position.y, 0.0),
            yaw,
            1.0,
        );
        emit_mesh!(&mesh, &transform);
    }
    draw_ball(
        fb,
        &camera,
        &BallSprite::new(engine.ball.pos, engine.ball.height)
            .with_rotation(engine.ball.rotation),
    );

    // Post-proceso de la escena, antes del HUD del ejercicio.
    apply_post(fb, &PostStyle::default());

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CameraMode {
    /// Plano general de transmisión, bajo y cercano al césped.
    Broadcast,
    /// Plano cerrado, pegado a la línea de banda.
    Close,
    /// Sigue al jugador controlado.
    FollowPlayer,
    /// Plano ancho que acompaña al balón con seguimiento suave.
    Dynamic,
}

impl CameraMode {
    fn next(self) -> Self {
        match self {
            CameraMode::Broadcast => CameraMode::Close,
            CameraMode::Close => CameraMode::FollowPlayer,
            CameraMode::FollowPlayer => CameraMode::Dynamic,
            CameraMode::Dynamic => CameraMode::Broadcast,
        }
    }

    fn label(self) -> &'static str {
        match self {
            CameraMode::Broadcast => "Transmisión",
            CameraMode::Close => "Cercana",
            CameraMode::FollowPlayer => "Seguir jugador",
            CameraMode::Dynamic => "Dinámica",
        }
    }

    /// Nombre estable en ASCII (para archivos de captura y tests).
    fn slug(self) -> &'static str {
        match self {
            CameraMode::Broadcast => "broadcast",
            CameraMode::Close => "close",
            CameraMode::FollowPlayer => "follow",
            CameraMode::Dynamic => "dynamic",
        }
    }

    /// Todas las cámaras del partido, en el orden del ciclo de la tecla `C`.
    const ALL: [CameraMode; 4] = [
        CameraMode::Broadcast,
        CameraMode::Close,
        CameraMode::FollowPlayer,
        CameraMode::Dynamic,
    ];
}

/// Altura del ojo de cámara en metros para el ajuste del editor.
///
/// El ajuste (6..30, por defecto 20) se comprime a un rango bajo (5..10 m):
/// todas las cámaras del partido quedan a ras del césped, como en PES.
fn camera_height_meters(camera_height: f32) -> f32 {
    (5.0 + (camera_height.clamp(6.0, 30.0) - 10.0) * 0.25).clamp(5.0, 11.0)
}

/// Foco al que apunta cada cámara antes del suavizado.
fn camera_focus(mode: CameraMode, ball: Vec2, controlled: Option<Vec2>) -> Vec2 {
    match mode {
        CameraMode::FollowPlayer => controlled.unwrap_or(ball),
        _ => ball,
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
/// El foco se acota a la cancha (con un margen mínimo) y el objetivo es el
/// propio foco, así el balón queda siempre dentro del cuadro.
fn match_camera(mode: CameraMode, focus: Vec2, camera_height: f32) -> Camera {
    let fx = focus.x.clamp(0.0, PITCH_LENGTH);
    let fy = focus.y.clamp(-2.0, PITCH_WIDTH + 2.0);
    let height = camera_height_meters(camera_height);
    // Desplazamiento lateral: la cámara acompaña al balón hacia su banda sin
    // meterse en la cancha.
    let lateral = (fy - PITCH_WIDTH * 0.5) * 0.35;
    let target = rb_render::Vec3::new(fx, fy, 0.0);
    match mode {
        CameraMode::Broadcast => Camera::new(
            rb_render::Vec3::new(fx, -11.0, height),
            target,
            32f32.to_radians(),
        ),
        CameraMode::Close => Camera::new(
            rb_render::Vec3::new(fx, -6.0, height * 0.70),
            target,
            28f32.to_radians(),
        ),
        CameraMode::FollowPlayer => Camera::new(
            rb_render::Vec3::new(fx, -8.0, height * 0.80),
            target,
            30f32.to_radians(),
        ),
        CameraMode::Dynamic => Camera::new(
            rb_render::Vec3::new(fx, (-12.0 + lateral).clamp(-19.0, -4.0), height * 0.85),
            target,
            36f32.to_radians(),
        ),
    }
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

/// Tamaño de ventana a partir de los ajustes, con mínimos razonables.
fn window_size(settings: &rb_data::GameSettings) -> (u32, u32) {
    (
        settings.resolution_width.clamp(640, 3840),
        settings.resolution_height.clamp(360, 2160),
    )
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
        ("competition".into(), Json::Num(progress.competition.0 as f64)),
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
    std::fs::write(&path, competition_progress_to_json(progress).to_string_pretty())
        .map_err(|error| format!("no se pudo guardar {}: {error}", path.display()))
}

fn load_competition_progress(dir: &std::path::Path, competition: CompetitionId) -> Option<CompetitionProgress> {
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
            &items.iter().map(|item| item.to_string()).collect::<Vec<_>>(),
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
                InputEvent::Resize { width, height } => fb.resize(width, height),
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
    audio.stop_menu_music();
    let rules = competition.rules.clone();
    let save_dir = state.save_dir.clone();
    let fresh_seed = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    };

    let (human, mut season, mut seed) =
        if let Some(saved) = load_competition_progress(&save_dir, competition_id) {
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
                    let mut season =
                        Season::new(state.world.meta.season, SeasonConfig::default());
                    if let Err(error) = season.add_competition(&state.world, competition_id) {
                        state.message = Some(Message::err(error));
                        return Ok(());
                    }
                    (human, season, fresh_seed())
                }
                None => return Ok(()),
            }
        } else {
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
                InputEvent::Resize { width, height } => fb.resize(width, height),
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
                    let score = play_match(
                        window,
                        fb,
                        &state.world,
                        scheduled.home,
                        scheduled.away,
                        &rules,
                        seed,
                        [Some(human_side), None],
                        false,
                        audio,
                    )?;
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
                                message = Some(match season
                                    .record_result(competition_id, index, result)
                                {
                                    Ok(()) => format!("Serie empatada: penales {hp}-{ap}"),
                                    Err(second) => format!("{first}; {second}"),
                                });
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

/// Fila del selector de equipos: un encabezado de grupo o un equipo.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TeamPickRow {
    Heading(String),
    Team(TeamId),
}

impl TeamPickRow {
    fn is_heading(&self) -> bool {
        matches!(self, TeamPickRow::Heading(_))
    }
}

/// Filas del selector de equipos agrupadas por país y división, con las
/// selecciones aparte. El orden lo fija [`rb_ui::team_groups`].
fn team_pick_rows(world: &World, teams: &[TeamId]) -> Vec<TeamPickRow> {
    let mut rows = Vec::new();
    for group in rb_ui::team_groups(world, teams) {
        rows.push(TeamPickRow::Heading(group.heading()));
        rows.extend(group.teams.into_iter().map(TeamPickRow::Team));
    }
    rows
}

/// Índice navegable `dir` pasos desde `cursor`, salteando encabezados y con
/// vuelta al principio/fin.
fn step_team_row(rows: &[TeamPickRow], cursor: usize, dir: isize) -> usize {
    let len = rows.len();
    if len == 0 {
        return 0;
    }
    let mut index = cursor.min(len - 1) as isize;
    for _ in 0..len {
        index = (index + dir).rem_euclid(len as isize);
        if !rows[index as usize].is_heading() {
            return index as usize;
        }
    }
    cursor.min(len - 1)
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

fn pick_team(
    window: &mut Window,
    fb: &mut Framebuffer,
    world: &World,
    teams: &[TeamId],
    theme: &Theme,
    audio: &mut AudioEngine,
) -> io::Result<Option<TeamId>> {
    let rows = team_pick_rows(world, teams);
    let mut cursor = rows.iter().position(|row| !row.is_heading()).unwrap_or(0);
    let mut pad_buttons = GamepadButtons::NONE;
    loop {
        draw_background(fb, theme);
        let width = fb.width() as i32;
        let height = fb.height() as i32;
        let header_y = draw_header(fb, theme, "Modo competición", "Elegí tu equipo", 3);
        let panel_x = 40;
        let panel_y = header_y + 8;
        let panel_w = width - 80;
        let panel_h = height - panel_y - 56;
        draw_panel(fb, theme, panel_x, panel_y, panel_w, panel_h);

        let items: Vec<String> = rows
            .iter()
            .map(|row| match row {
                TeamPickRow::Heading(text) => text.clone(),
                TeamPickRow::Team(team) => team_name(world, *team),
            })
            .collect();
        let line_height = 30;
        let max_visible = ((panel_h - 40) / line_height).clamp(1, 14) as usize;
        let layout = draw_menu_layout(
            fb,
            theme,
            panel_x + 30,
            panel_y + 24,
            panel_w - 60,
            line_height,
            &items,
            cursor,
            max_visible,
            2,
        );
        draw_footer(
            fb,
            theme,
            "W/S/flechas mover · Enter elegir · Esc cancelar · pad: cruceta, A, B",
            2,
        );

        // Escudo del equipo resaltado.
        if let Some(TeamPickRow::Team(team)) = rows.get(cursor) {
            if let Some(team) = world.team(*team) {
                let primary = Color::from_hex(&team.colors.primary).unwrap_or(theme.accent);
                let secondary =
                    Color::from_hex(&team.colors.secondary).unwrap_or(Color::WHITE);
                rb_render::draw_team_crest(
                    fb,
                    panel_x + panel_w - 140,
                    panel_y + 24,
                    96,
                    &team.name,
                    primary,
                    secondary,
                );
            }
        }
        window.present(fb);

        let mut chosen: Option<Option<TeamId>> = None;
        let start = menu_window_start(items.len(), cursor, max_visible);
        let hits: Vec<MenuHit> = layout
            .hits
            .iter()
            .enumerate()
            .map(|(row, rect)| MenuHit {
                index: start + row,
                rect: *rect,
            })
            .collect();
        for event in window.poll_events() {
            match event {
                InputEvent::Close => {
                    window.close();
                    return Ok(None);
                }
                InputEvent::Resize { width, height } => fb.resize(width, height),
                InputEvent::KeyDown(Key::Up) | InputEvent::KeyDown(Key::W) => {
                    cursor = step_team_row(&rows, cursor, -1);
                    audio.play(Sound::UiMove);
                }
                InputEvent::KeyDown(Key::Down) | InputEvent::KeyDown(Key::S) => {
                    cursor = step_team_row(&rows, cursor, 1);
                    audio.play(Sound::UiMove);
                }
                InputEvent::KeyDown(Key::Enter) => {
                    if let Some(TeamPickRow::Team(team)) = rows.get(cursor) {
                        audio.play(Sound::UiSelect);
                        chosen = Some(Some(*team));
                    }
                }
                InputEvent::KeyDown(Key::Escape) => chosen = Some(None),
                InputEvent::MouseMove { x, y } => {
                    if let Some(index) = menu_hit_test(&hits, x, y) {
                        if matches!(rows.get(index), Some(TeamPickRow::Team(_))) {
                            cursor = index;
                        }
                    }
                }
                InputEvent::MouseDown {
                    button: rb_render::MouseButton::Left,
                    x,
                    y,
                } => {
                    if let Some(index) = menu_hit_test(&hits, x, y) {
                        if let Some(TeamPickRow::Team(team)) = rows.get(index) {
                            audio.play(Sound::UiSelect);
                            chosen = Some(Some(*team));
                        }
                    }
                }
                _ => {}
            }
        }

        // Gamepad: cruceta para moverse, A elegir, B cancelar.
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
                if let Some(TeamPickRow::Team(team)) = rows.get(cursor) {
                    audio.play(Sound::UiSelect);
                    chosen = Some(Some(*team));
                }
            }
            if edge(buttons.b, pad_buttons.b) {
                chosen = Some(None);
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
    let theme = Theme::default();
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
                        let name: String = team_short(world, entry.team)
                            .chars()
                            .take(24)
                            .collect();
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
                &format!(
                    "Forma: {} · racha {}",
                    form.display(),
                    streak.label()
                ),
                theme.accent,
                scale,
            );
            y += line_height;
        } else {
            let played = competition.matches.iter().filter(|m| m.result.is_some()).count();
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
    fn edited_formation_marks_once_and_keeps_base_name() {
        let formation = rb_data::Formation::preset("4-4-2").unwrap();
        let first = edited_formation(&formation);
        assert_eq!(first.name, "4-4-2 (editada)");
        assert_eq!(first.slots, formation.slots);
        // Volver a editar no acumula el sufijo.
        let second = edited_formation(&first);
        assert_eq!(second.name, "4-4-2 (editada)");
    }

    #[test]
    fn formation_for_editor_completes_short_formations() {
        let mut short = rb_data::Formation::preset("4-3-3").unwrap();
        short.slots.truncate(5);
        let completed = formation_for_editor(&short);
        assert_eq!(completed.slots.len(), 11);
        // Una formación válida se respeta tal cual.
        let full = rb_data::Formation::preset("3-5-2").unwrap();
        assert_eq!(formation_for_editor(&full), full);
    }

    #[test]
    fn formation_slot_moves_are_clamped() {
        let mut formation = rb_data::Formation::preset("4-3-3").unwrap();
        shift_formation_slot(&mut formation, 0, 5.0, 5.0);
        assert_eq!(formation.slots[0].x, 0.98);
        assert_eq!(formation.slots[0].y, 0.98);
        shift_formation_slot(&mut formation, 0, -5.0, -5.0);
        assert_eq!(formation.slots[0].x, 0.02);
        assert_eq!(formation.slots[0].y, 0.02);
        // Un índice inválido no rompe.
        shift_formation_slot(&mut formation, 999, 0.1, 0.1);
    }

    #[test]
    fn formation_presets_replace_slots_and_clamp_selection() {
        let mut formation = rb_data::Formation::preset("4-3-3").unwrap();
        let mut selected = 10;
        assert!(apply_formation_preset(&mut formation, &mut selected, 1));
        assert_eq!(formation.name, "4-4-2");
        assert_eq!(formation.slots.len(), 11);
        assert!(selected < formation.slots.len());
        assert!(!apply_formation_preset(&mut formation, &mut selected, 99));
    }

    #[test]
    fn team_pick_rows_group_and_skip_headings() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let rows = team_pick_rows(&world, &ids);
        assert!(rows.iter().any(|row| matches!(row, TeamPickRow::Heading(_))));
        let first = rows
            .iter()
            .position(|row| !row.is_heading())
            .expect("hay equipos");

        let mut cursor = first;
        for _ in 0..rows.len() * 2 {
            cursor = step_team_row(&rows, cursor, 1);
            assert!(!rows[cursor].is_heading());
            cursor = step_team_row(&rows, cursor, -1);
            assert!(!rows[cursor].is_heading());
        }

        // También desde un encabezado se sale al equipo siguiente.
        let heading = rows.iter().position(TeamPickRow::is_heading).unwrap();
        assert!(!rows[step_team_row(&rows, heading, 1)].is_heading());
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
        let league = world
            .competitions
            .values()
            .find(|c| c.is_league())
            .unwrap();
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
        assert!(frame.players.iter().filter(|p| p.3).count() == 2);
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
        engine.phase = rb_sim::MatchPhase::Playing;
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
    fn pause_menu_adjusts_tactics() {
        let mut engine = engine_for_pause();
        let mut menu = PauseMenu::new();
        menu.cursor = 2;
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::Tactics);
        let before = engine.teams[0].tactics.attacking;
        menu.cursor = 0;
        menu.adjust(&mut engine, -5);
        assert_eq!(
            engine.teams[0].tactics.attacking,
            before.saturating_sub(5)
        );
        menu.adjust(&mut engine, 5);
        assert_eq!(engine.teams[0].tactics.attacking, before);
        for _ in 0..50 {
            menu.adjust(&mut engine, 5);
        }
        assert_eq!(engine.teams[0].tactics.attacking, 100);
    }

    #[test]
    fn pause_menu_without_subs_reports_message() {
        let mut engine = engine_for_pause();
        engine.teams[0].max_subs = 0;
        let mut menu = PauseMenu::new();
        menu.cursor = 1;
        menu.activate(&mut engine);
        assert_eq!(menu.view, PauseView::Main);
        assert!(menu.message.is_some());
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
            // pantalla: se lee la equipación sin que tape la cancha.
            assert!(
                (0.05..=0.12).contains(&fraction),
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
        let broadcast =
            player_fraction(&match_camera(CameraMode::Broadcast, center, 20.0), center);
        let dynamic = player_fraction(&match_camera(CameraMode::Dynamic, center, 20.0), center);
        assert!(close > broadcast, "cercana {close} vs transmisión {broadcast}");
        assert!(broadcast > dynamic, "transmisión {broadcast} vs dinámica {dynamic}");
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
        assert_eq!(low, 5.0);
        assert!(default > low && high > default);
        assert_eq!(high, 10.0);
        // Valores fuera de rango no rompen la cámara.
        assert_eq!(camera_height_meters(-100.0), low);
        assert_eq!(camera_height_meters(1_000.0), high);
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
    fn window_size_uses_settings_with_limits() {
        let mut settings = rb_data::GameSettings::default();
        assert_eq!(window_size(&settings), (1280, 720));
        settings.resolution_width = 1920;
        settings.resolution_height = 1080;
        assert_eq!(window_size(&settings), (1920, 1080));
        settings.resolution_width = 10;
        settings.resolution_height = 10;
        assert_eq!(window_size(&settings), (640, 360));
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
}
