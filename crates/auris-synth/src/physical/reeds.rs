//! Reed woodwinds: a clarinet's cylinder of air, closed at the reed, and the cones of the
//! double reeds.
//!
//! A reed is a valve the player's breath holds nearly shut. The pressure in the mouth pushes it
//! toward the mouthpiece, the pressure inside the instrument pushes it back, and the air that
//! gets through the gap between them goes as the square root of the difference. So a little
//! more pressure inside lets *more* air in, up to the point where the reed slams shut — a valve
//! with negative resistance, which is what keeps the air column sounding. The reed's gap and
//! the flow through it are solved together each sample, exactly, against the wave coming back
//! up the bore.
//!
//! The reed is taken to follow the pressure at once. A real one has a resonance of its own a
//! couple of kilohertz up and lags a little, and that lag is part of why a clarinet goes flat
//! as it is blown harder; an instrument played from a keyboard has to stay on its note, so the
//! lag is left out and the pitch is the bore's alone.
//!
//! The bore is a tube closed at the reed and open at the other end, so the wave comes back
//! upside down and the note is the one whose *quarter* wavelength fits: a clarinet plays an
//! octave below a flute of its length and has no even harmonics to speak of. It does not come
//! back whole. Above about 1.5 kHz the row of open tone holes stops reflecting and lets the
//! sound out instead, and that — what the reflection leaves behind — is what is heard.
//!
//! An oboe, a cor anglais and a bassoon are cones, and a cone is not a closed pipe: it sounds
//! every harmonic of a note whose *half* wavelength fits its length, as an open pipe does.
//! What makes it a cone at the reed is the tip that is missing — cut off where the reed and
//! its staple go — and a truncated cone is, at the reed, the same as a cylinder with a short
//! second tube beside it, open at its far end and as long as the part cut away. The reed
//! drives both at once, the two trips together make one period, and the short one, which
//! comes back the wrong way up every time its own trip is a whole period, takes the
//! harmonics there out of the sound: the double reeds' nasal dip.

use std::f32::consts::TAU;

use auris_core::motion::{MOTION_SCOPE, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit};
use auris_dsp::{Biquad, BiquadCoefficients, DcBlocker};

use super::calibration::dial;
use super::dials;
use super::keywork::{Fingers, Mechanism, PADS};
use super::waveguide::{Decimator, Ear, Line, Noise, lowpass_delay, lowpass_gain, lowpass_pole};
use super::{Engine, Mute, Note, Performance, Quality, TICK, harmonics, hertz};
use crate::ParamBank;
use crate::lungs::{self, Lungs};

const P_PRESSURE: u32 = 0;
const P_REED: u32 = 1;
const P_NOISE: u32 = 2;
const P_ATTACK: u32 = 3;
const P_RELEASE: u32 = 4;
const P_VIBRATO: u32 = 5;
const P_LEGATO: u32 = 6;
const P_TECHNIQUE: u32 = 7;
const P_INSTRUMENT: u32 = 8;
const P_BREATHING: u32 = 9;
const P_LUNGS: u32 = 10;
const P_KEY_NOISE: u32 = 11;

/// The instruments, in parameter-value order.
const INSTRUMENTS: &[std::borrow::Cow<'static, str>] = &[
    std::borrow::Cow::Borrowed("Clarinet"),
    std::borrow::Cow::Borrowed("Oboe"),
    std::borrow::Cow::Borrowed("Cor anglais"),
    std::borrow::Cow::Borrowed("Bassoon"),
    std::borrow::Cow::Borrowed("Bass Clarinet"),
    std::borrow::Cow::Borrowed("Contrabassoon"),
    std::borrow::Cow::Borrowed("E-flat Clarinet"),
];

/// What sets one reed instrument's bore apart from another's.
#[derive(Clone, Copy, Debug)]
struct Cane {
    /// Whether the bore is a cone, and the note at which the part of it cut off for the reed
    /// is a whole period long: where the harmonics are taken out.
    conical: bool,
    tip_hz: f32,
    /// Multiplies where the tone holes stop sending the sound back.
    corner: f32,
    /// How wide the reed's gap is at rest at the middle of the Reed Stiffness control.
    embouchure: f32,
    /// How far over the note's threshold a full breath blows, and the power of the breath
    /// that goes as: a cone saturates sooner than a cylinder, and is played nearer its
    /// threshold for longer.
    over: f32,
    over_law: f32,
    /// How far open a double reed's lips leave it at the softest breath, against the loudest.
    pinch: f32,
    /// How loud the tongue's release rings a cone at its note, against the pressure the note
    /// sounds at.
    seed: f32,
    /// What a round trip of the bore keeps at its lowest notes, and what more the walls take
    /// of one at 150 Hz, which goes as the root of the period.
    wall: f32,
    loss: f32,
    /// What the air leaves of the top of what is radiated.
    air_hz: f32,
    /// Gain that brings the instrument to the clarinet's loudness in its own register, and the
    /// note that register is measured from.
    level: f32,
    register_hz: f32,
    /// Litres a second that a unit of flow through the reed is. Set, not fitted, so that a
    /// *fortissimo* takes what one does: a tenth of a litre a second or so through a double
    /// reed, whose player has more air than there is a use for, and two or three on the wider
    /// ones.
    litres: f32,
    /// How rough the breath through the reed is, against the clarinet's: at a whisper, and from
    /// half force up.
    breathy: [f32; 2],
    /// How much of a cone's settled motion the tongue starts its note with: nothing rings the bore
    /// with a sine of `seed` instead.
    poise: f32,
    /// Seconds in which stopping the note takes twenty decibels more than the walls do, at the
    /// Release control's default. Nothing leaves the reed open as the breath falls.
    stop: f32,
}

impl Cane {
    fn of(instrument: usize) -> Self {
        match instrument {
            // The oboe and the bassoon are fitted to the first ten harmonics of the Iowa MIS
            // recordings at pp, mf and ff.
            1 => Self {
                conical: true,
                tip_hz: 2_792.0,
                corner: 1.68,
                embouchure: 0.46,
                over: 0.158,
                over_law: 2.0,
                pinch: 0.12,
                wall: 0.995,
                loss: 0.0,
                air_hz: 1_352.0,
                seed: 0.21,
                level: 0.323,
                register_hz: 600.0,
                litres: 1.6,
                breathy: [1.0, 1.0],
                poise: 0.0,
                stop: 0.0,
            },
            // The cor anglais bore stands between the oboe and the
            // bassoon. Its radiation is fitted separately to the SSO sustains.
            2 => Self {
                conical: true,
                tip_hz: 1_956.0,
                corner: 0.88,
                embouchure: 0.37,
                over: 0.2,
                over_law: 2.0,
                pinch: 0.12,
                wall: 0.995,
                loss: 0.0,
                air_hz: 2_863.0,
                seed: 0.25,
                level: 0.316,
                register_hz: 450.0,
                litres: 1.8,
                breathy: [1.0, 1.0],
                poise: 0.0,
                stop: 0.0,
            },
            3 => Self {
                conical: true,
                tip_hz: 1_371.0,
                corner: 0.46,
                embouchure: 0.3,
                over: 0.248,
                over_law: 2.0,
                pinch: 0.12,
                wall: 0.995,
                loss: 0.0,
                air_hz: 3_800.0,
                seed: 0.3,
                level: 0.435,
                register_hz: 180.0,
                litres: 2.6,
                breathy: [1.0, 1.0],
                poise: 0.0,
                stop: 0.0,
            },
            // A bass clarinet, a contrabassoon and an E-flat clarinet: fitted through this engine,
            // the clarinets to the Iowa MIS recordings and the contrabassoon to a published
            // microphone-array set.
            4 => Self {
                conical: false,
                tip_hz: 0.0,
                corner: 0.68,
                embouchure: 0.25,
                over: 0.47,
                over_law: 1.2,
                pinch: 0.15,
                seed: SEED,
                wall: 0.985,
                loss: 0.03,
                air_hz: 6_400.0,
                level: 0.65,
                register_hz: 220.0,
                litres: 8.0,
                breathy: [8.0, 1.7],
                poise: 0.0,
                stop: 0.3,
            },
            5 => Self {
                conical: true,
                tip_hz: 760.0,
                corner: 0.65,
                embouchure: 1.2,
                over: 0.09,
                over_law: 2.0,
                pinch: 0.18,
                seed: SEED,
                wall: 0.998,
                loss: 0.0,
                air_hz: 2_030.0,
                level: 0.1,
                register_hz: 90.0,
                litres: 1.0,
                breathy: [48.0, 11.0],
                poise: 0.65,
                stop: 0.075,
            },
            6 => Self {
                conical: false,
                tip_hz: 0.0,
                corner: 1.54,
                embouchure: 0.25,
                over: 0.34,
                over_law: 2.1,
                pinch: 0.15,
                seed: SEED,
                wall: 0.985,
                loss: 0.045,
                air_hz: 13_000.0,
                level: 1.263,
                register_hz: 587.0,
                litres: 2.6,
                breathy: [1.0, 0.6],
                poise: 0.0,
                stop: 0.3,
            },
            _ => Self {
                conical: false,
                tip_hz: 0.0,
                corner: 1.0,
                embouchure: 0.35,
                over: 0.32,
                over_law: 2.0,
                pinch: 0.15,
                seed: SEED,
                wall: 0.975,
                loss: 0.02,
                air_hz: 7_000.0,
                level: 1.07,
                register_hz: REGISTER_HZ,
                litres: 3.3,
                breathy: [1.0, 1.0],
                poise: 0.0,
                stop: 0.0,
            },
        }
    }

    /// The bore with whatever a calibration run has dialled in.
    fn dialled(instrument: usize) -> Self {
        let cane = Self::of(instrument);
        Self {
            tip_hz: dial(dials::REED_TIP_HZ, cane.tip_hz),
            corner: dial(dials::REED_CORNER, cane.corner),
            embouchure: dial(dials::REED_EMBOUCHURE, cane.embouchure),
            over: dial(dials::REED_OVER, cane.over),
            over_law: dial(dials::REED_OVER_LAW, cane.over_law),
            loss: dial(dials::REED_LOSS, cane.loss),
            air_hz: dial(dials::REED_AIR_HZ, cane.air_hz),
            pinch: dial(dials::REED_PINCH, cane.pinch),
            seed: dial(dials::REED_SEED, cane.seed),
            ..cane
        }
    }
}

impl Default for Cane {
    fn default() -> Self {
        Self::of(0)
    }
}

