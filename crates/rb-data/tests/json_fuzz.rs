//! Fuzz determinista de los lectores JSON: un guardado corrupto tiene que
//! devolver `Err`, nunca hacer panic (índice fuera de rango, unwrap, división
//! por cero…).
//!
//! Sin dependencias nuevas: un xorshift64 propio genera las mutaciones y
//! `catch_unwind` detecta los panics. Si uno aparece, el test imprime el JSON
//! exacto que lo disparó para dejarlo como regresión.

use rb_data::jsonable::Jsonable;
use rb_data::rb_core::json::Json;
use rb_data::{
    Competition, Formation, Injury, InjuryBook, InjuryKind, PlayerId, Stadium, TeamId, World,
};

/// xorshift64* determinista: la misma semilla da la misma mutación siempre.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }

    fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in.max(1)) == 0
    }
}

/// Número extremo para romper rangos y conversiones.
fn extreme_number(rng: &mut Rng) -> f64 {
    const VALUES: [f64; 10] = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1.0,
        0.0,
        1e308,
        -1e308,
        4_294_967_296.0,
        f64::MIN_POSITIVE,
        -0.0,
    ];
    VALUES[rng.below(VALUES.len())]
}

/// Texto basura para donde se esperaba un string.
fn garbage_string(rng: &mut Rng) -> String {
    const PIECES: [&str; 8] = [
        "",
        "x",
        "0",
        "-1",
        "NaN",
        "999999999999999999999",
        "{\"a\":",
        "ñ",
    ];
    PIECES[rng.below(PIECES.len())].to_string()
}

/// Aplica una mutación a un nodo: cambia el tipo, duplica, recorta o mete basura.
fn mutate_node(node: &mut Json, rng: &mut Rng) {
    match rng.below(9) {
        0 => *node = Json::Null,
        1 => *node = Json::Bool(rng.chance(2)),
        2 => *node = Json::Num(extreme_number(rng)),
        3 => *node = Json::Str(garbage_string(rng)),
        4 => *node = Json::Arr(Vec::new()),
        5 => *node = Json::Obj(Vec::new()),
        // Clave o elemento duplicado.
        6 => match node {
            Json::Obj(fields) => {
                if let Some(first) = fields.first().cloned() {
                    fields.push(first);
                } else {
                    *node = Json::Num(0.0);
                }
            }
            Json::Arr(items) => {
                if let Some(first) = items.first().cloned() {
                    items.push(first);
                } else {
                    *node = Json::Null;
                }
            }
            _ => *node = Json::Arr(vec![Json::Null, Json::Bool(true)]),
        },
        // Recorte (lista, objeto o texto).
        7 => match node {
            Json::Arr(items) => {
                let keep = rng.below(items.len() + 1);
                items.truncate(keep);
            }
            Json::Obj(fields) => {
                let keep = rng.below(fields.len() + 1);
                fields.truncate(keep);
            }
            Json::Str(text) => {
                let keep = rng.below(text.chars().count() + 1);
                *text = text.chars().take(keep).collect();
            }
            Json::Num(n) => *n = -*n,
            other => *other = Json::Null,
        },
        // Basura anidada.
        _ => match node {
            Json::Num(n) => *n = n.floor(),
            Json::Str(text) => {
                text.push('z');
                text.push('"');
            }
            Json::Bool(b) => *b = !*b,
            Json::Null => *node = Json::Num(1.0),
            Json::Obj(fields) => fields.push(("basura".into(), Json::Arr(vec![Json::Null]))),
            Json::Arr(items) => items.push(Json::Obj(vec![("basura".into(), Json::Null)])),
        },
    }
}

/// Desciende al azar por el árbol y muta un nodo.
fn mutate_random(node: &mut Json, rng: &mut Rng) {
    if rng.below(10) < 5 {
        mutate_node(node, rng);
        return;
    }
    match node {
        Json::Obj(fields) if !fields.is_empty() => {
            let index = rng.below(fields.len());
            mutate_random(&mut fields[index].1, rng);
        }
        Json::Arr(items) if !items.is_empty() => {
            let index = rng.below(items.len());
            mutate_random(&mut items[index], rng);
        }
        _ => mutate_node(node, rng),
    }
}

