//! The two drums with a head at each end: field drum and tenor drum.
//!
//! The lowest modes are the real ones of two heads and the air shut in between them; above them a
//! crowd of phasors stands for the many that cannot be told apart. Three things are not linear: a
//! stick that is solved with the head inside every sample, the head's own stretch, which starts a
//! slack drum sharp, and the wires under the field drum.
//!
//! The stretch is a force and never a turn of the poles. Turned, they would belong to another
//! frequency than the one the stick was solved for, and the contact would make energy: seventy
//! times the stick's own on a loud stroke.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use auris_core::motion::MotionVoice;

use super::bank;
use super::heads::{Bessel, ClosedShell, PairTable, Reach};
use super::wires::{POINTS, Wires};
use super::{Body, Controls, draw};
use crate::physical::body::seeded;
use crate::physical::coupled::{Contact, CoupledHammer, Law};
use crate::physical::hammer::Blow;
use crate::physical::rotors::{LANES, Lane, decay_rate, pole};
use crate::physical::waveguide::{Decimator, Noise};
use crate::physical::{Note, Quality, TICK};

pub(super) const FIELD_SHELL: ClosedShell = ClosedShell {
    radius: 0.20,
    depth: 0.35,
    density: [0.35, 0.35],
    tension: [300.0, 280.0],
    ceiling: [600.0, 400.0],
    tuning: (-5.0, 12.0, 9),
};
pub(super) const TENOR_SHELL: ClosedShell = ClosedShell {
    radius: 0.203,
    depth: 0.356,
    density: [0.264, 0.264],
    tension: [1200.0, 1000.0],
    // Without wires nothing reaches the lower head's own modes.
    ceiling: [1_000.0, 0.0],
    tuning: (-5.0, 5.0, 5),
};

/// Seconds in which the field drum's modes fall 60 dB, by hertz.
const RINGING: [(f32, f32); 9] = [
    (50.0, 2.6),
    (90.0, 2.6),
    (250.0, 1.3),
    (500.0, 0.90),
    (1_000.0, 0.40),
    (2_000.0, 0.25),
    (4_000.0, 0.17),
    (8_000.0, 0.14),
    (16_000.0, 0.12),
];
/// Decibels of a mode's speed that are heard, by hertz.
const HEARD: [(f32, f32); 7] = [
    (250.0, 0.0),
    (500.0, -6.8),
    (1_000.0, -3.2),
    (2_000.0, -2.5),
    (4_000.0, -3.0),
    (8_000.0, -1.6),
    (16_000.0, -12.5),
];

/// Everything that makes one of the two drums.
#[derive(Debug)]
struct Kind {
    shell: &'static ClosedShell,
    /// Seconds of ringing over [`RINGING`].
    ringing: f32,
    /// How much a joule in the head tightens it. The formula for a plain membrane gives the
    /// field drum 44; its one recording falls further.
    stretch: f32,
    /// Kilograms and stiffness of the striker, and its speed at full velocity.
    mass: f32,
    stiffness: f32,
    speed: f32,
    /// Powers of ten that the stiffness loses to the bottom of the hardness control.
    softer: f32,
    wires: bool,
}

const FIELD: Kind = Kind {
    shell: &FIELD_SHELL,
    ringing: 1.0,
    stretch: 80.0,
    mass: 0.006,
    stiffness: 1.6e9,
    speed: 7.0,
    // The slack head sets how long the stick stays, so only a much softer one is heard.
    softer: 3.0,
    wires: true,
};
const TENOR: Kind = Kind {
    shell: &TENOR_SHELL,
    ringing: 0.8,
    stretch: 2.03,
    mass: 0.015,
    stiffness: 1.0e8,
    speed: 4.0,
    softer: 1.0,
    wires: false,
};

