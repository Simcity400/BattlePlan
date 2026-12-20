pub mod access;
pub mod add_widgets;
pub mod aircraft;
pub mod arrange;
pub mod chrome;
pub mod components;
pub mod export_dialog;
pub mod frame;
pub mod icon_style;
pub mod icons;
pub mod kept;
pub mod library_controls;
pub mod map_controls;
pub mod map_gear;
pub mod map_mods;
pub mod map_rows;
pub mod menu;
pub mod overlay;
pub mod popovers;
#[cfg(target_os = "linux")]
pub mod recorder;
pub mod recording_diagnostics;
pub mod settings_map;
pub mod settings_keys;
pub mod settings_page;
pub mod settings_widgets;
pub mod spotlight;
pub mod table_menu;
pub mod theme_editor;
pub mod theme_library;
pub mod update_entry;

pub(crate) use app_base::{catalogue, groups, header, map, map_settings, missing, popout, shield_flag, style, table_choices};
pub(crate) mod dashboard {
    pub use app_base::chrome_host::preview;
}
pub(crate) mod details {
    pub use crate::aircraft;
    pub use app_base::details_layout as layout;
}
pub(crate) mod export {
    pub use crate::export_dialog as dialog;
}
pub(crate) mod io {
    pub use app_base::ui_types::RecordedWith;
}
pub(crate) mod shell {
    pub use app_base::chrome_host::{Pixels, WIDGET_SETTINGS};
}

pub fn install() {
    app_base::chrome_host::register_chrome(|device, format, tokens, styles, reduced| {
        Box::new(chrome::Chrome::new(device, format, tokens, styles, reduced))
    });
}
