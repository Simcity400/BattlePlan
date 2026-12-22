use std::io;
use std::path::PathBuf;
use std::thread::JoinHandle;

use video_export::{EncodeRequest, Selection, VideoSink};

use super::spent::Part;
use super::{Control, Fault, Stopped};
use crate::publish::MediaStage;

pub(super) struct Opened {
    pub selection: Selection,
    pub sink: Box<dyn VideoSink>,
}

pub(super) struct Opening {
    thread: Option<JoinHandle<Result<Opened, Stopped>>>,
    control: Control,
}

impl Opening {
    pub(super) fn begin(request: EncodeRequest, withheld: Vec<(video_export::Backend, String)>, stage: &MediaStage, together: bool, control: &Control) -> Result<Self, Stopped> {
        let (own, path) = (control.clone(), stage.path().to_owned());
        let thread = std::thread::Builder::new()
            .name("export encoder start".to_owned())
            .spawn(move || own.spent.time(Part::Probe, || opened(&request, &withheld, path, together, &own)))
            .map_err(|error| control.stopped(format!("The video encoder's start could not begin: {error}")))?;
        Ok(Self { thread: Some(thread), control: control.clone() })
    }

    pub(super) fn wait(mut self) -> Result<Opened, Stopped> {
        let stopped = || self.control.stopped("The video encoder's start stopped unexpectedly");
        let Some(thread) = self.thread.take() else { return Err(stopped()) };
        self.control.spent.time(Part::EncoderWait, || thread.join()).unwrap_or_else(|_| Err(stopped()))
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.control.close_encoders();
            if let Ok(Ok(opened)) = thread.join() {
                opened.sink.abort();
            }
        }
    }
}

fn opened(request: &EncodeRequest, withheld: &[(video_export::Backend, String)], stage: PathBuf, together: bool, control: &Control) -> Result<Opened, Stopped> {
    let refused = |error: io::Error| control.faulted(Fault::Encoder, error.to_string());
    let test = video_export::stage_sidecar(&stage, ".probe.mp4");
    let likely = video_export::likely(request).filter(|_| together);
    let (proved, early) = std::thread::scope(|scope| {
        let early = likely.as_ref().map(|likely| scope.spawn(|| video_export::open_selected(request, likely, &stage, &control.encoder)));
        let proved = video_export::probe_encoders(request, &test, &control.test_encoder);
        (proved, early.and_then(|early| early.join().ok()).and_then(Result::ok))
    });
    let selection = match proved {
        Ok(selection) => selection,
        Err(mut refusal) => {
            if let Some(early) = early {
                early.abort();
            }
            refusal.tried.extend_from_slice(withheld);
            return Err(control.faulted(Fault::Encoder, refusal.to_string()));
        }
    };
    let sink = match early {
        Some(sink) if likely.is_some_and(|likely| likely.backend == selection.backend) => sink,
        other => {
            if let Some(unused) = other {
                unused.abort();
            }
            video_export::open_selected(request, &selection, &stage, &control.encoder).map_err(refused)?
        }
    };
    if control.cancelled() {
        sink.abort();
        return Err(Stopped::Cancelled);
    }
    Ok(Opened { selection, sink })
}
