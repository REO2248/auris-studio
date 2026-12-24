//! The concert percussion kit: the instruments at the back of an orchestra that have no pitch
//! of their own to play, one under each pad.
//!
//! A kit's bodies are not its voices. A tam-tam struck twice is one tam-tam, so a body belongs
//! to a [`Section`] of the kit and rings on whatever becomes of the notes; a voice is only a
//! stroke, or a roll for as long as its key is down. This file is what the three sections share:
//! which key is which pad, which voice speaks for a body, when a roll ends, and the map a drum
//! track starts with. Everything that sounds is in the sections.
//!
//! # How loud the pads are to one another
//!
//! No published measurement gives these instruments' levels side by side, so a body is set by the
//! loudness of its loudest 400 ms, K-weighted, struck at velocity 0.8 with the controls at rest:
//!
//! | Rule | Bodies |
//! |---|---|
//! | As loud as a djembe tone, the kit's reference | djembe, both timbales, tenor drum, each temple block, finger cymbals, whip, ratchet, guiro, vibraslap |
//! | Four decibels louder, to stand out of an ensemble [assumed] | tam-tam, field drum, anvil |
//!
//! What is set is the pad that plays the body plainly, or the mean of the two where neither is
//! the plain one: the anvil's face and horn, the guiro's short and long stroke. Every other
//! stroke on a body, the rolls among them, keeps the level the model gives it against that one.

use auris_core::motion::MotionVoice;
use auris_core::{DrumMap, DrumRole, ParamDescriptor};

use super::{Engine, Note, Performance, Quality};
use crate::ParamBank;

mod drums;
mod metal;
mod small;

/// One pad. Two strokes on one thing name the same body.
#[derive(Debug)]
pub(super) struct Pad {
    pub key: u8,
    /// The pad's name in the drum editor.
    pub name: &'static str,
    /// Which of its section's bodies, from zero.
    pub body: u8,
    /// Which of the ways to play that body; the section's own numbering.
    pub stroke: u8,
    /// Whether the stroke goes on for as long as the key is down.
    pub held: bool,
}

/// A pad that is one stroke.
const fn pad(key: u8, name: &'static str, body: u8, stroke: u8) -> Pad {
    Pad {
        key,
        name,
        body,
        stroke,
        held: false,
    }
}

/// A pad that rolls, or turns, until its key comes up.
const fn held(key: u8, name: &'static str, body: u8, stroke: u8) -> Pad {
    Pad {
        key,
        name,
        body,
        stroke,
        held: true,
    }
}

/// Controls every section reads. A section's own begin at `first`.
pub(super) const HARDNESS: u32 = 0;
pub(super) const DAMPING: u32 = 1;
pub(super) const ROLL_RATE: u32 = 2;
/// How many of them there are: the first section's own controls begin here.
const SHARED: u32 = 3;

/// Some of the kit's bodies and everything that makes them sound.
///
/// Bodies are numbered from zero within the section. All but `prepare` run on the audio thread
/// and allocate nothing.
pub(super) trait Section: Send {
    /// Sizes everything for `rate`. The only method that allocates.
    fn prepare(&mut self, rate: f32);
    /// Silences everything at once.
    fn reset(&mut self);
    /// Reads the shared controls and the section's own, which begin at `first`. Also called
    /// before `prepare`, and for every step of an automated control: scale tables, never solve.
    fn configure(&mut self, params: &ParamBank, first: u32);
    fn perform(&mut self, performance: &Performance);
    /// Plays `pad`. `goes_on`: this held pad was already rolling, so take the new velocity on
    /// the same clock and make no attack. `level` must be above zero from here on.
    fn strike(&mut self, pad: &'static Pad, note: &Note, goes_on: bool, quality: Quality);
    /// The roll on `body` ends here; the body rings on.
    fn release(&mut self, body: usize);
    /// Fades `body` out within two milliseconds and then clears it.
    fn silence(&mut self, body: usize);
    /// Adds every body to `mid` and `side`, each on its own seat: at most
    /// [`TICK`](super::TICK) samples. `tick` marks a block that starts on the control clock.
    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool);
    /// How loud `body` is: zero asleep, and at least 1e-6 while anything rings or is pending.
    fn level(&self, body: usize) -> f32;
    /// Fills in the picture of `body`.
    fn observe(&self, body: usize, picture: &mut MotionVoice);
}

