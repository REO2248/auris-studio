//! What a player's hand works at the bell: the stem of a wah mute, a plunger, or the hand
//! itself, closed in a horn.
//!
//! It stands after the place where the wave steepens and at the place where the bell decides
//! what goes back and what goes out, so it changes those two things and nothing else. What
//! goes out is multiplied by a gain that stands still in hertz whatever note is played; what
//! goes back keeps more of its top, which is the bell's corner inside the loop moved up.
//!
//! The gain is linear and the mute belongs to the whole instrument, so it is heard once, after
//! the voices are summed, not once a voice.

use std::f32::consts::{PI, SQRT_2};

use super::super::TICK;
use super::{BASS_TROMBONE, FLUGELHORN, TROMBONE};

/// Second-order sections in the gain: a low shelf and five peaks.
const SECTIONS: usize = 6;
/// Gain in dB; the shelf's hertz and dB; then hertz, Q and dB of each peak.
type Row = [f32; 18];

// How far the mute is open and its row there, in hertz, Q and decibels; between them it is
// taken in logs.
const SMALL_STEM_IN: &[(f32, Row)] = &[
    (
        0.0,
        [
            -6.2, 1_366.0, -11.4, 154.0, 2.31, 3.0, 447.0, 0.6, -8.4, 978.0, 9.0, -2.4, 861.0,
            5.98, 12.6, 1_832.0, 0.81, 3.3,
        ],
    ), // trumpet stem in, 0.01 open
    (
        0.37,
        [
            -5.9, 1_320.0, -8.3, 151.0, 1.7, 4.5, 500.0, 0.6, -8.5, 1_176.0, 9.0, -2.7, 1_032.0,
            5.54, 14.9, 2_145.0, 1.17, 3.4,
        ],
    ), // trumpet stem in, 0.03 open
    (
        0.74,
        [
            -4.7, 1_391.0, -9.1, 153.0, 1.74, 5.8, 425.0, 0.92, -4.6, 647.0, 1.15, -4.1, 1_237.0,
            7.06, 12.8, 2_522.0, 7.75, 5.2,
        ],
    ), // trumpet stem in, 0.1 open
    (
        1.0,
        [
            -4.1, 1_347.0, -5.8, 154.0, 2.08, 4.6, 417.0, 0.72, -6.3, 648.0, 1.02, -5.5, 1_405.0,
            6.96, 11.6, 2_810.0, 9.0, 4.9,
        ],
    ), // trumpet stem in, 1 open
];
const SMALL_PLUNGER: &[(f32, Row)] = &[
    (
        0.0,
        [
            -30.6, 2_370.0, 0.0, 187.0, 1.02, 10.9, 544.0, 0.6, 17.3, 598.0, 0.6, 20.0, 2_466.0,
            3.19, -18.1, 4_436.0, 1.4, 12.1,
        ],
    ), // trumpet 8.4 mm
    (
        0.2012,
        [
            -23.1, 2_370.0, 0.0, 186.0, 0.98, 9.7, 481.0, 0.6, 12.0, 751.0, 0.83, 20.0, 2_465.0,
            3.28, -19.1, 4_365.0, 1.38, 10.0,
        ],
    ), // trumpet 15 mm
    (
        0.4416,
        [
            -17.8, 2_370.0, 0.0, 169.0, 0.9, 8.1, 384.0, 0.6, 6.3, 907.0, 0.66, 20.0, 2_466.0, 2.6,
            -22.8, 4_060.0, 0.74, 11.0,
        ],
    ), // trumpet 30 mm
    (
        0.6821,
        [
            -8.5, 2_370.0, 0.0, 165.0, 0.65, 4.3, 442.0, 0.6, 4.0, 1_169.0, 0.67, 8.0, 2_462.0,
            4.44, -14.5, 4_275.0, 0.6, 5.6,
        ],
    ), // trumpet 60 mm
    (
        0.8593,
        [
            -3.3, 2_370.0, 0.0, 164.0, 0.63, 1.6, 458.0, 0.6, 1.6, 1_303.0, 0.6, 2.9, 2_471.0,
            6.72, -6.2, 4_538.0, 0.6, 2.2,
        ],
    ), // trumpet 100 mm
    (
        1.0,
        [
            0.0, 2_370.0, 0.0, 164.0, 0.63, 0.0, 458.0, 0.6, 0.0, 1_303.0, 0.6, 0.0, 2_471.0, 6.72,
            0.0, 4_538.0, 0.6, 0.0,
        ],
    ), // trumpet 150 mm
];
const LARGE_STEM_IN: &[(f32, Row)] = &[
    (
        0.0,
        [
            -8.9, 729.0, -5.7, 81.0, 1.89, 6.8, 245.0, 0.65, -5.3, 353.0, 0.81, -3.7, 574.0, 7.31,
            11.8, 1_310.0, 0.78, 6.2,
        ],
    ), // trombone stem in, 0.01 open
    (
        0.37,
        [
            -8.7, 803.0, -1.4, 81.0, 1.79, 8.0, 259.0, 0.64, -5.5, 385.0, 0.88, -4.9, 689.0, 6.65,
            13.9, 1_433.0, 0.96, 6.4,
        ],
    ), // trombone stem in, 0.03 open
    (
        0.74,
        [
            -7.7, 1_693.0, 0.0, 84.0, 1.95, 8.2, 253.0, 0.78, -5.7, 411.0, 1.02, -6.6, 833.0, 6.2,
            13.7, 1_646.0, 1.49, 6.2,
        ],
    ), // trombone stem in, 0.1 open
    (
        1.0,
        [
            -6.4, 1_693.0, 0.0, 85.0, 1.98, 8.3, 261.0, 0.83, -6.4, 429.0, 1.13, -7.0, 949.0, 5.4,
            12.7, 1_855.0, 3.09, 6.0,
        ],
    ), // trombone stem in, 1 open
];
const LARGE_PLUNGER: &[(f32, Row)] = &[
    (
        0.0,
        [
            -18.6, 2_462.0, 0.0, 166.0, 0.6, 9.2, 462.0, 0.7, 20.0, 1_866.0, 3.27, -19.8, 3_433.0,
            1.15, 7.4, 8_000.0, 0.6, -25.0,
        ],
    ), // trombone 11.1 mm
    (
        0.2009,
        [
            -15.6, 2_462.0, 0.0, 112.0, 0.6, 7.0, 503.0, 0.62, 20.0, 1_857.0, 3.29, -20.1, 4_167.0,
            0.74, 11.5, 8_000.0, 0.6, -25.0,
        ],
    ), // trombone 19.8 mm
    (
        0.4414,
        [
            -14.0, 2_437.0, 0.0, 116.0, 0.6, 8.2, 588.0, 0.6, 17.3, 1_862.0, 4.16, -17.3, 4_460.0,
            0.63, 11.3, 8_000.0, 0.6, -14.4,
        ],
    ), // trombone 39.6 mm
    (
        0.682,
        [
            -4.7, 2_437.0, 0.0, 151.0, 0.6, 2.4, 719.0, 0.6, 5.7, 1_871.0, 6.39, -9.7, 5_222.0,
            0.66, 8.8, 8_000.0, 0.6, -10.7,
        ],
    ), // trombone 79.2 mm
    (
        0.8593,
        [
            -1.5, 2_437.0, 0.0, 177.0, 0.6, 0.6, 770.0, 0.6, 1.8, 1_868.0, 8.34, -3.5, 5_624.0,
            0.65, 4.8, 8_000.0, 0.6, -5.6,
        ],
    ), // trombone 132.0 mm
    (
        1.0,
        [
            0.0, 2_437.0, 0.0, 177.0, 0.6, 0.0, 770.0, 0.6, 0.0, 1_868.0, 8.34, 0.0, 5_624.0, 0.65,
            0.0, 8_000.0, 0.6, 0.0,
        ],
    ), // trombone 198.0 mm
];
const HORN_STOPPED: &[(f32, Row)] = &[
    (
        1.0,
        [
            -8.2, 2_126.0, -1.6, 86.0, 1.06, 8.6, 142.0, 0.6, 8.5, 1_103.0, 4.44, 0.9, 2_104.0,
            1.84, -4.7, 3_672.0, 3.56, 20.0,
        ],
    ), // horn stopped
];

