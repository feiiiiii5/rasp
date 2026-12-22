use std::fs::File;
use std::ops::Range;

use twox_hash::XxHash3_64;

use super::Stamp;

const MAGIC: &[u8; 8] = b"RASPRC05";
const HEADER: usize = 32;
const NAMESPACE: usize = 16;
const HASH: usize = 8;
const RECORD: usize = 88;
const SUMMED: usize = 80;
const NEAR: usize = 16;
const PEEK: usize = 512;

#[derive(Debug, Clone, Copy)]
pub(super) struct Entry<'a> {
    pub(super) stamp: Stamp,
    pub(super) content: u128,
    pub(super) namespace: u128,
    pub(super) used: u32,
    pub(super) payload: &'a [u8],
}

#[derive(Debug, Clone)]
pub(super) struct Fresh {
    pub(super) stamp: Stamp,
    pub(super) content: u128,
    pub(super) namespace: u128,
    pub(super) used: u32,
    pub(super) payload: Box<[u8]>,
}

impl Fresh {
    pub(super) const fn entry(&self) -> Entry<'_> {
        Entry {
            stamp: self.stamp,
            content: self.content,
            namespace: self.namespace,
            used: self.used,
            payload: &self.payload,
        }
    }
}

type Record = [u8; RECORD];

fn field<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes
        .get(at..at + N)
        .and_then(|bytes| bytes.try_into().ok())
        .unwrap_or([0; N])
}

fn long(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(field(bytes, at))
}

fn short(bytes: &[u8], at: usize) -> usize {
    usize::try_from(u32::from_le_bytes(field(bytes, at))).unwrap_or(usize::MAX)
}

fn span(start: usize, count: usize, size: usize) -> Option<Range<usize>> {
    Some(start..start.checked_add(count.checked_mul(size)?)?)
}

fn data_span(record: &Record) -> Option<Range<usize>> {
    let start = usize::try_from(long(record, 0)).ok()?;
    span(start, short(record, 68).checked_add(short(record, 72))?, 1)
}

fn checksum(hash: u64, record: &Record, data: &[u8]) -> u64 {
    let seed = XxHash3_64::oneshot_with_seed(hash, record.get(..SUMMED).unwrap_or_default());
    XxHash3_64::oneshot_with_seed(seed, data)
}

fn unpacked<'a>(
    hash: u64,
    record: &Record,
    data: &'a [u8],
    namespaces: &[u128],
) -> Option<(&'a str, Entry<'a>)> {
    if long(record, SUMMED) != checksum(hash, record, data) {
        return None;
    }
    let (name, payload) = data.split_at_checked(short(record, 68))?;
    Some((
        std::str::from_utf8(name).ok()?,
        Entry {
            stamp: Stamp {
                size: long(record, 8),
                modified: i64::from_le_bytes(field(record, 16)),
                changed: i64::from_le_bytes(field(record, 24)),
                file: u128::from_le_bytes(field(record, 32)),
            },
            content: u128::from_le_bytes(field(record, 48)),
            used: u32::from_le_bytes(field(record, 64)),
            namespace: *namespaces.get(short(record, 76))?,
            payload,
        },
    ))
}

pub(super) fn hash(name: &str) -> u64 {
    XxHash3_64::oneshot(name.as_bytes())
}

fn guess(hash: u64, count: usize) -> usize {
    let scaled = (u128::from(hash) * count as u128) >> 64;
    usize::try_from(scaled).unwrap_or(0)
}

fn equal_range(hashes: &[[u8; HASH]], hash: u64) -> Range<usize> {
    let first = hashes.partition_point(|at| u64::from_le_bytes(*at) < hash);
    let same = hashes
        .iter()
        .skip(first)
        .take_while(|at| u64::from_le_bytes(**at) == hash)
        .count();
    first..first + same
}

#[derive(Debug, Default)]
struct Layout {
    count: usize,
    namespaces: Vec<u128>,
}

