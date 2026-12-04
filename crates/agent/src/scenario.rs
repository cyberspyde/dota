use std::{collections::HashSet, path::PathBuf, time::{Duration, Instant}};
use eframe::egui::{self, Color32, Rect, Sense, Stroke, Vec2};
use protocol::{CalloutKind, CoachingRole, EnemyWard, PlayerState, ServerMsg, hero_display};

use crate::{comeback::{Drill, FRAMES}, demo, duel_ui::Practice, map, team::{Mate, Team}};

pub const ROLES: &[(CoachingRole, &str)] = &[
    (CoachingRole::Neutral, "Neutral"), (CoachingRole::Carry, "Carry"),
    (CoachingRole::Mid, "Mid"), (CoachingRole::Offlane, "Offlane"),
    (CoachingRole::SoftSupport, "Soft support"), (CoachingRole::HardSupport, "Hard support"),
];

const STAGES: &[&str] = &[
    "Carry on camera", "Two allies on camera", "Pan away", "Off-screen help",
    "Ward sighting", "Enemy visible · BKB observed", "Enemy left vision", "Post-game review",
];
const CARRY: (f32, f32) = (-4900.0, 4800.0);
const MID: (f32, f32) = (0.0, 0.0);
const WARD: (f32, f32) = (-4400.0, 4000.0);
const ENEMY_HERO: &str = "faceless_void";
const ENEMY_POSITION: (f32, f32) = (2500.0, -2500.0);

pub struct Scenario {
    stage: usize,
    since: Instant,
    playing: bool,
    radar_preview: bool,
    drill: Option<Drill>,
    practice: Option<Practice>,
    practice_dir: Option<PathBuf>,
    practicing: bool,
    course_epoch: u64,
    entered: bool,
    center: (f32, f32),
    last_frame: Option<Instant>,
    actors: Vec<(u32, PlayerState)>,
}

impl Default for Scenario {
    fn default() -> Self {
        Self {
            stage: 0, since: Instant::now(), playing: false, radar_preview: false, drill: None,
            practice: None, practice_dir: None, practicing: false, course_epoch: 0, entered: true, center: CARRY,
            last_frame: None,
            actors: vec![
                (1001, demo::hero("juggernaut", 13, CARRY.0, CARRY.1, &["phase_boots", "bfury"])),
                (1002, demo::hero("lich", 9, CARRY.0 + 900.0, CARRY.1 - 600.0, &["glimmer_cape", "ward_observer"])),
                (1003, demo::hero("lina", 12, MID.0, MID.1, &["cyclone"])),
                (1004, demo::hero("axe", 11, 4600.0, -4300.0, &["blink"])),
            ],
        }
    }
}

impl Scenario {
    pub fn comeback() -> Self {
        Self { drill: Some(Drill::default()), ..Self::default() }
    }

    pub fn coach_with_progress(directory: PathBuf) -> Self {
        Self { practice_dir: Some(directory), ..Self::comeback() }
    }

    pub fn is_matchup(&self) -> bool {
        self.practicing
    }

    pub fn coach_epoch(&self) -> u64 {
        self.course_epoch.wrapping_add(self.practice.as_ref().map_or(0, Practice::epoch))
    }

    pub fn is_comeback(&self) -> bool {
        self.drill.is_some()
    }

