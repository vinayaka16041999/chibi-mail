use egui::{Color32, Pos2, Rect, Stroke, Ui, Vec2};

pub fn mark(ui: &mut Ui, size: f32, accent: Color32, paper: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    draw(ui.painter(), rect, accent, paper);
}

pub fn draw(painter: &egui::Painter, rect: Rect, accent: Color32, paper: Color32) {
    let size = rect.width().min(rect.height());
    painter.rect_filled(rect, egui::Rounding::same(size * 0.28), accent);
    let x0 = rect.min.x + size * 0.22;
    let x1 = rect.min.x + size * 0.78;
    let y0 = rect.min.y + size * 0.32;
    let y1 = rect.min.y + size * 0.68;
    let stroke = Stroke::new((size * 0.055).max(1.0), paper);
    painter.rect_stroke(
        Rect::from_two_pos(Pos2::new(x0, y0), Pos2::new(x1, y1)),
        egui::Rounding::same(size * 0.045),
        stroke,
    );
    painter.add(egui::Shape::line(
        vec![
            Pos2::new(x0 + size * 0.035, y0 + size * 0.035),
            Pos2::new(rect.center().x, rect.min.y + size * 0.53),
            Pos2::new(x1 - size * 0.035, y0 + size * 0.035),
        ],
        stroke,
    ));
}