/// The most a head's stretch adds, as a multiple of its tension.
const STRETCHED: f32 = 20.0;
/// Where the stick lands, over the radius, and how far it wanders.
const STRUCK: f32 = 0.15;
const WANDER: f32 = 0.05;
/// Hertz up to which there is a crowd.
const TOP: f32 = 16_000.0;
/// Most phasors in it, and how many in Draft.
const CROWD: usize = 60;
const THIN_CROWD: usize = 32;
/// How strongly the wires drive the crowd, over the stick: a fit, 27.9 dB down.
const RATTLE: f32 = 0.040_27;
/// How loud the field drum is made without its wires, which load and damp the head: -2.4 dB, so
/// that a stroke at mf is as loud as with them.
const WITHOUT_WIRES: f32 = 0.759;

const CONTACT: Contact = Contact {
    // Every contact ends by itself. A shorter limit lets go of a soft beater under load.
    limit: 0.04,
    clear: 3.0e-4,
    steps: 14,
    law: Law::Stored,
};
const EXPONENT: f32 = 2.5;
const STICKS: usize = 4;

/// Press roll: seconds of the first gap, what is left of gaps and speeds after each bounce, how
/// unevenly it all falls, and the first bounce's speed.
const PRESS_GAP: f32 = 0.048;
const PRESS_KEEPS: f32 = 0.92;
const PRESS_UNEVEN: f32 = 0.06;
const PRESS_SPEED: f32 = 4.0;
/// Presses that can overlap.
const PRESSES: usize = 3;
/// Single strokes of the tenor's roll: seconds apart, how unevenly, and how much weaker than a
/// stroke on its own.
const ROLL_GAP: f32 = 0.075;
const ROLL_UNEVEN: f32 = 0.15;
const ROLL_SOFTER: f32 = 0.7;

/// Joules under which a drum is asleep: some 80 dB under a full stroke.
const ASLEEP: f32 = 1.0e-10;
const BROKEN: f32 = 1.0e4;
/// Lowest controller 11 a roll's colour follows.
const FAINTEST: f32 = 0.03;

/// The value of a table at `hz`, on a straight line between its rows.
fn read(table: &[(f32, f32)], hz: f32, scale: fn(f32) -> f32) -> f32 {
    let last = table.len() - 1;
    if hz <= table[0].0 {
        return table[0].1;
    }
    let row = table.iter().position(|row| hz < row.0).unwrap_or(last);
    let (low, high) = (table[row - 1], table[row]);
    let along = (scale(hz) - scale(low.0)) / (scale(high.0) - scale(low.0));
    low.1 + (high.1 - low.1) * along.min(1.0)
}

/// One phasor of the crowd: its hertz at rest, its shape under the stick, what the wires give it.
type Many = (f32, f32, f32);

fn crowd(shell: &ClosedShell, count: usize) -> Vec<Many> {
    let area = PI * (shell.radius * shell.radius) as f32;
    let (density, tension) = (shell.density[0] as f32, shell.tension[0] as f32);
    let bottom = shell.ceiling[0] as f32;
    let edge = |index: usize| bottom * (TOP / bottom).powf(index as f32 / count as f32);
    (0..count)
        .map(|index| {
            let uneven = |of: u32| seeded(0xc40d, index as u32 * 3 + of);
            let sign = |of: u32| if uneven(of) < 0.5 { 1.0 } else { -1.0 };
            let width = edge(index + 1) - edge(index);
            let hz = edge(index) + width * (0.1 + 0.8 * uneven(0));
            // As many modes as a membrane has between the edges.
            let many = TAU * area * hz * width * density / tension;
            let struck = (many / (density * area)).sqrt() * sign(1);
            let lower = (shell.density[0] / shell.density[1]).sqrt() as f32;
            (hz, struck, struck * sign(2) * lower * RATTLE)
        })
        .collect()
}

/// One bounce after another of a stick pressed into the head.
#[derive(Clone, Copy, Debug, Default)]
struct Press {
    /// Bounces still to come.
    left: u32,
    /// Samples to the next, and from there to the one after.
    due: f32,
    gap: f32,
    speed: f32,
}

/// A held roll.
#[derive(Clone, Copy, Debug)]
struct Roll {
    velocity: f32,
    /// Samples until the other hand.
    due: f32,
    chance: Noise,
}

