use std::f32::consts::TAU;
use std::hash::Hash;
use std::sync::OnceLock;

use scene_marks::{Area, AreaPaint, Color, Key, Point, Rect, RectStyle};

use crate::art::Art;
use crate::out::Out;

pub const ICON_PREFIX: &str = "icon:";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Plane,
    Walk,
    Map,
    Globe,
    Grid,
    Table,
    List,
    ChartBars,
    ChartLine,
    ChartArea,
    ChartButterfly,
    Parliament,
    Handshake,
    Flag,
    Eye,
    Layout,
    Settings,
    Folder,
    FolderOpen,
    File,
    Arrow,
    RefreshCw,
    Refresh,
    Undo,
    Info,
    Alert,
    Close,
    Check,
    Medal,
    Crown,
    Trash,
    Calendar,
    Clock,
    External,
    Link,
    Edit,
    Save,
    Plus,
    Minus,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    ChevronsLeft,
    ChevronsRight,
    Sidebar,
    Search,
    Star,
    StarFilled,
    Copy,
    Download,
    Upload,
    Image,
    Palette,
    Type,
    Sun,
    Moon,
    Cloud,
    Monitor,
    Gamepad,
    Sliders,
    Grip,
    More,
    Eject,
    Pin,
    Target,
    Flask,
    Sparkle,
    Play,
    Volume,
    VolumeOff,
    Pause,
    Layers,
    History,
    Helmet,
    Ship,
    Anchor,
    Droplet,
    Hammer,
    Sunburst,
    Factory,
    Flows,
    Shield,
    Hierarchy,
    Swords,
    FlagTorn,
    FlagPlus,
    FlagX,
    Dove,
    UsersPlus,
    UsersMinus,
    ShieldCheck,
    Ballot,
    Lock,
    Person,
    Cube,
    Filter,
    ZoomIn,
    ZoomOut,
    WindowMinimise,
    WindowMaximise,
    WindowRestore,
}

