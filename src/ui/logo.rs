use egui::{Color32, Pos2, Rect, Stroke, Ui, Vec2};

/// Draw the Chibi Mail mark: a deep-teal rounded tile carrying a warm-paper
/// envelope (rectangle outline + flap chevron). Vector-drawn so it stays crisp
/// at any size and matches the app icon without an image dependency.
pub fn mark(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let p = ui.painter();
    let paper = Color32::from_rgb(0xfd, 0xfb, 0xf7);

    // tile
    p.rect_filled(
        rect,
        egui::Rounding::same(size * 0.22),
        crate::ui::theme::ACCENT,
    );

    // envelope body
    let x0 = rect.min.x + size * 0.22;
    let y0 = rect.min.y + size * 0.31;
    let x1 = rect.min.x + size * 0.78;
    let y1 = rect.min.y + size * 0.69;
    let w = (size * 0.055).max(1.0);
    let body = Rect::from_two_pos(Pos2::new(x0, y0), Pos2::new(x1, y1));
    p.rect_stroke(
        body,
        egui::Rounding::same(size * 0.05),
        Stroke::new(w, paper),
    );

    // flap chevron
    let cx = rect.center().x;
    let cy = rect.min.y + size * 0.53;
    let inset = size * 0.03;
    p.add(egui::Shape::line(
        vec![
            Pos2::new(x0 + inset, y0 + inset),
            Pos2::new(cx, cy),
            Pos2::new(x1 - inset, y0 + inset),
        ],
        Stroke::new(w, paper),
    ));
}
