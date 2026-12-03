use crate::power_spending::format_fixed_trimmed;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GovernmentCauseLabel {
    Election,
    Coup,
    CivilWar,
    Effect,
    PeaceConference,
    Overlord,
    Console,
    Reset,
}

impl GovernmentCauseLabel {
    pub fn words(self) -> &'static str {
        match self {
            GovernmentCauseLabel::Election => "Election",
            GovernmentCauseLabel::Coup => "Coup",
            GovernmentCauseLabel::CivilWar => "Civil war",
            GovernmentCauseLabel::Effect => "Political event",
            GovernmentCauseLabel::PeaceConference => "Peace conference",
            GovernmentCauseLabel::Overlord => "Imposed by overlord",
            GovernmentCauseLabel::Console => "Console",
            GovernmentCauseLabel::Reset => "Scenario setup",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StabilityKind {
    Focus,
    Law,
    Advisor,
    Party,
    WarBegan,
    Capitulated,
    EnemyCapitulated,
    FactionFounded,
    FactionJoined,
    FactionLeft,
}

impl StabilityKind {
    pub const fn code(self) -> i64 {
        match self {
            StabilityKind::Focus => 0,
            StabilityKind::Law => 1,
            StabilityKind::Advisor => 2,
            StabilityKind::Party => 3,
            StabilityKind::WarBegan => 4,
            StabilityKind::Capitulated => 5,
            StabilityKind::EnemyCapitulated => 6,
            StabilityKind::FactionFounded => 7,
            StabilityKind::FactionJoined => 8,
            StabilityKind::FactionLeft => 9,
        }
    }

    pub const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            0 => StabilityKind::Focus,
            1 => StabilityKind::Law,
            2 => StabilityKind::Advisor,
            3 => StabilityKind::Party,
            4 => StabilityKind::WarBegan,
            5 => StabilityKind::Capitulated,
            6 => StabilityKind::EnemyCapitulated,
            7 => StabilityKind::FactionFounded,
            8 => StabilityKind::FactionJoined,
            9 => StabilityKind::FactionLeft,
            _ => return None,
        })
    }

    pub const fn priority(self) -> u8 {
        match self {
            StabilityKind::Capitulated => 0,
            StabilityKind::WarBegan => 1,
            StabilityKind::EnemyCapitulated => 2,
            StabilityKind::Party => 3,
            StabilityKind::Law => 4,
            StabilityKind::Advisor => 5,
            StabilityKind::FactionFounded | StabilityKind::FactionJoined | StabilityKind::FactionLeft => 6,
            StabilityKind::Focus => 7,
        }
    }

    pub const fn is_alert(self) -> bool {
        matches!(self, StabilityKind::WarBegan | StabilityKind::Capitulated | StabilityKind::EnemyCapitulated)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartyMarkerKind {
    GovernmentChange,
    Election,
    LeaderChange,
}

impl PartyMarkerKind {
    pub const fn code(self) -> i64 {
        match self {
            PartyMarkerKind::GovernmentChange => 0,
            PartyMarkerKind::Election => 1,
            PartyMarkerKind::LeaderChange => 2,
        }
    }

    pub const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            0 => PartyMarkerKind::GovernmentChange,
            1 => PartyMarkerKind::Election,
            2 => PartyMarkerKind::LeaderChange,
            _ => return None,
        })
    }

    pub const fn priority(self) -> u8 {
        match self {
            PartyMarkerKind::GovernmentChange => 0,
            PartyMarkerKind::Election => 1,
            PartyMarkerKind::LeaderChange => 2,
        }
    }
}

pub fn group_marker_title(lead: &str, count: usize) -> String {
    if count <= 1 {
        lead.to_owned()
    } else {
        format!("{lead} (+{})", count - 1)
    }
}

pub fn format_party_change(after: Option<&str>, before: Option<&str>, cause: Option<GovernmentCauseLabel>) -> (String, Option<String>) {
    let title = match (after, before) {
        (Some(a), Some(b)) => format!("{a} took power from {b}"),
        (Some(a), None) => format!("{a} took power"),
        (None, Some(b)) => format!("Government changed from {b}"),
        (None, None) => "Government changed".to_owned(),
    };
    let detail = cause.map(|c| format!("Cause: {}", c.words()));
    (title, detail)
}

pub fn format_leader_change(after: Option<&str>, before: Option<&str>) -> String {
    match (after, before) {
        (Some(a), Some(b)) => format!("{a} succeeded {b} as leader"),
        (Some(a), None) => format!("{a} became leader"),
        (None, Some(b)) => format!("Leader succeeded {b}"),
        (None, None) => "The leader changed".to_owned(),
    }
}

