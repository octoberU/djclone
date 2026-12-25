use djc_audio::Clip;
use realfft::RealFftPlanner;

const WINDOW: usize = 1024;
const HOP: usize = 256;
/// Upper edges of the low and middle band in hertz. The three bands are used for green, red and blue.
pub const EDGES: [f32; 2] = [220.0, 2400.0];

/// Spectral flux in three bands, one value per hop.
pub struct Onsets {
    pub bands: [Vec<f32>; 3],
    /// Loudness of each band.
    pub level: [Vec<f32>; 3],
    /// Hops per second.
    pub rate: f64,
    /// Time of hop 0 in seconds: the middle of the first window.
    pub(crate) start: f64,
}

impl Onsets {
    pub fn new(clip: &Clip) -> Self {
        let mono: Vec<f32> = clip.frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
        let hann: Vec<f32> =
            (0..WINDOW).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos()).collect();
        let (mut input, mut spectrum) = (fft.make_input_vec(), fft.make_output_vec());
        let mut before = vec![0.0f32; spectrum.len()];
        let hz = clip.rate as f32 / WINDOW as f32;
        let band_of = |k: usize| EDGES.iter().take_while(|e| k as f32 * hz > **e).count();
        let mut out = Self {
            bands: Default::default(),
            level: Default::default(),
            rate: clip.rate as f64 / HOP as f64,
            start: WINDOW as f64 / 2.0 / clip.rate as f64,
        };
        for frame in mono.windows(WINDOW).step_by(HOP) {
            input.iter_mut().zip(frame).zip(&hann).for_each(|((o, x), w)| *o = x * w);
            fft.process(&mut input, &mut spectrum).expect("buffer sizes match the plan");
            let (mut rise, mut level) = ([0.0; 3], [0.0; 3]);
            for (k, bin) in spectrum.iter().enumerate().skip(1) {
                // Logarithmic, so that loud notes do not hide quiet ones.
                let size = (1.0 + 20.0 * bin.norm()).ln();
                rise[band_of(k)] += (size - before[k]).max(0.0);
                level[band_of(k)] += size;
                before[k] = size;
            }
            for b in 0..3 {
                out.bands[b].push(rise[b]);
                out.level[b].push(level[b]);
            }
        }
        // Scale every band to its 98th percentile.
        for b in out.bands.iter_mut().chain(&mut out.level) {
            let mut sorted = b.clone();
            sorted.sort_by(f32::total_cmp);
            let top = sorted.get(sorted.len() * 98 / 100).copied().unwrap_or(1.0).max(1e-3);
            b.iter_mut().for_each(|v| *v = (*v / top).min(1.5));
        }
        out
    }

    /// All bands together. The weights favor the bass, which shows the beat best.
    pub fn total(&self) -> Vec<f32> {
        (0..self.bands[0].len()).map(|i| 1.4 * self.bands[0][i] + self.bands[1][i] + 0.8 * self.bands[2][i]).collect()
    }

    /// Seconds to hops.
    pub fn index(&self, t: f64) -> f64 {
        (t - self.start) * self.rate
    }

    /// Highest value within `reach` hops of `center`.
    pub fn peak(v: &[f32], center: f64, reach: f64) -> f32 {
        let from = (center - reach).round().max(0.0) as usize;
        let to = ((center + reach).round().max(0.0) as usize + 1).min(v.len());
        v.get(from..to).unwrap_or(&[]).iter().copied().fold(0.0, f32::max)
    }

    /// Average between two positions in hops.
    pub fn mean(v: &[f32], from: f64, to: f64) -> f32 {
        let (a, b) = (from.max(0.0) as usize, (to.max(0.0) as usize).min(v.len()));
        if a >= b { 0.0 } else { v[a..b].iter().sum::<f32>() / (b - a) as f32 }
    }
}
