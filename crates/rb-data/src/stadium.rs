//! Estadio de cada equipo: gradas, asientos, techo, iluminación, césped,
//! instalaciones y estado; mejoras por niveles con costo y efecto; economía de
//! recaudación y mantenimiento; factor de hinchada 0..1.
//!
//! # Unidades
//!
//! La economía usa la misma unidad que [`crate::model::Team::budget`] (miles de
//! moneda del juego): un partido con 30 000 espectadores a 20 por entrada
//! recauda del orden de 600 unidades. El precio de la entrada se expresa en
//! moneda del juego por espectador.
//!
//! # Compatibilidad
//!
//! Todos los campos son opcionales al leer JSON: un guardado viejo (sin
//! `venue`) carga el estadio por defecto, y un `venue` guardado como string se
//! interpreta como el nombre del estadio.

use crate::jsonable::{field_or, Json, Jsonable};

/// Nivel máximo de una instalación mejorable (iluminación, césped, etc.).
pub const MAX_LEVEL: u8 = 10;
/// Capacidad máxima de un estadio.
pub const MAX_CAPACITY: u32 = 80_000;
/// Capacidad mínima razonable (cancha barrial).
pub const MIN_CAPACITY: u32 = 500;
/// Estado máximo: 100 = impecable.
pub const MAX_CONDITION: u8 = 100;
/// Cantidad máxima de tribunas alrededor de la cancha.
pub const MAX_SECTIONS: u8 = 4;

// ---------------------------------------------------------------------------
// Partes del estadio
// ---------------------------------------------------------------------------

/// Gradas: cuántas tribunas hay y cuán grandes son.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stands {
    /// Cantidad de tribunas alrededor de la cancha (1..=MAX_SECTIONS).
    pub sections: u8,
    /// Tamaño de las tribunas (0..=MAX_LEVEL).
    pub level: u8,
}

impl Default for Stands {
    fn default() -> Self {
        Self {
            sections: 2,
            level: 1,
        }
    }
}

impl Stands {
    /// Copia con los valores dentro de rango (los guardados viejos o editados a
    /// mano pueden traer cualquier cosa).
    pub fn normalized(self) -> Self {
        Self {
            sections: self.sections.clamp(1, MAX_SECTIONS),
            level: self.level.min(MAX_LEVEL),
        }
    }
}

impl Jsonable for Stands {
    fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("sections".into(), self.sections.to_json()),
            ("level".into(), self.level.to_json()),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        let default = Self::default();
        Ok(Self {
            sections: field_or(j, "sections", default.sections)?,
            level: field_or(j, "level", default.level)?,
        }
        .normalized())
    }
}

/// Tipo de asiento de las tribunas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SeatKind {
    /// Popular: se mira de pie.
    Standing,
    /// Tablón de madera o cemento.
    Bench,
    /// Butaca plástica.
    Plastic,
    /// Butaca acolchada.
    Padded,
    /// Palco o platea premium.
    Premium,
}

crate::impl_json_enum!(SeatKind {
    Standing,
    Bench,
    Plastic,
    Padded,
    Premium
});

impl SeatKind {
    /// Tipo esperable para una calidad 0..=MAX_LEVEL.
    pub fn from_quality(quality: u8) -> Self {
        match quality.min(MAX_LEVEL) {
            0..=1 => SeatKind::Standing,
            2..=4 => SeatKind::Bench,
            5..=7 => SeatKind::Plastic,
            8..=9 => SeatKind::Padded,
            _ => SeatKind::Premium,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SeatKind::Standing => "Popular",
            SeatKind::Bench => "Tablón",
            SeatKind::Plastic => "Butaca plástica",
            SeatKind::Padded => "Butaca acolchada",
            SeatKind::Premium => "Premium",
        }
    }
}

/// Asientos: tipo y calidad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seats {
    pub kind: SeatKind,
    /// Calidad de 0 a MAX_LEVEL.
    pub quality: u8,
}

impl Default for Seats {
    fn default() -> Self {
        Self {
            kind: SeatKind::Plastic,
            quality: 5,
        }
    }
}

impl Seats {
    pub fn normalized(self) -> Self {
        let quality = self.quality.min(MAX_LEVEL);
        Self {
            kind: self.kind,
            quality,
        }
    }
}

impl Jsonable for Seats {
    fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("kind".into(), self.kind.to_json()),
            ("quality".into(), self.quality.to_json()),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        // Compatibilidad: un string suelto es el tipo de asiento.
        if let Some(kind) = j.as_str() {
            let kind = SeatKind::from_json(&Json::Str(kind.to_string()))?;
            return Ok(Self {
                kind,
                ..Self::default()
            });
        }
        let default = Self::default();
        let quality: u8 = field_or(j, "quality", default.quality)?;
        let kind = match j.get("kind") {
            Some(kind) => SeatKind::from_json(kind)?,
            None => SeatKind::from_quality(quality),
        };
        Ok(Self { kind, quality }.normalized())
    }
}

