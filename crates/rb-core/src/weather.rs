//! Clima del partido, compartido por simulación y render.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Weather {
    #[default]
    Clear,
    Rain,
    Snow,
}

impl Weather {
    pub const ALL: [Weather; 3] = [Weather::Clear, Weather::Rain, Weather::Snow];

    pub fn label(self) -> &'static str {
        match self {
            Weather::Clear => "Despejado",
            Weather::Rain => "Lluvia",
            Weather::Snow => "Nieve",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Weather::Clear => 0,
            Weather::Rain => 1,
            Weather::Snow => 2,
        }
    }

    pub fn from_index(index: usize) -> Weather {
        Self::ALL[index.min(Self::ALL.len() - 1)]
    }

    /// Factor de fricción del balón (lluvia resbala, nieve frena).
    pub fn ball_friction_factor(self) -> f32 {
        match self {
            Weather::Clear => 1.0,
            Weather::Rain => 0.82,
            Weather::Snow => 1.3,
        }
    }

    /// Factor de velocidad de los jugadores.
    pub fn player_speed_factor(self) -> f32 {
        match self {
            Weather::Clear => 1.0,
            Weather::Rain => 0.97,
            Weather::Snow => 0.90,
        }
    }

    /// Factor de error en los pases.
    pub fn pass_error_factor(self) -> f32 {
        match self {
            Weather::Clear => 1.0,
            Weather::Rain => 1.2,
            Weather::Snow => 1.1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_roundtrip() {
        for weather in Weather::ALL {
            assert_eq!(Weather::from_index(weather.index()), weather);
        }
        assert_eq!(Weather::from_index(99), Weather::Snow);
    }

    #[test]
    fn weather_modifies_physics() {
        assert_eq!(Weather::Clear.ball_friction_factor(), 1.0);
        assert!(Weather::Rain.ball_friction_factor() < 1.0);
        assert!(Weather::Snow.ball_friction_factor() > 1.0);
        assert!(Weather::Snow.player_speed_factor() < Weather::Clear.player_speed_factor());
        assert!(Weather::Rain.pass_error_factor() > Weather::Clear.pass_error_factor());
    }
}
