#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Availability<'a> {
    #[default]
    Open,
    Held(&'a str),
}

impl<'a> Availability<'a> {
    pub const fn held_if(held: bool, reason: &'a str) -> Self {
        if held { Self::Held(reason) } else { Self::Open }
    }

    pub const fn open(self) -> bool {
        matches!(self, Self::Open)
    }

    pub const fn reason(self) -> Option<&'a str> {
        match self {
            Self::Held(reason) => Some(reason),
            Self::Open => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    On,
    Off,
    Unknown,
}

impl Toggle {
    pub const fn on(self) -> Option<bool> {
        match self {
            Self::On => Some(true),
            Self::Off => Some(false),
            Self::Unknown => None,
        }
    }

    pub const fn flipped(self) -> bool {
        !matches!(self, Self::On)
    }
}

impl From<bool> for Toggle {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

impl From<Option<bool>> for Toggle {
    fn from(value: Option<bool>) -> Self {
        value.map_or(Self::Unknown, Self::from)
    }
}
