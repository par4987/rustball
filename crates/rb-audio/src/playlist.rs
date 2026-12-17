//! Playlists de música con fundidos entre pistas.
//!
//! Es la versión sintetizada de las dos listas de reproducción del juego
//! (`Menu` e `Highlight`): una secuencia de cues donde cada uno elige la pista,
//! desde dónde suena, cuándo empieza a bajar y cuánto tarda en fundirse con el
//! siguiente. El reproductor mezcla hasta [`MAX_OVERLAPPING_CUES`] cues a la vez
//! durante el solapamiento, así que el cambio de tema nunca corta una forma de
//! onda a mitad: no hay click ni silencio entre pistas.
//!
//! Las curvas de fundido son de potencia constante (`sin`/`cos`): dos cues que
//! se cruzan con la misma duración suman energía aproximadamente constante.
//! Todo es determinista: el reloj avanza en muestras y no hay azar.

use crate::synth::{render_menu_music_track, MenuTrack, MENU_MUSIC_LOOP_SECONDS};

/// Cantidad máxima de cues que pueden sonar solapados.
///
/// Con los fundidos normales (más cortos que la estadía de cada cue) alcanza
/// con dos; el tope acota el costo si alguien configura fundidos gigantes.
pub const MAX_OVERLAPPING_CUES: usize = 4;

/// Duración mínima de un tramo de cue: evita división por cero en el reloj.
const MIN_SLOT_SECONDS: f32 = 0.05;

/// Duración mínima de un fundido, para que la curva tenga samples.
const MIN_FADE_SECONDS: f32 = 1.0 / 1000.0;

/// Curva de entrada de un fundido, en [0, 1] (potencia constante).
pub fn fade_in(progress: f32) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    (progress * std::f32::consts::FRAC_PI_2)
        .sin()
        .clamp(0.0, 1.0)
}

/// Curva de salida de un fundido, en [0, 1] (potencia constante).
pub fn fade_out(progress: f32) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    (progress * std::f32::consts::FRAC_PI_2)
        .cos()
        .clamp(0.0, 1.0)
}

/// Playlist de música: espeja las dos listas del juego.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlaylistKind {
    /// Música de menú: temas largos que rotan.
    Menu,
    /// Highlights: temas cortos y más urgentes.
    Highlight,
}

impl PlaylistKind {
    /// Cantidad de playlists.
    pub const COUNT: usize = 2;

    /// Todas las playlists.
    pub const ALL: [PlaylistKind; PlaylistKind::COUNT] =
        [PlaylistKind::Menu, PlaylistKind::Highlight];

    /// Índice estable de la playlist.
    pub fn index(self) -> usize {
        match self {
            PlaylistKind::Menu => 0,
            PlaylistKind::Highlight => 1,
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            PlaylistKind::Menu => "Menú",
            PlaylistKind::Highlight => "Highlights",
        }
    }
}

/// Un tema dentro de una playlist, con sus tiempos de fundido.
///
/// El cue suena `offset_seconds` desde el inicio del loop de la pista y se
/// mantiene a nivel pleno hasta `fadeout_start_seconds`. Ahí arranca el fundido
/// de salida (`fadeout_seconds`) y, `fadeout_wait_seconds` después de ese
/// arranque, entra el cue siguiente:
///
/// - `wait = 0`: crossfade (el próximo entra mientras este sale).
/// - `wait = fadeout`: secuencial (primero sale del todo, después entra).
/// - `wait > fadeout`: un silencio breve entre ambos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cue {
    track: MenuTrack,
    offset_seconds: f32,
    fade_in_seconds: f32,
    fadeout_start_seconds: f32,
    fadeout_seconds: f32,
    fadeout_wait_seconds: f32,
}

impl Cue {
    /// Fundido de entrada por defecto.
    pub const DEFAULT_FADE_IN: f32 = 0.6;
    /// Fundido de salida por defecto.
    pub const DEFAULT_FADEOUT: f32 = 1.2;

