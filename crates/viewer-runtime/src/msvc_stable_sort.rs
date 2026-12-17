
const INSERTION_MAX: usize = 32;
const STACK_SCRATCH_MAX: usize = 512;

pub fn sort<T: Copy>(values: &mut [T], less: impl FnMut(&T, &T) -> bool) {
    sort_with_scratch_alloc(values, true, try_reserve_scratch, less);
}


enum Scratch<T> {
    Stack {
        storage: [T; STACK_SCRATCH_MAX],
        len: usize,
    },
    Heap(Vec<T>),
}

impl<T: Copy> Scratch<T> {
    fn stack(seed: T) -> Self {
        Self::Stack {
            storage: [seed; STACK_SCRATCH_MAX],
            len: 0,
        }
    }

    fn capacity(&self) -> usize {
        match self {
            Self::Stack { .. } => STACK_SCRATCH_MAX,
            Self::Heap(buffer) => buffer.capacity(),
        }
    }

    fn as_slice(&self) -> &[T] {
        match self {
            Self::Stack { storage, len } => &storage[..*len],
            Self::Heap(buffer) => buffer.as_slice(),
        }
    }

    fn as_mut_slice(&mut self) -> &mut [T] {
        match self {
            Self::Stack { storage, len } => &mut storage[..*len],
            Self::Heap(buffer) => buffer.as_mut_slice(),
        }
    }

    fn copy_from_slice(&mut self, source: &[T]) {
        match self {
            Self::Stack { storage, len } => {
                storage[..source.len()].copy_from_slice(source);
                *len = source.len();
            }
            Self::Heap(buffer) => {
                buffer.clear();
                buffer.extend_from_slice(source);
            }
        }
    }
}

fn try_reserve_scratch<T: Copy>(capacity: usize) -> Option<Vec<T>> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(capacity).ok()?;
    Some(buffer)
}

fn acquire_scratch<T: Copy>(
    requested: usize,
    seed: T,
    use_stack_floor: bool,
    mut try_alloc: impl FnMut(usize) -> Option<Vec<T>>,
) -> Scratch<T> {
    if use_stack_floor && requested <= STACK_SCRATCH_MAX {
        return Scratch::stack(seed);
    }
    let min_heap = if use_stack_floor { STACK_SCRATCH_MAX } else { 0 };
    let mut capacity = requested;
    while capacity > min_heap {
        if let Some(mut buffer) = try_alloc(capacity) {
            buffer.clear();
            return Scratch::Heap(buffer);
        }
        capacity >>= 1;
    }
    if use_stack_floor {
        Scratch::stack(seed)
    } else {
        Scratch::Heap(Vec::new())
    }
}

fn sort_with_scratch_alloc<T: Copy>(
    values: &mut [T],
    use_stack_floor: bool,
    try_alloc: impl FnMut(usize) -> Option<Vec<T>>,
    mut less: impl FnMut(&T, &T) -> bool,
) {
    let count = values.len();
    if count <= INSERTION_MAX {
        insertion_sort(values, &mut less);
        return;
    }
    let half = count >> 1;
    let first = count - half;
    let mut buffer = acquire_scratch(first, values[0], use_stack_floor, try_alloc);
    stable_sort_with_buffer(values, &mut buffer, &mut less);
}

fn stable_sort_with_buffer<T: Copy>(
    values: &mut [T],
    buffer: &mut Scratch<T>,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let count = values.len();
    if count <= INSERTION_MAX {
        insertion_sort(values, less);
        return;
    }
    let half = count >> 1;
    let first = count - half;
    if first <= buffer.capacity() {
        buffered_merge_sort(&mut values[..first], buffer, less);
        buffered_merge_sort(&mut values[first..], buffer, less);
    } else {
        stable_sort_with_buffer(&mut values[..first], buffer, less);
        stable_sort_with_buffer(&mut values[first..], buffer, less);
    }
    inplace_merge(values, first, buffer, less);
}

fn insertion_sort<T: Copy>(values: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    for next in 1..values.len() {
        let value = values[next];
        if less(&value, &values[0]) {
            values.copy_within(0..next, 1);
            values[0] = value;
        } else {
            let mut hole = next;
            while less(&value, &values[hole - 1]) {
                values[hole] = values[hole - 1];
                hole -= 1;
            }
            values[hole] = value;
        }
    }
}

fn buffered_merge_sort<T: Copy>(
    values: &mut [T],
    buffer: &mut Scratch<T>,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let count = values.len();
    for chunk in values.chunks_mut(INSERTION_MAX) {
        insertion_sort(chunk, less);
    }
    if count <= INSERTION_MAX {
        return;
    }
    buffer.copy_from_slice(values);
    chunked_merge(values, buffer.as_mut_slice(), INSERTION_MAX, less);
    let mut chunk = INSERTION_MAX * 2;
    loop {
        chunked_merge(buffer.as_slice(), values, chunk, less);
        chunk *= 2;
        if count <= chunk {
            return;
        }
        chunked_merge(values, buffer.as_mut_slice(), chunk, less);
        chunk *= 2;
    }
}

