//! The wires under a field drum: eight that stand for twenty, each a string of twelve lumps
//! pressed on the lower head from below.
//!
//! Places are measured from where wire and head rest on each other, away from the head, and
//! forces from the one that holds them together there. So rest is all zeros, exactly, and that
//! the wires leave the head, come back late and buzz is a result and not a setting.

use crate::physical::body::seeded;
use crate::physical::rotors::{LANES, Lane};

/// Most lumps of a wire.
pub(super) const POINTS: usize = 12;
/// How much of the head's radius the outermost lumps reach.
const BED: f32 = 0.92;
/// Real wires that the eight stand for.
const REAL: f32 = 20.0;

/// One real wire. The set fitted to snare drums, at a twelfth of its mass and stiffness: on this
/// slack head a heavier one pulls the note down and stops the buzz.
const MASS: f32 = 1.09e-3 / 12.0;
const SPEED: f32 = 18.8;
/// Newtons per kilogram that press the wires on the head.
const PRESS: f32 = 67.8;
/// Newtons per metre of the contact of one of twelve lumps, and its loss in seconds.
const STIFFNESS: f32 = 1.51e5 / 12.0;
const CONTACT_LOSS: f32 = 14.2e-6;
/// Nepers per second a free wire loses.
const LOSS: f32 = 9.44;
/// How far the wires differ from each other in mass and tension, and in press.
const UNEVEN: f32 = 0.12;
const UNEVEN_PRESS: f32 = 0.24;

#[derive(Clone, Debug)]
pub(super) struct Wires {
    points: usize,
    dt: f32,
    /// Place and speed of every lump, wires side by side.
    place: [Lane; POINTS],
    speed: [Lane; POINTS],
    /// Time step over mass of a lump, of each wire.
    light: Lane,
    /// What a step of bend adds to a lump's speed.
    pull: Lane,
    /// Newtons that hold a lump on the head.
    press: Lane,
    stiffness: f32,
    /// One over what wire and head together give way, of every lump.
    give: [Lane; POINTS],
}

impl Wires {
    pub(super) fn new(radius: f32, points: usize, rate: f32) -> Self {
        let dt = 1.0 / rate;
        // They end just inside the hoops.
        let length = 2.0 * radius * 0.95;
        let gap = length / (points + 1) as f32;
        let uneven = |wire: usize, of: u32| 2.0 * seeded(0x317e, wire as u32 * 3 + of) - 1.0;
        let line = MASS / length * REAL / LANES as f32;
        let mass: Lane = std::array::from_fn(|w| line * gap * (1.0 + UNEVEN * uneven(w, 0)));
        let tension: Lane =
            std::array::from_fn(|w| line * SPEED * SPEED * (1.0 + UNEVEN * uneven(w, 1)));
        Self {
            points,
            dt,
            place: Default::default(),
            speed: Default::default(),
            light: mass.map(|mass| dt / mass),
            pull: std::array::from_fn(|w| tension[w] / gap / mass[w] * dt),
            press: std::array::from_fn(|w| PRESS * mass[w] * (1.0 + UNEVEN_PRESS * uneven(w, 2))),
            stiffness: STIFFNESS * REAL / LANES as f32 * POINTS as f32 / points as f32,
            give: Default::default(),
        }
    }

    pub(super) fn points(&self) -> usize {
        self.points
    }

    /// Radius of a pair of lumps, one on each side of the middle, over the head's.
    pub(super) fn radius(points: usize, pair: usize) -> f32 {
        BED * (2 * pair + 1) as f32 / (points + 1) as f32
    }

    /// Takes on the head: `mobility` bounds the speed a unit impulse on every lump of a wire
    /// gives it at each lump, which the contact is solved with.
    pub(super) fn meet(&mut self, mobility: &[f32; POINTS]) {
        let held = self.stiffness * (self.dt * self.dt + self.dt * CONTACT_LOSS);
        for (give, mobility) in self.give.iter_mut().zip(mobility) {
            *give = self
                .light
                .map(|light| 1.0 / (1.0 + held * (light / self.dt + LANES as f32 * mobility)));
        }
    }

    pub(super) fn rest(&mut self) {
        self.place = Default::default();
        self.speed = Default::default();
    }

    /// Lays the wires on a head that is already moving: started at rest they would be a blow.
    pub(super) fn lay(&mut self, place: &[f32; POINTS], speed: &[f32; POINTS]) {
        for point in 0..POINTS {
            let on = place[point] > 0.0;
            self.place[point] = [if on { place[point] } else { 0.0 }; LANES];
            self.speed[point] = [if on { speed[point] } else { 0.0 }; LANES];
        }
    }

    pub(super) fn scale(&mut self, by: f32) {
        for value in self.place.iter_mut().chain(&mut self.speed).flatten() {
            *value *= by;
        }
    }

    /// One step under a head at `place` moving at `speed`. Returns the force of each lump on the
    /// head over that at rest. `softly` is how much weaker than meant everything is played, which
    /// presses the wires on as much more.
    pub(super) fn step(
        &mut self,
        place: &[f32; POINTS],
        speed: &[f32; POINTS],
        softly: f32,
    ) -> [f32; POINTS] {
        let dt = self.dt;
        let keep = 1.0 - 2.0 * LOSS * dt;
        let (stiff, lossy) = (self.stiffness, self.stiffness * CONTACT_LOSS);
        let mut push = [0.0; POINTS];
        let mut left = [0.0; LANES];
        for point in 0..self.points {
            let here = self.place[point];
            let right = if point + 1 < self.points {
                self.place[point + 1]
            } else {
                [0.0; LANES]
            };
            let (wide, fast, give) = (place[point], speed[point], self.give[point]);
            let mut sum = 0.0;
            for w in 0..LANES {
                let bend = left[w] - 2.0 * here[w] + right[w];
                let free = keep * self.speed[point][w] + self.pull[w] * bend;
                let there = here[w] + dt * free;
                let force = give[w] * (stiff * (wide - there) + lossy * (fast - free));
                let force = force.max(-self.press[w] / softly);
                let now = free + self.light[w] * force;
                self.speed[point][w] = now;
                self.place[point][w] = here[w] + dt * now;
                sum += force;
            }
            push[point] = sum;
            left = here;
        }
        push
    }

    #[cfg(test)]
    pub(super) fn stiffen(&mut self, by: f32) {
        self.stiffness *= by;
    }

    /// Joules in the wires' motion and tension.
    #[cfg(test)]
    pub(super) fn energy(&self) -> f32 {
        let mut sum = 0.0;
        for w in 0..LANES {
            let mass = self.dt / self.light[w];
            let spring = self.pull[w] / self.dt * mass;
            let mut left = 0.0;
            for point in 0..=self.points {
                let here = self.place.get(point).filter(|_| point < self.points);
                let here = here.map_or(0.0, |lane| lane[w]);
                sum += 0.5 * spring * (here - left) * (here - left);
                left = here;
            }
            for speed in &self.speed[..self.points] {
                sum += 0.5 * mass * speed[w] * speed[w];
            }
        }
        sum
    }
}
