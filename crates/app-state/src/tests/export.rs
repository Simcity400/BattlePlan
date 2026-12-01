use std::path::PathBuf;

use playback_clock::Extent;

use crate::check::{token, Explore};
use crate::export::{Export, ExportConfig, ExportEffect, ExportEvent, Exporting, Preview, Progress, Target, BUSY};
use crate::machine::{Ignored, Machine, Outcome};
use crate::session::RecordingId;

const EXTENT: Extent = Extent { first: 0, last: 500 };

fn configure(n: u32) -> ExportEvent {
    ExportEvent::Configure { recording: RecordingId(format!("r{}", n % 2)), branch: 0, extent: EXTENT, target: Target::Map }
}

#[test]
fn the_export_job_runs_one_job_ignores_old_replies_and_never_sticks() {
    Explore::<Export> {
        seed: 0xe4b0_2700,
        cases: 512,
        start: Export::default,
        decode: |export, choice, pick| {
            let t = token(&export.awaiting(), pick);
            match choice % 14 {
                0 => configure(pick),
                1 => ExportEvent::Edit(ExportConfig { from: (pick % 3) as i32 * 200, width: [1920, 1921][pick as usize / 3 % 2], ..ExportConfig::new(EXTENT) }),
                2 => ExportEvent::Preview,
                3 => ExportEvent::PreviewShown { token: t },
                4 => ExportEvent::PreviewFailed { token: t, why: "The map is not ready.".into() },
                5 | 6 => ExportEvent::Start,
                7 => ExportEvent::Progress { token: t, progress: Progress { frame: pick % 5, frames: 4, hour: 3 } },
                8 => ExportEvent::Finished { token: t, output: PathBuf::from("out.mp4"), warnings: Vec::new() },
                9 => ExportEvent::NotFinished { token: t, why: "The encoder stopped.".into(), partial: None },
                10 => ExportEvent::Cancel,
                11 => ExportEvent::Retry,
                12 => ExportEvent::Dismiss,
                13 if pick % 2 == 0 => ExportEvent::Moved { recording: RecordingId(format!("r{}", pick / 2 % 2)), branch: u64::from(pick / 4 % 2), extent: EXTENT },
                _ => ExportEvent::Closed(RecordingId(format!("r{}", pick % 2))),
            }
        },
        users: |_| vec![ExportEvent::Cancel, ExportEvent::Dismiss],
        holds: |export| {
            if let Exporting::Configuring { job, .. } | Exporting::Running { job, .. } = export.state() {
                job.config.check(job.extent).unwrap();
            }
        },
    }
    .run();
}

#[test]
fn a_reply_for_an_older_job_is_ignored_and_a_second_job_waits_for_the_first() {
    let mut export = Export::default();
    export.step(configure(0));
    let [ExportEffect::Start { token: first, .. }] = export.step(ExportEvent::Start).effects()[..] else { panic!() };
    assert_eq!(export.step(configure(1)), Outcome::refuse(BUSY));
    export.step(ExportEvent::Cancel);
    let [ExportEffect::Start { token: second, .. }] = export.step(ExportEvent::Retry).effects()[..] else { panic!() };
    let late = ExportEvent::Finished { token: first, output: PathBuf::from("old.mp4"), warnings: Vec::new() };
    assert_eq!(export.step(late), Outcome::Ignored(Ignored::Stale));
    export.step(ExportEvent::Progress { token: second, progress: Progress { frame: 2, frames: 9, hour: 40 } });
    assert!(matches!(export.state(), Exporting::Running { progress: Progress { frame: 2, .. }, .. }));
    export.step(ExportEvent::Finished { token: second, output: PathBuf::from("new.mp4"), warnings: Vec::new() });
    assert!(matches!(export.state(), Exporting::Done { output, .. } if output.as_path() == std::path::Path::new("new.mp4")));
}

#[test]
fn an_edit_makes_the_preview_stale_and_an_invalid_one_is_refused() {
    let mut export = Export::default();
    export.step(configure(0));
    let [ExportEffect::RenderPreview { token, .. }] = export.step(ExportEvent::Preview).effects()[..] else { panic!() };
    export.step(ExportEvent::PreviewShown { token });
    let odd = ExportConfig { width: 1279, ..ExportConfig::new(EXTENT) };
    assert_eq!(export.step(ExportEvent::Edit(odd)), Outcome::refuse("Width and height must be even numbers of pixels."));
    export.step(ExportEvent::Edit(ExportConfig { fps: crate::export::Fps::Thirty, ..ExportConfig::new(EXTENT) }));
    assert!(matches!(export.state(), Exporting::Configuring { preview: Preview::Stale, .. }));
    assert_eq!(export.step(ExportEvent::Closed(RecordingId("r1".into()))), Outcome::Ignored(Ignored::NotNow));
    export.step(ExportEvent::Closed(RecordingId("r0".into())));
    assert_eq!(export.kind(), "idle", "closing the recording ends its export configuration");
}
