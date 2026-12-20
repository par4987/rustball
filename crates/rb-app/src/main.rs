//! Punto de entrada del juego.

mod audio_settings;
mod assist;
mod cli;
mod console;
mod controls;
mod controls_config;
mod display;
mod formation_screen;
mod frame_pacer;
mod hud_rules;
mod input_buffer;
mod kit_setup;
mod match_data;
mod match_wire;
mod player_anim;
mod player_layers;
mod player_model;
mod player_rig;
mod scene3d;
mod setpiece_ui;
mod summary_data;
mod team_card;
mod window_ui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    let code = cli::run(&args, &mut input, &mut output);
    std::process::exit(code);
}
