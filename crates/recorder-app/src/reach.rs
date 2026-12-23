use app_agent::reach;
use app_agent::reach::Reach::{Command, Inside};

reach!(_: enum crate::model::Act {
    View => Inside("which part of the panel is shown"),
    ToggleAsk => Inside("the panel asks before it stops; `record stop` says which it means"),
    AskDiscard => Inside("the panel asks before it discards; `record stop` says which it means"),
    CancelDiscard => Inside("the panel asks before it discards; `record stop` says which it means"),
    Stop => Command("record stop", "discard"),
    Record => Command("record start", ""),
    StopTrying => Inside("only the user says that a campaign goes unrecorded"),
    Open => Command("app open", "recording"),
    ShowFiles => Inside("shows a folder in the user's own Explorer"),
    UserFolder => Command("record settings", "set"),
    Folder => Inside("shows a folder in the user's own Explorer"),
    Settings => Command("record settings", "set"),
    Campaign => Command("record settings", "campaign"),
    SaveFolder => Command("record settings", "set"),
    Waiting => Command("record stop", "waiting"),
    AskDiscardWaiting => Inside("the panel asks before it discards; `record stop` says which it means"),
    Reveal => Inside("shows a file in the user's own Explorer"),
    Relist => Command("library list", ""),
    Dismiss => Inside("clears a message the user has read"),
    ReadSettings => Command("record settings", ""),
    UpdatePress => Inside("only the user updates the recorder"),
    UpdateRestart => Inside("only the user updates the recorder"),
    UpdateDismiss => Inside("only the user updates the recorder"),
    UpdateRetry => Inside("only the user updates the recorder"),
    Retry => Command("record stop", "discard"),
    Escape => Inside("which part of the panel is shown"),
    PromptSeen => Inside("which part of the panel is shown"),
    Close => Inside("the user owns the panel's window"),
    Minimise => Inside("the user owns the panel's window"),
    RowMenu => Inside("which part of the panel is shown"),
});

reach!(_: enum crate::tray::Item {
    Show => Inside("the user owns the panel's window"),
    OpenBattlePlan => Command("app open", "launch"),
    Start => Command("record start", ""),
    Save => Command("record stop", ""),
    Discard => Command("record stop", "discard"),
    Quit => Inside("only the user ends the recorder"),
});
