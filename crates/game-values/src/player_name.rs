#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerName {
    Set(String),
    NotSet,
    Unreadable,
}

impl PlayerName {
    pub fn of(recorded: &[u8]) -> Self {
        match std::str::from_utf8(recorded) {
            Ok(name) if !name.trim().is_empty() => Self::Set(name.to_owned()),
            Ok(_) => Self::NotSet,
            Err(_) => Self::Unreadable,
        }
    }

    pub fn label(&self, player: i32) -> String {
        match self {
            Self::Set(name) => name.clone(),
            Self::NotSet => format!("Player {player} (name not set)"),
            Self::Unreadable => format!("Player {player} (name unreadable)"),
        }
    }

    pub fn memory_bytes(&self) -> usize {
        match self {
            Self::Set(name) => name.capacity(),
            Self::NotSet | Self::Unreadable => 0,
        }
    }
}
