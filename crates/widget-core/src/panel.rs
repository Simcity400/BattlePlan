use scene_marks::{Fades, Node, Patch, Point, Rect, Scene};

use crate::body::{Body, Subject};
use crate::ctx::Ctx;
use crate::family::{Button, Family, Input, Intent, Mods, Nav};
use crate::frame::{self, FrameContent, FrameControl, FrameLayout};
use crate::out::{Out, Picture, Target};
use crate::pose::{Clock, Pose};
use crate::states;
use crate::tooltip::Tooltip;

pub struct Panel<F: Family> {
    pub frame: FrameContent,
    pub body: Body,
    pub subject: Subject,
    pub size: (f32, f32),
    model: Option<F::Model>,
    next: Option<F::Model>,
    state: F::State,
    scene: Scene,
    pose: Pose,
    picture: Picture<F::Target>,
    frame_layout: Option<FrameLayout>,
    layout: Option<F::Layout>,
    hover: Option<FrameControl>,
    pressed: Option<Target<F::Target>>,
    dirty: bool,
}

impl<F: Family> Panel<F> {
    pub fn new(frame: FrameContent, subject: Subject, size: (f32, f32)) -> Self {
        Self {
            frame,
            body: Body::Loading { label: crate::body::LoadingLabel::Loading, label_shown: false },
            subject,
            size,
            model: None,
            next: None,
            state: F::State::default(),
            scene: Scene::new(),
            pose: Pose::new(),
            picture: Picture::default(),
            frame_layout: None,
            layout: None,
            hover: None,
            pressed: None,
            dirty: true,
        }
    }

    pub fn set_model(&mut self, model: F::Model, next: Option<F::Model>) {
        self.model = Some(model);
        self.next = next;
        self.dirty = true;
    }

    pub fn set_body(&mut self, body: Body) {
        if self.body != body {
            self.body = body;
            self.dirty = true;
        }
    }

    pub fn set_frame(&mut self, frame: FrameContent) {
        if self.frame != frame {
            self.frame = frame;
            self.dirty = true;
        }
    }

    pub fn resize(&mut self, size: (f32, f32)) {
        if self.size != size {
            self.size = size;
            self.dirty = true;
        }
    }

    pub fn model(&self) -> Option<&F::Model> {
        self.model.as_ref()
    }

    pub fn state(&self) -> &F::State {
        &self.state
    }

    pub fn layout(&self) -> Option<&F::Layout> {
        self.layout.as_ref()
    }

