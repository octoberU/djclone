//! Look-ahead limiter for rendered stems.

/// A little below full scale, as headroom for conversion to lossy formats.
const CEILING: f32 = 0.97;
/// Look-ahead in frames, 2 ms.
const AHEAD: usize = 96;
/// Release per frame, a time constant of 0.1 s.
const RELEASE: f32 = 1.0 / 4800.0;

pub fn limit(frames: &mut [[f32; 2]]) {
    if frames.iter().flatten().all(|v| v.abs() <= CEILING) {
        return;
    }
    let need: Vec<f32> = frames.iter().map(|f| (CEILING / f[0].abs().max(f[1].abs()).max(1e-6)).min(1.0)).collect();
    // Sliding minimum over the look-ahead window, using a monotonic queue.
    let mut queue = std::collections::VecDeque::new();
    let mut lowest = vec![1.0f32; frames.len()];
    for i in 0..frames.len() + AHEAD {
        if let Some(&n) = need.get(i) {
            while queue.back().is_some_and(|&j: &usize| need[j] >= n) {
                queue.pop_back();
            }
            queue.push_back(i);
        }
        if let Some(at) = i.checked_sub(AHEAD) {
            while queue.front().is_some_and(|&j| j < at) {
                queue.pop_front();
            }
            lowest[at] = queue.front().map_or(1.0, |&j| need[j]);
        }
    }
    let mut held = 1.0f32;
    for l in &mut lowest {
        held = l.min(held + (1.0 - held) * RELEASE);
        *l = held;
    }
    // A moving average over the same window smooths the attack and still reaches the gain in time.
    let mut sum = (0..AHEAD).map(|_| lowest[0] as f64).sum::<f64>();
    for (i, f) in frames.iter_mut().enumerate() {
        sum += lowest[i] as f64 - lowest[i.saturating_sub(AHEAD)] as f64;
        let gain = (sum / AHEAD as f64) as f32;
        // The clamp covers rounding errors that build up in the running sum.
        *f = f.map(|v| (v * gain).clamp(-CEILING - 0.01, CEILING + 0.01));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loud_parts_are_turned_down_and_the_rest_stays() {
        let wave = |i: usize, k: f32| [(i as f32 * 0.05).sin() * k; 2];
        let mut f: Vec<[f32; 2]> =
            (0..96_000).map(|i| wave(i, if (30_000..32_000).contains(&i) { 1.8 } else { 0.5 })).collect();
        let before = f.clone();
        limit(&mut f);
        assert!(
            f.iter().flatten().all(|v| v.abs() <= CEILING + 0.002),
            "{}",
            f.iter().flatten().fold(0f32, |a, b| a.max(b.abs()))
        );
        assert_eq!(f[..29_000], before[..29_000]);
        assert!((f[95_000][0] - before[95_000][0]).abs() < 1e-3);
        // The waveform is scaled, not clipped.
        assert!((f[31_010][0] / before[31_010][0] - f[31_040][0] / before[31_040][0]).abs() < 0.01);
        let gains: Vec<f32> =
            f.iter().zip(&before).filter(|(_, b)| b[0].abs() > 0.05).map(|(a, b)| a[0] / b[0]).collect();
        assert!(gains.windows(2).all(|w| (w[1] - w[0]).abs() < 0.03), "no jumps");
    }
}