/// What the open end of the missing tip sends back of a trip along it. Little is lost on so
/// short a trip, and what is lost is lost many times over: at a low note the tip's reactance
/// and the bore's very nearly cancel, and what is left is their losses.
const TIP_REFLECTION: f32 = 0.998;
/// How much of a period's measured error a cone's player takes out at once, and the most
/// they move the note by, in cents.
const TRIM_GAIN: f32 = 0.35;
const TRIM_LIMIT: f32 = 150.0;
/// How loud the tongue's release rings a cone at its note, against the pressure the note
/// sounds at. A cone's low notes have their harmonics more strongly resonant than their
/// fundamentals, and a reed left to find its own way squeals on one of them; a player's
/// tongue starts the reed at the note fingered.
const SEED: f32 = 0.3;
/// How wide the ear's resonator is, as a share of the note: a double reed's low notes have
/// their second and third harmonics well over the fundamental, and a wide one counts them.
const EAR_WIDTH: f32 = 0.12;
/// The most of a period the missing tip may take, which the highest notes of a short cone
/// would otherwise give to it.
const TIP_SHARE: f32 = 0.4;

/// Input admittance of a tube, against its own, from what comes back of a wave sent into it.
pub(super) fn admittance(reflected: (f32, f32)) -> (f32, f32) {
    let (re, im) = reflected;
    let (top_re, top_im) = (1.0 - re, -im);
    let (bottom_re, bottom_im) = (1.0 + re, im);
    let size = bottom_re * bottom_re + bottom_im * bottom_im;
    (
        (top_re * bottom_re + top_im * bottom_im) / size,
        (top_im * bottom_re - top_re * bottom_im) / size,
    )
}

/// Lowest note the bore is long enough for.
const LOWEST_HZ: f32 = 20.0;
/// Scale of bore pressure in the picture a frontend draws.
const DISPLAY: f32 = 0.03;
/// Scale of what the instrument radiates.
const DRIVE: f32 = 2.2;
/// Pitch at which the radiated level is left as it is. Sound leaves a small hole in proportion
/// to its frequency, so low notes come out weaker than the pressure inside them; a player's
/// low register is not weak, and part of the difference is given back.
const REGISTER_HZ: f32 = 440.0;

/// How much of the pressure a note first sounds at is already behind the tongue as it lets go.
const TONGUED: f32 = 0.2;
/// Where the breath's roughness falls away, in hertz. Air through the slit under a reed is
/// rough, but the roughness is not white: measured in the settled notes of a recorded
/// clarinet, what lies between the harmonics falls away above a kilohertz or so, where an
/// even hiss would stand well over the harmonics.
const ROUGH_HZ: f32 = 1_200.0;
/// How rough the breath is at the Breath Noise control's default and a full breath. The
/// roughness goes with the breath: the same recordings have their noise as far under the
/// tone at pianissimo as at fortissimo, about 33 dB.
const ROUGH: f32 = 0.28;
/// The least a player blows over the pressure a note needs to sound at all while the note is
/// starting, for a note at [`KICK_HZ`], and the seconds over which that eases to the breath
/// asked for. A soft note blown no harder than it is held takes most of a second to speak;
/// a player starts it with a little more and lets it settle.
const KICK: f32 = 0.08;
const KICK_HZ: f32 = 300.0;
const KICK_SECONDS: f32 = 0.1;
/// How much of the air the hardest breath takes the softest does. Flow here is in units of the
/// pressure that shuts the reed, which is the same at every dynamic; a player's is not, and the
/// air a reed takes was measured (Fuks, KTH) to rise with it.
const EASIEST: f32 = 0.3;

/// The Release control's default, and the share of the breath it was let go with at which the
/// tongue on its way back to the reed has shut it.
const RELEASE: f32 = 0.12;
const CLOSED: f32 = 0.85;
/// Where a stopped note's loop filter stands, in multiples of the note. What the filter takes of
/// the note itself the breath makes good while there is one; the bore of a real one loses little.
/// It gets there in about so many seconds: at once, it would click.
const LOOSE: f32 = 20.0;
const LOOSENED: f32 = 0.008;
/// How much sooner it is over once another note has begun.
const HURRY: f32 = 0.25;
/// How fast the corner of a poised start's saw is worn, for each sample of a trip along the missing
/// tip, and how many such trips it is worn for before the note.
const WORN: f32 = 5.0;
const WARM: f32 = 3.0;
/// How many periods a poised start takes to fade in, on top of the attack: at once, its first pulse
/// would stand 5 dB over the settled ones.
const SWELL: f32 = 1.2;
/// How long the bell's colour takes to follow the breath, in seconds.
const COLOUR_SECONDS: f32 = 0.04;
/// How fast a cone that starts poised is made longer, in samples a sample. As fast as the wave runs
/// through it, or faster, a slur down would play part of the old note's period twice, and the reed
/// would go on closing twice in a period of the new one.
const STRETCH: f32 = 0.2;
/// How far down it is slurred, in semitones, and under which note: further, that would take a tenth
/// of a second, and the note is tongued. So is every step down to the last two notes.
const DOWNWARD: (f32, f32) = (5.5, 38.0);
const LAST: f32 = 22.5;
/// How low a waiting note has to be to be started afresh.
const QUIET: f32 = 0.01;
/// The keys of a bass clarinet and a contrabassoon: larger pads on longer arms. Not measured.
const LOW_PADS: Mechanism = Mechanism {
    hz: 1_500.0,
    ring: 0.018,
    tick: 0.5,
};

/// The breath noise control's default, against which a breath drawn in is heard.
const DEFAULT_NOISE: f32 = 0.15;
/// How loud a pad landing on its hole is at the Key Noise control's top, and the control's
/// default.
const KEY_LEVEL: f32 = 0.02;
const KEY_NOISE: f32 = 0.5;
/// How loud a breath drawn in is at the default breath noise.
const INHALE_LEVEL: f32 = 0.01;

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::percent(P_PRESSURE, "pressure", "Breath Pressure", 0.5),
        ParamDescriptor::percent(P_REED, "reed_stiffness", "Reed Stiffness", 0.5),
        ParamDescriptor::percent(P_NOISE, "breath_noise", "Breath Noise", DEFAULT_NOISE),
        ParamDescriptor::new(P_ATTACK, "attack", "Attack", 0.001, 0.3, 0.02)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.01, 4.0, RELEASE)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_VIBRATO, "vibrato", "Vibrato", 0.12),
        ParamDescriptor::toggle(P_LEGATO, "legato", "Legato", true),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 1.0, 0.0)
            .with_choices(super::TONGUINGS),
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 6.0, 0.0)
            .with_choices(INSTRUMENTS),
        lungs::breathing(P_BREATHING, false),
        lungs::capacity(P_LUNGS),
        ParamDescriptor::percent(P_KEY_NOISE, "key_noise", "Key Noise", KEY_NOISE),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    pressure: f32,
    reed: f32,
    noise: f32,
    attack: f32,
    release: f32,
    vibrato: f32,
    /// Whether the tongue is rolled against the breath: a flutter-tongue.
    flutter: bool,
    cane: Cane,
    instrument: usize,
    /// Litres a chest holds that a player can use, when they have to breathe.
    lungs: Option<f32>,
    /// How loud the keys or valves are heard, from none to all a close microphone hears.
    key_noise: f32,
}

/// How far a breath is from a whisper to full force, for what the bell makes of it.
fn force(breath: f32) -> f32 {
    ((breath - 0.2) / 0.3).clamp(0.0, 1.0)
}

impl Settings {
    /// The tone holes and bell radiate a different spectrum from the one
    /// at the reed. Keep these resonances out of the tuning feedback loop.
    /// Return the two filters and a linear gain to balance their output.
    fn radiation(
        &self,
        hz: f32,
        breath: f32,
        rate: f32,
    ) -> (BiquadCoefficients, BiquadCoefficients, f32) {
        let rate = f64::from(rate);
        let peak = |f, q, db| BiquadCoefficients::peaking(rate, f, q, db);
        let shelf = |f, db| BiquadCoefficients::high_shelf(rate, f, 0.71, db);
        let force = force(breath);
        match self.instrument {
            1 => {
                // Oboe: a prominent middle band and a softer top at pianissimo.
                (
                    peak(1350.0, 2.0, 3.0 + 10.0 * (2.0 * force).min(1.0)),
                    shelf(2100.0, -12.0 + 20.0 * force),
                    0.88 - 0.35 * (2.0 * force).min(1.0),
                )
            }
            2 => {
                // Cor anglais: a lower main resonance and a second band near 2 kHz.
                (peak(950.0, 2.3, 10.0), peak(2000.0, 2.0, 5.0), 0.63)
            }
            3 => {
                // Bassoon: the low register carries a second partial while
                // the fundamental stays behind the middle of the spectrum.
                let low = ((126.0 - hz) / 30.0).clamp(0.0, 1.0);
                let high = ((hz - 120.0) / 45.0).clamp(0.0, 1.0);
                (
                    peak(hz, 2.0, -5.0 - 8.0 * high),
                    peak(2.0 * hz, 1.6, 11.0 * low),
                    1.0 + 0.2 * high,
                )
            }
            4 => {
                // Bass clarinet: the octave stays weak until the fingerings of the last half
                // dozen notes, where it is as strong as the note, and blowing opens the top.
                let low = ((600.0 - hz) / 250.0).clamp(0.0, 1.0);
                let high = ((hz - 660.0) / 40.0).clamp(0.0, 1.0);
                let colour = shelf(
                    340.0 + 1_800.0 * force,
                    -9.0 + 34.0 * (1.3 * force).min(1.0),
                );
                // The shelf turns below many of the notes: it colours them and does not weigh them.
                let level = 10.0_f32.powf(-colour.magnitude_db(hz, rate) / 20.0);
                (
                    peak(2.0 * hz, 4.0, 17.0 * high - 5.0 * low),
                    colour,
                    (0.75 + 0.25 * force) * level,
                )
            }
            5 => {
                // Contrabassoon: a band near 320 Hz that stays where it is whatever the note,
                // and a top that only hard blowing opens.
                (
                    peak(329.0, 0.76, 16.3),
                    shelf(918.0 - 472.0 * force, -26.6 + 34.7 * force),
                    1.0 - 0.32 * force,
                )
            }
            6 => {
                let low = ((800.0 - hz) / 330.0).clamp(0.0, 1.0);
                let high = ((hz - 900.0) / 720.0).clamp(0.0, 1.0);
                (
                    peak(2.0 * hz, 4.0, 8.0 * high - 13.0 * low),
                    shelf(2_700.0 + 650.0 * force, 8.0 + 6.0 * (3.0 * force).min(1.0)),
                    1.0,
                )
            }
            _ => {
                // The closed clarinet bore suppresses the octave most strongly
                // in the chalumeau register. Harder blowing restores the top.
                let low = ((450.0 - hz) / 170.0).clamp(0.0, 1.0);
                (
                    peak(2.0 * hz, 4.0, -13.0 * low),
                    shelf(
                        3.0 * hz,
                        -13.0 + (22.0 - 6.0 * low) * (1.8 * force).min(1.0),
                    ),
                    0.96,
                )
            }
        }
    }
}

