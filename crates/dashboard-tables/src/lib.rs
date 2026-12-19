use content_reader_localisation::localisation::Localisation;

pub mod refusal;
pub mod state_resources;
pub mod table_access;

pub use refusal::Failure;

pub const REFUSED: &str = "refused token: ";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Store {
    Global,
    Country(u32),
    State(u32),
    Character(u32),
    Project {
        owner: u32,
        id: u32,
    },
    IndustrialOrganisation(u64),
}

pub fn fold_token(key: &str) -> String {
    key.to_ascii_lowercase()
}

pub fn ongoing(start_hour: i32, end_hour: i32, hour: replay_data::Hour) -> bool {
    end_hour <= start_hour || hour < end_hour
}

pub fn fixed_round(value: i64) -> i64 {
    if value < 0 {
        value.wrapping_sub(50_000) / state_resources::ONE
    } else {
        value.wrapping_add(50_000) / state_resources::ONE
    }
}

pub fn stored_text(
    localisation: &Localisation,
    recorded: &str,
    bytes: &[u8],
    what: &str,
) -> Result<String, String> {
    if !bytes.is_empty() && localisation.language.is_empty() {
        return Err(format!(
            "{what} is text the game stored in {recorded} without its key, and the game language \
             it would be shown in is unknown"
        ));
    }
    if !bytes.is_empty() && recorded != localisation.language {
        return Err(format!(
            "{what} is text the game stored in {recorded} without its key, and the viewer's language is {}",
            localisation.language
        ));
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| format!("{what} is not UTF-8"))
}
