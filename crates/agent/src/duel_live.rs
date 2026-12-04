//! Private, short-lived player sightings. Enemy RS, spectators and the relay
//! have no entry point here. Only a local player can submit an observation.
use crate::{
    config::Config,
    duel::{self, Action, Drill, Matchup, Position},
    duel_opening::{opening, OpeningCall, Readiness},
    team::Mate,
};
use eframe::egui;
use protocol::{PlayerState, GAME_IN_PROGRESS};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::PathBuf,
    time::{Duration, Instant},
};

const SIGHT_TTL: Duration = Duration::from_secs(3);
const OWN_TTL: Duration = Duration::from_secs(2);
const WAVE_TTL: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, Default)]
struct Seen {
    creeps: Option<bool>,
    wave: Option<bool>,
    reach: Option<bool>,
    melee: Option<bool>,
}

#[derive(Default)]
struct ComparisonForm {
    health: String,
    level: String,
    distance: String,
    creeps: String,
    wave: Option<bool>,
    no_escape: bool,
}

#[derive(Clone, Copy)]
struct Comparison {
    hp: u16,
    level: u8,
    distance: u16,
    creeps: u8,
    wave: bool,
}

impl ComparisonForm {
    fn read(&self, matchup: Matchup) -> Option<Comparison> {
        if !self.no_escape {
            return None;
        }
        let hp = self.health.trim().parse().ok()?;
        let level = self.level.trim().parse().ok()?;
        let distance = self.distance.trim().parse().ok()?;
        // Stay in the training envelope. A stronger inventory, health or
        // level outside these scenarios needs a different course.
        if !(150..=1070).contains(&hp)
            || !(6..=18).contains(&level)
            || !(100..=1600).contains(&distance)
        {
            return None;
        }
        let creeps = if matchup == Matchup::JuggernautLina {
            self.creeps.trim().parse().ok()?
        } else {
            0
        };
        if creeps > 4 {
            return None;
        }
        let wave = if matchup == Matchup::NyxLina {
            self.wave?
        } else {
            false
        };
        Some(Comparison {
            hp,
            level,
            distance,
            creeps,
            wave,
        })
    }
}

#[derive(Clone, Copy)]
struct Sighting {
    at: Instant,
    matchup: Matchup,
    seen: Seen,
    comparison: Option<Comparison>,
}

fn matchup(hero: &str) -> Option<Matchup> {
    match hero {
        "nyx_assassin" => Some(Matchup::NyxLina),
        "juggernaut" => Some(Matchup::JuggernautLina),
        "axe" => Some(Matchup::AxeSniper),
        _ => None,
    }
}

fn fresh(me: Option<&Mate>, now: Instant) -> Option<(&PlayerState, Matchup)> {
    let me = me?;
    let st = me.state.as_ref()?;
    if now.saturating_duration_since(me.updated) >= OWN_TTL
        || st.local_duel_tools.as_ref()?.paused
        || st.game_state != GAME_IN_PROGRESS
        || !st.alive
        || st.health == 0
        || !valid_match(&st.match_id)
    {
        return None;
    }
    Some((st, matchup(&st.hero)?))
}

fn valid_match(id: &str) -> bool {
    id.len() <= 20
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|n| n > 0)
}

fn ready(value: Option<bool>) -> Readiness {
    match value {
        Some(true) => Readiness::Ready,
        Some(false) => Readiness::Unavailable,
        None => Readiness::Unknown,
    }
}

fn facts(s: &PlayerState, sight: Sighting) -> (Readiness, Readiness) {
    let tools = s.local_duel_tools.as_ref();
    let spell = if s.silenced || s.hexed || s.stunned {
        Some(false)
    } else {
        tools.and_then(|t| t.spell_ready)
    };
    let blink = if s.hexed || s.stunned {
        Some(false)
    } else if sight.matchup == Matchup::AxeSniper {
        tools.and_then(|t| t.item_ready)
    } else {
        None
    };
    (ready(spell), ready(blink))
}

