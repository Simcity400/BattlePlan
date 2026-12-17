
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Entry {
    pub palette: u8,
    pub distance: f32,
    pub bucket: usize,
}

impl Entry {
    fn before(self, other: Self) -> bool {
        self.palette < other.palette
            || (self.palette == other.palette && self.distance < other.distance)
    }
}

pub(super) fn sort(rows: &mut [Entry]) {
    sort_budget(rows, rows.len());
}

fn sort_budget(mut rows: &mut [Entry], mut budget: usize) {
    loop {
        if rows.len() <= 32 {
            for next in 1..rows.len() {
                let value = rows[next];
                let mut hole = next;
                while hole > 0 && value.before(rows[hole - 1]) {
                    rows[hole] = rows[hole - 1];
                    hole -= 1;
                }
                rows[hole] = value;
            }
            return;
        }
        if budget == 0 {
            heap_sort(rows);
            return;
        }
        let (first, last) = partition(rows);
        budget = (budget >> 1) + (budget >> 2);
        if first < rows.len() - last {
            sort_budget(&mut rows[..first], budget);
            rows = &mut rows[last..];
        } else {
            sort_budget(&mut rows[last..], budget);
            rows = &mut rows[..first];
        }
    }
}

fn median(rows: &mut [Entry], first: usize, middle: usize, last: usize) {
    if rows[middle].before(rows[first]) {
        rows.swap(first, middle);
    }
    if rows[last].before(rows[middle]) {
        rows.swap(middle, last);
        if rows[middle].before(rows[first]) {
            rows.swap(first, middle);
        }
    }
}

fn partition(rows: &mut [Entry]) -> (usize, usize) {
    let length = rows.len();
    let middle = length / 2;
    if length >= 42 {
        let step = length / 8;
        median(rows, 0, step, 2 * step);
        median(rows, middle - step, middle, middle + step);
        median(rows, length - 1 - 2 * step, length - 1 - step, length - 1);
        median(rows, step, middle, length - 1 - step);
    } else {
        median(rows, 0, middle, length - 1);
    }
    let mut first = middle;
    let mut last = middle + 1;
    while first > 0 && !rows[first - 1].before(rows[first]) && !rows[first].before(rows[first - 1])
    {
        first -= 1;
    }
    while last < length && !rows[last].before(rows[first]) && !rows[first].before(rows[last]) {
        last += 1;
    }
    let mut right = last;
    let mut left = first;
    loop {
        while right < length {
            if !rows[first].before(rows[right]) {
                if rows[right].before(rows[first]) {
                    break;
                }
                rows.swap(last, right);
                last += 1;
            }
            right += 1;
        }
        while left > 0 {
            if !rows[left - 1].before(rows[first]) {
                if rows[first].before(rows[left - 1]) {
                    break;
                }
                first -= 1;
                rows.swap(first, left - 1);
            }
            left -= 1;
        }
        if left == 0 && right == length {
            return (first, last);
        }
        if left == 0 {
            if last != right {
                rows.swap(first, last);
            }
            last += 1;
            rows.swap(first, right);
            first += 1;
            right += 1;
        } else if right == length {
            left -= 1;
            first -= 1;
            rows.swap(left, first);
            last -= 1;
            rows.swap(first, last);
        } else {
            left -= 1;
            rows.swap(right, left);
            right += 1;
        }
    }
}

fn adjust(rows: &mut [Entry], top: usize, value: Entry) {
    let length = rows.len();
    let bottom_parent = (length - 1) / 2;
    let mut hole = top;
    while hole < bottom_parent {
        let right = 2 * hole + 2;
        let child = if rows[right].before(rows[right - 1]) {
            right - 1
        } else {
            right
        };
        rows[hole] = rows[child];
        hole = child;
    }
    if hole == bottom_parent && length.is_multiple_of(2) {
        rows[hole] = rows[length - 1];
        hole = length - 1;
    }
    while hole > top {
        let parent = (hole - 1) / 2;
        if !rows[parent].before(value) {
            break;
        }
        rows[hole] = rows[parent];
        hole = parent;
    }
    rows[hole] = value;
}

fn heap_sort(rows: &mut [Entry]) {
    for top in (0..rows.len() / 2).rev() {
        adjust(rows, top, rows[top]);
    }
    for last in (1..rows.len()).rev() {
        let value = rows[last];
        rows[last] = rows[0];
        adjust(&mut rows[..last], 0, value);
    }
}