/// Techo del estadio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Roof {
    /// A la intemperie.
    #[default]
    Open,
    /// Cubre parte de las tribunas.
    Partial,
    /// Cubre todas las tribunas.
    Full,
}

crate::impl_json_enum!(Roof {
    Open,
    Partial,
    Full
});

impl Roof {
    pub fn level(self) -> u8 {
        match self {
            Roof::Open => 0,
            Roof::Partial => 1,
            Roof::Full => 2,
        }
    }

    pub fn next(self) -> Option<Roof> {
        match self {
            Roof::Open => Some(Roof::Partial),
            Roof::Partial => Some(Roof::Full),
            Roof::Full => None,
        }
    }

    /// Abrigo para el público, 0..=100.
    pub fn comfort(self) -> u8 {
        match self {
            Roof::Open => 0,
            Roof::Partial => 50,
            Roof::Full => 100,
        }
    }

    /// Cuánto ayuda a que la hinchada suene, 0..=1.
    pub fn crowd_bonus(self) -> f32 {
        match self {
            Roof::Open => 0.0,
            Roof::Partial => 0.5,
            Roof::Full => 1.0,
        }
    }

    pub fn upkeep(self) -> u32 {
        match self {
            Roof::Open => 0,
            Roof::Partial => 18,
            Roof::Full => 36,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Roof::Open => "Sin techo",
            Roof::Partial => "Techo parcial",
            Roof::Full => "Techo total",
        }
    }
}

// ---------------------------------------------------------------------------
// Estadio
// ---------------------------------------------------------------------------

/// Estadio completo de un equipo.
///
/// El nombre corto histórico sigue en [`crate::model::Team::stadium`] (es el
/// que muestra la interfaz y el que guardan los archivos viejos); este modelo
/// agrega capacidad, instalaciones y economía.
#[derive(Debug, Clone, PartialEq)]
pub struct Stadium {
    pub name: String,
    /// Capacidad total de espectadores.
    pub capacity: u32,
    pub stands: Stands,
    pub seats: Seats,
    pub roof: Roof,
    /// Nivel de iluminación (0..=MAX_LEVEL).
    pub lighting: u8,
    /// Calidad del césped (0..=MAX_LEVEL).
    pub pitch: u8,
    /// Instalaciones: vestuarios, palcos, tiendas, baños (0..=MAX_LEVEL).
    pub facilities: u8,
    /// Estado general del estadio (0..=MAX_CONDITION).
    pub condition: u8,
}

impl Default for Stadium {
    fn default() -> Self {
        Self {
            name: String::new(),
            capacity: 12_000,
            stands: Stands::default(),
            seats: Seats::default(),
            roof: Roof::Open,
            lighting: 4,
            pitch: 5,
            facilities: 3,
            condition: 85,
        }
    }
}

impl Stadium {
    /// Estadio con nombre y capacidad, todo lo demás por defecto.
    pub fn new(name: impl Into<String>, capacity: u32) -> Self {
        Self {
            name: name.into(),
            capacity,
            ..Self::default()
        }
    }

    /// Copia con todos los valores dentro de rango.
    pub fn normalized(mut self) -> Self {
        self.capacity = self.capacity.clamp(MIN_CAPACITY, MAX_CAPACITY);
        self.stands = self.stands.normalized();
        self.seats = self.seats.normalized();
        self.lighting = self.lighting.min(MAX_LEVEL);
        self.pitch = self.pitch.min(MAX_LEVEL);
        self.facilities = self.facilities.min(MAX_LEVEL);
        self.condition = self.condition.min(MAX_CONDITION);
        self
    }

    // -----------------------------------------------------------------------
    // Calidad
    // -----------------------------------------------------------------------

    /// Calidad global 0..=100: asientos, gradas, techo, iluminación, césped,
    /// instalaciones y estado, ponderados.
    pub fn quality(&self) -> u8 {
        let seats = self.seats.quality as u32 * 10;
        let stands = self.stands.level as u32 * 10;
        let roof = self.roof.comfort() as u32;
        let lighting = self.lighting as u32 * 10;
        let pitch = self.pitch as u32 * 10;
        let facilities = self.facilities as u32 * 10;
        let condition = self.condition as u32;
        let weighted =
            seats * 3 + stands + roof + lighting + pitch * 2 + facilities * 2 + condition * 2;
        (weighted / 12).min(100) as u8
    }

    /// Comodidad para el espectador 0..=100 (asientos, techo, instalaciones,
    /// estado).
    pub fn comfort(&self) -> u8 {
        let seats = self.seats.quality as u32 * 10;
        let roof = self.roof.comfort() as u32;
        let facilities = self.facilities as u32 * 10;
        let condition = self.condition as u32;
        ((seats * 4 + roof * 3 + facilities * 2 + condition) / 10).min(100) as u8
    }

