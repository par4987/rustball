//! Mercado de pases, negociaciones de contratos y finanzas de la carrera.
//!
//! El módulo separa tres piezas para poder testearlas sin mundo ni UI:
//!
//! - [`TransferWindow`]: **cuándo** se puede fichar (pretemporada y mercado de
//!   invierno, calculado por jornada).
//! - **Negociación pura**: [`ContractDemand`] (lo que pide el jugador/club),
//!   [`negotiate_contract`] y [`negotiate_fee`] (oferta → aceptada,
//!   contraoferta o rechazo). Son funciones deterministas: mismas entradas,
//!   misma respuesta.
//! - [`TransferMarket`]: estado persistente de la carrera (ofertas entrantes,
//!   cesiones, contraofertas pendientes y contabilidad) que se serializa en el
//!   guardado.
//!
//! Los clubes de IA también se mueven en el mercado: [`generate_incoming_offers`]
//! produce ofertas por tus jugadores y [`ai_transfer_round`] hace operaciones
//! entre clubes de IA (nunca toca a tu equipo).

use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_data::{Player, PlayerId, Position, Team, TeamId, World};

use crate::career::{player_value, signing_cost, CAREER_MIN_SQUAD};
use crate::contracts::{player_wage, ContractBook, CONTRACT_MAX_YEARS};

/// Rondas de negociación antes de que la otra parte se levante de la mesa.
pub const MAX_NEGOTIATION_ROUNDS: u8 = 3;
/// Jornadas iniciales y centrales en las que el mercado está abierto.
pub const WINDOW_EDGE_ROUNDS: usize = 2;
/// Ofertas entrantes que se muestran como máximo.
pub const MAX_INCOMING_OFFERS: usize = 6;
/// Operaciones máximas que hacen los clubes de IA al cerrar la temporada.
pub const MAX_AI_DEALS: usize = 4;
/// Prima de cesión (porcentaje del valor del jugador).
pub const LOAN_FEE_PERCENT: u32 = 10;
/// Porcentaje del sueldo que paga el club que recibe al cedido por defecto.
pub const LOAN_WAGE_SHARE: u8 = 50;
/// Tope de plantel blando del mercado (las reglas de la liga mandan si es menor).
///
/// El mundo arma planteles de 30 jugadores, así que el tope tiene que dejarlos
/// fichar algo: con el tope igual al plantel generado no queda ningún comprador.
pub const MAX_SQUAD_TARGET: usize = 32;
/// Objetivo blando de plantel de un club de IA (el prestigio sube el objetivo).
///
/// Es el tamaño de plantel del mundo: un club de 30 no tiene excedente que
/// liberar; sólo suelta veteranos o lo que supere el objetivo.
pub const AI_SQUAD_TARGET_MIN: usize = 30;
/// Tope del objetivo blando de plantel de un club de IA.
pub const AI_SQUAD_TARGET_MAX: usize = 31;
/// Fichajes de agentes libres que puede hacer un club en una ronda.
pub const MAX_FREE_AGENT_SIGNINGS_PER_CLUB: usize = 2;
/// Fichajes de agentes libres totales de una ronda.
pub const MAX_FREE_AGENT_DEALS: usize = 16;
/// Liberaciones que puede hacer un club en una ronda.
pub const MAX_RELEASES_PER_CLUB: usize = 2;
/// Liberaciones totales de una ronda de excedentes.
pub const MAX_RELEASES: usize = 16;
/// Arqueros que un club nunca pierde al liberar jugadores.
pub const MIN_GOALKEEPERS: usize = 1;
/// Edad a partir de la cual un jugador de bajo nivel cuenta como veterano.
pub const VETERAN_AGE: u8 = 33;
/// Overall por debajo del cual un veterano es liberable.
pub const VETERAN_MAX_OVERALL: u8 = 58;

// ---------------------------------------------------------------------------
// Ventana de pases
// ---------------------------------------------------------------------------

/// Estado de la ventana de pases de la carrera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransferWindow {
    /// Fuera de ventana: no se ficha ni se vende.
    #[default]
    Closed,
    /// Ventana de pretemporada (primeras jornadas).
    PreSeason,
    /// Ventana de invierno (mitad de temporada).
    MidSeason,
}

impl TransferWindow {
    /// Ventana que corresponde a una jornada de una temporada de `total_rounds`.
    ///
    /// Decisión: la ventana está abierta en las primeras
    /// [`WINDOW_EDGE_ROUNDS`]+1 fechas y en las [`WINDOW_EDGE_ROUNDS`] fechas
    /// alrededor de la mitad de la temporada; el resto del año está cerrada.
    /// Con un calendario vacío se considera abierta (carrera recién creada).
    pub fn for_round(round: usize, total_rounds: usize) -> Self {
        if total_rounds == 0 {
            return Self::PreSeason;
        }
        let half = total_rounds / 2;
        if round <= WINDOW_EDGE_ROUNDS {
            Self::PreSeason
        } else if round + WINDOW_EDGE_ROUNDS >= half && round <= half + WINDOW_EDGE_ROUNDS {
            Self::MidSeason
        } else {
            Self::Closed
        }
    }

    pub fn is_open(self) -> bool {
        self != Self::Closed
    }

    pub fn label(self) -> &'static str {
        match self {
            TransferWindow::Closed => "mercado cerrado",
            TransferWindow::PreSeason => "mercado de pretemporada",
            TransferWindow::MidSeason => "mercado de invierno",
        }
    }

    fn to_json(self) -> Json {
        Json::Str(self.label().into())
    }

    fn from_json(j: &Json) -> Self {
        match j.as_str() {
            Some("mercado de pretemporada") => Self::PreSeason,
            Some("mercado de invierno") => Self::MidSeason,
            _ => Self::Closed,
        }
    }
}

// ---------------------------------------------------------------------------
// Pedido del jugador / club
// ---------------------------------------------------------------------------

/// Lo que pide el jugador (y su club) para firmar: sueldo, años, prima y
/// cláusulas. Es determinista a partir del jugador, el club y el rendimiento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContractDemand {
    pub wage: u32,
    pub years: u8,
    pub signing_bonus: u32,
    pub release_clause: u32,
    pub appearance_bonus: u32,
    pub goal_bonus: u32,
    pub win_bonus: u32,
}

impl ContractDemand {
    /// Pedido de `player` para jugar en `club`.
    ///
    /// Edad y rendimiento (`performance`, −5..=5) mueven el pedido: un veterano
    /// pide más sueldo y menos años, un joven acepta menos sueldo por un
    /// contrato largo, y un jugador en racha pide más. Un club prestigioso
    /// paga menos sueldo relativo (los jugadores quieren ir).
    pub fn for_player(player: &Player, club: TeamId, world: &World, performance: i8) -> Self {
        let (years, age_percent) = match player.age {
            0..=21 => (5u8, 85u32),
            22..=25 => (4, 95),
            26..=28 => (3, 105),
            29..=31 => (2, 120),
            _ => (1, 135),
        };
        let performance = performance.clamp(-5, 5);
        let performance_percent = (100i32 + performance as i32 * 6).clamp(70, 130) as u32;
        let prestige = world
            .team(club)
            .map(|team| team.reputation as u32)
            .unwrap_or(50);
        // Club grande: 100 - (prestigio - 40) / 2 → 80 en un club de 90.
        let club_percent = 100u32
            .saturating_sub(prestige.saturating_sub(40) / 2)
            .clamp(75, 105);
        let wage = player_wage(player)
            .saturating_mul(age_percent)
            .saturating_mul(performance_percent)
            .saturating_mul(club_percent)
            .saturating_div(1_000_000)
            .max(30);
        let value = player_value(player);
        Self {
            wage,
            years: years.min(CONTRACT_MAX_YEARS),
            signing_bonus: wage / 2,
            release_clause: value.saturating_mul(4).saturating_add(wage * 12),
            appearance_bonus: wage / 20,
            goal_bonus: wage / 10,
            win_bonus: wage / 30,
        }
    }

