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

#[cfg(test)]
mod tests {
    use super::*;

    const M: Metrics = Metrics { header: 44.0, transport: 56.0, land_pane: 520.0, naval_pane: 460.0, narrow_at: 800.0, narrow_scale: 0.74, margin: 16.0 };
    const LAND: (f32, f32) = (560.0, 609.0);
    const NAVAL: (f32, f32) = (1048.0, 731.0);

    #[test]
    fn at_a_wide_app_the_game_window_keeps_its_own_size_beside_a_pane_of_its_height() {
        let naval = arrange(BattleKind::Naval, NAVAL, (1600.0, 1000.0), 1.0, &M);
        assert_eq!((naval.form, naval.scale), (Form::Wide, 1.0), "the naval window is never shrunk while it fits");
        assert_eq!((naval.game.width(), naval.game.height()), NAVAL);
        let pane = naval.pane.expect("pane shown");
        assert_eq!((pane.width(), pane.height()), (460.0, 731.0));
        assert_eq!(naval.size, (1508.0, 44.0 + 731.0 + 56.0));
        let land = arrange(BattleKind::Land, LAND, (1600.0, 1000.0), 1.0, &M);
        assert_eq!((land.game.width(), land.game.height(), land.pane.unwrap().width()), (560.0, 609.0, 520.0));
        let shut = arrange(BattleKind::Land, LAND, (1600.0, 1000.0), 0.0, &M);
        assert_eq!((shut.size.0, shut.pane), (560.0, None), "a collapsed pane narrows the window to the battle");
    }

    #[test]
    fn at_800_px_the_window_fills_the_app_and_scales_the_game_window_keeping_its_shape() {
        let land = arrange(BattleKind::Land, LAND, (800.0, 900.0), 1.0, &M);
        assert!(land.fills((800.0, 900.0)));
        assert_eq!((land.form, land.scale, land.stacked), (Form::Narrow, 0.74, false));
        let pane = land.pane.unwrap();
        assert_eq!((pane.x0, pane.x1, pane.y0, pane.y1), (560.0 * 0.74, 800.0, 44.0, 844.0), "the land pane runs beside the battle down to the transport");
        let naval = arrange(BattleKind::Naval, NAVAL, (800.0, 900.0), 1.0, &M);
        assert!(naval.stacked, "the naval pane stacks under the battle");
        assert!((naval.game.width() / naval.game.height() - NAVAL.0 / NAVAL.1).abs() < 1e-4);
        assert_eq!(naval.pane.unwrap().y0, naval.game.y1);
        let shut = arrange(BattleKind::Land, LAND, (800.0, 900.0), 0.0, &M);
        assert_eq!(shut.scale, 1.0, "a collapsed land pane gives the battle its own size back");
    }

    #[test]
    fn between_wide_and_narrow_the_pane_stays_beside_a_scaled_battle_before_the_window_fills_the_app() {
        let naval = arrange(BattleKind::Naval, NAVAL, (1280.0, 800.0), 1.0, &M);
        assert_eq!((naval.form, naval.scale, naval.stacked), (Form::Wide, 0.74, false));
        let cramped = arrange(BattleKind::Naval, NAVAL, (1000.0, 700.0), 1.0, &M);
        let half = arrange(BattleKind::Land, LAND, (1600.0, 1000.0), 0.5, &M);
        assert_eq!(half.size.0, LAND.0 + M.land_pane / 2.0, "the pane springs open by its share of its width");
        assert_eq!(half.scale, 1.0, "a half-open pane keeps the scale the open pane chose");
        assert_eq!(cramped.form, Form::Narrow);
    }
}