/// The mutes a hand works, as the Mute parameter numbers them.
const STEM_IN: usize = 4;
const PLUNGER: usize = 5;
const STOPPED: usize = 6;
/// How much sooner a note speaks into a bell that is closed.
const HASTE: f32 = 0.35;

/// Whether `instrument` has `mute`, one of those a hand works.
pub(super) fn fits(instrument: usize, mute: usize) -> bool {
    match mute {
        STEM_IN | PLUNGER => matches!(instrument, 0 | FLUGELHORN | TROMBONE | BASS_TROMBONE),
        STOPPED => instrument == 1,
        _ => false,
    }
}

/// Everything a mute is, in units that can be moved in a straight line: natural logs of hertz
/// and of Q, and decibels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fitting {
    colour: Row,
    /// Octaves the bell's corner inside the loop is raised by.
    pub(super) corner: f32,
    /// Octaves the air's low-passes are raised by at a breath of one, and less below it as the
    /// square of the breath.
    pub(super) air: f32,
    /// How much harder the player blows into it, as a share of the breath.
    pub(super) effort: f32,
    /// How much sooner a note speaks into it, as a share of the attack.
    pub(super) haste: f32,
}

impl Fitting {
    const NONE: Self = Self {
        colour: [0.0; 18],
        corner: 0.0,
        air: 0.0,
        effort: 0.0,
        haste: 0.0,
    };

