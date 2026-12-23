use crate::layers::{BOUND, Published};
use replay_data::Hour;
use std::{collections::VecDeque, io, time::Instant};

const KEPT: usize = 64;

const STOPPED: u32 = 4;

#[derive(Default)]
struct Standing {
    at: Option<Hour>,
    last: Option<Hour>,
    fell: u64,
    behind: u32,
    publications: u64,
    stood: u64,
    held: u64,
    worst: u32,
    behind_publications: Vec<u32>,
    behind_ms: Vec<f64>,
}

pub struct Standings {
    layers: Vec<Standing>,
    publications: VecDeque<(Hour, Instant)>,
    hour: Option<Hour>,
    stopped: u32,
    check: bool,
    check_rates: bool,
    judged: bool,
    judges: u64,
}

fn checking() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BATTLEPLAN_VIEWER_CHECK_STEP").is_some())
}

fn checking_rates() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BATTLEPLAN_VIEWER_CHECK_RATES").is_some())
}

impl Standings {
    pub fn new(layers: usize) -> Self {
        Self { layers: (0..layers).map(|_| Standing::default()).collect(), publications: VecDeque::new(), hour: None, stopped: 0, check: checking(), check_rates: checking_rates(), judged: false, judges: 0 }
    }

    pub fn reset(&mut self) {
        for layer in &mut self.layers {
            (layer.at, layer.last, layer.behind) = (None, None, 0);
        }
        self.publications.clear();
        (self.hour, self.stopped, self.judged) = (None, 0, false);
    }

    pub fn step(&mut self, hour: Option<Hour>, now: Instant) {
        let moved = hour.is_some() && hour != self.hour;
        if let Some(hour) = hour.filter(|_| moved) {
            if self.publications.len() == KEPT {
                self.publications.pop_front();
            }
            self.publications.push_back((hour, now));
            self.judged = false;
        }
        (self.hour, self.stopped) = (hour, if moved { 0 } else { self.stopped.saturating_add(1) });
    }

    pub fn behind(&self, at: usize) -> u32 {
        self.layers.get(at).map_or(0, |layer| layer.behind)
    }

    pub(crate) fn hours_stopped(&self) -> bool {
        self.stopped > STOPPED
    }

    pub fn settled(&mut self, at: usize, name: &'static str, published: Published, now: Instant, bound: impl Into<Option<u32>>) -> io::Result<()> {
        if at >= self.layers.len() {
            self.layers.resize_with(at + 1, Standing::default);
        }
        let (stands, product) = match published {
            Published::Current => (self.hour, false),
            Published::At(hour) | Published::Cadence(hour) => (Some(hour), true),
            Published::Nothing => {
                self.layers[at].behind = 0;
                return Ok(());
            }
        };
        let (behind, since) = self.standing(stands);
        let record = viewer_runtime::view_record::on();
        let bound = bound.into();
        let (check, hour) = (self.check || (bound.is_some_and(|bound| bound != BOUND) && self.check_rates), self.hour);
        let layer = &mut self.layers[at];
        if let (Some(product_at), Some(stands)) = (layer.at, stands)
            && stands < product_at
        {
            if product && check {
                return Err(io::Error::other(format!("The {name} layer's product went backwards: it stood at {product_at} and now stands at {stands}")));
            }
            layer.fell += u64::from(!product);
        } else if let (Some(last), Some(stands)) = (layer.last, stands)
            && stands < last
        {
            layer.fell += 1;
        }
        layer.last = stands.or(layer.last);
        if product {
            layer.at = stands.max(layer.at);
        }
        layer.behind = behind;
        layer.publications += 1;
        layer.worst = layer.worst.max(behind);
        if behind > 0 {
            layer.stood += 1;
            if record {
                layer.behind_publications.push(behind);
                layer.behind_ms.push(since.map_or(0.0, |since| now.saturating_duration_since(since).as_secs_f64() * 1e3));
            }
        }
        if let Some(bound) = bound.filter(|&bound| behind >= bound) {
            layer.held += 1;
            if check && behind > bound {
                return Err(io::Error::other(format!("The {name} layer's product stood {behind} publications behind the publication's hour {hour:?}, past the bound of {bound}: it stands at {stands:?}")));
            }
        }
        Ok(())
    }

