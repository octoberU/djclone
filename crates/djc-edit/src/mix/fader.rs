//! Editing of crossfader moves, both the player's (in charts) and automatic ones ([`super::Mix::auto`]).

use djc_core::{FaderChange, FaderPos, Tick};

pub fn fader_at(fader: &[FaderChange], at: Tick) -> FaderPos {
    fader[..fader.partition_point(|f| f.tick <= at)].last().map_or(FaderPos::Center, |f| f.pos)
}

/// Sorts the moves and drops redundant ones.
pub(super) fn tidy(fader: &mut Vec<FaderChange>) {
    fader.sort_by_key(|f| f.tick);
    let mut pos = FaderPos::Center;
    fader.retain(|f| std::mem::replace(&mut pos, f.pos) != f.pos);
}

/// Holds a position between two ticks and leaves the rest unchanged.
pub fn paint_fader(fader: &mut Vec<FaderChange>, from: Tick, to: Tick, pos: FaderPos) {
    let (from, to) = (from.max(0), to.max(0));
    if from >= to {
        return;
    }
    let after = fader_at(fader, to);
    fader.retain(|f| !(from..=to).contains(&f.tick));
    fader.extend([FaderChange { tick: from, pos }, FaderChange { tick: to, pos: after }]);
    tidy(fader);
}

/// Sets the position from a tick until the next move.
pub fn set_fader(fader: &mut Vec<FaderChange>, at: Tick, pos: FaderPos) {
    let at = at.max(0);
    fader.retain(|f| f.tick != at);
    fader.push(FaderChange { tick: at, pos });
    tidy(fader);
}

/// Moves a handle in time, limited by its neighbours.
pub fn move_fader(fader: &mut [FaderChange], handle: usize, to: Tick) {
    let low = if handle == 0 { 0 } else { fader[handle - 1].tick + 1 };
    let high = fader.get(handle + 1).map_or(Tick::MAX, |f| f.tick - 1);
    if let Some(f) = fader.get_mut(handle) {
        f.tick = to.clamp(low, high.max(low));
    }
}

/// Removes a handle, so the position before it continues.
pub fn remove_fader(fader: &mut Vec<FaderChange>, handle: usize) {
    if handle < fader.len() {
        fader.remove(handle);
        tidy(fader);
    }
}

/// Alternates between song A and song B.
pub fn alternate(every: Tick, end: Tick) -> Vec<FaderChange> {
    let turns = (0..end).step_by(every.max(1) as usize);
    turns
        .zip([FaderPos::Left, FaderPos::Right].into_iter().cycle())
        .map(|(tick, pos)| FaderChange { tick, pos })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::FaderPos::*;
    use super::*;

    fn list(fader: &[FaderChange]) -> Vec<(Tick, FaderPos)> {
        fader.iter().map(|f| (f.tick, f.pos)).collect()
    }

    #[test]
    fn painting_leaves_the_rest_alone() {
        let mut f = vec![];
        paint_fader(&mut f, 100, 200, Left);
        assert_eq!(list(&f), [(100, Left), (200, Center)]);
        paint_fader(&mut f, 150, 300, Right);
        assert_eq!(list(&f), [(100, Left), (150, Right), (300, Center)]);
        paint_fader(&mut f, 150, 300, Left);
        assert_eq!(list(&f), [(100, Left), (300, Center)]);
        paint_fader(&mut f, -50, 100, Left);
        assert_eq!(list(&f), [(0, Left), (300, Center)]);
        paint_fader(&mut f, 0, 300, Center);
        paint_fader(&mut f, 20, 20, Left);
        assert!(f.is_empty());
    }

    #[test]
    fn handles() {
        let mut f = alternate(100, 350);
        assert_eq!(list(&f), [(0, Left), (100, Right), (200, Left), (300, Right)]);
        assert_eq!([-1, 0, 150, 900].map(|t| fader_at(&f, t)), [Center, Left, Right, Right]);
        move_fader(&mut f, 1, 500);
        assert_eq!(f[1].tick, 199);
        move_fader(&mut f, 0, -5);
        assert_eq!(f[0].tick, 0);
        // The two neighbours are the same now, so one is dropped.
        remove_fader(&mut f, 1);
        assert_eq!(list(&f), [(0, Left), (300, Right)]);
        set_fader(&mut f, 150, Center);
        set_fader(&mut f, 300, Center);
        assert_eq!(list(&f), [(0, Left), (150, Center)]);
        remove_fader(&mut f, 9);
    }
}
