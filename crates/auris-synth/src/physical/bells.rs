//! Bells: a cast bell, a tubular chime, a handbell, a singing bowl, crotales and a
//! tuned gong.
//!
//! A bell's partials are not a harmonic series, and which ones it has is the whole of its
//! character. A founder tunes a church bell's lowest five by turning metal off the inside: the
//! hum an octave below the note, the prime on it, the tierce a minor third up — the interval
//! that makes a bell sound like a bell — the quint and the nominal an octave above. A tubular
//! chime has no partial at the note it is heard to play at all: its fourth, fifth and sixth lie
//! close to two, three and four times a pitch the ear supplies.
//!
//! Nothing cast is perfectly round. Each of a bell's modes is really two, with the same shape
//! turned through half a lobe and a frequency a fraction of a hertz apart, and where the
//! clapper lands decides how much of each it rouses. The two beat, and that slow rise and fall
//! in every partial, each at its own rate, is the *warble* — and here, since the two halves of
//! a pair radiate from different parts of the rim, it is also where the bell's width comes from.

use std::borrow::Cow;
use std::f32::consts::{FRAC_PI_4, TAU};

use auris_core::motion::MotionVoice;
use auris_core::{ParamDescriptor, ParamUnit};

use super::bars::{Impact, contact_spectrum};
use super::body::seeded;
use super::rotors::{Rotor, Rotors, decay_rate, pole};
use super::{Declick, Engine, Mute, Note, Performance, Quality, TICK, hertz};
use crate::ParamBank;

const P_HARDNESS: u32 = 0;
const P_POSITION: u32 = 1;
const P_DECAY: u32 = 2;
const P_DAMPING: u32 = 3;
const P_WARBLE: u32 = 4;
const P_RELEASE: u32 = 5;
const P_BELL: u32 = 6;
const P_TECHNIQUE: u32 = 7;

const TECHNIQUES: &[Cow<'static, str>] = &[Cow::Borrowed("Struck"), Cow::Borrowed("Rubbed")];

/// Most partials of one bell; each is a pair.
const PARTIALS: usize = 12;
const FLOOR: f32 = 1.0e-6;
const DISPLAY: f32 = 0.05;
const REFERENCE_HZ: f32 = 261.63;
/// The decay control's default, in seconds.
const DECAY: f32 = 8.0;
/// How far to either side the two halves of a pair are heard, at unit width.
const SPREAD: f32 = 0.45;

/// One partial: its frequency over the strike note's, how strongly a blow rouses it, how long
/// it rings relative to the bell's decay time, and how many lobes it has around the rim.
type Partial = (f32, f32, f32, u8);

/// What is struck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Bell {
    /// A cast bell with a minor-third tierce: a church bell, a carillon.
    #[default]
    Cast,
    /// A hung tube, struck at its top.
    Tubular,
    /// A small bell rung by hand: a long-lived fundamental and a bright rim attack.
    Hand,
    /// A bowl struck on its rim, whose pairs beat slowly and for a long time.
    Bowl,
    /// Crotales: thick little bronze discs held at the middle, tuned from C6 to C8.
    Crotale,
    /// A hanging gong with a boss, tuned to a note and struck there with a soft beater.
    Gong,
}

const BELLS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Cast bell"),
    Cow::Borrowed("Tubular bell"),
    Cow::Borrowed("Handbell"),
    Cow::Borrowed("Singing bowl"),
    Cow::Borrowed("Crotales"),
    Cow::Borrowed("Tuned gong"),
];

/// The lowest three modes of a two-octave set of crotales, C6 to C8, in hertz (Deutsch, Ramirez
/// and Moore, JASA 116, 2004). Two printed values that break the trend by an octave or more are
/// corrected: 2708.5 for A6 and 1668.5 for B6. Only the ratios are used; the set itself is tuned
/// 9 to 33 cents sharp.
const CROTALES: [[f32; 3]; 25] = [
    [1055.5, 2117.5, 3667.5],
    [1117.0, 2230.0, 3849.5],
    [1184.0, 2348.0, 4049.5],
    [1259.0, 2483.0, 4270.0],
    [1333.5, 2621.0, 4502.5],
    [1411.5, 2754.5, 4731.5],
    [1495.5, 2879.0, 4927.0],
    [1585.5, 3021.5, 5166.5],
    [1682.0, 3145.5, 5361.0],
    [1784.5, 3357.5, 5708.5],
    [1889.5, 3548.5, 6033.5],
    [1998.0, 3743.0, 6340.0],
    [2113.5, 4043.5, 6328.5],
    [2237.5, 4214.5, 6717.0],
    [2361.0, 4343.0, 7082.5],
    [2521.5, 4640.0, 7554.5],
    [2682.0, 4777.5, 8035.5],
    [2832.5, 5072.0, 8492.0],
    [3004.0, 5400.0, 9011.5],
    [3187.5, 5609.0, 9519.0],
    [3383.0, 6106.0, 10112.5],
    [3584.5, 6432.0, 10792.0],
    [3801.0, 6788.0, 11224.0],
    [4021.0, 7144.0, 11664.0],
    [4241.0, 7380.0, 11992.0],
];

/// A disc's modes at `pitch`. Each rings as long as its own frequency lets it, by a law fitted
/// to the University of Iowa's crotales, and not as the register of the note says.
fn crotale(pitch: f32) -> [Partial; 5] {
    let key = (pitch - 84.0).clamp(0.0, 24.0);
    let (low, t) = ((key as usize).min(23), key - (key as usize).min(23) as f32);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let mode = |n: usize| {
        let over = |row: &[f32; 3]| row[n] / row[0];
        mix(over(&CROTALES[low]), over(&CROTALES[low + 1]), t)
    };
    // Another maker's C6; the two upper octaves of these two modes are a guess.
    let upper = |c6: f32, c7: f32, c8: f32| {
        if key < 12.0 {
            mix(c6, c7, key / 12.0)
        } else {
            mix(c7, c8, key / 12.0 - 1.0)
        }
    };
    // A disc this thin radiates poorly below 3.5 kHz, where the lowest modes of C6 lie.
    let strong = |c6: f32, c8: f32| mix(c6, c8, key / 24.0);
    let hz = hertz(pitch);
    [
        (1.0, strong(0.3, 0.7), 2),
        (mode(1), strong(0.8, 1.0), 3),
        (mode(2), strong(1.4, 1.3), 4),
        (upper(5.71, 4.6, 4.1), strong(2.2, 0.9), 5),
        (upper(7.99, 6.2, 5.4), strong(2.6, 0.6), 6),
    ]
    .map(|(ratio, strength, lobes)| {
        let decibels_per_second = (23.2 * (hz * ratio / 4_000.0).powf(1.49)).max(4.0);
        (
            ratio,
            strength,
            relative_decay(60.0 / decibels_per_second, hz),
            lobes,
        )
    })
}

/// Which of a gong's partials is its octave.
const GONG_OCTAVE: usize = 2;

