use std::path::Path;
use std::thread::JoinHandle;

use video_export::{Backend, EncodeRequest, Selection, VideoSink};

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
    pub(super) fn begin(request: EncodeRequest, withheld: Vec<(Backend, String)>, stage: &MediaStage, control: &Control) -> Result<Self, Stopped> {
        let (own, path) = (control.clone(), stage.path().to_owned());
        let thread = std::thread::Builder::new()
            .name("export encoder start".to_owned())
            .spawn(job_priority::as_caller(move || own.spent.time(Part::Probe, || opened(&request, &withheld, &path, &own))))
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
            self.control.encoder.terminate();
            if let Ok(Ok(opened)) = thread.join() {
                opened.sink.abort();
            }
        }
    }
}

fn opened(request: &EncodeRequest, withheld: &[(Backend, String)], stage: &Path, control: &Control) -> Result<Opened, Stopped> {
    let test = video_export::stage_sidecar(stage, ".probe.mp4");
    let selection = video_export::probe_encoders(request, &test, &control.encoder).map_err(|mut refusal| {
        refusal.tried.extend_from_slice(withheld);
        control.faulted(Fault::Encoder, refusal.to_string())
    })?;
    control.check()?;
    let sink = video_export::open_selected(request, &selection, stage, &control.encoder).map_err(|error| control.faulted(Fault::Encoder, error.to_string()))?;
    Ok(Opened { selection, sink })
}