    /// Cuánto se paga de más por entrada según la calidad (0.8..=1.2).
    pub fn price_factor(&self) -> f32 {
        0.8 + self.quality() as f32 * 0.004
    }

    /// Asistencia esperada para un interés de la hinchada 0..=1.
    ///
    /// Un estadio de mejor calidad convoca más público, pero nunca se supera
    /// la capacidad.
    pub fn expected_attendance(&self, interest: f32) -> u32 {
        let interest = if interest.is_finite() {
            interest.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let appeal = 0.5 + self.quality() as f32 / 200.0;
        let filled = (interest * appeal).clamp(0.0, 1.0);
        (self.capacity as f32 * filled).round() as u32
    }

    // -----------------------------------------------------------------------
    // Economía
    // -----------------------------------------------------------------------

    /// Recaudación bruta de un partido, en la unidad de `Team::budget`.
    ///
    /// `attendance` es la cantidad de espectadores (se recorta a la capacidad)
    /// y `ticket_price` el precio de la entrada en moneda del juego. Además de
    /// la taquilla, un estadio con buenas instalaciones vende más.
    pub fn match_income(&self, attendance: u32, ticket_price: u32) -> u32 {
        let attendance = attendance.min(self.capacity) as u64;
        let gate = attendance * ticket_price as u64 / 1_000;
        let gate = (gate as f64 * self.price_factor() as f64).round() as u64;
        let commercial = attendance * self.facilities as u64 / 1_500;
        (gate + commercial).min(u32::MAX as u64) as u32
    }

    /// Costo de mantenimiento de un partido: crece con el tamaño, las
    /// instalaciones y el desgaste del estadio.
    pub fn match_upkeep(&self) -> u32 {
        let size = self.capacity / 1_000 * 2;
        let facilities = self.facilities as u32 * 6;
        let lighting = self.lighting as u32 * 4;
        let pitch = self.pitch as u32 * 5;
        let seats = self.seats.quality as u32 * 3;
        let stands = self.stands.level as u32 * 2;
        let roof = self.roof.upkeep();
        let wear = (MAX_CONDITION - self.condition) as u32 / 2;
        size + facilities + lighting + pitch + seats + stands + roof + wear
    }

    /// Costo fijo de una temporada (estructura, personal, reparaciones).
    pub fn annual_upkeep(&self) -> u32 {
        let size = self.capacity / 1_000 * 4;
        let facilities = self.facilities as u32 * 10;
        let wear = (MAX_CONDITION - self.condition) as u32;
        size + facilities + wear
    }

    /// Mantenimiento de una temporada con `matches` partidos de local.
    pub fn season_upkeep(&self, matches: u32) -> u32 {
        self.match_upkeep()
            .saturating_mul(matches)
            .saturating_add(self.annual_upkeep())
    }

    /// Balance neto de un partido (recaudación − mantenimiento).
    pub fn match_balance(&self, attendance: u32, ticket_price: u32) -> i64 {
        self.match_income(attendance, ticket_price) as i64 - self.match_upkeep() as i64
    }

    /// Balance neto de una temporada con `matches` partidos de local.
    pub fn season_balance(&self, matches: u32, attendance: u32, ticket_price: u32) -> i64 {
        self.match_income(attendance, ticket_price) as i64 * matches as i64
            - self.season_upkeep(matches) as i64
    }

    // -----------------------------------------------------------------------
    // Hinchada
    // -----------------------------------------------------------------------

    /// Factor de hinchada 0..=1: cuánto se siente el público.
    ///
    /// Crece con la capacidad (nunca decrece al agrandar el estadio), y suma
    /// por el techo (acústica) y el estado del estadio. Es el valor que
    /// rb-audio/rb-app usan para escalar el sonido de la tribuna.
    pub fn crowd_factor(&self) -> f32 {
        let size = (self.capacity as f32 / MAX_CAPACITY as f32)
            .sqrt()
            .clamp(0.0, 1.0);
        let acoustic =
            0.75 + 0.15 * self.roof.crowd_bonus() + 0.10 * (self.condition as f32 / 100.0);
        (size * acoustic).clamp(0.0, 1.0)
    }

    /// Factor de hinchada para una asistencia concreta: un estadio lleno suena
    /// más que uno vacío, nunca supera 1.
    pub fn crowd_factor_at(&self, attendance: u32) -> f32 {
        if self.capacity == 0 {
            return 0.0;
        }
        let fill = attendance.min(self.capacity) as f32 / self.capacity as f32;
        (self.crowd_factor() * fill.sqrt()).clamp(0.0, 1.0)
    }

    // -----------------------------------------------------------------------
    // Mejoras
    // -----------------------------------------------------------------------

    /// Nivel actual de una instalación.
    pub fn level_of(&self, upgrade: StadiumUpgrade) -> u8 {
        match upgrade {
            StadiumUpgrade::Stands => self.stands.level,
            StadiumUpgrade::Seats => self.seats.quality,
            StadiumUpgrade::Roof => self.roof.level(),
            StadiumUpgrade::Lighting => self.lighting,
            StadiumUpgrade::Pitch => self.pitch,
            StadiumUpgrade::Facilities => self.facilities,
        }
    }

    /// Nivel máximo de una instalación (el techo tiene 3 estados).
    pub fn max_level_of(&self, upgrade: StadiumUpgrade) -> u8 {
        match upgrade {
            StadiumUpgrade::Roof => 2,
            _ => MAX_LEVEL,
        }
    }

    /// ¿Ya no se puede mejorar? Las gradas también se frenan al llegar a la
    /// capacidad máxima.
    pub fn is_maxed(&self, upgrade: StadiumUpgrade) -> bool {
        match upgrade {
            StadiumUpgrade::Stands => {
                self.capacity >= MAX_CAPACITY || self.stands.level >= MAX_LEVEL
            }
            _ => self.level_of(upgrade) >= self.max_level_of(upgrade),
        }
    }

    /// Costo de la próxima mejora, o `None` si ya está al máximo.
    pub fn upgrade_cost(&self, upgrade: StadiumUpgrade) -> Option<u32> {
        if self.is_maxed(upgrade) {
            return None;
        }
        let level = self.level_of(upgrade) as u32;
        let scale = level * level * 20;
        Some(match upgrade {
            StadiumUpgrade::Stands => {
                800 + 250 * (level + 1) + self.stands.sections as u32 * 200 + scale
            }
            StadiumUpgrade::Seats => 600 + 300 * (level + 1) + scale,
            StadiumUpgrade::Roof => 2_000 + 3_000 * level,
            StadiumUpgrade::Lighting => 400 + 220 * (level + 1) + scale,
            StadiumUpgrade::Pitch => 350 + 180 * (level + 1) + scale,
            StadiumUpgrade::Facilities => 500 + 260 * (level + 1) + scale,
        })
    }

    /// Butacas que agregaría la próxima ampliación de gradas.
    pub fn next_capacity_gain(&self) -> u32 {
        if self.is_maxed(StadiumUpgrade::Stands) {
            return 0;
        }
        let gain = self.stands.sections as u32 * (600 + self.stands.level as u32 * 200);
        gain.min(MAX_CAPACITY.saturating_sub(self.capacity))
    }

    /// Oferta de mejora lista para mostrar en el editor o en el menú del club.
    pub fn upgrade_offer(&self, upgrade: StadiumUpgrade) -> Option<UpgradeOffer> {
        let cost = self.upgrade_cost(upgrade)?;
        Some(UpgradeOffer {
            upgrade,
            level: self.level_of(upgrade),
            max_level: self.max_level_of(upgrade),
            cost,
            capacity_gain: if upgrade == StadiumUpgrade::Stands {
                self.next_capacity_gain()
            } else {
                0
            },
        })
    }

    /// Todas las mejoras disponibles ahora mismo.
    pub fn available_upgrades(&self) -> Vec<UpgradeOffer> {
        StadiumUpgrade::ALL
            .iter()
            .filter_map(|upgrade| self.upgrade_offer(*upgrade))
            .collect()
    }

    /// Aplica una mejora sin cobrarla (el llamador maneja el presupuesto).
    ///
    /// Devuelve el efecto producido o un error si ya está al máximo.
    pub fn apply_upgrade(&mut self, upgrade: StadiumUpgrade) -> Result<UpgradeEffect, String> {
        let cost = self
            .upgrade_cost(upgrade)
            .ok_or_else(|| format!("{} ya está al máximo", upgrade.label()))?;
        let level_before = self.level_of(upgrade);
        let quality_before = self.quality();
        let capacity_before = self.capacity;

        match upgrade {
            StadiumUpgrade::Stands => {
                let gain = self.next_capacity_gain();
                self.stands.level = (self.stands.level + 1).min(MAX_LEVEL);
                self.capacity = (self.capacity + gain).min(MAX_CAPACITY);
            }
            StadiumUpgrade::Seats => {
                self.seats.quality = (self.seats.quality + 1).min(MAX_LEVEL);
                self.seats.kind = SeatKind::from_quality(self.seats.quality);
            }
            StadiumUpgrade::Roof => {
                self.roof = self
                    .roof
                    .next()
                    .ok_or_else(|| "el techo ya está completo".to_string())?;
            }
            StadiumUpgrade::Lighting => self.lighting = (self.lighting + 1).min(MAX_LEVEL),
            StadiumUpgrade::Pitch => self.pitch = (self.pitch + 1).min(MAX_LEVEL),
            StadiumUpgrade::Facilities => self.facilities = (self.facilities + 1).min(MAX_LEVEL),
        }

        Ok(UpgradeEffect {
            upgrade,
            level_before,
            level_after: self.level_of(upgrade),
            cost,
            capacity_gain: self.capacity - capacity_before,
            quality_before,
            quality_after: self.quality(),
        })
    }

    /// Paga y aplica una mejora descontando del presupuesto.
    ///
    /// Si no alcanza el dinero no se toca nada.
    pub fn purchase_upgrade(
        &mut self,
        upgrade: StadiumUpgrade,
        budget: &mut u32,
    ) -> Result<UpgradeEffect, String> {
        let cost = self
            .upgrade_cost(upgrade)
            .ok_or_else(|| format!("{} ya está al máximo", upgrade.label()))?;
        if *budget < cost {
            return Err(format!(
                "presupuesto insuficiente: {} cuesta {cost} y hay {budget}",
                upgrade.label()
            ));
        }
        let effect = self.apply_upgrade(upgrade)?;
        *budget = budget.saturating_sub(cost);
        Ok(effect)
    }
}

impl Jsonable for Stadium {
    fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("name".into(), self.name.to_json()),
            ("capacity".into(), self.capacity.to_json()),
            ("stands".into(), self.stands.to_json()),
            ("seats".into(), self.seats.to_json()),
            ("roof".into(), self.roof.to_json()),
            ("lighting".into(), self.lighting.to_json()),
            ("pitch".into(), self.pitch.to_json()),
            ("facilities".into(), self.facilities.to_json()),
            ("condition".into(), self.condition.to_json()),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        // Guardados viejos o editados a mano: un string es sólo el nombre.
        if let Some(name) = j.as_str() {
            return Ok(Self {
                name: name.to_string(),
                ..Self::default()
            });
        }
        let default = Self::default();
        Ok(Self {
            name: field_or(j, "name", default.name.clone())?,
            capacity: field_or(j, "capacity", default.capacity)?,
            stands: field_or(j, "stands", default.stands)?,
            seats: field_or(j, "seats", default.seats)?,
            roof: field_or(j, "roof", default.roof)?,
            lighting: field_or(j, "lighting", default.lighting)?,
            pitch: field_or(j, "pitch", default.pitch)?,
            facilities: field_or(j, "facilities", default.facilities)?,
            condition: field_or(j, "condition", default.condition)?,
        }
        .normalized())
    }
}

