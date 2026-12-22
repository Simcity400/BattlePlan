use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;

use dashboard_engine::live::{At, Generation};
use dashboard_engine::{Live, Question, Reply};
use video_plan::frame_plan::{ParticipantState, PlannedFrame};

use super::{Control, Stopped};

const HOURS_A_LANE: usize = 2;

struct Job {
    questions: Vec<Question>,
    answers: mpsc::Sender<Vec<Reply>>,
}

struct Asked {
    at: At,
    questions: Vec<Question>,
    coming: mpsc::Receiver<Vec<Reply>>,
    replies: Option<Vec<Reply>>,
}

pub(super) struct Ahead {
    live: Arc<Live>,
    generation: Generation,
    jobs: Option<mpsc::Sender<Job>>,
    lanes: Vec<JoinHandle<()>>,
    each_hour: Vec<Question>,
    asked: VecDeque<Asked>,
}

pub(super) fn hours(frame: &PlannedFrame) -> impl Iterator<Item = At> + '_ {
    frame.participants.iter().flat_map(|planned| {
        let at = |hour| At { revision: planned.revision, line: planned.line, hour };
        match &planned.state {
            ParticipantState::Ready(sample) => [Some(at(sample.source_hour)), sample.next_pose_hour.map(at)],
            ParticipantState::Absent(_) => [None, None],
        }
    }).flatten()
}

pub(super) fn depth() -> usize {
    lanes() * HOURS_A_LANE
}

fn lanes() -> usize {
    (job_priority::usable_processors() / 4).max(1)
}

impl Ahead {
    pub(super) fn new(live: Arc<Live>, generation: u64) -> Self {
        Self { live, generation: Generation::new(generation), jobs: None, lanes: Vec::new(), each_hour: Vec::new(), asked: VecDeque::new() }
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
        if question.request.window.is_some() {
            return Ok(None);
        }
        let Some(asked) = self.asked.iter_mut().find(|asked| asked.at == question.at) else { return Ok(None) };
        let Some(index) = asked.questions.iter().position(|held| held.instance == question.instance) else { return Ok(None) };
        if asked.replies.is_none() {
            asked.replies = control.read(&self.generation, || asked.coming.recv().ok())?;
        }
        Ok(asked.replies.as_ref().and_then(|replies| replies.get(index).cloned()))
    }

    pub(super) fn learn(&mut self, questions: Vec<Question>) {
        self.each_hour = questions.into_iter().filter(|question| question.request.window.is_none()).collect();
    }

    pub(super) fn look(&mut self, frame: &PlannedFrame, coming: &VecDeque<PlannedFrame>) {
        let now: Vec<At> = hours(frame).collect();
        let mut wanted: Vec<At> = Vec::new();
        for at in coming.iter().flat_map(hours) {
            if !now.contains(&at) && !wanted.contains(&at) {
                wanted.push(at);
            }
        }
        self.asked.retain(|asked| now.contains(&asked.at) || wanted.contains(&asked.at));
        wanted.truncate(depth());
        if self.each_hour.is_empty() {
            return;
        }
        for at in wanted {
            if self.asked.iter().any(|asked| asked.at == at) {
                continue;
            }
            let questions: Vec<Question> = self
                .each_hour
                .iter()
                .map(|question| {
                    let mut question = question.clone();
                    (question.at, question.request.hour) = (at, at.hour);
                    question
                })
                .collect();
            let (answers, coming) = mpsc::channel();
            let job = Job { questions: questions.clone(), answers };
            if self.jobs().is_none_or(|jobs| jobs.send(job).is_err()) {
                return;
            }
            self.asked.push_back(Asked { at, questions, coming, replies: None });
        }
    }

    fn jobs(&mut self) -> Option<&mpsc::Sender<Job>> {
        if self.jobs.is_none() {
            let (jobs, waiting) = mpsc::channel::<Job>();
            let waiting = Arc::new(Mutex::new(waiting));
            let folders = content_reader_layers::content::install_dirs();
            for lane in 0..lanes() {
                let (live, waiting, generation) = (Arc::clone(&self.live), Arc::clone(&waiting), self.generation.clone());
                let (game, user) = folders.clone();
                let spawned = std::thread::Builder::new().name(format!("export page ahead {lane}")).stack_size(app_base::pool::FRAME_STACK).spawn(move || {
                    content_reader_layers::with_install_dirs(game, user, || {
                        let live = live.apart();
                        loop {
                            let next = waiting.lock().unwrap_or_else(PoisonError::into_inner).recv();
                            let Ok(job) = next else { return };
                            let _ = job.answers.send(live.ask(&job.questions, &generation));
                        }
                    });
                });
                self.lanes.extend(spawned);
            }
            self.jobs = (!self.lanes.is_empty()).then_some(jobs);
        }
        self.jobs.as_ref()
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.generation.move_to(u64::MAX);
        self.jobs.take();
        self.asked.clear();
        for lane in self.lanes.drain(..) {
            let _ = lane.join();
        }
    }
}
