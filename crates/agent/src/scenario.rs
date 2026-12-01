use std::{collections::HashSet, time::{Duration, Instant}};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use protocol::{CalloutKind, CoachingRole, EnemyWard, PlayerState, ServerMsg, hero_display};

use crate::{demo, team::{Mate, Team, MAP_HALF}};

pub const ROLES: &[(CoachingRole, &str)] = &[
    (CoachingRole::Neutral, "Neutral"), (CoachingRole::Carry, "Carry"),
    (CoachingRole::Mid, "Mid"), (CoachingRole::Offlane, "Offlane"),
    (CoachingRole::SoftSupport, "Soft support"), (CoachingRole::HardSupport, "Hard support"),
];

const STAGES: &[&str] = &[
    "Carry on camera", "Two allies on camera", "Pan away", "Off-screen help",
    "Ward sighting", "BKB observed", "Observation expired / camera uncertain", "Post-game review",
];
const CARRY: (f32, f32) = (-4900.0, 4800.0);
const MID: (f32, f32) = (0.0, 0.0);
const WARD: (f32, f32) = (-4400.0, 4000.0);

pub struct Scenario {
    stage: usize,
    since: Instant,
    playing: bool,
    entered: bool,
    center: (f32, f32),
    last_frame: Option<Instant>,
    actors: Vec<(u32, PlayerState)>,
    terrain: Option<egui::TextureHandle>,
}

