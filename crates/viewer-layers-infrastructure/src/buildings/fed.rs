
use std::time::Instant;
use super::{Buildings, Declared, FromLayer, Inspected, Install, NOT_SLOTTED, Placement, READ, Seen, Upper};
use viewer_layer_core::{layers::{Carried, Change, Changed, Settling, Fed as Products, Gpu, Inputs, Layer, Published, Scope, Scoped, Sight, Upstream, View}, playhead_host::{OrdersPolicy, mirror::{Mirror, Mirrors}, views::{Store, Views}}};
use playhead::Step;
use replay_columnar::state::Kind;
use replay_data::{Hour, rows::TableId};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, atomic::Ordering, mpsc},
    thread,
};
use viewer_foundation::perspective::{Choice, Vision};
use viewer_runtime::landed;

type SceneInputs = ([u8; 32], Option<(i64, i64)>);

fn rows_cover(mirrors: &Mirrors, hour: Hour) -> bool {
    READ.into_iter().all(|table| mirrors.get(table).is_none_or(|mirror| mirror.in_gap() || mirror.head() == Some(hour)))
}

struct Installed {
    revision: u64,
    hour: Option<Hour>,
    verified: Option<Hour>,
    covered: bool,
    refusal: Option<String>,
}

struct PendingInstall {
    install: Install,
    revision: u64,
    covered: bool,
}

struct VisionCopy {
    state: (Option<u32>, bool, u64),
    refused: Option<String>,
    bytes: Vec<Option<u8>>,
    changed: Changed,
}

impl Seen for VisionCopy {
    fn ours(&self) -> u32 {
        self.state.0.unwrap_or_default()
    }

    fn byte(&self, province: u32) -> Option<u8> {
        self.bytes.get(province as usize).copied().flatten()
    }
}

impl Upper for VisionCopy {
    fn state(&self) -> (Option<u32>, bool, u64) {
        self.state
    }

    fn refused(&self) -> Option<String> {
        self.refused.clone()
    }

    fn seen(&self) -> &dyn Seen {
        self
    }

    fn moved(&self) -> Change<'_> {
        self.changed.read()
    }
}

enum Seeing {
    Absent,
    Seen { state: (Option<u32>, bool, u64), refused: Option<String>, whole: bool, bytes: Vec<(u32, Option<u8>)>, moved: Vec<u64> },
}

#[derive(Clone, Copy)]
struct Request {
    revision: u64,
    policy: OrdersPolicy,
}

enum Job {
    Reset { epoch: u64, request: Request, hour: Option<Hour>, model: Option<Box<Buildings>>, mirrors: Box<Mirrors>, declared: Declared, seeing: Option<Seeing>, given: Option<(Choice, Arc<Vision>)>, scene: Option<SceneInputs> },
    Frame { epoch: u64, request: Request, stamp: Option<Hour>, declared: Option<Declared>, steps: Vec<Arc<Step>>, seeing: Option<Seeing>, given: Option<(Choice, Arc<Vision>)>, scene: Option<SceneInputs> },
    Inspect(mpsc::Sender<Inspected>),
}

struct Made {
    epoch: u64,
    revision: u64,
    stamp: Option<Hour>,
    answers: usize,
    covered: bool,
    install: Option<Install>,
    scene: Option<SceneInputs>,
    refused: Option<String>,
    error: Option<String>,
    warnings: Vec<String>,
    marked: [usize; 3],
    causes: [u64; super::CAUSES.len()],
    uploads: [u64; 6],
    upload_ns: [u64; 3],
    scoped: Scoped,
    held: usize,
}

struct Work {
    model: Box<Buildings>,
    mirrors: Box<Mirrors>,
    vision: Option<VisionCopy>,
    scene: Option<SceneInputs>,
    unchecked_install: bool,
}

impl Work {
    fn take(&mut self, declared: Option<Declared>, steps: Vec<Arc<Step>>, seeing: Option<Seeing>, given: Option<(Choice, Arc<Vision>)>, scene: Option<SceneInputs>) {
        if let Some(declared) = declared {
            self.model.declare(declared);
        }
        for step in steps {
            self.mirrors.apply(&step);
            self.model.apply(&step, &self.mirrors);
        }
        match seeing {
            None => {}
            Some(Seeing::Absent) => self.vision = None,
            Some(Seeing::Seen { state, refused, whole, bytes, moved }) => {
                if self.model.columns.is_some() {
                    let _ = self.model.ensure_seeded();
                }
                let size = self.model.fog_seen.len();
                let copy = match (&mut self.vision, whole) {
                    (Some(copy), false) => {
                        if copy.bytes.len() < size {
                            copy.bytes.resize(size, None);
                        }
                        copy
                    }
                    (held, _) => held.insert(VisionCopy { state, refused: None, bytes: vec![None; size], changed: Changed::default() }),
                };
                (copy.state, copy.refused) = (state, refused);
                for (province, byte) in bytes {
                    if let Some(held) = copy.bytes.get_mut(province as usize) {
                        *held = byte;
                    }
                }
                if whole {
                    copy.changed.everything();
                }
                moved.into_iter().for_each(|province| copy.changed.mark("province", province));
            }
        }
        if let Some((choice, vision)) = given {
            self.model.set_vision(choice, vision);
        }
        if scene.is_some() {
            self.scene = scene;
        }
    }

    fn covers(&self, hour: Option<Hour>) -> bool {
        self.model.columns.is_none() || hour.is_none_or(|hour| rows_cover(&self.mirrors, hour))
    }

    fn settle_request(&mut self, compose: bool, request: Request, hour: Option<Hour>) -> (bool, io::Result<Option<Install>>) {
        let covered = request.revision == 0 || self.covers(hour);
        let may_lag = request.policy.may_lag();
        if may_lag && std::mem::take(&mut self.unchecked_install) {
            (self.model.cold, self.model.city_whole) = (true, true);
        }
        let result = self.settle(compose, !may_lag || covered);
        if matches!(&result, Ok(Some(_))) {
            self.unchecked_install = !covered;
        }
        (covered, result)
    }

    fn settle(&mut self, compose: bool, covered: bool) -> io::Result<Option<Install>> {
        let upper = self.vision.as_ref().map(|copy| copy as &dyn Upper);
        if compose {
            self.model.compose_upper(&self.mirrors, upper)?;
        } else {
            self.model.settle_dirty(&self.mirrors, upper)?;
        }
        if let Some(copy) = &mut self.vision {
            copy.changed.clear();
        }
        let Some((bank, thresholds)) = self.scene.filter(|_| covered) else { return Ok(None) };
        self.model.note_thresholds(thresholds);
        self.model.make(bank, thresholds)
    }