/// An optional fully specified comparison. No fixture, guessed cooldown or
/// default enemy HP enters the engine. The verdict stays conditional because
/// the practice engine approximates damage even with a visible inventory.
fn compare(s: &PlayerState, m: Matchup, c: Comparison) -> Option<Action> {
    let tools = s.local_duel_tools.as_ref()?;
    let (spell_name, item_names): (&str, &[&str]) = match m {
        Matchup::NyxLina => ("nyx_assassin_spiked_carapace", &["magic_wand"]),
        Matchup::JuggernautLina => ("juggernaut_omni_slash", &["phase_boots"]),
        Matchup::AxeSniper => ("axe_berserkers_call", &["blink"]),
    };
    let ability = s.abilities.iter().find(|a| a.name == spell_name)?;
    let rank = u8::try_from(ability.level).ok()?;
    duel::skill_mana(m, rank)?;
    // The simulation assumes a specific loadout and base resistances. Other
    // equipped stat or damage items move this comparison outside its coverage.
    if s.items
        .iter()
        .any(|i| !item_names.contains(&i.name.as_str()))
        || s.neutral.is_some()
        || s.stunned
        || s.hexed
        || s.silenced
        || s.magic_immune
    {
        return None;
    }
    let item = s
        .items
        .iter()
        .find(|it| item_names.contains(&it.name.as_str()));
    let charges = if m == Matchup::NyxLina && item.is_some() {
        u8::try_from(item?.charges?).ok()?
    } else {
        0
    };
    if !(6..=18).contains(&s.level) || !(180..=1280).contains(&s.health) {
        return None;
    }
    let drill = Drill {
        matchup: m,
        seed: 0,
        level: s.level as u8,
        enemy_level: c.level,
        skill_rank: rank,
        hp: s.health as u16,
        enemy_hp: c.hp,
        mana: u16::try_from(s.mana).ok()?,
        position: if c.distance <= 315 {
            Position::Close
        } else if c.distance <= 670 {
            Position::Lane
        } else {
            Position::Far
        },
        distance: c.distance,
        has_item: item.is_some(),
        item_ready: tools.item_ready? && !s.stunned && !s.hexed,
        item_charges: charges,
        item_lockout_ms: 0,
        spell_ready: tools.spell_ready? && !s.stunned && !s.silenced && !s.hexed,
        incoming_spell: c.wave,
        nearby_creeps: c.creeps,
        enemy_visible: true,
        enemy_item_known: true,
        enemy_item_ready: Some(false),
    };
    duel::assess(&drill).best
}

const MODEL_FIGHT: &str = "The practice matchup favors a fight if their setup holds.";
const MODEL_TRADE: &str = "The practice matchup favors one short trade. Keep an exit.";
const MODEL_BACK: &str = "Back. The practice matchup favors getting out.";

fn decision(st: &PlayerState, sight: Sighting, now: Instant) -> (OpeningCall, &'static str) {
    let (spell, blink) = facts(st, sight);
    let recent_wave = now.saturating_duration_since(sight.at) < WAVE_TTL;
    let seen = sight.seen;
    let o = opening(
        sight.matchup,
        spell,
        blink,
        seen.creeps,
        seen.wave.filter(|_| recent_wave),
        seen.reach,
        seen.melee,
    );
    if !o.block_commit {
        if let Some(c) = sight.comparison.filter(|c| !c.wave || recent_wave) {
            match compare(st, sight.matchup, c) {
                Some(Action::Fight) => return (OpeningCall::Conditional, MODEL_FIGHT),
                Some(Action::Trade) => return (OpeningCall::Conditional, MODEL_TRADE),
                Some(Action::Back) => return (OpeningCall::Back, MODEL_BACK),
                None => {}
            }
        }
    }
    (o.call, o.voice)
}

pub fn voice_lines() -> Vec<String> {
    let mut lines = vec![
        MODEL_FIGHT.to_owned(),
        MODEL_TRADE.to_owned(),
        MODEL_BACK.to_owned(),
    ];
    for m in Matchup::ALL {
        for spell in [Readiness::Unknown, Readiness::Ready, Readiness::Unavailable] {
            for blink in [Readiness::Unknown, Readiness::Ready, Readiness::Unavailable] {
                for a in [None, Some(false), Some(true)] {
                    for b in [None, Some(false), Some(true)] {
                        for melee in [None, Some(false), Some(true)] {
                            let line = opening(m, spell, blink, a, a, b, melee).voice;
                            if !lines.iter().any(|old| old == line) {
                                lines.push(line.to_owned());
                            }
                        }
                    }
                }
            }
        }
    }
    lines
}

