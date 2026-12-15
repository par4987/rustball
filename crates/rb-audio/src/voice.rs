//! Voz sintetizada para el relato del partido.
//!
//! La app ya muestra el relato en el HUD ([`CommentaryLine`]). Esta capa le da
//! VOZ: sintetiza cada línea a PCM, la cachea por frase y la encola en el
//! mezclador, que la reproduce por el bus de voz con su volumen/mute y con
//! ducking (la voz agacha el ambiente y los efectos agachan la voz para no
//! taparse entre sí).
//!
//! # Motores TTS offline para Windows (español)
//!
//! | motor | calidad | costo | licencia | decisión |
//! |-------|---------|-------|----------|----------|
//! | **Piper TTS** (neuronal, CPU) | buena, natural | decenas a cientos de ms por frase; se amortigua con la caché | binario MIT; cada modelo de voz trae su propia licencia (CC BY, CC BY-SA o dominio público, según el modelo) | **Elegido**: mejor calidad sin GPU y licencias compatibles |
//! | SAPI de Windows (voces del sistema) | robótica | muy bajo (motor del SO) | propietaria de Microsoft, incluida con Windows | Fallback: solo se usa si hay una voz en español instalada |
//! | espeak-ng | muy robótica | muy bajo | GPLv3 (motor) | Descartado por calidad y por licencia |
//!
//! Piper corre en CPU y sintetiza a WAV/PCM crudo, así que encaja con el motor
//! de audio (mono 44 100 Hz) sin sumar dependencias: se invoca el binario y se
//! lee su salida. SAPI es el plan B del sistema; espeak-ng no se integra.
//!
//! # Instalar el modelo de voz (Piper)
//!
//! El modelo NO se versiona (pesa decenas de MB y tiene su propia licencia).
//! Se descarga una vez:
//!
//! 1. Bajar el binario de Windows desde <https://github.com/rhasspy/piper/releases>
//!    (por ejemplo `piper_windows_amd64.zip`) y descomprimir `piper.exe`.
//! 2. Bajar una voz en español del catálogo
//!    <https://huggingface.co/rhasspy/piper-voices>: el par
//!    `<voz>.onnx` + `<voz>.onnx.json` (por ejemplo `es_ES-davefx-medium`).
//! 3. Dejarlos en alguna de estas ubicaciones convencionales:
//!
//!    ```text
//!    %LOCALAPPDATA%\rustball\tts\piper.exe
//!    %LOCALAPPDATA%\rustball\tts\models\<voz>.onnx
//!    %LOCALAPPDATA%\rustball\tts\models\<voz>.onnx.json
//!    ```
//!
//!    o en `assets\tts\models\` dentro del directorio del juego.
//! 4. Alternativa: apuntar las rutas a mano con las variables de entorno
//!    `RUSTBALL_PIPER_BIN` y `RUSTBALL_PIPER_MODEL`.
//!
//! Si no hay binario o modelo, el relato sigue funcionando como texto (y con
//! SAPI si hay una voz en español instalada): la app nunca se rompe por TTS.
//!
//! # Variables de entorno
//!
//! - `RUSTBALL_TTS`: `auto` (por defecto: Piper, si no SAPI en Windows, si no
//!   texto), `piper`, `sapi` u `off`.
//! - `RUSTBALL_PIPER_BIN` / `RUSTBALL_PIPER_MODEL`: rutas explícitas.
//! - `RUSTBALL_SAPI_VOICE`: nombre exacto de la voz SAPI (si no, se elige la
//!   primera voz habilitada en español).
//!
//! # Caché, prefijo y prioridad
//!
//! El relato rota pocas variantes por evento, así que sintetizar cada frase una
//! sola vez alcanza: [`VoiceCache`] guarda el PCM por texto (LRU acotada) y
//! [`VoiceQueue`] ordena lo pendiente por prioridad (un gol se dice antes que
//! una observación de posesión) sin repetir la misma frase.
//!
//! El prefijo dinámico (equipo o jugador) se cachea por separado del cuerpo de
//! la frase: cambiar el prefijo no invalida la frase ya sintetizada, y al
//! reproducir se concatenan prefijo + pausa breve + frase.
//!
//! # Tests
//!
//! Toda la lógica (cola, caché, prioridad, fallback) se prueba con un
//! proveedor falso y sin abrir dispositivo de audio. La detección del binario y
//! del modelo no se testea contra la máquina: depende del entorno.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::commentary::CommentaryLine;
use crate::stadium::StadiumEvent;
use crate::wav::{decode_wav, pcm16le_to_f32, resample_linear};

/// Frases (y prefijos) que la caché de voz recuerda a la vez.
pub const VOICE_CACHE_CAPACITY: usize = 64;

/// Pedidos de voz que pueden esperar turno a la vez.
pub const VOICE_QUEUE_CAPACITY: usize = 8;

/// Fallos seguidos de síntesis tras los cuales la voz se degrada a texto.
pub const VOICE_MAX_FAILURES: u32 = 2;

/// Silencio entre el prefijo y la frase, en segundos.
pub const VOICE_SEGMENT_GAP_SECONDS: f32 = 0.03;

/// Prioridad de un pedido de voz sin urgencia (texto suelto).
pub const VOICE_PRIORITY_NORMAL: u8 = 50;

/// Frecuencia de muestreo por defecto de un modelo Piper sin config.
pub const PIPER_DEFAULT_SAMPLE_RATE: u32 = 22_050;

/// Milisegundos que se espera a un motor TTS externo antes de matarlo.
const TTS_TIMEOUT_MS: u64 = 5_000;

/// Motor de síntesis de voz elegido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VoiceBackend {
    /// Piper TTS: modelo neuronal local en CPU.
    Piper,
    /// Voces SAPI del sistema (Windows).
    Sapi,
    /// Sin voz: el relato queda como texto (fallback final).
    TextOnly,
}

impl VoiceBackend {
    /// Cantidad de motores.
    pub const COUNT: usize = 3;

    /// Todos los motores, de mejor a peor calidad.
    pub const ALL: [VoiceBackend; VoiceBackend::COUNT] = [
        VoiceBackend::Piper,
        VoiceBackend::Sapi,
        VoiceBackend::TextOnly,
    ];

    /// Índice estable del motor.
    pub fn index(self) -> usize {
        match self {
            VoiceBackend::Piper => 0,
            VoiceBackend::Sapi => 1,
            VoiceBackend::TextOnly => 2,
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            VoiceBackend::Piper => "Piper (neuronal)",
            VoiceBackend::Sapi => "SAPI (Windows)",
            VoiceBackend::TextOnly => "Texto (sin voz)",
        }
    }

