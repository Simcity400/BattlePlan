#[path = "card_rows.rs"]
mod card_rows;

pub fn install() {
    replay_combat::install();
    ::catalogue::install(&catalogue_native::REGISTRY);
    app_runtime::entry::read_weather();
    widget_frame::install();
    crate::dashboard_widgets::install();
    app_details_ui::install(viewer_game_windows::open);
    viewer_chrome::install();
    viewer_tooltip::install();
    app_ui::install(card_rows::card_lines);
}
