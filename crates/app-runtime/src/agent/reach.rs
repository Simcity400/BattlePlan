use app_agent::reach;
use app_agent::reach::Reach::{Click, Command, In, Inside, Setting};
use app_agent::reach::Table;

const ANSWER: &str = "an answer the app gives itself";
const CLOCK: &str = "the app's own clock and layout";
const DIALOG: &str = "a step in the export dialog, which `export` replaces";
const PRESETS: &str = "the export dialog's own presets; `export` takes each choice as an option";
const EDITOR: &str = "a step in the page editor, which `app page` takes for its caller";
const UNUSED: &str = "nothing in the app offers it";
const WINDOW_BODY: &str = "the empty part of a window, which only brings it to the front";

pub const TABLES: &[&Table] = &[
    &APP, &CAMPAIGN, &HEADER, &SIMULATOR, &MAP, &MAP_CAMERA, &POPOUT, &NOTICE, &FILES, &FILE_JOB, &LIBRARY, &EDITS, &EDIT_JOB, &NOTES, &PLAYBACK, &SPEEDS, &PAGES, &FRAMES, &WIDGET, &EXPAND, &EXPORT_DIALOG, &EXPORT_CONFIG, &EXPORT_HEADER, &EXPORT_CAMERA, &EXPORT_BOARD, &EXPORT_ARRANGE, &EXPORT_PRESET,
    &MAP_BUTTON, &MINIMAP, &MAP_FIND, &MAP_ORDER, &UPDATE, &LEAVE, &LEAVING, &MAP_CHOICE, &THEME, &INPUT, &DETAILS, &INTERFACE, &WINDOW, &AIRCRAFT, &WIDGET_INTENT, &WIDGET_STATE, &WIDGET_CONTROL, &DETAIL_PART, &BATTLE_HIT, &LEADER_HIT, &GAME_HIT,
    &SETTINGS, &APPEARANCE, &TYPOGRAPHY, &SIDEBAR, &FOLDERS, &MAP_SETTINGS, &MAP_CHOICES, &CATALOGUE, &WINDOWS, &BATTLES, &WIDGET_DEFAULTS,
];

reach!(APP: enum app_state::app::AppEvent {
    Go => Command("app show", "place"),
    Load => Command("app open", "recording"),
    Open => Command("app open", "recording"),
    Launch => Command("app open", "recording"),
    Show => Command("app open", "recording"),
    Campaign => In("app_state::session::CampaignEvent"),
    ChooseJoin => Command("app open", "join"),
    Header => In("app_state::country::HeaderEvent"),
    Map => In("app_state::map::MapEvent"),
    Simulator => In("app_state::simulator::SimulatorEvent"),
    PopOut => In("app_state::map::PopOutEvent"),
    MapHere => Click("the map widget's own button brings the map there"),
    Notice => In("app_state::notice::NoticeEvent"),
    Files => In("app_state::files::FilesEvent"),
    Library => In("app_state::library::LibraryEvent"),
    Edits => In("app_state::library::EditsEvent"),
    Note => In("app_state::session::NoteEdit"),
    NotesWrite => Inside(ANSWER),
    Playback => In("app_state::playback::PlaybackEvent"),
    Speeds => In("app_state::speeds::SpeedEvent"),
    Pages => In("app_state::pages::PagesEvent"),
    LayoutsWrite => Inside(ANSWER),
    Frames => In("app_state::frame::FramesEvent"),
    Expand => In("app_state::frame::Expand"),
    Assign => Command("app widget", "campaign"),
    ResetWidget => Command("app widget", "reset"),
    ExportOf => Command("export", "target"),
    Export => In("app_state::export::ExportEvent"),
    ExportWidget => Click("a widget's own controls in the export dialog; `app widget` changes the page's"),
    ExportToPage => Click("Save To Page on a widget in the export dialog"),
    ExportPreset => In("app_state::app::PresetEvent"),
    Update => In("app_state::update::UpdateEvent"),
    Leave => In("app_state::leaving::Leave"),
    Leaving => In("app_state::leaving::LeavingEvent"),
    Settings => Command("app settings", "set"),
    MapChoice => In("app_state::map_settings::MapChange"),
    FolderChecked => Inside(ANSWER),
    FoldersShared => Inside("the recorder changed the shared folders"),
    FolderAside => Inside("a saved folder on a network drive turned out to hold the app's own data"),
    SettingsWrite => Inside(ANSWER),
    Theme => In("app_state::settings::ThemeEvent"),
    Input => In("app_state::input::InputEvent"),
    GameKeys => Inside("the game's own key file was read"),
    RecordingKey => Click("a key binding's own row listens for the next key"),
    Details => In("app_state::details::DetailsEvent"),
    MapBorrowed => Inside(CLOCK),
    Visible => Inside(CLOCK),
    Width => Inside(CLOCK),
    Room => Inside(CLOCK),
    TimelineSpan => Inside(CLOCK),
    Tick => Inside(CLOCK),
    RetryArt => Click("the notice about missing pictures has the button"),
});

