use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use platform::network::{Identity, identity, over_network};

use crate::publish::{Own, named_within};

pub const ANSWERS_WITHIN: Duration = Duration::from_secs(2);
pub const OPENING_WAITS: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Waiting,
    Reached(Option<Identity>),
    HoldsOwnData,
    Unreached,
}

impl Answer {
    fn missing(&self) -> bool {
        matches!(self, Answer::Waiting | Answer::Unreached)
    }
}

#[derive(Default)]
struct Held {
    roots: Vec<PathBuf>,
    own: OnceLock<Own>,
    answers: Mutex<BTreeMap<PathBuf, Answer>>,
    answered: Condvar,
}

#[derive(Clone, Default)]
pub struct FolderAnswers(Arc<Held>);

impl PartialEq for FolderAnswers {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for FolderAnswers {}

impl std::fmt::Debug for FolderAnswers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.answers(), f)
    }
}

pub fn unanswered(folder: &Path) -> String {
    format!("{} doesn’t answer.", folder.display())
}

impl FolderAnswers {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self(Arc::new(Held { roots, ..Held::default() }))
    }

    fn answers(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Answer>> {
        self.0.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self, folder: &Path) -> Answer {
        let answer = match identity(folder) {
            Err(_) => Answer::Unreached,
            Ok(found) => {
                let own = self.0.own.get_or_init(|| Own::of(&self.0.roots));
                if found.is_some_and(|found| own.holding(found).is_some()) { Answer::HoldsOwnData } else { Answer::Reached(found) }
            }
        };
        self.answers().insert(folder.to_owned(), answer.clone());
        self.0.answered.notify_all();
        answer
    }

    pub fn ask(&self, folders: impl IntoIterator<Item = PathBuf>, again: bool, answered: &(impl Fn(PathBuf, Answer) + Clone + Send + 'static)) {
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
            let (all, asked, answered) = (self.clone(), folder.clone(), answered.clone());
            let started = std::thread::Builder::new().name("battleplan folder check".into()).spawn(move || {
                let answer = all.open(&asked);
                answered(asked, answer);
            });
            if started.is_err() {
                self.answers().insert(folder, Answer::Unreached);
            }
        }
    }

    pub fn in_reach(&self, folder: &Path) -> bool {
        !self.answers().get(folder).is_some_and(Answer::missing)
    }

    pub fn holds_up(&self, path: &Path) -> bool {
        self.answers().iter().any(|(folder, answer)| answer.missing() && named_within(path, folder))
    }

    pub fn settle(&self, within: Duration, concerned: impl Fn(&Path) -> bool) {
        let waiting = |answers: &mut BTreeMap<PathBuf, Answer>| answers.iter().any(|(folder, answer)| *answer == Answer::Waiting && concerned(folder));
        drop(self.0.answered.wait_timeout_while(self.answers(), within, waiting));
    }

    pub fn may_change(&self, path: &Path) -> Result<(), String> {
        self.settle(ANSWERS_WITHIN, |folder| named_within(path, folder));
        match self.answers().iter().find(|(folder, answer)| !matches!(answer, Answer::Reached(_)) && named_within(path, folder)) {
            Some((folder, Answer::HoldsOwnData)) => Err(format!("{}: {} holds it.", crate::publish::DATA_INSIDE, folder.display())),
            Some((folder, _)) => Err(unanswered(folder)),
            None => Ok(()),
        }
    }

    pub fn identity(&self, path: &Path) -> Option<Identity> {
        let known = self.answers().get(path).cloned();
        match known.unwrap_or_else(|| self.open(path)) {
            Answer::Reached(found) => found,
            Answer::Waiting | Answer::HoldsOwnData | Answer::Unreached => None,
        }
    }
}
