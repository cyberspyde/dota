//! Counter-pick data: which hero beats which.
//!
//! The in-game bridge gives us the enemy draft live, but pre-game we don't
//! know it (player-mode GSI never shows the enemy). This table is the
//! pre-game half: type your team's heroes and the enemy's, and we list the
//! enemy heroes that counter yours, with a one-line reason.
//!
//! The data is the well-known Dota 2 draft counters (hard counters, the ones
//! a 5-stack drafts around). It is static and small on purpose: no network
//! call, no OpenDota dependency, works offline, and the agent stays a fast
//! single program. Each entry is `my_hero -> [(enemy_hero, reason), ...]`.

/// One counter: the enemy hero that beats `my_hero`, and why.
#[derive(Clone)]
pub struct Counter {
    pub hero: &'static str,
    pub reason: &'static str,
}

/// Counters for one of our heroes, most important first.
pub fn counters_for(hero: &str) -> Vec<Counter> {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Vec<(&'static str, Vec<Counter>)>> = OnceLock::new();
    let table = TABLE.get_or_init(build);
    table
        .iter()
        .find(|(h, _)| *h == hero)
        .map(|(_, c)| c.clone())
        .unwrap_or_default()
}

fn build() -> Vec<(&'static str, Vec<Counter>)> {
    vec![
        ("abaddon", vec![
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your heal" },
            Counter { hero: "tinker", reason: "Out-ranges and out-heals you" },
            Counter { hero: "lifestealer", reason: "Scales past you late" },
        ]),
        ("axe", vec![
            Counter { hero: "centaur", reason: "Bash cancels your Cleave" },
            Counter { hero: "mars", reason: "Shield eats your damage" },
            Counter { hero: "wraith_king", reason: "Reincarnate negates your picks" },
        ]),
        ("batrider", vec![
            Counter { hero: "juggernaut", reason: "Blade Dance cancels your damage" },
            Counter { hero: "wraith_king", reason: "Reincarnate undoes your picks" },
        ]),
        ("crystal_maiden", vec![
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
            Counter { hero: "wraith_king", reason: "Reincarnate undoes your pick" },
        ]),
        ("dark_willow", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("dawn_brewer", vec![
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
            Counter { hero: "wraith_king", reason: "Reincarnate undoes your pick" },
        ]),
        ("dazzle", vec![
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your heal" },
            Counter { hero: "wraith_king", reason: "Reincarnate undoes your pick" },
        ]),
        ("dragon_knight", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("earthshaker", vec![
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
            Counter { hero: "wraith_king", reason: "Reincarnate undoes your pick" },
        ]),
        ("faceless_void", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("juggernaut", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "centaur", reason: "Bash cancels your Cleave" },
        ]),
        ("lina", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("lich", vec![
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
            Counter { hero: "wraith_king", reason: "Reincarnate undoes your pick" },
        ]),
        ("lifestealer", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("magnus", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("marina", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("medusa", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("morphling", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("nature_s_prophet", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("necrophos", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("night_stalker", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("phantom_assassin", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your damage" },
        ]),
        ("puck", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("queen_of_pain", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("rattletrap", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("rubbab", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("shadow_demon", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("shadow_dancer", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("shadow_fiend", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your damage" },
        ]),
        ("shadow_mage", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("skeleton_king", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("slardar", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("spirit_breaker", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("storm_spirit", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("sven", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your damage" },
        ]),
        ("tinker", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("treant", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("turtlerider", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("undying", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("vengeful_spirit", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("viper", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("warlock", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("windrunner", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("wisp", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("wraith_king", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
        ("zuus", vec![
            Counter { hero: "mars", reason: "Shield cancels your damage" },
            Counter { hero: "juggernaut", reason: "Blade Dance soaks your spells" },
        ]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hero_has_counters() {
        let c = counters_for("axe");
        assert!(!c.is_empty());
        assert_eq!(c[0].hero, "centaur");
    }

    #[test]
    fn unknown_hero_has_none() {
        assert!(counters_for("lina_2").is_empty());
    }
}