reach!(CAMPAIGN: enum app_state::session::CampaignEvent {
    Open => Command("app open", "recording"),
    Retry => Command("app open", "recording"),
    Close => Click("a campaign's menu in the header closes it"),
    ChooseBranch => Command("app open", "branch"),
    ChooseJoin => Command("app open", "join"),
    Rejoin => Command("app open", "join"),
    Moved => Inside(ANSWER),
    Opened => Inside(ANSWER),
    NotOpened => Inside(ANSWER),
    Repointed => Inside(ANSWER),
    NotRepointed => Inside(ANSWER),
    Superseded => Inside(ANSWER),
    AnalyticsUpdated => Inside(ANSWER),
    LevelsRead => Inside(ANSWER),
});

reach!(HEADER: enum app_state::country::HeaderEvent {
    Pick => Click("the header's country list picks a country"),
    Choose => Inside(ANSWER),
    Follow => Inside(UNUSED),
    At => Inside(CLOCK),
    Resolved => Inside(ANSWER),
    Reset => Inside(ANSWER),
});

reach!(SIMULATOR: enum app_state::simulator::SimulatorEvent {
    Retry => Click("the button on a simulator that could not read the game"),
    Read => Inside(ANSWER),
    Tab => Click("the tabs at the top of the simulator"),
    Panel => Click("a side's own list of what to change; `simulator setup` gives it as JSON to edit"),
    Nation => Click("the countries at the top of a side's panel"),
    Design => Click("a side's list of ship designs"),
    Hour => Click("the battle's own timeline; `simulator run --full` gives every hour"),
    Change => Command("simulator run", "setup"),
    Undo => Click("Undo at the top of the simulator"),
    Redo => Click("Redo at the top of the simulator"),
    New => Click("New Battle at the top of the simulator"),
    Country => Command("simulator setup", "setup"),
    Sailed => Inside(ANSWER),
    Enemy => Command("simulator setup", "setup"),
    List => Command("simulator catalogue", "recording"),
    Listed => Inside(ANSWER),
    TakeFleets => Click("the recorded task forces in a side's fleet menu"),
    TakeBattle => Command("simulator setup", "setup"),
    Taken => Inside(ANSWER),
    Run => Command("simulator run", "setup"),
    Stop => Click("the button beside running battles"),
    Fought => Inside(ANSWER),
    Ended => Inside(ANSWER),
    Hunt => Command("simulator search", "change"),
    Search => Command("simulator search", "setup"),
    Searched => Inside(ANSWER),
    UseFound => Click("the button on a found fleet; `simulator search` gives its code"),
    Compare => Click("the button that adds this battle to the comparison"),
    Uncompare => Click("the button on a compared battle"),
    UseCompared => Click("the button on a compared battle"),
    Save => Click("Save at the top of the simulator"),
    Load => Click("the simulator's own list of saved battles"),
    Delete => Click("the simulator's own list of saved battles"),
    Import => Command("simulator setup", "setup"),
    ShareBattle => Command("simulator setup", "setup"),
    ShareFleet => Click("Share on a side's own menu"),
    ShareDesign => Click("Share on a ship design's own menu"),
    Write => Inside(ANSWER),
});

reach!(MAP: enum app_state::map::MapEvent {
    Open => Command("app show", "place"),
    Close => Command("app show", "place"),
    Retry => Click("the message about a map that couldn't open has the button"),
    Camera => In("app_state::map::Camera"),
    Mode => Command("app map", "mode"),
    Shows => Inside(ANSWER),
    Created => Inside(ANSWER),
    NotCreated => Inside(ANSWER),
    Stopped => Inside(ANSWER),
    Changed => Inside(ANSWER),
});

reach!(MAP_CAMERA: struct app_state::map::Camera {
    mode => Click("Map, Fly and Walk in the map's top bar; `app map --move` places any of them"),
    overlays => Click("Overlays in the map's top bar"),
    aircraft => Click("the aircraft list in the free camera"),
});

