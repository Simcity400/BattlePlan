
#[derive(Clone)]
pub struct Budget {
    remaining: usize,
    steady: bool,
    cut: bool,
    floor: usize,
    made: usize,
    held: usize,
}

impl Budget {
    pub fn read(defines: &content_reader_defines::defines::Defines) -> std::io::Result<i32> {
        defines.int32("NGraphics", "MAX_MESHES_LOADED_PER_FRAME")
    }

    pub fn new(limit: i32, steady: bool) -> Self {
        Self {
            remaining: limit.max(0) as usize,
            steady,
            cut: false,
            floor: usize::MAX,
            made: 0,
            held: 0,
        }
    }


    pub fn set_floor(&mut self, floor: usize) {
        self.floor = floor;
    }

    pub fn cut(&mut self) {
        self.cut = true;
    }

    pub fn is_cut(&self) -> bool {
        self.cut
    }

    pub fn holding(&self) -> bool {
        self.cut && self.made >= self.floor
    }

    pub fn remaining(&self) -> usize {
        if self.steady {
            usize::MAX
        } else if self.holding() {
            0
        } else {
            self.remaining
        }
    }

    pub fn held(&self) -> usize {
        self.held
    }

    pub fn hold(&mut self, creations: usize) {
        self.held += creations;
    }

    pub fn charge(&mut self) {
        self.remaining = self.remaining.saturating_sub(1);
        self.made += 1;
    }

    pub fn take(&mut self) -> bool {
        if self.steady {
            return true;
        }
        if self.holding() {
            self.held += 1;
            return false;
        }
        if self.remaining == 0 {
            return false;
        }
        self.remaining -= 1;
        self.made += 1;
        true
    }
}

pub trait Interleaved {
    type Placed;
    fn through(&mut self, province: u32, budget: &mut Budget);
    fn finish(self, budget: &mut Budget) -> Option<Vec<Self::Placed>>;
}