impl Roll {
    /// A number that is mostly within one of zero, and never past two.
    fn normal(&mut self) -> f32 {
        let even = 0.5 + 0.499_999 * self.chance.next();
        let turn = PI * self.chance.next();
        ((-2.0 * even.ln()).sqrt() * turn.cos()).clamp(-2.0, 2.0)
    }

    fn uneven(&mut self, by: f32) -> f32 {
        1.0 + by * self.normal()
    }

    fn decibels(&mut self, by: f32) -> f32 {
        10.0_f32.powf(by * self.normal() / 20.0)
    }

    fn seed(&mut self) -> u32 {
        self.chance.next().to_bits()
    }
}

/// A drum with two heads.
pub(super) struct ClosedDrum {
    kind: &'static Kind,
    rate: f32,
    /// Steps for each sample, and their rate.
    over: usize,
    inner: f32,
    table: PairTable,
    /// Where each mode of the table is among the lanes: every group starts a new one.
    seats: Vec<usize>,
    /// Lanes that end the modes that reach the lower head with an even number of diameters, those
    /// with an odd one, all real modes, and the crowd.
    even: usize,
    odd: usize,
    real: usize,
    all: usize,
    /// The full crowd, and Draft's.
    crowds: [Vec<Many>; 2],
    thin: bool,
    re: Vec<Lane>,
    im: Vec<Lane>,
    cosine: Vec<Lane>,
    sine: Vec<Lane>,
    /// How much of a mode is in the upper head, and that times its turn in a step.
    share: Vec<Lane>,
    taut: Vec<Lane>,
    hear: Vec<Lane>,
    /// Displacement under the stick, and what a unit force held for a step adds to both halves.
    reach: Vec<Lane>,
    push_re: Vec<Lane>,
    push_im: Vec<Lane>,
    /// How far a unit force held for a step has moved the head under the stick by its end.
    give: f32,
    struck: f32,
    /// Shape of the lower head at the wires' lumps, lanes for each radius, and the same for
    /// displacement.
    under: Vec<Vec<Lane>>,
    under_reach: Vec<Vec<Lane>>,
    rattle: Vec<Lane>,
    sticks: [CoupledHammer; STICKS],
    /// The full set, and Draft's.
    wires: Option<[Wires; 2]>,
    wired: bool,
    wire_gain: f32,
    decimator: Decimator,
    roll: Option<Roll>,
    presses: [Press; PRESSES],
    controls: Controls,
    tuned: Option<(f32, f32, bool)>,
    /// Whether controller 11 is the strength of the strokes: from the start of a roll to sleep.
    coloured: bool,
    /// The strength the constants stand for, and what the sound is multiplied by until the
    /// shell's gain has caught up with it.
    softly: f32,
    gain: f32,
    gain_step: f32,
    energy: f32,
    loudest: f32,
    awake: bool,
    blow: f32,
    #[cfg(test)]
    force: f32,
}

impl ClosedDrum {
    /// Solves the heads. Allocates: only from `prepare`.
    fn new(kind: &'static Kind, bessel: &Arc<Bessel>, rate: f32) -> Self {
        let over = if rate < 88_200.0 { 2 } else { 1 };
        let inner = rate * over as f32;
        let table = PairTable::solve(kind.shell, bessel);
        let mut seats: Vec<usize> = Vec::with_capacity(table.len());
        let mut ends = [0; 3];
        for mode in 0..table.len() {
            let mut seat = seats.last().map_or(0, |seat| seat + 1);
            if mode > 0 && table.reach(mode - 1) != table.reach(mode) {
                seat = seat.next_multiple_of(LANES);
            }
            seats.push(seat);
            ends[table.reach(mode) as usize] = seat / LANES + 1;
        }
        let even = ends[0];
        let odd = ends[1].max(even);
        let real = ends[2].max(odd);
        let all = real + CROWD.div_ceil(LANES);
        let empty = || vec![[0.0; LANES]; all];
        let below = || vec![vec![[0.0; LANES]; odd]; POINTS / 2];
        let wires = kind.wires.then(|| {
            [POINTS, POINTS * 2 / 3]
                .map(|points| Wires::new(kind.shell.radius as f32, points, inner))
        });
        Self {
            kind,
            rate,
            over,
            inner,
            table,
            seats,
            even,
            odd,
            real,
            all,
            crowds: [CROWD, THIN_CROWD].map(|count| crowd(kind.shell, count)),
            thin: false,
            re: empty(),
            im: empty(),
            cosine: empty(),
            sine: empty(),
            share: empty(),
            taut: empty(),
            hear: empty(),
            reach: empty(),
            push_re: empty(),
            push_im: empty(),
            give: 0.0,
            struck: STRUCK,
            under: below(),
            under_reach: below(),
            rattle: empty(),
            sticks: Default::default(),
            wires,
            wired: false,
            wire_gain: 1.0,
            decimator: Decimator::default(),
            roll: None,
            presses: Default::default(),
            controls: Controls::REST,
            tuned: None,
            coloured: false,
            softly: 1.0,
            gain: 1.0,
            gain_step: 0.0,
            energy: 0.0,
            loudest: 0.0,
            awake: false,
            blow: 0.0,
            #[cfg(test)]
            force: 0.0,
        }
    }

