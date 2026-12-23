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
//!    tools\tts\piper\piper.exe            (layout del repo)
//!    tools\tts\models\<voz>.onnx
//!    %LOCALAPPDATA%\rustball\tts\piper.exe
//!    %LOCALAPPDATA%\rustball\tts\models\<voz>.onnx
//!    ~/.local/share/rustball/tts/piper    (Linux: $XDG_DATA_HOME)
//!    ~/.local/share/rustball/tts/models/<voz>.onnx
//!    ```
//!
//!    La búsqueda mira `tools\tts`, `assets\tts`, `tts` y `tools\piper`
//!    relativos al ejecutable y al directorio actual, subiendo por sus
//!    ancestros: un binario en `target\debug` o lanzado desde cualquier carpeta
//!    del repo encuentra la instalación sin configurar nada.
//! 4. Alternativa: apuntar las rutas a mano con las variables de entorno
//!    `RUSTBALL_PIPER_BIN` y `RUSTBALL_PIPER_MODEL` (tienen prioridad).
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
//! # Velocidad y vencimiento
//!
//! La voz se acelera al armar el clip ([`VoiceEngine::set_speed`], 1,5x por
//! defecto): el PCM se remuestrea, así que vale para cualquier backend y la
//! caché de frases no se invalida. Cada pedido lleva su vencimiento en el reloj
//! de partido ([`VoiceEngine::set_clock`]): si la jugada ya pasó, se descarta en
//! vez de relatarse tarde, y lo mismo vale para los clips ya sintetizados.
//!
//! Encima de esa velocidad global, cada línea trae su [`Prosody`]: un gol se
//! dice más rápido y sin pausa de entrada, el contexto se cuenta más calmo y
//! con aire, y las jugadas de cierre bajan el ritmo. El tono se aplica al armar
//! el clip (remuestreo + ganancia + pausas), nunca al sintetizar, así que la
//! caché sigue guardando una sola versión por frase y el ajuste global del
//! usuario sigue mandando (la velocidad efectiva es global × línea).
//!
//! # Síntesis asíncrona
//!
//! Sintetizar una frase nueva cuesta segundos (carga del modelo Piper
//! incluida), así que el motor puede trabajar en un hilo aparte
//! ([`VoiceEngine::start_async`]): el hilo del juego solo encola pedidos y
//! recoge clips listos ([`VoiceEngine::poll`] / [`VoiceEngine::next_clip`]),
//! mientras el worker sintetiza de a uno, respeta el orden de prioridad de la
//! cola y reusa el mismo proveedor (modelo) durante toda su vida.
//! [`VoiceEngine::cancel_pending`] descarta lo pendiente y lo que esté en vuelo
//! (por ejemplo al cambiar de partido) y [`VoiceEngine::shutdown`] apaga el
//! hilo de forma ordenada.
//!
//! Sin worker el motor sintetiza en el hilo que llama (modo sincrónico): es el
//! que usan las herramientas simples y los tests de la lógica de cola/caché, y
//! el fallback si no se puede crear el hilo.
//!
//! # Tests
//!
//! Toda la lógica (cola, caché, prioridad, fallback) se prueba con un
//! proveedor falso y sin abrir dispositivo de audio. La detección de rutas se
//! prueba con directorios temporales: prioridades y layouts sin depender de la
//! máquina. La síntesis asíncrona se prueba con un proveedor falso que avisa
//! cuándo entró a sintetizar y espera permiso: así se verifica que el hilo del
//! juego no se bloquea, el orden de entrega, el descarte y el apagado.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::commentary::CommentaryLine;
use crate::lines::{Json, JsonParser};
use crate::narrative::NarrativeCategory;
use crate::settings::{DEFAULT_COMMENTARY_SPEED, MAX_COMMENTARY_SPEED, MIN_COMMENTARY_SPEED};
use crate::stadium::StadiumEvent;
use crate::wav::{decode_wav, pcm16le_to_f32, resample_linear};

/// Frases (y prefijos) que la caché de voz recuerda a la vez.
pub const VOICE_CACHE_CAPACITY: usize = 64;

/// Pedidos de voz que pueden esperar turno a la vez.
pub const VOICE_QUEUE_CAPACITY: usize = 8;

/// Clips sintetizados que pueden esperar al mezclador antes de frenar al worker.
///
/// Es chico a propósito: la voz se entrega de a poco para que un gol no quede
/// esperando detrás de frases viejas ya sintetizadas.
pub const VOICE_READY_CAPACITY: usize = 2;

/// Pedidos que el worker puede tener encolados sin bloquear al hilo del juego.
const VOICE_JOB_CAPACITY: usize = 2;

/// Fallos seguidos de síntesis tras los cuales la voz se degrada a texto.
pub const VOICE_MAX_FAILURES: u32 = 2;

/// Silencio entre el prefijo y la frase, en segundos.
pub const VOICE_SEGMENT_GAP_SECONDS: f32 = 0.03;

/// Margen extra sobre el vencimiento de la línea antes de descartar su voz.
///
/// La línea vence para el HUD en `at + vida útil`; la voz necesita un poco más
/// porque sintetizar una frase nueva tarda y no se puede interrumpir a la mitad.
pub const VOICE_EXPIRY_GRACE: f32 = 1.5;

/// Prioridad de un pedido de voz sin urgencia (texto suelto).
pub const VOICE_PRIORITY_NORMAL: u8 = 50;

/// Prioridad de los pedidos de pre-calentamiento de la caché.
///
/// Van por debajo de cualquier relato: durante la previa se sintetizan las
/// frases que se van a repetir, pero una línea del partido siempre les gana.
pub const VOICE_PRIORITY_PREWARM: u8 = 10;

/// Frases de pre-calentamiento que pueden esperar turno a la vez.
///
/// Es la capacidad de la caché: no tiene sentido precalentar más de lo que la
/// caché puede recordar.
pub const VOICE_PREWARM_CAPACITY: usize = VOICE_CACHE_CAPACITY;

/// Conectores cortos de alta frecuencia que conviene tener sintetizados antes
/// del partido: son los que más se repiten en el relato.
pub const FREQUENT_CALLS: [&str; 6] = [
    "¡Le pegó!",
    "Tiro de esquina",
    "Offside",
    "¡Gol!",
    "Falta",
    "Buen pase",
];

/// Frecuencia de muestreo por defecto de un modelo Piper sin config.
pub const PIPER_DEFAULT_SAMPLE_RATE: u32 = 22_050;

/// Milisegundos que se espera a un motor TTS externo antes de matarlo.
/// Hoy solo lo usa el puente a SAPI (Windows).
#[cfg(windows)]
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

/// Aviso legible sobre el motor de voz elegido (para logs y UI).
///
/// Es puro y determinista: la detección ya la hicieron los proveedores y esto
/// solo explica el resultado, para que "no hay audio" no sea un misterio.
fn voice_notice(
    preference: TtsPreference,
    backend: VoiceBackend,
    piper: Option<&PiperTts>,
) -> Option<String> {
    if preference == TtsPreference::Off {
        return Some("voz apagada (RUSTBALL_TTS=off): el relato queda como texto".to_string());
    }
    match backend {
        VoiceBackend::Piper => piper.map(|piper| {
            format!(
                "voz del relato con Piper: {} (modelo {})",
                piper.bin().display(),
                piper.model().display()
            )
        }),
        VoiceBackend::Sapi => Some("voz del relato con SAPI (voces de Windows)".to_string()),
        VoiceBackend::TextOnly => Some(
            "sin voz TTS disponible: el relato se muestra como texto (instalá Piper en tools/tts)"
                .to_string(),
        ),
    }
}

/// Proveedor de síntesis de voz (texto a PCM).
///
/// La implementación real es [`PiperTts`] o, en Windows, `SapiTts`. Los
/// tests usan un proveedor falso para no depender del dispositivo de audio ni
/// de voces instaladas.
///
/// Es `Send` porque el worker asíncrono se queda con el proveedor y sintetiza
/// en su propio hilo: el modelo se construye una sola vez y no se comparte
/// entre hilos.
pub trait TtsProvider: Send {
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

/// Voz pregrabada: frases ya grabadas en WAV, elegidas por un manifiesto.
///
/// Es un [`TtsProvider`] más: `synthesize` normaliza el texto con
/// [`normalize_text`], busca la clave en el manifiesto, carga y decodifica el
/// WAV (o los WAV de sus fragmentos, en secuencia) y devuelve el PCM listo para
/// el mezclador. Si la frase no está (o el WAV falta o no es válido), delega en
/// el proveedor de respaldo, que es el motor que ya hubiera elegido el juego
/// (Piper, SAPI o texto): la voz pregrabada se suma, nunca rompe el relato.
///
/// # Manifiesto
///
/// `manifest.json` dentro de la carpeta de clips: un objeto JSON que mapea la
/// frase a un archivo WAV, o a una lista de WAV que se reproducen en secuencia
/// (útil para frases armadas con fragmentos, como un apellido):
///
/// ```json
/// {
///   "¡Gol!": "gol.wav",
///   "Gol de Pérez": ["gol_de.wav", "perez.wav"],
///   "Pérez": "nombres/perez.wav"
/// }
/// ```
///
/// Las claves se normalizan al cargar, así que el manifiesto puede escribirse
/// con espacios de más. Las rutas son relativas a la carpeta de clips y no
/// pueden salirse de ella (`..`, absolutas o unidades se ignoran). Un
/// manifiesto ausente o inválido deja el proveedor vacío sin entrar en pánico;
/// las entradas inválidas se ignoran una por una.
///
/// # Uso
///
/// ```no_run
/// use rb_audio::{PrerecordedVoice, TtsProvider};
///
/// // La carpeta por defecto es tools/voice/clips (relativa al directorio actual).
/// let mut voice = PrerecordedVoice::from_default_dir();
/// if let Some(samples) = voice.synthesize("¡Gol!", 44_100) {
///     // samples es PCM mono en [-1, 1] listo para el bus de voz.
///     assert!(!samples.is_empty());
/// }
/// ```
pub struct PrerecordedVoice {
    /// Carpeta donde viven el manifiesto y los WAV.
    clips_dir: PathBuf,
    /// Frase normalizada -> archivos WAV, en orden de reproducción.
    entries: HashMap<String, Vec<String>>,
    /// Motor que sintetiza cuando la frase no está pregrabada.
    fallback: Option<Box<dyn TtsProvider>>,
}

impl PrerecordedVoice {
    /// Carpeta por defecto de los clips, relativa al directorio actual.
    pub const DEFAULT_DIR: &'static str = "tools/voice/clips";

    /// Nombre del manifiesto dentro de la carpeta de clips.
    pub const MANIFEST_FILE: &'static str = "manifest.json";

    /// Carga el manifiesto de `clips_dir` (vacío si no existe o es inválido).
    ///
    /// Los WAV no se leen acá: se cargan al pedir la frase, así cambiar un clip
    /// no obliga a recargar el manifiesto.
    pub fn new(clips_dir: impl Into<PathBuf>) -> Self {
        let mut voice = Self {
            clips_dir: clips_dir.into(),
            entries: HashMap::new(),
            fallback: None,
        };
        voice.reload();
        voice
    }

    /// Proveedor con la carpeta por defecto ([`Self::DEFAULT_DIR`]).
    pub fn from_default_dir() -> Self {
        Self::new(Self::DEFAULT_DIR)
    }

    /// Agrega el motor de respaldo (lo que se usa cuando la frase no está).
    pub fn with_fallback(mut self, fallback: Box<dyn TtsProvider>) -> Self {
        self.fallback = Some(fallback);
        self
    }

    /// Cambia el motor de respaldo.
    pub fn set_fallback(&mut self, fallback: Box<dyn TtsProvider>) {
        self.fallback = Some(fallback);
    }

    /// Carpeta de clips configurada.
    pub fn clips_dir(&self) -> &Path {
        &self.clips_dir
    }

    /// Ruta del manifiesto dentro de la carpeta de clips.
    pub fn manifest_path(&self) -> PathBuf {
        self.clips_dir.join(Self::MANIFEST_FILE)
    }

    /// Frases pregrabadas disponibles.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// ¿No hay ninguna frase cargada?
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// ¿La frase está pregrabada? (se normaliza igual que al buscar)
    pub fn contains(&self, phrase: &str) -> bool {
        self.entries.contains_key(&normalize_text(phrase))
    }

    /// Frases pregrabadas (ya normalizadas), en orden arbitrario.
    pub fn phrases(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// Vuelve a leer el manifiesto desde disco.
    ///
    /// Nunca falla: si el archivo no está o no es un manifiesto válido queda
    /// vacío. Es lo que se llama al arrancar o al cambiar la carpeta de clips.
    pub fn reload(&mut self) {
        self.entries = load_prerecorded_manifest(&self.manifest_path());
    }

    /// Cambia la carpeta de clips y recarga su manifiesto.
    pub fn set_clips_dir(&mut self, clips_dir: impl Into<PathBuf>) {
        self.clips_dir = clips_dir.into();
        self.reload();
    }

    /// Sintetiza sólo con los clips, sin tocar el respaldo.
    ///
    /// Devuelve `None` si la frase no está o si algún WAV de la secuencia no se
    /// puede leer o decodificar: mejor el respaldo que una frase a medias.
    pub fn synthesize_clip(&self, text: &str, sample_rate: u32) -> Option<Vec<f32>> {
        let files = self.entries.get(&normalize_text(text))?;
        let sample_rate = sample_rate.max(1);
        // Silencio entre fragmentos, como entre el prefijo y la frase.
        let gap = (VOICE_SEGMENT_GAP_SECONDS * sample_rate as f32).round() as usize;
        let mut samples = Vec::new();
        for (index, file) in files.iter().enumerate() {
            let relative = relative_clip_path(file)?;
            let bytes = std::fs::read(self.clips_dir.join(relative)).ok()?;
            let decoded = decode_wav(&bytes)?;
            if index > 0 && gap > 0 {
                samples.extend(std::iter::repeat_n(0.0, gap));
            }
            samples.extend(resample_linear(
                &decoded.samples,
                decoded.sample_rate,
                sample_rate,
            ));
        }
        (!samples.is_empty()).then_some(samples)
    }
}

impl TtsProvider for PrerecordedVoice {
    fn name(&self) -> &'static str {
        "prerecorded"
    }