    /// ¿Este motor produce audio?
    pub fn is_synthesized(self) -> bool {
        !matches!(self, VoiceBackend::TextOnly)
    }
}

/// Preferencia de motor TTS pedida por configuración.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TtsPreference {
    /// El mejor disponible: Piper, si no SAPI en Windows, si no texto.
    Auto,
    /// Forzar Piper.
    Piper,
    /// Forzar SAPI.
    Sapi,
    /// Sin voz.
    Off,
}

impl TtsPreference {
    /// Variable de entorno que elige el motor.
    pub const ENV_VAR: &'static str = "RUSTBALL_TTS";

    /// Cantidad de preferencias.
    pub const COUNT: usize = 4;

    /// Todas las preferencias.
    pub const ALL: [TtsPreference; TtsPreference::COUNT] = [
        TtsPreference::Auto,
        TtsPreference::Piper,
        TtsPreference::Sapi,
        TtsPreference::Off,
    ];

    /// Parsea el valor de `RUSTBALL_TTS` (desconocido cae en `Auto`).
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "piper" => TtsPreference::Piper,
            "sapi" | "windows" => TtsPreference::Sapi,
            "off" | "none" | "text" | "texto" => TtsPreference::Off,
            _ => TtsPreference::Auto,
        }
    }
}

/// Resuelve el motor a usar según la preferencia y lo disponible.
///
/// Es determinista y no toca el sistema: la detección (binario, modelo, SAPI)
/// la hacen los proveedores y esto solo decide.
pub fn choose_backend(
    preference: TtsPreference,
    piper_available: bool,
    sapi_available: bool,
) -> VoiceBackend {
    match preference {
        TtsPreference::Off => VoiceBackend::TextOnly,
        TtsPreference::Piper => {
            if piper_available {
                VoiceBackend::Piper
            } else {
                VoiceBackend::TextOnly
            }
        }
        TtsPreference::Sapi => {
            if sapi_available {
                VoiceBackend::Sapi
            } else {
                VoiceBackend::TextOnly
            }
        }
        TtsPreference::Auto => {
            if piper_available {
                VoiceBackend::Piper
            } else if sapi_available {
                VoiceBackend::Sapi
            } else {
                VoiceBackend::TextOnly
            }
        }
    }
}

/// Proveedor de síntesis de voz (texto a PCM).
///
/// La implementación real es [`PiperTts`] o, en Windows, `SapiTts`. Los
/// tests usan un proveedor falso para no depender del dispositivo de audio ni
/// de voces instaladas.
pub trait TtsProvider {
    /// Nombre corto del proveedor para logs.
    fn name(&self) -> &'static str;

    /// Sintetiza `text` a PCM mono en `[-1, 1]` a `sample_rate` Hz.
    ///
    /// Devuelve `None` si no puede (motor ausente, texto vacío, error del
    /// proceso). Nunca debe entrar en pánico: el relato degrada a texto.
    fn synthesize(&mut self, text: &str, sample_rate: u32) -> Option<Vec<f32>>;
}

/// Proveedor sin voz: siempre falla y deja el relato como texto.
#[derive(Debug, Clone, Copy, Default)]
pub struct SilentTts;

impl TtsProvider for SilentTts {
    fn name(&self) -> &'static str {
        "silent"
    }

    fn synthesize(&mut self, _text: &str, _sample_rate: u32) -> Option<Vec<f32>> {
        None
    }
}

/// Caché LRU de PCM sintetizado, por texto normalizado.
///
/// Devuelve `Arc` para compartir la misma muestras entre la cola y quien las
/// reproduzca sin copiar el buffer.
#[derive(Debug, Clone)]
pub struct VoiceCache {
    capacity: usize,
    entries: HashMap<String, Arc<Vec<f32>>>,
    /// Claves de la menos a la más recientemente usada.
    order: VecDeque<String>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl VoiceCache {
    /// Caché con capacidad `capacity` (mínimo 1).
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: HashMap::new(),
            order: VecDeque::new(),
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Capacidad máxima.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Frases guardadas.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// ¿La caché está vacía?
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// ¿La clave está guardada (sin contar como uso)?
    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Busca una frase y la marca como la más reciente.
    pub fn get(&mut self, key: &str) -> Option<Arc<Vec<f32>>> {
        match self.entries.get(key).cloned() {
            Some(samples) => {
                self.hits = self.hits.wrapping_add(1);
                self.touch(key);
                Some(samples)
            }
            None => {
                self.misses = self.misses.wrapping_add(1);
                None
            }
        }
    }

    /// Guarda una frase (una clave existente se reemplaza y pasa al frente).
    pub fn insert(&mut self, key: impl Into<String>, samples: Vec<f32>) -> Arc<Vec<f32>> {
        let key = key.into();
        let samples = Arc::new(samples);
        if self.entries.insert(key.clone(), samples.clone()).is_some() {
            self.touch(&key);
            return samples;
        }
        self.order.push_back(key);
        while self.entries.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                if self.entries.remove(&oldest).is_some() {
                    self.evictions = self.evictions.wrapping_add(1);
                }
            }
        }
        samples
    }

    /// Aciertos de caché.
    pub fn hits(&self) -> u64 {
        self.hits
    }

    /// Fallos de caché.
    pub fn misses(&self) -> u64 {
        self.misses
    }

    /// Frases expulsadas por capacidad.
    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    /// Vacía la caché (los contadores se conservan).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    fn touch(&mut self, key: &str) {
        if let Some(index) = self.order.iter().position(|queued| queued == key) {
            if let Some(entry) = self.order.remove(index) {
                self.order.push_back(entry);
            }
        }
    }
}

/// Pedido de voz: qué decir y con qué prioridad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceRequest {
    /// Frase principal (cuerpo del relato).
    pub text: String,
    /// Prefijo dinámico opcional (equipo o jugador).
    pub prefix: Option<String>,
    /// Prioridad: más alta suena antes.
    pub priority: u8,
}

impl VoiceRequest {
    /// Pedido simple sin prefijo.
    pub fn new(text: impl Into<String>, priority: u8) -> Self {
        Self {
            text: text.into(),
            prefix: None,
            priority,
        }
    }

    /// Pedido a partir de una línea del relato.
    pub fn from_line(line: &CommentaryLine, prefix: Option<&str>) -> Self {
        Self {
            text: line.text.clone(),
            prefix: prefix
                .map(str::to_string)
                .filter(|prefix| !prefix.trim().is_empty()),
            priority: line_priority(line),
        }
    }

