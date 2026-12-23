use std::io;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use video_export::{Backend, BackendChoice, EncodeRequest, EncoderControl, Refusal, Selection, VideoConfig, VideoSink};

use super::spent::Part;
use super::{Control, Fault, Stopped};
use crate::publish::MediaStage;

pub(super) struct Opened {
    pub selection: Selection,
    pub sink: Box<dyn VideoSink>,
    pub proof: Option<Proof>,
}

pub(super) struct Proof {
    thread: Option<JoinHandle<Result<Selection, Refusal>>>,
    encoder: EncoderControl,
}

impl Proof {
    fn begin(request: &EncodeRequest, backend: Backend, test: PathBuf, control: &Control) -> io::Result<Self> {
        let choice = match backend {
            Backend::MediaFoundation => BackendChoice::MediaFoundation,
            Backend::Ffmpeg => BackendChoice::Ffmpeg,
        };
        let request = EncodeRequest { video: VideoConfig { backend: choice, ..request.video.clone() }, ..request.clone() };
        let encoder = control.test_encoder();
        let own = encoder.clone();
        let thread = std::thread::Builder::new().name("export encoder proof".to_owned()).spawn(job_priority::as_caller(move || video_export::probe_encoders(&request, &test, &own)))?;
        Ok(Self { thread: Some(thread), encoder })
    }

    pub(super) fn refused(&mut self) -> Option<String> {
        self.thread.take_if(|thread| thread.is_finished()).and_then(Self::answer)
    }

    pub(super) fn settled(mut self) -> Option<String> {
        self.thread.take().and_then(Self::answer)
    }

    fn answer(thread: JoinHandle<Result<Selection, Refusal>>) -> Option<String> {
        match thread.join() {
            Ok(Ok(_)) => None,
            Ok(Err(refusal)) => Some(refusal.to_string()),
            Err(_) => Some("the encoder's test stopped unexpectedly".to_owned()),
        }
    }
}

impl Drop for Proof {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.encoder.terminate();
            let _ = thread.join();
        }
    }
}

pub(super) struct Opening {
    thread: Option<JoinHandle<Result<Opened, Stopped>>>,
    control: Control,
}

impl Opening {
    pub(super) fn begin(request: EncodeRequest, withheld: Vec<(Backend, String)>, stage: &MediaStage, together: bool, control: &Control) -> Result<Self, Stopped> {
        let (own, path) = (control.clone(), stage.path().to_owned());
        let thread = std::thread::Builder::new()
            .name("export encoder start".to_owned())
            .spawn(job_priority::as_caller(move || own.spent.time(Part::Probe, || opened(&request, &withheld, &path, together, &own))))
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

fn opened(request: &EncodeRequest, withheld: &[(Backend, String)], stage: &Path, together: bool, control: &Control) -> Result<Opened, Stopped> {
    let refused = |error: io::Error| control.faulted(Fault::Encoder, error.to_string());
    let test = video_export::stage_sidecar(stage, ".probe.mp4");
    let early = video_export::likely(request).filter(|_| together).and_then(|likely| {
        let sink = video_export::open_selected(request, &likely, stage, &control.encoder).ok()?;
        match Proof::begin(request, likely.backend, test.clone(), control) {
            Ok(proof) => Some(Opened { selection: likely, sink, proof: Some(proof) }),
            Err(_) => {
                sink.abort();
                None
            }
        }
    });
    let opened = match early {
        Some(opened) => opened,
        None => {
            let selection = video_export::probe_encoders(request, &test, &control.test_encoder()).map_err(|mut refusal| {
                refusal.tried.extend_from_slice(withheld);
                control.faulted(Fault::Encoder, refusal.to_string())
            })?;
            let sink = video_export::open_selected(request, &selection, stage, &control.encoder).map_err(refused)?;
            Opened { selection, sink, proof: None }
        }
    };
    if control.cancelled() {
        opened.sink.abort();
        return Err(Stopped::Cancelled);
    }
    Ok(opened)
}