    pub fn coach_voice(&mut self) -> Option<&'static str> {
        if self.practicing {
            return self.practice.as_mut()?.take_voice();
        }
        self.drill.as_mut()?.speak_due(self.stage, self.since)
    }

    pub fn coach_voice_lines(&self) -> Vec<String> {
        let mut lines = self.drill.as_ref().map_or_else(Vec::new, Drill::voice_lines);
        if self.is_comeback() { lines.extend(crate::duel::voice_lines()); }
        lines
    }

    fn stage_count(&self) -> usize {
        if self.is_comeback() { FRAMES.len() } else { STAGES.len() }
    }

    fn go(&mut self, stage: usize, now: Instant) {
        self.course_epoch = self.course_epoch.wrapping_add(1);
        self.stage = stage;
        self.since = now;
        self.entered = true;
        if let Some(drill) = &mut self.drill {
            drill.reset_voice();
            self.center = FRAMES[stage].carry;
        } else {
            self.center = [CARRY, CARRY, MID, MID, MID, MID, MID, MID][stage];
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, terrain: egui::TextureId, role: &mut Option<CoachingRole>, compact: &mut String) {
        let now = Instant::now();
        if self.practicing {
            let practice = self.practice.as_mut().expect("active matchup");
            if practice.ui(ctx, terrain, now, role) {
                self.practicing = false;
                self.course_epoch = self.course_epoch.wrapping_add(1);
                self.since = now;
                self.entered = true;
            }
            return;
        }
        if self.is_comeback() && ctx.input(|input| input.key_pressed(egui::Key::ArrowRight)) {
            self.playing = false;
            self.go((self.stage + 1) % self.stage_count(), now);
        }
        if self.playing && now.duration_since(self.since) >= Duration::from_secs(5) {
            let next = (self.stage + 1) % self.stage_count();
            self.go(next, now);
            if next == self.stage_count() - 1 { self.playing = false; }
        }
        let panel_width = (ctx.screen_rect().width() - 326.0).max(480.0);
        egui::SidePanel::left("scenario_map").resizable(false).exact_width(panel_width)
            .frame(egui::Frame::new().fill(Color32::from_rgb(20, 29, 32)).inner_margin(12))
            .show(ctx, |ui| {
            // The map panel is dark even when the overlay uses a light theme.
            ui.style_mut().visuals = egui::Visuals::dark();
            ui.horizontal(|ui| {
                ui.heading(if self.is_comeback() { "Coach" } else { "Team Link Simulator" });
                if self.is_comeback() && ui.button("Practice a matchup").clicked() {
                    self.practice.get_or_insert_with(|| Practice::new(self.practice_dir.clone()));
                    self.practicing = true;
                    self.playing = false;
                    self.course_epoch = self.course_epoch.wrapping_add(1);
                    ctx.request_repaint();
                }
                if ui.button(if self.playing { "Pause" } else { "Play" }).clicked() {
                    self.playing = !self.playing;
                    self.since = now;
                }
                if ui.button("Step").clicked() {
                    self.playing = false;
                    self.go((self.stage + 1) % self.stage_count(), now);
                }
                if ui.button("Restart").clicked() { self.go(0, now); }
            });
            ui.horizontal(|ui| {
                role_picker(ui, role, CoachingRole::HardSupport);
                ui.selectable_value(compact, "detailed".into(), "Detailed");
                ui.selectable_value(compact, "compact".into(), "Compact");
                ui.label(if self.is_comeback() { FRAMES[self.stage].title } else { STAGES[self.stage] });
            });
            if let Some(drill) = &self.drill {
                drill.card(ui, self.stage, role.unwrap_or(CoachingRole::HardSupport));
            }
            ui.horizontal(|ui| {
                let hint = if self.is_comeback() { "Drag to pan · Right arrow steps" } else { "Click or drag the map to pan" };
                ui.label(egui::RichText::new(hint).color(Color32::from_rgb(165, 186, 190)).size(12.0));
                ui.checkbox(&mut self.radar_preview, "Mini radar preview");
            });
            ui.add_space(4.0);
            let size = ui.available_width().min(ui.available_height()).max(0.0);
            let (map, interaction) = ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), size),
                egui::Layout::top_down(egui::Align::Center),
                |ui| ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag()),
            ).inner;
            if let Some(pos) = interaction.interact_pointer_pos().filter(|_| interaction.clicked() || interaction.dragged()) {
                self.center = map::world_at(map, pos);
            }
            let project = |x, y| map::project(map, x, y);
            let p = ui.painter_at(map);
            map::paint(&p, terrain, map, Color32::WHITE);
            let view = Rect::from_two_pos(project(self.center.0-1350.0, self.center.1-1050.0), project(self.center.0+1350.0, self.center.1+1050.0));
            let camera_color = Color32::from_rgb(123, 230, 203);
            let view = view.intersect(map);
            p.rect_filled(view, 5.0, camera_color.gamma_multiply(0.12));
            p.rect_stroke(view, 5.0, Stroke::new(2.0_f32, camera_color), egui::StrokeKind::Inside);
            for (id, actor) in &self.actors {
                if !actor.alive { continue; }
                let point = project(actor.x, actor.y);
                let visible = self.visible(*id, actor);
                p.circle_filled(point + Vec2::new(0.0, 2.0), 9.0, Color32::from_black_alpha(180));
                p.circle_stroke(point, 8.0, Stroke::new(1.5_f32, camera_color));
                p.circle_filled(point, 4.5, if visible { camera_color } else { Color32::DARK_GRAY });
                if visible {
                    let label = hero_display(&actor.hero);
                    let anchor = point - Vec2::new(0.0, 29.0);
                    let galley = p.layout_no_wrap(label, egui::FontId::proportional(13.0), Color32::WHITE);
                    let label_box = Rect::from_center_size(anchor, galley.size()).expand2(Vec2::new(7.0, 3.0));
                    p.rect_filled(label_box, 4.0, Color32::from_black_alpha(210));
                    p.galley(anchor - galley.size() / 2.0, galley, Color32::WHITE);
                    let bar = Rect::from_center_size(point - Vec2::new(0.0, 12.0), Vec2::new(46.0, 4.0));
                    p.rect_filled(bar, 2.0, Color32::DARK_GRAY);
                    p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * actor.hp_frac(), 4.0)), 2.0, Color32::LIGHT_GREEN);
                }
            }
            if self.is_comeback() {
                let frame = FRAMES[self.stage];
                for (name, (x, y), highlighted) in frame.objectives() {
                    if !highlighted && name == "Bounty (drill)" { continue; }
                    let point = project(x, y);
                    let ink = if highlighted { Color32::from_rgb(248, 214, 134) } else { Color32::from_rgb(177, 211, 217) };
                    p.circle_filled(point, if highlighted { 4.0 } else { 3.0 }, ink);
                    let margin = (map.width() / 2.0).min(60.0);
                    let label_x = point.x.clamp(map.left() + margin, map.right() - margin);
                    p.text(egui::pos2(label_x, point.y + 7.0), egui::Align2::CENTER_TOP,
                        name, egui::FontId::proportional(11.0), ink);
                }
                let (x, y, seen) = frame.enemy_on_map();
                let position = project(x, y);
                if seen {
                    map::enemy_marker(&p, position, 7.0);
                } else {
                    p.circle_stroke(position, 7.0, Stroke::new(1.5_f32, map::ENEMY_MARKER));
                }
                p.text(position - Vec2::new(0.0, 12.0), egui::Align2::CENTER_BOTTOM,
                    if seen { "Enemies visible" } else { "Last seen" },
                    egui::FontId::proportional(12.0), map::ENEMY_MARKER);
            }
            if !self.is_comeback() && self.stage == 4 {
                let position = project(WARD.0, WARD.1);
                p.circle_stroke(position, 6.0, Stroke::new(2.0_f32, Color32::from_rgb(222, 180, 85)));
            }
            if self.enemy_visible() {
                let position = project(ENEMY_POSITION.0, ENEMY_POSITION.1);
                map::enemy_marker(&p, position, 7.0);
                p.text(position - Vec2::new(0.0, 12.0), egui::Align2::CENTER_BOTTOM,
                    hero_display(ENEMY_HERO), egui::FontId::proportional(12.0), map::ENEMY_MARKER);
            }
            if !self.is_comeback() && self.stage == 3 && !view.contains(project(CARRY.0, CARRY.1)) {
                let direction = (project(CARRY.0, CARRY.1) - view.center()).normalized();
                let start = view.center() + direction * 26.0;
                p.arrow(start, direction * 24.0, Stroke::new(2.5_f32, Color32::GOLD));
                p.text(start + direction * 45.0, egui::Align2::CENTER_CENTER, "Top", egui::FontId::proportional(13.0), Color32::GOLD);
            }
        });
    }

    fn visible(&self, id: u32, actor: &PlayerState) -> bool {
        actor.alive && !self.frames_uncertain() && !(!self.is_comeback() && self.stage == 0 && id == 1002)
            && (actor.x - self.center.0).abs() <= 1350.0 && (actor.y - self.center.1).abs() <= 1050.0
    }

    pub fn tick(&mut self, team: &mut Team, now: Instant) -> Option<HashSet<u32>> {
        if self.practicing { return None; }
        if self.last_frame.is_some_and(|last| now.duration_since(last) < Duration::from_millis(185)) && !self.entered {
            return None;
        }
        self.last_frame = Some(now);
        let clock = if self.is_comeback() { FRAMES[self.stage].clock } else { 600 + self.stage as i32 * 5 };
        let mut me = demo::hero("abaddon", 9, 0.0, 0.0, &["phase_boots", "magic_wand"]);
        me.clock = clock;
        team.set_my_state(me);
        team.connected = true;
        let drill_frame = self.is_comeback().then(|| FRAMES[self.stage]);
        for (id, actor) in &mut self.actors {
            actor.clock = clock;
            actor.health = if *id == 1001 && self.stage >= 3 { 540 } else { 1300 };
            if let Some(frame) = drill_frame {
                if *id == 1001 {
                    (actor.x, actor.y) = frame.carry;
                    actor.alive = frame.carry_alive;
                    actor.respawn_seconds = if frame.carry_alive { 0 } else { 18 };
                    if !frame.carry_alive { actor.health = 0; }
                    actor.items.retain(|item| item.name != "black_king_bar");
                    if frame.bkb {
                        actor.items.push(protocol::Item { name: "black_king_bar".into(), charges: None, cooldown: 0 });
                    }
                } else if *id == 1002 {
                    (actor.x, actor.y) = frame.support;
                }
            }
            team.mates.entry(*id).or_insert_with(|| Mate::new(*id, hero_display(&actor.hero))).update(actor.clone(), now);
        }
        if self.entered {
            self.entered = false;
            team.callouts.clear();
            if !self.is_comeback() && self.stage == 3 {
                team.apply(ServerMsg::Callout { id: 1001, server_ms: 0, kind: CalloutKind::Help, x: CARRY.0, y: CARRY.1 });
            }
        }
        let enemy = (!self.is_comeback() && (self.stage == 4 || self.stage == 5)).then(|| {
            let mut sample = demo::enemy_snapshot(clock);
            sample.wards.clear();
            sample.heroes.retain(|hero| self.enemy_visible() && hero.hero == ENEMY_HERO);
            for hero in &mut sample.heroes {
                (hero.x, hero.y) = ENEMY_POSITION;
                hero.magic_immune = true;
            }
            if self.stage == 4 {
                sample.wards.push(EnemyWard { kind: "observer".into(), x: WARD.0, y: WARD.1, age: 0 });
            }
            sample
        });
        team.enemy_at = enemy.as_ref().map(|_| now);
        team.enemy = enemy;
        Some(self.actors.iter().filter(|(id, actor)| self.visible(*id, actor)).map(|(id, _)| *id).collect())
    }

    pub fn frames_uncertain(&self) -> bool {
        !self.is_comeback() && self.stage == 6
    }

    fn enemy_visible(&self) -> bool {
        !self.is_comeback() && self.stage == 5
    }

    pub fn radar_preview(&self) -> bool {
        self.radar_preview
    }

    pub fn observed_bkb(&self, now: Instant) -> Option<String> {
        (self.enemy_visible() && now.duration_since(self.since) < Duration::from_secs(5))
            .then(|| format!("{} used BKB · observed just now", hero_display(ENEMY_HERO)))
    }

    pub fn review(&self, role: CoachingRole) -> Option<&'static str> {
        (!self.is_comeback() && self.stage == 7).then_some(match role {
            CoachingRole::Carry => "Call for help before pressure forces you away from the lane.",
            CoachingRole::Mid => "Check the rune timer before committing to the top rotation.",
            CoachingRole::Offlane => "Check whether follow-up is in range before starting the fight.",
            CoachingRole::SoftSupport => "Check detection before rotating through the warded route.",
            CoachingRole::HardSupport => "Your TP was ready when Juggernaut called from top.",
            CoachingRole::Neutral => "Review the top help call and who could respond.",
        })
    }
}