    fn made(&mut self, epoch: u64, revision: u64, stamp: Option<Hour>, answers: usize, covered: bool, result: io::Result<Option<Install>>) -> Made {
        let model = &mut self.model;
        let held = model.held() + self.mirrors.iter().map(Mirror::bytes).sum::<usize>();
        let (install, error) = match result {
            Ok(install) => (install, None),
            Err(error) => (None, Some(error.to_string())),
        };
        Made {
            epoch,
            revision,
            stamp,
            answers,
            covered,
            install,
            scene: self.scene,
            refused: model.refused.clone(),
            error,
            warnings: model.warnings(),
            marked: model.marked,
            causes: model.causes,
            uploads: model.uploads,
            upload_ns: model.upload_ns,
            scoped: std::mem::take(&mut model.scoped),
            held,
        }
    }
}

fn run(jobs: mpsc::Receiver<Job>, made: landed::Sender<Made>, wake: Option<Arc<dyn Fn() + Send + Sync>>) {
    let mut work: Option<Work> = None;
    let mut epoch = 0;
    let mut revision = 0;
    let mut next = None;
    loop {
        let job = match next.take() {
            Some(job) => job,
            None => match jobs.recv() {
                Ok(job) => job,
                Err(_) => return,
            },
        };
        let product = match job {
            Job::Inspect(reply) => {
                if let Some(held) = &work {
                    let _ = reply.send(held.model.inspect());
                }
                continue;
            }
            Job::Reset { epoch: of, request, hour, model, mirrors, declared, seeing, given, scene } => {
                epoch = of;
                revision = request.revision;
                let held = match (work.take(), model) {
                    (_, Some(model)) => Work { model, mirrors, vision: None, scene: None, unchecked_install: false },
                    (Some(held), None) => Work { mirrors, ..held },
                    (None, None) => return,
                };
                let held = work.insert(held);
                held.take(Some(declared), Vec::new(), seeing, given, scene);
                let (covered, result) = held.settle_request(true, request, hour);
                held.made(epoch, revision, None, 1, covered, result)
            }
            Job::Frame { epoch: of, .. } if of != epoch => continue,
            Job::Frame { request, stamp, declared, steps, seeing, given, scene, .. } => {
                let Some(held) = &mut work else { continue };
                held.take(declared, steps, seeing, given, scene);
                let (mut stamp, mut answers, mut request) = (stamp, 1, request);
                while let Ok(queued) = jobs.try_recv() {
                    match queued {
                        Job::Frame { epoch: of, request: asked, stamp: at, declared, steps, seeing, given, scene } if of == epoch => {
                            held.take(declared, steps, seeing, given, scene);
                            (stamp, answers, request) = (at, answers + 1, asked);
                        }
                        Job::Frame { .. } => {}
                        other => {
                            next = Some(other);
                            break;
                        }
                    }
                }
                if request.policy.may_lag() && revision != request.revision {
                    (held.model.cold, held.model.city_whole) = (true, true);
                }
                revision = request.revision;
                let hour = stamp.or_else(|| held.mirrors.get(TableId::Provinces).and_then(Mirror::head));
                let (covered, result) = held.settle_request(false, request, hour);
                if request.policy.may_lag() && held.model.refused.is_some() {
                    (held.model.cold, held.model.city_whole) = (true, true);
                }
                held.made(epoch, revision, stamp, answers, covered, result)
            }
        };
        if made.send(product).is_err() {
            return;
        }
        if let Some(wake) = &wake {
            wake();
        }
    }
}

pub struct BuildingsFed {
    spec: Buildings,
    policy: OrdersPolicy,
    lag_after_first_picture: bool,
    views: Option<Views>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    seek: Option<u64>,
    view: Option<View>,
    schema: Option<[Vec<Kind>; READ.len()]>,
    revision: u64,
    shown_revision: Option<u64>,
    shown_covered: bool,
    installed: Option<Installed>,
    jobs: Option<mpsc::Sender<Job>>,
    made: Option<landed::Receiver<Made>>,
    epoch: u64,
    started: bool,
    owed: usize,
    products: Products<Made>,
    waiting: VecDeque<Arc<Step>>,
    declared: Option<Declared>,
    declared_new: bool,
    seen_sent: Option<((Option<u32>, bool, u64), Option<String>)>,
    given: Option<(Choice, Arc<Vision>)>,
    scene: Option<SceneInputs>,
    pending: Option<PendingInstall>,
    cold_owed: bool,
    refused: Option<String>,
    error: Option<String>,
    warnings: Vec<String>,
    marked: [usize; 3],
    causes: [u64; super::CAUSES.len()],
    uploads: [u64; 6],
    upload_ns: [u64; 3],
    install_ns: u64,
    scoped: Scoped,
    worker_held: usize,
    stopped: bool,
    #[cfg(test)]
    before_wait: Option<Box<dyn FnOnce() + Send>>,
}

impl BuildingsFed {
    pub fn new(buildings: Buildings) -> Self {
        Self::with_policy(buildings, OrdersPolicy::Bounded)
    }

    pub fn with_policy(buildings: Buildings, policy: OrdersPolicy) -> Self {
        Self {
            spec: buildings,
            policy,
            lag_after_first_picture: false,
            views: None,
            wake: None,
            seek: None,
            view: None,
            schema: None,
            revision: 0,
            shown_revision: None,
            shown_covered: false,
            installed: None,
            jobs: None,
            made: None,
            epoch: 0,
            started: false,
            owed: 0,
            products: Products::default(),
            waiting: VecDeque::new(),
            declared: None,
            declared_new: false,
            seen_sent: None,
            given: None,
            scene: None,
            pending: None,
            cold_owed: false,
            refused: Some("not composed yet".into()),
            error: None,
            warnings: Vec::new(),
            marked: [0; 3],
            causes: [0; super::CAUSES.len()],
            uploads: [0; 6],
            upload_ns: [0; 3],
            install_ns: 0,
            scoped: Scoped::default(),
            worker_held: 0,
            stopped: false,
            #[cfg(test)]
            before_wait: None,
        }
    }

    pub fn for_first_picture(buildings: Buildings, policy: OrdersPolicy) -> Self {
        let mut layer = Self::new(buildings);
        layer.lag_after_first_picture = policy.may_lag();
        layer
    }

    pub fn placement(&self) -> Placement {
        self.spec.placement()
    }

    pub fn installed_hour(&self) -> Option<Hour> {
        let held = self.installed.as_ref().filter(|held| held.covered)?;
        let drawable = self.policy.may_lag() || (self.ready_for_request() && held.revision == self.revision
            && self.declared_now().columns.is_some() && self.refused.is_none());
        drawable.then_some(held.hour).flatten()
    }

    #[cfg(feature = "test-support")]
    pub fn install_for_test(&mut self) -> io::Result<()> {
        self.scene = Some(([0; 32], None));
        self.revise();
        self.send_frame(None, Vec::new(), None, None, self.scene);
        self.exchange(true)?;
        self.install_pending(|_| Ok(()))
    }

