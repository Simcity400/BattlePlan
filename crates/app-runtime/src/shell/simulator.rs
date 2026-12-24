use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use app_state::app::AppEvent;
use app_state::machine::Token;
use app_state::simulator::{Held, SimulatorEffect, SimulatorEvent, Taken};
use naval_lab::Lab;
use naval_record::{NavalBattleKey, Source};
use naval_setup::catalogue::Catalogue;
use naval_setup::recorded::{BattleLine, FleetLine, Recorded};

use app_state::notice::{About, Dismissal};

use crate::io::Reader;

pub const NO_FOLDERS: &str = "Choose your game folder and Paradox user folder in Settings to use the simulator.";
pub(crate) const COPIED: &str = "Copied. Anyone can paste this code into their simulator.";
pub const NOT_LOADED: &str = "The game’s ships are not loaded.";

pub struct Bench {
    pub lab: Lab,
    pub art: viewer_window_host::Art,
    pub pictures: Mutex<super::stage::Pictures>,
    pub phrases: std::sync::OnceLock<Result<naval_hovers::Phrases, String>>,
    pub catalogue: Held<Catalogue>,
}

#[derive(Default)]
pub struct Host {
    bench: Latest<Arc<Bench>>,
    stops: BTreeMap<Token, Arc<AtomicBool>>,
    closed: bool,
    battles: Latest<Vec<NavalBattleKey>>,
}

type Latest<T> = Arc<Mutex<Option<(Token, T)>>>;

fn publish<T>(slot: &Latest<T>, token: Token, value: T) {
    let mut held = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if held.as_ref().is_none_or(|(before, _)| *before < token) {
        *held = Some((token, value));
    }
}

pub struct Folders {
    pub game: PathBuf,
    pub user: PathBuf,
    pub cache: PathBuf,
}

pub fn told(event: SimulatorEvent) -> super::Done {
    super::Done::App(Box::new(AppEvent::Simulator(event)))
}

pub fn open(folders: &Folders, reader: Option<&Reader>) -> Result<Bench, String> {
    let lab = match reader {
        None => Lab::open(&folders.game, &folders.user, &folders.cache).map_err(|error| error.to_string())?,
        Some(reader) => reader.native().scoped(|| {
            let content = crate::art::options(&folders.game, &folders.user, &folders.cache);
            let (pack, played) = crate::art::play(reader.native().recorded(), &content);
            let tables = match pack.as_deref().and_then(|pack| pack.tables().ok()) {
                Some(tables) => tables,
                None => content_reader_layers::content::executable::installed(&folders.game, &folders.cache).map_err(|error| error.to_string())?,
            };
            let installed = content_reader_layers::content::resolve(&reader.native().recorded().identity, &content.options).ok();
            let starts = installed.map(|held| held.layers).filter(|layers| layers.listed_layer_paths(b"common/bookmarks/").is_ok());
            Lab::of(played?.layers.clone(), starts, tables).map_err(|error| error.to_string())
        })?,
    };
    let catalogue = lab.catalogue().map_err(|error| error.to_string())?;
    let art = super::stage::art(&lab, folders, &catalogue.content);
    Ok(Bench { lab, art, pictures: Mutex::default(), phrases: std::sync::OnceLock::new(), catalogue: Held::new(catalogue) })
}

pub(crate) const NO_RECORDING: &str = "Open a campaign to use its fleets and battles.";

