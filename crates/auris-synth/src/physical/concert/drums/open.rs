//! The three drums with one skin: two timbales and a djembe.
//!
//! A stroke is a row of a table: how heavy the hand or the stick is, how fast it comes and where
//! its pads land. Whether that is a bass, a tone or a slap is the head's answer.

use std::sync::Arc;

use auris_core::motion::MotionVoice;

use super::bank::{Bank, MODES};
use super::heads::{Bessel, OpenHead};
use super::touch::{GROUPS, Hands, PADS, SLOTS, Throw};
use super::{Body, Controls, draw};
use crate::physical::bars::{Impact, contact_spectrum};
use crate::physical::body::seeded;
use crate::physical::rotors::{Rotor, Rotors, decay_rate, pole};
use crate::physical::{Note, Quality};

pub(super) const TIMBALE_HIGH: OpenHead = OpenHead {
    radius: 0.178,
    density: 0.35,
    stretch: 1.152e6,
    bore: &[(0.0, 0.178), (0.165, 0.178)],
    mouth: 0.61,
    note: 0,
    loss: [0.4, 0.3e-6],
    radiation: 3.0,
    air_seconds: 0.6,
    floor: 1.0,
    mic: [0.10, 0.173, 0.20],
    tension: [
        3073.0, 3476.0, 3937.0, 4466.0, 5078.0, 5788.0, 6620.0, 7606.0, 8791.0, 10247.0, 12095.0,
    ],
};
pub(super) const TIMBALE_LOW: OpenHead = OpenHead {
    radius: 0.190,
    bore: &[(0.0, 0.190), (0.165, 0.190)],
    tension: [
        1735.0, 1954.0, 2202.0, 2483.0, 2801.0, 3163.0, 3575.0, 4046.0, 4585.0, 5206.0, 5924.0,
    ],
    ..TIMBALE_HIGH
};
pub(super) const DJEMBE: OpenHead = OpenHead {
    radius: 0.16,
    density: 0.6,
    stretch: 1.44e6,
    bore: &[
        (0.0, 0.16),
        (0.06, 0.165),
        (0.14, 0.15),
        (0.22, 0.105),
        (0.28, 0.0625),
        (0.38, 0.0625),
        (0.50, 0.085),
        (0.60, 0.12),
    ],
    mouth: 0.82,
    note: 1,
    loss: [1.5, 4.0e-6],
    radiation: 1.0,
    air_seconds: 1.3,
    floor: 2.0,
    mic: [-0.126, 0.15, 0.25],
    tension: [
        7111.0, 8309.0, 9658.0, 11183.0, 12917.0, 14909.0, 17256.0, 20248.0, 26480.0, 32441.0,
        39400.0,
    ],
};

/// Sound that no mode of the head makes: skin and stick themselves. Pascal, the corners of its
/// band in hertz, and seconds of decay.
type Burst = (f32, f32, f32, f32);

/// One way to strike a head.
#[derive(Debug)]
struct Stroke {
    /// Radius and angle, height over the first to land in millimetres, and lump, of each pad.
    pads: &'static [(f32, f32, f64, usize)],
    /// Seconds until each lump lands.
    landing: &'static [f64],
    mass: f64,
    speed: f64,
    pull: f64,
    stiffness: f64,
    rubbing: f64,
    /// How far from stroke to stroke the whole hand wanders along the radius.
    wander: f32,
    /// Whether a touch on the drawn head moves the stroke along the radius.
    follows: bool,
    burst: Option<Burst>,
    /// Strength of the stroke on the shell that comes with it.
    shell: f32,
}

const STICK: Stroke = Stroke {
    pads: &[(0.60, 0.0, 0.0, 0)],
    landing: &[0.0],
    mass: 0.020,
    speed: 5.0,
    pull: -2.0,
    stiffness: 1.2e5,
    rubbing: 0.288,
    wander: 0.03,
    follows: true,
    burst: Some((5.0, 1_000.0, 2_500.0, 0.020)),
    shell: 0.0,
};
/// What the shell gets of a stroke on it, and of a rim shot: the second makes the shell a seventh
/// of the rim shot's own peak.
const ON_THE_SHELL: f32 = 1.0;
const UNDER_THE_RIM: f32 = 0.4;

