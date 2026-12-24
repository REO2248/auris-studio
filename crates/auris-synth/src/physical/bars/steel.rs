//! The celesta: felt hammers on steel plates, each over a wooden box of its own.
//!
//! A plate hangs on felt at two points and is struck in the middle, where every second bending
//! mode has a node, so its fundamental is nearly alone from the start. Under it a box tuned to
//! that fundamental drains it into the air: twenty decibels louder than the bare plate, for half
//! the time. Plate and box are one coupled pair, solved exactly whenever a control moves it, and
//! that is why the note swells: the box has to fill. The other modes are the ping of the stroke
//! and, off the centre line where the plate twists, a faint partial that outlasts it.
//!
//! The hammer is a mass with a felt face, solved against the moving plate sample by sample
//! ([`CoupledHammer`]). A hard blow presses the felt stiffer and leaves sooner, so it is brighter
//! by itself, and a key struck again meets its plate where the last blow left it. Once the hammer
//! is off, after a tenth of a millisecond to two, everything is linear and eight phasors ring.
//!
//! One plate has one state. A repeated key takes over the ringing plate and the voice that had it
//! goes silent; it does not sound a second plate.
//!
//! The mode table was computed from a thin-plate model of the weighted and plain bars. Hammer,
//! felt, losses and the case were fitted to recordings of two instruments, because no
//! measurement of a celesta's hammer has been published.

use std::f64::consts::{PI, TAU};

use auris_core::motion::MotionVoice;

use super::super::body::seeded;
use super::super::coupled::{Contact, ContactMode, CoupledHammer, Law};
use super::super::hammer::Blow;
use super::super::rotors::{Point, Rotor, Rotors, decay_rate, pole};
use super::super::{Declick, Mute, Note, Performance, Quality, TICK, blow_scope, touch_position};
use super::{FLOOR, mode_shape};

/// Modes of one plate, its box among them.
const MODES: usize = 8;
/// Modes of the case.
const CASE: usize = 8;
/// Knocks the case can be taking at once; more join the newest.
const PULSES: usize = 8;
/// Brings the model's pascals to the level the other bars sound at.
const TRIM: f64 = 5.25;
/// Brings the plate's displacement, in metres, to the size a picture is drawn at.
const DISPLAY: f32 = 400.0;

/// Which instrument this is: every plate's own unevenness is drawn from it. Another number is
/// another celesta, and most of them are worse regulated.
const INSTRUMENT: u32 = 734;
/// Where the Resonator control stands with the boxes as they are built.
const BOXES: f64 = 0.7;
/// Where the Resonance Decay control stands with the plates as they are.
const DECAY: f64 = 1.5;
/// Where the Contact Hardness control stands with the felt as it is.
const HARDNESS: f64 = 0.35;
/// Where the Excitation Position control stands with the hammer under the middle.
const POSITION: f32 = 0.42;