    /// Agrega (o reemplaza) el prefijo dinámico.
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        let prefix = prefix.into();
        self.prefix = (!prefix.trim().is_empty()).then_some(prefix);
        self
    }

    /// Texto completo que se pronuncia.
    pub fn spoken_text(&self) -> String {
        match &self.prefix {
            Some(prefix) => format!("{prefix} {}", self.text),
            None => self.text.clone(),
        }
    }
}

/// Prioridad de voz de una línea del relato.
///
/// Parte de la prioridad de su categoría (los hechos valen más que las
/// observaciones de contexto) y sube los momentos decisivos: un gol se dice
/// antes que cualquier otra cosa.
pub fn line_priority(line: &CommentaryLine) -> u8 {
    let base = line.category.priority();
    match line.event {
        Some(StadiumEvent::Goal { .. }) => base.saturating_add(10),
        Some(StadiumEvent::Penalty) => base.saturating_add(5),
        _ => base,
    }
}

/// Cola acotada de pedidos de voz ordenada por prioridad.
///
/// A igual prioridad respeta el orden de llegada, no repite el mismo texto y,
/// si se llena, descarta lo menos importante (lo más viejo entre lo de menor
/// prioridad). Un pedido nuevo que no supera a lo ya encolado se descarta.
#[derive(Debug, Clone)]
pub struct VoiceQueue {
    pending: Vec<VoiceRequest>,
    capacity: usize,
    dropped: u64,
}

impl VoiceQueue {
    /// Cola con capacidad `capacity` (mínimo 1).
    pub fn new(capacity: usize) -> Self {
        Self {
            pending: Vec::new(),
            capacity: capacity.max(1),
            dropped: 0,
        }
    }

    /// Capacidad máxima.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Pedidos esperando turno.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// ¿No hay nada esperando?
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Pedidos descartados (duplicados o por falta de lugar).
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Próximo pedido sin sacarlo.
    pub fn peek(&self) -> Option<&VoiceRequest> {
        self.pending.first()
    }

    /// Encola un pedido.
    ///
    /// Devuelve `false` si era un duplicado o si no entró por prioridad.
    pub fn push(&mut self, request: VoiceRequest) -> bool {
        let spoken = request.spoken_text();
        if self
            .pending
            .iter()
            .any(|queued| queued.spoken_text() == spoken)
        {
            self.dropped = self.dropped.wrapping_add(1);
            return false;
        }
        if self.pending.len() >= self.capacity {
            let lowest = self
                .pending
                .iter()
                .map(|queued| queued.priority)
                .min()
                .unwrap_or(0);
            if request.priority <= lowest {
                self.dropped = self.dropped.wrapping_add(1);
                return false;
            }
            // Saca el más viejo de los de menor prioridad.
            if let Some(index) = self
                .pending
                .iter()
                .rposition(|queued| queued.priority == lowest)
            {
                self.pending.remove(index);
                self.dropped = self.dropped.wrapping_add(1);
            }
        }
        // Inserción estable: detrás de los de igual prioridad.
        let index = self
            .pending
            .iter()
            .position(|queued| queued.priority < request.priority)
            .unwrap_or(self.pending.len());
        self.pending.insert(index, request);
        true
    }

    /// Saca el pedido de mayor prioridad (FIFO entre iguales).
    pub fn pop(&mut self) -> Option<VoiceRequest> {
        if self.pending.is_empty() {
            None
        } else {
            Some(self.pending.remove(0))
        }
    }

    /// Vacía la cola.
    pub fn clear(&mut self) {
        self.pending.clear();
    }
}

/// Clip de voz listo para reproducir.
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceClip {
    /// Muestras mono en `[-1, 1]` a la frecuencia del motor.
    pub samples: Vec<f32>,
    /// Texto pronunciado (para logs y QA).
    pub text: String,
    /// Prioridad del pedido que lo originó.
    pub priority: u8,
}

impl VoiceClip {
    /// Codifica el clip como WAV PCM 16-bit mono (para QA y exportación).
    pub fn to_wav(&self, sample_rate: u32) -> Vec<u8> {
        crate::wav::encode_wav(&self.samples, sample_rate)
    }
}

/// Motor de voz del relato: proveedor TTS + caché + cola con prioridad.
///
/// Es independiente del dispositivo de audio: `next_clip` devuelve PCM y el
/// mezclador se encarga de reproducirlo.
pub struct VoiceEngine {
    enabled: bool,
    backend: VoiceBackend,
    provider: Box<dyn TtsProvider>,
    cache: VoiceCache,
    queue: VoiceQueue,
    sample_rate: u32,
    /// Prefijo dinámico aplicado a las líneas que se encolan solas.
    prefix: Option<String>,
    played: u64,
    failed: u64,
    consecutive_failures: u32,
}

impl VoiceEngine {
    /// Motor a partir del entorno (detección de Piper/SAPI).
    ///
    /// Nunca falla: si no hay motor disponible queda en modo texto.
    pub fn from_environment(sample_rate: u32) -> Self {
        let preference = std::env::var(TtsPreference::ENV_VAR)
            .map(|value| TtsPreference::parse(&value))
            .unwrap_or(TtsPreference::Auto);
        let piper = PiperTts::detect();
        #[cfg(windows)]
        let sapi = SapiTts::detect();
        #[cfg(not(windows))]
        let sapi_available = false;
        #[cfg(windows)]
        let sapi_available = sapi.is_some();
        let backend = choose_backend(preference, piper.is_some(), sapi_available);
        let provider: Box<dyn TtsProvider> = match backend {
            VoiceBackend::Piper => match piper {
                Some(piper) => Box::new(piper),
                None => Box::new(SilentTts),
            },
            VoiceBackend::Sapi => {
                #[cfg(windows)]
                {
                    match sapi {
                        Some(sapi) => Box::new(sapi),
                        None => Box::new(SilentTts),
                    }
                }
                #[cfg(not(windows))]
                {
                    Box::new(SilentTts)
                }
            }
            VoiceBackend::TextOnly => Box::new(SilentTts),
        };
        Self::with_provider(backend, provider, sample_rate)
    }

    /// Motor sin voz (modo texto), útil para tests y entornos sin TTS.
    pub fn silent(sample_rate: u32) -> Self {
        Self::with_provider(VoiceBackend::TextOnly, Box::new(SilentTts), sample_rate)
    }