/// What the shell needs to know of a section before it is built.
pub(super) struct Part {
    pub pads: &'static [Pad],
    pub bodies: usize,
    pub descriptors: fn(first: u32) -> Vec<ParamDescriptor>,
    pub new: fn() -> Box<dyn Section>,
}

const METAL: Part = Part {
    pads: metal::PADS,
    bodies: metal::BODIES,
    descriptors: metal::descriptors,
    new: || Box::new(metal::Metal::new()),
};
const DRUMS: Part = Part {
    pads: drums::PADS,
    bodies: drums::BODIES,
    descriptors: drums::descriptors,
    new: || Box::new(drums::Drums::new()),
};
const SMALL: Part = Part {
    pads: small::PADS,
    bodies: small::BODIES,
    descriptors: small::descriptors,
    new: || Box::new(small::Small::new()),
};

/// The kit's sections, in the order their controls come.
const PARTS: &[Part] = &[METAL, DRUMS, SMALL];

/// The pads a written beat plays: djembe bass, field drum, timbale shell and low timbale.
const ROLES: [(DrumRole, u8); 4] = [
    (DrumRole::Kick, 24),
    (DrumRole::Snare, 29),
    (DrumRole::ClosedHat, 28),
    (DrumRole::Tom, 66),
];

/// Seconds after a held key comes up in which the same roll can still be taken on without a new
/// attack: neighbouring cells painted in the drum editor make one roll.
const GRACE: f32 = 0.030;

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    controls(PARTS)
}

fn controls(parts: &[Part]) -> Vec<ParamDescriptor> {
    let mut all = vec![
        ParamDescriptor::percent(HARDNESS, "hardness", "Beater Hardness", 0.5),
        ParamDescriptor::percent(DAMPING, "damping", "Damping", 0.0),
        ParamDescriptor::new(ROLL_RATE, "roll_rate", "Roll Rate", 0.5, 2.0, 1.0),
    ];
    for part in parts {
        all.extend((part.descriptors)(all.len() as u32));
    }
    all
}

/// A named lane for every pad, from the lowest key, and the roles. Builds a new map every time:
/// never for the audio thread.
pub(super) fn drum_map() -> DrumMap {
    let mut pads: Vec<&Pad> = PARTS.iter().flat_map(|part| part.pads).collect();
    pads.sort_by_key(|pad| pad.key);
    let mut map = DrumMap::default();
    for pad in pads {
        map.add_lane(pad.key, pad.name);
    }
    for (role, key) in ROLES {
        if let Some(lane) = map.lanes.iter_mut().find(|lane| lane.note == key) {
            lane.roles.insert(role);
        }
    }
    map.sync_voices_from_lanes();
    map
}

/// Where a key's stroke goes.
#[derive(Clone, Copy)]
struct Place {
    section: usize,
    pad: &'static Pad,
    /// The body's number in the whole kit.
    body: usize,
}

/// One stroke, or one held roll.
#[derive(Clone, Copy, Default)]
struct Voice {
    body: Option<usize>,
    /// Its key is still down, which matters to a roll and to the picture.
    down: bool,
    /// It is the roll of a held pad.
    rolls: bool,
}

impl Voice {
    fn is_rolling(&self) -> bool {
        self.rolls && self.down
    }
}

/// A body as the voices see it.
#[derive(Clone, Copy, Default)]
struct Body {
    section: usize,
    /// Its number within the section.
    at: usize,
    /// The voice that struck it last.
    newest: Option<usize>,
    roll: Option<Roll>,
}

#[derive(Clone, Copy)]
struct Roll {
    owner: usize,
    /// Samples until the roll ends, once its key has come up.
    grace: Option<usize>,
}