#[derive(Default)]
pub struct LiveDuel {
    store: Option<PathBuf>,
    profile: String,
    identity: Option<(String, String, String, Option<u64>)>,
    match_id: String,
    current_hero: Option<Matchup>,
    sight: Option<Sighting>,
    cue: Option<&'static str>,
    pending: Option<&'static str>,
    lesson: Option<(String, String)>,
    form: ComparisonForm,
    status: Option<String>,
}

impl LiveDuel {
    pub fn new(store: PathBuf) -> Self {
        Self {
            store: Some(store),
            ..Self::default()
        }
    }

    fn clear(&mut self) {
        self.sight = None;
        self.cue = None;
        self.pending = None;
    }

    fn scope(&mut self, cfg: &Config, me: Option<&Mate>) {
        let account = me
            .and_then(|m| m.state.as_ref())
            .and_then(|s| s.local_duel_tools.as_ref())
            .and_then(|t| t.player_id);
        let same_profile = self.identity.as_ref().is_some_and(|(name, relay, key, _)| {
            name == &cfg.name && relay == &cfg.relay && key == &cfg.key
        });
        if same_profile
            && (account.is_none() || self.identity.as_ref().is_some_and(|i| i.3 == account))
        {
            return;
        }
        // The key is only compared in memory. The folder name contains a hash.
        let mut digest = Sha256::new();
        for part in [&cfg.name, &cfg.relay, &cfg.key] {
            digest.update((part.len() as u64).to_le_bytes());
            digest.update(part.as_bytes());
        }
        if let Some(account) = account {
            digest.update(account.to_le_bytes());
        }
        self.profile = format!("{:x}", digest.finalize());
        self.identity = Some((
            cfg.name.clone(),
            cfg.relay.clone(),
            cfg.key.clone(),
            account,
        ));
        self.match_id.clear();
        self.current_hero = None;
        self.lesson = None;
        self.status = None;
        self.form = ComparisonForm::default();
        self.clear();
    }

    fn sight(
        &mut self,
        cfg: &Config,
        me: Option<&Mate>,
        now: Instant,
        seen: Seen,
        comparison: Option<Comparison>,
    ) -> bool {
        self.tick(cfg, me, now);
        let Some((_, matchup)) = fresh(me, now) else {
            return false;
        };
        self.sight = Some(Sighting {
            at: now,
            matchup,
            seen,
            comparison,
        });
        self.tick(cfg, me, now);
        true
    }

    pub fn confirm_opponent(&mut self, cfg: &Config, me: Option<&Mate>, now: Instant) -> bool {
        self.sight(cfg, me, now, Seen::default(), None)
    }

    pub fn tick(&mut self, cfg: &Config, me: Option<&Mate>, now: Instant) {
        self.scope(cfg, me);
        let Some((st, m)) = fresh(me, now) else {
            self.clear();
            self.form = ComparisonForm::default();
            return;
        };
        if self.match_id != st.match_id || self.current_hero != Some(m) {
            self.clear();
            self.form = ComparisonForm::default();
            self.match_id = st.match_id.clone();
            self.current_hero = Some(m);
            self.lesson = None;
            self.status = None;
        }
        let Some(sight) = self.sight else { return };
        if now.saturating_duration_since(sight.at) >= SIGHT_TTL || sight.matchup != m {
            self.clear();
            return;
        }
        let (_, line) = decision(st, sight, now);
        if self.cue == Some(line) {
            return;
        }
        self.cue = Some(line);
        self.pending = Some(line);
        let t = st.clock.max(0);
        let lesson = format!("{}:{:02} · {}. {}", t / 60, t % 60, m.label(), line);
        self.lesson = Some((st.match_id.clone(), lesson.clone()));
        if let Some(path) = self.path(&st.match_id) {
            if let Err(e) = save(&path, &lesson) {
                tracing::warn!("Could not save private matchup moment: {e}");
                self.status = Some(format!("Could not save this matchup lesson: {e}"));
            }
        }
    }

