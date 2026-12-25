//! Small FLAC encoder: stereo, fixed predictors only, partitioned Rice coding (RFC 9639).

/// Samples per channel in a block.
const BLOCK: usize = 4096;
/// Fixed predictors, order 0 to 4.
const ORDERS: usize = 5;

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u64, bits: u32) {
        debug_assert!(bits <= 32);
        self.held = (self.held << bits) | (value & ((1u64 << bits) - 1));
        self.count += bits;
        while self.count >= 8 {
            self.count -= 8;
            self.bytes.push((self.held >> self.count) as u8);
        }
    }
    fn signed(&mut self, value: i32, bits: u32) {
        self.put(value as u32 as u64, bits);
    }
    fn zeros(&mut self, mut n: u32) {
        while n > 0 {
            let some = n.min(32);
            self.put(0, some);
            n -= some;
        }
    }
    fn fill_byte(&mut self) {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
    }
}

fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |c, b| (0..8).fold(c ^ b, |c, _| if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 }))
}

fn crc16_table() -> [u16; 256] {
    std::array::from_fn(|i| {
        (0..8).fold((i as u16) << 8, |c, _| if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 })
    })
}

/// The frame number, coded like UTF-8 but for up to 31 bits.
fn block_number(out: &mut Bits, n: u32) {
    if n < 0x80 {
        return out.put(n as u64, 8);
    }
    let more = (1..6).find(|&k| n < 1 << (6 * k + 6 - k)).unwrap_or(6);
    let mark = (0xff00u32 >> (more + 1)) & 0xff;
    out.put((mark | (n >> (6 * more))) as u64, 8);
    for k in (0..more).rev() {
        out.put((0x80 | ((n >> (6 * k)) & 0x3f)) as u64, 8);
    }
}

/// A channel after prediction with the best order.
struct Guess {
    order: usize,
    /// The residual.
    left: Vec<i32>,
    /// Rice parameter of each partition.
    parts: Vec<u32>,
    /// Estimated size in bits.
    size: u64,
}

