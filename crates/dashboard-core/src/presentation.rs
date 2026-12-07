use content_reader_layers::content::visual::Choice;

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub struct Presentation {
    pub visual_mods: Vec<Choice>,
    pub revision: String,
}

impl Presentation {
    pub fn is_empty(&self) -> bool {
        self.visual_mods.is_empty()
    }
}
