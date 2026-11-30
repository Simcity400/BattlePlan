use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodecError(pub &'static str);

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for CodecError {}

pub trait Codec {
    type State: Clone + PartialEq;

    fn encode_full(&mut self, state: &Self::State, out: &mut Vec<u8>);

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Self::State, CodecError>;

    fn encode_delta(&mut self, base: &Self::State, new: &Self::State, out: &mut Vec<u8>);

    fn apply_delta(&mut self, state: &mut Self::State, delta: &[u8]) -> Result<(), CodecError>;

    fn reapply(
        &mut self,
        state: &mut Self::State,
        base: &Self::State,
        previous: Option<&[u8]>,
        delta: &[u8],
    ) -> Result<(), CodecError> {
        let _ = previous;
        state.clone_from(base);
        self.apply_delta(state, delta)
    }
}
