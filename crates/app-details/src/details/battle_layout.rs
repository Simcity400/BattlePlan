use game_model::battle_link::BattleKind;
use scene_marks::Rect;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub header: f32,
    pub transport: f32,
    pub land_pane: f32,
    pub naval_pane: f32,
    pub narrow_at: f32,
    pub narrow_scale: f32,
    pub margin: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Wide,
    Narrow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arranged {
    pub size: (f32, f32),
    pub form: Form,
    pub header: Rect,
    pub game: Rect,
    pub scale: f32,
    pub pane: Option<Rect>,
    pub stacked: bool,
    pub transport: Rect,
}

impl Arranged {
    pub fn fills(&self, viewport: (f32, f32)) -> bool {
        self.size == viewport
    }
}

fn pane_width(kind: BattleKind, m: &Metrics) -> f32 {
    match kind {
        BattleKind::Land => m.land_pane,
        BattleKind::Naval => m.naval_pane,
    }
}

fn wide(kind: BattleKind, game: (f32, f32), scale: f32, share: f32, m: &Metrics) -> Arranged {
    let (gw, gh) = (game.0 * scale, game.1 * scale);
    let collapsed = share <= 0.0;
    let pane = pane_width(kind, m) * share.clamp(0.0, 1.0);
    let size = (gw + pane, m.header + gh + m.transport);
    let body = m.header;
    Arranged {
        size,
        form: Form::Wide,
        header: Rect::new(0.0, 0.0, size.0, m.header),
        game: Rect::new(0.0, body, gw, body + gh),
        scale,
        pane: (!collapsed).then(|| Rect::new(gw, body, size.0, body + gh)),
        stacked: false,
        transport: Rect::new(0.0, body + gh, size.0, size.1),
    }
}

fn narrow(kind: BattleKind, game: (f32, f32), viewport: (f32, f32), collapsed: bool, m: &Metrics) -> Arranged {
    let size = viewport;
    let body = (m.header, (size.1 - m.transport).max(m.header));
    let fits_whole = game.0 <= size.0 && game.1 <= body.1 - body.0;
    let scale = if collapsed && kind == BattleKind::Land && fits_whole { 1.0 } else { m.narrow_scale };
    let (gw, gh) = (game.0 * scale, game.1 * scale);
    let transport = Rect::new(0.0, body.1, size.0, size.1);
    let header = Rect::new(0.0, 0.0, size.0, m.header);
    match kind {
        BattleKind::Land => {
            let game_rect = if collapsed {
                let x = ((size.0 - gw) / 2.0).max(0.0);
                Rect::new(x, body.0, x + gw, body.0 + gh)
            } else {
                Rect::new(0.0, body.0, gw, body.0 + gh)
            };
            let pane = (!collapsed).then(|| Rect::new(gw.min(size.0), body.0, size.0, body.1));
            Arranged { size, form: Form::Narrow, header, game: game_rect, scale, pane, stacked: false, transport }
        }
        BattleKind::Naval => {
            let x = ((size.0 - gw) / 2.0).max(0.0);
            let game_rect = Rect::new(x, body.0, x + gw, body.0 + gh);
            let pane = (!collapsed).then(|| Rect::new(0.0, game_rect.y1.min(body.1), size.0, body.1));
            Arranged { size, form: Form::Narrow, header, game: game_rect, scale, pane, stacked: true, transport }
        }
    }
}

pub fn facts(kind: BattleKind, content_height: f32, viewport: (f32, f32), m: &Metrics) -> Arranged {
    let size = (pane_width(kind, m).min(viewport.0), (m.header + content_height.ceil()).min(viewport.1));
    Arranged {
        size,
        form: Form::Wide,
        header: Rect::new(0.0, 0.0, size.0, m.header),
        game: Rect::new(0.0, m.header, 0.0, m.header),
        scale: 1.0,
        pane: Some(Rect::new(0.0, m.header, size.0, size.1.max(m.header))),
        stacked: false,
        transport: Rect::new(0.0, size.1, size.0, size.1),
    }
}

pub fn arrange(kind: BattleKind, game: (f32, f32), viewport: (f32, f32), share: f32, m: &Metrics) -> Arranged {
    let room = (viewport.0 - m.margin * 2.0, viewport.1 - m.margin * 2.0);
    if viewport.0 > m.narrow_at {
        for scale in [1.0, m.narrow_scale] {
            let opened = wide(kind, game, scale, 1.0, m);
            if opened.size.0 <= room.0 && opened.size.1 <= room.1 {
                return wide(kind, game, scale, share, m);
            }
        }
    }
    narrow(kind, game, viewport, share < 1.0, m)
}