impl Layout {
    fn read(size: usize, read: impl Fn(Range<usize>) -> Option<Vec<u8>>) -> Option<Self> {
        let header = read(0..HEADER)?;
        if !header.starts_with(MAGIC) {
            return None;
        }
        let count = usize::try_from(long(&header, 16)).ok()?;
        let spaces = usize::try_from(long(&header, 24)).ok()?;
        let hashes = span(HEADER, spaces, NAMESPACE)?.end;
        if span(hashes, count, HASH + RECORD)?.end > size {
            return None;
        }
        let spaces = read(HEADER..hashes)?;
        if long(&header, 8) != header_sum(header.get(16..)?, &spaces) {
            return None;
        }
        let (namespaces, _) = spaces.as_chunks::<NAMESPACE>();
        Some(Self {
            count,
            namespaces: namespaces
                .iter()
                .copied()
                .map(u128::from_le_bytes)
                .collect(),
        })
    }

    const fn hashes_at(&self) -> usize {
        HEADER + self.namespaces.len() * NAMESPACE
    }

    const fn records_at(&self) -> usize {
        self.hashes_at() + self.count * HASH
    }
}

fn header_sum(counts: &[u8], namespaces: &[u8]) -> u64 {
    XxHash3_64::oneshot_with_seed(XxHash3_64::oneshot(counts), namespaces)
}

#[derive(Debug, Default)]
pub(super) struct Table {
    bytes: Vec<u8>,
    layout: Layout,
}

impl Table {
    pub(super) fn parse(bytes: Vec<u8>) -> Option<Self> {
        let layout = Layout::read(bytes.len(), |span| bytes.get(span).map(<[u8]>::to_vec))?;
        Some(Self { bytes, layout })
    }

    fn column<const N: usize>(&self, start: usize) -> &[[u8; N]] {
        self.bytes
            .get(start..start + self.layout.count * N)
            .map_or(&[], |column| column.as_chunks::<N>().0)
    }

    fn hashes(&self) -> &[[u8; HASH]] {
        self.column(self.layout.hashes_at())
    }

    fn records(&self) -> &[Record] {
        self.column(self.layout.records_at())
    }

    pub(super) const fn len(&self) -> usize {
        self.layout.count
    }

    fn unpacked(&self, hash: u64, record: &Record) -> Option<(&str, Entry<'_>)> {
        let data = self.bytes.get(data_span(record)?)?;
        unpacked(hash, record, data, &self.layout.namespaces)
    }

    pub(super) fn get(&self, hash: u64, name: &str) -> Option<Entry<'_>> {
        let hashes = self.hashes();
        let at = |index: usize| {
            hashes
                .get(index)
                .map_or(u64::MAX, |at| u64::from_le_bytes(*at))
        };
        let near = guess(hash, hashes.len());
        let mut low = near;
        let mut step = NEAR;
        while low > 0 && at(low) >= hash {
            low = low.saturating_sub(step);
            step *= 2;
        }
        let mut high = near;
        step = NEAR;
        while high < hashes.len() && at(high) <= hash {
            high = (high + step).min(hashes.len());
            step *= 2;
        }
        let same = equal_range(hashes.get(low..high.max(low))?, hash);
        self.records()
            .get(low + same.start..low + same.end)?
            .iter()
            .filter_map(|record| self.unpacked(hash, record))
            .find(|(found, _)| *found == name)
            .map(|(_, entry)| entry)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u64, &str, Entry<'_>)> {
        self.hashes()
            .iter()
            .zip(self.records())
            .filter_map(|(hash, record)| {
                let hash = u64::from_le_bytes(*hash);
                let (name, entry) = self.unpacked(hash, record)?;
                Some((hash, name, entry))
            })
    }

    pub(super) fn merged<'a>(
        &'a self,
        newer: &mut Vec<(u64, &'a str, Entry<'a>)>,
        oldest: u32,
    ) -> Vec<u8> {
        let key = |item: &(u64, &'a str, Entry<'a>)| (item.0, item.1);
        newer.sort_unstable_by(|a, b| key(a).cmp(&key(b)));
        let mut all = Vec::with_capacity(self.len().saturating_add(newer.len()));
        let mut rest = newer.iter().copied().peekable();
        for old in self.iter() {
            while let Some(new) = rest.next_if(|new| key(new) < key(&old)) {
                all.push(new);
            }
            all.push(rest.next_if(|new| key(new) == key(&old)).unwrap_or(old));
        }
        all.extend(rest);
        all.retain(|(_, _, entry)| {
            entry.used >= oldest && u32::try_from(entry.payload.len()).is_ok()
        });
        encode(&all)
    }
}