    fn synthesize(&mut self, text: &str, sample_rate: u32) -> Option<Vec<f32>> {
        if let Some(samples) = self.synthesize_clip(text, sample_rate) {
            return Some(samples);
        }
        self.fallback.as_mut()?.synthesize(text, sample_rate)
    }
}

impl std::fmt::Debug for PrerecordedVoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrerecordedVoice")
            .field("clips_dir", &self.clips_dir)
            .field("phrases", &self.entries.len())
            .field("fallback", &self.fallback.as_ref().map(|fallback| fallback.name()))
            .finish()
    }
}

/// Lee y valida el manifiesto de voz pregrabada.
///
/// Es tolerante a propósito: sin archivo, JSON roto, raíz que no es objeto o
/// entradas con valores que no son texto/lista de texto devuelven lo que se
/// pudo leer (posiblemente nada). Nunca entra en pánico por contenido.
fn load_prerecorded_manifest(path: &Path) -> HashMap<String, Vec<String>> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    let Ok(root) = JsonParser::parse(&text) else {
        return HashMap::new();
    };
    let Some(entries) = root.as_object() else {
        return HashMap::new();
    };
    let mut manifest = HashMap::new();
    for (phrase, value) in entries {
        let key = normalize_text(phrase);
        if key.is_empty() {
            continue;
        }
        let files: Option<Vec<String>> = match value {
            Json::String(file) => Some(vec![file.clone()]),
            Json::Array(items) => items
                .iter()
                .map(|item| item.as_str().map(str::to_string))
                .collect(),
            _ => None,
        };
        let Some(files) = files.filter(|files| !files.is_empty()) else {
            continue;
        };
        // Una ruta que se sale de la carpeta invalida la entrada entera.
        if files.iter().any(|file| relative_clip_path(file).is_none()) {
            continue;
        }
        manifest.insert(key, files);
    }
    manifest
}

