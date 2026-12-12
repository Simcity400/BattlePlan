pub mod army_paint;
pub mod battle_paint;
pub mod battle_pane;
pub mod controls;
pub mod dossier_paint;
pub mod facts_paint;
pub mod game_paint;
pub mod parts;
pub mod plate;
pub mod production_paint;
pub mod research_paint;
pub mod sinking_paint;

pub fn install() {
    app_base::details_layout::register(app_base::details_layout::Painter { lay: facts_paint::lay, content_height: facts_paint::content_height });
    app_details::details::army::register_lay(army_paint::lay);
    app_details::details::battle::register_lay(battle_paint::lay);
    app_details::details::battle::register_style(battle_paint::style);
    app_details::details::game::register_lay(game_paint::lay);
    app_details::details::leaders::register_lay(dossier_paint::lay);
    app_details::details::production::register_lay(production_paint::lay);
    app_details::details::research::register_lay(research_paint::lay);
}
