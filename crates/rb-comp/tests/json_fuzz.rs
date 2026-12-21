//! Fuzz determinista de los lectores JSON de `rb-comp`: un guardado corrupto
//! tiene que devolver `Err`, nunca hacer panic.
//!
//! Sin dependencias nuevas: xorshift64 propio + `catch_unwind`. Si aparece un
//! panic, el test imprime el JSON exacto que lo disparó.

use rb_comp::{
    DraftSpec, DraftState, LadderSpec, LadderState, LocalTournamentFormat, LocalTournamentSpec,
    LocalTournamentState, Season, SeasonConfig,
};
use rb_data::{TeamId, World};
use rb_data::rb_core::json::Json;

/// xorshift64* determinista.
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
}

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

fn mutate_node(node: &mut Json, rng: &mut Rng) {
    match rng.below(9) {
        0 => *node = Json::Null,
        1 => *node = Json::Bool(rng.below(2) == 0),
        2 => *node = Json::Num(extreme_number(rng)),
        3 => *node = Json::Str(garbage_string(rng)),
        4 => *node = Json::Arr(Vec::new()),
        5 => *node = Json::Obj(Vec::new()),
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

fn local_state(world: &World) -> LocalTournamentState {
    let mut teams: Vec<TeamId> = world.teams.keys().copied().collect();
    teams.sort();
    let spec = LocalTournamentSpec {
        format: LocalTournamentFormat::League,
        players: vec![
            rb_comp::HumanEntry::new("A", teams[0]),
            rb_comp::HumanEntry::new("B", teams[1]),
        ],
        ai_fill: false,
        seed: 7,
        legs: 1,
    };
    LocalTournamentState::start(world, spec).expect("torneo local de ejemplo")
}

#[test]
fn local_tournament_readers_never_panic() {
    let world = World::sample();
    let state = local_state(&world);
    fuzz_reader("LocalTournamentState::from_json", &state.to_json(), 800, |json| {
        if let Ok(state) = LocalTournamentState::from_json(json) {
            let _ = state.to_json();
        }
    });
    fuzz_reader("LocalTournamentSpec::from_json", &state.spec.to_json(), 3000, |json| {
        let _ = LocalTournamentSpec::from_json(json);
    });
}

#[test]
fn ladder_reader_never_panics() {
    let state = LadderState::new(LadderSpec::default(), 2017).expect("escalera de ejemplo");
    fuzz_reader("LadderState::from_json", &state.to_json(), 2000, |json| {
        if let Ok(state) = LadderState::from_json(json) {
            let _ = state.to_json();
        }
    });
}

#[test]
fn draft_reader_never_panics() {
    let world = World::sample();
    let state = DraftState::start(&world, DraftSpec::default()).expect("draft de ejemplo");
    fuzz_reader("DraftState::from_json", &state.to_json(), 600, |json| {
        if let Ok(state) = DraftState::from_json(json) {
            let _ = state.to_json();
        }
    });
}

#[test]
fn season_reader_never_panics() {
    let season = Season::new(2026, SeasonConfig::default());
    fuzz_reader("Season::from_json", &season.to_json(), 3000, |json| {
        if let Ok(season) = Season::from_json(json) {
            let _ = season.to_json();
        }
    });
}