/// A gong's modes at `pitch`, as loud as a full stroke makes them. Ratios, decays and the
/// octave are those of the University of Iowa's four Thai gongs. The upper four stand for the
/// many modes a real one has there, as loud as its brightness over the first second asks.
///
/// The octave is not a mode. It is the square of the fundamental's own motion, so it dies twice
/// as fast, stands at exactly twice the frequency, and grows two decibels for each of the
/// fundamental's: `start` sees to the last.
fn gong(pitch: f32) -> [Partial; PARTIALS] {
    const DECIBELS: [(f32, f32, u8); PARTIALS] = [
        (1.0, 0.0, 0),
        (1.6, -20.0, 2),
        (2.0, -6.0, 0),
        (2.03, -26.0, 3),
        (2.09, -22.0, 3),
        (2.34, -20.0, 4),
        (2.45, -22.0, 4),
        (2.6, -24.0, 5),
        (3.3, -7.0, 5),
        (5.2, -7.0, 6),
        (8.6, -8.0, 7),
        (14.0, -12.0, 8),
    ];
    let hz = hertz(pitch);
    let fundamental = (10.5 * (hz / 266.0).powf(-1.28)).min(30.0);
    let mut number = 0;
    DECIBELS.map(|(ratio, level, lobes)| {
        let seconds = match number {
            0 => fundamental,
            GONG_OCTAVE => fundamental * 0.5,
            _ => 3.6 * (hz * ratio / 1_000.0).powf(-0.72),
        };
        number += 1;
        let strength = 10.0_f32.powf(level / 20.0);
        (ratio, strength, relative_decay(seconds, hz), lobes)
    })
}

/// How a gong's soft beater colours a partial at `hz` that the table holds as a full stroke of
/// medium hardness makes it: `full` is that stroke's contact and `seconds` this one's. A felt
/// ball's push is a bell curve, and so is its spectrum: next to nothing changes up to 2 kHz, and
/// 4 kHz grows 12 dB more than the note from *mezzo forte* to *fortissimo*, as recorded. The
/// nulls of [`contact_spectrum`] would at this length land on the fundamental of an ordinary
/// soft note and take it out.
fn gong_beater(hz: f32, seconds: f32, full: f32) -> f32 {
    (0.016_5 * hz * hz * (full * full - seconds * seconds)).exp()
}

/// The decay that makes a partial of a bell tuned to `hz` ring for `seconds` when the decay
/// control stands at its default, undoing the register law of [`Bells::set_rates`].
fn relative_decay(seconds: f32, hz: f32) -> f32 {
    seconds / (DECAY * (REFERENCE_HZ / hz).powf(0.8))
}

impl Bell {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Cast,
            1 => Self::Tubular,
            2 => Self::Hand,
            3 => Self::Bowl,
            4 => Self::Crotale,
            _ => Self::Gong,
        }
    }

    /// Whether it hangs or stands with nothing to damp it: a key coming up changes nothing, and
    /// a second stroke adds to what still rings.
    fn rings_on(self) -> bool {
        matches!(self, Self::Crotale | Self::Gong)
    }

    fn partials(self) -> &'static [Partial] {
        match self {
            // Hum, prime, tierce, quint, nominal, and the upper partials of a tuned bell.
            Self::Cast => &[
                // The hum outlasts the prime. Keep the keyboard tuning of the
                // low modes, but use the relative decay and upper rim spacing
                // of the retuned fifth at Lyminge (Bill Hibbert's recording).
                (0.5, 0.57, 4.0, 2),
                (1.0, 0.82, 2.7, 2),
                (1.2, 0.69, 2.0, 3),
                (1.5, 0.28, 0.85, 3),
                (2.0, 1.32, 0.67, 4),
                (2.462, 0.3, 0.43, 4),
                (2.555, 0.42, 0.36, 5),
                (3.004, 0.92, 0.99, 5),
                (4.163, 0.57, 0.75, 6),
                (5.455, 0.44, 0.61, 7),
                (6.796, 0.3, 0.35, 8),
                (8.215, 0.19, 0.18, 9),
            ],
            // The lower tube follows VSCO 2 CE's C4. Its upper bending
            // modes fall progressively below the ideal slender rod series.
            Self::Tubular => &[
                (0.224, 0.025, 1.8, 1),
                (0.617, 0.055, 1.7, 1),
                (1.225, 0.15, 1.6, 1),
                (2.006, 0.82, 2.4, 1),
                (2.966, 1.25, 2.7, 1),
                (4.088, 1.05, 1.42, 1),
                (5.359, 1.02, 0.8, 1),
                (6.762, 1.17, 0.46, 1),
                (8.287, 1.61, 0.33, 1),
                (9.914, 1.59, 0.23, 1),
                (11.633, 1.41, 0.14, 1),
                (13.439, 0.91, 0.09, 1),
            ],
            Self::Hand => &[
                (1.0, 0.1, 5.0, 2),
                (3.2, 1.05, 2.1, 3),
                (4.739, 0.45, 1.92, 4),
                (5.21, 0.2, 1.32, 4),
                (6.98, 1.08, 0.43, 5),
            ],
            // Struck bowl near C5 (Freesound 2166): the first overtone
            // is prominent at impact, but the fundamental outlasts it.
            Self::Bowl => &[
                (1.0, 0.8, 6.1, 2),
                (2.685, 1.56, 2.9, 3),
                (4.99, 0.32, 1.28, 4),
                (7.84, 0.35, 0.56, 5),
                (11.2, 0.27, 0.32, 6),
                (15.1, 0.18, 0.2, 7),
            ],
            // C6; [`crotale`] has the rest of the set.
            Self::Crotale => &[
                (1.0, 0.3, 5.7, 2),
                (2.006, 0.8, 2.6, 3),
                (3.475, 1.4, 1.12, 4),
                (5.71, 2.2, 0.53, 5),
                (7.99, 2.6, 0.32, 6),
            ],
            // C4, the three that carry the note; [`gong`] has them all at every pitch.
            Self::Gong => &[(1.0, 1.0, 1.3, 0), (1.6, 0.1, 0.8, 2), (2.0, 0.5, 0.65, 0)],
        }
    }

    // Interpolate measured registers in semitones. Clamp outside the
    // recordings so that the modes stay ordered even at keyboard extremes.
    fn modes(self, pitch: f32, out: &mut [Partial; PARTIALS]) -> usize {
        if self == Self::Crotale {
            let modes = crotale(pitch);
            out[..modes.len()].copy_from_slice(&modes);
            return modes.len();
        }
        if self == Self::Gong {
            *out = gong(pitch);
            return out.len();
        }
        let reference = self.partials();
        out[..reference.len()].copy_from_slice(reference);
        let (mix, endpoint): (f32, &[(f32, f32, f32)]) = match self {
            // VSCO 2 CE tubular bells, C5 (velocity layer 4).
            Self::Tubular => (
                (pitch - 60.0) / 12.0,
                &[
                    (0.224, 0.02, 2.8),
                    (0.636, 0.05, 2.6),
                    (1.234, 0.32, 5.0),
                    (2.008, 1.15, 1.5),
                    (2.937, 0.36, 0.94),
                    (3.997, 0.84, 0.64),
                    (5.167, 1.17, 0.33),
                    (6.426, 0.35, 0.19),
                    (7.82, 0.16, 0.13),
                    (9.31, 0.11, 0.1),
                    (10.9, 0.075, 0.08),
                    (12.6, 0.04, 0.06),
                ],
            ),
            // InspectorJ's single handbell strikes, low C to A.
            Self::Hand => (
                (pitch - 84.0) / 9.0,
                &[
                    (1.0, 1.0, 6.2),
                    (2.556, 0.42, 3.1),
                    (3.598, 0.94, 0.55),
                    (3.875, 1.43, 1.1),
                    (5.2, 0.08, 0.15),
                ],
            ),
            // Interpolate away from C5 in both directions: the lower
            // bowl (Freesound 421829) has more widely spaced rim modes.
            Self::Bowl if pitch < 72.0 => (
                (72.0 - pitch) / 11.0,
                &[
                    (1.0, 1.0, 5.6),
                    (2.823, 1.08, 3.24),
                    (5.33, 0.53, 0.88),
                    (8.42, 0.36, 0.39),
                    (12.0, 0.89, 0.26),
                    (16.04, 1.32, 0.2),
                ],
            ),
            // In the 8 cm bowl (Freesound 193022) the fundamental
            // dominates even at impact.
            Self::Bowl => (
                (pitch - 72.0) / 11.0,
                &[
                    (1.0, 0.92, 3.9),
                    (2.666, 0.31, 1.78),
                    (4.84, 0.19, 0.56),
                    (7.44, 0.56, 0.41),
                    (10.4, 0.44, 0.22),
                    (14.0, 0.13, 0.15),
                ],
            ),
            Self::Cast | Self::Crotale | Self::Gong => return reference.len(),
        };
        debug_assert_eq!(reference.len(), endpoint.len());
        let t = mix.clamp(0.0, 1.0);
        for ((ratio, strength, decay, _), &(r, s, d)) in out.iter_mut().zip(endpoint) {
            *ratio += (r - *ratio) * t;
            *strength += (s - *strength) * t;
            *decay += (d - *decay) * t;
        }
        // Below the small recorded handbells, keep a clear pitch when
        // the upper rim resonance moves into the middle register.
        if self == Self::Hand {
            out[0].1 += 0.6 * ((84.0 - pitch) / 18.0).clamp(0.0, 1.0);
        }
        reference.len()
    }

    /// How far apart the two halves of each pair are tuned, as a fraction of their frequency,
    /// with the warble control at one.
    fn split(self) -> f32 {
        match self {
            Self::Cast => 2.4e-3,
            Self::Tubular => 8.0e-4,
            Self::Hand => 1.2e-3,
            Self::Bowl => 2.6e-3,
            // Their pairs are a number of hertz apart, whatever the mode: see `start`.
            Self::Crotale | Self::Gong => 0.0,
        }
    }

    /// Length of the clapper's contact at middle C and medium hardness, in seconds.
    fn contact(self) -> f32 {
        match self {
            Self::Cast => 0.000_35,
            Self::Tubular => 0.000_135,
            Self::Hand => 0.000_18,
            Self::Bowl => 0.000_17,
            Self::Crotale => 0.000_24,
            Self::Gong => 0.002_5,
        }
    }
}

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::percent(P_HARDNESS, "hardness", "Beater hardness", 0.5),
        ParamDescriptor::new(
            P_POSITION,
            "position",
            "Excitation Position",
            0.05,
            0.45,
            0.3,
        )
        .with_unit(ParamUnit::Percent),
        ParamDescriptor::new(P_DECAY, "decay", "Resonance Decay", 0.1, 30.0, DECAY)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", 0.0),
        ParamDescriptor::percent(P_WARBLE, "warble", "Warble", 0.5),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.01, 6.0, 1.8)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::new(P_BELL, "bell", "Bell", 0.0, 5.0, 0.0).with_choices(BELLS),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 1.0, 0.0)
            .with_choices(TECHNIQUES),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    hardness: f32,
    position: f32,
    decay: f32,
    damping: f32,
    warble: f32,
    release: f32,
    bell: Bell,
    rubbed: bool,
}