/// How much a rolled tongue takes away at each roll: of the pressure the breath has over what
/// the note needs to sound at all, and of that pressure itself. Nearly all of the first and
/// very little of the second, or the reed would stop between rolls and have to start again.
/// Cents sharp a note above `BLOWN_SHARP_HZ` sounds with the breath at its hardest, before the
/// player brings it down; it goes as the fourth power of the breath, and a low note, whose
/// reed is shut for less of its long period, goes sharp by less. Measured on this bore.
const BLOWN_SHARP: f32 = 24.0;
const BLOWN_SHARP_HZ: f32 = 500.0;
const FLUTTER: f32 = 0.9;
const FLUTTER_UNDER: f32 = 0.04;
/// The most of what the breath has over the note's threshold that a roll takes the pressure
/// under it by. A soft breath has very little over, and a tongue that went as far under as it
/// does for a loud one left the reed at rest for most of every roll: the note was its breath.
const FLUTTER_SPARE: f32 = 0.3;

/// What a voice needs for one control tick.
#[derive(Clone, Copy, Debug, Default)]
struct Wind {
    /// Mouth pressure the player is heading for, as a fraction of what shuts the reed.
    mouth: f32,
    ramp: f32,
    /// How wide the reed's gap is at rest, against the bore's impedance.
    embouchure: f32,
    /// One over the breath a stopped note was let go with while its reed is closing, and nothing
    /// while it is blown.
    closing: f32,
    noise: f32,
    /// The least a rough breath may leave of the gap: the later reeds' would turn the air round.
    least: f32,
    /// Pole of the low-pass that the breath's roughness is drawn through.
    rough: f32,
    pole: f32,
    /// The same in the loop, which a stopped note's lets more through.
    loop_pole: f32,
    reflection: f32,
    /// Pole of the gentle low-pass on what is radiated.
    air: f32,
    /// Whether the reed also drives the missing tip of a cone.
    conical: bool,
    /// Output gain for this note's register.
    gain: f32,
    /// The mouth pressure the note first sounds at.
    threshold: f32,
    /// How hard the player blows, against the hardest.
    effort: f32,
}

#[derive(Clone, Debug)]
struct Voice {
    /// The wave on its way down the bore and back.
    bore: Line,
    /// The wave on its way along the missing tip of a cone and back.
    tip: Line,
    tip_delay: f32,
    tip_step: f32,
    /// The player's ear on a cone, and the cents they play under the note to stay on it.
    ear: Ear,
    trim: f32,
    aim: f32,
    /// Two stages of the open end's reflection filter, as the reed meets what it sent back.
    low: [f32; 2],
    /// The same two stages where the wave meets the open end, half a trip sooner.
    out: [f32; 2],
    /// Output gain as it is now, on its way to the note's.
    gain: f32,
    /// Signed square root of the pressure across the reed at the last sample, in units of
    /// the pressure that shuts it: where the next sample's solution is looked for.
    across: f32,
    mouth: f32,
    air: f32,
    /// The breath's roughness as it is now.
    hiss: f32,
    delay: f32,
    delay_step: f32,
    oversampling: usize,
    decimator: Decimator,
    blocker: DcBlocker,
    radiation: [Biquad; 2],
    key: f32,
    /// The key a slurred line is sounding, which portamento slides toward a new one.
    slid: f32,
    pitch: f32,
    velocity: f32,
    sounding: bool,
    held: bool,
    /// Whether this note took over a voice that was still sounding, and so was not tongued.
    slurred: bool,
    /// The breath the bell's colour follows.
    coloured: f32,
    /// The mouth pressure a stopped note was let go with, and nothing while it is blown.
    let_go: f32,
    /// How far a stopped note's loop filter has opened.
    loose: f32,
    /// Whether another note has begun since this one was let go.
    hurried: bool,
    /// Whether a poised start is still to come: there is no breath for it yet.
    waiting: bool,
    /// How far a poised start has faded in.
    swell: f32,
    pan: f32,
    pan_now: f32,
    mute: Mute,
    wind: Wind,
    vibrato: f32,
    vibrato_rate: f32,
    drift: f32,
    noise: Noise,
    age: usize,
    /// Control ticks since the note was last started, by its key or after a breath.
    spoke: usize,
    /// Flow through the reed summed over the internal samples since the last control tick.
    blown: f32,
    /// The share of the breath asked for that the player's chest keeps up.
    support: f32,
    agility: f32,
    level: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            bore: Line::default(),
            tip: Line::default(),
            tip_delay: 0.0,
            tip_step: 0.0,
            ear: Ear::default(),
            trim: 0.0,
            aim: 261.6,
            low: [0.0; 2],
            out: [0.0; 2],
            gain: 0.0,
            across: 0.0,
            mouth: 0.0,
            air: 0.0,
            hiss: 0.0,
            delay: 0.0,
            delay_step: 0.0,
            oversampling: 1,
            decimator: Decimator::default(),
            blocker: DcBlocker::default(),
            radiation: [Biquad::default(); 2],
            key: 60.0,
            pitch: 60.0,
            slid: 60.0,
            velocity: 0.0,
            sounding: false,
            held: false,
            slurred: false,
            coloured: 0.0,
            let_go: 0.0,
            loose: 0.0,
            hurried: false,
            waiting: false,
            swell: 1.0,
            pan: 0.0,
            pan_now: 0.0,
            mute: Mute::default(),
            wind: Wind::default(),
            vibrato: 0.0,
            vibrato_rate: 5.0,
            drift: 0.0,
            noise: Noise::default(),
            age: 0,
            spoke: 0,
            blown: 0.0,
            support: 1.0,
            agility: 0.0,
            level: 0.0,
        }
    }
}

/// The air through a reed, given how wide its gap is at rest and what the pressure across it
/// would be with no air moving at all.
///
/// With a pressure `x` across it, in units of the pressure that shuts it, the gap is `1 - x`
/// of its width at rest and the air through it goes as the square root of `x`:
/// `flow = embouchure * (1 - x) * sqrt(x)`, and nothing once `x` reaches one. The pressure
/// across is what there would be without flow, less the flow itself — the bore answers air
/// let in with pressure — so `x + flow(x) = unloaded`. Written in `s = sqrt(x)` that is a
/// cubic with one root, and Newton's method lands on it from the nearer of two places:
/// `guess`, the last sample's root, which is nearly always within a step or two, or the root
/// there would be with no air moving, which is what catches the reed as it snaps open.
/// Returns the flow and the new `s`.
fn reed_flow(embouchure: f32, unloaded: f32, guess: f32) -> (f32, f32) {
    if unloaded >= 1.0 {
        // Shut: nothing gets through, and the whole of the pressure is across the reed.
        return (0.0, 1.0);
    }
    let miss = |s: f32| {
        let across = s * s.abs();
        across + embouchure * (1.0 - across) * s - unloaded
    };
    let still = unloaded.abs().sqrt().copysign(unloaded);
    let guess = guess.clamp(-4.0, 1.0);
    let mut s = if miss(guess).abs() < miss(still).abs() {
        guess
    } else {
        still
    };
    for _ in 0..8 {
        let off = miss(s);
        if off.abs() < 1.0e-6 {
            break;
        }
        let slope = 2.0 * s.abs() + embouchure * (1.0 - 3.0 * s * s.abs());
        s = (s - off / slope.max(1.0e-3)).clamp(-4.0, 1.0);
    }
    (embouchure * (1.0 - s * s.abs()) * s, s)
}

impl Voice {
    fn clear(&mut self) {
        self.bore.clear();
        self.radiation = [Biquad::default(); 2];
        self.tip.clear();
        self.tip_delay = 0.0;
        self.ear.clear();
        self.trim = 0.0;
        self.low = [0.0; 2];
        self.out = [0.0; 2];
        self.across = 0.0;
        self.mouth = 0.0;
        self.air = 0.0;
        self.hiss = 0.0;
        self.delay = 0.0;
        self.drift = 0.0;
        self.let_go = 0.0;
        self.hurried = false;
        self.waiting = false;
        self.swell = 1.0;
    }

    /// Lets the breath at the reed go: what has gathered behind the tongue, and on a cone the
    /// wave it rings the bore with.
    fn tongue(&mut self, cane: &Cane) {
        let seed = cane.seed;
        self.mouth = TONGUED * self.wind.threshold;
        if self.wind.conical && cane.poise > 0.0 {
            self.swell = 0.0;
            // A cone's settled motion is a bowed string's: the reed is shut while a pulse makes
            // its trip along the missing tip and open for the rest of the period, and the wave
            // in the bore that keeps that up is a saw, its corner worn by the trips.
            let (period, tip) = (self.delay + self.tip_delay, self.tip_delay.max(1.0));
            let height = cane.poise * self.wind.mouth * period / tip;
            let warm = (WARM * tip).ceil() as usize + 8;
            let count = (period.ceil() as usize + 2 * warm).min(self.bore.reach() as usize + warm);
            let worn = (WORN / tip).min(1.0);
            let (mut saw, mut ramp, step) = ([0.0; 2], 0.5 * height, height / period);
            for n in 0..count {
                saw[0] += worn * (ramp - saw[0]);
                saw[1] += worn * (saw[0] - saw[1]);
                if n >= warm {
                    self.bore.write(saw[1]);
                }
                ramp -= step;
                if ramp <= -0.5 * height {
                    ramp += height;
                }
            }
            // The rest as that motion leaves it: driven by what the bore has been sending back.
            self.low = [self.bore.read(self.delay + warm as f32); 2];
            for n in (1..=warm).rev() {
                let returning = self.sent_back(self.bore.read(self.delay + n as f32));
                self.tip.write(returning);
            }
            self.mouth = self.wind.mouth;
            self.out = [self.bore.read(self.delay * 0.5 + 1.0); 2];
        } else if self.wind.conical {
            let seed = seed * self.wind.mouth;
            let period = self.delay + self.tip_delay;
            let samples = (period.ceil() as usize + 4).min(self.bore.reach() as usize);
            for n in 0..samples {
                self.bore.write(seed * (TAU * n as f32 / period).sin());
            }
        }
    }

