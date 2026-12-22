use app_agent::reach;
use app_agent::reach::Reach::{Click, Command, In, Inside, Setting};
use app_agent::reach::Table;

const EDITOR: &str = "the page editor's own buttons; `app page` changes a page without it";
const OWNER: &str = "the user owns the window's size and place";

pub const TABLES: &[&Table] = &[&FRAME, &MAP_TOOL];

reach!(FRAME: enum crate::frame::Ctl {
    Campaign => Click("the campaign's name, which opens its details"),
    Map => Command("app show", "place"),
    Simulator => Command("app show", "place"),
    Analytics => Click("Analytics folds the list of pages; `app show` goes straight to one"),
    AddPage => Command("app page", "new"),
    Page => Command("app show", "place"),
    Archive => Click("Archive in the sidebar; `library list` reads the same recordings"),
    AddRecording => Command("app click", "file"),
    Search => Command("app click", "target"),
    Line => Command("app open", "recording"),
    Upgrade => Inside("shows how far a recording's upgrade is"),
    Pin => Click("the pin on a recording's own row"),
    Close => Click("the close button on a recording's own row"),
    Settings => Command("app show", "place"),
    Recorder => Click("Open BattlePlan Recorder in the sidebar; `record` commands need no panel"),
    Update => Click("the sidebar's update button"),
    Rail => Setting("sidebar.width"),
    Scrim => Click("anywhere beside the open archive closes it"),
    Collapse => Setting("sidebar.shown"),
    Country => Click("the header's country list"),
    Play => Command("app playback", "play"),
    Steps => Command("app playback", "speed"),
    Speed => Command("app playback", "hours-per-second"),
    History => Command("app open", "branch"),
    Edit => Click(EDITOR),
    ExportPage => Command("export", "target"),
    AddWidget => Command("app page", "add"),
    ResetLayout => Command("app page", "reset"),
    Discard => Click(EDITOR),
    Done => Click(EDITOR),
    DoneMenu => Click(EDITOR),
    Aircraft => Click("the aircraft list in the free camera"),
    Exporting => Click("the running export's own button"),
    Agent => Inside("only the user stops an agent"),
    Notices => Click("the header's notices button"),
    More => Click("the button for what does not fit in the header"),
    ZoomOut => Click("the timeline's own zoom buttons"),
    ZoomIn => Click("the timeline's own zoom buttons"),
    Timeline => Command("app playback", "seek"),
    Date => Command("app playback", "seek"),
    Tool => In("crate::frame::Tool"),
    Minimise => Inside(OWNER),
    Maximise => Inside(OWNER),
    CloseWindow => Inside(OWNER),
});

reach!(MAP_TOOL: enum crate::frame::Tool {
    Settings => Click("the map's own settings button; `app settings` changes the same settings"),
    Restart => Click("the button on a map that stopped"),
    PopOut => Click("Pop Out Map in the top bar"),
    FullScreen => Command("app key", "combo"),
    Camera => Click("Map, Fly and Walk in the map's top bar; `app map --move` places any of them"),
    Overlays => Click("Overlays in the map's top bar"),
    Export => Command("export", "target"),
    Mute => Setting("map.muted"),
});
