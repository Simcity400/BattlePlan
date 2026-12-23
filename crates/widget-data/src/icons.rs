use std::sync::OnceLock;


use crate::art::Art;

pub(crate) const ICON_PREFIX: &str = "icon:";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Plane,
    Walk,
    Map,
    Globe,
    Grid,
    Table,
    List,
    Cards,
    ChartBars,
    ChartLine,
    ChartArea,
    ChartButterfly,
    Parliament,
    Handshake,
    Flag,
    Eye,
    Spy,
    Layout,
    Settings,
    Folder,
    FolderOpen,
    File,
    Arrow,
    RefreshCw,
    Refresh,
    Undo,
    Redo,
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
    Recorder,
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
    Expand,
    Shrink,
    WidgetExpand,
    WidgetRestore,
    Keyboard,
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
        Icon::Cards,
        Icon::ChartBars,
        Icon::ChartLine,
        Icon::ChartArea,
        Icon::ChartButterfly,
        Icon::Parliament,
        Icon::Handshake,
        Icon::Flag,
        Icon::Eye,
        Icon::Spy,
        Icon::Layout,
        Icon::Settings,
        Icon::Folder,
        Icon::FolderOpen,
        Icon::File,
        Icon::Arrow,
        Icon::RefreshCw,
        Icon::Refresh,
        Icon::Undo,
        Icon::Redo,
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
        Icon::Recorder,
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
        Icon::Expand,
        Icon::Shrink,
        Icon::WidgetExpand,
        Icon::WidgetRestore,
        Icon::Keyboard,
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
            Icon::Cards => "cards",
            Icon::ChartBars => "chart-bars",
            Icon::ChartLine => "chart-line",
            Icon::ChartArea => "chart-area",
            Icon::ChartButterfly => "chart-butterfly",
            Icon::Parliament => "parliament",
            Icon::Handshake => "handshake",
            Icon::Flag => "flag",
            Icon::Eye => "eye",
            Icon::Spy => "spy",
            Icon::Layout => "layout",
            Icon::Settings => "settings",
            Icon::Folder => "folder",
            Icon::FolderOpen => "folder-open",
            Icon::File => "file",
            Icon::Arrow => "arrow",
            Icon::RefreshCw => "refresh-cw",
            Icon::Refresh => "refresh",
            Icon::Undo => "undo",
            Icon::Redo => "redo",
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
            Icon::Recorder => "recorder",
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
            Icon::Expand => "expand",
            Icon::Shrink => "shrink",
            Icon::WidgetExpand => "widget-expand",
            Icon::WidgetRestore => "widget-restore",
            Icon::Keyboard => "keyboard",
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