    /// What the open end sends back of `wave`: the low part of it, upside down.
    #[inline]
    fn sent_back(&mut self, wave: f32) -> f32 {
        let pole = self.wind.loop_pole;
        let [first, second] = &mut self.low;
        *first += (1.0 - pole) * (wave - *first);
        *second += (1.0 - pole) * (*first - *second);
        -self.wind.reflection * *second
    }

    /// One internal sample. Returns what leaves the instrument.
    #[inline]
    fn step(&mut self) -> f32 {
        let wind = self.wind;
        self.delay += self.delay_step;
        let back = self.bore.read(self.delay);
        // The same wave half a trip sooner, as it reaches the open end.
        let arriving = self.bore.read(self.delay * 0.5);
        let returning = self.sent_back(back);
        self.mouth += (wind.mouth - self.mouth) * wind.ramp;
        // Air through a narrow gap is turbulent: the breath in the tone.
        self.hiss += (1.0 - wind.rough) * (self.noise.next() - self.hiss);
        let mut hiss = (1.0 + wind.noise * self.hiss).max(wind.least);
        if wind.closing > 0.0 {
            // The tongue comes back to the reed as the breath gives out, and shuts it.
            hiss *= ((self.mouth * wind.closing - CLOSED) / (1.0 - CLOSED)).clamp(0.0, 1.0);
        }
        if wind.conical {
            // Two tubes meet at the reed, and the air it lets in divides between them: the
            // pressure there is what both send back and half the flow.
            self.tip_delay += self.tip_step;
            let tip = -TIP_REFLECTION * self.tip.read(self.tip_delay);
            let unloaded = self.mouth - returning - tip;
            let (half, across) = reed_flow(0.5 * wind.embouchure * hiss, unloaded, self.across);
            self.across = across;
            self.blown += 2.0 * half;
            self.bore.write(tip + half);
            self.tip.write(returning + half);
            self.ear.hear(returning + tip + half);
        } else {
            let unloaded = self.mouth - 2.0 * returning;
            let (flow, across) = reed_flow(wind.embouchure * hiss, unloaded, self.across);
            self.across = across;
            self.blown += flow;
            self.bore.write(returning + flow);
        }
        // What the tone holes do not send back they let out, there and then: a note is heard
        // a quarter of its period after the reed first moves, the time sound takes to get
        // down the instrument.
        let [first, second] = &mut self.out;
        *first += (1.0 - wind.pole) * (arriving - *first);
        *second += (1.0 - wind.pole) * (*first - *second);
        let radiated = arriving - *second;
        self.air += (1.0 - wind.air) * (radiated - self.air);
        self.air
    }
}

/// The reed instruments.
pub(super) struct Reeds {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    pan_step: f32,
    expression: f32,
    /// What air the players have.
    lungs: Lungs,
    /// Their fingers on the keys, and their breaths.
    fingers: Fingers,
}

impl Reeds {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            pan_step: 1.0,
            expression: 1.0,
            lungs: Lungs::default(),
            fingers: Fingers::default(),
        }
    }

    /// Takes what voice `index` has blown for a control tick of `seconds` out of its player's
    /// chest. Returns `true` when the player has breathed in and is to start the note again.
    fn blow(&mut self, index: usize, seconds: f32) -> bool {
        let settings = self.settings;
        let Some(voice) = self.voices.get_mut(index) else {
            return false;
        };
        let flow = std::mem::take(&mut voice.blown) / (TICK * voice.oversampling) as f32;
        let litres = flow * voice.wind.effort * settings.cane.litres * seconds;
        let asked = self.performance.speaking() > 0.0;
        let air = self
            .lungs
            .blow(index, litres, settings.lungs, asked, seconds);
        voice.support = air.support;
        air.again
    }

    /// The player's fingers set `note`: every reed instrument here is keyed.
    fn finger(&mut self, index: usize, note: &Note) {
        let level = KEY_LEVEL * self.settings.key_noise;
        let player = self.lungs.player(index);
        let keys = match self.settings.instrument {
            4 | 5 => LOW_PADS,
            _ => PADS,
        };
        self.fingers
            .finger(player, note.pitch, Some(keys), level, note.pan, note.seed);
    }

    fn oversampling(&self, quality: Quality) -> usize {
        if quality == Quality::Draft || self.rate >= 88_200.0 {
            1
        } else {
            2
        }
    }

    fn conduct(&mut self, index: usize, start: bool) {
        let (settings, rate, performance) = (self.settings, self.rate, self.performance);
        let expression = self.expression;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let internal = rate * voice.oversampling as f32;
        let ticks_per_second = rate / TICK as f32;
        if start {
            voice.slid = voice.key;
        } else {
            super::slide(&mut voice.slid, voice.key, &performance, ticks_per_second);
        }
        let target = voice.slid + performance.bend;
        if start {
            voice.pitch = target;
        } else {
            let glide_tau = if performance.portamento { 0.02 } else { 0.003 };
            voice.pitch +=
                (target - voice.pitch) * (1.0 - (-1.0 / (glide_tau * ticks_per_second)).exp());
        }
        let seconds = voice.spoke as f32 / ticks_per_second;
        let settled = ((seconds - 0.25) / 0.35).clamp(0.0, 1.0);
        // Woodwind vibrato comes largely from diaphragmatic air support (AM + overtone swell),
        // accompanied by a gentle pitch sway rather than heavy tube-length FM.
        let pitch_depth = (settings.vibrato * 7.0 + performance.modulation * 16.0) * settled;
        let vib_amount = (settings.vibrato + performance.modulation * 1.4) * settled;
        voice.vibrato = (voice.vibrato + voice.vibrato_rate / ticks_per_second).fract();
        let vib_wave = (TAU * voice.vibrato).sin();
        voice.drift += (voice.noise.next() * 2.0 - voice.drift) * 0.02;
        let cents = voice.drift + pitch_depth * vib_wave;
        let fundamental = hertz(voice.pitch + cents / 100.0).max(LOWEST_HZ);
        let cane = settings.cane;
        // The tone holes stop sending sound back near 1.5 kHz, and no lower than a note's own
        // third harmonic, or the top of the instrument would not speak at all.
        let corner = (2_400.0 * cane.corner).max(3.2 * fundamental);
        let pole = lowpass_pole(corner, internal);
        let breath_mod = 1.0 + (0.12 * vib_amount).min(0.25) * vib_wave;
        let breath = (settings.pressure
            * (0.15 + 0.85 * voice.velocity)
            * (0.4 + 0.6 * expression)
            * performance.breath.clamp(0.0, 1.0)
            * voice.support
            * breath_mod)
            .clamp(0.0, 1.0);
        // The later reeds' colour turns far with the breath: all at once, a slur would burst.
        voice.coloured = if settings.instrument < 4 || (start && !voice.slurred) {
            breath
        } else {
            let follow = 1.0 - (-1.0 / (COLOUR_SECONDS * ticks_per_second)).exp();
            voice.coloured + (breath - voice.coloured) * follow
        };
        let (body, colour, trim) = settings.radiation(fundamental, voice.coloured, rate);
        voice.radiation[0].set_coefficients(body);
        voice.radiation[1].set_coefficients(colour);
        // A rolled tongue lets the breath through and stops it faster than a note is begun; rapid
        // detached runs keep air poised behind the tongue so tongued notes speak briskly.
        let brisk_attack = settings.attack * (1.0 - 0.42 * voice.agility);
        let (roll, attack) = if settings.flutter {
            let rolls = super::FLUTTER_HZ + 2.0 * (voice.vibrato_rate - 5.0);
            (
                super::flutter(seconds, rolls, FLUTTER),
                brisk_attack.min(super::FLUTTER_TURN),
            )
        } else {
            (1.0, brisk_attack)
        };
        let blowing = voice.held && voice.support > 0.0;
        let time = if blowing {
            attack
        } else {
            (settings.release * 0.3).max(0.004)
        };
        let turn = TAU * fundamental / internal;
        let rough = lowpass_pole(dial(dials::REED_ROUGH_HZ, ROUGH_HZ), internal);
        let rough_kept = (1.0 - rough) / (1.0 + rough);
        // A stiff reed stands closer to the lay and lets less through.
        let embouchure = cane.embouchure * (1.0 + 0.74 * (0.5 - settings.reed));
        // A cone does not grow out of its threshold as a cylinder does: it jumps straight to a
        // wave that shuts the reed every period, as loud, in units of the pressure that shuts
        // the reed, at the softest breath that sounds it as at a harder one. A double reed is
        // played soft with the lips, which pinch it nearly shut. A reed half as far open is
        // shut by half the pressure, so everything in the bore is half as loud. It also lets
        // through less air against that pressure, as the root of how far open it is; a player
        // keeps a soft low note speaking by the jaw and the air, which are not modelled, so
        // the reed's air is left as it is and only the pressures scale.
        let opening = if cane.conical {
            // Measured on the Iowa players, a double reed spans twelve to sixteen decibels
            // from pp to ff, which takes the lips opening as the square of the breath.
            cane.pinch + (1.0 - cane.pinch) * (2.0 * breath).min(1.0).powi(2)
        } else {
            // A clarinetist also firms the embouchure for pianissimo without starving the bore
            // below threshold, giving ~10-12 dB of soft-to-loud dynamic span.
            0.42 + 0.58 * (2.0 * breath).min(1.0).powf(0.85)
        };

        let [soft, loud] = cane.breathy;
        let breathy = soft + (loud - soft) * (2.0 * force(breath)).min(1.0);

        // The walls take a little of every round trip, more of it from a long narrow one.
        let reflection = cane.wall - cane.loss * (150.0 / fundamental).sqrt().min(2.0);
        // Where this note begins to sound at all: the mouth pressure at which the reed gives
        // back just what a round trip of the bore loses. A lossless pipe starts at a third of
        // the pressure that shuts the reed; a real one needs a little more, and more the
        // higher the note. Playing is measured from there, so the softest breath still speaks
        // on every note, as it does for a player. Just over the threshold the wave is small
        // and nearly a sine; it grows as the root of how far over the breath is, and half-way
        // to shutting the reed it is nearly square.
        let returned = reflection * lowpass_gain(pole, turn).powi(2);
        // A stopped note is damped by the tongue on the reed as well: so much for every trip.
        let stopping = !blowing && cane.stop > 0.0;
        voice.let_go = match stopping {
            true if voice.let_go > 0.0 => voice.let_go,
            true => voice.mouth.max(1.0e-3),
            false => 0.0,
        };
        voice.hurried &= stopping;
        voice.loose = if stopping {
            let follow = 1.0 - (-1.0 / (LOOSENED * ticks_per_second)).exp();
            voice.loose + (1.0 - voice.loose) * follow
        } else {
            0.0
        };
        let loop_pole = if stopping {
            let loose = (LOOSE * fundamental / corner).max(1.0);
            lowpass_pole(corner * loose.powf(voice.loose), internal)
        } else {
            pole
        };
        let reflection = if stopping {
            let trip = if cane.conical { 1.0 } else { 0.5 } / fundamental;
            let hurry = if voice.hurried { HURRY } else { 1.0 };
            let stop = cane.stop * hurry * settings.release / RELEASE;
            reflection * 10.0_f32.powf(-trip / stop.max(1.0e-3))
        } else {
            reflection
        };
        // A cone's missing tip is a second tube the reed drives, and its trip is taken out of
        // the period.
        let tip = if cane.conical {
            (internal / cane.tip_hz.max(1.0)).min(TIP_SHARE * internal / fundamental)
        } else {
            0.0
        };
        let needed = if cane.conical {
            // At the note the two trips make a whole period, and the bore's conductance is
            // what is left of the two tubes' admittances once their reactances cancel.
            let angle = turn * tip;
            let (bore_re, _) = admittance((-returned * angle.cos(), -returned * angle.sin()));
            let (tip_re, _) =
                admittance((-TIP_REFLECTION * angle.cos(), TIP_REFLECTION * angle.sin()));
            bore_re + tip_re
        } else {
            (1.0 - returned) / (1.0 + returned)
        };
        let root = (2.0 * needed + (4.0 * needed * needed + 12.0 * embouchure * embouchure).sqrt())
            / (6.0 * embouchure);
        let threshold = root * root;
        let over = 0.006 + cane.over * breath.max(0.0).powf(cane.over_law);
        // A note is started with a little more breath than a soft one is held with, more of
        // it the lower the note, whose bore takes longer to answer.
        // Never so much more than the note is held with that it starts with an accent.
        let mut kick = (dial(dials::REED_KICK, KICK) * (KICK_HZ / fundamental).clamp(0.5, 2.5))
            .min(5.0 * over + 0.04);
        if settings.instrument == 1 {
            // Double-reed oboe upper-register pianissimo needs a slightly firmer initial breath
            // cushion so the conical bore speaks promptly rather than hesitating.
            kick = kick.max(0.09);
        }
        let over = over + (kick - over).max(0.0) * (-seconds / KICK_SECONDS).exp();
        let tongued_pressure = if cane.conical {
            (0.68 + 0.18 * voice.agility).min(0.86)
        } else {
            (TONGUED + 0.32 * voice.agility).min(0.65)
        };
        if start && !voice.slurred {
            // The tongue holds the reed shut while the breath gathers behind it, and lets go
            // with air poised behind the tip (closer to threshold on a pinched double reed).
            voice.mouth = tongued_pressure * threshold;
        }
        let under = (FLUTTER_UNDER * threshold).min(FLUTTER_SPARE * over) * (1.0 - roll) / FLUTTER;
        voice.wind = Wind {
            // The breath controller blows over the threshold, as the pedal does, until at the
            // bottom of its travel there is no breath left to reach it.
            mouth: if blowing {
                (threshold - under + over * roll) * performance.speaking()
            } else {
                0.0
            },
            ramp: 1.0 - (-1.0 / (time.max(0.001) * internal)).exp(),
            embouchure,
            closing: if stopping { 1.0 / voice.let_go } else { 0.0 },
            // Drawn through a low-pass, white noise keeps only the part of its power under
            // the corner; the gain puts the control back where it was for that part.
            noise: settings.noise * dial(dials::REED_ROUGH, ROUGH) * breath / rough_kept.sqrt()
                * breathy,
            least: if settings.instrument < 4 {
                f32::MIN
            } else {
                0.0
            },
            rough,
            pole,
            loop_pole,
            reflection,
            air: lowpass_pole(cane.air_hz, internal),
            conical: cane.conical,
            gain: trim
                * cane.level
                * opening
                * (cane.register_hz / fundamental).powf(0.35).clamp(0.5, 2.5),
            threshold,
            effort: EASIEST + (1.0 - EASIEST) * (2.0 * breath).min(1.0),
        };
        // A reed blown hard is shut for part of every period and gives the wave back early: the
        // note goes sharp, and the player lets the jaw down by as much as they hear.
        let sharp = dial(dials::REED_SHARP, BLOWN_SHARP)
            * breath.powi(4)
            * (fundamental / BLOWN_SHARP_HZ).powf(0.85).min(1.0);
        let played = if cane.conical {
            // A cone's reed pulls its note by more than a player could leave; the player
            // hears by how much and takes it out.
            if voice.level > 1.0e-4 {
                voice
                    .ear
                    .correct(&mut voice.trim, voice.aim, TRIM_GAIN, TRIM_LIMIT, internal);
            }
            voice.aim = fundamental;
            voice.ear.tune(fundamental, EAR_WIDTH, internal);
            fundamental * (-voice.trim / 1200.0).exp2()
        } else {
            fundamental * (-sharp / 1200.0).exp2()
        };
        // A closed pipe sounds the note whose half period is one trip down the bore and back;
        // a cone, the note whose whole period is that trip and one along its missing tip.
        // The open end's two filter stages take a little of that time themselves.
        let trips = if cane.conical { 1.0 } else { 0.5 };
        let tip = tip * fundamental / played.max(1.0);
        let wanted = (trips * internal / played - tip - 2.0 * lowpass_delay(loop_pole, turn))
            .clamp(3.0, voice.bore.reach());
        let tip = tip.clamp(2.0, voice.tip.reach());
        if start || voice.delay == 0.0 {
            voice.delay = wanted;
            voice.delay_step = 0.0;
            voice.tip_delay = tip;
            voice.tip_step = 0.0;
        } else {
            let steps = (TICK * voice.oversampling) as f32;
            voice.delay_step = (wanted - voice.delay) / steps;
            if cane.poise > 0.0 {
                voice.delay_step = voice.delay_step.min(STRETCH);
            }
            voice.tip_step = (tip - voice.tip_delay) / steps;
        }
    }
}

