use engine_native_memory::memory::{RecordField, RecordLayout};

pub struct PosternLayout {
    original: RecordLayout<'static>,
    updated: RecordLayout<'static>,
}

impl PosternLayout {
    pub const fn new(
        original: &'static [RecordField],
        updated: &'static [RecordField],
        stride: usize,
    ) -> Self {
        Self {
            original: RecordLayout::new(original, stride).expect("original record layout"),
            updated: RecordLayout::new(updated, stride).expect("Postern 1.20.2 record layout"),
        }
    }

    #[inline]
    pub fn current(&'static self) -> &'static RecordLayout<'static> {
        if engine_sites::postern_1_20_2() {
            &self.updated
        } else {
            &self.original
        }
    }
}
