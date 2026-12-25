//! A small convolutional network that treats every key alike: a song played higher gives the same answer, moved.

use super::notes::NOTES;

/// See `README.md` in this folder.
static WEIGHTS: &[u8] = include_bytes!("keysh.bin");
/// What the network's outputs are divided by, so that they become honest probabilities.
const SPREAD: f32 = 0.9;
const OCTAVE: usize = 12;

/// Reads the tensors of `keysh.bin` in order: each is a scale and then 16-bit values.
struct Weights(&'static [u8]);

impl Weights {
    fn take(&mut self, count: usize) -> Vec<f32> {
        let (head, rest) = self.0.split_at(4);
        let (values, rest) = rest.split_at(count * 2);
        self.0 = rest;
        let scale = f32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        values.as_chunks().0.iter().map(|&v| i16::from_le_bytes(v) as f32 * scale).collect()
    }
}

/// Channels of rows of moments.
struct Grid {
    channels: usize,
    rows: usize,
    width: usize,
    data: Vec<f32>,
}

impl Grid {
    fn new(channels: usize, rows: usize, width: usize) -> Self {
        Self { channels, rows, width, data: vec![0.0; channels * rows * width] }
    }
    fn row(&self, channel: usize, row: usize) -> &[f32] {
        let at = (channel * self.rows + row) * self.width;
        &self.data[at..at + self.width]
    }
    fn row_mut(&mut self, channel: usize, row: usize) -> &mut [f32] {
        let at = (channel * self.rows + row) * self.width;
        &mut self.data[at..at + self.width]
    }
}

/// How a convolution goes past the highest row.
#[derive(Clone, Copy)]
enum Edge {
    /// Centred, with silence outside.
    Silent,
    /// Upwards from each row, and back at the lowest one after an octave.
    Round,
}

/// Convolution over `high` rows and `wide` moments.
fn convolve(x: &Grid, w: &mut Weights, channels: usize, high: usize, wide: usize, edge: Edge) -> Grid {
    let kernel = w.take(channels * x.channels * high * wide);
    let bias = w.take(channels);
    let mut out = Grid::new(channels, x.rows, x.width);
    for (to, bias) in bias.iter().enumerate() {
        for row in 0..x.rows {
            let sum = out.row_mut(to, row);
            sum.fill(*bias);
            for from in 0..x.channels {
                for k in 0..high {
                    let source = match edge {
                        Edge::Silent if row + k < high / 2 || row + k - high / 2 >= x.rows => continue,
                        Edge::Silent => row + k - high / 2,
                        Edge::Round => (row + k) % x.rows,
                    };
                    let line = x.row(from, source);
                    let at = ((to * x.channels + from) * high + k) * wide;
                    for (j, weight) in kernel[at..at + wide].iter().enumerate() {
                        // Moment t of the result gets moment t + j - wide / 2.
                        let (late, early) = (j.saturating_sub(wide / 2), (wide / 2).saturating_sub(j));
                        let (into, line) = (sum.iter_mut().skip(early), line.iter().skip(late));
                        into.zip(line).for_each(|(s, v)| *s += v * weight);
                    }
                }
            }
        }
    }
    out
}

/// Exponential linear unit.
fn elu(v: f32) -> f32 {
    if v > 0.0 { v } else { v.exp_m1() }
}

/// Brings every quarter of the channels to the same level, then scales each channel.
fn level(mut x: Grid, w: &mut Weights) -> Grid {
    let (gain, bias) = (w.take(x.channels), w.take(x.channels));
    let size = x.rows * x.width;
    let quarter = x.channels / 4;
    for (i, group) in x.data.chunks_exact_mut(quarter * size).enumerate() {
        let count = group.len() as f64;
        let mean = group.iter().map(|&v| v as f64).sum::<f64>() / count;
        let spread = group.iter().map(|&v| (v as f64 - mean).powi(2)).sum::<f64>() / count;
        let (mean, scale) = (mean as f32, 1.0 / (spread + 1e-5).sqrt() as f32);
        for (k, channel) in group.chunks_exact_mut(size).enumerate() {
            let (gain, bias) = (gain[i * quarter + k], bias[i * quarter + k]);
            channel.iter_mut().for_each(|v| *v = elu((*v - mean) * scale * gain + bias));
        }
    }
    x
}

/// Keeps the louder of every two rows.
fn halve(x: &Grid) -> Grid {
    let mut out = Grid::new(x.channels, x.rows / 2, x.width);
    for channel in 0..x.channels {
        for row in 0..out.rows {
            let pair = x.row(channel, row * 2).iter().zip(x.row(channel, row * 2 + 1));
            out.row_mut(channel, row).iter_mut().zip(pair).for_each(|(o, (a, b))| *o = a.max(*b));
        }
    }
    out
}

/// Adds the octaves up in three different ways. Starts at C, while the rows start at E.
fn fold(x: &Grid, w: &mut Weights) -> Grid {
    const WAYS: usize = 3;
    const C: usize = 8;
    let weights = w.take(WAYS * x.rows);
    let mut out = Grid::new(x.channels * WAYS, OCTAVE, x.width);
    for channel in 0..x.channels {
        for way in 0..WAYS {
            for row in 0..x.rows {
                let weight = weights[way * x.rows + row];
                let sum = out.row_mut(channel * WAYS + way, (row + OCTAVE - C) % OCTAVE);
                sum.iter_mut().zip(x.row(channel, row)).for_each(|(s, v)| *s += v * weight);
            }
        }
    }
    out
}

/// `rows` has the moments of the lowest note, then of the next. Gives C major to B major, then C minor to B minor.
pub fn run(rows: &[f32]) -> [f32; 24] {
    let w = &mut Weights(WEIGHTS);
    let x = Grid { channels: 1, rows: NOTES, width: rows.len() / NOTES, data: rows.to_vec() };
    let x = level(convolve(&x, w, 16, 5, 5, Edge::Silent), w);
    let x = level(convolve(&halve(&x), w, 24, 3, 3, Edge::Silent), w);
    let x = level(convolve(&x, w, 24, 3, 3, Edge::Silent), w);
    let x = fold(&x, w);
    let x = level(convolve(&x, w, 36, 1, 1, Edge::Silent), w);
    let a = level(convolve(&x, w, 36, OCTAVE, 3, Edge::Round), w);
    let b = level(convolve(&a, w, 36, OCTAVE, 3, Edge::Round), w);
    // The average over the whole song.
    let mut song = Grid::new(a.channels, OCTAVE, 1);
    for channel in 0..a.channels {
        for row in 0..OCTAVE {
            let sum: f32 = a.row(channel, row).iter().chain(b.row(channel, row)).sum();
            song.row_mut(channel, row)[0] = sum / a.width as f32;
        }
    }
    let mut x = convolve(&song, w, 64, OCTAVE, 1, Edge::Round);
    x.data.iter_mut().for_each(|v| *v = elu(*v));
    let keys = convolve(&x, w, 2, 1, 1, Edge::Silent).data;
    let top = keys.iter().copied().fold(f32::MIN, f32::max);
    let shares: [f32; 24] = std::array::from_fn(|i| ((keys[i] - top) / SPREAD).exp());
    let sum: f32 = shares.iter().sum();
    shares.map(|s| s / sum)
}
