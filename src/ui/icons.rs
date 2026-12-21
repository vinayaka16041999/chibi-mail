//! A small, dependency-free line-icon set drawn with the egui painter.
//!
//! Every icon lives on a 24×24 grid and is stroked (no fills except where a
//! solid reads better), so icons stay crisp and consistent at any size. This
//! keeps the chrome quiet: icons take the color of their text role.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Inbox,
    Sent,
    Drafts,
    All,
    Archive,
    Spam,
    Trash,
    Compose,
    Reply,
    ReplyAll,
    Forward,
    Delete,
    Search,
    Settings,
    Sun,
    Moon,
    Star,
    Attach,
    Refresh,
    Close,
    ChevronDown,
    ChevronRight,
}

impl Icon {
    /// Map a mailbox role to its icon.
    pub fn for_mailbox(name: &str) -> Icon {
        let n = name.to_lowercase();
        if n.contains("inbox") {
            Icon::Inbox
        } else if n.contains("sent") {
            Icon::Sent
        } else if n.contains("draft") {
            Icon::Drafts
        } else if n.contains("archive") {
            Icon::Archive
        } else if n.contains("spam") || n.contains("junk") {
            Icon::Spam
        } else if n.contains("trash") || n.contains("deleted") || n.contains("bin") {
            Icon::Trash
        } else if n.contains("all") {
            Icon::All
        } else {
            Icon::Inbox
        }
    }
}

