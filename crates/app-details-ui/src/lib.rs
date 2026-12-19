pub mod battle_paint;
pub mod battle_pane;
pub mod controls;
pub mod dossier_paint;
pub mod facts_paint;
pub mod game_paint;
pub mod parts;
pub mod plate;
pub mod sinking_paint;

pub fn install(open: app_details::details::game::Open) {
    app_kit::details_layout::register(facts_paint::lay);
    app_details::details::battle::register_lay(battle_paint::lay);
    app_details::details::battle::register_style(battle_paint::style);
    app_details::details::game::register(game_paint::lay, open);
    app_details::details::leaders::register_lay(dossier_paint::lay);
}