    pub fn label(&self) -> String {
        format!(
            "sueldo {} · {} año(s) · prima {} · cláusula {} · primas {}/{}/{}",
            self.wage,
            self.years,
            self.signing_bonus,
            self.release_clause,
            self.appearance_bonus,
            self.goal_bonus,
            self.win_bonus
        )
    }

    fn to_json(self) -> Json {
        jobj(vec![
            ("wage", jnum(self.wage as f64)),
            ("years", jnum(self.years as f64)),
            ("signing_bonus", jnum(self.signing_bonus as f64)),
            ("release_clause", jnum(self.release_clause as f64)),
            ("appearance_bonus", jnum(self.appearance_bonus as f64)),
            ("goal_bonus", jnum(self.goal_bonus as f64)),
            ("win_bonus", jnum(self.win_bonus as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            wage: ju32_of(j, "wage")?,
            years: ju8_of(j, "years")?.clamp(1, CONTRACT_MAX_YEARS),
            signing_bonus: ju32_of(j, "signing_bonus")?,
            release_clause: ju32_of(j, "release_clause")?,
            appearance_bonus: ju32_of(j, "appearance_bonus")?,
            goal_bonus: ju32_of(j, "goal_bonus")?,
            win_bonus: ju32_of(j, "win_bonus")?,
        })
    }
}

/// Oferta concreta de contrato (lo que pone el club sobre la mesa).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContractOffer {
    pub wage: u32,
    pub years: u8,
    pub signing_bonus: u32,
}

impl ContractOffer {
    pub fn new(wage: u32, years: u8, signing_bonus: u32) -> Self {
        Self {
            wage: wage.max(1),
            years: years.clamp(1, CONTRACT_MAX_YEARS),
            signing_bonus,
        }
    }

    /// Mejora la oferta un 10% (para reintentar tras una contraoferta).
    pub fn improved(self, demand: ContractDemand) -> Self {
        Self {
            wage: (self.wage + self.wage / 10).min(demand.wage),
            years: self.years,
            signing_bonus: (self.signing_bonus + self.signing_bonus / 10).min(demand.signing_bonus),
        }
    }
}

/// Respuesta de la otra parte en una negociación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NegotiationReply {
    Accepted,
    /// Contraoferta: lo que pide ahora (baja a medida que pasan las rondas).
    Counter(ContractDemand),
    Rejected(String),
}

/// Negocia un contrato: acepta, contraoferta o se levanta de la mesa.
///
/// `round` es 0 para la primera oferta y sube con cada reintento. Es
/// determinista y sin azar: la misma demanda y oferta dan la misma respuesta.
pub fn negotiate_contract(
    demand: ContractDemand,
    offer: ContractOffer,
    round: u8,
) -> NegotiationReply {
    let wage_ratio = (offer.wage.saturating_mul(100)) / demand.wage.max(1);
    let years_gap = offer.years.abs_diff(demand.years);
    let bonus_ok = offer.signing_bonus.saturating_add(1) >= demand.signing_bonus / 2;
    if wage_ratio >= 100 && years_gap <= 1 && bonus_ok {
        return NegotiationReply::Accepted;
    }
    if round >= MAX_NEGOTIATION_ROUNDS {
        return NegotiationReply::Rejected("se cansó de negociar".into());
    }
    if wage_ratio < 55 {
        return NegotiationReply::Rejected("la oferta es demasiado baja".into());
    }
    // Contraoferta: baja el pedido 6% por ronda y se acerca a la oferta.
    let factor = 100u32.saturating_sub((round as u32 + 1) * 6);
    let mut counter = demand;
    counter.wage = demand
        .wage
        .saturating_mul(factor)
        .saturating_div(100)
        .max(offer.wage + offer.wage / 10)
        .min(demand.wage);
    counter.years = demand.years.min(offer.years + 1).max(1);
    counter.signing_bonus = demand.signing_bonus.saturating_mul(factor) / 100;
    NegotiationReply::Counter(counter)
}

/// Precio que pide el club vendedor por un jugador.
///
/// Sube si el plantel vendedor es corto o si el jugador es joven y bueno.
pub fn asking_price(player: &Player, seller_squad: usize) -> u32 {
    let mut price = player_value(player).max(1);
    if seller_squad <= 18 {
        price = price.saturating_mul(130) / 100;
    }
    if player.age <= 25 && player.overall() >= 70 {
        price = price.saturating_mul(115) / 100;
    }
    price.max(1)
}

/// Respuesta del club vendedor a una oferta por un jugador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeeReply {
    Accepted,
    Counter(u32),
    Rejected(String),
}

/// Negocia el precio de un traspaso. Determinista.
pub fn negotiate_fee(asking: u32, offer: u32, round: u8) -> FeeReply {
    let asking = asking.max(1);
    if offer >= asking {
        return FeeReply::Accepted;
    }
    if round >= MAX_NEGOTIATION_ROUNDS {
        return FeeReply::Rejected("el club cortó la negociación".into());
    }
    if offer.saturating_mul(100) < asking.saturating_mul(55) {
        return FeeReply::Rejected("la oferta es muy baja".into());
    }
    // Contraoferta a mitad de camino, nunca por debajo de la oferta.
    let counter = ((asking as u64 + offer as u64) / 2) as u32;
    FeeReply::Counter(counter.max(offer + 1).min(asking))
}

// ---------------------------------------------------------------------------
// Ofertas, cesiones y contabilidad
// ---------------------------------------------------------------------------

/// Tipo de operación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferKind {
    Transfer,
    Loan,
}

impl OfferKind {
    pub fn label(self) -> &'static str {
        match self {
            OfferKind::Transfer => "traspaso",
            OfferKind::Loan => "cesión",
        }
    }

    fn to_json(self) -> Json {
        Json::Str(self.label().into())
    }

    fn from_json(j: &Json) -> Self {
        match j.as_str() {
            Some("cesión") => OfferKind::Loan,
            _ => OfferKind::Transfer,
        }
    }
}

/// Estado de una oferta entrante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferStatus {
    Pending,
    Accepted,
    Rejected,
    Countered,
}

impl OfferStatus {
    pub fn label(self) -> &'static str {
        match self {
            OfferStatus::Pending => "pendiente",
            OfferStatus::Accepted => "aceptada",
            OfferStatus::Rejected => "rechazada",
            OfferStatus::Countered => "contraofertada",
        }
    }

    fn to_json(self) -> Json {
        Json::Str(self.label().into())
    }

    fn from_json(j: &Json) -> Self {
        match j.as_str() {
            Some("aceptada") => OfferStatus::Accepted,
            Some("rechazada") => OfferStatus::Rejected,
            Some("contraofertada") => OfferStatus::Countered,
            _ => OfferStatus::Pending,
        }
    }
}

