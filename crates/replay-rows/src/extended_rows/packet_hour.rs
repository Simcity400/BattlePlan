use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub enum PacketHour {
    #[default]
    Host,
    Stamped(i32),
}

impl PacketHour {
    pub fn fresh_at(self, hour: i32) -> bool {
        match self {
            Self::Host => true,
            Self::Stamped(stamp) => stamp == hour,
        }
    }

    pub fn stamp(self) -> Option<i32> {
        match self {
            Self::Host => None,
            Self::Stamped(stamp) => Some(stamp),
        }
    }
}

impl std::fmt::Display for PacketHour {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Host => f.write_str("its host row's hour"),
            Self::Stamped(stamp) => write!(f, "{stamp}"),
        }
    }
}

impl Value for PacketHour {
    fn heap_bytes(&self) -> usize {
        0
    }
    const MINIMUM_ENCODED_BYTES: usize = 0;

    fn encoded_bytes(&self) -> io::Result<usize> {
        match self {
            Self::Host => Ok(0),
            Self::Stamped(_) => Err(invalid("historical packet hour cannot be written")),
        }
    }
    fn recorded_bytes(&self) -> io::Result<usize> {
        Ok(match self {
            Self::Host => 0,
            Self::Stamped(_) => size_of::<i32>(),
        })
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }
    fn encode_reserved(&self, _output: &mut Vec<u8>) -> io::Result<()> {
        match self {
            Self::Host => Ok(()),
            Self::Stamped(_) => Err(invalid("historical packet hour cannot be written")),
        }
    }
    fn decode(_input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(Self::Host)
    }
}


