//! Contrato público de la elección de kits: dos equipos nunca comparten
//! colores casi iguales y el arquero siempre se distingue.

use rb_data::TeamColors;
use rb_ui::{
    colors_clash, select_match_kits, select_match_kits_with, KitPriority, KitSource, MatchKits,
    Rgb, TeamSide,
};

fn colors(primary: &str, secondary: &str, goalkeeper: &str) -> TeamColors {
    TeamColors {
        primary: primary.into(),
        secondary: secondary.into(),
        goalkeeper: goalkeeper.into(),
        text: "#FFFFFF".into(),
    }
}

fn assert_distinct(kits: &MatchKits) {
    let all = [
        kits.home.outfield.color,
        kits.home.goalkeeper.color,
        kits.away.outfield.color,
        kits.away.goalkeeper.color,
    ];
    for (index, a) in all.iter().enumerate() {
        for b in &all[index + 1..] {
            assert!(
                !colors_clash(*a, *b),
                "{} choca con {}",
                a.to_hex(),
                b.to_hex()
            );
        }
    }
}

#[test]
fn clashing_kits_are_resolved_through_public_api() {
    let kits = select_match_kits(
        &colors("#FF0000", "#0000FF", "#00AA00"),
        &colors("#800000", "#00FF00", "#FF8800"),
    );
    assert_eq!(kits.home.side, TeamSide::Home);
    assert_eq!(kits.away.side, TeamSide::Away);
    assert_eq!(kits.home.outfield.source, KitSource::Primary);
    assert!(kits.away.outfield.changed());
    assert_distinct(&kits);
}

#[test]
fn distinct_kits_are_left_alone() {
    let kits = select_match_kits(
        &colors("#FF0000", "#00FF00", "#FFFFFF"),
        &colors("#0000FF", "#FFFF00", "#000000"),
    );
    assert!(kits.changed_sides().is_empty());
    assert_eq!(kits.outfield(TeamSide::Home), Rgb::RED);
    assert_eq!(kits.outfield(TeamSide::Away), Rgb::BLUE);
}

#[test]
fn priority_decides_who_keeps_the_kit() {
    let home = colors("#FF0000", "#0000FF", "#00AA00");
    let away = colors("#800000", "#00FF00", "#FF8800");
    let home_first = select_match_kits_with(&home, &away, KitPriority::Home);
    let away_first = select_match_kits_with(&home, &away, KitPriority::Away);
    assert_eq!(home_first.home.outfield.source, KitSource::Primary);
    assert_eq!(away_first.away.outfield.source, KitSource::Primary);
    assert_distinct(&home_first);
    assert_distinct(&away_first);
}