    pub fn picture(&self) -> &Picture<F::Target> {
        &self.picture
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn rebuild(&mut self, cx: &Ctx<'_>, fades: Fades) -> bool {
        if !self.dirty {
            return false;
        }
        self.dirty = false;
        let mut out: Out<F::Target> = Out::new().holding(self.scene.held());
        let loading = Body::Loading { label: crate::body::LoadingLabel::Loading, label_shown: false };
        let body = if self.model.is_none() && self.body.shows_picture() { &loading } else { &self.body };
        let shows = body.shows_picture();
        let fl = frame::layout(&self.frame, self.size.0, self.size.1, shows, cx);
        frame::marks(&self.frame, &fl, self.hover, cx, &mut out);
        out.begin_body(states::opacity(body, cx));
        match (&self.model, shows) {
            (Some(model), true) => {
                let layout = F::layout(model, self.next.as_ref(), &self.state, fl.body, cx);
                F::marks(model, &layout, &self.state, cx, &mut out);
                self.layout = Some(layout);
            }
            _ => {
                let text = body.text(&self.subject);
                states::marks(body, &text, F::SKELETON, fl.body, cx, &mut out);
                self.layout = None;
            }
        }
        self.frame_layout = Some(fl);
        let (build, picture) = out.finish();
        self.scene.reconcile(build, fades);
        self.picture = picture;
        true
    }

    pub fn pose(&mut self, cx: &Ctx<'_>, clock: &Clock) {
        self.scene.advance(clock.dt);
        self.pose.apply(&self.picture, clock, cx.tokens, &mut self.scene);
    }

    pub fn patch(&mut self) -> Patch {
        self.scene.patch()
    }

    pub fn semantics(&self) -> Vec<Node> {
        self.scene.semantics()
    }

    pub fn over(&self, at: Point) -> Option<Target<F::Target>> {
        self.scene.hit(at).and_then(|k| self.picture.target(k))
    }

    pub fn tooltip(&self) -> Option<Tooltip> {
        let (model, layout) = (self.model.as_ref()?, self.layout.as_ref()?);
        F::tooltip(model, layout, &F::pointed(&self.state, layout)?)
    }

    fn body_input(&mut self, cx: &Ctx<'_>, input: Input<F::Target>) -> Vec<Intent> {
        let (Some(model), Some(layout)) = (self.model.as_ref(), self.layout.as_ref()) else { return Vec::new() };
        let (state, intents) = F::reduce(model, layout, &self.state, &input, cx);
        if state != self.state {
            self.state = state;
            self.dirty = true;
        }
        intents
    }

    fn set_hover(&mut self, hover: Option<FrameControl>) {
        if self.hover != hover {
            self.hover = hover;
            self.dirty = true;
        }
    }

    pub fn pointer_move(&mut self, cx: &Ctx<'_>, at: Point) -> Vec<Intent> {
        let over = self.over(at);
        self.set_hover(match &over {
            Some(Target::Frame(c)) => Some(*c),
            _ => None,
        });
        let body = match over {
            Some(Target::Body(t)) => Some(t),
            _ => None,
        };
        self.body_input(cx, Input::Move { at, over: body })
    }

    pub fn pointer_leave(&mut self, cx: &Ctx<'_>) -> Vec<Intent> {
        self.set_hover(None);
        self.pressed = None;
        self.body_input(cx, Input::Leave)
    }

    pub fn press(&mut self, cx: &Ctx<'_>, at: Point, button: Button) -> Vec<Intent> {
        let over = self.over(at);
        self.pressed = over.clone().filter(|_| button == Button::Primary);
        match over {
            Some(Target::Body(t)) => self.body_input(cx, Input::Press { at, over: Some(t), button }),
            Some(_) => Vec::new(),
            None => self.body_input(cx, Input::Press { at, over: None, button }),
        }
    }

    pub fn release(&mut self, cx: &Ctx<'_>, at: Point, button: Button) -> Vec<Intent> {
        let over = self.over(at);
        let pressed = self.pressed.take().filter(|_| button == Button::Primary);
        match over {
            Some(Target::Frame(c)) if pressed == Some(Target::Frame(c)) => vec![match c {
                FrameControl::View(i) => Intent::SetView(i),
                other => Intent::Control(other),
            }],
            Some(Target::Action(a)) if pressed == Some(Target::Action(a.clone())) => vec![Intent::State(a)],
            Some(Target::Body(t)) => self.body_input(cx, Input::Release { at, over: Some(t), button }),
            _ => self.body_input(cx, Input::Release { at, over: None, button }),
        }
    }

    pub fn wheel(&mut self, cx: &Ctx<'_>, at: Point, delta: Point) -> Vec<Intent> {
        self.body_input(cx, Input::Wheel { at, delta })
    }

    pub fn key(&mut self, cx: &Ctx<'_>, nav: Nav, mods: Mods, time_ms: u64) -> Vec<Intent> {
        self.body_input(cx, Input::Key { nav, mods, time_ms })
    }

    pub fn focus(&mut self, cx: &Ctx<'_>, on: bool) -> Vec<Intent> {
        if !on {
            self.pressed = None;
        }
        self.body_input(cx, Input::Focus { on })
    }

    pub fn body_rect(&self) -> Option<Rect> {
        self.frame_layout.as_ref().map(|l| l.body)
    }
}
