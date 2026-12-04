//! Offline decision practice. Patch-derived mechanics are distinguished from authored fight fixtures.
//! Data sources and scope are documented in docs/duel-mechanics.md.
use crate::duel_opening::{opening, Readiness};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

pub const PATCH: &str = "7.42a";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Matchup {
    NyxLina,
    JuggernautLina,
    AxeSniper,
}

impl Matchup {
    pub const ALL: [Self; 3] = [Self::NyxLina, Self::JuggernautLina, Self::AxeSniper];
    pub fn label(self) -> &'static str {
        match self {
            Self::NyxLina => "Nyx Assassin vs Lina",
            Self::JuggernautLina => "Juggernaut vs Lina",
            Self::AxeSniper => "Axe vs Sniper",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Fight,
    Trade,
    Back,
}
impl Action {
    pub const ALL: [Self; 3] = [Self::Fight, Self::Trade, Self::Back];
    pub fn label(self) -> &'static str {
        match self {
            Self::Fight => "Fight",
            Self::Trade => "Take a short trade",
            Self::Back => "Back",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Position {
    Close,
    Lane,
    Far,
}
impl Position {
    pub const ALL: [Self; 3] = [Self::Close, Self::Lane, Self::Far];
    pub fn label(self) -> &'static str {
        match self {
            Self::Close => "Close",
            Self::Lane => "Lane",
            Self::Far => "Far",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drill {
    pub matchup: Matchup,
    pub seed: u32,
    pub level: u8,
    pub enemy_level: u8,
    pub skill_rank: u8,
    pub hp: u16,
    pub enemy_hp: u16,
    pub mana: u16,
    pub position: Position,
    pub distance: u16,
    pub has_item: bool,
    pub item_ready: bool,
    pub item_charges: u8,
    pub item_lockout_ms: u16,
    pub spell_ready: bool,
    pub incoming_spell: bool,
    pub nearby_creeps: u8,
    pub enemy_visible: bool,
    pub enemy_item_known: bool,
    pub enemy_item_ready: Option<bool>,
}

impl Drill {
    pub fn hero(&self) -> &'static str {
        match self.matchup {
            Matchup::NyxLina => "Nyx Assassin",
            Matchup::JuggernautLina => "Juggernaut",
            Matchup::AxeSniper => "Axe",
        }
    }
    pub fn enemy(&self) -> &'static str {
        match self.matchup {
            Matchup::NyxLina | Matchup::JuggernautLina => "Lina",
            Matchup::AxeSniper => "Sniper",
        }
    }
    pub fn item_name(&self) -> &'static str {
        match self.matchup {
            Matchup::NyxLina => "Magic Wand",
            Matchup::JuggernautLina => "Phase Boots",
            Matchup::AxeSniper => "Blink Dagger",
        }
    }
    pub fn spell_name(&self) -> &'static str {
        match self.matchup {
            Matchup::NyxLina => "Spiked Carapace",
            Matchup::JuggernautLina => "Omnislash",
            Matchup::AxeSniper => "Berserker's Call",
        }
    }
    pub fn set_position(&mut self, position: Position) {
        self.position = position;
        self.distance = match position {
            Position::Close => 145,
            Position::Lane => 425,
            Position::Far => 900,
        };
    }
    fn has_evidence(&self) -> bool {
        self.enemy_visible && self.enemy_item_known && self.enemy_item_ready.is_some()
    }
}

/// Mana at the actual learned rank, not at hero level.
pub fn skill_mana(matchup: Matchup, rank: u8) -> Option<u16> {
    let costs: &[u16] = match matchup {
        Matchup::NyxLina => &[40, 40, 40, 40],
        Matchup::JuggernautLina => &[200, 275, 350],
        Matchup::AxeSniper => &[90, 100, 110, 120],
    };
    costs.get(usize::from(rank.checked_sub(1)?)).copied()
}
pub fn blink_available(owned: bool, usable: bool, lockout_ms: u16) -> bool {
    owned && usable && lockout_ms == 0
}

fn noise(seed: u32, salt: u32) -> u32 {
    let mut x = seed
        .wrapping_mul(0x85ebca6b)
        .wrapping_add(salt.wrapping_mul(0x9e3779b9));
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
    x ^ (x >> 16)
}

/// Seeds 0 and 1 differ on exactly one decisive mechanic. The rest mix observations independently.
pub fn drill(matchup: Matchup, seed: u32) -> Drill {
    let mut d = Drill {
        matchup,
        seed,
        level: 10,
        enemy_level: 10,
        skill_rank: 1,
        hp: 780,
        enemy_hp: 315,
        mana: 300,
        position: Position::Lane,
        distance: 425,
        has_item: true,
        item_ready: true,
        item_charges: 4,
        item_lockout_ms: 0,
        spell_ready: true,
        incoming_spell: true,
        nearby_creeps: 0,
        enemy_visible: true,
        enemy_item_known: true,
        enemy_item_ready: Some(false),
    };
    match matchup {
        Matchup::NyxLina => {
            d.enemy_hp = 740;
            d.spell_ready = seed != 1;
        }
        Matchup::JuggernautLina => {
            if seed == 1 {
                d.nearby_creeps = 4;
            }
        }
        Matchup::AxeSniper => {
            d.set_position(Position::Far);
            d.enemy_hp = 215;
            if seed == 1 {
                d.item_lockout_ms = 3000;
            }
        }
    }
    if seed > 1 {
        let n = |i| noise(seed, i);
        d.level = 6 + (n(1) % 13) as u8;
        d.enemy_level = 6 + (n(2) % 13) as u8;
        let max_rank = if matchup == Matchup::JuggernautLina {
            if d.level >= 18 {
                3
            } else if d.level >= 12 {
                2
            } else {
                1
            }
        } else {
            4
        };
        d.skill_rank = 1 + (n(15) % max_rank) as u8;
        d.hp = 180 + (n(3) % 1100) as u16;
        d.enemy_hp = 150 + (n(4) % 920) as u16;
        d.mana = 25 + (n(5) % 420) as u16;
        d.distance = 100 + (n(6) % 1500) as u16;
        d.position = if d.distance <= 315 {
            Position::Close
        } else if d.distance <= 670 {
            Position::Lane
        } else {
            Position::Far
        };
        d.has_item = n(7) % 5 != 0;
        d.item_ready = n(8) % 6 != 0;
        d.item_lockout_ms = if matchup == Matchup::AxeSniper && n(9) % 4 == 0 {
            3000
        } else {
            0
        };
        d.spell_ready = n(10) % 4 != 0;
        d.nearby_creeps = (n(11) % 5) as u8;
        d.incoming_spell = n(12) % 3 != 0;
        d.enemy_item_ready = Some(n(13) % 6 == 0);
        d.item_charges = (n(14) % 12) as u8;
    }
    d
}

#[derive(Clone, Debug)]
pub struct Event {
    pub ms: u32,
    pub hp: u16,
    pub enemy_hp: u16,
    pub distance: u16,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct Outcome {
    pub events: Vec<Event>,
    pub hp: u16,
    pub enemy_hp: u16,
    pub distance: u16,
    pub summary: String,
    pub decisive: usize,
    pub success: bool,
}

/// Authored example post-mitigation right-click damage. Levels change the drill loadout.
/// This deliberately does not derive a real hero's damage from bare level alone.
fn own_hit(d: &Drill) -> u16 {
    match d.matchup {
        Matchup::NyxLina => 49 + 2 * u16::from(d.level),
        Matchup::JuggernautLina => 53 + 2 * u16::from(d.level) + if d.has_item { 11 } else { 0 },
        Matchup::AxeSniper => 57 + 2 * u16::from(d.level),
    }
}
fn foe_hit(d: &Drill) -> u16 {
    47 + 3 * u16::from(d.enemy_level)
}

#[derive(Clone, Copy)]
struct State {
    hp: u16,
    foe: u16,
    dist: u16,
}
struct Exchange {
    s: State,
    events: Vec<Event>,
    trace: bool,
    decisive: usize,
    moment: bool,
}
impl Exchange {
    fn note(&mut self, ms: u32, text: &'static str, decisive: bool) {
        if !self.trace {
            return;
        }
        if decisive && !self.moment {
            self.decisive = self.events.len();
            self.moment = true;
        }
        self.events.push(Event {
            ms,
            hp: self.s.hp,
            enemy_hp: self.s.foe,
            distance: self.s.dist,
            text: text.into(),
        });
    }
}

fn mana_with_wand(d: &Drill) -> u16 {
    if d.matchup == Matchup::NyxLina && d.has_item && d.item_ready {
        d.mana
            .saturating_add(15 * u16::from(d.item_charges.min(20)))
    } else {
        d.mana
    }
}
fn castable(d: &Drill) -> bool {
    d.spell_ready
        && skill_mana(d.matchup, d.skill_rank).is_some_and(|cost| mana_with_wand(d) >= cost)
}

// The launch lane and opponent response are fixed per seed, allowing an honest retry.
// variant 0 is the displayed exchange; other variants test plausible enemy reactions.
fn exchange(d: &Drill, action: Action, variant: u32, trace: bool) -> Exchange {
    let mut e = Exchange {
        s: State {
            hp: d.hp,
            foe: d.enemy_hp,
            dist: d.distance,
        },
        events: vec![],
        trace,
        decisive: 0,
        moment: false,
    };
    e.note(0, "Both heroes are visible at the decision point.", false);
    let hit = own_hit(d);
    let enemy_hit = foe_hit(d);
    let threat = 185 * 75 / 100; // rank-three Dragon Slave, fixture 25% resistance
    let wand = d.matchup == Matchup::NyxLina && d.has_item && d.item_ready && d.item_charges > 0;
    if wand && d.mana < 40 && d.spell_ready && mana_with_wand(d) >= 40 && action != Action::Back {
        e.s.hp =
            e.s.hp
                .saturating_add(15 * u16::from(d.item_charges.min(20)));
        e.note(
            30,
            "Wand charges supply the missing mana before the cast.",
            false,
        );
    }
    let mut cc_to = 0u32;
    let mut flee_at = match action {
        Action::Back => 0,
        Action::Trade => 1250,
        Action::Fight => 6000,
    };
    let mut last_ms;
    let mut escape_used = false;
    match d.matchup {
        Matchup::NyxLina => {
            // Wave is already launched down this lane. Use initial range for projectile travel time.
            let impact = 80 + u32::from(d.distance) * 1000 / 1200;
            let wave = d.incoming_spell && d.distance <= 1225;
            if wave && castable(d) && action != Action::Back {
                e.note(
                    70,
                    "Spiked Carapace activates before the wave arrives.",
                    false,
                );
                e.s.foe =
                    e.s.foe
                        .saturating_sub((u32::from(threat) * 140 * 75 / 10000) as u16);
                e.note(impact,"Carapace negates Dragon Slave and stuns Lina. The reflected hit is reduced by her resistance.",true);
                cc_to = impact + [700, 1000, 1300, 1600][usize::from(d.skill_rank - 1)];
                last_ms = impact;
            } else if wave {
                // The backed-out diagonal evades only with enough flight time to clear the wave width.
                let dodges = action == Action::Back && impact >= 760;
                if !dodges {
                    e.s.hp = e.s.hp.saturating_sub(threat);
                }
                e.note(
                    impact,
                    if dodges {
                        "A sideways retreat clears the incoming wave."
                    } else {
                        "Dragon Slave connects before Nyx clears its path."
                    },
                    true,
                );
                last_ms = impact;
            } else {
                e.note(
                    80,
                    "No incoming wave can trigger Carapace in this opening.",
                    true,
                );
                last_ms = 80;
            }
        }
        Matchup::JuggernautLina => {
            if action == Action::Fight
                && castable(d)
                && d.distance <= 450
                && d.enemy_item_ready == Some(true)
                && variant == 2
            {
                e.s.dist = e.s.dist.saturating_add(600);
                e.note(120,"Lina immediately uses Force Staff and leaves the approach before Juggernaut commits.",true);
                escape_used = true;
                last_ms = 300;
            } else if action == Action::Fight && castable(d) && d.distance <= 450 {
                e.note(300, "Omnislash starts on Lina after the cast point.", false);
                let duration = [3000, 3250, 3500][usize::from(d.skill_rank - 1)];
                let attacks = 5 + u32::from(d.skill_rank); // explicitly assumed attack-speed loadout in this drill
                let pool = u32::from(d.nearby_creeps) + 1;
                for i in 0..attacks {
                    if e.s.foe == 0 {
                        break;
                    }
                    let on_hero = i == 0 || noise(d.seed.wrapping_add(variant * 19), i) % pool == 0;
                    if on_hero {
                        e.s.foe =
                            e.s.foe
                                .saturating_sub(hit + 18 + 4 * u16::from(d.skill_rank));
                    }
                    e.s.dist = 145;
                    last_ms = 300 + i * duration / attacks;
                    e.note(last_ms,if on_hero {"An Omnislash strike lands on Lina."} else {"Omnislash jumps to a nearby creep. Lina takes no damage from this strike."}, if d.nearby_creeps==0 {i==1} else {!on_hero});
                }
                last_ms = 300 + duration;
                if e.s.foe > 0 {
                    e.note(
                        last_ms,
                        "Omnislash ends. Lina can answer the commitment.",
                        false,
                    );
                }
            } else {
                e.note(
                    300,
                    if action == Action::Back {
                        "Juggernaut holds Omnislash and creates space."
                    } else if action == Action::Trade {
                        "Juggernaut keeps Omnislash for an isolated target."
                    } else {
                        "No Omnislash opens from the current range, mana or cooldown."
                    },
                    true,
                );
                last_ms = 300;
            }
        }
        Matchup::AxeSniper => {
            let blink = blink_available(d.has_item, d.item_ready, d.item_lockout_ms);
            if action != Action::Back
                && castable(d)
                && (d.distance <= 315 || (blink && d.distance <= 1515))
            {
                if d.distance > 315 {
                    e.s.dist = d.distance.saturating_sub(1200).max(60);
                    e.note(
                        80,
                        "Axe blinks toward Sniper, putting him inside Call range.",
                        false,
                    );
                }
                last_ms = 380;
                cc_to = last_ms + [2100, 2400, 2700, 3000][usize::from(d.skill_rank - 1)];
                e.note(
                    last_ms,
                    "Berserker's Call catches Sniper. Axe can hit while Sniper is taunted.",
                    true,
                );
            } else {
                e.note(
                    80,
                    if action == Action::Back {
                        "Axe gives up the approach and leaves Sniper's lane."
                    } else if d.item_lockout_ms > 0 {
                        "Recent hero damage disables Blink. Axe must cross the gap on foot."
                    } else {
                        "Axe cannot catch Sniper with Call from this position."
                    },
                    true,
                );
                last_ms = 80;
            }
        }
    }
    if action == Action::Trade && d.matchup == Matchup::AxeSniper && cc_to > 0 {
        flee_at = cc_to;
    }
    let mut foe_next = last_ms + 350;
    let mut own_next = last_ms + 180;
    let escape = d.enemy_item_ready == Some(true);
    let range = if d.matchup == Matchup::AxeSniper {
        790
    } else {
        670
    }; // Sniper has rank-two Take Aim
    for ms in (last_ms + 250..=last_ms + 4500).step_by(250) {
        if e.s.hp == 0 || e.s.foe == 0 {
            break;
        }
        let retreat = ms >= flee_at;
        let enemy_controlled = ms < cc_to;
        // Reaction variant 1 holds ground; variant 2 kites earlier. Same opponent policy for all choices.
        let kites = !enemy_controlled && (variant == 2 || (variant == 0 && ms > last_ms + 750));
        let foe_step = if kites { 48 } else { 0 };
        let own_step =
            if d.matchup == Matchup::JuggernautLina && d.has_item && d.item_ready && ms < 3000 {
                98
            } else {
                78
            };
        e.s.dist = if retreat {
            e.s.dist.saturating_add(own_step)
        } else {
            e.s.dist
                .saturating_add(foe_step)
                .saturating_sub(own_step)
                .max(60)
        };
        if !retreat && !enemy_controlled && escape && !escape_used && e.s.dist <= 425 {
            e.s.dist = e.s.dist.saturating_add(600);
            escape_used = true;
            e.note(ms, "The enemy uses Force Staff to create separation.", true);
        }
        if !retreat && e.s.dist <= 150 && ms >= own_next {
            e.s.foe = e.s.foe.saturating_sub(hit);
            own_next = ms + 1250;
            e.note(ms, "Your attack connects in melee range.", false);
            if e.s.foe == 0 {
                break;
            }
        }
        if e.s.dist <= range && ms >= foe_next {
            let taken = if d.matchup == Matchup::AxeSniper && enemy_controlled {
                enemy_hit * 2 / 3
            } else {
                enemy_hit
            };
            if !enemy_controlled || d.matchup == Matchup::AxeSniper {
                e.s.hp = e.s.hp.saturating_sub(taken);
                foe_next = ms + 1100;
                e.note(
                    ms,
                    if enemy_controlled {
                        "The taunted Sniper hits Axe's bonus armor."
                    } else {
                        "The enemy lands a ranged attack."
                    },
                    false,
                );
            }
        }
    }
    e.note(
        last_ms + 4500,
        "The exchange ends. Compare health and separation.",
        false,
    );
    e
}

#[derive(Clone, Copy)]
struct ResultWindow {
    value: f32,
    worst: f32,
    kills: usize,
    deaths: usize,
}
fn utility(d: &Drill, s: State, action: Action) -> f32 {
    // Learn the value of a completed kill, a favorable short trade, and an escape.
    // Full-health targets cost more attacks; absolute chip and lost HP both count.
    let dealt = f32::from(d.enemy_hp.saturating_sub(s.foe));
    let lost = f32::from(d.hp.saturating_sub(s.hp));
    let kill = if s.foe == 0 { 550. } else { 0. };
    let death = if s.hp == 0 { 1000. } else { 0. };
    let overstay = if action == Action::Fight && s.foe != 0 && s.dist < 700 {
        120.
    } else {
        0.
    };
    dealt - 1.25 * lost + kill - death - overstay
}

fn window(d: &Drill, a: Action) -> ResultWindow {
    let mut r = ResultWindow {
        value: 0.,
        worst: f32::INFINITY,
        kills: 0,
        deaths: 0,
    };
    for variant in 0..3 {
        let state = exchange(d, a, variant, false).s;
        let score = utility(d, state, a);
        r.value += score / 3.;
        r.worst = r.worst.min(score);
        r.kills += usize::from(state.foe == 0);
        r.deaths += usize::from(state.hp == 0);
    }
    r
}
fn eligible(d: &Drill) -> crate::duel_opening::Opening {
    let readiness = |yes| {
        if yes {
            Readiness::Ready
        } else {
            Readiness::Unavailable
        }
    };
    opening(
        d.matchup,
        readiness(castable(d)),
        readiness(blink_available(d.has_item, d.item_ready, d.item_lockout_ms)),
        Some(d.nearby_creeps > 0),
        Some(d.incoming_spell && d.distance <= 1225),
        Some(match d.matchup {
            Matchup::AxeSniper => d.distance <= 1515,
            Matchup::JuggernautLina => d.distance <= 450,
            Matchup::NyxLina => d.distance <= 1225,
        }),
        Some(d.distance <= 315),
    )
}

/// A small inverse-distance regressor trained once on generated exchanges for each matchup.
/// Training sees full outcomes on three opponent policies; inference gets only an observed position.
const TRAIN_START: u32 = 10_000;
const TRAIN_LEN: u32 = 384;
type Features = [f32; 10];
struct Example {
    x: Features,
    values: [f32; 3],
}
fn features(d: &Drill) -> Features {
    let b = |v| if v { 1. } else { 0. };
    [
        f32::from(d.hp) / 800.,
        f32::from(d.enemy_hp) / 650.,
        f32::from(d.distance) / 800.,
        b(castable(d)) * 1.6,
        b(eligible(d).block_commit) * 1.8,
        f32::from(d.nearby_creeps.min(4)) * b(d.matchup == Matchup::JuggernautLina) * 0.3,
        b(d.incoming_spell && d.matchup == Matchup::NyxLina),
        b(d.enemy_item_ready == Some(true)),
        f32::from(d.skill_rank) / 3.,
        (f32::from(d.level) - f32::from(d.enemy_level)) / 8.,
    ]
}
struct Model {
    groups: [Vec<Example>; 3],
}
const MODEL_BYTES: &[u8] = include_bytes!("../assets/duel-model.bin");
const HEADER: &[u8] = b"DTLduel:7.42a:v1\n";
fn fitted_bytes() -> Vec<u8> {
    let mut data = HEADER.to_vec();
    for m in Matchup::ALL {
        for seed in TRAIN_START..TRAIN_START + TRAIN_LEN {
            let d = drill(m, seed);
            for x in features(&d)
                .into_iter()
                .chain(Action::ALL.map(|a| window(&d, a).value))
            {
                data.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
    data
}
fn decode(bytes: &[u8]) -> Option<Model> {
    let body = bytes.strip_prefix(HEADER)?;
    if body.len() != Matchup::ALL.len() * TRAIN_LEN as usize * 13 * 4 {
        return None;
    }
    let mut values = body
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let groups = std::array::from_fn(|_| {
        (0..TRAIN_LEN)
            .map(|_| Example {
                x: std::array::from_fn(|_| values.next().unwrap()),
                values: std::array::from_fn(|_| values.next().unwrap()),
            })
            .collect::<Vec<_>>()
    });
    if groups
        .iter()
        .flatten()
        .any(|ex| ex.x.iter().chain(&ex.values).any(|v| !v.is_finite()))
    {
        return None;
    }
    Some(Model { groups })
}
fn model() -> Option<&'static Model> {
    static MODEL: OnceLock<Option<Model>> = OnceLock::new();
    MODEL.get_or_init(|| decode(MODEL_BYTES)).as_ref()
}
impl Model {
    fn predictions(&self, d: &Drill) -> [f32; 3] {
        let x = features(d);
        let mut near = [(f32::INFINITY, [0.; 3]); 5];
        for ex in &self.groups[d.matchup as usize] {
            let dist = x
                .iter()
                .zip(&ex.x)
                .map(|(a, b)| (a - b) * (a - b))
                .sum::<f32>();
            if dist < near[4].0 {
                near[4] = (dist, ex.values);
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
        }
        let mut out = [0.; 3];
        let mut sum = 0.;
        for (dist, ys) in near {
            let w = 1. / (0.025 + dist);
            sum += w;
            for (v, y) in out.iter_mut().zip(ys) {
                *v += w * y;
            }
        }
        out.map(|v| v / sum)
    }
}

#[derive(Debug, Clone)]
pub struct Verdict {
    pub best: Option<Action>,
    pub label: &'static str,
    pub reason: String,
    pub counter: String,
    pub purchase: String,
    pub voice: &'static str,
}
impl Verdict {
    pub fn label(&self) -> &'static str {
        self.label
    }
}
const VOICES: [[&str; 3]; 3] = [
    [
        "Nyx, turn on Lina after Carapace.",
        "Nyx, Carapace the wave. Short trade, then out.",
        "Nyx, back. Leave Lina's wave.",
    ],
    [
        "Jugg, Lina is alone. Omni now.",
        "Jugg, wait for Lina to leave the creeps.",
        "Jugg, back. Hold Omni.",
    ],
    [
        "Axe, close on Sniper and Call.",
        "Axe, Call for a short trade, then out.",
        "Axe, back. Do not chase Sniper.",
    ],
];
const UNCERTAIN: &str = "Too close to call. Check the missing detail.";
pub fn voice_lines() -> Vec<String> {
    VOICES
        .iter()
        .flatten()
        .copied()
        .chain([UNCERTAIN])
        .map(str::to_owned)
        .collect()
}
fn advice(d: &Drill) -> (&'static str, &'static str) {
    match d.matchup {
        Matchup::NyxLina=>("Time Carapace before Lina's wave hits. Exit during the stun.",
            "Consider Magic Wand if stored charges would fund Carapace. Buying an empty Wand gives no instant charges."),
        Matchup::JuggernautLina=>("Let Lina leave nearby enemy creeps before committing Omnislash.",
            "Consider Phase Boots to reposition for an isolated target. Phase does not remove other slash targets."),
        Matchup::AxeSniper=>("Catch Sniper inside Call range. At long range, break line of fire before trying Blink.",
            "Consider Blink Dagger for access to Sniper. Recent hero damage can disable it when you need it."),
    }
}
pub fn assess(d: &Drill) -> Verdict {
    let (counter, purchase) = advice(d);
    let unknown = if !d.enemy_visible {
        Some("Enemy position and current health are unobserved.")
    } else if !d.enemy_item_known || d.enemy_item_ready.is_none() {
        Some("The enemy's escape-item readiness is unconfirmed.")
    } else if d.hp == 0 || d.enemy_hp == 0 {
        Some("Both heroes must be alive to start this duel.")
    } else {
        None
    };
    if let Some(why) = unknown {
        return Verdict {
            best: None,
            label: "Too close to call",
            reason: why.into(),
            counter: "Confirm the missing observation before choosing a fight.".into(),
            purchase: "".into(),
            voice: UNCERTAIN,
        };
    }
    let gate = eligible(d);
    let windows = Action::ALL.map(|a| window(d, a));
    let Some(model) = model() else {
        return Verdict {
            best: None,
            label: "Too close to call",
            reason: "The bundled matchup model could not be loaded.".into(),
            counter: String::new(),
            purchase: String::new(),
            voice: UNCERTAIN,
        };
    };
    let priors = model.predictions(d);
    // A learned estimate smooths one seed; exact local rollouts protect high-risk boundaries.
    let scores: [f32; 3] =
        std::array::from_fn(|i| 0.7 * windows[i].value + 0.2 * windows[i].worst + 0.1 * priors[i]);
    let robust = !gate.block_commit && windows[0].kills == 3 && windows[0].deaths == 0;
    let safe_trade = windows[1].deaths == 0 && windows[1].value > windows[2].value + 12.;
    let best = if robust && scores[0] > scores[1].max(scores[2]) {
        Action::Fight
    } else if !matches!(gate.call, crate::duel_opening::OpeningCall::Back)
        && safe_trade
        && scores[1] >= scores[2] - 12.
    {
        Action::Trade
    } else {
        Action::Back
    };
    let conditional = best == Action::Trade
        || (best == Action::Back
            && d.matchup == Matchup::JuggernautLina
            && d.spell_ready
            && castable(d)
            && d.nearby_creeps > 0
            && d.hp > foe_hit(d) * 2);
    let close = !gate.block_commit
        && !robust
        && !safe_trade
        && windows[0].kills > 0
        && windows[0].deaths == 0
        && (scores[0] - scores[2]).abs() < 80.;
    if close {
        return Verdict {
            best: None,
            label: "Too close to call",
            reason: "The outcome changes with the enemy's response. Save the commitment.".into(),
            counter: counter.into(),
            purchase: purchase.into(),
            voice: UNCERTAIN,
        };
    }
    let reason = if !castable(d) {
        if !d.spell_ready {
            format!(
                "{} is on cooldown. You lose the opening before it returns.",
                d.spell_name()
            )
        } else {
            format!(
                "{} requires {} mana at this rank.",
                d.spell_name(),
                skill_mana(d.matchup, d.skill_rank).unwrap_or(0)
            )
        }
    } else {
        match d.matchup {
        Matchup::NyxLina if d.incoming_spell && d.distance<=1225=>"Lina's incoming wave can trigger Carapace once. Weigh the stun against her follow-up.".into(),
        Matchup::NyxLina=>"Lina has no wave about to hit you. Carapace cannot start this trade by itself.".into(),
        Matchup::JuggernautLina if d.distance>450=>"Lina starts outside Omnislash's 450 cast range.".into(),
        Matchup::JuggernautLina if d.nearby_creeps>0=>format!("{} nearby creeps can absorb Omnislash jumps.",d.nearby_creeps),
        Matchup::JuggernautLina=>"Lina is the only eligible Omnislash target and is inside cast range.".into(),
        Matchup::AxeSniper if d.distance<=315=>"Sniper starts inside the 315 Call radius. Axe can catch him without spending Blink.".into(),
        Matchup::AxeSniper if d.item_lockout_ms>0=>"Recent hero damage locks Blink. Walking in gives Sniper free attacks.".into(),
        Matchup::AxeSniper if !d.has_item || !d.item_ready=>"Axe has no usable Blink to close this gap.".into(),
        Matchup::AxeSniper if d.distance>1515=>"Even a full Blink falls short of Call radius.".into(),
        Matchup::AxeSniper=>"Ready Blink reaches a landing point inside Call radius.".into(),
    }
    };
    let voice_index = if conditional {
        Action::Trade as usize
    } else {
        best as usize
    };
    let mut why = reason;
    if best == Action::Back && !gate.block_commit {
        why.push_str(" The follow-up does not justify staying.");
    }
    Verdict {
        best: Some(best),
        label: if best == Action::Fight {
            "Fight now"
        } else if conditional {
            "Fight if…"
        } else {
            "Back"
        },
        reason: why,
        counter: counter.into(),
        purchase: purchase.into(),
        voice: VOICES[d.matchup as usize][voice_index],
    }
}

pub fn simulate(d: &Drill, action: Action) -> Outcome {
    if !d.has_evidence() || d.hp == 0 || d.enemy_hp == 0 {
        let text = "Missing or invalid observations. The exchange cannot be graded.".to_owned();
        let ev = Event {
            ms: 0,
            hp: d.hp,
            enemy_hp: if d.enemy_visible { d.enemy_hp } else { 0 },
            distance: if d.enemy_visible { d.distance } else { 0 },
            text: text.clone(),
        };
        return Outcome {
            hp: ev.hp,
            enemy_hp: ev.enemy_hp,
            distance: ev.distance,
            events: vec![ev],
            decisive: 0,
            success: false,
            summary: text,
        };
    }
    let e = exchange(d, action, 0, true);
    let (success, summary) = if e.s.hp == 0 {
        (false, "You fell before the exchange ended.")
    } else if e.s.foe == 0 {
        (true, "You finished the target in this exchange.")
    } else {
        match action {
            Action::Back => (e.s.dist > d.distance, "You broke off the duel."),
            Action::Trade if utility(d, e.s, action) > 0. && e.s.dist >= 315 => {
                (true, "You traded damage and created space.")
            }
            Action::Trade => (false, "The short trade gave up more than it gained."),
            Action::Fight => (false, "The target survived your commitment."),
        }
    };
    Outcome {
        hp: e.s.hp,
        enemy_hp: e.s.foe,
        distance: e.s.dist,
        summary: summary.into(),
        decisive: e.decisive,
        events: e.events,
        success,
    }
}

fn independent_examples() -> Result<usize, String> {
    // These checks use hand-calculated fixtures rather than the ranker's training labels.
    // Level-three Dragon Slave is 185 magical. This exercise gives both units 25% resistance.
    let nyx = drill(Matchup::NyxLina, 0);
    let damage = simulate(&nyx, Action::Trade)
        .events
        .into_iter()
        .find(|e| e.text.contains("negates Dragon Slave"))
        .ok_or("Carapace never reflected the wave")?;
    if damage.hp != nyx.hp || damage.enemy_hp != nyx.enemy_hp - 144 {
        return Err("Carapace reflection failed the hand-calculated 144 damage example".into());
    }
    let unready = drill(Matchup::NyxLina, 1);
    let hit = simulate(&unready, Action::Trade)
        .events
        .into_iter()
        .find(|e| e.text.contains("Dragon Slave connects"))
        .ok_or("Unprotected wave never connected")?;
    if unready.hp - hit.hp != 138 {
        return Err(
            "Unprotected Dragon Slave failed the hand-calculated 138 damage example".into(),
        );
    }
    let jugg = drill(Matchup::JuggernautLina, 0);
    let check_omni = |distance, mana| {
        let d = Drill {
            distance,
            mana,
            ..jugg
        };
        simulate(&d, Action::Fight)
            .events
            .iter()
            .any(|e| e.text.starts_with("Omnislash starts"))
    };
    if !check_omni(450, 200) || check_omni(451, 200) || check_omni(450, 199) {
        return Err("Omnislash range or mana boundary failed".into());
    }
    let axe = drill(Matchup::AxeSniper, 0);
    let check_call = |distance, has_item, item_lockout_ms| {
        let d = Drill {
            distance,
            has_item,
            item_lockout_ms,
            ..axe
        };
        simulate(&d, Action::Fight)
            .events
            .iter()
            .any(|e| e.text.starts_with("Berserker's Call catches"))
    };
    if !check_call(315, false, 0)
        || check_call(316, false, 0)
        || check_call(900, true, 1)
        || !check_call(900, true, 0)
        || !check_call(1515, true, 0)
        || check_call(1516, true, 0)
    {
        return Err("Axe Call, Blink range or damage lockout boundary failed".into());
    }
    for (m, recommendation) in [
        (Matchup::NyxLina, Action::Trade),
        (Matchup::JuggernautLina, Action::Fight),
        (Matchup::AxeSniper, Action::Fight),
    ] {
        if assess(&drill(m, 0)).best != Some(recommendation) {
            return Err(format!(
                "{} first lesson missed its independently authored reference action: {:?}",
                m.label(),
                assess(&drill(m, 0))
            ));
        }
        let b = assess(&drill(m, 1));
        if matches!(b.best, Some(Action::Fight))
            || (m == Matchup::NyxLina || m == Matchup::AxeSniper) && b.best != Some(Action::Back)
        {
            return Err(format!(
                "{} paired changed factor failed: {:?}",
                m.label(),
                b.best
            ));
        }
    }
    Ok(17)
}

/// Deterministic, headless quality check; the 3 policies used during training exclude
/// these starting states. A separate authored oracle checks the mechanical boundaries.
pub fn benchmark() -> Result<String, String> {
    if model().is_none() {
        return Err(
            "Trained matchup data is missing or incompatible; regenerate the offline model.".into(),
        );
    }
    let authored = independent_examples()?;
    let mut total = 0;
    let mut commits = 0;
    let mut unsafe_calls = 0;
    let mut baseline_false = 0;
    let mut oracle_agree = 0;
    let mut abstain = 0;
    for matchup in Matchup::ALL {
        for seed in 42_000..42_096 {
            let mut d = drill(matchup, seed);
            // Exercise withheld distance/HP combinations near actual cast boundaries.
            d.distance = [
                149, 314, 316, 449, 451, 669, 795, 1199, 1201, 1516, 1550, 350,
            ][(seed % 12) as usize];
            let v = assess(&d);
            let rollouts = Action::ALL.map(|a| window(&d, a));
            let gate = eligible(&d);
            let bad = gate.block_commit || rollouts[0].kills < 3 || rollouts[0].deaths > 0;
            baseline_false += usize::from(bad);
            if v.label == "Fight now" {
                commits += 1;
                unsafe_calls += usize::from(bad);
            }
            // Reference policy ranks the worst case, excluding unsafe all-ins and illegal trades.
            let mut candidates = vec![Action::Back];
            if !bad {
                candidates.push(Action::Fight);
            }
            if !matches!(gate.call, crate::duel_opening::OpeningCall::Back)
                && rollouts[1].deaths == 0
            {
                candidates.push(Action::Trade);
            }
            let oracle = *candidates
                .iter()
                .max_by(|a, b| {
                    rollouts[**a as usize]
                        .worst
                        .total_cmp(&rollouts[**b as usize].worst)
                })
                .unwrap();
            if let Some(best) = v.best {
                oracle_agree += usize::from(
                    rollouts[best as usize].worst + 12. >= rollouts[oracle as usize].worst,
                );
            } else {
                abstain += 1;
            }
            total += 1;
        }
    }
    let metrics=format!("Patch {PATCH}. Training: {} simulated positions, 3 actions, 3 opponent responses. Held-out: {total} positions; {oracle_agree}/{total} near the conservative simulator reference, {abstain} abstentions. False Fight now: {unsafe_calls}/{commits} calls; always-fight baseline {baseline_false}/{total}. Independent checks: {authored}.",3*TRAIN_LEN);
    if commits == 0 || unsafe_calls != 0 || oracle_agree * 100 < 80 * total {
        return Err(format!("Matchup quality gate failed. {metrics}"));
    }
    Ok(metrics)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "developer regeneration writes the checked-in offline model asset"]
    fn regenerate_model() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/duel-model.bin");
        std::fs::write(path, fitted_bytes()).unwrap();
    }
    #[test]
    fn bundled_model_is_reproducible() {
        assert_eq!(
            fitted_bytes().as_slice(),
            MODEL_BYTES,
            "regenerate the model from the updated simulation"
        );
    }
    #[test]
    fn independent_mechanics_and_unseen_positions() {
        println!("{}", benchmark().unwrap());
    }
    #[test]
    fn withheld_enemy_details_never_change_advice() {
        for matchup in Matchup::ALL {
            let base = drill(matchup, 0);
            for hidden in [
                Drill {
                    enemy_visible: false,
                    ..base
                },
                Drill {
                    enemy_item_known: false,
                    ..base
                },
                Drill {
                    enemy_item_ready: None,
                    ..base
                },
            ] {
                let x = assess(&hidden);
                let changed = Drill {
                    enemy_hp: 1,
                    enemy_level: 25,
                    distance: 1510,
                    nearby_creeps: 9,
                    ..hidden
                };
                let y = assess(&changed);
                assert_eq!((x.best, x.voice, x.reason), (y.best, y.voice, y.reason));
                assert!(x.best.is_none());
                assert!(!simulate(&changed, Action::Fight).success);
            }
        }
    }
    #[test]
    fn equal_seed_choices_are_reproducible_and_events_are_ordered() {
        for m in Matchup::ALL {
            for seed in 0..30 {
                let d = drill(m, seed);
                for a in Action::ALL {
                    let e = simulate(&d, a);
                    let retry = simulate(&d, a);
                    assert_eq!(
                        (e.hp, e.enemy_hp, e.distance),
                        (retry.hp, retry.enemy_hp, retry.distance)
                    );
                    assert!(e.events.windows(2).all(|pair| pair[1].ms >= pair[0].ms));
                    assert!(e.decisive < e.events.len());
                }
            }
        }
    }
}
