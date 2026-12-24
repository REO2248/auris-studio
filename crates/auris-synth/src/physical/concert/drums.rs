//! The drums of the concert kit: a field drum, a tenor drum, two timbales and a djembe.

use std::borrow::Cow;

use auris_core::ParamDescriptor;
use auris_core::ParamUnit;
use auris_core::motion::MotionVoice;

use super::{Pad, Section, held, pad};
use crate::ParamBank;
use crate::physical::{Note, Performance, Quality};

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

/// Not built yet: silent.
pub(super) struct Drums;

impl Drums {
    pub(super) fn new() -> Self {
        Self
    }
}

impl Section for Drums {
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
