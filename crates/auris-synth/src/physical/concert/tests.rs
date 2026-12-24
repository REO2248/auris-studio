//! The rules of the kit's shell, played on a section of plain decaying offsets that writes down
//! what it is told.

use std::cell::RefCell;

use auris_core::NoteEvent;

use super::*;
use crate::physical::{Model, TICK};
use crate::test_support::{Rig, count_allocations, max_step, peak};

const RATE: f64 = 48_000.0;
const BODIES: usize = 10;
const ROLL: u8 = 60;
/// Ten bodies under keys 40 to 49, the first of which also rolls.
const PADS: &[Pad] = &[
    pad(40, "0", 0, 0),
    pad(41, "1", 1, 0),
    pad(42, "2", 2, 0),
    pad(43, "3", 3, 0),
    pad(44, "4", 4, 0),
    pad(45, "5", 5, 0),
    pad(46, "6", 6, 0),
    pad(47, "7", 7, 0),
    pad(48, "8", 8, 0),
    pad(49, "9", 9, 0),
    held(ROLL, "Roll", 0, 1),
];
const BENCH: Part = Part {
    pads: PADS,
    bodies: BODIES,
    descriptors: |_| Vec::new(),
    new: || Box::new(Bench::default()),
};

/// What the section was told, and at which sample.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Told {
    Strike { key: u8, goes_on: bool },
    Release(usize),
    Silence(usize),
}

thread_local! {
    static LOG: RefCell<Vec<(usize, Told)>> = RefCell::default();
}

fn told() -> Vec<(usize, Told)> {
    LOG.take()
}

#[derive(Default)]
struct Bench {
    clock: usize,
    decay: f32,
    fade: f32,
    level: [f32; BODIES],
    rolling: [bool; BODIES],
    /// What each body loses every sample while it is being silenced.
    fading: [f32; BODIES],
}

impl Bench {
    fn tell(&self, what: Told) {
        LOG.with_borrow_mut(|log| log.push((self.clock, what)));
    }
}

impl Section for Bench {
    fn prepare(&mut self, rate: f32) {
        self.decay = (-1.0 / (0.1 * rate)).exp();
        self.fade = 1.0 / (0.002 * rate);
        LOG.with_borrow_mut(|log| log.reserve(4096));
    }
    fn reset(&mut self) {
        *self = Self {
            decay: self.decay,
            fade: self.fade,
            ..Self::default()
        };
    }
    fn configure(&mut self, _params: &ParamBank, _first: u32) {}
    fn perform(&mut self, _performance: &Performance) {}
    fn strike(&mut self, pad: &'static Pad, note: &Note, goes_on: bool, _quality: Quality) {
        let key = pad.key;
        self.tell(Told::Strike { key, goes_on });
        let body = usize::from(pad.body);
        self.fading[body] = 0.0;
        self.level[body] = self.level[body].max(note.velocity);
        self.rolling[body] |= pad.held;
    }
    fn release(&mut self, body: usize) {
        self.tell(Told::Release(body));
        self.rolling[body] = false;
    }
    fn silence(&mut self, body: usize) {
        self.tell(Told::Silence(body));
        self.rolling[body] = false;
        self.fading[body] = self.level[body] * self.fade;
    }
    fn render(&mut self, mid: &mut [f32], side: &mut [f32], _tick: bool) {
        assert!(mid.len() <= TICK && mid.len() == side.len());
        for sample in mid {
            for body in 0..BODIES {
                *sample += self.level[body];
                if self.fading[body] > 0.0 {
                    self.level[body] = (self.level[body] - self.fading[body]).max(0.0);
                } else if !self.rolling[body] {
                    self.level[body] *= self.decay;
                }
                if self.level[body] < 1.0e-4 {
                    self.level[body] = 0.0;
                }
            }
            self.clock += 1;
        }
    }
    fn level(&self, body: usize) -> f32 {
        self.level[body]
    }
    fn observe(&self, _body: usize, _picture: &mut MotionVoice) {}
}

fn on(frame: u32, key: u8) -> NoteEvent {
    NoteEvent::note_on(frame, key, 0.8)
}

fn off(frame: u32, key: u8) -> NoteEvent {
    NoteEvent::NoteOff { frame, key }
}

fn rig(block: usize) -> Rig {
    told();
    Rig::new(Box::new(instrument(&[BENCH])), RATE, block, 2)
}

