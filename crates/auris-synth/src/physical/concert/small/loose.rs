//! The vibraslap's rattle: pins loose in their holes, in a box on the end of a springy rod.
//!
//! Nothing repeats the clack. The rod swings, the box takes the pins with it, and each pin is
//! left behind until the far wall of its hole catches it up. When the rod no longer shakes the
//! box harder than the pins stick to their holes, they stop.

use super::body::{Mode, RUNG};
use super::tables::either_side;
use crate::physical::bars::contact_spectrum;
use crate::physical::body::seeded;
use crate::physical::rotors::pole;

const PINS: usize = 8;
/// The rod, in hertz and nepers a second.
const ROD: (f32, f32) = (27.2, 1.7);
/// Slack of a pin in its hole, in metres, and how far the holes differ.
const GAP: f32 = 0.004;
const UNEVEN: f32 = 0.12;
/// What a wall gives back, and the friction of a pin in its hole.
const BOUNCE: f32 = 0.45;
const FRICTION: f32 = 0.25;
/// Kilograms of a pin, and the root of the box's modal mass.
const PIN: f32 = 0.002_2;
const BOX: f32 = 0.360_555;
/// Speed under which a pin that meets a wall stays there, in metres per second.
const QUIET: f32 = 0.02;
/// Contact of a pin at one metre per second.
const CONTACT: f32 = 75.0e-6;
const GRAVITY: f32 = 9.81;
const SEED: u32 = 0x5EED_0100;

#[derive(Clone, Copy, Default)]
struct Pin {
    gap: f32,
    place: f32,
    speed: f32,
}

pub(super) struct Loose {
    rate: f32,
    turn: (f32, f32),
    /// The rod: the box's speed, and its displacement at the same scale.
    rod: (f32, f32),
    before: f32,
    pins: [Pin; PINS],
    /// Share of a hit each mode of the box takes, for each pin and each of its two walls.
    shares: [[[f32; RUNG]; 2]; PINS],
    /// Length of a hit against the usual, from the hardness of the stroke.
    length: f32,
    seed: u32,
    hits: u32,
    moving: bool,
}

impl Loose {
    pub(super) fn new() -> Self {
        let pins = std::array::from_fn(|index| Pin {
            gap: GAP * (1.0 + UNEVEN * either_side(SEED, index as u32)),
            ..Pin::default()
        });
        let shares = std::array::from_fn(|pin| {
            std::array::from_fn(|wall| {
                std::array::from_fn(|mode| {
                    let index = 100 + (pin * 2 + wall) as u32 * 32 + mode as u32;
                    let size = 0.7 + 0.6 * seeded(SEED, index);
                    let sign = if seeded(SEED, index + 16) < 0.5 {
                        -1.0
                    } else {
                        1.0
                    };
                    let far = if wall == 0 { 1.0 } else { 0.85 };
                    size * sign * far * PIN * (1.0 + BOUNCE) / BOX
                })
            })
        });
        Self {
            rate: 48_000.0,
            turn: (1.0, 0.0),
            rod: (0.0, 0.0),
            before: 0.0,
            pins,
            shares,
            length: 1.0,
            seed: 0,
            hits: 0,
            moving: false,
        }
    }

    pub(super) fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        self.turn = pole(ROD.0, ROD.1, rate);
        self.reset();
    }

    pub(super) fn reset(&mut self) {
        for pin in &mut self.pins {
            pin.place = 0.0;
        }
        self.stop();
    }

    /// Holds the rod. The pins lie where they are.
    pub(super) fn stop(&mut self) {
        self.rod = (0.0, 0.0);
        self.before = 0.0;
        for pin in &mut self.pins {
            pin.speed = 0.0;
        }
        self.moving = false;
    }

    pub(super) fn is_moving(&self) -> bool {
        self.moving
    }

    /// The box is struck into motion at `speed`. `length` is that of a hard thing's hits
    /// against the usual ones.
    pub(super) fn strike(&mut self, speed: f32, length: f32, seed: u32) {
        self.rod.0 += speed;
        self.length = length;
        self.seed = seed;
        self.hits = 0;
        self.moving = true;
    }

    /// One sample. Adds what the pins give each of the box's `modes` to `given`; `false` when
    /// none met a wall.
    pub(super) fn step(&mut self, modes: &[Mode], given: &mut [f32; RUNG]) -> bool {
        // What the box gained since the last sample, a blow included, the pins lose against it.
        let push = self.rod.0 - self.before;
        self.before = self.rod.0;
        let (re, im) = self.rod;
        let (cosine, sine) = self.turn;
        self.rod = (cosine * re - sine * im, sine * re + cosine * im);
        let stick = FRICTION * GRAVITY / self.rate;
        let (mut met, mut still) = (false, true);
        for index in 0..PINS {
            let pin = &mut self.pins[index];
            let speed = pin.speed - push;
            // Friction stops a slow pin and never turns it round.
            pin.speed = speed - speed.clamp(-stick, stick);
            pin.place += pin.speed / self.rate;
            let wall = if pin.place < 0.0 {
                pin.place = 0.0;
                0
            } else if pin.place > pin.gap {
                pin.place = pin.gap;
                1
            } else {
                still &= pin.speed == 0.0;
                continue;
            };
            let closing = pin.speed.abs();
            if closing <= QUIET {
                pin.speed = 0.0;
                continue;
            }
            pin.speed *= -BOUNCE;
            still = false;
            met = true;
            let seconds = CONTACT * self.length * closing.max(0.05).powf(-0.2);
            let strength = closing * (1.0 + 0.15 * either_side(self.seed, 64 + self.hits));
            self.hits = self.hits.wrapping_add(1);
            for ((given, share), mode) in given.iter_mut().zip(&self.shares[index][wall]).zip(modes)
            {
                *given += strength * share * contact_spectrum(mode.hz, seconds);
            }
        }
        // The rod can no longer shake a pin loose.
        let swing = self.rod.0.hypot(self.rod.1) * std::f32::consts::TAU * ROD.0;
        if still && swing < 0.9 * FRICTION * GRAVITY {
            self.stop();
        }
        met
    }

    #[cfg(test)]
    pub(super) fn hits(&self) -> u32 {
        self.hits
    }
}
