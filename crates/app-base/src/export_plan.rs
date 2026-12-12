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

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::export::{Fps, Quality};
    use playback_clock::Extent;

    fn config(limit: f64) -> ExportConfig {
        ExportConfig { size_limit: Some(limit), auto_size: true, auto_fps: true, quality: Quality::High, from: 0, to: 2400, hours_per_second: 20.0, ..ExportConfig::new(Extent { first: 0, last: 10_000 }) }
    }

    const NEED: Need = Need { h264: Some(0.06), webp: Some(0.4), gif: Some(6.0) };

    #[test]
    fn entered_length_counts_each_endpoint_and_the_rounded_cut_frames() {
        use app_state::export::Seam;
        use video_export::schedule::{Gap, GapKind, ScheduleRequest, Span, build_schedule};

        let day = [Span { first: 0, last: 24 }];
        let short = [Span { first: 0, last: 6 }];
        let interrupted = [Span { first: 0, last: 5 }, Span { first: 9, last: 24 }];
        let gap = [Gap { first: 6, last: 8, kind: GapKind::Recording }];
        let joined = [Span { first: 0, last: 8 }, Span { first: 9, last: 24 }];
        let check = |spans: &[Span], gaps: &[Gap], skip_gaps, output, seam, seconds: f64| {
            let to = spans.last().unwrap().last;
            let config = ExportConfig {
                output, seam, skip_gaps, cut_card_seconds: 0.25, loop_fps: 15,
                ..ExportConfig::new(Extent { first: 0, last: to })
            };
            let fps = if output == Output::Video { config.fps.per_second() } else { config.loop_fps };
            let schedule = |speed| build_schedule(spans, gaps, &ScheduleRequest {
                from_hour: 0, to_hour: to, fps, hours_per_second: speed,
                skip_gaps, cut_card_seconds: config.cut_card_seconds,
            }).unwrap();
            let speed = speed_for(seconds, &config, &schedule(1.0).summary).unwrap();
            let forward = schedule(if seam == Seam::PingPong { speed * 2.0 } else { speed });
            let frames = loop_frames(forward.cursor().count() as u64, seam);
            assert_eq!(frames, (seconds * f64::from(fps)).round() as u64, "{spans:?} {output:?} {seam:?} {skip_gaps}");
        };
        let straight = Seam::StartEqualsEnd;
        check(&day, &[], true, Output::Video, straight, 30.0);
        check(&short, &[], true, Output::Video, straight, 15.0);
        check(&interrupted, &gap, false, Output::Video, straight, 30.0);
        check(&interrupted, &gap, true, Output::Video, straight, 30.0);
        check(&joined, &[], true, Output::Video, straight, 30.0);
        let gif = Output::Loop(LoopFormat::Gif);
        check(&day, &[], true, gif, straight, 6.0);
        check(&interrupted, &gap, true, gif, straight, 6.0);
        check(&interrupted, &gap, true, gif, Seam::PingPong, 6.0);
    }

    #[test]
    fn the_estimate_reads_size_step_and_level_and_its_hover_the_rates() {
        let estimate = estimate(&config(20.0), 120.0, 3600, &NEED).unwrap();
        let Estimate::Video { plan, .. } = estimate else { panic!("a video estimate") };
        assert_eq!(estimate.label(), format!("{} · {}p{} · {}", megabytes_label((plan.bytes / 1e6 * 10.0).round() / 10.0), plan.size[1], plan.fps, plan.level.label()));
        assert!(estimate.hover().starts_with(&format!("{} × {} · {} fps · Video ", plan.size[0], plan.size[1], plan.fps)));
        assert!(!estimate.hover().contains("Audio"), "no audio rate without Map Audio");
    }

    #[test]
    fn an_override_fixes_the_step_and_too_long_names_the_longest_export_the_limit_holds() {
        let fixed = ExportConfig { auto_size: false, auto_fps: false, width: 1920, height: 1080, fps: Fps::Sixty, ..config(20.0) };
        assert_eq!(estimate(&fixed, 120.0, 7200, &NEED).unwrap().step(), "1080p60");
        let tiny = estimate(&config(0.5), 3600.0, 3600, &NEED).unwrap();
        assert!(tiny.too_long());
        assert_eq!(tiny.label(), TOO_LONG);
        assert_eq!(tiny.hover(), format!("0.5 MB holds at most {} of this export", clock(size_plan::at_most_seconds(0.5, 0.0))));
    }

    #[test]
    fn shorten_and_play_faster_reach_good_at_the_chosen_step() {
        let config = config(20.0);
        let estimate = estimate(&config, 120.0, 3600, &Need { h264: Some(0.2), ..NEED }).unwrap();
        assert!(estimate.wants_levers());
        let need = Need { h264: Some(0.2), ..NEED };
        let shortened = config.edited(estimate.shorten(&config, &need).unwrap());
        let seconds = estimate.good_seconds(&config, &need).unwrap();
        assert_eq!(shortened.to, (seconds * config.hours_per_second).floor() as i32);
        let speed = estimate.faster(&config, &need).unwrap();
        assert!(f64::from(config.to - config.from) / speed <= seconds && f64::from(config.to - config.from) / (speed - 1.0) > seconds, "the slowest whole speed that fits");
        assert!(shortened.seconds() <= seconds, "Shorten must preserve the speed used to estimate the new range");
    }

    #[test]
    fn a_loop_ladders_over_its_shape_s_sizes_and_a_gif_needs_more_than_a_webp() {
        let mut looped = ExportConfig { output: Output::Loop(LoopFormat::Gif), shape: app_state::export::Shape::Tall, loop_fps: 20, ..config(20.0) };
        let gif = estimate(&looped, 20.0, 400, &NEED).unwrap();
        looped.output = Output::Loop(LoopFormat::Webp);
        let webp = estimate(&looped, 20.0, 400, &NEED).unwrap();
        assert_eq!(webp.size(), [540, 960]);
        assert!(gif.size()[0] <= webp.size()[0]);
        assert!(webp.label().ends_with("540 × 960 · Good"), "{}", webp.label());
        looped.output = Output::Loop(LoopFormat::Gif);
        let to = gif.shorten(&looped, &NEED).unwrap().to;
        let speed = gif.faster(&looped, &NEED).unwrap();
        looped.seam = app_state::export::Seam::PingPong;
        assert_eq!(to, 194, "the limit holds 195 frames including the endpoint");
        assert_eq!(gif.shorten(&looped, &NEED).unwrap().to, to, "both seams use the whole loop budget");
        assert_eq!(gif.faster(&looped, &NEED), Some(speed));
    }
}
