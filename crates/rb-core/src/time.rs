//! Tiempo del juego: fechas del calendario de temporada (algoritmo civil de
//! Howard Hinnant) y el reloj efectivo de un partido ([`HalfClock`]).

use std::fmt;

pub const DAYS_IN_MONTH: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// Duraciones efectivas de las mitades de un partido, en segundos.
///
/// Es la fuente única del reloj: la simulación la calcula con las reglas del
/// partido ([`MatchClock`] en `rb-sim`) y la presentación (HUD, repetición,
/// resumen) la recibe como dato en vez de suponer 45/90/105/120 minutos. Así
/// una configuración de mitades cortas (5 o 10 minutos) se muestra con el
/// minuto y el progreso correctos en todos lados.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HalfClock {
    /// Segundos reglamentarios de cada mitad del tiempo regular.
    pub half_seconds: f32,
    /// Segundos de cada parte del alargue.
    pub extra_part_seconds: f32,
}

impl HalfClock {
    /// Partido reglamentario: 45' por mitad y 15' por parte del alargue.
    pub const STANDARD: HalfClock = HalfClock {
        half_seconds: 45.0 * 60.0,
        extra_part_seconds: 15.0 * 60.0,
    };

    /// Reloj con duraciones explícitas, saneadas (nunca negativas ni NaN; una
    /// mitad de 0 s se acota a un mínimo jugable de 1 s).
    pub fn new(half_seconds: f32, extra_part_seconds: f32) -> Self {
        let half_seconds = if half_seconds.is_finite() {
            half_seconds.max(1.0)
        } else {
            Self::STANDARD.half_seconds
        };
        let extra_part_seconds = if extra_part_seconds.is_finite() {
            extra_part_seconds.max(1.0)
        } else {
            Self::STANDARD.extra_part_seconds
        };
        Self {
            half_seconds,
            extra_part_seconds,
        }
    }

    /// Inicio (segundos acumulados del partido) de la mitad `half` (1..=4).
    pub fn start(&self, half: u8) -> f32 {
        match half.clamp(1, 4) {
            1 => 0.0,
            2 => self.half_seconds,
            3 => 2.0 * self.half_seconds,
            _ => 2.0 * self.half_seconds + self.extra_part_seconds,
        }
    }

    /// Fin reglamentario (segundos acumulados) de la mitad `half` (1..=4).
    pub fn end(&self, half: u8) -> f32 {
        match half.clamp(1, 4) {
            1 => self.half_seconds,
            2 => 2.0 * self.half_seconds,
            3 => 2.0 * self.half_seconds + self.extra_part_seconds,
            _ => 2.0 * self.half_seconds + 2.0 * self.extra_part_seconds,
        }
    }

    /// Segundos reglamentarios de la mitad `half`: la duración que se compara
    /// con lo jugado para anunciar el descuento.
    pub fn regulation(&self, half: u8) -> f32 {
        self.end(half) - self.start(half)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GameDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl GameDate {
    pub fn new(year: i32, month: u8, day: u8) -> Self {
        let (year, month, day) = Self::normalize(year, month, day);
        Self { year, month, day }
    }

    pub fn from_ymd(year: i32, month: u8, day: u8) -> Option<Self> {
        if !(1..=12).contains(&month) || day == 0 {
            return None;
        }
        let max = days_in_month(year, month);
        if day as u32 > max {
            return None;
        }
        Some(Self { year, month, day })
    }

    fn normalize(mut year: i32, mut month: u8, day: u8) -> (i32, u8, u8) {
        while month > 12 {
            month -= 12;
            year += 1;
        }
        while month == 0 {
            month += 12;
            year -= 1;
        }
        let max = days_in_month(year, month);
        let day = day.clamp(1, max as u8);
        (year, month, day)
    }

    /// Días desde 1970-01-01.
    pub fn to_days(self) -> i64 {
        let y = self.year as i64 - if self.month <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let mp = (self.month as i64 + 9) % 12;
        let doy = (153 * mp + 2) / 5 + self.day as i64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe - 719468
    }

    pub fn from_days(days: i64) -> Self {
        let z = days + 719468;
        let era = if z >= 0 { z } else { z - 146096 } / 146097;
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
        Self {
            year,
            month: m as u8,
            day: d as u8,
        }
    }

    pub fn add_days(self, days: i64) -> Self {
        Self::from_days(self.to_days() + days)
    }

    /// Día de la semana: 0 = lunes ... 6 = domingo.
    pub fn weekday(self) -> u8 {
        ((self.to_days() + 3).rem_euclid(7)) as u8
    }

    pub fn next_weekday(self, weekday: u8) -> Self {
        let delta = (weekday as i64 - self.weekday() as i64).rem_euclid(7);
        self.add_days(delta)
    }

    pub fn is_before(self, other: GameDate) -> bool {
        self < other
    }
}

pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u8) -> u32 {
    if month == 2 && is_leap_year(year) {
        29
    } else {
        DAYS_IN_MONTH[(month.clamp(1, 12) - 1) as usize]
    }
}

impl fmt::Display for GameDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_roundtrip() {
        let d = GameDate::new(1970, 1, 1);
        assert_eq!(d.to_days(), 0);
        assert_eq!(GameDate::from_days(0), d);
    }

    #[test]
    fn known_dates() {
        let d = GameDate::new(2016, 12, 5);
        assert_eq!(GameDate::from_days(d.to_days()), d);
        assert_eq!(d.weekday(), 0); // lunes
        assert_eq!(d.add_days(1), GameDate::new(2016, 12, 6));
        assert_eq!(d.add_days(-1), GameDate::new(2016, 12, 4));
    }

    #[test]
    fn leap_years() {
        assert!(is_leap_year(2016));
        assert!(!is_leap_year(2017));
        assert!(is_leap_year(2000));
        assert!(!is_leap_year(1900));
        assert_eq!(days_in_month(2016, 2), 29);
        assert_eq!(days_in_month(2017, 2), 28);
    }

    #[test]
    fn invalid_date_rejected() {
        assert!(GameDate::from_ymd(2017, 2, 29).is_none());
        assert!(GameDate::from_ymd(2017, 13, 1).is_none());
        assert!(GameDate::from_ymd(2017, 1, 31).is_some());
    }

    #[test]
    fn half_clock_bounds_standard_and_short_matches() {
        let standard = HalfClock::STANDARD;
        assert_eq!(standard.start(1), 0.0);
        assert_eq!(standard.end(1), 45.0 * 60.0);
        assert_eq!(standard.start(2), 45.0 * 60.0);
        assert_eq!(standard.end(2), 90.0 * 60.0);
        assert_eq!(standard.end(3), 105.0 * 60.0);
        assert_eq!(standard.end(4), 120.0 * 60.0);
        // Mitades cortas: 5 y 10 minutos.
        for half_minutes in [5.0f32, 10.0] {
            let short = HalfClock::new(half_minutes * 60.0, 15.0 * 60.0);
            assert_eq!(short.regulation(1), half_minutes * 60.0);
            assert_eq!(short.regulation(2), half_minutes * 60.0);
            assert_eq!(short.start(2), half_minutes * 60.0);
            assert_eq!(short.end(2), 2.0 * half_minutes * 60.0);
            assert_eq!(short.regulation(3), 15.0 * 60.0);
        }
        // Saneado: nada negativo ni NaN.
        let odd = HalfClock::new(f32::NAN, -3.0);
        assert_eq!(odd.half_seconds, HalfClock::STANDARD.half_seconds);
        assert_eq!(odd.extra_part_seconds, 1.0);
    }
}
