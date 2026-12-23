use std::collections::VecDeque;
use std::sync::{Arc, Weak, mpsc};
use std::thread::JoinHandle;

use dashboard_engine::live::{At, Generation};
use dashboard_engine::{Live, Question, Reply};
use video_plan::frame_plan::{EffectiveTimeMode, ParticipantState, PlacementKey, PlannedFrame, PlannedParticipant};

use super::{Control, Stopped};

pub(super) const FRAMES: usize = 8;
const HOURS: usize = 2;

enum Job {
    Ask { questions: Vec<Question>, answers: mpsc::Sender<Vec<Reply>>, wanted: Weak<()> },
    Free(Vec<Reply>),
}

struct Lane {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

struct Part {
    questions: Vec<Question>,
    coming: mpsc::Receiver<Vec<Reply>>,
    replies: Option<Vec<Reply>>,
    _wanted: Arc<()>,
}

struct Hour {
    at: At,
    parts: Vec<Part>,
}

pub(super) struct Ahead {
    live: Arc<Live>,
    generation: Generation,
    control: Control,
    lanes: Option<[Lane; 2]>,
    known: Vec<(Question, Vec<PlacementKey>)>,
    asked: VecDeque<Hour>,
}

fn hours(planned: &PlannedParticipant) -> impl Iterator<Item = At> {
    let at = |hour| At { revision: planned.revision, line: planned.line, hour };
    match &planned.state {
        ParticipantState::Ready(sample) if planned.effective_mode == EffectiveTimeMode::Follow => [Some(at(sample.source_hour)), sample.next_pose_hour.map(at)],
        ParticipantState::Ready(_) | ParticipantState::Absent(_) => [None, None],
    }.into_iter().flatten()
}

impl Lane {
    fn start(name: &str, live: &Arc<Live>, generation: &Generation, control: &Control) -> std::io::Result<Self> {
        let (jobs, waiting) = mpsc::channel::<Job>();
        let (live, generation, control) = (Arc::clone(live), generation.clone(), control.clone());
        let (game, user) = content_reader_layers::content::install_dirs();
        let thread = std::thread::Builder::new().name(name.to_owned()).stack_size(app_base::pool::FRAME_STACK).spawn(job_priority::as_caller(move || {
            content_reader_layers::with_install_dirs(game, user, || {
                for job in waiting {
                    match job {
                        Job::Ask { questions, answers, wanted } => {
                            let together = if questions.iter().any(|question| question.request.window.is_some()) { 1 } else { questions.len().max(1) };
                            let wanted = |_: &&[Question]| !control.cancelled() && wanted.strong_count() > 0;
                            drop(answers.send(questions.chunks(together).take_while(wanted).flat_map(|part| live.ask(part, &generation)).collect()));
                        }
                        Job::Free(replies) => drop(replies),
                    }
                }
            });
        }))?;
        Ok(Self { jobs: Some(jobs), thread: Some(thread) })
    }

    fn send(&self, job: Job) -> bool {
        self.jobs.as_ref().is_some_and(|jobs| jobs.send(job).is_ok())
    }

    fn ask(&self, questions: Vec<Question>) -> Option<Part> {
        let (answers, coming) = mpsc::channel();
        let held = Arc::new(());
        self.send(Job::Ask { questions: questions.clone(), answers, wanted: Arc::downgrade(&held) }).then_some(Part { questions, coming, replies: None, _wanted: held })
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Ahead {
    pub(super) fn new(live: Arc<Live>, generation: u64, control: &Control) -> Self {
        Self { live, generation: Generation::new(generation), control: control.clone(), lanes: None, known: Vec::new(), asked: VecDeque::new() }
    }

    pub(super) fn answered(&mut self, questions: Vec<Question>, control: &Control) -> Result<(Vec<(Question, Reply)>, Vec<Question>), Stopped> {
        let (mut known, mut unknown) = (Vec::new(), Vec::new());
        for question in questions {
            match self.reply(&question, control)? {
                Some(reply) => known.push((question, reply)),
                None => unknown.push(question),
            }
        }
        Ok((known, unknown))
    }

    fn reply(&mut self, question: &Question, control: &Control) -> Result<Option<Reply>, Stopped> {
        let Some(hour) = self.asked.iter_mut().find(|hour| hour.at == question.at) else { return Ok(None) };
        let same = |held: &Question| held.instance == question.instance && held.request.window == question.request.window;
        let Some((part, index)) = hour.parts.iter_mut().find_map(|part| part.questions.iter().position(same).map(|index| (part, index))) else { return Ok(None) };
        if part.replies.is_none() {
            part.replies = control.read(&self.generation, || part.coming.recv().ok())?;
        }
        Ok(part.replies.as_ref().and_then(|replies| replies.get(index).cloned()))
    }

    pub(super) fn learn(&mut self, frame: &PlannedFrame, questions: Vec<Question>) {
        let asking = |question: &Question| frame.participants.iter().filter(|planned| hours(planned).any(|at| at == question.at)).map(|planned| planned.placement).collect();
        self.known = questions.into_iter().map(|question| {
            let asking = asking(&question);
            (question, asking)
        }).collect();
    }

    pub(super) fn look(&mut self, frame: &PlannedFrame, coming: &VecDeque<PlannedFrame>) {
        let now: Vec<At> = frame.participants.iter().flat_map(hours).collect();
        let mut wanted: Vec<(At, Vec<PlacementKey>)> = Vec::new();
        for planned in coming.iter().flat_map(|frame| &frame.participants) {
            for at in hours(planned).filter(|at| !now.contains(at)) {
                match wanted.iter_mut().find(|(held, _)| *held == at) {
                    Some((_, by)) => by.push(planned.placement),
                    None => wanted.push((at, vec![planned.placement])),
                }
            }
        }
        let (kept, passed) = std::mem::take(&mut self.asked).into_iter().partition(|hour| now.contains(&hour.at) || wanted.iter().any(|(at, _)| *at == hour.at));
        self.asked = kept;
        self.free(passed);
        wanted.truncate(HOURS);
        if self.known.is_empty() || wanted.is_empty() {
            return;
        }
        self.start();
        let Some(lanes) = &self.lanes else { return };
        for (at, by) in wanted {
            if self.asked.iter().any(|hour| hour.at == at) {
                continue;
            }
            let (windows, tables): (Vec<Question>, Vec<Question>) = self
                .known
                .iter()
                .filter(|(_, asking)| asking.iter().any(|placement| by.contains(placement)))
                .map(|(question, _)| {
                    let mut question = question.clone();
                    (question.at, question.request.hour) = (at, at.hour);
                    question
                })
                .partition(|question| question.request.window.is_some());
            let parts = lanes.iter().zip([tables, windows]).filter(|(_, questions)| !questions.is_empty()).filter_map(|(lane, questions)| lane.ask(questions)).collect();
            self.asked.push_back(Hour { at, parts });
        }
    }

    fn free(&self, passed: VecDeque<Hour>) {
        let Some([tables, _]) = &self.lanes else { return };
        for replies in passed.into_iter().flat_map(|hour| hour.parts).filter_map(|part| part.replies) {
            tables.send(Job::Free(replies));
        }
    }

    fn start(&mut self) {
        if self.lanes.is_none() {
            let lane = |name| Lane::start(name, &self.live, &self.generation, &self.control).ok();
            self.lanes = lane("export tables ahead").zip(lane("export windows ahead")).map(|(tables, windows)| [tables, windows]);
        }
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.generation.move_to(u64::MAX);
        self.asked.clear();
        self.lanes = None;
    }
}