impl Engine for Reeds {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        let internal = if rate >= 88_200.0 { rate } else { rate * 2.0 };
        // A cone's whole period is one trip, where a cylinder's is two.
        let longest = (internal / LOWEST_HZ).ceil() as usize;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.bore.prepare(longest);
                voice.tip.prepare((internal / 200.0).ceil() as usize);
                voice
            })
            .collect();
        self.lungs.prepare(voices);
        self.fingers.prepare(rate, voices);
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.clear();
            voice.sounding = false;
            voice.held = false;
            voice.mute.open();
            voice.level = 0.0;
            voice.noise = Noise::default();
        }
        self.lungs.reset();
        self.fingers.reset();
        self.expression = self.performance.expression;
    }

    fn configure(&mut self, params: &ParamBank) {
        let instrument = params.at(P_INSTRUMENT).round().clamp(0.0, 6.0) as usize;
        if self.settings.instrument != instrument {
            for voice in &mut self.voices {
                voice.radiation = [Biquad::default(); 2];
            }
        }
        self.settings = Settings {
            pressure: params.at(P_PRESSURE),
            reed: params.at(P_REED),
            noise: params.at(P_NOISE),
            attack: params.at(P_ATTACK),
            release: params.at(P_RELEASE),
            vibrato: params.at(P_VIBRATO),
            flutter: params.at(P_TECHNIQUE) >= 0.5,
            cane: Cane::dialled(instrument),
            instrument,
            lungs: (params.at(P_BREATHING) >= 0.5).then(|| params.at(P_LUNGS)),
            key_noise: params.at(P_KEY_NOISE),
        };
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let rate = self.rate;
        let oversampling = self.oversampling(quality);
        let width = self.performance.width;
        let (support, agility) = self
            .lungs
            .start_paced(index, note.pitch, TICK as f32 / rate);
        self.finger(index, note);
        // A bass clarinet and a contrabassoon start a stolen voice afresh: from the wave of a note
        // far off they would settle in another register.
        let stolen = note.stolen && !matches!(self.settings.instrument, 4 | 5);
        for voice in self.voices.iter_mut().filter(|voice| !voice.held) {
            voice.hurried = true;
        }
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        if !stolen {
            voice.clear();
        }
        voice.hurried = false;
        voice.slurred = stolen;
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.oversampling = oversampling;
        voice.sounding = true;
        voice.held = true;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.mute.open();
        voice.age = 0;
        voice.spoke = 0;
        voice.blown = 0.0;
        voice.support = support;
        voice.agility = agility;
        voice.level = 1.0;
        voice.decimator.reset();
        voice.blocker = DcBlocker::new(12.0, rate);
        voice.noise.seed(note.seed);
        voice.vibrato = 0.0;
        voice.vibrato_rate = 4.8 + 0.6 * voice.noise.next().abs();
        self.conduct(index, true);
        if let Some(voice) = self.voices.get_mut(index).filter(|_| !stolen) {
            voice.gain = voice.wind.gain;
            // A start on a voice still sounding was not tongued; this one was.
            let poised = voice.mouth;
            voice.tongue(&self.settings.cane);
            if self.settings.cane.poise == 0.0 {
                voice.mouth = poised;
            }
            voice.waiting =
                self.settings.cane.poise > 0.0 && voice.wind.mouth < voice.wind.threshold;
            if voice.waiting {
                voice.level = 0.0;
            }
        }
    }

    fn glide(&mut self, index: usize, note: &Note) -> bool {
        let Some(voice) = self.voices.get_mut(index) else {
            return false;
        };
        if !voice.sounding {
            return false;
        }
        let (furthest, under) = DOWNWARD;
        let furthest = if note.pitch < LAST { 0.5 } else { furthest };
        if self.settings.cane.poise > 0.0
            && !self.performance.portamento
            && note.pitch < under
            && voice.key - note.pitch > furthest
        {
            return false;
        }
        if (note.pitch - voice.key).abs() >= 0.5 {
            voice.ear.clear();
        }
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.held = true;
        self.lungs.slur(index, note.pitch);
        self.finger(index, note);
        true
    }

    fn stop(&mut self, index: usize) {
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
        }
        self.lungs.release(index);
    }

    fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.mute.close(rate);
        }
        self.lungs.release(index);
    }

    fn perform(&mut self, performance: &Performance) {
        self.performance = *performance;
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let width = self.performance.width;
        if tick {
            // Breath follows the expression pedal over a couple of hundredths of a second.
            let follow = 1.0 - (-1.0 / (0.02 * self.rate / TICK as f32)).exp();
            self.expression += (self.performance.expression - self.expression) * follow;
            let seconds = TICK as f32 / self.rate;
            self.lungs.tick();
            let breath = INHALE_LEVEL * self.settings.noise / DEFAULT_NOISE;
            let (lungs, capacity) = (&self.lungs, self.settings.lungs);
            self.fingers.tick(lungs, capacity, seconds, breath);
            for index in 0..self.voices.len() {
                if !self.voices[index].sounding {
                    continue;
                }
                let voice = &mut self.voices[index];
                voice.age += 1;
                voice.spoke += 1;
                if voice.mute.is_closed() || (!voice.held && voice.level < 2.0e-5) {
                    voice.sounding = false;
                    continue;
                }
                voice.level *= 0.9;
                let again = self.blow(index, seconds);
                if again {
                    self.voices[index].spoke = 0;
                }
                self.conduct(index, false);
                let cane = self.settings.cane;
                let voice = &mut self.voices[index];
                if cane.poise > 0.0 && voice.wind.mouth < CLOSED * voice.wind.threshold {
                    voice.waiting = voice.held;
                }
                let begins = voice.waiting && voice.wind.mouth >= voice.wind.threshold;
                voice.waiting &= !begins;
                if again || (begins && voice.level < QUIET) {
                    voice.tongue(&cane);
                }
            }
        }
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let rise = self.settings.attack.max(0.001) + SWELL / hertz(voice.key);
            let swell = 1.0 - (-1.0 / (rise * self.rate)).exp();
            let target = voice.pan * width;
            for (to_mid, to_side) in mid.iter_mut().zip(side.iter_mut()).take(frames) {
                let heard = if voice.oversampling == 2 {
                    let first = voice.step();
                    let second = voice.step();
                    voice.decimator.process(first, second)
                } else {
                    voice.step()
                };
                let [body, colour] = &mut voice.radiation;
                let heard = colour.process_sample(body.process_sample(heard));
                voice.gain += (voice.wind.gain - voice.gain) * self.pan_step;
                voice.swell += (1.0 - voice.swell) * swell;
                let heard = voice.blocker.next(heard) * voice.mute.next() * DRIVE * voice.gain;
                let heard = heard * voice.swell;
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.level = voice.level.max(heard.abs());
                *to_mid += heard;
                *to_side += heard * voice.pan_now;
            }
        }
        self.fingers
            .render(&mut mid[..frames], &mut side[..frames], width);
    }

    fn level(&self, index: usize) -> f32 {
        self.voices
            .get(index)
            .filter(|voice| voice.sounding)
            .map_or(0.0, |voice| voice.level.clamp(1.0e-6, 1.0))
    }

    fn is_held(&self, index: usize) -> bool {
        self.voices.get(index).is_some_and(|voice| voice.held)
    }

    fn pressure(&self) -> f32 {
        self.settings.pressure
    }

    fn observe(&self, index: usize, picture: &mut MotionVoice) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        picture.level = self.level(index);
        picture.contact = 0.0;
        // How far the reed is from shut.
        picture.excitation = (1.0 - voice.across * voice.across.abs()).clamp(0.0, 2.0);
        // Pressure along the bore is the wave going down plus the wave coming back, which at
        // a place `x` of the way along left the mouthpiece `x` and `2 - x` half-trips ago. The
        // one coming back has been turned upside down by the open end.
        let delay = voice.delay.max(4.0);
        let count = picture.points.len();
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / (count - 1) as f32;
            let down = voice.bore.read(2.0 + x * delay * 0.5);
            let back = voice.bore.read(delay - x * delay * 0.5);
            *point = (down - back) * DISPLAY;
        }
        picture.modes = [0.0; auris_core::motion::MOTION_MODES];
        // The pressure in the mouthpiece is the wave leaving it and the wave coming back,
        // and both are still in the bore. Less the mouth's, that is what stands across the
        // reed, and the reed stands as far open as it leaves room for.
        let reach = voice.bore.reach() - delay - 2.0;
        let period = (2.0 * delay).min(reach).max(4.0);
        let leaving = |back: f32| voice.bore.read(back.max(2.0));
        let returning = |back: f32| -voice.wind.reflection * voice.bore.read(delay + back);
        for (index, sample) in picture.scope.iter_mut().enumerate() {
            let back = period * (1.0 - index as f32 / MOTION_SCOPE as f32);
            *sample = (1.0 - voice.mouth + leaving(back) + returning(back)).clamp(0.0, 2.0);
        }
        harmonics(
            |along| leaving(period * (1.0 - along)) * DISPLAY,
            &mut picture.partials,
        );
    }
}

