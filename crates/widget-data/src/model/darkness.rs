use super::cell::Cell;
use super::codec::{CodecError, Reader, Writer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Darkness {
    Gap,
    Blind,
    Varies,
    Load,
}

impl Darkness {
    const ALL: &[Darkness] = &[Darkness::Gap, Darkness::Blind, Darkness::Varies, Darkness::Load];

    fn index(self) -> u8 {
        Darkness::ALL.iter().position(|&d| d == self).and_then(|i| u8::try_from(i).ok()).unwrap_or(0)
    }

    pub fn cell(self) -> Cell {
        Cell::Int(i64::from(self.index()))
    }

    pub fn of(cell: &Cell) -> Option<Darkness> {
        cell.int().and_then(|i| usize::try_from(i).ok()).and_then(|i| Darkness::ALL.get(i).copied())
    }

    pub fn encode(self, w: &mut Writer) {
        w.u8(self.index());
    }

    pub fn decode(r: &mut Reader<'_>) -> Result<Darkness, CodecError> {
        let at = r.u8()?;
        Darkness::ALL.get(usize::from(at)).copied().ok_or(CodecError::BadTag(at))
    }

    pub fn label(self) -> &'static str {
        match self {
            Darkness::Blind => crate::missing::PART_NOT_RECORDED,
            Darkness::Load => crate::missing::SAVE_LOADED,
            Darkness::Gap | Darkness::Varies => crate::missing::RECORDING_GAP,
        }
    }

    pub fn gives_reason(self) -> bool {
        matches!(self, Darkness::Blind | Darkness::Load)
    }

    pub fn is_marker(self) -> bool {
        matches!(self, Darkness::Blind | Darkness::Load)
    }

    pub fn min_marker(self) -> Darkness {
        if self == Darkness::Load { Darkness::Blind } else { self }
    }

    pub fn words(self) -> &'static str {
        match self {
            Darkness::Gap => "No session was recorded",
            Darkness::Blind => "Recorded, but not read in full",
            Darkness::Varies => "Coverage varies within these hours",
            Darkness::Load => "A save was loaded here",
        }
    }
}
