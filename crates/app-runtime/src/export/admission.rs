use app_capture::capture::{check_admission_with_fallback, estimate_export, AdmissionDecision, ExportMedia, EXPORT_HEADROOM_BYTES, EXPORT_MEMORY_BUDGET_BYTES};
use dashboard_core::protocol::MapGraphics;
use video_export::{Backend, BackendChoice};

pub const SMALLER_SHORT_SIDES: [u32; 3] = [1440, 1080, 720];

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Admitted {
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

    fn decide(&self, media: ExportMedia) -> AdmissionDecision {
        let estimate = |size| estimate_export(size, media, self.renderers, self.map_bytes(size));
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

pub fn admit(ask: &Ask) -> Result<Admitted, String> {
    let mut fitting = Vec::new();
    let mut refused = Vec::new();
    for media in ask.media() {
        match over(ask.size, media, &ask.decide(media)) {
            None => fitting.push(media),
            Some(why) => refused.push((media, why)),
        }
    }
    let Some(first) = fitting.first() else {
        return Err(refused.into_iter().next().map(|(_, why)| why).unwrap_or_default());
    };
    let withheld: Vec<(Backend, String)> = refused
        .into_iter()
        .filter_map(|(media, why)| match media {
            ExportMedia::Video(backend) => Some((backend, why)),
            ExportMedia::Picture | ExportMedia::Loop => None,
        })
        .collect();
    let backend = match first {
        ExportMedia::Video(backend) if !withheld.is_empty() => Some(match backend {
            Backend::MediaFoundation => BackendChoice::MediaFoundation,
            Backend::Ffmpeg => BackendChoice::Ffmpeg,
        }),
        _ => None,
    };
    Ok(Admitted { backend, withheld })
}

pub fn fitting(ask: &Ask) -> [u32; 2] {
    let suggested = ask.media().into_iter().find_map(|media| match ask.decide(media) {
        AdmissionDecision::Admitted { .. } => Some(ask.size),
        AdmissionDecision::Refused { suggested_size, .. } => suggested_size,
    });
    suggested.unwrap_or(ask.size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UHD: [u32; 2] = [3840, 2160];

    fn page(size: [u32; 2], asked: Asked) -> Ask {
        Ask { size, asked, renderers: 2, maps: Vec::new(), graphics: MapGraphics::default(), sizes: smaller(size) }
    }

    fn map(size: [u32; 2], asked: Asked) -> Ask {
        Ask { size, asked, renderers: 3, maps: vec![size], graphics: MapGraphics::default(), sizes: smaller(size) }
    }

    #[test]
    fn a_2160p_video_over_the_budget_is_refused_by_name_with_the_largest_size_that_fits_and_a_page_or_a_map_picture_is_admitted() {
        for ask in [page(UHD, Asked::Video(BackendChoice::Ffmpeg)), map(UHD, Asked::Video(BackendChoice::Ffmpeg))] {
            let why = admit(&ask).expect_err("FFmpeg's measured 881.5 MB at 2160p leaves no room in the budget");
            assert!(why.starts_with("A 3840 × 2160 export through FFmpeg needs about ") && why.ends_with("over the export's budget of 1000 MB; 2560 × 1440 fits"), "{why}");
            assert_eq!(fitting(&ask), [2560, 1440], "an automatic size falls back to the largest size that fits");
        }
        for ask in [page(UHD, Asked::Video(BackendChoice::MediaFoundation)), map(UHD, Asked::Picture)] {
            assert_eq!(admit(&ask), Ok(Admitted::default()), "{:?} at 2160p fits", ask.asked);
            assert_eq!(fitting(&ask), UHD);
        }
        let why = admit(&map(UHD, Asked::Video(BackendChoice::MediaFoundation))).expect_err("a 2160p map video is over the budget even through Media Foundation");
        assert!(why.contains("through Windows Media Foundation") && why.ends_with("2560 × 1440 fits"), "{why}");
        let tall = app_state::export::Shape::Tall.sizes().iter().map(|(_, size)| *size).collect();
        let why = admit(&Ask { sizes: tall, ..map([2160, 3840], Asked::Video(BackendChoice::MediaFoundation)) }).expect_err("a 2160 × 3840 map video is over the budget");
        assert!(why.ends_with("1080 × 1920 fits"), "the size named is one the shape offers: {why}");
    }

    #[test]
    fn automatic_encoding_at_2160p_keeps_to_the_encoder_that_fits_and_names_the_one_withheld() {
        let admitted = admit(&page(UHD, Asked::Video(BackendChoice::Auto)));
        if cfg!(windows) {
            let admitted = admitted.expect("Media Foundation fits at 2160p");
            assert_eq!(admitted.backend, Some(BackendChoice::MediaFoundation));
            assert_eq!(admitted.withheld.iter().map(|(backend, _)| *backend).collect::<Vec<_>>(), [Backend::Ffmpeg]);
            assert!(admitted.withheld[0].1.contains("through FFmpeg"), "{:?}", admitted.withheld);
        } else {
            assert!(admitted.expect_err("FFmpeg is the only encoder here").contains("2560 × 1440 fits"));
        }
    }

    #[test]
    fn no_size_up_to_1440p_is_refused_for_any_target_or_encoder_at_the_game_s_default_graphics() {
        let asked = [Asked::Picture, Asked::Loop, Asked::Video(BackendChoice::MediaFoundation), Asked::Video(BackendChoice::Ffmpeg)];
        let sizes = app_state::export::Shape::ALL.iter().flat_map(|shape| shape.sizes().iter().map(|(_, size)| *size)).filter(|size| u64::from(size[0]) * u64::from(size[1]) <= 2560 * 1440);
        for size in sizes {
            for asked in asked {
                for ask in [page(size, asked), map(size, asked)] {
                    assert_eq!(admit(&ask), Ok(Admitted::default()), "{size:?} {asked:?} with {} maps", ask.maps.len());
                }
            }
        }
    }

    #[test]
    fn smaller_sizes_keep_the_shape_and_stay_even() {
        assert_eq!(smaller(UHD), [[2560, 1440], [1920, 1080], [1280, 720]]);
        assert_eq!(smaller([2160, 3840]), [[1440, 2560], [1080, 1920], [720, 1280]]);
        assert_eq!(smaller([3840, 1646]), [[3358, 1440], [2518, 1080], [1678, 720]]);
        assert!(smaller([1280, 720]).is_empty());
    }
}
