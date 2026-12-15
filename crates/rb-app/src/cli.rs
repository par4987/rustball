//! Parseo de la línea de comandos y comandos no interactivos.

use std::io::{BufRead, Write};

use rb_data::{CompetitionKind, CompetitionRules, World};
use rb_ui::{play_competition, table_lines, AppState, Screen};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Punto de entrada testeable: `input`/`output` permiten guionar la consola.
pub fn run(args: &[String], input: &mut impl BufRead, output: &mut impl Write) -> i32 {
    let result = match args.first().map(String::as_str) {
        None | Some("--help") | Some("-h") | Some("help") => help(output),
        Some("--version") | Some("-V") | Some("version") => version(output),
        Some("demo") => demo(output),
        Some("sim") => sim(args.get(1).map(String::as_str), output),
        Some("play") => play(output),
        Some("snapshot") => snapshot(args.get(1).map(String::as_str), output),
        Some("watch") => watch(
            args.get(1).map(String::as_str),
            args.get(2).and_then(|s| s.parse().ok()),
            output,
        ),
        Some("season") => season(output),
        Some("editor") => editor(input, output),
        Some("career") => career(input, output),
        Some(other) => unknown(other, output),
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(output, "error de E/S: {error}");
            1
        }
    }
}

fn unknown(other: &str, output: &mut impl Write) -> std::io::Result<i32> {
    writeln!(output, "comando desconocido: {other}")?;
    help(output)?;
    Ok(2)
}

fn help(output: &mut impl Write) -> std::io::Result<i32> {    writeln!(output, "Rustball {VERSION}: juego de fútbol en Rust (offline)")?;
    writeln!(output, "Uso: rustball [comando]")?;
    writeln!(output)?;
    writeln!(output, "  demo            muestra el mundo de ejemplo y lo valida")?;
    writeln!(output, "  sim [semilla]   simula un amistoso rápido")?;
    writeln!(output, "  play            abre el juego en ventana (menús, editor y partido jugable)")?;
    writeln!(output, "  snapshot [dir]  guarda capturas BMP del menú y de un partido (QA visual)")?;
    writeln!(output, "  watch [velocidad] [frames]  mira un partido IA vs IA en ventana")?;
    writeln!(output, "  season          juega una liga completa y muestra la tabla")?;
    writeln!(output, "  editor          abre el editor interactivo por consola")?;
    writeln!(output, "  career          abre el modo carrera interactivo")?;
    writeln!(output, "  --version       muestra la versión")?;
    writeln!(output, "  --help          esta ayuda")?;
    writeln!(output)?;
    writeln!(
        output,
        "En los menús: w/s mover · enter elegir · número atajo · b volver · h inicio · q salir"
    )?;
    writeln!(output, "Las partidas se guardan en saves/ desde la pantalla Guardar / Cargar.")?;
    Ok(0)
}

fn version(output: &mut impl Write) -> std::io::Result<i32> {
    writeln!(output, "rustball {VERSION}")?;
    Ok(0)
}

fn demo(output: &mut impl Write) -> std::io::Result<i32> {
    let world = World::sample();
    writeln!(output, "Mundo: {}", world.meta.name)?;
    writeln!(
        output,
        "Temporada {} · {} equipos · {} jugadores · {} competiciones",
        world.meta.season,
        world.teams.len(),
        world.players.len(),
        world.competitions.len()
    )?;
    for team in world.teams.values() {
        writeln!(
            output,
            "  {:>3}  {} ({} jugadores)",
            team.code,
            team.name,
            team.squad.len()
        )?;
    }
    for competition in world.competitions.values() {
        writeln!(
            output,
            "  [{}] {} · {} equipos · {} cambios",
            competition.kind.label(),
            competition.name,
            competition.teams.len(),
            competition.rules.substitutions
        )?;
    }
    let problems = world.validate();
    if problems.is_empty() {
        writeln!(output, "Validación: OK")?;
    } else {
        writeln!(output, "Validación: {} problemas", problems.len())?;
        for problem in problems {
            writeln!(output, "  - {problem}")?;
        }
    }
    Ok(0)
}