/// Convierte un nombre del manifiesto en una ruta relativa segura.
///
/// Sólo acepta componentes normales: ni absolutas, ni `..`, ni unidades de
/// Windows. Así un manifiesto no puede hacer leer archivos fuera de la carpeta
/// de clips.
fn relative_clip_path(name: &str) -> Option<PathBuf> {
    if name.trim().is_empty() {
        return None;
    }
    let mut path = PathBuf::new();
    for component in Path::new(name).components() {
        match component {
            std::path::Component::Normal(part) => path.push(part),
            _ => return None,
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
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

    /// Busca una frase sin contarla como uso (para armar clips ya sintetizados).
    fn peek(&self, key: &str) -> Option<Arc<Vec<f32>>> {
        self.entries.get(key).cloned()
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

/// Expresividad de una línea: cómo se dice, no qué se dice.
///
/// La velocidad es un multiplicador sobre la velocidad global del motor
/// ([`VoiceEngine::set_speed`]), así el ajuste del usuario sigue mandando. El
/// énfasis es una ganancia sobre las muestras y las pausas son silencios (en
/// segundos) antes y después de la frase.
///
/// Se aplica al armar el clip, no al sintetizar: la caché guarda el PCM crudo
/// de cada frase y cambiar el tono no la invalida.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prosody {
    /// Multiplicador de velocidad (1.0 = la velocidad global).
    pub speed: f32,
    /// Ganancia de énfasis (1.0 = sin cambio; menos de 1 suena más calmo).
    pub gain: f32,
    /// Silencio antes de la frase, en segundos.
    pub lead_pause: f32,
    /// Silencio después de la frase, en segundos.
    pub tail_pause: f32,
}

impl Prosody {
    /// Sin cambios: es la prosodia del texto suelto.
    pub const NORMAL: Prosody = Prosody {
        speed: 1.0,
        gain: 1.0,
        lead_pause: 0.0,
        tail_pause: 0.0,
    };

    /// Gol: rápido, exaltado y sin pausa de entrada.
    pub const GOAL: Prosody = Prosody {
        speed: 1.15,
        gain: 1.0,
        lead_pause: 0.0,
        tail_pause: 0.18,
    };

    /// Ocasión (remate, atajada, córner, penal): se acelera con la jugada.
    pub const CHANCE: Prosody = Prosody {
        speed: 1.08,
        gain: 0.96,
        lead_pause: 0.0,
        tail_pause: 0.10,
    };

    /// Falta o tarjeta: pausa corta para el silbato y tono más grave.
    pub const FOUL: Prosody = Prosody {
        speed: 1.0,
        gain: 0.94,
        lead_pause: 0.02,
        tail_pause: 0.10,
    };

    /// Cierre (añadido, final): más reposado, con aire después.
    pub const FINAL: Prosody = Prosody {
        speed: 0.92,
        gain: 0.95,
        lead_pause: 0.04,
        tail_pause: 0.30,
    };

    /// Contexto tranquilo (posesión, pases, dureza, estilo, aburrimiento).
    pub const CONTEXT: Prosody = Prosody {
        speed: 0.9,
        gain: 0.85,
        lead_pause: 0.08,
        tail_pause: 0.18,
    };

    /// Momentum: el partido cambia de dueño, un poco más de energía.
    pub const MOMENTUM: Prosody = Prosody {
        speed: 1.0,
        gain: 0.92,
        lead_pause: 0.03,
        tail_pause: 0.10,
    };

    /// Torneo: dato de contexto, tono calmo.
    pub const TOURNAMENT: Prosody = Prosody {
        speed: 0.95,
        gain: 0.9,
        lead_pause: 0.05,
        tail_pause: 0.15,
    };

    /// Prosodia de un evento puntual.
    pub fn for_event(event: StadiumEvent) -> Self {
        match event {
            StadiumEvent::Goal { .. } => Prosody::GOAL,
            StadiumEvent::Penalty
            | StadiumEvent::Shot { .. }
            | StadiumEvent::Save
            | StadiumEvent::Corner => Prosody::CHANCE,
            StadiumEvent::Foul
            | StadiumEvent::Offside
            | StadiumEvent::FreeKick
            | StadiumEvent::Card { .. } => Prosody::FOUL,
            StadiumEvent::AddedTime | StadiumEvent::FullTime => Prosody::FINAL,
        }
    }

    /// Prosodia de una categoría de contexto.
    pub fn for_category(category: NarrativeCategory) -> Self {
        match category {
            NarrativeCategory::Event => Prosody::NORMAL,
            NarrativeCategory::Momentum => Prosody::MOMENTUM,
            NarrativeCategory::Tournament => Prosody::TOURNAMENT,
            NarrativeCategory::Roughness
            | NarrativeCategory::Possession
            | NarrativeCategory::Passing
            | NarrativeCategory::Style
            | NarrativeCategory::Boredom => Prosody::CONTEXT,
        }
    }

    /// Prosodia de una línea: manda el evento y, si no hay, la categoría.
    pub fn for_line(line: &CommentaryLine) -> Self {
        match line.event {
            Some(event) => Prosody::for_event(event),
            None => Prosody::for_category(line.category),
        }
    }

    /// Pausa total (entrada + salida), en segundos.
    pub fn total_pause(&self) -> f32 {
        self.lead_pause.max(0.0) + self.tail_pause.max(0.0)
    }

    /// Acota los campos a valores usables: un llamador externo puede armar su
    /// propia prosodia y el motor no debe amplificar ni colgarse.
    fn sanitized(self) -> Self {
        let speed = if self.speed.is_finite() {
            self.speed.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let gain = if self.gain.is_finite() {
            self.gain.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let pause = |seconds: f32| {
            if seconds.is_finite() {
                seconds.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        Self {
            speed,
            gain,
            lead_pause: pause(self.lead_pause),
            tail_pause: pause(self.tail_pause),
        }
    }
}

/// Pedido de voz: qué decir, con qué prioridad y con qué tono.
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceRequest {
    /// Frase principal (cuerpo del relato).
    pub text: String,
    /// Prefijo dinámico opcional (equipo o jugador).
    pub prefix: Option<String>,
    /// Prioridad: más alta suena antes.
    pub priority: u8,
    /// Vencimiento en el reloj de partido (`None` = no vence).
    pub expires_at: Option<f32>,
    /// Tono con el que se dice (velocidad relativa, énfasis y pausas).
    pub prosody: Prosody,
}

impl VoiceRequest {
    /// Pedido simple sin prefijo.
    pub fn new(text: impl Into<String>, priority: u8) -> Self {
        Self {
            text: text.into(),
            prefix: None,
            priority,
            expires_at: None,
            prosody: Prosody::NORMAL,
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
            // La voz vence un poco después que el texto: si la jugada ya pasó,
            // no se gasta tiempo en sintetizarla ni en decirla.
            expires_at: Some(line.expires_at() + VOICE_EXPIRY_GRACE),
            // El tono lo decide el tipo de línea: un gol se grita, el contexto
            // se cuenta tranquilo.
            prosody: Prosody::for_line(line),
        }
    }

    /// Marca cuándo vence el pedido, en el reloj de partido.
    pub fn with_expiry(mut self, expires_at: f32) -> Self {
        self.expires_at = Some(expires_at);
        self
    }

    /// ¿El pedido ya venció en el reloj `now`?
    pub fn is_expired(&self, now: f32) -> bool {
        self.expires_at.is_some_and(|expires_at| now > expires_at)
    }

    /// Agrega (o reemplaza) el prefijo dinámico.
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        let prefix = prefix.into();
        self.prefix = (!prefix.trim().is_empty()).then_some(prefix);
        self
    }

    /// Cambia el tono con el que se dice la frase.
    pub fn with_prosody(mut self, prosody: Prosody) -> Self {
        self.prosody = prosody;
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

/// Resumen del pre-calentamiento de la caché de voz.
///
/// Es la forma de medir si la previa sirvió: [`PrewarmStats::hits`] cuenta las
/// frases que ya estaban en caché al pedirlas, [`PrewarmStats::misses`] las que
/// hubo que sintetizar y [`PrewarmStats::pending`] las que faltan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrewarmStats {
    requested: u64,
    cached: u64,
    synthesized: u64,
    failed: u64,
}

impl PrewarmStats {
    /// Frases aceptadas para precalentar.
    pub fn requested(&self) -> u64 {
        self.requested
    }

    /// Frases que ya estaban en caché al pedirlas (aciertos).
    pub fn cached(&self) -> u64 {
        self.cached
    }

    /// Frases sintetizadas y guardadas en caché.
    pub fn synthesized(&self) -> u64 {
        self.synthesized
    }

    /// Frases que el motor no pudo sintetizar.
    pub fn failed(&self) -> u64 {
        self.failed
    }

    /// Aciertos de pre-calentamiento.
    pub fn hits(&self) -> u64 {
        self.cached
    }

    /// Fallos de pre-calentamiento: frases que hubo que sintetizar.
    pub fn misses(&self) -> u64 {
        self.requested.saturating_sub(self.cached)
    }

    /// Frases todavía en trámite.
    pub fn pending(&self) -> u64 {
        self.requested
            .saturating_sub(self.cached + self.synthesized + self.failed)
    }

    /// ¿Terminó todo lo pedido?
    pub fn is_idle(&self) -> bool {
        self.pending() == 0
    }
}

/// Lista de frases para precalentar la caché de voz durante la previa.
///
/// Junta lo que más se repite en el relato: apellidos de los titulares,
/// nombres de clubes y conectores cortos. Se arma una vez antes del partido y
/// se encola con [`VoiceEngine::prewarm`]; las frases se normalizan, se
/// deduplican y se recortan a [`VOICE_PREWARM_CAPACITY`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoicePrewarm {
    phrases: Vec<String>,
}

impl VoicePrewarm {
    /// Plan vacío.
    pub fn new() -> Self {
        Self::default()
    }

    /// Agrega una frase (normalizada y sin repetir).
    ///
    /// Devuelve `false` si estaba repetida, si quedó vacía o si el plan ya
    /// llegó a [`VOICE_PREWARM_CAPACITY`].
    pub fn push(&mut self, phrase: impl Into<String>) -> bool {
        let phrase = normalize_text(&phrase.into());
        if phrase.is_empty()
            || self.phrases.len() >= VOICE_PREWARM_CAPACITY
            || self.phrases.contains(&phrase)
        {
            return false;
        }
        self.phrases.push(phrase);
        true
    }

    /// Agrega varias frases; devuelve cuántas entraron.
    pub fn extend(&mut self, phrases: impl IntoIterator<Item = impl Into<String>>) -> usize {
        let mut added = 0;
        for phrase in phrases {
            if self.push(phrase) {
                added += 1;
            }
        }
        added
    }

    /// Agrega un nombre de club.
    pub fn with_club(mut self, club: impl Into<String>) -> Self {
        self.push(club);
        self
    }

    /// Agrega los apellidos de una formación (los nombres completos se
    /// reducen con [`surname`]).
    pub fn with_squad(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        for name in names {
            let name = name.into();
            self.push(surname(&name).to_string());
        }
        self
    }

    /// Agrega los conectores de alta frecuencia ([`FREQUENT_CALLS`]).
    pub fn with_frequent_calls(mut self) -> Self {
        self.extend(FREQUENT_CALLS);
        self
    }

    /// Plan completo de un partido: clubes, apellidos de los 22 titulares y
    /// conectores de alta frecuencia.
    pub fn for_match(
        home_club: &str,
        home_lineup: &[&str],
        away_club: &str,
        away_lineup: &[&str],
    ) -> Self {
        Self::new()
            .with_club(home_club)
            .with_club(away_club)
            .with_squad(home_lineup.iter().copied())
            .with_squad(away_lineup.iter().copied())
            .with_frequent_calls()
    }

    /// Frases del plan.
    pub fn len(&self) -> usize {
        self.phrases.len()
    }

    /// ¿El plan está vacío?
    pub fn is_empty(&self) -> bool {
        self.phrases.is_empty()
    }

    /// Frases del plan, en orden.
    pub fn phrases(&self) -> &[String] {
        &self.phrases
    }

    /// Consume el plan y devuelve sus frases.
    pub fn into_phrases(self) -> Vec<String> {
        self.phrases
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
    expired: u64,
}

impl VoiceQueue {
    /// Cola con capacidad `capacity` (mínimo 1).
    pub fn new(capacity: usize) -> Self {
        Self {
            pending: Vec::new(),
            capacity: capacity.max(1),
            dropped: 0,
            expired: 0,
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

    /// Pedidos descartados por haber vencido antes de sonar.
    pub fn expired(&self) -> u64 {
        self.expired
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

    /// Descarta los pedidos vencidos en el reloj `now`.
    ///
    /// Es la forma de que una jugada vieja no se relate tarde: si la voz no
    /// llegó a decirlos, se descartan en vez de acumularse delante del próximo
    /// gol. Devuelve cuántos descartó.
    pub fn drop_expired(&mut self, now: f32) -> usize {
        let before = self.pending.len();
        self.pending.retain(|request| !request.is_expired(now));
        let dropped = before - self.pending.len();
        self.expired = self.expired.wrapping_add(dropped as u64);
        dropped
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

/// Clip sintetizado esperando al mezclador, con su vencimiento.
#[derive(Debug, Clone)]
struct ReadyClip {
    clip: VoiceClip,
    expires_at: Option<f32>,
}

impl ReadyClip {
    fn is_expired(&self, now: f32) -> bool {
        self.expires_at.is_some_and(|expires_at| now > expires_at)
    }
}

/// Segmento de texto a sintetizar: clave de caché y texto original.
type VoiceSegment = (String, String);

/// Pedido de síntesis que viaja al worker.
struct SynthJob {
    /// Identidad del pedido (para descartar resultados viejos).
    id: u64,
    /// Generación del motor: cancelar o cambiar de partido invalida lo anterior.
    generation: u64,
    /// Segmentos sin cachear, en orden (frase y después prefijo).
    segments: Vec<VoiceSegment>,
}

/// Resultado del worker para un pedido.
struct SynthResult {
    id: u64,
    generation: u64,
    /// Muestras por clave (`None` si el motor no pudo sintetizarlo).
    segments: Vec<(String, Option<Vec<f32>>)>,
}

/// Pedido que el worker está sintetizando (mantiene el orden de entrega).
struct InFlight {
    id: u64,
    /// Pedido a reproducir; `None` = pre-calentamiento (sólo llena la caché).
    request: Option<VoiceRequest>,
}

/// Worker de síntesis: un hilo propio con el proveedor TTS adentro.
///
/// El proveedor (y con él el modelo) se mueve al hilo una sola vez al arrancar
/// y se reusa para todas las frases. Los canales son acotados: si el juego no
/// consume, la síntesis se frena en vez de acumular memoria.
struct VoiceWorker {
    /// Pedidos al worker; `None` cierra el canal (apagado).
    jobs: Option<mpsc::SyncSender<SynthJob>>,
    /// Resultados del worker (canal sin límite: el worker nunca se bloquea).
    results: mpsc::Receiver<SynthResult>,
    /// Generación compartida: los pedidos viejos se descartan.
    generation: Arc<AtomicU64>,
    /// Bandera de apagado ordenado.
    shutdown: Arc<AtomicBool>,
    /// Hilo del worker (se une al apagar).
    handle: Option<JoinHandle<()>>,
}

impl VoiceWorker {
    /// Arranca el hilo con `provider` adentro.
    fn spawn(provider: Box<dyn TtsProvider>, sample_rate: u32) -> Option<Self> {
        let (jobs, job_rx) = mpsc::sync_channel(VOICE_JOB_CAPACITY);
        let (result_tx, results) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_generation = Arc::clone(&generation);
        let worker_shutdown = Arc::clone(&shutdown);
        let handle = std::thread::Builder::new()
            .name("rb-voice".to_string())
            .spawn(move || {
                synth_worker_loop(
                    provider,
                    sample_rate,
                    job_rx,
                    result_tx,
                    worker_generation,
                    worker_shutdown,
                )
            })
            .ok()?;
        Some(Self {
            jobs: Some(jobs),
            results,
            generation,
            shutdown,
            handle: Some(handle),
        })
    }

    /// Generación actual (un número más alto invalida lo anterior).
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Invalida lo que esté pendiente o en vuelo.
    fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Encola un pedido sin bloquear.
    fn submit(&self, job: SynthJob) -> bool {
        match &self.jobs {
            Some(jobs) => jobs.try_send(job).is_ok(),
            None => false,
        }
    }

    /// Corta el hilo y espera a que termine (apagado ordenado).
    fn shutdown(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.cancel();
        // Cerrar el canal despierta al worker si está esperando trabajo.
        self.jobs = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for VoiceWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Cuerpo del hilo de síntesis.
///
/// Sintetiza los segmentos de a un pedido por vez (orden garantizado), salta lo
/// cancelado y termina cuando se cierra el canal o se pide el apagado.
fn synth_worker_loop(
    mut provider: Box<dyn TtsProvider>,
    sample_rate: u32,
    jobs: mpsc::Receiver<SynthJob>,
    results: mpsc::Sender<SynthResult>,
    generation: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
) {
    while !shutdown.load(Ordering::Acquire) {
        let job = match jobs.recv() {
            Ok(job) => job,
            Err(_) => break,
        };
        if shutdown.load(Ordering::Acquire) || job.generation != generation.load(Ordering::Acquire)
        {
            let _ = results.send(SynthResult {
                id: job.id,
                generation: job.generation,
                segments: Vec::new(),
            });
            continue;
        }
        let mut segments = Vec::with_capacity(job.segments.len());
        let mut failed = false;
        for (key, text) in job.segments {
            if failed
                || shutdown.load(Ordering::Acquire)
                || job.generation != generation.load(Ordering::Acquire)
            {
                segments.push((key, None));
                continue;
            }
            match provider.synthesize(&text, sample_rate) {
                Some(samples) if !samples.is_empty() => segments.push((key, Some(samples))),
                _ => {
                    // La frase no salió: no se gasta tiempo en el prefijo.
                    failed = true;
                    segments.push((key, None));
                }
            }
        }
        if results
            .send(SynthResult {
                id: job.id,
                generation: job.generation,
                segments,
            })
            .is_err()
        {
            break;
        }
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
    /// Velocidad del relato (1.0 = normal): acorta el PCM al armar el clip.
    speed: f32,
    /// Reloj de partido, para descartar lo que ya venció.
    clock: f32,
    /// Prefijo dinámico aplicado a las líneas que se encolan solas.
    prefix: Option<String>,
    /// Aviso legible sobre el motor elegido (detección o degradación).
    notice: Option<String>,
    played: u64,
    failed: u64,
    consecutive_failures: u32,
    /// Worker de síntesis en segundo plano (`None` = síntesis en este hilo).
    worker: Option<VoiceWorker>,
    /// Clips ya sintetizados esperando al mezclador.
    ready: VecDeque<ReadyClip>,
    /// Pedido en vuelo del worker (mantiene el orden de entrega).
    in_flight: Option<InFlight>,
    /// Identidad del próximo pedido al worker.
    next_job_id: u64,
    /// Pedidos enviados al worker.
    submitted: u64,
    /// Pedidos que no entraron al worker (canal lleno tras cancelar).
    dropped: u64,
    /// Resultados descartados (cancelados o de un partido anterior).
    discarded: u64,
    /// Frases esperando turno para precalentar la caché.
    prewarm: VecDeque<String>,
    /// Contadores del pre-calentamiento.
    prewarm_stats: PrewarmStats,
}

impl VoiceEngine {
    /// Motor a partir del entorno (detección de Piper/SAPI).
    ///
    /// Nunca falla: si no hay motor disponible queda en modo texto.
    pub fn from_environment(sample_rate: u32) -> Self {
        let preference = std::env::var(TtsPreference::ENV_VAR)
            .map(|value| TtsPreference::parse(&value))
            .unwrap_or(TtsPreference::Auto);
        let dirs = piper_dirs();
        let piper = PiperTts::detect_with(&dirs);
        #[cfg(windows)]
        let sapi = SapiTts::detect();
        #[cfg(not(windows))]
        let sapi_available = false;
        #[cfg(windows)]
        let sapi_available = sapi.is_some();
        let backend = choose_backend(preference, piper.is_some(), sapi_available);
        let notice = voice_notice(preference, backend, piper.as_ref());
        if let Some(notice) = &notice {
            eprintln!("rb-audio: {notice}");
        }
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
        let mut engine = Self::with_provider(backend, provider, sample_rate);
        engine.notice = notice;
        // La síntesis real corre en un hilo aparte para no congelar el juego.
        // Si no hay voz o no se puede crear el hilo, queda en modo texto.
        engine.start_async();
        engine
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
            speed: DEFAULT_COMMENTARY_SPEED,
            clock: 0.0,
            prefix: None,
            notice: None,
            played: 0,
            failed: 0,
            consecutive_failures: 0,
            worker: None,
            ready: VecDeque::new(),
            in_flight: None,
            next_job_id: 0,
            submitted: 0,
            dropped: 0,
            discarded: 0,
            prewarm: VecDeque::new(),
            prewarm_stats: PrewarmStats::default(),
        }
    }

    /// Cambia el proveedor (por ejemplo para forzar SAPI o un fake de test).
    pub fn set_provider(&mut self, backend: VoiceBackend, provider: Box<dyn TtsProvider>) {
        // Un proveedor nuevo invalida lo que el worker viejo tuviera.
        self.stop_worker();
        self.backend = backend;
        self.provider = provider;
        self.notice = None;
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

    /// Velocidad del relato (1.0 = normal, 1.5 = 50% más rápido).
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Ajusta la velocidad del relato.
    ///
    /// Se recorta a [`MIN_COMMENTARY_SPEED`]..=[`MAX_COMMENTARY_SPEED`] (misma
    /// escala que [`crate::AudioConfig`]). El cambio se aplica al armar cada
    /// clip, así que no invalida la caché de frases ya sintetizadas.
    pub fn set_speed(&mut self, speed: f32) {
        self.speed = if speed.is_finite() {
            speed.clamp(MIN_COMMENTARY_SPEED, MAX_COMMENTARY_SPEED)
        } else {
            DEFAULT_COMMENTARY_SPEED
        };
    }

    /// Reloj de partido que usa la voz para descartar lo vencido.
    pub fn clock(&self) -> f32 {
        self.clock
    }

    /// Actualiza el reloj de partido y descarta lo que ya venció.
    ///
    /// Lo llama [`crate::AudioEngine::next_commentary`] con el mismo reloj que
    /// drena el texto: lo que no llegó a decirse a tiempo no se dice tarde.
    pub fn set_clock(&mut self, now: f32) {
        self.clock = now.max(0.0);
        self.queue.drop_expired(self.clock);
        self.ready.retain(|ready| !ready.is_expired(self.clock));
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

    /// Aviso legible sobre el motor de voz elegido, si lo hay.
    ///
    /// Lo llena la detección de [`VoiceEngine::from_environment`] (Piper
    /// encontrado, SAPI, sin voz, voz apagada) o una degradación posterior. La
    /// app puede mostrarlo en el HUD o en un menú de opciones.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Arranca la síntesis en un hilo aparte (el modelo se mueve al worker).
    ///
    /// Devuelve `true` si el worker quedó activo. Es idempotente: con un worker
    /// ya andando no hace nada. Sin voz disponible devuelve `false` y el relato
    /// sigue como texto.
    pub fn start_async(&mut self) -> bool {
        if self.worker.is_some() {
            return true;
        }
        if !self.is_available() {
            return false;
        }
        let provider = std::mem::replace(&mut self.provider, Box::new(SilentTts));
        match VoiceWorker::spawn(provider, self.sample_rate) {
            Some(worker) => {
                self.worker = Some(worker);
                true
            }
            None => {
                self.backend = VoiceBackend::TextOnly;
                self.notice = Some(
                    "no se pudo iniciar el hilo de voz: el relato sigue como texto".to_string(),
                );
                false
            }
        }
    }

    /// ¿La síntesis corre en un worker aparte?
    pub fn is_async(&self) -> bool {
        self.worker.is_some()
    }

    /// Avanza la síntesis asíncrona sin bloquear.
    ///
    /// Vacía los resultados que ya entregó el worker, los pasa a la caché y
    /// encola el próximo pedido si no hay nada en vuelo. En modo sincrónico no
    /// hace nada (la síntesis ocurre en [`VoiceEngine::next_clip`]).
    pub fn poll(&mut self) {
        if self.worker.is_none() {
            return;
        }
        // Lo que ya venció no se sintetiza ni se entrega: la jugada pasó.
        self.queue.drop_expired(self.clock);
        self.ready.retain(|ready| !ready.is_expired(self.clock));
        while let Some(result) = self.worker.as_ref().map(|worker| worker.results.try_recv()) {
            match result {
                Ok(result) => self.handle_result(result),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    // El worker murió (panic del proveedor): se degrada.
                    self.in_flight = None;
                    self.degrade_to_text();
                    break;
                }
            }
        }
        while self.in_flight.is_none() && self.ready.len() < VOICE_READY_CAPACITY {
            let Some(request) = self.queue.pop() else {
                // No hay relato esperando: adelanta el pre-calentamiento.
                self.pump_prewarm();
                break;
            };
            if request.is_expired(self.clock) {
                continue;
            }
            if self.is_fully_cached(&request) {
                let clip = self.clip_from_cache(&request).expect("está completa");
                self.played = self.played.wrapping_add(1);
                self.ready.push_back(ReadyClip {
                    clip,
                    expires_at: request.expires_at,
                });
                continue;
            }
            let generation = match self.worker.as_ref() {
                Some(worker) => worker.generation(),
                None => break,
            };
            let id = self.next_job_id;
            let job = SynthJob {
                id,
                generation,
                segments: self.missing_segments(&request),
            };
            let submitted = self
                .worker
                .as_ref()
                .map(|worker| worker.submit(job))
                .unwrap_or(false);
            if !submitted {
                // Canal lleno o worker cerrado: el pedido se descarta.
                self.dropped = self.dropped.wrapping_add(1);
                continue;
            }
            self.next_job_id = id.wrapping_add(1);
            self.in_flight = Some(InFlight {
                id,
                request: Some(request),
            });
            self.submitted = self.submitted.wrapping_add(1);
        }
    }

    /// Descarta lo pendiente y lo que el worker esté sintetizando.
    ///
    /// Es lo que conviene llamar al cambiar de partido: la caché se conserva,
    /// pero nada de lo encolado con el contexto anterior llega al mezclador.
    pub fn cancel_pending(&mut self) {
        self.queue.clear();
        self.ready.clear();
        self.in_flight = None;
        let pending = self.prewarm_stats.pending();
        self.prewarm_stats.failed = self.prewarm_stats.failed.saturating_add(pending);
        self.prewarm.clear();
        if let Some(worker) = self.worker.as_ref() {
            worker.cancel();
        }
    }

    /// Apaga el worker de forma ordenada y deja la voz en modo texto.
    ///
    /// Espera a que termine la frase en vuelo (el motor no la puede
    /// interrumpir a la mitad): no se pierde nada ni queda un hilo colgado.
    pub fn shutdown(&mut self) {
        self.cancel_pending();
        if let Some(mut worker) = self.worker.take() {
            worker.shutdown();
        }
        self.backend = VoiceBackend::TextOnly;
        self.provider = Box::new(SilentTts);
        self.notice = Some("voz apagada: el relato sigue como texto".to_string());
    }

    /// Espera (bloqueante) hasta tener un clip listo o vencer el plazo.
    ///
    /// Es para herramientas y tests: el juego nunca la usa (llama a
    /// [`VoiceEngine::poll`] una vez por frame). En modo sincrónico equivale a
    /// [`VoiceEngine::next_clip`].
    pub fn wait_for_clip(&mut self, timeout: Duration) -> Option<VoiceClip> {
        if self.worker.is_none() {
            return self.next_clip();
        }
        let deadline = Instant::now() + timeout;
        loop {
            self.poll();
            if let Some(clip) = self.pop_ready() {
                return Some(clip);
            }
            // No hay nada en camino: la cola ya se vació o el motor falló.
            self.in_flight.as_ref()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            let result = self.worker.as_ref()?.results.recv_timeout(remaining);
            match result {
                Ok(result) => self.handle_result(result),
                Err(mpsc::RecvTimeoutError::Timeout) => return None,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    // El worker murió: no hay más resultados.
                    self.in_flight = None;
                    self.degrade_to_text();
                    return None;
                }
            }
        }
    }

    /// Pedidos enviados al worker.
    pub fn submitted(&self) -> u64 {
        self.submitted
    }

    /// Pedidos descartados antes de llegar al worker (canal lleno).
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Resultados descartados (cancelados o de un partido anterior).
    pub fn discarded(&self) -> u64 {
        self.discarded
    }

    /// Clips listos esperando al mezclador.
    pub fn ready(&self) -> usize {
        self.ready
            .iter()
            .filter(|ready| !ready.is_expired(self.clock))
            .count()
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
        self.queue.drop_expired(self.clock);
        self.queue.push(request)
    }

    /// Encola las frases de un plan para precalentar la caché durante la previa.
    ///
    /// Con la síntesis asíncrona andando, las frases viajan al worker con
    /// prioridad baja ([`VOICE_PRIORITY_PREWARM`]): se sintetizan cuando no hay
    /// relato esperando, así al empezar el partido los apellidos, los clubes y
    /// los conectores ya están en caché. Sin worker (modo sincrónico)
    /// sintetiza en el hilo que llama, como el resto de ese modo.
    ///
    /// Devuelve cuántas frases nuevas se encolaron; el avance se mide con
    /// [`VoiceEngine::prewarm_stats`] (aciertos y fallos de caché incluidos).
    pub fn prewarm(&mut self, plan: &VoicePrewarm) -> usize {
        if !self.enabled || !self.is_available() {
            return 0;
        }
        let mut accepted = 0;
        for phrase in plan.phrases() {
            let key = normalize_text(phrase);
            if key.is_empty() {
                continue;
            }
            if self.cache.contains(&key) {
                self.prewarm_stats.requested = self.prewarm_stats.requested.saturating_add(1);
                self.prewarm_stats.cached = self.prewarm_stats.cached.saturating_add(1);
                continue;
            }
            if self
                .prewarm
                .iter()
                .any(|queued| normalize_text(queued) == key)
            {
                continue;
            }
            if self.prewarm.len() >= VOICE_PREWARM_CAPACITY {
                break;
            }
            self.prewarm.push_back(phrase.clone());
            self.prewarm_stats.requested = self.prewarm_stats.requested.saturating_add(1);
            accepted += 1;
        }
        if self.worker.is_none() {
            self.drain_prewarm_sync();
        }
        accepted
    }

    /// Contadores del pre-calentamiento.
    pub fn prewarm_stats(&self) -> PrewarmStats {
        self.prewarm_stats
    }

    /// Espera (bloqueante) a que termine el pre-calentamiento o venza el plazo.
    ///
    /// Es para la previa y para tests/herramientas: el juego llama a
    /// [`VoiceEngine::poll`] una vez por frame. Devuelve `true` si no queda
    /// nada pendiente.
    pub fn wait_for_prewarm(&mut self, timeout: Duration) -> bool {
        if self.worker.is_none() {
            self.drain_prewarm_sync();
            return self.prewarm_stats.is_idle();
        }
        let deadline = Instant::now() + timeout;
        loop {
            self.poll();
            if self.prewarm_stats.is_idle() {
                return true;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            std::thread::sleep(remaining.min(Duration::from_millis(2)));
        }
    }

    /// Sintetiza el pre-calentamiento en el hilo que llama (sin worker).
    fn drain_prewarm_sync(&mut self) {
        while let Some(text) = self.prewarm.pop_front() {
            let key = normalize_text(&text);
            if key.is_empty() {
                continue;
            }
            if self.cache.contains(&key) {
                self.prewarm_stats.cached = self.prewarm_stats.cached.saturating_add(1);
                continue;
            }
            match self.provider.synthesize(&text, self.sample_rate) {
                Some(samples) if !samples.is_empty() => {
                    self.cache.insert(key, samples);
                    self.prewarm_stats.synthesized =
                        self.prewarm_stats.synthesized.saturating_add(1);
                }
                _ => {
                    self.prewarm_stats.failed = self.prewarm_stats.failed.saturating_add(1);
                }
            }
        }
    }

    /// Manda una frase del pre-calentamiento al worker si está libre.
    fn pump_prewarm(&mut self) {
        if self.in_flight.is_some() || self.ready.len() >= VOICE_READY_CAPACITY {
            return;
        }
        let generation = match self.worker.as_ref() {
            Some(worker) => worker.generation(),
            None => return,
        };
        while let Some(text) = self.prewarm.pop_front() {
            let key = normalize_text(&text);
            if key.is_empty() {
                continue;
            }
            // Pudo entrar en caché mientras esperaba (otra frase igual).
            if self.cache.contains(&key) {
                self.prewarm_stats.cached = self.prewarm_stats.cached.saturating_add(1);
                continue;
            }
            let id = self.next_job_id;
            let job = SynthJob {
                id,
                generation,
                segments: vec![(key, text.clone())],
            };
            let submitted = self
                .worker
                .as_ref()
                .map(|worker| worker.submit(job))
                .unwrap_or(false);
            if !submitted {
                // Canal lleno: la frase vuelve a la fila y se reintenta luego.
                self.prewarm.push_front(text);
                return;
            }
            self.next_job_id = id.wrapping_add(1);
            self.submitted = self.submitted.wrapping_add(1);
            self.in_flight = Some(InFlight { id, request: None });
            return;
        }
    }

    /// Sintetiza el próximo pedido (si hay) y devuelve el clip listo.
    ///
    /// Los pedidos que fallan se descartan y se cuenta el fallo: la cola nunca
    /// se traba por una frase que el motor no puede sintetizar. El prefijo es
    /// opcional: si falla, se dice igual la frase principal.
    pub fn next_clip(&mut self) -> Option<VoiceClip> {
        if self.worker.is_some() {
            // En asíncrono solo se entrega lo que el worker ya sintetizó: este
            // método nunca espera.
            self.poll();
            return self.pop_ready();
        }
        self.queue.drop_expired(self.clock);
        while let Some(request) = self.queue.pop() {
            if request.is_expired(self.clock) {
                continue;
            }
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
        self.queue.len() + usize::from(self.in_flight.is_some()) + self.ready()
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
        self.cancel_pending();
    }

    /// Saca el próximo clip listo que no haya vencido.
    fn pop_ready(&mut self) -> Option<VoiceClip> {
        while let Some(ready) = self.ready.pop_front() {
            if ready.is_expired(self.clock) {
                continue;
            }
            return Some(ready.clip);
        }
        None
    }

    fn degrade_to_text(&mut self) {
        self.stop_worker();
        self.backend = VoiceBackend::TextOnly;
        self.provider = Box::new(SilentTts);
        self.notice = Some("el motor de voz falló: el relato sigue como texto".to_string());
    }

    /// Corta el worker sin tocar el motor elegido (para reemplazar proveedor).
    fn stop_worker(&mut self) {
        self.queue.clear();
        self.ready.clear();
        self.in_flight = None;
        let pending = self.prewarm_stats.pending();
        self.prewarm_stats.failed = self.prewarm_stats.failed.saturating_add(pending);
        self.prewarm.clear();
        if let Some(mut worker) = self.worker.take() {
            worker.shutdown();
        }
    }

    /// Aplica un resultado del worker: llena la caché y arma el clip.
    fn handle_result(&mut self, result: SynthResult) {
        let current_generation = self
            .worker
            .as_ref()
            .map(VoiceWorker::generation)
            .unwrap_or(0);
        let matches = self
            .in_flight
            .as_ref()
            .is_some_and(|flight| flight.id == result.id);
        if !matches || result.generation != current_generation {
            self.discarded = self.discarded.wrapping_add(1);
            if matches {
                self.in_flight = None;
            }
            return;
        }
        let mut synthesized = 0u64;
        let mut failed = 0u64;
        for (key, samples) in result.segments {
            match samples {
                Some(samples) if !samples.is_empty() => {
                    self.cache.insert(key, samples);
                    synthesized = synthesized.saturating_add(1);
                }
                _ => failed = failed.saturating_add(1),
            }
        }
        let flight = self.in_flight.take().expect("el pedido en vuelo existe");
        let Some(request) = flight.request else {
            // Pre-calentamiento: sólo llenó la caché, no hay clip que entregar.
            self.prewarm_stats.synthesized =
                self.prewarm_stats.synthesized.saturating_add(synthesized);
            self.prewarm_stats.failed = self.prewarm_stats.failed.saturating_add(failed);
            return;
        };
        match self.clip_from_cache(&request) {
            Some(clip) => {
                self.consecutive_failures = 0;
                self.played = self.played.wrapping_add(1);
                self.ready.push_back(ReadyClip {
                    clip,
                    expires_at: request.expires_at,
                });
            }
            None => {
                self.failed = self.failed.wrapping_add(1);
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                if self.consecutive_failures >= VOICE_MAX_FAILURES {
                    // El motor no está sirviendo: se degrada a texto.
                    self.degrade_to_text();
                }
            }
        }
    }

    /// Arma el clip de un pedido con lo que ya está en la caché.
    ///
    /// El prefijo es opcional (si falta, se dice solo la frase); la frase es
    /// obligatoria.
    fn clip_from_cache(&self, request: &VoiceRequest) -> Option<VoiceClip> {
        let phrase = self.cache.peek(&normalize_text(&request.text))?;
        let mut samples = Vec::with_capacity(phrase.len());
        if let Some(prefix) = request.prefix.as_deref() {
            if let Some(prefix_samples) = self.cache.peek(&normalize_text(prefix)) {
                samples.extend_from_slice(&prefix_samples);
                let gap = (self.sample_rate as f32 * VOICE_SEGMENT_GAP_SECONDS) as usize;
                samples.resize(samples.len() + gap, 0.0);
            }
        }
        samples.extend_from_slice(&phrase);
        Some(self.render_clip(request, &samples))
    }

    /// ¿Están en caché todos los segmentos del pedido (frase y prefijo)?
    fn is_fully_cached(&self, request: &VoiceRequest) -> bool {
        let phrase = normalize_text(&request.text);
        if phrase.is_empty() || !self.cache.contains(&phrase) {
            return false;
        }
        match request.prefix.as_deref() {
            Some(prefix) => {
                let prefix = normalize_text(prefix);
                prefix.is_empty() || self.cache.contains(&prefix)
            }
            None => true,
        }
    }

    /// Segmentos de un pedido que todavía no están en la caché.
    ///
    /// El orden importa: primero la frase (obligatoria) y después el prefijo
    /// (opcional), así un fallo de la frase no gasta tiempo en el prefijo.
    fn missing_segments(&self, request: &VoiceRequest) -> Vec<VoiceSegment> {
        let mut segments = Vec::new();
        let phrase = normalize_text(&request.text);
        if !phrase.is_empty() && !self.cache.contains(&phrase) {
            segments.push((phrase, request.text.clone()));
        }
        if let Some(prefix) = request.prefix.as_deref() {
            let key = normalize_text(prefix);
            if !key.is_empty() && !self.cache.contains(&key) {
                segments.push((key, prefix.to_string()));
            }
        }
        segments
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
        Some(self.render_clip(request, &samples))
    }

    /// Arma el clip final aplicando la prosodia del pedido.
    ///
    /// La velocidad efectiva es la global por la de la línea (recortada a la
    /// escala del motor), así el ajuste del usuario sigue siendo configurable.
    /// Después del remuestreo se aplica el énfasis y se agregan las pausas de
    /// entrada y salida: la caché guarda la síntesis cruda y no se invalida al
    /// cambiar el tono.
    fn render_clip(&self, request: &VoiceRequest, samples: &[f32]) -> VoiceClip {
        let prosody = request.prosody.sanitized();
        let speed = if self.speed.is_finite() {
            (self.speed * prosody.speed).clamp(MIN_COMMENTARY_SPEED, MAX_COMMENTARY_SPEED)
        } else {
            DEFAULT_COMMENTARY_SPEED
        };
        let mut shaped = speed_pcm(samples, speed);
        if (prosody.gain - 1.0).abs() > f32::EPSILON {
            for sample in &mut shaped {
                *sample = (*sample * prosody.gain).clamp(-1.0, 1.0);
            }
        }
        let lead = pause_samples(self.sample_rate, prosody.lead_pause);
        let tail = pause_samples(self.sample_rate, prosody.tail_pause);
        if lead > 0 || tail > 0 {
            let mut with_pauses = Vec::with_capacity(lead + shaped.len() + tail);
            with_pauses.resize(lead, 0.0);
            with_pauses.extend_from_slice(&shaped);
            with_pauses.resize(with_pauses.len() + tail, 0.0);
            shaped = with_pauses;
        }
        VoiceClip {
            samples: shaped,
            text: request.spoken_text(),
            priority: request.priority,
        }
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

/// Muestras de silencio para una pausa de `seconds` a `sample_rate` Hz.
fn pause_samples(sample_rate: u32, seconds: f32) -> usize {
    (sample_rate as f32 * seconds.max(0.0)) as usize
}

impl std::fmt::Debug for VoiceEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceEngine")
            .field("enabled", &self.enabled)
            .field("backend", &self.backend)
            .field("provider", &self.provider.name())
            .field("pending", &self.queue.len())
            .field("cached", &self.cache.len())
            .field("speed", &self.speed)
            .field("async", &self.worker.is_some())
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

/// Apellido de un nombre completo: la última palabra.
///
/// El relato nombra a los jugadores por apellido, así que la previa precalienta
/// sólo esa parte: "Juan Pérez" -> "Pérez" y "Pérez" queda igual.
pub fn surname(name: &str) -> &str {
    let trimmed = name.trim();
    trimmed.split_whitespace().last().unwrap_or(trimmed)
}

/// Acelera o frena el PCM sin salirse de `[-1, 1]`.
///
/// Remuestrea linealmente: `speed` > 1 acorta (1.5 = 50% más rápido) y
/// `speed` < 1 alarga. Es determinista y no depende del backend TTS, así que
/// funciona igual con Piper, SAPI o un proveedor de test; a cambio, mueve el
/// tono junto con la velocidad (como acelerar una cinta).
pub fn speed_pcm(samples: &[f32], speed: f32) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    let speed = if speed.is_finite() {
        speed.clamp(MIN_COMMENTARY_SPEED, MAX_COMMENTARY_SPEED)
    } else {
        1.0
    };
    let out_len = ((samples.len() as f32) / speed).round().max(1.0) as usize;
    let last = samples.len() - 1;
    let mut out = Vec::with_capacity(out_len);
    for index in 0..out_len {
        let position = index as f32 * speed;
        let base = position.floor() as usize;
        let fraction = position - base as f32;
        let a = samples[base.min(last)];
        let b = samples[(base + 1).min(last)];
        // Interpolar nunca debería salirse del rango de entrada, pero se
        // recorta igual: un proveedor podría devolver muestras fuera de escala.
        out.push((a + (b - a) * fraction).clamp(-1.0, 1.0));
    }
    out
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
        Self::detect_with(&piper_dirs())
    }

    /// Detección sobre directorios ya resueltos (sin volver a mirar el entorno).
    fn detect_with(dirs: &[PathBuf]) -> Option<Self> {
        let bin = detect_piper_binary(dirs)?;
        let model = detect_piper_model(dirs)?;
        Some(Self::new(bin, model))
    }

    /// Detección pura sobre directorios dados (tests: sin entorno ni PATH).
    #[cfg(test)]
    fn detect_in(dirs: &[PathBuf]) -> Option<Self> {
        let bin = piper_binary_in(dirs)?;
        let model = piper_model_in(dirs)?;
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

/// Subdirectorios de una raíz del proyecto donde puede vivir la instalación TTS.
///
/// `tools/tts` es el layout del repo (binario en `piper/`, voces en `models/`);
/// `assets/tts`, `tts` y `tools/piper` son ubicaciones alternativas que ya
/// existían o que sirven para empaquetar el juego. El orden es la prioridad.
const PIPER_SUBDIRS: &[&str] = &["tools/tts", "assets/tts", "tts", "tools/piper"];

/// Nombres del binario de Piper, en orden de preferencia.
#[cfg(windows)]
const PIPER_BINARY_NAMES: &[&str] = &["piper.exe", "piper"];
#[cfg(not(windows))]
const PIPER_BINARY_NAMES: &[&str] = &["piper", "piper.exe"];

/// Agrega un directorio si no estaba (la búsqueda queda determinista).
fn push_unique(dirs: &mut Vec<PathBuf>, dir: PathBuf) {
    if !dirs.iter().any(|known| known == &dir) {
        dirs.push(dir);
    }
}

/// Une una raíz con un subdirectorio escrito como `a/b` usando los separadores
/// nativos de la plataforma.
fn join_subdir(root: &Path, subdir: &str) -> PathBuf {
    subdir
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

/// Suma `start` y todos sus ancestros (el más cercano primero).
fn push_ancestors(roots: &mut Vec<PathBuf>, start: &Path) {
    for ancestor in start.ancestors() {
        if ancestor.as_os_str().is_empty() {
            continue;
        }
        push_unique(roots, ancestor.to_path_buf());
    }
}

/// Raíces donde buscar: el ejecutable y el directorio actual con sus ancestros.
///
/// El ejecutable cubre el juego instalado (o `target\debug`); el directorio
/// actual cubre `cargo run` desde cualquier carpeta del repo.
fn project_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(executable) = std::env::current_exe() {
        if let Some(dir) = executable.parent() {
            push_ancestors(&mut roots, dir);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        push_ancestors(&mut roots, &cwd);
    }
    roots
}

/// Expande raíces del proyecto a directorios TTS, en orden de prioridad.
fn piper_search_dirs(roots: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for root in roots {
        for subdir in PIPER_SUBDIRS {
            push_unique(&mut dirs, join_subdir(&root, subdir));
        }
        // Instalación suelta al lado del ejecutable (o del directorio actual).
        push_unique(&mut dirs, root);
    }
    dirs
}

/// Directorios TTS: instalación del usuario primero y después el proyecto.
///
/// Separado del entorno para poder probar la prioridad con rutas fijas.
fn tts_dirs(local_app_data: Option<&Path>, roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = local_app_data {
        push_unique(&mut dirs, local.join("rustball").join("tts"));
    }
    for dir in piper_search_dirs(roots) {
        push_unique(&mut dirs, dir);
    }
    dirs
}

/// Directorios donde se buscan binario y modelos en esta máquina.
fn piper_dirs() -> Vec<PathBuf> {
    tts_dirs(user_data_base().as_deref(), project_roots())
}

/// Base del directorio de datos del usuario según la plataforma.
///
/// En Windows es `%LOCALAPPDATA%`; en Linux, `$XDG_DATA_HOME` o
/// `~/.local/share`. La instalación de TTS vive en `rustball/tts` dentro de esa
/// base (ver [`tts_dirs`]).
fn user_data_base() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        xdg_data_base(
            std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).as_deref(),
            std::env::var_os("HOME").map(PathBuf::from).as_deref(),
        )
    }
}

/// Base XDG de datos: `$XDG_DATA_HOME` o `~/.local/share` (Linux y otros Unix).
fn xdg_data_base(xdg_data_home: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    xdg_data_home
        .map(Path::to_path_buf)
        .or_else(|| home.map(|home| home.join(".local").join("share")))
}

/// Primer binario de Piper que exista en los directorios dados.
fn piper_binary_in(dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        // El binario puede estar suelto en el directorio TTS o en `piper/`
        // (layout del repo: `tools/tts/piper/piper.exe`).
        for bin_dir in [dir.clone(), dir.join("piper")] {
            for name in PIPER_BINARY_NAMES {
                let candidate = bin_dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Modelos `.onnx` que haya en un directorio (sin entrar en subdirectorios).
fn onnx_models_in(dir: &Path) -> Vec<PathBuf> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("onnx"))
        })
        .collect()
}

/// Primer modelo de Piper que exista en los directorios dados.
///
/// Mira `models/` (layout instalado) y también el propio directorio (modelo
/// suelto al lado del binario).
fn piper_model_in(dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        if let Some(model) = pick_model(onnx_models_in(&dir.join("models"))) {
            return Some(model);
        }
        // Modelo suelto al lado del binario (sólo si el binario está ahí): así
        // no se cuela un `.onnx` ajeno de un directorio ancestro cualquiera.
        if piper_binary_in(std::slice::from_ref(dir)).is_some() {
            if let Some(model) = pick_model(onnx_models_in(dir)) {
                return Some(model);
            }
        }
    }
    None
}

/// Busca el binario de Piper: entorno, PATH y rutas convencionales.
fn detect_piper_binary(dirs: &[PathBuf]) -> Option<PathBuf> {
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
    piper_binary_in(dirs)
}

/// Busca el modelo de Piper: entorno y directorios convencionales.
fn detect_piper_model(dirs: &[PathBuf]) -> Option<PathBuf> {
    if let Some(value) = std::env::var_os(PiperTts::MODEL_ENV) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    piper_model_in(dirs)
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
    use std::sync::Mutex;

    use super::*;
    use crate::narrative::NarrativeCategory;
    use crate::stadium::Scoreline;

    /// Proveedor falso: registra los textos pedidos y falla los indicados.
    struct FakeTts {
        log: Arc<Mutex<Vec<String>>>,
        fail: Vec<String>,
        samples: Vec<f32>,
    }

    impl FakeTts {
        fn new(log: Arc<Mutex<Vec<String>>>, samples: Vec<f32>) -> Self {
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
            self.log.lock().expect("log").push(text.to_string());
            if self.fail.iter().any(|failed| failed == text) {
                return None;
            }
            Some(self.samples.clone())
        }
    }

    fn line(text: &str, category: NarrativeCategory) -> CommentaryLine {
        CommentaryLine {
            at: 0.0,
            origin: 0.0,
            event: None,
            scoreline: Scoreline::DRAW,
            text: text.to_string(),
            category,
        }
    }

    fn engine_with_fake(samples: Vec<f32>) -> (VoiceEngine, Arc<Mutex<Vec<String>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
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
    fn queue_discards_expired_requests() {
        let mut queue = VoiceQueue::new(8);
        queue.push(VoiceRequest::new("vieja", 90).with_expiry(10.0));
        queue.push(VoiceRequest::new("nueva", 10).with_expiry(30.0));
        queue.push(VoiceRequest::new("sin vencimiento", 20));
        assert_eq!(queue.drop_expired(20.0), 1);
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.expired(), 1);
        // La prioridad sigue mandando entre las que quedan.
        assert_eq!(
            queue.pop().map(|request| request.text),
            Some("sin vencimiento".to_string())
        );
        assert_eq!(queue.drop_expired(100.0), 1);
        assert_eq!(queue.expired(), 2);
        assert!(queue.is_empty());
    }

    #[test]
    fn priority_protects_the_goal_and_expiry_frees_the_queue() {
        let mut queue = VoiceQueue::new(2);
        queue.push(VoiceRequest::new("contexto viejo", 55).with_expiry(10.0));
        queue.push(VoiceRequest::new("remate", 100).with_expiry(10.0));
        // Un gol entra aunque la cola esté llena: desplaza lo menos importante.
        assert!(queue.push(VoiceRequest::new("¡Gol!", 110).with_expiry(20.0)));
        assert_eq!(
            queue.pop().map(|request| request.text),
            Some("¡Gol!".to_string())
        );
        assert_eq!(
            queue.pop().map(|request| request.text),
            Some("remate".to_string())
        );
        // Lo vencido se libera antes de encolar lo nuevo.
        queue.push(VoiceRequest::new("vieja", 100).with_expiry(10.0));
        assert_eq!(queue.drop_expired(20.0), 1);
        assert!(queue.push(VoiceRequest::new("nueva", 10)));
        assert_eq!(
            queue.pop().map(|request| request.text),
            Some("nueva".to_string())
        );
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
    fn speed_pcm_scales_length_deterministically() {
        let input: Vec<f32> = (0..200).map(|i| ((i as f32) * 0.37).sin()).collect();
        assert_eq!(speed_pcm(&input, 1.0).len(), input.len());
        assert_eq!(speed_pcm(&input, 2.0).len(), 100);
        assert_eq!(speed_pcm(&input, 0.5).len(), 400);
        assert_eq!(
            speed_pcm(&input, 1.5).len(),
            (200.0_f32 / 1.5).round() as usize
        );
        // Determinista: la misma entrada da exactamente la misma salida.
        for speed in [0.5, 1.0, 1.5, 2.0] {
            assert_eq!(
                speed_pcm(&input, speed),
                speed_pcm(&input, speed),
                "{speed}"
            );
        }
        assert!(speed_pcm(&[], 1.5).is_empty());
        // Una rampa conserva forma y extremos.
        let ramp = [0.0, 0.25, 0.5, 0.75, 1.0];
        let fast = speed_pcm(&ramp, 2.0);
        assert_eq!(fast.len(), 3);
        assert!((fast[0] - 0.0).abs() < 1e-6);
        assert!((fast[2] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn speed_pcm_never_clips() {
        let input = [0.0, 1.0, -1.0, 1.5, -1.5, 0.25, -0.75, 0.9, -0.2, 2.0];
        for speed in [0.5, 1.0, 1.5, 2.0, 2.5, 10.0, f32::NAN] {
            let out = speed_pcm(&input, speed);
            assert!(!out.is_empty(), "{speed}");
            assert!(
                out.iter().all(|sample| (-1.0..=1.0).contains(sample)),
                "{speed}: {out:?}"
            );
        }
    }

    #[test]
    fn speed_is_applied_to_clips_without_invalidating_the_cache() {
        let (mut engine, log) = engine_with_fake(vec![0.5; 100]);
        engine.set_speed(2.0);
        assert_eq!(engine.speed(), 2.0);
        assert!(engine.enqueue_text("hola", 50));
        let fast = engine.next_clip().expect("clip rápido");
        assert_eq!(fast.samples.len(), 50);
        assert!(fast
            .samples
            .iter()
            .all(|sample| (*sample - 0.5).abs() < 1e-6));

        engine.set_speed(0.5);
        assert!(engine.enqueue_text("hola", 50));
        assert_eq!(engine.next_clip().expect("clip lento").samples.len(), 200);

        engine.set_speed(1.0);
        assert!(engine.enqueue_text("hola", 50));
        assert_eq!(engine.next_clip().expect("clip normal").samples.len(), 100);
        // La velocidad no cambia la clave de caché: se sintetizó una sola vez.
        assert_eq!(log.lock().expect("log").len(), 1);
        assert_eq!(engine.cache().hits(), 2);
    }

    #[test]
    fn speed_is_clamped_and_the_default_matches_the_config() {
        let (mut engine, _log) = engine_with_fake(vec![0.1; 4]);
        assert_eq!(engine.speed(), DEFAULT_COMMENTARY_SPEED);
        engine.set_speed(99.0);
        assert_eq!(engine.speed(), MAX_COMMENTARY_SPEED);
        engine.set_speed(-1.0);
        assert_eq!(engine.speed(), MIN_COMMENTARY_SPEED);
        engine.set_speed(f32::NAN);
        assert_eq!(engine.speed(), DEFAULT_COMMENTARY_SPEED);
    }

    #[test]
    fn prosody_catalog_is_sane_and_distinct() {
        let presets = [
            Prosody::NORMAL,
            Prosody::GOAL,
            Prosody::CHANCE,
            Prosody::FOUL,
            Prosody::FINAL,
            Prosody::CONTEXT,
            Prosody::MOMENTUM,
            Prosody::TOURNAMENT,
        ];
        for prosody in presets {
            assert!((0.5..=2.0).contains(&prosody.speed), "{prosody:?}");
            assert!((0.0..=1.0).contains(&prosody.gain), "{prosody:?}");
            assert!(prosody.total_pause() >= 0.0, "{prosody:?}");
        }
        // El gol se grita y el contexto se cuenta tranquilo.
        let goal = Prosody::GOAL;
        let context = Prosody::CONTEXT;
        let final_whistle = Prosody::FINAL;
        assert!(goal.speed > context.speed);
        assert!(goal.gain > context.gain);
        assert!(goal.speed > final_whistle.speed);
        assert!(Prosody::FINAL.total_pause() >= Prosody::GOAL.total_pause());
    }

    #[test]
    fn prosody_follows_the_type_of_line() {
        let goal = CommentaryLine {
            event: Some(StadiumEvent::Goal { home: true }),
            ..line("¡Gol!", NarrativeCategory::Event)
        };
        let shot = CommentaryLine {
            event: Some(StadiumEvent::Shot { on_target: true }),
            ..line("¡Remate!", NarrativeCategory::Event)
        };
        let foul = CommentaryLine {
            event: Some(StadiumEvent::Foul),
            ..line("¡Falta!", NarrativeCategory::Event)
        };
        let final_whistle = CommentaryLine {
            event: Some(StadiumEvent::FullTime),
            ..line("¡Final!", NarrativeCategory::Event)
        };
        assert_eq!(Prosody::for_line(&goal), Prosody::GOAL);
        assert_eq!(Prosody::for_line(&shot), Prosody::CHANCE);
        assert_eq!(Prosody::for_line(&foul), Prosody::FOUL);
        assert_eq!(Prosody::for_line(&final_whistle), Prosody::FINAL);
        assert_eq!(
            Prosody::for_line(&line("posesión", NarrativeCategory::Possession)),
            Prosody::CONTEXT
        );
        assert_eq!(
            Prosody::for_line(&line("momentum", NarrativeCategory::Momentum)),
            Prosody::MOMENTUM
        );
        assert_eq!(
            Prosody::for_line(&line("torneo", NarrativeCategory::Tournament)),
            Prosody::TOURNAMENT
        );
        // El pedido de voz se lleva la prosodia de la línea.
        assert_eq!(VoiceRequest::from_line(&goal, None).prosody, Prosody::GOAL);
        assert_eq!(
            VoiceRequest::from_line(&line("posesión", NarrativeCategory::Possession), None).prosody,
            Prosody::CONTEXT
        );
    }

    #[test]
    fn prosody_shapes_length_level_and_pauses() {
        let raw = vec![0.5f32; 44_100];
        let (mut engine, _log) = engine_with_fake(raw.clone());
        engine.set_speed(1.0);
        engine.cache.insert(normalize_text("hola"), raw);
        let request = |prosody| VoiceRequest::new("hola", 50).with_prosody(prosody);
        let goal = engine
            .clip_from_cache(&request(Prosody::GOAL))
            .expect("clip");
        let context = engine
            .clip_from_cache(&request(Prosody::CONTEXT))
            .expect("clip");
        // El gol se dice más rápido: menos muestras que el contexto calmo.
        assert!(goal.samples.len() < context.samples.len());
        // Sin pausa de entrada el gol arranca con la voz.
        assert_eq!(goal.samples[0], 0.5);
        // El contexto arranca con silencio y baja el énfasis.
        let lead = pause_samples(44_100, Prosody::CONTEXT.lead_pause);
        assert!(lead > 0);
        assert!(context.samples[..lead].iter().all(|sample| *sample == 0.0));
        assert!((context.samples[lead] - 0.425).abs() < 1e-6);
        // El cierre termina con aire.
        let final_whistle = engine
            .clip_from_cache(&request(Prosody::FINAL))
            .expect("clip");
        assert_eq!(final_whistle.samples.last(), Some(&0.0));
        // La prosodia no altera el texto ni la caché de frases.
        assert_eq!(goal.text, "hola");
        assert_eq!(engine.cache.len(), 1);
        assert_eq!(engine.cache.peek("hola").expect("frase").len(), 44_100);
    }

    #[test]
    fn prosody_multiplies_the_global_speed() {
        let raw = vec![0.4f32; 44_100];
        let (mut engine, _log) = engine_with_fake(raw.clone());
        engine.cache.insert(normalize_text("hola"), raw);
        let request = VoiceRequest::new("hola", 50).with_prosody(Prosody::GOAL);
        engine.set_speed(1.0);
        let normal = engine.clip_from_cache(&request).expect("clip");
        engine.set_speed(2.0);
        let fast = engine.clip_from_cache(&request).expect("clip");
        assert!(fast.samples.len() < normal.samples.len());
        // El ajuste global se sigue leyendo y recortando.
        assert_eq!(engine.speed(), 2.0);
        engine.set_speed(99.0);
        assert_eq!(engine.speed(), MAX_COMMENTARY_SPEED);
    }

    #[test]
    fn prosody_application_is_deterministic() {
        let raw = vec![0.3f32; 1_000];
        let (mut engine, _log) = engine_with_fake(raw.clone());
        engine.cache.insert(normalize_text("hola"), raw);
        let request = VoiceRequest::new("hola", 50).with_prosody(Prosody::CHANCE);
        assert_eq!(
            engine.clip_from_cache(&request),
            engine.clip_from_cache(&request)
        );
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
        // Este test mide el armado crudo de segmentos: sin acelerar.
        engine.set_speed(1.0);
        assert!(engine.enqueue_text("buen pase", 50));
        // Cambiar el prefijo dinámico no invalida la frase.
        engine.set_prefix("Río Plate");
        assert!(engine.enqueue_text("buen pase", 50));
        engine.set_prefix("Boca del Sur");
        assert!(engine.enqueue_text("buen pase", 50));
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
        let log = log.lock().expect("log");
        assert_eq!(log.iter().filter(|text| *text == "buen pase").count(), 1);
        assert_eq!(log.iter().filter(|text| *text == "Río Plate").count(), 1);
        assert_eq!(log.iter().filter(|text| *text == "Boca del Sur").count(), 1);
        assert_eq!(engine.cache().hits(), 2, "los clips 2 y 3 reusan la frase");
        assert_eq!(engine.played(), 3);
        assert_eq!(engine.failed(), 0);
    }

    #[test]
    fn failed_synthesis_is_counted_and_the_queue_drains() {
        let log = Arc::new(Mutex::new(Vec::new()));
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
        let log = Arc::new(Mutex::new(Vec::new()));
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
    fn expired_lines_never_reach_the_clip() {
        let (mut engine, log) = engine_with_fake(vec![0.4; 20]);
        let stale = CommentaryLine {
            at: 5.0,
            origin: 5.0,
            event: Some(StadiumEvent::Corner),
            ..line("córner viejo", NarrativeCategory::Event)
        };
        assert!(engine.enqueue_line(&stale));
        engine.set_clock(stale.expires_at() + VOICE_EXPIRY_GRACE + 1.0);
        assert!(engine.next_clip().is_none());
        assert!(log.lock().expect("log").is_empty(), "no se sintetizó");
        assert_eq!(engine.queue().expired(), 1);
    }

    #[test]
    fn a_goal_survives_while_context_expires() {
        let (mut engine, _log) = engine_with_fake(vec![0.2; 8]);
        engine.enqueue_line(&line("posesión", NarrativeCategory::Possession));
        let goal = CommentaryLine {
            at: 1.0,
            event: Some(StadiumEvent::Goal { home: true }),
            ..line("¡Gol!", NarrativeCategory::Event)
        };
        engine.enqueue_line(&goal);
        // El contexto (vida corta) ya venció; el gol (jugada clave) no.
        engine.set_clock(7.0);
        let clip = engine.next_clip().expect("el gol se dice");
        assert_eq!(clip.text, "¡Gol!");
        assert_eq!(engine.queue().expired(), 1);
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

    /// Directorio temporal único por test, borrado al salir.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = rb_core::testing::tmp_root().join(format!(
                "rb_audio_{}_{}_{}",
                std::process::id(),
                tag,
                id
            ));
            std::fs::create_dir_all(&path).expect("directorio temporal");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Instalación TTS mínima con el layout del repo dentro de `root`.
    fn install_tts(root: &Path, model: &str) -> (PathBuf, PathBuf) {
        let bin_dir = root.join("tools").join("tts").join("piper");
        let model_dir = root.join("tools").join("tts").join("models");
        std::fs::create_dir_all(&bin_dir).expect("directorio del binario");
        std::fs::create_dir_all(&model_dir).expect("directorio de modelos");
        let bin = bin_dir.join(PIPER_BINARY_NAMES[0]);
        let model = model_dir.join(model);
        std::fs::write(&bin, b"").expect("binario falso");
        std::fs::write(&model, b"").expect("modelo falso");
        (bin, model)
    }

    #[test]
    fn tts_dirs_prioritize_user_install_then_project_layout() {
        let local = PathBuf::from("local-app-data");
        let root = PathBuf::from("game-root");
        let dirs = tts_dirs(Some(&local), vec![root.clone()]);
        assert_eq!(dirs[0], local.join("rustball").join("tts"));
        assert_eq!(dirs[1], root.join("tools").join("tts"));
        assert!(dirs.contains(&root.join("assets").join("tts")));
        assert!(dirs.contains(&root.join("tools").join("piper")));
        assert_eq!(dirs.len(), 1 + PIPER_SUBDIRS.len() + 1);
        // Sin instalación del usuario la primera es la del proyecto.
        let dirs = tts_dirs(None, vec![root.clone()]);
        assert_eq!(dirs[0], root.join("tools").join("tts"));
    }

    #[test]
    fn user_data_base_prefers_xdg_then_home() {
        let xdg = PathBuf::from("/xdg/data");
        let home = PathBuf::from("/home/jugador");
        assert_eq!(xdg_data_base(Some(&xdg), Some(&home)), Some(xdg));
        assert_eq!(
            xdg_data_base(None, Some(&home)),
            Some(home.join(".local").join("share"))
        );
        assert_eq!(xdg_data_base(None, None), None);
    }

    #[test]
    fn search_dirs_are_deterministic_and_deduplicated() {
        let root = PathBuf::from("game-root");
        let dirs = piper_search_dirs([root.clone(), root.clone()]);
        assert_eq!(dirs, piper_search_dirs([root.clone()]));
        let mut unique = dirs.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), dirs.len(), "hay directorios repetidos");
        assert_eq!(dirs.len(), PIPER_SUBDIRS.len() + 1);
    }

    #[test]
    fn piper_is_detected_in_the_project_layout() {
        let root = TempDir::new("project");
        let (bin, model) = install_tts(root.path(), "es_AR-daniela-high.onnx");
        let dirs = piper_search_dirs([root.path().to_path_buf()]);
        assert_eq!(piper_binary_in(&dirs), Some(bin.clone()));
        assert_eq!(piper_model_in(&dirs), Some(model.clone()));
        let detected = PiperTts::detect_in(&dirs).expect("instalación completa");
        assert_eq!(detected.bin(), bin.as_path());
        assert_eq!(detected.model(), model.as_path());
        // Sin `.onnx.json` cae en la frecuencia por defecto.
        assert_eq!(detected.model_sample_rate(), PIPER_DEFAULT_SAMPLE_RATE);
    }

    #[test]
    fn detection_prefers_the_first_root_over_later_ones() {
        let first = TempDir::new("first");
        let second = TempDir::new("second");
        let (first_bin, first_model) = install_tts(first.path(), "es_ES-davefx-medium.onnx");
        let (second_bin, _) = install_tts(second.path(), "es_AR-daniela-high.onnx");
        let dirs = piper_search_dirs([first.path().to_path_buf(), second.path().to_path_buf()]);
        assert_eq!(piper_binary_in(&dirs), Some(first_bin));
        // La raíz manda sobre la preferencia de voz: es_ES de la primera gana
        // al es_AR de la segunda.
        assert_eq!(piper_model_in(&dirs), Some(first_model));
        assert_ne!(piper_binary_in(&dirs), Some(second_bin));
    }

    #[test]
    fn model_detection_prefers_spanish_within_a_directory() {
        let root = TempDir::new("models");
        let (_, _) = install_tts(root.path(), "es_MX-ald-medium.onnx");
        let models_dir = root.path().join("tools").join("tts").join("models");
        std::fs::write(models_dir.join("en_US-amy-medium.onnx"), b"").expect("voz inglesa");
        std::fs::write(models_dir.join("es_ES-davefx-medium.onnx"), b"").expect("voz española");
        let dirs = piper_search_dirs([root.path().to_path_buf()]);
        assert_eq!(
            piper_model_in(&dirs),
            Some(models_dir.join("es_ES-davefx-medium.onnx"))
        );
    }

    #[test]
    fn detection_without_install_falls_back_to_none() {
        let root = TempDir::new("empty");
        let dirs = piper_search_dirs([root.path().to_path_buf()]);
        assert_eq!(piper_binary_in(&dirs), None);
        assert_eq!(piper_model_in(&dirs), None);
        assert!(PiperTts::detect_in(&dirs).is_none());
    }

    #[test]
    fn notice_explains_the_chosen_backend() {
        let text = voice_notice(TtsPreference::Auto, VoiceBackend::TextOnly, None)
            .expect("el fallback avisa");
        assert!(text.contains("texto"), "{text}");
        let piper = PiperTts::new("piper.exe", "es_AR-daniela-high.onnx");
        let notice = voice_notice(TtsPreference::Auto, VoiceBackend::Piper, Some(&piper))
            .expect("Piper avisa");
        assert!(notice.contains("Piper"), "{notice}");
        assert!(notice.contains("es_AR-daniela-high.onnx"), "{notice}");
        let off =
            voice_notice(TtsPreference::Off, VoiceBackend::TextOnly, None).expect("apagada avisa");
        assert!(off.contains("apagada"), "{off}");
        // Un motor propio (tests) no trae aviso: no hubo detección.
        let (engine, _log) = engine_with_fake(vec![0.1; 4]);
        assert_eq!(engine.notice(), None);
    }

    #[test]
    fn engine_speaks_the_most_important_request_first() {
        let (mut engine, _log) = engine_with_fake(vec![0.5; 10]);
        assert!(engine.enqueue_text("contexto", 30));
        assert!(engine.enqueue_text("gol", 110));
        assert_eq!(
            engine.next_clip().map(|clip| clip.text),
            Some("gol".to_string())
        );
        assert_eq!(
            engine.next_clip().map(|clip| clip.text),
            Some("contexto".to_string())
        );
        assert!(engine.next_clip().is_none());
    }

    /// Proveedor falso que avisa cuando empieza a sintetizar y espera permiso.
    ///
    /// Si el motor que lo llama se bloquea esperándolo, el `recv_timeout`
    /// vence: el test falla por la aserción en vez de colgarse para siempre.
    struct GatedTts {
        log: Arc<Mutex<Vec<String>>>,
        entered: mpsc::Sender<String>,
        release: mpsc::Receiver<()>,
        /// Texto que se bloquea (los demás salen enseguida).
        gate: String,
        samples: Vec<f32>,
    }

    impl TtsProvider for GatedTts {
        fn name(&self) -> &'static str {
            "gated"
        }

        fn synthesize(&mut self, text: &str, _sample_rate: u32) -> Option<Vec<f32>> {
            self.log.lock().expect("log").push(text.to_string());
            if text == self.gate {
                self.entered.send(text.to_string()).ok();
                let _ = self.release.recv_timeout(Duration::from_secs(5));
            }
            Some(self.samples.clone())
        }
    }

    /// Motor asíncrono + aviso de entrada + permiso de salida + log del fake.
    type GatedEngine = (
        VoiceEngine,
        mpsc::Receiver<String>,
        mpsc::Sender<()>,
        Arc<Mutex<Vec<String>>>,
    );

    /// Motor asíncrono con una frase `gate` que queda bloqueada hasta liberarla.
    fn engine_with_gated(gate: &str) -> GatedEngine {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let log = Arc::new(Mutex::new(Vec::new()));
        let tts = GatedTts {
            log: log.clone(),
            entered: entered_tx,
            release: release_rx,
            gate: gate.to_string(),
            samples: vec![0.5; 16],
        };
        let engine = VoiceEngine::with_provider(VoiceBackend::Piper, Box::new(tts), 44_100);
        (engine, entered_rx, release_tx, log)
    }

    #[test]
    fn async_synthesis_does_not_block_the_game_thread() {
        let (mut engine, entered, release, _log) = engine_with_gated("frase lenta");
        assert!(engine.start_async());
        assert!(engine.is_async());
        assert!(engine.enqueue_text("frase lenta", 100));
        // El pedido viaja al worker cuando el motor hace poll (no bloquea).
        engine.poll();
        // El worker está adentro de la síntesis, bloqueado.
        entered
            .recv_timeout(Duration::from_secs(5))
            .expect("el worker no arrancó");

        // El hilo del juego puede seguir: nada de esto espera al worker.
        engine.poll();
        assert!(engine.next_clip().is_none(), "todavía no hay clip");
        assert_eq!(engine.ready(), 0);
        assert_eq!(engine.pending(), 1, "el pedido sigue en vuelo");

        // Recién al liberar el worker aparece el clip.
        release.send(()).expect("liberar el worker");
        let clip = engine
            .wait_for_clip(Duration::from_secs(5))
            .expect("el clip llegó");
        assert_eq!(clip.text, "frase lenta");
        assert_eq!(engine.played(), 1);
        engine.shutdown();
    }

    #[test]
    fn async_worker_delivers_clips_in_priority_order() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let fake = FakeTts::new(log.clone(), vec![0.5; 8]);
        let mut engine = VoiceEngine::with_provider(VoiceBackend::Piper, Box::new(fake), 44_100);
        assert!(engine.start_async());
        assert!(engine.enqueue_text("contexto", 30));
        assert!(engine.enqueue_text("gol", 110));
        assert!(engine.enqueue_text("remate", 100));

        let mut texts = Vec::new();
        while texts.len() < 3 {
            let clip = engine
                .wait_for_clip(Duration::from_secs(5))
                .expect("clip del worker");
            texts.push(clip.text);
        }
        assert_eq!(texts, ["gol", "remate", "contexto"]);
        assert_eq!(engine.played(), 3);
        assert_eq!(engine.pending(), 0);
        assert_eq!(engine.submitted(), 3);
        engine.shutdown();
    }

    #[test]
    fn async_cancel_discards_pending_and_in_flight() {
        let (mut engine, entered, release, _log) = engine_with_gated("vieja");
        assert!(engine.start_async());
        assert!(engine.enqueue_text("vieja", 100));
        engine.poll();
        entered
            .recv_timeout(Duration::from_secs(5))
            .expect("el worker no arrancó");
        assert!(engine.enqueue_text("otra vieja", 90));

        // Cambia el partido: se descarta lo pendiente y lo que está en vuelo.
        engine.cancel_pending();
        assert_eq!(engine.pending(), 0);
        release.send(()).expect("liberar el worker");

        // Lo nuevo se sintetiza sin esperar al resultado viejo.
        assert!(engine.enqueue_text("nueva", 100));
        let clip = engine
            .wait_for_clip(Duration::from_secs(5))
            .expect("clip nuevo");
        assert_eq!(clip.text, "nueva");
        assert!(engine.discarded() >= 1, "el resultado viejo se descartó");
        engine.shutdown();
    }

    /// Proveedor falso que marca cuándo se lo libera (fin del worker).
    struct DropFlagTts {
        dropped: Arc<AtomicBool>,
    }

    impl TtsProvider for DropFlagTts {
        fn name(&self) -> &'static str {
            "drop-flag"
        }

        fn synthesize(&mut self, _text: &str, _sample_rate: u32) -> Option<Vec<f32>> {
            Some(vec![0.25; 8])
        }
    }

    impl Drop for DropFlagTts {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn async_shutdown_joins_the_worker_and_frees_the_model() {
        let dropped = Arc::new(AtomicBool::new(false));
        let mut engine = VoiceEngine::with_provider(
            VoiceBackend::Piper,
            Box::new(DropFlagTts {
                dropped: dropped.clone(),
            }),
            44_100,
        );
        assert!(engine.start_async());
        assert!(engine.enqueue_text("hola", 100));
        let clip = engine.wait_for_clip(Duration::from_secs(5)).expect("clip");
        assert_eq!(clip.text, "hola");

        engine.shutdown();
        assert!(!engine.is_async());
        assert!(
            dropped.load(Ordering::SeqCst),
            "el worker no liberó el proveedor al apagarse"
        );
        assert_eq!(engine.backend(), VoiceBackend::TextOnly);
        assert!(engine.next_clip().is_none());
    }

    #[test]
    fn async_worker_reuses_the_cache_and_the_prefix() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let fake = FakeTts::new(log.clone(), vec![0.5; 10]);
        let mut engine = VoiceEngine::with_provider(VoiceBackend::Piper, Box::new(fake), 44_100);
        // Este test mide el armado crudo de segmentos: sin acelerar.
        engine.set_speed(1.0);
        assert!(engine.start_async());

        engine.set_prefix("Río Plate");
        assert!(engine.enqueue_text("buen pase", 100));
        let first = engine
            .wait_for_clip(Duration::from_secs(5))
            .expect("clip con prefijo");
        assert_eq!(first.text, "Río Plate buen pase");
        let gap = (44_100.0 * VOICE_SEGMENT_GAP_SECONDS) as usize;
        assert_eq!(first.samples.len(), 10 + gap + 10);

        // La misma frase con otro prefijo reusa el PCM de la frase.
        engine.set_prefix("Boca del Sur");
        assert!(engine.enqueue_text("buen pase", 100));
        let second = engine
            .wait_for_clip(Duration::from_secs(5))
            .expect("clip con otro prefijo");
        assert_eq!(second.text, "Boca del Sur buen pase");
        let log = log.lock().expect("log");
        assert_eq!(log.iter().filter(|text| *text == "buen pase").count(), 1);
        assert_eq!(log.iter().filter(|text| *text == "Río Plate").count(), 1);
        assert_eq!(log.iter().filter(|text| *text == "Boca del Sur").count(), 1);
        drop(log);
        engine.shutdown();
    }

    #[test]
    fn async_failures_degrade_to_text() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let fake = FakeTts::new(log, vec![0.1; 4]).failing(["a", "b"]);
        let mut engine = VoiceEngine::with_provider(VoiceBackend::Piper, Box::new(fake), 44_100);
        assert!(engine.start_async());
        assert!(engine.enqueue_text("a", 100));
        assert!(engine.enqueue_text("b", 100));
        assert!(engine.wait_for_clip(Duration::from_secs(5)).is_none());
        assert_eq!(engine.failed(), VOICE_MAX_FAILURES as u64);
        assert_eq!(engine.backend(), VoiceBackend::TextOnly);
        assert!(!engine.is_async());
    }

    #[test]
    fn surname_is_the_last_word() {
        assert_eq!(surname("Juan Pérez"), "Pérez");
        assert_eq!(surname("  Pérez  "), "Pérez");
        assert_eq!(surname("Van der Sar"), "Sar");
        assert_eq!(surname(""), "");
    }

    #[test]
    fn prewarm_plan_dedupes_normalizes_and_caps() {
        let mut plan = VoicePrewarm::new();
        assert!(plan.push("  Río   Plate "));
        assert!(!plan.push("Río Plate"), "el duplicado no debe entrar");
        assert!(!plan.push("   "), "lo vacío no debe entrar");
        assert_eq!(plan.phrases(), &["Río Plate".to_string()]);
        // Los apellidos salen de los nombres completos y no se repiten.
        let plan = plan
            .with_squad(["Juan Pérez", "Pérez"])
            .with_club("Boca del Sur")
            .with_frequent_calls();
        assert_eq!(plan.phrases().iter().filter(|p| *p == "Pérez").count(), 1);
        assert_eq!(
            plan.phrases()
                .iter()
                .filter(|p| FREQUENT_CALLS.contains(&p.as_str()))
                .count(),
            FREQUENT_CALLS.len()
        );
        // El plan completo de un partido junta clubes, los 22 titulares y
        // conectores de alta frecuencia.
        let home = [
            "Juan Uno",
            "Luis Dos",
            "Pedro Tres",
            "Ana Cuatro",
            "Ema Cinco",
            "Sofi Seis",
            "Hugo Siete",
            "Iván Ocho",
            "Raúl Nueve",
            "Leo Diez",
            "Nico Once",
        ];
        let away = [
            "Juan Uno",
            "Luis Dos",
            "Pedro Tres",
            "Ana Cuatro",
            "Ema Cinco",
            "Sofi Seis",
            "Hugo Siete",
            "Iván Ocho",
            "Raúl Nueve",
            "Leo Diez",
            "Tito Doce",
        ];
        let plan = VoicePrewarm::for_match("Río Plate", &home, "Boca del Sur", &away);
        assert!(!plan.is_empty());
        assert!(plan.len() <= VOICE_PREWARM_CAPACITY);
        for club in ["Río Plate", "Boca del Sur"] {
            assert!(plan.phrases().iter().any(|phrase| phrase == club));
        }
        for short in ["Uno", "Once", "Doce"] {
            assert!(plan.phrases().iter().any(|phrase| phrase == short));
        }
        assert!(plan.phrases().iter().all(|phrase| {
            ["Río Plate", "Boca del Sur"].contains(&phrase.as_str())
                || FREQUENT_CALLS.contains(&phrase.as_str())
                || !phrase.contains(' ')
        }));
        // El plan se recorta a la capacidad de la caché.
        let mut full = VoicePrewarm::new();
        for i in 0..(VOICE_PREWARM_CAPACITY + 10) {
            full.push(format!("frase {i}"));
        }
        assert_eq!(full.len(), VOICE_PREWARM_CAPACITY);
    }

    #[test]
    fn prewarm_fills_the_cache_before_the_voice_is_needed() {
        let (mut engine, log) = engine_with_fake(vec![0.5; 16]);
        let plan = VoicePrewarm::new()
            .with_club("Río Plate")
            .with_squad(["Juan Pérez", "Luis Gómez"])
            .with_frequent_calls();
        let expected = plan.len();
        assert_eq!(engine.prewarm(&plan), expected);
        // Sin worker sintetiza en el hilo que llama: queda todo cacheado.
        let stats = engine.prewarm_stats();
        assert_eq!(stats.requested(), expected as u64);
        assert_eq!(stats.synthesized(), expected as u64);
        assert_eq!(stats.hits(), 0);
        assert_eq!(stats.misses(), expected as u64);
        assert!(stats.is_idle());
        assert!(engine.cache().contains("Pérez"));
        assert!(engine.cache().contains("Río Plate"));

        // Una frase precalentada se sirve desde la caché: no se sintetiza de
        // nuevo y se cuenta como acierto.
        let synthesized = log.lock().expect("log").len();
        assert!(engine.enqueue_text("Pérez", 100));
        let clip = engine.next_clip().expect("la frase precalentada suena");
        assert_eq!(clip.text, "Pérez");
        assert_eq!(engine.cache().hits(), 1);
        assert_eq!(log.lock().expect("log").len(), synthesized);

        // Precalentar de nuevo lo ya cacheado suma aciertos, no síntesis.
        engine.prewarm(&plan);
        let stats = engine.prewarm_stats();
        assert_eq!(stats.hits(), expected as u64);
        assert_eq!(stats.synthesized(), expected as u64);
    }

    #[test]
    fn prewarm_uses_the_async_worker() {
        let (mut engine, log) = engine_with_fake(vec![0.5; 16]);
        assert!(engine.start_async());
        let plan = VoicePrewarm::new()
            .with_club("Río Plate")
            .with_squad(["Juan Pérez", "Luis Gómez"])
            .with_frequent_calls();
        let expected = plan.len() as u64;
        assert_eq!(engine.prewarm(&plan), expected as usize);
        assert!(engine.wait_for_prewarm(Duration::from_secs(5)));
        let stats = engine.prewarm_stats();
        assert_eq!(stats.requested(), expected);
        assert_eq!(stats.synthesized(), expected);
        assert_eq!(stats.misses(), expected);
        assert!(stats.is_idle());
        assert_eq!(
            log.lock().expect("log").len(),
            expected as usize,
            "el worker no sintetizó el pre-calentamiento"
        );
        // Al pedir la frase para el partido, la caché la tiene: no se sintetiza.
        assert!(engine.enqueue_text("Pérez", 100));
        let clip = engine
            .wait_for_clip(Duration::from_secs(5))
            .expect("clip precalentado");
        assert_eq!(clip.text, "Pérez");
        assert_eq!(log.lock().expect("log").len(), expected as usize);
        engine.shutdown();
    }

    #[test]
    fn prewarm_never_displaces_commentary() {
        let (mut engine, log) = engine_with_fake(vec![0.25; 8]);
        assert!(engine.start_async());
        let plan = VoicePrewarm::new().with_club("frase previa");
        engine.prewarm(&plan);
        // Con relato esperando, el worker atiende el relato primero.
        assert!(engine.enqueue_text("jugada", 100));
        engine.poll();
        let clip = engine
            .wait_for_clip(Duration::from_secs(5))
            .expect("el relato suena");
        assert_eq!(clip.text, "jugada");
        assert!(engine.wait_for_prewarm(Duration::from_secs(5)));
        let log = log.lock().expect("log");
        assert_eq!(log.first().map(String::as_str), Some("jugada"));
        assert!(log.iter().any(|text| text == "frase previa"));
        drop(log);
        engine.shutdown();
    }

    #[test]
    fn prewarm_without_voice_does_nothing() {
        let mut engine = VoiceEngine::silent(44_100);
        let plan = VoicePrewarm::new().with_club("Río Plate");
        assert_eq!(engine.prewarm(&plan), 0);
        assert_eq!(engine.prewarm_stats(), PrewarmStats::default());
        assert!(engine.cache().is_empty());
    }

    // -----------------------------------------------------------------------
    // Voz pregrabada
    // -----------------------------------------------------------------------

    /// Escribe un WAV sintético de 4 muestras constantes a 8 kHz.
    fn write_clip(dir: &Path, name: &str, value: f32) {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("carpeta del clip");
        }
        let wav = crate::wav::encode_wav(&[value; 4], 8_000);
        std::fs::write(path, wav).expect("WAV sintético");
    }

    /// Escribe el manifiesto de la carpeta de clips.
    fn write_manifest(dir: &Path, json: &str) {
        std::fs::write(dir.join(PrerecordedVoice::MANIFEST_FILE), json)
            .expect("manifiesto de voz");
    }

    #[test]
    fn prerecorded_manifest_loads_from_a_configurable_folder() {
        assert_eq!(PrerecordedVoice::DEFAULT_DIR, "tools/voice/clips");
        let temp = TempDir::new("prerecorded_manifest");
        write_clip(temp.path(), "gol.wav", 0.5);
        write_manifest(temp.path(), r#"{"¡Gol!": "gol.wav"}"#);
        let voice = PrerecordedVoice::new(temp.path());
        assert_eq!(voice.clips_dir(), temp.path());
        assert_eq!(voice.manifest_path(), temp.path().join("manifest.json"));
        assert_eq!(voice.len(), 1);
        assert!(!voice.is_empty());
        assert!(voice.contains("¡Gol!"));
        assert_eq!(voice.phrases().collect::<Vec<_>>(), vec!["¡Gol!"]);
    }

    #[test]
    fn prerecorded_exact_phrase_is_decoded_and_normalized() {
        let temp = TempDir::new("prerecorded_exact");
        write_clip(temp.path(), "gol.wav", 0.5);
        write_manifest(temp.path(), r#"{"  ¡Gol!   de Pérez ": "gol.wav"}"#);
        let voice = PrerecordedVoice::new(temp.path());
        let samples = voice
            .synthesize_clip("¡Gol! de Pérez", 8_000)
            .expect("la frase está pregrabada");
        assert_eq!(samples.len(), 4);
        for sample in samples {
            assert!((sample - 0.5).abs() < 1e-3, "{sample}");
        }
        // La clave se normaliza al cargar y al buscar: cambia el espaciado, no
        // el resultado.
        assert!(voice.contains("  ¡Gol! de Pérez"));
        assert!(!voice.contains("Otra cosa"));
        assert!(voice.synthesize_clip("Otra cosa", 8_000).is_none());
    }

    #[test]
    fn prerecorded_missing_phrase_falls_back_to_the_next_provider() {
        let temp = TempDir::new("prerecorded_fallback");
        write_clip(temp.path(), "gol.wav", 0.5);
        write_manifest(temp.path(), r#"{"¡Gol!": "gol.wav"}"#);
        let log = Arc::new(Mutex::new(Vec::new()));
        let fallback = FakeTts::new(log.clone(), vec![0.25; 8]);
        let mut voice = PrerecordedVoice::new(temp.path()).with_fallback(Box::new(fallback));
        let samples = voice
            .synthesize("frase desconocida", 8_000)
            .expect("respaldo");
        assert_eq!(samples, vec![0.25; 8]);
        assert_eq!(log.lock().expect("log").as_slice(), ["frase desconocida"]);
        // Lo pregrabado no toca el respaldo.
        let samples = voice.synthesize("¡Gol!", 8_000).expect("clip");
        assert!(samples.iter().all(|sample| (sample - 0.5).abs() < 1e-3));
        assert_eq!(log.lock().expect("log").len(), 1);
        // Sin respaldo, lo desconocido simplemente no tiene voz.
        let mut alone = PrerecordedVoice::new(temp.path());
        assert!(alone.synthesize("frase desconocida", 8_000).is_none());
    }

    #[test]
    fn prerecorded_fragments_play_in_sequence() {
        let temp = TempDir::new("prerecorded_fragments");
        write_clip(temp.path(), "gol_de.wav", 0.5);
        write_clip(temp.path(), "perez.wav", -0.5);
        write_manifest(
            temp.path(),
            r#"{"Gol de Pérez": ["gol_de.wav", "perez.wav"]}"#,
        );
        let voice = PrerecordedVoice::new(temp.path());
        let samples = voice
            .synthesize_clip("Gol de Pérez", 8_000)
            .expect("secuencia");
        let gap = (VOICE_SEGMENT_GAP_SECONDS * 8_000.0).round() as usize;
        assert!(gap > 0);
        assert_eq!(samples.len(), 4 + gap + 4);
        assert!(samples[..4].iter().all(|sample| (sample - 0.5).abs() < 1e-3));
        assert!(samples[4..4 + gap].iter().all(|sample| *sample == 0.0));
        assert!(samples[4 + gap..]
            .iter()
            .all(|sample| (sample + 0.5).abs() < 1e-3));
    }

    #[test]
    fn prerecorded_invalid_manifest_is_ignored_without_panicking() {
        let temp = TempDir::new("prerecorded_invalid");
        write_clip(temp.path(), "ok.wav", 0.5);
        let cases = [
            "{",
            "[1, 2]",
            r#"{"a": 3}"#,
            r#"{"a": []}"#,
            r#"{"a": ["ok.wav", 7]}"#,
            r#"{"a": "../ok.wav"}"#,
            r#"{"": "ok.wav"}"#,
        ];
        for json in cases {
            write_manifest(temp.path(), json);
            let voice = PrerecordedVoice::new(temp.path());
            assert!(voice.is_empty(), "no debería cargar nada de {json}");
            assert!(voice.synthesize_clip("a", 8_000).is_none(), "{json}");
        }
        // Una entrada inválida no tira abajo a las válidas.
        write_manifest(temp.path(), r#"{"buena": "ok.wav", "mala": 3}"#);
        let voice = PrerecordedVoice::new(temp.path());
        assert_eq!(voice.len(), 1);
        assert!(voice.contains("buena"));
        // Sin manifiesto tampoco pasa nada.
        std::fs::remove_file(temp.path().join(PrerecordedVoice::MANIFEST_FILE))
            .expect("manifiesto");
        let voice = PrerecordedVoice::new(temp.path());
        assert!(voice.is_empty());
        assert!(voice.synthesize_clip("a", 8_000).is_none());
    }

    #[test]
    fn prerecorded_missing_or_broken_wav_falls_back() {
        let temp = TempDir::new("prerecorded_broken_wav");
        std::fs::write(temp.path().join("roto.wav"), b"no es un wav").expect("wav roto");
        write_manifest(
            temp.path(),
            r#"{"falta": "no_existe.wav", "roto": "roto.wav"}"#,
        );
        let log = Arc::new(Mutex::new(Vec::new()));
        let fallback = FakeTts::new(log.clone(), vec![0.25; 8]);
        let mut voice = PrerecordedVoice::new(temp.path()).with_fallback(Box::new(fallback));
        assert_eq!(voice.synthesize("falta", 8_000), Some(vec![0.25; 8]));
        assert_eq!(voice.synthesize("roto", 8_000), Some(vec![0.25; 8]));
        assert_eq!(log.lock().expect("log").len(), 2);
        // Sin respaldo no hay clip: un WAV roto no entrega basura.
        let mut alone = PrerecordedVoice::new(temp.path());
        assert!(alone.synthesize("roto", 8_000).is_none());
    }

    #[test]
    fn prerecorded_wav_is_resampled_to_the_engine_rate() {
        let temp = TempDir::new("prerecorded_resample");
        write_clip(temp.path(), "gol.wav", 0.5); // 8 kHz, 4 muestras
        write_manifest(temp.path(), r#"{"¡Gol!": "gol.wav"}"#);
        let voice = PrerecordedVoice::new(temp.path());
        let samples = voice.synthesize_clip("¡Gol!", 16_000).expect("clip");
        assert_eq!(samples.len(), 8);
        assert!(samples.iter().all(|sample| (sample - 0.5).abs() < 1e-3));
    }

    #[test]
    fn prerecorded_paths_stay_inside_the_clips_folder() {
        assert_eq!(relative_clip_path("gol.wav"), Some(PathBuf::from("gol.wav")));
        assert_eq!(
            relative_clip_path("nombres/perez.wav"),
            Some(PathBuf::from("nombres").join("perez.wav"))
        );
        assert!(relative_clip_path("../fuera.wav").is_none());
        assert!(relative_clip_path("a/../../fuera.wav").is_none());
        assert!(relative_clip_path("/absoluta.wav").is_none());
        assert!(relative_clip_path("").is_none());
        assert!(relative_clip_path("   ").is_none());
    }

    #[test]
    fn prerecorded_voice_feeds_the_engine_and_falls_back() {
        let temp = TempDir::new("prerecorded_engine");
        write_clip(temp.path(), "gol.wav", 0.5);
        write_manifest(temp.path(), r#"{"¡Gol!": "gol.wav"}"#);
        let log = Arc::new(Mutex::new(Vec::new()));
        let fallback = FakeTts::new(log.clone(), vec![0.25; 8]);
        let voice = PrerecordedVoice::new(temp.path()).with_fallback(Box::new(fallback));
        let mut engine =
            VoiceEngine::with_provider(VoiceBackend::Piper, Box::new(voice), 8_000);
        engine.set_speed(1.0);
        assert!(engine.enqueue_text("¡Gol!", 100));
        let clip = engine.next_clip().expect("clip pregrabado");
        assert!(clip.samples.iter().all(|sample| (sample - 0.5).abs() < 1e-3));
        assert!(engine.enqueue_text("sin clip", 100));
        let clip = engine.next_clip().expect("respaldo");
        assert_eq!(clip.samples, vec![0.25; 8]);
        assert_eq!(log.lock().expect("log").as_slice(), ["sin clip"]);
    }
}
