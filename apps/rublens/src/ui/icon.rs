use crate::theme::size;
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Person,
    Target,
    Card,
    List,
    Stash,
    Round,
    Map,
    Keyboard,
    Sliders,
    Warning,
    Error,
    Info,
    Check,
    Close,
    ChevronDown,
    Plus,
    Refresh,
    External,
    ChevronUp,
    ChevronRight,
    Minus,
    Pin,
}

impl Icon {
    #[cfg(any(debug_assertions, test))]
    pub const ALL: [Icon; 22] = [
        Icon::Person,
        Icon::Target,
        Icon::Card,
        Icon::List,
        Icon::Stash,
        Icon::Round,
        Icon::Map,
        Icon::Keyboard,
        Icon::Sliders,
        Icon::Warning,
        Icon::Error,
        Icon::Info,
        Icon::Check,
        Icon::Close,
        Icon::ChevronDown,
        Icon::Plus,
        Icon::Refresh,
        Icon::External,
        Icon::ChevronUp,
        Icon::ChevronRight,
        Icon::Minus,
        Icon::Pin,
    ];
}

enum Part {
    Line(&'static [(f32, f32)]),
    Closed(&'static [(f32, f32)]),
    Circle(f32, f32, f32),
    Dot(f32, f32),
    Frame(f32, f32, f32, f32),
}

fn parts(icon: Icon) -> &'static [Part] {
    use Part::*;
    match icon {
        Icon::Person => &[
            Circle(8.0, 5.0, 2.75),
            Line(&[(2.75, 13.5), (3.25, 11.75), (4.75, 10.5), (6.5, 10.0), (9.5, 10.0), (11.25, 10.5), (12.75, 11.75), (13.25, 13.5)]),
        ],
        Icon::Target => &[
            Circle(8.0, 8.0, 4.5),
            Line(&[(8.0, 1.5), (8.0, 5.0)]),
            Line(&[(8.0, 11.0), (8.0, 14.5)]),
            Line(&[(1.5, 8.0), (5.0, 8.0)]),
            Line(&[(11.0, 8.0), (14.5, 8.0)]),
        ],
        Icon::Card => &[Frame(2.0, 3.0, 14.0, 13.0), Line(&[(4.75, 6.5), (11.25, 6.5)]), Line(&[(4.75, 9.5), (8.5, 9.5)])],
        Icon::List => &[
            Line(&[(6.0, 4.0), (14.0, 4.0)]),
            Line(&[(6.0, 8.0), (14.0, 8.0)]),
            Line(&[(6.0, 12.0), (14.0, 12.0)]),
            Dot(2.75, 4.0),
            Dot(2.75, 8.0),
            Dot(2.75, 12.0),
        ],
        Icon::Stash => &[Frame(2.0, 3.0, 14.0, 13.0), Line(&[(2.0, 7.0), (14.0, 7.0)]), Line(&[(6.75, 9.5), (9.25, 9.5)])],
        Icon::Round => &[
            Line(&[(5.5, 7.0), (5.75, 4.75), (6.75, 2.75), (8.0, 1.5), (9.25, 2.75), (10.25, 4.75), (10.5, 7.0)]),
            Closed(&[(5.5, 7.0), (10.5, 7.0), (10.5, 14.0), (5.5, 14.0)]),
            Line(&[(5.5, 11.75), (10.5, 11.75)]),
        ],
        Icon::Map => &[
            Closed(&[(1.75, 4.0), (6.0, 2.25), (10.0, 4.0), (14.25, 2.25), (14.25, 12.0), (10.0, 13.75), (6.0, 12.0), (1.75, 13.75)]),
            Line(&[(6.0, 2.25), (6.0, 12.0)]),
            Line(&[(10.0, 4.0), (10.0, 13.75)]),
        ],
        Icon::Keyboard => &[
            Frame(1.25, 3.75, 14.75, 12.25),
            Dot(4.25, 6.75),
            Dot(6.75, 6.75),
            Dot(9.25, 6.75),
            Dot(11.75, 6.75),
            Line(&[(5.0, 9.75), (11.0, 9.75)]),
        ],
        Icon::Sliders => &[
            Line(&[(2.0, 5.0), (8.25, 5.0)]),
            Circle(10.25, 5.0, 2.0),
            Line(&[(12.25, 5.0), (14.0, 5.0)]),
            Line(&[(2.0, 11.0), (3.75, 11.0)]),
            Circle(5.75, 11.0, 2.0),
            Line(&[(7.75, 11.0), (14.0, 11.0)]),
        ],
        Icon::Warning => &[Closed(&[(8.0, 2.0), (14.5, 13.5), (1.5, 13.5)]), Line(&[(8.0, 6.25), (8.0, 9.5)]), Dot(8.0, 11.5)],
        Icon::Error => &[Circle(8.0, 8.0, 6.25), Line(&[(8.0, 4.75), (8.0, 8.5)]), Dot(8.0, 10.9)],
        Icon::Info => &[Circle(8.0, 8.0, 6.25), Line(&[(8.0, 7.5), (8.0, 11.25)]), Dot(8.0, 5.1)],
        Icon::Check => &[Line(&[(3.25, 8.5), (6.5, 11.75), (12.75, 4.75)])],
        Icon::Close => &[Line(&[(4.0, 4.0), (12.0, 12.0)]), Line(&[(12.0, 4.0), (4.0, 12.0)])],
        Icon::ChevronDown => &[Line(&[(4.5, 6.5), (8.0, 10.0), (11.5, 6.5)])],
        Icon::ChevronUp => &[Line(&[(4.5, 9.5), (8.0, 6.0), (11.5, 9.5)])],
        Icon::ChevronRight => &[Line(&[(6.5, 4.5), (10.0, 8.0), (6.5, 11.5)])],
        Icon::Minus => &[Line(&[(3.5, 8.0), (12.5, 8.0)])],
        Icon::Pin => &[
            Line(&[(5.0, 2.5), (11.0, 2.5)]),
            Line(&[(6.0, 2.5), (6.0, 7.0), (3.75, 9.5), (12.25, 9.5), (10.0, 7.0), (10.0, 2.5)]),
            Line(&[(8.0, 9.5), (8.0, 14.0)]),
        ],
        Icon::Plus => &[Line(&[(8.0, 3.5), (8.0, 12.5)]), Line(&[(3.5, 8.0), (12.5, 8.0)])],
        Icon::Refresh => &[
            Line(&[
                (13.0, 8.0),
                (12.6, 9.9),
                (11.5, 11.5),
                (9.9, 12.6),
                (8.0, 13.0),
                (6.1, 12.6),
                (4.5, 11.5),
                (3.4, 9.9),
                (3.0, 8.0),
                (3.4, 6.1),
                (4.5, 4.5),
                (6.1, 3.4),
                (8.0, 3.0),
                (9.9, 3.4),
                (12.75, 5.75),
            ]),
            Line(&[(12.9, 2.75), (12.9, 5.9), (9.75, 5.9)]),
        ],
        Icon::External => &[
            Line(&[(7.0, 3.0), (3.0, 3.0), (3.0, 13.0), (13.0, 13.0), (13.0, 9.0)]),
            Line(&[(9.75, 2.75), (13.25, 2.75), (13.25, 6.25)]),
            Line(&[(13.25, 2.75), (7.5, 8.5)]),
        ],
    }
}

pub fn paint(p: &Painter, icon: Icon, center: Pos2, color: Color32) {
    let origin = center - Vec2::splat(size::ICON / 2.0);
    let at = |&(x, y): &(f32, f32)| origin + Vec2::new(x, y);
    let stroke = Stroke::new(size::FOCUS, color);
    for part in parts(icon) {
        p.add(match part {
            Part::Line(points) => egui::Shape::line(points.iter().map(at).collect(), stroke),
            Part::Closed(points) => egui::Shape::closed_line(points.iter().map(at).collect(), stroke),
            Part::Circle(x, y, r) => egui::Shape::circle_stroke(at(&(*x, *y)), *r, stroke),
            Part::Dot(x, y) => egui::Shape::circle_filled(at(&(*x, *y)), size::MARK / 2.0, color),
            Part::Frame(x0, y0, x1, y1) => {
                let frame = Rect::from_min_max(at(&(*x0, *y0)), at(&(*x1, *y1)));
                egui::Shape::rect_stroke(frame, size::MARK, stroke, StrokeKind::Middle)
            }
        });
    }
}
