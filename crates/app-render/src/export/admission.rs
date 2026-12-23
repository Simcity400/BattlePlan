use app_capture::capture::{check_admission_with_fallback, estimate_export, estimate_holding, AdmissionDecision, ExportMedia, EXPORT_HEADROOM_BYTES, EXPORT_MEMORY_BUDGET_BYTES, FRAMES_IN_FLIGHT};
use dashboard_core::protocol::MapGraphics;
use video_export::loops::Lanes;
use video_export::{Backend, BackendChoice};

pub(crate) const SMALLER_SHORT_SIDES: [u32; 3] = [1440, 1080, 720];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Picture,
    Loop,
    Video(BackendChoice),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub size: [u32; 2],
    pub asked: Asked,
    pub renderers: u64,
    pub maps: Vec<[u32; 2]>,
    pub graphics: MapGraphics,
    pub sizes: Vec<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admitted {
    pub frames_in_flight: u64,
    pub backend: Option<BackendChoice>,
    pub withheld: Vec<(Backend, String)>,
}

impl Ask {
    pub fn at(&self, size: [u32; 2]) -> Self {
        Ask { size, maps: self.maps.iter().map(|map| scaled(*map, self.size, size)).collect(), ..self.clone() }
    }

    fn media(&self) -> Vec<ExportMedia> {
        match self.asked {
            Asked::Picture => vec![ExportMedia::Picture],
            Asked::Loop => vec![ExportMedia::Loop],
            Asked::Video(choice) => video_export::candidates(choice).into_iter().map(ExportMedia::Video).collect(),
        }
    }

    fn map_bytes(&self, size: [u32; 2]) -> u64 {
        let graphics = super::map::graphics(size, self.graphics);
        self.maps.iter().map(|map| viewer::embed::map_target_bytes(scaled(*map, self.size, size), graphics.full_resolution, graphics.samples)).sum()
    }

    fn decide(&self, media: ExportMedia, frames_in_flight: u64) -> AdmissionDecision {
        let estimate = |size| estimate_holding(size, media, (self.renderers, self.map_bytes(size)), frames_in_flight);
        check_admission_with_fallback(self.size, &self.sizes, EXPORT_MEMORY_BUDGET_BYTES, EXPORT_HEADROOM_BYTES, estimate)
    }
}

fn scaled(map: [u32; 2], from: [u32; 2], to: [u32; 2]) -> [u32; 2] {
    std::array::from_fn(|axis| (u64::from(map[axis]) * u64::from(to[axis]) / u64::from(from[axis].max(1))) as u32)
}

pub fn smaller(size: [u32; 2]) -> Vec<[u32; 2]> {
    let short = size[0].min(size[1]);
    SMALLER_SHORT_SIDES
        .iter()
        .filter(|&&side| side < short)
        .map(|&side| size.map(|edge| ((u64::from(edge) * u64::from(side) / u64::from(short)) as u32) & !1))
        .collect()
}

pub fn over(size: [u32; 2], media: ExportMedia, decision: &AdmissionDecision) -> Option<String> {
    let AdmissionDecision::Refused { required_bytes, budget_bytes, suggested_size, .. } = decision else { return None };
    let through = match media {
        ExportMedia::Video(backend) => format!(" through {}", backend.name()),
        ExportMedia::Picture | ExportMedia::Loop => String::new(),
    };
    let fits = match suggested_size {
        Some([width, height]) => format!("{width} × {height} fits"),
        None => "no smaller size fits".to_owned(),
    };
    let megabytes = |bytes: u64| (bytes as f64 / 1e6).round();
    Some(format!(
        "A {} × {} export{through} needs about {} of memory, over the export's budget of {}; {fits}",
        size[0],
        size[1],
        app_state::export::megabytes_label(megabytes(*required_bytes)),
        app_state::export::megabytes_label(megabytes(*budget_bytes)),
    ))
}

pub fn fits_two_encoders(ask: &Ask) -> bool {
    ask.media().into_iter().next().is_some_and(|media| {
        let two = estimate_export(ask.size, media, ask.renderers, ask.map_bytes(ask.size)).phases.iter().map(|phase| phase.simultaneous_total().saturating_add(phase.children_private_bytes).saturating_add(phase.host_scratch_bytes)).max();
        two.is_some_and(|bytes| bytes.saturating_add(EXPORT_HEADROOM_BYTES) <= EXPORT_MEMORY_BUDGET_BYTES)
    })
}

pub fn loop_share(ask: &Ask, held: impl Fn(Lanes) -> u64) -> (u64, Lanes) {
    let drawing = |frames| estimate_holding(ask.size, ExportMedia::Loop, (ask.renderers, ask.map_bytes(ask.size)), frames).limiting().map_or(0, |(_, bytes)| bytes);
    let slots = [FRAMES_IN_FLIGHT, 1].map(|frames| (frames, EXPORT_MEMORY_BUDGET_BYTES.saturating_sub(EXPORT_HEADROOM_BYTES).saturating_sub(drawing(frames))));
    let fitting = |lanes: Vec<Lanes>| slots.into_iter().find_map(|(frames, spare)| lanes.iter().find(|&&lanes| held(lanes) <= spare).map(|&lanes| (frames, lanes)));
    fitting(Lanes::apart(job_priority::usable_processors()).collect()).or_else(|| fitting(Lanes::in_place().collect())).unwrap_or((1, Lanes::SMALLEST))
}

pub fn admit(ask: &Ask) -> Result<Admitted, String> {
    let mut fitting = Vec::new();
    let mut refused = Vec::new();
    for media in ask.media() {
        let frames = [FRAMES_IN_FLIGHT, 1].into_iter().find(|&frames| matches!(ask.decide(media, frames), AdmissionDecision::Admitted { .. })).unwrap_or(1);
        match over(ask.size, media, &ask.decide(media, frames)) {
            None => fitting.push((media, frames)),
            Some(why) => refused.push((media, why)),
        }
    }
    let Some(frames_in_flight) = fitting.iter().map(|&(_, frames)| frames).min() else {
        return Err(refused.into_iter().next().map(|(_, why)| why).unwrap_or_default());
    };
    let withheld: Vec<(Backend, String)> = refused
        .into_iter()
        .filter_map(|(media, why)| match media {
            ExportMedia::Video(backend) => Some((backend, why)),
            ExportMedia::Picture | ExportMedia::Loop => None,
        })
        .collect();
    let backend = match fitting[0].0 {
        ExportMedia::Video(backend) if !withheld.is_empty() => Some(match backend {
            Backend::MediaFoundation => BackendChoice::MediaFoundation,
            Backend::Ffmpeg => BackendChoice::Ffmpeg,
        }),
        _ => None,
    };
    Ok(Admitted { frames_in_flight, backend, withheld })
}

pub fn fitting(ask: &Ask) -> [u32; 2] {
    let suggested = ask.media().into_iter().find_map(|media| match ask.decide(media, 1) {
        AdmissionDecision::Admitted { .. } => Some(ask.size),
        AdmissionDecision::Refused { suggested_size, .. } => suggested_size,
    });
    suggested.unwrap_or(ask.size)
}