/// MIDI keys the rows of the table are for.
const KEYS: [f64; 15] = [
    48., 54., 60., 62., 64., 69., 74., 79., 84., 88., 92., 96., 102., 108., 113.,
];
/// Mass of the plate at each, in kilograms.
const PLATE_KG: [f64; 15] = [
    0.11, 0.09527, 0.08334, 0.08165, 0.08197, 0.07022, 0.06151, 0.05433, 0.04793, 0.0439, 0.04019,
    0.03678, 0.03217, 0.0281, 0.02432,
];
/// Hz ratio to the fundamental, shape at the hammer, loss 1/s, radiation kg/m; one row for
/// each of [`KEYS`]. The losses are complete but for the fundamental, whose box adds its own.
const PLATE: [[[f64; 4]; 15]; 9] = [
    // B1
    [
        [1., 1.194, 0.001, 8.60e-5],
        [1., 1.182, 0.002, 8.70e-5],
        [1., 1.173, 0.003, 7.90e-5],
        [1., 1.176, 0.002, 5.10e-5],
        [1., 1.205, 0., 7.00e-6],
        [1., 1.203, 0.001, 9.00e-6],
        [1., 1.201, 0.001, 1.30e-5],
        [1., 1.197, 0.003, 1.70e-5],
        [1., 1.193, 0.008, 2.20e-5],
        [1., 1.188, 0.019, 2.60e-5],
        [1., 1.183, 0.044, 3.10e-5],
        [1., 1.176, 0.098, 3.60e-5],
        [1., 1.164, 0.315, 4.30e-5],
        [1., 1.147, 0.938, 4.90e-5],
        [1., 1.125, 2.12, 5.20e-5],
    ],
    // B2
    [
        [3.057, 39.09, 19.4, 7.90e-5],
        [2.98, 45.54, 21.4, 8.80e-5],
        [2.893, 52.95, 23.6, 8.80e-5],
        [2.813, 55.07, 21.6, 6.60e-5],
        [2.765, 58.79, 19.1, 1.80e-5],
        [2.767, 66.9, 8.61, 2.50e-5],
        [2.768, 76.05, 8.65, 3.40e-5],
        [2.77, 86.41, 8.76, 4.50e-5],
        [2.772, 98.14, 9.04, 5.80e-5],
        [2.773, 108.5, 9.6, 6.90e-5],
        [2.775, 120., 10.8, 8.00e-5],
        [2.776, 132.6, 13.1, 8.70e-5],
        [2.778, 153.6, 19., 8.90e-5],
        [2.778, 176.9, 24.3, 7.20e-5],
        [2.774, 197.5, 23.7, 4.90e-5],
    ],
    // B3
    [
        [6.386, 1.374, 44., 1.25e-4],
        [6.151, 1.366, 45.7, 1.03e-4],
        [5.88, 1.358, 46.5, 8.70e-5],
        [5.613, 1.36, 39., 6.60e-5],
        [5.442, 1.387, 32.3, 2.20e-5],
        [5.446, 1.383, 14.6, 3.90e-5],
        [5.451, 1.379, 14.9, 6.20e-5],
        [5.456, 1.373, 16.1, 8.80e-5],
        [5.461, 1.369, 19.4, 1.10e-4],
        [5.464, 1.367, 24.4, 1.19e-4],
        [5.466, 1.368, 29.8, 1.12e-4],
        [5.465, 1.377, 31.4, 9.00e-5],
        [5.444, 1.447, 27.5, 5.30e-5],
        [5.444, 1.447, 27.5, 5.30e-5],
        [5.444, 1.447, 27.5, 5.30e-5],
    ],
    // T2
    [
        [8.699, 149.2, 4.9, 5.50e-5],
        [7.473, 147.6, 4.86, 5.60e-5],
        [6.543, 146.2, 3.93, 5.40e-5],
        [6.872, 152., 2.92, 5.10e-5],
        [7.886, 171.8, 2.57, 6.60e-5],
        [7.279, 180., 1.74, 6.80e-5],
        [6.573, 184.1, 1.68, 7.00e-5],
        [5.889, 186.3, 1.79, 7.10e-5],
        [5.283, 188.5, 2.55, 7.20e-5],
        [4.789, 187.6, 3.4, 7.30e-5],
        [4.345, 186.4, 4.57, 7.20e-5],
        [3.947, 185.1, 6.11, 7.10e-5],
        [3.425, 182.8, 9.03, 6.70e-5],
        [2.982, 180.2, 12.1, 5.90e-5],
        [2.642, 177.7, 13.8, 5.00e-5],
    ],
    // B5
    [
        [16.99, 1.361, 9.31, 1.22e-4],
        [16.2, 1.352, 9., 1.01e-4],
        [15.25, 1.342, 9., 1.19e-4],
        [14.26, 1.341, 9., 1.15e-4],
        [13.53, 1.358, 9., 9.30e-5],
        [13.54, 1.354, 9., 1.50e-4],
        [13.56, 1.349, 17.4, 1.66e-4],
        [13.56, 1.341, 19.8, 1.25e-4],
        [13.55, 1.314, 17.3, 8.20e-5],
        [13.45, 1.065, 16.7, 6.10e-5],
        [13.45, 1.065, 16.7, 6.10e-5],
        [13.45, 1.065, 16.7, 6.10e-5],
        [13.45, 1.065, 16.7, 6.10e-5],
        [13.45, 1.065, 16.7, 6.10e-5],
        [13.45, 1.065, 16.7, 6.10e-5],
    ],
    // E4
    [
        [32.88, 1.341, 9., 1.22e-4],
        [31.14, 1.312, 11.4, 1.97e-4],
        [28.96, 1.253, 25.7, 2.09e-4],
        [27., 1.329, 34.3, 2.13e-4],
        [25.28, 1.347, 38.2, 2.09e-4],
        [25.28, 1.346, 36.8, 1.40e-4],
        [25.22, 1.364, 33.2, 9.00e-5],
        [22.91, 1.365, 33.2, 8.50e-5],
        [18.24, 1.317, 30.5, 7.10e-5],
        [14.86, 1.584, 26.7, 6.20e-5],
        [14.86, 1.584, 26.7, 6.20e-5],
        [14.86, 1.584, 26.7, 6.20e-5],
        [14.86, 1.584, 26.7, 6.20e-5],
        [14.86, 1.584, 26.7, 6.20e-5],
        [14.86, 1.584, 26.7, 6.20e-5],
    ],
    // E5
    [
        [54.6, 1.338, 34.4, 2.77e-4],
        [51.75, 1.339, 41.1, 2.07e-4],
        [48.14, 2.178, 27.3, 1.28e-4],
        [44.4, 1.487, 27.9, 1.27e-4],
        [40.36, 1.117, 21.7, 1.23e-4],
        [38.75, 2.151, 9.87, 6.20e-5],
        [32.11, 1.906, 12., 5.70e-5],
        [32.11, 1.906, 12., 5.70e-5],
        [32.11, 1.906, 12., 5.70e-5],
        [32.11, 1.906, 12., 5.70e-5],
        [32.11, 1.906, 12., 5.70e-5],
        [32.11, 1.906, 12., 5.70e-5],
        [32.11, 1.906, 12., 5.70e-5],
        [32.11, 1.906, 12., 5.70e-5],
        [32.11, 1.906, 12., 5.70e-5],
    ],
    // B4
    [
        [11.02, 75.39, 15., 1.34e-4],
        [10.55, 87.03, 13.6, 1.05e-4],
        [9.994, 99.88, 11.5, 9.20e-5],
        [9.421, 102.2, 8.97, 7.80e-5],
        [9.03, 107.1, 7.27, 4.10e-5],
        [9.037, 121.8, 7.97, 7.90e-5],
        [9.047, 138.4, 11.1, 1.21e-4],
        [9.055, 157.5, 18.6, 1.44e-4],
        [9.061, 179.3, 25.2, 1.28e-4],
        [9.06, 199.2, 24.2, 9.40e-5],
        [9.047, 221.9, 21.8, 6.70e-5],
        [8.976, 246.3, 20.7, 5.00e-5],
        [8.976, 246.3, 20.7, 5.00e-5],
        [8.976, 246.3, 20.7, 5.00e-5],
        [8.976, 246.3, 20.7, 5.00e-5],
    ],
    // T1
    [
        [3.543, 93.34, 3.19, 3.00e-6],
        [3.236, 104.3, 3.7, 5.00e-6],
        [3.021, 119.7, 4.55, 9.00e-6],
        [3.342, 143.8, 6.07, 1.60e-5],
        [3.876, 175.8, 9.58, 3.40e-5],
        [3.568, 185., 9.58, 3.50e-5],
        [3.209, 190.4, 9.57, 3.70e-5],
        [2.861, 194.6, 9.57, 3.90e-5],
        [2.551, 199., 9.58, 4.00e-5],
        [2.299, 200.4, 9.59, 4.20e-5],
        [2.071, 202.1, 9.62, 4.30e-5],
        [1.867, 204., 9.69, 4.40e-5],
        [1.597, 207.5, 9.89, 4.50e-5],
        [1.367, 211.7, 10.3, 4.60e-5],
        [1.19, 216.1, 10.8, 4.50e-5],
    ],
];

