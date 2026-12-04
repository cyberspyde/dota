//! Automatic callouts with a local Kokoro worker.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Minimum silence between spoken cues.
const REPEAT_COOLDOWN: Duration = Duration::from_secs(12);

/// A voice callout the overlay can trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VoiceLine {
    /// Roshan is being attacked — everyone should rush.
    RoshanAttacked,
    /// A teammate is losing a lane badly — the lane needs help.
    LaneNeedsHelp,
    /// A teammate is under attack and needs backup.
    MateNeedsHelp,
    /// Two or more teammates are dead — play safe.
    TeamDown,
    /// Roshan is dead — aegis is up for grabs.
    RoshanDown,
    /// Enemy BKB / Glimmer / Shadow Blade is ready — fight window closing.
    EnemyUp,
}

impl VoiceLine {
    /// The English sentence spoken by the TTS engine.
    pub fn text(self) -> &'static str {
        match self {
            VoiceLine::RoshanAttacked => "Roshan is being attacked, rush to the pit!",
            VoiceLine::LaneNeedsHelp => "A lane is losing, that lane needs help!",
            VoiceLine::MateNeedsHelp => "Teammate under attack, go help!",
            VoiceLine::RoshanDown => "Roshan is down, aegis is up!",
            VoiceLine::TeamDown => "Two teammates down, play safe!",
            VoiceLine::EnemyUp => "Enemy has a fight block ready, be careful!",
        }
    }
}

/// Tracks which voice lines have been spoken and when, so the same line
/// does not repeat every frame.
#[derive(Default)]
pub struct VoiceTracker {
    last_spoken: Option<Instant>,
}

impl VoiceTracker {
    /// Returns the lines that should be spoken right now (at most one per
    /// frame, most urgent first), and records them.
    pub fn due(&mut self, now: Instant, candidates: &[VoiceLine]) -> Option<VoiceLine> {
        if self.last_spoken.is_some_and(|at| now.duration_since(at) < REPEAT_COOLDOWN) {
            return None;
        }
        let priority: &[VoiceLine] = &[
            VoiceLine::MateNeedsHelp,
            VoiceLine::RoshanAttacked,
            VoiceLine::EnemyUp,
            VoiceLine::LaneNeedsHelp,
            VoiceLine::TeamDown,
            VoiceLine::RoshanDown,
        ];
        for line in priority {
            if !candidates.contains(line) {
                continue;
            }
            self.last_spoken = Some(now);
            return Some(*line);
        }
        None
    }
}

/// Approximate map labels. Leave out the location when position or side
/// cannot support a useful callout.
pub fn help_area(position: Option<(f32, f32)>, team: &str) -> Option<&'static str> {
    let (x, y) = position.filter(|(x, y)| x.is_finite() && y.is_finite())?;
    let base = if x < -5100.0 && y < -4900.0 {
        Some("radiant")
    } else if x > 4900.0 && y > 5100.0 {
        Some("dire")
    } else {
        None
    };
    if let Some(base) = base {
        return match team {
            "radiant" | "dire" if team == base => Some("base"),
            "radiant" | "dire" => Some("enemy base"),
            _ => None,
        };
    }
    match y - x {
        offset if offset >= 3400.0 => Some("top"),
        offset if offset <= -3400.0 => Some("bottom"),
        offset if offset.abs() <= 1500.0 && x.abs().max(y.abs()) < 5000.0 => Some("mid"),
        _ => None,
    }
}

/// Keeps the model warm in a child process for the lifetime of the overlay.
pub struct Kokoro {
    child: std::process::Child,
    cues: std::sync::mpsc::SyncSender<String>,
    primed: std::cell::RefCell<std::collections::HashSet<String>>,
}

