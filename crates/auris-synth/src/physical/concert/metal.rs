//! The metal of the concert kit: a tam-tam.
//!
//! One plate, whatever is done to it: five pads strike it in the middle or nearer the edge, roll
//! on it, strike it with a hand laid on it, or lay the hand on it and nothing else. What the
//! plate does with a stroke is in [`plate`]; this is the player.

use std::borrow::Cow;

use auris_core::ParamDescriptor;
use auris_core::motion::MotionVoice;

use super::{DAMPING, HARDNESS, Pad, ROLL_RATE, Section, held, pad};
use crate::ParamBank;
use crate::physical::body::seeded;
use crate::physical::{Note, Performance, Quality, TICK, blow_scope};
use plate::{Plate, Stroke, normal};

mod plate;
mod tables;

pub(super) const BODIES: usize = 1;

const MIDDLE: u8 = 0;
const EDGE: u8 = 1;
const ROLL: u8 = 2;
const DAMPED: u8 = 3;
const HAND: u8 = 4;

pub(super) const PADS: &[Pad] = &[
    pad(97, "Tam-tam", 0, MIDDLE),
    pad(98, "Tam-tam edge", 0, EDGE),
    held(99, "Tam-tam roll", 0, ROLL),
    pad(100, "Tam-tam damped", 0, DAMPED),
    pad(101, "Hand on the tam-tam", 0, HAND),
];

const SIZES: &[Cow<'static, str>] = &[Cow::Borrowed("Medium"), Cow::Borrowed("Large")];

/// Gain of each size: a half-hard stroke is as loud on both.
const TRIM: [f32; 2] = [0.075_6, 0.113_4];
/// Share of its loudness a stroke loses or gains across half of the bloom control that is given
/// back, as a power of the 64-fold change in the strength of the cascade.
const BLOOM_LEVEL: f32 = 0.083;
/// Where in the room the tam-tam hangs, as a pan.
const SEAT: f32 = 0.4;
/// What a hand takes, in nepers a second: a tam-tam is too heavy to stop at once.
const GRIP: f32 = 10.0;
/// Seconds between two strokes of a roll, how unevenly they come, and their energy against that
/// of a single stroke.
const ROLL_INTERVAL: f32 = 0.350;
const ROLL_JITTER: f32 = 0.15;
const ROLL_ENERGY: f64 = 0.2;
/// How far the level of a stroke wanders, in decibels either way: alone, and in a roll.
const SCATTER: f64 = 0.5;
const ROLL_SCATTER: f64 = 1.5;
/// Output under which the plate is put to sleep.
const ASLEEP: f32 = 2.0e-5;
/// Seconds in which the plate is faded out when something else must take its place.
const FADE: f32 = 0.002;
/// Seconds in which the expression and the bloom compensation follow their controls.
const FOLLOW: f32 = 0.010;
/// Least expression a roll is coloured by: under it the shell's own fader does the rest.
const FAINTEST: f32 = 0.03;

pub(super) fn descriptors(first: u32) -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(first, "tam_tam", "Tam-tam Size", 0.0, 1.0, 0.0).with_choices(SIZES),
        ParamDescriptor::percent(first + 1, "bloom", "Bloom", 0.5),
    ]
}

/// A stroke on its way to the plate.
#[derive(Clone, Copy)]
struct Blow {
    stroke: u8,
    velocity: f32,
    seed: u32,
    draft: bool,
}

#[derive(Clone, Copy)]
struct Roll {
    blow: Blow,
    strokes: u32,
    /// Samples to the next stroke, at the rate the control now asks for.
    left: usize,
}

/// The tam-tam and whoever plays it.
pub(super) struct Metal {
    rate: f32,
    plate: Plate,
    size: usize,
    hardness: f32,
    roll_rate: f32,
    compensation: f32,
    roll: Option<Roll>,
    /// Samples left of a fade towards sleep, and the stroke that waits for its end.
    closing: Option<usize>,
    pending: Option<Blow>,
    performance: Performance,
    /// The player's expression as it is followed.
    followed: f32,
    /// Whether a roll began since the plate last slept: from there on the expression is how
    /// hard it is played and not only how loud it is heard.
    coloured: bool,
    colour: f32,
    /// How far what rings was put down when the expression last rose, and how much of the tick
    /// in which the shell's fader makes up for it has gone by.
    lowered: f32,
    lifted: usize,
    gain: f32,
    contact: f32,
    blow: (f32, f32),
}

