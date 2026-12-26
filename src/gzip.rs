//! Unpacks gzip, which is deflate with a short header. RFC 1952.

use crate::{
    inflate::inflate,
    zip::{crc, number},
};
use std::ops::Range;

pub fn is_gzip(data: &[u8]) -> bool {
    data.starts_with(b"\x1f\x8b\x08")
}

/// What was put in, if it's no bigger than `limit`, and where it was. There can be a few joined end to end, which count as one.
pub fn unpack(data: &[u8], limit: usize) -> Result<(Vec<u8>, Vec<Range<usize>>), &'static str> {
    let (mut out, mut packed, mut at) = (Vec::new(), Vec::new(), 0);
    while is_gzip(&data[at..]) {
        let start = at + header(&data[at..]).ok_or("damaged")?;
        let (part, len) = inflate(&data[start..], limit - out.len())?;
        let end = start + len;
        let (check, size) = (number(data, end, 4), number(data, end + 4, 4));
        if check != Some(crc(&part).into()) || size != Some(part.len() as u32 as u64) {
            return Err("damaged");
        }
        out.extend(part);
        packed.push(start..end);
        at = end + 8;
    }
    Ok((out, packed))
}

/// How long the header is. It can have the name of the file and a comment in it.
fn header(data: &[u8]) -> Option<usize> {
    let flags = *data.get(3)?;
    let mut at = 10;
    if flags & 4 != 0 {
        at += 2 + number(data, at, 2)? as usize;
    }
    for text in [8, 16] {
        if flags & text != 0 {
            at += data.get(at..)?.iter().position(|&b| b == 0)? + 1;
        }
    }
    at += (flags & 2) as usize;
    (at <= data.len()).then_some(at)
}