// ---------------------------------------------------------------------------
// Mejoras
// ---------------------------------------------------------------------------

/// Instalación que se puede mejorar con dinero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StadiumUpgrade {
    Stands,
    Seats,
    Roof,
    Lighting,
    Pitch,
    Facilities,
}

crate::impl_json_enum!(StadiumUpgrade {
    Stands,
    Seats,
    Roof,
    Lighting,
    Pitch,
    Facilities
});

impl StadiumUpgrade {
    pub const ALL: [StadiumUpgrade; 6] = [
        StadiumUpgrade::Stands,
        StadiumUpgrade::Seats,
        StadiumUpgrade::Roof,
        StadiumUpgrade::Lighting,
        StadiumUpgrade::Pitch,
        StadiumUpgrade::Facilities,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StadiumUpgrade::Stands => "Ampliar gradas",
            StadiumUpgrade::Seats => "Mejorar asientos",
            StadiumUpgrade::Roof => "Construir techo",
            StadiumUpgrade::Lighting => "Mejorar iluminación",
            StadiumUpgrade::Pitch => "Mejorar césped",
            StadiumUpgrade::Facilities => "Mejorar instalaciones",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            StadiumUpgrade::Stands => "Más tribunas y más capacidad de público.",
            StadiumUpgrade::Seats => "Butacas más cómodas: sube la calidad y el precio.",
            StadiumUpgrade::Roof => "Techo para las tribunas: abrigo y mejor acústica.",
            StadiumUpgrade::Lighting => "Mejor luz: partidos nocturnos y más espectáculo.",
            StadiumUpgrade::Pitch => "Césped más parejo: mejor juego y menos lesiones.",
            StadiumUpgrade::Facilities => "Vestuarios, palcos y tiendas: más ingresos.",
        }
    }
}