struct Seated {
    section: Box<dyn Section>,
    /// The first of its own controls.
    first: u32,
}

/// The kit: its sections, and which voice stands for what.
pub(super) struct Concert {
    rate: f32,
    sections: Vec<Seated>,
    places: [Option<Place>; 128],
    bodies: Vec<Body>,
    voices: Vec<Voice>,
}

impl Concert {
    pub(super) fn new() -> Self {
        Self::with(PARTS)
    }

    fn with(parts: &'static [Part]) -> Self {
        let mut kit = Self {
            rate: 48_000.0,
            sections: Vec::new(),
            places: [None; 128],
            bodies: Vec::new(),
            voices: Vec::new(),
        };
        let mut first = SHARED;
        for (section, part) in parts.iter().enumerate() {
            for pad in part.pads {
                if let Some(place) = kit.places.get_mut(usize::from(pad.key)) {
                    *place = Some(Place {
                        section,
                        pad,
                        body: kit.bodies.len() + usize::from(pad.body),
                    });
                }
            }
            kit.bodies.extend((0..part.bodies).map(|at| Body {
                section,
                at,
                ..Body::default()
            }));
            kit.sections.push(Seated {
                section: (part.new)(),
                first,
            });
            first += (part.descriptors)(first).len() as u32;
        }
        kit
    }

    /// Whether `voice` reports its body's level: the last to strike it, or a roll whose key is
    /// still down, which must keep its voice or its key-up would end somebody else's.
    fn speaks(&self, voice: usize) -> Option<Body> {
        let state = self.voices.get(voice)?;
        let body = *self.bodies.get(state.body?)?;
        (body.newest == Some(voice) || state.is_rolling()).then_some(body)
    }

    /// Takes `voice` off the body it last played, before it plays `next`. A `stolen` voice was
    /// still sounding: what it alone stood for is faded out.
    fn leave(&mut self, voice: usize, next: usize, stolen: bool) {
        let Some(slot) = self.voices.get_mut(voice) else {
            return;
        };
        let Some(old) = std::mem::take(slot).body else {
            return;
        };
        let heir = self
            .voices
            .iter()
            .position(|other| other.body == Some(old) && other.is_rolling());
        let Some(body) = self.bodies.get_mut(old) else {
            return;
        };
        let Some(Seated { section, .. }) = self.sections.get_mut(body.section) else {
            return;
        };
        if body.roll.is_some_and(|roll| roll.owner == voice) {
            body.roll = None;
            section.release(body.at);
        }
        if body.newest == Some(voice) {
            body.newest = heir;
            if heir.is_none() && stolen && old != next {
                section.silence(body.at);
            }
        }
    }
}