pub const ELECTION_HELD: &str = "Election held";

pub fn bop_range_side(min_raw: i64, max_raw: i64) -> i8 {
    if max_raw <= 0 {
        -1
    } else if min_raw >= 0 {
        1
    } else {
        0
    }
}

pub fn bop_interior_thresholds(ranges: &[(i64, i64)], min_raw: i64, max_raw: i64) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    for &(a, b) in ranges {
        for v in [a, b] {
            if v > min_raw && v < max_raw {
                out.push(v);
            }
        }
    }
    if min_raw < 0 && max_raw > 0 {
        out.push(0);
    }
    out.sort_unstable();
    out.dedup();
    out
}

pub fn format_threat_delta(raw_fixed5: i64) -> String {
    let sign = if raw_fixed5 > 0 { "+" } else { "" };
    format!("{sign}{}%", format_fixed_trimmed(raw_fixed5, 5))
}

pub fn format_threat_group(lead_reason: &str, lead_delta: Option<i64>, count: usize) -> (String, Option<String>) {
    let amount = lead_delta.map_or_else(|| "\u{2014}".to_owned(), format_threat_delta);
    let title = group_marker_title(&format!("{lead_reason} ({amount})"), count);
    let detail = (count > 1).then(|| format!("{count} threat events at this hour."));
    (title, detail)
}

#[cfg(test)]
mod tests {
    use super::{
        GovernmentCauseLabel, PartyMarkerKind, StabilityKind, bop_interior_thresholds, bop_range_side, format_leader_change, format_party_change, format_threat_delta,
        format_threat_group, group_marker_title,
    };

    #[test]
    fn party_and_leader_marker_wording_handles_missing_names() {
        assert_eq!(format_party_change(Some("Syndicalism"), Some("Republic"), Some(GovernmentCauseLabel::Coup)), ("Syndicalism took power from Republic".to_owned(), Some("Cause: Coup".to_owned())));
        assert_eq!(format_party_change(Some("Syndicalism"), None, None), ("Syndicalism took power".to_owned(), None));
        assert_eq!(format_party_change(None, None, None), ("Government changed".to_owned(), None));
        assert_eq!(format_leader_change(Some("A. Valen"), Some("B. Korr")), "A. Valen succeeded B. Korr as leader");
        assert_eq!(format_leader_change(None, None), "The leader changed");
    }

    #[test]
    fn stability_and_party_kind_codes_and_priorities_round_trip() {
        for k in [
            StabilityKind::Focus,
            StabilityKind::Law,
            StabilityKind::Advisor,
            StabilityKind::Party,
            StabilityKind::WarBegan,
            StabilityKind::Capitulated,
            StabilityKind::EnemyCapitulated,
            StabilityKind::FactionFounded,
            StabilityKind::FactionJoined,
            StabilityKind::FactionLeft,
        ] {
            assert_eq!(StabilityKind::from_code(k.code()), Some(k));
        }
        assert!(StabilityKind::WarBegan.priority() < StabilityKind::Focus.priority());
        assert_eq!(PartyMarkerKind::from_code(PartyMarkerKind::Election.code()), Some(PartyMarkerKind::Election));
        assert_eq!(group_marker_title("Focus: Industry", 1), "Focus: Industry");
        assert_eq!(group_marker_title("Focus: Industry", 3), "Focus: Industry (+2)");
    }

    #[test]
    fn bop_range_sides_and_thresholds_and_threat_deltas() {
        assert_eq!(bop_range_side(-100_000, -30_000), -1);
        assert_eq!(bop_range_side(-30_000, 30_000), 0);
        assert_eq!(bop_range_side(30_000, 100_000), 1);
        assert_eq!(bop_interior_thresholds(&[(-100_000, -30_000), (-30_000, 30_000), (30_000, 100_000)], -100_000, 100_000), vec![-30_000, 0, 30_000]);
        assert_eq!(format_threat_delta(250_000), "+2.5%");
        assert_eq!(format_threat_delta(-100_000), "\u{2212}1%");
        assert_eq!(format_threat_group("Border clash", Some(250_000), 1), ("Border clash (+2.5%)".to_owned(), None));
        assert_eq!(format_threat_group("Border clash", None, 1), ("Border clash (\u{2014})".to_owned(), None));
        assert_eq!(format_threat_group("Border clash", None, 3), ("Border clash (\u{2014}) (+2)".to_owned(), Some("3 threat events at this hour.".to_owned())));
    }
}