#[test]
fn a_key_with_no_pad_is_silent_and_takes_no_voice() {
    let mut rig = rig(256);
    for key in 0..=127 {
        rig.instrument.reset();
        let heard = peak(&rig.render(512, &[on(0, key)]));
        let mapped = PADS.iter().any(|pad| pad.key == key);
        assert_eq!(heard > 0.0, mapped, "key {key}");
        assert_eq!(rig.instrument.active_voices(), usize::from(mapped));
    }
}

#[test]
fn the_newest_stroke_speaks_for_its_body() {
    let mut rig = rig(256);
    rig.render(512, &[on(0, 40), off(9, 40), on(100, 40), on(200, 40)]);
    assert_eq!(rig.instrument.active_voices(), 1);
    // Key-up does nothing to a single stroke.
    let strike = Told::Strike {
        key: 40,
        goes_on: false,
    };
    assert_eq!(told(), [(0, strike), (100, strike), (200, strike)]);
}

#[test]
fn a_roll_ends_thirty_milliseconds_after_its_key() {
    for block in [1, 64, 250, 333, 1024] {
        let mut rig = rig(block);
        rig.render(9_600, &[on(5, ROLL), off(1_001, ROLL)]);
        assert_eq!(told()[1..], [(1_001 + 1_440, Told::Release(0))], "{block}");
    }
}

#[test]
fn a_key_struck_again_in_time_goes_on_with_the_roll() {
    let mut rig = rig(256);
    let events = [on(0, ROLL), off(1_000, ROLL), on(2_400, ROLL)];
    rig.render(9_600, &events);
    let strike = |goes_on| Told::Strike { key: ROLL, goes_on };
    assert_eq!(told(), [(0, strike(false)), (2_400, strike(true))]);
    // Too late: the roll is over and this is another.
    let events = [off(0, ROLL), on(1_441, ROLL)];
    rig.render(9_600, &events);
    assert_eq!(
        told(),
        [
            (9_600 + 1_440, Told::Release(0)),
            (9_600 + 1_441, strike(false))
        ]
    );
}

#[test]
fn an_overlapped_key_up_stops_nothing() {
    for later in [on(1, ROLL), on(2_000, ROLL)] {
        let mut rig = rig(256);
        rig.render(9_600, &[on(0, ROLL), later, off(4_000, ROLL)]);
        assert_eq!(told().len(), 2, "the first key-up reached the section");
        assert_eq!(rig.instrument.active_voices(), 1);
        rig.render(9_600, &[off(0, ROLL)]);
        assert_eq!(told(), [(9_600 + 1_440, Told::Release(0))]);
    }
}

#[test]
fn a_roll_survives_a_stroke_on_its_body() {
    let mut rig = rig(256);
    rig.render(48_000, &[on(0, ROLL), on(1_000, 40), off(1_100, 40)]);
    assert_eq!(told().len(), 2);
    assert_eq!(rig.instrument.active_voices(), 2);
    rig.render(9_600, &[off(0, ROLL)]);
    assert_eq!(told(), [(48_000 + 1_440, Told::Release(0))]);
}

#[test]
fn a_stolen_voice_fades_the_body_it_stood_for() {
    let mut rig = rig(256);
    let voices = Model::Timpani.voices() as u8;
    let mut events: Vec<_> = (0..voices)
        .map(|n| on(100 * u32::from(n), 40 + n))
        .collect();
    events.push(on(1_000, 40 + voices));
    let heard = rig.render(4_800, &events);
    // The first struck has died away furthest.
    assert_eq!(told()[usize::from(voices)..][0], (1_000, Told::Silence(0)));
    assert_eq!(rig.instrument.active_voices(), usize::from(voices));
    // Falling, no step is larger than a full body over the two milliseconds of a fade.
    let one = heard[0];
    let after = &heard[1_001..1_200];
    assert!(max_step(after) < 2.0 * one / 96.0, "{}", max_step(after));
}