#[cfg(test)]
mod tests {
    use auris_core::plugin::pitch_to_hz;
    use auris_core::{AudioBuffer, NoteEvent, Parameterized, ProcessContext};

    use super::super::{Model, Physical};
    use super::*;
    use crate::test_support::{Rig, count_allocations, goertzel, peak, peak_db, rms};

    #[test]
    fn a_reed_lets_more_air_in_as_the_bore_pushes_back_until_it_shuts() {
        // With the mouth at half the closing pressure, raising the pressure inside from below
        // opens the reed faster than it slows the air: the flow rises, then falls to nothing.
        let flow_at = |inside: f32| {
            let across = 0.5 - inside;
            let opening = 0.4 * (1.0 - across).max(0.0);
            opening * across.max(0.0).sqrt()
        };
        assert!(flow_at(0.1) > flow_at(-0.2));
        assert_eq!(flow_at(-0.6), 0.0);
        // The solved flow agrees with that law at the pressure it ends up with, from any guess.
        for unloaded in [-0.8_f32, -0.1, 0.0, 0.05, 0.4, 0.95, 1.5] {
            for embouchure in [0.1_f32, 0.3, 0.55] {
                for guess in [-1.0_f32, 0.0, 0.6, 1.0] {
                    let (flow, _) = reed_flow(embouchure, unloaded, guess);
                    let across = unloaded - flow;
                    let law = if across >= 1.0 {
                        0.0
                    } else {
                        embouchure * (1.0 - across) * across.abs().sqrt() * across.signum()
                    };
                    assert!(
                        (flow - law).abs() < 2.0e-3,
                        "embouchure {embouchure} unloaded {unloaded} guess {guess}: {flow} against {law}"
                    );
                }
            }
        }
    }

    /// The reeds after the bassoon: choice, lowest and highest note.
    const LATER: [(f32, u8, u8); 3] = [(4.0, 34, 82), (5.0, 21, 61), (6.0, 55, 96)];

    fn reed(choice: f32, rate: f64, block: usize) -> Rig {
        let mut instrument = Physical::new(Model::Clarinet);
        for (key, value) in [("instrument", choice), ("vibrato", 0.0), ("key_noise", 0.0)] {
            assert!(instrument.set_param_by_key(key, value), "{key}");
        }
        Rig::new(Box::new(instrument), rate, block, 2)
    }

    /// The second half of a note of a second and six tenths.
    fn held(choice: f32, rate: f64, pitch: u8, velocity: f32) -> Vec<f32> {
        let frames = (1.6 * rate) as usize;
        reed(choice, rate, 256).render(frames, &[NoteEvent::note_on(0, pitch, velocity)])
            [frames / 2..]
            .to_vec()
    }

    fn hz(pitch: u8) -> f64 {
        f64::from(pitch_to_hz(f32::from(pitch)))
    }

    fn off(frame: usize, key: u8) -> NoteEvent {
        NoteEvent::NoteOff {
            frame: frame as u32,
            key,
        }
    }

    fn windowed(samples: &[f32]) -> Vec<f32> {
        let last = (samples.len() - 1) as f64;
        samples
            .iter()
            .enumerate()
            .map(|(n, x)| x * (1.0 - (std::f64::consts::TAU * n as f64 / last).cos()) as f32)
            .collect()
    }

    /// How far apart two spectra are in the harmonics within twelve decibels of the strongest.
    fn apart(one: &[f64], other: &[f64]) -> f64 {
        one.iter()
            .zip(other)
            .filter(|(one, _)| **one > -12.0)
            .map(|(one, other)| (one - other).abs())
            .fold(0.0, f64::max)
    }

    /// The first `count` harmonics in decibels under the strongest, and how many cents that one
    /// is off. A contrabassoon's own fundamental is too weak to be read among its neighbours.
    fn harmonics(samples: &[f32], rate: f64, pitch: u8, count: usize) -> (Vec<f64>, f64) {
        let shaped = windowed(samples);
        let at = |f: f64| goertzel(&shaped, rate, f);
        let top = (1..=count.min(16))
            .map(|n| hz(pitch) * n as f64)
            .max_by(|a, b| at(*a).total_cmp(&at(*b)))
            .unwrap();
        let cents = (-60..=60)
            .map(|step| f64::from(step) * 0.25)
            .max_by(|a, b| at(top * (a / 1200.0).exp2()).total_cmp(&at(top * (b / 1200.0).exp2())))
            .unwrap();
        // Three cents are ten hertz at the hundredth harmonic: read them where they are.
        let tuned = hz(pitch) * (cents / 1200.0).exp2();
        let levels: Vec<f64> = (1..=count).map(|n| at(tuned * n as f64)).collect();
        let strongest = levels.iter().copied().fold(0.0, f64::max);
        let under = |level: &f64| 20.0 * (level / strongest).max(1.0e-6).log10();
        (levels.iter().map(under).collect(), cents)
    }

    fn centroid(levels: &[f64], pitch: u8) -> f64 {
        let power = |db: &f64| 10.0_f64.powf(db / 10.0);
        let weighted = levels
            .iter()
            .enumerate()
            .map(|(n, db)| power(db) * (n + 1) as f64);
        hz(pitch) * weighted.sum::<f64>() / levels.iter().map(power).sum::<f64>()
    }

    #[test]
    fn the_later_reeds_speak_in_tune_from_a_whisper_to_full_breath_at_every_rate() {
        for (choice, low, high) in LATER {
            for pitch in (low..=high).step_by(6).chain([high]) {
                for velocity in [0.05, 0.3, 0.65, 1.0] {
                    let audio = held(choice, 48_000.0, pitch, velocity);
                    let (_, cents) = harmonics(&audio, 48_000.0, pitch, 10);
                    assert!(
                        peak_db(&audio) > -50.0,
                        "{choice} {pitch} at {velocity} is silent"
                    );
                    assert!(
                        cents.abs() < 5.0,
                        "{choice} {pitch} at {velocity}: {cents} cents"
                    );
                }
            }
            for rate in [44_100.0, 88_200.0, 96_000.0, 192_000.0] {
                // The very lowest contrabassoon takes two seconds to come into tune at 192 kHz.
                let low = if choice == 5.0 { low + 1 } else { low };
                for pitch in [low, high] {
                    let (_, cents) = harmonics(&held(choice, rate, pitch, 0.65), rate, pitch, 10);
                    assert!(
                        cents.abs() < 5.0,
                        "{choice} {pitch} at {rate} Hz: {cents} cents"
                    );
                }
            }
        }
    }