/// Muta el JSON base `rounds` veces y verifica que el lector nunca haga panic.
fn fuzz_reader(label: &str, base: &Json, rounds: usize, read: impl Fn(&Json)) {
    for round in 0..rounds {
        let mut rng = Rng::new(0x5EED_0000 ^ (round as u64) << 7 ^ label.len() as u64);
        let mut input = base.clone();
        let mutations = 1 + rng.below(4);
        for _ in 0..mutations {
            mutate_random(&mut input, &mut rng);
        }
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&input)));
        if let Err(payload) = caught {
            let reason = payload
                .downcast_ref::<&str>()
                .map(|text| text.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic sin mensaje".to_string());
            panic!(
                "{label}: panic «{reason}» en la ronda {round} con este JSON:\n{}",
                input.to_string_pretty()
            );
        }
    }
}

/// Mundo de ejemplo recortado: conserva la forma del guardado pero el lector
/// es rápido, así se pueden correr cientos de mutaciones.
fn small_world_json() -> Json {
    let world = World::sample();
    let mut json = world.to_json();
    if let Json::Obj(fields) = &mut json {
        for (key, value) in fields.iter_mut() {
            if matches!(key.as_str(), "teams" | "players" | "competitions") {
                if let Json::Arr(items) = value {
                    items.truncate(2);
                }
            }
        }
    }
    json
}

#[test]
fn world_reader_never_panics() {
    let base = small_world_json();
    fuzz_reader("World::from_json", &base, 600, |json| {
        if let Ok(world) = World::from_json(json) {
            // Un mundo que sí carga tiene que poder serializarse y validarse.
            let _ = world.validate();
            let _ = world.to_json();
        }
    });
}

#[test]
fn competition_reader_never_panics() {
    let world = World::sample();
    let base = world
        .competitions
        .values()
        .next()
        .expect("hay competiciones")
        .to_json();
    fuzz_reader("Competition::from_json", &base, 3000, |json| {
        if let Ok(competition) = Competition::from_json(json) {
            let _ = competition.to_json();
        }
    });
}

#[test]
fn formation_and_stadium_readers_never_panic() {
    let formation = Formation::preset("4-3-3").expect("preset válido");
    let base = formation.to_json();
    fuzz_reader("Formation::from_json", &base, 3000, |json| {
        let _ = Formation::from_json(json);
    });

    let world = World::sample();
    let base = world
        .teams
        .values()
        .next()
        .expect("hay equipos")
        .stadium
        .to_json();
    fuzz_reader("Stadium::from_json", &base, 3000, |json| {
        let _ = Stadium::from_json(json);
    });
}

#[test]
fn injury_readers_never_panic() {
    let base = Injury {
        kind: InjuryKind::Ligament,
        matches_out: 5,
    }
    .to_json();
    fuzz_reader("Injury::from_json", &base, 4000, |json| {
        let _ = Injury::from_json(json);
    });

    let mut book = InjuryBook::new();
    book.register(
        TeamId(1),
        PlayerId(7),
        Injury {
            kind: InjuryKind::Muscle,
            matches_out: 3,
        },
    );
    let base = book.to_json();
    fuzz_reader("InjuryBook::from_json", &base, 4000, |json| {
        let _ = InjuryBook::from_json(json);
    });
}

#[test]
fn json_parser_never_panics_on_corrupt_text() {
    // Un archivo corrupto llega como texto: el parser tampoco puede hacer panic.
    let base = r#"{"a":[1,2,{"b":"c"}],"d":null,"e":true}"#;
    let mut rng = Rng::new(42);
    for round in 0..3000 {
        let mut text: Vec<char> = base.chars().collect();
        for _ in 0..1 + rng.below(4) {
            match rng.below(4) {
                0 if !text.is_empty() => {
                    let index = rng.below(text.len());
                    text.remove(index);
                }
                1 if !text.is_empty() => {
                    let index = rng.below(text.len());
                    let junk = ['{', '}', '[', ']', ',', ':', '"', '0', '-', 'x'];
                    text[index] = junk[rng.below(junk.len())];
                }
                2 => {
                    let index = rng.below(text.len() + 1);
                    let junk = ['{', '}', '[', ']', ',', ':', '"'];
                    text.insert(index, junk[rng.below(junk.len())]);
                }
                _ => {
                    let index = rng.below(text.len() + 1);
                    for _ in 0..1 + rng.below(3) {
                        text.insert(index, '9');
                    }
                }
            }
        }
        let text: String = text.into_iter().collect();
        let caught = std::panic::catch_unwind(|| {
            let _ = rb_data::rb_core::json::parse(&text);
        });
        if let Err(payload) = caught {
            panic!("json::parse: panic en la ronda {round} con «{text}»: {payload:?}");
        }
    }
}