impl Metal {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            plate: Plate::new(),
            size: 0,
            hardness: 0.5,
            roll_rate: 1.0,
            compensation: 1.0,
            roll: None,
            closing: None,
            pending: None,
            performance: Performance::default(),
            followed: 1.0,
            coloured: false,
            colour: 1.0,
            lowered: 1.0,
            lifted: TICK,
            gain: 0.0,
            contact: 0.0,
            blow: (0.0, 0.0),
        }
    }

    fn fade_length(&self) -> usize {
        ((FADE * self.rate) as usize).max(1)
    }

    fn target_gain(&self) -> f32 {
        TRIM[self.plate.number()] * self.compensation
    }

    fn sleep(&mut self) {
        self.plate.sleep();
        self.closing = None;
        self.coloured = self.roll.is_some();
        self.colour = 1.0;
        self.lifted = TICK;
    }

    /// Fades out what rings, to be put to sleep at the end of it.
    fn close(&mut self) {
        if self.plate.is_awake() && self.closing.is_none() {
            self.closing = Some(self.fade_length());
        }
    }

    /// Plays `blow` now, or as soon as the plate it is meant for hangs there.
    fn play(&mut self, blow: Blow) {
        if self.plate.is_awake() && self.size != self.plate.number() {
            self.close();
        }
        if self.closing.is_some() {
            self.pending = Some(match self.pending {
                Some(waiting) if waiting.velocity > blow.velocity => waiting,
                _ => blow,
            });
            return;
        }
        if !self.plate.is_awake() {
            self.plate.wake(self.size, blow.draft);
            self.gain = self.target_gain();
            self.followed = self.performance.expression;
        }
        if self.coloured {
            self.follow_colour();
        }
        self.plate.hold(
            if blow.stroke == DAMPED { GRIP } else { 0.0 },
            blow.stroke == DAMPED,
        );
        let size = self.plate.size();
        let velocity = f64::from(blow.velocity);
        let hardness = f64::from(self.performance.hardness(self.hardness));
        let (scatter, share) = if blow.stroke == ROLL {
            (ROLL_SCATTER, ROLL_ENERGY)
        } else {
            (SCATTER, 1.0)
        };
        let wander = scatter * (2.0 * f64::from(seeded(blow.seed, 0x7A)) - 1.0);
        // Nearer the edge the plate gives way more easily and the beater leaves it sooner.
        let (edge, reach) = if blow.stroke == EDGE {
            (1.5, 1.8)
        } else {
            (1.0, 1.0)
        };
        let joules = size.energy.0
            * velocity.powf(size.energy.1)
            * (hardness - 0.5).exp()
            * 10.0_f64.powf(wander / 10.0)
            * share
            * edge;
        // A stroke `colour` times as strong is a softer stroke, and reaches as high as one.
        let cutoff = size.cutoff.0
            * velocity.powf(size.cutoff.1)
            * 4.0_f64.powf(hardness - 0.5)
            * f64::from(self.colour).powf(2.0 * size.cutoff.1 / size.energy.1)
            * reach;
        self.plate.strike(Stroke {
            joules,
            cutoff,
            seed: blow.seed,
        });
        self.contact = if blow.stroke == EDGE { 0.85 } else { 0.15 };
        self.blow = ((0.72 / cutoff) as f32, blow.velocity);
    }

    /// Lets the colour follow the expression. Energy is kept as if the expression were all the
    /// way up, so where it rises, what already rings must be put down by as much as the shell's
    /// fader goes up; where it falls the fader takes everything down, and the plate is darker
    /// for it.
    fn follow_colour(&mut self) {
        let next = self.followed.max(FAINTEST);
        if next > self.colour {
            let down = self.colour / next;
            self.plate.rescale(down);
            self.lowered = down / self.lifting();
            self.lifted = 0;
        }
        self.colour = next;
        self.plate.set_colour(next);
    }

    /// What makes up for [`Metal::lowered`] until the shell's fader has.
    fn lifting(&self) -> f32 {
        let gone = self.lifted as f32 / TICK as f32;
        1.0 / (self.lowered + (1.0 - self.lowered) * gone)
    }

    fn interval(&self, roll: &Roll) -> usize {
        let uneven = ROLL_JITTER * normal(roll.blow.seed ^ 0x33, roll.strokes).clamp(-2.0, 2.0);
        ((ROLL_INTERVAL * (1.0 + uneven) / self.roll_rate * self.rate) as usize).max(1)
    }

    /// Strikes the roll's next stroke if it is due.
    fn roll_on(&mut self) {
        let Some(mut roll) = self.roll.filter(|roll| roll.left == 0) else {
            return;
        };
        roll.strokes += 1;
        roll.left = self.interval(&roll);
        self.roll = Some(roll);
        self.play(Blow {
            seed: roll.blow.seed ^ roll.strokes.wrapping_mul(0x9E37_79B9),
            ..roll.blow
        });
    }

    /// One stretch in which nothing but ringing happens.
    fn ring(&mut self, mid: &mut [f32], side: &mut [f32]) {
        let frames = mid.len();
        let (mut sound, mut lean) = ([0.0_f32; TICK], [0.0_f32; TICK]);
        let stepped = self.plate.ring(&mut sound[..frames], &mut lean[..frames]);
        let target = self.target_gain();
        let glide = 1.0 / (FOLLOW * self.rate);
        let fade = self.fade_length() as f32;
        let from = self.closing.map(|left| left as f32);
        let heard = sound.iter().zip(&lean);
        for (n, ((mid, side), (sound, lean))) in mid.iter_mut().zip(side).zip(heard).enumerate() {
            self.gain += (target - self.gain) * glide;
            let mut gain = self.gain;
            if let Some(left) = from {
                gain *= (left - n as f32) / fade;
            }
            if self.lifted < TICK {
                self.lifted += 1;
                gain *= self.lifting();
            }
            *mid += gain * sound;
            *side += gain * (SEAT * sound + lean);
        }
        if let Some(left) = &mut self.closing {
            *left -= frames;
            if *left == 0 {
                self.sleep();
                if let Some(blow) = self.pending.take() {
                    self.play(blow);
                }
            }
        } else if stepped && self.roll.is_none() && self.plate.loudness() * self.gain < ASLEEP {
            self.sleep();
        }
    }
}