#[derive(Debug)]
pub(super) struct OnDisk {
    file: File,
    size: usize,
    layout: Layout,
}

pub(super) struct Found {
    hash: u64,
    record: Record,
    data: Vec<u8>,
}

pub(super) enum Peek {
    Found(Found),
    Absent,
    Unclear,
}

impl OnDisk {
    pub(super) fn open(path: &std::path::Path) -> Option<Self> {
        if !cfg!(unix) {
            return None;
        }
        let file = File::open(path).ok()?;
        let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
        let layout = Layout::read(size, |span| read_at(&file, span))?;
        Some(Self { file, size, layout })
    }

    pub(super) const fn len(&self) -> usize {
        self.layout.count
    }

    pub(super) fn whole(&self) -> Option<Table> {
        Table::parse(read_at(&self.file, 0..self.size)?)
    }

    pub(super) fn entry<'a>(&self, found: &'a Found) -> Option<Entry<'a>> {
        unpacked(
            found.hash,
            &found.record,
            &found.data,
            &self.layout.namespaces,
        )
        .map(|(_, entry)| entry)
    }

    fn rows<const N: usize>(&self, start: usize, rows: &Range<usize>) -> Option<Vec<[u8; N]>> {
        let bytes = read_at(&self.file, span(start + rows.start * N, rows.len(), N)?)?;
        Some(bytes.as_chunks::<N>().0.to_vec())
    }

    pub(super) fn peek(&self, hash: u64, name: &str) -> Peek {
        self.try_peek(hash, name).unwrap_or(Peek::Unclear)
    }

    fn try_peek(&self, hash: u64, name: &str) -> Option<Peek> {
        let count = self.layout.count;
        let near = guess(hash, count);
        let reach = PEEK.max(2 * count.isqrt());
        let window = near.saturating_sub(reach)..(near + reach).min(count);
        let hashes = self.rows::<HASH>(self.layout.hashes_at(), &window)?;
        let same = equal_range(&hashes, hash);
        if (same.start == 0 && window.start > 0) || (same.end == hashes.len() && window.end < count)
        {
            return None;
        }
        let rows = window.start + same.start..window.start + same.end;
        for record in self.rows::<RECORD>(self.layout.records_at(), &rows)? {
            let place = data_span(&record).filter(|place| place.end <= self.size);
            let Some(data) = place.and_then(|place| read_at(&self.file, place)) else {
                continue;
            };
            let found = Found { hash, record, data };
            if unpacked(hash, &found.record, &found.data, &self.layout.namespaces)
                .is_some_and(|(found, _)| found == name)
            {
                return Some(Peek::Found(found));
            }
        }
        Some(Peek::Absent)
    }
}

fn read_at(file: &File, span: Range<usize>) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(span.len()).ok()?;
    bytes.resize(span.len(), 0);
    let mut filled = 0;
    while let Some(rest) = bytes.get_mut(filled..).filter(|rest| !rest.is_empty()) {
        let at = u64::try_from(span.start.checked_add(filled)?).ok()?;
        match read_some_at(file, rest, at) {
            Ok(0) => return None,
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(bytes)
}

#[cfg(unix)]
fn read_some_at(file: &File, into: &mut [u8], at: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, into, at)
}

#[cfg(not(unix))]
fn read_some_at(_file: &File, _into: &mut [u8], _at: u64) -> std::io::Result<usize> {
    Err(std::io::ErrorKind::Unsupported.into())
}