    /// `mute` on `instrument`, the hand `opening` of the way off it; [`Fitting::NONE`] when
    /// there is none.
    fn of((instrument, mute): (usize, usize), opening: f32) -> Self {
        if !fits(instrument, mute) {
            return Self::NONE;
        }
        // A flugelhorn's bell is a trumpet's, wider; a bass trombone's a tenor's.
        let (large, scale) = match instrument {
            TROMBONE => (true, 1.0),
            BASS_TROMBONE => (true, 0.93),
            FLUGELHORN => (false, 0.9),
            _ => (false, 1.0),
        };
        let away = (1.0 - opening).max(0.0);
        let (rows, corner, haste) = match (mute, large) {
            (STOPPED, _) => (HORN_STOPPED, 0.7, HASTE),
            (PLUNGER, false) => (SMALL_PLUNGER, 0.8 * away.powf(1.7), HASTE * away),
            (PLUNGER, true) => (LARGE_PLUNGER, 0.4 * away.powf(1.7), HASTE * away),
            (_, false) => (SMALL_STEM_IN, 0.71, HASTE),
            (_, true) => (LARGE_STEM_IN, 0.45, HASTE),
        };
        let mut colour = between(rows, opening);
        for at in [1, 3, 6, 9, 12, 15] {
            colour[at] += f32::ln(scale);
        }
        let hand = mute == STOPPED;
        Self {
            colour,
            corner,
            air: if hand { 1.2 } else { 0.0 },
            effort: if hand { 0.15 } else { 0.0 },
            haste,
        }
    }
}

/// The row at `opening`, in logs, between the two it falls between.
fn between(rows: &[(f32, Row)], opening: f32) -> Row {
    let logs = |row: &Row| {
        let mut row = *row;
        for (at, value) in row.iter_mut().enumerate() {
            if at == 1 || (at >= 3 && at % 3 != 2) {
                *value = value.ln();
            }
        }
        row
    };
    let Some((first, row)) = rows.first() else {
        return [0.0; 18];
    };
    let (mut from, mut under) = (*first, logs(row));
    for (at, row) in rows {
        let over = logs(row);
        if *at >= opening {
            let along = ((opening - from) / (at - from).max(1.0e-6)).clamp(0.0, 1.0);
            return std::array::from_fn(|n| under[n] + (over[n] - under[n]) * along);
        }
        (from, under) = (*at, over);
    }
    under
}

/// One second-order section as the state-variable form computes it: the turn of its corner, its
/// damping, and how much of its band and low outputs is added to what went in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Section {
    turn: f32,
    damping: f32,
    band: f32,
    low: f32,
}