    /// Cue de una pista con los valores por defecto: una vuelta completa de la
    /// pista y crossfade con el siguiente.
    pub fn new(track: MenuTrack) -> Self {
        Self {
            track,
            offset_seconds: 0.0,
            fade_in_seconds: Self::DEFAULT_FADE_IN,
            fadeout_start_seconds: MENU_MUSIC_LOOP_SECONDS,
            fadeout_seconds: Self::DEFAULT_FADEOUT,
            fadeout_wait_seconds: 0.0,
        }
    }

    /// Pista del cue.
    pub fn track(self) -> MenuTrack {
        self.track
    }

    /// Desde dónde arranca la pista, en segundos.
    pub fn offset_seconds(self) -> f32 {
        self.offset_seconds
    }

    /// Duración del fundido de entrada.
    pub fn fade_in_seconds(self) -> f32 {
        self.fade_in_seconds
    }

    /// Cuándo arranca el fundido de salida, desde el inicio del cue.
    pub fn fadeout_start_seconds(self) -> f32 {
        self.fadeout_start_seconds
    }

    /// Duración del fundido de salida.
    pub fn fadeout_seconds(self) -> f32 {
        self.fadeout_seconds
    }

    /// Espera desde el arranque del fundido hasta el próximo cue.
    pub fn fadeout_wait_seconds(self) -> f32 {
        self.fadeout_wait_seconds
    }

    /// Punto de arranque de la pista.
    pub fn with_offset(mut self, seconds: f32) -> Self {
        self.offset_seconds = seconds.max(0.0);
        self
    }

    /// Fundido de entrada.
    pub fn with_fade_in(mut self, seconds: f32) -> Self {
        self.fade_in_seconds = seconds.max(0.0);
        self
    }

    /// Cuándo arranca el fundido de salida.
    pub fn with_fadeout_start(mut self, seconds: f32) -> Self {
        self.fadeout_start_seconds = seconds.max(0.0);
        self
    }

    /// Duración del fundido de salida.
    pub fn with_fadeout(mut self, seconds: f32) -> Self {
        self.fadeout_seconds = seconds.max(0.0);
        self
    }

    /// Espera desde el arranque del fundido hasta el próximo cue.
    pub fn with_fadeout_wait(mut self, seconds: f32) -> Self {
        self.fadeout_wait_seconds = seconds.max(0.0);
        self
    }

    /// Tiempo desde el inicio del cue hasta el arranque del siguiente.
    pub fn slot_seconds(self) -> f32 {
        (self.fadeout_start_seconds + self.fadeout_wait_seconds).max(MIN_SLOT_SECONDS)
    }

    /// Momento en que el cue queda mudo.
    pub fn end_seconds(self) -> f32 {
        self.fadeout_start_seconds + self.fadeout_seconds.max(MIN_FADE_SECONDS)
    }

    /// Ganancia del cue `elapsed` segundos después de su arranque, en [0, 1].
    ///
    /// Entra con la curva de potencia constante, se mantiene en 1 y sale con la
    /// curva complementaria. Es continua: no hay saltos entre tramos.
    pub fn gain_at(self, elapsed: f32) -> f32 {
        if elapsed < 0.0 {
            return 0.0;
        }
        let fade_in_seconds = self.fade_in_seconds.max(MIN_FADE_SECONDS);
        let fade_out_seconds = self.fadeout_seconds.max(MIN_FADE_SECONDS);
        // El producto de las dos curvas es continuo incluso si la entrada y la
        // salida se pisan (cues muy cortos).
        let into = fade_in(elapsed / fade_in_seconds);
        let out = if elapsed <= self.fadeout_start_seconds {
            1.0
        } else {
            fade_out((elapsed - self.fadeout_start_seconds) / fade_out_seconds)
        };
        let gain = into * out;
        if gain < 1e-6 {
            0.0
        } else {
            gain
        }
    }
}

