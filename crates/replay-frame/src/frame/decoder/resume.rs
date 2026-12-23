use super::*;

impl FrameDecoder {

    pub fn current(&self) -> Option<&DecodedFrame> {
        self.current.as_deref()
    }
}
