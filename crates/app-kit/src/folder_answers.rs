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
    HoldsOwnData(String),
    Unreached,
}

impl Answer {
    fn missing(&self) -> bool {
        matches!(self, Answer::Waiting | Answer::Unreached)
    }
}

type Heard = Box<dyn Fn(PathBuf, Answer) + Send + Sync>;

#[derive(Default)]
struct Held {
    roots: Vec<PathBuf>,
    own: OnceLock<Own>,
    answers: Mutex<BTreeMap<PathBuf, Answer>>,
    answered: Condvar,
    heard: Option<Heard>,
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
    pub fn new(roots: Vec<PathBuf>, heard: impl Fn(PathBuf, Answer) + Send + Sync + 'static) -> Self {
        Self(Arc::new(Held { roots, heard: Some(Box::new(heard)), ..Held::default() }))
    }

    fn answers(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Answer>> {
        self.0.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self, folder: &Path) -> Answer {
        let answer = match identity(folder) {
            Err(_) => Answer::Unreached,
            Ok(found) => {
                let own = self.0.own.get_or_init(|| Own::of(&self.0.roots));
                found.and_then(|found| own.holding(found)).map_or(Answer::Reached(found), Answer::HoldsOwnData)
            }
        };
        self.answers().insert(folder.to_owned(), answer.clone());
        self.0.answered.notify_all();
        answer
    }

    fn tell(&self, folder: PathBuf, answer: Answer) {
        if let Some(heard) = &self.0.heard {
            heard(folder, answer);
        }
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
            let started = std::thread::Builder::new().name("battleplan folder check".into()).spawn(move || {
                let answer = all.open(&asked);
                all.tell(asked, answer);
            });
            if started.is_err() {
                self.answers().insert(folder, Answer::Unreached);
            }
        }
    }

    pub fn doubt(&self, path: &Path) {
        for (folder, answer) in self.answers().iter_mut() {
            if matches!(answer, Answer::Reached(_)) && named_within(path, folder) {
                *answer = Answer::Unreached;
            }
        }
    }

    pub fn tell_again(&self, folder: &Path) {
        if let Some(why) = self.holding(folder) {
            self.tell(folder.to_owned(), Answer::HoldsOwnData(why));
        }
    }

    fn is(&self, folder: &Path, which: impl Fn(&Answer) -> bool) -> bool {
        self.answers().get(folder).is_some_and(which)
    }

    pub fn in_reach(&self, folder: &Path) -> bool {
        !self.is(folder, Answer::missing)
    }

    pub fn waits_for(&self, folder: &Path) -> bool {
        self.is(folder, |answer| *answer == Answer::Waiting)
    }

    pub fn holds_up(&self, path: &Path) -> bool {
        self.answers().iter().any(|(folder, answer)| answer.missing() && named_within(path, folder))
    }

    pub fn settle(&self, within: Duration, concerned: impl Fn(&Path) -> bool) {
        let waiting = |answers: &mut BTreeMap<PathBuf, Answer>| answers.iter().any(|(folder, answer)| *answer == Answer::Waiting && concerned(folder));
        drop(self.0.answered.wait_timeout_while(self.answers(), within, waiting));
    }

    pub(crate) fn unknown_among(&self, folders: &[PathBuf]) -> Option<PathBuf> {
        self.ask(folders.iter().cloned(), true);
        self.settle(ANSWERS_WITHIN, |folder| folders.iter().any(|asked| asked == folder));
        folders.iter().find(|folder| !self.in_reach(folder)).cloned()
    }

    pub(crate) fn own(&self, path: &Path) -> bool {
        self.0.roots.iter().any(|root| named_within(path, root))
    }

    pub fn may_change(&self, path: &Path) -> Result<(), String> {
        let unreached: Vec<PathBuf> = self.answers().iter().filter(|(folder, answer)| **answer == Answer::Unreached && named_within(path, folder)).map(|(folder, _)| folder.clone()).collect();
        self.ask(unreached, true);
        self.settle(ANSWERS_WITHIN, |folder| named_within(path, folder));
        match self.answers().iter().find(|(folder, answer)| !matches!(answer, Answer::Reached(_)) && named_within(path, folder)) {
            Some((_, Answer::HoldsOwnData(why))) => Err(why.clone()),
            Some((folder, _)) => Err(unanswered(folder)),
            None => Ok(()),
        }
    }

    pub fn holding(&self, folder: &Path) -> Option<String> {
        match self.answers().get(folder) {
            Some(Answer::HoldsOwnData(why)) => Some(why.clone()),
            _ => None,
        }
    }

    pub(crate) fn answer(&self, path: &Path) -> Answer {
        let known = self.answers().get(path).cloned();
        known.unwrap_or_else(|| self.open(path))
    }
}