reach!(MAP_BUTTON: enum viewer_combat::picker::Control {
    Slot => Command("app map", "mode"),
    All => Click("the button that opens the list of map modes; `app map --mode` picks one"),
    Toggle => Click("the button itself, beside the map modes"),
    Entry => Command("app map", "mode"),
    SlotEntry => Click("the list of map modes puts one on the bar"),
    Default => Click("the list of map modes puts the bar back"),
    FindView => Click("the button that opens the find window; `app map --frame` goes to a place"),
    Minimap => In("viewer_combat::minimap::Control"),
    Find => In("viewer_combat::find_view::Control"),
    Window => Inside(WINDOW_BODY),
});

reach!(MINIMAP: enum viewer_combat::minimap::Control {
    World => Command("app map", "move"),
    Handle => Click("the minimap's own tab"),
    OffensivePing => Click("the minimap's own ping buttons"),
    DefensivePing => Click("the minimap's own ping buttons"),
});

reach!(MAP_FIND: enum viewer_combat::find_view::Control {
    Field => Command("app type", "text"),
    Result => Click("the find window's own results; `app map --frame` goes to a province by number"),
    Find => Click("the find window's own buttons"),
    Home => Click("the find window's own buttons"),
    Back => Click("the find window's own buttons"),
    Window => Inside(WINDOW_BODY),
});

reach!(MAP_ORDER: enum viewer_combat::confirmation::Control {
    Accept => Click("the map's own question about an order"),
    Decline => Click("the map's own question about an order"),
    Window => Inside(WINDOW_BODY),
});

reach!(POPOUT: enum app_state::map::PopOutEvent {
    Open => Click("Pop Out Map in the top bar"),
    Close => Click("Bring Map Back in the top bar"),
    NextMonitor => Inside("the user owns where the popped-out map is"),
    Retry => Click("the message about a pop-out that couldn't open has the button"),
    Made => Inside(ANSWER),
    NotMade => Inside(ANSWER),
    Lost => Inside(ANSWER),
    Moved => Inside(ANSWER),
    NotMoved => Inside(ANSWER),
});

reach!(NOTICE: enum app_state::notice::NoticeEvent {
    Dismiss => Click("a notice's own close button"),
    Post => Inside(ANSWER),
    End => Inside(ANSWER),
    Raise => Inside(ANSWER),
    Applied => Inside(ANSWER),
});

reach!(FILES: enum app_state::files::FilesEvent {
    Start => In("app_state::files::Job"),
    StartUnder => In("app_state::files::Job"),
    Cancel => Click("the file's own row in Settings"),
    Retry => Click("the file's own row in Settings"),
    Dismiss => Click("the file's own row in Settings"),
    Imported => Inside(ANSWER),
    Exported => Inside(ANSWER),
    Stored => Inside(ANSWER),
    NotDone => Inside(ANSWER),
});

reach!(FILE_JOB: enum app_state::files::Job {
    ImportTheme => Command("app click", "file"),
    ExportTheme => Command("app click", "file"),
    StoreImage => Command("app click", "file"),
});

reach!(LIBRARY: enum app_state::library::LibraryEvent {
    SetFolder => Setting("folders.recordings"),
    Clear => Setting("folders.recordings"),
    Refresh => Command("library list", ""),
    Retry => Command("library list", ""),
    Moved => Inside("a file in the recordings folder changed"),
    Read => Inside(ANSWER),
    Reading => Inside(ANSWER),
    Listed => Inside(ANSWER),
    Looked => Inside(ANSWER),
    NotListed => Inside(ANSWER),
});

reach!(EDITS: enum app_state::library::EditsEvent {
    Do => In("app_state::library::Job"),
    Done => Inside(ANSWER),
    Retry => Command("recording edit", "recording"),
    Dismiss => Click("the message about the change has the button"),
    Loaded => Inside(ANSWER),
});

reach!(EDIT_JOB: enum app_state::library::Job {
    Rename => Command("recording edit", "name"),
    Flag => Command("recording edit", "flag"),
});

reach!(NOTES: enum app_state::session::NoteEdit {
    Rename => Inside(UNUSED),
    Flag => Inside(UNUSED),
    Pin => Click("a recording's menu in the library pins it"),
    Faction => Inside(UNUSED),
    CountryColour => Click("Settings, Widgets gives a country its colour"),
    Join => Command("app open", "join"),
    Aircraft => Click("the aircraft list in the free camera"),
    Branch => Command("app open", "branch"),
    Place => Inside("where the user left off"),
    Last => Inside("where the user left off"),
    Shared => Inside(UNUSED),
    ColourSet => Inside(UNUSED),
    DropColourSet => Inside(UNUSED),
});