    pub fn set_vision(&self, choice: Choice, vision: Arc<Vision>) {
        self.spec.set_vision(choice, vision);
    }

    pub fn perspective(&self) -> Option<&Choice> {
        self.given.as_ref().map(|(choice, _)| choice)
    }

    pub fn warnings(&self) -> &[String] {
        if self.policy.may_lag() && (!self.ready_for_request() || self.declared_now().columns.is_none()) {
            return &[];
        }
        &self.warnings
    }

    pub fn marked(&self) -> [usize; 3] {
        self.marked
    }

    pub fn inspect(&self) -> Option<Inspected> {
        let (reply, answer) = mpsc::channel();
        self.jobs.as_ref()?.send(Job::Inspect(reply)).ok()?;
        answer.recv().ok()
    }

    pub fn fresh(&self) -> Buildings {
        let fresh = self.spec.fresh();
        if let Some((choice, vision)) = &self.given {
            fresh.set_vision(choice.clone(), Arc::clone(vision));
        }
        fresh
    }

    pub fn figures(&self) -> serde_json::Value {
        let mut upload_ns = self.upload_ns;
        upload_ns[2] += self.install_ns;
        super::figures(&self.causes, &self.uploads, &upload_ns)
    }

    fn send(&mut self, job: Job) {
        if let Some(jobs) = &self.jobs
            && jobs.send(job).is_ok()
        {
            self.owed += 1;
        }
    }

    fn seeing(&mut self, upstream: &Upstream<'_>) -> Option<Seeing> {
        if !self.spec.reads_layer {
            return None;
        }
        let Some(upper) = FromLayer::of(upstream) else { return self.seen_sent.take().map(|_| Seeing::Absent) };
        let (state, refused) = (upper.state(), upper.refused());
        let whole = self.seen_sent.as_ref().is_none_or(|(sent, _)| *sent != state) || matches!(upper.moved(), Change::Whole);
        let fog = &self.spec.fog_seen;
        let moved: Vec<u64> = match upper.moved() {
            Change::Marked(marked) if !whole => marked.of("province").iter().copied().filter(|&province| fog.get(province as usize).is_some_and(|&seen| seen != NOT_SLOTTED)).collect(),
            _ => Vec::new(),
        };
        if !whole && moved.is_empty() && self.seen_sent.as_ref().is_some_and(|(_, sent)| *sent == refused) {
            return None;
        }
        let seen = upper.seen();
        let bytes = if whole { self.spec.fog_provinces.iter().map(|&province| (province, seen.byte(province))).collect() } else { moved.iter().map(|&province| (province as u32, seen.byte(province as u32))).collect() };
        self.seen_sent = Some((state, refused.clone()));
        Some(Seeing::Seen { state, refused, whole, bytes, moved })
    }

    fn take_given(&mut self) -> Option<(Choice, Arc<Vision>)> {
        if !self.spec.fresh_vision.swap(false, Ordering::AcqRel) {
            return None;
        }
        let given = self.spec.given.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()?;
        self.given = Some(given.clone());
        Some(given)
    }

    fn declared_now(&self) -> Declared {
        self.declared.unwrap_or(Declared { columns: self.spec.columns, fog: self.spec.fog })
    }

    fn current_seek(&self) -> bool {
        self.views.as_ref().map(Views::source_seek) == self.seek
    }

    fn revise(&mut self) {
        self.revision += 1;
        if self.policy.may_lag() {
            self.pending = None;
            self.cold_owed = true;
        }
    }

    fn tracks_request(&self) -> bool {
        self.policy.may_lag() || self.lag_after_first_picture
    }

    fn request(&self) -> Request {
        Request { revision: self.revision, policy: self.policy }
    }

    fn ready_for_request(&self) -> bool {
        self.current_seek() && self.shown_revision == Some(self.revision)
    }

    fn send_frame(&mut self, declared: Option<Declared>, steps: Vec<Arc<Step>>, seeing: Option<Seeing>, given: Option<(Choice, Arc<Vision>)>, scene: Option<SceneInputs>) {
        let stamp = self.products.applied_hour();
        self.send(Job::Frame { epoch: self.epoch, request: self.request(), stamp, declared, steps, seeing, given, scene });
    }

    fn withdraw(&mut self, gpu: &mut Gpu<'_>) {
        if self.installed.take().is_some() {
            gpu.scene.withhold_map_buildings(None);
        }
    }

    fn warn_of_refusal(&mut self) {
        if let Some(why) = &self.refused {
            self.pending = None;
            self.cold_owed = true;
            self.warnings = vec![format!("Buildings: not drawn: {why}")];
        }
    }

    fn install_refusal(&mut self, withhold: impl FnOnce(String)) {
        let why = self.refused.as_ref().expect("a buildings refusal");
        let verified = self.products.shown();
        if let Some(held) = &mut self.installed
            && held.revision == self.revision && held.refusal.as_ref() == Some(why)
        {
            held.verified = verified;
        } else {
            withhold(why.clone());
            self.installed = Some(Installed { revision: self.revision, hour: None, verified, covered: true, refusal: Some(why.clone()) });
        }
    }

    fn install_pending(&mut self, install: impl FnOnce(Install) -> io::Result<()>) -> io::Result<()> {
        let PendingInstall { install: (product, continues), revision, covered } = self.pending.take().expect("a product is pending");
        let hour = product.hour;
        let may_lag = self.policy.may_lag();
        let continues = if may_lag { continues && !self.cold_owed } else { continues && !std::mem::take(&mut self.cold_owed) };
        install((product, continues))?;
        if may_lag {
            self.cold_owed = false;
        }
        if self.tracks_request() {
            self.installed = Some(Installed { revision, hour: Some(hour), verified: self.products.shown(), covered, refusal: None });
        }
        Ok(())
    }

