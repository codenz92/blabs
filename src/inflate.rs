//! Unpacks deflate, the compression inside zips. RFC 1951.

/// Lengths 3 to 258 and distances 1 to 32768 are sent as a code, which gives the start, and some extra bits to add to it.
const LENGTHS: [(u16, u8); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];

/// The order the lengths of the length codes are sent in, the ones most likely to be missing last.
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

pub const TOO_BIG: &str = "too big to unpack";

/// `data` unpacked, and how much of it that took. It's an error if it comes to more than `limit` bytes.
pub fn inflate(data: &[u8], limit: usize) -> Result<(Vec<u8>, usize), &'static str> {
    // Most things shrink to more than an eighth. It grows if this isn't enough.
    let mut out = Vec::with_capacity(limit.min(data.len().saturating_mul(8)));
    let mut bits = Bits { data, hold: 0, count: 0, too_big: false };
    match blocks(&mut bits, &mut out, limit) {
        Some(()) => Ok((out, data.len() - bits.data.len() - bits.count as usize / 8)),
        None if bits.too_big => Err(TOO_BIG),
        None => Err("damaged"),
    }
}

fn blocks(bits: &mut Bits, out: &mut Vec<u8>, limit: usize) -> Option<()> {
    loop {
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => stored(bits, out, limit)?,
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                block(bits, out, limit, &Codes::new(&lengths)?, &Codes::new(&[5; 30])?)?;
            }
            2 => {
                let (letters, distances) = codes(bits)?;
                block(bits, out, limit, &letters, &distances)?;
            }
            _ => return None,
        }
        if last {
            return Some(());
        }
    }
}

/// A block that wasn't worth compressing.
fn stored(bits: &mut Bits, out: &mut Vec<u8>, limit: usize) -> Option<()> {
    bits.take(bits.count % 8)?;
    let (len, check) = (bits.take(16)?, bits.take(16)?);
    if len != !check & 0xffff {
        return None;
    }
    bits.room(out.len() + len as usize, limit)?;
    // Some of it may have been read ahead already.
    let mut len = len as usize;
    while len > 0 && bits.count > 0 {
        out.push(bits.take(8)? as u8);
        len -= 1;
    }
    let (rest, after) = bits.data.split_at_checked(len)?;
    out.extend_from_slice(rest);
    bits.data = after;
    Some(())
}

/// The codes for a block, which are themselves compressed.
fn codes(bits: &mut Bits) -> Option<(Codes, Codes)> {
    let (letters, distances) = (bits.take(5)? as usize + 257, bits.take(5)? as usize + 1);
    let sent = bits.take(4)? as usize + 4;
    let mut lengths = [0; 19];
    for &i in &ORDER[..sent] {
        lengths[i] = bits.take(3)? as u8;
    }
    let short = Codes::new(&lengths)?;
    let mut lengths = Vec::with_capacity(320);
    while lengths.len() < letters + distances {
        let (value, times) = match short.next(bits)? {
            16 => (*lengths.last()?, 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            len => (len as u8, 1),
        };
        lengths.extend((0..times).map(|_| value));
    }
    if lengths.len() > letters + distances {
        return None;
    }
    Some((Codes::new(&lengths[..letters])?, Codes::new(&lengths[letters..])?))
}

fn block(bits: &mut Bits, out: &mut Vec<u8>, limit: usize, letters: &Codes, distances: &Codes) -> Option<()> {
    loop {
        let letter = letters.next(bits)?;
        if letter < 256 {
            bits.room(out.len() + 1, limit)?;
            out.push(letter as u8);
            continue;
        }
        if letter == 256 {
            return Some(());
        }
        let &(start, extra) = LENGTHS.get(letter as usize - 257)?;
        let mut len = start as usize + bits.take(extra.into())? as usize;
        let back = match distances.next(bits)? as u32 {
            code @ 0..4 => code as usize + 1,
            code @ 4..30 => {
                let extra = code / 2 - 1;
                ((2 + code as usize % 2) << extra) + 1 + bits.take(extra)? as usize
            }
            _ => return None,
        };
        if back > out.len() {
            return None;
        }
        bits.room(out.len() + len, limit)?;
        // The copy can run into what it's writing, which is how repeats are made. Each pass doubles what there is to copy.
        let from = out.len() - back;
        while len > 0 {
            let step = len.min(out.len() - from);
            out.extend_from_within(from..from + step);
            len -= step;
        }
    }
}

/// Reads from the lowest bit of each byte up.
struct Bits<'a> {
    data: &'a [u8],
    hold: u64,
    count: u32,
    /// It would have come to more than the limit.
    too_big: bool,
}

impl Bits<'_> {
    fn room(&mut self, needed: usize, limit: usize) -> Option<()> {
        self.too_big = needed > limit;
        (!self.too_big).then_some(())
    }

    fn fill(&mut self) {
        while let (true, Some((&byte, rest))) = (self.count <= 56, self.data.split_first()) {
            self.hold |= (byte as u64) << self.count;
            self.count += 8;
            self.data = rest;
        }
    }

    fn take(&mut self, n: u32) -> Option<u32> {
        if self.count < n {
            self.fill();
        }
        let value = self.hold & ((1 << n) - 1);
        self.count = self.count.checked_sub(n)?;
        self.hold >>= n;
        Some(value as u32)
    }
}

/// A Huffman code. Common values get short codes, and no code is the start of another.
struct Codes {
    /// For every possible run of the next `longest` bits: the value it starts with, and how long that code is. Zero if it's no code at all.
    table: Vec<(u16, u8)>,
    longest: u32,
}

impl Codes {
    /// The lengths are enough to work out the codes: shorter ones first, then in order.
    fn new(lengths: &[u8]) -> Option<Codes> {
        let longest = *lengths.iter().max()? as u32;
        let mut table = vec![(0, 0); 1 << longest];
        let mut code = 0;
        for len in 1..=longest {
            for (value, _) in lengths.iter().enumerate().filter(|(_, &l)| l as u32 == len) {
                if code >> len != 0 {
                    return None;
                }
                // Codes are sent highest bit first and everything else lowest first, so turn it round.
                let start = (code as u32).reverse_bits() >> (32 - len);
                for slot in table[start as usize..].iter_mut().step_by(1 << len) {
                    *slot = (value as u16, len as u8);
                }
                code += 1;
            }
            code <<= 1;
        }
        Some(Codes { table, longest })
    }

    fn next(&self, bits: &mut Bits) -> Option<u16> {
        if bits.count < self.longest {
            bits.fill();
        }
        let (value, len) = self.table[(bits.hold & ((1 << self.longest) - 1)) as usize];
        bits.take(if len == 0 { return None } else { len as u32 })?;
        Some(value)
    }
}
