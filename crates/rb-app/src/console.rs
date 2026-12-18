//! Sesión interactiva por consola para los menús de `rb-ui`.
//!
//! El frontend solo muestra la [`rb_ui::ScreenView`] y traduce teclas a
//! acciones del [`rb_ui::AppState`]: la lógica de juego no vive acá.

use std::io::{BufRead, Write};

use rb_ui::{AppState, Message, ScreenView};

/// Corre el bucle de menús hasta que el usuario sale o se termina la entrada.
pub fn run_interactive(
    state: &mut AppState,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> std::io::Result<()> {
    // Perfil local: se carga al iniciar la sesión de consola y se persiste al
    // salir (solo si hubo actividades que lo cambiaron).
    state.load_profile();
    loop {
        let view = state.view();
        write_view(output, &view)?;
        if state.quit_requested {
            break;
        }
        if view.prompt.is_some() {
            write!(output, "valor> ")?;
            output.flush()?;
            let Some(line) = read_line(input)? else {
                break;
            };
            if let Err(error) = state.submit_prompt(&line) {
                writeln!(output, "error: {error}")?;
            }
            state.flush_profile();
            continue;
        }
        write!(output, "> ")?;
        output.flush()?;
        let Some(line) = read_line(input)? else {
            break;
        };
        handle_command(state, line.trim());
        state.flush_profile();
        if state.quit_requested {
            break;
        }
    }
    state.flush_profile();
    Ok(())
}

fn read_line(input: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut line = String::new();
    let read = input.read_line(&mut line)?;
    if read == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim_end_matches(['\r', '\n']).to_string()))
}

/// Traduce un comando de teclado/texto a una acción de la UI.
pub fn handle_command(state: &mut AppState, command: &str) {
    match command {
        "" | "e" | "enter" | "x" => {
            state.activate();
        }
        "q" | "quit" | "salir" => state.quit_requested = true,
        "b" | "back" | "volver" => state.back(),
        "h" | "home" | "inicio" => state.home(),
        "w" | "k" | "arriba" => state.cursor_up(),
        "s" | "j" | "abajo" => state.cursor_down(),
        "r" | "refresh" => state.refresh_saves(),
        other => match other.parse::<usize>() {
            Ok(number) if number >= 1 => {
                state.set_cursor(number - 1);
                state.activate();
            }
            _ => {
                state.message = Some(Message::err(format!("comando desconocido: {other}")));
            }
        },
    }
}

fn write_view(output: &mut impl Write, view: &ScreenView) -> std::io::Result<()> {
    writeln!(output)?;
    writeln!(output, "{}", view.title)?;
    if !view.breadcrumb.is_empty() {
        writeln!(output, "{}", view.breadcrumb)?;
    }
    writeln!(
        output,
        "{}",
        "-".repeat(view.title.chars().count().max(24))
    )?;
    for line in &view.lines {
        writeln!(output, "{line}")?;
    }
    if !view.menu.is_empty() {
        writeln!(output)?;
        for line in &view.menu {
            writeln!(output, "{line}")?;
        }
    }
    if let Some(message) = &view.message {
        writeln!(output)?;
        writeln!(
            output,
            "{} {}",
            if message.error { "✗" } else { "·" },
            message.text
        )?;
    }
    if view.prompt.is_none() {
        writeln!(output)?;
        writeln!(output, "{}", view.footer)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_ui::Screen;
    use std::io::Cursor;

    #[test]
    fn quit_command_exits_loop() {
        let mut input = Cursor::new(b"q\n".to_vec());
        let mut output: Vec<u8> = Vec::new();
        let mut state = AppState::sample();
        run_interactive(&mut state, &mut input, &mut output).unwrap();
        assert!(state.quit_requested);
        assert!(!output.is_empty());
    }

    #[test]
    fn eof_exits_gracefully() {
        let mut input = Cursor::new(Vec::new());
        let mut output = Vec::new();
        let mut state = AppState::sample();
        run_interactive(&mut state, &mut input, &mut output).unwrap();
    }

    #[test]
    fn scripted_edit_renames_team() {
        let mut state = AppState::sample();
        state.navigate(Screen::TeamList);
        let team = *state.world.teams.keys().next().unwrap();
        // "2" = primer equipo de la lista, "1" = campo Nombre.
        let mut input = Cursor::new(b"2\n1\nEquipo Renombrado\nq\n".to_vec());
        let mut output = Vec::new();
        run_interactive(&mut state, &mut input, &mut output).unwrap();
        assert_eq!(
            state.world.team(team).unwrap().name,
            "Equipo Renombrado"
        );
    }

    #[test]
    fn numeric_shortcut_selects_and_activates() {
        let mut state = AppState::sample();
        handle_command(&mut state, "1"); // Amistoso
        assert_eq!(state.screen, Screen::FriendlySetup);
    }

    #[test]
    fn unknown_command_reports_error() {
        let mut state = AppState::sample();
        handle_command(&mut state, "zzz");
        assert!(state.message.as_ref().unwrap().error);
    }
}