impl Icon {
    pub const ALL: &'static [Icon] = &[
        Icon::Plane,
        Icon::Walk,
        Icon::Map,
        Icon::Globe,
        Icon::Grid,
        Icon::Table,
        Icon::List,
        Icon::ChartBars,
        Icon::ChartLine,
        Icon::ChartArea,
        Icon::ChartButterfly,
        Icon::Parliament,
        Icon::Handshake,
        Icon::Flag,
        Icon::Eye,
        Icon::Layout,
        Icon::Settings,
        Icon::Folder,
        Icon::FolderOpen,
        Icon::File,
        Icon::Arrow,
        Icon::RefreshCw,
        Icon::Refresh,
        Icon::Undo,
        Icon::Info,
        Icon::Alert,
        Icon::Close,
        Icon::Check,
        Icon::Medal,
        Icon::Crown,
        Icon::Trash,
        Icon::Calendar,
        Icon::Clock,
        Icon::External,
        Icon::Link,
        Icon::Edit,
        Icon::Save,
        Icon::Plus,
        Icon::Minus,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::ChevronDown,
        Icon::ChevronUp,
        Icon::ChevronsLeft,
        Icon::ChevronsRight,
        Icon::Sidebar,
        Icon::Search,
        Icon::Star,
        Icon::StarFilled,
        Icon::Copy,
        Icon::Download,
        Icon::Upload,
        Icon::Image,
        Icon::Palette,
        Icon::Type,
        Icon::Sun,
        Icon::Moon,
        Icon::Cloud,
        Icon::Monitor,
        Icon::Gamepad,
        Icon::Sliders,
        Icon::Grip,
        Icon::More,
        Icon::Eject,
        Icon::Pin,
        Icon::Target,
        Icon::Flask,
        Icon::Sparkle,
        Icon::Play,
        Icon::Volume,
        Icon::VolumeOff,
        Icon::Pause,
        Icon::Layers,
        Icon::History,
        Icon::Helmet,
        Icon::Ship,
        Icon::Anchor,
        Icon::Droplet,
        Icon::Hammer,
        Icon::Sunburst,
        Icon::Factory,
        Icon::Flows,
        Icon::Shield,
        Icon::Hierarchy,
        Icon::Swords,
        Icon::FlagTorn,
        Icon::FlagPlus,
        Icon::FlagX,
        Icon::Dove,
        Icon::UsersPlus,
        Icon::UsersMinus,
        Icon::ShieldCheck,
        Icon::Ballot,
        Icon::Lock,
        Icon::Person,
        Icon::Cube,
        Icon::Filter,
        Icon::ZoomIn,
        Icon::ZoomOut,
        Icon::WindowMinimise,
        Icon::WindowMaximise,
        Icon::WindowRestore,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Icon::Plane => "plane",
            Icon::Walk => "walk",
            Icon::Map => "map",
            Icon::Globe => "globe",
            Icon::Grid => "grid",
            Icon::Table => "table",
            Icon::List => "list",
            Icon::ChartBars => "chart-bars",
            Icon::ChartLine => "chart-line",
            Icon::ChartArea => "chart-area",
            Icon::ChartButterfly => "chart-butterfly",
            Icon::Parliament => "parliament",
            Icon::Handshake => "handshake",
            Icon::Flag => "flag",
            Icon::Eye => "eye",
            Icon::Layout => "layout",
            Icon::Settings => "settings",
            Icon::Folder => "folder",
            Icon::FolderOpen => "folder-open",
            Icon::File => "file",
            Icon::Arrow => "arrow",
            Icon::RefreshCw => "refresh-cw",
            Icon::Refresh => "refresh",
            Icon::Undo => "undo",
            Icon::Info => "info",
            Icon::Alert => "alert",
            Icon::Close => "close",
            Icon::Check => "check",
            Icon::Medal => "medal",
            Icon::Crown => "crown",
            Icon::Trash => "trash",
            Icon::Calendar => "calendar",
            Icon::Clock => "clock",
            Icon::External => "external",
            Icon::Link => "link",
            Icon::Edit => "edit",
            Icon::Save => "save",
            Icon::Plus => "plus",
            Icon::Minus => "minus",
            Icon::ChevronLeft => "chevron-left",
            Icon::ChevronRight => "chevron-right",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronUp => "chevron-up",
            Icon::ChevronsLeft => "chevrons-left",
            Icon::ChevronsRight => "chevrons-right",
            Icon::Sidebar => "sidebar",
            Icon::Search => "search",
            Icon::Star => "star",
            Icon::StarFilled => "star-filled",
            Icon::Copy => "copy",
            Icon::Download => "download",
            Icon::Upload => "upload",
            Icon::Image => "image",
            Icon::Palette => "palette",
            Icon::Type => "type",
            Icon::Sun => "sun",
            Icon::Moon => "moon",
            Icon::Cloud => "cloud",
            Icon::Monitor => "monitor",
            Icon::Gamepad => "gamepad",
            Icon::Sliders => "sliders",
            Icon::Grip => "grip",
            Icon::More => "more",
            Icon::Eject => "eject",
            Icon::Pin => "pin",
            Icon::Target => "target",
            Icon::Flask => "flask",
            Icon::Sparkle => "sparkle",
            Icon::Play => "play",
            Icon::Volume => "volume",
            Icon::VolumeOff => "volume-off",
            Icon::Pause => "pause",
            Icon::Layers => "layers",
            Icon::History => "history",
            Icon::Helmet => "helmet",
            Icon::Ship => "ship",
            Icon::Anchor => "anchor",
            Icon::Droplet => "droplet",
            Icon::Hammer => "hammer",
            Icon::Sunburst => "sunburst",
            Icon::Factory => "factory",
            Icon::Flows => "flows",
            Icon::Shield => "shield",
            Icon::Hierarchy => "hierarchy",
            Icon::Swords => "swords",
            Icon::FlagTorn => "flag-torn",
            Icon::FlagPlus => "flag-plus",
            Icon::FlagX => "flag-x",
            Icon::Dove => "dove",
            Icon::UsersPlus => "users-plus",
            Icon::UsersMinus => "users-minus",
            Icon::ShieldCheck => "shield-check",
            Icon::Ballot => "ballot",
            Icon::Lock => "lock",
            Icon::Person => "person",
            Icon::Cube => "cube",
            Icon::Filter => "filter",
            Icon::ZoomIn => "zoom-in",
            Icon::ZoomOut => "zoom-out",
            Icon::WindowMinimise => "window-minimise",
            Icon::WindowMaximise => "window-maximise",
            Icon::WindowRestore => "window-restore",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|icon| icon.name() == name)
    }

    pub fn from_handle(handle: &str) -> Option<Self> {
        handle.strip_prefix(ICON_PREFIX).and_then(Self::from_name)
    }

    pub fn art(self) -> Art {
        let name = self.name();
        Art::new(format!("{ICON_PREFIX}{name}"), name)
    }

    pub fn parts(self) -> &'static [Part] {
        let sheet = sheet();
        sheet.entries.get(self as usize).map_or(&[], Vec::as_slice)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Polyline(Vec<(f32, f32)>),
    Polygon(Vec<(f32, f32)>),
    Circle { cx: f32, cy: f32, r: f32 },
    Dot { cx: f32, cy: f32, r: f32 },
    Rect { x: f32, y: f32, w: f32, h: f32, rx: f32 },
    FilledRect { x: f32, y: f32, w: f32, h: f32, rx: f32 },
    Arc { cx: f32, cy: f32, r: f32, start_deg: f32, end_deg: f32 },
    FilledPoly(Vec<(f32, f32)>),
}