/// Order in which a plate's modes are taken, as rows of [`PLATE`] with what each does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    /// Bends with an antinode in the middle; the beam mode it goes like.
    Even(usize),
    /// Bends with a node in the middle: the hammer drives it only from beside the centre.
    Odd(usize),
    /// Twists with an antinode in the middle, as far as the hammer is off the centre line.
    TwistTwo,
    /// Twists with a node in the middle.
    TwistOne,
}

const MOTIONS: [Motion; 9] = [
    Motion::Even(0),
    Motion::Odd(1),
    Motion::Even(2),
    Motion::TwistTwo,
    Motion::Even(4),
    Motion::Even(6),
    Motion::Even(8),
    Motion::Odd(3),
    Motion::TwistOne,
];

/// The case under the plates: hertz, seconds to fall 60 dB, level, and quarter turns of phase.
/// Without the turns all its modes would start together and the knock collapse in milliseconds.
const CASE_MODES: [(f32, f32, f64, u8); CASE] = [
    (54.0, 0.25, 0.32, 2),
    (111.0, 0.25, 0.77, 3),
    (164.0, 0.24, 0.99, 0),
    (213.0, 0.22, 1.12, 0),
    (257.0, 0.20, 1.08, 0),
    (308.0, 0.18, 0.72, 2),
    (375.0, 0.15, 0.88, 3),
    (729.0, 0.10, 1.14, 0),
];
/// How long each knock on the case lasts, in seconds.
const PULSE: f32 = 0.002_5;
/// How hard the action knocks the case as it throws a hammer: per metre a second of the hammer,
/// and the speed of the parts that move however softly the key goes down.
const STROKE: f64 = 0.014_5;
const STILL: f64 = 0.184;
/// The same as a key comes back up, as the damper rail lands and as it lifts. A recorded key-up
/// is 17 to 27 dB(A) under the hard notes from C4 to G♯7 and about level with the softest. The
/// pedal's two are not measured.
const RELEASE: f32 = 0.038;
const LANDING: f32 = 0.038;
const LIFTING: f32 = 0.023;

type C = (f64, f64);

fn mul(a: C, b: C) -> C {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

fn add(a: C, b: C) -> C {
    (a.0 + b.0, a.1 + b.1)
}

fn sub(a: C, b: C) -> C {
    (a.0 - b.0, a.1 - b.1)
}

fn by(a: C, k: f64) -> C {
    (a.0 * k, a.1 * k)
}

fn div(a: C, b: C) -> C {
    by(mul(a, (b.0, -b.1)), 1.0 / (b.0 * b.0 + b.1 * b.1))
}

fn size(a: C) -> f64 {
    a.0.hypot(a.1)
}

fn sqrt(a: C) -> C {
    let r = size(a);
    let im = ((r - a.0) * 0.5).max(0.0).sqrt();
    (((r + a.0) * 0.5).max(0.0).sqrt(), im.copysign(a.1))
}

/// Which of `N` rising points `x` lies past, and how far to the next: held at both ends.
fn between<const N: usize>(x: f64, at: impl Fn(usize) -> f64) -> (usize, f64) {
    let i = (1..N - 1).take_while(|i| at(*i) <= x).count();
    (i, ((x - at(i)) / (at(i + 1) - at(i))).clamp(0.0, 1.0))
}

/// `y` at `x` along the straight lines through `points`.
fn line<const N: usize>(x: f64, points: &[(f64, f64); N]) -> f64 {
    let (i, t) = between::<N>(x, |i| points[i].0);
    points[i].1 + t * (points[i + 1].1 - points[i].1)
}

/// Like [`line`], straight in the logarithm of `y`.
fn curve<const N: usize>(x: f64, points: &[(f64, f64); N]) -> f64 {
    let (i, t) = between::<N>(x, |i| points[i].0);
    points[i].1 * (points[i + 1].1 / points[i].1).powf(t)
}

/// Row `mode` of the table at `pitch`: ratio, shape, loss and radiation.
fn row(mode: usize, pitch: f64) -> [f64; 4] {
    let (i, t) = between::<15>(pitch, |i| KEYS[i]);
    let (low, high) = (PLATE[mode][i], PLATE[mode][i + 1]);
    let straight = |j: usize| low[j] + t * (high[j] - low[j]);
    // A plain plate's fundamental loses nothing the table can show.
    let floor = |x: f64| x.max(1.0e-9);
    let ratio = |j: usize| floor(low[j]) * (floor(high[j]) / floor(low[j])).powf(t);
    [straight(0), straight(1), ratio(2), ratio(3)]
}

/// What the cabinet over the plates leaves of a mode at `w` radians a second.
fn cabinet(w: f64) -> f64 {
    1.0 / (1.0 + (w / TAU / 12_800.0).powi(2))
}

/// The controls that work on a plate already ringing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hold {
    /// What the damper takes, in nepers a second.
    damper: f64,
    /// How many times faster than built the plate loses its energy.
    decay: f64,
    /// How far the box is open, one being as built. Never quite shut, so that nothing divides
    /// by it.
    body: f64,
}

/// The two motions of a plate's fundamental and its box together: the ring, which lasts seconds,
/// and the filling of the box, which is over in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
struct Pair {
    /// Poles.
    z: [C; 2],
    /// How far the plate and the air of the box move in each.
    plate: [C; 2],
    air: [C; 2],
    /// Stored state over amplitude.
    scale: [C; 2],
}

/// A plate and its box before the controls touch them.
#[derive(Clone, Copy, Debug, Default)]
struct Coupling {
    /// Angular frequency of the plate.
    w: f64,
    /// Loss of the plate by itself, and of the ring they make together.
    own: f64,
    ring: f64,
    strength: f64,
    box_pole: C,
    /// Shape of the fundamental at the hammer, and what the plate and the air each radiate.
    phi: f64,
    plate_gain: f64,
    air_gain: f64,
}

