//! The small percussion of the concert kit: temple blocks, finger cymbals, an anvil, a whip, a
//! ratchet, a guiro and a vibraslap.
//!
//! Every body is one bank of modes that belongs to the section and rings on from stroke to
//! stroke. What sets it going is one of four things: a beater whose contact is solved (`strike`),
//! pins loose in a shaken box (`loose`), air squeezed out from between two boards (`vessel`), or
//! a stick or a tongue passing ridge after ridge (`scrape`).
//!
//! A solved contact costs tens to hundreds of microseconds at once, so two never start closer
//! than two thirds of a millisecond on the section's own clock. A stroke that has to wait waits
//! in its pad's one place; eight pads struck on one sample are spread over less than five
//! milliseconds, which is heard as one blow.

use auris_core::ParamDescriptor;
use auris_core::ParamUnit;
use auris_core::motion::MotionVoice;

use super::{DAMPING, HARDNESS, Pad, ROLL_RATE, Section, held, pad};
use crate::ParamBank;
use crate::physical::{Note, Performance, Quality};

mod body;
mod loose;
mod scrape;
mod strike;
mod tables;
#[cfg(test)]
mod tests;
mod vessel;

use body::{Body, Drive, Mode};
use strike::Solver;
use tables::either_side;

pub(super) const BODIES: usize = 11;

const TEMPLE: u8 = 0;
const CYMBALS: u8 = 5;
const ANVIL: u8 = 6;
const WHIP: u8 = 7;
const RATCHET: u8 = 8;
const GUIRO: u8 = 9;
const VIBRASLAP: u8 = 10;

pub(super) const PADS: &[Pad] = &[
    pad(58, "Vibraslap", VIBRASLAP, 0),
    pad(73, "Guiro short", GUIRO, 0),
    pad(74, "Guiro long", GUIRO, 1),
    pad(88, "Temple block 1", TEMPLE, 0),
    pad(89, "Temple block 2", TEMPLE + 1, 0),
    pad(90, "Temple block 3", TEMPLE + 2, 0),
    pad(91, "Temple block 4", TEMPLE + 3, 0),
    pad(92, "Temple block 5", TEMPLE + 4, 0),
    pad(93, "Finger cymbals", CYMBALS, 0),
    pad(94, "Anvil", ANVIL, 0),
    pad(95, "Whip", WHIP, 0),
    held(96, "Ratchet", RATCHET, 0),
    pad(102, "Anvil horn", ANVIL, 1),
];

pub(super) fn descriptors(first: u32) -> Vec<ParamDescriptor> {
    let tuning = |id, key: &'static str, name: &'static str| {
        ParamDescriptor::new(id, key, name, -12.0, 12.0, 0.0).with_unit(ParamUnit::Semitones)
    };
    vec![
        tuning(first, "wood_tune", "Wood Tuning"),
        tuning(first + 1, "metal_tune", "Metal Tuning"),
    ]
}

/// Speed of a stroke at `velocity` against the hardest: 26 dB of it over the whole range, even in
/// decibels, so that the softest still speaks.
fn soft(velocity: f32, decades: f32) -> f32 {
    10.0_f32.powf(-decades * (1.0 - velocity))
}

/// A stroke that has not started yet.
#[derive(Clone, Copy)]
struct Stroke {
    pad: &'static Pad,
    velocity: f32,
    seed: u32,
    /// How many came before it.
    arrival: u32,
}

/// The section and its eleven bodies.
pub(super) struct Small {
    rate: f32,
    hardness: f32,
    roll_rate: f32,
    performance: Performance,
    bodies: Vec<Body>,
    /// The anvil's two spots.
    anvil: [Vec<Mode>; 2],
    solver: Solver,
    /// Samples since the last reset, and the first at which another contact may be solved.
    clock: u64,
    next_solve: u64,
    spacing: u64,
    /// When the whip last began to close.
    closed: Option<u64>,
    arrivals: u32,
    /// One place for each pad: a second stroke of a key still waiting replaces the first.
    waiting: [Option<Stroke>; PADS.len()],
    /// Velocity of the ratchet's crank while it is held.
    crank: Option<f32>,
}

impl Small {
    pub(super) fn new() -> Self {
        let bodies = (0..BODIES as u8)
            .map(|body| {
                let drive = match body {
                    WHIP => Drive::Clapped(vessel::Vessel::new()),
                    RATCHET => Drive::Turned(scrape::Ratchet::new()),
                    GUIRO => Drive::Scraped(scrape::Guiro::default()),
                    VIBRASLAP => Drive::Rattled(loose::Loose::new()),
                    _ => Drive::Struck,
                };
                Body::new(
                    tables::modes(body),
                    drive,
                    body == ANVIL,
                    auris_core::param::db_to_gain(tables::trim_db(body)),
                    tables::seat(body),
                )
            })
            .collect();
        Self {
            rate: 48_000.0,
            hardness: 0.5,
            roll_rate: 1.0,
            performance: Performance::default(),
            bodies,
            anvil: [tables::anvil(0), tables::anvil(1)],
            solver: Solver::default(),
            clock: 0,
            next_solve: 0,
            spacing: 1,
            closed: None,
            arrivals: 0,
            waiting: [None; PADS.len()],
            crank: None,
        }
    }