const HIGH_STROKES: &[Stroke] = &[
    STICK,
    // The mass is what the rim leaves of the stick's at first touch, not the stick's: a fit,
    // like the slap's. The hoop itself is not modelled.
    Stroke {
        pads: &[(0.94, 0.0, 0.0, 0)],
        mass: 0.006,
        speed: 9.0,
        stiffness: 1.0e5,
        wander: 0.01,
        follows: false,
        burst: Some((45.0, 1_500.0, 2_500.0, 0.020)),
        shell: UNDER_THE_RIM,
        ..STICK
    },
];
const LOW_STROKES: &[Stroke] = &[Stroke {
    pads: &[(0.45, 0.0, 0.0, 0)],
    burst: Some((9.0, 1_000.0, 2_500.0, 0.020)),
    ..STICK
}];
const FINGERS: &[f64] = &[0.0, 0.000_2, 0.000_1, 0.000_3];
const DJEMBE_STROKES: &[Stroke] = &[
    // Bass. A palm is not a plate: pads that all land in one sample make a click over the drum,
    // so this one is cupped.
    Stroke {
        pads: &[
            (0.14, 0.400, 0.0, 0),
            (0.14, 1.971, 0.5, 0),
            (0.14, 3.542, 0.2, 0),
            (0.14, 5.112, 0.7, 0),
            (0.34, 1.200, 1.2, 0),
            (0.34, 2.771, 2.4, 0),
            (0.34, 4.342, 1.6, 0),
            (0.34, 5.912, 2.0, 0),
        ],
        landing: &[0.0],
        mass: 0.5,
        speed: 1.6,
        pull: -20.0,
        stiffness: 1.08e4,
        rubbing: 28.8,
        wander: 0.03,
        follows: false,
        burst: None,
        shell: 0.0,
    },
    // Tone: four fingers, each on two pads.
    Stroke {
        pads: &[
            (0.68, -0.33, 0.0, 0),
            (0.92, -0.33, 0.0, 0),
            (0.68, -0.11, 0.0, 1),
            (0.92, -0.11, 0.0, 1),
            (0.68, 0.11, 0.0, 2),
            (0.92, 0.11, 0.0, 2),
            (0.68, 0.33, 0.0, 3),
            (0.92, 0.33, 0.0, 3),
        ],
        landing: FINGERS,
        mass: 0.030,
        speed: 2.2,
        pull: -4.0,
        stiffness: 3.0e4,
        rubbing: 12.0,
        wander: 0.03,
        follows: true,
        burst: None,
        shell: 0.0,
    },
    // Slap: a light, fast fingertip. A heavier one leaves the second mode far under the note.
    Stroke {
        pads: &[
            (0.86, -0.33, 0.0, 0),
            (0.86, -0.11, 0.0, 1),
            (0.86, 0.11, 0.0, 2),
            (0.86, 0.33, 0.0, 3),
        ],
        landing: &[0.0, 0.000_1, 0.000_2, 0.000_05],
        mass: 0.003,
        speed: 8.0,
        pull: -1.5,
        stiffness: 6.0e3,
        rubbing: 2.4,
        wander: 0.03,
        follows: false,
        burst: Some((30.0, 1_500.0, 5_000.0, 0.004)),
        shell: 0.0,
    },
];
/// The stroke of the high timbale that is not on its head.
const SHELL_STROKE: u8 = 2;

/// Seconds per metre by which skin and wood push back harder while they are pressed in.
const LOSS: f64 = 0.4;
/// Decibels between the softest speed of a stroke and its full one.
const RANGE: f32 = 24.0;
/// Outermost radius a pad comes down on.
const EDGE: f32 = 0.95;

/// How much of its full speed a stroke has.
fn strength(velocity: f32) -> f32 {
    10.0_f32.powf(-(1.0 - velocity.clamp(0.0, 1.0)) * RANGE / 20.0)
}