    /// Motor con un proveedor propio (tests, integraciones).
    pub fn with_provider(
        backend: VoiceBackend,
        provider: Box<dyn TtsProvider>,
        sample_rate: u32,
    ) -> Self {
        Self {
            enabled: true,
            backend,
            provider,
            cache: VoiceCache::new(VOICE_CACHE_CAPACITY),
            queue: VoiceQueue::new(VOICE_QUEUE_CAPACITY),
            sample_rate: sample_rate.max(1),
            prefix: None,
            played: 0,
            failed: 0,
            consecutive_failures: 0,
        }
    }

    /// Cambia el proveedor (por ejemplo para forzar SAPI o un fake de test).
    pub fn set_provider(&mut self, backend: VoiceBackend, provider: Box<dyn TtsProvider>) {
        self.backend = backend;
        self.provider = provider;
        self.consecutive_failures = 0;
    }

    /// Motor elegido.
    pub fn backend(&self) -> VoiceBackend {
        self.backend
    }

    /// ¿Hay síntesis real (Piper o SAPI)?
    pub fn is_available(&self) -> bool {
        self.backend.is_synthesized()
    }

    /// Prende o apaga la voz (apagada el relato sigue como texto).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// ¿La voz está prendida?
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Frecuencia a la que se entrega el PCM.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Prefijo dinámico (equipo/jugador) para las líneas encoladas solas.
    pub fn set_prefix(&mut self, prefix: impl Into<String>) {
        let prefix = prefix.into();
        self.prefix = (!prefix.trim().is_empty()).then_some(prefix);
    }

    /// Quita el prefijo dinámico.
    pub fn clear_prefix(&mut self) {
        self.prefix = None;
    }

    /// Prefijo actual.
    pub fn prefix(&self) -> Option<&str> {
        self.prefix.as_deref()
    }

    /// Encola una línea del relato (con el prefijo actual).
    pub fn enqueue_line(&mut self, line: &CommentaryLine) -> bool {
        self.enqueue(VoiceRequest::from_line(line, self.prefix.as_deref()))
    }

    /// Encola texto suelto.
    pub fn enqueue_text(&mut self, text: impl Into<String>, priority: u8) -> bool {
        let mut request = VoiceRequest::new(text, priority);
        if let Some(prefix) = self.prefix.clone() {
            request = request.with_prefix(prefix);
        }
        self.enqueue(request)
    }

    /// Encola un pedido si la voz está prendida.
    pub fn enqueue(&mut self, request: VoiceRequest) -> bool {
        if !self.enabled || !self.is_available() || request.text.trim().is_empty() {
            return false;
        }
        self.queue.push(request)
    }

    /// Sintetiza el próximo pedido (si hay) y devuelve el clip listo.
    ///
    /// Los pedidos que fallan se descartan y se cuenta el fallo: la cola nunca
    /// se traba por una frase que el motor no puede sintetizar. El prefijo es
    /// opcional: si falla, se dice igual la frase principal.
    pub fn next_clip(&mut self) -> Option<VoiceClip> {
        while let Some(request) = self.queue.pop() {
            if let Some(clip) = self.synthesize_request(&request) {
                self.consecutive_failures = 0;
                self.played = self.played.wrapping_add(1);
                return Some(clip);
            }
            self.failed = self.failed.wrapping_add(1);
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            if self.consecutive_failures >= VOICE_MAX_FAILURES {
                // El motor no está sirviendo: se degrada a texto y no se
                // vuelve a intentar (evita repetir el costo en cada frase).
                self.degrade_to_text();
            }
        }
        None
    }

    /// Pedidos esperando turno.
    pub fn pending(&self) -> usize {
        self.queue.len()
    }

    /// Caché de frases.
    pub fn cache(&self) -> &VoiceCache {
        &self.cache
    }

    /// Cola de pedidos.
    pub fn queue(&self) -> &VoiceQueue {
        &self.queue
    }

    /// Clips sintetizados con éxito.
    pub fn played(&self) -> u64 {
        self.played
    }

    /// Pedidos que no se pudieron sintetizar.
    pub fn failed(&self) -> u64 {
        self.failed
    }

    /// Vacía la cola (la caché queda).
    pub fn clear(&mut self) {
        self.queue.clear();
    }

    fn degrade_to_text(&mut self) {
        self.backend = VoiceBackend::TextOnly;
        self.provider = Box::new(SilentTts);
        self.queue.clear();
    }

    fn synthesize_request(&mut self, request: &VoiceRequest) -> Option<VoiceClip> {
        let phrase = self.synthesize_segment(&request.text)?;
        let mut samples = Vec::with_capacity(phrase.len());
        if let Some(prefix) = request.prefix.as_deref() {
            if let Some(prefix_samples) = self.synthesize_segment(prefix) {
                samples.extend_from_slice(&prefix_samples);
                let gap = (self.sample_rate as f32 * VOICE_SEGMENT_GAP_SECONDS) as usize;
                samples.resize(samples.len() + gap, 0.0);
            }
        }
        samples.extend_from_slice(&phrase);
        Some(VoiceClip {
            samples,
            text: request.spoken_text(),
            priority: request.priority,
        })
    }

    fn synthesize_segment(&mut self, text: &str) -> Option<Arc<Vec<f32>>> {
        if text.trim().is_empty() {
            return None;
        }
        let key = normalize_text(text);
        if let Some(samples) = self.cache.get(&key) {
            return Some(samples);
        }
        let samples = self.provider.synthesize(text, self.sample_rate)?;
        if samples.is_empty() {
            return None;
        }
        Some(self.cache.insert(key, samples))
    }
}

impl std::fmt::Debug for VoiceEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceEngine")
            .field("enabled", &self.enabled)
            .field("backend", &self.backend)
            .field("provider", &self.provider.name())
            .field("pending", &self.queue.len())
            .field("cached", &self.cache.len())
            .finish()
    }
}

/// Normaliza el texto para usarlo como clave de caché.
///
/// Recorta y colapsa espacios: la misma frase con distinto espaciado comparte
/// entrada (y el PCM sintetizado no cambia por eso).
pub fn normalize_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Piper TTS: modelo neuronal local en CPU.
///
/// Invoca el binario `piper` con `--output-raw` (PCM 16-bit mono a la
/// frecuencia del modelo), le pasa el texto por stdin y remuestrea a la
/// frecuencia del motor. La frecuencia del modelo se lee de su `.onnx.json`.
#[derive(Debug, Clone)]
pub struct PiperTts {
    bin: PathBuf,
    model: PathBuf,
    model_sample_rate: u32,
}

