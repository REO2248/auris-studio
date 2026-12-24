//! One hard thing thrown at another: the contact solved when the stroke starts, and its force
//! played into the body as the samples go by.
//!
//! These contacts last from a tenth of a millisecond to a few, and within one of them the finger
//! cymbals touch several times, each touch meeting the discs in the phase the last one left them
//! in. At the output's rate that is wrong by several decibels, and differently at every rate, so
//! the contact is solved in steps cut from its own length. What comes out is a curve of force,
//! which a [`Pulse`] hands to the body's phasors sample by sample: the second touch sounds when
//! it happens and nothing starts on a step.

use super::body::Mode;
use crate::physical::coupled::{Contact, ContactMode, CoupledHammer, Law};
use crate::physical::hammer::Blow;
use crate::physical::rotors::{LANES, Lane, pole};

/// Longest contact played, in seconds.
pub(super) const LONGEST: f32 = 0.008_4;
/// Most steps of one contact.
const STEPS: usize = 772;
const GROUPS: usize = 3;
/// Halvings of the search for the force in each step.
const HALVINGS: u32 = 14;

/// What is thrown, and how finely its contact is cut.
#[derive(Clone, Copy, Debug)]
pub(super) struct Beater {
    /// Speed at full velocity, in metres per second.
    pub speed: f32,
    pub mass: f32,
    /// Stiffness of the face at the middle of the hardness control.
    pub stiffness: f32,
    pub exponent: f32,
    pub loss: f32,
    /// Steps to the length of a contact with a rigid wall, and how many such lengths are watched.
    pub fineness: f32,
    pub window: f32,
    /// Whether a contact is kept within one period of the body's lowest mode. A longer one only
    /// leans on the body: a stronger stroke would be no louder, and since the lowest mode takes
    /// least of it, a softer beater would sound brighter.
    pub springs: bool,
    /// Whether the hard half of the control climbs less steeply, from wood to metal.
    pub metal: bool,
}

impl Beater {
    /// The face's stiffness at `hardness`, from zero to one.
    pub(super) fn stiffness(&self, hardness: f32) -> f32 {
        let turn = 2.0 * (hardness - 0.5);
        let base: f32 = if self.metal && turn > 0.0 { 4.0 } else { 10.0 };
        self.stiffness * base.powf(turn)
    }
}

/// Solves contacts. One is enough for the section: a contact is over before the next is begun.
#[derive(Default)]
pub(super) struct Solver {
    hammer: CoupledHammer,
    re: [Lane; GROUPS],
    im: [Lane; GROUPS],
    cosine: [Lane; GROUPS],
    sine: [Lane; GROUPS],
    reach: [Lane; GROUPS],
    push_re: [Lane; GROUPS],
    push_im: [Lane; GROUPS],
    /// The force over each step, in newtons.
    curve: Vec<f32>,
    /// Seconds between the entries of `curve`.
    step: f32,
}

impl Solver {
    /// The only method that allocates.
    pub(super) fn prepare(&mut self) {
        self.curve = Vec::with_capacity(STEPS);
    }

    /// Throws `beater` at `speed` against a body whose modes are `modes` and are now at `at`.
    /// `false` when nothing came of it.
    pub(super) fn solve(
        &mut self,
        beater: &Beater,
        speed: f32,
        mut stiffness: f32,
        modes: &[Mode],
        at: impl Fn(usize) -> (f32, f32),
    ) -> bool {
        self.curve.clear();
        // The contact with a rigid wall, taken for the half sine equal to it in depth and speed.
        let grows = beater.exponent + 1.0;
        let mut depth = (0.5 * grows * beater.mass * speed * speed / stiffness).powf(1.0 / grows);
        let mut seconds = 2.94 * depth / speed;
        let lowest = modes.first().map_or(1_000.0, |mode| mode.hz);
        if beater.springs && seconds > 1.0 / lowest {
            seconds = 1.0 / lowest;
            depth = seconds * speed / 2.94;
            stiffness = 0.5 * grows * beater.mass * speed * speed / depth.powf(grows);
        }
        self.step = seconds / beater.fineness;
        let rate = self.step.recip();
        for lanes in [
            &mut self.re,
            &mut self.im,
            &mut self.cosine,
            &mut self.sine,
            &mut self.reach,
            &mut self.push_re,
            &mut self.push_im,
        ] {
            *lanes = [[0.0; LANES]; GROUPS];
        }
        let (mut start, mut compliance) = (0.0, 0.0);
        for (index, mode) in modes.iter().enumerate().take(GROUPS * LANES) {
            let (group, lane) = (index / LANES, index % LANES);
            let mut touch = ContactMode {
                projection: mode.push,
                drive: mode.push * self.step,
                ..ContactMode::default()
            };
            touch.tune(mode.hz, rate);
            let (re, im) = at(index);
            (self.cosine[group][lane], self.sine[group][lane]) = pole(mode.hz, mode.nepers, rate);
            self.reach[group][lane] = touch.reach;
            self.push_re[group][lane] = touch.push_re;
            self.push_im[group][lane] = touch.push_im;
            (self.re[group][lane], self.im[group][lane]) = (re, im);
            start += touch.reach * im;
            compliance += touch.reach * touch.push_im;
        }
        self.hammer.throw(
            Blow {
                speed,
                mass: beater.mass,
                stiffness,
                exponent: beater.exponent,
                loss: beater.loss,
                impedance: 0.0,
                period: 0.0,
                position: 0.0,
            },
            Contact {
                limit: (beater.window * seconds).min(LONGEST),
                clear: depth.min(2.0e-4),
                steps: HALVINGS,
                law: Law::Midpoint {
                    seconds: 0.0,
                    weight: 0.0,
                },
            },
            start,
            rate,
        );
        let groups = modes.len().div_ceil(LANES).min(GROUPS);
        while self.hammer.is_striking() && self.curve.len() < STEPS {
            let force = self.advance(groups, compliance);
            self.curve.push(force);
        }
        self.hammer.rest();
        if self.curve.last().is_some_and(|last| *last > 0.0) {
            // The window closed on a contact: let go of it rather than drop it.
            let from = self.curve.len() - self.curve.len() / 4;
            let count = (self.curve.len() - from) as f32;
            for (index, force) in self.curve[from..].iter_mut().enumerate() {
                let along = (index + 1) as f32 / count;
                *force *= 0.5 + 0.5 * (std::f32::consts::PI * along).cos();
            }
        }
        let sum: f32 = self.curve.iter().sum();
        sum.is_finite() && sum > 0.0
    }