#[derive(Clone, Debug, Default)]
struct Voice {
    bell: Bell,
    /// The two halves of every pair, each heard on its own side.
    halves: [Rotors; 2],
    hz: [[f32; PARTIALS]; 2],
    nepers: [f32; PARTIALS],
    partials: usize,
    modes: [Partial; PARTIALS],
    /// Orientation of each pair relative to the rim shown in the scope.
    axes: [f32; PARTIALS],
    highest_ratio: f32,
    pitch: f32,
    contact: f32,
    sounding: bool,
    held: bool,
    /// How much of a hand or a damper is on the bell, from none (0) to all of it (1). Tubular
    /// chimes have a damper pedal, which leaves a released chime between the two.
    damped: f32,
    touching: usize,
    /// How long the clapper stayed on the bell, in seconds, and how hard it came down.
    blow: (f32, f32),
    pan: f32,
    pan_now: f32,
    declick: Declick,
    mute: Mute,
    last: f32,
    moving: f32,
    loudest: f32,
    /// Metallic clapper or beater impact transient at the onset of the strike.
    impact: Impact,
    /// Continuous wooden-wand rim rubbing state (Rayleigh stick-slip friction excitation).
    rubbed: bool,
    rub_angle: f32,
    rub_step: f32,
    rub_pressure: f32,
    rub_target: f32,
}

impl Voice {
    fn retune(&mut self, cents: f32, rate: f32) {
        let factor = (cents / 1200.0).exp2();
        for (half, rotors) in self.halves.iter_mut().enumerate() {
            for index in 0..self.partials {
                let hz = self.hz[half][index] * factor;
                if hz >= rate * 0.49 || hz <= 0.0 {
                    rotors.turn(index, 0.0, 0.0);
                    continue;
                }
                let (cosine, sine) = pole(hz, self.nepers[index], rate);
                rotors.turn(index, cosine, sine);
            }
        }
    }
}

/// The bells.
pub(super) struct Bells {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    pan_step: f32,
}

impl Bells {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            pan_step: 1.0,
        }
    }

    fn set_rates(&mut self, index: usize) {
        let settings = self.settings;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let table = &voice.modes[..voice.partials];
        let strike = hertz(voice.pitch);
        // A bell twice the size rings an octave lower and nearly twice as long.
        let seconds = (settings.decay * (REFERENCE_HZ / strike).powf(0.8)).clamp(0.05, 60.0);
        let highest = voice.highest_ratio;
        for (slot, partial) in voice.nepers.iter_mut().zip(table) {
            let mut nepers = decay_rate(seconds * partial.2)
                * (1.0 + 6.0 * settings.damping * partial.0 / highest);
            nepers += voice.damped * decay_rate(settings.release);
            *slot = nepers;
        }
    }
}

