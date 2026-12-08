use crate::Quality;

pub const MB: f64 = 1_000_000.0;
pub const HEADROOM: f64 = 0.95;
pub const GOOD_AT: f64 = 1.0;
pub const FAIR_AT: f64 = 0.5;
pub const MIN_VIDEO_BPS: f64 = 100_000.0;
pub const VBV_SECONDS: f64 = 1.0;
pub const PROBE_SAMPLES: usize = 3;
pub const PROBE_SECONDS: f64 = 2.0;
pub const PROBE_FPS: u32 = 30;
pub const PROBE_QUALITY: Quality = Quality::Standard;
pub const SMALLEST_PALETTE: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub short: u32,
    pub fps: u32,
}

pub const VIDEO_LADDER: [Step; 6] = [
    Step { short: 2160, fps: 60 },
    Step { short: 2160, fps: 30 },
    Step { short: 1080, fps: 60 },
    Step { short: 1080, fps: 30 },
    Step { short: 720, fps: 30 },
    Step { short: 540, fps: 30 },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    View([u32; 2]),
    Wide,
    Tall,
    Square,
}

fn even_down(value: f64) -> u32 {
    ((value / 2.0).floor() * 2.0).max(2.0) as u32
}

impl Shape {
    pub fn size(self, short: u32) -> Option<[u32; 2]> {
        let long = even_down(f64::from(short) * 16.0 / 9.0);
        match self {
            Shape::Wide => Some([long, short]),
            Shape::Tall => Some([short, long]),
            Shape::Square => Some([short, short]),
            Shape::View([width, height]) => {
                let own = width.min(height);
                (short <= own).then(|| {
                    let factor = f64::from(short) / f64::from(own.max(1));
                    [even_down(f64::from(width) * factor), even_down(f64::from(height) * factor)]
                })
            }
        }
    }

