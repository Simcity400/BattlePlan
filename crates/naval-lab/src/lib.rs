pub mod catalogue;
pub mod navy;
pub mod search;
pub mod simulate;
mod conditions;
mod enemies;
pub mod formats;
mod planes;
mod research;
mod wings;
mod wording;

use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::{GatherOptions, executable, gather};
use engine_executable::executable_tables::{self, Tables};
use game_naval::factors::Factor;
use naval_loadout::assemble::{damaged, nation_bonuses};
use naval_loadout::content::Content;
use naval_loadout::design::apart;
use naval_loadout::planes::{helped, measured};
use naval_setup::setup::{OWN_BONUSES, Setup, Side};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

pub struct Lab {
    pub(crate) layers: ResolvedLayers,
    pub(crate) starts: Option<ResolvedLayers>,
    pub(crate) content: Content,
    tables: Tables,
    workers: rayon::ThreadPool,
}

const LEFT_FREE: usize = 2;

type Totals = BTreeMap<String, BTreeMap<String, i64>>;

impl Lab {
    pub fn open(game: &Path, user: &Path, cache: &Path) -> io::Result<Self> {
        let options = GatherOptions {
            game_dir: game.to_owned(),
            user_dir: user.to_owned(),
            cache_dir: cache.to_owned(),
            dlc_order: None,
        };
        let layers = gather(&options)?.layers;
        Self::of(layers.clone(), Some(layers), executable::installed(game, cache)?)
    }

    pub fn of(layers: ResolvedLayers, starts: Option<ResolvedLayers>, tables: Tables) -> io::Result<Self> {
        let content = executable_tables::scope(Some(tables), || Content::read(&layers))?;
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get().saturating_sub(LEFT_FREE).max(1));
        let workers = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|at| format!("naval battles {at}"))
            .build()
            .map_err(io::Error::other)?;
        Ok(Self { layers, starts, content, tables, workers })
    }

    pub fn settle(&self, setup: &mut Setup, recorded: &[Totals; 2]) {
        for (side, recorded) in setup.sides.iter_mut().zip(recorded) {
            self.settle_side(side, recorded);
        }
    }

    pub fn settle_side(&self, side: &mut Side, recorded: &Totals) {
        self.scoped(|| {
            for nation in &mut side.nations {
                let bonuses = nation_bonuses(&self.content, nation);
                for design in &mut nation.designs {
                    let drawn = std::mem::take(&mut design.drawn);
                    let held = bonuses.of_design(&self.content, design).and_then(|held| apart(&self.content, design, &held, &drawn));
                    design.apart = held.unwrap_or_default();
                }
                for group in &mut nation.planes {
                    group.helped = helped(&self.content, group, &bonuses.equipment).unwrap_or_default();
                    measured(&self.content, group, &bonuses);
                }
                for group in nation.forces.iter_mut().flat_map(|force| &mut force.ships) {
                    if let (Some(harm), Some(design)) = (group.harm.take(), nation.designs.get(group.design)) {
                        group.damage = damaged(&self.content, &bonuses, design, &harm).unwrap_or_default();
                    }
                }
                let Some(recorded) = recorded.get(&nation.tag) else { continue };
                let known = bonuses.total();
                for &factor in Factor::ALL {
                    let left = recorded.get(factor.name()).copied().unwrap_or(0) - known[factor];
                    if left != 0 {
                        nation.bonuses.entry(OWN_BONUSES.to_owned()).or_default().insert(factor.name().to_owned(), left);
                    }
                }
            }
        });
    }

    pub fn layers(&self) -> &ResolvedLayers {
        &self.layers
    }

    pub const fn language(&self) -> &'static str {
        wording::LANGUAGE
    }

    pub fn scoped<T>(&self, work: impl FnOnce() -> T) -> T {
        executable_tables::scope(Some(self.tables), work)
    }

    pub(crate) fn reading<T>(&self, work: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        self.scoped(work)
    }

    pub(crate) fn working<T: Send>(&self, work: impl FnOnce() -> T + Send) -> T {
        self.workers.install(work)
    }
}