impl Bells {
    /// Lays the damper on a released bell, or lifts it, as the damper pedal now stands: the
    /// pedal of a set of tubular chimes, which holds every damper off while it is down.
    fn settle_damper(&mut self, index: usize) {
        let damping = self.performance.damping();
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let target = if voice.held || voice.bell.rings_on() {
            0.0
        } else {
            damping
        };
        if (target - voice.damped).abs() > 1.0e-6 {
            voice.damped = target;
            self.set_rates(index);
            let (cents, rate) = (self.performance.bend * 100.0, self.rate);
            self.voices[index].retune(cents, rate);
        }
    }
}

impl Engine for Bells {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                for half in &mut voice.halves {
                    half.prepare(PARTIALS);
                }
                voice
            })
            .collect();
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            for half in &mut voice.halves {
                half.clear();
            }
            voice.sounding = false;
            voice.held = false;
            voice.declick = Declick::default();
            voice.mute.open();
            voice.last = 0.0;
            voice.impact.reset();
            voice.rubbed = false;
            voice.rub_pressure = 0.0;
        }
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            hardness: params.at(P_HARDNESS),
            position: params.at(P_POSITION),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            warble: params.at(P_WARBLE),
            release: params.at(P_RELEASE),
            bell: Bell::from_value(params.at(P_BELL)),
            rubbed: params.at(P_TECHNIQUE) >= 0.5,
        };
        let (cents, rate) = (self.performance.bend * 100.0, self.rate);
        for index in 0..self.voices.len() {
            if self.voices[index].sounding {
                self.set_rates(index);
                self.voices[index].retune(cents, rate);
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (rate, settings) = (self.rate, self.settings);
        let bell = settings.bell;
        let pitch = note.pitch;
        let contact_absorb = decay_rate(0.45) * (0.4 + 0.6 * note.velocity);
        let shrink = (-contact_absorb / rate).exp();
        for other in 0..self.voices.len() {
            if other != index
                && self.voices[other].sounding
                && !self.voices[other].rubbed
                && !(bell.rings_on() && self.voices[other].bell == bell)
                && (self.voices[other].pitch - pitch).abs() < 0.5
            {
                let v = &mut self.voices[other];
                for nepers in v.nepers.iter_mut().take(v.partials) {
                    *nepers += contact_absorb;
                }
                for half in &mut v.halves {
                    half.shrink(shrink);
                }
            }
        }
        let strike = hertz(pitch);
        let contact = note.touch.unwrap_or(settings.position).clamp(0.0, 1.0);
        // A harder clapper and a harder blow both shorten the contact; a bigger bell holds
        // its clapper longer.
        let hardness = self.performance.hardness(settings.hardness);
        // On a bell or bowl, let a firm blow excite the upper rim modes before
        // the first null of the contact spectrum. Keep soft strokes rounded.
        let velocity_exponent = match bell {
            Bell::Cast => -0.60,
            Bell::Bowl => -0.48,
            Bell::Gong => -0.6,
            _ => -0.2,
        };
        // The smallest crotales are lighter than any of the other bells.
        let lightest = if bell == Bell::Crotale { 0.04 } else { 0.2 };
        let size = (REFERENCE_HZ / strike).clamp(lightest, 5.0).sqrt();
        let seconds = bell.contact()
            * 6.0_f32.powf(0.5 - hardness)
            * note.velocity.max(0.05).powf(velocity_exponent)
            * size;
        // Match the reference phrase level for each modal spectrum.
        let amplitude = match bell {
            Bell::Cast => note.velocity * 0.645,
            Bell::Hand => note.velocity * 0.47,
            Bell::Tubular => note.velocity * 0.425,
            Bell::Bowl => note.velocity * 0.268,
            Bell::Crotale => 10.0_f32.powf(-1.3 * (1.0 - note.velocity)) * 1.04,
            Bell::Gong => note.velocity.powf(1.6) * 1.113,
        };
        let limit = rate * 0.45;
        let budget = if quality == Quality::Draft {
            6
        } else {
            PARTIALS
        };
        let split = bell.split() * settings.warble;
        // A soft mallet spreads the force over more of the rim, exciting
        // fewer of the short-wavelength modes than a hard, concentrated hit.
        let rim_drive = if bell == Bell::Bowl {
            (hardness - 0.3 + 1.5 * (note.velocity - 0.8)).clamp(-0.75, 1.0)
        } else {
            0.0
        };
        let width = self.performance.width;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.declick = if note.stolen {
            Declick::from(voice.last, rate)
        } else {
            Declick::default()
        };
        for half in &mut voice.halves {
            half.clear();
        }
        voice.impact.reset();
        let (impact_level, low_hz, high_hz, decay_s) = match bell {
            Bell::Cast => (
                amplitude * (0.08 + 0.18 * hardness),
                2_200.0,
                7_500.0 + 4_000.0 * hardness,
                0.012 - 0.005 * hardness,
            ),
            Bell::Tubular => (
                amplitude * (0.20 + 0.35 * hardness),
                2_000.0,
                8_000.0 + 4_500.0 * hardness,
                0.016 - 0.006 * hardness,
            ),
            Bell::Hand => (
                amplitude * (0.12 + 0.22 * hardness),
                3_000.0,
                8_500.0 + 4_000.0 * hardness,
                0.009 - 0.003 * hardness,
            ),
            Bell::Bowl => (
                amplitude * (0.10 + 0.16 * hardness),
                700.0,
                2_800.0 + 2_200.0 * hardness,
                0.014 - 0.005 * hardness,
            ),
            Bell::Crotale => (amplitude * 0.12, 5_000.0, 12_000.0, 0.003),
            // The felt's own noise lives around 3 kHz, and opens with the stroke as the partials do.
            Bell::Gong => (
                amplitude * 0.05 * gong_beater(3_000.0, seconds, bell.contact() * size),
                400.0,
                2_000.0,
                0.012,
            ),
        };
        voice
            .impact
            .trigger(note.seed, impact_level, low_hz, high_hz, decay_s, rate);
        let rubbed = settings.rubbed;
        if rubbed {
            voice.impact.reset();
        }
        voice.rubbed = rubbed;
        voice.rub_angle = TAU * contact;
        // Larger bowls take longer for the wooden mallet to circle the rim (~1.4 to 2.5 Hz).
        let orbit_hz = 1.9 * (strike / REFERENCE_HZ).clamp(0.4, 2.5).powf(0.25);
        voice.rub_step = TAU * orbit_hz / rate;
        voice.rub_pressure = 0.0;
        voice.rub_target = amplitude * (2.30 + 0.70 * hardness);
        voice.mute.open();
        voice.bell = bell;
        let count = bell.modes(pitch, &mut voice.modes);
        let table = &voice.modes[..count];
        voice.highest_ratio = table[count - 1].0;
        voice.pitch = pitch;
        voice.contact = contact;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.held = true;
        voice.damped = 0.0;
        voice.sounding = true;
        voice.touching = (seconds * rate) as usize;
        voice.blow = (seconds, amplitude);
        voice.partials = table.len().min(budget);
        voice.hz = [[0.0; PARTIALS]; 2];
        for (number, partial) in table.iter().enumerate().take(voice.partials) {
            let (ratio, strength, _, lobes) = *partial;
            let centre = strike * ratio;
            if centre >= limit {
                voice.partials = number;
                break;
            }
            // Every casting is out of round in its own way, the same way every time.
            let apart = if bell == Bell::Bowl && number < 2 {
                // Near C5 the first overtone beats at about 1.4 Hz,
                // much like the smaller bowl's fundamental. A constant
                // fractional split would make its higher modes flutter.
                split * (1050.0 / centre).min(1.0)
            } else {
                split
                    * (0.6
                        + 0.8
                            * seeded(
                                0xBE11 + super::nearest_key(note.pitch) as u32,
                                number as u32,
                            ))
            };
            voice.hz[0][number] = centre * (1.0 - apart * 0.5);
            voice.hz[1][number] = centre * (1.0 + apart * 0.5);
            if bell == Bell::Crotale {
                // The lower of the first pair is the note: half of 9 Hz to either side would
                // put C6 seven cents flat.
                let uneven = if number == 0 {
                    1.0
                } else {
                    let key = super::nearest_key(pitch) as u32;
                    0.8 + 0.4 * seeded(0xC807 + key, number as u32)
                };
                voice.hz[0][number] = centre;
                voice.hz[1][number] = centre + 18.0 * settings.warble * uneven;
            }
            if bell == Bell::Gong && number == GONG_OCTAVE {
                // On a low gong the first real mode near the octave beats against it: ombak.
                let low = if strike < 200.0 {
                    (130.8 / strike).min(1.0).powi(2)
                } else {
                    0.0
                };
                let apart = 4.0 * settings.warble * low;
                voice.hz[0][number] = centre - 0.5 * apart;
                voice.hz[1][number] = centre + 0.5 * apart;
            }
            // A pair's two shapes are the same pattern turned by half a lobe, so where round
            // the rim the clapper lands shares the blow between them.
            // A low bowl rings mostly on one axis of its lowest pair.
            // Rotate that pair relative to the upper modes, preserving
            // the player's ability to excite either axis by moving the hit.
            let offset = match (bell, number) {
                (Bell::Bowl, 0) => -0.38 + 0.46 * ((pitch - 72.0) / 11.0).clamp(0.0, 1.0),
                // A partial with no lobes has one shape, not two: both halves carry it.
                (Bell::Gong, 0 | GONG_OCTAVE) => FRAC_PI_4,
                (Bell::Bowl, 1) => 0.18 * ((83.0 - pitch) / 11.0).clamp(0.0, 1.0),
                _ => 0.0,
            };
            voice.axes[number] = offset;
            let around = TAU * contact * f32::from(lobes) + offset;
            let (sine, cosine) = around.sin_cos();
            let focus = 1.0 + rim_drive * ((ratio - 1.0) / 5.0).clamp(0.0, 1.0);
            let struck = if bell == Bell::Gong {
                let forced = match number {
                    0 => 1.0,
                    GONG_OCTAVE => note.velocity.powf(1.6),
                    _ => gong_beater(centre, seconds, bell.contact() * size),
                };
                amplitude * strength * forced
            } else {
                amplitude * strength * focus * contact_spectrum(centre, seconds)
            };
            // Each shape is heard as strongly as it was struck: the two together are as loud
            // as the blow wherever round the rim it lands, and how deeply they beat is what
            // the place decides. Struck on one shape's node, a bell does not warble at all.
            for (half, share) in voice.halves.iter_mut().zip([cosine, sine]) {
                half.set(
                    number,
                    Rotor {
                        listen_im: if rubbed {
                            std::f32::consts::FRAC_1_SQRT_2
                        } else {
                            share
                        },
                        ..Rotor::default()
                    },
                );
                if rubbed {
                    // Quiet initial wand touch (-29 dB below steady ring) seeds the Rayleigh
                    // stick-slip limit cycle promptly without an attack click.
                    let seed_amp = if number < 3 {
                        0.035 * voice.rub_target * strength
                    } else {
                        0.0
                    };
                    half.place(number, seed_amp * share, 0.0);
                } else {
                    half.place(number, struck * share, 0.0);
                }
            }
        }
        let partials = voice.partials;
        for half in &mut voice.halves {
            half.set_len(partials);
        }
        self.set_rates(index);
        let cents = self.performance.bend * 100.0;
        let voice = &mut self.voices[index];
        voice.retune(cents, rate);
        if rubbed {
            voice.moving = 0.0;
            voice.loudest = amplitude.max(1.0e-4);
        } else {
            voice.moving = voice.halves[0].settle(0.0) + voice.halves[1].settle(0.0);
            voice.loudest = voice.moving.max(1.0e-9);
        }
    }

    fn stop(&mut self, index: usize) {
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        if !voice.held {
            return;
        }
        voice.held = false;
        self.settle_damper(index);
    }

    fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.mute.close(rate);
        }
    }

    fn perform(&mut self, performance: &Performance) {
        let bent = performance.bend != self.performance.bend;
        let pedalled = performance.lift() != self.performance.lift();
        self.performance = *performance;
        if pedalled {
            for index in 0..self.voices.len() {
                if self.voices[index].sounding && !self.voices[index].held {
                    self.settle_damper(index);
                }
            }
        }
        if bent {
            let (cents, rate) = (performance.bend * 100.0, self.rate);
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.retune(cents, rate);
            }
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let width = self.performance.width;
        let rub_rise = 1.0 - (-1.0 / (0.025 * self.rate)).exp();
        let rub_fall = 1.0 - (-1.0 / (0.045 * self.rate)).exp();
        let expression = self.performance.expression;
        if tick {
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                let still_rubbing = voice.rubbed && (voice.held || voice.rub_pressure > 1.0e-4);
                let floor = if still_rubbing { 1.0e-15 } else { FLOOR };
                voice.moving = voice.halves[0].settle(floor) + voice.halves[1].settle(floor);
                voice.loudest = voice.loudest.max(voice.moving);
                if (!still_rubbing && voice.moving == 0.0 && !voice.impact.is_active())
                    || voice.mute.is_closed()
                {
                    voice.sounding = false;
                    for half in &mut voice.halves {
                        half.rest();
                    }
                    voice.impact.reset();
                }
            }
        }
        let (mut near, mut far) = ([0.0_f32; TICK], [0.0_f32; TICK]);
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let (near, far) = (&mut near[..frames], &mut far[..frames]);
            near.fill(0.0);
            far.fill(0.0);
            if voice.rubbed && (voice.held || voice.rub_pressure > 1.0e-5) {
                let rub_modes = voice.partials.min(3);
                let rub_rate = 68.0 / self.rate;
                for frame in 0..frames {
                    let target_p = if voice.held { expression } else { 0.0 };
                    let step = if target_p > voice.rub_pressure {
                        rub_rise
                    } else {
                        rub_fall
                    };
                    voice.rub_pressure += (target_p - voice.rub_pressure) * step;
                    voice.rub_angle = (voice.rub_angle + voice.rub_step) % TAU;
                    if voice.rub_pressure > 1.0e-5 {
                        for number in 0..rub_modes {
                            let (_, strength, _, lobes) = voice.modes[number];
                            let mode_weight = match number {
                                0 => 1.0,
                                1 => 0.28 * (0.4 + 0.6 * self.settings.hardness),
                                _ => 0.06 * self.settings.hardness,
                            };
                            let target_amp =
                                (voice.rub_target * voice.rub_pressure * strength * mode_weight)
                                    .max(1.0e-6);
                            let around = voice.rub_angle * f32::from(lobes) + voice.axes[number];
                            let (sine, cosine) = around.sin_cos();
                            let (re0, im0) = voice.halves[0].at(number);
                            let (re1, im1) = voice.halves[1].at(number);
                            let rim_v = re0 * cosine + re1 * sine;
                            let vn = rim_v / target_amp;
                            // Rayleigh self-excited friction law: positive negative-resistance
                            // slope below `target_amp`, smooth dissipative braking above it.
                            let gain =
                                rub_rate * voice.rub_pressure * (1.0 - vn * vn).clamp(-2.0, 1.0);
                            let force = gain * rim_v;
                            voice.halves[0].place(number, re0 + force * cosine, im0);
                            voice.halves[1].place(number, re1 + force * sine, im1);
                        }
                    }
                    let [first, second] = &mut voice.halves;
                    first.ring(std::slice::from_mut(&mut near[frame]));
                    second.ring(std::slice::from_mut(&mut far[frame]));
                }
            } else {
                let [first, second] = &mut voice.halves;
                first.ring(near);
                second.ring(far);
            }
            voice.touching = voice.touching.saturating_sub(frames);
            let target = voice.pan * width;
            for (((near, far), to_mid), to_side) in near
                .iter()
                .zip(far.iter())
                .zip(mid.iter_mut())
                .zip(side.iter_mut())
            {
                let gate = voice.mute.next();
                let heard = (near + far + voice.impact.next()) * gate + voice.declick.next();
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.last = heard;
                *to_mid += heard;
                // One half of each pair to either side of where the bell hangs.
                *to_side += heard * voice.pan_now + (far - near) * gate * SPREAD * width;
            }
        }
    }

    fn level(&self, index: usize) -> f32 {
        self.voices
            .get(index)
            .filter(|voice| voice.sounding)
            .map_or(0.0, |voice| {
                (voice.moving / voice.loudest).clamp(1.0e-6, 1.0)
            })
    }

    fn is_held(&self, index: usize) -> bool {
        self.voices.get(index).is_some_and(|voice| voice.held)
    }

    fn observe(&self, index: usize, picture: &mut MotionVoice) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        picture.level = self.level(index);
        picture.contact = voice.contact;
        picture.excitation = if voice.touching > 0 { 1.0 } else { 0.0 };
        let table = &voice.modes[..voice.partials];
        // The rim, seen from above: each pair is a pattern of lobes and the same pattern
        // turned by half of one.
        let count = picture.points.len() as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let around = TAU * at as f32 / count;
            *point = (0..voice.partials)
                .map(|number| {
                    let lobes = f32::from(table[number].3);
                    let (sine, cosine) = (lobes * around + voice.axes[number]).sin_cos();
                    (voice.halves[0].at(number).1 * cosine + voice.halves[1].at(number).1 * sine)
                        / table[number].0.max(0.2).sqrt()
                })
                .sum::<f32>()
                * DISPLAY;
        }
        for (number, value) in picture.partials.iter_mut().enumerate() {
            *value = if number < voice.partials {
                let (re, im) = voice.halves[0].at(number);
                let (other_re, other_im) = voice.halves[1].at(number);
                (re.hypot(im) + other_re.hypot(other_im)) * DISPLAY
            } else {
                0.0
            };
        }
        let shown = picture.modes.len();
        picture.modes.copy_from_slice(&picture.partials[..shown]);
        super::blow_scope(voice.blow.0, voice.blow.1, &mut picture.scope);
    }
}