fn chunked_merge<T: Copy>(
    source: &[T],
    dest: &mut [T],
    chunk: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let mut first = 0;
    let mut remaining = source.len();
    while chunk < remaining {
        remaining -= chunk;
        let second = chunk.min(remaining);
        remaining -= second;
        let last = first + chunk + second;
        merge_move(&source[first..last], chunk, &mut dest[first..last], less);
        first = last;
    }
    dest[first..].copy_from_slice(&source[first..]);
}

fn merge_move<T: Copy>(
    source: &[T],
    mid: usize,
    dest: &mut [T],
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let (mut left, mut right, mut out) = (0, mid, 0);
    loop {
        if less(&source[right], &source[left]) {
            dest[out] = source[right];
            out += 1;
            right += 1;
            if right == source.len() {
                dest[out..].copy_from_slice(&source[left..mid]);
                return;
            }
        } else {
            dest[out] = source[left];
            out += 1;
            left += 1;
            if left == mid {
                dest[out..].copy_from_slice(&source[right..]);
                return;
            }
        }
    }
}

fn inplace_merge<T: Copy>(
    values: &mut [T],
    mid: usize,
    buffer: &mut Scratch<T>,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let mut last = values.len();
    if mid == 0 || mid == last {
        return;
    }
    let mut first = 0;
    loop {
        if first == mid {
            return;
        }
        if less(&values[mid], &values[first]) {
            break;
        }
        first += 1;
    }
    let highest = mid - 1;
    loop {
        last -= 1;
        if mid == last {
            values[first..=mid].rotate_right(1);
            return;
        }
        if less(&values[last], &values[highest]) {
            break;
        }
    }
    last += 1;
    let (left, right) = (mid - first, last - mid);
    if left == 1 {
        values[first..last].rotate_left(1);
        return;
    }
    let values = &mut values[first..last];
    let capacity = buffer.capacity();
    if left <= right && left <= capacity {
        merge_buffer_left(values, left, buffer, less);
    } else if right < left && right <= capacity {
        merge_buffer_right(values, left, buffer, less);
    } else {
        let (left_split, right_split) = if left <= right {
            let left_split = left >> 1;
            let pivot = values[left_split];
            let right_split = lower_bound(&values[left..], &pivot, less);
            (left_split, right_split)
        } else {
            let right_split = right >> 1;
            let pivot = values[left + right_split];
            let left_split = upper_bound(&values[..left], &pivot, less);
            (left_split, right_split)
        };
        values[left_split..left + right_split].rotate_right(right_split);
        let merged_mid = left_split + right_split;
        inplace_merge(&mut values[..merged_mid], left_split, buffer, less);
        inplace_merge(&mut values[merged_mid..], left - left_split, buffer, less);
    }
}

fn lower_bound<T>(values: &[T], target: &T, less: &mut impl FnMut(&T, &T) -> bool) -> usize {
    let mut first = 0;
    let mut count = values.len();
    while count > 0 {
        let step = count >> 1;
        let mid = first + step;
        if less(&values[mid], target) {
            first = mid + 1;
            count -= step + 1;
        } else {
            count = step;
        }
    }
    first
}

fn upper_bound<T>(values: &[T], target: &T, less: &mut impl FnMut(&T, &T) -> bool) -> usize {
    let mut first = 0;
    let mut count = values.len();
    while count > 0 {
        let step = count >> 1;
        let mid = first + step;
        if less(target, &values[mid]) {
            count = step;
        } else {
            first = mid + 1;
            count -= step + 1;
        }
    }
    first
}

fn merge_buffer_left<T: Copy>(
    values: &mut [T],
    mid: usize,
    buffer: &mut Scratch<T>,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    buffer.copy_from_slice(&values[..mid]);
    let saved = buffer.as_slice();
    let left_last = saved.len() - 1;
    let (mut out, mut next, mut left) = (0, mid, 0);
    values[out] = values[next];
    out += 1;
    next += 1;
    loop {
        if less(&values[next], &saved[left]) {
            values[out] = values[next];
            out += 1;
            next += 1;
            if next == values.len() {
                values[out..].copy_from_slice(&saved[left..]);
                return;
            }
        } else {
            values[out] = saved[left];
            out += 1;
            left += 1;
            if left == left_last {
                values.copy_within(next.., out);
                let end = values.len() - 1;
                values[end] = saved[left_last];
                return;
            }
        }
    }
}

fn merge_buffer_right<T: Copy>(
    values: &mut [T],
    mid: usize,
    buffer: &mut Scratch<T>,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    buffer.copy_from_slice(&values[mid..]);
    let saved = buffer.as_slice();
    let mut last = values.len() - 1;
    values[last] = values[mid - 1];
    let mut left = mid - 2;
    let mut right = saved.len() - 1;
    loop {
        if less(&saved[right], &values[left]) {
            last -= 1;
            values[last] = values[left];
            if left == 0 {
                last -= 1;
                values[last] = saved[right];
                values[last - right..last].copy_from_slice(&saved[..right]);
                return;
            }
            left -= 1;
        } else {
            last -= 1;
            values[last] = saved[right];
            right -= 1;
            if right == 0 {
                last -= 1;
                values[last] = values[left];
                values.copy_within(0..left, last - left);
                values[0] = saved[0];
                return;
            }
        }
    }
}
