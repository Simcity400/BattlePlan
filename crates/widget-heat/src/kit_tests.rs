use scene_marks::{Fades, Patch, Rect, Scene};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::testing::MonoMeasure;
use widget_core::value::{Bound, Reason};
use widget_core::{Clock, Ctx, Family, Fixed, Out, Picture, Pose, Value};

pub struct Kit {
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub text: MonoMeasure,
}

impl Kit {
    pub fn new() -> Self {
        Self::of(Mode::Dark)
    }

    pub fn of(mode: Mode) -> Self {
        Kit { tokens: Tokens::resolve(Theme::built_in(mode), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    pub fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

pub fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

pub fn reason(r: &str) -> Reason {
    Reason::new(r).unwrap()
}

pub fn partial(v: i64) -> Value {
    Value::partial(Fixed::integer(i128::from(v)), reason("2 days unread"), Bound::Partial)
}

pub fn at_least(v: i64) -> Value {
    Value::partial(Fixed::integer(i128::from(v)), reason("Some regions unread"), Bound::AtLeast)
}

pub fn unread() -> Value {
    Value::NotRecorded(reason("Not recorded here"))
}

pub struct Drawn<F: Family> {
    pub layout: F::Layout,
    pub scene: Scene,
    pub picture: Picture<F::Target>,
    pub patch: Patch,
}

pub fn draw<F: Family>(kit: &Kit, model: &F::Model, next: Option<&F::Model>, state: &F::State, body: Rect) -> Drawn<F> {
    let cx = kit.cx();
    let layout = F::layout(model, next, state, body, &cx);
    let mut out = Out::new();
    out.moving(widget_core::Moving { key: scene_marks::Key::of("body"), x: 0.0, y: 0.0, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
    F::marks(model, &layout, state, &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let patch = scene.patch();
    Drawn { layout, scene, picture, patch }
}

pub fn records(scene: &Scene) -> Vec<u32> {
    widget_core::testing::draw_words(scene.draw_list(), true)
}
