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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteMismatch {
    pub index: usize,
    pub what: &'static str,
}

impl fmt::Display for RouteMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "state {}: {}", self.index, self.what)
    }
}

impl std::error::Error for RouteMismatch {}

const ROUTES: [&str; 4] = ["the caller's value", "a keyframe of the caller's value", "the deltas from the start", "a keyframe of the deltas' result"];

pub fn check_routes<C: Codec>(codec: &mut C, states: &[C::State]) -> Result<(), RouteMismatch> {
    let keyframe = |codec: &mut C, state: &C::State, index: usize| {
        let mut bytes = Vec::new();
        codec.encode_full(state, &mut bytes);
        codec.decode_full(&bytes).map_err(|_| RouteMismatch { index, what: "a keyframe does not decode" })
    };
    let Some(first) = states.first() else { return Ok(()) };
    let mut chain = keyframe(codec, first, 0)?;
    for (index, expected) in states.iter().enumerate() {
        let routes = [expected.clone(), keyframe(codec, expected, index)?, chain.clone(), keyframe(codec, &chain, index)?];
        if let Some(at) = routes.iter().position(|route| route != expected) {
            return Err(RouteMismatch { index, what: ROUTES[at] });
        }
        let Some(next) = states.get(index + 1) else { break };
        for base in &routes {
            let mut delta = Vec::new();
            codec.encode_delta(base, next, &mut delta);
            for (at, route) in routes.iter().enumerate() {
                let mut read = route.clone();
                let applied = codec.apply_delta(&mut read, &delta);
                if applied.is_err() || read != *next {
                    return Err(RouteMismatch { index: index + 1, what: ROUTES[at] });
                }
            }
        }
        let mut delta = Vec::new();
        codec.encode_delta(expected, next, &mut delta);
        codec.apply_delta(&mut chain, &delta).map_err(|_| RouteMismatch { index: index + 1, what: ROUTES[2] })?;
    }
    Ok(())
}
