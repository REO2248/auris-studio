//! Hands and sticks on a head: pads of skin or wood on rigid lumps of mass, all solved together
//! with the head once a sample.
//!
//! Every pad stores what presses it as `psi^2 / 2`, which makes its force linear in the unknown:
//! one symmetric system for all pads that touch, whose answer is exact. Without losses nothing
//! here makes energy, whatever the mass, the stiffness and the rate. That holds only while the
//! head's poles stand still, so nothing may retune it from the throw of a hand until all have left.

use super::bank::{Bank, MODES};
use crate::physical::rotors::{LANES, Lane};

/// Pads of one hand, and the lumps of mass they hang on.
pub(super) const PADS: usize = 8;
pub(super) const GROUPS: usize = 4;
/// Hands on one head. Three hold every chord of different strokes.
pub(super) const SLOTS: usize = 3;

/// Seconds in which the muscle that takes a hand away comes in, after the first touch.
const PULL: f64 = 0.015;
/// Seconds a pad's lump must have been clear of the head before it is gone.
const CLEAR: f64 = 0.002;
/// Seconds in which a hand that was pushed out lets go.
const LET_GO: f64 = 0.002;
/// Compression in metres at which a pad's rubbing loss is half of its most.
const SOFT: f64 = 6.0e-4;
/// How far above the head a pad is when it lands.
const NEAR: f64 = 1.0e-7;

/// A hand or stick in the air: what it is made of and where each of its pads comes down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Throw {
    /// Radius (of the head's) and angle of each pad, its height over the lowest one of its lump
    /// in metres, and the lump it hangs on.
    pub pads: [(f32, f32, f64, usize); PADS],
    pub count: usize,
    pub lumps: usize,
    /// Metres per second and seconds until the landing, of each lump.
    pub speed: [f64; GROUPS],
    pub landing: [f64; GROUPS],
    /// Kilograms of one lump.
    pub mass: f64,
    /// Newtons that take a lump away.
    pub pull: f64,
    /// Newtons per metre of one pad.
    pub stiffness: f64,
    /// Newton seconds per metre a pad loses to rubbing, and the share of its stiffness, in
    /// seconds per metre, that it loses to being pressed fast.
    pub rubbing: f64,
    pub loss: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    /// Samples until it lands.
    Coming(u32),
    Down,
    #[default]
    Gone,
}

#[derive(Clone, Copy, Debug, Default)]
struct Lump {
    phase: Phase,
    place: f64,
    before: f64,
    free: f64,
    /// Seconds since the first touch.
    touching: Option<f64>,
    clear: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Pad {
    offset: f64,
    psi: f64,
    depth: f64,
    before: f64,
    /// Depth at the end of this sample if nothing pushed.
    free: f64,
    force: f64,
    pressed: bool,
    /// What the microphone hears at once of a unit force.
    direct: f32,
}

type Shapes = [[Lane; MODES / LANES]; PADS];

#[derive(Clone, Debug)]
struct Slot {
    throw: Option<Throw>,
    age: u32,
    lumps: [Lump; GROUPS],
    pads: [Pad; PADS],
    shapes: Box<Shapes>,
}

/// The last forces of a hand that had to make room, on their way to nothing.
#[derive(Clone, Debug)]
struct Ghost {
    left: f64,
    pads: [Pad; PADS],
    shapes: Box<Shapes>,
}

#[derive(Clone, Debug)]
pub(super) struct Hands {
    dt: f64,
    slots: Vec<Slot>,
    ghost: Ghost,
    /// How far a unit force on one pad has moved each other by the end of a sample.
    give: Vec<f64>,
    /// Scratch of the solve.
    matrix: Vec<f64>,
    force: f64,
}

impl Hands {
    /// Allocates: only from `prepare`.
    pub(super) fn new(slots: usize, rate: f32) -> Self {
        let shapes = || Box::new([[[0.0; LANES]; MODES / LANES]; PADS]);
        let all = slots * PADS;
        Self {
            dt: 1.0 / f64::from(rate),
            slots: vec![
                Slot {
                    throw: None,
                    age: 0,
                    lumps: Default::default(),
                    pads: Default::default(),
                    shapes: shapes(),
                };
                slots
            ],
            ghost: Ghost {
                left: 0.0,
                pads: Default::default(),
                shapes: shapes(),
            },
            give: vec![0.0; all * all],
            matrix: vec![0.0; all * all],
            force: 0.0,
        }
    }

    pub(super) fn clear(&mut self) {
        for slot in &mut self.slots {
            slot.throw = None;
        }
        self.ghost.left = 0.0;
        self.force = 0.0;
    }

    /// Whether a hand is on its way or on the head.
    pub(super) fn is_busy(&self) -> bool {
        self.ghost.left > 0.0 || self.slots.iter().any(|slot| slot.throw.is_some())
    }

    /// Newtons on the head in the last sample.
    #[cfg(test)]
    pub(super) fn force(&self) -> f32 {
        self.force as f32
    }