#[cfg(test)]
mod tests {
    use auris_core::{
        AudioBuffer, Instrument, NoteEvent, Parameterized, PrepareContext, ProcessContext,
    };

    use super::super::{Model, Physical};
    use super::*;
    use crate::level_reference;
    use crate::test_support::{Rig, count_allocations, goertzel, peak, peak_db, rms};

    #[test]
    fn a_cast_bell_has_a_hum_an_octave_down_and_a_minor_third_above_its_note() {
        let table = Bell::Cast.partials();
        assert_eq!(table[0].0, 0.5);
        assert_eq!(table[1].0, 1.0);
        let third = 1200.0 * table[2].0.log2();
        assert!((third - 316.0).abs() < 2.0, "tierce at {third} cents");
        assert_eq!(table[4].0, 2.0);
    }

    #[test]
    fn a_chime_plays_a_note_it_has_no_partial_at() {
        let table = Bell::Tubular.partials();
        assert!(table.iter().all(|partial| (partial.0 - 1.0).abs() > 0.15));
        // The three modes carrying the most energy give the pitch cue. A higher
        // mode can start louder but die away in a fraction of the time.
        let energy = |p: &Partial| p.1 * p.1 * p.2;
        let mut strongest: Vec<Partial> = table.to_vec();
        strongest.sort_by(|a, b| energy(b).total_cmp(&energy(a)));
        let mut ratios: Vec<f32> = strongest[..3].iter().map(|partial| partial.0).collect();
        ratios.sort_by(f32::total_cmp);
        for (ratio, harmonic) in ratios.iter().zip([2.0, 3.0, 4.0]) {
            assert!(
                (ratio / harmonic - 1.0).abs() < 0.05,
                "{ratio} for {harmonic}"
            );
        }
    }