impl Stroke {
    /// The stroke as it leaves the player: as the table has it, but for what `seed` makes
    /// different from the last one.
    fn throw(&self, strength: f32, hardness: f32, touch: Option<f32>, seed: Option<u32>) -> Throw {
        let uneven = |index: u32| seed.map_or(0.0, |seed| 2.0 * seeded(seed, index) - 1.0);
        let firm = f64::from(2.0 * hardness - 1.0);
        let speed = self.speed * f64::from(strength) * (1.0 + 0.05 * f64::from(uneven(0)));
        let moved = touch.filter(|_| self.follows).map_or(0.0, |at| {
            at.clamp(0.1, 0.92) - self.pads.first().map_or(0.0, |pad| pad.0)
        }) + self.wander * uneven(1);
        let turned = 0.05 * uneven(2);
        let mut pads = [(0.0, 0.0, 0.0, 0); PADS];
        for (pad, (radius, angle, high, lump)) in pads.iter_mut().zip(self.pads) {
            *pad = (
                (radius + moved).clamp(0.02, EDGE),
                angle + turned,
                high * 1.0e-3,
                *lump,
            );
        }
        let lumps = self.landing.len();
        let fingers = lumps > 1;
        Throw {
            pads,
            count: self.pads.len(),
            lumps,
            speed: std::array::from_fn(|lump| {
                let own = if fingers {
                    uneven(10 + lump as u32)
                } else {
                    0.0
                };
                (speed * (1.0 + 0.04 * f64::from(own))).min(25.0)
            }),
            landing: std::array::from_fn(|lump| match seed {
                Some(seed) if fingers => 0.000_6 * f64::from(seeded(seed, 20 + lump as u32)),
                _ => self.landing.get(lump).copied().unwrap_or(0.0),
            }),
            mass: self.mass * (-firm).exp2(),
            pull: self.pull * f64::from(strength),
            stiffness: self.stiffness * (2.0 * firm).exp2(),
            rubbing: self.rubbing,
            loss: LOSS,
        }
    }
}

const _: () = assert!(GROUPS >= FINGERS.len());

/// Modes of the high timbale's steel shell, in hertz.
const SHELL: [f32; 24] = [
    1343.0, 910.0, 676.0, 582.0, 594.0, 678.0, 808.0, 970.0, 1156.0, 1364.0, 1593.0, 1840.0,
    2722.0, 2287.0, 1935.0, 1679.0, 1520.0, 1455.0, 1471.0, 1557.0, 1699.0, 1883.0, 2101.0, 2348.0,
];
/// Seconds a wooden tip stays on steel at the middle of the hardness control.
const TAP: f32 = 0.000_13;
/// Pascal at the drum's microphone of the loudest mode a full stroke leaves.
const SHELL_LEVEL: f32 = 1.5;

/// The metal shell of a timbale, struck by the stick.
#[derive(Debug)]
struct Shell {
    rotors: Rotors,
    burst: Impact,
    moving: f32,
    loudest: f32,
}

impl Shell {
    fn new() -> Self {
        let mut rotors = Rotors::default();
        rotors.prepare(SHELL.len());
        Self {
            rotors,
            burst: Impact::default(),
            moving: 0.0,
            loudest: 0.0,
        }
    }

    fn tune(&mut self, damping: f32, rate: f32) {
        for (mode, hz) in SHELL.iter().enumerate() {
            let nepers = decay_rate(0.22 * (700.0 / hz).powf(0.3)) * damping;
            let (cosine, sine) = pole(*hz, nepers, rate);
            self.rotors.set(
                mode,
                Rotor {
                    cosine,
                    sine,
                    drive: 0.0,
                    listen_re: 0.0,
                    listen_im: 1.0,
                },
            );
        }
    }

