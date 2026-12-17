
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use viewer_gpu::camera::{Camera, Pose, motion::Floor};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CameraTarget {
    Place { center: [f32; 2], height: f32 },
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct ResolvedCamera {
    pub(crate) center: [f32; 2],
    pub(crate) height: f32,
}

#[derive(Debug)]
pub(crate) struct PendingCamera {
    pub(crate) target: CameraTarget,
    cancelled: Arc<AtomicBool>,
    reply: Option<mpsc::SyncSender<Result<ResolvedCamera, String>>>,
}

impl PendingCamera {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(crate) fn finish(mut self, result: Result<ResolvedCamera, String>) {
        if let Some(tx) = self.reply.take() {
            let _ = tx.send(result);
        }
    }
}

#[derive(Debug)]
struct QueuedCamera {
    id: u64,
    view: Option<String>,
    pending: PendingCamera,
}

#[derive(Debug, Deserialize, PartialEq)]
struct InputNumber(#[serde(deserialize_with = "crate::json_float")] f32);

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct CameraLine {
    #[serde(default)]
    view: Option<String>,
    #[serde(default)]
    center: Option<[InputNumber; 2]>,
    #[serde(default)]
    height: Option<InputNumber>,
    #[serde(default)]
    reset: bool,
}

impl CameraLine {
    fn into_command(self) -> Result<(Option<String>, CameraTarget), &'static str> {
        let target = if self.reset {
            if self.center.is_some() || self.height.is_some() {
                return Err("camera reset takes neither center nor height");
            }
            CameraTarget::Reset
        } else {
            let (Some(center), Some(InputNumber(height))) = (self.center, self.height) else {
                return Err("camera placement requires finite center and positive height");
            };
            if height <= 0.0 {
                return Err("camera placement requires finite center and positive height");
            }
            CameraTarget::Place { center: center.map(|value| value.0), height }
        };
        Ok((self.view, target))
    }
}

#[derive(Debug, Default)]
struct CameraQueue {
    next_id: u64,
    pending: Vec<QueuedCamera>,
}

impl CameraQueue {
    fn push(
        &mut self,
        view: Option<String>,
        target: CameraTarget,
        reply: Option<mpsc::SyncSender<Result<ResolvedCamera, String>>>,
    ) -> (u64, Arc<AtomicBool>) {
        self.next_id += 1;
        let id = self.next_id;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.pending.push(QueuedCamera {
            id,
            view,
            pending: PendingCamera {
                target,
                cancelled: Arc::clone(&cancelled),
                reply,
            },
        });
        (id, cancelled)
    }

    fn cancel(&mut self, id: u64) -> bool {
        let mut removed = false;
        let existing = std::mem::take(&mut self.pending);
        for command in existing {
            if command.id == id {
                command.pending.cancelled.store(true, Ordering::Release);
                removed = true;
            } else {
                self.pending.push(command);
            }
        }
        removed
    }

    fn take(&mut self, view: Option<&str>) -> Option<PendingCamera> {
        let mut chosen = None;
        let existing = std::mem::take(&mut self.pending);
        for command in existing {
            if command.pending.is_cancelled() {
                continue;
            }
            if command.view.as_deref() == view {
                chosen = Some(command.pending);
            } else {
                self.pending.push(command);
            }
        }
        chosen
    }
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(untagged)]
enum Line {
    Move { r#move: [InputNumber; 2] },
    Wheel { wheel: InputNumber },
    Button { button: String, at: [InputNumber; 2], pressed: bool },
    Key { key: String, pressed: bool },
    Modifiers { ctrl: bool, shift: bool, alt: bool },
    Camera { camera: CameraLine },
}

static PENDING: Mutex<Vec<Line>> = Mutex::new(Vec::new());
static PENDING_CAMERAS: Mutex<CameraQueue> = Mutex::new(CameraQueue {
    next_id: 0,
    pending: Vec::new(),
});
static WAKER: Mutex<Option<egui::Context>> = Mutex::new(None);
static ENABLED: OnceLock<bool> = OnceLock::new();
static ACTIVE: AtomicBool = AtomicBool::new(false);
static HELD: Mutex<egui::Modifiers> = Mutex::new(egui::Modifiers::NONE);

fn wake() {
    if let Some(ctx) = WAKER.lock().unwrap_or_else(|error| error.into_inner()).clone() {
        ctx.request_repaint();
    }
}

fn encode_camera_reply(result: Result<ResolvedCamera, String>) -> String {
    match result {
        Ok(resolved) => serde_json::to_string(&resolved)
            .unwrap_or_else(|_| r#"{"error":"failed to encode resolved camera"}"#.into()),
        Err(error) => serde_json::json!({ "error": error }).to_string(),
    }
}

fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        let Some(address) = std::env::var("BATTLEPLAN_E2E_INPUT").ok() else {
            return false;
        };
        let Ok(address) = address.parse::<SocketAddr>() else {
            eprintln!("BATTLEPLAN_E2E_INPUT {address}: not an address, ignored");
            return false;
        };
        if !address.ip().is_loopback() {
            eprintln!("BATTLEPLAN_E2E_INPUT {address}: not a loopback address, ignored");
            return false;
        }
        let Ok(listener) = TcpListener::bind(address) else {
            return false;
        };
        std::thread::Builder::new()
            .name("suite input".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut writer = stream.try_clone().ok();
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        match serde_json::from_str::<Line>(&line) {
                            Ok(Line::Camera { camera }) => {
                                let reply = match camera.into_command() {
                                    Ok((view, target)) => {
                                        let (tx, rx) = mpsc::sync_channel(1);
                                        let (id, cancelled) = PENDING_CAMERAS
                                            .lock()
                                            .unwrap_or_else(|error| error.into_inner())
                                            .push(view, target, Some(tx));
                                        wake();
                                        match rx.recv_timeout(Duration::from_secs(10)) {
                                            Ok(result) => result,
                                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                                cancelled.store(true, Ordering::Release);
                                                PENDING_CAMERAS
                                                    .lock()
                                                    .unwrap_or_else(|error| error.into_inner())
                                                    .cancel(id);
                                                Err("viewer did not apply camera command within 10 s".into())
                                            }
                                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                                Err("camera command was superseded or dropped before drawing".into())
                                            }
                                        }
                                    }
                                    Err(error) => {
                                        eprintln!("BATTLEPLAN_E2E_INPUT line refused: {error}");
                                        Err(error.into())
                                    }
                                };
                                if let Some(writer) = writer.as_mut() {
                                    let _ = writeln!(writer, "{}", encode_camera_reply(reply));
                                    let _ = writer.flush();
                                }
                            }
                            Ok(line) => {
                                PENDING.lock().unwrap_or_else(|error| error.into_inner()).push(line);
                                wake();
                            }
                            Err(error) => eprintln!("BATTLEPLAN_E2E_INPUT line refused: {error}"),
                        }
                    }
                }
            })
            .is_ok()
    })
}

