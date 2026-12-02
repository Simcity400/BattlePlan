use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listing {
    pub a: u32,
    pub b: u32,
    pub first: i32,
    pub last: i32,
}

pub fn is_at_war(a_owned_states: Option<i64>, b_owned_states: Option<i64>) -> bool {
    a_owned_states.is_some_and(|n| n > 0) || b_owned_states.is_some_and(|n| n > 0)
}

pub fn group_episodes(mut listings: Vec<Listing>) -> Vec<Vec<Listing>> {
    listings.sort_by_key(|listing| (listing.first, listing.a, listing.b));
    let mut groups: Vec<Vec<Listing>> = Vec::new();
    for listing in listings {
        let joined: Vec<usize> = groups
            .iter()
            .enumerate()
            .filter(|(_, group)| {
                group.iter().any(|other| {
                    (other.a == listing.a || other.a == listing.b || other.b == listing.a || other.b == listing.b)
                        && other.first <= listing.last.saturating_add(1)
                        && listing.first <= other.last.saturating_add(1)
                })
            })
            .map(|(index, _)| index)
            .collect();
        let mut merged = vec![listing];
        for index in joined.into_iter().rev() {
            merged.extend(groups.remove(index));
        }
        groups.push(merged);
    }
    for group in &mut groups {
        group.sort_by_key(|listing| (listing.first, listing.a, listing.b));
    }
    groups
}

pub fn side_spans(group: &[Listing]) -> BTreeMap<u32, (i32, i32)> {
    let mut spans = BTreeMap::<u32, (i32, i32)>::new();
    for listing in group {
        for holder in [listing.a, listing.b] {
            let span = spans.entry(holder).or_insert((listing.first, listing.last));
            span.0 = span.0.min(listing.first);
            span.1 = span.1.max(listing.last);
        }
    }
    spans
}

pub fn side_order(spans: &BTreeMap<u32, (i32, i32)>) -> Vec<u32> {
    let mut order: Vec<u32> = spans.keys().copied().collect();
    order.sort_by_key(|holder| (spans[holder].0, *holder));
    order
}

pub fn episode_id(first: i32, lead_slot: u32) -> String {
    format!("{first}:{lead_slot}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_wars_group_overlapping_touching_episodes_order_sides_and_check_state_predicate() {
        assert!(!is_at_war(None, None));
        assert!(!is_at_war(Some(0), Some(0)));
        assert!(!is_at_war(Some(-1), None));
        assert!(is_at_war(Some(1), Some(0)));
        assert!(is_at_war(None, Some(2)));

        let listings = vec![
            Listing { a: 1, b: 2, first: 10, last: 20 },
            Listing { a: 3, b: 4, first: 12, last: 22 },
            Listing { a: 2, b: 3, first: 21, last: 25 },
            Listing { a: 1, b: 2, first: 40, last: 50 },
        ];
        let groups = group_episodes(listings);
        assert_eq!(groups.len(), 2);

        let first_spans = side_spans(&groups[0]);
        assert_eq!(side_order(&first_spans), vec![1, 2, 3, 4]);
        assert_eq!(first_spans[&2], (10, 25));
        assert_eq!(episode_id(10, 1), "10:1");

        let second_spans = side_spans(&groups[1]);
        assert_eq!(side_order(&second_spans), vec![1, 2]);
        assert_eq!(second_spans[&1], (40, 50));
    }
}