impl Engine for Concert {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = vec![Voice::default(); voices];
        for Seated { section, .. } in &mut self.sections {
            section.prepare(rate);
        }
    }

    fn reset(&mut self) {
        self.voices.fill(Voice::default());
        for body in &mut self.bodies {
            body.newest = None;
            body.roll = None;
        }
        for Seated { section, .. } in &mut self.sections {
            section.reset();
        }
    }

    fn configure(&mut self, params: &ParamBank) {
        for Seated { section, first } in &mut self.sections {
            section.configure(params, *first);
        }
    }

    fn answers(&self, key: u8) -> bool {
        self.places
            .get(usize::from(key))
            .is_some_and(Option::is_some)
    }

    fn start(&mut self, voice: usize, note: &Note, quality: Quality) {
        let Some(place) = self.places.get(usize::from(note.key)).copied().flatten() else {
            return;
        };
        let goes_on = place.pad.held && {
            // Taken over before its last owner is let go, so the clock never stops.
            let roll = self
                .bodies
                .get_mut(place.body)
                .and_then(|body| body.roll.as_mut());
            roll.is_some_and(|roll| {
                *roll = Roll {
                    owner: usize::MAX,
                    grace: None,
                };
                true
            })
        };
        self.leave(voice, place.body, note.stolen);
        if let Some(slot) = self.voices.get_mut(voice) {
            *slot = Voice {
                body: Some(place.body),
                down: true,
                rolls: place.pad.held,
            };
        }
        let Some(body) = self.bodies.get_mut(place.body) else {
            return;
        };
        body.newest = Some(voice);
        if place.pad.held {
            body.roll = Some(Roll {
                owner: voice,
                grace: None,
            });
        }
        if let Some(Seated { section, .. }) = self.sections.get_mut(place.section) {
            section.strike(place.pad, note, goes_on, quality);
        }
    }

    fn stop(&mut self, voice: usize) {
        let Some(slot) = self.voices.get_mut(voice) else {
            return;
        };
        if !std::mem::take(&mut slot.down) || !slot.rolls {
            return;
        }
        let body = slot.body.and_then(|body| self.bodies.get_mut(body));
        if let Some(roll) = body.and_then(|body| body.roll.as_mut())
            && roll.owner == voice
        {
            roll.grace = Some(((GRACE * self.rate).round() as usize).max(1));
        }
    }

    fn silence(&mut self, voice: usize) {
        self.leave(voice, usize::MAX, true);
    }

    fn hush(&mut self) {
        self.voices.fill(Voice::default());
        for body in &mut self.bodies {
            let Some(Seated { section, .. }) = self.sections.get_mut(body.section) else {
                continue;
            };
            if body.roll.take().is_some() {
                section.release(body.at);
            }
            body.newest = None;
            section.silence(body.at);
        }
    }

    fn perform(&mut self, performance: &Performance) {
        for Seated { section, .. } in &mut self.sections {
            section.perform(performance);
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let end = mid.len().min(side.len());
        let mut at = 0;
        while at < end {
            // A roll ends on its own sample wherever the block does.
            let count = self
                .bodies
                .iter()
                .filter_map(|body| body.roll?.grace)
                .fold(end - at, usize::min);
            for Seated { section, .. } in &mut self.sections {
                section.render(
                    &mut mid[at..at + count],
                    &mut side[at..at + count],
                    tick && at == 0,
                );
            }
            at += count;
            for body in &mut self.bodies {
                let Some(Roll {
                    grace: Some(left), ..
                }) = &mut body.roll
                else {
                    continue;
                };
                *left -= count;
                if *left == 0 {
                    body.roll = None;
                    if let Some(Seated { section, .. }) = self.sections.get_mut(body.section) {
                        section.release(body.at);
                    }
                }
            }
        }
    }

    fn level(&self, voice: usize) -> f32 {
        self.speaks(voice).map_or(0.0, |body| {
            self.sections
                .get(body.section)
                .map_or(0.0, |seated| seated.section.level(body.at))
        })
    }

    fn is_held(&self, voice: usize) -> bool {
        self.voices.get(voice).is_some_and(|voice| voice.down)
    }

    fn observe(&self, voice: usize, picture: &mut MotionVoice) {
        if let Some(body) = self.speaks(voice)
            && let Some(seated) = self.sections.get(body.section)
        {
            seated.section.observe(body.at, picture);
        }
    }
}

/// A kit of `parts` alone in the shell of a finished instrument, with their controls by key:
/// what a section is tested in before the kit is registered. The shell is the timpani's, so it
/// has eight voices and that model's normalization.
#[cfg(test)]
fn instrument(parts: &'static [Part]) -> super::Physical {
    let mut kit = super::Physical::new(super::Model::Timpani);
    let mut all = controls(parts);
    let own = all.len() as u32;
    // Level, width and quality, which the shell puts after an instrument's own.
    let shell = kit.params.descriptors();
    all.extend_from_slice(&shell[shell.len() - 3..]);
    for (index, descriptor) in all.iter_mut().enumerate() {
        descriptor.id = auris_core::ParamId(index as u32);
    }
    kit.params = ParamBank::new(all);
    (kit.level_param, kit.width_param, kit.quality_param) = (own, own + 1, own + 2);
    kit.legato_param = None;
    kit.engine = Box::new(Concert::with(parts));
    kit.engine.configure(&kit.params);
    kit
}

#[cfg(test)]
mod tests;
