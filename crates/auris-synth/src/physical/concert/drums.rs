//! The drums of the concert kit: a field drum, a tenor drum, two timbales and a djembe.

use std::borrow::Cow;

use auris_core::ParamDescriptor;
use auris_core::ParamUnit;
use auris_core::motion::MotionVoice;

use super::{DAMPING, HARDNESS, Pad, ROLL_RATE, Section, held, pad};
use crate::ParamBank;
use crate::physical::{Note, Performance, Quality, TICK};
use field::ClosedDrum;
use heads::Bessel;
use open::OpenDrum;

mod bank;
mod field;
mod heads;
mod open;
mod touch;
mod wires;

pub(super) const BODIES: usize = 5;

const FIELD: u8 = 0;
const TENOR: u8 = 1;
const TIMBALE_HIGH: u8 = 2;
const TIMBALE_LOW: u8 = 3;
const DJEMBE: u8 = 4;

pub(super) const PADS: &[Pad] = &[
    pad(24, "Djembe bass", DJEMBE, 0),
    pad(25, "Djembe tone", DJEMBE, 1),
    pad(26, "Djembe slap", DJEMBE, 2),
    pad(27, "Timbale rim shot", TIMBALE_HIGH, 1),
    pad(28, "Timbale shell", TIMBALE_HIGH, 2),
    pad(29, "Field drum", FIELD, 0),
    held(30, "Field drum roll", FIELD, 1),
    pad(31, "Tenor drum", TENOR, 0),
    held(32, "Tenor drum roll", TENOR, 1),
    pad(65, "High timbale", TIMBALE_HIGH, 0),
    pad(66, "Low timbale", TIMBALE_LOW, 0),
];

const WIRES: &[Cow<'static, str>] = &[Cow::Borrowed("Off"), Cow::Borrowed("On")];

pub(super) fn descriptors(first: u32) -> Vec<ParamDescriptor> {
    let tuning = |id, key: &'static str, name: &'static str, top| {
        ParamDescriptor::new(id, key, name, -5.0, top, 0.0).with_unit(ParamUnit::Semitones)
    };
    vec![
        tuning(first, "field_tune", "Field Drum Tuning", 12.0),
        ParamDescriptor::new(first + 1, "field_wires", "Field Drum Wires", 0.0, 1.0, 1.0)
            .with_choices(WIRES),
        tuning(first + 2, "tenor_tune", "Tenor Drum Tuning", 5.0),
        tuning(first + 3, "timbale_tune", "Timbale Tuning", 5.0),
        tuning(first + 4, "djembe_tune", "Djembe Tuning", 5.0),
    ]
}

/// What a body reads from the player.
#[derive(Clone, Copy, Debug)]
struct Controls {
    /// The body's own tuning.
    semitones: f32,
    hardness: f32,
    damping: f32,
    roll_rate: f32,
    wires: bool,
}

impl Controls {
    const REST: Self = Self {
        semitones: 0.0,
        hardness: 0.5,
        damping: 0.0,
        roll_rate: 1.0,
        wires: true,
    };
}

/// One drum, in pascal at its own microphone.
trait Body: Send {
    fn control(&mut self, controls: &Controls);
    fn strike(&mut self, stroke: u8, note: &Note, goes_on: bool, quality: Quality);
    fn release(&mut self) {}
    /// Silences everything at once.
    fn clear(&mut self);
    /// Adds the drum to `out`. `tick` marks the control clock, and has controller 11 as the shell
    /// is applying it at that moment.
    fn render(&mut self, out: &mut [f32], tick: Option<f32>);
    fn level(&self) -> f32;
    fn observe(&self, picture: &mut MotionVoice);
}

/// Draws a head seen from above on a square grid, the stick's side along the first axis, and its
/// lowest modes. `place` answers in metres and `swing` in the root of a joule.
fn draw(picture: &mut MotionVoice, place: impl Fn(f32, f32) -> f32, swing: impl Fn(usize) -> f32) {
    /// Brings a millimetre, and a tenth of a joule, to the size of the other models' pictures.
    const METRES: f32 = 200.0;
    const ROOT_JOULES: f32 = 0.45;
    let side = (picture.points.len() as f32).sqrt().round();
    for (at, point) in picture.points.iter_mut().enumerate() {
        let across = |cell: f32| (cell + 0.5) / side * 2.0 - 1.0;
        let (x, y) = (across(at as f32 % side), across((at as f32 / side).floor()));
        let radius = x.hypot(y);
        *point = if radius > 1.0 {
            0.0
        } else {
            place(radius, y.atan2(x)) * METRES
        };
    }
    for (mode, size) in picture.partials.iter_mut().enumerate() {
        *size = swing(mode) * ROOT_JOULES;
    }
    let shown = picture.modes.len();
    picture.modes.copy_from_slice(&picture.partials[..shown]);
}

/// A gain that closes in two milliseconds, and opens again in one from wherever it is: a body
/// struck while it is being silenced keeps what still rings.
#[derive(Clone, Copy, Debug)]
struct Fade {
    gain: f32,
    step: f32,
}

impl Fade {
    const OPEN: Self = Self {
        gain: 1.0,
        step: 0.0,
    };

    fn close(&mut self, rate: f32) {
        self.step = -1.0 / (0.002 * rate);
    }

    fn open(&mut self, rate: f32) {
        self.step = 1.0 / (0.001 * rate);
    }

    fn next(&mut self) -> f32 {
        self.gain = (self.gain + self.step).clamp(0.0, 1.0);
        self.gain
    }

    fn is_closed(&self) -> bool {
        self.gain == 0.0 && self.step < 0.0
    }
}

/// A body on its place in the section.
struct Seat {
    body: Box<dyn Body>,
    /// From -1 on the left to 1 on the right.
    pan: f32,
    /// From pascal to the section's scale.
    trim: f32,
    fade: Fade,
}

/// From pascal at the djembe's microphone to full scale. Each drum's own decibels beside it are
/// what brings it to its place in the kit, for which see [`super`].
const TRIM: f32 = 0.01;

/// The drums of the kit.
pub(super) struct Drums {
    rate: f32,
    /// Empty until `prepare`.
    seats: Vec<Seat>,
    controls: [Controls; BODIES],
    hardness: f32,
    performance: Performance,
    /// The width control, and controller 11 as the shell smooths it, on their way.
    width: f32,
    expression: f32,
}

impl Drums {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            seats: Vec::new(),
            controls: [Controls::REST; BODIES],
            hardness: 0.5,
            performance: Performance::default(),
            width: 1.0,
            expression: 1.0,
        }
    }

    fn control(&mut self) {
        let hardness = self.performance.hardness(self.hardness);
        for (seat, controls) in self.seats.iter_mut().zip(&mut self.controls) {
            controls.hardness = hardness;
            seat.body.control(controls);
        }
    }
}

