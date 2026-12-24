//! A ringing head: one phasor for each of its modes, turned, looked at, pushed and heard in
//! separate steps, so that a hand can be solved against the head inside a sample.
//!
//! The phasor's real half is the mode's speed and its imaginary half its displacement times its
//! angular frequency, both for unit modal mass: half the sum of their squares is joules.

use std::sync::Arc;

use super::heads::{Bessel, HeadTable, OpenHead};
use crate::physical::rotors::{LANES, Lane, pole};

/// Most modes of a head.
pub(super) const MODES: usize = 128;
/// Below this a mode is put to exact rest, long before its arithmetic can reach the denormal
/// range. Each on its own: a group mixes modes that ring for a second with some that are gone in
/// ten milliseconds, and those would run on denormal numbers while the others sound.
const REST: f32 = 1.0e-18;

/// Puts a slow phasor to rest and returns twice the energy of the others.
pub(super) fn settle(re: &mut [Lane], im: &mut [Lane]) -> f32 {
    let mut total = 0.0;
    for (re, im) in re.iter_mut().zip(im.iter_mut()) {
        for lane in 0..LANES {
            if re[lane].abs() + im[lane].abs() < REST {
                re[lane] = 0.0;
                im[lane] = 0.0;
            }
            total += re[lane] * re[lane] + im[lane] * im[lane];
        }
    }
    total
}

#[derive(Clone, Debug)]
pub(super) struct Bank {
    table: HeadTable,
    rate: f32,
    semitones: f32,
    /// Groups of modes in use.
    groups: usize,
    re: Vec<Lane>,
    im: Vec<Lane>,
    cosine: Vec<Lane>,
    sine: Vec<Lane>,
    /// The poles with the head at rest; the two above are these turned by the glide.
    cosine_still: Vec<Lane>,
    sine_still: Vec<Lane>,
    listen_re: Vec<Lane>,
    listen_im: Vec<Lane>,
    /// One over the angular frequency.
    reach: Vec<Lane>,
    /// How far a mode turns in a sample, times how much of its stiffness is the head's tension.
    taut: Vec<Lane>,
    /// What the microphone hears at once of a force held on a unit of shape: minus the bank's
    /// own answer to a steady one, so that a steady push makes no sound at any rate.
    direct: Vec<Lane>,
    /// Impulses waiting for [`Bank::take`].
    push: Vec<Lane>,
}

impl Bank {
    /// Solves the head. Allocates: only from `prepare`.
    pub(super) fn new(head: &OpenHead, bessel: &Arc<Bessel>, rate: f32) -> Self {
        let empty = || vec![[0.0; LANES]; MODES / LANES];
        Self {
            table: HeadTable::solve(head, MODES, bessel),
            rate,
            semitones: 0.0,
            groups: MODES / LANES,
            re: empty(),
            im: empty(),
            cosine: empty(),
            sine: empty(),
            cosine_still: empty(),
            sine_still: empty(),
            listen_re: empty(),
            listen_im: empty(),
            reach: empty(),
            taut: empty(),
            direct: empty(),
            push: empty(),
        }
    }

    pub(super) fn table(&self) -> &HeadTable {
        &self.table
    }

    /// Tunes the lowest `modes` of the head. `damping` multiplies every loss. What rings goes on
    /// from where it is. Never with a hand on the head: its contact was solved for the old poles.
    pub(super) fn tune(&mut self, modes: usize, semitones: f32, damping: f32) {
        self.semitones = semitones;
        self.groups = modes.div_ceil(LANES).min(MODES / LANES);
        let dt = 1.0 / self.rate;
        for mode in 0..MODES {
            let (group, lane) = (mode / LANES, mode % LANES);
            let own = if mode < modes.min(self.table.len()) {
                self.table.at(mode, semitones)
            } else {
                Default::default()
            };
            let heard = own.hz > 0.0 && own.hz < 0.45 * self.rate;
            let (c, s) = if heard {
                pole(own.hz, own.nepers * damping, self.rate)
            } else {
                self.re[group][lane] = 0.0;
                self.im[group][lane] = 0.0;
                (0.0, 0.0)
            };
            let put = |lanes: &mut Vec<Lane>, value: f32| {
                lanes[group][lane] = if heard { value } else { 0.0 };
            };
            let omega = std::f32::consts::TAU * own.hz;
            let (wide, tall) = (f64::from(c), f64::from(s));
            let still = 1.0 - 2.0 * wide + wide * wide + tall * tall;
            // `listen_im` is minus the frequency times the weight in phase, `listen_re` minus
            // the frequency times the one a quarter late.
            let answer = f64::from(own.listen_im) * tall
                + f64::from(own.listen_re) * (wide - wide * wide - tall * tall);
            put(&mut self.cosine_still, c);
            put(&mut self.sine_still, s);
            put(&mut self.cosine, c);
            put(&mut self.sine, s);
            put(&mut self.listen_re, own.listen_re);
            put(&mut self.listen_im, own.listen_im);
            put(&mut self.reach, 1.0 / omega.max(1.0));
            put(&mut self.taut, omega * dt * own.share);
            put(&mut self.direct, (-answer / still * f64::from(dt)) as f32);
        }
    }

    /// Tightens the head by how hard it swings. Never with a hand on it, as [`Bank::tune`].
    pub(super) fn glide(&mut self, energy: f32) {
        let tighter = (1.0 + self.table.glide(self.semitones) * energy).sqrt() - 1.0;
        for group in 0..self.groups {
            for lane in 0..LANES {
                let turn = (self.taut[group][lane] * tighter).min(0.2);
                let (c, s) = (1.0 - 0.5 * turn * turn, turn * (1.0 - turn * turn / 6.0));
                let still = (self.cosine_still[group][lane], self.sine_still[group][lane]);
                self.cosine[group][lane] = still.0 * c - still.1 * s;
                self.sine[group][lane] = still.1 * c + still.0 * s;
            }
        }
    }