    fn is_waiting(&self, body: usize) -> bool {
        self.waiting
            .iter()
            .flatten()
            .any(|stroke| usize::from(stroke.pad.body) == body)
    }

    /// The first sample at which `stroke` may start.
    fn ready(&self, stroke: &Stroke) -> u64 {
        let body = stroke.pad.body;
        let mut at = self.clock;
        if let Some(body) = self.bodies.get(usize::from(body)) {
            at += body.closing as u64;
        }
        if tables::beater(body).is_some() {
            at = at.max(self.next_solve);
        }
        if body == WHIP
            && let Some(closed) = self.closed
        {
            at = at.max(closed + (vessel::AGAIN * self.rate).ceil() as u64);
        }
        at
    }

    /// The stroke that starts next, first come first served, and when.
    fn next(&self) -> Option<(u64, usize)> {
        self.waiting
            .iter()
            .enumerate()
            .filter_map(|(place, stroke)| {
                let stroke = stroke.as_ref()?;
                Some((self.ready(stroke), stroke.arrival, place))
            })
            .min()
            .map(|(at, _, place)| (at, place))
    }

    /// Teeth a second, and the length of a click, of the crank turned at `velocity`.
    fn cranked(&self, velocity: f32) -> (f32, f32) {
        // Turned harder, a ratchet is faster and hardly louder. The pedal is the shell's
        // loudness; here it only takes the edge off the wood.
        let hardness =
            self.performance.hardness(self.hardness) + 0.14 * (self.performance.expression - 1.0);
        (
            (15.0 + 43.0 * velocity) * self.roll_rate,
            4.0_f32.powf(0.5 - hardness),
        )
    }

    fn begin(&mut self, stroke: Stroke) {
        let Stroke {
            pad,
            velocity,
            seed,
            ..
        } = stroke;
        let hardness = self.performance.hardness(self.hardness);
        // The length of a contact against the usual one, where it is not solved.
        let length = 4.0_f32.powf(0.5 - hardness);
        let uneven = 1.0 + 0.06 * either_side(seed, 0);
        let (cranked, clicks) = self.cranked(velocity);
        let Some(body) = self.bodies.get_mut(usize::from(pad.body)) else {
            return;
        };
        let asleep = !body.awake;
        body.wake(self.performance.width);
        body.fresh = true;
        // No two strokes land on quite the same spot, which moves the higher modes most.
        let share = |index: usize| {
            let wander = if index == 0 { 0.05 } else { 0.5 };
            1.0 + wander * either_side(seed, 16 + index as u32)
        };
        if let Some(beater) = tables::beater(pad.body) {
            if pad.body == ANVIL && asleep {
                body.lay(&self.anvil[usize::from(pad.stroke)]);
            }
            // The pushes belong to the bank: a force still being played keeps its own.
            if !body.pulse.is_playing() {
                if pad.body == ANVIL {
                    body.strike_at(&self.anvil[usize::from(pad.stroke)], share);
                } else {
                    body.strike_again(share);
                }
            }
            let stiffness = beater.stiffness(hardness) * 2.0_f32.powf(either_side(seed, 1));
            let speed = beater.speed * soft(velocity, 1.3) * uneven;
            body.hit(&mut self.solver, &beater, speed, stiffness);
            body.blow.1 = velocity;
            self.next_solve = self.clock + self.spacing;
            return;
        }
        if pad.body == WHIP {
            body.strike_again(|index| 1.0 + 0.5 * either_side(seed, 16 + index as u32));
        }
        match &mut body.drive {
            Drive::Struck => {}
            Drive::Clapped(vessel) => {
                // Hardly any dynamics: a slow whip does not speak.
                let speed = 26.0 * soft(velocity, 0.6) * uneven;
                let contact = (50.0e-6 * (26.0 / speed).powf(1.2) * length).max(40.0e-6);
                vessel.strike(speed, contact);
                self.closed = Some(self.clock);
                body.blow = (contact, velocity);
            }
            Drive::Scraped(guiro) => {
                let (ridges, seconds) = if pad.stroke == 0 {
                    (20.0, 0.3)
                } else {
                    (50.0, 1.0)
                };
                let seconds = seconds * (1.25 - 0.5 * velocity);
                guiro.strike(ridges, seconds, soft(velocity, 0.85) * uneven, length, seed);
            }
            Drive::Turned(ratchet) => {
                ratchet.strike(cranked, clicks, seed);
                self.crank = Some(velocity);
            }
            Drive::Rattled(loose) => {
                let speed = 2.6 * soft(velocity, 1.3) * uneven;
                loose.strike(speed, length, seed);
                // The ball itself, or the hand it is hit against.
                let spectrum = body.spectrum(180.0e-6 * length);
                body.knock(&std::array::from_fn(|index| {
                    0.001_2 * speed * tables::slap(index) * spectrum[index]
                }));
            }
        }
    }
}

