
use replay_data::rows::Recorded;

use super::{
    AirBaseRow, AirMissionInputRow, AirWingRow, Caps, FlightDefines, MissionCountry, Random,
    SteppedFamily, rig_key, scenario_name,
};

#[derive(Clone, Copy, Debug)]
pub(super) struct ScenarioWing<'a> {
    pub wing: &'a AirWingRow,
    pub inputs: &'a AirMissionInputRow,
    pub base: &'a AirBaseRow,
    pub mission_country: MissionCountry,
    pub country: u32,
    pub side: usize,
}

pub(super) const MISSILE_KIND: u8 = 15;
const LAUNCH_MISSION: u32 = 1 << 17;
const LAUNCH_DEFINITION: u64 = 1 << 33;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum LaunchKind {
    Mission,
    Definition,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct LaunchRequest<'a> {
    pub wing: ScenarioWing<'a>,
    pub kind: LaunchKind,
}

#[derive(Default)]
pub(super) struct RegionGroups<'a> {
    pub arrays: [[Vec<ScenarioWing<'a>>; 5]; 2],
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ScenarioDraw<'a> {
    pub batch: usize,
    pub attacker: ScenarioWing<'a>,
    pub defender: Option<ScenarioWing<'a>>,
    pub kind: u8,
    pub outcome: u8,
    pub province: Option<u32>,
}

type NavalSelector<'a, 's> =
    dyn Fn(&ScenarioWing<'a>, &mut Random) -> Result<(Option<u32>, u8), &'static str> + 's;

struct Scheduler<'a, 's> {
    region: u32,
    defines: FlightDefines,
    count: &'s dyn Fn(&ScenarioWing<'a>) -> Result<i32, &'static str>,
    naval: &'s NavalSelector<'a, 's>,
    random: &'s mut Random,
    caps: &'s mut Caps,
    diagnostics: &'s mut Vec<String>,
    draws: Vec<ScenarioDraw<'a>>,
    next_batch: usize,
    fighters_uncertain: bool,
    launches: Vec<LaunchRequest<'a>>,
}

impl<'a> Scheduler<'a, '_> {
    fn planes(&mut self, wing: &ScenarioWing<'a>) -> Option<i32> {
        match (self.count)(wing) {
            Ok(count) => Some(count),
            Err(reason) => {
                self.diagnostics.push(format!(
                    "wing {} scenario count omitted: {reason}",
                    wing.wing.id
                ));
                None
            }
        }
    }

    fn open(&self, kind: u8, outcome: u8, limit: usize) -> bool {
        self.caps
            .counts
            .get(&(self.region, rig_key(scenario_name(kind), outcome)))
            .copied()
            .unwrap_or(0)
            < limit
    }

    fn emit(&mut self, mut draw: ScenarioDraw<'a>, batches: usize) {
        draw.batch = self.next_batch;
        self.next_batch += 1;
        *self
            .caps
            .counts
            .entry((self.region, rig_key(scenario_name(draw.kind), draw.outcome)))
            .or_default() += batches;
        self.draws.extend(std::iter::repeat_n(draw, batches));
    }

    fn stepped(
        &mut self,
        wings: &mut Vec<ScenarioWing<'a>>,
        family: SteppedFamily,
        kinds: [u8; 2],
        counting_wings: bool,
    ) {
        while !wings.is_empty() {
            let before = wings.len();
            let wing = take(wings, self.random);
            let Some(planes) = self.planes(&wing) else {
                continue;
            };
            let units = family.sizing.units(planes);
            let triple = units >= family.sizing.triple;
            if !triple
                && if counting_wings {
                    before < family.single as usize
                } else {
                    units < family.single
                }
            {
                break;
            }
            let step = if triple {
                family.sizing.triple
            } else {
                family.single
            };
            let kind = kinds[usize::from(triple)];
            if !self.open(kind, 0, family.sizing.limit) {
                break;
            }
            self.emit(
                ScenarioDraw {
                    batch: 0,
                    attacker: wing,
                    defender: None,
                    kind,
                    outcome: 0,
                    province: matches!(kind, 19 | 20)
                        .then_some(wing.inputs.last_target_province as u32),
                },
                (units / step) as usize,
            );
        }
    }

    fn missiles(&mut self, wings: &mut Vec<ScenarioWing<'a>>, opposed: bool) {
        let family = match self.defines.missile {
            Ok(family) => family,
            Err(reason) => {
                if !wings.is_empty() {
                    self.diagnostics.push(format!(
                        "region {} omits {} base-equipment wings' missile scenarios and launch effects: {reason}",
                        self.region,
                        wings.len()
                    ));
                }
                return;
            }
        };
        while !wings.is_empty() {
            if !self.open(MISSILE_KIND, 0, family.limit) {
                break;
            }
            let wing = take(wings, self.random);
            let Some(planes) = self.planes(&wing) else {
                continue;
            };
            if planes <= 0 {
                continue;
            }
            let launch = if wing.wing.mission_mask & LAUNCH_MISSION != 0 {
                Some(opposed.then_some(LaunchKind::Mission))
            } else if wing.inputs.definition_map_flags & LAUNCH_DEFINITION != 0 {
                Some(Some(LaunchKind::Definition))
            } else {
                None
            };
            if let Some(kind) = launch {
                self.launches
                    .extend(kind.map(|kind| LaunchRequest { wing, kind }));
                continue;
            }
            let target = wing.inputs.last_target_province;
            for _ in 0..family.units(planes) {
                self.emit(
                    ScenarioDraw {
                        batch: 0,
                        attacker: wing,
                        defender: None,
                        kind: MISSILE_KIND,
                        outcome: 0,
                        province: (target != 0).then_some(target as u32),
                    },
                    1,
                );
            }
        }
    }

    fn fighters(&mut self, wings: &mut Vec<ScenarioWing<'a>>, side: usize) {
        while !wings.is_empty() {
            let before = wings.len();
            let wing = swap_selected(wings, self.random);
            let Some(planes) = self.planes(&wing) else {
                self.fighters_uncertain = true;
                wings.pop();
                continue;
            };
            let family = self.defines.fighter;
            let units = family.sizing.units(planes);
            let triple = units >= family.sizing.triple;
            let naval = side == 0 && wing.wing.mission_mask & 0x80 != 0;
            let (province, outcome) = if naval {
                match (self.naval)(&wing, self.random) {
                    Ok(choice) => choice,
                    Err(reason) => {
                        self.diagnostics.push(format!(
                            "wing {} naval-patrol scenario omitted: {reason}",
                            wing.wing.id
                        ));
                        self.fighters_uncertain = true;
                        wings.pop();
                        continue;
                    }
                }
            } else {
                (None, 0)
            };
            if !triple
                && if side == 0 && !naval {
                    before < family.single as usize
                } else {
                    units < family.single
                }
            {
                break;
            }
            wings.pop();
            let kind = (if naval { 16 } else { 0 }) + u8::from(triple);
            if !self.open(kind, outcome, family.sizing.limit) {
                break;
            }
            let step = if triple {
                family.sizing.triple
            } else {
                family.single
            };
            self.emit(
                ScenarioDraw {
                    batch: 0,
                    attacker: wing,
                    defender: None,
                    kind,
                    outcome,
                    province,
                },
                (units / step) as usize,
            );
        }
    }

    fn bombers(&mut self, wings: &mut Vec<ScenarioWing<'a>>) {
        while !wings.is_empty() {
            let wing = take(wings, self.random);
            let planes = wing.wing.planes;
            if planes <= 0 {
                continue;
            }
            let units = self.defines.bomber.units(planes);
            let kind = match bomber_kind(wing.wing, units, self.defines) {
                Ok(kind) => kind,
                Err(reason) => {
                    self.diagnostics.push(format!(
                        "wing {} bombing scenario omitted: {reason}",
                        wing.wing.id
                    ));
                    continue;
                }
            };
            if !self.open(kind, 0, self.defines.bomber.limit) {
                continue;
            }
            self.emit(
                ScenarioDraw {
                    batch: 0,
                    attacker: wing,
                    defender: None,
                    kind,
                    outcome: 0,
                    province: Some(wing.inputs.last_target_province as u32),
                },
                1,
            );
        }
    }

    fn divert_cas(&mut self, bombers: &mut Vec<ScenarioWing<'a>>) -> bool {
        let mut candidates = Vec::new();
        let mut weighted = 0i64;
        let mut planes_sum = 0i32;
        for wing in bombers.iter() {
            if wing.wing.mission_mask & 0x202 == 0 {
                continue;
            }
            let Some(planes) = self.planes(wing) else {
                return false;
            };
            if planes / self.defines.bomber.factor < self.defines.bomber_single {
                continue;
            }
            let ratio = match wing.inputs.cas_ratio_raw {
                Recorded::Value(Some(ratio)) => ratio,
                Recorded::Value(None) | Recorded::NotRecorded => {
                    self.diagnostics.push(format!("wing {} opposing bomber scenarios omitted: CAS mission probability is unavailable", wing.wing.id));
                    return false;
                }
            };
            candidates.push(*wing);
            weighted = weighted.wrapping_add(
                (i64::from(planes).wrapping_mul(100_000).wrapping_mul(ratio)) / 100_000,
            );
            planes_sum = planes_sum.wrapping_add(planes);
        }
        let ratio = cas_ratio(weighted, planes_sum);
        if i64::from(self.random.next_word() % 100_000) > ratio {
            return true;
        }
        while !candidates.is_empty() {
            if !self.open(4, 0, self.defines.bomber.limit) {
                break;
            }
            let wing = take(&mut candidates, self.random);
            bombers.retain(|candidate| !std::ptr::eq(candidate.inputs, wing.inputs));
            self.emit(
                ScenarioDraw {
                    batch: 0,
                    attacker: wing,
                    defender: None,
                    kind: 4,
                    outcome: 0,
                    province: Some(wing.inputs.last_target_province as u32),
                },
                1,
            );
        }
        true
    }

    fn opposed(
        &mut self,
        wings: &mut Vec<ScenarioWing<'a>>,
        fighters: &[ScenarioWing<'a>],
        kind: u8,
        outcome: u8,
    ) {
        let family = if kind == 12 {
            self.defines.bomber
        } else {
            self.defines.transport.sizing
        };
        while !wings.is_empty() && !fighters.is_empty() {
            if !self.open(kind, outcome, family.limit) {
                break;
            }
            let wing = take(wings, self.random);
            let fighter = fighters[self.random.next_word() as usize % fighters.len()];
            let Some(planes) = self.planes(&wing) else {
                continue;
            };
            self.emit(
                ScenarioDraw {
                    batch: 0,
                    attacker: fighter,
                    defender: Some(wing),
                    kind,
                    outcome,
                    province: Some(wing.inputs.last_target_province as u32),
                },
                family.units(planes) as usize,
            );
        }
    }

    fn dogfights(
        &mut self,
        a: &mut Vec<ScenarioWing<'a>>,
        b: &mut Vec<ScenarioWing<'a>>,
        outcome: u8,
    ) {
        let family = self.defines.dogfight;
        while !a.is_empty() && !b.is_empty() {
            let attacker = swap_selected(a, self.random);
            let defender = swap_selected(b, self.random);
            let Some(a_planes) = self.planes(&attacker) else {
                self.fighters_uncertain = true;
                a.pop();
                b.pop();
                continue;
            };
            let Some(b_planes) = self.planes(&defender) else {
                self.fighters_uncertain = true;
                a.pop();
                b.pop();
                continue;
            };
            let a_units = family.sizing.units(a_planes);
            let b_units = family.sizing.units(b_planes);
            let triple = a_units >= family.sizing.triple && b_units >= family.sizing.triple;
            if !triple && (a.len() < family.single as usize || b.len() < family.single as usize) {
                break;
            }
            a.pop();
            b.pop();
            let kind = 13 + u8::from(triple);
            if !self.open(kind, outcome, family.sizing.limit) {
                break;
            }
            let step = if triple {
                family.sizing.triple
            } else {
                family.single
            };
            let batches = (a_units.min(b_units) / step) as usize;
            self.emit(
                ScenarioDraw {
                    batch: 0,
                    attacker,
                    defender: Some(defender),
                    kind,
                    outcome,
                    province: None,
                },
                batches,
            );
        }
    }
}

impl<'a> Scheduler<'a, '_> {
    fn generated(self) -> Generated<'a> {
        Generated {
            draws: self.draws,
            launches: self.launches,
        }
    }
}