    /// One sample of every mode on its own.
    pub(super) fn turn(&mut self) {
        let poles = self.cosine.iter().zip(&self.sine);
        for ((re, im), (c, s)) in self
            .re
            .iter_mut()
            .zip(&mut self.im)
            .zip(poles)
            .take(self.groups)
        {
            for lane in 0..LANES {
                let turned = c[lane] * re[lane] - s[lane] * im[lane];
                im[lane] = s[lane] * re[lane] + c[lane] * im[lane];
                re[lane] = turned;
            }
        }
    }

    /// Fills in how far each mode moves at a place, and returns what the microphone hears at
    /// once of a unit force there.
    pub(super) fn shape(&self, radius: f32, angle: f32, shape: &mut [Lane]) -> f32 {
        shape.fill([0.0; LANES]);
        let mut direct = 0.0;
        self.table.shapes(
            self.semitones,
            radius,
            angle,
            self.groups * LANES,
            |mode, value| {
                shape[mode / LANES][mode % LANES] = value;
                direct += value * self.direct[mode / LANES][mode % LANES];
            },
        );
        direct
    }

    /// Where the head is at a place, in metres.
    pub(super) fn look(&self, shape: &[Lane]) -> f32 {
        let mut place = [0.0_f32; LANES];
        for ((shape, reach), im) in shape
            .iter()
            .zip(&self.reach)
            .zip(&self.im)
            .take(self.groups)
        {
            for lane in 0..LANES {
                place[lane] += shape[lane] * reach[lane] * im[lane];
            }
        }
        place.iter().sum()
    }

    /// How far a unit force at `there`, held for a sample, has moved the head at `here` by the
    /// end of it.
    pub(super) fn compliance(&self, here: &[Lane], there: &[Lane]) -> f64 {
        let mut sum = 0.0;
        for group in 0..self.groups {
            for lane in 0..LANES {
                sum += f64::from(here[group][lane] * there[group][lane])
                    * f64::from(self.sine[group][lane] * self.reach[group][lane]);
            }
        }
        sum / f64::from(self.rate)
    }

    /// Adds a force held for this sample at a place; [`Bank::take`] gives them all to the head.
    pub(super) fn push(&mut self, shape: &[Lane], force: f32) {
        let impulse = force / self.rate;
        for (push, shape) in self.push.iter_mut().zip(shape).take(self.groups) {
            for lane in 0..LANES {
                push[lane] += shape[lane] * impulse;
            }
        }
    }

    pub(super) fn take(&mut self) {
        for group in 0..self.groups {
            for lane in 0..LANES {
                let push = self.push[group][lane];
                self.re[group][lane] += self.cosine[group][lane] * push;
                self.im[group][lane] += self.sine[group][lane] * push;
            }
            self.push[group] = [0.0; LANES];
        }
    }

    /// The sound at the microphone, in pascal.
    pub(super) fn listen(&self) -> f32 {
        let mut heard = [0.0_f32; LANES];
        let state = self.re.iter().zip(&self.im);
        let ears = self.listen_re.iter().zip(&self.listen_im);
        for ((re, im), (ear_re, ear_im)) in state.zip(ears).take(self.groups) {
            for lane in 0..LANES {
                heard[lane] += ear_re[lane] * re[lane] + ear_im[lane] * im[lane];
            }
        }
        heard.iter().sum()
    }

    /// Puts modes that have stopped to exact rest and returns the energy of the rest, in joules.
    pub(super) fn settle(&mut self) -> f32 {
        0.5 * settle(&mut self.re, &mut self.im)
    }

    /// Stops everything, the glide too: the next stroke finds the head as it was tuned.
    pub(super) fn rest(&mut self) {
        self.re.fill([0.0; LANES]);
        self.im.fill([0.0; LANES]);
        self.cosine.copy_from_slice(&self.cosine_still);
        self.sine.copy_from_slice(&self.sine_still);
    }

    /// Size of a mode's phasor, for a picture.
    pub(super) fn swing(&self, mode: usize) -> f32 {
        let (group, lane) = (mode / LANES, mode % LANES);
        self.re[group][lane].hypot(self.im[group][lane])
    }

    /// Where the head is at a place, from its lowest modes only, for a picture.
    pub(super) fn sketch(&self, radius: f32, angle: f32) -> f32 {
        const DRAWN: usize = 24;
        let mut place = 0.0;
        self.table
            .shapes(self.semitones, radius, angle, DRAWN, |mode, value| {
                let (group, lane) = (mode / LANES, mode % LANES);
                place += value * self.reach[group][lane] * self.im[group][lane];
            });
        place
    }

    /// The energy that a contact without losses keeps to the last digit: each mode's joules
    /// times `sin(a) / a` of the angle `a` it turns in a sample. For a head without damping.
    #[cfg(test)]
    pub(super) fn kept(&self) -> f64 {
        let mut sum = 0.0;
        for mode in 0..self.groups * LANES {
            let (group, lane) = (mode / LANES, mode % LANES);
            let angle = f64::from(self.sine[group][lane]).atan2(self.cosine[group][lane].into());
            if angle > 0.0 {
                sum += 0.5 * f64::from(self.swing(mode)).powi(2) * angle.sin() / angle;
            }
        }
        sum
    }

    #[cfg(test)]
    pub(super) fn words(&self) -> impl Iterator<Item = f32> {
        self.re.iter().chain(&self.im).flatten().copied()
    }
}