reach!(PLAYBACK: enum app_state::playback::PlaybackEvent {
    Open => Inside(ANSWER),
    Follow => Inside(ANSWER),
    Extend => Inside(ANSWER),
    Close => Inside(ANSWER),
    Play => Command("app playback", "play"),
    Pause => Command("app playback", "pause"),
    Toggle => Command("app playback", "play"),
    Seek => Command("app playback", "seek"),
    Step => Command("app playback", "step"),
    Speed => Command("app playback", "hours-per-second"),
    ScrubBegin => Command("app drag", "by"),
    ScrubMove => Command("app drag", "by"),
    ScrubEnd => Command("app drag", "by"),
    Tick => Inside(CLOCK),
});

reach!(SPEEDS: enum app_state::speeds::SpeedEvent {
    Level => Command("app playback", "speed"),
    Up => Command("app playback", "speed"),
    Down => Command("app playback", "speed"),
});

reach!(PAGES: enum app_state::pages::PagesEvent {
    Show => Command("app show", "place"),
    AddPage => Command("app page", "new"),
    BeginRename => Command("app page", "rename"),
    MovePage => Command("app page", "position"),
    DeletePage => Command("app page", "delete"),
    ResetPages => Click("Settings puts every page back at once; `app page --reset` does one"),
    ResetOverrides => Click("Settings puts one widget default back everywhere"),
    Edit => Inside(EDITOR),
    Undo => Inside(EDITOR),
    Redo => Inside(EDITOR),
    Done => Inside(EDITOR),
    Discard => Inside(EDITOR),
    Reset => Command("app page", "reset"),
    Confirm => Inside(EDITOR),
    Back => Inside(EDITOR),
    Picker => Command("app page", "views"),
    Query => Command("app page", "views"),
    Pick => Command("app page", "add"),
    Add => Command("app page", "add"),
    Move => Command("app page", "place"),
    Resize => Command("app page", "place"),
    Remove => Command("app page", "remove"),
    Name => Command("app page", "rename"),
    Save => Command("app page", "duplicate"),
    Change => In("app_state::layout::Change"),
    AddRooted => Click("a drilled-into row's own menu adds it as a widget"),
    AddDrawn => Click("a drilled-into widget's own menu adds it to the page"),
    Collect => Click("a row's own menu collects it into a widget"),
    CommitAll => Inside(EDITOR),
    AddPreset => Click("the widget picker's presets, in Edit Layout"),
});

reach!(FRAMES: enum app_state::frame::FramesEvent {
    Open => Command("app widget", "menu"),
    Close => Command("app widget", "menu"),
    Set => In("app_state::layout::Change"),
    Chosen => In("app_state::layout::Change"),
    Reset => Command("app widget", "reset"),
    Undo => Command("app widget", "undo"),
    Tick => Inside(CLOCK),
    Gone => Inside(ANSWER),
    Shown => Inside(CLOCK),
});

reach!(WIDGET: enum app_state::layout::Change {
    View => Click("the widget's view menu, which `app widget --menu view` opens"),
    Option => Command("app widget", "option"),
    Countries => Click("the widget's country menu, which `app widget --menu countries` opens"),
    Time => Click("the widget's time menu, which `app widget --menu time` opens"),
    Title => Command("app widget", "title"),
    Zoom => Command("app widget", "zoom"),
    Reads => Command("app widget", "campaign"),
    Table => Click("a table's column headings and its settings menu"),
    Folded => Click("a table row's own arrow"),
    Stack => Click("the widget's view menu ticks and orders its views, and their handles drag"),
    Settings => Command("app widget", "option"),
    UseDefault => Click("an option's own menu goes back to the default"),
});

reach!(EXPAND: enum app_state::frame::Expand {
    Toggle => Command("app widget", "expand"),
    Restore => Command("app widget", "restore"),
});