impl Coupling {
    /// The two motions, and the pressure each makes.
    fn solve(&self, hold: Hold) -> (Pair, [C; 2]) {
        let coupled = self.strength * hold.body;
        let plate_pole = (
            -(self.own + (hold.decay - 1.0) * self.ring + hold.damper),
            self.w,
        );
        let half = by(sub(plate_pole, self.box_pole), 0.5);
        let mut apart = sqrt(sub(mul(half, half), (0.25 * coupled * coupled, 0.0)));
        if apart.0 * half.0 + apart.1 * half.1 < 0.0 {
            apart = by(apart, -1.0);
        }
        if size(apart) < 1.0e-4 * self.w {
            apart = (1.0e-4 * self.w, 0.0);
        }
        let middle = by(add(plate_pole, self.box_pole), 0.5);
        let z = [add(middle, apart), sub(middle, apart)];
        let share = |z: C, sign: f64| {
            by(
                div(
                    div(sub(z, self.box_pole), by(apart, 2.0)),
                    (0.0, 2.0 * self.w),
                ),
                sign * self.phi,
            )
        };
        let plate = [share(z[0], 1.0), share(z[1], -1.0)];
        let filled = by(div((1.0, 0.0), apart), coupled / self.w * self.phi / 8.0);
        let air = [by(filled, -1.0), filled];
        let heard = [0, 1].map(|i| {
            let flow = add(by(air[i], self.air_gain), by(plate[i], self.plate_gain));
            by(mul(flow, mul(z[i], z[i])), TRIM * cabinet(self.w))
        });
        let pair = Pair {
            z,
            plate,
            air,
            scale: [(0.0, 0.0); 2],
        };
        (pair, heard)
    }
}

/// How a mode with pole `z` is stored, for a displacement `2 Re(c a)` under the hammer and a
/// pressure `2 Re(b a)` from an amplitude `a`: what the listener weighs it with, how the hammer
/// meets it at `rate`, and the stored state over the amplitude.
///
/// The state is in units of output, so its size is loudness. Its sign goes with that of the
/// mode's shape under the hammer, `side`, which leaves a mode that is ringing where it is when
/// the next blow lands somewhere else.
fn stored(z: C, c: C, b: C, side: f64, rate: f64) -> (Rotor, ContactMode, C) {
    let (loud, far) = (size(b).max(1.0e-300), size(c));
    let turn = if far > 0.0 {
        by((-c.1, c.0), side / far)
    } else {
        (side, 0.0)
    };
    let scale = by(turn, 2.0 * loud);
    let radius = (z.0 / rate).exp();
    let (sine, cosine) = (z.1 / rate).sin_cos();
    let moved = sub((radius * cosine, radius * sine), (1.0, 0.0));
    let push = mul(scale, div(moved, z));
    let ear = div(by(b, 1.0 / loud), turn);
    let rotor = Rotor {
        listen_re: ear.0 as f32,
        listen_im: -ear.1 as f32,
        ..Rotor::default()
    };
    let contact = ContactMode {
        reach: (side * far / loud) as f32,
        push_re: push.0 as f32,
        push_im: push.1 as f32,
        ..ContactMode::default()
    };
    (rotor, contact, scale)
}

/// Contact steps to the sample. A felt that is on the plate for a tenth of a millisecond needs
/// them finer than the output; once it is off, nothing does.
fn substeps(quality: Quality, rate: f32) -> usize {
    match quality {
        Quality::Draft => 1,
        Quality::Standard if rate < 88_000.0 => 2,
        Quality::High if rate < 88_000.0 => 4,
        Quality::High if rate < 176_000.0 => 2,
        _ => 1,
    }
}

/// What the celesta reads of the family's controls.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Settings {
    pub(super) hardness: f32,
    pub(super) position: f32,
    pub(super) decay: f32,
    pub(super) damping: f32,
    pub(super) body: f32,
    pub(super) release: f32,
    /// Levels of the action's knocks and of the pedal's, one as measured.
    pub(super) key_noise: f32,
    pub(super) pedal_noise: f32,
    /// Whether the celesta is the instrument being played, and so whose pedal it is.
    pub(super) playing: bool,
}

