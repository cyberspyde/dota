//! Offline matchup practice inside the Coach window. The displayed map and
//! exchange log use the same simulation events as the decision exercise.
mod progress;

use crate::duel::{self, Action, Drill, Matchup, Outcome, Position, Verdict};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Stroke, Vec2};
use progress::Misses;
use protocol::CoachingRole;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const ALLY: Color32 = Color32::from_rgb(110, 233, 202);
const ENEMY: Color32 = Color32::from_rgb(255, 151, 124);
const SUBTLE: Color32 = Color32::from_rgb(174, 194, 196);

struct Playback {
    action: Action,
    outcome: Outcome,
    // None is the decision point before either hero has acted.
    event: Option<usize>,
    due: Option<Instant>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Scenario;
    use egui::{epaint::Shape, Event, Modifiers, PointerButton, RawInput};

    fn frame(ctx: &egui::Context, scenario: &mut Scenario, events: Vec<Event>) -> egui::FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 740.0))),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            scenario.ui(
                ctx,
                egui::TextureId::User(51),
                &mut None,
                &mut String::from("compact"),
            )
        })
    }

    fn label(output: &egui::FullOutput, caption: &str) -> Option<Pos2> {
        output.shapes.iter().find_map(|item| {
            if let Shape::Text(text) = &item.shape {
                if text.galley.job.text == caption {
                    return Some(text.pos + text.galley.size() / 2.0);
                }
            }
            None
        })
    }

    fn click(ctx: &egui::Context, scenario: &mut Scenario, caption: &str) -> egui::FullOutput {
        let before = frame(ctx, scenario, vec![]);
        let pos = label(&before, caption).unwrap_or_else(|| panic!("control missing: {caption}"));
        for pressed in [true, false] {
            frame(
                ctx,
                scenario,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        frame(ctx, scenario, vec![])
    }

    #[test]
    fn coach_button_to_omnislash_quiz_replay_and_exit() {
        let ctx = egui::Context::default();
        let mut scenario = Scenario::comeback();
        let output = click(&ctx, &mut scenario, "Practice a matchup");
        assert!(scenario.is_matchup());
        assert!(output.shapes.iter().any(
            |s| matches!(&s.shape, Shape::Mesh(m) if m.texture_id == egui::TextureId::User(51))
        ));
        assert!(label(&output, "Juggernaut vs. Lina").is_some());
        let guided = scenario
            .coach_voice()
            .expect("Emma gives the guided answer");
        assert!(scenario.coach_voice().is_none());
        let first_epoch = scenario.coach_epoch();
        let quiz = click(&ctx, &mut scenario, "Try the paired round");
        assert!(scenario.coach_epoch() != first_epoch);
        assert!(scenario.coach_voice().is_none());
        assert!(label(&quiz, "Your call").is_some());
        assert!(label(&quiz, guided).is_none());
        let answering = click(&ctx, &mut scenario, "Fight");
        assert!(label(&answering, "Your choice · Fight").is_some());
        assert!(scenario.coach_voice().is_some());
        assert!(scenario.coach_voice().is_none());
        let decision_epoch = scenario.coach_epoch();
        let retry = click(&ctx, &mut scenario, "Retry this decision");
        assert!(label(&retry, "Take a short trade").is_some());
        assert_ne!(scenario.coach_epoch(), decision_epoch);
        assert!(scenario.coach_voice().is_none());
        assert!(label(&click(&ctx, &mut scenario, "Back"), "Your choice · Back").is_some());
        click(&ctx, &mut scenario, "‹ Team practice");
        assert!(!scenario.is_matchup());
    }

    #[test]
    fn exchange_pauses_at_decisive_event_and_retries_the_same_position() {
        let now = Instant::now();
        let mut practice = Practice::new(None);
        let d = practice.round;
        practice.decide(Action::Fight, now);
        let play = practice.playback.as_mut().unwrap();
        let stop = play.outcome.decisive;
        for _ in 0..=stop {
            play.next(now);
        }
        assert_eq!(play.event, Some(stop));
        assert!(play.due.is_none());
        let hp = play.outcome.enemy_hp;
        practice.retry();
        assert_eq!(d, practice.round);
        practice.decide(Action::Back, now);
        assert_ne!(hp, practice.playback.as_ref().unwrap().outcome.enemy_hp);
    }

    #[test]
    fn missed_decisions_persist_across_sessions_and_review_changes_position() {
        let dir = std::env::temp_dir().join(format!(
            "cyberspyde-duel-progress-test-{}",
            std::process::id()
        ));
        std::fs::create_dir(&dir).unwrap();
        let mut practice = Practice::new(Some(dir.clone()));
        let now = Instant::now();
        let mut recorded = None;
        for seed in 1..160 {
            let d = duel::drill(Matchup::AxeSniper, seed);
            practice.start(d, false);
            let Some(best) = practice.verdict.best else {
                continue;
            };
            let Some(wrong) = Action::ALL
                .into_iter()
                .find(|&a| a != best && !duel::simulate(&d, a).success)
            else {
                continue;
            };
            practice.decide(wrong, now);
            practice.retry();
            practice.decide(wrong, now);
            recorded = Some((d, best));
            break;
        }
        let (original, expected) = recorded.expect("at least one unsafe initiation");
        let mut reopened = Practice::new(Some(dir.clone()));
        assert_eq!(reopened.misses.lessons, vec![original]);
        assert!(reopened.misses.error.is_none());
        reopened.review_miss();
        assert!(!reopened.guided && reopened.take_voice().is_none());
        assert_eq!(reopened.verdict.best, Some(expected));
        assert_eq!(reopened.round.matchup, original.matchup);
        assert!(reopened.round.distance != original.distance || reopened.orientation);
        for entry in std::fs::read_dir(&dir).unwrap() {
            std::fs::remove_file(entry.unwrap().path()).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}

impl Playback {
    fn next(&mut self, now: Instant) {
        let index = self.event.map_or(0, |n| n + 1);
        let Some(event) = self.outcome.events.get(index) else {
            self.due = None;
            return;
        };
        self.event = Some(index);
        self.due = if index == self.outcome.decisive || self.due.is_none() {
            None
        } else {
            self.outcome.events.get(index + 1)
                .map(|next| now + Duration::from_millis(next.ms.saturating_sub(event.ms).clamp(420, 1400) as u64))
        };
    }

    fn finished(&self) -> bool {
        self.event.map_or(self.outcome.events.is_empty(), |n| {
            n + 1 >= self.outcome.events.len()
        })
    }
}

fn objective(kind: Matchup) -> &'static str {
    match kind {
        Matchup::NyxLina => "Survive Lina’s burst and find a chance to turn.",
        Matchup::JuggernautLina => "Find an opening where Omnislash stays on Lina.",
        Matchup::AxeSniper => "Reach Sniper with a usable initiation, or get out safely.",
    }
}

pub struct Practice {
    round: Drill,
    verdict: Verdict,
    guided: bool,
    voice: Option<&'static str>,
    playback: Option<Playback>,
    misses: Misses,
    review_cursor: usize,
    // A retry can compare counterfactuals but cannot grade the same question twice.
    graded: bool,
    orientation: bool,
    generation: u64,
}

impl Practice {
    pub fn new(directory: Option<PathBuf>) -> Self {
        let round = duel::drill(Matchup::JuggernautLina, 0);
        let verdict = duel::assess(&round);
        Self {
            round,
            voice: Some(verdict.voice),
            verdict,
            guided: true,
            misses: Misses::load(directory),
            playback: None,
            review_cursor: 0,
            graded: false,
            orientation: false,
            generation: 0,
        }
    }

    pub fn take_voice(&mut self) -> Option<&'static str> {
        self.voice.take()
    }
    pub fn epoch(&self) -> u64 {
        self.generation
    }

    fn start(&mut self, round: Drill, guided: bool) {
        self.round = round;
        self.verdict = duel::assess(&self.round);
        self.guided = guided;
        self.voice = guided.then_some(self.verdict.voice);
        self.playback = None;
        self.graded = false;
        self.generation = self.generation.wrapping_add(1);
    }

    fn decide(&mut self, action: Action, now: Instant) {
        if self.playback.is_some() {
            return;
        }
        let outcome = duel::simulate(&self.round, action);
        if !self.guided && !self.graded {
            if self.verdict.best.is_some_and(|best| best != action) && !outcome.success {
                self.misses.remember(self.round);
            }
            self.voice = Some(self.verdict.voice);
        }
        self.graded = true;
        self.playback = Some(Playback {
            action,
            outcome,
            event: None,
            due: Some(now),
        });
    }

    fn retry(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.playback = None;
        self.voice = None;
    }

    fn next_round(&mut self) {
        let seed = self.round.seed.wrapping_add(1);
        self.orientation = !self.orientation;
        self.start(duel::drill(self.round.matchup, seed), false);
    }

    fn review_miss(&mut self) {
        if self.misses.lessons.is_empty() {
            return;
        }
        let original = self.misses.lessons[self.review_cursor % self.misses.lessons.len()];
        self.review_cursor = self.review_cursor.wrapping_add(1);
        let expected = duel::assess(&original);
        // Test the same deciding factor from a new starting distance. Avoid
        // silently crossing a cast-range boundary and teaching a different lesson.
        let mut fresh = original;
        for offset in [90_i32, -90, 35, -35] {
            let mut candidate = original;
            candidate.distance = (i32::from(original.distance) + offset).clamp(1, 2400) as u16;
            let advice = duel::assess(&candidate);
            if (advice.best, advice.voice) == (expected.best, expected.voice) {
                fresh = candidate;
                break;
            }
        }
        self.orientation = !self.orientation;
        self.start(fresh, false);
    }

    /// Returns true when the user returns to the team drill.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        terrain: egui::TextureId,
        now: Instant,
        role: &mut Option<CoachingRole>,
    ) -> bool {
        let mut leave = false;
        if let Some(playback) = &mut self.playback {
            if playback.due.is_some_and(|when| now >= when) {
                playback.next(now);
            }
            if let Some(when) = playback.due {
                ctx.request_repaint_after(when.saturating_duration_since(now));
            }
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(20, 29, 32))
                    .inner_margin(14),
            )
            .show(ctx, |ui| {
                ui.style_mut().visuals = egui::Visuals::dark();
                egui::ScrollArea::vertical()
                    .id_salt("practice_scroller")
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("‹ Team practice").clicked() {
                                leave = true;
                            }
                            ui.heading("Practice a matchup");
                            ui.label(
                                RichText::new(format!("Offline · patch {}", duel::PATCH))
                                    .color(SUBTLE),
                            );
                        });
                        self.selectors(ui, role);
                        ui.separator();
                        if ui.available_width() >= 770.0 {
                            ui.columns(2, |columns| {
                                self.situation(&mut columns[0], terrain);
                                self.decisions(&mut columns[1], now);
                            });
                        } else {
                            self.situation(ui, terrain);
                            self.decisions(ui, now);
                        }
                        if let Some(error) = &self.misses.error {
                            ui.colored_label(ENEMY, error);
                        }
                    });
            });
        leave
    }

    fn selectors(&mut self, ui: &mut egui::Ui, role: &mut Option<CoachingRole>) {
        let mut matchup = self.round.matchup;
        let mut review_missed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Your hero");
            egui::ComboBox::from_id_salt("practice_hero")
                .selected_text(self.round.hero())
                .show_ui(ui, |ui| {
                    for kind in Matchup::ALL {
                        let first = duel::drill(kind, 0);
                        ui.selectable_value(&mut matchup, kind, first.hero());
                    }
                });
            ui.label("Opponent");
            egui::ComboBox::from_id_salt("practice_opponent")
                .selected_text(self.round.enemy())
                .show_ui(ui, |ui| {
                    // Offer the authored encounters; never synthesize an unsupported matchup.
                    for kind in Matchup::ALL {
                        let other = duel::drill(kind, 0);
                        if other.hero() == self.round.hero() {
                            ui.selectable_value(&mut matchup, kind, other.enemy());
                        }
                    }
                });
            let review = format!("Review missed ({})", self.misses.lessons.len());
            if ui
                .add_enabled(!self.misses.lessons.is_empty(), egui::Button::new(review))
                .clicked()
            {
                review_missed = true;
            }
        });
        if matchup != self.round.matchup {
            self.start(duel::drill(matchup, 0), true);
        }
        if review_missed {
            self.review_miss();
        }
        ui.collapsing("Supported matchups", |ui| {
            for kind in Matchup::ALL {
                let round = duel::drill(kind, 0);
                if ui
                    .selectable_label(
                        self.round.matchup == kind,
                        format!("{} vs. {}", round.hero(), round.enemy()),
                    )
                    .clicked()
                {
                    self.start(round, true);
                }
                ui.small(objective(kind));
            }
        });
        ui.collapsing("Role focus", |ui| {
            let default = match self.round.matchup {
                Matchup::JuggernautLina => CoachingRole::Carry,
                Matchup::NyxLina => CoachingRole::SoftSupport,
                Matchup::AxeSniper => CoachingRole::Offlane,
            };
            crate::scenario::role_picker(ui, role, default);
            ui.label(match role.unwrap_or(default) {
                CoachingRole::Carry => {
                    "Decide whether committing your damage will finish the target."
                }
                CoachingRole::Mid => {
                    "Find the spell or range advantage that lets you win a short trade."
                }
                CoachingRole::Offlane => {
                    "Check that you can reach and disable the target before you commit."
                }
                CoachingRole::SoftSupport => {
                    "Look for one interruption, then decide whether to turn or leave."
                }
                CoachingRole::HardSupport => {
                    "Practise leaving alive when trading another hit puts you at risk."
                }
                CoachingRole::Neutral => "Identify one fact that changes your decision.",
            });
        });
    }

    fn situation(&mut self, ui: &mut egui::Ui, terrain: egui::TextureId) {
        ui.heading(format!("{} vs. {}", self.round.hero(), self.round.enemy()));
        ui.label(objective(self.round.matchup));
        ui.add_space(6.0);
        self.map(ui, terrain);
        ui.label(format!(
            "Level {} · {} HP · {} mana",
            self.round.level, self.round.hp, self.round.mana
        ));
        let skill = if self.round.spell_ready {
            "ready"
        } else {
            "on cooldown"
        };
        ui.label(format!(
            "{} · rank {} · {skill}",
            self.round.spell_name(),
            self.round.skill_rank
        ));
        let item = if !self.round.has_item {
            "not equipped".into()
        } else if self.round.item_lockout_ms > 0 {
            format!(
                "damage lockout, {:.1} s",
                f32::from(self.round.item_lockout_ms) / 1000.0
            )
        } else if !self.round.item_ready {
            "on cooldown".into()
        } else if self.round.matchup == Matchup::NyxLina {
            format!("{} charges", self.round.item_charges)
        } else {
            "ready".into()
        };
        ui.label(format!("{} · {item}", self.round.item_name()));
        if self.round.enemy_visible {
            ui.label(format!(
                "{} · level {} · {} HP · {} units away",
                self.round.enemy(),
                self.round.enemy_level,
                self.round.enemy_hp,
                self.round.distance
            ));
            if self.round.matchup == Matchup::NyxLina && self.round.incoming_spell {
                ui.label("Lina’s wave is coming toward you.");
            }
            if self.round.matchup == Matchup::JuggernautLina {
                ui.label(format!(
                    "Nearby enemy creeps · {}",
                    self.round.nearby_creeps
                ));
            }
        } else {
            ui.label("Opponent out of vision.");
        }
        match (
            self.round.enemy_visible && self.round.enemy_item_known,
            self.round.enemy_item_ready,
        ) {
            (true, Some(true)) => {
                ui.label("Enemy Force Staff observed ready.");
            }
            (true, Some(false)) => {
                ui.label("Enemy Force Staff observed unavailable.");
            }
            (true, None) => {
                ui.label("Enemy Force Staff seen · readiness unknown.");
            }
            (false, _) => {}
        }
        ui.collapsing("Change the setup", |ui| {
            let mut next = self.round;
            let mut pos = next.position;
            ui.horizontal_wrapped(|ui| {
                ui.label("Starting distance");
                for option in Position::ALL {
                    ui.selectable_value(&mut pos, option, option.label());
                }
            });
            if pos != next.position {
                next.set_position(pos);
            }
            let item = next.item_name();
            ui.checkbox(&mut next.has_item, format!("Equip {item}"));
            ui.add_enabled_ui(next.has_item, |ui| {
                ui.checkbox(&mut next.item_ready, "Item off cooldown");
                if next.matchup == Matchup::NyxLina {
                    ui.add(egui::Slider::new(&mut next.item_charges, 0..=20).text("Wand charges"));
                }
                if next.matchup == Matchup::AxeSniper {
                    let mut locked = next.item_lockout_ms > 0;
                    if ui.checkbox(&mut locked, "Recently hit by Sniper").changed() {
                        next.item_lockout_ms = if locked { 3000 } else { 0 };
                    }
                }
            });
            let spell = next.spell_name();
            ui.checkbox(&mut next.spell_ready, format!("{spell} off cooldown"));
            ui.add(egui::Slider::new(&mut next.mana, 0..=1200).text("Mana"));
            if next.matchup == Matchup::JuggernautLina {
                ui.add(
                    egui::Slider::new(&mut next.nearby_creeps, 0..=6).text("Nearby enemy creeps"),
                );
            }
            ui.checkbox(&mut next.enemy_visible, "Opponent visible");
            ui.add_enabled_ui(next.enemy_visible, |ui| {
                ui.checkbox(&mut next.enemy_item_known, "Enemy Force Staff observed");
                ui.add_enabled_ui(next.enemy_item_known, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Force Staff");
                        ui.selectable_value(&mut next.enemy_item_ready, Some(true), "Ready");
                        ui.selectable_value(&mut next.enemy_item_ready, Some(false), "Unavailable");
                        ui.selectable_value(&mut next.enemy_item_ready, None, "Unknown");
                    });
                });
            });
            if next != self.round {
                self.start(next, self.guided);
            }
        });
    }

    fn decisions(&mut self, ui: &mut egui::Ui, now: Instant) {
        ui.heading(if self.guided {
            "Guided round"
        } else {
            "Your call"
        });
        let reveal = self.guided || self.playback.is_some();
        if reveal {
            ui.label(RichText::new(self.verdict.label()).color(ALLY).strong());
            ui.label(self.verdict.voice);
            ui.small(&self.verdict.reason);
        } else {
            ui.label("Can you take this fight with your current tools?");
        }
        if self.playback.is_none() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for action in Action::ALL {
                    if ui.button(action.label()).clicked() {
                        self.decide(action, now);
                    }
                }
            });
        } else if let Some(playback) = &mut self.playback {
            ui.separator();
            ui.strong(format!("Your choice · {}", playback.action.label()));
            let finished = playback.finished();
            let stopped = playback.event == Some(playback.outcome.decisive);
            if stopped {
                ui.colored_label(ALLY, "Decisive moment");
            }
            if let Some(i) = playback.event {
                let e = &playback.outcome.events[i];
                ui.label(format!("{:.2} s · {}", e.ms as f32 / 1000.0, e.text));
                if self.round.enemy_visible {
                    ui.small(format!(
                        "You {} HP · {} {} HP · {} units apart",
                        e.hp,
                        self.round.enemy(),
                        e.enemy_hp,
                        e.distance
                    ));
                } else {
                    ui.small(format!("You {} HP", e.hp));
                }
            }
            if finished {
                ui.label(&playback.outcome.summary);
                if !self.guided {
                    ui.strong(match self.verdict.best {
                        None => "Ungraded · the evidence was incomplete or the exchange too close.",
                        Some(best) if best == playback.action => {
                            "You read this position correctly."
                        }
                        Some(_) if playback.outcome.success => {
                            "Your choice also worked in this exchange."
                        }
                        Some(_) => "Try the coach’s line from the same decision.",
                    });
                }
            } else {
                ui.horizontal(|ui| {
                    if ui
                        .button(if playback.due.is_some() {
                            "Pause"
                        } else {
                            "Play"
                        })
                        .clicked()
                    {
                        playback.due = playback.due.is_none().then_some(now);
                    }
                    if ui.button("Step").clicked() {
                        playback.due = None;
                        playback.next(now);
                    }
                });
            }
            if ui.button("Retry this decision").clicked() {
                self.retry();
            }
        }
        if reveal {
            ui.separator();
            ui.label(RichText::new("What you can do now").strong());
            ui.label(&self.verdict.counter);
            if !self.verdict.purchase.is_empty() {
                ui.collapsing("Next purchase", |ui| {
                    ui.label(&self.verdict.purchase);
                });
            }
        }
        ui.add_space(10.0);
        if ui
            .button(if self.guided {
                "Try the paired round"
            } else {
                "Next situation"
            })
            .clicked()
        {
            self.next_round();
        }
        if !self.guided && ui.small_button("Replay guided example").clicked() {
            self.start(duel::drill(self.round.matchup, 0), true);
        }
    }

    fn map(&self, ui: &mut egui::Ui, terrain: egui::TextureId) {
        let width = ui.available_width().max(1.0);
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(width, (width * 0.52).clamp(100.0, 250.0)),
            egui::Sense::hover(),
        );
        let p = ui.painter_at(rect);
        // A close view of the simulator's original mid-lane terrain. Use a fixed
        // world scale throughout the exchange so changes of distance are visible.
        let uv = Rect::from_min_max(Pos2::new(0.38, 0.445), Pos2::new(0.62, 0.565));
        p.image(terrain, rect, uv, Color32::from_gray(173));
        let event = self
            .playback
            .as_ref()
            .and_then(|r| r.event.map(|n| &r.outcome.events[n]));
        let distance = if self.round.enemy_visible {
            event.map_or(self.round.distance, |e| e.distance)
        } else {
            450
        };
        let sign = if self.orientation { -1.0 } else { 1.0 };
        let enemy = rect.center() + Vec2::new(sign * width * 0.18, -rect.height() * 0.04);
        let dx = (f32::from(distance) / 2700.0 * width).min(width * 0.59);
        let ally = enemy + Vec2::new(-sign * dx, rect.height() * 0.1);
        let ink = Color32::from_black_alpha(220);
        let label = |at: Pos2, text: &str, color: Color32| {
            let galley = p.layout_no_wrap(text.into(), FontId::proportional(13.0), color);
            let badge = Rect::from_center_size(at, galley.size()).expand2(Vec2::new(4.0, 2.0));
            let pad = (badge.width() / 2.0).min(rect.width() / 2.0);
            let center = Pos2::new(at.x.clamp(rect.left() + pad, rect.right() - pad), at.y);
            p.rect_filled(Rect::from_center_size(center, badge.size()), 3.0, ink);
            p.galley(center - galley.size() / 2.0, galley, color);
        };
        let bar = |at: Pos2, remaining: u16, initial: u16, color: Color32| {
            let bounds = Rect::from_center_size(at, Vec2::new(44.0, 4.0));
            p.rect_filled(bounds, 2.0, ink);
            let fraction = (f32::from(remaining) / f32::from(initial.max(1))).clamp(0.0, 1.0);
            p.rect_filled(
                Rect::from_min_size(bounds.min, Vec2::new(44.0 * fraction, 4.0)),
                2.0,
                color,
            );
        };
        if self.round.enemy_visible {
            p.line_segment(
                [ally, enemy],
                Stroke::new(1.0_f32, Color32::from_white_alpha(155)),
            );
            if self.round.matchup == Matchup::JuggernautLina {
                for i in 0..self.round.nearby_creeps.min(6) {
                    let a = std::f32::consts::TAU * f32::from(i) / 6.0;
                    let pos = enemy + Vec2::new(a.cos() * 24.0, a.sin() * 18.0);
                    p.rect_filled(
                        Rect::from_center_size(pos, Vec2::splat(5.0)),
                        1.0,
                        Color32::GOLD,
                    );
                }
            }
            crate::map::enemy_marker(&p, enemy, 7.0);
            bar(
                enemy - Vec2::new(0.0, 12.0),
                event.map_or(self.round.enemy_hp, |e| e.enemy_hp),
                self.round.enemy_hp,
                ENEMY,
            );
            label(enemy - Vec2::new(0.0, 26.0), self.round.enemy(), ENEMY);
        }
        p.circle_filled(ally, 7.0, ALLY);
        p.circle_stroke(ally, 8.0, Stroke::new(2.0_f32, ink));
        bar(
            ally + Vec2::new(0.0, 11.0),
            event.map_or(self.round.hp, |e| e.hp),
            self.round.hp,
            ALLY,
        );
        label(ally + Vec2::new(0.0, 22.0), self.round.hero(), ALLY);
        let stamp = event.map_or(0.0, |e| e.ms as f32 / 1000.0);
        let timer = Rect::from_min_size(rect.left_top() + Vec2::splat(6.0), Vec2::new(57.0, 19.0));
        p.rect_filled(timer, 3.0, ink);
        p.text(
            timer.center(),
            Align2::CENTER_CENTER,
            format!("{stamp:.2} s"),
            FontId::monospace(12.0),
            Color32::WHITE,
        );
    }
}
