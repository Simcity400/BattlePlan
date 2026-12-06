use crate::check::{token, Explore};
use crate::files::{FileJobs, FilesEvent, ImageUse, Job};
use crate::machine::Machine;
use crate::settings::Theme;

fn theme() -> Theme {
    Theme { id: "dusk".into(), name: "Dusk".into(), ..crate::look::built_in_theme(crate::look::reference()) }
}

#[test]
fn appearance_files_run_one_at_a_time_drop_old_replies_and_never_stick() {
    Explore::<FileJobs> {
        seed: 0xf11e_0001,
        cases: 768,
        start: FileJobs::default,
        decode: |files, choice, pick| {
            let t = token(&files.awaiting(), pick);
            match choice % 10 {
                0 | 1 => FilesEvent::Start(match pick % 3 {
                    0 => Job::ImportTheme { from: "theme.json".into() },
                    1 => Job::ExportTheme { theme: theme(), to: "out.json".into() },
                    _ => Job::StoreImage { from: "sky.png".into(), use_for: ImageUse::WidgetIcon("bars".into()) },
                }),
                2 => FilesEvent::Cancel,
                3 => FilesEvent::Retry,
                4 => FilesEvent::Dismiss,
                5 => FilesEvent::Imported { token: t, theme: theme() },
                6 => FilesEvent::Exported { token: t },
                7 => FilesEvent::Stored { token: t, image: "img".into() },
                _ => FilesEvent::NotDone { token: t, why: "Access is denied.".into() },
            }
        },
        users: |_| vec![FilesEvent::Cancel, FilesEvent::Dismiss],
        holds: |files| assert_eq!(files.awaiting().len(), usize::from(files.kind() == "busy")),
    }
    .run();
}