    pub fn loop_sizes(self) -> Vec<[u32; 2]> {
        match self {
            Shape::Wide => vec![[960, 540], [640, 360], [480, 270]],
            Shape::Tall => vec![[540, 960], [360, 640], [270, 480]],
            Shape::Square => vec![[1080, 1080], [720, 720], [480, 480]],
            Shape::View(view) => vec![view],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Good,
    Fair,
    Low,
}

impl Level {
    pub fn of(share: f64) -> Self {
        if share >= GOOD_AT {
            Level::Good
        } else if share >= FAIR_AT {
            Level::Fair
        } else {
            Level::Low
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Good => "Good",
            Level::Fair => "Fair",
            Level::Low => "Low",
        }
    }
}

fn pixels(size: [u32; 2]) -> f64 {
    f64::from(size[0]) * f64::from(size[1])
}

pub fn budget(limit_mb: f64, seconds: f64, audio_bps: f64) -> f64 {
    (limit_mb * MB * 8.0 * HEADROOM - audio_bps * seconds) / seconds.max(f64::MIN_POSITIVE)
}

pub fn share(rate: f64, need: f64, size: [u32; 2], fps: u32) -> f64 {
    rate / (need * pixels(size) * f64::from(fps)).max(f64::MIN_POSITIVE)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ask {
    pub limit_mb: f64,
    pub seconds: f64,
    pub audio_bps: f64,
    pub quality: Quality,
    pub shape: Shape,
    pub size: Option<u32>,
    pub fps: Option<u32>,
    pub need: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub size: [u32; 2],
    pub fps: u32,
    pub video_bps: f64,
    pub bytes: f64,
    pub level: Level,
    pub too_long: bool,
}

fn steps(ask: &Ask) -> Vec<([u32; 2], u32)> {
    let shorts = [2160, 1080, 720, 540];
    let wanted: Vec<Step> = match (ask.size, ask.fps) {
        (Some(short), Some(fps)) => vec![Step { short, fps }],
        (Some(short), None) => [60, 30].map(|fps| Step { short, fps }).to_vec(),
        (None, Some(fps)) => shorts.map(|short| Step { short, fps }).to_vec(),
        (None, None) => VIDEO_LADDER.to_vec(),
    };
    wanted.into_iter().filter_map(|step| ask.shape.size(step.short).map(|size| (size, step.fps))).collect()
}

pub fn video(ask: &Ask) -> Option<Plan> {
    let room = budget(ask.limit_mb, ask.seconds, ask.audio_bps);
    let plans: Vec<Plan> = steps(ask)
        .into_iter()
        .map(|(size, fps)| {
            let rate = room.min(f64::from(ask.quality.target_bitrate(size[0], size[1], fps)));
            Plan { size, fps, video_bps: rate, bytes: (rate + ask.audio_bps) * ask.seconds / 8.0, level: Level::of(share(rate, ask.need, size, fps)), too_long: false }
        })
        .collect();
    let chosen = plans.iter().find(|plan| plan.level == Level::Good).or(plans.last()).copied()?;
    Some(Plan { too_long: chosen.video_bps < MIN_VIDEO_BPS, ..chosen })
}

pub fn uncapped_bytes(quality: Quality, size: [u32; 2], fps: u32, seconds: f64, audio_bps: f64) -> f64 {
    (f64::from(quality.target_bitrate(size[0], size[1], fps)) + audio_bps) * seconds / 8.0
}

pub fn at_most_seconds(limit_mb: f64, audio_bps: f64) -> f64 {
    limit_mb * MB * 8.0 * HEADROOM / (MIN_VIDEO_BPS + audio_bps)
}

pub fn good_seconds(limit_mb: f64, need: f64, size: [u32; 2], fps: u32, audio_bps: f64) -> f64 {
    limit_mb * MB * 8.0 * HEADROOM / (need * pixels(size) * f64::from(fps) * GOOD_AT + audio_bps)
}

pub fn shortened_to(from: i32, seconds: f64, hours_per_second: f64) -> i32 {
    from + (seconds * hours_per_second).floor() as i32
}

pub fn faster(from: i32, to: i32, seconds: f64) -> f64 {
    (f64::from(to - from) / seconds.max(f64::MIN_POSITIVE)).ceil().max(1.0)
}

pub fn retry_rate(rate: f64, limit_mb: f64, first_bytes: f64, seconds: f64, audio_bps: f64, overhead_bytes: f64) -> f64 {
    let limit = limit_mb * MB;
    let bound = (limit * 8.0 - audio_bps * seconds - overhead_bytes * 8.0) / (seconds + VBV_SECONDS);
    (rate * limit * HEADROOM / first_bytes.max(1.0)).min(bound)
}

pub fn bounded_bytes(rate: f64, seconds: f64, audio_bps: f64, overhead_bytes: f64) -> f64 {
    (rate * (seconds + VBV_SECONDS) + audio_bps * seconds) / 8.0 + overhead_bytes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopFormat {
    Gif,
    Webp,
}

pub fn palette(quality: Quality) -> u32 {
    match quality {
        Quality::Standard => 64,
        Quality::High => 128,
        Quality::Maximum => 256,
    }
}

pub fn webp_bits_per_pixel(quality: Quality) -> f64 {
    match quality {
        Quality::Standard => 0.3,
        Quality::High => 0.5,
        Quality::Maximum => 0.8,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoopAsk {
    pub limit_mb: f64,
    pub frames: u32,
    pub format: LoopFormat,
    pub quality: Quality,
    pub sizes: Vec<[u32; 2]>,
    pub need: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopPlan {
    pub size: [u32; 2],
    pub palette: Option<u32>,
    pub dither: bool,
    pub frame_bytes: Option<f64>,
    pub bytes: f64,
    pub level: Level,
    pub too_long: bool,
}

pub fn palettes(quality: Quality) -> Vec<u32> {
    std::iter::successors(Some(palette(quality)), |&colours| (colours > SMALLEST_PALETTE).then_some(colours / 2)).collect()
}

fn gif_bytes(need: f64, size: [u32; 2], frames: u32, colours: u32, full: u32) -> f64 {
    need * pixels(size) * f64::from(frames) / 8.0 * f64::from(colours).log2() / f64::from(full).log2()
}

pub fn loop_plan(ask: &LoopAsk) -> Option<LoopPlan> {
    let room = ask.limit_mb * MB * HEADROOM;
    let plans: Vec<LoopPlan> = ask
        .sizes
        .iter()
        .map(|&size| {
            let wanted = ask.need * pixels(size) * f64::from(ask.frames) / 8.0;
            let level = Level::of(room / wanted.max(f64::MIN_POSITIVE));
            match ask.format {
                LoopFormat::Webp => {
                    let uncapped = webp_bits_per_pixel(ask.quality) * pixels(size) * f64::from(ask.frames) / 8.0;
                    let bytes = uncapped.min(room);
                    LoopPlan { size, palette: None, dither: false, frame_bytes: Some(bytes / f64::from(ask.frames.max(1))), bytes, level, too_long: false }
                }
                LoopFormat::Gif => {
                    let full = palette(ask.quality);
                    let fitting = palettes(ask.quality).into_iter().map(|colours| (colours, gif_bytes(ask.need, size, ask.frames, colours, full))).find(|(_, bytes)| *bytes <= room);
                    let (colours, bytes, too_long) = match fitting {
                        Some((colours, bytes)) => (colours, bytes, false),
                        None => (SMALLEST_PALETTE, gif_bytes(ask.need, size, ask.frames, SMALLEST_PALETTE, full), true),
                    };
                    LoopPlan { size, palette: Some(colours), dither: colours > SMALLEST_PALETTE, frame_bytes: None, bytes, level, too_long }
                }
            }
        })
        .collect();
    plans.iter().find(|plan| plan.level == Level::Good && !plan.too_long).or(plans.last()).copied()
}

pub fn gif_retry(ask: &LoopAsk, missed: LoopPlan) -> Option<LoopPlan> {
    let at = ask.sizes.iter().position(|&size| size == missed.size)?;
    match ask.sizes.get(at + 1) {
        Some(&smaller) => Some(LoopPlan { size: smaller, ..missed }),
        None => {
            let colours = missed.palette? / 2;
            (colours >= SMALLEST_PALETTE).then_some(LoopPlan { palette: Some(colours), dither: colours > SMALLEST_PALETTE, ..missed })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP_NEED: f64 = 0.06;
    const WIDGET_NEED: f64 = 0.006;

    fn ask(limit_mb: f64, seconds: f64) -> Ask {
        Ask { limit_mb, seconds, audio_bps: 0.0, quality: Quality::High, shape: Shape::Wide, size: None, fps: None, need: MAP_NEED }
    }

    #[test]
    fn a_megabyte_is_a_million_bytes_and_the_budget_takes_the_audio_off() {
        assert_eq!(MB, 1e6);
        let rate = budget(20.0, 100.0, 192_000.0);
        assert!((rate - (20e6 * 8.0 * 0.95 - 192_000.0 * 100.0) / 100.0).abs() < 1e-6);
        assert!((rate - 1_328_000.0).abs() < 1e-6);
    }

    #[test]
    fn a_short_clip_that_already_fits_keeps_the_quality_s_own_rate() {
        let plan = video(&Ask { size: Some(1080), fps: Some(60), ..ask(20.0, 7.0) }).unwrap();
        assert_eq!((plan.size, plan.fps), ([1920, 1080], 60));
        assert_eq!(plan.video_bps, 18_000_000.0, "a 7 s clip under 20 MB is never lowered below High's 18 Mbps");
    }

    #[test]
    fn the_highest_good_step_wins_and_with_none_good_the_last_step_keeps_its_own_level() {
        let short = video(&ask(20.0, 7.0)).unwrap();
        assert_eq!((short.size, short.fps, short.level), ([3840, 2160], 30, Level::Good), "a 7 s map clip reaches 2160p30");
        let long = video(&ask(20.0, 240.0)).unwrap();
        assert_eq!((long.size, long.fps), ([960, 540], 30), "a long clip falls to the last step");
        assert_ne!(long.level, Level::Good);
        assert!(!long.too_long);
        let widget = video(&Ask { need: WIDGET_NEED, ..ask(20.0, 150.0) }).unwrap();
        assert_eq!((widget.size, widget.fps, widget.level), ([1920, 1080], 60, Level::Good), "a widget-sized need keeps 1080p60 where 2160p is not Good");
    }

    #[test]
    fn each_override_fixes_its_part_and_the_ladder_runs_over_the_rest() {
        let size = video(&Ask { size: Some(1080), ..ask(20.0, 60.0) }).unwrap();
        assert_eq!(size.size, [1920, 1080]);
        assert!(matches!(size.fps, 60 | 30));
        let fps = video(&Ask { fps: Some(60), ..ask(20.0, 60.0) }).unwrap();
        assert_eq!(fps.fps, 60);
        let both = video(&Ask { size: Some(1080), fps: Some(60), ..ask(20.0, 120.0) }).unwrap();
        assert_eq!((both.size, both.fps), ([1920, 1080], 60));
        assert_eq!(both.level, Level::Low, "one step, and its level drops when the rate gets thin");
    }

    #[test]
    fn view_skips_steps_above_its_own_short_side_and_never_upscales() {
        let view = Shape::View([1600, 900]);
        assert_eq!(view.size(2160), None);
        assert_eq!(view.size(1080), None);
        assert_eq!(view.size(720), Some([1280, 720]));
        let plan = video(&Ask { shape: view, ..ask(200.0, 7.0) }).unwrap();
        assert_eq!(plan.size, [1280, 720], "the largest step the view holds without upscaling");
        assert_eq!(Shape::View([3840, 2160]).size(2160), Some([3840, 2160]), "a 4K view exports at its own size");
    }

    #[test]
    fn too_long_is_below_the_least_video_rate_at_the_last_step_and_names_the_most_it_holds() {
        let plan = video(&ask(2.0, 600.0)).unwrap();
        assert!(plan.too_long);
        let most = at_most_seconds(2.0, 0.0);
        assert!((most - 152.0).abs() < 1e-9, "2 MB holds at most 2:32 of a silent export");
        assert!(!video(&ask(2.0, most * 0.99)).unwrap().too_long);
    }

    #[test]
    fn shorten_and_play_faster_reach_good_at_the_chosen_step_and_one_more_hour_or_one_slower_does_not() {
        let (from, to, hps) = (0, 6_000, 24.0);
        let seconds = f64::from(to - from) / hps;
        let step = video(&ask(20.0, seconds)).unwrap();
        assert_ne!(step.level, Level::Good);
        let good = good_seconds(20.0, MAP_NEED, step.size, step.fps, 0.0);
        let new_to = shortened_to(from, good, hps);
        let at = |to: i32, hps: f64| Level::of(share(budget(20.0, f64::from(to - from) / hps, 0.0), MAP_NEED, step.size, step.fps));
        assert_eq!(at(new_to, hps), Level::Good, "Shorten reaches Good at the step");
        assert_ne!(at(new_to + 1, hps), Level::Good, "one hour longer does not");
        let speed = faster(from, to, good);
        assert_eq!(at(to, speed), Level::Good, "Play Faster reaches Good");
        assert_ne!(at(to, speed - 1.0), Level::Good, "one game hour a second slower does not");
    }

    #[test]
    fn the_video_retry_lands_within_the_limit_for_any_overshoot() {
        let (limit, seconds, audio, overhead) = (20.0, 90.0, 192_000.0, 40_000.0);
        let first_rate = budget(limit, seconds, audio);
        for overshoot in [1.01, 1.2, 1.5, 3.0, 10.0] {
            let first_bytes = limit * MB * overshoot;
            let rate = retry_rate(first_rate, limit, first_bytes, seconds, audio, overhead);
            assert!(rate < first_rate);
            assert!(bounded_bytes(rate, seconds, audio, overhead) <= limit * MB + 1e-6, "overshoot {overshoot}: the retry's worst case is within the limit");
        }
    }

    #[test]
    fn the_loop_ladder_runs_over_the_shape_s_loop_sizes_and_a_gif_steps_its_palette_then_stops() {
        assert_eq!(Shape::Tall.loop_sizes(), [[540, 960], [360, 640], [270, 480]]);
        assert_eq!(palettes(Quality::High), [128, 64, 32, 16]);
        let frames = 300;
        let gif = LoopAsk { limit_mb: 20.0, frames, format: LoopFormat::Gif, quality: Quality::High, sizes: Shape::Tall.loop_sizes(), need: 6.0 };
        let plan = loop_plan(&gif).unwrap();
        assert_eq!(plan.size, [270, 480], "GIF falls to the last size");
        assert_ne!(plan.level, Level::Good);
        assert!(!plan.too_long && plan.palette == Some(SMALLEST_PALETTE), "it fits by stepping its palette down: {plan:?}");
        let webp = LoopAsk { format: LoopFormat::Webp, need: 0.4, ..gif.clone() };
        let fits = loop_plan(&webp).unwrap();
        assert_eq!((fits.size, fits.level), ([540, 960], Level::Good), "WebP fits at the largest size");
        assert!(fits.frame_bytes.unwrap() * f64::from(frames) <= 20.0 * MB * HEADROOM, "WebP keeps its per-frame budget");
        let hopeless = LoopAsk { limit_mb: 1.0, ..gif.clone() };
        assert!(loop_plan(&hopeless).unwrap().too_long, "a GIF over the limit at the last size and smallest palette is Too Long");
        let larger = LoopPlan { size: [540, 960], palette: Some(128), ..plan };
        assert_eq!(gif_retry(&gif, larger).map(|retry| retry.size), Some([360, 640]), "the retry steps one size down");
        let missed = LoopPlan { palette: Some(64), ..plan };
        assert_eq!(gif_retry(&gif, missed).and_then(|retry| retry.palette), Some(32), "at the last size it steps one palette down");
        let last = LoopPlan { palette: Some(SMALLEST_PALETTE), ..plan };
        assert_eq!(gif_retry(&gif, last), None, "and stops by name below the smallest palette");
    }
}