    /// One step of body and beater, and the force between them.
    fn advance(&mut self, groups: usize, compliance: f32) -> f32 {
        let (mut place, mut free) = ([0.0_f32; LANES], [0.0_f32; LANES]);
        for group in 0..groups {
            let (re, im) = (&mut self.re[group], &mut self.im[group]);
            let (cosine, sine) = (&self.cosine[group], &self.sine[group]);
            let reach = &self.reach[group];
            for lane in 0..LANES {
                place[lane] += reach[lane] * im[lane];
                let turned = cosine[lane] * re[lane] - sine[lane] * im[lane];
                im[lane] = sine[lane] * re[lane] + cosine[lane] * im[lane];
                re[lane] = turned;
                free[lane] += reach[lane] * im[lane];
            }
        }
        let force = self
            .hammer
            .step(place.iter().sum(), free.iter().sum(), compliance);
        if force != 0.0 {
            for group in 0..groups {
                for lane in 0..LANES {
                    self.re[group][lane] += self.push_re[group][lane] * force;
                    self.im[group][lane] += self.push_im[group][lane] * force;
                }
            }
        }
        force
    }

    /// Seconds from the first touch to the last, for the picture.
    pub(super) fn seconds(&self) -> f32 {
        let last = self.curve.iter().rposition(|force| *force > 0.0);
        last.map_or(0, |last| last + 1) as f32 * self.step
    }

    #[cfg(test)]
    pub(super) fn curve(&self) -> (&[f32], f32) {
        (&self.curve, self.step)
    }

    /// Where the body's mode `index` was left, and how fast the beater flew off.
    #[cfg(test)]
    pub(super) fn left(&self, index: usize) -> (f32, f32) {
        let (group, lane) = (index / LANES, index % LANES);
        (self.re[group][lane], self.im[group][lane])
    }

    #[cfg(test)]
    pub(super) fn exit_speed(&self) -> f32 {
        self.hammer.exit_speed()
    }
}

/// Force still to be played, as the impulse each coming sample gives the body.
#[derive(Default)]
pub(super) struct Pulse {
    ring: Vec<f32>,
    cursor: usize,
    /// Samples until all of it is played.
    left: usize,
}

impl Pulse {
    /// The only method that allocates.
    pub(super) fn prepare(&mut self, rate: f32) {
        self.ring = vec![0.0; (0.008_5 * rate).ceil() as usize + 2];
        self.clear();
    }

    pub(super) fn clear(&mut self) {
        self.ring.fill(0.0);
        self.cursor = 0;
        self.left = 0;
    }

    pub(super) fn is_playing(&self) -> bool {
        self.left > 0
    }

    /// Adds the contact `solver` has just solved, beginning at the next sample. Each step is
    /// shared between the two samples it falls between.
    pub(super) fn add(&mut self, solver: &Solver, rate: f32) {
        let curve = &solver.curve;
        // A step longer than a sample is cut into equal parts along the line between its
        // neighbours, or the samples between would hear nothing.
        let parts = (solver.step * rate).ceil().max(1.0) as usize;
        let step = solver.step / parts as f32 * rate;
        let size = self.ring.len();
        for index in 0..curve.len() * parts {
            let force = if parts == 1 {
                curve[index]
            } else {
                let along = ((index as f32 + 0.5) / parts as f32 - 0.5).max(0.0);
                let low = along as usize;
                let high = (low + 1).min(curve.len() - 1);
                curve[low] + (curve[high] - curve[low]) * (along - low as f32)
            };
            let place = (index as f32 + 0.5) * step;
            let (whole, fraction) = (place as usize, place.fract());
            if whole + 1 >= size {
                break;
            }
            let impulse = force * step / rate;
            self.ring[(self.cursor + whole) % size] += impulse * (1.0 - fraction);
            self.ring[(self.cursor + whole + 1) % size] += impulse * fraction;
            self.left = self.left.max(whole + 2);
        }
    }

    /// The impulses of the next `out.len()` samples.
    pub(super) fn take(&mut self, out: &mut [f32]) {
        for sample in out.iter_mut() {
            *sample = std::mem::take(&mut self.ring[self.cursor]);
            self.cursor = (self.cursor + 1) % self.ring.len();
        }
        self.left = self.left.saturating_sub(out.len());
    }
}
