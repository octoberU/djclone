use crate::EDGES;
use djc_audio::Clip;

/// Splits a recording into low, middle and high parts at [`EDGES`]. They add up to exactly the original.
pub fn split(clip: &Clip) -> [Vec<[f32; 2]>; 3] {
    let below: Vec<Vec<[f32; 2]>> = std::thread::scope(|s| {
        EDGES
            .map(|edge| s.spawn(move || lowpass(clip, edge)))
            .into_iter()
            .map(|h| h.join().expect("filter thread panicked"))
            .collect()
    });
    let minus = |a: &[[f32; 2]], b: &[[f32; 2]]| a.iter().zip(b).map(|(a, b)| [a[0] - b[0], a[1] - b[1]]).collect();
    let mid = minus(&below[1], &below[0]);
    let high = minus(&clip.frames, &below[1]);
    let [low, _] = <[_; 2]>::try_from(below).expect("one filter per edge");
    [low, mid, high]
}

/// Second-order lowpass, run forwards and backwards so that there is no phase shift.
fn lowpass(clip: &Clip, cutoff: f32) -> Vec<[f32; 2]> {
    let w = std::f64::consts::TAU * cutoff as f64 / clip.rate as f64;
    let alpha = w.sin() / std::f64::consts::SQRT_2;
    let a0 = 1.0 + alpha;
    let (b0, b1) = ((1.0 - w.cos()) / 2.0 / a0, (1.0 - w.cos()) / a0);
    let (a1, a2) = (-2.0 * w.cos() / a0, (1.0 - alpha) / a0);
    let mut out = clip.frames.clone();
    for c in 0..2 {
        let pass = |it: &mut dyn Iterator<Item = &mut [f32; 2]>| {
            let (mut z1, mut z2) = (0.0f64, 0.0f64);
            for f in it {
                let x = f[c] as f64;
                let y = b0 * x + z1;
                z1 = b1 * x - a1 * y + z2;
                z2 = b0 * x - a2 * y;
                f[c] = y as f32;
            }
        };
        pass(&mut out.iter_mut());
        pass(&mut out.iter_mut().rev());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::band;

    #[test]
    fn split_adds_back_up() {
        let clip = band(120.0, 0.0);
        let parts = split(&clip);
        for i in (0..clip.frames.len()).step_by(97) {
            for c in 0..2 {
                let sum: f32 = parts.iter().map(|p| p[i][c]).sum();
                assert!((sum - clip.frames[i][c]).abs() < 1e-5);
            }
        }
    }
}
