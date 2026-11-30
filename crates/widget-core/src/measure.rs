#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontRole {
    FigureHero,
    FigureLarge,
    Title,
    Ui,
    Body,
    Data,
    Label,
    Micro,
}

impl FontRole {
    pub fn tabular(self) -> bool {
        !matches!(self, FontRole::Title | FontRole::Ui | FontRole::Body)
    }
}

pub trait TextMeasure {
    fn advance(&self, text: &str, role: FontRole, size: f32) -> f32;

    fn widest_digit(&self, role: FontRole, size: f32) -> f32;
}