/// Zigzag, so that small negative numbers stay small.
fn fold(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

fn guess(samples: &[i32]) -> Guess {
    let mut rows: [Vec<i32>; ORDERS] = Default::default();
    rows[0] = samples.to_vec();
    for k in 1..ORDERS {
        rows[k] = std::iter::once(0).chain(rows[k - 1].windows(2).map(|w| w[1] - w[0])).collect();
    }
    let usable = ORDERS.min(samples.len());
    let cost = |row: &[i32]| row[usable - 1..].iter().map(|v| v.unsigned_abs() as u64).sum::<u64>();
    let order = (0..usable).min_by_key(|&k| cost(&rows[k])).unwrap_or(0);
    let left = std::mem::take(&mut rows[order])[order..].to_vec();
    let mut best: Option<(Vec<u32>, u64)> = None;
    for split in 0..=6u32 {
        let part = samples.len() >> split;
        if !samples.len().is_multiple_of(1 << split) || part <= order {
            break;
        }
        let (mut at, mut bits, mut total) = (0, vec![], 0);
        for p in 0..1usize << split {
            let n = if p == 0 { part - order } else { part };
            let values = &left[at..at + n];
            at += n;
            let mean = values.iter().map(|&v| fold(v) as u64).sum::<u64>() / n.max(1) as u64;
            let near = mean.max(1).ilog2().min(30);
            let size = |k: u32| values.iter().map(|&v| (fold(v) >> k) as u64 + 1 + k as u64).sum::<u64>();
            let (cost, k) =
                (near.saturating_sub(1)..=(near + 1).min(30)).map(|k| (size(k), k)).min().expect("at least one");
            bits.push(k);
            total += cost + 5;
        }
        if best.as_ref().is_none_or(|b| total < b.1) {
            best = Some((bits, total));
        }
    }
    let (parts, size) = best.expect("one part always fits");
    Guess { order, left, parts, size }
}

fn channel(out: &mut Bits, samples: &[i32], depth: u32, g: &Guess) {
    if samples.iter().all(|&v| v == samples[0]) {
        out.put(0, 8);
        return out.signed(samples[0], depth);
    }
    if g.size >= samples.len() as u64 * depth as u64 {
        out.put(0b0000_0010, 8);
        return samples.iter().for_each(|&v| out.signed(v, depth));
    }
    out.put((0b001000 | g.order as u64) << 1, 8);
    samples[..g.order].iter().for_each(|&v| out.signed(v, depth));
    // Residual coding method 1: 5-bit Rice parameters.
    out.put(1, 2);
    out.put(g.parts.len().ilog2() as u64, 4);
    let part = samples.len() / g.parts.len();
    let mut at = 0;
    for (p, &k) in g.parts.iter().enumerate() {
        out.put(k as u64, 5);
        let n = if p == 0 { part - g.order } else { part };
        for &v in &g.left[at..at + n] {
            let v = fold(v);
            out.zeros(v >> k);
            out.put(1, 1);
            out.put(v as u64, k);
        }
        at += n;
    }
}

/// `depth` is the number of bits per sample, 16 or 24. Samples have to fit in it.
pub fn encode(rate: u32, depth: u32, frames: &[[i32; 2]]) -> Vec<u8> {
    assert!(matches!(depth, 16 | 24) && rate < 1 << 20);
    let mut out = Bits::default();
    out.bytes.extend(b"fLaC");
    // STREAMINFO as the last metadata block. Frame sizes and the MD5 are 0, which means unknown.
    out.put(0x80, 8);
    out.put(34, 24);
    out.put(BLOCK as u64, 16);
    out.put(BLOCK as u64, 16);
    out.put(0, 24);
    out.put(0, 24);
    out.put(rate as u64, 20);
    out.put(1, 3);
    out.put(depth as u64 - 1, 5);
    out.put(frames.len() as u64 >> 32, 4);
    out.put(frames.len() as u64 & 0xffff_ffff, 32);
    out.bytes.extend([0; 16]);

    let table = crc16_table();
    for (n, block) in frames.chunks(BLOCK).enumerate() {
        let start = out.bytes.len();
        out.put(0xfff8, 16);
        // Block size: 16 bits after the frame number. Sample rate: see STREAMINFO.
        out.put(0b0111_0000, 8);
        let [left, right] = [0, 1].map(|c| block.iter().map(|f| f[c]).collect::<Vec<_>>());
        let side: Vec<i32> = block.iter().map(|f| f[0] - f[1]).collect();
        let middle: Vec<i32> = block.iter().map(|f| (f[0] + f[1]) >> 1).collect();
        let [gl, gr, gs, gm] = [&left, &right, &side, &middle].map(|c| guess(c));
        // Left/right, left/side, side/right or mid/side, whichever is smallest.
        let ways = [
            (gl.size + gr.size, 0b0001),
            (gl.size + gs.size, 0b1000),
            (gs.size + gr.size, 0b1001),
            (gm.size + gs.size, 0b1010),
        ];
        let way = ways.into_iter().min().expect("four ways").1;
        out.put(way, 4);
        out.put(if depth == 16 { 0b100 } else { 0b110 }, 3);
        out.put(0, 1);
        block_number(&mut out, n as u32);
        out.put(block.len() as u64 - 1, 16);
        let check = crc8(&out.bytes[start..]);
        out.put(check as u64, 8);
        match way {
            0b0001 => {
                channel(&mut out, &left, depth, &gl);
                channel(&mut out, &right, depth, &gr);
            }
            0b1000 => {
                channel(&mut out, &left, depth, &gl);
                channel(&mut out, &side, depth + 1, &gs);
            }
            0b1001 => {
                channel(&mut out, &side, depth + 1, &gs);
                channel(&mut out, &right, depth, &gr);
            }
            _ => {
                channel(&mut out, &middle, depth, &gm);
                channel(&mut out, &side, depth + 1, &gs);
            }
        }
        out.fill_byte();
        let check = out.bytes[start..].iter().fold(0u16, |c, &b| (c << 8) ^ table[((c >> 8) as u8 ^ b) as usize]);
        out.put(check as u64, 16);
    }
    out.bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Clip;

    fn there_and_back(depth: u32, frames: &[[i32; 2]]) -> usize {
        let bytes = encode(48_000, depth, frames);
        let clip = Clip::decode(bytes.clone(), "flac").unwrap();
        assert_eq!((clip.rate, clip.frames.len()), (48_000, frames.len()));
        let scale = (1i64 << (depth - 1)) as f32;
        for (i, (a, b)) in frames.iter().zip(&clip.frames).enumerate() {
            assert_eq!(a.map(|v| v as f32 / scale), *b, "{depth} bits, sample {i}");
        }
        bytes.len()
    }

    #[test]
    fn every_sample_comes_back() {
        let mut seed = 7u32;
        let mut noise = |range: i32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as i32).rem_euclid(range * 2 + 1) - range
        };
        for (depth, top) in [(16, 32_767), (24, 8_388_607)] {
            // Full scale in every combination of the two sides, including the lowest value.
            let mut loud: Vec<[i32; 2]> = (0..9000).map(|_| [noise(top), noise(top)]).collect();
            for (i, f) in loud.iter_mut().take(4000).enumerate() {
                *f = [if i % 2 == 0 { top } else { -top - 1 }, if i % 3 == 0 { top } else { -top - 1 }];
            }
            there_and_back(depth, &loud);
            let tone: Vec<[i32; 2]> = (0..50_000)
                .map(|i| {
                    let v = (i as f32 * 0.031).sin() * top as f32 * 0.4;
                    [v as i32, (v * 0.8) as i32 + noise(20)]
                })
                .collect();
            let size = there_and_back(depth, &tone);
            assert!(size < tone.len() * depth as usize / 4 / 2, "{size}");
            assert!(there_and_back(depth, &[[0; 2]; 20_000]) < 200);
            // Last blocks of odd lengths.
            for n in [1, 2, 3, 4, 5, 6, 17, 4095, 4096, 4097] {
                there_and_back(depth, &tone[..n]);
            }
        }
    }

    #[test]
    fn long_recordings_count_their_blocks() {
        let number = |n| {
            let mut b = Bits::default();
            block_number(&mut b, n);
            b.bytes
        };
        for n in [0, 0x7f, 0x80, 0x7ff, 0x800, 0xd7ff, 0xffff, 0x10000] {
            assert_eq!(number(n), char::from_u32(n).unwrap().to_string().into_bytes(), "{n:x}");
        }
    }
}
