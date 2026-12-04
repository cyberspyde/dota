# cyberspyde dota 2

A team coordination tool for a 5-stack. Each player shares **their own** game state with the rest of the team in real time. Everyone gets an in-game overlay showing:

- **Who is under attack, right now.** It flags burst damage (12%+ HP lost within 2.5 s) and shows your distance to that teammate and whether your TP is ready.
- **Teammate status**: HP and mana, dead or alive with respawn time and buyback status, ultimate and TP cooldowns, key items (BKB, Blink, Glimmer and so on, with cooldowns), and ward stock.
- **A radar** showing where everyone is, with a pulsing ring on anyone taking damage.
- **Callouts on hotkeys**: help, group up, retreat, careful, on my way, Roshan.
- **A build helper for your hero**: next item and gold still needed, skill-order reminders, game-plan tips. It comes from the old CYBERSPYDE build database, plus builds your pro friend writes **once** instead of explaining them every game.
- **A team summary line**: how many ultimates and TPs are ready right now, who is dead, observer wards on the team.
- **Enemy observation demo**: compare role-specific enemy item and ward cues in the offline simulator.
- **An in-game menu** (Numpad *): name, key, server, five themes (Glass, Midnight, Ember, Neon, Frost), size, detailed or compact rows, what to show, and every hotkey.
- **The team site** at [dota.cyberspyde.uz](https://dota.cyberspyde.uz): download, live view of everyone, match history, and a **post-game report** for every game.

![Overlay](docs/screenshots/overlay.png)

A capture of the overlay with sample teammates. Each player has two lines: status dot (green ok, amber low, red under attack), name, hero and level, `ULT` (green ready, grey with seconds left), `TP` (green ready, grey cooldown, red none); then HP with a thin mana line, observer wards carried (`W2`) and up to three fight-changing items. A dead player shows the respawn time and whether buyback is possible.

## Post-game report

Dota already shows damage, KDA and net worth, so the report measures what it can't: how each player behaved **as part of the team**. The relay records one sample per player per game second (positions, HP, gold, cooldowns, callouts) and analyses the game when it ends:

| Measure | How |
|---|---|
| Team fights joined / skipped | Fights are found from burst damage near allies and deaths; present = within 3000 units of the fight |
| Skipped a fight with TP ready | Alive, more than 4500 away, TP off cooldown at the start of the fight |
| Help calls answered | After a HELP or GROUP UP callout, did you close half the distance within 30 s, and how fast |
| Died alone | Nearest living ally more than 3000 away at the moment of death |
| Died with items unused | BKB, Glimmer, Force Staff and the like off cooldown when you died |
| Died after a RETREAT call | Within 20 s of a teammate's retreat callout |
| Sat on gold | 2,000+ unspent gold for two minutes or more |
| Carried wards around | Observers in the inventory for three minutes or more before placing them |
| Time far from the team | Share of time (after 10:00) more than 4000 from every ally |

There are no scores, grades or MVPs. Each player gets a few plain sentences ("Showed up to 3 of 7 team fights", "Sat on 2,000+ unspent gold for 6 min"), each compared with their own usual once there is history, a nickname for what stood out, and their worst and best moments with game time. Facts that need teammates' positions (fights, deaths with nobody near, help calls) only appear when at least two of you ran the app.

The report is ready about a minute after the game, from the app's own data only. An **AI coach** then writes who helped most, the worst moves with game times, one line per player and a team lesson. It runs on the team server's **Codex** (gpt-6.2-terra with low reasoning; while the account can't use that model it falls back to gpt-5.6-terra), takes 15-20 seconds, and only sees the computed report, never the host's private notes. Replay facts from OpenDota are built in but **off by default**, because OpenDota needs minutes to parse a replay.

## Personal coaching (private)

The host can switch on coaching aids per player in a private `team.toml` (see `examples/team.example.toml`). It lives only on the host PC and is git-ignored. When a player connects, the relay sends them only their own switches, for example `["team_mode_banner", "fight_focus"]`, plus an alert text size. Nobody receives anyone else's profile, and the host's `notes` never leave the file. Players just see clearer prompts.

| Switch | What the player sees |
|---|---|
| `team_mode_banner` | A banner across the top: TEAM FIGHTING / TEAM RETREATING / GROUP UP. It turns red ("TURN AROUND - GO IN" or "STOP - RUN BACK") when the player moves the opposite way from the team |
| `fight_focus` | During a fight, the build line, radar and notes disappear |
| `join_fight_nudge` | "Fight 5.2k away - TP in" |
| `isolation_warning` | "You're alone - X 6.1k" (mid-game, outside base, after 8 s) |
| `engage_advisor` | "Fight window: 3 close, 3 ults - go fast", and "Fight dragging - disengage" |
| `low_hp_retreat` | "LOW HP - back off" while hurt in a fight |
| `ward_reminders` | "No observers on team - buy" / "Place your observer" |
| `buyback_guard` | Late game: "Below buyback gold (800/1200)" |

How the team's state is read: allies taking burst damage with another ally within 2500 = a team fight; a retreat callout or 2+ dead = retreating; a group-up callout = grouping. Movement is measured over the last 1.5 s. Everything is computed on each player's own PC from the shared state, so it adds no delay.

## Fair play

The core tool uses only Valve's official **Game State Integration (GSI)**. In player mode, Dota sends each player only their own hero, items and abilities. Sharing that with your own team is the same as reading it out on voice chat, just faster and without the shouting. It never reads game memory or injects anything, and the teammate rows show **nothing about enemies**. Spectator/observer feeds are explicitly ignored (`gsi.rs`).

The legacy enemy bridge does not verify whether the player saw an enemy entity. This build rejects its live snapshots and uses staged enemy observations in the simulator.

## How it works

```
Dota 2 ──GSI (HTTP POST, localhost, 10 updates/s max)──▶ cyberspyde-agent ──WebSocket──▶ cyberspyde-relay ──▶ 4 teammates' agents
     └──in-game enemy bridge (optional, localhost)──▶     │                                    └──▶ team board (browser)
                                                    └─ overlay (transparent, click-through, always on top)
```

| Crate | Binary | What it does |
|---|---|---|
| `crates/protocol` | – | Shared JSON message types, hero/item names |
| `crates/relay` | `cyberspyde-relay` | Team server: fans each player's state out to everyone else; records matches, analyses them, serves the site |
| `crates/agent` | `cyberspyde-agent` | One Windows executable. GSI receiver, relay client, overlay, menu, build helper and optional LAN host |
| `crates/sim` | `cyberspyde-sim` | Developer tool, not shipped: latency test with N fake players, and `--script`, a 40-minute scripted match for testing the report |
| `legacy-helper/` | – | The old CYBERSPYDE Dota helper (React + Netlify + Supabase), imported from [github.com/cyberspyde/dota](https://github.com/cyberspyde/dota) at commit `9c92436`. Its `build_data_final.json` is compiled into the agent |

## Speed

Every step is event-driven: nothing is batched and nothing runs on a fixed tick.

1. Dota can post up to 10 times per second (`throttle 0.10`, `buffer 0`).
2. The agent forwards the newest state immediately. If updates pile up while a send is in flight, only the latest goes.
3. The relay serializes each update once and pushes it to every member's queue. Sockets use `TCP_NODELAY`.
4. The receiving overlay repaints as soon as the frame lands.

Measured on one PC (`cyberspyde-sim`, release build):

| Load | Relay overhead p50 / p99 |
|---|---|
| 5 players × 20 updates/s | 0.22 ms / 0.60 ms |
| 10 players × 50 updates/s | 0.31 ms / 0.46 ms |

So the delay is almost all **network distance**: one-way time from player A to the relay, plus from the relay to player B. The overlay header shows your live round-trip time to the relay. To keep it low when you're in different countries, **host the relay where it's roughly equidistant**. A small VPS in a central city is better than one player's home connection. Dota's own servers are in the same region, so this is usually 20–80 ms, well under the time it takes to die.

## Building

Rust with the GNU toolchain, plus MinGW-w64 (WinLibs) for the linker. No Visual Studio needed.

1. Install rustup with the `x86_64-pc-windows-gnu` host.
2. Unpack WinLibs MinGW-w64 (UCRT, POSIX threads, x86_64) to `%USERPROFILE%\mingw64`.
3. Build:

```powershell
.\build.ps1 -Test
```

`dist\` gets `cyberspyde-agent.exe` and its version file. The same binary runs the desktop app or the dedicated relay.

## Running

### The relay

### One Windows executable

Download `cyberspyde-agent.exe`. Setup and Settings let any player join an
existing team or host a LAN room, enable experimental coaching cues, and open
the offline simulator. Hosting changes apply after restarting the app.
LAN rooms use TCP port 4747 and require a team key. To join from another PC,
enter the host's LAN IP and port. The host can keep private coaching profiles
in `team.toml` next to its settings.

For a dedicated server, run the same executable with `--relay` followed
by the relay arguments below. Publish `cyberspyde-agent.exe` and `version.txt`
to the server's public directory. Existing client and host updater URLs
resolve to this same executable.

The team relay runs on an always-on server at **`dota.cyberspyde.uz`**, behind a TLS reverse proxy (Caddy). Agents connect to `wss://dota.cyberspyde.uz/ws` by default, so nobody's home internet has to stay up for the others. The team board is at `https://dota.cyberspyde.uz/#key=<team-key>`.

To run your own relay instead:

```powershell
.\dist\cyberspyde-agent.exe --relay --bind 0.0.0.0:4747 --key-file team-key.txt --team team.toml --data-dir data --public-dir public --ai codex
```

- `--key-file` keeps the key out of the command line; `--key <key>` and the `RELAY_KEY` variable also work.
- `--data-dir`: match history (one report and one raw recording per game). `cyberspyde-relay analyze <match.rec.json>` re-runs the analysis offline.
- `--public-dir`: `cyberspyde-agent.exe` and `version.txt` for the Windows download and update check, plus `assets/` images for the landing page.
- `--ai codex` (with `--codex-url`, `--codex-token-file`, `--codex-model gpt-6.2-terra`, `--codex-effort low`) uses a Codex app server for the coach; `--ai ollama --ai-url http://127.0.0.1:11434 --ai-model ...` uses a local model instead; `--ai off` switches it off. `cyberspyde-relay coach-test <match.json>` times a review.
- `--opendota`: after each game, also fetch replay facts from OpenDota (all ten players, real team fights). Off by default.
- `--team` is optional; without it nobody gets coaching aids. The file is re-read on every connect, so edits apply when a player reconnects.
- Either open TCP port 4747 (players then enter the bare IP, which becomes `ws://<ip>:4747/ws`), or put the relay on `127.0.0.1:4747` behind a reverse proxy with a domain, which becomes `wss://<domain>/ws`.

### Every player: the agent

1. Download and run [Team Link for Windows](https://dota.cyberspyde.uz/download/cyberspyde-agent.exe). The first time, setup takes three short steps: **You** (name, theme, size), **Fine-tune** (layout, side, opacity, what to show, the Dota launch option), and **Team key**. The key is checked with the server on the spot, so a typo shows up right away instead of in game. Then the overlay glides in.

   **Updates install themselves.** On every launch the program asks the team site for its version; if a newer one is there, a small window downloads it, checks its SHA-256 against the site, swaps the program file and restarts. Menu > About > Update now does the same without waiting for a relaunch. `--no-update` turns the check off.

   **Your card after every game.** About a minute after a game ends, a small card slides in next to the overlay: your three most telling facts, your worst moment, and the coach's line for you (it fills in when the coach has written it). It never appears during a game. "Full report" opens that match on the site.

   Settings are saved in `agent.toml` next to the program. Change them any time in game with **Numpad \***. There is no console window; logs go to `agent.log` (or start with `--console`).
   On Windows, find **CYBERSPYDE Team Link** in the notification area (check the hidden icons arrow). Right-click it for **Open settings**, **Show / hide team board**, or **Exit app**. **Ctrl+Alt+F10** opens Settings and **Ctrl+Alt+F9** toggles the board, even when the keyboard has no numpad. **Exit app** in Settings fully stops the program. **Done** only closes Settings.
   To diagnose a connection without starting Dota, use **Settings → General → Copy connection diagnostics** or run the agent with `--check-connection`. The command checks the saved settings and relay sign-in as a viewer. It does not start the overlay or install GSI.
2. The agent finds Dota through Steam and writes `game/dota/cfg/gamestate_integration/gamestate_integration_cyberspyde.cfg`.
3. In Steam, add `-gamestateintegration` to Dota 2's launch options, then restart Dota.
4. In Dota, set Display Mode to **Borderless window**. The overlay can't draw over exclusive fullscreen.

Try it without Dota by selecting **Open offline simulator** in Settings or running `cyberspyde-agent.exe --scenario-demo`.

### Offline voice alerts on Windows

The public Windows executable includes Emma, the speech model, and its runtime.
For a Cargo build without the embedded runtime, install Node.js 20 or later
and run `.\scripts\kokoro\setup.ps1` once. Set
`kokoro_dir` under `[overlay]` in the agent's `agent.toml` to the
`scripts/kokoro` directory. An absolute TOML literal string (single
quotes around the Windows path) or a path relative to `agent.toml` works.
The default is a `kokoro` directory next to `agent.toml`.

Enable voice alerts in the Overlay menu. The agent loads the local model
when the overlay starts and uses British English Emma. Help cues include
the hero and a familiar map area when coordinates are available. The agent
prepares teammate names in the background and combines them with the cached
Emma callouts. The worker drops expired cues. Run the client with `--voice-demo` to check playback
with the team relay disconnected and the panel hidden.

### Hotkeys (change them in the menu)

| Key | Action |
|---|---|
| Numpad * | Open / close the menu. While it's open, drag the overlay anywhere; drag the menu by its title. Both places are remembered |
| Numpad 1 | Need help |
| Numpad 2 | Group up |
| Numpad 3 | Retreat |
| Numpad 4 | Careful, enemies missing |
| Numpad 5 | On my way |
| Numpad 6 | Roshan |
| Numpad 0 | Move mode: drag the overlay, press again to save |
| Numpad . | Hide or show the overlay |

## Builds from your pro friend

Put a `builds.override.json` next to the agent; see `examples/builds.override.example.json`. Entries there win over the legacy database. They can include a `skills` order (`Q W E R`, `T` for a talent); the overlay highlights the pick for your current level. Share the file with the team once, and nobody needs to ask "what do I build?" mid-game again.

The legacy database covers 62 heroes, alphabetically from Abaddon to Monkey King. Heroes after that need override entries.

## Security notes

- The team key is checked by the relay. Traffic to the team server is encrypted (`wss://`, certificate verified). A self-hosted relay on a bare IP uses plain `ws://`, so don't reuse a real password as the key.
- The site's landing page and download are public; the live view, match history, reports and player stats need the team key. The site keeps the key in the browser and sends it in a request header, never in a URL query.
- The GSI receiver listens only on `127.0.0.1` and requires the random token written into Dota's cfg.

## Team Link Simulator

Run the Windows client with `--scenario-demo` to pan around the full sample
map, switch coaching roles, compare Detailed and Compact, and step through
teammate health, help, wards, and observed item events. No Dota or relay session
is required. Camera observations and enemy events in this mode are fixtures.
Live camera detection and validation are still pending.

The mini radar is off by default. Enable it in **Settings → Overlay → Mini
radar**. In the offline simulator, **Mini radar preview** toggles it for that
session. Step to **Enemy visible · BKB observed** to see the marker, then step
to **Enemy left vision** to see it disappear.

Open **CYBERSPYDE Dota 2 Coach** with **Open Coach** in Settings or run
`cyberspyde-agent.exe --coach`.
Choose **Practice a matchup** for an offline duel on the simulator map. The
first lesson is Juggernaut versus Lina. Compare Omnislash on an isolated
target and beside a creep wave. Switch to Nyx against Lina to practise
Carapace timing, or Axe against Sniper to practise Blink and Call range.
Emma guides the opening round. In the next one, choose **Fight**, **Take a
short trade**, or **Back** before hearing her. Step through the exchange,
retry the decision, or revisit a missed lesson from a different position.
Practice progress stays on your PC.

During a match, **Num 7** reports that you can see the opponent in your
hero's supported matchup. Change the binding under **Settings → Hotkeys**.
**Settings → General → Live matchup** accepts more specific observations.
The coach combines them with your own GSI state. A sighting expires after
three seconds or when you mark the opponent out of sight. A brief matchup
lesson appears on your private post-game card when a call was made.

Run `cyberspyde-agent.exe --check-matchups` for a silent offline evaluation
of the bundled model. The practice engine approximates short exchanges and
reports its results on held-out simulations. These scores describe the three
supported lessons. Real matches can include more heroes, items, and spells.

In the team practice scene,
**Step** moves from the initial retreat to a failed plan, a carry escort,
lotus and bounty pickups, a mid push, a reset when enemy sightings expire,
and a checked top Roshan window.
The role picker changes the player's instruction. The offline ranker is fitted
to synthetic coaching preferences, and the drill uses staged map observations.
The Windows download includes Kokoro Emma and its offline model. It extracts
the runtime under your Windows user profile in the background when voice is
enabled. No separate Node.js or model download is needed. Run
`cyberspyde-agent.exe --check-voice` to verify silent offline synthesis.

The drill uses replay-derived anchors for both lotus pools and Roshan pits on
schematic terrain. The anchors come from [gem-dota's map fixtures](https://github.com/whanyu1212/gem-dota/blob/8aec34336f204b36367d9627ee02cf34f4de53d6/tests/test_trace_river_region.py).
The opening-pit behavior follows [Valve's 7.41 notes](https://www.dota2.com/patches/7.41)
and the [7.42a patch](https://www.dota2.com/newsentry/689774670193362169).
The ranker uses original synthetic examples informed by [BSJ's objective-conversion review](https://bsjdota.com/blog/stop-throwing-easy-games-razor-guide/)
and [Team Liquid's tOfu interview](https://teamliquid.com/articles/blast-slam-vi-victory-tofu).

The legacy enemy bridge cannot attest to player visibility. It is excluded
from live recommendations and relay forwarding. Enemy examples in the
simulator are staged observations, including item activation and expiry.

## Not yet built

- Counter-pick suggestions: player-mode GSI doesn't include the enemy draft. Next step: type enemy heroes on the team board and pull matchup data from OpenDota.
- Item icons: the overlay uses short text labels today.