/// Oferta de otro club por un jugador tuyo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferOffer {
    pub player: PlayerId,
    /// Club que ofrece.
    pub club: TeamId,
    pub fee: u32,
    /// Sueldo que le ofrecería al jugador.
    pub wage: u32,
    pub years: u8,
    pub kind: OfferKind,
    pub status: OfferStatus,
    /// Contraoferta del club comprador tras tu contrapropuesta (0 = ninguna).
    pub counter_fee: u32,
}

impl TransferOffer {
    pub fn is_pending(&self) -> bool {
        self.status == OfferStatus::Pending
    }

    pub fn label(&self, world: &World) -> String {
        let player = world
            .player(self.player)
            .map(|player| player.name.clone())
            .unwrap_or_else(|| format!("#{}", self.player.0));
        let club = world
            .team(self.club)
            .map(|team| team.name.clone())
            .unwrap_or_else(|| format!("equipo {}", self.club.0));
        format!(
            "{club} ofrece {} por {player} ({}) · {} · {}",
            self.fee,
            self.kind.label(),
            self.status.label(),
            if self.counter_fee > 0 {
                format!("contraoferta {}", self.counter_fee)
            } else {
                format!("sueldo {} · {} años", self.wage, self.years)
            }
        )
    }

    fn to_json(self) -> Json {
        jobj(vec![
            ("player", jnum(self.player.0 as f64)),
            ("club", jnum(self.club.0 as f64)),
            ("fee", jnum(self.fee as f64)),
            ("wage", jnum(self.wage as f64)),
            ("years", jnum(self.years as f64)),
            ("kind", self.kind.to_json()),
            ("status", self.status.to_json()),
            ("counter_fee", jnum(self.counter_fee as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            player: PlayerId(ju32_of(j, "player")?),
            club: TeamId(ju32_of(j, "club")?),
            fee: ju32_of(j, "fee")?,
            wage: ju32_of(j, "wage")?,
            years: ju8_of(j, "years")?,
            kind: j
                .get("kind")
                .map(OfferKind::from_json)
                .unwrap_or(OfferKind::Transfer),
            status: j
                .get("status")
                .map(OfferStatus::from_json)
                .unwrap_or(OfferStatus::Pending),
            counter_fee: ju32_of(j, "counter_fee")?,
        })
    }
}

/// Cesión activa de un jugador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoanDeal {
    pub player: PlayerId,
    pub from: TeamId,
    pub to: TeamId,
    pub fee: u32,
    /// Porcentaje del sueldo que paga el club que recibe.
    pub wage_share: u8,
    /// Opción de compra (0 = sin opción).
    pub buy_option: u32,
    /// Temporada en la que vuelve.
    pub return_season: i32,
}

impl LoanDeal {
    pub fn involves(&self, team: TeamId) -> bool {
        self.from == team || self.to == team
    }

    pub fn label(&self, world: &World) -> String {
        let player = world
            .player(self.player)
            .map(|player| player.name.clone())
            .unwrap_or_else(|| format!("#{}", self.player.0));
        format!(
            "{player}: {} → {} · cuota {} · sueldo {}% · opción {}",
            team_name(world, self.from),
            team_name(world, self.to),
            self.fee,
            self.wage_share,
            if self.buy_option > 0 {
                self.buy_option.to_string()
            } else {
                "sin".into()
            }
        )
    }

    fn to_json(self) -> Json {
        jobj(vec![
            ("player", jnum(self.player.0 as f64)),
            ("from", jnum(self.from.0 as f64)),
            ("to", jnum(self.to.0 as f64)),
            ("fee", jnum(self.fee as f64)),
            ("wage_share", jnum(self.wage_share as f64)),
            ("buy_option", jnum(self.buy_option as f64)),
            ("return_season", jnum(self.return_season as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            player: PlayerId(ju32_of(j, "player")?),
            from: TeamId(ju32_of(j, "from")?),
            to: TeamId(ju32_of(j, "to")?),
            fee: ju32_of(j, "fee")?,
            wage_share: ju8_of(j, "wage_share")?,
            buy_option: ju32_of(j, "buy_option")?,
            return_season: ju32_of(j, "return_season")? as i32,
        })
    }
}

/// Contabilidad del club durante la carrera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FinanceLedger {
    /// Dinero cobrado por ventas y cesiones.
    pub transfer_income: u32,
    /// Dinero gastado en fichajes.
    pub transfer_spend: u32,
    /// Sueldos del plantel al cerrar la última temporada.
    pub wages: u32,
    /// Ingresos de la última temporada (taquilla/TV).
    pub season_income: u32,
    /// Premio de la dirigencia de la última temporada.
    pub prize: u32,
}

impl FinanceLedger {
    pub fn net_transfers(&self) -> i64 {
        self.transfer_income as i64 - self.transfer_spend as i64
    }

    /// Saldo de la temporada: ingresos + premio − sueldos ± traspasos.
    pub fn balance(&self) -> i64 {
        self.season_income as i64 + self.prize as i64 - self.wages as i64 + self.net_transfers()
    }

    pub fn summary(&self) -> String {
        format!(
            "traspasos +{}/-{} · sueldos {} · ingresos {} · premios {} · saldo {:+}",
            self.transfer_income,
            self.transfer_spend,
            self.wages,
            self.season_income,
            self.prize,
            self.balance()
        )
    }

    fn to_json(self) -> Json {
        jobj(vec![
            ("transfer_income", jnum(self.transfer_income as f64)),
            ("transfer_spend", jnum(self.transfer_spend as f64)),
            ("wages", jnum(self.wages as f64)),
            ("season_income", jnum(self.season_income as f64)),
            ("prize", jnum(self.prize as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            transfer_income: ju32_of(j, "transfer_income")?,
            transfer_spend: ju32_of(j, "transfer_spend")?,
            wages: ju32_of(j, "wages")?,
            season_income: ju32_of(j, "season_income")?,
            prize: ju32_of(j, "prize")?,
        })
    }
}

/// Contraoferta de compra pendiente: el club vendedor pidió `counter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingTransfer {
    pub player: PlayerId,
    pub seller: TeamId,
    pub asking: u32,
    pub counter: u32,
    pub round: u8,
}

impl PendingTransfer {
    fn to_json(self) -> Json {
        jobj(vec![
            ("player", jnum(self.player.0 as f64)),
            ("seller", jnum(self.seller.0 as f64)),
            ("asking", jnum(self.asking as f64)),
            ("counter", jnum(self.counter as f64)),
            ("round", jnum(self.round as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            player: PlayerId(ju32_of(j, "player")?),
            seller: TeamId(ju32_of(j, "seller")?),
            asking: ju32_of(j, "asking")?,
            counter: ju32_of(j, "counter")?,
            round: ju8_of(j, "round")?,
        })
    }
}

/// Renovación pendiente: el jugador contraofertó `demand`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingRenewal {
    pub player: PlayerId,
    pub demand: ContractDemand,
    pub round: u8,
}

impl PendingRenewal {
    fn to_json(self) -> Json {
        jobj(vec![
            ("player", jnum(self.player.0 as f64)),
            ("demand", self.demand.to_json()),
            ("round", jnum(self.round as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            player: PlayerId(ju32_of(j, "player")?),
            demand: ContractDemand::from_json(j.get("demand").ok_or("renovación sin pedido")?)?,
            round: ju8_of(j, "round")?,
        })
    }
}

/// Estado persistente del mercado de la carrera.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TransferMarket {
    pub window: TransferWindow,
    pub incoming: Vec<TransferOffer>,
    pub loans: Vec<LoanDeal>,
    pub ledger: FinanceLedger,
    pub news: Vec<String>,
    pub pending_transfers: Vec<PendingTransfer>,
    pub pending_renewals: Vec<PendingRenewal>,
}

impl TransferMarket {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pending_offers(&self) -> Vec<(usize, TransferOffer)> {
        self.incoming
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, offer)| offer.is_pending())
            .collect()
    }