    #[test]
    fn a_contrabassoon_keeps_one_band_near_three_hundred_hertz_over_a_quiet_fundamental() {
        // Berlin orchestral set: at pianissimo the strongest harmonic lies at 200 to 420 Hz on nine
        // notes of ten, and the fundamental of the bottom octave 9 to 16 dB under it, give or take 1.
        for pitch in [22, 26, 30, 33, 38, 43] {
            for velocity in [0.3, 1.0] {
                let (levels, _) =
                    harmonics(&held(5.0, 48_000.0, pitch, velocity), 48_000.0, pitch, 16);
                let strongest = levels.iter().position(|level| *level == 0.0).unwrap() + 1;
                let band = hz(pitch) * strongest as f64;
                assert!(
                    (200.0..420.0).contains(&band),
                    "{pitch} at {velocity}: {band} Hz"
                );
                if pitch < 34 {
                    assert!(
                        (-17.0..-8.0).contains(&levels[0]),
                        "{pitch}: {} dB",
                        levels[0]
                    );
                }
            }
        }
    }

    #[test]
    fn a_loud_contrabassoon_keeps_its_shoulder_over_the_band() {
        // Berlin orchestral set, fortissimo: the harmonic nearest 555 Hz is 0 to 15 dB under the
        // strongest from E1 up, 6 in the middle. A missing tip of that length would take it away.
        for pitch in [28, 31, 33, 36, 38, 40] {
            let (levels, _) = harmonics(&held(5.0, 48_000.0, pitch, 1.0), 48_000.0, pitch, 16);
            let shoulder = levels[(555.0 / hz(pitch)).round() as usize - 1];
            assert!(shoulder > -12.0, "{pitch}: {shoulder} dB");
        }
        // The strongest at 1.7 to 2.4 kHz in C1 to B1: 25 to 33 dB down, and 4 more allowed. Not Bb0:
        // at 48 kHz its period is a whole number of samples, and one start in five is 10 dB duller.
        for pitch in [24, 26, 30, 34] {
            let count = (2_400.0 / hz(pitch)) as usize;
            let (levels, _) = harmonics(&held(5.0, 48_000.0, pitch, 1.0), 48_000.0, pitch, count);
            let from = (1_700.0 / hz(pitch)).ceil() as usize - 1;
            let top = levels[from..].iter().copied().fold(-120.0, f64::max);
            assert!((-37.0..-21.0).contains(&top), "{pitch}: {top} dB");
        }
    }

    #[test]
    fn a_bass_clarinet_is_hollow_and_opens_two_to_four_times_as_bright_when_it_is_blown() {
        // Iowa MIS: the octave 20 dB down or more at pianissimo and 30 at fortissimo, and a centroid
        // of 170 to 280 Hz and 450 to 870 Hz. The octave at fortissimo is given 2 dB, and 10 from A2
        // up, where the model is known to miss.
        for (pitch, octave) in [
            (37, -28.0),
            (40, -28.0),
            (44, -28.0),
            (46, -20.0),
            (52, -20.0),
        ] {
            let count = (10_000.0 / hz(pitch)) as usize;
            let read = |velocity| {
                let (levels, _) = harmonics(
                    &held(4.0, 48_000.0, pitch, velocity),
                    48_000.0,
                    pitch,
                    count,
                );
                (levels[1], centroid(&levels, pitch))
            };
            let ((soft_octave, soft), (loud_octave, loud)) = (read(0.3), read(1.0));
            assert!(
                soft_octave < -20.0 && loud_octave < octave,
                "{pitch}: {soft_octave} {loud_octave}"
            );
            assert!((140.0..290.0).contains(&soft), "{pitch}: {soft} Hz");
            assert!((450.0..870.0).contains(&loud), "{pitch}: {loud} Hz");
        }
    }

    #[test]
    fn an_e_flat_clarinet_keeps_a_hollow_low_register_of_its_own() {
        // Iowa MIS, G3 to F#4: odd harmonics 21 to 32 dB over the even, give or take 6, and the
        // third 13 dB down at pianissimo and level with the first at fortissimo.
        for pitch in [57, 61, 65] {
            for (velocity, third) in [(0.3, -17.0..-7.0), (1.0, -6.0..0.1)] {
                let (levels, _) =
                    harmonics(&held(6.0, 48_000.0, pitch, velocity), 48_000.0, pitch, 10);
                let power = |from: usize| -> f64 {
                    levels
                        .iter()
                        .skip(from)
                        .step_by(2)
                        .map(|db| 10.0_f64.powf(db / 10.0))
                        .sum()
                };
                let hollow = 10.0 * (power(0) / power(1)).log10();
                assert!(
                    (15.0..38.0).contains(&hollow),
                    "{pitch} at {velocity}: {hollow} dB"
                );
                assert!(
                    third.contains(&levels[2]),
                    "{pitch} at {velocity}: {} dB",
                    levels[2]
                );
            }
        }
    }

    #[test]
    fn a_contrabassoon_speaks_at_once_and_a_low_reed_rings_on_after_the_tongue() {
        let frame = |ms: usize| ms * 48;
        let audio =
            reed(5.0, 48_000.0, 256).render(frame(1_000), &[NoteEvent::note_on(0, 22, 1.0)]);
        let early = rms(&audio[frame(70)..frame(140)]);
        let settled = rms(&audio[frame(600)..frame(900)]);
        assert!(early > 0.7 * settled, "{early} of {settled}");
        // Milliseconds from 6 to 26 dB under a note let go: 107 to 137 on a low bass clarinet, 20 to
        // 35 at its top, 60 to 80 on a low E-flat clarinet and 16 to 18 at its top (Iowa MIS), 53 to
        // 125 on a contrabassoon (Berlin).
        for (choice, pitch, range) in [
            (4.0, 40, 80..150),
            (4.0, 80, 20..50),
            (5.0, 26, 45..110),
            (6.0, 57, 45..95),
            (6.0, 94, 10..30),
        ] {
            let stop = frame(1_000);
            let audio = reed(choice, 48_000.0, 256).render(
                frame(1_800),
                &[NoteEvent::note_on(0, pitch, 0.65), off(stop, pitch)],
            );
            let window = (1.5 * 48_000.0 / hz(pitch)) as usize;
            let before = rms(&audio[stop - 4 * window..stop]);
            let under = |db: f32| {
                (stop..audio.len() - window)
                    .step_by(48)
                    .find(|at| rms(&audio[*at..at + window]) < before * 10.0_f32.powf(-db / 20.0))
                    .unwrap()
            };
            let ms = (under(26.0) - under(6.0)) / 48;
            assert!(range.contains(&ms), "{choice} {pitch}: {ms} ms");
        }
    }

    #[test]
    fn a_stopped_low_reed_makes_room_for_the_next_note() {
        // The next note is far enough up to leave the old one's fundamental alone.
        for (choice, pitch, next) in [(4.0, 40, 80), (5.0, 29, 61), (6.0, 57, 90)] {
            let ring = |followed: bool| {
                let mut events = vec![NoteEvent::note_on(0, pitch, 0.8), off(48_000, pitch)];
                if followed {
                    events.push(NoteEvent::note_on(48_000, next, 0.8));
                }
                let audio = reed(choice, 48_000.0, 256).render(56_000, &events);
                goertzel(&windowed(&audio[49_920..52_800]), 48_000.0, hz(pitch))
            };
            let (alone, followed) = (ring(false), ring(true));
            assert!(followed < 0.5 * alone, "{choice}: {alone} {followed}");
        }
    }

    #[test]
    fn a_low_reed_struck_on_a_voice_still_sounding_plays_its_own_note() {
        for (choice, pitch) in [(4.0, 48), (5.0, 24), (5.0, 31)] {
            let alone =
                reed(choice, 48_000.0, 256).render(96_000, &[NoteEvent::note_on(0, pitch, 0.7)]);
            // Twelve held keys, a thirteenth, and then the twelve let go.
            let chord = (pitch + 8)..(pitch + 20);
            let events: Vec<_> = chord
                .clone()
                .map(|key| NoteEvent::note_on(0, key, 0.7))
                .chain([NoteEvent::note_on(24_000, pitch, 0.7)])
                .chain(chord.map(|key| off(26_000, key)))
                .collect();
            let mut rig = reed(choice, 48_000.0, 256);
            rig.set_param("legato", 0.0);
            let stolen = rig.render(120_000, &events);
            let read = |samples| harmonics(samples, 48_000.0, pitch, 16).0;
            let far = apart(&read(&alone[48_000..]), &read(&stolen[72_000..]));
            assert!(far < 4.0, "{choice} {pitch}: {far} dB");
        }
    }

    #[test]
    fn a_contrabassoon_has_breath_for_a_long_loud_note() {
        // It takes no more air than four litres in ten seconds: a bassoon's loudest measured flow is
        // 0.42 litres a second (Grothe).
        let mut rig = reed(5.0, 48_000.0, 256);
        rig.set_param("breathing", 1.0);
        let audio = rig.render(12 * 48_000, &[NoteEvent::note_on(0, 22, 1.0)]);
        let settled = rms(&audio[48_000..96_000]);
        for (at, part) in audio[96_000..].chunks(9_600).enumerate() {
            assert!(rms(part) > 0.5 * settled, "{at}: {} {settled}", rms(part));
        }
    }

    #[test]
    fn the_keys_of_the_low_reeds_land_lower_than_a_clarinets() {
        let thud = |choice: f32| {
            let play = |noise: f32| {
                let mut rig = reed(choice, 48_000.0, 256);
                rig.set_param("key_noise", noise);
                let events = [
                    NoteEvent::note_on(0, 55, 0.5),
                    NoteEvent::note_on(9_600, 58, 0.5),
                ];
                rig.render(19_200, &events)
            };
            let keys: Vec<f32> = play(1.0)
                .iter()
                .zip(play(0.0))
                .map(|(with, without)| with - without)
                .collect();
            goertzel(&keys, 48_000.0, 1_500.0) / goertzel(&keys, 48_000.0, 2_400.0)
        };
        let clarinet = thud(0.0);
        for low in [4.0, 5.0] {
            assert!(
                thud(low) > 2.0 * clarinet,
                "{low}: {} {clarinet}",
                thud(low)
            );
        }
    }