    pub(super) fn field(bessel: &Arc<Bessel>, rate: f32) -> Self {
        Self::new(&FIELD, bessel, rate)
    }

    pub(super) fn tenor(bessel: &Arc<Bessel>, rate: f32) -> Self {
        Self::new(&TENOR, bessel, rate)
    }

    fn is_struck(&self) -> bool {
        self.sticks.iter().any(CoupledHammer::is_striking)
    }

    fn wire_target(&self) -> f32 {
        if self.wires.is_some() && !self.wired {
            WITHOUT_WIRES
        } else {
            1.0
        }
    }

    /// Follows the tuning and damping controls, unless a stick was solved for the heads as they
    /// are. What rings goes on from where it is.
    fn retune(&mut self) {
        let semitones = self.controls.semitones;
        let wanted = (semitones, self.controls.damping, self.thin);
        if self.tuned == Some(wanted) || self.is_struck() {
            return;
        }
        self.tuned = Some(wanted);
        for mode in 0..self.table.len() {
            let (hz, share) = self.table.at(mode, semitones);
            let (lane, at) = (self.seats[mode] / LANES, self.seats[mode] % LANES);
            self.turn(lane, at, hz, mode as u32);
            self.share[lane][at] = share;
            self.taut[lane][at] = TAU * hz / self.inner * share;
        }
        let higher = (semitones / 12.0).exp2();
        for index in 0..CROWD {
            let (lane, at) = (self.real + index / LANES, index % LANES);
            // A thin crowd leaves the rest above any rate.
            let one = self.crowds[usize::from(self.thin)].get(index).copied();
            let (hz, _, rattle) = one.unwrap_or((f32::MAX, 0.0, 0.0));
            self.turn(lane, at, hz * higher, 0x100 + index as u32);
            self.rattle[lane][at] = rattle;
        }
        self.aim();
        self.meet_wires();
    }

    /// Sets how the phasor at a place turns and is heard. One too high for the rate is silent.
    fn turn(&mut self, lane: usize, at: usize, hz: f32, seed: u32) {
        let ((cosine, sine), heard) = if hz < 0.45 * self.inner {
            let nepers = decay_rate(self.kind.ringing * read(&RINGING, hz, |hz| hz));
            let damped = nepers + 25.0 * self.controls.damping;
            let level = 10.0_f32.powf(read(&HEARD, hz, f32::log2) / 20.0);
            // Three in four are heard the same way round. Which ones is a draw, and with this one the
            // tenor does not thump under its own note.
            let sign = if seeded(4, seed) < 0.75 { 1.0 } else { -1.0 };
            (pole(hz, damped, self.inner), level * sign)
        } else {
            self.re[lane][at] = 0.0;
            self.im[lane][at] = 0.0;
            ((0.0, 0.0), 0.0)
        };
        self.cosine[lane][at] = cosine;
        self.sine[lane][at] = sine;
        self.hear[lane][at] = heard;
    }