impl Settings {
    /// The controls on a plate with `damped` of its damper on it.
    fn hold(&self, damped: f32) -> Hold {
        // The felt is quicker than the control's time says, as it is measured to 60 dB.
        let felt = f64::from(decay_rate(self.release * 4.0 / 7.0));
        Hold {
            damper: f64::from(damped) * felt,
            decay: DECAY / f64::from(self.decay) * (1.0 + 6.0 * f64::from(self.damping)),
            body: (f64::from(self.body) / BOXES).max(1.0e-3),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Voice {
    rotors: Rotors,
    hammer: CoupledHammer,
    coupling: Coupling,
    pair: Pair,
    /// Hertz and loss of the modes after the pair, and how much of the damper each feels.
    hz: [f64; MODES],
    loss: [f64; MODES],
    share: [f64; MODES],
    /// Which row of [`PLATE`] each phasor is, for the picture; the box is none.
    motion: [Option<Motion>; MODES],
    modes: usize,
    /// Steps to the sample while the hammer is on its way, chosen as the note started, and now.
    steps: usize,
    now: usize,
    hold: Option<Hold>,
    pitch: f32,
    velocity: f32,
    /// Where along the plate the hammer struck.
    contact: f32,
    /// Samples the hammer has been on its way.
    struck: usize,
    /// Whether its key is down. A key whose plate another voice has taken over, or whose plate
    /// has died away, still has its release to be heard.
    held: bool,
    /// Whether it has the plate.
    sounding: bool,
    /// How much of the damper is on the plate, from none (0) to all of it (1).
    damped: f32,
    /// Being silenced: the next note on this plate starts from rest.
    closing: bool,
    pan: f32,
    pan_now: f32,
    last: f32,
    moving: f32,
    declick: Declick,
    mute: Mute,
}

impl Voice {
    /// Steps a second the phasors are turning at now.
    fn pace(&self, rate: f32) -> f64 {
        f64::from(rate) * self.now.max(1) as f64
    }

    /// Works out the pair under `hold` and puts it in the first two phasors, leaving where they
    /// are alone.
    fn couple(&mut self, hold: Hold, rate: f32) {
        let pace = self.pace(rate);
        let (mut pair, heard) = self.coupling.solve(hold);
        let phi = self.coupling.phi;
        for (i, b) in heard.into_iter().enumerate() {
            let c = by(pair.plate[i], phi);
            let (rotor, contact, scale) = stored(pair.z[i], c, b, phi.signum(), pace);
            self.rotors.set(i, rotor);
            self.hammer.modes[i] = contact;
            pair.scale[i] = scale;
        }
        self.pair = pair;
        self.hold = Some(hold);
    }

    /// Moves a plate that is ringing to `hold`: the poles change, and plate and air go on from
    /// the place and speed they have.
    fn tune(&mut self, hold: Hold, cents: f32, rate: f32) {
        if self.hold == Some(hold) {
            return;
        }
        let old = self.pair;
        let amplitude = [0, 1].map(|i| {
            let (re, im) = self.rotors.at(i);
            div((f64::from(re), f64::from(im)), old.scale[i])
        });
        let whole = |shape: [C; 2]| add(mul(shape[0], amplitude[0]), mul(shape[1], amplitude[1]));
        let (plate, air) = (whole(old.plate), whole(old.air));
        self.couple(hold, rate);
        let new = self.pair;
        let filled = div(air, new.air[0]);
        let ring = div(
            add(plate, mul(new.plate[1], filled)),
            add(new.plate[0], new.plate[1]),
        );
        for (i, a) in [ring, sub(ring, filled)].into_iter().enumerate() {
            let state = mul(a, new.scale[i]);
            self.rotors.place(i, state.0 as f32, state.1 as f32);
        }
        self.turn(cents, rate);
    }

    /// Sets every pole for `cents` of bend at the pace the phasors now turn.
    fn turn(&mut self, cents: f32, rate: f32) {
        let Some(hold) = self.hold else {
            return;
        };
        let bend = (f64::from(cents) / 1200.0).exp2();
        let pace = self.pace(rate) as f32;
        for i in 0..self.modes {
            let (hz, loss) = if i < 2 {
                (self.pair.z[i].1 / TAU, -self.pair.z[i].0)
            } else {
                let felt = hold.damper * self.share[i];
                (self.hz[i], self.loss[i] * hold.decay + felt)
            };
            let hz = (hz * bend) as f32;
            let (cosine, sine) = if hz >= rate * 0.49 {
                (0.0, 0.0)
            } else {
                pole(hz, loss as f32, pace)
            };
            self.rotors.turn(i, cosine, sine);
        }
    }

    /// Throws the hammer at the plate of `note`, which goes on ringing if it was.
    fn strike(&mut self, note: &Note, settings: &Settings, hardness: f32, rate: f32) -> f64 {
        let pitch = f64::from(note.pitch);
        let place = pitch.clamp(KEYS[0], KEYS[14]);
        let nearest = place.round() as u32;
        let own = |j: u32| f64::from(seeded(INSTRUMENT, 8 * nearest + j));
        let stroke = |j: u32| 2.0 * f64::from(seeded(note.seed, j)) - 1.0;

        // Where the hammer lands: along the plate as a share of it, and off its two centre
        // lines in metres. No plate hangs quite square over its hammer.
        let along = match note.touch {
            Some(at) => f64::from(touch_position(at)),
            None => 0.5 - f64::from((POSITION - settings.position).max(0.0)),
        };
        let nearer = line(place, &[(57.0, 1.2), (64.0, 0.3)]);
        let across = (nearer + 2.0 * own(0).powf(1.5) + 0.2 * stroke(0)).max(0.1) * 1.0e-3;
        let beside = 3.0e-3 * own(1);
        let middle = along >= 0.5;
        let beam = |n: usize, x: f64| f64::from(mode_shape(n, x as f32, false));

        let w = TAU * 440.0 * ((pitch - 69.0) / 12.0).exp2();
        let (i, t) = between::<15>(place, |i| KEYS[i]);
        let mass = PLATE_KG[i] + t * (PLATE_KG[i + 1] - PLATE_KG[i]);
        let phi = |motion: Motion, shape: f64| {
            let shape = match motion {
                Motion::Even(_) if middle => shape,
                Motion::Even(n) => shape * beam(n, along) / beam(n, 0.5),
                Motion::Odd(_) if middle => shape * beside,
                Motion::Odd(n) => shape * beside + 2.0 * beam(n, along),
                Motion::TwistTwo => shape * across * (TAU * (along - 0.5)).cos(),
                Motion::TwistOne => {
                    shape * across * (PI * ((along - 0.5).abs() + beside / 0.1)).sin()
                }
            };
            // A mode struck at its node still has a place to store.
            let shape = if shape.abs() < 1.0e-6 { 1.0e-6 } else { shape };
            shape / mass.sqrt()
        };

        let [_, shape, loss, gain] = row(0, place);
        let radius = 1.0e-3
            * line(
                place,
                &[
                    (48.0, 12.0),
                    (60.0, 10.5),
                    (72.0, 9.5),
                    (84.0, 8.0),
                    (96.0, 7.0),
                    (108.0, 6.0),
                ],
            );
        // The box: a mouth of `area` with `NECK` of air in it, tuned close to the plate.
        const AIR: f64 = 1.204;
        const NECK: f64 = 0.025;
        let area = PI * radius * radius;
        let air = AIR * area * NECK;
        let gap = line(place, &[(60.0, 0.014), (72.0, 0.010)]);
        let box_w = w * (55.0 * (own(2) + own(3) - 1.0) / 1200.0).exp2();
        let box_loss = 0.5 * box_w * (w / TAU * area / (343.0 * NECK) + 0.05);
        let slow = line(place, &[(50.0, 0.42), (60.0, 0.3)]);
        let phi_one = phi(Motion::Even(0), shape);
        self.coupling = Coupling {
            w,
            own: loss + slow * 1.5_f64.powf(2.0 * own(4) - 1.0),
            ring: 0.0,
            strength: w * AIR * area * gap * phi_one / air.sqrt(),
            box_pole: (-box_loss, box_w),
            phi: phi_one,
            plate_gain: gain / mass.sqrt(),
            air_gain: AIR * area / (TAU * air.sqrt()),
        };
        let built = Hold {
            damper: 0.0,
            decay: 1.0,
            body: 1.0,
        };
        self.coupling.ring = -self.coupling.solve(built).0.z[0].0;

        // The plate as the last blow left it, if it is ringing, on poles with the damper up.
        let hold = settings.hold(0.0);
        let steps = self.steps;
        self.now = steps;
        if self.sounding {
            self.hold = None;
            self.tune(hold, 0.0, rate);
        } else {
            self.couple(hold, rate);
        }

        let hammer = line(place, &[(48.0, 4.1), (72.0, 3.3), (108.0, 1.9)]) * 1.0e-3;
        let felt = curve(
            place,
            &[
                (48.0, 77.0),
                (60.0, 185.0),
                (72.0, 270.0),
                (84.0, 850.0),
                (96.0, 7_300.0),
                (108.0, 52_000.0),
            ],
        ) * 1.0e6;
        let harder = 4.0_f64.powf((f64::from(hardness) - HARDNESS) / HARDNESS);
        // The keyboard is levelled by its maker; what is left of the keys' differences is here.
        let level = -2.4 * (place.min(96.0) - 78.0) - 0.5 * (place - 96.0).max(0.0);
        let speed = 0.105
            * (2.75 * f64::from(note.velocity.clamp(0.0, 1.0))).exp()
            * 10.0_f64.powf(level / 240.0)
            * (1.0 + 0.03 * stroke(1));
        let blow = Blow {
            speed: speed as f32,
            mass: hammer as f32,
            stiffness: (felt * harder.clamp(0.25, 13.2)) as f32,
            exponent: 2.0,
            loss: 0.0,
            impedance: 0.0,
            period: 0.0,
            position: along as f32,
        };
        let contact = Contact {
            limit: 0.014,
            clear: 2.0e-6,
            steps: 0,
            law: Law::Square {
                seconds: 250.0e-6,
                weight: 0.69,
            },
        };
        self.motion = [None; MODES];
        self.motion[0] = Some(Motion::Even(0));
        self.modes = 2;
        let limit = (0.45 * f64::from(rate)).min(20_000.0);
        let pace = self.pace(rate);
        for (index, motion) in MOTIONS.into_iter().enumerate().skip(1) {
            let [ratio, shape, loss, gain] = row(index, place);
            let hz = ratio * w / TAU;
            if hz > limit || self.modes == MODES {
                continue;
            }
            let (at, w, phi) = (self.modes, TAU * hz, phi(motion, shape));
            let z = (-loss, w);
            let c = (0.0, -phi * phi / (2.0 * w));
            let heard = TRIM * cabinet(w) * gain / mass.sqrt() * phi / (2.0 * w);
            let b = mul(mul(z, z), (0.0, -heard));
            let (rotor, contact, _) = stored(z, c, b, phi.signum(), pace);
            self.rotors.set(at, rotor);
            self.hammer.modes[at] = contact;
            self.hz[at] = hz;
            self.loss[at] = loss;
            self.share[at] = match motion {
                Motion::TwistOne | Motion::TwistTwo => 0.5,
                _ => 1.0,
            };
            self.motion[at] = Some(motion);
            self.modes += 1;
        }
        self.rotors.set_len(self.modes);
        // It meets the plate where the plate is. Throwing empties the modes, so they are kept:
        // this plate's, and none a longer one left behind.
        let mut modes = [ContactMode::default(); MODES];
        modes[..self.modes].copy_from_slice(&self.hammer.modes[..self.modes]);
        let start = (0..self.modes)
            .map(|i| modes[i].reach * self.rotors.at(i).1)
            .sum();
        let pace = rate * steps as f32;
        self.hammer.throw(blow, contact, start, pace);
        self.hammer.modes[..MODES].copy_from_slice(&modes);
        self.struck = 0;
        self.contact = along as f32;
        speed
    }

    /// Adds the plate to `out`. The hammer leaves on its own sample, wherever that falls.
    fn ring(&mut self, out: &mut [f32], cents: f32, rate: f32) {
        let mut done = 0;
        while done < out.len() && self.hammer.is_striking() {
            let mut heard = 0.0;
            for _ in 0..self.steps {
                heard = 0.0;
                self.rotors
                    .ring_contact(&mut self.hammer, &mut heard, |_| 0.0);
            }
            out[done] += heard;
            done += 1;
            self.struck += 1;
            if !self.hammer.is_striking() {
                self.now = 1;
                self.turn(cents, rate);
            }
        }
        self.rotors.ring(&mut out[done..]);
    }

    /// Stops each mode that has died away while others ring. A box is empty long before its
    /// plate is still, and left to turn at denormal size it would cost several times as much.
    fn still_the_spent(&mut self) {
        for i in 0..self.modes {
            let (re, im) = self.rotors.at(i);
            if re.abs() + im.abs() < 1.0e-18 {
                self.rotors.place(i, 0.0, 0.0);
            }
        }
    }

    /// Gives the plate up without a sound: another voice has it, or it has stopped.
    fn part(&mut self) {
        self.sounding = false;
        self.closing = false;
        self.last = 0.0;
        self.moving = 0.0;
        self.hammer.rest();
        self.now = 1;
        self.rotors.rest();
    }
}

/// One knock on the case, half a sine long. What each key pushes differs, as its place along
/// the case does.
#[derive(Clone, Debug, Default)]
struct Pulse {
    point: Point,
    weight: [f32; CASE],
    /// Samples it has run, and how many it runs for.
    done: usize,
    length: usize,
}

/// The celesta: its plates, one to a voice, and the case they all stand in.
#[derive(Default)]
pub(super) struct Steel {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    pan_step: f32,
    case: Rotors,
    case_rings: bool,
    case_last: f32,
    case_declick: Declick,
    pulses: Vec<Pulse>,
    pedal_down: bool,
}

impl Steel {
    pub(super) fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.rotors.prepare(MODES);
                voice.hammer.prepare(MODES);
                voice
            })
            .collect();
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.case.prepare(CASE);
        for (index, (hz, seconds, level, turns)) in CASE_MODES.into_iter().enumerate() {
            let (cosine, sine) = pole(hz, decay_rate(seconds), rate);
            let level = (TRIM * level) as f32;
            let (listen_re, listen_im) = match turns {
                0 => (0.0, level),
                1 => (level, 0.0),
                2 => (0.0, -level),
                _ => (-level, 0.0),
            };
            let rotor = Rotor {
                cosine,
                sine,
                drive: 0.0,
                listen_re,
                listen_im,
            };
            self.case.set(index, rotor);
        }
        self.case.set_len(CASE);
        self.pulses = (0..PULSES)
            .map(|_| {
                let mut pulse = Pulse::default();
                pulse.point.prepare(CASE);
                pulse
            })
            .collect();
        self.reset();
    }