    fn strike(&mut self, strength: f32, hardness: f32, seed: u32, rate: f32) {
        if self.moving == 0.0 {
            self.rotors.set_len(SHELL.len());
            self.loudest = 0.0;
        }
        let tap = TAP * (1.0 - 2.0 * hardness).exp2();
        for (mode, hz) in SHELL.iter().enumerate() {
            // The instrument's own unevenness, so not the note's seed.
            let level =
                10.0_f32.powf(-0.3 * seeded(0x5e11, mode as u32)) * (hz / 1_000.0).powf(0.3);
            // Heard from the half that starts at nothing: the noise makes the attack.
            // The levels are those of the middle of the control, whose spectrum is in them.
            let colour = contact_spectrum(*hz, tap) / contact_spectrum(*hz, TAP).max(0.03);
            let (re, im) = self.rotors.at(mode);
            self.rotors
                .place(mode, re + SHELL_LEVEL * strength * level * colour, im);
        }
        self.burst.trigger(
            seed,
            0.4 * SHELL_LEVEL * strength * (rate / 48_000.0).sqrt(),
            2_500.0,
            9_000.0,
            0.004,
            rate,
        );
        self.settle();
    }

    fn settle(&mut self) {
        self.moving = self.rotors.settle(1.0e-6);
        self.loudest = self.loudest.max(self.moving);
    }

    fn clear(&mut self) {
        self.rotors.rest();
        self.burst.reset();
        self.moving = 0.0;
        self.loudest = 0.0;
    }
}

/// Joules under which a head is asleep.
const ASLEEP: f32 = 1.0e-12;
/// Joules above which something upstream is broken.
const BROKEN: f32 = 1.0e4;

/// A drum with one head.
pub(super) struct OpenDrum {
    rate: f32,
    strokes: &'static [Stroke],
    /// Modes in Draft, Standard and High.
    sizes: [usize; 3],
    modes: usize,
    bank: Bank,
    hands: Hands,
    burst: Impact,
    shell: Option<Shell>,
    /// What the player asks for, and what the head is tuned to: it waits for hands to leave.
    wanted: (f32, f32),
    hardness: f32,
    tuned: Option<(usize, f32, f32)>,
    energy: f32,
    loudest: f32,
    awake: bool,
    contact: f32,
    blow: f32,
}

impl OpenDrum {
    /// Solves the head. Allocates: only from `prepare`.
    fn new(
        head: &OpenHead,
        strokes: &'static [Stroke],
        standard: usize,
        bessel: &Arc<Bessel>,
        rate: f32,
    ) -> Self {
        Self {
            rate,
            strokes,
            sizes: [48, standard, MODES],
            modes: standard,
            bank: Bank::new(head, bessel, rate),
            hands: Hands::new(SLOTS, rate),
            burst: Impact::default(),
            shell: None,
            wanted: (0.0, 1.0),
            hardness: 0.5,
            tuned: None,
            energy: 0.0,
            loudest: 0.0,
            awake: false,
            contact: 0.0,
            blow: 0.0,
        }
    }

    pub(super) fn timbale_high(bessel: &Arc<Bessel>, rate: f32) -> Self {
        Self {
            shell: Some(Shell::new()),
            ..Self::new(&TIMBALE_HIGH, HIGH_STROKES, 128, bessel, rate)
        }
    }

    pub(super) fn timbale_low(bessel: &Arc<Bessel>, rate: f32) -> Self {
        Self::new(&TIMBALE_LOW, LOW_STROKES, 128, bessel, rate)
    }

    pub(super) fn djembe(bessel: &Arc<Bessel>, rate: f32) -> Self {
        Self::new(&DJEMBE, DJEMBE_STROKES, 96, bessel, rate)
    }

    /// Follows the tuning and damping controls, unless a hand holds the head as it is.
    fn retune(&mut self) {
        let wanted = (self.modes, self.wanted.0, self.wanted.1);
        if self.tuned != Some(wanted) && !self.hands.is_busy() {
            self.bank.tune(wanted.0, wanted.1, wanted.2);
            if let Some(shell) = &mut self.shell {
                shell.tune(wanted.2, self.rate);
            }
            self.tuned = Some(wanted);
        }
    }

