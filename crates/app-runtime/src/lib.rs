#![recursion_limit = "256"]

pub mod agent;
pub mod dashboard;
pub mod data;
pub mod entry;
pub mod export;
pub mod export_nv12;
pub use export_nv12 as export_nv;
pub mod gpu_startup;
pub mod headless;
pub mod instance;
pub mod measure;
pub mod overlay_window;
pub mod passes;
#[cfg(target_os = "linux")]
mod native_recorder;
#[cfg(target_os = "linux")]
pub mod proton;
#[cfg(windows)]
pub mod recorder_launch;
#[cfg(target_os = "linux")]
pub mod reveal;
pub mod script;
pub mod seen;
pub mod shell;
pub mod snapshot;
pub mod update_host;
pub mod window;

#[cfg(test)]
#[path = "../../dashboard-host/src/widgets.rs"]
mod widgets;

pub(crate) use app_base::{
    access, args, art, brand, catalogue, console, detect, dev_session, dev_styles, groups, header, input, lane, map, map_settings, missing, pool, popout, publish, shield_flag, style, table_choices, theme_file, watch,
};
pub(crate) use app_details::{io, native, revision};
pub(crate) mod details {
    pub use app_base::aircraft_state as aircraft;
    pub use app_details::details::*;
}
pub(crate) mod chrome {
    pub use app_base::chrome_host::{ChromeHost, OPEN_RECORDING, Shown, new_chrome};
    pub use app_base::ui_types::{Act, FailureDetail, HeaderShown, PopOutShown, WindowAsk, app_name};
}
pub(crate) mod add_widgets {
    pub use app_base::ui_types::MapStill;
}
pub(crate) mod arrange {
    pub use app_base::chrome_host::{editing, grid_width, inset};
    pub use app_base::ui_types::{Grid, Lift, RowChoices, Spot, SpotControls};
}
pub(crate) mod components {
    pub use app_base::chrome_host::pixels;
}
pub(crate) mod library_controls {
    pub use app_base::library_ops::{FLAGS, flags, run};
}
pub(crate) mod map_gear {
    pub use app_base::ui_types::MapGearInputs as Inputs;
}
pub(crate) mod map_mods {
    pub use app_base::ui_types::{ModFolders as Folders, Mods};
}
pub(crate) mod popovers {
    pub use app_base::ui_types::IconMenu;
}
pub(crate) mod settings_page {
    pub use app_base::chrome_host::{EXPORT_THEME, FFMPEG_PATH, IMPORT_THEME, STORE_IMAGE, encoders};
    pub use app_base::ui_types::{DraftRefused, Folder};
}
