# Matchup practice

The offline trainer models short exchanges for Nyx Assassin against Lina, Juggernaut against Lina, and Axe against Sniper. The numbered drills are inventions. Their labels describe the outcome of those exchanges. They are not measurements of win probability in Dota matches.

## Mechanics snapshot

Values were checked against Valve's English data feed on December 3, 2026. The patch list ended at **7.42a**. Sources describe base, unmodified abilities. The simulator uses the learned rank for mana costs. [Valve patch list](https://www.dota2.com/datafeed/patchnoteslist?language=english)

| Mechanic | Rules used by the drills |
| --- | --- |
| Nyx and Lina | Above-ground Carapace costs 40 mana, lasts two seconds, negates one hit from a source, reflects 140% of the damage after reductions, and stuns for 0.7/1/1.3/1.6 seconds. Lina's rank-three Dragon Slave deals 185 magical damage, travels at 1,200 units per second and can hit up to 1,225 units away. The fixture starts with the projectile already in flight. [Nyx](https://www.dota2.com/datafeed/herodata?language=english&hero_id=88) · [Lina](https://www.dota2.com/datafeed/herodata?language=english&hero_id=25) |
| Juggernaut | Omnislash costs 200/275/350 mana, has 450 cast range, 0.3-second cast point, 425 jump radius, 3/3.25/3.5-second duration and 120-second cooldown. Nearby creeps in a drill are eligible targets already within that jump radius. The first hit is on the selected hero. Subsequent targets are sampled deterministically so a retry reproduces each jump. [Juggernaut](https://www.dota2.com/datafeed/herodata?language=english&hero_id=8) |
| Axe and Sniper | Berserker's Call costs 90/100/110/120 mana, reaches a radius of 315, has a 0.3-second cast point, and taunts for 2.1/2.4/2.7/3 seconds. Sniper in this exercise has rank-two Take Aim, adding 240 to his base 550 attack range. [Axe](https://www.dota2.com/datafeed/herodata?language=english&hero_id=2) · [Sniper](https://www.dota2.com/datafeed/herodata?language=english&hero_id=35) |
| Items | Magic Wand grants 15 HP and mana per stored charge, up to 20. Phase Boots can improve a melee hero's movement for three seconds. A correctly targeted Blink Dagger can move up to 1,200 units and is disabled for three seconds by damage from an enemy hero or Roshan. Active and unavailable items have separate states. [Wand](https://www.dota2.com/datafeed/itemdata?language=english&item_id=36) · [Phase Boots](https://www.dota2.com/datafeed/itemdata?language=english&item_id=50) · [Blink](https://www.dota2.com/datafeed/itemdata?language=english&item_id=1) |

## What the simulator assumes

Both heroes start on a short, open stretch of lane. The visible snapshot supplies their current HP, distance, cooldown readiness, item availability, and the relevant nearby units. Nyx's example gives each hero 25% magic resistance. The log truncates fractional HP to whole points per damage step. Buying Wand does not create charges, Phase cannot remove targets from Omnislash, and owning Blink does not establish readiness.

Right-click damage, attack frequency, movement, enemy reactions, and creep placement use practice loadouts. Omnislash has a prescribed attack-speed loadout. The movement model approximates a single lane, without pathfinding or terrain collision. Reinforcements, buyback, talents, status changes beyond those described here and the full hero kits are outside these exercises. A finished simulated kill means the target fell within the modeled exchange.

## Training and quality checks

The bundled nearest-neighbor regressor stores 384 feature vectors per matchup. Its three action values come from seeded rollouts against three enemy responses. At practice time the engine combines these learned estimates with the specific position's rollouts and a conservative commitment check. Unconfirmed enemy position or escape readiness suppresses grading. The program loads its model from the executable and needs no connection for practice.

After changing a modeled mechanic, update the patch notes above and regenerate the binary from the project root. The developer test writes only the model asset.

```powershell
cargo test -p agent --locked duel::tests::regenerate_model -- --ignored --exact
cargo test -p agent --locked duel::tests:: -- --nocapture
```

The release self-check also runs with `cyberspyde-agent.exe --check-matchups`. It compares paired openings, checks damage, cast-range and resource boundaries, and reports held-out calls separately from the independent hand-calculated examples. Performance in real matches has not been measured.