    #[test]
    fn a_contrabassoon_slurred_far_down_is_there_in_time() {
        // Drawn out no faster than the wave runs through it, the bore would take a tenth of a second
        // to be an octave longer.
        for pitch in [22, 24, 29] {
            let read = |samples: &[f32], began: usize| {
                harmonics(&samples[began + 3_360..began + 12_960], 48_000.0, pitch, 12).0
            };
            let tongued =
                reed(5.0, 48_000.0, 256).render(24_000, &[NoteEvent::note_on(0, pitch, 0.7)]);
            let events = [
                NoteEvent::note_on(0, pitch + 17, 0.7),
                NoteEvent::note_on(24_000, pitch, 0.7),
                off(24_480, pitch + 17),
            ];
            let slurred = reed(5.0, 48_000.0, 256).render(48_000, &events);
            let far = apart(&read(&tongued, 0), &read(&slurred, 24_000));
            assert!(far < 4.0, "{pitch}: {far} dB");
        }
    }

    #[test]
    fn a_low_contrabassoon_is_tongued_without_a_thump_and_attack_fades_it_in() {
        for rate in [44_100.0, 192_000.0] {
            let frame = |ms: usize| ms * rate as usize / 1_000;
            for pitch in [21, 24, 27, 30, 34] {
                let start = |attack: f32| {
                    let mut rig = reed(5.0, rate, 256);
                    rig.set_param("attack", attack);
                    let audio = rig.render(frame(1_600), &[NoteEvent::note_on(0, pitch, 1.0)]);
                    let settled = &audio[frame(1_200)..];
                    let over = peak(&audio[..frame(60)]) / peak(settled);
                    (over, rms(&audio[..frame(100)]) / rms(settled))
                };
                let ((over, quick), (_, slow)) = (start(0.02), start(0.3));
                assert!(
                    over < 1.26,
                    "{pitch} at {rate}: {over} times the settled peak"
                );
                assert!(
                    quick > 0.5 && slow < 0.35,
                    "{pitch} at {rate}: {quick} {slow}"
                );
            }
        }
    }

    #[test]
    fn a_contrabassoon_settles_on_one_motion_however_the_note_is_reached() {
        for pitch in [22, 24, 26, 31] {
            // The lowest four go on settling for seconds: read each as long after it began.
            let read = |samples: &[f32], began: usize| {
                let from = began + 40_000;
                harmonics(&samples[from..from + 48_000], 48_000.0, pitch, 16).0
            };
            let tongued = read(
                &reed(5.0, 48_000.0, 256).render(108_000, &[NoteEvent::note_on(0, pitch, 0.7)]),
                0,
            );
            // Down by two, five and twelve semitones, at three moments of the old note's period.
            for (from, phase) in [2, 5, 12]
                .into_iter()
                .flat_map(|down| (0..3).map(move |phase| (pitch + down, phase)))
            {
                let at = 19_200 + (f64::from(phase) * 16_000.0 / hz(from)) as usize;
                let events = [
                    NoteEvent::note_on(0, from, 0.7),
                    NoteEvent::note_on(at as u32, pitch, 0.7),
                    off(at + 500, from),
                ];
                let slurred = read(&reed(5.0, 48_000.0, 256).render(110_000, &events), at);
                let far = apart(&tongued, &slurred);
                assert!(far < 4.0, "{from} to {pitch}, {phase}: {far} dB");
            }
            // The breath gone and back again under a held key.
            let breath = |frame: u32, value: f32| NoteEvent::Controller {
                frame,
                number: 2,
                value,
            };
            let events = [
                NoteEvent::note_on(0, pitch, 0.7),
                breath(19_200, 0.0),
                breath(28_800, 1.0),
            ];
            let again = read(&reed(5.0, 48_000.0, 256).render(120_000, &events), 28_800);
            let far = apart(&tongued, &again);
            assert!(far < 4.0, "{pitch} after a breath: {far} dB");
            // A wind controller: the key first, then the breath in a twentieth and a tenth of a second.
            for ramp in [2_400, 4_800] {
                let step = |step: usize| breath((step * ramp / 20) as u32, 0.04 * step as f32);
                let events: Vec<_> = [step(0), NoteEvent::note_on(1, pitch, 0.9)]
                    .into_iter()
                    .chain((1..=20).map(step))
                    .collect();
                let blown = reed(5.0, 48_000.0, 256).render(108_000, &events);
                let far = apart(&tongued, &read(&blown, 0));
                assert!(far < 4.0, "{pitch} over {ramp}: {far} dB");
                let (early, settled) = (rms(&blown[7_200..9_600]), rms(&blown[72_000..]));
                assert!(
                    early > 0.7 * settled,
                    "{pitch} over {ramp}: {early} {settled}"
                );
            }
        }
    }

    #[test]
    fn a_slur_to_another_breath_does_not_burst() {
        // The new note may come at any moment of the old one's period.
        for (choice, pitches, limit) in [
            (4.0, [36, 60, 76], 1.26),
            (5.0, [24, 34, 43], 1.45),
            (6.0, [57, 69, 91], 1.15),
        ] {
            for rate in [44_100.0, 192_000.0] {
                for (pitch, phase, (from, to)) in pitches
                    .iter()
                    .flat_map(|pitch| (0..12).map(move |phase| (*pitch, phase)))
                    .flat_map(|(pitch, phase)| {
                        [(1.0, 0.3), (0.3, 1.0)].map(|breaths| (pitch, phase, breaths))
                    })
                {
                    let frame = |seconds: f64| (seconds * rate) as usize;
                    let at = frame(0.5 + f64::from(phase) / 12.0 / hz(pitch));
                    let audio = reed(choice, rate, 256).render(
                        at + frame(0.6),
                        &[
                            NoteEvent::note_on(0, pitch, from),
                            NoteEvent::note_on(at as u32, pitch + 2, to),
                            off(at + 480, pitch),
                        ],
                    );
                    let settled =
                        peak(&audio[at - frame(0.15)..at]).max(peak(&audio[at + frame(0.45)..]));
                    let burst = peak(&audio[at..at + frame(0.3)]) / settled;
                    assert!(
                        burst < limit,
                        "{choice} {pitch} at {rate}, {phase}: {burst}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_high_bass_clarinet_sounds_its_octave_and_a_low_reed_its_breath() {
        // Iowa MIS: 20 dB under the fundamental up to E5, level with it from F5 up, where the
        // fingering changes.
        for (pitch, range) in [(72, -40.0..-12.0), (79, -9.0..5.0)] {
            let audio = held(4.0, 48_000.0, pitch, 0.65);
            let (levels, _) = harmonics(&audio, 48_000.0, pitch, 4);
            let octave = levels[1] - levels[0];
            assert!(range.contains(&octave), "{pitch}: {octave} dB");
        }
        // Air between the harmonics from 100 Hz to 1 kHz over the strongest of them, in half a
        // second: a guard on what was fitted, give or take 6 dB.
        for (choice, pitch, fitted) in [(4.0, 40, -66.0), (5.0, 26, -55.0)] {
            let audio = held(choice, 48_000.0, pitch, 0.3);
            let shaped = windowed(&audio);
            let at = |n: f64| goertzel(&shaped, 48_000.0, n * hz(pitch)).powi(2);
            let count = (1_000.0 / hz(pitch)) as usize;
            let strongest = (1..=count).map(|n| at(n as f64)).fold(0.0, f64::max);
            let between = (2..count).map(|n| at(n as f64 + 0.5)).sum::<f64>() / (count - 2) as f64;
            let air = 10.0 * (between / strongest).log10();
            assert!((air - fitted).abs() < 6.0, "{choice}: {air} dB");
        }
    }

    #[test]
    fn the_later_reeds_take_no_memory_when_every_voice_is_stolen() {
        for (choice, low, _) in LATER {
            let mut instrument = reed(choice, 48_000.0, 256).instrument;
            instrument.set_param_by_key("legato", 0.0);
            let mut buffer = AudioBuffer::stereo(256, 48_000.0);
            let context = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
            let allocations = count_allocations(|| {
                for (step, pitch) in (low..low + 30).enumerate() {
                    instrument.set_param_by_key("release", 0.01 + 0.1 * step as f32);
                    instrument.set_param_by_key("pressure", 0.03 * step as f32);
                    let note = [NoteEvent::note_on(7, pitch, 0.8)];
                    instrument.process(&note, &mut buffer, &context);
                }
            });
            assert_eq!(allocations, 0, "{choice}");
            assert_eq!(instrument.active_voices(), 12, "{choice}");
        }
    }

    #[test]
    fn the_later_reeds_do_not_depend_on_the_block_size_and_stay_bounded_at_every_setting() {
        for (choice, low, high) in LATER {
            let play = |rig: &mut Rig| {
                for key in ["technique", "breathing", "breath_noise", "key_noise"] {
                    rig.set_param(key, 1.0);
                }
                rig.render(
                    60_000,
                    &[
                        NoteEvent::note_on(100, low, 0.7),
                        NoteEvent::note_on(20_000, low + 7, 0.9),
                        NoteEvent::NoteOff {
                            frame: 21_000,
                            key: low,
                        },
                        NoteEvent::NoteOff {
                            frame: 50_000,
                            key: low + 7,
                        },
                    ],
                )
            };
            let reference = play(&mut reed(choice, 48_000.0, 1_024));
            for block in [1, 64, 250] {
                assert!(
                    play(&mut reed(choice, 48_000.0, block)) == reference,
                    "{choice} {block}"
                );
            }
            // Any key at all, at the rate and quality that leave the bore the fewest samples.
            for pitch in (0..=127).step_by(5).chain([111, 119, 127]) {
                let mut rig = reed(choice, 44_100.0, 256);
                rig.set_param("quality", 0.0);
                let audio = rig.render(8_820, &[NoteEvent::note_on(0, pitch, 1.0)]);
                assert!(peak(&audio) < 4.0, "{choice} {pitch}: {}", peak(&audio));
            }
            for rate in [44_100.0, 192_000.0] {
                for (pressure, stiffness) in [(0.0, 1.0), (1.0, 0.0), (1.0, 1.0)] {
                    let mut rig = reed(choice, rate, 256);
                    for (key, value) in [
                        ("pressure", pressure),
                        ("reed_stiffness", stiffness),
                        ("breath_noise", 1.0),
                        ("attack", 0.001),
                        ("release", 0.01),
                    ] {
                        rig.set_param(key, value);
                    }
                    let frames = (0.4 * rate) as usize;
                    for pitch in [low, high] {
                        let audio = rig.render(frames, &[NoteEvent::note_on(0, pitch, 1.0)]);
                        assert!(
                            peak(&audio) < 4.0,
                            "{choice} {pitch} at {rate}: {}",
                            peak(&audio)
                        );
                        assert!(audio.iter().all(|sample| sample.is_finite()));
                    }
                }
            }
        }
    }
}