    pub fn cue(&self) -> Option<&str> {
        self.cue
    }
    pub fn take_spoken(&mut self) -> Option<&'static str> {
        self.pending.take()
    }
    pub fn profile_id(&self) -> &str {
        &self.profile
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        if self.identity.as_ref()?.3.is_none() || !valid_match(id) {
            return None;
        }
        Some(
            self.store
                .as_ref()?
                .join(&self.profile)
                .join(format!("{id}.txt")),
        )
    }

    pub fn lesson(&self, id: &str) -> Option<String> {
        if let Some((_, line)) = self.lesson.as_ref().filter(|(m, _)| m == id) {
            return Some(line.clone());
        }
        match fs::read_to_string(self.path(id)?) {
            Ok(line) => Some(line),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("Could not load matchup lesson: {e}");
                }
                None
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cfg: &Config, me: Option<&Mate>, now: Instant) {
        let Some((_, m)) = fresh(me, now) else {
            if me
                .and_then(|m| m.state.as_ref())
                .is_some_and(|s| s.game_state == protocol::GAME_POST_GAME || !s.in_match())
            {
                if let Some((_, lesson)) = &self.lesson {
                    ui.label(format!("Your last matchup · {lesson}"));
                }
            }
            return;
        };
        ui.collapsing("Live matchup", |ui| {
            let foe = if m == Matchup::AxeSniper { "Sniper" } else { "Lina" };
            ui.label(format!("{} confirms you see {foe}. The sighting expires after three seconds.", cfg.hotkeys.matchup));
            if ui.button(format!("I see {foe}")).clicked() { self.confirm_opponent(cfg, me, now); }
            let options: &[(&str, Seen)] = match m {
                Matchup::NyxLina => &[("Lina's wave is coming", Seen { wave: Some(true), ..Seen::default() })],
                Matchup::JuggernautLina => &[
                    ("Lina beside creeps", Seen { creeps: Some(true), ..Seen::default() }),
                    ("Lina alone in Omni range", Seen { creeps: Some(false), reach: Some(true), ..Seen::default() }),
                ],
                Matchup::AxeSniper => &[
                    ("Sniper in Call range", Seen { melee: Some(true), ..Seen::default() }),
                    ("Sniper in Blink reach", Seen { melee: Some(false), reach: Some(true), ..Seen::default() }),
                    ("Sniper beyond Blink reach", Seen { melee: Some(false), reach: Some(false), ..Seen::default() }),
                ],
            };
            ui.horizontal_wrapped(|ui| {
                for &(label, seen) in options {
                    if ui.button(label).clicked() { self.sight(cfg, me, now, seen, None); }
                }
                if self.sight.is_some() && ui.button("Lost sight").clicked() { self.clear(); }
            });
            ui.collapsing("Compare a visible setup", |ui| {
                ui.label("For an isolated, starter-loadout duel. Confirm every value together while both heroes are visible.");
                numeric(ui, "Enemy HP (150–1070)", &mut self.form.health);
                numeric(ui, "Enemy level (6–18)", &mut self.form.level);
                numeric(ui, "Distance (100–1600)", &mut self.form.distance);
                if m == Matchup::JuggernautLina { numeric(ui, "Nearby jump targets besides Lina (0–4)", &mut self.form.creeps); }
                if m == Matchup::NyxLina {
                    ui.horizontal(|ui| { ui.label("Dragon Slave"); ui.selectable_value(&mut self.form.wave, Some(true), "Incoming");
                        ui.selectable_value(&mut self.form.wave, Some(false), "No wave"); });
                }
                ui.checkbox(&mut self.form.no_escape, "I see no combat items on the opponent and no nearby helpers");
                let snapshot = self.form.read(m);
                if ui.add_enabled(snapshot.is_some(), egui::Button::new("Confirm visible setup now")).clicked() {
                    if let Some(c) = snapshot {
                        let seen = Seen { creeps: Some(c.creeps > 0), wave: Some(c.wave),
                            reach: Some(c.distance <= if m == Matchup::AxeSniper { 1515 } else { 450 }),
                            melee: Some(c.distance <= 315) };
                        self.sight(cfg, me, now, seen, Some(c));
                        self.form = ComparisonForm::default();
                    }
                }
            });
            if let Some(call) = self.cue() { ui.label(call); }
            if let Some(status) = &self.status { ui.label(status); }
        });
    }
}