    pub(crate) fn settled_whole(&mut self, at: usize, published: Published) {
        if at >= self.layers.len() {
            self.layers.resize_with(at + 1, Standing::default);
        }
        let stands = match published {
            Published::Current => self.hour,
            Published::At(hour) | Published::Cadence(hour) => Some(hour),
            Published::Nothing => None,
        };
        self.layers[at].behind = self.standing(stands).0;
    }

    fn standing(&self, stands: Option<Hour>) -> (u32, Option<Instant>) {
        let Some(stands) = stands else { return (0, None) };
        let mut count = 0_u32;
        let mut since: Option<Instant> = None;
        for &(hour, at) in &self.publications {
            if hour > stands {
                count += 1;
                since = Some(since.map_or(at, |held| held.min(at)));
            }
        }
        (count, since)
    }

    pub(crate) fn stopped_whole(&mut self, drawn: &[(usize, &'static str)]) -> io::Result<()> {
        if !(self.check || self.check_rates) || self.judged || !self.hours_stopped() {
            return Ok(());
        }
        (self.judged, self.judges) = (true, self.judges + 1);
        for &(at, name) in drawn {
            let Some(layer) = self.layers.get(at) else { continue };
            if layer.behind > 0 {
                return Err(io::Error::other(format!(
                    "The hours have stopped for {} publications and the {name} layer's product still stands {} publications behind {:?}, at {:?}",
                    self.stopped, layer.behind, self.hour, layer.at
                )));
            }
        }
        Ok(())
    }

    pub fn report(&self, names: &[&'static str]) -> serde_json::Value {
        use serde_json::json;
        let each: Vec<serde_json::Value> = self
            .layers
            .iter()
            .enumerate()
            .filter(|(_, layer)| layer.publications > 0)
            .map(|(at, layer)| {
                let mut behind: Vec<f64> = layer.behind_publications.iter().map(|&behind| f64::from(behind)).collect();
                let mut ms = layer.behind_ms.clone();
                json!({
                    "name": names.get(at).copied().unwrap_or("?"),
                    "publications": layer.publications,
                    "publications_behind": layer.stood,
                    "share_behind": layer.stood as f64 / layer.publications as f64,
                    "held": layer.held,
                    "worst_publications_behind": layer.worst,
                    "fell_without_a_product_going_back": layer.fell,
                    "behind_publications": distribution(&mut behind),
                    "behind_ms": distribution(&mut ms),
                })
            })
            .collect();
        json!({
            "bound": BOUND,
            "stopped_pictures_judged": self.judges,
            "layers": each,
            "scope": "Per layer, over the publications it settled in (one publication is the map side's step, which applies one of the playhead's with that step's own hourly change sets): publications_behind, the publications at which its product stood behind the publication's hour, with how far behind it stood at those in publications and in milliseconds; held, the publications at which it reached the bound and the publication waited for it by name; fell_without_a_product_going_back, the publications at which the hour it stood at fell because it had owed nothing the publication before and then drew something of an older hour. A layer with no worker of its own is current at every publication and shows zeros. stopped_pictures_judged counts the times the judge (BATTLEPLAN_VIEWER_CHECK_STEP=1) reached a picture whose hours had stopped and found every drawn layer standing at it.",
        })
    }
}

fn distribution(values: &mut [f64]) -> serde_json::Value {
    use serde_json::json;
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let at = |share: f64| values.get(((values.len() as f64 * share) as usize).min(values.len().saturating_sub(1))).copied();
    json!({"p50": at(0.5), "p90": at(0.9), "p99": at(0.99), "max": values.last().copied(), "count": values.len()})
}