impl Section for Drums {
    fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        let bessel = Bessel::new();
        let seat = |body: Box<dyn Body>, pan, decibels: f32| Seat {
            body,
            pan,
            trim: TRIM * 10.0_f32.powf(decibels / 20.0),
            fade: Fade::OPEN,
        };
        self.seats = vec![
            seat(Box::new(ClosedDrum::field(&bessel, rate)), -0.35, 38.9),
            seat(Box::new(ClosedDrum::tenor(&bessel, rate)), 0.30, 43.9),
            seat(Box::new(OpenDrum::timbale_high(&bessel, rate)), 0.40, -0.9),
            seat(Box::new(OpenDrum::timbale_low(&bessel, rate)), 0.52, -3.9),
            seat(Box::new(OpenDrum::djembe(&bessel, rate)), -0.30, 0.0),
        ];
        self.control();
    }

    fn reset(&mut self) {
        for seat in &mut self.seats {
            seat.body.clear();
            seat.fade = Fade::OPEN;
        }
        self.width = self.performance.width;
        self.expression = 1.0;
    }

    fn configure(&mut self, params: &ParamBank, first: u32) {
        self.hardness = params.at(HARDNESS);
        // Both timbales hang on one control.
        let tunings = [0, 2, 3, 3, 4];
        for (controls, tuning) in self.controls.iter_mut().zip(tunings) {
            controls.semitones = params.at(first + tuning);
            controls.damping = params.at(DAMPING);
            controls.roll_rate = params.at(ROLL_RATE);
            controls.wires = params.at(first + 1) >= 0.5;
        }
        self.control();
    }

    fn perform(&mut self, performance: &Performance) {
        self.performance = *performance;
        self.control();
    }

    fn strike(&mut self, pad: &'static Pad, note: &Note, goes_on: bool, quality: Quality) {
        let Some(seat) = self.seats.get_mut(usize::from(pad.body)) else {
            return;
        };
        if seat.fade.is_closed() {
            seat.body.clear();
        }
        if seat.body.level() == 0.0 {
            seat.fade = Fade::OPEN;
        } else {
            seat.fade.open(self.rate);
        }
        seat.body.strike(pad.stroke, note, goes_on, quality);
    }

    fn release(&mut self, body: usize) {
        if let Some(seat) = self.seats.get_mut(body) {
            seat.body.release();
        }
    }

    fn silence(&mut self, body: usize) {
        if let Some(seat) = self.seats.get_mut(body)
            && seat.body.level() > 0.0
        {
            seat.fade.close(self.rate);
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let glide = 1.0 - (-1.0 / (0.010 * self.rate)).exp();
        let tick = tick.then_some(self.expression);
        let mut widths = [0.0_f32; TICK];
        for width in &mut widths[..frames] {
            self.width += (self.performance.width - self.width) * glide;
            *width = self.width;
            self.expression += (self.performance.expression - self.expression) * glide;
        }
        for seat in &mut self.seats {
            if seat.body.level() == 0.0 {
                continue;
            }
            let mut heard = [0.0_f32; TICK];
            seat.body.render(&mut heard[..frames], tick);
            for (index, sample) in heard[..frames].iter().enumerate() {
                let sample = sample * seat.trim * seat.fade.next();
                mid[index] += sample;
                side[index] += sample * seat.pan * widths[index];
            }
            if seat.fade.is_closed() {
                seat.body.clear();
                seat.fade = Fade::OPEN;
            }
        }
    }

    fn level(&self, body: usize) -> f32 {
        self.seats.get(body).map_or(0.0, |seat| seat.body.level())
    }

    fn observe(&self, body: usize, picture: &mut MotionVoice) {
        if let Some(seat) = self.seats.get(body) {
            picture.level = seat.body.level();
            seat.body.observe(picture);
        }
    }
}

#[cfg(test)]
mod tests;