    /// Works out what a stick at `struck` feels.
    fn aim(&mut self) {
        let semitones = self.controls.semitones;
        let higher = (semitones / 12.0).exp2();
        let real = self.table.len();
        for lanes in [&mut self.reach, &mut self.push_re, &mut self.push_im] {
            lanes.fill([0.0; LANES]);
        }
        let mut give = 0.0;
        for index in 0..real + self.crowds[usize::from(self.thin)].len() {
            let (seat, hz, shape) = if index < real {
                let shape = self.table.struck(index, semitones, self.struck);
                (self.seats[index], self.table.at(index, semitones).0, shape)
            } else {
                let at = index - real;
                let (hz, struck, _) = self.crowds[usize::from(self.thin)][at];
                (self.real * LANES + at, hz * higher, struck)
            };
            if hz >= 0.45 * self.inner {
                continue;
            }
            let (lane, at) = (seat / LANES, seat % LANES);
            // Both halves of the exact answer to a force held for the step: with the first alone
            // the crowd gains energy at every one.
            let omega = f64::from(TAU * hz);
            let angle = omega / f64::from(self.inner);
            let reach = f64::from(shape) / omega;
            let push_im = reach * 2.0 * (0.5 * angle).sin().powi(2);
            self.reach[lane][at] = reach as f32;
            self.push_re[lane][at] = (reach * angle.sin()) as f32;
            self.push_im[lane][at] = push_im as f32;
            give += reach * push_im;
        }
        self.give = give as f32;
    }

    /// Works out what the wires feel of the lower head.
    fn meet_wires(&mut self) {
        let Some(wires) = &mut self.wires else {
            return;
        };
        let wires = &mut wires[usize::from(self.thin)];
        let semitones = self.controls.semitones;
        let points = wires.points();
        for pair in 0..points / 2 {
            let radius = Wires::radius(points, pair);
            for mode in 0..self.table.len() {
                if self.table.reach(mode) == Reach::Above {
                    break;
                }
                let (lane, at) = (self.seats[mode] / LANES, self.seats[mode] % LANES);
                let shape = self.table.under(mode, semitones, radius);
                let (hz, _) = self.table.at(mode, semitones);
                self.under[pair][lane][at] = shape;
                self.under_reach[pair][lane][at] = shape / (TAU * hz);
            }
        }
        // What impulses on all lumps do at one, those across the middle among them.
        let mut mobility = [0.0; POINTS];
        for pair in 0..points / 2 {
            let mut sum = 0.0;
            for other in 0..points / 2 {
                let (here, there) = (&self.under[pair], &self.under[other]);
                let even = dot(&here[..self.even], &there[..self.even]);
                let odd = dot(&here[self.even..], &there[self.even..]);
                sum += (even + odd).abs() + (even - odd).abs();
            }
            mobility[points / 2 + pair] = sum;
            mobility[points / 2 - 1 - pair] = sum;
        }
        wires.meet(&mobility);
    }

    /// Where the lower head is over each lump, and how fast it moves.
    fn below(&self, points: usize) -> ([f32; POINTS], [f32; POINTS]) {
        let (mut place, mut speed) = ([0.0; POINTS], [0.0; POINTS]);
        for pair in 0..points / 2 {
            for (into, shape, state) in [
                (&mut place, &self.under_reach[pair], &self.im),
                (&mut speed, &self.under[pair], &self.re),
            ] {
                let even = dot(&shape[..self.even], &state[..self.even]);
                let odd = dot(&shape[self.even..], &state[self.even..self.odd]);
                into[points / 2 + pair] = even + odd;
                into[points / 2 - 1 - pair] = even - odd;
            }
        }
        (place, speed)
    }