impl Kokoro {
    #[cfg(windows)]
    pub fn start(directory: &std::path::Path) -> std::io::Result<Self> {
        use std::io::{BufRead, BufReader, Write};
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        use std::sync::mpsc;

        let directory = crate::voice_bundle::directory(directory)?;
        let script = directory.join("speak.mjs").canonicalize()?;
        let portable = directory.join("node.exe");
        let node = if portable.is_file() { portable } else { "node.exe".into() };
        let mut child = Command::new(node)
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()?;
        let mut input = child.stdin.take().expect("piped stdin");
        let output = child.stdout.take().expect("piped stdout");
        let errors = child.stderr.take().expect("piped stderr");
        let (cues, pending) = mpsc::sync_channel::<String>(2);
        std::thread::spawn(move || {
            for cue in pending {
                if let Err(error) = writeln!(input, "{cue}") {
                    tracing::warn!("Kokoro input closed: {error}");
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                tracing::info!("{line}");
            }
        });
        std::thread::spawn(move || {
            for line in BufReader::new(errors).lines().map_while(Result::ok) {
                tracing::warn!("{line}");
            }
        });
        Ok(Self { child, cues, primed: Default::default() })
    }

    #[cfg(not(windows))]
    pub fn start(_directory: &std::path::Path) -> std::io::Result<Self> {
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "Kokoro playback requires Windows"))
    }

    pub fn prime(&self, names: Vec<String>) {
        let mut primed = self.primed.borrow_mut();
        let names: Vec<_> = names.into_iter().filter(|name| !primed.contains(name)).collect();
        if !names.is_empty() && self.send(serde_json::json!({ "prime": names })) {
            primed.extend(names);
        }
    }

    pub fn help(&self, hero: &str, area: Option<&str>) {
        let queued = protocol::now_ms();
        self.send(serde_json::json!({ "hero": hero, "area": area, "queued": queued, "expires": queued + 4_000 }));
    }

    pub fn speak(&self, text: &str) {
        let queued = protocol::now_ms();
        self.send(serde_json::json!({ "text": text, "queued": queued, "expires": queued + 4_000 }));
    }

    pub fn coach(&self, text: &str) {
        let queued = protocol::now_ms();
        self.send(serde_json::json!({ "text": text, "coach": true, "queued": queued, "expires": queued + 15_000 }));
    }

    pub fn cancel_coach(&self) -> bool {
        self.send(serde_json::json!({ "cancelCoach": true }))
    }

    fn send(&self, cue: serde_json::Value) -> bool {
        match self.cues.try_send(cue.to_string()) {
            Ok(()) => true,
            Err(std::sync::mpsc::TrySendError::Full(_)) => {
                tracing::debug!("Kokoro input is busy");
                false
            }
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                tracing::debug!("Kokoro is unavailable");
                false
            }
        }
    }
}

#[cfg(windows)]
pub fn check(configured: &std::path::Path) -> std::io::Result<String> {
    use std::os::windows::process::CommandExt;
    let directory = crate::voice_bundle::directory(configured)?;
    let portable = directory.join("node.exe");
    let node = if portable.is_file() { portable } else { "node.exe".into() };
    let output = std::process::Command::new(node)
        .arg(directory.join("speak.mjs")).arg("--check")
        .creation_flags(crate::voice_bundle::NO_WINDOW).output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(String::from_utf8_lossy(&output.stderr).into_owned()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

#[cfg(not(windows))]
pub fn check(_configured: &std::path::Path) -> std::io::Result<String> {
    Err(std::io::Error::other("Offline Emma requires Windows"))
}

impl Drop for Kokoro {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Global "voice enabled" flag, toggled from the menu.
static VOICE_ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    VOICE_ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    VOICE_ENABLED.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_lines_have_english_text() {
        assert!(VoiceLine::RoshanAttacked.text().contains("Roshan"));
        assert!(VoiceLine::LaneNeedsHelp.text().contains("help"));
        assert!(VoiceLine::MateNeedsHelp.text().contains("help"));
        assert!(VoiceLine::RoshanDown.text().contains("aegis"));
    }

    #[test]
    fn help_areas_use_lane_names_and_respect_team_side() {
        assert_eq!(help_area(Some((-4700.0, 4300.0)), "radiant"), Some("top"));
        assert_eq!(help_area(Some((4300.0, -4700.0)), "radiant"), Some("bottom"));
        assert_eq!(help_area(Some((600.0, 800.0)), "radiant"), Some("mid"));
        assert_eq!(help_area(Some((-6200.0, -6000.0)), "radiant"), Some("base"));
        assert_eq!(help_area(Some((-6200.0, -6000.0)), "dire"), Some("enemy base"));
        assert_eq!(help_area(Some((1000.0, 3200.0)), "radiant"), None);
        assert_eq!(help_area(Some((f32::NAN, 0.0)), "radiant"), None);
        assert_eq!(help_area(None, "radiant"), None);
    }

    #[test]
    fn tracker_prevents_immediate_repeat() {
        let now = Instant::now();
        let mut t = VoiceTracker::default();
        let cands = vec![VoiceLine::RoshanAttacked, VoiceLine::MateNeedsHelp];
        assert_eq!(t.due(now, &cands), Some(VoiceLine::MateNeedsHelp));
        assert_eq!(t.due(now, &cands), None);
    }

    #[test]
    fn tracker_allows_repeat_after_cooldown() {
        let now = Instant::now();
        let mut t = VoiceTracker::default();
        let cands = vec![VoiceLine::RoshanAttacked];
        assert_eq!(t.due(now, &cands), Some(VoiceLine::RoshanAttacked));
        let later = now + REPEAT_COOLDOWN + Duration::from_secs(1);
        assert_eq!(t.due(later, &cands), Some(VoiceLine::RoshanAttacked));
    }
}
