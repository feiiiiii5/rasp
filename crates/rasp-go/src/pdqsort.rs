use std::cmp::Ordering;

const MAX_INSERTION: usize = 12;
const SHORTEST_NINTHER: usize = 50;
const MAX_SWAPS: usize = 12;
const MAX_STEPS: usize = 5;
const SHORTEST_SHIFTING: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hint {
    Unknown,
    Increasing,
    Decreasing,
}

pub(crate) fn sort_by<T, F: FnMut(&T, &T) -> Ordering>(data: &mut [T], cmp: F) {
    let end = data.len();
    Sorter { data, cmp }.sort(0, end, bit_length(end));
}

const fn bit_length(value: usize) -> u32 {
    usize::BITS - value.leading_zeros()
}

struct Xorshift(u64);

impl Xorshift {
    const fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

struct Sorter<'a, T, F> {
    data: &'a mut [T],
    cmp: F,
}

impl<T, F: FnMut(&T, &T) -> Ordering> Sorter<'_, T, F> {
    fn less(&mut self, left: usize, right: usize) -> bool {
        (self.cmp)(&self.data[left], &self.data[right]) == Ordering::Less
    }

    fn swap(&mut self, left: usize, right: usize) {
        self.data.swap(left, right);
    }

    fn insertion_sort(&mut self, start: usize, end: usize) {
        for i in start + 1..end {
            let mut j = i;
            while j > start && self.less(j, j - 1) {
                self.swap(j, j - 1);
                j -= 1;
            }
        }
    }

    fn sift_down(&mut self, low: usize, high: usize, first: usize) {
        let mut root = low;
        loop {
            let mut child = 2 * root + 1;
            if child >= high {
                return;
            }
            if child + 1 < high && self.less(first + child, first + child + 1) {
                child += 1;
            }
            if !self.less(first + root, first + child) {
                return;
            }
            self.swap(first + root, first + child);
            root = child;
        }
    }

    fn heap_sort(&mut self, start: usize, end: usize) {
        let length = end - start;
        for i in (0..=(length - 1) / 2).rev() {
            self.sift_down(i, length, start);
        }
        for i in (0..length).rev() {
            self.swap(start, start + i);
            self.sift_down(0, i, start);
        }
    }

    fn sort(&mut self, mut start: usize, mut end: usize, mut limit: u32) {
        let mut was_balanced = true;
        let mut was_partitioned = true;
        loop {
            let length = end - start;
            if length <= MAX_INSERTION {
                self.insertion_sort(start, end);
                return;
            }
            if limit == 0 {
                self.heap_sort(start, end);
                return;
            }
            if !was_balanced {
                self.break_patterns(start, end);
                limit -= 1;
            }
            let (mut pivot, mut hint) = self.choose_pivot(start, end);
            if hint == Hint::Decreasing {
                self.data[start..end].reverse();
                pivot = (end - 1) - (pivot - start);
                hint = Hint::Increasing;
            }
            if was_balanced
                && was_partitioned
                && hint == Hint::Increasing
                && self.partial_insertion_sort(start, end)
            {
                return;
            }
            if start > 0 && !self.less(start - 1, pivot) {
                start = self.partition_equal(start, end, pivot);
                continue;
            }
            let (middle, already_partitioned) = self.partition(start, end, pivot);
            was_partitioned = already_partitioned;
            let (left_length, right_length) = (middle - start, end - middle);
            let balance_threshold = length / 8;
            if left_length < right_length {
                was_balanced = left_length >= balance_threshold;
                self.sort(start, middle, limit);
                start = middle + 1;
            } else {
                was_balanced = right_length >= balance_threshold;
                self.sort(middle + 1, end, limit);
                end = middle;
            }
        }
    }

    fn partition(&mut self, start: usize, end: usize, pivot: usize) -> (usize, bool) {
        self.swap(start, pivot);
        let (mut i, mut j) = self.shrink_to_misplaced(start, start + 1, end - 1);
        if i > j {
            self.swap(j, start);
            return (j, true);
        }
        while i <= j {
            self.swap(i, j);
            (i, j) = self.shrink_to_misplaced(start, i + 1, j - 1);
        }
        self.swap(j, start);
        (j, false)
    }

    fn shrink_to_misplaced(&mut self, pivot: usize, mut i: usize, mut j: usize) -> (usize, usize) {
        while i <= j && self.less(i, pivot) {
            i += 1;
        }
        while i <= j && !self.less(j, pivot) {
            j -= 1;
        }
        (i, j)
    }

    fn partition_equal(&mut self, start: usize, end: usize, pivot: usize) -> usize {
        self.swap(start, pivot);
        let (mut i, mut j) = (start + 1, end - 1);
        loop {
            while i <= j && !self.less(start, i) {
                i += 1;
            }
            while i <= j && self.less(start, j) {
                j -= 1;
            }
            if i > j {
                return i;
            }
            self.swap(i, j);
            i += 1;
            j -= 1;
        }
    }

    fn partial_insertion_sort(&mut self, start: usize, end: usize) -> bool {
        let mut i = start + 1;
        for _ in 0..MAX_STEPS {
            while i < end && !self.less(i, i - 1) {
                i += 1;
            }
            if i == end {
                return true;
            }
            if end - start < SHORTEST_SHIFTING {
                return false;
            }
            self.swap(i, i - 1);
            if i - start >= 2 {
                self.shift_left(i - 1);
            }
            if end - i >= 2 {
                self.shift_right(i + 1, end);
            }
        }
        false
    }

    fn shift_left(&mut self, from: usize) {
        for j in (1..=from).rev() {
            if !self.less(j, j - 1) {
                return;
            }
            self.swap(j, j - 1);
        }
    }

    fn shift_right(&mut self, from: usize, end: usize) {
        for j in from..end {
            if !self.less(j, j - 1) {
                return;
            }
            self.swap(j, j - 1);
        }
    }

    fn break_patterns(&mut self, start: usize, end: usize) {
        let length = end - start;
        if length < 8 {
            return;
        }
        let mut random = Xorshift(length as u64);
        let mask = (1_u64 << bit_length(length)) - 1;
        let center = start + (length / 4) * 2;
        for index in center - 1..=center + 1 {
            let mut other = (random.next() & mask) as usize;
            if other >= length {
                other -= length;
            }
            self.swap(index, start + other);
        }
    }

    fn choose_pivot(&mut self, start: usize, end: usize) -> (usize, Hint) {
        let length = end - start;
        let quarter = length / 4;
        let mut swaps = 0;
        let mut low = start + quarter;
        let mut middle = start + quarter * 2;
        let mut high = start + quarter * 3;
        if length >= 8 {
            if length >= SHORTEST_NINTHER {
                low = self.median(low - 1, low, low + 1, &mut swaps);
                middle = self.median(middle - 1, middle, middle + 1, &mut swaps);
                high = self.median(high - 1, high, high + 1, &mut swaps);
            }
            middle = self.median(low, middle, high, &mut swaps);
        }
        let hint = match swaps {
            0 => Hint::Increasing,
            MAX_SWAPS => Hint::Decreasing,
            _ => Hint::Unknown,
        };
        (middle, hint)
    }

    fn order(&mut self, left: usize, right: usize, swaps: &mut usize) -> (usize, usize) {
        if self.less(right, left) {
            *swaps += 1;
            (right, left)
        } else {
            (left, right)
        }
    }

    fn median(&mut self, low: usize, middle: usize, high: usize, swaps: &mut usize) -> usize {
        let (low, middle) = self.order(low, middle, swaps);
        let (middle, _) = self.order(middle, high, swaps);
        let (_, middle) = self.order(low, middle, swaps);
        middle
    }
}