impl PiperTts {
    /// Variable con la ruta del binario de Piper.
    pub const BIN_ENV: &'static str = "RUSTBALL_PIPER_BIN";

    /// Variable con la ruta del modelo `.onnx`.
    pub const MODEL_ENV: &'static str = "RUSTBALL_PIPER_MODEL";

    /// Busca binario y modelo en el entorno y en las rutas convencionales.
    pub fn detect() -> Option<Self> {
        let bin = detect_piper_binary()?;
        let model = detect_piper_model()?;
        Some(Self::new(bin, model))
    }

    /// Proveedor con rutas explícitas (no verifica que existan).
    pub fn new(bin: impl Into<PathBuf>, model: impl Into<PathBuf>) -> Self {
        let model = model.into();
        let model_sample_rate = model_sample_rate(&model);
        Self {
            bin: bin.into(),
            model,
            model_sample_rate,
        }
    }

    /// Ruta del binario.
    pub fn bin(&self) -> &Path {
        &self.bin
    }

    /// Ruta del modelo.
    pub fn model(&self) -> &Path {
        &self.model
    }

    /// Frecuencia de muestreo del modelo (leída de su `.onnx.json`).
    pub fn model_sample_rate(&self) -> u32 {
        self.model_sample_rate
    }
}

impl TtsProvider for PiperTts {
    fn name(&self) -> &'static str {
        "piper"
    }

    fn synthesize(&mut self, text: &str, sample_rate: u32) -> Option<Vec<f32>> {
        let text = text.replace(['\r', '\n'], " ");
        let mut child = std::process::Command::new(&self.bin)
            .arg("--model")
            .arg(&self.model)
            .arg("--output-raw")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        let written = match child.stdin.take() {
            Some(mut stdin) => {
                use std::io::Write;
                stdin
                    .write_all(text.as_bytes())
                    .and_then(|_| stdin.write_all(b"\n"))
                    .is_ok()
            }
            None => false,
        };
        let output = child.wait_with_output().ok()?;
        if !written || !output.status.success() {
            return None;
        }
        let samples = pcm16le_to_f32(&output.stdout);
        if samples.is_empty() {
            return None;
        }
        Some(resample_linear(
            &samples,
            self.model_sample_rate,
            sample_rate.max(1),
        ))
    }
}

/// SAPI de Windows: voces del sistema.
///
/// Se usa a través de la pila de voz de Windows (`System.Speech`, que expone
/// las voces SAPI) en un proceso de PowerShell: así no hace falta COM manual ni
/// dependencias externas. Solo sintetiza si hay una voz habilitada en español
/// (o la pedida con `RUSTBALL_SAPI_VOICE`); si no, falla y el relato queda como
/// texto. Es el fallback, no el motor principal.
#[cfg(windows)]
#[derive(Debug, Clone)]
pub struct SapiTts {
    executable: PathBuf,
    voice: Option<String>,
}

#[cfg(windows)]
impl SapiTts {
    /// Variable con el nombre exacto de la voz SAPI a usar.
    pub const VOICE_ENV: &'static str = "RUSTBALL_SAPI_VOICE";

    /// Detecta PowerShell (el puente a las voces del sistema).
    pub fn detect() -> Option<Self> {
        let executable = find_in_path("powershell").or_else(|| find_in_path("pwsh"))?;
        Some(Self {
            executable,
            voice: std::env::var(Self::VOICE_ENV)
                .ok()
                .filter(|voice| !voice.trim().is_empty()),
        })
    }

    /// Ruta del intérprete de PowerShell.
    pub fn executable(&self) -> &Path {
        &self.executable
    }

    /// Voz pedida por entorno.
    pub fn voice(&self) -> Option<&str> {
        self.voice.as_deref()
    }
}

#[cfg(windows)]
impl TtsProvider for SapiTts {
    fn name(&self) -> &'static str {
        "sapi"
    }

    fn synthesize(&mut self, text: &str, sample_rate: u32) -> Option<Vec<f32>> {
        synthesize_with_sapi(&self.executable, self.voice.as_deref(), text, sample_rate)
    }
}

/// Script de PowerShell que sintetiza a WAV con la voz SAPI en español.
///
/// Las rutas y el texto van por variables de entorno para no escaparlos.
#[cfg(windows)]
const SAPI_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voices = @($synth.GetInstalledVoices() | Where-Object { $_.Enabled })
$wanted = $env:RUSTBALL_TTS_VOICE
$pick = $null
if ($wanted) { $pick = $voices | Where-Object { $_.VoiceInfo.Name -eq $wanted } | Select-Object -First 1 }
if (-not $pick) { $pick = $voices | Where-Object { $_.VoiceInfo.Culture.TwoLetterISOLanguageName -eq 'es' } | Select-Object -First 1 }
if (-not $pick) { exit 3 }
$synth.SelectVoice($pick.VoiceInfo.Name)
$synth.SetOutputToWaveFile($env:RUSTBALL_TTS_WAV)
$text = [IO.File]::ReadAllText($env:RUSTBALL_TTS_TEXT, [Text.Encoding]::UTF8)
$synth.Speak($text)
$synth.SetOutputToNull()
$synth.Dispose()
"#;

#[cfg(windows)]
fn synthesize_with_sapi(
    executable: &Path,
    voice: Option<&str>,
    text: &str,
    sample_rate: u32,
) -> Option<Vec<f32>> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let process_id = std::process::id();
    let dir = std::env::temp_dir();
    let wav_path = dir.join(format!("rustball_tts_{process_id}_{id}.wav"));
    let text_path = dir.join(format!("rustball_tts_{process_id}_{id}.txt"));
    std::fs::write(&text_path, text).ok()?;

    let child = std::process::Command::new(executable)
        .args(["-NoProfile", "-NonInteractive", "-Command", SAPI_SCRIPT])
        .env("RUSTBALL_TTS_WAV", &wav_path)
        .env("RUSTBALL_TTS_TEXT", &text_path)
        .env("RUSTBALL_TTS_VOICE", voice.unwrap_or(""))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok();

    let mut child = match child {
        Some(child) => child,
        None => {
            let _ = std::fs::remove_file(&text_path);
            return None;
        }
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(TTS_TIMEOUT_MS);
    let finished = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            _ => {
                // Sin voz instalada el motor puede colgarse: se corta y se degrada.
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let decoded = match finished {
        Some(status) if status.success() => std::fs::read(&wav_path)
            .ok()
            .and_then(|bytes| decode_wav(&bytes)),
        _ => None,
    };
    let _ = std::fs::remove_file(&wav_path);
    let _ = std::fs::remove_file(&text_path);
    let decoded = decoded?;
    if decoded.samples.is_empty() {
        return None;
    }
    Some(resample_linear(
        &decoded.samples,
        decoded.sample_rate,
        sample_rate.max(1),
    ))
}

/// Busca el binario de Piper: entorno, PATH y rutas convencionales.
fn detect_piper_binary() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os(PiperTts::BIN_ENV) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
        if let Some(found) = find_in_path(&path.to_string_lossy()) {
            return Some(found);
        }
    }
    if let Some(found) = find_in_path("piper") {
        return Some(found);
    }
    for dir in piper_dirs() {
        for name in ["piper.exe", "piper"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Busca el modelo de Piper: entorno y directorios convencionales.
fn detect_piper_model() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os(PiperTts::MODEL_ENV) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    for dir in piper_dirs() {
        let models_dir = dir.join("models");
        let entries = match std::fs::read_dir(&models_dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        let models: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("onnx"))
            })
            .collect();
        if let Some(model) = pick_model(models) {
            return Some(model);
        }
    }
    None
}

