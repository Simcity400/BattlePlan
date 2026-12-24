use std::sync::{Arc, LazyLock};
use std::time::Duration;

use app_capture::capture::{PollMode, ReadbackPoll, ReadbackSlot, RenderTarget};
use app_shell::art::{Art, Done, Loader, Set};
use app_shell::dashboard::{Export, Settled};
use app_shell::headless::draw::{DrawLayout, DrawPasses, DrawTarget, Layer as Draw, draw_and_submit_readback};
use dashboard_base::flags::{Image, Unavailable};
use dashboard_base::world::country_flags::FlagPlace;
use dashboard_engine::live::{At, LineId, Revision};
use dashboard_engine::{Answer, Question, Refusal, Rejected, Reply, Standing, TimeBind};
use dataset::art::EquipmentIcon;
use dataset::{State, catalogue};
use scene_marks::Rect;
use scene_render::{BackdropSpec, GlassTier, Renderer, RendererOptions};
use scene_style::{ColourRole, FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use video_plan::readiness::{Failed, Missing, Readiness, Wait};
use video_plan::frame_plan::{
    Absence, EffectiveTimeMode, HourWindow, MotionIntent, ParticipantAbsence, ParticipantSample, ParticipantState, PlacementKey, PlannedFrame, PlannedParticipant, TrackId, ViewWindowPolicy, VirtualTime,
};
use video_export::schedule::{FrameKind, ScheduledFrame};
use video_export::{FrameKey, FrameKeyKind, Work};
use views::{Family, Options, Program, Read, Side, View};
use widget_core::model::{Cell, Column, RowKey, Table, Valid};
use widget_core::{Fixed, Format, Reason, TextValue, Value};

const SIZE: [u32; 2] = [320, 200];
const FAILING_HOUR: i32 = 31;
const FAILED: &str = "the meter cannot be drawn at this hour";
const FLAG: &str = "flag-chain/1/AAA";
const JOB: u64 = 7;
const GENERATION: u64 = 3;
const LINE: LineId = LineId(2);

fn sided(_: &Options, state: &State, _: &dataset::rows::Population, beside: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_card::meter::MeterModel>, views::Blocked> {
    if hour == FAILING_HOUR {
        return Err(views::not_built(FAILED));
    }
    let labels = match beside.of(&dataset::countries::COUNTRIES) {
        Some(Side::Read(labels)) => labels.table.len() as i64,
        _ => 0,
    };
    let table = &state.table;
    let column = table.column("battalions").ok_or_else(|| views::not_recorded("no battalions column"))?;
    let mut b = widget_card::meter::MeterBuilder::new(hour, "Battalions", Format::Integer);
    for i in 0..table.len() {
        let key = table.rows()[i].key.as_str().to_owned();
        let value = table.cell(i, column).value().cloned().ok_or_else(|| views::not_recorded("no battalions value"))?;
        b.meter(&key, widget_card::meter::Who::named(&key).art(widget_core::Art::new(FLAG, "AAA")), value, Value::known(Fixed::from(100 + labels)));
    }
    b.build().map_err(views::not_built)
}

static SIDED: LazyLock<View> = LazyLock::new(|| View {
    kind: "export-test",
    view: "sided",
    title: "Sided meter",
    label: "Meter",
    family: Family::Meter,
    reads: Vec::leak(vec![Read { dataset: &catalogue::ARMY, params: &[] }, Read { dataset: &dataset::countries::COUNTRIES, params: &[] }]),
    options: &[],
    program: Program::Meter(sided),
    choose: None,
});

static PLAIN: LazyLock<View> = LazyLock::new(|| View { view: "plain", title: "Plain meter", reads: Vec::leak(vec![Read { dataset: &catalogue::FACTORIES, params: &[] }]), ..*SIDED });

fn named(tag: &str) -> Cell {
    Cell::Text(TextValue::from_option(Some(tag), Reason::new("no name").unwrap()))
}

fn army(hour: i32) -> Arc<State> {
    let mut table = Table::new(vec![Column::new("name", "name"), Column::new("battalions", "Battalions")]);
    for (i, tag) in ["AAA", "BBB"].into_iter().enumerate() {
        table.push(RowKey::from(tag), vec![named(tag), Cell::Value(Value::known(Fixed::from(i64::from(hour) * 2 + i as i64 * 7)))]).unwrap();
    }
    Arc::new(State::new(table))
}

fn labels() -> Arc<State> {
    let mut table = Table::new(vec![Column::new("name", "name")]);
    for tag in ["AAA", "BBB", "CCC"] {
        table.push(RowKey::from(tag), vec![named(tag)]).unwrap();
    }
    Arc::new(State::new(table))
}

fn revision() -> Revision {
    Revision { number: 4, length: 9_000, root: [5; 16] }
}

fn reply(question: &Question) -> Reply {
    let state = if question.instance.descriptor.name == catalogue::ARMY.name { army(question.at.hour) } else { labels() };
    Reply::Table(Ok(Answer { at: question.at, generation: GENERATION, standing: Standing::Complete, sampled: None, frontier: None, state }))
}

fn participant(placement: u64, hour: i32, next: Option<i32>, fraction: f64) -> PlannedParticipant {
    let sample = ParticipantSample {
        sample: playback_clock::Sample { branch: LINE.0, position: f64::from(hour) + fraction, playing: true, hours_per_second: 1.0, generation: 0 },
        source_hour: hour,
        requested_fraction: fraction,
        requested_fraction_bits: fraction.to_bits(),
        pose_fraction: fraction,
        window: HourWindow { first: hour, last: hour },
        next_pose_hour: next,
        generation: 0,
        stretch_index: Some(0),
        motion: MotionIntent { playing: true, reset_continuity: false, hours_per_second: 1.0, reduced_motion: false },
        crossed_gap: None,
    };
    PlannedParticipant { placement: PlacementKey(placement), track: TrackId(1), revision: revision(), line: LINE, policy: ViewWindowPolicy::Moment, effective_mode: EffectiveTimeMode::Follow, state: ParticipantState::Ready(sample) }
}

fn gap(placement: u64, hour: i32) -> PlannedParticipant {
    PlannedParticipant { state: ParticipantState::Absent(ParticipantAbsence { source_hour: hour, absence: Absence::Gap { first: 13, last: 13 } }), ..participant(placement, hour, None, 0.0) }
}

fn frame(index: u64, hour: i32, fraction: f64, participants: Vec<PlannedParticipant>) -> PlannedFrame {
    PlannedFrame {
        key: FrameKey::new(Work { job: JOB, generation: GENERATION }, index, FrameKeyKind::Recorded, Some(hour), fraction),
        scheduled: ScheduledFrame { frame_index: index, kind: FrameKind::Recorded { hour, fraction, reset_continuity: false, cut_banner: None }, presentation_time: index as f64 / 30.0, audio_frames: 0 },
        virtual_time: VirtualTime { elapsed_seconds: index as f64 / 30.0, dt_seconds: 1.0 / 30.0 },
        is_still: false,
        audio_active: false,
        participants,
    }
}

struct Stub;

fn none(what: &str) -> Result<Image, Unavailable> {
    Err(Unavailable::new(format!("no {what} in this test")))
}

impl Loader for Stub {
    fn flag(&self, handle: &str, _: scene_marks::ArtSize) -> Result<Image, Unavailable> {
        Ok(Image { name: handle.to_owned(), width: 2, height: 2, rgba: [200, 30, 40, 255].repeat(4), fallback: None })
    }
    fn equipment(&self, _: EquipmentIcon<'_>, _: u32) -> Result<Image, Unavailable> {
        none("equipment")
    }
    fn unit(&self, _: &str, _: u32) -> Result<Image, Unavailable> {
        none("units")
    }
    fn sprite(&self, _: &str, _: u32, _: u32) -> Result<Image, Unavailable> {
        none("sprites")
    }
    fn first_sprite(&self, _: &[&str], _: u32) -> Result<Image, Unavailable> {
        none("sprites")
    }
    fn portrait(&self, _: u32, _: &str, _: u32) -> Result<Image, Unavailable> {
        none("portraits")
    }
    fn resource(&self, _: &str, _: u32, _: u32) -> Result<Image, Unavailable> {
        none("resources")
    }
    fn text_icon(&self, _: &str, _: u32) -> Result<Image, Unavailable> {
        none("text icons")
    }
    fn template(&self, _: u16, _: Option<&str>, _: u32) -> Result<Image, Unavailable> {
        none("templates")
    }
    fn shield(&self, _: &str, _: FlagPlace, _: i8) -> Result<Image, Unavailable> {
        none("shields")
    }
}

struct Rig {
    gpu: app_shell::shell::Gpu,
    tokens: Tokens,
    styles: FamilyStyles,
    text: Arc<TextSystem>,
    art: Art,
    renderer: Renderer,
    export: Export,
    accepted: Vec<Settled>,
}

impl Rig {
    fn new(keys: &[(u64, &'static View)]) -> Self {
        let gpu = app_shell::shell::Gpu::new(&viewer::embed::instance(), None, None).expect("offscreen graphics device");
        let text = Arc::new(TextSystem::bundled_only());
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let mut renderer = Renderer::new(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text)).expect("scene renderer");
        renderer.set_backdrop(BackdropSpec::ambient(&tokens.backdrop(), tokens.glass_saturation));
        renderer.set_faces(&tokens.lens);
        renderer.set_tier(GlassTier::Full);
        let width = SIZE[0] as f32 / keys.len() as f32;
        let placements = keys
            .iter()
            .enumerate()
            .map(|(at, (key, view))| dashboard_engine::Placement { key: *key, view, options: view.options(Vec::new()).unwrap(), rect: Rect::new(at as f32 * width, 0.0, (at + 1) as f32 * width, SIZE[1] as f32) })
            .collect();
        let times = vec![TimeBind::Follow; keys.len()];
        let presentations = vec![dashboard_engine::Presentation::default(); keys.len()];
        let export = Export::new(placements, times, presentations, timeline::Span::new(0, 100).unwrap(), &mut renderer).expect("the export page builds");
        let mut art = Art::default();
        let root = std::env::temp_dir().join(format!("bp-export-dashboard-{}", std::process::id()));
        art.show(Some(Set { recording: Some(root.join("recording.battleplan")), game: Some(root.join("game")), user: Some(root.join("user")) }));
        let token = art.token();
        art.reply(Done::Read { token, result: Ok(Arc::new(Stub)), cpu_ns: 0 }, &mut renderer, gpu.queue());
        Rig { styles: FamilyStyles::at(Scale::ONE), gpu, tokens, text, art, renderer, export, accepted: Vec::new() }
    }

    fn ready(&mut self, key: &FrameKey) -> Readiness<()> {
        let cx = widget_core::Ctx::new(&self.tokens, &self.styles, &*self.text, 1).with_art(&self.art);
        match self.export.ready(key, &cx, &mut self.renderer) {
            Readiness::Ready(settled) => {
                assert_eq!(settled.key, *key, "the settled picture carries the frame's key");
                self.accepted.push(settled);
                Readiness::Ready(())
            }
            Readiness::Waiting(waiting) => Readiness::Waiting(waiting),
            Readiness::Failed(failed) => Readiness::Failed(failed),
            Readiness::Cancelled => Readiness::Cancelled,
        }
    }

    fn ask_art(&mut self) -> Vec<(Arc<str>, scene_marks::ArtSize)> {
        let wanted = self.export.wanted_art();
        self.art.wanted(wanted)
    }

    fn release_art(&mut self, handles: Vec<(Arc<str>, scene_marks::ArtSize)>) {
        for (handle, size) in handles {
            let result = app_shell::art::dispatch(&Stub, &handle, size);
            let token = self.art.token();
            self.art.reply(Done::Loaded { token, handle, size, result, cpu_ns: 0 }, &mut self.renderer, self.gpu.queue());
        }
    }

    fn pixels(&mut self, key: FrameKey) -> Vec<u8> {
        let target = RenderTarget::new(self.gpu.device(), SIZE, self.gpu.format, wgpu::TextureUsages::empty()).expect("target");
        let mut slot = ReadbackSlot::for_rgba8(self.gpu.device(), SIZE, Arc::new(|| {})).expect("readback slot");
        let layout = DrawLayout::screen(SIZE, 1.0).expect("layout");
        draw_and_submit_readback(
            self.gpu.device(),
            self.gpu.queue(),
            &DrawTarget { texture: target.texture(), layout, frame: key },
            DrawPasses { canvas_clear: Some(self.tokens.colour(ColourRole::SurfaceCanvas)), renderers: vec![&mut self.renderer], layers: vec![Draw::Scene { renderer: 0, backdrop: true, only: None, clip: None }] },
            &mut slot,
        )
        .expect("draw and submit");
        for _ in 0..12 {
            match slot.poll_shot(self.gpu.device(), PollMode::Finite(Duration::from_secs(10))).expect("poll shot") {
                ReadbackPoll::Ready(shot) => {
                    assert_eq!(shot.frame, key, "the readback is the accepted frame's");
                    return shot.shot.rgba;
                }
                ReadbackPoll::Pending { .. } => continue,
                other => panic!("expected the shot, got {other:?}"),
            }
        }
        panic!("the readback did not complete");
    }
}

fn waits(readiness: &Readiness<()>) -> Vec<Wait> {
    match readiness {
        Readiness::Waiting(waiting) => waiting.iter().map(|w| w.on.clone()).collect(),
        other => panic!("expected the frame to wait, got {other:?}"),
    }
}

#[test]
fn a_held_side_next_pose_or_art_accepts_zero_frames_and_exact_results_accept_hours_10_and_10_5() {
    app_shell::install();
    let mut rig = Rig::new(&[(1, &*SIDED)]);
    let ten = frame(0, 10, 0.0, vec![participant(1, 10, None, 0.0)]);
    let questions = rig.export.begin(&ten);
    let at = |hour: i32| At { revision: revision(), line: LINE, hour };
    assert_eq!(questions.iter().map(|q| (q.instance.descriptor.name, q.at)).collect::<Vec<_>>(), [(catalogue::ARMY.name, at(10)), (dataset::countries::COUNTRIES.name, at(10))], "the widget and its side are each asked at the participant's full At");
    let (main, side) = (&questions[0], &questions[1]);
    assert_eq!(waits(&rig.ready(&ten.key)), [Wait::Answer { hour: 10 }], "nothing answered: the frame waits on the widget's answer");
    rig.export.answer(main, reply(main)).expect("the exact answer is taken");
    for _ in 0..3 {
        assert_eq!(waits(&rig.ready(&ten.key)), [Wait::Side { hour: 10 }], "a held side keeps the frame waiting, however often it is asked");
    }
    rig.export.answer(side, reply(side)).expect("the side's exact answer is taken");
    assert_eq!(waits(&rig.ready(&ten.key)), [Wait::Art(Arc::from(FLAG))], "the picture is drawn, but its art is not settled");
    let asked = rig.ask_art();
    assert_eq!(asked.iter().map(|(handle, _)| Arc::clone(handle)).collect::<Vec<_>>(), [Arc::<str>::from(FLAG)]);
    assert_eq!(waits(&rig.ready(&ten.key)), [Wait::Art(Arc::from(FLAG))], "art asked but held keeps the frame waiting");
    assert!(rig.accepted.is_empty(), "zero frames are accepted while anything is outstanding");
    rig.release_art(asked);
    assert_eq!(rig.ready(&ten.key), Readiness::Ready(()), "every answer, projection and art for hour 10 has arrived");

    let half = frame(1, 10, 0.5, vec![participant(1, 10, Some(11), 0.5)]);
    let questions = rig.export.begin(&half);
    assert_eq!(questions.iter().map(|q| (q.instance.descriptor.name, q.at)).collect::<Vec<_>>(), [(catalogue::ARMY.name, at(11)), (dataset::countries::COUNTRIES.name, at(11))], "hour 10 is held from the last frame; only the next pose's hour is asked");
    assert_eq!(waits(&rig.ready(&half.key)), [Wait::Answer { hour: 11 }], "the next pose's answer is held");
    rig.export.answer(&questions[0], reply(&questions[0])).unwrap();
    assert_eq!(waits(&rig.ready(&half.key)), [Wait::Side { hour: 11 }], "the next pose's side is held");
    assert_eq!(rig.accepted.len(), 1, "no frame at 10.5 is accepted while its next pose is outstanding");
    rig.export.answer(&questions[1], reply(&questions[1])).unwrap();
    assert_eq!(rig.ready(&half.key), Readiness::Ready(()), "both poses and both sides are exact");
    assert_eq!(rig.accepted.iter().map(|settled| (settled.key.axis_hour, settled.key.fraction())).collect::<Vec<_>>(), [(Some(10), 0.0), (Some(10), 0.5)]);
    assert_eq!(rig.ready(&ten.key), Readiness::Failed(vec![Failed { placement: None, name: app_shell::dashboard::ANOTHER_FRAME.to_owned() }]), "readiness is only ever given for the frame begun");
}

#[test]
fn a_wrong_revision_line_or_generation_and_a_failed_next_projection_are_rejected() {
    app_shell::install();
    let mut rig = Rig::new(&[(1, &*SIDED)]);
    let ten = frame(0, 10, 0.0, vec![participant(1, 10, None, 0.0)]);
    let questions = rig.export.begin(&ten);
    let main = &questions[0];
    let answered = |at: At, generation: u64| Reply::Table(Ok(Answer { at, generation, standing: Standing::Complete, sampled: None, frontier: None, state: army(10) }));
    let other_revision = At { revision: Revision { number: 5, ..revision() }, ..main.at };
    let other_line = At { line: LineId(9), ..main.at };
    assert_eq!(rig.export.answer(main, answered(other_revision, GENERATION)), Err(Rejected::Another { asked: main.at, answered: other_revision }));
    assert_eq!(rig.export.answer(main, answered(other_line, GENERATION)), Err(Rejected::Another { asked: main.at, answered: other_line }));
    assert_eq!(rig.export.answer(main, answered(main.at, GENERATION + 1)), Err(Rejected::Generation { asked: GENERATION, answered: GENERATION + 1 }));
    assert_eq!(rig.export.answer(main, Reply::Table(Err(Refusal::Late))), Err(Rejected::Late), "a late reply is not an answer");
    assert_eq!(rig.export.answer(main, Reply::Table(Err(Refusal::Superseded))), Err(Rejected::Superseded), "a reply from a revision the recorder rewrote is not an answer");
    let stranger = Question { at: At { hour: 11, ..main.at }, ..main.clone() };
    assert_eq!(rig.export.answer(&stranger, reply(&stranger)), Err(Rejected::NotAsked), "a reply to a question this frame never asked is refused");
    assert_eq!(waits(&rig.ready(&ten.key)), [Wait::Answer { hour: 10 }], "every rejected reply leaves the frame waiting");
    assert!(rig.accepted.is_empty());

    let failing = frame(1, FAILING_HOUR - 1, 0.5, vec![participant(1, FAILING_HOUR - 1, Some(FAILING_HOUR), 0.5)]);
    for question in rig.export.begin(&failing) {
        rig.export.answer(&question, reply(&question)).unwrap();
    }
    let _ = rig.ready(&failing.key);
    let asked = rig.ask_art();
    rig.release_art(asked);
    assert_eq!(rig.ready(&failing.key), Readiness::Failed(vec![Failed { placement: Some(PlacementKey(1)), name: FAILED.to_owned() }]), "a next pose whose projection fails is surfaced by name, never drawn as a still");
    assert!(rig.accepted.is_empty(), "a failed frame is not accepted");
}

struct Run {
    pixels: Vec<Vec<u8>>,
    missing: Vec<Vec<Missing>>,
    bodies: Vec<Option<widget_core::Body>>,
}

fn run(reversed: bool) -> Run {
    let mut rig = Rig::new(&[(1, &*SIDED), (2, &*PLAIN)]);
    let mut out = Run { pixels: Vec::new(), missing: Vec::new(), bodies: Vec::new() };
    for planned in [frame(0, 10, 0.0, vec![participant(1, 10, None, 0.0), gap(2, 13)]), frame(1, 10, 0.5, vec![participant(1, 10, Some(11), 0.5), gap(2, 13)])] {
        let mut questions = rig.export.begin(&planned);
        if reversed {
            questions.reverse();
        }
        for question in &questions {
            assert!(!rig.ready(&planned.key).is_ready(), "frame {}: nothing is accepted before every answer", planned.key.frame_index);
            rig.export.answer(question, reply(question)).unwrap();
        }
        let _ = rig.ready(&planned.key);
        let asked = rig.ask_art();
        rig.release_art(asked);
        assert_eq!(rig.ready(&planned.key), Readiness::Ready(()), "frame {} settles", planned.key.frame_index);
        assert!(rig.export.questions().is_empty(), "a settled frame asks nothing more");
        out.pixels.push(rig.pixels(planned.key));
        out.missing.push(rig.accepted.last().unwrap().missing.clone());
        out.bodies.push(rig.export.body(2).cloned());
    }
    out
}

#[test]
fn settled_pixels_and_named_missing_states_are_equal_across_two_runs() {
    app_shell::install();
    let (first, second) = (run(false), run(true));
    let gap = Missing { placement: PlacementKey(2), hour: 13, absence: Absence::Gap { first: 13, last: 13 } };
    assert_eq!(first.missing, [vec![gap], vec![gap]], "the gap is recorded for its participant and hour in every frame");
    let recording_gap = widget_core::Body::NotRecorded { reason: None, span: Some(widget_core::body::Span { first: 13, last: 13 }) };
    assert_eq!(first.bodies, [Some(recording_gap.clone()), Some(recording_gap)], "the absent widget reads Recording gap with its dates and no reason");
    assert_eq!((&first.missing, &first.bodies), (&second.missing, &second.bodies));
    assert_ne!(first.pixels[0], first.pixels[1], "hour 10.5 is drawn between its two poses, not as hour 10");
    for (at, (a, b)) in first.pixels.iter().zip(&second.pixels).enumerate() {
        let differing = a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count();
        assert_eq!(differing, 0, "frame {at}: settled pixels are equal across two runs in different answer orders");
    }
}