reach!(EXPORT_DIALOG: enum app_state::export::ExportEvent {
    Configure => Command("export", "recording"),
    Moved => Inside(ANSWER),
    Edit => In("app_state::export::ExportConfig"),
    Drilled => Click("a drilled-into widget's own menu exports what it shows"),
    Camera => In("app_state::export::CameraSpec"),
    Board => In("app_state::export::Board"),
    Select => Inside(DIALOG),
    Undo => Inside(DIALOG),
    Redo => Inside(DIALOG),
    Placed => Command("export", "camera"),
    Seek => Inside(DIALOG),
    Frame => Command("export", "framing"),
    Refix => Command("export", "camera"),
    ResetFraming => Inside(DIALOG),
    Reframe => Command("export", "crop"),
    Destination => Command("export", "out"),
    Viewport => Command("export", "viewport"),
    Preview => Command("render", "out"),
    PreviewShown => Inside(ANSWER),
    PreviewFailed => Inside(ANSWER),
    Start => Command("export", "out"),
    Picked => Command("app click", "file"),
    Progress => Inside(ANSWER),
    Finished => Inside(ANSWER),
    NotFinished => Inside(ANSWER),
    Cancel => Inside(DIALOG),
    Retry => Inside(DIALOG),
    SavePartial => Click("the export dialog, when an export stops early"),
    Reveal => Click("the export dialog shows the file in its folder"),
    OpenFile => Click("Open on a finished export"),
    CopyFile => Click("Copy File on a finished export"),
    Another => Inside(DIALOG),
    Dismiss => Inside(DIALOG),
    Hide => Inside(DIALOG),
    Show => Inside(DIALOG),
    Closed => Inside(ANSWER),
});

reach!(EXPORT_CONFIG: struct app_state::export::ExportConfig {
    from => Command("export", "from"),
    to => Command("export", "to"),
    hours_per_second => Command("export", "speed"),
    skip_gaps => Command("export", "linear"),
    cut_card_seconds => Command("export", "cut-seconds"),
    width => Command("export", "size"),
    height => Command("export", "size"),
    fps => Command("export", "fps"),
    quality => Command("export", "quality"),
    date_stamp => Command("export", "date-stamp"),
    audio => Inside("the app exports no sound yet, and says so"),
    output => Command("export", "out"),
    at => Command("render", "hour"),
    crop => Command("export", "crop"),
    follow_pinned => Command("export", "follow-pinned"),
    header => In("app_state::export::Header"),
    shape => Command("export", "preset"),
    interface => Command("export", "interface-scale"),
    size_limit => Command("export", "size-limit"),
    auto_size => Command("export", "size"),
    auto_fps => Command("export", "fps"),
    speed_kept => Inside("whether the speed was chosen or worked out"),
    seam => Command("export", "seam"),
    loop_fps => Command("export", "fps"),
});

reach!(EXPORT_HEADER: struct app_state::export::Header {
    title => Click("the export dialog, under On Screen, when it shows widgets"),
    country => Click("the export dialog, under On Screen, when it shows widgets"),
    path => Click("the export dialog, under On Screen, when it shows widgets"),
    total => Click("the export dialog, under On Screen, when it shows widgets"),
});

reach!(EXPORT_CAMERA: struct app_state::export::CameraSpec {
    mode => Command("export", "framing"),
    framings => Command("export", "framing"),
    follow => Command("export", "follow"),
    country => Command("export", "country"),
    country_slot => Command("export", "country"),
    unit => Command("export", "follow"),
    zoom => Command("export", "follow-zoom"),
});

reach!(EXPORT_BOARD: struct app_state::export::Board {
    map => Command("export", "target"),
    tiles => Command("export", "slot"),
    shown => Command("export", "slot"),
    arrange => In("app_state::export::Arrange"),
    hand => Command("export", "slot"),
});

reach!(EXPORT_ARRANGE: enum app_state::export::Arrange {
    Grid => Command("export", "framing"),
    Page => Command("export", "framing"),
    Viewport => Command("export", "framing"),
    Beside => Command("export", "layout"),
    Corners => Command("export", "layout"),
});

reach!(EXPORT_PRESET: enum app_state::app::PresetEvent {
    Use => Click(PRESETS),
    Save => Click(PRESETS),
    Delete => Click(PRESETS),
});

reach!(UPDATE: enum app_state::update::UpdateEvent {
    Check => Click("Settings, About & Data"),
    Download => Click("the sidebar's update button"),
    Install => Click("the sidebar's update button"),
    ChannelChanged => Setting("channel"),
    Tick => Inside(CLOCK),
    Checked => Inside(ANSWER),
    NotChecked => Inside(ANSWER),
    Progress => Inside(ANSWER),
    Downloaded => Inside(ANSWER),
    NotDownloaded => Inside(ANSWER),
    NotInstalled => Inside(ANSWER),
});

reach!(LEAVE: enum app_state::leaving::Leave {
    Close => Click("the window's own close button; `session stop` ends a hidden session"),
    Restart => Click("the sidebar's update button"),
});

