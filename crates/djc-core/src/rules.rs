//! All gameplay constants. The points were measured from a recording of the original game.

#[derive(Clone, Debug)]
pub struct Rules {
    /// Seconds either side of a note.
    pub tap_window: f64,
    /// Taps this close earn `perfect_points` on top.
    pub perfect_window: f64,
    pub fade_window: f64,
    /// Seconds either side of a spike in which the crossfader must get across.
    pub spike_window: f64,
    /// The platter has to turn the way of an arrow from so many seconds before it to so many after it.
    pub arrow_window: (f64, f64),
    /// How early or late the motion for a step of the other scratches may be.
    pub scratch_slack: f64,
    /// Fraction of scratch steps needed to keep the streak.
    pub scratch_pass: f64,
    pub tap_points: u32,
    pub perfect_points: u32,
    pub fade_points: u32,
    pub scratch_step_points: u32,
    /// For each quarter of a beat of a slow scratch.
    pub slow_step_points: u32,
    pub hold_points_per_beat: u32,
    /// For each tap in a freestyle.
    pub freestyle_points: u32,
    /// For each cut where the crossfader is free. They are paid together at the end of the zone.
    pub free_fade_points: u32,
    /// While the crossfader is on a side and the chart wants it there.
    pub side_points_per_beat: u32,
    /// While the dial turns in an effect zone, on top of doubling everything.
    pub dial_points_per_beat: u32,
    /// Applied to everything that is earned.
    pub percent: u32,
    /// Streak from the very first note, and the bonus for it. Not multiplied.
    pub hot_start: (u32, u32),
    pub streak_per_level: u32,
    pub max_multiplier: u32,
    pub max_euphoria: u32,
    /// Beats of double score per bar of euphoria.
    pub euphoria_beats: f64,
    /// Streak length that earns a rewind; 0 disables rewinds.
    pub rewind_streak: u32,
    pub rewind_beats: f64,
    /// Seconds after a miss until the lane comes back by itself.
    pub recovery: f64,
    /// Seconds the dial still counts as turning after its last movement.
    pub dial_hold: f64,
    /// Whether pressing a button with nothing to hit breaks the streak.
    pub strict_taps: bool,
    /// Fractions of [`crate::Session::perfect_score`] needed for each star.
    pub stars: [f64; 5],
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            tap_window: 0.100,
            perfect_window: 0.025,
            fade_window: 0.150,
            spike_window: 0.120,
            arrow_window: (0.020, 0.045),
            scratch_slack: 0.060,
            scratch_pass: 0.5,
            tap_points: 100,
            perfect_points: 5,
            fade_points: 100,
            scratch_step_points: 25,
            slow_step_points: 10,
            hold_points_per_beat: 40,
            freestyle_points: 10,
            free_fade_points: 150,
            side_points_per_beat: 40,
            dial_points_per_beat: 70,
            percent: 100,
            hot_start: (15, 2000),
            streak_per_level: 8,
            max_multiplier: 4,
            max_euphoria: 3,
            euphoria_beats: 16.0,
            rewind_streak: 50,
            rewind_beats: 8.0,
            recovery: 1.0,
            dial_hold: 0.35,
            strict_taps: true,
            stars: [0.10, 0.25, 0.45, 0.65, 0.82],
        }
    }
}

impl Rules {
    pub fn for_difficulty(d: crate::Difficulty) -> Self {
        use crate::Difficulty::*;
        let base = Self::default();
        match d {
            Easy => Self {
                tap_window: 0.130,
                fade_window: 0.200,
                spike_window: 0.160,
                arrow_window: (0.040, 0.080),
                scratch_slack: 0.090,
                ..base
            },
            Medium => Self {
                tap_window: 0.115,
                fade_window: 0.175,
                spike_window: 0.140,
                arrow_window: (0.030, 0.060),
                scratch_slack: 0.075,
                ..base
            },
            Hard | Expert => base,
        }
    }

    pub fn multiplier(&self, streak: u32) -> u32 {
        (1 + streak / self.streak_per_level).min(self.max_multiplier)
    }
}