pub fn from_recording<T>(reader: Option<&Reader>, branch: u64, read: impl FnOnce(&Source<'_>) -> T) -> Result<T, String> {
    let reader = reader.ok_or(NO_RECORDING)?;
    let native = reader.native();
    native.scoped(|| {
        let live = native.live(branch)?;
        let on = live.reader();
        Ok(read(&Source { reader: on.reader(), line: on.line(), facts: on.facts() }))
    })
}

pub fn listed(source: &Source<'_>, branch: u64, hour: i32) -> (Recorded, Vec<NavalBattleKey>) {
    let (fleets, battles) = (naval_record::fleets(source, hour), naval_record::battles(source));
    let (fleet_gaps, battle_gaps) = (fleets.notes, battles.notes);
    let keys = battles.value.iter().map(|battle| battle.id.clone()).collect();
    let fleets = fleets.value.into_iter().map(|held| FleetLine {
        id: held.id,
        tag: held.tag,
        country: held.country,
        name: held.name,
        mission: held.mission,
        ships: held.ships.iter().map(|(_, count)| count).sum(),
        region: held.region,
    });
    let battles = battles.value.into_iter().map(|held| BattleLine {
        start_hour: held.start_hour,
        end_hour: held.end_hour,
        region: held.region,
        sides: held.sides,
        ships: held.ships,
        sunk: held.sunk,
        convoys: held.convoys,
    });
    (Recorded { branch, hour, fleets: fleets.collect(), battles: battles.collect(), fleet_gaps, battle_gaps }, keys)
}

impl Host {
    pub(super) fn held(&self) -> Option<Arc<Bench>> {
        self.bench.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|(_, bench)| Arc::clone(bench))
    }

    fn begin(&mut self, token: Token) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(self.closed));
        self.stops.retain(|_, stop| Arc::strong_count(stop) > 1);
        self.stops.insert(token, Arc::clone(&stop));
        stop
    }

    pub fn close(&mut self) {
        self.closed = true;
        self.stop_all();
    }

    fn stop_all(&mut self) {
        for stop in self.stops.values() {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

impl super::Shell {
    fn simulated_reader(&self) -> Option<Arc<Reader>> {
        self.app.campaigns().shown_role().and_then(|role| self.readers.get(&role).map(Arc::clone))
    }

    pub(crate) fn simulator_waits(&self) -> Vec<&'static str> {
        use app_state::simulator::Content;
        let simulator = self.app.simulator();
        [
            (matches!(simulator.content(), Content::Unread | Content::Reading(_)), "the game’s ships are still being read"),
            (simulator.sailing(), "a navy is still being read"),
            (simulator.running(), "battles are still being fought"),
            (simulator.searching().token.is_some(), "the search is still running"),
        ]
        .into_iter()
        .filter_map(|(waiting, reason)| waiting.then_some(reason))
        .chain(self.stage.unfinished())
        .collect()
    }

    pub(crate) fn simulate(&mut self, effect: SimulatorEffect, queue: &mut std::collections::VecDeque<AppEvent>) {
        match effect {
            SimulatorEffect::Read { token, recording } => {
                self.simulator.stop_all();
                let folders = self.folders_in_reach();
                let (Some(game), Some(user)) = (folders.game, folders.user) else {
                    queue.push_back(AppEvent::Simulator(SimulatorEvent::Read { token, result: Err(NO_FOLDERS.into()) }));
                    return;
                };
                let folders = Folders { game, user, cache: self.folders.content_cache.clone() };
                let reader = recording.and_then(|_| self.simulated_reader());
                let slot = Arc::clone(&self.simulator.bench);
                let guard = self.guard();
                self.pool.run_named(
                    "reading the game’s ships".into(),
                    move || {
                        let read = guard.check(&folders.cache).and_then(|()| open(&folders, reader.as_deref())).map(|bench| {
                            let catalogue = bench.catalogue.clone();
                            publish(&slot, token, Arc::new(bench));
                            catalogue
                        });
                        told(SimulatorEvent::Read { token, result: read })
                    },
                    move |why| told(SimulatorEvent::Read { token, result: Err(why) }),
                );
            }
            SimulatorEffect::Sail { token, side, ally, tag, year } => {
                let Some(bench) = self.simulator.held() else {
                    queue.push_back(AppEvent::Simulator(SimulatorEvent::Sailed { token, side, ally, result: Err(NOT_LOADED.into()) }));
                    return;
                };
                self.pool.run_named(
                    "reading a navy".into(),
                    move || {
                        let result = bench.lab.navy(&tag, year).map(Box::new).map_err(|error| error.to_string());
                        told(SimulatorEvent::Sailed { token, side, ally, result })
                    },
                    move |why| told(SimulatorEvent::Sailed { token, side, ally, result: Err(why) }),
                );
            }
            SimulatorEffect::List { token, branch, hour } => {
                let (reader, slot) = (self.simulated_reader(), Arc::clone(&self.simulator.battles));
                self.pool.run_named(
                    "listing recorded fleets".into(),
                    move || {
                        let result = from_recording(reader.as_deref(), branch, |source| listed(source, branch, hour)).map(|(recorded, keys)| {
                            publish(&slot, token, keys);
                            Held::new(recorded)
                        });
                        told(SimulatorEvent::Listed { token, result })
                    },
                    move |why| told(SimulatorEvent::Listed { token, result: Err(why) }),
                );
            }
            SimulatorEffect::TakeFleets { token, side, ally, ids, branch, hour } => {
                let reader = self.simulated_reader();
                let Some(bench) = self.simulator.held() else {
                    queue.push_back(AppEvent::Simulator(SimulatorEvent::Taken { token, result: Err(NOT_LOADED.into()) }));
                    return;
                };
                self.pool.run_named(
                    "reading recorded fleets".into(),
                    move || {
                        let read = from_recording(reader.as_deref(), branch, |source| naval_record::side(source, hour, &ids)).flatten();
                        let result = read.map(|mut held| {
                            bench.lab.settle_side(&mut held, &Default::default());
                            Taken::Fleets { side, ally, held: Box::new(held) }
                        });
                        told(SimulatorEvent::Taken { token, result })
                    },
                    move |why| told(SimulatorEvent::Taken { token, result: Err(why) }),
                );
            }
            SimulatorEffect::TakeBattle { token, battle, branch, hour } => {
                let key = self.simulator.battles.lock().unwrap_or_else(PoisonError::into_inner).as_ref().and_then(|(_, keys)| keys.get(battle).cloned());
                let (Some(key), reader) = (key, self.simulated_reader()) else {
                    queue.push_back(AppEvent::Simulator(SimulatorEvent::Taken { token, result: Err(NO_RECORDING.into()) }));
                    return;
                };
                let Some(bench) = self.simulator.held() else {
                    queue.push_back(AppEvent::Simulator(SimulatorEvent::Taken { token, result: Err(NOT_LOADED.into()) }));
                    return;
                };
                self.pool.run_named(
                    "reading a recorded battle".into(),
                    move || {
                        let read = from_recording(reader.as_deref(), branch, |source| naval_record::battle(source, &key, hour)).flatten();
                        let result = read.map(|mut fought| {
                            bench.lab.settle(&mut fought.setup, &fought.bonuses);
                            Taken::Battle(Box::new(fought.setup))
                        });
                        told(SimulatorEvent::Taken { token, result })
                    },
                    move |why| told(SimulatorEvent::Taken { token, result: Err(why) }),
                );
            }
            SimulatorEffect::Fight { token, setup } => {
                let Some(bench) = self.simulator.held() else {
                    queue.push_back(AppEvent::Simulator(SimulatorEvent::Ended { token, failed: Some(NOT_LOADED.into()) }));
                    return;
                };
                let stop = self.simulator.begin(token);
                self.pool.run_each("simulating naval battles".into(), move |emit| {
                    let done = bench.lab.simulate(&setup, naval_lab::simulate::MOST_BATTLES, &stop, |report| emit(told(SimulatorEvent::Fought { token, report: Held::new(report) })));
                    emit(told(SimulatorEvent::Ended { token, failed: done.err().map(|error| error.to_string()) }));
                });
            }
            SimulatorEffect::Search { token, request } => {
                let Some(bench) = self.simulator.held() else {
                    queue.push_back(AppEvent::Simulator(SimulatorEvent::Ended { token, failed: Some(NOT_LOADED.into()) }));
                    return;
                };
                let stop = self.simulator.begin(token);
                self.pool.run_each("finding the best fleet".into(), move |emit| {
                    let done = bench.lab.search(&bench.catalogue, &request, &stop, |progress| {
                        emit(told(SimulatorEvent::Searched { token, progress: Held::new(progress) }));
                    });
                    emit(told(SimulatorEvent::Ended { token, failed: done.err().map(|error| error.to_string()) }));
                });
            }
            SimulatorEffect::Stop { token } => {
                if let Some(stop) = self.simulator.stops.remove(&token) {
                    stop.store(true, Ordering::Relaxed);
                }
            }
            SimulatorEffect::Copy(code) => {
                self.chrome.context().copy_text(code);
                self.post(About::Fact("simulator code".into()), COPIED.into(), Dismissal::BySender);
            }
            SimulatorEffect::Write(app_state::document::SaveEffect::Write { token, document }) => self.write(super::Doc::Simulator, token, *document, None),
        }
    }
}
