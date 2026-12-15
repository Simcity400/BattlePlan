use super::{Array, Block, Country, Game, IDLER, IN_GAME_IDLER, Memory, Result, Snapshot};
use engine_projects::{
    cgraphical_map, cin_game_idler, nproject_cprogram as program, nproject_cprogram_status as status,
    special_facility_flags,
};
use engine_sites::Rva;
use replay_data::rows::{
    FacilityMapFlagRow, ProjectBreakthroughRow, ProjectProgramRow, ProjectScientistAssignment, Recorded, TableId,
    TableRows,
};
use std::collections::BTreeMap;

const COUNTRY_STATUS: usize = 0xf80;
const STATUS: Rva = Rva(0x43b7c70);
const STATUS_SECONDARY: Rva = Rva(0x43b7cb8);
const PROGRESS: Rva = Rva(0x449ec58);
const PROGRAM: Rva = Rva(0x43b57a0);
const OWNER: usize = 0x14;
const PROVINCE: usize = 0x18;
const APPLICATION: Rva = Rva(0x44703c0);
const MAP: Rva = Rva(0x43ecf10);
const GRAPHICS: Rva = Rva(0x43f0fe0);
type Status = Block<0x88>;
type Program = Block<{ program::UNREAD_PROTOTYPE_REWARDS + 4 }>;

impl Game {
    pub(super) fn projects(
        &self,
        countries: &[Country],
        links: Array,
        province_count: u32,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let statuses = self.project_statuses(countries, links);
        snapshot.scheduled(TableId::ProjectBreakthroughs, hour, full, || {
            let mut rows = Vec::new();
            for (owner, pointer, body) in statuses.as_ref().map_err(|&reason| reason)? {
                if body.pointer(status::BREAKTHROUGH)? != self.site(PROGRESS)? {
                    return Err("native project breakthrough type mismatch");
                }
                breakthroughs(self, *owner, *pointer, body, &mut rows)?;
            }
            Ok(TableRows::ProjectBreakthroughs(rows))
        });
        let programs = statuses.and_then(|statuses| {
            let mut programs = BTreeMap::new();
            for (_, _, body) in statuses {
                let list = Array::from_header(body.field(status::PROGRAMS)?, 8)
                    .ok_or("invalid native project program list")?;
                for pointer in self.read_slots(list)? {
                    let body = Program::read(self, pointer)?;
                    let id = body.field::<u32>(program::ID)?;
                    if body.pointer(0)? != self.site(PROGRAM)?
                        || body.field::<u32>(program::TYPE)? != program::REFERENCE_TYPE
                        || id == 0
                    {
                        return Err("native project program identity mismatch");
                    }
                    if body.field::<u32>(OWNER)? != body.field::<u32>(program::OWNER_COPY)?
                        || body.field::<u32>(PROVINCE)? != body.field::<u32>(program::PROVINCE_COPY)?
                        || body.field::<u32>(PROVINCE)? >= province_count
                    {
                        return Err("native project program owner or province mismatch");
                    }
                    let owner = body.field(OWNER)?;
                    let slot = links.element(owner, 4).ok_or("native project owner outside roster")?;
                    if self.field::<u32>(slot, 0)? == 0 {
                        return Err("native project owner missing from roster");
                    }
                    if let Some((old, _)) = programs.insert(id, (pointer, body))
                        && old != pointer
                    {
                        return Err("duplicate native project program identity");
                    }
                }
            }
            Ok(programs)
        });
        snapshot.record(
            TableId::FacilityMapFlags,
            programs
                .as_ref()
                .map_err(|&reason| reason)
                .and_then(|programs| self.facility_flags(programs, province_count)),
        );
        snapshot.scheduled(TableId::ProjectPrograms, hour, full, || {
            let mut rows = Vec::new();
            for (id, (pointer, body)) in programs? {
                let scientist = body.field(program::SCIENTIST_REFERENCE_TYPE)?;
                let mut assignments = Vec::new();
                let result = program::assignments(self, pointer, scientist, |assignment| {
                    assignments.push(ProjectScientistAssignment {
                        scientist: assignment.scientist,
                        target: assignment.target,
                        current: assignment.current,
                        timed: assignment.timed,
                    });
                    Ok(())
                });
                rows.push(ProjectProgramRow {
                    id,
                    owner: body.field(OWNER)?,
                    province: body.field(PROVINCE)?,
                    active_project: match body.field::<u8>(program::ACTIVE_FLAG)? {
                        0 => None,
                        1 => Some(body.field(program::ACTIVE_PROJECT_HANDLE)?),
                        _ => return Err("invalid native project presence flag"),
                    },
                    scientist,
                    unread_rewards: body.field(program::UNREAD_PROTOTYPE_REWARDS)?,
                    building: body.text(self, pointer, program::BUILDING)?,
                    assignments: Recorded::Value(result.ok().map(|()| assignments)),
                    facility: Recorded::NotRecorded,
                });
            }
            Ok(TableRows::ProjectPrograms(rows))
        });
    }