fn encode(entries: &[(u64, &str, Entry<'_>)]) -> Vec<u8> {
    let mut spaces: Vec<u128> = entries
        .iter()
        .map(|(_, _, entry)| entry.namespace)
        .collect();
    spaces.sort_unstable();
    spaces.dedup();
    let data: usize = entries
        .iter()
        .map(|(_, name, entry)| name.len() + entry.payload.len())
        .sum();
    let start = HEADER + spaces.len() * NAMESPACE + entries.len() * (HASH + RECORD);
    let counts = [entries.len() as u64, spaces.len() as u64].map(u64::to_le_bytes);
    let packed_spaces: Vec<u8> = spaces
        .iter()
        .flat_map(|space| space.to_le_bytes())
        .collect();
    let sum = header_sum(counts.as_flattened(), &packed_spaces);
    let mut out = Vec::with_capacity(start + data);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&sum.to_le_bytes());
    out.extend_from_slice(counts.as_flattened());
    out.extend_from_slice(&packed_spaces);
    for (hash, _, _) in entries {
        out.extend_from_slice(&hash.to_le_bytes());
    }
    let mut data_at = start;
    let mut joined = Vec::new();
    for (hash, name, entry) in entries {
        joined.clear();
        joined.extend_from_slice(name.as_bytes());
        joined.extend_from_slice(entry.payload);
        let space = spaces.binary_search(&entry.namespace).unwrap_or(0);
        let small = |value: usize| u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes();
        let mut record: Record = [0; RECORD];
        let fields: [&[u8]; 10] = [
            &(data_at as u64).to_le_bytes(),
            &entry.stamp.size.to_le_bytes(),
            &entry.stamp.modified.to_le_bytes(),
            &entry.stamp.changed.to_le_bytes(),
            &entry.stamp.file.to_le_bytes(),
            &entry.content.to_le_bytes(),
            &entry.used.to_le_bytes(),
            &small(name.len()),
            &small(entry.payload.len()),
            &small(space),
        ];
        put(&mut record, 0, &fields.concat());
        let sum = checksum(*hash, &record, &joined);
        put(&mut record, SUMMED, &sum.to_le_bytes());
        out.extend_from_slice(&record);
        data_at += joined.len();
    }
    for (_, name, entry) in entries {
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(entry.payload);
    }
    out
}

fn put(record: &mut Record, at: usize, bytes: &[u8]) {
    if let Some(slot) = record.get_mut(at..at + bytes.len()) {
        slot.copy_from_slice(bytes);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn merge(table: &Table, entries: &BTreeMap<String, Fresh>, oldest: u32) -> Vec<u8> {
        let mut listed = entries
            .iter()
            .map(|(name, entry)| (hash(name), name.as_str(), entry.entry()))
            .collect();
        table.merged(&mut listed, oldest)
    }

    fn fresh(number: u32) -> Fresh {
        Fresh {
            stamp: Stamp {
                size: u64::from(number),
                modified: -i64::from(number),
                changed: i64::from(number) << 30,
                file: u128::from(number) << 80,
            },
            content: u128::MAX - u128::from(number),
            namespace: u128::from(number % 3),
            used: 100 + number,
            payload: format!("payload {number}").into_bytes().into(),
        }
    }

    fn same(entry: Entry<'_>, wanted: &Fresh) -> bool {
        entry.stamp == wanted.stamp
            && entry.content == wanted.content
            && entry.namespace == wanted.namespace
            && entry.used == wanted.used
            && entry.payload == &*wanted.payload
    }

    fn filled(count: u32) -> BTreeMap<String, Fresh> {
        (0..count)
            .map(|number| (format!("dir/f\u{e4}ile {number}.txt"), fresh(number)))
            .collect()
    }

    #[test]
    fn every_entry_is_found_again_and_no_other() {
        for count in [0, 1, 2, 17, 5000] {
            let entries = filled(count);
            let table = Table::parse(merge(&Table::default(), &entries, 0)).unwrap();
            assert_eq!(table.len(), entries.len());
            assert_eq!(table.iter().count(), entries.len());
            for (name, wanted) in &entries {
                assert!(
                    same(table.get(hash(name), name).unwrap(), wanted),
                    "{name} of {count}"
                );
            }
            for number in 0..200 {
                let name = format!("absent {number}");
                assert!(table.get(hash(&name), &name).is_none(), "{name}");
            }
        }
    }

    #[test]
    fn names_with_one_hash_are_told_apart() {
        let entries = [
            (7, "one", fresh(1)),
            (7, "three", fresh(3)),
            (7, "two", fresh(2)),
        ];
        let listed: Vec<(u64, &str, Entry<'_>)> = entries
            .iter()
            .map(|(hash, name, entry)| (*hash, *name, entry.entry()))
            .collect();
        let table = Table::parse(encode(&listed)).unwrap();
        for (hash, name, wanted) in &entries {
            assert!(same(table.get(*hash, name).unwrap(), wanted), "{name}");
        }
        assert!(table.get(7, "four").is_none());
        assert!(table.get(0, "one").is_none());
        assert!(table.get(u64::MAX, "one").is_none());
    }

    #[test]
    fn a_merge_replaces_keeps_and_expires() {
        let first = Table::parse(merge(&Table::default(), &filled(50), 0)).unwrap();
        let mut newer = fresh(3);
        newer.payload = Box::from(&b"newer"[..]);
        newer.used = 1000;
        let changed = BTreeMap::from([("dir/f\u{e4}ile 3.txt".to_owned(), newer.clone())]);
        let second = Table::parse(merge(&first, &changed, 120)).unwrap();
        let name = "dir/f\u{e4}ile 3.txt";
        assert!(same(second.get(hash(name), name).unwrap(), &newer));
        assert_eq!(second.len(), 31, "20 to 49 and the replaced entry");
    }

    #[cfg(unix)]
    #[test]
    fn a_peek_finds_what_the_whole_table_finds() {
        for count in [0, 1, 17, 5000] {
            let entries = filled(count);
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("table");
            std::fs::write(&path, merge(&Table::default(), &entries, 0)).unwrap();
            let disk = OnDisk::open(&path).unwrap();
            assert_eq!(disk.len(), entries.len());
            assert_eq!(disk.whole().unwrap().iter().count(), entries.len());
            for (name, wanted) in &entries {
                let Peek::Found(found) = disk.peek(hash(name), name) else {
                    panic!("{name} of {count} is missing");
                };
                assert!(same(disk.entry(&found).unwrap(), wanted), "{name}");
            }
            for number in 0..200 {
                let name = format!("absent {number}");
                assert!(matches!(disk.peek(hash(&name), &name), Peek::Absent));
            }
        }
    }

    #[test]
    fn a_damaged_byte_never_changes_an_entry() {
        let entries = filled(3);
        let whole = merge(&Table::default(), &entries, 0);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table");
        for at in 0..whole.len() {
            let mut damaged = whole.clone();
            damaged[at] ^= 0x10;
            std::fs::write(&path, &damaged).unwrap();
            let disk = OnDisk::open(&path);
            let table = Table::parse(damaged);
            assert_eq!(disk.is_some(), cfg!(unix) && table.is_some());
            let mut lost = 0;
            for (name, wanted) in &entries {
                match table.as_ref().and_then(|table| table.get(hash(name), name)) {
                    Some(entry) => assert!(same(entry, wanted), "{name}, byte {at}"),
                    None => lost += 1,
                }
                if let Some(disk) = &disk
                    && let Peek::Found(found) = disk.peek(hash(name), name)
                {
                    assert!(same(disk.entry(&found).unwrap(), wanted), "{name}, {at}");
                }
            }
            assert!(lost > 0, "byte {at} is not covered by a checksum");
        }
    }

    #[test]
    fn a_short_file_gives_only_whole_entries() {
        let entries = filled(3);
        let whole = merge(&Table::default(), &entries, 0);
        for end in 0..whole.len() {
            let Some(table) = Table::parse(whole[..end].to_vec()) else {
                continue;
            };
            for (name, wanted) in &entries {
                if let Some(entry) = table.get(hash(name), name) {
                    assert!(same(entry, wanted), "{name}, cut at {end}");
                }
            }
            assert!(table.iter().count() < entries.len(), "cut at {end}");
        }
        assert_eq!(Table::parse(whole).unwrap().iter().count(), 3);
    }
}