    /// Sends a hand off. If all the slots are taken the oldest hand makes room.
    pub(super) fn throw(&mut self, throw: Throw, bank: &Bank) {
        let place = self
            .slots
            .iter()
            .position(|slot| slot.throw.is_none())
            .unwrap_or_else(|| {
                let oldest = (0..self.slots.len())
                    .max_by_key(|slot| self.slots[*slot].age)
                    .unwrap_or(0);
                let slot = &mut self.slots[oldest];
                std::mem::swap(&mut self.ghost.shapes, &mut slot.shapes);
                self.ghost.pads = slot.pads;
                self.ghost.left = 1.0;
                oldest
            });
        for slot in &mut self.slots {
            slot.age = slot.age.saturating_add(1);
        }
        let dt = self.dt;
        let slot = &mut self.slots[place];
        slot.throw = Some(throw);
        slot.age = 0;
        slot.pads = Default::default();
        for (lump, state) in slot.lumps.iter_mut().enumerate() {
            *state = Lump::default();
            if lump < throw.lumps {
                state.phase = Phase::Coming((throw.landing[lump] / dt).ceil() as u32);
            }
        }
        for (pad, (radius, angle, ..)) in throw.pads.iter().enumerate().take(throw.count) {
            slot.pads[pad].direct = bank.shape(*radius, *angle, &mut slot.shapes[pad]);
        }
        let all = self.slots.len() * PADS;
        for pad in 0..throw.count {
            let here = place * PADS + pad;
            for (other, there) in self.slots.iter().enumerate() {
                let Some(their) = there.throw else { continue };
                for with in 0..their.count {
                    let mut give =
                        bank.compliance(&self.slots[place].shapes[pad], &there.shapes[with]);
                    if other == place && throw.pads[pad].3 == throw.pads[with].3 {
                        give += dt * dt / throw.mass;
                    }
                    let there = other * PADS + with;
                    self.give[here * all + there] = give;
                    self.give[there * all + here] = give;
                }
            }
        }
    }

    /// One sample of the head with the hands on it. Returns what the microphone hears of the
    /// forces at once, in pascal.
    pub(super) fn step(&mut self, bank: &mut Bank) -> f32 {
        let dt = self.dt;
        for slot in &mut self.slots {
            let Some(throw) = slot.throw else { continue };
            for (index, lump) in slot.lumps.iter_mut().enumerate() {
                match &mut lump.phase {
                    Phase::Coming(0) => {
                        let step = throw.speed[index] * dt;
                        lump.phase = Phase::Down;
                        lump.before = -step;
                        for pad in 0..throw.count {
                            if throw.pads[pad].3 == index {
                                // The lowest pad meets the head where the head is now.
                                let high = throw.pads[pad].2 + NEAR;
                                let state = &mut slot.pads[pad];
                                state.offset = high - f64::from(bank.look(&slot.shapes[pad]));
                                state.depth = -high;
                                state.before = -high - step;
                            }
                        }
                    }
                    Phase::Coming(left) => *left -= 1,
                    _ => {}
                }
            }
        }
        bank.turn();
        let mut heard = 0.0;
        let mut pushed = false;
        if self.ghost.left > 0.0 {
            for (pad, shape) in self.ghost.pads.iter().zip(self.ghost.shapes.iter()) {
                if pad.force > 0.0 {
                    let force = (pad.force * self.ghost.left) as f32;
                    heard += pad.direct * force;
                    bank.push(shape, force);
                    pushed = true;
                }
            }
            self.ghost.left = (self.ghost.left - dt / LET_GO).max(0.0);
        }
        self.force = 0.0;
        // Pads that touch: where they are in the matrix, the root of their stiffness, their
        // weight in the solve and its root.
        let mut touching = [(0_usize, 0.0_f64, 0.0_f64, 0.0_f64); 4 * PADS];
        let mut count = 0;
        for (place, slot) in self.slots.iter_mut().enumerate() {
            let Some(throw) = slot.throw else { continue };
            for lump in &mut slot.lumps {
                let pull = lump.touching.map_or(0.0, |since| {
                    let x = (since / PULL).min(1.0);
                    throw.pull * x * x * (3.0 - 2.0 * x)
                });
                lump.free = 2.0 * lump.place - lump.before + dt * dt / throw.mass * pull;
            }
            for (index, pad) in slot.pads.iter_mut().enumerate().take(throw.count) {
                pad.force = 0.0;
                pad.pressed = false;
                let lump = &slot.lumps[throw.pads[index].3];
                if lump.phase != Phase::Down {
                    continue;
                }
                pad.free = lump.free - pad.offset - f64::from(bank.look(&slot.shapes[index]));
                if pad.depth <= 0.0 && pad.free <= 0.0 {
                    pad.psi = 0.0;
                    continue;
                }
                pad.pressed = true;
                let deep = pad.depth.max(0.0);
                let lost =
                    throw.loss * throw.stiffness * deep + throw.rubbing * deep / (deep + SOFT);
                let weight = (0.25 * throw.stiffness + 0.5 * lost / dt).max(1.0e-9);
                touching[count] = (
                    place * PADS + index,
                    throw.stiffness.sqrt(),
                    weight,
                    weight.sqrt(),
                );
                count += 1;
            }
        }
        if count > 0 {
            let touching = &touching[..count];
            let forces = self.solve(touching);
            for ((index, ..), force) in touching.iter().zip(&forces) {
                let slot = &mut self.slots[index / PADS];
                let pad = &mut slot.pads[index % PADS];
                pad.force = *force;
                heard += pad.direct * *force as f32;
                bank.push(&slot.shapes[index % PADS], *force as f32);
            }
            pushed = true;
            self.force = forces.iter().sum();
        }
        if pushed {
            bank.take();
        }
        self.follow(&touching[..count]);
        heard
    }