    fn project_statuses(&self, countries: &[Country], links: Array) -> Result<Vec<(u32, usize, Status)>> {
        let mut statuses = Vec::with_capacity(countries.len());
        for country in countries {
            let pointer = self.pointer(country.pointer, COUNTRY_STATUS)?;
            let body = Status::read(self, pointer)?;
            if body.pointer(0)? != self.site(STATUS)?
                || body.pointer(status::SECONDARY_VTABLE)? != self.site(STATUS_SECONDARY)?
            {
                return Err("native project status type mismatch");
            }
            let owner = body.field(status::OWNER)?;
            let slot = links
                .element(owner, 4)
                .ok_or("native project status owner outside roster")?;
            if self.field::<u32>(slot, 0)? != country.canonical_slot {
                return Err("native project status owner mismatch");
            }
            statuses.push((country.id, pointer, body));
        }
        Ok(statuses)
    }

    fn facility_flags(&self, programs: &BTreeMap<u32, (usize, Program)>, province_count: u32) -> Result<TableRows> {
        let idler = self.pointer(self.site(IDLER)?, 0)?;
        self.check(idler, IN_GAME_IDLER, "native facilities outside campaign")?;
        let delegate = self.pointer(idler, cin_game_idler::MAP_DELEGATE)?;
        self.check(delegate, APPLICATION, "native map delegate type mismatch")?;
        let map = self.pointer(delegate, cin_game_idler::GRAPHICAL_MAP)?;
        self.check(map, MAP, "native graphical map type mismatch")?;
        let graphics = self.array(map, cgraphical_map::PROVINCE_GRAPHICS, 8)?;
        if graphics.count != province_count {
            return Err("native graphical map differs from province roster");
        }
        let mut rows = Vec::new();
        for (_, program) in programs.values() {
            let province = program.field(PROVINCE)?;
            if province == 0 {
                continue;
            }
            let slot = graphics
                .element(province, 8)
                .ok_or("native project outside province graphics")?;
            let node = self.pointer(slot, 0)?;
            self.check(node, GRAPHICS, "native province graphics type mismatch")?;
            let flag = self.field(node, special_facility_flags::FACILITY_FLAG)?;
            if flag != 0 {
                rows.push(FacilityMapFlagRow { province, flag });
            }
        }
        rows.sort_unstable_by_key(|row| row.province);
        rows.dedup_by_key(|row| row.province);
        Ok(TableRows::FacilityMapFlags(rows))
    }
}