reach!(LEAVING: enum app_state::leaving::LeavingEvent {
    Request => Inside(ANSWER),
    Stay => Click("the question about unsaved work"),
    Discard => Click("the question about unsaved work"),
    Save => Click("the question about unsaved work"),
    Unsaved => Inside(ANSWER),
    RestartFailed => Inside(ANSWER),
    Tick => Inside(CLOCK),
});

reach!(MAP_CHOICE: enum app_state::map_settings::MapChange {
    Switch => Setting("map.shadows"),
    Samples => Setting("map.samples"),
    Texture => Setting("map.texture"),
    Volume => Setting("map.volume.music"),
    VisualMods => Setting("map.visual_mods"),
    Fog => Setting("map.fog"),
    Inherit => Click("Settings, Map puts every choice back to the game's at once"),
});

reach!(THEME: enum app_state::settings::ThemeEvent {
    Begin => Click("Settings, Appearance: New Theme, or a theme's own buttons"),
    Edit => Click("the theme editor"),
    Half => Click("the theme editor"),
    Save => Click("the theme editor"),
    Cancel => Click("the theme editor"),
});

reach!(INPUT: enum app_state::input::InputEvent {
    PointerDown => Command("app click", "target"),
    PointerUp => Command("app click", "target"),
    PointerCancel => Inside(ANSWER),
    PointerMove => Command("app hover", "target"),
    Wheel => Command("app scroll", "by"),
    KeyDown => Command("app key", "combo"),
    KeyUp => Command("app key", "seconds"),
    Text => Command("app type", "text"),
    Paste => Command("app type", "text"),
    Compose => Command("app type", "text"),
    Focus => Command("app click", "target"),
    FocusLost => Inside(ANSWER),
    Grab => Inside(ANSWER),
    SpeedKeys => Inside(ANSWER),
});

reach!(DETAILS: enum app_state::details::DetailsEvent {
    Open => Click("the row or the map object the window is about"),
    Seen => Inside(CLOCK),
    Late => Inside(CLOCK),
    Raise => Click("the window itself"),
    Retarget => Click("a name inside the window"),
    Drag => Command("app drag", "by"),
    Resize => Command("app drag", "by"),
    Home => Click("the window's own title bar"),
    Close => Click("the window's own close button"),
    Escape => Command("app key", "combo"),
    Viewport => Inside(CLOCK),
    Playhead => Inside(CLOCK),
    Shown => Inside(ANSWER),
    Transport => Inside(ANSWER),
});

reach!(INTERFACE: enum app_base::ui_types::Act {
    App => In("app_state::app::AppEvent"),
    AgentStop => Inside("only the user stops an agent"),
    RetryMap => Click("the message about a map that couldn't open has the button"),
    RetryCountries => Click("the message in the country list has the button"),
    PickFolder => Command("app click", "file"),
    PickRecording => Command("app click", "file"),
    UpdateAndReopen => Click("the message about a newer recording has the button"),
    #[cfg(windows)]
    OpenRecorder => Click("Open BattlePlan Recorder in the sidebar; `record` commands need no panel"),
    DetectFolders => Click("Detect Folders in Settings"),
    PickTheme => Command("app click", "file"),
    PickImage => Command("app click", "file"),
    ForgetImage => Click("a stored image's own Remove button, in the theme editor"),
    PickExport => Command("app click", "file"),
    ListFonts => Inside(ANSWER),
    PickEncoder => Command("app click", "file"),
    CopyDiagnostics => Click("Settings, About & Data"),
    CopyText => Click("the button beside the text"),
    RefreshVisualMods => Click("Settings, Map reads the installed visual mods again"),
    ShowDetail => Click("a message's Details button"),
    CloseDetail => Click("the message's own close button"),
    CloseIconMenu => Command("app key", "combo"),
    PreviewClick => Command("app click", "target"),
    ActivateWidget => Command("app click", "target"),
    StaleActivation => Inside(ANSWER),
    FocusWidget => Command("app click", "target"),
    KeysInto => Command("app key", "combo"),
    MapAccess => Command("app click", "target"),
    ActivateDetail => Command("app click", "target"),
    StepDetail => Command("app key", "combo"),
    FocusDetail => Command("app click", "target"),
    Aircraft => In("app_base::ui_types::AircraftAction"),
    Lifted => Command("app page", "place"),
    Dragged => Command("app page", "place"),
    Announce => Inside(ANSWER),
    Window => In("app_base::ui_types::WindowAsk"),
});

