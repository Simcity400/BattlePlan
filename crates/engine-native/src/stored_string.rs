use engine_native_memory::{Memory, msvc_string};
use game_base::raids::operands::NameReadError;

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    at: usize,
    offset: usize,
) -> Result<T, &'static str> {
    at.checked_add(offset)
        .filter(|_| at != 0)
        .and_then(|at| engine_native_memory::read(memory, at))
        .ok_or("raid tooltip operand unreadable")
}

pub struct StoredString {
    pub len: usize,
    source: usize,
    inline: Option<[u8; 16]>,
    whole: bool,
}

impl StoredString {
    pub fn read(memory: &impl Memory, at: usize) -> Result<Self, NameReadError> {
        Self::parse(memory, at, None)
    }

    pub fn read_whole(memory: &impl Memory, at: usize) -> Result<Self, NameReadError> {
        let header = engine_native_memory::read::<[u8; msvc_string::STRIDE]>(memory, at);
        Ok(Self {
            whole: true,
            ..Self::parse(memory, at, header)?
        })
    }

    pub fn from_whole_header(
        memory: &impl Memory,
        at: usize,
        header: [u8; msvc_string::STRIDE],
    ) -> Result<Self, NameReadError> {
        Ok(Self {
            whole: true,
            ..Self::parse(memory, at, Some(header))?
        })
    }

    fn parse(
        memory: &impl Memory,
        at: usize,
        header: Option<[u8; msvc_string::STRIDE]>,
    ) -> Result<Self, NameReadError> {
        use NameReadError::{Header, NullPointer, Overflow, Unreadable};
        let word = |offset: usize| match header {
            Some(header) => Ok(u64::from_le_bytes(
                header[offset..offset + 8].try_into().unwrap(),
            )),
            None => field::<u64>(memory, at, offset).map_err(|_| Unreadable),
        };
        let len = word(msvc_string::LENGTH)?;
        let capacity = word(msvc_string::CAPACITY)?;
        if len > capacity || capacity < msvc_string::INLINE_CAPACITY {
            return Err(Header);
        }
        let (source, inline) = if capacity == msvc_string::INLINE_CAPACITY {
            (at, header.map(|header| header[..16].try_into().unwrap()))
        } else {
            (usize::try_from(word(0)?).map_err(|_| Overflow)?, None)
        };
        if source == 0 {
            return Err(NullPointer);
        }
        let len = usize::try_from(len).map_err(|_| Overflow)?;
        let copied = len.checked_add(1).ok_or(Overflow)?;
        source.checked_add(copied).ok_or(Overflow)?;
        Ok(Self {
            len,
            source,
            inline,
            whole: false,
        })
    }

    pub fn source(&self) -> usize {
        self.source
    }

    pub fn inline_bytes(&self) -> Option<&[u8; 16]> {
        self.inline.as_ref()
    }

    pub fn copy(&self, memory: &impl Memory, output: &mut [u8]) -> Result<(), NameReadError> {
        use NameReadError::{Overflow, Terminator, Unreadable};
        let output = output.get_mut(..self.len).ok_or(Overflow)?;
        if let Some(inline) = &self.inline {
            if inline[self.len] != 0 {
                return Err(Terminator);
            }
            output.copy_from_slice(&inline[..self.len]);
            return Ok(());
        }
        if self.whole {
            let mut terminator = [0_u8; 1];
            let copied = memory.copy_scattered(
                [self.source, self.source + self.len],
                &mut [&mut *output, &mut terminator],
            );
            return match copied {
                2 if terminator[0] == 0 => Ok(()),
                2 => Err(Terminator),
                0 => match field::<u8>(memory, self.source, self.len) {
                    Ok(0) | Err(_) => Err(Unreadable),
                    Ok(_) => Err(Terminator),
                },
                _ => Err(Unreadable),
            };
        }
        if field::<u8>(memory, self.source, self.len).map_err(|_| Unreadable)? != 0 {
            return Err(Terminator);
        }
        if !engine_native_memory::read_slice(memory, self.source, output) {
            return Err(Unreadable);
        }
        Ok(())
    }
}