impl Section for Metal {
    fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        self.plate.prepare(rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.roll = None;
        self.pending = None;
        self.plate.reset();
        self.sleep();
        self.followed = self.performance.expression;
        self.blow = (0.0, 0.0);
    }

    fn configure(&mut self, params: &ParamBank, first: u32) {
        self.hardness = params.at(HARDNESS);
        let damping = params.at(DAMPING);
        self.plate.set_damping(8.0 * damping * damping);
        let rate = params.at(ROLL_RATE).max(0.1);
        if let Some(roll) = &mut self.roll {
            roll.left = (roll.left as f32 * self.roll_rate / rate) as usize;
        }
        self.roll_rate = rate;
        self.size = usize::from(params.at(first) >= 0.5);
        let bloom = params.at(first + 1);
        self.plate.set_bloom(bloom);
        self.compensation = 64.0_f32.powf(BLOOM_LEVEL * 2.0 * (bloom - 0.5));
    }

    fn perform(&mut self, performance: &Performance) {
        self.performance = *performance;
    }

    fn strike(&mut self, pad: &'static Pad, note: &Note, goes_on: bool, quality: Quality) {
        if pad.stroke == HAND {
            self.roll = None;
            self.plate.hold(GRIP, false);
            return;
        }
        let blow = Blow {
            stroke: pad.stroke,
            velocity: note.velocity,
            seed: note.seed,
            draft: quality == Quality::Draft,
        };
        if pad.stroke != ROLL {
            self.play(blow);
            return;
        }
        if let Some(roll) = self.roll.as_mut().filter(|_| goes_on) {
            roll.blow.velocity = note.velocity;
            return;
        }
        self.coloured = true;
        if !self.plate.is_awake() {
            self.followed = self.performance.expression;
        }
        self.roll = Some(Roll {
            blow,
            strokes: 0,
            left: 0,
        });
        self.roll_on();
    }

    fn release(&mut self, _body: usize) {
        self.roll = None;
    }

    fn silence(&mut self, _body: usize) {
        self.roll = None;
        self.pending = None;
        self.close();
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        if tick {
            let share = 1.0 - (-(TICK as f32) / (FOLLOW * self.rate)).exp();
            self.followed += (self.performance.expression - self.followed) * share;
            if self.coloured && self.plate.is_awake() {
                self.follow_colour();
            }
        }
        let end = mid.len().min(side.len());
        let mut at = 0;
        while at < end {
            self.roll_on();
            if !self.plate.is_awake() {
                return;
            }
            let count = (end - at)
                .min(TICK)
                .min(self.plate.until())
                .min(self.roll.map_or(TICK, |roll| roll.left))
                .min(self.closing.unwrap_or(TICK));
            self.ring(&mut mid[at..at + count], &mut side[at..at + count]);
            if let Some(roll) = &mut self.roll {
                roll.left -= count;
            }
            at += count;
        }
    }

    fn level(&self, _body: usize) -> f32 {
        if self.plate.is_awake() {
            (self.plate.loudness() * self.gain).max(1.0e-6)
        } else {
            0.0
        }
    }

    fn observe(&self, body: usize, picture: &mut MotionVoice) {
        picture.level = self.level(body);
        picture.contact = self.contact;
        picture.excitation = if self.plate.is_struck() { 1.0 } else { 0.0 };
        // The plate from the front, on a square grid.
        let side = (picture.points.len() as f32).sqrt().round() as usize;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let (row, column) = (at / side.max(1), at % side.max(1));
            let x = (column as f32 + 0.5) / side as f32 * 2.0 - 1.0;
            let y = (row as f32 + 0.5) / side as f32 * 2.0 - 1.0;
            let radius = x.hypot(y);
            *point = if radius > 1.0 {
                0.0
            } else {
                self.plate.shape(radius, y.atan2(x)) * self.gain
            };
        }
        for (mode, value) in picture.partials.iter_mut().enumerate() {
            *value = self.plate.mode(mode).1 * self.gain;
        }
        let shown = picture.modes.len();
        picture.modes.copy_from_slice(&picture.partials[..shown]);
        blow_scope(self.blow.0, self.blow.1, &mut picture.scope);
    }
}

#[cfg(test)]
mod measure;
#[cfg(test)]
mod tests;