fn numeric(ui: &mut egui::Ui, label: &str, field: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(
            egui::TextEdit::singleline(field)
                .char_limit(5)
                .desired_width(54.0),
        );
    });
}

fn save(path: &std::path::Path, line: &str) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = fs::write(&temp, line).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gsi::{self, Parsed};
    use serde_json::{json, Value};

    fn json_state() -> Value {
        json!({
            "auth":{"token":"fixture"}, "map":{"game_state": GAME_IN_PROGRESS,"matchid":"90210","clock_time":611,"paused":false},
            "hero":{"name":"npc_dota_hero_juggernaut","level":10,"health":780,"max_health":1100,"alive":true,"mana":300},
            "player":{"steamid":"44"}, "abilities":{"ability3":{"name":"juggernaut_omni_slash","level":1,"can_cast":true,"cooldown":0}},
            "items":{"slot0":{"name":"item_phase_boots","cooldown":0,"can_cast":true},"slot1":{"name":"empty"},"slot2":{"name":"empty"},
                "slot3":{"name":"empty"},"slot4":{"name":"empty"},"slot5":{"name":"empty"}}
        })
    }
    fn parse(v: &Value, now: Instant) -> Mate {
        let Parsed::State(st) = gsi::parse(v, "fixture") else {
            panic!("expected local player")
        };
        let mut me = Mate::new(1, "local".into());
        me.update(st, now);
        me
    }
    #[test]
    fn hotkey_confirms_only_opponent_and_invalidates_audio_on_stale_or_death() {
        let now = Instant::now();
        let cfg = Config::default();
        let mut live = LiveDuel::default();
        let mut v = json_state();
        v["enemies"] = json!([{"name":"Lina","health":1,"cooldown":77}]); // extra data must not reach coach
        let mut me = parse(&v, now);
        assert!(live.confirm_opponent(&cfg, Some(&me), now));
        assert_eq!(
            live.take_spoken(),
            Some("Jugg, take Lina only if she's alone and in Omni range.")
        );
        live.confirm_opponent(&cfg, Some(&me), now);
        assert!(live.take_spoken().is_none());
        live.sight(
            &cfg,
            Some(&me),
            now,
            Seen {
                creeps: Some(true),
                ..Seen::default()
            },
            None,
        );
        assert_eq!(
            live.take_spoken(),
            Some("Jugg, wait. Pull Lina away from the wave.")
        );
        v["abilities"]["ability3"]["cooldown"] = json!(2);
        me = parse(&v, now);
        live.tick(&cfg, Some(&me), now);
        assert_eq!(live.cue(), Some("Jugg, back. Omnislash is unavailable."));
        v["hero"]["alive"] = json!(false);
        live.tick(&cfg, Some(&parse(&v, now)), now);
        assert!(live.take_spoken().is_none() && live.cue().is_none());
        v["hero"]["alive"] = json!(true);
        me = parse(&v, now);
        assert!(!live.confirm_opponent(&cfg, Some(&me), now + OWN_TTL));
        live.confirm_opponent(&cfg, Some(&me), now);
        let later = now + SIGHT_TTL;
        live.tick(&cfg, Some(&parse(&v, later)), later);
        assert!(live.cue().is_none() && live.take_spoken().is_none());
    }
    #[test]
    fn wire_snapshot_and_unknown_cooldown_cannot_unlock_live_ranker() {
        let now = Instant::now();
        let mut v = json_state();
        v["abilities"]["ability3"]
            .as_object_mut()
            .unwrap()
            .remove("cooldown");
        v["items"]["slot0"]
            .as_object_mut()
            .unwrap()
            .remove("cooldown");
        let me = parse(&v, now);
        let st = me.state.unwrap();
        assert_eq!(st.local_duel_tools.as_ref().unwrap().spell_ready, None);
        assert_eq!(st.local_duel_tools.as_ref().unwrap().item_ready, None);
        assert!(compare(
            &st,
            Matchup::JuggernautLina,
            Comparison {
                hp: 315,
                level: 10,
                distance: 420,
                creeps: 0,
                wave: false
            }
        )
        .is_none());
        let wire: PlayerState = serde_json::from_value(serde_json::to_value(st).unwrap()).unwrap();
        assert!(wire.local_duel_tools.is_none());
        let mut peer = Mate::new(4, "peer".into());
        peer.update(wire, now);
        assert!(fresh(Some(&peer), now).is_none());
    }
    #[test]
    fn inventory_or_zero_cooldown_alone_is_not_blink_readiness() {
        let now = Instant::now();
        let mut v = json_state();
        v["hero"]["name"] = json!("npc_dota_hero_axe");
        v["items"]["slot0"] = json!({"name":"item_blink","cooldown":0});
        let item_ready = |payload: &Value| {
            parse(payload, now)
                .state
                .unwrap()
                .local_duel_tools
                .unwrap()
                .item_ready
        };
        assert_eq!(item_ready(&v), None);
        v["items"]["slot0"]["can_cast"] = json!(true);
        assert_eq!(item_ready(&v), Some(true));
        v["hero"]["muted"] = json!(true);
        assert_eq!(item_ready(&v), Some(false));
        v["hero"]["muted"] = json!(false);
        v["items"]["slot0"]["cooldown"] = json!(1.5);
        assert_eq!(item_ready(&v), Some(false));
        v["auth"]["token"] = json!("");
        assert!(matches!(gsi::parse(&v, ""), Parsed::Unauthorized));
    }
    #[test]
    fn submitted_setup_and_practice_share_trained_verdict() {
        let now = Instant::now();
        let me = parse(&json_state(), now);
        let st = me.state.as_ref().unwrap();
        let practice = duel::drill(Matchup::JuggernautLina, 0);
        let c = Comparison {
            hp: practice.enemy_hp,
            level: practice.enemy_level,
            distance: practice.distance,
            creeps: 0,
            wave: false,
        };
        let best = duel::assess(&practice).best;
        assert!(best.is_some());
        assert_eq!(compare(st, Matchup::JuggernautLina, c), best);
        let mut live = LiveDuel::default();
        let cfg = Config::default();
        live.sight(
            &cfg,
            Some(&me),
            now,
            Seen {
                reach: Some(true),
                creeps: Some(false),
                ..Seen::default()
            },
            Some(c),
        );
        assert!(matches!(
            live.take_spoken(),
            Some(MODEL_FIGHT | MODEL_TRADE | MODEL_BACK)
        ));
        let form = ComparisonForm {
            health: "315".into(),
            level: "10".into(),
            distance: "425".into(),
            creeps: "0".into(),
            ..Default::default()
        };
        assert!(form.read(Matchup::JuggernautLina).is_none());
        let mut unmodeled = st.clone();
        unmodeled.items.push(protocol::Item {
            name: "rapier".into(),
            ..Default::default()
        });
        assert!(compare(&unmodeled, Matchup::JuggernautLina, c).is_none());
    }
    #[test]
    fn saved_lesson_is_scoped_to_match_profile_and_account() {
        let now = Instant::now();
        let mut cfg = Config::default();
        let mut v = json_state();
        let me = parse(&v, now);
        let path = std::env::temp_dir().join(format!("team-link-duel-test-{}", std::process::id()));
        let mut live = LiveDuel::new(path.clone());
        live.confirm_opponent(&cfg, Some(&me), now);
        assert!(live
            .lesson("90210")
            .unwrap()
            .starts_with("10:11 · Juggernaut vs Lina."));
        let file = live.path("90210").unwrap();
        let parent = file.parent().unwrap().to_owned();
        assert!(file.exists());
        // A new instance can read the private moment under the same game identity.
        let mut next = LiveDuel::new(path.clone());
        next.tick(&cfg, Some(&me), now);
        assert_eq!(live.lesson("90210"), next.lesson("90210"));
        assert!(next.lesson("90211").is_none());
        cfg.name = "another player".into();
        next.tick(&cfg, Some(&me), now);
        assert!(next.lesson("90210").is_none());
        v["player"]["steamid"] = json!("45");
        live.tick(&Config::default(), Some(&parse(&v, now)), now);
        assert!(live.lesson("90210").is_none());
        assert!(live.lesson("../44").is_none());
        fs::remove_file(file).unwrap();
        fs::remove_dir(parent).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