/// What is in the bell now, on its way to what it is to be.
///
/// The state of a section driven by nothing loses `4 g k b²` of its squares each sample, `b`
/// its band output, whatever the turn `g` and the damping `k` were the sample before: it never
/// grows however fast a hand moves.
#[derive(Clone, Debug)]
pub(super) struct Plug {
    pub(super) now: Fitting,
    /// The instrument and mute asked for, and what they are with the hand where it is.
    worn: (usize, usize),
    to: Fitting,
    /// The hand on its way to the opening asked for, through two like delays.
    hand: [f32; 2],
    sections: [Section; SECTIONS],
    steps: [Section; SECTIONS],
    gain: f32,
    gain_step: f32,
    /// The two integrators of each section, for the middle and for the side.
    held: [[[f32; 2]; 2]; SECTIONS],
    /// Samples for which the integrators still leak, all sound having been turned off.
    hushed: u32,
    leak: f32,
    moving: bool,
    /// Whether anything is fed to the sections or still rings in them.
    pub(super) ringing: bool,
}

impl Default for Plug {
    fn default() -> Self {
        Self {
            now: Fitting::NONE,
            worn: (0, 0),
            to: Fitting::NONE,
            hand: [1.0; 2],
            sections: [Section::default(); SECTIONS],
            steps: [Section::default(); SECTIONS],
            gain: 1.0,
            gain_step: 0.0,
            held: [[[0.0; 2]; 2]; SECTIONS],
            hushed: 0,
            leak: 1.0,
            moving: false,
            ringing: false,
        }
    }
}

/// Seconds a mute takes most of the way into the bell or out of it.
const FOLLOW: f32 = 0.006;
/// Seconds of each of the two delays between the opening asked for and the hand: a hand has
/// weight, and an opening read from a lane once a block must not be heard as steps.
const HAND: f32 = 0.015;
/// Seconds the integrators leak for when all sound is turned off, and their time constant then.
const HUSH: f32 = 0.005;
const HUSH_TIME: f32 = 0.0005;

impl Plug {
    /// Puts `worn` in the bell at once.
    pub(super) fn set(&mut self, worn: (usize, usize), opening: f32, rate: f32) {
        let to = Fitting::of(worn, opening);
        let (sections, gain) = design(&to.colour, rate);
        *self = Self {
            now: to,
            worn,
            to,
            hand: [opening; 2],
            sections,
            gain,
            ..Self::default()
        };
    }

    /// One control tick toward `worn`, held open by `opening`.
    pub(super) fn tick(&mut self, worn: (usize, usize), opening: f32, rate: f32, sounding: bool) {
        self.ringing |= sounding;
        if !sounding && self.ringing {
            // Nothing is fed to it: let go of what is too quiet to hear, denormals included.
            let left: f32 = self.held.iter().flatten().flatten().map(|x| x * x).sum();
            if left < 1.0e-12 {
                self.rest();
            }
        }
        if self.hand != [opening; 2] || worn != self.worn {
            let follow = 1.0 - (-(TICK as f32) / (HAND * rate)).exp();
            let mut to = opening;
            for hand in &mut self.hand {
                *hand += (to - *hand) * follow;
                to = *hand;
            }
            if self.hand.iter().all(|hand| (hand - opening).abs() < 1.0e-4) {
                self.hand = [opening; 2];
            }
            self.worn = worn;
            self.to = Fitting::of(worn, self.hand[1]);
        }
        if self.moving {
            // Where the last tick's ramp was heading, without what adding it up lost.
            (self.sections, self.gain) = design(&self.now.colour, rate);
            self.steps = [Section::default(); SECTIONS];
            self.gain_step = 0.0;
            self.moving = false;
        }
        // An open bell is any mute with every gain at nought: go to it and from it where it is.
        let mut to = self.to;
        if to == Fitting::NONE {
            to.colour = silent(&self.now.colour);
        }
        if flat(&self.now.colour) {
            self.now.colour = silent(&to.colour);
        }
        if self.now == to {
            if flat(&self.now.colour) {
                // Not run while the bell is open: what it holds must not be there at the next mute.
                self.rest();
            }
            return;
        }
        self.moving = true;
        let follow = 1.0 - (-(TICK as f32) / (FOLLOW * rate)).exp();
        let mut far = 0.0_f32;
        let mut near = |now: &mut f32, to: &f32| {
            far = far.max((*to - *now).abs());
            *now += (*to - *now) * follow;
        };
        for (now, to) in self.now.colour.iter_mut().zip(&to.colour) {
            near(now, to);
        }
        near(&mut self.now.corner, &to.corner);
        near(&mut self.now.air, &to.air);
        near(&mut self.now.effort, &to.effort);
        near(&mut self.now.haste, &to.haste);
        if far < 1.0e-3 {
            self.now = to;
        }
        let (sections, gain) = design(&self.now.colour, rate);
        let share = 1.0 / TICK as f32;
        for ((step, now), to) in self.steps.iter_mut().zip(&self.sections).zip(&sections) {
            *step = Section {
                turn: (to.turn - now.turn) * share,
                damping: (to.damping - now.damping) * share,
                band: (to.band - now.band) * share,
                low: (to.low - now.low) * share,
            };
        }
        self.gain_step = (gain - self.gain) * share;
    }