    fn exchange(&mut self, wait: bool) -> io::Result<()> {
        #[cfg(test)]
        if wait && self.owed > 0 && let Some(before_wait) = self.before_wait.take() {
            before_wait();
        }
        let may_lag = self.policy.may_lag();
        let mut last_uncovered = false;
        if let Some(receive) = &self.made {
            loop {
                let made = if wait && self.owed > 0 { receive.recv().map_err(|_| mpsc::TryRecvError::Disconnected) } else { receive.try_recv() };
                let made = match made {
                    Ok(made) => made,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        (self.owed, self.stopped) = (0, true);
                        break;
                    }
                };
                if made.epoch == self.epoch {
                    self.owed -= made.answers;
                    if may_lag && made.revision == self.revision {
                        last_uncovered = !made.covered;
                    }
                    if made.covered || !may_lag {
                        self.products.receive(made.stamp, made);
                    } else if made.revision == self.revision && let Some(error) = &made.error {
                        self.error.get_or_insert_with(|| error.clone());
                    }
                }
            }
        }
        let mut due = Vec::new();
        self.products.take(|made| due.push(made.into_inner()));
        for made in due {
            if may_lag && made.revision != self.revision {
                continue;
            }
            self.shown_revision = Some(made.revision);
            self.shown_covered = made.covered;
            if let Some((product, continues)) = made.install {
                if made.scene == self.scene {
                    if let Some(held) = self.pending.replace(PendingInstall {
                        install: (product, continues), revision: made.revision, covered: made.covered,
                    }) {
                        self.cold_owed |= !held.install.1;
                    }
                } else {
                    self.cold_owed |= !continues;
                }
            }
            (self.refused, self.warnings, self.marked) = (made.refused, made.warnings, made.marked);
            if may_lag {
                self.warn_of_refusal();
            }
            (self.causes, self.uploads, self.upload_ns, self.worker_held) = (made.causes, made.uploads, made.upload_ns, made.held);
            self.scoped.extend(made.scoped);
            if let Some(error) = made.error {
                self.error.get_or_insert(error);
            }
        }
        self.shown_covered &= !last_uncovered;
        if self.stopped {
            self.pending = None;
            if self.policy.may_lag() {
                return Err(io::Error::other("The buildings worker stopped before answering the map"));
            }
        }
        match &self.error {
            Some(error) => Err(io::Error::other(format!("The buildings' worker could not settle: {error}"))),
            None => Ok(()),
        }
    }
}

