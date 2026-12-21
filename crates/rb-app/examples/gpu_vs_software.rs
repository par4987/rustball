//! Medición GPU vs software de un cuadro de partido (1280x720).
//!
//! En el partido real la escena 2D y el HUD se dibujan siempre en CPU sobre el
//! [`Framebuffer`]; lo que cambia cuando hay GPU es (1) el rasterizado de las
//! mallas 3D y (2) el post-proceso del cuadro antes de presentarlo. Este ejemplo
//! mide esas dos etapas por separado sobre un cuadro de partido dibujado con las
//! funciones reales de `rb-render`, y reporta la mediana de N repeticiones:
//!
//! - **mallas 3D**: [`draw_mesh`] (software) contra
//!   [`GpuContext::render_mesh_batch`] (GPU headless, incluye lectura de vuelta);
//! - **post-proceso**: [`apply_post`] (CPU) contra
//!   [`GpuContext::present_framebuffer_with_post`] (GPU headless, incluye subida
//!   de la textura y lectura del resultado).
//!
//! También se informa el costo del dibujo de escena + HUD, que es CPU en ambos
//! caminos y sirve de contexto para el cuadro completo.
//!
//! Qué queda afuera: la presentación a pantalla ([`GpuPresenter::present`], que
//! necesita una ventana) y el resto del pipeline GPU de escena (subida de la
//! textura al surface y el vsync). Los números GPU de acá incluyen la lectura de
//! vuelta del cuadro, que el camino real no hace: son una cota superior.
//!
//! Uso: `cargo run -p rb-app --example gpu_vs_software --offline`

use std::time::{Duration, Instant};

use rb_data::{CompetitionRules, TeamId, World};
use rb_render::gpu::{mesh_to_gpu_vertices_into, GpuContext, GpuPostParams, GpuVertex};
use rb_render::{
    apply_post, draw_hud_modern, draw_match_view_full_without_referee_or_flags, draw_mesh,
    surface_for_weather, Camera, Color, DepthBuffer, Framebuffer, HudState, Lighting, Mesh3,
    PlayerSprite, PostStyle, StadiumStyle, Transform3, Vec3, WeatherStyle,
};
use rb_sim::{MatchConfig, MatchEngine};

const WIDTH: usize = 1280;
const HEIGHT: usize = 720;
/// Repeticiones medidas por etapa (además de un cuadro de calentamiento).
const REPEATS: usize = 20;

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn fps(frame_ms: f64) -> f64 {
    if frame_ms > 0.0 {
        1000.0 / frame_ms
    } else {
        f64::INFINITY
    }
}

/// Convierte el framebuffer a RGBA, igual que hace el presentador de la ventana.
fn to_rgba(fb: &Framebuffer) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(fb.pixels().len() * 4);
    for pixel in fb.pixels() {
        rgba.push((pixel >> 16) as u8);
        rgba.push((pixel >> 8) as u8);
        rgba.push(*pixel as u8);
        rgba.push(255);
    }
    rgba
}

/// Malla sintética con el orden de magnitud de una figura humana (~400 triángulos):
/// cabeza esférica, torso y extremidades. No es la malla del juego (vive en
/// `rb-app`), pero el costo de rasterizado depende del triángulo, no del modelo.
fn figure_mesh() -> Mesh3 {
    let skin = Color::rgb(200, 160, 120);
    let shirt = Color::rgb(30, 90, 200);
    let mut mesh = Mesh3::sphere(0.16, 6, 8, skin);
    mesh.extend(&Mesh3::cuboid(Vec3::new(0.42, 0.62, 0.24), shirt));
    for side in [-1.0, 1.0] {
        mesh.extend(&Mesh3::cylinder(0.07, 0.8, 6, shirt));
        mesh.extend(&Mesh3::cylinder(0.06, 0.86, 6, skin));
        let _ = side;
    }
    mesh
}