fn sim(seed: Option<&str>, output: &mut impl Write) -> std::io::Result<i32> {
    let world = World::sample();
    let seed: u64 = seed.and_then(|s| s.parse().ok()).unwrap_or(2017);
    let teams: Vec<_> = world.teams.keys().take(2).copied().collect();
    let rules = CompetitionRules::standard();
    let config = rb_sim::MatchConfig {
        home: teams[0],
        away: teams[1],
        rules,
        physics: world.physics,
        seed,
    };
    let mut engine = rb_sim::MatchEngine::new(&world, config);
    engine.set_time_scale(rb_sim::DEFAULT_TIME_SCALE);
    engine.simulate_to_end();
    let result = engine.result().unwrap_or_default();
    let home = world.team(teams[0]).map(|t| t.name.as_str()).unwrap_or("LOCAL");
    let away = world.team(teams[1]).map(|t| t.name.as_str()).unwrap_or("VISITANTE");
    writeln!(
        output,
        "{home} {} - {} {away}   (semilla {seed})",
        result.home_goals, result.away_goals
    )?;
    if let (Some(hp), Some(ap)) = (result.home_penalties, result.away_penalties) {
        writeln!(output, "Penales: {hp} - {ap}")?;
    }
    for event in engine.events() {
        match &event.kind {
            rb_sim::MatchEventKind::Goal { team, own_goal, .. } => {
                let name = world.team(*team).map(|t| t.name.as_str()).unwrap_or("?");
                writeln!(
                    output,
                    "  {:.0}' gol de {name}{}",
                    event.minute,
                    if *own_goal { " (en propia puerta)" } else { "" }
                )?;
            }
            rb_sim::MatchEventKind::PenaltyGoal { team } => {
                let name = world.team(*team).map(|t| t.name.as_str()).unwrap_or("?");
                writeln!(output, "  {:.0}' penal convertido por {name}", event.minute)?;
            }
            rb_sim::MatchEventKind::RedCard { team, .. } => {
                let name = world.team(*team).map(|t| t.name.as_str()).unwrap_or("?");
                writeln!(output, "  {:.0}' roja para {name}", event.minute)?;
            }
            _ => {}
        }
    }
    let stats = engine.stats();
    let possession = stats.possession_percent();
    writeln!(
        output,
        "Posesión {:.0}% / {:.0}% · tiros {} / {} · faltas {} / {} · tarjetas {} / {} · cambios {} / {}",
        possession[0],
        possession[1],
        stats.shots[0],
        stats.shots[1],
        stats.fouls[0],
        stats.fouls[1],
        stats.yellow_cards[0] + stats.red_cards[0],
        stats.yellow_cards[1] + stats.red_cards[1],
        engine.teams[0].subs_used,
        engine.teams[1].subs_used
    )?;
    Ok(0)
}

/// Carga el mundo guardado o el de ejemplo.
fn load_world() -> World {
    World::load("saves/world.json")
        .or_else(|_| World::load("saves/argentina.json"))
        .unwrap_or_else(|_| World::sample())
}

/// Abre el juego completo en una ventana.
fn play(output: &mut impl Write) -> std::io::Result<i32> {
    let frames = std::env::var("RUSTBALL_FRAMES")
        .ok()
        .and_then(|value| value.parse().ok());
    match super::window_ui::run(load_world(), frames) {
        Ok(()) => Ok(0),
        Err(error) => {
            writeln!(output, "no se pudo abrir la ventana: {error}")?;
            Ok(1)
        }
    }
}

/// Renderiza capturas del menú y de un partido a BMP (sin ventana).
fn snapshot(dir: Option<&str>, output: &mut impl Write) -> std::io::Result<i32> {
    let dir = dir.unwrap_or("snapshots");
    match super::window_ui::snapshot(load_world(), dir) {
        Ok(()) => {
            writeln!(output, "capturas guardadas en {dir}")?;
            Ok(0)
        }
        Err(error) => {
            writeln!(output, "error al generar capturas: {error}")?;
            Ok(1)
        }
    }
}