#[test]
fn a_stolen_roll_ends_and_a_body_struck_again_is_not_faded() {
    let mut rig = rig(256);
    let voices = Model::Timpani.voices();
    // Every voice is a held roll on one body; the oldest is taken for the next on it.
    let events: Vec<_> = (0..=voices as u32).map(|n| on(n * 100, ROLL)).collect();
    rig.render(4_800, &events);
    let log = told();
    assert_eq!(log.len(), voices + 1, "{log:?}");
    // One more stroke takes another of the old ones, which owns nothing.
    rig.render(4_800, &[on(0, 45)]);
    assert_eq!(told().len(), 1);
    assert_eq!(rig.instrument.active_voices(), voices);
}

#[test]
fn stopping_everything_ends_the_rolls() {
    let mut rig = rig(256);
    rig.render(4_800, &[on(0, ROLL), on(0, 45)]);
    told();
    rig.render(9_600, &[NoteEvent::AllNotesOff { frame: 0 }]);
    assert_eq!(told(), [(4_800 + 1_440, Told::Release(0))]);
    rig.render(4_800, &[on(0, ROLL)]);
    told();
    let tail = rig.render(4_800, &[NoteEvent::AllSoundOff { frame: 0 }]);
    let log = told();
    assert_eq!(log[0], (19_200, Told::Release(0)));
    for body in 0..BODIES {
        assert!(log.contains(&(19_200, Told::Silence(body))));
    }
    assert_eq!(log.len(), BODIES + 1);
    assert_eq!(peak(&tail[100..]), 0.0);
    assert_eq!(rig.instrument.active_voices(), 0);
}

#[test]
fn the_shell_is_exact_for_any_block_and_allocates_nothing() {
    let mut events = Vec::new();
    for n in 0..60_u32 {
        events.push(on(n * 331, 40 + (n * 7 % 10) as u8));
        events.push(if n % 5 < 3 {
            on(n * 331 + 17, ROLL)
        } else {
            off(n * 331 + 17, ROLL)
        });
    }
    let mut first = rig(256);
    let reference = first.render(24_000, &events);
    first.instrument.reset();
    assert_eq!(first.render(24_000, &events), reference);
    for block in [1, 64, 250, 333, 1024] {
        assert_eq!(rig(block).render(24_000, &events), reference, "{block}");
    }

    let mut kit = instrument(&[BENCH]);
    use auris_core::{AudioBuffer, Instrument, PrepareContext, ProcessContext};
    kit.prepare(&PrepareContext::new(RATE, 256, 2));
    let mut buffer = AudioBuffer::stereo(256, RATE);
    let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
    let burst: Vec<_> = (0..20)
        .flat_map(|n| [on(n, 40 + (n % 10) as u8), on(n, ROLL), off(n, ROLL)])
        .collect();
    let allocations = count_allocations(|| {
        for _ in 0..20 {
            kit.process(&burst, &mut buffer, &ctx);
        }
    });
    assert_eq!(allocations, 0);
}

#[test]
fn the_whole_key_map_is_there_once() {
    let all = PARTS;
    let mut keys: Vec<u8> = all
        .iter()
        .flat_map(|part| part.pads)
        .map(|pad| pad.key)
        .collect();
    keys.sort_unstable();
    let expected: Vec<u8> = (24..=32)
        .chain([58, 65, 66, 73, 74])
        .chain(88..=102)
        .collect();
    assert_eq!(keys, expected);
    assert_eq!(all.iter().map(|part| part.bodies).sum::<usize>(), 17);
    for part in all {
        assert!(
            part.pads
                .iter()
                .all(|pad| usize::from(pad.body) < part.bodies)
        );
        // At most one held pad a body: the shell keeps one roll for each.
        for body in 0..part.bodies {
            let rolls = part
                .pads
                .iter()
                .filter(|pad| pad.held && usize::from(pad.body) == body);
            assert!(rolls.count() <= 1);
        }
    }
    let controls = descriptors();
    for (index, control) in controls.iter().enumerate() {
        assert_eq!(control.id.index(), index, "{}", control.key);
    }
}

#[test]
fn every_pad_has_a_named_lane_and_every_role_a_pad() {
    let map = drum_map();
    let pads: Vec<&Pad> = PARTS.iter().flat_map(|part| part.pads).collect();
    assert_eq!(map.lanes.len(), pads.len());
    for pad in pads {
        let lane = map.lanes.iter().find(|lane| lane.note == pad.key).unwrap();
        assert_eq!(lane.name, pad.name);
    }
    assert!(map.lanes.is_sorted_by_key(|lane| lane.note));
    assert_eq!(map.voices, ROLES.into_iter().collect());
}