/// Directorios donde se buscan binario y modelos.
fn piper_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(Path::new(&local).join("rustball").join("tts"));
    }
    dirs.push(PathBuf::from("assets").join("tts"));
    dirs.push(PathBuf::from("tools").join("piper"));
    dirs
}

/// Elige el modelo a usar entre los encontrados.
///
/// Prefiere las voces en español (archivo que empieza con `es`) y, a igualdad,
/// el orden alfabético: la detección es determinista aunque el sistema de
/// archivos no lo sea.
pub fn pick_model(models: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let mut models: Vec<PathBuf> = models.into_iter().collect();
    models.sort();
    models.dedup();
    models.into_iter().min_by_key(|path| {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        (if name.starts_with("es") { 0u8 } else { 1u8 }, name)
    })
}

/// Frecuencia de muestreo declarada por el modelo (`.onnx.json`), o la de
/// [`PIPER_DEFAULT_SAMPLE_RATE`] si no se puede leer.
pub fn model_sample_rate(model: &Path) -> u32 {
    let mut config = model.as_os_str().to_owned();
    config.push(".json");
    let config = PathBuf::from(config);
    std::fs::read_to_string(config)
        .ok()
        .and_then(|text| parse_model_sample_rate(&text))
        .unwrap_or(PIPER_DEFAULT_SAMPLE_RATE)
}

/// Extrae `"sample_rate": N` del JSON de configuración del modelo.
///
/// Es un parser mínimo a propósito: no queremos sumar una dependencia de JSON
/// solo para leer un número.
pub fn parse_model_sample_rate(json: &str) -> Option<u32> {
    let key = json.find("\"sample_rate\"")?;
    let rest = &json[key + "\"sample_rate\"".len()..];
    let colon = rest.find(':')?;
    let digits: String = rest[colon + 1..]
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits
        .parse::<u32>()
        .ok()
        .filter(|rate| (8_000..=192_000).contains(rate))
}