reach!(WINDOW: enum app_base::ui_types::WindowAsk {
    Minimise => Inside("the user owns the window's size and place"),
    Maximise => Inside("the user owns the window's size and place"),
    Restore => Inside("the user owns the window's size and place"),
    Drag => Inside("the user owns the window's size and place"),
    Resize => Inside("the user owns the window's size and place"),
    FullScreen => Command("app key", "combo"),
});

reach!(AIRCRAFT: enum app_base::ui_types::AircraftAction {
    Toggle => Click("the aircraft list in the free camera"),
    Close => Click("the aircraft list in the free camera"),
    Query => Command("app type", "text"),
    Origin => Click("the aircraft list in the free camera"),
    IncludeInstalled => Click("the aircraft list in the free camera"),
    Retry => Click("the aircraft list in the free camera"),
    VisibleTags => Inside(ANSWER),
});

reach!(WIDGET_INTENT: enum widget_core::Intent {
    Control => In("widget_core::FrameControl"),
    State => In("widget_core::body::Action"),
    OpenDetail => Click("the row or mark the window is about"),
    Copy => Command("app key", "combo"),
    IconMenu => Command("app click", "button"),
    Announce => Inside(ANSWER),
    Drill => Click("the row or mark whose own numbers it opens"),
    Rows => Click("the row's own box"),
    Collect => Click("a row's own menu collects it into a widget"),
    ChooseColumns => Command("app widget", "menu"),
});

reach!(WIDGET_STATE: enum widget_core::body::Action {
    ChangeTime => Command("app widget", "menu"),
    Details => Click("the button in the widget's own message"),
    Retry => Click("the button in the widget's own message"),
    ChooseCountry => Command("app widget", "menu"),
    ChooseCountries => Command("app widget", "menu"),
    Choose => Command("app widget", "menu"),
    Pick => Click("the button in the widget's own message"),
    Back => Click("the button in the widget's own message"),
});

reach!(WIDGET_CONTROL: enum widget_core::FrameControl {
    Grip => Command("app page", "place"),
    Icon => Command("app click", "button"),
    Title => Command("app hover", "target"),
    Measure => Command("app widget", "menu"),
    Country => Command("app widget", "menu"),
    ViewMenu => Command("app widget", "menu"),
    Time => Command("app widget", "menu"),
    Back => Click("a drilled-into widget's own path"),
    Menu => Command("app widget", "menu"),
    Expand => Command("app widget", "expand"),
    Crumb => Click("a drilled-into widget's own path"),
    Total => Command("app hover", "target"),
    Scope => Command("app hover", "target"),
});

reach!(DETAIL_PART: enum crate::details::Part {
    Title => Command("app drag", "by"),
    Row => Click("the row itself, which opens what it names"),
    Close => Click("the window's own close button"),
    Body => Inside(WINDOW_BODY),
});

reach!(BATTLE_HIT: enum crate::details::battle::Hit {
    Title => Command("app drag", "by"),
    Result => Command("app hover", "target"),
    Side => Setting("windows.battle.land"),
    Panel => Setting("windows.battle.collapsed"),
    Close => Click("the window's own close button"),
    Play => Click("the window's own time controls"),
    Scrub => Command("app drag", "by"),
    Retry => Click("the button in the window's own message"),
    Game => Click("the game's own window inside this one"),
    Pane => Inside(WINDOW_BODY),
    Fold => Setting("windows.battle.folds.land.Course"),
    Segment => Setting("windows.battle.choices.land.Course"),
    Overflow => Click("a section's own More menu"),
    More => Click("the end of a section's list"),
    Item => Command("app hover", "target"),
    Body => Inside(WINDOW_BODY),
});

reach!(LEADER_HIT: enum crate::details::leaders::Hit {
    Title => Command("app drag", "by"),
    Prev => Click("the window's own title bar"),
    Next => Click("the window's own title bar"),
    Pin => Click("the window's own title bar"),
    Gear => Click("the window's own title bar"),
    Columns => Setting("windows.dossier_columns"),
    Fold => Click("a section's own heading"),
    Close => Click("the window's own close button"),
    Retry => Click("the button in the window's own message"),
    Body => Inside(WINDOW_BODY),
});

reach!(GAME_HIT: enum crate::details::game::Hit {
    Close => Click("the window's own close button"),
    Body => Inside(WINDOW_BODY),
    PreviousDesign => Click("the arrows beside a design's name"),
    NextDesign => Click("the arrows beside a design's name"),
    DesignButton => Click("Duplicate or Reset under a design"),
    Region => Click("the game's own buttons inside the window"),
});

