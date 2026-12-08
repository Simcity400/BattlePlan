pub mod battle_paint;
pub mod game_paint;

pub fn install() {
    app_details::details::battle::register_lay(battle_paint::lay);
    app_details::details::game::register_lay(game_paint::lay);
}