pub(crate) fn apply(ctx: &egui::Context, input: &mut egui::RawInput) {
    if !enabled() {
        return;
    }
    *WAKER.lock().unwrap_or_else(|error| error.into_inner()) = Some(ctx.clone());
    let lines = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|error| error.into_inner()));
    if !lines.is_empty() {
        ACTIVE.store(true, Ordering::Relaxed);
    }
    let scale = ctx.pixels_per_point();
    let mut held = HELD.lock().unwrap_or_else(|error| error.into_inner());
    for line in lines {
        if let Line::Modifiers { ctrl, shift, alt } = line {
            *held = egui::Modifiers { alt, ctrl, shift, mac_cmd: false, command: ctrl };
            input.events.push(egui::Event::ModifiersChanged(*held));
            continue;
        }
        if let Some(event) = event(line, scale, *held) {
            input.events.push(event);
        }
    }
    drop(held);
    if ACTIVE.load(Ordering::Relaxed) {
        input.focused = true;
    }
}

pub(crate) fn take_camera(view: Option<&str>) -> Option<PendingCamera> {
    if ENABLED.get() != Some(&true) {
        return None;
    }
    PENDING_CAMERAS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take(view)
}

pub(crate) fn apply_camera(
    camera: &mut Camera,
    target: CameraTarget,
    viewport: [u32; 2],
    floor: Floor<'_>,
    east: Option<f32>,
) -> bool {
    match target {
        CameraTarget::Reset => {
            *camera = Camera::opening(camera.map, camera.defines, viewport, east);
            false
        }
        CameraTarget::Place { center, height } => {
            let width = camera.map.x();
            let x = if width > 0.0 {
                center[0].rem_euclid(width)
            } else {
                center[0]
            };
            let z = center[1].clamp(0.0, camera.map.y());
            let [low_limit, high_limit] = camera.defines.heights;
            camera.center = [x, z];
            camera.pose = Pose::Map;
            let initial_low = floor(x, z - camera.defines.tilt_lead).max(low_limit);
            camera.height = height.clamp(initial_low, high_limit.max(initial_low));
            camera.clamp_center(viewport);
            let eye = camera.eye();
            let low = floor(eye[0], eye[2]).max(low_limit);
            camera.height = camera.height.clamp(low, high_limit.max(low));
            camera.clamp_center(viewport);
            true
        }
    }
}

fn event(line: Line, scale: f32, modifiers: egui::Modifiers) -> Option<egui::Event> {
    let point = |[InputNumber(x), InputNumber(y)]: [InputNumber; 2]| egui::pos2(x / scale, y / scale);
    Some(match line {
        Line::Move { r#move } => egui::Event::PointerMoved(point(r#move)),
        Line::Wheel { wheel: InputNumber(wheel) } => egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, wheel),
            phase: egui::TouchPhase::Move,
            modifiers,
        },
        Line::Button { button, at, pressed } => egui::Event::PointerButton {
            pos: point(at),
            button: match button.as_str() {
                "primary" => egui::PointerButton::Primary,
                "middle" => egui::PointerButton::Middle,
                "secondary" => egui::PointerButton::Secondary,
                _ => return None,
            },
            pressed,
            modifiers,
        },
        Line::Key { key, pressed } => {
            let key = egui::Key::from_name(&key)?;
            egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }
        }
        Line::Modifiers { .. } | Line::Camera { .. } => return None,
    })
}