/// Busca un ejecutable en el PATH (o una ruta directa).
fn find_in_path(program: &str) -> Option<PathBuf> {
    let path = Path::new(program);
    if path.components().count() > 1 {
        return path.is_file().then(|| path.to_path_buf());
    }
    let extensions: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    let search_path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&search_path) {
        for extension in extensions {
            let candidate = dir.join(format!("{program}{extension}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::narrative::NarrativeCategory;
    use crate::stadium::Scoreline;

    /// Proveedor falso: registra los textos pedidos y falla los indicados.
    struct FakeTts {
        log: Rc<RefCell<Vec<String>>>,
        fail: Vec<String>,
        samples: Vec<f32>,
    }

    impl FakeTts {
        fn new(log: Rc<RefCell<Vec<String>>>, samples: Vec<f32>) -> Self {
            Self {
                log,
                fail: Vec::new(),
                samples,
            }
        }

        fn failing(mut self, texts: impl IntoIterator<Item = &'static str>) -> Self {
            self.fail = texts.into_iter().map(str::to_string).collect();
            self
        }
    }

    impl TtsProvider for FakeTts {
        fn name(&self) -> &'static str {
            "fake"
        }

        fn synthesize(&mut self, text: &str, _sample_rate: u32) -> Option<Vec<f32>> {
            self.log.borrow_mut().push(text.to_string());
            if self.fail.iter().any(|failed| failed == text) {
                return None;
            }
            Some(self.samples.clone())
        }
    }

    fn line(text: &str, category: NarrativeCategory) -> CommentaryLine {
        CommentaryLine {
            at: 0.0,
            event: None,
            scoreline: Scoreline::DRAW,
            text: text.to_string(),
            category,
        }
    }

    fn engine_with_fake(samples: Vec<f32>) -> (VoiceEngine, Rc<RefCell<Vec<String>>>) {
        let log = Rc::new(RefCell::new(Vec::new()));
        let fake = FakeTts::new(log.clone(), samples);
        (
            VoiceEngine::with_provider(VoiceBackend::Piper, Box::new(fake), 44_100),
            log,
        )
    }

    #[test]
    fn backend_catalog_is_complete() {
        assert_eq!(VoiceBackend::ALL.len(), VoiceBackend::COUNT);
        let mut indices: Vec<usize> = VoiceBackend::ALL.iter().map(|b| b.index()).collect();
        indices.sort_unstable();
        indices.dedup();
        assert_eq!(indices.len(), VoiceBackend::COUNT);
        let mut labels: Vec<&str> = VoiceBackend::ALL.iter().map(|b| b.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), VoiceBackend::COUNT);
        assert!(!VoiceBackend::TextOnly.is_synthesized());
        assert!(VoiceBackend::Piper.is_synthesized());
        assert_eq!(TtsPreference::ALL.len(), TtsPreference::COUNT);
    }

    #[test]
    fn preference_parsing_is_case_insensitive_and_total() {
        assert_eq!(TtsPreference::parse("Piper"), TtsPreference::Piper);
        assert_eq!(TtsPreference::parse(" SAPI "), TtsPreference::Sapi);
        assert_eq!(TtsPreference::parse("windows"), TtsPreference::Sapi);
        assert_eq!(TtsPreference::parse("off"), TtsPreference::Off);
        assert_eq!(TtsPreference::parse("texto"), TtsPreference::Off);
        assert_eq!(TtsPreference::parse("auto"), TtsPreference::Auto);
        assert_eq!(TtsPreference::parse("cualquier cosa"), TtsPreference::Auto);
        assert_eq!(TtsPreference::parse(""), TtsPreference::Auto);
    }

    #[test]
    fn backend_selection_prefers_the_best_available() {
        use TtsPreference::*;
        assert_eq!(choose_backend(Auto, true, true), VoiceBackend::Piper);
        assert_eq!(choose_backend(Auto, false, true), VoiceBackend::Sapi);
        assert_eq!(choose_backend(Auto, false, false), VoiceBackend::TextOnly);
        assert_eq!(choose_backend(Piper, true, true), VoiceBackend::Piper);
        assert_eq!(choose_backend(Piper, false, true), VoiceBackend::TextOnly);
        assert_eq!(choose_backend(Sapi, true, true), VoiceBackend::Sapi);
        assert_eq!(choose_backend(Sapi, true, false), VoiceBackend::TextOnly);
        assert_eq!(choose_backend(Off, true, true), VoiceBackend::TextOnly);
    }

    #[test]
    fn cache_reuses_and_evicts_least_recently_used() {
        let mut cache = VoiceCache::new(2);
        assert!(cache.is_empty());
        cache.insert("a", vec![0.1]);
        cache.insert("b", vec![0.2]);
        assert_eq!(cache.len(), 2);
        assert!(cache.contains("a"));
        // "a" se usa: "b" pasa a ser el más viejo.
        let a = cache.get("a").expect("a está");
        assert_eq!(a.as_slice(), &[0.1]);
        assert_eq!(cache.hits(), 1);
        assert!(cache.get("zzz").is_none());
        assert_eq!(cache.misses(), 1);
        cache.insert("c", vec![0.3]);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.evictions(), 1);
        assert!(cache.contains("a"), "a se usó y no debía salir");
        assert!(!cache.contains("b"), "b era la menos reciente");
        assert!(cache.contains("c"));
    }

    #[test]
    fn cache_capacity_is_at_least_one_and_clear_keeps_stats() {
        let mut cache = VoiceCache::new(0);
        assert_eq!(cache.capacity(), 1);
        cache.insert("a", vec![0.0]);
        cache.insert("b", vec![0.0]);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.evictions(), 1);
        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.evictions(), 1);
    }

    #[test]
    fn queue_orders_by_priority_then_fifo() {
        let mut queue = VoiceQueue::new(8);
        assert!(queue.push(VoiceRequest::new("contexto", 30)));
        assert!(queue.push(VoiceRequest::new("gol", 110)));
        assert!(queue.push(VoiceRequest::new("remate", 100)));
        assert!(queue.push(VoiceRequest::new("contexto 2", 30)));
        assert_eq!(queue.len(), 4);
        assert_eq!(queue.pop().map(|r| r.text), Some("gol".to_string()));
        assert_eq!(queue.pop().map(|r| r.text), Some("remate".to_string()));
        // A igual prioridad, orden de llegada.
        assert_eq!(queue.pop().map(|r| r.text), Some("contexto".to_string()));
        assert_eq!(queue.pop().map(|r| r.text), Some("contexto 2".to_string()));
        assert!(queue.pop().is_none());
    }

    #[test]
    fn queue_dedupes_the_same_spoken_text() {
        let mut queue = VoiceQueue::new(8);
        assert!(queue.push(VoiceRequest::new("falta", 100)));
        assert!(!queue.push(VoiceRequest::new("falta", 100)));
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.dropped(), 1);
        // Con prefijo distinto el texto hablado cambia: no es duplicado.
        assert!(queue.push(VoiceRequest::new("falta", 100).with_prefix("Río Plate")));
        assert_eq!(queue.len(), 2);
    }

    #[test]
    fn queue_is_bounded_and_drops_the_least_important() {
        let mut queue = VoiceQueue::new(2);
        assert!(queue.push(VoiceRequest::new("baja", 30)));
        assert!(queue.push(VoiceRequest::new("alta", 100)));
        // Entra una prioridad media: se descarta la más baja y vieja.
        assert!(queue.push(VoiceRequest::new("media", 60)));
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.dropped(), 1);
        assert_eq!(queue.pop().map(|r| r.text), Some("alta".to_string()));
        assert_eq!(queue.pop().map(|r| r.text), Some("media".to_string()));
        // Llena de prioridades altas, una nueva más baja no entra.
        let mut queue = VoiceQueue::new(2);
        queue.push(VoiceRequest::new("alta 1", 100));
        queue.push(VoiceRequest::new("alta 2", 100));
        assert!(!queue.push(VoiceRequest::new("baja", 10)));
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.dropped(), 1);
        queue.clear();
        assert!(queue.is_empty());
    }

    #[test]
    fn line_priority_ranks_events_above_context() {
        let context = line("posesión", NarrativeCategory::Possession);
        let event = line("remate", NarrativeCategory::Event);
        let goal = CommentaryLine {
            event: Some(StadiumEvent::Goal { home: true }),
            ..line("¡Gol!", NarrativeCategory::Event)
        };
        let penalty = CommentaryLine {
            event: Some(StadiumEvent::Penalty),
            ..line("¡Penal!", NarrativeCategory::Event)
        };
        assert!(line_priority(&event) > line_priority(&context));
        assert!(line_priority(&goal) > line_priority(&event));
        assert!(line_priority(&penalty) > line_priority(&event));
        assert!(line_priority(&penalty) < line_priority(&goal));
    }

    #[test]
    fn text_is_normalized_for_the_cache_key() {
        assert_eq!(normalize_text("  hola   mundo \n"), "hola mundo");
        assert_eq!(normalize_text("hola mundo"), "hola mundo");
        assert_eq!(normalize_text("   "), "");
    }

    #[test]
    fn clip_exports_wav() {
        let clip = VoiceClip {
            samples: vec![0.0, 0.5, -0.5],
            text: "prueba".to_string(),
            priority: 50,
        };
        let wav = clip.to_wav(22_050);
        let decoded = crate::wav::decode_wav(&wav).expect("WAV válido");
        assert_eq!(decoded.sample_rate, 22_050);
        assert_eq!(decoded.samples.len(), clip.samples.len());
    }

    #[test]
    fn prefix_is_cached_separately_from_the_phrase() {
        let (mut engine, log) = engine_with_fake(vec![0.5; 10]);
        assert!(engine.enqueue_line(&line("buen pase", NarrativeCategory::Passing)));
        // Cambiar el prefijo dinámico no invalida la frase.
        engine.set_prefix("Río Plate");
        assert!(engine.enqueue_line(&line("buen pase", NarrativeCategory::Passing)));
        engine.set_prefix("Boca del Sur");
        assert!(engine.enqueue_line(&line("buen pase", NarrativeCategory::Passing)));
        assert_eq!(engine.pending(), 3);

        let first = engine.next_clip().expect("primer clip");
        // Sin prefijo el clip es solo la frase sintetizada.
        assert_eq!(first.samples, vec![0.5; 10]);
        assert_eq!(first.text, "buen pase");

        let second = engine.next_clip().expect("segundo clip");
        // Prefijo + pausa + frase.
        assert_eq!(second.text, "Río Plate buen pase");
        let gap = (44_100.0 * VOICE_SEGMENT_GAP_SECONDS) as usize;
        assert_eq!(second.samples.len(), 10 + gap + 10);
        assert_eq!(&second.samples[..10], &[0.5; 10]);
        assert!(second.samples[10..10 + gap].iter().all(|s| *s == 0.0));

        let third = engine.next_clip().expect("tercer clip");
        assert_eq!(third.text, "Boca del Sur buen pase");

        // "buen pase" se sintetizó una sola vez; cada prefijo, una vez.
        let log = log.borrow();
        assert_eq!(log.iter().filter(|text| *text == "buen pase").count(), 1);
        assert_eq!(log.iter().filter(|text| *text == "Río Plate").count(), 1);
        assert_eq!(log.iter().filter(|text| *text == "Boca del Sur").count(), 1);
        assert_eq!(engine.cache().hits(), 2, "los clips 2 y 3 reusan la frase");
        assert_eq!(engine.played(), 3);
        assert_eq!(engine.failed(), 0);
    }

    #[test]
    fn failed_synthesis_is_counted_and_the_queue_drains() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let fake = FakeTts::new(log.clone(), vec![0.25; 4]).failing(["frase rota"]);
        let mut engine = VoiceEngine::with_provider(VoiceBackend::Piper, Box::new(fake), 44_100);
        assert!(engine.enqueue_text("frase rota", 100));
        assert!(engine.enqueue_text("frase buena", 50));
        let clip = engine.next_clip().expect("la segunda frase se sintetiza");
        assert_eq!(clip.text, "frase buena");
        assert_eq!(engine.failed(), 1);
        assert_eq!(engine.played(), 1);
        assert!(engine.next_clip().is_none());
        assert_eq!(engine.pending(), 0);
        // La frase rota no quedó cacheada.
        assert_eq!(engine.cache().len(), 1);
        assert!(engine.cache().contains("frase buena"));
    }

    #[test]
    fn repeated_failures_degrade_to_text() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let fake = FakeTts::new(log, vec![0.1; 4]).failing(["a", "b"]);
        let mut engine = VoiceEngine::with_provider(VoiceBackend::Piper, Box::new(fake), 44_100);
        assert!(engine.enqueue_text("a", 100));
        assert!(engine.enqueue_text("b", 100));
        assert!(engine.next_clip().is_none());
        assert_eq!(engine.failed(), VOICE_MAX_FAILURES as u64);
        // El motor no servía: se degrada a texto y no se reintenta.
        assert_eq!(engine.backend(), VoiceBackend::TextOnly);
        assert!(!engine.is_available());
        assert!(!engine.enqueue_text("c", 100));
        assert_eq!(engine.pending(), 0);
    }

    #[test]
    fn disabled_voice_enqueues_nothing() {
        let (mut engine, _log) = engine_with_fake(vec![0.1; 4]);
        engine.set_enabled(false);
        assert!(!engine.enqueue_text("hola", 100));
        assert_eq!(engine.pending(), 0);
        assert!(engine.next_clip().is_none());
        engine.set_enabled(true);
        assert!(engine.enqueue_text("hola", 100));
    }

    #[test]
    fn empty_text_is_never_enqueued() {
        let (mut engine, _log) = engine_with_fake(vec![0.1; 4]);
        assert!(!engine.enqueue_text("   ", 100));
        assert_eq!(engine.pending(), 0);
    }

    #[test]
    fn model_sample_rate_is_parsed_from_config() {
        let json = r#"{"audio": {"sample_rate": 22050, "quality": "medium"}, "espeak": {}}"#;
        assert_eq!(parse_model_sample_rate(json), Some(22_050));
        assert_eq!(
            parse_model_sample_rate(r#"{"sample_rate":16000}"#),
            Some(16_000)
        );
        assert_eq!(parse_model_sample_rate(r#"{"sample_rate": 0}"#), None);
        assert_eq!(parse_model_sample_rate(r#"{"sample_rate": 999999}"#), None);
        assert_eq!(parse_model_sample_rate(r#"{"otra": 1}"#), None);
        assert_eq!(parse_model_sample_rate(""), None);
    }

    #[test]
    fn model_picker_prefers_spanish_and_is_deterministic() {
        let models = vec![
            PathBuf::from("en_US-amy-medium.onnx"),
            PathBuf::from("es_MX-ald-medium.onnx"),
            PathBuf::from("es_ES-davefx-medium.onnx"),
            PathBuf::from("de_DE-thorsten-medium.onnx"),
        ];
        let picked = pick_model(models.clone()).expect("hay modelos");
        assert_eq!(picked, PathBuf::from("es_ES-davefx-medium.onnx"));
        assert_eq!(
            pick_model(models),
            pick_model(vec![
                PathBuf::from("de_DE-thorsten-medium.onnx"),
                PathBuf::from("es_ES-davefx-medium.onnx"),
                PathBuf::from("es_MX-ald-medium.onnx"),
                PathBuf::from("en_US-amy-medium.onnx"),
            ])
        );
        // Sin voces en español cae en orden alfabético.
        assert_eq!(
            pick_model(vec![
                PathBuf::from("en_US-amy-medium.onnx"),
                PathBuf::from("de_DE-thorsten-medium.onnx"),
            ]),
            Some(PathBuf::from("de_DE-thorsten-medium.onnx"))
        );
        assert_eq!(pick_model(Vec::new()), None);
    }

    #[cfg(windows)]
    #[test]
    fn sapi_script_does_not_hardcode_paths() {
        // Rutas y texto van por entorno: el script no interpola nada del usuario.
        assert!(!SAPI_SCRIPT.contains("rustball_tts_"));
        assert!(SAPI_SCRIPT.contains("RUSTBALL_TTS_WAV"));
        assert!(SAPI_SCRIPT.contains("TwoLetterISOLanguageName -eq 'es'"));
    }
}
