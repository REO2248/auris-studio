//! A stick drawn over ridges, and a tongue sprung against the teeth of a wheel: one exciter
//! that comes round again and again on a body that never stops in between.
//!
//! Neither has an envelope. The hand's speed says when the next ridge comes and how hard it is
//! hit; the wheel gathers way when the crank is turned and runs down when it is let go.

use std::f32::consts::{PI, TAU};

use super::body::{Mode, RUNG};
use super::tables::either_side;
use crate::physical::TICK;
use crate::physical::bars::contact_spectrum;
use crate::physical::body::seeded;

/// An impulse that falls between two samples: the later one's share.
#[derive(Clone, Copy, Default)]
struct Late {
    given: [f32; RUNG],
    waiting: bool,
}

impl Late {
    /// Splits `whole` at `fraction` of the way to the next sample.
    fn split(&mut self, whole: &[f32; RUNG], fraction: f32, now: &mut [f32; RUNG]) {
        for ((late, now), whole) in self.given.iter_mut().zip(now).zip(whole) {
            *now += whole * (1.0 - fraction);
            *late += whole * fraction;
        }
        self.waiting = true;
    }

    /// Hands over what the last sample left.
    fn take(&mut self, now: &mut [f32; RUNG]) -> bool {
        if !self.waiting {
            return false;
        }
        for (now, late) in now.iter_mut().zip(std::mem::take(&mut self.given)) {
            *now += late;
        }
        self.waiting = false;
        true
    }
}

/// Mean of the hand's speed over a stroke, by which it is divided.
const HAND_MEAN: f32 = 0.837;

/// The hand's speed `along` a stroke, from zero to one.
fn hand(along: f32) -> f32 {
    let up = 0.5 - 0.5 * (PI * (along / 0.15).min(1.0)).cos();
    let down = (0.5 * PI * ((along - 0.75) / 0.25).max(0.0)).cos();
    up * down * (1.0 + 0.6 * (0.5 - along)) / HAND_MEAN
}

/// How the gourd's modes take a ridge.
const MIX: [f32; RUNG] = [1.0, 1.0, -1.0, 1.0, -1.0, 0.0, 0.0, 0.0];
/// Contact of the stick with a ridge at the hand's mean speed.
const RIDGE: f32 = 150.0e-6;

/// The guiro's stick.
#[derive(Default)]
pub(super) struct Guiro {
    rate: f32,
    /// How far through the stroke, and what each sample adds; past one, there is none.
    along: f32,
    pace: f32,
    ridges: f32,
    /// Ridges passed, and which half of which ridge comes next.
    passed: f32,
    next: u32,
    strength: f32,
    length: f32,
    seed: u32,
    moving: bool,
    late: Late,
}

impl Guiro {
    pub(super) fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        self.rest();
    }

    pub(super) fn rest(&mut self) {
        self.moving = false;
        self.late = Late::default();
    }

    pub(super) fn is_moving(&self) -> bool {
        self.moving || self.late.waiting
    }

    /// Draws the stick over `ridges` in `seconds`. A stroke still under way is given up.
    pub(super) fn strike(
        &mut self,
        ridges: f32,
        seconds: f32,
        strength: f32,
        length: f32,
        seed: u32,
    ) {
        self.along = 0.0;
        self.pace = 1.0 / (seconds * self.rate);
        self.ridges = ridges;
        self.passed = 0.0;
        self.next = 0;
        self.strength = strength;
        self.length = length;
        self.seed = seed;
        self.moving = true;
    }

    /// Where the next impulse is, in ridges: the stick drops into each groove before it is
    /// caught by the ridge.
    fn place(&self) -> f32 {
        let within = if self.next.is_multiple_of(2) {
            0.7
        } else {
            1.0
        };
        (self.next / 2) as f32 + within + 0.036 * either_side(self.seed, 32 * self.next + 16)
    }

    pub(super) fn step(&mut self, modes: &[Mode], given: &mut [f32; RUNG]) -> bool {
        let mut met = self.late.take(given);
        if !self.moving {
            return met;
        }
        let speed = hand(self.along);
        let onward = self.ridges * speed * self.pace;
        let place = self.place();
        if self.passed + onward >= place && place < self.ridges {
            let fraction = ((place - self.passed) / onward.max(1.0e-12)).clamp(0.0, 1.0);
            let salt = 32 * self.next + 17;
            let size = if self.next.is_multiple_of(2) {
                0.4
            } else {
                1.0
            };
            let size = size * self.strength * speed * (1.0 + 0.15 * either_side(self.seed, salt));
            let seconds = RIDGE * self.length * speed.max(0.2).powf(-0.3);
            let mut whole = [0.0; RUNG];
            for (index, (whole, mode)) in whole.iter_mut().zip(modes).enumerate() {
                let share = 1.0 + 0.2 * either_side(self.seed, salt + 1 + index as u32);
                *whole = size * MIX[index] * share * contact_spectrum(mode.hz, seconds);
            }
            self.late.split(&whole, fraction, given);
            self.next += 1;
            met = true;
        }
        self.passed += onward;
        self.along += self.pace;
        self.moving = self.along < 1.0;
        met
    }

    #[cfg(test)]
    pub(super) fn hits(&self) -> u32 {
        self.next
    }
}

const TEETH: usize = 12;
/// Seconds in which the wheel comes to speed, and in which it runs down.
const GATHERS: f32 = 0.120;
const RUNS_DOWN: f32 = 0.040;
/// Contact of the tongue with the wood.
const TONGUE: f32 = 50.0e-6;
/// Teeth a second under which the tongue is heard to bounce, how much later and how softly.
const BOUNCES: f32 = 35.0;
const BOUNCE: (f32, f32) = (0.012, 0.25);
/// How near a tooth the tongue rests, in teeth.
const NEAR: f32 = 0.05;
const WHEEL: u32 = 0x5EED_0200;

