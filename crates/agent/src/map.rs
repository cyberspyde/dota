use crate::team::MAP_HALF;
use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, TextureHandle, TextureId, Vec2};

pub const ENEMY_MARKER: Color32 = Color32::from_rgb(255, 112, 108);

pub fn enemy_marker(painter: &egui::Painter, pos: Pos2, radius: f32) {
    let corners = [
        Vec2::new(0.0, -radius),
        Vec2::new(radius, 0.0),
        Vec2::new(0.0, radius),
        Vec2::new(-radius, 0.0),
    ];
    painter.add(Shape::convex_polygon(
        corners.map(|offset| pos + offset).into(),
        ENEMY_MARKER,
        Stroke::new(1.5_f32, Color32::BLACK),
    ));
}

pub fn terrain(ctx: &egui::Context, texture: &mut Option<TextureHandle>) -> TextureId {
    texture.get_or_insert_with(|| {
        let image = image::load_from_memory_with_format(
            include_bytes!("../assets/scenario-terrain.png"),
            image::ImageFormat::Png,
        ).expect("embedded terrain PNG").into_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        ctx.load_texture(
            "team_link_terrain",
            egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
            egui::TextureOptions::LINEAR,
        )
    }).id()
}

pub fn paint(painter: &egui::Painter, terrain: TextureId, rect: Rect, tint: Color32) {
    painter.image(terrain, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
}

pub fn project(rect: Rect, x: f32, y: f32) -> Pos2 {
    rect.center() + Vec2::new(x / MAP_HALF * rect.width(), -y / MAP_HALF * rect.height()) / 2.0
}

pub fn world_at(rect: Rect, point: Pos2) -> (f32, f32) {
    let offset = point - rect.center();
    (offset.x / rect.width() * 2.0 * MAP_HALF, -offset.y / rect.height() * 2.0 * MAP_HALF)
}

pub fn in_bounds(x: f32, y: f32) -> bool {
    x.abs() <= MAP_HALF && y.abs() <= MAP_HALF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_projection_is_consistent_at_radar_and_simulator_sizes() {
        for size in [110.0, 640.0] {
            let rect = Rect::from_min_size(Pos2::new(15.0, 20.0), Vec2::splat(size));
            assert_eq!(project(rect, -MAP_HALF, MAP_HALF), rect.left_top());
            assert_eq!(project(rect, MAP_HALF, -MAP_HALF), rect.right_bottom());
            let (x, y) = world_at(rect, project(rect, -4900.0, 4800.0));
            assert!((x + 4900.0).abs() < 0.01 && (y - 4800.0).abs() < 0.01);
        }
        assert!(!in_bounds(f32::NAN, 0.0));
        assert!(!in_bounds(0.0, MAP_HALF + 1.0));
    }
}