/// Lista ordenada de cues.
#[derive(Debug, Clone, PartialEq)]
pub struct Playlist {
    kind: PlaylistKind,
    cues: Vec<Cue>,
}

impl Playlist {
    /// Playlist vacía de un tipo.
    pub fn new(kind: PlaylistKind) -> Self {
        Self {
            kind,
            cues: Vec::new(),
        }
    }

    /// Playlist por defecto de un tipo.
    ///
    /// La de menú usa temas largos (una estadía de varios loops por pista) y la
    /// de highlights temas cortos y más urgentes: no son la misma secuencia.
    pub fn standard(kind: PlaylistKind) -> Self {
        let cues = match kind {
            PlaylistKind::Menu => vec![
                Cue::new(MenuTrack::Main)
                    .with_fadeout_start(20.0)
                    .with_fadeout(1.6),
                Cue::new(MenuTrack::Calm)
                    .with_fadeout_start(16.0)
                    .with_fadeout(1.6),
                Cue::new(MenuTrack::Tension)
                    .with_fadeout_start(18.0)
                    .with_fadeout(1.6),
                Cue::new(MenuTrack::Victory)
                    .with_fadeout_start(14.0)
                    .with_fadeout(1.6),
            ],
            PlaylistKind::Highlight => vec![
                Cue::new(MenuTrack::Tension)
                    .with_offset(2.0)
                    .with_fadeout_start(6.0)
                    .with_fadeout(0.8),
                Cue::new(MenuTrack::Main)
                    .with_fadeout_start(8.0)
                    .with_fadeout(0.8),
                Cue::new(MenuTrack::Tension)
                    .with_fadeout_start(5.0)
                    .with_fadeout(0.8),
            ],
        };
        Self { kind, cues }
    }

    /// Tipo de playlist.
    pub fn kind(&self) -> PlaylistKind {
        self.kind
    }

    /// Cantidad de cues.
    pub fn len(&self) -> usize {
        self.cues.len()
    }

    /// ¿No tiene cues?
    pub fn is_empty(&self) -> bool {
        self.cues.is_empty()
    }

    /// Cues en orden.
    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }

    /// Cue por índice (sin dar la vuelta).
    pub fn cue(&self, index: usize) -> Option<Cue> {
        self.cues.get(index).copied()
    }

    /// Agrega un cue al final.
    pub fn push(&mut self, cue: Cue) {
        self.cues.push(cue);
    }

    /// Reemplaza la secuencia completa.
    pub fn set_cues(&mut self, cues: impl IntoIterator<Item = Cue>) {
        self.cues = cues.into_iter().collect();
    }

    /// Vacía la playlist.
    pub fn clear(&mut self) {
        self.cues.clear();
    }

    /// Duración de una vuelta completa de la playlist, en segundos.
    pub fn total_seconds(&self) -> f32 {
        self.cues.iter().map(|cue| cue.slot_seconds()).sum()
    }

    /// Qué cue suena en `seconds` (con el reloj dando vueltas) y cuánto hace
    /// que arrancó.
    pub fn cue_index_at(&self, seconds: f32) -> Option<(usize, f32)> {
        if self.cues.is_empty() {
            return None;
        }
        let total = self.total_seconds();
        if !(total.is_finite() && total > 0.0) || !seconds.is_finite() {
            return None;
        }
        let local = seconds.rem_euclid(total);
        let mut start = 0.0;
        for (index, cue) in self.cues.iter().enumerate() {
            let end = start + cue.slot_seconds();
            if local < end {
                return Some((index, local - start));
            }
            start = end;
        }
        // Por redondeo cayó justo en el borde: pertenece al último cue.
        let last = self.cues.len() - 1;
        Some((last, (local - start).max(0.0)))
    }
}

