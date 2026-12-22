//! Pantallas, modos offline y editor de Rustball.
//!
//! Este crate es lógica pura: no dibuja nada. [`AppState`] mantiene el mundo,
//! la pantalla actual y los borradores del editor; [`ScreenView`] describe qué
//! mostrar y el frontend (consola hoy, ventana mañana) decide cómo pintarlo.

pub mod academy;
pub mod awards;
pub mod career;
pub mod career_events;
pub mod coach;
pub mod competition_editor;
pub mod competition_mode;
pub mod contracts;
pub mod edit_fields;
pub mod editor;
pub mod fields;
pub mod formation_editor;
pub mod gameplan;
pub mod hub;
pub mod kits;
pub mod legend;
pub mod lineup;
pub mod main_menu;
pub mod match_mode;
pub mod modes;
pub mod multiplayer;
pub mod national;
pub mod party;
pub mod picker;
pub mod playbook;
pub mod prematch;
pub mod profile;
pub mod save;
pub mod scenarios;
pub mod scoreboard;
pub mod screen;
pub mod setpiece;
pub mod settings;
pub mod strategy;
pub mod subs;
pub mod text;
pub mod training;
pub mod transfers;
pub mod view;

pub use academy::{
    difficulty_key, drill_key, stars_ascii, AcademyField, AcademyResult, AcademySetup,
    ACADEMY_DURATIONS,
};
pub use awards::{
    league_awards, league_scorers, legend_awards, season_seed, AwardWinner, LegendAwards,
    SeasonAwards,
};
pub use career::{
    board_award, board_objectives, board_reaction, careers_dir, evaluate_objective,
    initial_contracts, player_value, signing_cost, BoardAward, BoardObjective, BoardReview, Career,
    CareerMatch, CareerRecords, CareerSave, CareerSeasonSummary, CareerTrophy, JobOffer,
    MarketEntry, CAREER_MARKET_LIMIT, CAREER_MIN_SQUAD, CAREER_SAVE_SUBDIR,
};
pub use career_events::{
    adjust_board_confidence, board_confidence_for_result, board_confidence_for_review,
    board_confidence_label, developable, developable_players, generate_national_offers,
    individual_gain, individual_injury_risk, talk_effect, talk_text, CoachingStaff,
    IndividualFocus, IndividualPlan, IndividualTrainingBook, MatchMood, NationalOffer,
    StaffAttributes, TalkEffect, TalkOutcome, TalkVenue, TeamTalkTone, TrainingEffect,
    TrainingFocus, TrainingIntensity, BOARD_CONFIDENCE_MAX, BOARD_CONFIDENCE_MIN,
    BOARD_CONFIDENCE_START, INDIVIDUAL_FOCUSES, INDIVIDUAL_PLAN_WEEKS,
    INDIVIDUAL_TRAINING_SLOTS, NATIONAL_OFFER_LIMIT, NATIONAL_OFFER_MIN_REPUTATION,
    TEAM_TALK_TONES, TRAINING_FOCUSES, TRAINING_INTENSITIES,
};
pub use coach::{
    attach_coach, attach_coach_to_opponents, closest_preset, coach_change_text,
    coach_status_line, CoachChange, CoachMode, CoachSettings, CoachSetup, CoachWatcher,
};
pub use competition_editor::{team_options, CustomCompetitionDraft, CustomField, CUSTOM_FIELDS};
pub use competition_mode::{play_competition, snake_groups, CompetitionOutcome};
pub use contracts::{
    availability_penalty, player_wage, renewal_wage, Contract, ContractBook, Injury, InjuryKind,
    SquadStatus,
};
pub use edit_fields::{
    apply_attribute, attribute_current, CompetitionField, CompetitionRuleField, PlayerField,
    TeamField, COMPETITION_FIELDS, COMPETITION_RULE_FIELDS, PLAYER_FIELDS, TEAM_FIELDS,
};
pub use editor::{
    competition_kind_options, competition_kinds, foot_from_index, foot_index, foot_options,
    parse_color, position_options, AttributeKind, Editor, ATTRIBUTES, POSITIONS,
};
pub use fields::{parse_bool, parse_choice, parse_integer, require_text, ValueKind};
pub use formation_editor::{
    FormationEditor, FormationEditorLayout, FormationHit, FormationInput, FormationOutcome,
};
pub use gameplan::{
    GamePlanBook, GamePlanLayout, GamePlanState, PlanHit, PlanInput, PlanMenu, PlanOutcome,
    PlanField, PlanPlayer, PlanRow, RoleField, SavedGamePlan, GAMEPLAN_FILE, GAMEPLAN_HEADER,
};
pub use hub::{
    cards_from_menu, hint_for_action, hint_for_command, hint_for_screen, kind_for_action,
    kind_for_command, kind_for_screen, CardGrid, CardKind, FocusTrail, MenuCard, MenuTransition,
    Rect,
};
pub use kits::{
    alternate_color, color_distance, colors_clash, delta_e2000, delta_e76, select_match_kits,
    select_match_kits_with, KitChoice, KitPriority, KitSource, Lab, MatchKits, Rgb, TeamKit,
    TeamSide, ALTERNATE_COUNT, CLASH_THRESHOLD, DEFAULT_KIT_PRIORITY, SAFETY_COLORS,
};
pub use legend::{
    legends_dir, LegendCareer, LegendField, LegendMatch, LegendPlayer, LegendSeasonRecord,
    LegendSetup, LegendStats, LegendSummary, NationalCallup, NationalCareer, TransferOffer,
    LEGEND_FIELDS, LEGEND_FORCED_RETIRE_AGE, LEGEND_MARKET_LIMIT, LEGEND_RETIRE_AGE,
    LEGEND_SAVE_SUBDIR,
};
pub use main_menu::{
    featured_team, footer_groups, shortcut_label, status_lines, world_headline, ControlProfile,
    Device, HintGroup, MainMenuLayout, ScreenInfo, StatusLine, StatusTone,
};
pub use lineup::{
    formation_of, player_by_number, position_fit, positions_label, squad_players, Lineup,
    LineupBook, LINEUP_FILE, LINEUP_SUBDIR, STARTERS,
};
pub use match_mode::{
    shootout, simulate_match, simulate_match_with_format, simulate_match_with_penalties,
    team_strength, MatchReport,
};
pub use modes::{
    bracket_lines, DraftMode, LadderMode, LocalMode, DRAFT_BUDGET_STEPS, DRAFT_FILE,
    DRAFT_SHORTLIST, LADDER_FILE, LOCAL_FILE,
};
pub use multiplayer::{
    slot_color, slot_label, KeyboardBlock, MatchMode, MultiplayerSetup, Seat, SlotDevice,
    GAMEPAD_SLOTS, MAX_GAMEPADS,
};
pub use national::{
    available_players, best_callup, callup_lines, confirm_callup, eligible_lines,
    eligible_players, ensure_ai_callups, ensure_callup, grouped_callup, hub_lines, line_quotas,
    prune_lineup, prune_world_lineups, remove_callup, suggested_captain, window_lines,
    CallupLine, InjectedResult, NationalRecord, CALLUP_SHAPE,
};
pub use playbook::{
    assignment_contexts, pitch_tokens, role_spot, trigger_label, trigger_play, AssignmentContext,
    PitchToken, PlayField, PlaybookBook, PlaybookEditor, PlaybookHit, PlaybookHud, PlaybookInput,
    PlaybookLayout, PlaybookOutcome, PlaybookPage, PlaybookPlayer, PlaybookRow, SavedPlaybook,
    MAX_EDITOR_PLAYS, PLAYBOOK_FILE, PLAYBOOK_HEADER, PLAY_NAME_MAX, TRIGGER_KEYS,
};
pub use picker::{
    country_entries, division_entries, scope_teams, team_division, team_groups, CountryEntry,
    DivisionEntry, PickerFilter, PickerScope, PickerSort, PickerStage, TeamGroup, TeamPickerPath,
};
pub use save::{
    delete_save, is_reserved_save_name, list_saves, list_world_saves, load_world, save_world,
    saves_dir, SaveSlot, DEFAULT_SAVE_DIR, RESERVED_SAVE_NAMES, RESERVED_SAVE_PREFIXES,
};
pub use prematch::{
    apply_match_plans, apply_plan, assign_rival_plan, estimate_pressure, plan_for,
    pressure_label, preview_lines, rival_plan, PlanSource, TacticalBrief,
};
pub use profile::{
    activity_label, activity_thresholds, AcademyRecord, ActivityProgress, DrillRecord,
    LadderRecord, LocalProfile, Medal, ProfileStats, ScenarioRecord, SeriesRecord, ACTIVITIES,
    ACTIVITY_CAREER, ACTIVITY_CHALLENGES, ACTIVITY_COMPETITION, ACTIVITY_FRIENDLY,
    ACTIVITY_LEGEND, ACTIVITY_TRAINING, PROFILE_FILE,
};
pub use party::{
    random_teams, PartyGame, PartyRule, PartyRules, PartyState, PartyUpdate, FIRST_TO_OPTIONS,
    SERIES_FORMATS,
};
pub use scenarios::{
    star_criteria, ScenarioBrowser, ScenarioCard, ScenarioEntry, ScenarioMatch, SCENARIO_CATALOG,
};
pub use scoreboard::{match_names, unique_short_names, SCOREBOARD_NAME_MAX};
pub use screen::{
    Action, AppState, Command, MenuItem, Message, Mode, Outcome, PickTarget, Prompt, PromptTarget,
    Screen, ALL_SCREENS,
};
pub use setpiece::{
    decision_seconds, dive_label, keeper_axis, kind_label, layout as set_piece_layout,
    penalty_aim, penalty_result, power_from_hold, power_label, score_change, screen_lateral,
    step_direction, step_lateral, timer_fraction, timer_label, world_lateral, zone_for_lateral,
    zone_label,
    PenaltyResultKind, SetPieceHit, SetPieceHud, SetPieceLayout, AIM_SPEED, DIVE_SPEED,
    LATERAL_SPEED, POWER_FULL_SECONDS, POWER_MIN,
};
pub use settings::{difficulties, difficulty_options, SettingsField, SETTINGS_FIELDS};
pub use strategy::{StrategyHit, StrategyLayout, StrategyTab};
pub use subs::{
    evaluate, fit_score, row_text, SubsHit, SubsLayout, SubsPlayer, SubsRect, SubsVerdict,
};
pub use text::{
    bar, divider, header, ordinal, pad_right, table_lines, team_name, team_short, wrap,
};
pub use training::{
    attempt_lines, TrainingAttempt, TrainingDrill, TrainingSession, TRAINING_DRILLS,
};
pub use transfers::{
    ai_free_agent_round, ai_release_surplus, ai_transfer_round, asking_price,
    generate_incoming_offers, negotiate_contract, negotiate_fee, performance_index,
    ContractDemand, ContractOffer, FeeReply, FinanceLedger, LoanDeal, NegotiationReply,
    OfferKind, OfferStatus, PendingRenewal, PendingTransfer, TransferMarket,
    TransferOffer as MarketOffer, TransferWindow, AI_SQUAD_TARGET_MAX, AI_SQUAD_TARGET_MIN,
    LOAN_FEE_PERCENT, LOAN_WAGE_SHARE, MAX_AI_DEALS, MAX_FREE_AGENT_DEALS,
    MAX_FREE_AGENT_SIGNINGS_PER_CLUB, MAX_INCOMING_OFFERS, MAX_NEGOTIATION_ROUNDS,
    MAX_RELEASES, MAX_RELEASES_PER_CLUB, MAX_SQUAD_TARGET, WINDOW_EDGE_ROUNDS,
};
pub use view::{build as build_view, PromptView, ScreenView};