/// Mejora disponible con su costo y su efecto inmediato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpgradeOffer {
    pub upgrade: StadiumUpgrade,
    pub level: u8,
    pub max_level: u8,
    pub cost: u32,
    /// Butacas que agrega (sólo gradas).
    pub capacity_gain: u32,
}

/// Resultado de aplicar una mejora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpgradeEffect {
    pub upgrade: StadiumUpgrade,
    pub level_before: u8,
    pub level_after: u8,
    pub cost: u32,
    pub capacity_gain: u32,
    pub quality_before: u8,
    pub quality_after: u8,
}

// ---------------------------------------------------------------------------
// Estadios de ejemplo
// ---------------------------------------------------------------------------

/// Estadio de ejemplo determinista para un club.
///
/// A mayor fuerza deportiva, más capacidad, mejores asientos y techo más
/// completo. No consume RNG: el mundo de ejemplo conserva exactamente los
/// mismos planteles que antes de agregar estadios.
pub fn sample_stadium(name: &str, strength: u8) -> Stadium {
    let strength = strength.min(99) as u32;
    let hash = fnv1a(name) % 1_000;
    let tier = ((strength / 10) as u8).min(MAX_LEVEL);
    let capacity = (3_000 + strength * strength * 9 + hash * 2).clamp(MIN_CAPACITY, MAX_CAPACITY);
    Stadium {
        name: name.to_string(),
        capacity,
        stands: Stands {
            sections: (1 + strength / 25).min(MAX_SECTIONS as u32) as u8,
            level: tier,
        },
        seats: Seats {
            kind: SeatKind::from_quality(tier),
            quality: tier,
        },
        roof: if strength >= 75 {
            Roof::Full
        } else if strength >= 55 {
            Roof::Partial
        } else {
            Roof::Open
        },
        lighting: tier,
        pitch: (tier / 2 + 3).min(MAX_LEVEL),
        facilities: (tier / 2 + 1).min(MAX_LEVEL),
        condition: (70 + hash % 31) as u8,
    }
}