/// Reproductor de una playlist: mezcla los cues con sus fundidos.
///
/// Avanza con [`PlaylistPlayer::next_sample`] y da la vuelta
/// indefinidamente. Las pistas se sintetizan una sola vez al construirlo.
pub struct PlaylistPlayer {
    playlist: Playlist,
    sample_rate: u32,
    /// Reloj en muestras desde el inicio de la reproducción.
    clock: u64,
    /// Buffers de las pistas, indexados por [`MenuTrack::index`].
    tracks: [Vec<f32>; MenuTrack::COUNT],
}

impl PlaylistPlayer {
    /// Crea el reproductor y sintetiza las pistas a la frecuencia pedida.
    pub fn new(playlist: Playlist, sample_rate: u32) -> Self {
        let sample_rate = sample_rate.max(1);
        let tracks = std::array::from_fn(|index| {
            let track = MenuTrack::ALL[index];
            render_menu_music_track(track, sample_rate)
        });
        Self {
            playlist,
            sample_rate,
            clock: 0,
            tracks,
        }
    }

    /// Playlist que se está reproduciendo.
    pub fn playlist(&self) -> &Playlist {
        &self.playlist
    }

    /// Tipo de la playlist actual.
    pub fn kind(&self) -> PlaylistKind {
        self.playlist.kind()
    }

    /// Cambia de playlist y reinicia el reloj.
    pub fn set_playlist(&mut self, playlist: Playlist) {
        self.playlist = playlist;
        self.clock = 0;
    }

    /// Frecuencia de muestreo del reproductor.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Segundos reproducidos desde el inicio (con vueltas).
    pub fn clock_seconds(&self) -> f32 {
        self.clock as f32 / self.sample_rate as f32
    }

    /// Cue que suena ahora.
    pub fn current_cue(&self) -> Option<usize> {
        self.playlist
            .cue_index_at(self.clock_seconds())
            .map(|(index, _)| index)
    }

    /// Cuánto hace que arrancó el cue actual, en segundos.
    pub fn cue_elapsed_seconds(&self) -> f32 {
        self.playlist
            .cue_index_at(self.clock_seconds())
            .map_or(0.0, |(_, elapsed)| elapsed)
    }

    /// Reinicia la playlist desde el primer cue.
    pub fn reset(&mut self) {
        self.clock = 0;
    }

    /// Salta al arranque del cue siguiente (para pruebas y para la app).
    pub fn skip_to_next_cue(&mut self) {
        if let Some((index, elapsed)) = self.playlist.cue_index_at(self.clock_seconds()) {
            let remaining = (self.playlist.cues()[index].slot_seconds() - elapsed).max(0.0);
            let samples = (remaining * self.sample_rate as f32).ceil() as u64;
            self.clock = self.clock.saturating_add(samples.max(1));
        }
    }

    /// Muestra de una pista en `seconds` (con el loop dando vueltas).
    fn track_sample(&self, track: MenuTrack, seconds: f32) -> f32 {
        let samples = &self.tracks[track.index()];
        if samples.is_empty() {
            return 0.0;
        }
        let loop_seconds = samples.len() as f32 / self.sample_rate as f32;
        let wrapped = seconds.rem_euclid(loop_seconds.max(1e-6));
        let index = ((wrapped * self.sample_rate as f32) as usize).min(samples.len() - 1);
        samples[index]
    }