struct Sheet {
    grid: f32,
    stroke: f32,
    entries: Vec<Vec<Part>>,
}

pub fn grid() -> f32 {
    sheet().grid
}

pub fn stroke_width() -> f32 {
    sheet().stroke
}

fn sheet() -> &'static Sheet {
    static SHEET: OnceLock<Sheet> = OnceLock::new();
    SHEET.get_or_init(|| parse_sheet(include_str!("icons.txt")))
}

fn parse_points(tokens: &mut std::str::SplitWhitespace<'_>) -> Vec<(f32, f32)> {
    let mut pts = Vec::new();
    while let (Some(a), Some(b)) = (tokens.next(), tokens.next()) {
        if let (Ok(x), Ok(y)) = (a.parse::<f32>(), b.parse::<f32>()) {
            pts.push((x, y));
        }
    }
    pts
}

fn parse_part(op: &str) -> Option<Part> {
    let mut tokens = op.split_whitespace();
    let tag = tokens.next()?;
    let next = |t: &mut std::str::SplitWhitespace<'_>| t.next()?.parse::<f32>().ok();
    match tag {
        "L" => Some(Part::Polyline(parse_points(&mut tokens))),
        "Z" => Some(Part::Polygon(parse_points(&mut tokens))),
        "T" => Some(Part::FilledPoly(parse_points(&mut tokens))),
        "C" => Some(Part::Circle { cx: next(&mut tokens)?, cy: next(&mut tokens)?, r: next(&mut tokens)? }),
        "D" => Some(Part::Dot { cx: next(&mut tokens)?, cy: next(&mut tokens)?, r: next(&mut tokens)? }),
        "R" => Some(Part::Rect {
            x: next(&mut tokens)?,
            y: next(&mut tokens)?,
            w: next(&mut tokens)?,
            h: next(&mut tokens)?,
            rx: next(&mut tokens)?,
        }),
        "F" => Some(Part::FilledRect {
            x: next(&mut tokens)?,
            y: next(&mut tokens)?,
            w: next(&mut tokens)?,
            h: next(&mut tokens)?,
            rx: next(&mut tokens)?,
        }),
        "A" => Some(Part::Arc {
            cx: next(&mut tokens)?,
            cy: next(&mut tokens)?,
            r: next(&mut tokens)?,
            start_deg: next(&mut tokens)?,
            end_deg: next(&mut tokens)?,
        }),
        _ => None,
    }
}

fn parse_sheet(src: &str) -> Sheet {
    let mut grid = 1.0_f32;
    let mut stroke = 1.0_f32;
    let mut entries: Vec<Vec<Part>> = vec![Vec::new(); Icon::ALL.len()];
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.contains('|')
            && let Some(rest) = trimmed.strip_prefix("grid ")
        {
            let mut parts = rest.split_whitespace();
            if let Some(g) = parts.next().and_then(|v| v.parse::<f32>().ok()) {
                grid = g;
            }
            if parts.next() == Some("stroke")
                && let Some(s) = parts.next().and_then(|v| v.parse::<f32>().ok())
            {
                stroke = s;
            }
            continue;
        }
        let Some((name, body)) = trimmed.split_once('|') else { continue };
        let Some(icon) = Icon::from_name(name.trim()) else { continue };
        let ops: Vec<Part> = body.split(';').filter_map(|op| parse_part(op.trim())).collect();
        entries[icon as usize] = ops;
    }
    Sheet { grid, stroke, entries }
}

