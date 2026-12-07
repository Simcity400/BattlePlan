use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime};

use notify::Watcher as _;

pub const TOKENS: &str = "tokens.json";
pub const STYLES: &str = "family-styles.json";
pub const NOTICE: &str = "dev styles";
const QUIET: Duration = Duration::from_millis(25);

pub enum News {
    Design { result: Result<Box<scene_style::live::Design>, String>, saved: Option<SystemTime> },
    Theme { result: Result<app_state::settings::Theme, String>, saved: Option<SystemTime> },
}

pub struct DevStyles {
    news: Receiver<News>,
    _watcher: notify::RecommendedWatcher,
}

#[derive(Clone, Copy, Default)]
struct Dirty {
    design: bool,
    theme: bool,
}

fn saved(paths: &[PathBuf]) -> Option<SystemTime> {
    paths.iter().filter_map(|path| std::fs::metadata(path).and_then(|meta| meta.modified()).ok()).max()
}

fn read_design(folder: &Path) -> Result<Box<scene_style::live::Design>, String> {
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).map_err(|error| format!("{}: {error}", folder.join(name).display()));
    scene_style::live::read(&read(TOKENS)?, &read(STYLES)?).map(Box::new)
}

impl DevStyles {
    pub fn start(design: Option<PathBuf>, theme: Option<PathBuf>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        let (dirty, dirtied) = mpsc::channel::<Dirty>();
        let (told, news) = mpsc::channel();
        let (folder, file) = (design.clone(), theme.clone());
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else { return };
            let mut marked = Dirty::default();
            for path in &event.paths {
                marked.design |= folder.as_deref().is_some_and(|folder| path.parent() == Some(folder) && path.file_name().is_some_and(|name| name == TOKENS || name == STYLES));
                marked.theme |= file.as_deref() == Some(path.as_path());
            }
            if marked.design || marked.theme {
                let _ = dirty.send(marked);
            }
        })
        .map_err(|error| format!("dev styles can’t watch files: {error}"))?;
        for folder in design.iter().cloned().chain(theme.as_deref().and_then(Path::parent).map(Path::to_owned)) {
            watcher.watch(&folder, notify::RecursiveMode::NonRecursive).map_err(|error| format!("dev styles can’t watch {}: {error}", folder.display()))?;
        }
        let worker = move || {
            let mut pending = Dirty { design: design.is_some(), theme: theme.is_some() };
            let mut first = true;
            loop {
                if !pending.design && !pending.theme {
                    let Ok(marked) = dirtied.recv() else { return };
                    pending = marked;
                }
                loop {
                    match dirtied.recv_timeout(QUIET) {
                        Ok(marked) => pending = Dirty { design: pending.design || marked.design, theme: pending.theme || marked.theme },
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                if let (true, Some(folder)) = (pending.design, &design) {
                    let saved = saved(&[folder.join(TOKENS), folder.join(STYLES)]).filter(|_| !first);
                    let _ = told.send(News::Design { result: read_design(folder), saved });
                }
                if let (true, Some(path)) = (pending.theme, &theme) {
                    let _ = told.send(News::Theme { result: crate::theme_file::read(path), saved: saved(std::slice::from_ref(path)).filter(|_| !first) });
                }
                pending = Dirty::default();
                first = false;
                wake();
            }
        };
        std::thread::Builder::new().name("dev styles".into()).spawn(worker).map_err(|error| format!("dev styles can’t start: {error}"))?;
        Ok(Self { news, _watcher: watcher })
    }

    pub fn news(&self) -> impl Iterator<Item = News> + '_ {
        self.news.try_iter()
    }
}

pub fn since(saved: Option<SystemTime>) -> String {
    saved.and_then(|saved| saved.elapsed().ok()).map_or_else(|| "as the run starts".to_owned(), |elapsed| format!("{} ms after the save", elapsed.as_millis()))
}