    /// Siguiente muestra mezclada de la playlist, en [-1, 1].
    pub fn next_sample(&mut self) -> f32 {
        let mut sample = 0.0;
        if !self.playlist.is_empty() {
            let seconds = self.clock_seconds();
            if let Some((mut index, mut elapsed)) = self.playlist.cue_index_at(seconds) {
                let count = self.playlist.len();
                for _ in 0..MAX_OVERLAPPING_CUES {
                    let cue = self.playlist.cues[index];
                    let gain = cue.gain_at(elapsed);
                    if gain > 0.0 {
                        sample += self.track_sample(cue.track, cue.offset_seconds + elapsed) * gain;
                    }
                    // ¿El cue anterior todavía se oye (solapamiento)?
                    let previous = (index + count - 1) % count;
                    let previous_elapsed = elapsed + self.playlist.cues[previous].slot_seconds();
                    if self.playlist.cues[previous].gain_at(previous_elapsed) <= 0.0 {
                        break;
                    }
                    index = previous;
                    elapsed = previous_elapsed;
                }
            }
        }
        self.clock = self.clock.wrapping_add(1);
        sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playlist_with(cues: impl IntoIterator<Item = Cue>) -> Playlist {
        let mut playlist = Playlist::new(PlaylistKind::Menu);
        playlist.set_cues(cues);
        playlist
    }

    #[test]
    fn fade_curves_are_complementary() {
        for step in 0..=100 {
            let progress = step as f32 / 100.0;
            let power = fade_in(progress).powi(2) + fade_out(progress).powi(2);
            assert!((power - 1.0).abs() < 1e-5, "potencia {power} en {progress}");
        }
        // Fuera de rango se recorta: las curvas nunca se salen de [0, 1].
        for value in [-3.0, -0.1, 0.0, 0.5, 1.0, 4.0] {
            assert!((0.0..=1.0).contains(&fade_in(value)));
            assert!((0.0..=1.0).contains(&fade_out(value)));
        }
        assert_eq!(fade_in(0.0), 0.0);
        assert!((fade_in(1.0) - 1.0).abs() < 1e-6);
        assert_eq!(fade_out(1.0), 0.0);
        assert!((fade_out(0.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn cue_gain_envelope_is_continuous_and_monotonic() {
        let cue = Cue::new(MenuTrack::Main)
            .with_fade_in(0.5)
            .with_fadeout_start(2.0)
            .with_fadeout(0.8);
        assert_eq!(cue.gain_at(0.0), 0.0);
        assert!((cue.gain_at(0.6) - 1.0).abs() < 1e-5);
        assert!(cue.gain_at(2.8) < 1e-5);
        assert_eq!(cue.gain_at(-1.0), 0.0);
        // Sube durante la entrada, se mantiene y baja durante la salida.
        let mut previous = 0.0;
        for step in 0..=500 {
            let t = step as f32 * 0.004;
            let gain = cue.gain_at(t);
            assert!((0.0..=1.0).contains(&gain), "ganancia {gain} en {t}");
            if t <= 0.5 {
                assert!(gain >= previous - 1e-6, "la entrada no sube en {t}");
            }
            if (2.0..=2.8).contains(&t) {
                assert!(gain <= previous + 1e-6, "la salida no baja en {t}");
            }
            // Continua: entre samples vecinos no hay saltos.
            assert!(
                (gain - previous).abs() < 0.05,
                "salto de {previous} a {gain} en {t}"
            );
            previous = gain;
        }
    }

    #[test]
    fn crossfade_keeps_energy_constant() {
        // Con fundidos de entrada y salida iguales, la suma de potencias es 1.
        let fade = 1.0;
        let first = Cue::new(MenuTrack::Main)
            .with_fade_in(fade)
            .with_fadeout_start(4.0)
            .with_fadeout(fade);
        let second = Cue::new(MenuTrack::Calm)
            .with_fade_in(fade)
            .with_fadeout_start(4.0)
            .with_fadeout(fade);
        for step in 0..=100 {
            let elapsed = step as f32 / 100.0;
            let out = first.gain_at(4.0 + elapsed);
            let into = second.gain_at(elapsed);
            let power = out * out + into * into;
            assert!(
                (power - 1.0).abs() < 1e-4,
                "potencia {power} a {elapsed}s del cruce"
            );
        }
    }

    #[test]
    fn playlist_rotates_in_order_and_wraps() {
        let playlist = Playlist::standard(PlaylistKind::Menu);
        assert_eq!(playlist.len(), MenuTrack::COUNT);
        let first = playlist.cue(0).expect("cue 0");
        let second = playlist.cue(1).expect("cue 1");
        let third = playlist.cue(2).expect("cue 2");
        assert_eq!(playlist.cue_index_at(0.0), Some((0, 0.0)));
        assert_eq!(
            playlist.cue_index_at(first.slot_seconds() - 0.01),
            Some((0, first.slot_seconds() - 0.01))
        );
        assert_eq!(playlist.cue_index_at(first.slot_seconds()), Some((1, 0.0)));
        assert_eq!(
            playlist.cue_index_at(first.slot_seconds() + second.slot_seconds()),
            Some((2, 0.0))
        );
        // Da la vuelta: el reloj es periódico.
        let total = playlist.total_seconds();
        assert_eq!(playlist.cue_index_at(total), Some((0, 0.0)));
        assert_eq!(
            playlist.cue_index_at(total + third.slot_seconds()),
            Some((0, third.slot_seconds()))
        );
        // Un reloj negativo también da la vuelta.
        assert_eq!(
            playlist.cue_index_at(-1.0),
            playlist.cue_index_at(total - 1.0)
        );
    }

    #[test]
    fn empty_playlist_has_no_cue() {
        let playlist = Playlist::new(PlaylistKind::Highlight);
        assert!(playlist.is_empty());
        assert_eq!(playlist.total_seconds(), 0.0);
        assert_eq!(playlist.cue_index_at(0.0), None);
        let mut player = PlaylistPlayer::new(playlist, 8_000);
        assert_eq!(player.current_cue(), None);
        assert_eq!(player.next_sample(), 0.0);
    }

    #[test]
    fn menu_and_highlight_playlists_differ() {
        let menu = Playlist::standard(PlaylistKind::Menu);
        let highlight = Playlist::standard(PlaylistKind::Highlight);
        assert_eq!(menu.kind(), PlaylistKind::Menu);
        assert_eq!(highlight.kind(), PlaylistKind::Highlight);
        assert!(!menu.is_empty() && !highlight.is_empty());
        assert_ne!(menu.total_seconds(), highlight.total_seconds());
        assert_ne!(menu.cues(), highlight.cues());
        for kind in PlaylistKind::ALL {
            let playlist = Playlist::standard(kind);
            assert!(playlist.total_seconds() > 0.0, "{kind:?} sin duración");
            for cue in playlist.cues() {
                assert!(
                    cue.gain_at(0.0) == 0.0,
                    "{kind:?}: el cue no entra desde cero"
                );
            }
        }
    }

    #[test]
    fn cue_builders_clamp_negatives() {
        let cue = Cue::new(MenuTrack::Tension)
            .with_offset(-3.0)
            .with_fade_in(-1.0)
            .with_fadeout_start(-2.0)
            .with_fadeout(-5.0)
            .with_fadeout_wait(-4.0);
        assert_eq!(cue.offset_seconds(), 0.0);
        assert_eq!(cue.fade_in_seconds(), 0.0);
        assert_eq!(cue.fadeout_start_seconds(), 0.0);
        assert_eq!(cue.fadeout_seconds(), 0.0);
        assert_eq!(cue.fadeout_wait_seconds(), 0.0);
        // Aun con todo en cero el cue tiene un tramo mínimo positivo.
        assert!(cue.slot_seconds() > 0.0);
        assert!(cue.end_seconds() > 0.0);
    }

    #[test]
    fn overlapping_fades_stay_continuous() {
        // Cue degenerado: la salida arranca antes de que termine la entrada.
        let cue = Cue::new(MenuTrack::Main)
            .with_fade_in(0.5)
            .with_fadeout_start(0.0)
            .with_fadeout(1.0);
        let mut previous = cue.gain_at(0.0);
        for step in 0..=1_000 {
            let gain = cue.gain_at(step as f32 * 0.001);
            assert!((0.0..=1.0).contains(&gain));
            assert!(
                (gain - previous).abs() < 0.05,
                "salto de {previous} a {gain}"
            );
            previous = gain;
        }
    }

    #[test]
    fn player_keeps_sound_across_transitions() {
        let sample_rate = 22_050u32;
        let playlist = playlist_with([
            Cue::new(MenuTrack::Main)
                .with_fadeout_start(0.5)
                .with_fadeout(0.25),
            Cue::new(MenuTrack::Calm)
                .with_fadeout_start(0.4)
                .with_fadeout(0.25),
        ]);
        let mut player = PlaylistPlayer::new(playlist, sample_rate);
        let total = (player.playlist().total_seconds() * sample_rate as f32) as usize;
        let samples: Vec<f32> = (0..total * 2).map(|_| player.next_sample()).collect();
        // Suena y nunca se sale de rango.
        let peak = samples
            .iter()
            .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        assert!(peak > 0.1, "la playlist quedó muda (pico {peak})");
        assert!(samples.iter().all(|sample| sample.abs() <= 1.0));
        // Sin cortes: en ventanas de 50 ms, después de la entrada inicial,
        // siempre hay señal (los crossfades nunca dejan silencio).
        let window = sample_rate as usize / 20;
        let skip = sample_rate as usize; // primer segundo: entrada
        for (index, chunk) in samples[skip..].chunks(window).enumerate() {
            let energy: f64 = chunk
                .iter()
                .map(|sample| (*sample as f64) * (*sample as f64))
                .sum();
            let rms = (energy / chunk.len().max(1) as f64).sqrt();
            assert!(rms > 1e-5, "silencio en la ventana {index}: rms {rms}");
        }
        // Determinista: el mismo reproductor produce las mismas muestras.
        let mut again = PlaylistPlayer::new(
            playlist_with([
                Cue::new(MenuTrack::Main)
                    .with_fadeout_start(0.5)
                    .with_fadeout(0.25),
                Cue::new(MenuTrack::Calm)
                    .with_fadeout_start(0.4)
                    .with_fadeout(0.25),
            ]),
            sample_rate,
        );
        let repeated: Vec<f32> = (0..total * 2).map(|_| again.next_sample()).collect();
        assert_eq!(samples, repeated);
    }

    #[test]
    fn player_advances_cues_and_loops() {
        let sample_rate = 8_000u32;
        let playlist = playlist_with([
            Cue::new(MenuTrack::Main)
                .with_fadeout_start(0.2)
                .with_fadeout(0.05),
            Cue::new(MenuTrack::Calm)
                .with_fadeout_start(0.2)
                .with_fadeout(0.05),
        ]);
        let mut player = PlaylistPlayer::new(playlist, sample_rate);
        assert_eq!(player.current_cue(), Some(0));
        // Consume el primer tramo: pasa al segundo cue.
        let frames = (0.2 * sample_rate as f32) as usize;
        for _ in 0..frames {
            player.next_sample();
        }
        assert_eq!(player.current_cue(), Some(1));
        // Salta al próximo y da la vuelta al primero.
        player.skip_to_next_cue();
        assert_eq!(player.current_cue(), Some(0));
        // Dos vueltas completas vuelven al primer cue.
        let total = (player.playlist().total_seconds() * sample_rate as f32) as usize;
        for _ in 0..total {
            player.next_sample();
        }
        assert_eq!(player.current_cue(), Some(0));
        assert!(player.clock_seconds() > 0.0);
    }

    #[test]
    fn player_switches_and_resets_playlist() {
        let mut player = PlaylistPlayer::new(Playlist::standard(PlaylistKind::Menu), 8_000);
        assert_eq!(player.kind(), PlaylistKind::Menu);
        for _ in 0..1_000 {
            player.next_sample();
        }
        player.set_playlist(Playlist::standard(PlaylistKind::Highlight));
        assert_eq!(player.kind(), PlaylistKind::Highlight);
        assert_eq!(player.clock_seconds(), 0.0);
        assert_eq!(player.current_cue(), Some(0));
        player.reset();
        assert_eq!(player.clock_seconds(), 0.0);
    }
}
