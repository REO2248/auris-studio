//! What each instrument of the section is made of: its modes, what strikes it and how loud it
//! stands. Bodies are in SI units with modes of unit mass, so a phasor's square is twice an
//! energy in joules and what is heard is the pressure in pascals a metre away, before the trims.
//!
//! Frequencies and decay rates are measured ones where a recording or a paper had them: the
//! temple blocks from Wang et al., the finger cymbals, the anvil, the whip's bands, the ratchet
//! and the vibraslap from the CC0 recordings of the Versilian Community Sample Library, the
//! guiro from those of the University of Iowa. Shapes at the struck point, the share of the loss
//! that is sound, and most of the masses are assumed.

use super::body::Mode;
use super::strike::Beater;
use super::{ANVIL, CYMBALS, GUIRO, RATCHET, TEMPLE, VIBRASLAP, WHIP};
use crate::physical::body::seeded;

/// Pressure a metre away from a mode of unit energy that loses one neper a second to the air
/// alone: `sqrt(2 rho c / 4 pi)`. No mode can be heard better than this times the root of its
/// whole loss.
pub(super) const HEARD: f32 = 8.1;
/// Decibels a second to nepers a second.
const NEPER: f32 = 8.686;
/// Seeds of what is uneven in an instrument, the same in every project.
const UNEVEN: u32 = 0x5EED_0001;

/// A number from minus one to one.
pub(super) fn either_side(seed: u32, index: u32) -> f32 {
    2.0 * seeded(seed, index) - 1.0
}

pub(super) const TEMPLE_BLOCKS: [(f32, f32); 5] = [
    (425.0, 18.7),
    (525.0, 24.8),
    (606.0, 27.7),
    (647.0, 27.0),
    (831.0, 14.8),
];

/// A temple block: its note, the slot's second line close above, and two of the shell's.
fn temple(index: usize) -> Vec<Mode> {
    let (hz, nepers) = TEMPLE_BLOCKS[index];
    let hear = HEARD * (0.55 * nepers).sqrt();
    [
        (1.0, 1.0, 4.0, 1.0),
        (1.15, 1.25, 4.0, 0.8),
        (2.65, 2.6, 3.0, -0.25),
        (4.1, 4.0, 3.0, 0.15),
    ]
    .map(|(ratio, loss, push, heard)| Mode {
        hz: hz * ratio,
        nepers: nepers * loss,
        push,
        hear: hear * heard,
    })
    .to_vec()
}

/// Two bronze discs, each mode of each a pair, sounding a little apart. Both are driven by the
/// one contact between them.
fn finger_cymbals() -> Vec<Mode> {
    [
        (3077.0, 2.0),
        (3094.0, 2.0),
        (6704.0, 1.9),
        (6736.0, 1.9),
        (9293.0, 1.8),
        (10709.0, 1.7),
        (3171.0, 2.0),
        (3186.0, 2.0),
        (6895.0, 1.9),
        (6919.0, 1.9),
        (9560.0, 1.8),
        (10722.0, 1.7),
    ]
    .map(|(hz, shape): (f32, f32)| {
        let nepers = 19.6 * (hz / 4_000.0).powf(2.1) / NEPER;
        Mode {
            hz,
            nepers,
            push: shape / 0.064_f32.sqrt(),
            hear: HEARD * (0.5 * nepers).sqrt(),
        }
    })
    .to_vec()
}

const ANVIL_HZ: [f32; 17] = [
    1245.0, 2904.0, 3964.0, 4932.0, 5265.0, 5612.0, 5631.0, 5802.0, 6093.0, 6990.0, 7021.0, 8889.0,
    9646.0, 10133.0, 10246.0, 10261.0, 12747.0,
];

/// The anvil struck on its face, spot 0, or on its horn, spot 1: other lines lead, and decay
/// more slowly.
pub(super) fn anvil(spot: usize) -> Vec<Mode> {
    let leading: &[(usize, f32)] = if spot == 0 {
        &[(8, 38.0)]
    } else {
        &[(1, 55.0), (7, 42.0)]
    };
    let seed = UNEVEN + 1 + spot as u32;
    (0..ANVIL_HZ.len())
        .map(|index| {
            let hz = ANVIL_HZ[index];
            let mut shape = 0.35 + 0.35 * seeded(seed, index as u32);
            let mut decibels = 60.0 + 50.0 * seeded(seed, 32 + index as u32);
            if index == 0 {
                shape = 0.25;
            }
            if let Some((_, slow)) = leading.iter().find(|(at, _)| *at == index) {
                (shape, decibels) = (1.7, *slow);
            }
            let nepers = decibels / NEPER;
            Mode {
                hz,
                nepers,
                push: shape / 12.0_f32.sqrt(),
                hear: HEARD * (0.4 * nepers * (hz / 4_000.0).powi(2).min(1.0)).sqrt(),
            }
        })
        .collect()
}