    fn tick(&mut self) {
        self.retune();
        self.energy = self.bank.settle();
        if !self.energy.is_finite() || self.energy > BROKEN {
            self.clear();
            return;
        }
        if !self.hands.is_busy() {
            self.bank.glide(self.energy);
        }
        self.loudest = self.loudest.max(self.energy);
        let mut shell = false;
        if let Some(own) = &mut self.shell {
            own.settle();
            shell = own.moving > 0.0 || own.burst.is_active();
        }
        if self.energy < ASLEEP && !self.hands.is_busy() && !self.burst.is_active() && !shell {
            self.clear();
        }
    }
}

impl Body for OpenDrum {
    fn control(&mut self, controls: &Controls) {
        // The head's own losses, up to those of a drum under a cloth.
        self.wanted = (controls.semitones, 1.0 + 4.0 * controls.damping);
        self.hardness = controls.hardness;
    }

    fn strike(&mut self, stroke: u8, note: &Note, _goes_on: bool, quality: Quality) {
        let hardness = self.hardness;
        if !self.awake {
            self.modes = self.sizes[match quality {
                Quality::Draft => 0,
                Quality::Standard => 1,
                Quality::High => 2,
            }];
            self.awake = true;
        }
        self.retune();
        let strength = strength(note.velocity);
        self.blow = strength;
        let mut shell = if stroke == SHELL_STROKE {
            ON_THE_SHELL
        } else {
            0.0
        };
        if self.shell.is_none() || shell == 0.0 {
            let Some(row) = self.strokes.get(usize::from(stroke)) else {
                return;
            };
            let throw = row.throw(strength, hardness, note.touch, Some(note.seed));
            self.contact = throw.pads[0].0;
            self.hands.throw(throw, &self.bank);
            if let Some((level, low, high, decay)) = row.burst {
                let level = level * strength.powf(1.5) * (2.0 * hardness - 1.0).exp2();
                // The burst's noise is as strong per sample at any rate, so louder at a low one.
                let level = level * (self.rate / 48_000.0).sqrt();
                self.burst
                    .trigger(note.seed, level, low, high, decay, self.rate);
            }
            shell = row.shell;
        }
        if let Some(own) = self.shell.as_mut().filter(|_| shell > 0.0) {
            own.strike(shell * strength, hardness, note.seed, self.rate);
        }
    }

    fn clear(&mut self) {
        self.bank.rest();
        self.hands.clear();
        self.burst.reset();
        if let Some(shell) = &mut self.shell {
            shell.clear();
        }
        self.energy = 0.0;
        self.loudest = 0.0;
        self.awake = false;
    }

    fn render(&mut self, out: &mut [f32], tick: Option<f32>) {
        if tick.is_some() {
            self.tick();
        }
        if !self.awake {
            return;
        }
        for sample in out.iter_mut() {
            let direct = if self.hands.is_busy() {
                self.hands.step(&mut self.bank)
            } else {
                self.bank.turn();
                0.0
            };
            *sample += self.bank.listen() + direct + self.burst.next();
        }
        if let Some(shell) = &mut self.shell {
            shell.rotors.ring(out);
            for sample in out {
                *sample += shell.burst.next();
            }
        }
    }

    fn level(&self) -> f32 {
        if !self.awake {
            return 0.0;
        }
        let head = (self.energy / self.loudest.max(ASLEEP)).sqrt();
        let shell = self
            .shell
            .as_ref()
            .map_or(0.0, |shell| shell.moving / shell.loudest.max(1.0e-9));
        head.max(shell).clamp(1.0e-6, 1.0)
    }

    fn observe(&self, picture: &mut MotionVoice) {
        picture.contact = self.contact;
        picture.excitation = if self.hands.is_busy() { 1.0 } else { 0.0 };
        draw(
            picture,
            |radius, angle| self.bank.sketch(radius, angle),
            |mode| self.bank.swing(mode),
        );
        crate::physical::blow_scope(0.003, self.blow, &mut picture.scope);
    }
}

#[cfg(test)]
mod tests;