    pub(super) fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.part();
            voice.held = false;
            voice.damped = 0.0;
            voice.declick = Declick::default();
            voice.mute.open();
        }
        self.quiet_case();
        self.case_last = 0.0;
        self.case_declick = Declick::default();
        // A pedal left down is up again, and is not heard coming up.
        self.performance.pedal = 0.0;
        self.pedal_down = false;
    }

    fn quiet_case(&mut self) {
        for pulse in &mut self.pulses {
            pulse.length = 0;
        }
        self.case.rest();
        self.case_rings = false;
    }

    pub(super) fn configure(&mut self, settings: Settings) {
        self.settings = settings;
        self.retune();
    }

    /// Brings every ringing plate to where the controls, its key and the pedal now put it.
    fn retune(&mut self) {
        let (cents, rate) = (self.performance.bend * 100.0, self.rate);
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            voice.damped = if voice.held {
                0.0
            } else {
                self.performance.damping()
            };
            voice.tune(self.settings.hold(voice.damped), cents, rate);
        }
    }

    /// Gives up voice `index` to another instrument of the family, returning where its output
    /// was.
    pub(super) fn give_up(&mut self, index: usize) -> f32 {
        let Some(voice) = self.voices.get_mut(index) else {
            return 0.0;
        };
        let last = voice.last;
        voice.part();
        voice.held = false;
        last
    }

    /// Starts `note` on `voice`. `last` is where the output of another instrument of the family
    /// that had the voice was.
    pub(super) fn start(&mut self, index: usize, note: &Note, quality: Quality, last: f32) {
        if index >= self.voices.len() {
            return;
        }
        let (rate, settings) = (self.rate, self.settings);
        let ringing = self.voices.iter().position(|voice| {
            voice.sounding && !voice.closing && (voice.pitch - note.pitch).abs() < 0.01
        });
        if ringing != Some(index) {
            let voice = &mut self.voices[index];
            let last = last + voice.last;
            voice.part();
            voice.declick = Declick::from(last, rate);
            voice.pan_now = note.pan * self.performance.width;
            if let Some(from) = ringing
                && let Ok([new, old]) = self.voices.get_disjoint_mut([index, from])
            {
                // The plate goes over as it is; the voice it leaves has only its key.
                std::mem::swap(&mut new.rotors, &mut old.rotors);
                new.pair = old.pair;
                new.modes = old.modes;
                new.pan_now = old.pan_now;
                new.sounding = true;
                old.part();
            }
        }
        let voice = &mut self.voices[index];
        voice.steps = substeps(quality, rate);
        voice.pitch = note.pitch;
        voice.velocity = note.velocity;
        voice.pan = note.pan;
        voice.held = true;
        voice.damped = 0.0;
        voice.closing = false;
        voice.mute.open();
        let hardness = self.performance.hardness(settings.hardness);
        let speed = voice.strike(note, &settings, hardness, rate);
        voice.sounding = true;
        voice.turn(self.performance.bend * 100.0, rate);
        let area = (STROKE * (speed + STILL)) as f32 * settings.key_noise;
        self.knock(Some(note.pitch), area);
    }

    pub(super) fn stop(&mut self, index: usize) {
        let Some(voice) = self.voices.get_mut(index).filter(|voice| voice.held) else {
            return;
        };
        voice.held = false;
        let pitch = voice.pitch;
        self.retune();
        self.knock(Some(pitch), RELEASE * self.settings.key_noise);
    }

    pub(super) fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.closing = true;
            voice.mute.close(rate);
        }
    }

    pub(super) fn hush(&mut self) {
        self.case_declick = Declick::from(self.case_last, self.rate);
        self.quiet_case();
    }

    /// `heard` is whether the pedal was moved by a foot, and so knocks.
    pub(super) fn perform(&mut self, performance: &Performance, heard: bool) {
        let bent = performance.bend != self.performance.bend;
        let pedalled = performance.lift() != self.performance.lift();
        self.performance = *performance;
        if bent {
            let (cents, rate) = (performance.bend * 100.0, self.rate);
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.turn(cents, rate);
            }
        }
        if pedalled {
            self.retune();
        }
        let down = performance.damping() < 0.5;
        if down != self.pedal_down {
            self.pedal_down = down;
            if heard && self.settings.playing {
                let area = if down { LIFTING } else { LANDING };
                self.knock(None, area * self.settings.pedal_noise);
            }
        }
    }

    /// Knocks the case with `area` where the key at `pitch` stands, or all along it.
    fn knock(&mut self, pitch: Option<f32>, area: f32) {
        if area <= 0.0 {
            return;
        }
        let running = |pulse: &Pulse| pulse.done < pulse.length;
        // What starts on one sample is one knock, however many keys it takes.
        let joined = (self.pulses.iter()).position(|pulse| running(pulse) && pulse.done == 0);
        let free = || self.pulses.iter().position(|pulse| !running(pulse));
        let newest = || (0..self.pulses.len()).min_by_key(|i| self.pulses[*i].done);
        let fresh = joined.is_none();
        let slot = joined.or_else(free);
        let fresh = fresh && slot.is_some();
        let Some(slot) = slot.or_else(newest) else {
            return;
        };
        let pulse = &mut self.pulses[slot];
        if fresh {
            pulse.weight = [0.0; CASE];
            pulse.done = 0;
            pulse.length = (PULSE * self.rate).round().max(1.0) as usize;
        }
        let key = pitch.map(|pitch| pitch.round().clamp(0.0, 127.0) as u32);
        pulse.point.clear();
        for (j, weight) in pulse.weight.iter_mut().enumerate() {
            let place = key.map_or(1.0, |key| {
                let v = 2.0 * seeded(INSTRUMENT, 1024 + 8 * key + j as u32) - 1.0;
                v + 0.5_f32.copysign(v)
            });
            *weight += area * place;
            pulse.point.set(j, *weight, CASE_MODES[j].0);
        }
        self.case_rings = true;
    }

    /// Adds the knocks to `mid`: the case is before the player, wherever the key is.
    fn render_case(&mut self, mid: &mut [f32]) {
        let mut heard = [0.0_f32; TICK];
        let heard = &mut heard[..mid.len()];
        let mut done = 0;
        while done < heard.len() && self.pulses.iter().any(|pulse| pulse.done < pulse.length) {
            for pulse in &mut self.pulses {
                if pulse.done < pulse.length {
                    let turn = std::f32::consts::PI / pulse.length as f32;
                    let push = 0.5 * turn * (turn * (pulse.done as f32 + 0.5)).sin();
                    self.case.knock(&pulse.point, push);
                    pulse.done += 1;
                }
            }
            self.case.ring(&mut heard[done..=done]);
            done += 1;
        }
        self.case.ring(&mut heard[done..]);
        for (to, sample) in mid.iter_mut().zip(heard) {
            self.case_last = *sample + self.case_declick.next();
            *to += self.case_last;
        }
    }

    pub(super) fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let (cents, rate) = (self.performance.bend * 100.0, self.rate);
        let width = self.performance.width;
        if tick {
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                // A soft hammer may need several samples to move anything at all.
                if !voice.hammer.is_striking() {
                    voice.moving = voice.rotors.settle(FLOOR);
                    voice.still_the_spent();
                }
                if voice.mute.is_closed() || !voice.hammer.is_striking() && voice.moving == 0.0 {
                    voice.part();
                }
            }
            if self.case_rings {
                let still = self.case.settle(FLOOR) == 0.0
                    && self.pulses.iter().all(|pulse| pulse.done >= pulse.length);
                if still {
                    self.quiet_case();
                }
            }
        }
        let mut plate = [0.0_f32; TICK];
        let plate = &mut plate[..mid.len()];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            plate.fill(0.0);
            voice.ring(plate, cents, rate);
            let target = voice.pan * width;
            for ((sample, to_mid), to_side) in plate.iter().zip(mid.iter_mut()).zip(&mut *side) {
                let heard = sample * voice.mute.next() + voice.declick.next();
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.last = heard;
                *to_mid += heard;
                *to_side += heard * voice.pan_now;
            }
        }
        if self.case_rings || self.case_last != 0.0 {
            self.render_case(mid);
        }
    }

    /// Whether voice `index` is the celesta's: it has a plate, or a key still down.
    pub(super) fn owns(&self, index: usize) -> bool {
        self.voices
            .get(index)
            .is_some_and(|voice| voice.sounding || voice.held)
    }

    pub(super) fn level(&self, index: usize) -> f32 {
        let Some(voice) = self.voices.get(index) else {
            return 0.0;
        };
        if voice.sounding && voice.hammer.is_striking() {
            voice.moving.max(voice.velocity).clamp(1.0e-6, 1.0)
        } else if voice.sounding {
            voice.moving.clamp(1.0e-6, 1.0)
        } else if voice.held {
            1.0e-6
        } else {
            0.0
        }
    }

    pub(super) fn is_held(&self, index: usize) -> bool {
        self.voices
            .get(index)
            .is_some_and(|voice| voice.held || voice.sounding && voice.damped < 0.5)
    }

    pub(super) fn observe(&self, index: usize, picture: &mut MotionVoice) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        picture.level = self.level(index);
        picture.contact = voice.contact;
        picture.excitation = f32::from(u8::from(voice.hammer.is_striking()));
        picture.partials.fill(0.0);
        let mut bends = [0.0_f32; 5];
        for (at, motion) in voice.motion.iter().enumerate().take(voice.modes) {
            let shape = match motion {
                Some(Motion::Even(n) | Motion::Odd(n)) if *n < bends.len() => *n,
                _ => continue,
            };
            let reach = voice.hammer.modes[at].reach * DISPLAY;
            let (re, im) = voice.rotors.at(at);
            bends[shape] = reach * im;
            if let Some(partial) = picture.partials.get_mut(shape) {
                *partial = reach.abs() * re.hypot(im);
            }
        }
        let last = (picture.points.len() - 1) as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / last;
            *point = (bends.iter().enumerate())
                .map(|(n, bend)| bend * mode_shape(n, x, false))
                .sum();
        }
        let shown = picture.modes.len();
        picture.modes.copy_from_slice(&picture.partials[..shown]);
        let seconds = voice.struck as f32 / self.rate;
        blow_scope(seconds, voice.velocity, &mut picture.scope);
    }
}

#[cfg(test)]
mod tests;