    pub fn pending_transfer(&self, player: PlayerId) -> Option<PendingTransfer> {
        self.pending_transfers
            .iter()
            .copied()
            .find(|pending| pending.player == player)
    }

    pub fn pending_renewal(&self, player: PlayerId) -> Option<PendingRenewal> {
        self.pending_renewals
            .iter()
            .copied()
            .find(|pending| pending.player == player)
    }

    /// Cierra la ventana: las ofertas y negociaciones abiertas expiran.
    pub fn close_window(&mut self) {
        self.incoming.retain(|offer| !offer.is_pending());
        self.pending_transfers.clear();
        self.push_news("el mercado cerró: las ofertas pendientes expiraron");
    }

    pub fn push_news(&mut self, news: impl Into<String>) {
        self.news.push(news.into());
        if self.news.len() > 24 {
            let extra = self.news.len() - 24;
            self.news.drain(..extra);
        }
    }

    pub fn to_json(&self) -> Json {
        jobj(vec![
            ("window", self.window.to_json()),
            (
                "incoming",
                jarr(self.incoming.iter().map(|offer| offer.to_json()).collect()),
            ),
            (
                "loans",
                jarr(self.loans.iter().map(|loan| loan.to_json()).collect()),
            ),
            ("ledger", self.ledger.to_json()),
            (
                "news",
                jarr(self.news.iter().cloned().map(Json::Str).collect()),
            ),
            (
                "pending_transfers",
                jarr(
                    self.pending_transfers
                        .iter()
                        .map(|pending| pending.to_json())
                        .collect(),
                ),
            ),
            (
                "pending_renewals",
                jarr(
                    self.pending_renewals
                        .iter()
                        .map(|pending| pending.to_json())
                        .collect(),
                ),
            ),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let list = |key: &str| -> Result<Vec<&Json>, String> {
            match j.get(key) {
                None | Some(Json::Null) => Ok(Vec::new()),
                Some(value) => value
                    .as_arr()
                    .map(|items| items.iter().collect())
                    .ok_or_else(|| format!("'{key}' no es una lista")),
            }
        };
        Ok(Self {
            window: j
                .get("window")
                .map(TransferWindow::from_json)
                .unwrap_or_default(),
            incoming: list("incoming")?
                .into_iter()
                .map(TransferOffer::from_json)
                .collect::<Result<_, _>>()?,
            loans: list("loans")?
                .into_iter()
                .map(LoanDeal::from_json)
                .collect::<Result<_, _>>()?,
            ledger: match j.get("ledger") {
                None | Some(Json::Null) => FinanceLedger::default(),
                Some(value) => FinanceLedger::from_json(value)?,
            },
            news: list("news")?
                .into_iter()
                .map(|item| item.as_str().map(|text| text.to_string()).unwrap_or_default())
                .collect(),
            pending_transfers: list("pending_transfers")?
                .into_iter()
                .map(PendingTransfer::from_json)
                .collect::<Result<_, _>>()?,
            pending_renewals: list("pending_renewals")?
                .into_iter()
                .map(PendingRenewal::from_json)
                .collect::<Result<_, _>>()?,
        })
    }
}

// ---------------------------------------------------------------------------
// Rendimiento y actividad de la IA
// ---------------------------------------------------------------------------

/// Índice de rendimiento de un jugador (−5..=5) para la negociación.
///
/// Combina la forma actual con los partidos jugados en la temporada: jugar
/// seguido sube el índice hasta +2.
pub fn performance_index(player: &Player, appearances: u32) -> i8 {
    (player.form + (appearances.min(20) / 10) as i8).clamp(-5, 5)
}

/// Genera ofertas entrantes de clubes de IA por tus jugadores.
///
/// Determinista por semilla, temporada y jornada. Los jugadores que terminan
/// contrato reciben más ofertas (y más bajas) y los de mejor nivel atraen a
/// clubes más grandes. Nunca devuelve más de `limit` ofertas ni repite jugador.
pub fn generate_incoming_offers(
    world: &World,
    team: TeamId,
    contracts: &ContractBook,
    seed: u64,
    season: i32,
    round: usize,
    limit: usize,
) -> Vec<TransferOffer> {
    let Some(club) = world.team(team) else {
        return Vec::new();
    };
    let mut squad = club.squad.clone();
    squad.sort();
    let mut offers = Vec::new();
    for player_id in squad {
        if offers.len() >= limit {
            break;
        }
        let Some(player) = world.player(player_id) else {
            continue;
        };
        let mut rng = Rng::from_parts(
            seed ^ ((season as u64) << 32),
            (player_id.0 as u64) ^ ((round as u64) << 16) ^ 0x0FFE_2017,
        );
        let expiring = contracts.years_left(player_id) <= 1;
        let chance =
            0.10 + if expiring { 0.15 } else { 0.0 } + player.overall() as f32 / 1000.0;
        if !rng.chance(chance) {
            continue;
        }
        let asking = asking_price(player, club.squad.len());
        let mut buyers: Vec<TeamId> = world
            .teams
            .values()
            .filter(|buyer| {
                buyer.id != team
                    && buyer.budget >= asking
                    && buyer.squad.len() < MAX_SQUAD_TARGET
            })
            .map(|buyer| buyer.id)
            .collect();
        buyers.sort_by_key(|id| {
            (
                std::cmp::Reverse(world.team(*id).map(|club| club.reputation).unwrap_or(0)),
                id.0,
            )
        });
        if buyers.is_empty() {
            continue;
        }
        let pool = buyers.len().min(8);
        let buyer = buyers[rng.range_usize(0, pool.saturating_sub(1))];
        let mut fee = asking.saturating_mul(rng.range_u32(70, 110)) / 100;
        if expiring {
            fee = fee.saturating_mul(70) / 100;
        }
        let kind = if rng.chance(0.2) {
            OfferKind::Loan
        } else {
            OfferKind::Transfer
        };
        let wage = player_wage(player).saturating_mul(rng.range_u32(95, 125)) / 100;
        let years = rng.range_u32(2, CONTRACT_MAX_YEARS as u32) as u8;
        offers.push(TransferOffer {
            player: player_id,
            club: buyer,
            fee: fee.max(1),
            wage,
            years,
            kind,
            status: OfferStatus::Pending,
            counter_fee: 0,
        });
    }
    offers
}

/// Movimientos de otros clubes al cerrar la temporada (clubes de IA que fichan
/// y venden entre sí). Nunca toca `excluded` (tu equipo) ni rompe planteles
/// mínimos; los presupuestos se ajustan. Devuelve las noticias.
pub fn ai_transfer_round(
    world: &mut World,
    excluded: TeamId,
    seed: u64,
    max_deals: usize,
) -> Vec<String> {
    let mut clubs: Vec<TeamId> = world
        .teams
        .values()
        // Las selecciones nacionales no ficha jugadores: se arman con la
        // convocatoria y el mercado sólo mueve clubes.
        .filter(|club| {
            club.id != excluded && !rb_data::international::is_national_team(world, club.id)
        })
        .map(|club| club.id)
        .collect();
    clubs.sort();
    let mut rng = Rng::from_parts(seed, 0xA17A_2017);
    let mut news = Vec::new();
    for _ in 0..max_deals {
        let sellers: Vec<TeamId> = clubs
            .iter()
            .copied()
            .filter(|id| {
                world
                    .team(*id)
                    .map(|club| club.squad.len() > 16)
                    .unwrap_or(false)
            })
            .collect();
        if sellers.is_empty() {
            break;
        }
        let seller = sellers[rng.range_usize(0, sellers.len() - 1)];
        let squad = world
            .team(seller)
            .map(|club| club.squad.clone())
            .unwrap_or_default();
        if squad.is_empty() {
            continue;
        }
        let player = squad[rng.range_usize(0, squad.len() - 1)];
        let Some(target) = world.player(player).cloned() else {
            continue;
        };
        let price = player_value(&target).saturating_mul(rng.range_u32(80, 120)) / 100;
        let mut buyers: Vec<TeamId> = clubs
            .iter()
            .copied()
            .filter(|id| {
                *id != seller
                    && world
                        .team(*id)
                        .map(|club| club.budget >= price && club.squad.len() < MAX_SQUAD_TARGET)
                        .unwrap_or(false)
            })
            .collect();
        buyers.sort_by_key(|id| {
            (
                std::cmp::Reverse(world.team(*id).map(|club| club.budget).unwrap_or(0)),
                id.0,
            )
        });
        if buyers.is_empty() {
            continue;
        }
        let pool = buyers.len().min(5);
        let buyer = buyers[rng.range_usize(0, pool.saturating_sub(1))];
        if world.transfer_player(player, Some(buyer)).is_err() {
            continue;
        }
        if let Some(club) = world.team_mut(buyer) {
            club.budget = club.budget.saturating_sub(price);
        }
        if let Some(club) = world.team_mut(seller) {
            club.budget = club.budget.saturating_add(price);
        }
        news.push(format!(
            "{} pasó de {} a {} por {}",
            target.name,
            team_name(world, seller),
            team_name(world, buyer),
            price
        ));
    }
    news
}

// ---------------------------------------------------------------------------
// IA de agentes libres
// ---------------------------------------------------------------------------

/// Objetivo blando de plantel de `team`: 20 jugadores y uno más cada 30 puntos
/// de prestigio, sin pasar de [`AI_SQUAD_TARGET_MAX`].
fn ai_squad_target(team: &Team) -> usize {
    (AI_SQUAD_TARGET_MIN + team.reputation as usize / 30).min(AI_SQUAD_TARGET_MAX)
}

/// Línea de una posición: 0 arqueros, 1 defensores, 2 mediocampistas, 3 delanteros.
fn line_index(position: Position) -> usize {
    if position.is_goalkeeper() {
        0
    } else if position.is_defender() {
        1
    } else if position.is_midfielder() {
        2
    } else {
        3
    }
}

/// Jugadores por línea que la IA intenta cubrir como mínimo.
fn line_minimum(index: usize) -> usize {
    [2, 5, 5, 3][index.min(3)]
}

fn squad_line_counts(world: &World, club: &Team) -> [usize; 4] {
    let mut counts = [0usize; 4];
    for id in &club.squad {
        if let Some(player) = world.player(*id) {
            counts[line_index(player.position)] += 1;
        }
    }
    counts
}

/// Puesto que le falta al club (portería primero), si le falta alguno.
fn squad_position_need(world: &World, team: TeamId) -> Option<Position> {
    let club = world.team(team)?;
    let counts = squad_line_counts(world, club);
    let positions = [Position::Gk, Position::Cb, Position::Cmf, Position::Cf];
    (0..4).find(|index| counts[*index] < line_minimum(*index)).map(|index| positions[index])
}

/// Puntaje de un agente libre para un club: nivel, edad y encaje en la necesidad.
fn free_agent_score(player: &Player, need: Option<Position>) -> i32 {
    let mut score = player.overall() as i32 * 4;
    score += match player.age {
        0..=21 => 24,
        22..=25 => 20,
        26..=28 => 10,
        29..=31 => 0,
        32..=34 => -10,
        _ => -24,
    };
    if let Some(position) = need {
        if player.position == position {
            score += 30;
        } else if player.can_play(position) {
            score += 15;
        }
        // Rendimiento real en el puesto pedido, no sólo el overall natural.
        score += (player.overall_at(position) as i32 - player.overall() as i32) / 2;
    }
    score
}

/// Clubes que la IA puede administrar: todos menos `excluded` y las selecciones.
fn ai_clubs(world: &World, excluded: TeamId) -> Vec<TeamId> {
    world
        .teams
        .values()
        .filter(|club| {
            club.id != excluded && !rb_data::international::is_national_team(world, club.id)
        })
        .map(|club| club.id)
        .collect()
}

/// ¿Se puede liberar a `player` de `club` sin romper el plantel?
///
/// Nunca baja del mínimo de la carrera ni deja al club sin arquero.
fn can_release(world: &World, club: TeamId, player: PlayerId) -> bool {
    let Some(team) = world.team(club) else {
        return false;
    };
    if team.squad.len() <= CAREER_MIN_SQUAD {
        return false;
    }
    let Some(target) = world.player(player) else {
        return false;
    };
    if !target.position.is_goalkeeper() {
        return true;
    }
    let keepers = team
        .squad
        .iter()
        .filter(|id| {
            world
                .player(**id)
                .map(|keeper| keeper.position.is_goalkeeper())
                .unwrap_or(false)
        })
        .count();
    keepers > MIN_GOALKEEPERS
}

/// Clubes con excedente de plantel o veteranos de bajo nivel liberan jugadores
/// al cerrar la temporada, generando un pool real de agentes libres.
///
/// Nunca toca `excluded` (tu equipo) ni las selecciones, no deja a un club por
/// debajo del mínimo de la carrera ni sin arquero, y hace como máximo
/// [`MAX_RELEASES_PER_CLUB`] liberaciones por club y [`MAX_RELEASES`] en total.
/// Es determinista: la misma semilla reparte lo mismo.
pub fn ai_release_surplus(world: &mut World, excluded: TeamId, seed: u64) -> Vec<String> {
    let mut rng = Rng::from_parts(seed, 0x5E1E_2017);
    let mut clubs = ai_clubs(world, excluded);
    clubs.sort();
    // La semilla decide a quién le toca primero cuando hay más candidatos que
    // liberaciones, sin romper el determinismo.
    rng.shuffle(&mut clubs);
    let mut news = Vec::new();
    for club_id in clubs {
        if news.len() >= MAX_RELEASES {
            break;
        }
        let mut released_here = 0;
        while released_here < MAX_RELEASES_PER_CLUB && news.len() < MAX_RELEASES {
            let Some(club) = world.team(club_id) else {
                break;
            };
            if club.squad.len() <= CAREER_MIN_SQUAD {
                break;
            }
            let target = ai_squad_target(club);
            let surplus = club.squad.len() > target;
            // El peor jugador liberable: bajo overall, veterano y con desempate
            // por id para que el orden no dependa del hash del mapa.
            let mut candidates: Vec<(u8, std::cmp::Reverse<u8>, PlayerId)> = club
                .squad
                .iter()
                .filter_map(|id| {
                    let player = world.player(*id)?;
                    let veteran = player.age >= VETERAN_AGE
                        && player.overall() < VETERAN_MAX_OVERALL;
                    if !(surplus || veteran) || !can_release(world, club_id, *id) {
                        return None;
                    }
                    Some((player.overall(), std::cmp::Reverse(player.age), *id))
                })
                .collect();
            candidates.sort();
            if candidates.is_empty() {
                break;
            }
            let pool = candidates.len().min(2);
            let (_, _, player) = candidates[rng.range_usize(0, pool - 1)];
            let name = world
                .player(player)
                .map(|footballer| footballer.name.clone())
                .unwrap_or_default();
            if world.transfer_player(player, None).is_err() {
                break;
            }
            news.push(format!("{name} quedó libre"));
            released_here += 1;
        }
    }
    news
}

/// Clubes de IA con plantel corto o con un puesto descubierto fichan agentes
/// libres, pagando su costo con su presupuesto.
///
/// Prioriza el puesto que falta (portería primero) y después el mejor conjunto
/// de overall, edad y encaje. Nunca toca `excluded` (tu equipo) ni las
/// selecciones, respeta el presupuesto de cada club y hace como máximo
/// [`MAX_FREE_AGENT_SIGNINGS_PER_CLUB`] fichajes por club y
/// [`MAX_FREE_AGENT_DEALS`] en total. Devuelve las noticias del mercado.
pub fn ai_free_agent_round(world: &mut World, excluded: TeamId, seed: u64) -> Vec<String> {
    let mut rng = Rng::from_parts(seed, 0xF4EE_2017);
    let mut clubs = ai_clubs(world, excluded);
    // Los clubes más cortos primero: son los que más necesitan refuerzos.
    clubs.sort_by_key(|id| {
        let club = world.team(*id);
        (
            club.map(|club| club.squad.len()).unwrap_or(0),
            std::cmp::Reverse(club.map(|club| club.reputation).unwrap_or(0)),
            *id,
        )
    });
    let mut news = Vec::new();
    for club_id in clubs {
        if news.len() >= MAX_FREE_AGENT_DEALS {
            break;
        }
        let mut signed_here = 0;
        while signed_here < MAX_FREE_AGENT_SIGNINGS_PER_CLUB
            && news.len() < MAX_FREE_AGENT_DEALS
        {
            let Some(club) = world.team(club_id) else {
                break;
            };
            let target = ai_squad_target(club);
            let need = squad_position_need(world, club_id);
            if club.squad.len() >= target && need.is_none() {
                break;
            }
            if club.squad.len() >= MAX_SQUAD_TARGET {
                break;
            }
            let budget = club.budget;
            let mut candidates: Vec<(i32, PlayerId)> = world
                .players
                .values()
                .filter(|player| player.team.is_none())
                .filter_map(|player| {
                    if signing_cost(player) > budget {
                        return None;
                    }
                    Some((free_agent_score(player, need), player.id))
                })
                .collect();
            if candidates.is_empty() {
                break;
            }
            // Si hay un puesto descubierto y agentes que juegan ahí, se elige
            // entre ellos: la necesidad manda sobre el mejor overall suelto.
            if let Some(position) = need {
                let fitting: Vec<(i32, PlayerId)> = candidates
                    .iter()
                    .copied()
                    .filter(|(_, id)| {
                        world
                            .player(*id)
                            .map(|player| player.can_play(position))
                            .unwrap_or(false)
                    })
                    .collect();
                if !fitting.is_empty() {
                    candidates = fitting;
                }
            }
            candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            // Entre los mejores hay margen para que la semilla varíe la ronda.
            let pool = candidates.len().min(3);
            let (_, player_id) = candidates[rng.range_usize(0, pool - 1)];
            let Some(player) = world.player(player_id).cloned() else {
                break;
            };
            let cost = signing_cost(&player);
            if world.transfer_player(player_id, Some(club_id)).is_err() {
                break;
            }
            if let Some(club) = world.team_mut(club_id) {
                club.budget = club.budget.saturating_sub(cost);
            }
            news.push(format!(
                "{} (libre) firmó con {} por {}",
                player.name,
                team_name(world, club_id),
                cost
            ));
            signed_here += 1;
        }
    }
    news
}

fn team_name(world: &World, team: TeamId) -> String {
    world
        .team(team)
        .map(|club| club.name.clone())
        .unwrap_or_else(|| format!("equipo {}", team.0))
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn jnum(value: f64) -> Json {
    Json::Num(value)
}

fn jobj(fields: Vec<(&str, Json)>) -> Json {
    Json::Obj(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn jarr(items: Vec<Json>) -> Json {
    Json::Arr(items)
}

fn ju8_of(j: &Json, key: &str) -> Result<u8, String> {
    Ok(ju32_of(j, key)? as u8)
}

fn ju32_of(j: &Json, key: &str) -> Result<u32, String> {
    j.get(key)
        .and_then(|value| value.as_f64())
        .map(|value| value as u32)
        .ok_or_else(|| format!("'{key}' no es número"))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_world() -> World {
        World::sample()
    }

    fn sample_player(world: &World) -> Player {
        world.players.values().next().unwrap().clone()
    }

    #[test]
    fn window_opens_at_the_edges_of_the_season() {
        assert_eq!(TransferWindow::for_round(0, 38), TransferWindow::PreSeason);
        assert_eq!(TransferWindow::for_round(2, 38), TransferWindow::PreSeason);
        assert_eq!(TransferWindow::for_round(10, 38), TransferWindow::Closed);
        assert_eq!(TransferWindow::for_round(19, 38), TransferWindow::MidSeason);
        assert_eq!(TransferWindow::for_round(30, 38), TransferWindow::Closed);
        assert!(TransferWindow::PreSeason.is_open());
        assert!(!TransferWindow::Closed.is_open());
        assert_eq!(TransferWindow::for_round(0, 0), TransferWindow::PreSeason);
    }

    #[test]
    fn demand_grows_with_age_and_performance() {
        let world = sample_world();
        let mut player = sample_player(&world);
        let club = *world.teams.keys().next().unwrap();

        player.age = 20;
        let young = ContractDemand::for_player(&player, club, &world, 0);
        player.age = 34;
        let veteran = ContractDemand::for_player(&player, club, &world, 0);
        assert!(young.years > veteran.years);
        assert!(veteran.wage > young.wage);

        let mut in_form = player;
        in_form.age = 27;
        let low = ContractDemand::for_player(&in_form, club, &world, -4);
        let high = ContractDemand::for_player(&in_form, club, &world, 5);
        assert!(high.wage > low.wage);
        assert!(high.release_clause > 0);
        assert!(high.signing_bonus > 0);
    }

    #[test]
    fn contract_negotiation_accepts_counters_and_rejects() {
        let demand = ContractDemand {
            wage: 1_000,
            years: 3,
            signing_bonus: 500,
            release_clause: 5_000,
            appearance_bonus: 5,
            goal_bonus: 10,
            win_bonus: 3,
        };
        let good = ContractOffer::new(1_000, 3, 500);
        assert_eq!(
            negotiate_contract(demand, good, 0),
            NegotiationReply::Accepted
        );

        let low = ContractOffer::new(700, 2, 100);
        match negotiate_contract(demand, low, 0) {
            NegotiationReply::Counter(counter) => {
                assert!(counter.wage <= demand.wage);
                assert!(counter.wage >= 700);
            }
            other => panic!("se esperaba contraoferta, llegó {other:?}"),
        }

        let insulting = ContractOffer::new(100, 1, 0);
        assert!(matches!(
            negotiate_contract(demand, insulting, 0),
            NegotiationReply::Rejected(_)
        ));
        // Tras demasiadas rondas se levanta de la mesa.
        assert!(matches!(
            negotiate_contract(demand, low, MAX_NEGOTIATION_ROUNDS),
            NegotiationReply::Rejected(_)
        ));
    }

    #[test]
    fn fee_negotiation_moves_toward_the_asking_price() {
        assert_eq!(negotiate_fee(1_000, 1_000, 0), FeeReply::Accepted);
        match negotiate_fee(1_000, 700, 0) {
            FeeReply::Counter(counter) => assert!(counter > 700 && counter <= 1_000),
            other => panic!("se esperaba contraoferta, llegó {other:?}"),
        }
        assert!(matches!(negotiate_fee(1_000, 100, 0), FeeReply::Rejected(_)));
        assert!(matches!(
            negotiate_fee(1_000, 700, MAX_NEGOTIATION_ROUNDS),
            FeeReply::Rejected(_)
        ));
    }

    #[test]
    fn asking_price_grows_for_short_squads() {
        let world = sample_world();
        let player = sample_player(&world);
        assert!(asking_price(&player, 16) >= asking_price(&player, 25));
    }

    #[test]
    fn performance_index_combines_form_and_appearances() {
        let world = sample_world();
        let mut player = sample_player(&world);
        player.form = 0;
        assert_eq!(performance_index(&player, 0), 0);
        assert_eq!(performance_index(&player, 10), 1);
        assert_eq!(performance_index(&player, 100), 2);
        player.form = -5;
        assert_eq!(performance_index(&player, 0), -5);
    }

    #[test]
    fn incoming_offers_are_deterministic_and_limited() {
        let world = sample_world();
        let team = *world.teams.keys().next().unwrap();
        let contracts = crate::career::initial_contracts(&world, team, 7);
        let a = generate_incoming_offers(&world, team, &contracts, 42, 1, 0, 4);
        let b = generate_incoming_offers(&world, team, &contracts, 42, 1, 0, 4);
        assert_eq!(a, b);
        assert!(a.len() <= 4);
        let mut players: Vec<u32> = a.iter().map(|offer| offer.player.0).collect();
        players.sort();
        players.dedup();
        assert_eq!(players.len(), a.len(), "una oferta por jugador");
        assert!(a.iter().all(|offer| offer.fee > 0 && offer.is_pending()));
    }

    #[test]
    fn ai_clubs_trade_without_breaking_the_world() {
        let mut world = sample_world();
        let excluded = *world.teams.keys().next().unwrap();
        let mut twin = world.clone();
        let news_a = ai_transfer_round(&mut world, excluded, 99, MAX_AI_DEALS);
        let news_b = ai_transfer_round(&mut twin, excluded, 99, MAX_AI_DEALS);
        assert_eq!(news_a, news_b);
        assert!(!news_a.is_empty());
        assert!(world.validate().is_empty());
        // Tu equipo no se toca.
        assert_eq!(
            world.team(excluded).unwrap().squad,
            twin.team(excluded).unwrap().squad
        );
        // Las selecciones nacionales tampoco entran en el mercado: se arman
        // con la convocatoria.
        let nationals: Vec<TeamId> = twin
            .teams
            .values()
            .filter(|team| rb_data::international::is_national_team(&twin, team.id))
            .map(|team| team.id)
            .collect();
        for team in nationals {
            assert_eq!(
                world.team(team).unwrap().squad,
                twin.team(team).unwrap().squad,
                "la selección {team:?} no ficha",
            );
        }
    }

    #[test]
    fn market_json_roundtrip() {
        let mut market = TransferMarket::new();
        market.window = TransferWindow::MidSeason;
        market.incoming.push(TransferOffer {
            player: PlayerId(3),
            club: TeamId(4),
            fee: 900,
            wage: 120,
            years: 3,
            kind: OfferKind::Loan,
            status: OfferStatus::Countered,
            counter_fee: 1_100,
        });
        market.loans.push(LoanDeal {
            player: PlayerId(5),
            from: TeamId(1),
            to: TeamId(2),
            fee: 50,
            wage_share: 60,
            buy_option: 800,
            return_season: 3,
        });
        market.ledger.transfer_spend = 500;
        market.ledger.transfer_income = 700;
        market.pending_transfers.push(PendingTransfer {
            player: PlayerId(6),
            seller: TeamId(2),
            asking: 400,
            counter: 350,
            round: 1,
        });
        market.pending_renewals.push(PendingRenewal {
            player: PlayerId(7),
            demand: ContractDemand {
                wage: 80,
                years: 2,
                signing_bonus: 20,
                release_clause: 900,
                appearance_bonus: 1,
                goal_bonus: 2,
                win_bonus: 1,
            },
            round: 0,
        });
        let parsed = rb_core::json::parse(&market.to_json().to_string_compact()).unwrap();
        assert_eq!(TransferMarket::from_json(&parsed).unwrap(), market);
        assert_eq!(market.ledger.balance(), 200);
        // Un guardado viejo sin mercado se lee como mercado vacío.
        let empty = TransferMarket::from_json(&Json::Obj(Vec::new())).unwrap();
        assert!(empty.incoming.is_empty());
        assert_eq!(empty.window, TransferWindow::Closed);
    }

    #[test]
    fn closing_the_window_expires_pending_offers() {
        let mut market = TransferMarket::new();
        market.window = TransferWindow::PreSeason;
        market.incoming.push(TransferOffer {
            player: PlayerId(1),
            club: TeamId(2),
            fee: 100,
            wage: 10,
            years: 2,
            kind: OfferKind::Transfer,
            status: OfferStatus::Pending,
            counter_fee: 0,
        });
        market.pending_transfers.push(PendingTransfer {
            player: PlayerId(3),
            seller: TeamId(2),
            asking: 10,
            counter: 9,
            round: 0,
        });
        market.close_window();
        assert!(market.incoming.is_empty());
        assert!(market.pending_transfers.is_empty());
    }

    /// Clubes del mundo (sin selecciones), ordenados por id.
    fn sample_clubs(world: &World) -> Vec<TeamId> {
        let mut clubs: Vec<TeamId> = world
            .teams
            .values()
            .filter(|team| !rb_data::international::is_national_team(world, team.id))
            .map(|team| team.id)
            .collect();
        clubs.sort();
        clubs
    }

    #[test]
    fn free_agent_round_is_deterministic_and_skips_your_club() {
        let mut world = World::sample();
        let clubs = sample_clubs(&world);
        let excluded = clubs[0];
        // Pool inicial: dos jugadores liberados de varios clubes.
        for club in clubs.iter().skip(4).take(8) {
            let squad = world.team(*club).unwrap().squad.clone();
            for player in squad.into_iter().take(2) {
                world.transfer_player(player, None).unwrap();
            }
        }
        let mut twin = world.clone();
        let excluded_squad = world.team(excluded).unwrap().squad.clone();
        let excluded_budget = world.team(excluded).unwrap().budget;
        let news = ai_free_agent_round(&mut world, excluded, 42);
        let twin_news = ai_free_agent_round(&mut twin, excluded, 42);
        assert_eq!(news, twin_news);
        assert!(!news.is_empty());
        // Tu equipo no ficha ni vende en la ronda.
        assert_eq!(world.team(excluded).unwrap().squad, excluded_squad);
        assert_eq!(world.team(excluded).unwrap().budget, excluded_budget);
        for team in clubs {
            assert_eq!(
                world.team(team).unwrap().squad,
                twin.team(team).unwrap().squad,
                "la ronda no es determinista para {team:?}"
            );
            assert_eq!(
                world.team(team).unwrap().budget,
                twin.team(team).unwrap().budget
            );
        }
    }

    #[test]
    fn free_agent_signings_respect_budget_and_position_need() {
        let mut world = World::sample();
        let clubs = sample_clubs(&world);
        let excluded = clubs[0];
        let target = clubs[1];
        // El club objetivo se queda sin arqueros: la necesidad manda.
        let keepers: Vec<PlayerId> = world
            .team(target)
            .unwrap()
            .squad
            .iter()
            .filter(|id| world.player(**id).unwrap().position.is_goalkeeper())
            .copied()
            .collect();
        assert!(keepers.len() >= 2);
        for keeper in keepers {
            world.transfer_player(keeper, None).unwrap();
        }
        for club in &clubs {
            world.team_mut(*club).unwrap().budget = 0;
        }
        world.team_mut(target).unwrap().budget = 100_000;
        let budget = world.team(target).unwrap().budget;
        let news = ai_free_agent_round(&mut world, excluded, 7);
        assert!(news.iter().any(|line| line.contains("(libre) firmó con")));
        let keepers_after = world
            .team(target)
            .unwrap()
            .squad
            .iter()
            .filter(|id| world.player(**id).unwrap().position.is_goalkeeper())
            .count();
        assert!(keepers_after >= 2, "fichó para cubrir la portería");
        assert!(world.team(target).unwrap().budget < budget);

        // Con agentes libres pero sin presupuesto no se ficha a nadie.
        let mut poor = World::sample();
        let victim = poor.team(clubs[3]).unwrap().squad[0];
        poor.transfer_player(victim, None).unwrap();
        for club in sample_clubs(&poor) {
            poor.team_mut(club).unwrap().budget = 0;
        }
        let news = ai_free_agent_round(&mut poor, excluded, 7);
        assert!(news.is_empty());
        assert_eq!(poor.player(victim).unwrap().team, None);
    }

    #[test]
    fn release_surplus_frees_players_without_breaking_squads() {
        let mut world = World::sample();
        let clubs = sample_clubs(&world);
        let excluded = clubs[0];
        let target = clubs[1];
        // Plantel inflado con veteranos flojos clonados del peor jugador.
        let template = world
            .players
            .values()
            .min_by_key(|player| player.overall())
            .unwrap()
            .clone();
        let mut added = Vec::new();
        for index in 0..8u8 {
            let mut player = template.clone();
            player.id = PlayerId(0);
            player.team = Some(target);
            player.age = 34;
            player.number = 40 + index;
            added.push(world.add_player(player));
        }
        let before = world.team(target).unwrap().squad.len();
        let free_before = world.players.values().filter(|player| player.team.is_none()).count();
        // Sólo el club objetivo tiene excedente o veteranos: el resto queda
        // joven para que la ronda no gaste el cupo en otros clubes.
        let target_squad = world.team(target).unwrap().squad.clone();
        for player in world.players.values_mut() {
            if !target_squad.contains(&player.id) {
                player.age = 25;
            }
        }
        let mut twin = world.clone();
        let news = ai_release_surplus(&mut world, excluded, 3);
        let twin_news = ai_release_surplus(&mut twin, excluded, 3);
        assert_eq!(news, twin_news);
        assert!(!news.is_empty());
        let after = world.team(target).unwrap().squad.len();
        assert!(after < before);
        assert!(after >= CAREER_MIN_SQUAD);
        // Nunca se queda sin arquero ni rompe el mundo.
        assert!(world
            .team(target)
            .unwrap()
            .squad
            .iter()
            .any(|id| world.player(*id).unwrap().position.is_goalkeeper()));
        assert!(world.validate().is_empty());
        assert!(
            world.players.values().filter(|player| player.team.is_none()).count() > free_before
        );
        // Los liberados vuelven al pool y se pueden fichar otra vez.
        let released: Vec<PlayerId> = added
            .iter()
            .copied()
            .filter(|id| world.player(*id).unwrap().team.is_none())
            .collect();
        assert!(!released.is_empty());
        assert!(world.transfer_player(released[0], Some(clubs[2])).is_ok());
    }

    #[test]
    fn free_agents_stay_callup_eligible_and_never_join_a_selection() {
        let mut world = World::sample();
        let clubs = sample_clubs(&world);
        let excluded = clubs[0];
        let selection = world
            .teams
            .values()
            .find(|team| rb_data::international::is_national_team(&world, team.id))
            .unwrap()
            .id;
        // Un jugador elegible por nacionalidad que queda libre.
        let eligible = world
            .players
            .values()
            .find(|player| {
                player
                    .team
                    .map(|team| team != excluded && !rb_data::international::is_national_team(&world, team))
                    .unwrap_or(false)
                    && rb_data::international::player_eligible(&world, selection, player.id)
            })
            .map(|player| player.id)
            .unwrap();
        world.transfer_player(eligible, None).unwrap();
        assert!(rb_data::international::player_eligible(
            &world,
            selection,
            eligible
        ));
        // Nunca se puede fichar a una selección.
        assert!(world.transfer_player(eligible, Some(selection)).is_err());

        let national_squads: Vec<(TeamId, Vec<PlayerId>)> = world
            .teams
            .values()
            .filter(|team| rb_data::international::is_national_team(&world, team.id))
            .map(|team| (team.id, team.squad.clone()))
            .collect();
        ai_release_surplus(&mut world, excluded, 11);
        ai_free_agent_round(&mut world, excluded, 12);
        for (team, squad) in national_squads {
            assert_eq!(
                world.team(team).unwrap().squad,
                squad,
                "la selección {team:?} no ficha en el mercado"
            );
        }
    }
}
