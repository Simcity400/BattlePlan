use std::sync::Arc;

use replay_data::scope::CaptureMode;

use crate::{RecordingFile, Refused};
pub use recording_query::source::*;

pub trait FileSource: Source {
    fn file(&self) -> Option<&RecordingFile> {
        None
    }

    fn overlays(&self) -> &[Arc<crate::file::File>] {
        &[]
    }

    fn reopen(&self, file: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<Arc<dyn FileSource>, Refused> {
        open(file)
    }
}

pub fn open(file: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<Arc<dyn FileSource>, crate::Refused> {
    Ok(Arc::new(crate::file::File::open(file)?))
}

pub(crate) fn capture_of(capture: recording_format::Capture) -> CaptureMode {
    match capture {
        recording_format::Capture::Full => CaptureMode::Full,
        recording_format::Capture::Map => CaptureMode::Map,
    }
}