    /// The forces of the pads that touch, none of them negative.
    fn solve(&mut self, touching: &[(usize, f64, f64, f64)]) -> [f64; 4 * PADS] {
        let n = touching.len();
        let all = self.slots.len() * PADS;
        let mut answer = [0.0; 4 * PADS];
        let q = &mut self.matrix;
        for (a, (index, root, weight, half)) in touching.iter().enumerate() {
            let pad = &self.slots[index / PADS].pads[index % PADS];
            let mut rest = (root * pad.psi + weight * (pad.free - pad.before)) / half;
            for (b, (other, _, _, their)) in touching.iter().enumerate().take(a + 1) {
                let mut value = half * self.give[index * all + other] * their;
                if a == b {
                    value += 1.0;
                }
                for k in 0..b {
                    value -= q[a * n + k] * q[b * n + k];
                }
                q[a * n + b] = if a == b {
                    value.max(1.0e-6).sqrt()
                } else {
                    value / q[b * n + b]
                };
            }
            for k in 0..a {
                rest -= q[a * n + k] * answer[k];
            }
            answer[a] = rest / q[a * n + a];
        }
        for a in (0..n).rev() {
            let mut rest = answer[a];
            for k in a + 1..n {
                rest -= q[k * n + a] * answer[k];
            }
            answer[a] = rest / q[a * n + a];
        }
        for (value, (.., half)) in answer.iter_mut().zip(touching) {
            *value = (*value * half).max(0.0);
        }
        answer
    }

    /// Moves lumps and pads to the end of the sample and lets go of the hands that have left.
    fn follow(&mut self, touching: &[(usize, f64, f64, f64)]) {
        let dt = self.dt;
        let all = self.slots.len() * PADS;
        let forces: [f64; 4 * PADS] = std::array::from_fn(|k| {
            touching.get(k).map_or(0.0, |(index, ..)| {
                self.slots[index / PADS].pads[index % PADS].force
            })
        });
        for (place, slot) in self.slots.iter_mut().enumerate() {
            let Some(throw) = slot.throw else { continue };
            for (index, lump) in slot.lumps.iter_mut().enumerate() {
                if lump.phase != Phase::Down {
                    continue;
                }
                let force: f64 = (0..throw.count)
                    .filter(|pad| throw.pads[*pad].3 == index)
                    .map(|pad| slot.pads[pad].force)
                    .sum();
                lump.before = lump.place;
                lump.place = lump.free - dt * dt / throw.mass * force;
                if let Some(since) = &mut lump.touching {
                    *since += dt;
                    lump.clear += dt;
                }
                if force > 0.0 {
                    lump.touching.get_or_insert(0.0);
                    lump.clear = 0.0;
                }
            }
            for (index, pad) in slot.pads.iter_mut().enumerate().take(throw.count) {
                let lump = &mut slot.lumps[throw.pads[index].3];
                if lump.phase != Phase::Down {
                    continue;
                }
                let row = (place * PADS + index) * all;
                let mut depth = pad.free;
                for ((other, ..), force) in touching.iter().zip(&forces) {
                    depth -= self.give[row + other] * force;
                }
                if pad.pressed {
                    pad.psi =
                        (pad.psi + 0.5 * throw.stiffness.sqrt() * (depth - pad.before)).max(0.0);
                }
                pad.before = pad.depth;
                pad.depth = depth;
            }
            for lump in &mut slot.lumps {
                if lump.clear > CLEAR {
                    lump.phase = Phase::Gone;
                }
            }
            if slot.lumps.iter().all(|lump| lump.phase == Phase::Gone) {
                slot.throw = None;
            }
        }
    }

    #[cfg(test)]
    pub(super) fn has_ghost(&self) -> bool {
        self.ghost.left > 0.0
    }

    /// Joules in the hands that have not all left, and in what they have pressed.
    #[cfg(test)]
    pub(super) fn energy(&self) -> f64 {
        let mut sum = 0.0;
        for slot in &self.slots {
            let mass = slot.throw.map_or(0.0, |throw| throw.mass);
            for lump in &slot.lumps {
                sum += 0.5 * mass * ((lump.place - lump.before) / self.dt).powi(2);
            }
            sum += slot
                .pads
                .iter()
                .map(|pad| 0.5 * pad.psi * pad.psi)
                .sum::<f64>();
        }
        sum
    }
}