fn take<T: Copy>(wings: &mut Vec<T>, random: &mut Random) -> T {
    wings.swap_remove(random.next_word() as usize % wings.len())
}

fn swap_selected<T: Copy>(wings: &mut [T], random: &mut Random) -> T {
    let index = random.next_word() as usize % wings.len();
    let selected = wings[index];
    wings[index] = wings[wings.len() - 1];
    selected
}

fn cas_ratio(weighted: i64, planes: i32) -> i64 {
    let denominator = i64::from(planes) * 100_000;
    if denominator == 0 {
        return 0;
    }
    if (weighted as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
        return 0xffff_ffff;
    }
    weighted.wrapping_mul(100_000) / denominator
}

fn bomber_kind(wing: &AirWingRow, units: i32, defines: FlightDefines) -> Result<u8, &'static str> {
    let triple = u8::from(units >= defines.bomber.triple);
    if wing.mission_mask & 0x202 != 0 {
        return Ok(4 + triple);
    }
    if wing.mission_mask & 8 != 0 {
        let stat = match wing.strategic_bombing_raw {
            Recorded::Value(Some(stat)) => stat,
            Recorded::Value(None) | Recorded::NotRecorded => {
                return Err("selected strategic-bombing stat is unavailable");
            }
        };
        if stat >= defines.fire_threshold {
            return Ok(10 + triple);
        }
        if stat >= defines.carpet_threshold {
            return Ok(8 + triple);
        }
    }
    Ok(6 + triple)
}