reach!(SETTINGS: struct app_state::settings::Settings {
    appearance => In("app_state::settings::Appearance"),
    typography => In("app_state::settings::Typography"),
    sidebar_icons => Setting("sidebar_icons"),
    widget_icons => Setting("widget_icons"),
    themes => Command("app click", "file"),
    backdrops => Setting("backdrops"),
    sidebar => In("app_state::settings::Sidebar"),
    folders => In("app_state::settings::Folders"),
    review_folders => Setting("review_folders"),
    map => In("app_state::settings::MapSettings"),
    channel => Setting("channel"),
    export_backend => Setting("export_backend"),
    catalogue => In("app_state::settings::CatalogueView"),
    show_hidden => Setting("show_hidden"),
    windows => In("app_state::settings::WindowViews"),
    exports => Click(PRESETS),
    widgets => In("app_state::widget_defaults::WidgetDefaults"),
    keys => Setting("keys.map.pan-right"),
});

reach!(APPEARANCE: struct app_state::settings::Appearance {
    scheme => Setting("appearance.scheme"),
    theme => Setting("appearance.theme"),
    motion => Setting("appearance.motion"),
    transparency => Setting("appearance.transparency"),
    chart_motion => Setting("appearance.chart_motion"),
    smooth_numbers => Setting("appearance.smooth_numbers"),
    frame_rate => Setting("appearance.frame_rate"),
    country_colours => Setting("appearance.country_colours"),
    expanded_align => Setting("appearance.expanded_align"),
    colour_saturation => Setting("appearance.colour_saturation"),
});

reach!(TYPOGRAPHY: struct app_state::settings::Typography {
    size => Setting("typography.size"),
    word_wrap => Setting("typography.word_wrap"),
});

reach!(SIDEBAR: struct app_state::settings::Sidebar {
    shown => Setting("sidebar.shown"),
    width => Setting("sidebar.width"),
});

reach!(FOLDERS: struct app_state::settings::Folders {
    game => Setting("folders.game"),
    user => Setting("folders.user"),
    recordings => Setting("folders.recordings"),
});

reach!(MAP_SETTINGS: struct app_state::settings::MapSettings {
    vsync => Setting("map.vsync"),
    interface_scale => Setting("map.interface_scale"),
    map_scale => Setting("map.map_scale"),
    frame_limit => Setting("map.frame_limit"),
    fog => Setting("map.fog"),
    diagnostics => Setting("map.diagnostics"),
    muted => Setting("map.muted"),
    choices => In("app_state::map_settings::MapChoices"),
    overlay => Setting("map.overlay"),
});

reach!(MAP_CHOICES: struct app_state::map_settings::MapChoices {
    switches => Setting("map.shadows"),
    samples => Setting("map.samples"),
    texture => Setting("map.texture"),
    volumes => Setting("map.volume.music"),
    visual_mods => Setting("map.visual_mods"),
});

reach!(CATALOGUE: struct app_state::settings::CatalogueView {
    look => Setting("catalogue.look"),
    columns => Setting("catalogue.columns"),
});

reach!(WINDOWS: struct app_state::settings::WindowViews {
    battle => In("app_state::settings::BattleView"),
    dossier_columns => Setting("windows.dossier_columns"),
    designers_unlocked_only => Setting("windows.designers_unlocked_only"),
    designs => Setting("windows.designs"),
});

reach!(BATTLES: struct app_state::settings::BattleView {
    land => Setting("windows.battle.land"),
    naval => Setting("windows.battle.naval"),
    collapsed => Setting("windows.battle.collapsed"),
    folds => Setting("windows.battle.folds.land.Course"),
    choices => Setting("windows.battle.choices.land.Course"),
});

reach!(WIDGET_DEFAULTS: struct app_state::widget_defaults::WidgetDefaults {
    footers => Setting("widgets.footers"),
    highlight => Setting("widgets.highlight"),
    always_show => Setting("widgets.always_show"),
    top => Setting("widgets.top"),
    rank_changes => Setting("widgets.rank_changes"),
    row_height => Setting("widgets.row_height"),
    bars => Setting("widgets.bars"),
    legend => Setting("widgets.legend"),
    end_labels => Setting("widgets.end_labels"),
    bar_labels => Setting("widgets.bar_labels"),
    area => Setting("widgets.area"),
    ratio => Setting("widgets.ratio"),
    time_axis => Setting("widgets.time_axis"),
    art => Setting("widgets.art"),
    ended => Setting("widgets.ended"),
    count_for => Setting("widgets.count_for"),
    names => Setting("widgets.country_names"),
});
