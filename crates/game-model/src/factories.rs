#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    NotRecorded,
    NotWhole,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub total_raw: Option<i64>,
    pub damaged_raw: Option<i64>,
    pub to_overlord: Option<i64>,
    pub to_others: Option<i64>,
}

fn read(value: Option<i64>) -> Result<i64, Unknown> {
    value.ok_or(Unknown::NotRecorded)
}

fn whole(raw: Option<i64>) -> Result<i64, Unknown> {
    i32::try_from(read(raw)? / 100_000).map(i64::from).map_err(|_| Unknown::NotWhole)
}

fn sum(values: impl IntoIterator<Item = Result<i64, Unknown>>) -> Result<i64, Unknown> {
    values.into_iter().try_fold(0i64, |sum, value| sum.checked_add(value?).ok_or(Unknown::NotWhole))
}

pub fn built(group: Group) -> Result<i64, Unknown> {
    whole(group.total_raw)
}

pub fn damaged(group: Group) -> Result<i64, Unknown> {
    whole(group.damaged_raw)
}

pub fn top_bar(group: Group) -> Result<i64, Unknown> {
    let kept = built(group)?.checked_sub(damaged(group)?).ok_or(Unknown::NotWhole)?;
    kept.checked_sub(sum([read(group.to_overlord), read(group.to_others)])?).ok_or(Unknown::NotWhole)
}

pub fn civilian_available(civilian: Group, withheld: [Option<i64>; 5]) -> Result<i64, Unknown> {
    top_bar(civilian)?.checked_sub(sum(withheld.map(read))?).ok_or(Unknown::NotWhole)
}

pub fn available(groups: [Group; 3], civilian_withheld: [Option<i64>; 5]) -> Result<i64, Unknown> {
    let [military, naval, civilian] = groups;
    sum([top_bar(military), top_bar(naval), civilian_available(civilian, civilian_withheld)])
}

#[cfg(test)]
mod tests {
    use super::{Group, Unknown, available, built, civilian_available, damaged, top_bar};

    fn group(total: i64, damaged: i64, to_overlord: i64, to_others: i64) -> Group {
        Group { total_raw: Some(total), damaged_raw: Some(damaged), to_overlord: Some(to_overlord), to_others: Some(to_others) }
    }

    #[test]
    fn available_factories_are_built_less_damaged_and_given_away_and_civilian_also_less_what_it_withholds() {
        let groups = [group(1_250_000, 199_999, 1, 0), group(300_000, 0, 0, 1), group(2_000_000, 100_000, 2, 1)];
        let withheld = [Some(3), Some(1), Some(0), Some(2), Some(1)];
        assert_eq!(available(groups, withheld), Ok((12 - 1 - 1) + (3 - 0 - 1) + (20 - 1 - 3 - 7)), "whole factories only: raw hundred-thousandths are truncated");
        assert_eq!(available([Group::default(); 3], [Some(0); 5]), Err(Unknown::NotRecorded), "a count not recorded leaves the figure not recorded, never zero");
        let mut late = groups;
        late[1].to_others = None;
        assert_eq!(available(late, withheld), Err(Unknown::NotRecorded));
        assert_eq!(available(groups, [Some(0), None, Some(0), Some(0), Some(0)]), Err(Unknown::NotRecorded), "what civilian factories withhold is part of the figure");
        let mut huge = groups;
        huge[0].total_raw = Some(i64::MAX);
        assert_eq!(available(huge, withheld), Err(Unknown::NotWhole), "a count past what the game shows is not a figure");
        assert_eq!(available([group(-300_000, 0, 0, 0), group(0, 0, 0, 0), group(0, 0, 0, 0)], [Some(0); 5]), Ok(-3), "the game's signed counts are kept as recorded");
    }

    #[test]
    fn each_group_gives_its_built_damaged_top_bar_and_available_counts() {
        let military = group(1_250_000, 199_999, 1, 0);
        let civilian = group(2_000_000, 100_000, 2, 1);
        let withheld = [Some(3), Some(1), Some(0), Some(2), Some(1)];
        assert_eq!((built(military), damaged(military), top_bar(military)), (Ok(12), Ok(1), Ok(10)));
        assert_eq!(top_bar(civilian), Ok(20 - 1 - 3), "the top bar does not take off what civilian factories withhold");
        assert_eq!(civilian_available(civilian, withheld), Ok(20 - 1 - 3 - 7));
        let unknown_damage = Group { damaged_raw: None, ..military };
        assert_eq!((built(unknown_damage), damaged(unknown_damage), top_bar(unknown_damage)), (Ok(12), Err(Unknown::NotRecorded), Err(Unknown::NotRecorded)), "built needs no damage");
        let huge = Group { to_overlord: Some(i64::MIN), ..military };
        assert_eq!(top_bar(huge), Err(Unknown::NotWhole), "a count given away past what the game shows is not a figure, never a wrapped one");
    }
}