fn main() {
    // --- Estado de partido real: mundo de ejemplo, 10 s de juego -----------
    let world = World::sample();
    let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
    ids.sort();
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
    for _ in 0..600 {
        engine.step(1.0 / 60.0);
    }

    let pitch = engine.pitch;
    let camera = Camera::broadcast_in(engine.ball.pos, pitch);
    let stadium = StadiumStyle::for_weather(engine.weather());
    let surface = surface_for_weather(engine.weather());
    let weather_style = WeatherStyle::default();
    let lighting = Lighting::default();
    let post = PostStyle::default();

    // --- Dibujo del cuadro: escena + HUD (CPU en ambos caminos) ------------
    let draw_frame = |fb: &mut Framebuffer| {
        draw_match_view_full_without_referee_or_flags(
            fb,
            &camera,
            &stadium,
            &surface,
            engine.weather(),
            &weather_style,
            1.0,
        );
        let mut hud = HudState::new("SUR", "RIB");
        hud.home_score = engine.teams[0].score;
        hud.away_score = engine.teams[1].score;
        hud.pitch = pitch;
        let mut sprites: Vec<PlayerSprite> = Vec::new();
        let mut home_count = 0;
        for (team, data) in engine.teams.iter().enumerate() {
            let shirt = if team == 0 {
                Color::rgb(220, 30, 40)
            } else {
                Color::rgb(30, 60, 200)
            };
            for player in data.players.iter().filter(|p| p.on_pitch && !p.sent_off) {
                sprites.push(PlayerSprite::new(player.pos, player.number, shirt));
                if team == 0 {
                    home_count += 1;
                }
            }
        }
        draw_hud_modern(fb, &hud, &sprites, Some(engine.ball.pos), &[], home_count);
    };

    let mut reference = Framebuffer::new(WIDTH, HEIGHT);
    draw_frame(&mut reference);

    // --- 1) Dibujo CPU del cuadro (contexto, igual para ambos caminos) -----
    let mut scene_samples = Vec::with_capacity(REPEATS);
    for _ in 0..REPEATS {
        let mut fb = Framebuffer::new(WIDTH, HEIGHT);
        let start = Instant::now();
        draw_frame(&mut fb);
        scene_samples.push(start.elapsed());
    }
    let scene_ms = ms(median(scene_samples));

    // --- 2) Post-proceso CPU ----------------------------------------------
    let mut post_cpu_samples = Vec::with_capacity(REPEATS);
    for _ in 0..REPEATS {
        let mut fb = reference.clone();
        let start = Instant::now();
        apply_post(&mut fb, &post);
        post_cpu_samples.push(start.elapsed());
    }
    let post_cpu_ms = ms(median(post_cpu_samples));

    // --- 3) Mallas 3D: 22 figuras ------------------------------------------
    let mesh = figure_mesh();
    let transforms: Vec<Transform3> = (0..22)
        .map(|index| {
            let x = (index % 11) as f32 * 8.0 - 40.0;
            let y = (index / 11) as f32 * 20.0 - 10.0;
            Transform3::new(Vec3::new(x, 0.0, y), index as f32 * 0.3, 1.0)
        })
        .collect();

    let mut mesh_cpu_samples = Vec::with_capacity(REPEATS);
    for _ in 0..REPEATS {
        let mut fb = Framebuffer::new(WIDTH, HEIGHT);
        let mut depth = DepthBuffer::new(WIDTH, HEIGHT);
        let start = Instant::now();
        for transform in &transforms {
            draw_mesh(&mut fb, &mut depth, &camera, &mesh, transform, &lighting);
        }
        mesh_cpu_samples.push(start.elapsed());
    }
    let mesh_cpu_ms = ms(median(mesh_cpu_samples));

    // --- GPU headless: mallas y post ---------------------------------------
    let gpu = GpuContext::new_headless();
    let (mesh_gpu_ms, post_gpu_ms, transfer_ms, adapter) = match &gpu {
        Some(gpu) => {
            let mut vertices: Vec<GpuVertex> = Vec::new();
            for transform in &transforms {
                mesh_to_gpu_vertices_into(
                    &mut vertices,
                    &mesh,
                    transform,
                    &camera,
                    (WIDTH as u32, HEIGHT as u32),
                    &lighting,
                );
            }
            // Calentamiento (creación de pipelines y buffers).
            let _ = gpu.render_mesh_batch(&vertices, WIDTH as u32, HEIGHT as u32);
            let mut mesh_gpu_samples = Vec::with_capacity(REPEATS);
            for _ in 0..REPEATS {
                let start = Instant::now();
                let _ = gpu.render_mesh_batch(&vertices, WIDTH as u32, HEIGHT as u32);
                mesh_gpu_samples.push(start.elapsed());
            }

            let rgba = to_rgba(&reference);
            let params =
                GpuPostParams::for_scene(post, (Color::BLACK, 0.0), 0.0, 0.0).with_bloom(0.35);
            let _ = gpu.present_framebuffer_with_post(&rgba, WIDTH as u32, HEIGHT as u32, params);
            let mut post_gpu_samples = Vec::with_capacity(REPEATS);
            let mut transfer_samples = Vec::with_capacity(REPEATS);
            for _ in 0..REPEATS {
                let start = Instant::now();
                let _ = gpu.present_framebuffer_with_post(
                    &rgba,
                    WIDTH as u32,
                    HEIGHT as u32,
                    params,
                );
                post_gpu_samples.push(start.elapsed());
                // Piso del camino headless: subir el cuadro, correr el quad sin
                // efectos y leerlo de vuelta.
                let start = Instant::now();
                let _ = gpu.present_framebuffer(&rgba, WIDTH as u32, HEIGHT as u32);
                transfer_samples.push(start.elapsed());
            }
            (
                ms(median(mesh_gpu_samples)),
                ms(median(post_gpu_samples)),
                ms(median(transfer_samples)),
                gpu.adapter_name().to_string(),
            )
        }
        None => (
            f64::NAN,
            f64::NAN,
            f64::NAN,
            "sin adaptador GPU".to_string(),
        ),
    };

    // --- Informe ----------------------------------------------------------
    println!("Cuadro de partido {WIDTH}x{HEIGHT} · {REPEATS} repeticiones por etapa (mediana)");
    println!("GPU: {adapter}");
    println!();
    println!("Etapa                         software        GPU");
    println!(
        "  post-proceso              {:7.2} ms    {:7.2} ms",
        post_cpu_ms, post_gpu_ms
    );
    println!(
        "    piso GPU (subida + quad sin efectos + lectura)   {:7.2} ms",
        transfer_ms
    );
    println!(
        "  mallas 3D (22 figuras)    {:7.2} ms    {:7.2} ms",
        mesh_cpu_ms, mesh_gpu_ms
    );
    println!();
    println!("Contexto: dibujo de escena + HUD en CPU: {scene_ms:.2} ms (igual en ambos caminos)");
    println!(
        "Cuadro completo estimado (fps teoricos):"
    );
    println!(
        "  software: {:7.2} ms  ({:6.1} fps)",
        scene_ms + post_cpu_ms + mesh_cpu_ms,
        fps(scene_ms + post_cpu_ms + mesh_cpu_ms)
    );
    println!(
        "  GPU:      {:7.2} ms  ({:6.1} fps)",
        scene_ms + post_gpu_ms + mesh_gpu_ms,
        fps(scene_ms + post_gpu_ms + mesh_gpu_ms)
    );
    println!();
    println!(
        "Nota: los numeros GPU incluyen la lectura de vuelta del cuadro (el camino real no la hace): son una cota superior. La presentacion a pantalla y el vsync quedan fuera de la medicion."
    );
}