    /// Lets go of what the sections hold.
    fn rest(&mut self) {
        self.held = [[[0.0; 2]; 2]; SECTIONS];
        self.ringing = false;
        self.hushed = 0;
    }

    /// Lets nothing ring on: a note that starts in the same moment is heard through a mute that
    /// is itself again a few milliseconds later.
    pub(super) fn hush(&mut self, rate: f32) {
        self.hushed = (HUSH * rate) as u32;
        self.leak = (-1.0 / (HUSH_TIME * rate)).exp();
    }

    pub(super) fn render(&mut self, mid: &mut [f32], side: &mut [f32]) {
        if !self.ringing || !self.moving && flat(&self.now.colour) {
            return;
        }
        for (mid, side) in mid.iter_mut().zip(side.iter_mut()) {
            let keep = if self.hushed > 0 { self.leak } else { 1.0 };
            self.hushed = self.hushed.saturating_sub(1);
            self.gain += self.gain_step;
            *mid *= self.gain;
            *side *= self.gain;
            for ((section, step), held) in self
                .sections
                .iter_mut()
                .zip(&self.steps)
                .zip(&mut self.held)
            {
                section.turn += step.turn;
                section.damping += step.damping;
                section.band += step.band;
                section.low += step.low;
                let Section {
                    turn,
                    damping,
                    band,
                    low,
                } = *section;
                let answer = 1.0 / (1.0 + turn * (turn + damping));
                for (x, [first, second]) in [&mut *mid, &mut *side].into_iter().zip(held) {
                    let through = (*first + turn * (*x - *second)) * answer;
                    let under = *second + turn * through;
                    *first = (2.0 * through - *first) * keep;
                    *second = (2.0 * under - *second) * keep;
                    *x += band * through + low * under;
                }
            }
        }
    }
}

/// Whether every gain in `colour` is nought.
fn flat(colour: &Row) -> bool {
    colour[0] == 0.0 && (2..18).step_by(3).all(|at| colour[at] == 0.0)
}

/// `colour` with every gain at nought.
fn silent(colour: &Row) -> Row {
    let mut colour = *colour;
    colour[0] = 0.0;
    for at in (2..18).step_by(3) {
        colour[at] = 0.0;
    }
    colour
}