impl Section for Small {
    fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        self.spacing = (rate / 1_500.0).ceil() as u64;
        self.solver.prepare();
        for body in &mut self.bodies {
            body.prepare(rate);
        }
        self.reset();
    }

    fn reset(&mut self) {
        for body in &mut self.bodies {
            body.reset();
        }
        self.clock = 0;
        self.next_solve = 0;
        self.closed = None;
        self.arrivals = 0;
        self.waiting = [None; PADS.len()];
        self.crank = None;
    }

    fn configure(&mut self, params: &ParamBank, first: u32) {
        self.hardness = params.at(HARDNESS);
        self.roll_rate = params.at(ROLL_RATE);
        let damping = params.at(DAMPING);
        let (wood, metal) = (params.at(first), params.at(first + 1));
        for (index, body) in self.bodies.iter_mut().enumerate() {
            let (semitones, damping) = match index as u8 {
                CYMBALS | ANVIL => (metal, damping),
                RATCHET | VIBRASLAP => (0.0, 0.0),
                _ => (wood, 0.0),
            };
            body.tune((semitones / 12.0).exp2(), damping);
        }
        self.recrank();
    }

    fn perform(&mut self, performance: &Performance) {
        self.performance = *performance;
        self.recrank();
    }

    fn strike(&mut self, pad: &'static Pad, note: &Note, goes_on: bool, _quality: Quality) {
        // A half of the work would be saved nowhere: the section is the same at every quality.
        if goes_on && self.crank.is_some() {
            self.crank = Some(note.velocity);
            self.recrank();
            return;
        }
        let place = PADS.iter().position(|other| other.key == pad.key);
        if let Some(place) = place.and_then(|place| self.waiting.get_mut(place)) {
            *place = Some(Stroke {
                pad,
                velocity: note.velocity.clamp(0.0, 1.0),
                seed: note.seed,
                arrival: self.arrivals,
            });
            self.arrivals = self.arrivals.wrapping_add(1);
        }
    }

    fn release(&mut self, body: usize) {
        if body != usize::from(RATCHET) {
            return;
        }
        self.crank = None;
        self.forget(body);
        if let Some(Drive::Turned(ratchet)) = self.bodies.get_mut(body).map(|body| &mut body.drive)
        {
            ratchet.release();
        }
    }

    fn silence(&mut self, body: usize) {
        self.forget(body);
        if body == usize::from(RATCHET) {
            self.crank = None;
        }
        if let Some(body) = self.bodies.get_mut(body) {
            body.close();
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        if tick {
            for index in 0..self.bodies.len() {
                let waiting = self.is_waiting(index);
                self.bodies[index].tick(waiting);
            }
        }
        let end = mid.len().min(side.len());
        let mut at = 0;
        while at < end {
            let mut count = end - at;
            while let Some((when, place)) = self.next() {
                if when > self.clock {
                    count = count.min((when - self.clock) as usize);
                    break;
                }
                if let Some(stroke) = self.waiting[place].take() {
                    self.begin(stroke);
                }
            }
            for body in &mut self.bodies {
                body.render(
                    &mut mid[at..at + count],
                    &mut side[at..at + count],
                    self.performance.width,
                );
            }
            self.clock += count as u64;
            at += count;
        }
    }

    fn level(&self, body: usize) -> f32 {
        let waiting = self.is_waiting(body);
        let Some(body) = self.bodies.get(body) else {
            return 0.0;
        };
        if waiting || (body.awake && body.fresh) {
            // Just struck: the last to be taken for another note.
            1.0
        } else if body.awake {
            (body.moving / body.loudest.max(1.0e-12)).clamp(1.0e-6, 1.0)
        } else {
            0.0
        }
    }

    fn observe(&self, body: usize, picture: &mut MotionVoice) {
        let level = self.level(body);
        if let Some(body) = self.bodies.get(body) {
            picture.level = level;
            body.observe(picture);
        }
    }
}

impl Small {
    /// Drops the strokes waiting for `body`.
    fn forget(&mut self, body: usize) {
        for waiting in &mut self.waiting {
            if waiting.is_some_and(|stroke| usize::from(stroke.pad.body) == body) {
                *waiting = None;
            }
        }
    }

    /// Takes a held crank to the speed and touch the controls ask for now.
    fn recrank(&mut self) {
        let Some(velocity) = self.crank else {
            return;
        };
        let (speed, length) = self.cranked(velocity);
        if let Some(Drive::Turned(ratchet)) = self
            .bodies
            .get_mut(usize::from(RATCHET))
            .map(|body| &mut body.drive)
        {
            ratchet.turn(speed, length);
        }
    }
}
