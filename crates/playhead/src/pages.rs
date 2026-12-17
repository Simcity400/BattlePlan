#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableWritten {
    Written,
    Unwritten,
    Withheld(String),
    Damaged(String),
}
