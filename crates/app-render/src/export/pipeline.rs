use std::sync::mpsc::{channel, sync_channel};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use app_capture::capture::{PollMode, ReadbackPoll, ReadbackSlot};
use app_state::export::Progress;
use video_export::FrameKey;
use video_plan::frame_plan::FramePlanCursor;

use super::spent::Part;
use super::{hour_of, Control, Painter, Run, Stage, Stopped, Watch, OTHER_FRAME, POLL};

pub(super) struct Drawn {
    pub key: FrameKey,
    pub hour: i32,
    pub index: u64,
}

pub(super) struct Shared<'a, 'w>(&'a Mutex<&'w mut dyn Watch>);

impl Shared<'_, '_> {
    fn with(&self, tell: impl FnOnce(&mut dyn Watch)) {
        tell(&mut **self.0.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

impl Watch for Shared<'_, '_> {
    fn note(&mut self, line: &str) {
        self.with(|watch| watch.note(line));
    }

    fn progress(&mut self, progress: Progress) {
        self.with(|watch| watch.progress(progress));
    }

    fn at(&mut self, stage: Stage, frame: u64) {
        self.with(|watch| watch.at(stage, frame));
    }

    fn accepted(&mut self, key: &FrameKey, raw: &[u8]) {
        self.with(|watch| watch.accepted(key, raw));
    }
}

pub(super) fn read<T>(slot: &mut ReadbackSlot, device: &wgpu::Device, control: &Control, key: FrameKey, take: impl FnOnce(&[u8]) -> Result<T, Stopped>) -> Result<T, Stopped> {
    let began = Instant::now();
    let mut take = Some(take);
    loop {
        control.check()?;
        let polled = slot.poll_with(device, PollMode::Finite(POLL), |_, frame, _, bytes| {
            control.spent.add(Part::Gpu, began.elapsed());
            Ok(match take.take() {
                Some(take) if frame == key => take(bytes),
                _ => Err(Stopped::failed(OTHER_FRAME)),
            })
        });
        match polled.map_err(|error| Stopped::failed(format!("{error:?}")))? {
            ReadbackPoll::Ready(taken) => return taken,
            ReadbackPoll::Pending { .. } | ReadbackPoll::Cancelling { .. } => {}
            ReadbackPoll::Idle => return Err(Stopped::failed("The frame's readback was never begun")),
            ReadbackPoll::Cancelled { .. } | ReadbackPoll::Retired => return Err(Stopped::failed("The frame's readback was dropped")),
        }
    }
}

pub(super) fn overlapped(
    run: &Run<'_>,
    painter: &mut Painter,
    cursor: &mut FramePlanCursor,
    (slots, wanted): (Vec<ReadbackSlot>, &dyn Fn(u64) -> bool),
    watch: &mut dyn Watch,
    mut submit: impl FnMut(&mut Painter, FrameKey, &mut ReadbackSlot) -> Result<(), String>,
    mut take: impl FnMut(&Drawn, &mut ReadbackSlot, &mut dyn Watch) -> Result<(), Stopped> + Send,
) -> Result<(), Stopped> {
    let watch = Mutex::new(watch);
    let watch = &watch;
    let spent = &run.control.spent;
    std::thread::scope(|scope| {
        let (ready, drawn) = sync_channel::<(Drawn, ReadbackSlot)>(slots.len());
        let (give_back, free) = channel::<ReadbackSlot>();
        for slot in slots {
            let _ = give_back.send(slot);
        }
        let taking = std::thread::Builder::new()
            .name("export frames".to_owned())
            .spawn_scoped(scope, move || {
                let mut watch = Shared(watch);
                let mut moving: Option<(Instant, u64)> = None;
                let mut taken = Ok(());
                for (frame, mut slot) in drawn {
                    taken = take(&frame, &mut slot, &mut watch);
                    if taken.is_err() {
                        break;
                    }
                    moving = Some(moving.map_or_else(|| (Instant::now(), 0), |(began, frames)| (began, frames + 1)));
                    let _ = give_back.send(slot);
                }
                if let Some((began, frames)) = moving {
                    spent.moved(frames, began.elapsed());
                }
                taken
            })
            .map_err(|error| Stopped::failed(format!("The export's frame thread did not start: {error}")))?;
        let mut watch = Shared(watch);
        let mut each = || -> Result<(), Stopped> {
            let mut index = 0;
            let mut first = true;
            while let Some(frame) = cursor.next_if_active(&run.control.stop).map_err(|error| Stopped::failed(error.to_string()))? {
                let at = index;
                index += 1;
                if !wanted(at) {
                    continue;
                }
                spent.time(if first { Part::First } else { Part::State }, || painter.settle(&frame, run, &mut watch))?;
                first = false;
                let Ok(mut slot) = spent.time(Part::Slot, || free.recv()) else { return Ok(()) };
                spent.time(Part::Draw, || submit(painter, frame.key, &mut slot)).map_err(Stopped::failed)?;
                watch.at(Stage::Capture, frame.key.frame_index);
                if ready.send((Drawn { key: frame.key, hour: hour_of(&frame), index: at }, slot)).is_err() {
                    return Ok(());
                }
            }
            run.control.check()
        };
        let drew = each();
        drop(ready);
        match taking.join() {
            Ok(taken) => taken.and(drew),
            Err(_) => Err(Stopped::failed("The export's frame thread stopped unexpectedly")),
        }
    })
}