#[cfg(test)]
mod tests {
    use super::sort_by;

    #[test]
    fn short_inputs_keep_equal_elements_in_order() {
        let mut data = [(2, 'a'), (1, 'b'), (2, 'c'), (1, 'd')];
        sort_by(&mut data, |x, y| x.0.cmp(&y.0));
        assert_eq!(data, [(1, 'b'), (1, 'd'), (2, 'a'), (2, 'c')]);
    }

    const REFERENCE: [usize; 20] = [
        9, 18, 15, 3, 12, 0, 6, 10, 7, 4, 13, 16, 1, 19, 8, 5, 11, 14, 2, 17,
    ];

    #[test]
    fn equal_elements_end_in_the_reference_permutation() {
        let mut data: Vec<(usize, usize)> = (0..20).map(|id| (id * 7 % 3, id)).collect();
        sort_by(&mut data, |x, y| x.0.cmp(&y.0));
        let ids: Vec<usize> = data.iter().map(|item| item.1).collect();
        assert_eq!(ids, REFERENCE);
    }

    #[test]
    fn long_inputs_are_sorted() {
        let mut data: Vec<u64> = (0..5000).map(|n| n * 7919 % 1009).collect();
        let mut expected = data.clone();
        expected.sort_unstable();
        sort_by(&mut data, Ord::cmp);
        assert_eq!(data, expected);
    }

    #[test]
    fn inconsistent_orderings_do_not_panic() {
        let mut data: Vec<u32> = (0..3000).collect();
        sort_by(&mut data, |x, y| {
            (x.wrapping_mul(31) ^ y).cmp(&(y.wrapping_mul(17) ^ x))
        });
        data.sort_unstable();
        assert_eq!(data, (0..3000).collect::<Vec<u32>>());
    }
}