/// The sections that give `colour` at `rate`, each keeping its own frequency exactly, and the
/// gain before them.
fn design(colour: &Row, rate: f32) -> ([Section; SECTIONS], f32) {
    let turn = |hz: f32| (PI * hz.exp().min(rate * 0.45) / rate).tan();
    let mut sections = [Section::default(); SECTIONS];
    let shelf = 10.0_f32.powf(colour[2] / 40.0);
    sections[0] = Section {
        turn: turn(colour[1]),
        damping: SQRT_2,
        band: (shelf - 1.0) * SQRT_2,
        low: shelf * shelf - 1.0,
    };
    for (section, peak) in sections[1..].iter_mut().zip(colour[3..].as_chunks::<3>().0) {
        let size = 10.0_f32.powf(peak[2] / 40.0);
        let damping = 1.0 / (size * peak[1].exp());
        *section = Section {
            turn: turn(peak[0]),
            damping,
            band: damping * (size * size - 1.0),
            low: 0.0,
        };
    }
    (sections, 10.0_f32.powf(colour[0] / 20.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every mute a hand works, wherever it fits, held closed, half open and open.
    fn fittings() -> Vec<Fitting> {
        (0..7)
            .flat_map(|instrument| (STEM_IN..=STOPPED).map(move |mute| (instrument, mute)))
            .filter(|worn| fits(worn.0, worn.1))
            .flat_map(|worn| [0.0, 0.5, 1.0].map(|opening| Fitting::of(worn, opening)))
            .collect()
    }

    #[test]
    fn a_mute_moved_as_fast_as_it_can_be_never_grows_what_it_holds() {
        let all = fittings();
        for rate in [44_100.0, 192_000.0] {
            let mut plug = Plug::default();
            plug.set((0, STEM_IN), 0.0, rate);
            plug.ringing = true;
            let held =
                |plug: &Plug| -> f32 { plug.held.iter().flatten().flatten().map(|x| x * x).sum() };
            for n in 0..4_000 {
                // Another mute every tick, with no hand between them.
                plug.now = all[(n * 37) % all.len()];
                let (sections, _) = design(&plug.now.colour, rate);
                for ((step, now), to) in plug.steps.iter_mut().zip(&plug.sections).zip(&sections) {
                    step.turn = (to.turn - now.turn) / TICK as f32;
                    step.damping = (to.damping - now.damping) / TICK as f32;
                }
                plug.moving = true;
                // Nothing is mixed out, so that a section after the first hears only its input.
                for section in &mut plug.sections {
                    (section.band, section.low) = (0.0, 0.0);
                }
                // Filled again every eighth tick: what has died away proves nothing.
                let fed = if n % 8 == 0 { 1.0 } else { 0.0 };
                let before = held(&plug);
                plug.render(&mut [fed; TICK], &mut [-fed; TICK]);
                let after = held(&plug);
                assert!(
                    after.is_finite() && (fed > 0.0 || before > 1.0e-6),
                    "{rate} {n}"
                );
                assert!(
                    fed > 0.0 || after <= before * 1.000_01,
                    "{rate} {n}: {before} to {after}"
                );
            }
        }
    }

    #[test]
    fn a_mute_gives_the_gain_its_row_says_at_every_rate() {
        for worn in [(1, STOPPED), (0, STEM_IN)] {
            let row = Fitting::of(worn, 1.0).colour.map(f64::from);
            // The row's own gain by the formulas its sections were made from.
            let wanted = |hz: f64| {
                let (x, a) = (hz / row[1].exp(), 10.0_f64.powf(row[2] / 40.0));
                let root = f64::from(SQRT_2);
                let shelf = (a * a - x * x).hypot(a * root * x) / (1.0 - x * x).hypot(root * x);
                row[3..].as_chunks::<3>().0.iter().fold(
                    row[0] + 20.0 * shelf.log10(),
                    |gain, [peak, q, db]| {
                        let (x, q, a) = (hz / peak.exp(), q.exp(), 10.0_f64.powf(db / 40.0));
                        let up = (1.0 - x * x).hypot(a * x / q);
                        gain + 20.0 * (up / (1.0 - x * x).hypot(x / (a * q))).log10()
                    },
                )
            };
            for rate in [44_100.0_f32, 96_000.0, 192_000.0] {
                for hz in [300.0, 900.0, 1_550.0, 3_000.0] {
                    let mut plug = Plug::default();
                    plug.set(worn, 1.0, rate);
                    plug.ringing = true;
                    let (mut real, mut turned) = (0.0_f64, 0.0_f64);
                    let ticks = rate as usize / TICK;
                    for tick in 0..ticks {
                        let turn: [f64; TICK] = std::array::from_fn(|n| {
                            std::f64::consts::TAU * hz * (tick * TICK + n) as f64 / f64::from(rate)
                        });
                        let mut mid = turn.map(|turn| turn.sin() as f32);
                        plug.render(&mut mid, &mut [0.0; TICK]);
                        if tick >= ticks / 2 {
                            for (y, turn) in mid.iter().zip(&turn) {
                                real += f64::from(*y) * turn.sin();
                                turned += f64::from(*y) * turn.cos();
                            }
                        }
                    }
                    let counted = ((ticks - ticks / 2) * TICK) as f64;
                    let got = 20.0 * (2.0 * real.hypot(turned) / counted).log10();
                    assert!(
                        (got - wanted(hz)).abs() < 0.6,
                        "{worn:?} {rate} {hz}: {got} against {}",
                        wanted(hz)
                    );
                }
            }
        }
    }
}