// libstdc++ stores the sentinel inside the map and uses null child links.
// Check parent links, size, ordering and both extrema before publishing the table.
fn breakthroughs(
    memory: &impl Memory,
    owner: u32,
    status_pointer: usize,
    status: &Status,
    output: &mut Vec<ProjectBreakthroughRow>,
) -> Result<()> {
    const HEADER: usize = status::BREAKTHROUGH + 0x10;
    const PARENT: usize = 8;
    const LEFT: usize = 16;
    const RIGHT: usize = 24;
    const KEY: usize = 32;
    const POINTS: usize = 36;
    let header = status_pointer
        .checked_add(HEADER)
        .ok_or("native breakthrough header overflow")?;
    let mut pointer = status.pointer(HEADER + PARENT)?;
    let minimum = status.pointer(HEADER + LEFT)?;
    let maximum = status.pointer(HEADER + RIGHT)?;
    let count = status.field::<u64>(HEADER + 32)?;
    let mut parent = header;
    let mut last = header;
    let mut previous = None;
    let mut stack = Vec::new();
    let mut seen = 0_u64;
    while pointer != 0 || !stack.is_empty() {
        while pointer != 0 {
            if seen == count || pointer == header {
                return Err("native breakthrough tree exceeds its size");
            }
            let node =
                Block::<40>(engine_native_memory::read(memory, pointer).ok_or("native breakthrough node unreadable")?);
            if node.pointer(PARENT)? != parent {
                return Err("native breakthrough parent mismatch");
            }
            seen += 1;
            parent = pointer;
            pointer = node.pointer(LEFT)?;
            stack.push((parent, node));
        }
        let (address, node) = stack.pop().ok_or("missing native breakthrough node")?;
        let key = node.field::<i32>(KEY)?;
        if previous.is_none() && address != minimum || previous.is_some_and(|prior| prior >= key) {
            return Err("native breakthrough specializations out of order");
        }
        previous = Some(key);
        output.push(ProjectBreakthroughRow {
            owner,
            specialization: key as u32,
            points: node.field(POINTS)?,
        });
        last = address;
        parent = address;
        pointer = node.pointer(RIGHT)?;
    }
    if seen != count || last != maximum || (seen == 0 && minimum != header) {
        return Err("native breakthrough tree incomplete");
    }
    Ok(())
}

#[test]
fn recorder_oracle_native_breakthroughs_keep_zero_points_and_refuse_partial_trees() {
    use engine_native_memory::memory::SliceMemory;
    let mut status = Block([0; size_of::<Status>()]);
    let mut nodes = [0; 80];
    status.0[0x68..0x70].copy_from_slice(&0x1000_u64.to_le_bytes());
    status.0[0x70..0x78].copy_from_slice(&0x1028_u64.to_le_bytes());
    status.0[0x78..0x80].copy_from_slice(&0x1000_u64.to_le_bytes());
    status.0[0x80] = 2;
    nodes[8..16].copy_from_slice(&0x860_u64.to_le_bytes());
    nodes[16..24].copy_from_slice(&0x1028_u64.to_le_bytes());
    nodes[32] = 9;
    nodes[36..40].copy_from_slice(&6000_i32.to_le_bytes());
    nodes[48..56].copy_from_slice(&0x1000_u64.to_le_bytes());
    nodes[72] = 7;
    let read = |status: &Status, bytes: &[u8]| {
        let mut rows = Vec::new();
        breakthroughs(&SliceMemory { base: 0x1000, bytes }, 5, 0x800, status, &mut rows)?;
        Ok::<_, &'static str>(rows)
    };
    let rows = read(&status, &nodes).unwrap();
    assert_eq!(
        rows,
        [
            ProjectBreakthroughRow {
                owner: 5,
                specialization: 7,
                points: 0
            },
            ProjectBreakthroughRow {
                owner: 5,
                specialization: 9,
                points: 6000
            },
        ]
    );
    assert!(read(&status, &nodes[..79]).is_err());
    nodes[72] = 9;
    assert!(read(&status, &nodes).is_err());
    nodes[72] = 7;
    status.0[0x80] = 1;
    assert!(read(&status, &nodes).is_err());
}
