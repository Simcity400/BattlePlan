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

pub fn kept(group: Group) -> Result<i64, Unknown> {
    let kept = built(group)?.checked_sub(damaged(group)?).ok_or(Unknown::NotWhole)?;
    kept.checked_sub(sum([read(group.to_overlord), read(group.to_others)])?).ok_or(Unknown::NotWhole)
}

pub(crate) fn civilian_available(civilian: Group, withheld: [Option<i64>; 5]) -> Result<i64, Unknown> {
    kept(civilian)?.checked_sub(sum(withheld.map(read))?).ok_or(Unknown::NotWhole)
}

pub fn available(groups: [Group; 3], civilian_withheld: [Option<i64>; 5]) -> Result<i64, Unknown> {
    let [military, naval, civilian] = groups;
    sum([kept(military), kept(naval), civilian_available(civilian, civilian_withheld)])
}
