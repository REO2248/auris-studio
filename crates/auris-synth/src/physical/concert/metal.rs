//! The metal of the concert kit: a tam-tam.

use std::borrow::Cow;

use auris_core::ParamDescriptor;
use auris_core::motion::MotionVoice;

use super::{Pad, Section, held, pad};
use crate::ParamBank;
use crate::physical::{Note, Performance, Quality};

pub(super) const BODIES: usize = 1;

pub(super) const PADS: &[Pad] = &[
    pad(97, "Tam-tam", 0, 0),
    pad(98, "Tam-tam edge", 0, 1),
    held(99, "Tam-tam roll", 0, 2),
    pad(100, "Tam-tam damped", 0, 3),
    pad(101, "Hand on the tam-tam", 0, 4),
];

const SIZES: &[Cow<'static, str>] = &[Cow::Borrowed("Medium"), Cow::Borrowed("Large")];

pub(super) fn descriptors(first: u32) -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(first, "tam_tam", "Tam-tam Size", 0.0, 1.0, 0.0).with_choices(SIZES),
        ParamDescriptor::percent(first + 1, "bloom", "Bloom", 0.5),
    ]
}

/// Not built yet: silent.
pub(super) struct Metal;

impl Metal {
    pub(super) fn new() -> Self {
        Self
    }
}

impl Section for Metal {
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