    #[test]
    fn every_bell_fits_its_voice_and_lists_its_partials_low_to_high() {
        for bell in [
            Bell::Cast,
            Bell::Tubular,
            Bell::Hand,
            Bell::Bowl,
            Bell::Crotale,
            Bell::Gong,
        ] {
            let table = bell.partials();
            assert!(table.len() <= PARTIALS);
            assert!(
                table.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "{bell:?}"
            );
            assert!(
                table
                    .iter()
                    .all(|partial| partial.1 > 0.0 && partial.2 > 0.0)
            );
        }
    }

    /// Appended choices of the bell selector, which the shared tests of the models never reach.
    const APPENDED: [f32; 2] = [4.0, 5.0];

    fn note(pitch: u8, velocity: f32) -> NoteEvent {
        NoteEvent::note_on(0, pitch, velocity)
    }

    fn up(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key }
    }

    fn bell(choice: f32, rate: f64, block: usize) -> Rig {
        let mut bell = Physical::new(Model::Bell);
        bell.set_param_by_key("bell", choice);
        Rig::new(Box::new(bell), rate, block, 2)
    }

    /// Amplitude of `samples` at `hz` through a Hann window.
    fn at(samples: &[f32], rate: f64, hz: f64) -> f64 {
        let last = (samples.len() - 1) as f64;
        let shaped: Vec<f32> = samples
            .iter()
            .enumerate()
            .map(|(n, x)| x * (1.0 - (std::f64::consts::TAU * n as f64 / last).cos()) as f32)
            .collect();
        goertzel(&shaped, rate, hz)
    }

    /// Where between `low` and `high` the spectrum is strongest, to `step` hertz.
    fn line(samples: &[f32], rate: f64, low: f64, high: f64, step: f64) -> f64 {
        (0..=((high - low) / step) as usize)
            .map(|n| low + step * n as f64)
            .max_by(|a, b| at(samples, rate, *a).total_cmp(&at(samples, rate, *b)))
            .unwrap()
    }

    fn cents(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }

    #[test]
    fn every_crotale_is_in_tune_with_a_partner_a_few_hertz_above_it() {
        for key in 84..=108 {
            let mut disc = bell(4.0, 48_000.0, 256);
            let audio = disc.render(24_000, &[note(key, 0.8)]);
            let hz = f64::from(hertz(f32::from(key)));
            let tuned = line(&audio, 48_000.0, hz - 5.0, hz + 4.0, 0.25);
            assert!(cents(tuned, hz).abs() < 5.0, "key {key}: {tuned} for {hz}");
            let partner = line(&audio, 48_000.0, hz + 6.0, hz + 14.0, 0.25);
            assert!(
                (7.0..=13.0).contains(&(partner - hz)),
                "key {key}: {partner}"
            );
        }
    }

    #[test]
    fn crotales_keep_the_measured_ratios_and_decays_however_short_the_note() {
        // Deutsch, Ramirez and Moore 2004; decay fitted to the University of Iowa's set.
        for (key, second, third) in [(84, 2.006, 3.475), (96, 1.913, 2.994), (108, 1.740, 2.828)] {
            let hz = f64::from(hertz(f32::from(key)));
            for held in [false, true] {
                let mut disc = bell(4.0, 48_000.0, 256);
                disc.set_param("warble", 0.0);
                disc.set_param("release", 0.01);
                let audio = disc.render(48_000, &[note(key, 1.0)][..]);
                let audio = if held {
                    audio
                } else {
                    let mut short = bell(4.0, 48_000.0, 256);
                    short.set_param("warble", 0.0);
                    short.set_param("release", 0.01);
                    short.render(48_000, &[note(key, 1.0), up(4_800, key)])
                };
                for ratio in [1.0, second, third] {
                    let hz = hz * ratio;
                    let found = line(&audio[..12_000], 48_000.0, hz * 0.96, hz * 1.04, 2.0);
                    assert!(
                        (found / hz - 1.0).abs() < 0.03,
                        "key {key}: {found} for {hz}"
                    );
                    let level = |from: usize| {
                        20.0 * at(&audio[from..from + 9_600], 48_000.0, found).log10()
                    };
                    let rate = (level(4_800) - level(24_000)) / 0.4;
                    let law = (23.2 * (found / 4_000.0).powf(1.49)).max(4.0);
                    assert!(
                        (law / 1.5..law * 1.5).contains(&rate),
                        "key {key}, held {held}: {found} Hz falls {rate} dB/s for {law}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_hard_stroke_on_a_crotale_is_all_upper_modes() {
        for key in [96, 108] {
            let mut disc = bell(4.0, 48_000.0, 256);
            let audio = disc.render(2_400, &[note(key, 1.0)]);
            let (mut power, mut moment) = (0.0, 0.0);
            for hz in (500..20_000).step_by(20).map(f64::from) {
                let level = at(&audio, 48_000.0, hz).powi(2);
                power += level;
                moment += level * hz;
            }
            let centroid = moment / power;
            assert!(
                (6_000.0..9_000.0).contains(&centroid),
                "key {key}: {centroid}"
            );
        }
    }

    #[test]
    fn a_second_stroke_adds_to_a_bell_that_rings_on() {
        for (choice, key) in APPENDED.into_iter().zip([84, 60]) {
            let hz = f64::from(hertz(f32::from(key)));
            let change = (0..10_u32)
                .map(|phase| {
                    let mut bell = bell(choice, 48_000.0, 256);
                    bell.set_param("warble", 0.0);
                    let again = NoteEvent::note_on(24_000 + phase * 11, key, 0.8);
                    let audio = bell.render(26_000, &[note(key, 0.8), up(4_800, key), again]);
                    let stroke = again.frame() as usize;
                    let before = goertzel(&audio[stroke - 960..stroke], 48_000.0, hz);
                    let after = goertzel(&audio[stroke + 240..stroke + 1_200], 48_000.0, hz);
                    20.0 * (after / before).log10()
                })
                .sum::<f64>()
                / 10.0;
            assert!(change > -3.0, "bell {choice}: {change} dB");
        }
    }

    #[test]
    fn appended_bells_play_the_phrase_at_the_built_in_loudness() {
        for (choice, root) in APPENDED.into_iter().zip([84, 60]) {
            let mut bell = Physical::new(Model::Bell);
            bell.set_param_by_key("bell", choice);
            let audio = level_reference::render(&mut bell, &level_reference::melody(root, 0.8));
            let lufs = auris_dsp::loudness::integrated_lufs(&audio).unwrap();
            let peak = peak_db(audio.channel(0)).max(peak_db(audio.channel(1)));
            println!("bell {choice}: {lufs:.2} LUFS, peak {peak:.1} dBFS");
            assert!(
                (lufs - level_reference::REFERENCE_LUFS).abs() < 1.0,
                "{lufs}"
            );
            assert!(peak < -1.0, "{peak}");
        }
    }

    #[test]
    fn appended_bells_keep_the_contract_of_the_models() {
        let keys = [36, 60, 72, 84, 96, 108];
        for choice in APPENDED {
            let events: Vec<_> = keys.map(|key| note(key, 0.9)).into();
            for key in [24, 60, 84, 108, 127] {
                let soft = peak(&bell(choice, 48_000.0, 256).render(4_800, &[note(key, 0.05)]));
                assert!(soft > 1.0e-5, "bell {choice} key {key}: {soft}");
            }
            let mut first = bell(choice, 48_000.0, 256);
            let reference = first.render(6_000, &events);
            first.instrument.reset();
            assert!(
                reference == first.render(6_000, &events),
                "bell {choice}: reset"
            );
            for block in [1, 64, 250, 1024] {
                let other = bell(choice, 48_000.0, block).render(6_000, &events);
                assert!(reference == other, "bell {choice} in blocks of {block}");
            }
            for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
                for end in [0.0, 1.0] {
                    let mut bell = bell(choice, rate, 256);
                    for param in descriptors() {
                        if param.key != "bell" {
                            let value = if end == 0.0 { param.min } else { param.max };
                            bell.set_param(&param.key, value);
                        }
                    }
                    let audio = bell.render(9_600, &events);
                    assert!(audio.iter().all(|x| x.is_finite() && x.abs() < 16.0));
                }
            }
            let mut stolen = Physical::new(Model::Bell);
            stolen.set_param_by_key("bell", choice);
            stolen.prepare(&PrepareContext::new(48_000.0, 256, 2));
            let mut buffer = AudioBuffer::stereo(256, 48_000.0);
            let ctx = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
            let allocations = count_allocations(|| {
                for key in 30..100 {
                    stolen.set_param_by_key("warble", f32::from(key % 3) * 0.5);
                    stolen.set_param_by_key("damping", f32::from(key % 4) * 0.2);
                    stolen.process(&[note(key, 1.0)], &mut buffer, &ctx);
                }
                stolen.reset();
            });
            assert_eq!(allocations, 0, "bell {choice}");
        }
    }

    #[test]
    fn a_gong_is_tuned_and_its_octave_is_exact_and_dies_twice_as_fast() {
        for rate in [44_100.0, 48_000.0, 192_000.0] {
            for key in [36, 48, 60, 72, 79] {
                let mut gong = bell(5.0, rate, 256);
                gong.set_param("warble", 0.0);
                gong.set_param("release", 0.01);
                let second = rate as usize;
                let audio = gong.render(second * 2, &[note(key, 1.0), up(second as u32 / 2, key)]);
                let hz = f64::from(hertz(f32::from(key)));
                let first = line(&audio[..second], rate, hz * 0.99, hz * 1.01, hz * 2.0e-4);
                assert!(cents(first, hz).abs() < 3.0, "key {key}: {first} for {hz}");
                let late = line(&audio[second..], rate, hz * 0.99, hz * 1.01, hz * 2.0e-4);
                assert!(
                    (late / first - 1.0).abs() < 0.003,
                    "key {key} glides to {late}"
                );
                let octave = line(&audio, rate, hz * 1.99, hz * 2.01, hz * 5.0e-4);
                assert!((octave / hz - 2.0).abs() < 0.005, "key {key}: {octave}");
                // Iowa's C4 and C5; the others follow the law drawn through them.
                let t60 = |hz: f64| {
                    let level =
                        |from: usize| 20.0 * at(&audio[from..from + second / 2], rate, hz).log10();
                    60.0 / (level(second / 4) - level(second * 5 / 4))
                };
                if key == 60 {
                    let (first, octave) = (t60(hz), t60(2.0 * hz));
                    assert!((7.4..13.6).contains(&first), "{first} s");
                    assert!((3.7..6.9).contains(&octave), "{octave} s");
                }
                if key == 72 {
                    assert!((3.0..5.6).contains(&t60(hz)), "{} s", t60(hz));
                }
            }
        }
    }

    #[test]
    fn a_gongs_octave_grows_twice_as_fast_as_its_note() {
        let octave = |velocity| {
            let mut gong = bell(5.0, 48_000.0, 256);
            let audio = gong.render(12_000, &[note(60, velocity)]);
            let hz = f64::from(hertz(60.0));
            let level = |hz| 20.0 * at(&audio, 48_000.0, hz).log10();
            (level(hz), level(2.0 * hz) - level(hz))
        };
        let ((loud, ff), (soft, mf)) = (octave(1.0), octave(0.55));
        assert!((ff + 6.0).abs() < 1.5, "octave at {ff} dB");
        assert!((mf + 14.5).abs() < 2.0, "octave at {mf} dB");
        assert!((7.0..9.0).contains(&(loud - soft)), "{}", loud - soft);
    }

    #[test]
    fn a_gong_speaks_at_once_and_a_harder_stroke_opens_its_top() {
        let band = |velocity: f32, hz: f32| {
            let mut gong = bell(5.0, 48_000.0, 256);
            let mut audio = vec![0.0; 4_800];
            audio.extend(gong.render(24_000, &[note(60, velocity)]));
            // Three passes of an octave-wide band each way: nothing is delayed, and the skirts are
            // steep enough to hear 4 kHz four octaves above a note ten times as strong.
            for _ in 0..6 {
                let mut filter = auris_dsp::Biquad::new(auris_dsp::BiquadCoefficients::bandpass(
                    48_000.0, hz, 1.41,
                ));
                for x in &mut audio {
                    *x = filter.process_sample(*x);
                }
                audio.reverse();
            }
            let window = ((4.0 / hz).max(0.01) * 48_000.0) as usize;
            let levels: Vec<f32> = audio.windows(window).step_by(48).map(rms).collect();
            let top = levels.iter().copied().fold(0.0, f32::max);
            // The peak is where the level first comes within half a decibel of its top.
            let peak = levels.iter().position(|x| *x > 0.944 * top).unwrap();
            let middle = (peak * 48 + window / 2) as f32 / 48.0 - 100.0;
            (20.0 * top.log10(), middle)
        };
        for hz in [500.0, 1_000.0, 2_000.0] {
            let (_, milliseconds) = band(1.0, hz);
            assert!(milliseconds < 15.0, "{hz} Hz peaks after {milliseconds} ms");
        }
        let growth = |hz| band(1.0, hz).0 - band(0.55, hz).0;
        let opens = growth(4_000.0) - growth(1_000.0);
        assert!((10.0..14.0).contains(&opens), "4 kHz grows {opens} dB more");
    }

    #[test]
    fn a_low_gongs_octave_beats_and_a_high_ones_does_not() {
        for (key, expected) in [(36, 1.5..3.5), (48, 1.5..3.5), (60, 0.0..0.3)] {
            let mut gong = bell(5.0, 48_000.0, 256);
            let audio = gong.render(192_000, &[note(key, 0.9)]);
            let hz = 2.0 * f64::from(hertz(f32::from(key)));
            let below = line(&audio, 48_000.0, hz - 3.0, hz, 0.1);
            let above = line(&audio, 48_000.0, hz, hz + 3.0, 0.1);
            let beat = above - below;
            assert!(expected.contains(&beat), "key {key} beats at {beat} Hz");
        }
    }

    #[test]
    fn no_soft_stroke_loses_the_note_of_a_gong() {
        // A half-sine contact this long has a null on the fundamental of C4 at velocity 0.25.
        for key in [36, 48, 60, 72, 79] {
            let mut last = 0.0;
            for step in 1..=20 {
                let mut gong = bell(5.0, 48_000.0, 256);
                gong.set_param("hardness", 0.2);
                let audio = gong.render(9_600, &[note(key, step as f32 / 20.0)]);
                let level = at(&audio, 48_000.0, f64::from(hertz(f32::from(key))));
                assert!(level > last, "key {key}, velocity {step}/20");
                last = level;
            }
        }
    }
}
