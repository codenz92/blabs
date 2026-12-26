//! Reads tar, which most things for Linux come in. It's files one after another, each with a header in front.

use crate::zip::{Entry, How};
use std::ops::Range;

/// Everything is padded to fill blocks of this size.
const BLOCK: usize = 512;

/// Every file in `data`, if it's a tar. If part of it makes no sense, there's an error too.
pub fn entries(data: &[u8]) -> (Vec<Entry>, Option<&'static str>) {
    let (mut entries, mut at) = (Vec::new(), 0);
    let mut long = Long::default();
    // It ends with empty blocks.
    while data[at.min(data.len())..].iter().take(BLOCK).any(|&b| b != 0) {
        let header = data.get(at..at + BLOCK);
        let Some((next, entry)) = header.and_then(|header| read_entry(data, header, at, &mut long)) else {
            let problem = (!entries.is_empty()).then_some("part of the tar is damaged");
            return (entries, problem);
        };
        entries.extend(entry);
        at = next;
    }
    (entries, None)
}

/// Details of the next file that didn't fit in its header, so were put in front of it.
#[derive(Default)]
struct Long {
    name: Option<String>,
    link: Option<String>,
    user: Option<String>,
    group: Option<String>,
    size: Option<u64>,
    details: Vec<Range<usize>>,
}

/// Where the next header is, and the file this one is for, if it's for a file.
fn read_entry(data: &[u8], header: &[u8], at: usize, long: &mut Long) -> Option<(usize, Option<Entry>)> {
    // The header adds up to a number that's kept in it, with that number itself counted as spaces.
    let sum: u64 = header.iter().enumerate().map(|(i, &b)| if (148..156).contains(&i) { 32 } else { b as u64 }).sum();
    if number(&header[148..156])? != sum {
        return None;
    }
    let kind = header[156];
    let mut start = at + BLOCK;
    if kind == b'S' {
        // Files with gaps in can have more blocks of header, to say where the gaps are.
        let mut more = header[482];
        while more == 1 {
            more = *data.get(start + 504)?;
            start += BLOCK;
        }
    }
    let size = match kind {
        b'1'..=b'6' => 0, // links, devices, folders and pipes
        b'L' | b'K' | b'x' | b'g' => number(&header[124..136])?,
        _ => long.size.map_or_else(|| number(&header[124..136]), Some)?,
    };
    let body = start..start.checked_add(size.try_into().ok()?)?;
    let content = data.get(body.clone())?;
    let next = body.end.checked_next_multiple_of(BLOCK)?;

    match kind {
        b'L' | b'K' => {
            let text = Some(text(content));
            *(if kind == b'L' { &mut long.name } else { &mut long.link }) = text;
            long.details.extend([at..start, body]);
            return Some((next, None));
        }
        b'x' => {
            long.details.push(at..start);
            read_records(content, body.start, long)?;
            return Some((next, None));
        }
        b'g' => return Some((next, None)),
        _ => {}
    }

    let mut long = std::mem::take(long);
    long.details.push(at..start);
    let short = |range: Range<usize>| text(&header[range]);
    // The newer kind of tar has room for a longer name, in two parts.
    let folder = if header[257..].starts_with(b"ustar\0") { short(345..500) } else { String::new() };
    let name = if folder.is_empty() { short(0..100) } else { format!("{folder}/{}", short(0..100)) };
    let mut name = long.name.unwrap_or(name);
    if kind == b'5' && !name.ends_with('/') {
        name.push('/');
    }
    let old = !header[257..].starts_with(b"ustar");
    let (user, group) = if old { Default::default() } else { (short(265..297), short(297..329)) };
    let (user, group) = (long.user.unwrap_or(user), long.group.unwrap_or(group));
    let entry = Entry {
        name,
        size,
        details: long.details,
        packed: body,
        // The other kind of link is to a file in the same tar, which has been looked at already.
        how: if kind == b'2' { How::Link(long.link.unwrap_or_else(|| short(157..257))) } else { How::Plain },
        owner: if user == group { user } else { format!("{user} {group}") },
    };
    Some((next, Some(entry)))
}

/// Records are lines like "27 path=some/long/name.txt", starting with how long they are.
fn read_records(data: &[u8], start: usize, long: &mut Long) -> Option<()> {
    let mut at = 0;
    while at < data.len() {
        let space = at + data[at..].iter().position(|&b| b == b' ')?;
        let len: usize = std::str::from_utf8(&data[at..space]).ok()?.parse().ok()?;
        let end = at.checked_add(len)?;
        let record = data.get(space + 1..end.checked_sub(1)?)?;
        let equals = record.iter().position(|&b| b == b'=')?;
        let value = text(&record[equals + 1..]);
        match &record[..equals] {
            b"path" => long.name = Some(value),
            b"linkpath" => long.link = Some(value),
            b"uname" => long.user = Some(value),
            b"gname" => long.group = Some(value),
            b"size" => long.size = Some(value.parse().ok()?),
            // Anything else is looked through where it is.
            _ => {
                at = end;
                continue;
            }
        }
        long.details.push(start + at..start + end);
        at = end;
    }
    Some(())
}

/// Up to the first zero.
fn text(data: &[u8]) -> String {
    let len = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    String::from_utf8_lossy(&data[..len]).into_owned()
}

/// Written out in base 8. If it's too big for that, the first bit is set and the rest is the number itself.
fn number(field: &[u8]) -> Option<u64> {
    if field[0] & 0x80 != 0 {
        let small = [&[field[0] & 0x7f], &field[1..]].concat();
        return small.iter().try_fold(0u64, |n, &b| n.checked_mul(256)?.checked_add(b.into()));
    }
    let digits = std::str::from_utf8(field).ok()?.trim_matches(['\0', ' ']);
    if digits.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(digits, 8).ok()
}