/// The window draws a kit's modes at one scale, the other models' own.
#[test]
fn every_pad_draws_within_the_picture() {
    let mut wrong = Vec::new();
    for pad in PARTS.iter().flat_map(|part| part.pads) {
        let mut rig = Rig::new(
            Box::new(crate::Physical::new(Model::ConcertPercussion)),
            RATE,
            256,
            2,
        );
        let monitor = rig.instrument.motion_monitor().unwrap();
        monitor.watch(true);
        let mut partial = 0.0_f32;
        for block in 0..12 {
            let stroke = [NoteEvent::note_on(0, pad.key, 0.8)];
            rig.render(2_400, if block == 0 { &stroke } else { &[] });
            let frame = monitor.read().unwrap();
            let partials = frame.voices[0].partials.iter();
            partial = partials.fold(partial, |most, size| most.max(size.abs()));
        }
        println!("{:3} {:20} {partial:.4}", pad.key, pad.name);
        // What sounds under these three is no mode of the drawn body: a drum's shell, the air
        // between two boards, and a hand laid on a tam-tam that hangs still.
        let least = if [28, 95, 101].contains(&pad.key) {
            0.0
        } else {
            0.002
        };
        if !(least..0.1).contains(&partial) {
            wrong.push((pad.name, partial));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The rule of [`super`]: every body as loud as a djembe tone, or four decibels louder.
#[test]
fn the_pads_are_balanced() {
    let level = |key| loudness(key, 0.8);
    let tone = level(25);
    let mut wrong = Vec::new();
    for (keys, above) in [
        (&[97][..], 4.0),
        (&[29], 4.0),
        (&[94, 102], 4.0),
        (&[31], 0.0),
        (&[65], 0.0),
        (&[66], 0.0),
        (&[88], 0.0),
        (&[89], 0.0),
        (&[90], 0.0),
        (&[91], 0.0),
        (&[92], 0.0),
        (&[93], 0.0),
        (&[95], 0.0),
        (&[96], 0.0),
        (&[73, 74], 0.0),
        (&[58], 0.0),
    ] {
        let mean = keys.iter().map(|key| level(*key)).sum::<f32>() / keys.len() as f32;
        let miss = mean - tone - above;
        println!("{keys:?}: {miss:+.1} dB from its place");
        if miss.abs() > 1.0 {
            wrong.push((keys, miss));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Prints how loud every pad is at the velocity the rule is written for and at a *mezzo forte*,
/// and its peak struck hardest.
#[test]
#[ignore = "a measurement, not a check"]
fn print_balance() {
    for pad in PARTS.iter().flat_map(|part| part.pads) {
        let [equal, medium] = [0.8, 0.55].map(|velocity| loudness(pad.key, velocity));
        let mut rig = Rig::new(
            Box::new(crate::Physical::new(Model::ConcertPercussion)),
            RATE,
            256,
            2,
        );
        let hardest = peak(&rig.render(96_000, &[NoteEvent::note_on(0, pad.key, 1.0)]));
        println!(
            "{:3} {:20} {equal:6.1} LUFS at .8 {medium:6.1} at .55, peak {:5.1} dBFS at 1",
            pad.key,
            pad.name,
            20.0 * hardest.log10()
        );
    }
}

/// The loudest 400 ms of `key` in the finished kit, the mean of four strokes.
fn loudness(key: u8, velocity: f32) -> f32 {
    use auris_dsp::loudness::LoudnessMeter;
    let mut rig = Rig::new(
        Box::new(crate::Physical::new(Model::ConcertPercussion)),
        RATE,
        256,
        2,
    );
    let mut sum = 0.0;
    for _ in 0..4 {
        let (left, right) = rig.render_stereo(
            76_800,
            &[NoteEvent::note_on(0, key, velocity), off(70_000, key)],
        );
        let mut meter = LoudnessMeter::new(RATE);
        let mut loudest = f32::NEG_INFINITY;
        for (left, right) in left.chunks(4_800).zip(right.chunks(4_800)) {
            meter.push(left, right);
            loudest = loudest.max(meter.momentary().unwrap_or(f32::NEG_INFINITY));
        }
        sum += loudest / 4.0;
        rig.render(256, &[NoteEvent::AllSoundOff { frame: 0 }]);
    }
    sum
}