    /// Sends a stick off at `speed` metres per second.
    fn throw(&mut self, speed: f32, seed: u32) {
        if !self.is_struck() {
            self.retune();
            // Sticks that are down together share a place.
            self.struck = STRUCK * (1.0 + WANDER * (2.0 * seeded(seed, 1) - 1.0));
            self.aim();
        }
        let firm = self.controls.hardness - 0.5;
        let decades = if firm < 0.0 {
            2.0 * self.kind.softer
        } else {
            2.0
        };
        let blow = Blow {
            speed: speed.min(25.0),
            mass: self.kind.mass,
            stiffness: self.kind.stiffness
                * 10.0_f32.powf(decades * firm)
                * self.softly.powf(EXPONENT - 1.0),
            exponent: EXPONENT,
            loss: 0.0,
            impedance: 0.0,
            period: 0.0,
            position: 0.0,
        };
        let start = dot(&self.reach, &self.im);
        let free = self
            .sticks
            .iter()
            .position(|stick| !stick.is_striking())
            .unwrap_or(0);
        self.sticks[free].throw(blow, CONTACT, start, self.inner);
        self.blow = (speed / self.kind.speed).min(1.0);
    }

    /// Plays what a held roll has due at this sample.
    fn play_roll(&mut self) {
        let Some(mut roll) = self.roll else {
            return;
        };
        if roll.due <= 0.0 {
            let strength = roll.velocity.powf(1.25);
            if self.kind.wires {
                let soft = roll.velocity < 0.5;
                let more = (1.5 * (roll.chance.next() + 1.0)) as u32;
                let press = Press {
                    left: if soft { 8 } else { 7 } + more.min(2),
                    due: 0.0,
                    gap: PRESS_GAP * roll.uneven(PRESS_UNEVEN) * self.rate,
                    speed: PRESS_SPEED * strength * roll.decibels(1.0),
                };
                let free = self.presses.iter().position(|press| press.left == 0);
                self.presses[free.unwrap_or(0)] = press;
                let hand = if soft { 0.33 } else { 0.30 };
                roll.due += hand * roll.uneven(PRESS_UNEVEN) * self.rate;
            } else {
                let speed = self.kind.speed * strength * ROLL_SOFTER * roll.decibels(1.5);
                self.throw(speed, roll.seed());
                let gap = ROLL_GAP / self.controls.roll_rate.max(0.1);
                roll.due += gap * roll.uneven(ROLL_UNEVEN) * self.rate;
            }
        }
        roll.due -= 1.0;
        for index in 0..PRESSES {
            let mut press = self.presses[index];
            if press.left == 0 {
                continue;
            }
            if press.due <= 0.0 {
                self.throw(press.speed, roll.seed());
                press.left -= 1;
                press.due += press.gap * roll.uneven(PRESS_UNEVEN);
                press.gap *= PRESS_KEEPS;
                press.speed *= PRESS_KEEPS;
            }
            press.due -= 1.0;
            self.presses[index] = press;
        }
        self.roll = Some(roll);
    }

    /// Makes controller 11 the strength of a roll's strokes, and not only the loudness the shell
    /// gives everything. Played `x` times as hard, a drum moves as one with softer sticks, a
    /// looser stretch and firmer wires would at full strength: so the heads keep the energy of
    /// full strokes and the constants follow `x`. What already rings must not grow with it.
    fn follow_colour(&mut self, expression: f32) {
        let wanted = expression.clamp(FAINTEST, 1.0);
        // A constant that moved under a stick would make energy: until it leaves, only the level
        // of what is heard follows.
        if !self.is_struck() {
            let shrink = (self.softly / wanted).min(1.0);
            if shrink < 1.0 {
                for value in self.re.iter_mut().chain(&mut self.im).flatten() {
                    *value *= shrink;
                }
                if let Some(wires) = &mut self.wires {
                    wires[usize::from(self.thin)].scale(shrink);
                }
                self.gain /= shrink;
                self.energy *= shrink * shrink;
                self.loudest *= shrink * shrink;
            }
            self.softly = wanted;
        }
        let target = (self.softly / wanted).min(1.0);
        self.gain_step = (target - self.gain) / TICK as f32;
    }

    fn tick(&mut self, expression: f32) {
        self.retune();
        self.energy = 0.5 * bank::settle(&mut self.re, &mut self.im);
        let done = self.energy < ASLEEP && !self.is_struck() && self.roll.is_none();
        if done || !self.energy.is_finite() || self.energy > BROKEN {
            self.clear();
            return;
        }
        if self.coloured {
            self.follow_colour(expression);
        }
        self.loudest = self.loudest.max(self.energy);
    }

