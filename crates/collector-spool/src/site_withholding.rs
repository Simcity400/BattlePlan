use collector_memory::read_accounting;
use replay_data::rows::TableId;
use replay_frame::frame::{FrameInput, TableView};
use std::io;

pub(crate) fn apply(source: &mut FrameInput) -> io::Result<()> {
    for table in TableId::ALL {
        let reason = if let Some(key) = read_accounting::withheld(table) {
            engine_sites::located()
                .and_then(|located| located.message(key))
                .unwrap_or("a game site this table reads is withheld on this build")
        } else if let Some(token) = read_accounting::withheld_fixed(table) {
            engine_executable::fixed_tokens::check(token).err().unwrap_or(token.mismatch())
        } else {
            continue;
        };
        source.tables[table.index()] = TableView::Unavailable {
            reason: engine_allocation::string(reason)?,
        }
        .into();
    }
    Ok(())
}