/// Draw `icon` centered in `rect`, stroked in `color`.
pub fn draw(p: &Painter, rect: Rect, icon: Icon, color: Color32, width: f32) {
    let side = rect.height().min(rect.width());
    let ox = rect.center().x - side / 2.0;
    let oy = rect.center().y - side / 2.0;
    let s = side / 24.0;
    let pt = |x: f32, y: f32| Pos2::new(ox + x * s, oy + y * s);
    let stroke = Stroke::new(width, color);

    // helper: open polyline
    let line = |p: &Painter, pts: &[egui::Pos2]| {
        if pts.len() >= 2 {
            p.add(Shape::line(pts.to_vec(), stroke));
        }
    };

    match icon {
        Icon::Inbox => {
            line(p, &[pt(3.0, 10.0), pt(3.0, 19.0), pt(21.0, 19.0), pt(21.0, 10.0)]);
            line(p, &[pt(3.0, 10.0), pt(8.5, 10.0), pt(10.5, 13.0), pt(13.5, 13.0), pt(15.5, 10.0), pt(21.0, 10.0)]);
        }
        Icon::Sent => {
            line(p, &[pt(21.0, 3.0), pt(3.0, 10.5), pt(10.0, 13.5), pt(13.0, 21.0), pt(21.0, 3.0)]);
            line(p, &[pt(10.0, 13.5), pt(21.0, 3.0)]);
        }
        Icon::Drafts => {
            p.add(Shape::rect_stroke(
                Rect::from_two_pos(pt(5.0, 3.0), pt(19.0, 21.0)),
                2.0 * s,
                stroke,
            ));
            line(p, &[pt(8.5, 9.0), pt(15.5, 9.0)]);
            line(p, &[pt(8.5, 13.0), pt(15.5, 13.0)]);
        }
        Icon::All => {
            p.add(Shape::rect_stroke(
                Rect::from_two_pos(pt(7.0, 3.0), pt(21.0, 15.0)),
                2.0 * s,
                stroke,
            ));
            p.add(Shape::rect_stroke(
                Rect::from_two_pos(pt(3.0, 9.0), pt(17.0, 21.0)),
                2.0 * s,
                stroke,
            ));
        }
        Icon::Archive => {
            p.add(Shape::rect_stroke(
                Rect::from_two_pos(pt(3.0, 3.0), pt(21.0, 7.0)),
                1.5 * s,
                stroke,
            ));
            line(p, &[pt(5.0, 7.0), pt(5.0, 20.0), pt(19.0, 20.0), pt(19.0, 7.0)]);
            line(p, &[pt(9.5, 11.0), pt(12.0, 14.0), pt(14.5, 11.0)]);
        }
        Icon::Spam => {
            p.circle(pt(12.0, 12.0), 9.0 * s, Color32::TRANSPARENT, stroke);
            line(p, &[pt(12.0, 7.5), pt(12.0, 13.5)]);
            p.circle(pt(12.0, 16.5), 0.6 * s, color, Stroke::NONE);
        }
        Icon::Trash => {
            line(p, &[pt(4.0, 6.5), pt(20.0, 6.5)]);
            line(p, &[pt(9.0, 6.5), pt(9.0, 3.5), pt(15.0, 3.5), pt(15.0, 6.5)]);
            line(p, &[pt(6.0, 6.5), pt(7.0, 20.5), pt(17.0, 20.5), pt(18.0, 6.5)]);
            line(p, &[pt(10.0, 10.0), pt(10.0, 17.0)]);
            line(p, &[pt(14.0, 10.0), pt(14.0, 17.0)]);
        }
        Icon::Compose => {
            line(p, &[pt(4.0, 20.0), pt(7.0, 19.0), pt(18.0, 8.0), pt(15.0, 5.0), pt(4.0, 16.0), pt(4.0, 20.0)]);
            line(p, &[pt(13.0, 7.0), pt(16.0, 10.0)]);
        }
        Icon::Reply => {
            line(p, &[pt(9.0, 7.0), pt(4.0, 12.0), pt(9.0, 17.0)]);
            line(p, &[pt(4.0, 12.0), pt(12.0, 12.0)]);
            p.circle(pt(17.0, 12.0), 3.0 * s, Color32::TRANSPARENT, stroke);
        }
        Icon::ReplyAll => {
            line(p, &[pt(7.0, 7.0), pt(2.0, 12.0), pt(7.0, 17.0)]);
            line(p, &[pt(13.0, 7.0), pt(8.0, 12.0), pt(13.0, 17.0)]);
            line(p, &[pt(2.0, 12.0), pt(10.0, 12.0)]);
            line(p, &[pt(8.0, 12.0), pt(16.0, 12.0)]);
        }
        Icon::Forward => {
            line(p, &[pt(15.0, 7.0), pt(20.0, 12.0), pt(15.0, 17.0)]);
            line(p, &[pt(20.0, 12.0), pt(12.0, 12.0)]);
            p.circle(pt(7.0, 12.0), 3.0 * s, Color32::TRANSPARENT, stroke);
        }
        Icon::Delete => {
            // same as trash
            line(p, &[pt(4.0, 6.5), pt(20.0, 6.5)]);
            line(p, &[pt(9.0, 6.5), pt(9.0, 3.5), pt(15.0, 3.5), pt(15.0, 6.5)]);
            line(p, &[pt(6.0, 6.5), pt(7.0, 20.5), pt(17.0, 20.5), pt(18.0, 6.5)]);
        }
        Icon::Search => {
            p.circle(pt(10.5, 10.5), 6.5 * s, Color32::TRANSPARENT, stroke);
            line(p, &[pt(15.5, 15.5), pt(20.5, 20.5)]);
        }
        Icon::Settings => {
            // sliders: three tracks with solid knobs — distinct from the sun.
            line(p, &[pt(4.0, 7.0), pt(20.0, 7.0)]);
            line(p, &[pt(4.0, 12.0), pt(20.0, 12.0)]);
            line(p, &[pt(4.0, 17.0), pt(20.0, 17.0)]);
            p.circle(pt(9.0, 7.0), 2.4 * s, color, Stroke::NONE);
            p.circle(pt(15.0, 12.0), 2.4 * s, color, Stroke::NONE);
            p.circle(pt(8.0, 17.0), 2.4 * s, color, Stroke::NONE);
        }
        Icon::Sun => {
            p.circle(pt(12.0, 12.0), 4.0 * s, Color32::TRANSPARENT, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::PI / 4.0;
                let (x0, y0) = (12.0 + a.cos() * 7.0, 12.0 + a.sin() * 7.0);
                let (x1, y1) = (12.0 + a.cos() * 10.0, 12.0 + a.sin() * 10.0);
                line(p, &[pt(x0, y0), pt(x1, y1)]);
            }
        }
        Icon::Moon => {
            // crescent: outer arc (left) + inner arc (right), approximated
            let mut outer = Vec::new();
            for i in 0..=12 {
                let a = (60.0 + i as f32 * 20.0).to_radians();
                outer.push(pt(12.0 + a.cos() * 9.0, 12.0 + a.sin() * 9.0));
            }
            line(p, &outer);
            let mut inner = Vec::new();
            for i in 0..=12 {
                let a = (300.0 - i as f32 * 20.0).to_radians();
                inner.push(pt(14.5 + a.cos() * 7.0, 12.0 + a.sin() * 7.0));
            }
            line(p, &inner);
        }
        Icon::Star => {
            let mut pts = Vec::new();
            for i in 0..=10 {
                let a = (-90.0 + i as f32 * 36.0).to_radians();
                let r = if i % 2 == 0 { 9.0 } else { 4.0 };
                pts.push(pt(12.0 + a.cos() * r, 12.0 + a.sin() * r));
            }
            line(p, &pts);
        }
        Icon::Attach => {
            line(p, &[pt(17.0, 7.0), pt(8.0, 16.0), pt(8.0, 18.0)]);
            line(p, &[pt(17.0, 7.0), pt(19.0, 9.0), pt(10.0, 18.0), pt(7.0, 15.0), pt(16.0, 6.0), pt(16.0, 4.0)]);
        }
        Icon::Refresh => {
            let mut arc = Vec::new();
            for i in 0..=14 {
                let a = (30.0 + i as f32 * 22.0).to_radians();
                arc.push(pt(12.0 + a.cos() * 8.0, 12.0 + a.sin() * 8.0));
            }
            line(p, &arc);
            line(p, &[pt(19.0, 6.0), pt(19.5, 10.5), pt(15.0, 9.5)]);
        }
        Icon::Close => {
            line(p, &[pt(6.0, 6.0), pt(18.0, 18.0)]);
            line(p, &[pt(18.0, 6.0), pt(6.0, 18.0)]);
        }
        Icon::ChevronDown => {
            line(p, &[pt(7.0, 10.0), pt(12.0, 15.0), pt(17.0, 10.0)]);
        }
        Icon::ChevronRight => {
            line(p, &[pt(10.0, 7.0), pt(15.0, 12.0), pt(10.0, 17.0)]);
        }
    }
}