pub fn role_picker(ui: &mut egui::Ui, override_role: &mut Option<CoachingRole>, default: CoachingRole) {
    let current = override_role.unwrap_or(default);
    let title = ROLES.iter().find(|(role, _)| *role == current).map_or("Neutral", |(_, label)| *label);
    egui::ComboBox::from_id_salt("coaching_role").selected_text(title).show_ui(ui, |ui| {
        ui.selectable_value(override_role, None, "Use assigned role");
        for &(role, label) in ROLES { ui.selectable_value(override_role, Some(role), label); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visibility::VisibleHealth;

    #[test]
    fn comeback_step_updates_the_roster_and_replaces_the_call() {
        let mut scenario = Scenario::comeback();
        let mut team = Team::new("Support".into());
        scenario.tick(&mut team, Instant::now());
        assert!(team.mates[&1001].state.as_ref().unwrap().alive);
        scenario.since = Instant::now() - Duration::from_secs(1);
        assert!(scenario.coach_voice().unwrap().starts_with("Give mid"));

        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1100.0, 740.0))),
            events: vec![egui::Event::Key {
                key: egui::Key::ArrowRight, physical_key: Some(egui::Key::ArrowRight),
                pressed: true, repeat: false, modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            scenario.ui(ctx, egui::TextureId::User(42), &mut None, &mut "detailed".into());
        });
        scenario.tick(&mut team, Instant::now());
        assert!(!team.mates[&1001].state.as_ref().unwrap().alive);
        scenario.since = Instant::now() - Duration::from_secs(1);
        assert!(scenario.coach_voice().unwrap().starts_with("Change of plan"));
    }

    #[test]
    fn enemy_sample_is_removed_when_the_observation_ends() {
        let now = Instant::now();
        let mut team = Team::new("Support".into());
        let mut scenario = Scenario::default();
        assert!(!scenario.radar_preview());
        scenario.tick(&mut team, now);
        assert!(team.enemy.is_none());

        scenario.go(4, now);
        scenario.tick(&mut team, now);
        assert!(team.enemy.as_ref().unwrap().heroes.is_empty());

        scenario.go(5, now);
        scenario.tick(&mut team, now);
        let heroes = &team.enemy.as_ref().unwrap().heroes;
        assert_eq!(heroes.len(), 1);
        assert_eq!(heroes[0].hero, ENEMY_HERO);
        assert!(heroes[0].alive && map::in_bounds(heroes[0].x, heroes[0].y));

        let later = now + Duration::from_secs(5);
        scenario.go(6, later);
        scenario.tick(&mut team, later);
        assert!(team.enemy.is_none() && team.enemy_at.is_none());
    }

    #[test]
    fn whole_map_draws_the_enemy_only_during_the_visible_stage() {
        let ctx = egui::Context::default();
        let mut scenario = Scenario::default();
        let mut role = None;
        let mut layout = "detailed".into();
        for (stage, expected) in [(0, 0), (4, 0), (5, 1), (6, 0)] {
            scenario.go(stage, Instant::now());
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1100.0, 740.0))),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                scenario.ui(ctx, egui::TextureId::User(42), &mut role, &mut layout);
            });
            let markers = output.shapes.iter().filter(|shape| {
                matches!(&shape.shape, egui::Shape::Path(path) if path.fill == map::ENEMY_MARKER)
            }).count();
            assert_eq!(markers, expected, "stage {stage}");
        }
    }

    #[test]
    fn whole_map_pan_restores_carry_health_and_help_is_a_real_callout() {
        let now = Instant::now();
        let mut team = Team::new("Support".into());
        let mut scenario = Scenario::default();
        let mut visibility = VisibleHealth::default();
        for sample in [now, now + Duration::from_millis(200)] {
            visibility.observe(sample, scenario.tick(&mut team, sample).unwrap());
        }
        assert!(visibility.hides(1001, now + Duration::from_millis(200)));
        assert!(!visibility.hides(1002, now + Duration::from_millis(200)));

        let pan = now + Duration::from_millis(400);
        scenario.go(2, pan);
        visibility.observe(pan, scenario.tick(&mut team, pan).unwrap());
        assert!(!visibility.hides(1001, pan));

        scenario.go(3, pan);
        scenario.tick(&mut team, pan);
        let callout = team.callouts.back().unwrap();
        assert_eq!(callout.id, 1001);
        assert_eq!(callout.kind, CalloutKind::Help);
        assert_eq!(team.my_state().unwrap().tp_cooldown(), Some(0));
    }
}