impl Default for Scenario {
    fn default() -> Self {
        Self {
            stage: 0, since: Instant::now(), playing: false, entered: true, center: CARRY,
            last_frame: None,
            terrain: None,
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
    fn go(&mut self, stage: usize, now: Instant) {
        self.stage = stage;
        self.since = now;
        self.entered = true;
        self.center = [CARRY, CARRY, MID, MID, MID, MID, MID, MID][stage];
    }

    pub fn ui(&mut self, ctx: &egui::Context, role: &mut Option<CoachingRole>, compact: &mut String) {
        let now = Instant::now();
        if self.playing && now.duration_since(self.since) >= Duration::from_secs(5) {
            let next = (self.stage + 1) % STAGES.len();
            self.go(next, now);
            if next == STAGES.len() - 1 { self.playing = false; }
        }
        let terrain = self.terrain.get_or_insert_with(|| {
            let rgba = image::load_from_memory_with_format(
                include_bytes!("../assets/scenario-terrain.png"),
                image::ImageFormat::Png,
            ).expect("embedded simulator terrain PNG").into_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            ctx.load_texture("scenario_terrain", egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()), egui::TextureOptions::LINEAR)
        }).id();

        let panel_width = (ctx.screen_rect().width() - 326.0).max(480.0);
        egui::SidePanel::left("scenario_map").resizable(false).exact_width(panel_width)
            .frame(egui::Frame::new().fill(Color32::from_rgb(20, 29, 32)).inner_margin(12))
            .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Team Link Simulator");
                if ui.button(if self.playing { "Pause" } else { "Play" }).clicked() {
                    self.playing = !self.playing;
                    self.since = now;
                }
                if ui.button("Step").clicked() {
                    self.playing = false;
                    self.go((self.stage + 1) % STAGES.len(), now);
                }
                if ui.button("Restart").clicked() { self.go(0, now); }
            });
            ui.horizontal(|ui| {
                role_picker(ui, role, CoachingRole::HardSupport);
                ui.selectable_value(compact, "detailed".into(), "Detailed");
                ui.selectable_value(compact, "compact".into(), "Compact");
                ui.label(STAGES[self.stage]);
            });
            ui.label(egui::RichText::new("Click or drag the map to pan").color(Color32::from_rgb(165, 186, 190)).size(12.0));
            ui.add_space(4.0);
            let size = ui.available_width().min(ui.available_height()).max(0.0);
            let (map, interaction) = ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), size),
                egui::Layout::top_down(egui::Align::Center),
                |ui| ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag()),
            ).inner;
            if let Some(pos) = interaction.interact_pointer_pos().filter(|_| interaction.clicked() || interaction.dragged()) {
                let uv = (pos - map.min) / map.size();
                self.center = ((uv.x * 2.0 - 1.0) * MAP_HALF, (1.0 - uv.y * 2.0) * MAP_HALF);
            }
            let project = |x, y| Pos2::new(
                map.center().x + (x / MAP_HALF) * map.width() / 2.0,
                map.center().y - (y / MAP_HALF) * map.height() / 2.0,
            );
            let p = ui.painter_at(map);
            p.image(terrain, map, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            let view = Rect::from_two_pos(project(self.center.0-1350.0, self.center.1-1050.0), project(self.center.0+1350.0, self.center.1+1050.0));
            let camera_color = Color32::from_rgb(123, 230, 203);
            let view = view.intersect(map);
            p.rect_filled(view, 5.0, camera_color.gamma_multiply(0.12));
            p.rect_stroke(view, 5.0, Stroke::new(2.0_f32, camera_color), egui::StrokeKind::Inside);
            for (id, actor) in &self.actors {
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
            if self.stage == 4 {
                let position = project(WARD.0, WARD.1);
                p.circle_stroke(position, 6.0, Stroke::new(2.0_f32, Color32::from_rgb(222, 180, 85)));
            }
            if self.stage == 3 && !view.contains(project(CARRY.0, CARRY.1)) {
                let direction = (project(CARRY.0, CARRY.1) - view.center()).normalized();
                let start = view.center() + direction * 26.0;
                p.arrow(start, direction * 24.0, Stroke::new(2.5_f32, Color32::GOLD));
                p.text(start + direction * 45.0, egui::Align2::CENTER_CENTER, "Top", egui::FontId::proportional(13.0), Color32::GOLD);
            }
        });
    }

    fn visible(&self, id: u32, actor: &PlayerState) -> bool {
        self.stage != 6 && !(self.stage == 0 && id == 1002)
            && (actor.x - self.center.0).abs() <= 1350.0 && (actor.y - self.center.1).abs() <= 1050.0
    }

    pub fn tick(&mut self, team: &mut Team, now: Instant) -> Option<HashSet<u32>> {
        if self.last_frame.is_some_and(|last| now.duration_since(last) < Duration::from_millis(185)) && !self.entered {
            return None;
        }
        self.last_frame = Some(now);
        let clock = 600 + self.stage as i32 * 5;
        let mut me = demo::hero("abaddon", 9, 0.0, 0.0, &["phase_boots", "magic_wand"]);
        me.clock = clock;
        team.set_my_state(me);
        team.connected = true;
        for (id, actor) in &mut self.actors {
            actor.clock = clock;
            actor.health = if *id == 1001 && self.stage >= 3 { 540 } else { 1300 };
            team.mates.entry(*id).or_insert_with(|| Mate::new(*id, hero_display(&actor.hero))).update(actor.clone(), now);
        }
        if self.entered {
            self.entered = false;
            team.callouts.clear();
            if self.stage == 3 {
                team.apply(ServerMsg::Callout { id: 1001, server_ms: 0, kind: CalloutKind::Help, x: CARRY.0, y: CARRY.1 });
            }
        }
        let enemy = (self.stage == 4 || self.stage == 5).then(|| {
            let mut sample = demo::enemy_snapshot(clock);
            sample.wards.clear();
            sample.heroes.retain(|hero| hero.hero == "juggernaut");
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
        self.stage == 6
    }

    pub fn observed_bkb(&self, now: Instant) -> bool {
        self.stage == 5 && now.duration_since(self.since) < Duration::from_secs(5)
    }

    pub fn review(&self, role: CoachingRole) -> Option<&'static str> {
        (self.stage == 7).then_some(match role {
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
