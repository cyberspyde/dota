//! The opening a player can establish from observable facts. A legal opening
//! is necessary to recommend a commit; it does not establish a kill.
use crate::duel::Matchup;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Readiness {
    Unknown,
    Ready,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpeningCall {
    Back,
    Conditional,
    Uncertain,
}

pub struct Opening {
    pub block_commit: bool,
    pub voice: &'static str,
    pub call: OpeningCall,
}

/// For Axe, reach describes a viable Blink-and-Call from the observed spot.
/// Melee is a separate observation: an Axe already in Call range needs no Blink.
pub fn opening(
    matchup: Matchup,
    spell: Readiness,
    blink: Readiness,
    creeps: Option<bool>,
    wave_incoming: Option<bool>,
    in_reach: Option<bool>,
    call_in_melee: Option<bool>,
) -> Opening {
    use Matchup::{AxeSniper, JuggernautLina, NyxLina};
    use OpeningCall::{Back, Conditional, Uncertain};
    use Readiness::{Ready, Unavailable};
    let (call, block_commit, voice) = match matchup {
        NyxLina => match (spell, wave_incoming) {
            (Unavailable, _) => (Back, true, "Nyx, back. Carapace is unavailable."),
            (Ready, Some(true)) => (
                Conditional,
                false,
                "Nyx, Carapace for the wave. Trade if it stuns Lina.",
            ),
            (Ready, _) => (Conditional, true, "Nyx, hold Carapace for Lina's wave."),
            _ => (
                Uncertain,
                true,
                "Nyx, check Carapace before turning on Lina.",
            ),
        },
        JuggernautLina => match (spell, creeps, in_reach) {
            (Unavailable, _, _) => (Back, true, "Jugg, back. Omnislash is unavailable."),
            (_, Some(true), _) => (
                Conditional,
                true,
                "Jugg, wait. Pull Lina away from the wave.",
            ),
            (_, _, Some(false)) => (Conditional, true, "Jugg, wait. Lina is outside Omni range."),
            (Ready, Some(false), Some(true)) => (
                Conditional,
                false,
                "Jugg, Omni has one target. Commit only if Lina cannot escape.",
            ),
            (Ready, _, _) => (
                Conditional,
                true,
                "Jugg, take Lina only if she's alone and in Omni range.",
            ),
            _ => (
                Uncertain,
                true,
                "Jugg, check Omni and nearby creeps before committing.",
            ),
        },
        AxeSniper => match (spell, blink, in_reach, call_in_melee) {
            (Unavailable, _, _, _) => (Back, true, "Axe, back. Call is unavailable."),
            (Ready, _, _, Some(true)) => (
                Conditional,
                false,
                "Axe, Sniper is in Call range. Check your follow-up.",
            ),
            (_, _, Some(false), Some(false)) => (Back, true, "Axe, back. Sniper is out of reach."),
            (_, Unavailable, _, Some(false)) => {
                (Back, true, "Axe, back. No Blink to close the gap.")
            }
            (Ready, Ready, Some(true), _) => (
                Conditional,
                false,
                "Axe, Blink and Call can reach. Check your follow-up.",
            ),
            (Ready, Unavailable, _, _) => (
                Conditional,
                true,
                "Axe, no Blink. Turn only if Sniper enters Call range.",
            ),
            (Ready, _, _, _) => (
                Conditional,
                true,
                "Axe, check your reach before jumping Sniper.",
            ),
            _ => (
                Uncertain,
                true,
                "Axe, check Call and your distance to Sniper.",
            ),
        },
    };
    Opening {
        block_commit,
        voice,
        call,
    }
}
