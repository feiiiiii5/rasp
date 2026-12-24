use std::collections::BTreeSet;

type Pair = ((usize, usize), (usize, usize));

fn of(row: &[usize]) -> BTreeSet<Pair> {
    let mut found = BTreeSet::new();
    for (left, first) in row.iter().enumerate() {
        for (right, second) in row.iter().enumerate().skip(left + 1) {
            _ = found.insert(((left, *first), (right, *second)));
        }
    }
    found
}

fn best(row: &[Option<usize>], at: usize, size: usize, open: &BTreeSet<Pair>) -> usize {
    (0..size)
        .max_by_key(|value| {
            let gained = row
                .iter()
                .enumerate()
                .filter_map(|(other, chosen)| chosen.map(|chosen| (other, chosen)))
                .filter(|(other, chosen)| {
                    let (a, b) = ((at, *value), (*other, *chosen));
                    open.contains(&if a < b { (a, b) } else { (b, a) })
                })
                .count();
            (gained, std::cmp::Reverse(*value))
        })
        .unwrap()
}

pub(crate) fn covering(sizes: &[usize]) -> Vec<Vec<usize>> {
    let mut open = BTreeSet::new();
    for (left, first) in sizes.iter().enumerate() {
        for (right, second) in sizes.iter().enumerate().skip(left + 1) {
            for a in 0..*first {
                for b in 0..*second {
                    _ = open.insert(((left, a), (right, b)));
                }
            }
        }
    }
    let mut rows = Vec::new();
    while let Some(((left, a), (right, b))) = open.first().copied() {
        let mut row = vec![None; sizes.len()];
        row[left] = Some(a);
        row[right] = Some(b);
        for at in 0..sizes.len() {
            if row[at].is_none() {
                row[at] = Some(best(&row, at, sizes[at], &open));
            }
        }
        let row: Vec<usize> = row.into_iter().flatten().collect();
        for pair in of(&row) {
            _ = open.remove(&pair);
        }
        rows.push(row);
    }
    rows
}

pub(crate) fn combinations(options: &[Vec<Vec<&'static str>>]) -> Vec<Vec<Vec<&'static str>>> {
    let sizes: Vec<usize> = options.iter().map(Vec::len).collect();
    covering(&sizes)
        .into_iter()
        .map(|row| {
            row.into_iter()
                .zip(options)
                .map(|(pick, values)| values[pick].clone())
                .collect()
        })
        .collect()
}

pub(crate) fn each<T: Send + Sync>(items: &[T], work: impl Fn(&T) + Send + Sync) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(2, |cores| cores.get().clamp(1, 4));
    std::thread::scope(|scope| {
        for _ in 0..threads.min(items.len()) {
            drop(scope.spawn(|| {
                while let Some(item) =
                    items.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    work(item);
                }
            }));
        }
    });
}

#[test]
fn every_pair_of_values_is_in_some_row() {
    let sizes = [7, 6, 2, 3, 2, 2, 5];
    let rows = covering(&sizes);
    let met: BTreeSet<Pair> = rows.iter().flat_map(|row| of(row)).collect();
    let mut wanted = 0;
    for (left, first) in sizes.iter().enumerate() {
        for second in sizes.iter().skip(left + 1) {
            wanted += first * second;
        }
    }
    assert_eq!(met.len(), wanted);
    assert!(rows.len() <= 60, "{} rows", rows.len());
}
