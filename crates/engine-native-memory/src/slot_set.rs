
pub const DIRECT: u32 = 1 << 16;
const WORDS: usize = DIRECT as usize / 64;
const REMEMBERED: usize = 128;

pub struct SlotSet {
    bits: [u64; WORDS],
    marked: [u32; REMEMBERED],
    marked_len: usize,
    spilled: bool,
}

impl SlotSet {
    #[expect(
        clippy::new_without_default,
        reason = "SlotSet is built only through new by its walks, and no caller needs Default"
    )]
    pub fn new() -> Self {
        Self {
            bits: [0; WORDS],
            marked: [0; REMEMBERED],
            marked_len: 0,
            spilled: false,
        }
    }

    pub fn insert<E>(
        &mut self,
        slot: u32,
        seen_before: impl FnOnce() -> Result<bool, E>,
    ) -> Result<bool, E> {
        if slot >= DIRECT {
            return seen_before();
        }
        let (word, bit) = ((slot / 64) as usize, 1u64 << (slot % 64));
        if self.bits[word] & bit != 0 {
            return Ok(true);
        }
        self.bits[word] |= bit;
        if self.marked_len < REMEMBERED {
            self.marked[self.marked_len] = slot;
            self.marked_len += 1;
        } else {
            self.spilled = true;
        }
        Ok(false)
    }

    pub fn clear(&mut self) {
        if self.spilled {
            self.bits = [0; WORDS];
        } else {
            for &slot in &self.marked[..self.marked_len] {
                self.bits[(slot / 64) as usize] = 0;
            }
        }
        self.marked_len = 0;
        self.spilled = false;
    }
}
