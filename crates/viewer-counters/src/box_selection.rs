use viewer_native_gui::counter_hovers::unit_hits::Kind;
use viewer_runtime::unit_handle::Unit;

pub(crate) const DRAG_START: f32 = 1.0;
pub(crate) const MIN_EXTENT: f32 = 30.0;

pub const THEATRE_NOT_RECORDED: &str =
    "unit selection: units' theatres are not recorded, so a box or a model click takes no division or railway gun";
pub const THEATRE_REFUSED: &str =
    "unit selection: a unit's theatre was refused when read, so a box or a model click takes no division or railway gun";
pub const THEATRE_UNREAD: &str =
    "unit selection: the hour's divisions or railway guns did not read, so a box or a model click takes none of them";
pub const THEATRE_ABSENT: &str =
    "unit selection: a unit is absent from the hour's rows, so a box or a model click takes no division or railway gun";

pub fn dragging(from: [f32; 2], at: [f32; 2]) -> bool {
    (at[0] - from[0]).hypot(at[1] - from[1]) >= DRAG_START
}

pub fn boxes(from: [f32; 2], to: [f32; 2]) -> bool {
    dragging(from, to) && (to[0] - from[0]).abs() + (to[1] - from[1]).abs() >= MIN_EXTENT
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Member {
    AirWing,
    Operative,
    Unit(Kind),
    Fleet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    StrategicAir,
    StrategicNavy,
    Operatives,
    Other,
}

pub fn order(mode: Mode, ctrl: bool) -> Vec<Member> {
    let mut order = match mode {
        Mode::StrategicAir => vec![Member::AirWing],
        Mode::Operatives => vec![Member::Operative],
        Mode::StrategicNavy | Mode::Other => Vec::new(),
    };
    let land = [Kind::Division, Kind::RailwayGun, Kind::TaskForce];
    let naval = [Kind::TaskForce, Kind::Division, Kind::RailwayGun];
    let units = if ctrl == (mode == Mode::StrategicNavy) { land } else { naval };
    order.extend(units.map(Member::Unit));
    order
}

pub struct Candidate<'a> {
    pub rect: [f32; 4],
    pub member: Member,
    pub members: &'a [u64],
    pub ours: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    pub member: Option<Member>,
    pub members: Vec<u64>,
    pub withheld: Option<&'static str>,
}

fn intersects(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[0] + b[2] && b[0] <= a[0] + a[2] && a[1] <= b[1] + b[3] && b[1] <= a[1] + a[3]
}

fn unselected(_: u64) -> bool {
    false
}

pub fn rect(from: [f32; 2], to: [f32; 2]) -> [f32; 4] {
    [from[0].min(to[0]), from[1].min(to[1]), (to[0] - from[0]).abs(), (to[1] - from[1]).abs()]
}

pub fn take(
    candidates: &[Candidate<'_>],
    area: [f32; 4],
    order: &[Member],
    shift: bool,
    selected: Option<(Member, &dyn Fn(u64) -> bool)>,
    anchor: Option<Unit>,
    theatre: &dyn Fn(Unit) -> Result<u64, &'static str>,
) -> Taken {
    let (start, admitted): (usize, &dyn Fn(u64) -> bool) = match selected.filter(|_| shift) {
        Some((member, admitted)) => match order.iter().position(|&kind| kind == member) {
            Some(at) => (at, admitted),
            None => return Taken::default(),
        },
        None => (0, &unselected),
    };
    let fixed = selected.is_some() && shift;
    for &member in &order[start..] {
        let mut members: Vec<u64> = Vec::new();
        for candidate in candidates.iter().filter(|candidate| {
            candidate.member == member && candidate.ours && intersects(candidate.rect, area)
        }) {
            for &handle in candidate.members {
                if !admitted(handle) && !members.contains(&handle) {
                    members.push(handle);
                }
            }
        }
        if members.is_empty() {
            if fixed {
                return Taken::default();
            }
            continue;
        }
        let mut withheld = None;
        if let Member::Unit(kind @ (Kind::Division | Kind::RailwayGun)) = member {
            let anchor = anchor.filter(|_| fixed).unwrap_or(kind.unit(members[0]));
            let theatres = members.iter().map(|&handle| theatre(kind.unit(handle))).collect::<Result<Vec<_>, _>>();
            match theatre(anchor).and_then(|home| Ok((home, theatres?))) {
                Ok((home, theatres)) => {
                    members = members.into_iter().zip(theatres).filter(|&(_, at)| at == home).map(|(handle, _)| handle).collect();
                }
                Err(why) => {
                    members.clear();
                    withheld = Some(why);
                }
            }
        }
        return Taken { member: Some(member), members, withheld };
    }
    Taken::default()
}