fn fnv1a(text: &str) -> u32 {
    let mut hash = 2_166_136_261u32;
    for byte in text.bytes() {
        hash ^= byte as u32;
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_core::json;

    fn stadium(capacity: u32) -> Stadium {
        Stadium {
            capacity,
            ..Stadium::default()
        }
    }

    fn maxed() -> Stadium {
        Stadium {
            name: "Coliseo".into(),
            capacity: MAX_CAPACITY,
            stands: Stands {
                sections: MAX_SECTIONS,
                level: MAX_LEVEL,
            },
            seats: Seats {
                kind: SeatKind::Premium,
                quality: MAX_LEVEL,
            },
            roof: Roof::Full,
            lighting: MAX_LEVEL,
            pitch: MAX_LEVEL,
            facilities: MAX_LEVEL,
            condition: MAX_CONDITION,
        }
    }

    // -----------------------------------------------------------------------
    // Serialización
    // -----------------------------------------------------------------------

    #[test]
    fn json_roundtrip_preserves_every_field() {
        let original = Stadium {
            name: "La Caldera".into(),
            capacity: 41_500,
            stands: Stands {
                sections: 4,
                level: 6,
            },
            seats: Seats {
                kind: SeatKind::Padded,
                quality: 8,
            },
            roof: Roof::Partial,
            lighting: 7,
            pitch: 9,
            facilities: 5,
            condition: 63,
        };
        let text = original.to_json().to_string_pretty();
        let parsed = json::parse(&text).unwrap();
        let back = Stadium::from_json(&parsed).unwrap();
        assert_eq!(original, back);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let empty = Json::Obj(Vec::new());
        assert_eq!(Stadium::from_json(&empty).unwrap(), Stadium::default());

        let partial = json::parse(r#"{"capacity": 30000, "roof": "Full"}"#).unwrap();
        let stadium = Stadium::from_json(&partial).unwrap();
        assert_eq!(stadium.capacity, 30_000);
        assert_eq!(stadium.roof, Roof::Full);
        assert_eq!(stadium.seats, Seats::default());
        assert_eq!(stadium.stands, Stands::default());
        assert_eq!(stadium.condition, Stadium::default().condition);
    }

    #[test]
    fn legacy_string_stadium_is_accepted_as_name() {
        let stadium = Stadium::from_json(&Json::Str("Viejo Estadio".into())).unwrap();
        assert_eq!(stadium.name, "Viejo Estadio");
        assert_eq!(stadium.capacity, Stadium::default().capacity);
    }

    #[test]
    fn seats_without_kind_derive_it_from_quality() {
        let seats = Seats::from_json(&json::parse(r#"{"quality": 9}"#).unwrap()).unwrap();
        assert_eq!(seats.quality, 9);
        assert_eq!(seats.kind, SeatKind::Padded);
        let legacy = Seats::from_json(&Json::Str("Bench".into())).unwrap();
        assert_eq!(legacy.kind, SeatKind::Bench);
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let raw = json::parse(
            r#"{"capacity": 999999, "lighting": 40, "condition": 250,
                "stands": {"sections": 9, "level": 12},
                "seats": {"quality": 30}}"#,
        )
        .unwrap();
        let stadium = Stadium::from_json(&raw).unwrap();
        assert_eq!(stadium.capacity, MAX_CAPACITY);
        assert_eq!(stadium.lighting, MAX_LEVEL);
        assert_eq!(stadium.condition, MAX_CONDITION);
        assert_eq!(stadium.stands.sections, MAX_SECTIONS);
        assert_eq!(stadium.stands.level, MAX_LEVEL);
        assert_eq!(stadium.seats.quality, MAX_LEVEL);
    }

    // -----------------------------------------------------------------------
    // Calidad y economía
    // -----------------------------------------------------------------------

    #[test]
    fn quality_and_comfort_stay_in_range_and_grow_with_upgrades() {
        assert_eq!(maxed().quality(), 100);
        assert_eq!(maxed().comfort(), 100);
        let mut stadium = Stadium::default();
        let (quality, comfort) = (stadium.quality(), stadium.comfort());
        for upgrade in StadiumUpgrade::ALL {
            stadium.apply_upgrade(upgrade).unwrap();
        }
        assert!(stadium.quality() > quality);
        assert!(stadium.comfort() > comfort);
        assert!(stadium.quality() <= 100);
    }

    #[test]
    fn attendance_never_exceeds_capacity() {
        let stadium = stadium(25_000);
        for interest in [0.0, 0.25, 0.5, 0.9, 1.0, 2.0] {
            assert!(stadium.expected_attendance(interest) <= stadium.capacity);
        }
        assert_eq!(stadium.expected_attendance(0.0), 0);
        // Un estadio perfecto llena la cancha con interés máximo.
        assert_eq!(maxed().expected_attendance(1.0), MAX_CAPACITY);
        // Y un interés mayor crece (o empata) siempre.
        let mut previous = 0;
        for step in 0..=10 {
            let attendance = stadium.expected_attendance(step as f32 / 10.0);
            assert!(attendance >= previous);
            previous = attendance;
        }
    }

    #[test]
    fn income_grows_with_attendance_price_and_quality() {
        let stadium = stadium(40_000);
        let low = stadium.match_income(10_000, 20);
        let mid = stadium.match_income(20_000, 20);
        let high = stadium.match_income(30_000, 20);
        assert!(low < mid && mid < high, "{low} {mid} {high}");
        assert!(stadium.match_income(20_000, 30) > mid);

        let better = Stadium {
            facilities: MAX_LEVEL,
            seats: Seats {
                kind: SeatKind::Premium,
                quality: MAX_LEVEL,
            },
            condition: MAX_CONDITION,
            ..stadium.clone()
        };
        assert!(better.match_income(20_000, 20) > mid);

        // Nunca se cobra por más gente que la capacidad.
        assert_eq!(
            stadium.match_income(99_999, 20),
            stadium.match_income(40_000, 20)
        );
    }

    #[test]
    fn upkeep_grows_with_size_and_installations() {
        let small = stadium(8_000);
        let big = stadium(60_000);
        assert!(big.match_upkeep() > small.match_upkeep());
        let upgraded = Stadium {
            facilities: MAX_LEVEL,
            lighting: MAX_LEVEL,
            pitch: MAX_LEVEL,
            ..small.clone()
        };
        assert!(upgraded.match_upkeep() > small.match_upkeep());
        // Una temporada cuesta más que un partido suelto.
        assert!(small.season_upkeep(19) > small.match_upkeep());
        assert_eq!(small.season_upkeep(0), small.annual_upkeep());
        assert!(big.annual_upkeep() > small.annual_upkeep());
    }

    #[test]
    fn balance_is_income_minus_upkeep_and_can_go_both_ways() {
        let stadium = Stadium::default();
        assert_eq!(
            stadium.match_balance(10_000, 25),
            stadium.match_income(10_000, 25) as i64 - stadium.match_upkeep() as i64
        );
        // Lleno a buen precio deja ganancia; vacío, pérdida.
        assert!(stadium.match_balance(stadium.capacity, 25) > 0);
        assert!(stadium.match_balance(0, 25) < 0);
        // La temporada suma los partidos y el costo fijo.
        assert_eq!(
            stadium.season_balance(19, 10_000, 25),
            stadium.match_balance(10_000, 25) * 19 - stadium.annual_upkeep() as i64
        );
    }

    // -----------------------------------------------------------------------
    // Mejoras
    // -----------------------------------------------------------------------

    #[test]
    fn every_upgrade_costs_money_and_improves_the_stadium() {
        let mut stadium = Stadium::default();
        for upgrade in StadiumUpgrade::ALL {
            let offer = stadium
                .upgrade_offer(upgrade)
                .unwrap_or_else(|| panic!("{upgrade:?} debería estar disponible"));
            assert!(offer.cost > 0);
            let quality = stadium.quality();
            let effect = stadium.apply_upgrade(upgrade).unwrap();
            assert_eq!(effect.upgrade, upgrade);
            assert_eq!(effect.cost, offer.cost);
            assert!(effect.level_after > effect.level_before);
            assert!(effect.quality_after >= quality);
        }
        // Las ofertas se van encareciendo.
        let first = stadium.upgrade_cost(StadiumUpgrade::Seats).unwrap();
        stadium.apply_upgrade(StadiumUpgrade::Seats).unwrap();
        assert!(stadium.upgrade_cost(StadiumUpgrade::Seats).unwrap() > first);
    }

    #[test]
    fn purchase_charges_the_budget_and_fails_cleanly() {
        let mut stadium = Stadium::default();
        let mut budget = 1_000_000;
        let cost = stadium.upgrade_cost(StadiumUpgrade::Seats).unwrap();
        stadium
            .purchase_upgrade(StadiumUpgrade::Seats, &mut budget)
            .unwrap();
        assert_eq!(budget, 1_000_000 - cost);

        let mut broke = 0;
        let snapshot = stadium.clone();
        assert!(stadium
            .purchase_upgrade(StadiumUpgrade::Lighting, &mut broke)
            .is_err());
        assert_eq!(stadium, snapshot, "una compra fallida no cambia el estadio");
        assert_eq!(broke, 0, "una compra fallida no cobra");
    }

    #[test]
    fn upgrades_stop_at_their_maximum() {
        let mut stadium = Stadium::default();
        for _ in 0..MAX_LEVEL * 2 {
            let _ = stadium.apply_upgrade(StadiumUpgrade::Lighting);
        }
        assert_eq!(stadium.lighting, MAX_LEVEL);
        assert!(stadium.is_maxed(StadiumUpgrade::Lighting));
        assert!(stadium.upgrade_cost(StadiumUpgrade::Lighting).is_none());
        assert!(stadium.apply_upgrade(StadiumUpgrade::Lighting).is_err());

        let mut roofed = Stadium::default();
        assert_eq!(roofed.roof, Roof::Open);
        roofed.apply_upgrade(StadiumUpgrade::Roof).unwrap();
        assert_eq!(roofed.roof, Roof::Partial);
        roofed.apply_upgrade(StadiumUpgrade::Roof).unwrap();
        assert_eq!(roofed.roof, Roof::Full);
        assert!(roofed.apply_upgrade(StadiumUpgrade::Roof).is_err());
    }

    #[test]
    fn capacity_never_exceeds_the_maximum() {
        let mut near = Stadium {
            capacity: MAX_CAPACITY - 100,
            stands: Stands {
                sections: MAX_SECTIONS,
                level: MAX_LEVEL - 1,
            },
            ..Stadium::default()
        };
        let effect = near.apply_upgrade(StadiumUpgrade::Stands).unwrap();
        assert_eq!(near.capacity, MAX_CAPACITY);
        assert_eq!(effect.capacity_gain, 100);
        assert!(near.upgrade_cost(StadiumUpgrade::Stands).is_none());
        assert!(near.apply_upgrade(StadiumUpgrade::Stands).is_err());

        // Desde un estadio grande, todas las ampliaciones posibles se quedan en el tope.
        let mut huge = Stadium {
            capacity: 70_000,
            stands: Stands {
                sections: MAX_SECTIONS,
                level: 9,
            },
            ..Stadium::default()
        };
        for _ in 0..20 {
            let _ = huge.apply_upgrade(StadiumUpgrade::Stands);
        }
        assert!(huge.capacity <= MAX_CAPACITY);
        assert!(huge.capacity > 70_000);
        assert!(huge.is_maxed(StadiumUpgrade::Stands));
    }

    // -----------------------------------------------------------------------
    // Hinchada
    // -----------------------------------------------------------------------

    #[test]
    fn crowd_factor_is_monotonic_with_size() {
        let mut previous = -1.0f32;
        for capacity in [500, 1_000, 5_000, 10_000, 20_000, 40_000, 60_000, 80_000] {
            let factor = stadium(capacity).crowd_factor();
            assert!((0.0..=1.0).contains(&factor), "{capacity}: {factor}");
            assert!(factor >= previous, "{capacity}: {factor} < {previous}");
            previous = factor;
        }
        assert!(previous > 0.5);
    }

    #[test]
    fn crowd_factor_scales_with_attendance_and_never_exceeds_one() {
        let stadium = stadium(30_000);
        assert!(stadium.crowd_factor_at(30_000) > stadium.crowd_factor_at(3_000));
        assert_eq!(stadium.crowd_factor_at(0), 0.0);
        for attendance in [0, 1_000, 15_000, 30_000, 99_999] {
            let factor = stadium.crowd_factor_at(attendance);
            assert!((0.0..=1.0).contains(&factor), "{attendance}: {factor}");
        }
        assert_eq!(maxed().crowd_factor(), 1.0);
    }

    // -----------------------------------------------------------------------
    // Ejemplos
    // -----------------------------------------------------------------------

    #[test]
    fn sample_stadiums_are_varied_and_valid() {
        let small = sample_stadium("El Fortín", 40);
        let big = sample_stadium("La Caldera", 85);
        assert!(big.capacity > small.capacity);
        assert!(big.quality() > small.quality());
        assert_eq!(big.name, "La Caldera");
        // Determinista.
        assert_eq!(sample_stadium("La Caldera", 85), big);
        // Nombres distintos varían aunque la fuerza sea la misma.
        assert_ne!(
            sample_stadium("El Fortín", 60).capacity,
            sample_stadium("La Ribera", 60).capacity
        );
        for strength in 0..=99u8 {
            let stadium = sample_stadium("Prueba", strength);
            assert!((MIN_CAPACITY..=MAX_CAPACITY).contains(&stadium.capacity));
            assert!(stadium.capacity <= MAX_CAPACITY);
            assert!(stadium.crowd_factor() <= 1.0);
        }
    }
}