fn dogfight_outcome(a: i64, b: i64) -> u8 {
    if a.wrapping_mul(110_000) / 100_000 < b {
        2
    } else if b.wrapping_mul(110_000) / 100_000 < a {
        3
    } else {
        1
    }
}

pub(super) struct Generated<'a> {
    pub draws: Vec<ScenarioDraw<'a>>,
    pub launches: Vec<LaunchRequest<'a>>,
}

#[expect(clippy::too_many_arguments, reason = "one region's groups, defines and history, plus the random state, caps and diagnostics it advances")]
pub(super) fn generate<'a>(
    region: u32,
    groups: RegionGroups<'a>,
    defines: FlightDefines,
    history: Result<[i64; 8], &'static str>,
    count: &dyn Fn(&ScenarioWing<'a>) -> Result<i32, &'static str>,
    random: &mut Random,
    caps: &mut Caps,
    diagnostics: &mut Vec<String>,
    naval: &NavalSelector<'a, '_>,
) -> Generated<'a> {
    let present = groups
        .arrays
        .each_ref()
        .map(|side| side[..4].iter().any(|array| !array.is_empty()));
    let [
        [
            mut bombers_a,
            mut fighters_a,
            mut missiles_a,
            mut transports_a,
            mut scouts,
        ],
        [
            mut bombers_b,
            mut fighters_b,
            mut missiles_b,
            mut transports_b,
            _,
        ],
    ] = groups.arrays;
    let mut scheduler = Scheduler {
        region,
        defines,
        count,
        naval,
        random,
        caps,
        diagnostics,
        draws: Vec::new(),
        next_batch: 0,
        fighters_uncertain: false,
        launches: Vec::new(),
    };
    scheduler.stepped(&mut scouts, defines.scout, [2, 3], true);
    scheduler.missiles(&mut missiles_a, present[1]);
    scheduler.missiles(&mut missiles_b, present[0]);
    if bombers_a.is_empty() && fighters_a.is_empty() {
        scheduler.fighters(&mut fighters_b, 1);
        scheduler.bombers(&mut bombers_b);
    } else if bombers_b.is_empty() && fighters_b.is_empty() {
        scheduler.fighters(&mut fighters_a, 0);
        scheduler.bombers(&mut bombers_a);
    } else if let Ok(channels) = history {
        let a_damage = channels[0].wrapping_add(channels[1]);
        let b_damage = channels[3].wrapping_add(channels[4]);
        if !bombers_a.is_empty() && !fighters_b.is_empty() && scheduler.divert_cas(&mut bombers_a) {
            scheduler.opposed(
                &mut bombers_a,
                &fighters_b,
                12,
                u8::from(b_damage < a_damage) + 1,
            );
        }
        if bombers_b.is_empty() || !fighters_a.is_empty() {
            if !bombers_b.is_empty() && scheduler.divert_cas(&mut bombers_b) {
                scheduler.opposed(
                    &mut bombers_b,
                    &fighters_a,
                    12,
                    u8::from(a_damage < b_damage) + 1,
                );
            }
            scheduler.dogfights(
                &mut fighters_a,
                &mut fighters_b,
                dogfight_outcome(channels[2], channels[5]),
            );
        }
    } else if let Err(reason) = history {
        scheduler.diagnostics.push(format!(
            "region {region} opposing aircraft scenarios omitted: {reason}"
        ));
        return scheduler.generated();
    }
    if scheduler.fighters_uncertain {
        scheduler.diagnostics.push(format!(
            "region {region} transport scenarios omitted: residual fighter arrays are unavailable"
        ));
        return scheduler.generated();
    }
    if transports_a.is_empty() && fighters_a.is_empty() {
        scheduler.stepped(&mut transports_b, defines.transport, [19, 20], false);
    } else if transports_b.is_empty() && fighters_b.is_empty() {
        scheduler.stepped(&mut transports_a, defines.transport, [19, 20], false);
    } else if let Ok(channels) = history {
        scheduler.opposed(
            &mut transports_a,
            &fighters_b,
            18,
            u8::from(channels[7] < channels[6]) + 1,
        );
        scheduler.opposed(
            &mut transports_b,
            &fighters_a,
            18,
            u8::from(channels[6] < channels[7]) + 1,
        );
    } else if let Err(reason) = history {
        scheduler.diagnostics.push(format!(
            "region {region} opposing transport scenarios omitted: {reason}"
        ));
    }
    scheduler.generated()
}