impl Layer for BuildingsFed {
    fn name(&self) -> &'static str {
        "buildings"
    }

    fn placed(&mut self, view: &View) -> Option<u64> {
        self.spec.placed(view)
    }

    fn inputs(&mut self, view: &View, inputs: &mut Inputs<'_>) -> io::Result<()> {
        let result = self.spec.inputs(view, inputs);
        if self.tracks_request() {
            let same_schema = self.schema.as_ref().is_some_and(|held| held.iter().zip(READ).all(|(held, table)| held.as_slice() == inputs.schema_for(table)));
            if !same_schema {
                self.schema = Some(READ.map(|table| inputs.schema_for(table).to_vec()));
            }
            if !same_schema || self.view.as_ref().is_none_or(|held| !self.placement().same_request(held, view)) {
                self.revise();
                self.view = Some(view.clone());
                self.declared_new = true;
            }
        }
        if !self.policy.may_lag() {
            self.declared_new = true;
        }
        self.declared = Some(Declared { columns: self.spec.columns, fog: self.spec.fog });
        result
    }

    fn views(&mut self, store: &Store) -> io::Result<()> {
        if self.tracks_request() {
            self.views = Some(store.handle());
            self.wake = Some(store.handle().progress_notifier());
        }
        Ok(())
    }

    fn compose(&mut self, mirrors: &Mirrors) -> io::Result<()> {
        self.compose_with(mirrors, &Upstream::new(&[]))
    }

    fn compose_with(&mut self, mirrors: &Mirrors, upstream: &Upstream<'_>) -> io::Result<()> {
        if self.jobs.is_none() {
            let (jobs, receive) = mpsc::channel();
            let (send, made) = landed::channel();
            let wake = self.wake.clone();
            thread::Builder::new().name("buildings".into()).spawn(move || {
                viewer_runtime::worker_priority::enter(viewer_runtime::worker_priority::Class::Kept);
                run(receive, send, wake)
            })?;
            (self.jobs, self.made) = (Some(jobs), Some(made));
        }
        let mut copies = Box::<Mirrors>::default();
        for table in READ {
            if let Some(mirror) = mirrors.get_arc(table) {
                copies.insert_arc(mirror);
            }
        }
        let model = (!std::mem::replace(&mut self.started, true)).then(|| Box::new(self.spec.fresh()));
        self.seen_sent = None;
        let seeing = self.seeing(upstream);
        let given = self.take_given().or_else(|| self.given.clone());
        let declared = self.declared_now();
        self.declared_new = false;
        self.epoch += 1;
        if self.tracks_request() {
            self.seek = self.views.as_ref().map(Views::source_seek);
            self.revise();
        }
        self.owed = 0;
        self.products.compose(mirrors.get(TableId::Provinces).and_then(Mirror::head));
        self.waiting.clear();
        if let Some(held) = self.pending.take() {
            self.cold_owed |= !held.install.1;
        }
        self.error = None;
        let scene = self.scene;
        self.send(Job::Reset { epoch: self.epoch, request: self.request(), hour: self.products.through(), model, mirrors: copies, declared, seeing, given, scene });
        self.exchange(!self.policy.may_lag())
    }

    fn apply(&mut self, step: &Step, _mirrors: &Mirrors) {
        self.products.applied(step);
    }

    fn wants_ahead(&self) -> bool {
        true
    }

    fn ahead(&mut self, steps: &[Arc<Step>]) {
        self.waiting.extend(steps.iter().cloned());
    }

    fn void_ahead(&mut self, _mirrors: &Mirrors, kept: Option<Hour>) {
        self.waiting.retain(|step| kept.is_some_and(|kept| step.last() <= kept));
    }

    fn settle(&mut self, mirrors: &Mirrors, settling: Settling) -> io::Result<()> {
        self.settle_with(mirrors, &Upstream::new(&[]), settling)
    }

    fn settle_with(&mut self, _mirrors: &Mirrors, upstream: &Upstream<'_>, settling: Settling) -> io::Result<()> {
        let whole = settling.waits();
        self.exchange(false)?;
        let applied = self.products.applied_hour();
        let mut steps = Vec::new();
        while self.waiting.front().is_some_and(|step| applied.is_some_and(|applied| step.last() <= applied)) {
            steps.extend(self.waiting.pop_front());
        }
        let declared = std::mem::take(&mut self.declared_new).then(|| self.declared_now());
        let vision = self.seen_sent.as_ref().map(|(state, refused)| (*state, refused.is_some()));
        let before = self.tracks_request().then(|| self.given.clone()).flatten();
        let seeing = self.seeing(upstream);
        let given = self.take_given();
        let seek_changed = self.tracks_request() && !self.current_seek();
        if seek_changed {
            self.seek = self.views.as_ref().map(Views::source_seek);
        }
        if self.tracks_request() && (
            seek_changed
            || vision != self.seen_sent.as_ref().map(|(state, refused)| (*state, refused.is_some()))
            || given.as_ref().is_some_and(|(choice, vision)| {
                before.as_ref().is_none_or(|(old, prior)| (old, prior.ours(), prior.fog()) != (choice, vision.ours(), vision.fog()))
            })
        ) {
            self.revise();
        }
        if seek_changed || declared.is_some() || !steps.is_empty() || seeing.is_some() || given.is_some() {
            self.send_frame(declared, steps, seeing, given, None);
        }
        self.exchange(whole)
    }

    fn upload(&mut self, gpu: &mut Gpu<'_>) -> io::Result<()> {
        let may_lag = self.policy.may_lag();
        if may_lag && (!self.current_seek() || self.declared_now().columns.is_none()) {
            self.withdraw(gpu);
            return Ok(());
        }
        if self.declared_now().columns.is_none() {
            return Ok(());
        }
        let thresholds = gpu.scene.city_damage_thresholds();
        match gpu.content.products.display_binding() {
            Ok(bank) if self.scene != Some((bank, thresholds)) => {
                self.scene = Some((bank, thresholds));
                if self.tracks_request() {
                    self.revise();
                }
                self.send_frame(None, Vec::new(), None, None, self.scene);
            }
            Ok(_) => {}
            Err(error) if self.refused.is_none() => return Err(error),
            Err(_) => {}
        }
        self.exchange(gpu.whole && !may_lag)?;
        if may_lag {
            if !self.ready_for_request() {
                self.withdraw(gpu);
                return Ok(());
            }
            if self.refused.is_some() {
                self.install_refusal(|why| gpu.scene.withhold_map_buildings(Some(why)));
                return Ok(());
            }
            if self.pending.is_none() {
                if let Some(held) = &mut self.installed {
                    if held.revision == self.revision && held.covered && held.refusal.is_none() {
                        held.verified = self.products.shown();
                    } else {
                        self.withdraw(gpu);
                    }
                }
                return Ok(());
            }
        }
        if self.refused.is_some() || self.pending.is_none() {
            return Ok(());
        }
        if !gpu.whole && !gpu.content.map_buildings.is_ready() {
            gpu.content.map_buildings.warm(|| {});
            return Ok(());
        }
        let started = Instant::now();
        self.install_pending(|install| super::install(gpu, install))?;
        self.install_ns += Instant::now().duration_since(started).as_nanos() as u64;
        Ok(())
    }

    fn uploaded(&self) -> bool {
        if self.policy.may_lag() {
            return if self.declared_now().columns.is_none() {
                self.installed.is_none()
            } else {
                self.ready_for_request() && self.pending.is_none()
                    && self.installed.as_ref().is_some_and(|held| held.revision == self.revision && held.covered && held.refusal == self.refused
                        && held.verified == self.products.shown())
            };
        }
        self.declared_now().columns.is_none() || self.pending.is_none()
    }

    fn carried(&self) -> Carried {
        Carried::default()
    }

    fn published(&self) -> Published {
        if self.stopped {
            return Published::Nothing;
        }
        if self.policy.may_lag() {
            if !self.current_seek() {
                return Published::Nothing;
            }
            if self.declared_now().columns.is_none() {
                return Published::Current;
            }
            if !self.ready_for_request() {
                return Published::Nothing;
            }
            if let Published::At(hour) = self.products.published() {
                return if self.products.through() == Some(hour) { Published::Current } else { Published::Cadence(hour) };
            }
        }
        self.products.published()
    }

    fn made_at(&self, head: Hour) -> bool {
        !self.policy.may_lag() || (self.current_seek() && self.published() == Published::Current
            && (self.declared_now().columns.is_none() || (self.owed == 0 && self.shown_covered && self.products.through() == Some(head))))
    }

    fn rows_reach(&self, head: Hour, mirrors: &Mirrors) -> bool {
        !self.policy.may_lag() || self.declared_now().columns.is_none() || rows_cover(mirrors, head)
    }

    fn shown_through(&self) -> Option<Hour> {
        (self.policy.may_lag() && self.declared_now().columns.is_some()).then(|| self.products.shown()).flatten()
    }

    fn lags_while_playing(&self) -> bool {
        self.policy.may_lag()
    }

    fn first_picture_shown(&mut self, _view: &View) -> bool {
        if !std::mem::take(&mut self.lag_after_first_picture) {
            return false;
        }
        self.policy = OrdersPolicy::MayLag;
        let pending_uncovered = self.pending.as_ref().is_some_and(|pending| !pending.covered);
        if pending_uncovered || self.pending.as_ref().is_some_and(|pending| pending.revision != self.revision) {
            self.pending = None;
        }
        if !self.current_seek() {
            return true;
        }
        if self.declared_now().columns.is_none() {
            return false;
        }
        if self.ready_for_request() && self.shown_covered {
            self.warn_of_refusal();
        } else if self.refused.take().is_some() {
            self.warnings.clear();
        }
        let held = self.installed.as_ref().filter(|held| held.revision == self.revision);
        if self.pending.is_none() && held.is_none() && self.refused.is_none() {
            return true;
        }
        if self.owed > 0 || !self.shown_covered || pending_uncovered || held.is_some_and(|held| !held.covered) {
            self.send_frame(None, Vec::new(), None, None, None);
        }
        false
    }

    fn scope(&mut self, sight: &Sight<'_>) -> Option<Scope> {
        Some(self.scoped.take(sight, None))
    }

    fn held(&self) -> usize {
        self.worker_held + self.waiting.capacity() * 8 + self.scoped.bytes()
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }

    #[cfg(feature = "test-support")]
    fn any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(policy: OrdersPolicy) -> BuildingsFed {
        BuildingsFed::with_policy(Buildings::new(super::super::tests::catalogue()), policy)
    }

    fn declare(layer: &mut BuildingsFed, view: &View, kinds: &[Vec<Kind>]) {
        layer.inputs(view, &mut Inputs::new(kinds, "buildings")).unwrap();
    }

    fn answer(layer: &mut BuildingsFed, stamp: Option<Hour>, revision: u64) {
        let mut work = Work { model: Box::new(layer.spec.fresh()), mirrors: Box::default(), vision: None, scene: None, unchecked_install: false };
        let made = work.made(layer.epoch, revision, stamp, 1, true, Ok(None));
        land(layer, made);
    }

    fn land(layer: &mut BuildingsFed, made: Made) {
        let (send, receive) = landed::channel();
        layer.made = Some(receive);
        layer.owed = 1;
        send.send(made).ok().unwrap();
        layer.exchange(false).unwrap();
        layer.made = None;
    }

    fn mirrors_at(hour: Hour, table_hour: impl Fn(TableId) -> Option<Hour>) -> Box<Mirrors> {
        let pages = viewer_layer_core::test_support::rail_recording::recorded(u32::try_from(hour + 1).unwrap(), |_| Vec::new(), |at, store| {
            for table in READ {
                store.status(table.index(), replay_columnar::manifest::Status::Complete, true, Some(at as Hour), true).unwrap();
            }
        });
        let mut mirrors = Box::<Mirrors>::default();
        for table in READ {
            if let Some(hour) = table_hour(table) {
                let columns: Vec<_> = (0..pages.kinds(table.index()).unwrap().len()).collect();
                let mut lane = playhead::lane::Lane::new(Arc::clone(&pages), 0, table.index(), &columns, true).unwrap();
                lane.seek(hour).unwrap();
                mirrors.insert(Box::new(Mirror::rebuild(&lane, &columns)));
            }
        }
        mirrors
    }

    #[test]
    fn a_refusal_confirmed_by_the_buildings_worker_stays_in_the_warnings() {
        for before_first_picture in [false, true] {
            let mut layer = if before_first_picture {
                BuildingsFed::for_first_picture(Buildings::new(super::super::tests::catalogue()), OrdersPolicy::MayLag)
            } else {
                layer(OrdersPolicy::MayLag)
            };
            let view = View::default();
            declare(&mut layer, &view, &replay_recording::schema::schema().unwrap());
            layer.set_vision(Choice::default(), Arc::new(Vision::sharing(1, [])));
            layer.compose(&mirrors_at(2, |table| (table != TableId::CountryLinks).then_some(2))).unwrap();
            let why = layer.inspect().unwrap().refused.unwrap();
            layer.exchange(true).unwrap();
            assert!(why.contains("CountryLinks"), "{why}");
            if before_first_picture {
                assert!(!layer.first_picture_shown(&view));
            }
            assert!(layer.warnings().iter().any(|warning| warning.contains(&why)), "{why} must be reported");
            assert!(layer.made_at(2) && !layer.uploaded());
            layer.install_refusal(|refusal| assert_eq!(refusal, why));
            assert!(layer.uploaded());
        }
    }

    #[test]
    fn buildings_keep_their_own_hour_during_play_and_owe_the_exact_hour_at_rest() {
        let kinds = replay_recording::schema::schema().unwrap();
        for (policy, playing_publication) in [(OrdersPolicy::MayLag, Published::Cadence(8)), (OrdersPolicy::Bounded, Published::At(8))] {
            let mut layer = layer(policy);
            declare(&mut layer, &View::default(), &kinds);
            layer.products.applied_through(10);
            let request = layer.revision;
            answer(&mut layer, Some(8), request);
            assert_eq!(layer.lags_while_playing(), policy.may_lag());
            assert_eq!(layer.published(), playing_publication);
            if policy.may_lag() {
                assert!(!layer.made_at(10));
                answer(&mut layer, Some(10), request);
                assert!(layer.made_at(10));
                assert!(!layer.uploaded(), "the answer must still reach the scene");
            }
        }
    }

    #[test]
    fn the_first_buildings_picture_uses_bounded_readiness_until_it_is_shown() {
        let kinds = replay_recording::schema::schema().unwrap();
        let readiness = |layer: &BuildingsFed| (layer.published(), layer.made_at(10), layer.made_at(11), layer.uploaded(), layer.lags_while_playing());
        let install = |layer: &mut BuildingsFed| {
            layer.install_pending(|(product, _)| {
                assert_eq!(product.hour, 10);
                Ok(())
            }).unwrap();
        };
        for installed in [true, false] {
            let mut campaign = BuildingsFed::for_first_picture(Buildings::new(super::super::tests::catalogue()), OrdersPolicy::MayLag);
            let mut bounded = layer(OrdersPolicy::Bounded);
            for layer in [&mut campaign, &mut bounded] {
                declare(layer, &View::default(), &kinds);
                let mut work = Work { model: Box::new(layer.spec.fresh()), mirrors: mirrors_at(10, |_| Some(10)), vision: None, scene: Some(([0; 32], None)), unchecked_install: false };
                layer.scene = work.scene;
                work.take(Some(layer.declared_now()), Vec::new(), None, Some((Choice::default(), Arc::new(Vision::sharing(1, [])))), None);
                layer.products.applied_through(10);
                let complete = work.settle(true, true);
                land(layer, work.made(layer.epoch, layer.revision, Some(10), 1, true, complete));
                if installed {
                    install(layer);
                }
                layer.products.applied_through(11);
                let (send, queued) = mpsc::channel();
                layer.jobs = Some(send);
                layer.send_frame(None, Vec::new(), None, None, None);
                assert!(matches!(queued.try_recv(), Ok(Job::Frame { stamp: Some(11), request: Request { policy: OrdersPolicy::Bounded, .. }, .. })));
            }
            assert_eq!(readiness(&bounded), (Published::At(10), true, true, installed, false));
            assert_eq!(readiness(&campaign), readiness(&bounded), "hour 11 is still in flight");

            for layer in [&mut campaign, &mut bounded] {
                answer(layer, Some(11), layer.revision);
                if !installed {
                    install(layer);
                }
            }
            assert_eq!(readiness(&bounded), (Published::Current, true, true, true, false));
            assert_eq!(readiness(&campaign), readiness(&bounded), "hour 11 kept the earlier installation");
            assert!(!campaign.first_picture_shown(&View::default()));
            assert!(campaign.lags_while_playing());
            assert!(!campaign.made_at(10));
            assert!(campaign.made_at(11));
        }
    }

    #[test]
    fn the_frame_after_first_presentation_keeps_buildings_during_a_held_reply() {
        let mut layer = BuildingsFed::for_first_picture(Buildings::new(super::super::tests::catalogue()), OrdersPolicy::MayLag);
        let view = View::default();
        declare(&mut layer, &view, &replay_recording::schema::schema().unwrap());
        let mut work = Work {
            model: Box::new(layer.spec.fresh()),
            mirrors: mirrors_at(10, |_| Some(10)),
            vision: None,
            scene: Some(([0; 32], None)),
            unchecked_install: false,
        };
        layer.scene = work.scene;
        work.take(Some(layer.declared_now()), Vec::new(), None, Some((Choice::default(), Arc::new(Vision::sharing(1, [])))), None);
        layer.declared_new = false;
        layer.products.applied_through(10);
        let complete = work.settle(true, true);
        let revision = layer.revision;
        let made = work.made(layer.epoch, layer.revision, Some(10), 1, true, complete);
        land(&mut layer, made);
        layer.install_pending(|(product, _)| {
            assert_eq!(product.hour, 10);
            Ok(())
        }).unwrap();

        let (jobs, queued) = mpsc::channel();
        let (reply, receive) = landed::channel();
        layer.jobs = Some(jobs);
        layer.made = Some(receive);
        layer.products.applied_through(11);
        layer.send_frame(None, Vec::new(), None, None, None);
        let request = match queued.try_recv().unwrap() {
            Job::Frame { stamp: Some(11), request, .. } => request,
            _ => panic!("the held worker must have a job for hour 11"),
        };

        if layer.first_picture_shown(&view) {
            layer.compose(&work.mirrors).unwrap();
        }
        layer.settle(&work.mirrors, Settling::step()).unwrap();
        assert!(layer.ready_for_request(), "the unchanged request must keep the installed picture drawable");
        assert_eq!(layer.installed_hour(), Some(10));
        assert_eq!(layer.revision, revision);
        assert!(layer.uploaded());
        assert!(!layer.made_at(11), "the held worker cannot certify hour 11 for a stopped picture");

        work.mirrors = mirrors_at(11, |table| Some(if table == TableId::StateBuildings { 10 } else { 11 }));
        work.model.city_whole = true;
        let (covered, mixed) = work.settle_request(false, request, Some(11));
        assert!(!covered);
        assert_eq!(mixed.as_ref().unwrap().as_ref().expect("a changed installation").0.hour, 11);
        reply.send(work.made(layer.epoch, request.revision, Some(11), 1, covered, mixed)).ok().unwrap();
        layer.exchange(false).unwrap();
        assert!(layer.pending.is_none(), "a late reply from mixed rows cannot replace the installed Buildings");
        assert_eq!(layer.installed_hour(), Some(10));
        assert_eq!(layer.published(), Published::Cadence(10));

        let Job::Frame { stamp: Some(11), request, .. } = queued.try_recv().unwrap() else {
            panic!("the handoff must ask the worker to check hour 11 under MayLag");
        };
        assert!(request.policy.may_lag());
        let (covered, still_mixed) = work.settle_request(false, request, Some(11));
        assert!(!covered && still_mixed.as_ref().is_ok_and(Option::is_none));
        reply.send(work.made(layer.epoch, request.revision, Some(11), 1, covered, still_mixed)).ok().unwrap();
        layer.exchange(false).unwrap();
        assert_eq!(layer.installed_hour(), Some(10));
        assert!(!layer.made_at(11));

        work.mirrors = mirrors_at(11, |_| Some(11));
        layer.send_frame(None, Vec::new(), None, None, None);
        let (covered, corrected) = work.settle_request(false, request, Some(11));
        assert!(covered);
        reply.send(work.made(layer.epoch, request.revision, Some(11), 1, covered, corrected)).ok().unwrap();
        layer.exchange(false).unwrap();
        assert!(layer.made_at(11) && !layer.uploaded());
        layer.install_pending(|(product, _)| {
            assert_eq!(product.hour, 11);
            Ok(())
        }).unwrap();
        assert!(layer.uploaded());
        assert_eq!(layer.installed_hour(), Some(11));
    }

    #[test]
    fn an_exact_wait_is_notified_when_a_pre_handoff_job_lands() {
        let mut layer = BuildingsFed::for_first_picture(Buildings::new(super::super::tests::catalogue()), OrdersPolicy::MayLag);
        let view = View::default();
        declare(&mut layer, &view, &replay_recording::schema::schema().unwrap());
        let given = (Choice::default(), Arc::new(Vision::sharing(1, [])));
        let mut work = Work {
            model: Box::new(layer.spec.fresh()), mirrors: mirrors_at(2, |table| (table != TableId::CountryLinks).then_some(2)),
            vision: None, scene: None, unchecked_install: false,
        };
        work.take(Some(layer.declared_now()), Vec::new(), None, Some(given.clone()), None);
        let (covered, result) = work.settle_request(true, layer.request(), Some(2));
        assert!(covered && work.model.refused.is_some());
        layer.products.compose(Some(2));
        let made = work.made(layer.epoch, layer.revision, None, 1, covered, result);
        land(&mut layer, made);

        let (jobs, queued) = mpsc::channel();
        let (reply, receive) = landed::channel();
        let (wake, progress) = mpsc::channel();
        layer.jobs = Some(jobs);
        layer.made = Some(receive);
        layer.send(Job::Reset {
            epoch: layer.epoch, request: layer.request(), hour: Some(2), model: Some(Box::new(layer.spec.fresh())),
            mirrors: work.mirrors, declared: layer.declared_now(), seeing: None, given: Some(given), scene: None,
        });
        assert!(!layer.first_picture_shown(&view));
        assert!(!layer.made_at(2), "the exact wait still owes the bounded job");
        drop(layer.jobs.take());

        run(queued, reply.clone(), Some(Arc::new(move || wake.send(()).unwrap())));
        assert_eq!(progress.try_iter().count(), 2, "both the bounded job and its MayLag recheck must notify the waiter");
        layer.exchange(false).unwrap();
        assert!(layer.made_at(2));
        drop(reply);
    }

    #[test]
    fn buildings_readiness_expires_on_view_schema_or_seek_changes() {
        let mut layer = layer(OrdersPolicy::MayLag);
        let mut kinds = replay_recording::schema::schema().unwrap();
        let mut view = View::default();
        declare(&mut layer, &view, &kinds);
        layer.products.applied_through(10);
        let original = layer.revision;
        answer(&mut layer, Some(10), original);
        assert!(layer.made_at(10));
        view.camera_height += 1.0;
        view.viewport = [640, 360];
        declare(&mut layer, &view, &kinds);
        assert!(layer.made_at(10));

        view.fog = !view.fog;
        declare(&mut layer, &view, &kinds);
        answer(&mut layer, Some(10), original);
        assert!(!layer.made_at(10), "a worker answer for the old fog cannot satisfy the new view");
        let fog = layer.revision;
        answer(&mut layer, Some(10), fog);
        assert!(layer.made_at(10));

        kinds[TableId::StateBuildings.index()].push(Kind::U32);
        declare(&mut layer, &view, &kinds);
        assert!(!layer.made_at(10), "the declaration now reads a different projection");
        let schema = layer.revision;
        answer(&mut layer, Some(10), schema);
        assert!(layer.made_at(10));

        layer.seek = Some(1);
        assert!(!layer.made_at(10), "a seek invalidates the answer even when its hour matches");
    }

    #[test]
    fn a_composed_buildings_answer_covers_an_applied_step_of_the_same_hour() {
        let mut layer = layer(OrdersPolicy::MayLag);
        let kinds = replay_recording::schema::schema().unwrap();
        declare(&mut layer, &View::default(), &kinds);
        layer.products.compose(Some(10));
        layer.products.applied_through(10);
        let revision = layer.revision;
        answer(&mut layer, None, revision);
        assert_eq!(layer.published(), Published::Current);
        assert!(layer.made_at(10));
    }

    #[test]
    fn hidden_buildings_answer_without_a_worker_or_scene() {
        let mut layer = layer(OrdersPolicy::MayLag);
        let kinds = replay_recording::schema::schema().unwrap();
        let mut view = View::default();
        (view.graphics.buildings, view.graphics.city_sprawl) = (false, false);
        declare(&mut layer, &view, &kinds);
        assert!(layer.made_at(10) && layer.uploaded());
        assert!(layer.warnings().is_empty());
    }

    #[test]
    fn a_dashboard_buildings_publication_waits_for_its_held_worker() {
        let mut layer = layer(OrdersPolicy::Bounded);
        let kinds = replay_recording::schema::schema().unwrap();
        declare(&mut layer, &View::default(), &kinds);
        layer.products.applied_through(10);
        answer(&mut layer, Some(8), 0);
        let mut worker = Work { model: Box::new(layer.spec.fresh()), mirrors: Box::default(), vision: None, scene: None, unchecked_install: false };
        let (send, receive) = landed::channel();
        layer.made = Some(receive);
        layer.owed = 1;
        let made = worker.made(layer.epoch, layer.revision, Some(10), 1, true, Ok(None));
        let reply = send.clone();
        layer.before_wait = Some(Box::new(move || { reply.send(made).ok().unwrap(); }));
        assert_eq!(layer.published(), Published::At(8));
        layer.settle(&Mirrors::default(), Settling::step().behind_bound(layer.behind_bound(), layer.behind_bound())).unwrap();
        assert_eq!(layer.published(), Published::Current);
        drop(send);
    }

    #[test]
    fn an_unchanged_building_request_submits_no_duplicate_worker_job() {
        let mut layer = layer(OrdersPolicy::MayLag);
        let kinds = replay_recording::schema::schema().unwrap();
        declare(&mut layer, &View::default(), &kinds);
        let (send, receive) = mpsc::channel();
        layer.jobs = Some(send);
        layer.settle(&Mirrors::default(), Settling::step()).unwrap();
        assert!(matches!(receive.try_recv(), Ok(Job::Frame { declared: Some(_), .. })));
        let muted = View { sound: !View::default().sound, ..View::default() };
        declare(&mut layer, &muted, &kinds);
        layer.settle(&Mirrors::default(), Settling::step()).unwrap();
        assert!(matches!(receive.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }

    #[test]
    fn a_stalled_buildings_table_owes_exact_rows_and_then_an_installation() {
        let mut layer = layer(OrdersPolicy::MayLag);
        let kinds = replay_recording::schema::schema().unwrap();
        declare(&mut layer, &View::default(), &kinds);
        let mut work = Work {
            model: Box::new(layer.spec.fresh()),
            mirrors: mirrors_at(2, |table| Some(if table == TableId::StateBuildings { 1 } else { 2 })),
            vision: None,
            scene: Some(([0; 32], None)),
            unchecked_install: false,
        };
        layer.scene = work.scene;
        layer.products.applied_through(2);
        work.take(Some(layer.declared_now()), Vec::new(), None, Some((Choice::default(), Arc::new(Vision::sharing(1, [])))), None);
        let covered = work.covers(Some(2));
        let mixed = work.settle(true, covered);
        let made = work.made(layer.epoch, layer.revision, Some(2), 1, covered, mixed);
        land(&mut layer, made);
        assert!(!layer.made_at(2));
        assert!(layer.pending.is_none());

        work.mirrors = mirrors_at(2, |_| Some(2));
        let covered = work.covers(Some(2));
        let complete = work.settle(true, covered);
        let made = work.made(layer.epoch, layer.revision, Some(2), 1, covered, complete);
        land(&mut layer, made);
        assert!(layer.made_at(2) && !layer.uploaded());
        layer.install_pending(|(empty, continues)| {
            assert_eq!(empty.hour, 2);
            assert!(!continues);
            Ok(())
        }).unwrap();
        assert!(layer.uploaded());

        layer.pending = Some(PendingInstall {
            install: (work.model.wired.clone().expect("the complete worker product"), true),
            revision: layer.revision,
            covered: true,
        });
        layer.install_pending(|(_, continues)| {
            assert!(continues, "the first full installation consumed the animation reset");
            Ok(())
        }).unwrap();

        layer.given = Some((Choice::default(), Arc::new(Vision::sharing(1, []))));
        let mut vision = Vision::sharing(1, []);
        vision.set_visibility([(1, 255)]);
        layer.set_vision(Choice::default(), Arc::new(vision));
        let (send, receive) = mpsc::channel();
        layer.jobs = Some(send);
        let installed_request = layer.revision;
        layer.settle(&work.mirrors, Settling::still()).unwrap();
        assert!(matches!(receive.try_recv(), Ok(Job::Frame { stamp: Some(2), given: Some(_), .. })));
        assert_eq!(layer.revision, installed_request, "the fog correction is for the same view");
        assert!(!layer.made_at(2), "the earlier installation cannot answer while the fog correction is queued");
    }

    #[test]
    fn recorded_empty_buildings_finish_an_exact_step() {
        use viewer_layer_core::{playhead_host::{MapSide, open, views::tests::hourly_steps}, test_support::recorded::record};
        let units = record("empty buildings", 6, |hour, store| {
            for table in READ {
                store.status(table.index(), replay_columnar::manifest::Status::Complete, true, Some(hour as Hour), true).unwrap();
            }
        });
        let entry = open(units, hourly_steps()).unwrap();
        let layer = layer(OrdersPolicy::MayLag);
        layer.set_vision(Choice::default(), Arc::new(Vision::sharing(1, [])));
        let mut side: MapSide = MapSide::with_orders_policy(Arc::clone(&entry), vec![Box::new(layer)], View::default(), OrdersPolicy::MayLag).unwrap();
        entry.anchor(2, false, 0.0, true);
        side.catch_up(2).unwrap();
        assert!(side.exact_for_request(2));
        assert_eq!(side.on_screen().unwrap().lagging_layers_at, None, "the scene has yet to install the answer");
        entry.playhead().play(1.0);
        let playing = side.frame_at_playing_end(2).unwrap();
        assert_eq!(playing.drawn, Some(2), "playing can draw while Buildings still owe the scene");
        assert!(!side.on_screen().unwrap().layers_show_at(2, false), "a stopped picture still owes the install");
        let inspected = side.layer_parts().drawn::<BuildingsFed>("buildings").unwrap().inspect().unwrap();
        assert!(inspected.refused.is_none(), "{:?}", inspected.refused);
        assert!(inspected.slots.iter().all(|slot| !slot.has_entity()));
    }

    #[test]
    fn deferred_buildings_seeds_vision_buffer_on_zoom_in() {
        let mut layer = layer(OrdersPolicy::MayLag);
        let model = Box::new(layer.spec.fresh());
        assert!(model.fog_seen.is_empty(), "buildings starts unseeded until zoomed in");
        declare(&mut layer, &View::default(), &replay_recording::schema::schema().unwrap());
        let declared = layer.declared_now();
        assert!(declared.columns.is_some());
        let mut work = Work {
            model,
            mirrors: Box::default(),
            vision: None,
            scene: None,
            unchecked_install: false,
        };
        work.take(
            Some(declared),
            Vec::new(),
            Some(Seeing::Seen {
                state: (Some(1), true, 1),
                refused: None,
                whole: true,
                bytes: vec![(1, Some(255))],
                moved: Vec::new(),
            }),
            None,
            None,
        );
        assert!(!work.model.fog_seen.is_empty(), "ensure_seeded populates fog_seen before storing vision");
        assert_eq!(work.vision.as_ref().and_then(|v| v.byte(1)), Some(255));
    }
}
