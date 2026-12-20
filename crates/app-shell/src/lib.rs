#[cfg(feature = "link")]
extern crate dev_dylib_app as _;

pub use app_base::{
    args, brand, catalogue, console, detect, dev_session, dev_styles, groups, header, input, lane, map_settings, missing, pool, popout, presets, publish, style, table_choices, theme_file, watch,
};
pub use app_content::{art, shield_flag};
pub use app_details::{io, native, revision};
pub use app_runtime::{
    dashboard, data, export_nv, export_nv12, headless, instance, map, measure, passes, script, seen, shell, snapshot, update_host, window,
};
#[cfg(target_os = "linux")]
pub use app_runtime::reveal;
#[cfg(windows)]
pub use app_runtime::recorder_launch;
pub use app_ui::{
    access, add_widgets, arrange, chrome, components, frame, icons, kept, library_controls, map_controls, map_gear, map_mods, map_rows, menu, overlay, popovers, recording_diagnostics, settings_map, settings_page, table_menu, theme_editor, theme_library, update_entry,
};

pub mod details {
    pub use app_details::details::*;
    pub mod aircraft {
        pub use app_content::aircraft_state::load_catalogue;
        pub use app_ui::aircraft::*;
    }
}

pub mod export {
    pub use app_runtime::export::*;
    pub use app_ui::export_dialog as dialog;
}

pub fn install() {
    replay_combat::install();
    ::catalogue::install(&catalogue_native::REGISTRY);
    app_runtime::entry::read_weather();
    widget_frame::install();
    dashboard_widgets::install();
    app_details_ui::install(viewer_game_windows::open);
    viewer_chrome::install();
    viewer_tooltip::install();
    app_ui::install();
}

pub mod dev;

pub mod entry {
    pub fn main() -> std::process::ExitCode {
        dashboard_base::stamps::start();
        dashboard_base::stamps::span("startup: install", crate::install);
        app_runtime::entry::main()
    }

    pub fn cli() -> std::process::ExitCode {
        crate::install();
        app_runtime::entry::cli()
    }
}