    /// One step of heads, sticks and wires. Returns what is heard.
    fn step(&mut self) -> f32 {
        let struck = self.is_struck();
        let tighter = self.tighter();
        let before = if struck {
            dot(&self.reach, &self.im)
        } else {
            0.0
        };
        for index in 0..self.all {
            let (re, im) = (&mut self.re[index], &mut self.im[index]);
            let (cosine, sine) = (&self.cosine[index], &self.sine[index]);
            let taut = &self.taut[index];
            for lane in 0..LANES {
                let pulled = re[lane] - taut[lane] * tighter * im[lane];
                re[lane] = cosine[lane] * pulled - sine[lane] * im[lane];
                im[lane] = sine[lane] * pulled + cosine[lane] * im[lane];
            }
        }
        let mut force = 0.0;
        if struck {
            let free = dot(&self.reach, &self.im);
            for stick in &mut self.sticks {
                if stick.is_striking() {
                    force += stick.step(before, free + self.give * force, self.give);
                }
            }
            for index in 0..self.all {
                for lane in 0..LANES {
                    self.re[index][lane] += self.push_re[index][lane] * force;
                    self.im[index][lane] += self.push_im[index][lane] * force;
                }
            }
        }
        #[cfg(test)]
        {
            self.force = force;
        }
        if self.wired {
            self.slap();
        }
        dot(&self.hear, &self.re)
    }

    /// How much the upper head's stretch adds to its tension where it is now.
    fn tighter(&self) -> f32 {
        let mut squares = [0.0_f32; LANES];
        for (share, im) in self.share.iter().zip(&self.im).take(self.real) {
            for lane in 0..LANES {
                squares[lane] += share[lane] * im[lane] * im[lane];
            }
        }
        let more = self.stretch() * squares.iter().sum::<f32>();
        more / (1.0 + more / STRETCHED)
    }

    /// Stretch for a unit of the heads' squared swing: as one over the square of the tension.
    fn stretch(&self) -> f32 {
        let slack = self.tuned.map_or(0.0, |tuned| tuned.0);
        self.kind.stretch * (-slack / 3.0).exp2() * self.softly * self.softly
    }

    /// One step of the wires against the lower head.
    fn slap(&mut self) {
        let thin = usize::from(self.thin);
        let points = self.wires.as_ref().map_or(0, |wires| wires[thin].points());
        let (place, speed) = self.below(points);
        let Some(wires) = &mut self.wires else {
            return;
        };
        let push = wires[thin].step(&place, &speed, self.softly);
        let dt = 1.0 / self.inner;
        for pair in 0..points / 2 {
            let (near, far) = (push[points / 2 + pair], push[points / 2 - 1 - pair]);
            for lane in 0..self.odd {
                let force = if lane < self.even {
                    near + far
                } else {
                    near - far
                };
                let (re, shape) = (&mut self.re[lane], &self.under[pair][lane]);
                for at in 0..LANES {
                    re[at] -= shape[at] * force * dt;
                }
            }
        }
        // The crowd hears the wires slap and does not push back, so it can only follow them.
        let all = push.iter().sum::<f32>() * dt;
        for (re, rattle) in self.re.iter_mut().zip(&self.rattle).skip(self.real) {
            for lane in 0..LANES {
                re[lane] += rattle[lane] * all;
            }
        }
    }
}

fn dot(a: &[Lane], b: &[Lane]) -> f32 {
    let mut total = [0.0_f32; LANES];
    for (a, b) in a.iter().zip(b) {
        for lane in 0..LANES {
            total[lane] += a[lane] * b[lane];
        }
    }
    total.iter().sum()
}

impl Body for ClosedDrum {
    fn control(&mut self, controls: &Controls) {
        self.controls = *controls;
    }

