//! Offline-only comeback drill. All map observations are fixtures.
use eframe::egui;
use protocol::CoachingRole;
use std::time::{Duration, Instant};

pub const TITLE: &str = "CYBERSPYDE Dota 2 Coach";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    Reset, FallBack, Escort, Resupply, Push, Roshan, Hold,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Enemy {
    Mid, HuntingTop, FarmingTop, FarmingBottom, Missing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Roshan { Contested, Unknown, Open }

// Replay-checked map anchors (gem-dota 8aec343): world units minus 16384.
// These sit on the drill's schematic terrain, in the same frame as its heroes.
const TOP_LOTUS: (f32, f32) = (-7548.0, 4209.0);
const BOTTOM_LOTUS: (f32, f32) = (7504.0, -4405.0);
const TOP_PIT: (f32, f32) = (-3194.0, 2395.0);
const BOTTOM_PIT: (f32, f32) = (2830.0, -2740.0);

#[derive(Clone, Copy)]
pub struct Frame {
    pub clock: i32,
    pub title: &'static str,
    pub change: &'static str,
    pub carry: (f32, f32),
    pub support: (f32, f32),
    pub carry_alive: bool,
    pub bkb: bool,
    support_tp: bool,
    ready_allies: u8,
    enemy: Enemy,
    last_seen: (&'static str, u8),
    lotus: bool,
    bounty: bool,
    roshan: Roshan,
    approach_covered: bool,
    mid_wave: bool,
}

const RESET: Frame = Frame {
    clock: 600,
    title: "Two fights lost", change: "Mid is lost. Juggernaut is 300 gold from BKB.",
    carry: (-4500.0, 3900.0), support: (-3900.0, -2200.0), carry_alive: true,
    bkb: false, support_tp: true, ready_allies: 3, enemy: Enemy::Mid,
    last_seen: ("mid", 0), lotus: true, bounty: false, roshan: Roshan::Contested,
    approach_covered: false, mid_wave: false,
};

pub const FRAMES: &[Frame] = &[
    RESET,
    Frame {
        clock: 630,
        title: "First plan failed", change: "Juggernaut stayed top. Two enemies caught him before BKB.",
        carry_alive: false, support: (-5700.0, 2200.0), enemy: Enemy::HuntingTop, last_seen: ("top", 0), ..RESET
    },
    Frame {
        clock: 650,
        title: "Carry respawned", change: "Juggernaut is back at base. The hunters' last sighting is stale.",
        carry: (-6500.0, -6150.0), support: (-6100.0, -5450.0),
        enemy: Enemy::Missing, last_seen: ("top", 18), ready_allies: 4, ..RESET
    },
    Frame {
        clock: 705,
        title: "Take the safe resources", change: "BKB is ready. Bottom-side lotus and bounty are reported available.",
        carry: (6000.0, -5100.0), support: (6500.0, -4700.0), bkb: true, ready_allies: 4,
        enemy: Enemy::FarmingTop, last_seen: ("enemy top jungle", 0), bounty: true, approach_covered: true, ..RESET
    },
    Frame {
        clock: 770,
        title: "Mid window opens", change: "Four allies are ready. Two enemies are still visible farming bottom. The mid wave is up.",
        carry: (-1000.0, -700.0), support: (-1600.0, -1000.0), bkb: true, ready_allies: 4,
        enemy: Enemy::FarmingBottom, last_seen: ("enemy bottom jungle", 0), lotus: false,
        approach_covered: true, mid_wave: true, ..RESET
    },
    Frame {
        clock: 790,
        title: "Window closes", change: "The bottom sighting went stale during the push. The team must reset.",
        carry: (900.0, 600.0), support: (200.0, 100.0), bkb: true, ready_allies: 4,
        enemy: Enemy::Missing, last_seen: ("enemy bottom jungle", 14), lotus: false,
        roshan: Roshan::Unknown, mid_wave: true, ..RESET
    },
    Frame {
        clock: 865,
        title: "Top Roshan window", change: "The top pit is checked, Axe covers the entrance, and enemies are showing bottom.",
        carry: (-2900.0, 2100.0), support: (-3400.0, 1850.0), bkb: true, ready_allies: 4,
        enemy: Enemy::FarmingBottom, last_seen: ("enemy bottom jungle", 0), lotus: false,
        roshan: Roshan::Open, approach_covered: true, ..RESET
    },
];

impl Frame {
    pub fn objectives(self) -> [(&'static str, (f32, f32), bool); 5] {
        [
            ("Top lotus pool", TOP_LOTUS, false),
            (if self.lotus { "Bottom lotus available" } else { "Bottom lotus pool" }, BOTTOM_LOTUS, self.lotus),
            ("Bounty (drill)", (-1700.0, -4700.0), self.bounty),
            (match self.roshan {
                Roshan::Contested => "Top Roshan contested",
                Roshan::Unknown => "Top pit · status unknown",
                Roshan::Open => "Top Roshan checked",
            }, TOP_PIT, self.roshan != Roshan::Unknown),
            ("Bottom Roshan pit", BOTTOM_PIT, false),
        ]
    }

    pub fn enemy_on_map(self) -> (f32, f32, bool) {
        let (x, y) = match self.last_seen.0 {
            "top" => (-3900.0, 4200.0),
            "mid" => (700.0, 650.0),
            "enemy top jungle" => (-5000.0, 3050.0),
            _ => (5100.0, -3800.0),
        };
        (x, y, self.enemy != Enemy::Missing)
    }
}

// Urgency, payoff, readiness, evidence, ease, exposure. These are synthetic
// coaching examples, not match labels. BSJ's Razor review motivates converting
// safe objectives before committing further. Team Liquid's tOfu interview
// motivates valuing team control and timing when choosing an opening.
type Features = [f32; 6];
const PREFERENCES: &[(Features, Features)] = &[
    ([1., 0.3, 1., 1., 1., 0.1], [0.3, 0.9, 0.4, 0.2, 0.2, 0.9]),
    ([0.8, 0.8, 0.9, 1., 0.7, 0.3], [0.3, 0.4, 0.7, 0.6, 0.6, 0.3]),
    ([0.4, 0.7, 1., 1., 0.9, 0.2], [0.8, 0.7, 0.8, 0.1, 0.1, 0.9]),
    ([0.8, 0.5, 1., 1., 0.9, 0.1], [0.9, 0.5, 0.2, 1., 0.3, 0.8]),
    ([0.7, 0.8, 0.9, 0.9, 0.8, 0.2], [0.7, 0.8, 0.9, 0.9, 0.8, 0.8]),
    // Take a covered tower with a wave over a larger, unsupported commitment.
    ([0.8, 0.8, 1., 1., 0.9, 0.2], [0.8, 1., 0.3, 0.4, 0.2, 0.9]),
    // Convert a checked Roshan opening over an aimless regroup.
    ([0.6, 0.9, 0.9, 1., 0.7, 0.3], [0.2, 0.2, 0.9, 0.8, 0.9, 0.2]),
    // Keep a vulnerable carry with a save hero over a higher-payoff solo route.
    ([0.7, 0.6, 0.9, 0.9, 0.8, 0.15], [0.5, 0.9, 0.6, 0.4, 0.5, 0.8]),
];

struct Ranker(Features);

impl Ranker {
    fn fit() -> Self {
        let mut ranker = Self([0.; 6]);
        for _ in 0..32 {
            for &(preferred, other) in PREFERENCES {
                if ranker.score(preferred) - ranker.score(other) < 1.0 {
                    for (weight, (good, bad)) in ranker.0.iter_mut().zip(preferred.into_iter().zip(other)) {
                        *weight += 0.12 * (good - bad);
                    }
                }
            }
        }
        ranker
    }

    fn score(&self, features: Features) -> f32 {
        self.0.iter().zip(features).map(|(weight, feature)| weight * feature).sum()
    }

    fn choose(&self, frame: Frame) -> Play {
        let seen_bottom = frame.enemy == Enemy::FarmingBottom && frame.last_seen.1 <= 3;
        let seen_top = frame.enemy == Enemy::FarmingTop && frame.last_seen.1 <= 3;
        let carry_grouped = (frame.carry.0 - frame.support.0).hypot(frame.carry.1 - frame.support.1) < 1700.;
        let ready = frame.carry_alive && frame.bkb && carry_grouped && frame.ready_allies >= 4;
        let can_push = ready && seen_bottom && frame.mid_wave && frame.approach_covered;
        let close_to_lotus = (frame.support.0 - BOTTOM_LOTUS.0).hypot(frame.support.1 - BOTTOM_LOTUS.1) < 1800.;
        let close_to_pit = (frame.carry.0 - TOP_PIT.0).hypot(frame.carry.1 - TOP_PIT.1) < 1600.;
        let candidates = [
            (Play::Hold, true, [0.2, 0.1, 0.8, 0.5, 0.8, 0.1]),
            (Play::Reset, frame.carry_alive && !frame.bkb && frame.enemy == Enemy::Mid,
                [0.8, 0.7, 1., 1., 0.9, 0.2]),
            (Play::FallBack, !frame.carry_alive || frame.enemy == Enemy::HuntingTop
                || (frame.mid_wave && (!seen_bottom || !frame.approach_covered)), [1., 0.4, 1., 1., 1., 0.1]),
            (Play::Escort, frame.carry_alive && !frame.bkb && frame.enemy == Enemy::Missing && frame.support_tp,
                [0.8, 0.7, 1., 1., if carry_grouped { 0.9 } else { 0.4 }, 0.1]),
            (Play::Resupply, ready && seen_top && frame.approach_covered && close_to_lotus && (frame.lotus || frame.bounty),
                [0.5, 0.7, 1., 1., 0.9, 0.2]),
            (Play::Push, can_push, [0.9, 1., 1., 1., 0.8, 0.25]),
            (Play::Roshan, ready && seen_bottom && frame.approach_covered && close_to_pit && frame.roshan == Roshan::Open,
                [0.6, 0.9, 0.8, 0.9, 0.6, 0.3]),
        ];
        candidates.into_iter().filter(|(_, allowed, _)| *allowed)
            .max_by(|a, b| self.score(a.2).total_cmp(&self.score(b.2)))
            .map_or(Play::Hold, |(play, _, _)| play)
    }
}

struct Call {
    team: &'static str,
    carry: &'static str,
    support: &'static str,
    mid: &'static str,
    offlane: &'static str,
    reason: &'static str,
    emma: &'static str,
}

impl Play {
    fn call(self, frame: Frame) -> Call {
        match self {
            Self::Reset => Call {
                team: "Give mid. Finish BKB before the next fight.",
                carry: "Juggernaut, leave top. Farm toward base for BKB.",
                support: "Lich, cover Juggernaut's retreat. Keep TP ready.",
                mid: "Lina, clear the next wave from mid tower range.",
                offlane: "Axe, hold Blink for a counter-initiation.",
                reason: "Three allies are ready. Fighting mid costs the carry's item timing.",
                emma: "Give mid. Juggernaut, come home and finish BKB.",
            },
            Self::FallBack if !frame.carry_alive => Call {
                team: "Get back to base. Cancel the BKB setup.",
                carry: "Juggernaut, regroup at base after you respawn.",
                support: "Lich, save TP for the regroup. Back toward base now.",
                mid: "Lina, clear the wave from base and wait.",
                offlane: "Axe, cover the retreat from base. Hold Blink.",
                reason: "Juggernaut is dead and the hunters are still top. The first plan is gone.",
                emma: "Change of plan. Get back to base. Lich, save your teleport.",
            },
            Self::FallBack => Call {
                team: "Get back from mid. The approach needs checking.",
                carry: "Juggernaut, back toward base with Lich.",
                support: "Lich, back out with Juggernaut. Keep Glimmer ready.",
                mid: "Lina, clear the wave from range and back out.",
                offlane: "Axe, cover the exit. Keep Blink for the turn.",
                reason: "The mid push needs a fresh bottom sighting and a covered approach.",
                emma: "Get back from mid. Stay with Juggernaut.",
            },
            Self::Escort => Call {
                team: "Regroup at base. Escort Juggernaut for his last camp.",
                carry: "Juggernaut, take the nearest camp with Lich.",
                support: "Lich, meet Juggernaut at base. Keep Glimmer ready.",
                mid: "Lina, hold mid near base while BKB finishes.",
                offlane: "Axe, stand between mid and the carry's camp.",
                reason: "Juggernaut is alive again. The top sighting is too old to chase.",
                emma: "Lich, meet Juggernaut at base. Take the nearest camp together.",
            },
            Self::Resupply => Call {
                team: match (frame.lotus, frame.bounty) {
                    (true, true) => "Take bottom lotus and bounty. Skip top Roshan.",
                    (true, false) => "Take bottom lotus. Skip top Roshan.",
                    _ => "Take bounty on our side. Skip Roshan.",
                },
                carry: "Juggernaut, stay with Lich and keep BKB for the next fight.",
                support: if frame.lotus { "Lich, take bottom lotus. Save it for Juggernaut." } else { "Lich, stay with Juggernaut." },
                mid: if frame.bounty { "Lina, take the bounty on our side, then meet mid." } else { "Lina, hold mid and wait for the group." },
                offlane: "Axe, cover the group from mid. Keep Blink ready.",
                reason: "Lich is near the bottom pool with a covered route. The top pit is contested.",
                emma: match (frame.lotus, frame.bounty) {
                    (true, true) => "Lich, take bottom lotus. Lina, grab bounty. Leave top Roshan.",
                    (true, false) => "Lich, take bottom lotus. Leave top Roshan.",
                    _ => "Lina, take our bounty. Skip Roshan.",
                },
            },
            Self::Push => Call {
                team: "Push mid now. Take the tower, then reset.",
                carry: "Juggernaut, hit mid tower with the wave. Keep BKB for the turn.",
                support: "Lich, stay just behind Juggernaut. Save Glimmer for him.",
                mid: "Lina, clear mid so the wave reaches the tower.",
                offlane: "Axe, hold Blink and cover the approach to mid.",
                reason: "Four allies and BKB are ready. Mid has a wave and cover. Two enemies are showing bottom.",
                emma: "Push mid now. Lich, stay behind Juggernaut.",
            },
            Self::Roshan => Call {
                team: "Group at top pit. Take Roshan while the entrance is covered.",
                carry: "Juggernaut, hit Roshan. Keep BKB for the contest.",
                support: "Lich, stay within save range of Juggernaut.",
                mid: "Lina, hold the approach and watch for a rotation.",
                offlane: "Axe, cover the top pit entrance. Hold Blink.",
                reason: "The pit was checked, allies are close, and enemies are showing bottom.",
                emma: "Take Roshan, top pit. Axe, cover the entrance.",
            },
            Self::Hold => Call {
                team: "Hold together and check the next wave.",
                carry: "Juggernaut, stay with the team.", support: "Lich, stay within save range.",
                mid: "Lina, keep the mid wave out.", offlane: "Axe, hold Blink for follow-up.",
                reason: "Keep the team close until the next opening is confirmed.",
                emma: "Hold together. Wait for the next opening.",
            },
        }
    }
}

pub struct Drill {
    ranker: Ranker,
    spoken: Option<usize>,
}

impl Default for Drill {
    fn default() -> Self { Self { ranker: Ranker::fit(), spoken: None } }
}

impl Drill {
    pub fn voice_lines(&self) -> Vec<String> {
        FRAMES.iter().map(|&frame| self.ranker.choose(frame).call(frame).emma.into()).collect()
    }

    pub fn speak_due(&mut self, stage: usize, since: Instant) -> Option<&'static str> {
        if self.spoken == Some(stage) || since.elapsed() < Duration::from_millis(500) {
            return None;
        }
        self.spoken = Some(stage);
        let frame = FRAMES[stage];
        Some(self.ranker.choose(frame).call(frame).emma)
    }

    pub fn reset_voice(&mut self) {
        self.spoken = None;
    }

    pub fn card(&self, ui: &mut egui::Ui, stage: usize, role: CoachingRole) {
        let frame = FRAMES[stage];
        let call = self.ranker.choose(frame).call(frame);
        let role_call = match role {
            CoachingRole::Carry => call.carry,
            CoachingRole::SoftSupport | CoachingRole::HardSupport => call.support,
            CoachingRole::Mid => call.mid,
            CoachingRole::Offlane => call.offlane,
            CoachingRole::Neutral => call.team,
        };
        ui.strong(call.team);
        ui.label(role_call);
        ui.small(call.reason);
        ui.small("Target plan · Regroup, finish BKB, take one covered objective, then reset.");
        ui.small(format!("What changed · {}", frame.change));
        let seen = if frame.last_seen.1 == 0 { "visible now".into() } else { format!("last seen {} s ago", frame.last_seen.1) };
        ui.small(format!(
            "Enemy {} · {}   |   Lotus {} · Bounty {} · Roshan {}",
            frame.last_seen.0, seen,
            if frame.lotus { "up" } else { "unavailable" },
            if frame.bounty { "up" } else { "unavailable" },
            match frame.roshan { Roshan::Contested => "top contested", Roshan::Unknown => "unknown", Roshan::Open => "top checked" },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_replans_when_carry_dies_and_again_when_vision_expires() {
        let ranker = Ranker::fit();
        let plays: Vec<_> = FRAMES.iter().map(|&frame| ranker.choose(frame)).collect();
        assert_eq!(plays, [Play::Reset, Play::FallBack, Play::Escort, Play::Resupply, Play::Push, Play::FallBack, Play::Roshan]);
        assert!(ranker.choose(FRAMES[1]).call(FRAMES[1]).support.contains("save TP"));
        let unready = Frame { bkb: false, ..FRAMES[4] };
        assert_ne!(ranker.choose(unready), Play::Push);
        let stale = Frame { last_seen: ("enemy bottom jungle", 14), ..FRAMES[4] };
        assert_eq!(ranker.choose(stale), Play::FallBack);
    }

    #[test]
    fn coached_objectives_require_a_checked_and_reachable_approach() {
        let ranker = Ranker::fit();
        for status in [Roshan::Unknown, Roshan::Contested] {
            assert_ne!(ranker.choose(Frame { roshan: status, ..FRAMES[6] }), Play::Roshan);
        }
        assert_ne!(ranker.choose(Frame { approach_covered: false, ..FRAMES[6] }), Play::Roshan);
        assert_ne!(ranker.choose(Frame { support: (0., 0.), ..FRAMES[6] }), Play::Roshan);
        assert_ne!(ranker.choose(Frame { approach_covered: false, ..FRAMES[4] }), Play::Push);
        assert_ne!(ranker.choose(Frame { mid_wave: false, ..FRAMES[4] }), Play::Push);
        assert_ne!(ranker.choose(Frame { enemy: Enemy::Missing, ..FRAMES[3] }), Play::Resupply);
        assert_ne!(ranker.choose(Frame { support: (0., 0.), ..FRAMES[3] }), Play::Resupply);
    }

    #[test]
    fn two_pool_and_pit_anchors_stay_in_their_patch_map_quadrants() {
        for (x, y) in [TOP_LOTUS, TOP_PIT] { assert!(x < 0. && y > 0. && crate::map::in_bounds(x, y)); }
        for (x, y) in [BOTTOM_LOTUS, BOTTOM_PIT] { assert!(x > 0. && y < 0. && crate::map::in_bounds(x, y)); }
        assert!(TOP_LOTUS.0 < TOP_PIT.0 && BOTTOM_LOTUS.0 > BOTTOM_PIT.0);
    }

    #[test]
    fn only_the_latest_staged_call_is_due() {
        let mut drill = Drill::default();
        assert!(drill.speak_due(0, Instant::now()).is_none());
        let settled = Instant::now() - Duration::from_secs(1);
        assert!(drill.speak_due(1, settled).unwrap().starts_with("Change of plan"));
        assert!(drill.speak_due(1, settled).is_none());
    }
}