pub fn draw<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, icon: Icon, color: Color) {
    let s = sheet();
    let sx = rect.width() / s.grid;
    let sy = rect.height() / s.grid;
    let unit = sx.min(sy);
    let sw = s.stroke * unit;
    let hw = f32::midpoint(sw, 0.0);
    let pt = |x: f32, y: f32| Point::new(rect.x0 + x * sx, rect.y0 + y * sy);
    for (pi, part) in icon.parts().iter().enumerate() {
        let pk = key.child(pi);
        match part {
            Part::Polyline(pts) => {
                for (si, pair) in pts.windows(1 + 1).enumerate() {
                    let (a, b) = (pt(pair[0].0, pair[0].1), pt(pair[1].0, pair[1].1));
                    out.b.line(pk.child(si), (a, b), sw, color);
                }
            }
            Part::Polygon(pts) => {
                if let Some(&first) = pts.first() {
                    for (si, pair) in pts.windows(1 + 1).enumerate() {
                        let (a, b) = (pt(pair[0].0, pair[0].1), pt(pair[1].0, pair[1].1));
                        out.b.line(pk.child(si), (a, b), sw, color);
                    }
                    if let Some(&last) = pts.last()
                        && pts.len() > 1
                    {
                        out.b.line(pk.child(pts.len()), (pt(last.0, last.1), pt(first.0, first.1)), sw, color);
                    }
                }
            }
            Part::Circle { cx, cy, r } => {
                let rad = *r * unit;
                out.b.sector(pk, pt(*cx, *cy), ((rad - hw).max(0.0), rad + hw), (0.0, TAU), 0.0, color);
            }
            Part::Dot { cx, cy, r } => {
                let rad = *r * unit;
                let c = pt(*cx, *cy);
                let box_ = Rect::new(c.x - rad, c.y - rad, c.x + rad, c.y + rad);
                out.b.rect(pk, box_, &RectStyle::fill(color).radius(rad));
            }
            Part::Rect { x, y, w, h, rx } => {
                let box_ = Rect::new(rect.x0 + *x * sx - hw, rect.y0 + *y * sy - hw, rect.x0 + (*x + *w) * sx + hw, rect.y0 + (*y + *h) * sy + hw);
                let rad = (*rx * unit + hw).min(f32::midpoint(box_.width().min(box_.height()), 0.0));
                out.b.rect(pk, box_, &RectStyle::fill(Color::TRANSPARENT).radius(rad).stroke(sw, color));
            }
            Part::FilledRect { x, y, w, h, rx } => {
                let box_ = Rect::new(rect.x0 + *x * sx, rect.y0 + *y * sy, rect.x0 + (*x + *w) * sx, rect.y0 + (*y + *h) * sy);
                out.b.rect(pk, box_, &RectStyle::fill(color).radius(*rx * unit));
            }
            Part::Arc { cx, cy, r, start_deg, end_deg } => {
                let rad = *r * unit;
                let c = pt(*cx, *cy);
                let a0 = start_deg.to_radians();
                let a1 = end_deg.to_radians();
                out.b.sector(pk, c, ((rad - hw).max(0.0), rad + hw), (a0, a1), 0.0, color);
                let p0 = Point::new(c.x + rad * a0.cos(), c.y + rad * a0.sin());
                let p1 = Point::new(c.x + rad * a1.cos(), c.y + rad * a1.sin());
                out.b.line(pk.child("a"), (p0, p0), sw, color);
                out.b.line(pk.child("b"), (p1, p1), sw, color);
            }
            Part::FilledPoly(pts) => {
                let mapped: Vec<Point> = pts.iter().map(|&(x, y)| pt(x, y)).collect();
                if let (Some(&p0), Some(&p1), Some(&p2)) = (mapped.first(), mapped.get(1), mapped.get(1 + 1)) {
                    let mid = f32::midpoint(p0.y, p2.y);
                    out.b.area(pk.child("t"), Area { x0: p0.x, x1: p1.x, top0: p0.y, top1: p1.y, bottom: mid }, &AreaPaint::Solid(color));
                    out.b.area(pk.child("b"), Area { x0: p2.x, x1: p1.x, top0: p2.y, top1: p1.y, bottom: mid }, &AreaPaint::Solid(color));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Icon, draw, grid, stroke_width};
    use scene_marks::{Color, Fades, Key, Rect, Scene};
    use crate::out::Out;

    #[test]
    fn every_icon_parses_with_valid_geometry_and_draws_marks() {
        assert!((grid() - 24.0).abs() < 1e-4);
        assert!((stroke_width() - 1.75).abs() < 1e-4);
        for &icon in Icon::ALL {
            assert_eq!(Icon::from_name(icon.name()), Some(icon), "round-trip {}", icon.name());
            assert_eq!(Icon::from_handle(&icon.art().handle), Some(icon), "handle round-trip {}", icon.name());
            assert!(!icon.parts().is_empty(), "{} has no icon geometry", icon.name());
            let mut out: Out<()> = Out::new();
            draw(&mut out, Key::of(icon.name()), Rect::from_size(0.0, 0.0, 16.0, 16.0), icon, Color::hex(0xffffff));
            let (build, _) = out.finish();
            let mut scene = Scene::new();
            scene.reconcile(build, Fades::NONE);
            assert!(!scene.draw_list().is_empty(), "{} drew no marks", icon.name());
            assert!(scene.faults().is_empty(), "{} produced scene faults: {}", icon.name(), scene.faults());
        }
    }
}