    fn strike(&mut self, stroke: u8, note: &Note, goes_on: bool, quality: Quality) {
        let wired = self.wires.is_some() && self.controls.wires;
        if !self.awake {
            self.awake = true;
            self.thin = quality == Quality::Draft;
            self.wired = wired;
            self.wire_gain = self.wire_target();
            self.retune();
        }
        if wired && !self.wired {
            let thin = usize::from(self.thin);
            let points = self.wires.as_ref().map_or(0, |wires| wires[thin].points());
            let (place, speed) = self.below(points);
            if let Some(wires) = &mut self.wires {
                wires[thin].lay(&place, &speed);
            }
        }
        self.wired = wired;
        if stroke == 0 {
            // Half a decibel either way.
            let level = 10.0_f32.powf((seeded(note.seed, 0) - 0.5) / 20.0);
            let speed = self.kind.speed * note.velocity.powf(1.25) * level;
            self.throw(speed, note.seed);
            return;
        }
        if let Some(roll) = self.roll.as_mut().filter(|_| goes_on) {
            roll.velocity = note.velocity;
            return;
        }
        let mut chance = Noise::default();
        chance.seed(note.seed);
        self.roll = Some(Roll {
            velocity: note.velocity,
            due: 0.0,
            chance,
        });
        self.presses = Default::default();
        self.coloured = true;
    }

    fn release(&mut self) {
        self.roll = None;
        self.presses = Default::default();
    }

    fn clear(&mut self) {
        self.release();
        self.re.fill([0.0; LANES]);
        self.im.fill([0.0; LANES]);
        self.sticks.iter_mut().for_each(CoupledHammer::rest);
        for wires in self.wires.iter_mut().flatten() {
            wires.rest();
        }
        self.decimator.reset();
        self.coloured = false;
        self.softly = 1.0;
        self.gain = 1.0;
        self.gain_step = 0.0;
        self.energy = 0.0;
        self.loudest = 0.0;
        self.awake = false;
    }

    fn render(&mut self, out: &mut [f32], tick: Option<f32>) {
        if let Some(expression) = tick {
            self.tick(expression);
        }
        if !self.awake {
            return;
        }
        let target = self.wire_target();
        let glide = 1.0 - (-1.0 / (0.005 * self.rate)).exp();
        for sample in out {
            self.play_roll();
            let first = self.step();
            let heard = if self.over == 2 {
                let second = self.step();
                self.decimator.process(first, second)
            } else {
                first
            };
            self.gain += self.gain_step;
            self.wire_gain += (target - self.wire_gain) * glide;
            *sample += heard * self.gain * self.wire_gain;
        }
    }

    fn level(&self) -> f32 {
        if !self.awake {
            return 0.0;
        }
        (self.energy / self.loudest.max(ASLEEP))
            .sqrt()
            .clamp(1.0e-6, 1.0)
    }

    fn observe(&self, picture: &mut MotionVoice) {
        picture.contact = self.struck;
        picture.excitation = if self.is_struck() { 1.0 } else { 0.0 };
        let semitones = self.controls.semitones;
        let modes = self.table.len();
        let state = |mode: usize| {
            let seat = self.seats[mode];
            let (re, im) = (&self.re[seat / LANES], &self.im[seat / LANES]);
            (re[seat % LANES], im[seat % LANES])
        };
        // The lowest of the modes both heads share, and of the upper head's own.
        let above = (0..modes)
            .find(|mode| self.table.reach(*mode) == Reach::Above)
            .unwrap_or(0);
        draw(
            picture,
            |radius, angle| {
                (0..above.min(6))
                    .chain(above..modes.min(above + 12))
                    .map(|mode| {
                        let turn = (self.table.diameters(mode) as f32 * angle).cos();
                        let shape = self.table.struck(mode, semitones, radius);
                        shape * turn * state(mode).1 / (TAU * self.table.at(mode, semitones).0)
                    })
                    .sum()
            },
            |mode| {
                if mode < modes {
                    let (re, im) = state(mode);
                    re.hypot(im)
                } else {
                    0.0
                }
            },
        );
        crate::physical::blow_scope(0.012, self.blow, &mut picture.scope);
    }
}

#[cfg(test)]
mod tests;
