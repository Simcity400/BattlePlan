use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use platform::network::{over_network, reached};

use crate::publish::{DATA_INSIDE, Protection, lexical_within, normalise};

pub const ANSWERS_WITHIN: Duration = Duration::from_secs(2);
pub const OPENING_WAITS: Duration = Duration::from_millis(300);
pub const FOLDER_CHECK: &str = "battleplan folder check";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Waiting,
    Reached,
    HoldsOwnData(String),
    Unreached,
}

struct Held {
    roots: Vec<PathBuf>,
    answers: Mutex<BTreeMap<PathBuf, Answer>>,
    answered: Condvar,
    heard: Box<dyn Fn(PathBuf, Answer) + Send + Sync>,
}

#[derive(Clone)]
pub struct FolderAnswers(Arc<Held>);

pub fn unanswered(folder: &Path) -> String {
    format!("{} doesn’t answer.", folder.display())
}

fn named_within(path: &Path, folder: &Path) -> bool {
    normalise(path).ok().zip(normalise(folder).ok()).is_some_and(|(path, folder)| lexical_within(&path, &folder))
}

pub fn named_over_own_data(roots: &[PathBuf], folder: &Path) -> Option<String> {
    roots.iter().find(|root| named_within(root, folder)).map(|root| format!("{DATA_INSIDE}: {} is inside one of them.", root.display()))
}

pub fn holds_own_data(roots: &[PathBuf], folder: &Path) -> Option<String> {
    crate::publish::holding(roots, &Protection { folders: vec![folder.to_owned()], ..Protection::default() })
}

pub fn look(roots: &[PathBuf], folder: &Path) -> Answer {
    if over_network(folder) && !reached(folder) {
        return Answer::Unreached;
    }
    holds_own_data(roots, folder).map_or(Answer::Reached, Answer::HoldsOwnData)
}

impl FolderAnswers {
    pub fn new(roots: Vec<PathBuf>, heard: impl Fn(PathBuf, Answer) + Send + Sync + 'static) -> Self {
        Self(Arc::new(Held { roots, answers: Mutex::default(), answered: Condvar::new(), heard: Box::new(heard) }))
    }

    fn answers(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Answer>> {
        self.0.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn look(&self, folder: &Path) -> Answer {
        let answer = look(&self.0.roots, folder);
        if over_network(folder) {
            self.answers().insert(folder.to_owned(), answer.clone());
            self.0.answered.notify_all();
        }
        answer
    }

    pub fn ask(&self, folders: impl IntoIterator<Item = PathBuf>, again: bool) {
        for folder in folders {
            {
                let mut answers = self.answers();
                match answers.get(&folder) {
                    Some(Answer::Unreached) if again => {}
                    None if over_network(&folder) => {}
                    _ => continue,
                }
                answers.insert(folder.clone(), Answer::Waiting);
            }
            let (all, asked) = (self.clone(), folder.clone());
            let started = std::thread::Builder::new().name(FOLDER_CHECK.into()).spawn(move || {
                let answer = all.look(&asked);
                (all.0.heard)(asked, answer);
            });
            if started.is_err() {
                self.answers().insert(folder, Answer::Unreached);
            }
        }
    }

    pub fn doubt(&self, path: &Path) {
        for (folder, answer) in self.answers().iter_mut() {
            if *answer == Answer::Reached && named_within(path, folder) {
                *answer = Answer::Unreached;
            }
        }
    }

    pub fn tell_again(&self, folder: &Path) {
        let known = self.answers().get(folder).cloned();
        if let Some(answer @ Answer::HoldsOwnData(_)) = known {
            (self.0.heard)(folder.to_owned(), answer);
        }
    }

    pub fn in_reach(&self, folder: &Path) -> bool {
        !matches!(self.answers().get(folder), Some(Answer::Waiting | Answer::Unreached))
    }

    pub fn holds_up(&self, path: &Path) -> bool {
        self.answers().iter().any(|(folder, answer)| matches!(answer, Answer::Waiting | Answer::Unreached) && named_within(path, folder))
    }

    pub fn settle(&self, within: Duration, concerned: impl Fn(&Path) -> bool) {
        let waiting = |answers: &mut BTreeMap<PathBuf, Answer>| answers.iter().any(|(folder, answer)| *answer == Answer::Waiting && concerned(folder));
        drop(self.0.answered.wait_timeout_while(self.answers(), within, waiting));
    }
}