/// The ratchet's wheel.
#[derive(Default)]
pub(super) struct Ratchet {
    rate: f32,
    /// Strength of each tooth, its place against an even one, and how the box takes it.
    teeth: [(f32, f32, [f32; RUNG]); TEETH],
    /// Teeth a second now, and where the crank is taking it.
    speed: f32,
    target: f32,
    lag: f32,
    /// Teeth passed since the last whole turn, and the next one to come.
    passed: f32,
    next: usize,
    length: f32,
    seed: u32,
    clicks: u32,
    moving: bool,
    late: Late,
    /// The tongue's second click: samples until it, its strength and whose mix it has.
    bounce: Option<(usize, f32, usize)>,
}

impl Ratchet {
    pub(super) fn new() -> Self {
        Self {
            teeth: std::array::from_fn(|tooth| {
                let salt = 32 * tooth as u32;
                (
                    1.0 + 0.35 * either_side(WHEEL, salt),
                    0.22 * either_side(WHEEL, salt + 1),
                    std::array::from_fn(|mode| {
                        let index = salt + 2 + 2 * mode as u32;
                        let sign = if seeded(WHEEL, index) < 0.5 {
                            -1.0
                        } else {
                            1.0
                        };
                        sign * (0.6 + 0.8 * seeded(WHEEL, index + 1))
                    }),
                )
            }),
            ..Self::default()
        }
    }

    pub(super) fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        self.rest();
    }

    pub(super) fn rest(&mut self) {
        self.speed = 0.0;
        self.target = 0.0;
        self.passed = 0.0;
        self.next = 0;
        self.moving = false;
        self.late = Late::default();
        self.bounce = None;
    }

    pub(super) fn is_moving(&self) -> bool {
        self.moving || self.late.waiting || self.bounce.is_some()
    }

    fn place(&self) -> f32 {
        self.next as f32 + self.teeth[self.next % TEETH].1
    }

    /// Takes the crank: the wheel goes on from where it is, or starts just short of a tooth.
    pub(super) fn strike(&mut self, target: f32, length: f32, seed: u32) {
        if !self.moving {
            self.speed = 0.0;
            self.passed = self.place() - NEAR;
            self.seed = seed;
            self.clicks = 0;
        }
        self.moving = true;
        self.lag = GATHERS;
        self.turn(target, length);
    }

    /// Turns the crank at another speed.
    pub(super) fn turn(&mut self, target: f32, length: f32) {
        self.target = target;
        self.length = length;
    }

    /// Lets go of the crank.
    pub(super) fn release(&mut self) {
        self.target = 0.0;
        self.lag = RUNS_DOWN;
    }

    pub(super) fn tick(&mut self) {
        if !self.moving {
            return;
        }
        // No hand turns a crank evenly.
        let target = self.target * (1.0 + 0.05 * (TAU * self.passed / TEETH as f32).sin());
        let step = 1.0 - (-(TICK as f32) / (self.lag * self.rate)).exp();
        self.speed += (target - self.speed) * step;
        if self.target == 0.0 && self.passed + self.speed * self.lag < self.place() {
            self.moving = false;
            self.speed = 0.0;
        }
    }

    pub(super) fn step(&mut self, modes: &[Mode], given: &mut [f32; RUNG]) -> bool {
        let mut met = self.late.take(given);
        if let Some((left, size, tooth)) = &mut self.bounce {
            if *left == 0 {
                let (size, tooth) = (*size, *tooth);
                self.bounce = None;
                let whole = self.click(modes, size, tooth);
                for (given, whole) in given.iter_mut().zip(whole) {
                    *given += whole;
                }
                met = true;
            } else {
                *left -= 1;
            }
        }
        if !self.moving {
            return met;
        }
        let onward = self.speed / self.rate;
        let place = self.place();
        if self.passed + onward >= place {
            let fraction = ((place - self.passed) / onward.max(1.0e-12)).clamp(0.0, 1.0);
            let tooth = self.next % TEETH;
            let salt = 2 * self.clicks;
            let size = self.teeth[tooth].0
                * (self.speed / 12.0).min(1.0).powf(0.35)
                * (1.0 + 0.075 * either_side(self.seed, salt));
            let whole = self.click(modes, size, tooth);
            self.late.split(&whole, fraction, given);
            if self.speed < BOUNCES {
                let after = BOUNCE.0 * (1.0 + 0.1 * either_side(self.seed, salt + 1));
                self.bounce = Some((
                    (after * self.rate) as usize,
                    BOUNCE.1 * size,
                    (tooth + 5) % TEETH,
                ));
            }
            self.clicks = self.clicks.wrapping_add(1);
            self.next += 1;
            met = true;
        }
        self.passed += onward;
        if self.passed >= TEETH as f32 + 1.0 {
            self.passed -= TEETH as f32;
            self.next -= TEETH;
        }
        met
    }

    #[cfg(test)]
    pub(super) fn hits(&self) -> u32 {
        self.clicks
    }

    fn click(&self, modes: &[Mode], size: f32, tooth: usize) -> [f32; RUNG] {
        let mut whole = [0.0; RUNG];
        let mix = &self.teeth[tooth].2;
        for ((whole, mix), mode) in whole.iter_mut().zip(mix).zip(modes) {
            *whole = size * mix * contact_spectrum(mode.hz, TONGUE * self.length);
        }
        whole
    }
}
