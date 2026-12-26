//! Finds the zips in a file, and what's in them.

use crate::inflate::inflate;
use std::ops::Range;

pub const CANT_OPEN: &str = "packed in a way blabs can't open";

/// A file inside another one.
pub struct Entry {
    pub name: String,
    /// How big it says it is.
    pub size: u64,
    /// Where its name and other details are kept.
    pub details: Vec<Range<usize>>,
    /// Where it is, still packed.
    pub packed: Range<usize>,
    pub how: How,
    /// Who packed it, if that was kept.
    pub owner: String,
}

/// How a file is packed.
pub enum How {
    /// It isn't.
    Plain,
    Zip {
        method: u16,
        locked: bool,
        check: u32,
    },
    /// It's a link, to here.
    Link(String),
}

impl Entry {
    pub fn is_folder(&self) -> bool {
        self.name.ends_with('/')
    }

    /// What was put in, or why it can't be had.
    pub fn unpack(&self, data: &[u8]) -> Result<Vec<u8>, &'static str> {
        let packed = &data[self.packed.clone()];
        let (out, check) = match &self.how {
            How::Plain => return Ok(packed.to_vec()),
            How::Link(to) => return Ok(to.clone().into_bytes()),
            How::Zip { locked: true, .. } => return Err("needs a password"),
            How::Zip { method: 0, check, .. } => (packed.to_vec(), check),
            How::Zip { method: 8, check, .. } => (inflate(packed, self.size as usize).map_err(|_| "damaged")?.0, check),
            How::Zip { .. } => return Err(CANT_OPEN),
        };
        if out.len() as u64 == self.size && crc(&out) == *check {
            Ok(out)
        } else {
            Err("damaged")
        }
    }
}

/// Every file in every zip in `data`. A zip can have a program in front of it, or be in the middle of one.
/// If part of a zip makes no sense, there's an error for it too.
pub fn entries(data: &[u8]) -> (Vec<Entry>, Option<&'static str>) {
    let (mut entries, mut problem) = (Vec::new(), None);
    // A zip is read from its end, where the list of files is.
    let mut before = data.len();
    while let Some(end) = data[..before].windows(4).rposition(|w| w == b"PK\x05\x06") {
        before = end;
        let Some((list, start)) = find_list(data, end) else { continue };
        let first = entries.len();
        let mut at = list.start;
        while at < list.end {
            let Some((entry, next)) = read_entry(data, at, start) else {
                problem = Some("part of the zip is damaged");
                break;
            };
            entries.push(entry);
            at = next;
        }
        // Anything before this in the same zip is packed inside it, and is looked at once it's unpacked.
        before = entries[first..].iter().map(|e: &Entry| e.details[0].start).min().unwrap_or(end).min(list.start);
    }
    if entries.is_empty() && data.starts_with(b"PK\x03\x04") {
        problem = Some("looks like a zip, but it's damaged");
    }
    // The first of an entry's details is right in front of it. No two files share the same bytes unless it's a trick to make a small zip unpack to a huge one.
    entries.sort_by_key(|e| e.details[0].start);
    let mut end = 0;
    entries.retain(|e| {
        let apart = e.details[0].start >= end;
        if apart {
            end = e.packed.end;
        } else {
            problem = Some("files in the zip overlap");
        }
        apart
    });
    (entries, problem)
}

/// Where the list of files is, and which byte the zip counts from, given where its end record is.
fn find_list(data: &[u8], end: usize) -> Option<(Range<usize>, usize)> {
    let (mut size, mut offset) = (number(data, end + 12, 4)?, number(data, end + 16, 4)?);
    let mut list_end = end;
    // Over 4 GB or 65,535 files, the real numbers are in a bigger record just before this one.
    if end >= 76 && data[end - 20..].starts_with(b"PK\x06\x07") && data[end - 76..].starts_with(b"PK\x06\x06") {
        list_end = end - 76;
        (size, offset) = (number(data, list_end + 40, 8)?, number(data, list_end + 48, 8)?);
    }
    let list = list_end.checked_sub(size.try_into().ok()?)?..list_end;
    let start = list.start.checked_sub(offset.try_into().ok()?)?;
    // Any program that can read zips has these four letters in it, so make sure there's a list.
    data[list.clone()].starts_with(b"PK\x01\x02").then_some((list, start))
}

/// The file listed at `at`, and where the next one is.
fn read_entry(data: &[u8], at: usize, start: usize) -> Option<(Entry, usize)> {
    let n = |offset, len| number(data, at + offset, len);
    if !data.get(at..)?.starts_with(b"PK\x01\x02") {
        return None;
    }
    let (flags, method, check) = (n(8, 2)?, n(10, 2)?, n(16, 4)?);
    let name = at + 46..at + 46 + n(28, 2)? as usize;
    let extra = name.end..name.end + n(30, 2)? as usize;
    let next = extra.end + n(32, 2)? as usize;

    // Numbers too big for four bytes are all ones here, and the real ones are in the extra part, in this order.
    let mut big = big_numbers(data.get(extra.clone())?).as_chunks::<8>().0.iter();
    let mut real = |n: u64| match n {
        0xffff_ffff => number(big.next()?, 0, 8),
        n => Some(n),
    };
    let (size, packed, offset) = (real(n(24, 4)?)?, real(n(20, 4)?)?, real(n(42, 4)?)?);

    let header = start.checked_add(offset.try_into().ok()?)?;
    if !data.get(header..)?.starts_with(b"PK\x03\x04") {
        return None;
    }
    let from = header + 30 + number(data, header + 26, 2)? as usize + number(data, header + 28, 2)? as usize;
    let to = from.checked_add(packed.try_into().ok()?)?;
    data.get(from..to)?;
    let entry = Entry {
        // Some Windows programs write these with backslashes.
        name: String::from_utf8_lossy(data.get(name)?).replace('\\', "/"),
        size,
        details: vec![header..from, at..extra.end],
        packed: from..to,
        how: How::Zip { method: method as u16, locked: flags & 1 == 1, check: check as u32 },
        owner: String::new(),
    };
    Some((entry, next))
}

/// The extra part is a row of records, each with a type and a length. Type 1 has the big numbers.
fn big_numbers(mut extra: &[u8]) -> &[u8] {
    while let (Some(kind), Some(len)) = (number(extra, 0, 2), number(extra, 2, 2)) {
        let Some(record) = extra.get(4..4 + len as usize) else { break };
        if kind == 1 {
            return record;
        }
        extra = &extra[4 + len as usize..];
    }
    &[]
}

/// The number `len` bytes long at `at`, lowest byte first.
pub fn number(data: &[u8], at: usize, len: usize) -> Option<u64> {
    Some(data.get(at..at.checked_add(len)?)?.iter().rev().fold(0, |n, &b| n << 8 | b as u64))
}

/// CRC-32, which zips keep for each file to show it came out right.
pub fn crc(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let (mut n, mut bit) = (i as u32, 0);
            while bit < 8 {
                n = if n & 1 == 1 { n >> 1 ^ 0xedb8_8320 } else { n >> 1 };
                bit += 1;
            }
            table[i] = n;
            i += 1;
        }
        table
    };
    !data.iter().fold(!0, |crc, &b| crc >> 8 ^ TABLE[(crc as u8 ^ b) as usize])
}
