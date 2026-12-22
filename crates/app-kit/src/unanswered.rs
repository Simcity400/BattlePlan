use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use crate::publish::{Own, named_within};

#[derive(Default)]
struct Asked {
    waiting: Vec<PathBuf>,
    refused: Vec<(PathBuf, String)>,
}

#[derive(Clone, Default)]
pub struct Unanswered(Arc<(Mutex<Asked>, Condvar)>);

impl Unanswered {
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ask(&self, own: &Arc<Own>, folders: Vec<PathBuf>, refused: impl Fn(PathBuf) + Clone + Send + 'static) {
        for folder in folders {
            if self.asked().waiting.contains(&folder) {
                continue;
            }
            self.asked().waiting.push(folder.clone());
            let (unanswered, own, refused, asked) = (self.clone(), Arc::clone(own), refused.clone(), folder.clone());
            let started = std::thread::Builder::new().name("battleplan folder check".into()).spawn(move || {
                let why = own.inside(&asked);
                let holds = why.is_some();
                unanswered.answer(&asked, why);
                if holds {
                    refused(asked);
                }
            });
            if let Err(error) = started {
                self.answer(&folder, Some(format!("{} could not be checked: {error}", folder.display())));
            }
        }
    }

    fn answer(&self, folder: &Path, why: Option<String>) {
        let mut asked = self.asked();
        asked.waiting.retain(|waiting| waiting != folder);
        asked.refused.extend(why.map(|why| (folder.to_owned(), why)));
        drop(asked);
        self.0.1.notify_all();
    }

    pub fn holds_up(&self, path: &Path) -> bool {
        self.asked().waiting.iter().any(|folder| named_within(path, folder))
    }

    pub fn settled(&self, path: &Path) -> Result<(), String> {
        let within = |folder: &Path| named_within(path, folder);
        let asked = self.0.1.wait_while(self.asked(), |asked| asked.waiting.iter().any(|folder| within(folder))).unwrap_or_else(PoisonError::into_inner);
        asked.refused.iter().find(|(folder, _)| within(folder)).map_or(Ok(()), |(_, why)| Err(why.clone()))
    }
}