/// The anvil's hammer as a sphere of its mass: radius in metres, and mass.
pub(super) const HAMMER: (f32, f32) = (0.024_8, 0.5);

/// The whip's slats: the bending modes of eight millimetres of maple.
fn slats() -> Vec<Mode> {
    [
        (527.0, 0.06),
        (1451.0, 0.9),
        (2845.0, 1.4),
        (4705.0, 3.0),
        (7031.0, 3.6),
    ]
    .map(|(hz, heard): (f32, f32)| Mode {
        hz,
        nepers: 99.0 * (hz / 527.0).sqrt(),
        push: 3.0,
        hear: HEARD * heard,
    })
    .to_vec()
}

/// Modes set going by impulses given to them directly: hertz, decibels a second, and how well
/// each is heard.
fn rung(rows: &[(f32, f32, f32)]) -> Vec<Mode> {
    rows.iter()
        .map(|(hz, decibels, heard)| Mode {
            hz: *hz,
            nepers: decibels / NEPER,
            push: 1.0,
            hear: HEARD * heard,
        })
        .collect()
}

fn ratchet() -> Vec<Mode> {
    let mut modes = rung(&[
        (780.0, 500.0, 0.12),
        (2150.0, 900.0, 0.35),
        (3900.0, 900.0, 0.8),
        (6300.0, 1000.0, 1.0),
        (8600.0, 1100.0, 1.1),
        (11800.0, 1400.0, 1.4),
    ]);
    for (index, mode) in modes.iter_mut().enumerate() {
        mode.hz *= 1.0 + 0.04 * either_side(UNEVEN + 8, index as u32);
    }
    modes
}

/// The modes of body `body` as it is built, for the first way of striking it.
pub(super) fn modes(body: u8) -> Vec<Mode> {
    match body {
        CYMBALS => finger_cymbals(),
        ANVIL => anvil(0),
        WHIP => slats(),
        RATCHET => ratchet(),
        GUIRO => rung(&[
            (1190.0, 420.0, 0.5),
            (1785.0, 520.0, 1.0),
            (2700.0, 700.0, 0.7),
            (3600.0, 900.0, 0.5),
            (5200.0, 1200.0, 0.35),
        ]),
        VIBRASLAP => rung(&[
            (905.0, 420.0, 0.45),
            (1450.0, 700.0, 0.6),
            (2900.0, 560.0, 1.0),
            (3400.0, 600.0, 1.0),
            (5000.0, 800.0, 1.0),
            (7400.0, 1300.0, 1.7),
            (9500.0, 1500.0, 1.7),
            (12500.0, 1800.0, 1.1),
        ]),
        block => temple(usize::from(block - TEMPLE)),
    }
}

/// How much of the vibraslap's first blow, by the hand or the knee, mode `index` of the box
/// takes, for each newton second.
pub(super) fn slap(index: usize) -> f32 {
    (0.7 + 0.6 * seeded(UNEVEN + 9, index as u32)) / 0.13_f32.sqrt()
}

/// What strikes `body`, for those whose contact is solved.
pub(super) const fn beater(body: u8) -> Option<Beater> {
    match body {
        ..CYMBALS => Some(Beater {
            speed: 3.0,
            mass: 0.03,
            stiffness: 6.0e7,
            exponent: 1.8,
            loss: 0.4,
            fineness: 64.0,
            window: 4.0,
            springs: true,
            metal: false,
        }),
        CYMBALS => Some(Beater {
            speed: 1.5,
            mass: 0.064,
            stiffness: 2.5e9,
            exponent: 1.5,
            loss: 0.0,
            fineness: 128.0,
            window: 6.0,
            springs: false,
            metal: true,
        }),
        ANVIL => Some(Beater {
            speed: 4.0,
            mass: HAMMER.1,
            stiffness: 1.6e10,
            exponent: 1.5,
            loss: 0.0,
            fineness: 64.0,
            window: 4.0,
            springs: false,
            metal: true,
        }),
        _ => None,
    }
}

/// Where `body` stands, from minus one on the left to one on the right.
pub(super) const fn seat(body: u8) -> f32 {
    [
        -0.30, -0.15, 0.0, 0.15, 0.30, 0.40, -0.35, 0.45, -0.45, 0.30, 0.35,
    ][body as usize]
}

/// Decibels from pascals at a metre to the kit's scale. Measured: each is what brings the
/// loudest pad of the body, at full velocity, to its place in the section. The whip stands four
/// decibels under the place it was meant for: it is all crack, and at the loudness of the rest
/// it would go over full scale.
pub(super) const fn trim_db(body: u8) -> f32 {
    [
        -32.4, -32.2, -31.8, -31.2, -27.2, -30.9, -40.7, -44.5, -40.1, -48.5, -18.9,
    ][body as usize]
}
