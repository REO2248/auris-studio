//! The small percussion of the concert kit: temple blocks, finger cymbals, an anvil, a whip, a
//! ratchet, a guiro and a vibraslap.

use auris_core::ParamDescriptor;
use auris_core::ParamUnit;
use auris_core::motion::MotionVoice;

use super::{Pad, Section, held, pad};
use crate::ParamBank;
use crate::physical::{Note, Performance, Quality};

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

/// The section and its eleven bodies.
pub(super) struct Small;

impl Small {
    pub(super) fn new() -> Self {
        Self
    }
}

impl Section for Small {
    fn prepare(&mut self, _rate: f32) {}
    fn reset(&mut self) {}
    fn configure(&mut self, _params: &ParamBank, _first: u32) {}
    fn perform(&mut self, _performance: &Performance) {}
    fn strike(&mut self, _pad: &'static Pad, _note: &Note, _goes_on: bool, _quality: Quality) {}
    fn release(&mut self, _body: usize) {}
    fn silence(&mut self, _body: usize) {}
    fn render(&mut self, _mid: &mut [f32], _side: &mut [f32], _tick: bool) {}
    fn level(&self, _body: usize) -> f32 {
        0.0
    }
    fn observe(&self, _body: usize, _picture: &mut MotionVoice) {}
}
