use app_state::export::{ExportConfig, LoopFormat, Output, megabytes_label};
use video_export::schedule::ScheduleSummary;
use video_export::size_plan::{self, Ask, Level, LoopAsk, LoopPlan, Plan};

pub const TOO_LONG: &str = "Too Long";
pub const ESTIMATING: &str = "Estimating";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Need {
    pub h264: Option<f64>,
    pub webp: Option<f64>,
    pub gif: Option<f64>,
}

impl Need {
    pub fn of(&self, output: Output) -> Option<f64> {
        match output {
            Output::Picture => None,
            Output::Video => self.h264,
            Output::Loop(LoopFormat::Webp) => self.webp,
            Output::Loop(LoopFormat::Gif) => self.gif,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Estimate {
    Video { plan: Plan, limit: f64, audio_bps: f64 },
    Loop { plan: LoopPlan, limit: f64, format: LoopFormat, smallest: [u32; 2] },
}

pub fn quality(quality: app_state::export::Quality) -> video_export::Quality {
    match quality {
        app_state::export::Quality::Standard => video_export::Quality::Standard,
        app_state::export::Quality::High => video_export::Quality::High,
        app_state::export::Quality::Max => video_export::Quality::Maximum,
    }
}

pub fn shape(config: &ExportConfig) -> size_plan::Shape {
    match config.shape {
        app_state::export::Shape::View => size_plan::Shape::View([config.width, config.height]),
        app_state::export::Shape::Wide => size_plan::Shape::Wide,
        app_state::export::Shape::Tall => size_plan::Shape::Tall,
        app_state::export::Shape::Square => size_plan::Shape::Square,
    }
}

pub fn audio_bps(config: &ExportConfig) -> f64 {
    if config.audio { f64::from(video_export::DEFAULT_AUDIO_BITRATE) } else { 0.0 }
}

pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).floor() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

pub fn speed_for(seconds: f64, config: &ExportConfig, summary: &ScheduleSummary) -> Option<f64> {
    let looped = matches!(config.output, Output::Loop(_));
    let fps = if looped { config.loop_fps } else { config.fps.per_second() };
    let ping_pong = looped && config.seam == app_state::export::Seam::PingPong;
    let frames = seconds * f64::from(fps);
    if !frames.is_finite() || frames <= 0.0 || frames >= u64::MAX as f64 {
        return None;
    }
    let forward = if ping_pong {
        (frames / 2.0).round() as u64 + 1
    } else {
        frames.round() as u64
    };
    let speed = summary.speed_for_frames(forward, fps, config.skip_gaps, config.cut_card_seconds)?;
    Some(if ping_pong { speed / 2.0 } else { speed })
}

pub fn loop_frames(sources: u64, seam: app_state::export::Seam) -> u64 {
    match seam {
        app_state::export::Seam::StartEqualsEnd => sources,
        app_state::export::Seam::PingPong => sources.saturating_sub(1).saturating_mul(2).max(sources),
    }
}

pub fn loop_sizes(config: &ExportConfig) -> Vec<[u32; 2]> {
    if config.auto_size { shape(config).loop_sizes() } else { vec![[config.width, config.height]] }
}

pub fn probe_size(config: &ExportConfig) -> [u32; 2] {
    match config.output {
        Output::Loop(_) => loop_sizes(config).first().copied().unwrap_or([config.width, config.height]),
        Output::Video | Output::Picture => {
            let own = shape(config);
            own.size(size_plan::PROBE_SHORT).or_else(|| own.size(config.width.min(config.height))).unwrap_or([config.width, config.height])
        }
    }
}

pub fn probe_fps(config: &ExportConfig) -> u32 {
    match config.output {
        Output::Loop(_) => config.loop_fps,
        Output::Video | Output::Picture => size_plan::PROBE_FPS,
    }
}

fn format_of(format: LoopFormat) -> size_plan::LoopFormat {
    match format {
        LoopFormat::Gif => size_plan::LoopFormat::Gif,
        LoopFormat::Webp => size_plan::LoopFormat::Webp,
    }
}

pub fn estimate(config: &ExportConfig, seconds: f64, frames: u32, need: &Need) -> Option<Estimate> {
    let limit = config.size_limit?;
    let need_here = need.of(config.output)?;
    match config.output {
        Output::Picture => None,
        Output::Video => {
            let audio_bps = audio_bps(config);
            let ask = Ask {
                limit_mb: limit,
                seconds,
                audio_bps,
                quality: quality(config.quality),
                shape: shape(config),
                size: (!config.auto_size).then(|| config.width.min(config.height)),
                fps: (!config.auto_fps).then(|| config.fps.per_second()),
                need: need_here,
            };
            size_plan::video(&ask).map(|plan| Estimate::Video { plan, limit, audio_bps })
        }
        Output::Loop(format) => {
            let sizes = loop_sizes(config);
            let ask = LoopAsk { limit_mb: limit, frames, format: format_of(format), quality: quality(config.quality), sizes: sizes.clone(), need: need_here };
            size_plan::loop_plan(&ask).map(|plan| Estimate::Loop { plan, limit, format, smallest: sizes.last().copied().unwrap_or(plan.size) })
        }
    }
}

fn mbps(bps: f64) -> String {
    format!("{:.2} Mbps", bps / 1e6)
}

impl Estimate {
    pub fn size(&self) -> [u32; 2] {
        match self {
            Estimate::Video { plan, .. } => plan.size,
            Estimate::Loop { plan, .. } => plan.size,
        }
    }

    pub fn level(&self) -> Level {
        match self {
            Estimate::Video { plan, .. } => plan.level,
            Estimate::Loop { plan, .. } => plan.level,
        }
    }

    pub fn too_long(&self) -> bool {
        match self {
            Estimate::Video { plan, .. } => plan.too_long,
            Estimate::Loop { plan, .. } => plan.too_long,
        }
    }

    pub fn bytes(&self) -> f64 {
        match self {
            Estimate::Video { plan, .. } => plan.bytes,
            Estimate::Loop { plan, .. } => plan.bytes,
        }
    }

    pub fn step(&self) -> String {
        match self {
            Estimate::Video { plan, .. } => format!("{}p{}", plan.size[0].min(plan.size[1]), plan.fps),
            Estimate::Loop { plan, .. } => format!("{} × {}", plan.size[0], plan.size[1]),
        }
    }

    pub fn label(&self) -> String {
        if self.too_long() {
            return TOO_LONG.to_owned();
        }
        format!("{} · {} · {}", megabytes_label((self.bytes() / size_plan::MB * 10.0).round() / 10.0), self.step(), self.level().label())
    }

    pub fn hover(&self) -> String {
        match self {
            _ if self.too_long() => self.too_long_reason(),
            Estimate::Video { plan, audio_bps, .. } => {
                let audio = if *audio_bps > 0.0 { format!(" · Audio {}", mbps(*audio_bps)) } else { String::new() };
                format!("{} × {} · {} fps · Video {}{audio}", plan.size[0], plan.size[1], plan.fps, mbps(plan.video_bps))
            }
            Estimate::Loop { .. } => self.label(),
        }
    }

    pub fn too_long_reason(&self) -> String {
        match self {
            Estimate::Video { limit, audio_bps, .. } => format!("{} holds at most {} of this export", megabytes_label(*limit), clock(size_plan::at_most_seconds(*limit, *audio_bps))),
            Estimate::Loop { limit, format, smallest, .. } => {
                let format = match format {
                    LoopFormat::Gif => "GIF",
                    LoopFormat::Webp => "WebP",
                };
                format!("This loop is over {} as a {format} at {} × {}", megabytes_label(*limit), smallest[0], smallest[1])
            }
        }
    }

    pub fn wants_levers(&self) -> bool {
        self.too_long() || self.level() != Level::Good
    }

    fn rate(&self, config: &ExportConfig) -> (f64, [u32; 2], u32) {
        match self {
            Estimate::Video { plan, audio_bps, .. } => (*audio_bps, plan.size, plan.fps),
            Estimate::Loop { plan, .. } => (0.0, plan.size, config.loop_fps),
        }
    }

    pub fn good_seconds(&self, config: &ExportConfig, need: &Need) -> Option<f64> {
        let limit = config.size_limit?;
        let need = need.of(config.output)?;
        let (audio, size, fps) = self.rate(config);
        Some(size_plan::good_seconds(limit, need, size, fps, audio))
    }

    fn playing_seconds(&self, config: &ExportConfig, need: &Need) -> Option<f64> {
        let seconds = self.good_seconds(config, need)?;
        if !matches!(config.output, Output::Loop(_)) {
            return Some(seconds);
        }
        let fps = f64::from(config.loop_fps);
        let frames = (seconds * fps).floor() as u64;
        let intervals = match config.seam {
            app_state::export::Seam::StartEqualsEnd => frames.saturating_sub(1),
            app_state::export::Seam::PingPong => frames / 2 * 2,
        };
        (intervals > 0).then_some(intervals as f64 / fps)
    }

    pub fn shorten(&self, config: &ExportConfig, need: &Need) -> Option<ExportConfig> {
        let seconds = self.playing_seconds(config, need)?;
        let to = size_plan::shortened_to(config.from, seconds, config.hours_per_second);
        (to > config.from && to < config.to).then_some(ExportConfig { to, speed_kept: true, ..*config })
    }

    pub fn faster(&self, config: &ExportConfig, need: &Need) -> Option<f64> {
        let speed = size_plan::faster(config.from, config.to, self.playing_seconds(config, need)?);
        (speed > config.hours_per_second).then_some(speed)
    }
}

pub fn shorten_hover(to: i32, seconds: f64) -> String {
    format!("To {} · {} · {}", widget_data::date::format_date_time(to), clock(seconds), Level::Good.label())
}

pub fn faster_hover(speed: f64, seconds: f64) -> String {
    format!("{speed} Game Hours Per Second · {} · {}", clock(seconds), Level::Good.label())
}