/// Abre una ventana real y juega un partido IA vs IA con el motor detallado.
fn watch(
    speed: Option<&str>,
    max_frames: Option<u32>,
    output: &mut impl Write,
) -> std::io::Result<i32> {
    use rb_render::{
        draw_ball, draw_hud, draw_pitch, draw_players, BallSprite, Camera, Color, Framebuffer,
        HudState, InputEvent, Key, PlayerSprite,
    };

    let world = load_world();
    let ids: Vec<_> = world.teams.keys().copied().collect();
    if ids.len() < 2 {
        writeln!(output, "hacen falta al menos 2 equipos")?;
        return Ok(1);
    }
    let home = ids[0];
    let away = ids[1];
    let config = rb_sim::MatchConfig {
        home,
        away,
        rules: CompetitionRules::standard(),
        physics: world.physics,
        seed: 2017,
    };
    let mut engine = rb_sim::MatchEngine::new(&world, config);
    let time_scale: f32 = speed
        .and_then(|s| s.parse().ok())
        .unwrap_or(rb_sim::DEFAULT_TIME_SCALE);
    engine.set_time_scale(time_scale);
    // Partido IA vs IA sin equipo humano: el entrenador dinámico maneja a los
    // dos equipos y reajusta el plan según el marcador.
    rb_ui::attach_coach_to_opponents(&mut engine, &world, &[]);
    let mut coach_watchers: Vec<(usize, rb_ui::CoachWatcher)> = (0..2)
        .filter_map(|slot| {
            let coach = engine.ai_coach(slot)?;
            Some((slot, rb_ui::CoachWatcher::tracking(coach)))
        })
        .collect();
    let mut coach_notice: Option<(String, f32)> = None;

    let home_name = world.team(home).map(|t| t.name.clone()).unwrap_or_default();
    let away_name = world.team(away).map(|t| t.name.clone()).unwrap_or_default();
    let kit_color = |team: rb_data::TeamId, gk: bool| {
        world
            .team(team)
            .and_then(|t| {
                Color::from_hex(if gk {
                    &t.colors.goalkeeper
                } else {
                    &t.colors.primary
                })
            })
            .unwrap_or(Color::rgb(200, 48, 48))
    };
    let home_color = kit_color(home, false);
    let away_color = kit_color(away, false);
    let home_gk_color = kit_color(home, true);
    let away_gk_color = kit_color(away, true);

    let mut window = match rb_render::Window::open(1280, 720, "Rustball · Partido demo") {
        Ok(window) => window,
        Err(error) => {
            writeln!(output, "no se pudo abrir la ventana: {error}")?;
            return Ok(1);
        }
    };
    let mut fb = Framebuffer::new(1280, 720);
    let mut last = std::time::Instant::now();
    let mut frames = 0u32;

    while window.is_open() {
        frames += 1;
        if max_frames.map(|max| frames > max).unwrap_or(false) {
            break;
        }
        for event in window.poll_events() {
            match event {
                InputEvent::Close => window.close(),
                InputEvent::KeyDown(Key::Escape) => window.close(),
                InputEvent::Resize { .. } => {}
                _ => {}
            }
        }
        if !window.is_open() {
            break;
        }

        let now = std::time::Instant::now();
        let dt = (now - last).as_secs_f32().min(0.1);
        last = now;
        engine.step(dt);
        for (slot, watcher) in coach_watchers.iter_mut() {
            let Some(coach) = engine.ai_coach(*slot) else {
                continue;
            };
            if let Some(change) = watcher.poll(coach) {
                coach_notice = Some((change.text, 3.0));
            }
        }

        // El framebuffer mantiene su tamaño lógico: la ventana lo escala.
        fb.clear(Color::rgb(18, 70, 34));
        let camera = Camera::broadcast(engine.ball.pos);
        draw_pitch(&mut fb, &camera);

        let mut sprites = Vec::with_capacity(22);
        for t in 0..2 {
            let kit = if t == 0 { home_color } else { away_color };
            let gk_kit = if t == 0 { home_gk_color } else { away_gk_color };
            for player in engine.teams[t].players.iter() {
                if player.on_pitch && !player.sent_off {
                    let color = if player.is_goalkeeper() { gk_kit } else { kit };
                    sprites.push(
                        PlayerSprite::new(player.pos, player.number, color)
                            .with_facing(player.facing)
                            .with_stride((player.vel.length() / 8.0).clamp(0.0, 1.0))
                            .with_kick((player.kick_timer / 0.3).clamp(0.0, 1.0))
                            .with_lift((player.jump_timer / 0.35).clamp(0.0, 1.0)),
                    );
                }
            }
        }
        draw_players(&mut fb, &camera, &sprites);
        draw_ball(
            &mut fb,
            &camera,
            &BallSprite::new(engine.ball.pos, engine.ball.height),
        );

        let mut hud = HudState::new(home_name.clone(), away_name.clone());
        hud.home_color = home_color;
        hud.away_color = away_color;
        hud.home_score = engine.teams[0].score;
        hud.away_score = engine.teams[1].score;
        hud.clock_seconds = engine.clock.elapsed as u32;
        hud.half = engine.clock.half;
        hud.stoppage_seconds = super::hud_rules::clock_added_time(&engine);
        draw_hud(&mut fb, &hud, &sprites, Some(engine.ball.pos));
        if let Some((notice, life)) = &mut coach_notice {
            rb_render::text::draw_text(
                &mut fb,
                16,
                48,
                notice,
                rb_render::Color::rgb(255, 220, 60),
                1,
            );
            *life -= dt;
            if *life <= 0.0 {
                coach_notice = None;
            }
        }

        window.present(&fb);
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    Ok(0)
}

fn season(output: &mut impl Write) -> std::io::Result<i32> {    let world = World::sample();
    let Some(league) = world
        .competitions
        .values()
        .find(|c| c.kind == CompetitionKind::League)
    else {
        writeln!(output, "No hay ninguna liga en el mundo de ejemplo.")?;
        return Ok(1);
    };
    let outcome = play_competition(&world, league.id, 2026)
        .map_err(std::io::Error::other)?;
    writeln!(output, "Competición: {} · {} equipos", league.name, league.teams.len())?;
    for table in &outcome.tables {
        for line in table_lines(&world, table) {
            writeln!(output, "{line}")?;
        }
    }
    writeln!(output, "\nCampeón: {}", outcome.champion_name(&world))?;
    Ok(0)
}

fn editor(input: &mut impl BufRead, output: &mut impl Write) -> std::io::Result<i32> {
    let dir = rb_ui::saves_dir();
    let autosave = dir.join("autosave.json");
    let world = if autosave.exists() {
        World::load(&autosave).unwrap_or_else(|_| World::sample())
    } else {
        World::sample()
    };
    let mut state = AppState::new(world);
    state.set_save_dir(dir);
    state.navigate(Screen::EditorMenu);
    super::console::run_interactive(&mut state, input, output)?;
    Ok(0)
}

fn career(input: &mut impl BufRead, output: &mut impl Write) -> std::io::Result<i32> {
    let mut state = AppState::sample();
    state.navigate(Screen::CareerSetup);
    super::console::run_interactive(&mut state, input, output)?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn run_args(args: &[&str], input: &str) -> (i32, String) {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut input = Cursor::new(input.as_bytes().to_vec());
        let mut output: Vec<u8> = Vec::new();
        let code = run(&args, &mut input, &mut output);
        (code, String::from_utf8_lossy(&output).to_string())
    }

    #[test]
    fn version_and_help() {
        let (code, text) = run_args(&["--version"], "");
        assert_eq!(code, 0);
        assert!(text.contains("rustball"));
        let (code, text) = run_args(&["--help"], "");
        assert_eq!(code, 0);
        assert!(text.contains("editor"));
    }

    #[test]
    fn demo_lists_sample_world() {
        let (code, text) = run_args(&["demo"], "");
        assert_eq!(code, 0);
        assert!(text.contains("Mundo:"));
        assert!(text.contains("Validación: OK"));
        assert!(text.contains("Liga Nacional de Ejemplo"));
    }

    #[test]
    fn sim_uses_seed() {
        let (code, text) = run_args(&["sim", "42"], "");
        assert_eq!(code, 0);
        assert!(text.contains("semilla 42"));
    }

    #[test]
    fn season_plays_league() {
        let (code, text) = run_args(&["season"], "");
        assert_eq!(code, 0);
        assert!(text.contains("Campeón:"));
        assert!(text.contains("Equipo"));
    }

    #[test]
    fn unknown_command_returns_error_code() {
        let (code, text) = run_args(&["no-existe"], "");
        assert_eq!(code, 2);
        assert!(text.contains("comando desconocido"));
    }

    #[test]
    fn editor_session_quits() {
        let (code, text) = run_args(&["editor"], "q\n");
        assert_eq!(code, 0);
        assert!(text.contains("Editor"));
    }

    #[test]
    fn career_session_quits() {
        let (code, text) = run_args(&["career"], "q\n");
        assert_eq!(code, 0);
        assert!(text.contains("Carrera"));
    }
}
