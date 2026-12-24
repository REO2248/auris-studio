//! The drums as the kit plays them, through the shell of a finished instrument.

use auris_core::NoteEvent;
use auris_dsp::{Biquad, BiquadCoefficients};

use super::super::{DRUMS, instrument};
use super::PADS;
use crate::test_support::{Rig, count_allocations, goertzel, max_step, peak, rms};

const RATE: f64 = 48_000.0;
const BASS: u8 = 24;
const TONE: u8 = 25;
const SLAP: u8 = 26;
const RIM_SHOT: u8 = 27;
const SHELL: u8 = 28;
const FIELD: u8 = 29;
const PRESS: u8 = 30;
const TENOR: u8 = 31;
const MALLETS: u8 = 32;
const HIGH: u8 = 65;
const LOW: u8 = 66;

fn rig_at(rate: f64, block: usize) -> Rig {
    Rig::new(Box::new(instrument(&[DRUMS])), rate, block, 2)
}

fn rig(params: &[(&str, f32)]) -> Rig {
    let mut rig = rig_at(RATE, 512);
    for (key, value) in params {
        rig.set_param(key, *value);
    }
    rig
}

fn frames(seconds: f64) -> usize {
    (seconds * RATE) as usize
}

fn hit(key: u8, velocity: f32) -> NoteEvent {
    NoteEvent::note_on(0, key, velocity)
}

fn stroke(key: u8, velocity: f32, seconds: f64, params: &[(&str, f32)]) -> Vec<f32> {
    rig(params).render(frames(seconds), &[hit(key, velocity)])
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.log10()
}

/// Amplitude at `hz` in a Hann window of `length` seconds from `from`.
fn at(sound: &[f32], hz: f64, from: f64, length: f64) -> f64 {
    let part = &sound[frames(from)..frames(from + length)];
    let windowed: Vec<f32> = part
        .iter()
        .enumerate()
        .map(|(index, sample)| {
            let turn = std::f64::consts::TAU * index as f64 / part.len() as f64;
            sample * (1.0 - turn.cos()) as f32
        })
        .collect();
    goertzel(&windowed, RATE, hz)
}

/// The strongest frequency within a semitone of `hz`, to a cent.
fn pitch(sound: &[f32], hz: f64, from: f64, length: f64) -> f64 {
    let mut best = hz;
    for step in [0.2, 0.05, 0.01] {
        let centre = best;
        for offset in -8..=8 {
            let trial = centre * (f64::from(offset) * step / 12.0).exp2();
            if at(sound, trial, from, length) > at(sound, best, from, length) {
                best = trial;
            }
        }
    }
    best
}

/// Seconds in which a mode falls 60 dB, from two windows.
fn t60(sound: &[f32], hz: f64, from: f64, apart: f64, length: f64) -> f64 {
    let fall = db(at(sound, hz, from, length) / at(sound, hz, from + apart, length));
    60.0 * apart / fall
}

/// Mean frequency of the power between two times.
fn centroid(sound: &[f32], from: f64, to: f64) -> f64 {
    let (mut sum, mut moment) = (0.0, 0.0);
    for bin in 1..500 {
        let hz = f64::from(bin) * 20.0;
        let power = at(sound, hz, from, to - from).powi(2);
        sum += power;
        moment += power * hz;
    }
    moment / sum
}

/// Seconds from the loudest moment until the sound stays `decibels` under it.
fn falls(sound: &[f32], decibels: f64) -> f64 {
    let levels: Vec<f32> = sound
        .chunks(96)
        .map(|part| part.iter().map(|sample| sample * sample).sum::<f32>())
        .collect();
    let (top, loudest) = levels
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();
    let floor = loudest * 10.0_f32.powf(-decibels as f32 / 10.0);
    let last = levels.iter().rposition(|level| *level > floor).unwrap();
    (last - top) as f64 * 0.002
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

#[test]
fn the_timbales_ring_on_their_notes() {
    let high = stroke(HIGH, 1.0, 2.0, &[]);
    let note = pitch(&high, 180.0, 0.2, 0.4);
    assert!(cents(note, 180.0).abs() < 3.0, "{note} Hz");
    let short = t60(&high, 180.0, 0.05, 0.2, 0.1);
    let long = t60(&high, 364.9, 0.05, 0.4, 0.1);
    let second = db(at(&high, 364.9, 0.02, 0.1) / at(&high, 180.0, 0.02, 0.1));
    println!("high: {note:.2} Hz {short:.2} s, then {long:.2} s {second:.1} dB");
    assert!((0.25..0.55).contains(&short) && long > short);
    assert!((-12.0..-4.0).contains(&second), "{second} dB");

    let low = stroke(LOW, 1.0, 3.0, &[]);
    let note = pitch(&low, 127.0, 0.5, 0.8);
    assert!(cents(note, 127.0).abs() < 3.0, "{note} Hz");
    let long = t60(&low, 127.0, 0.2, 0.6, 0.2);
    let second = db(at(&low, 250.1, 0.02, 0.1) / at(&low, 127.0, 0.02, 0.1));
    let gone = falls(&low, 40.0);
    println!("low: {note:.2} Hz {long:.2} s, second {second:.1} dB, 40 dB in {gone:.3} s");
    assert!((0.8..2.0).contains(&long) && second < -10.0);
    assert!((0.80..1.05).contains(&gone), "{gone} s");
}

#[test]
fn the_tuning_controls_move_the_note() {
    for (st, high, low) in [(-5.0, 134.85, 95.14), (5.0, 240.27, 169.52)] {
        let params = [("timbale_tune", st)];
        for (key, hz) in [(HIGH, high), (LOW, low)] {
            let found = pitch(&stroke(key, 0.3, 0.6, &params), hz, 0.05, 0.4);
            assert!(
                cents(found, hz).abs() < 4.0,
                "{key} at {st}: {found} for {hz}"
            );
        }
    }
    let tone = |st: f32| {
        let sound = stroke(TONE, 0.3, 0.6, &[("djembe_tune", st)]);
        let hz = 343.0 * (f64::from(st) / 12.0).exp2();
        cents(pitch(&sound, hz, 0.02, 0.2), hz)
    };
    // The air holds the head from a little over three semitones up.
    for (st, limit) in [(-5.0, 6.0), (0.0, 4.0), (2.0, 6.0), (3.0, 12.0)] {
        let off = tone(st);
        println!("djembe at {st}: {off:.1} cents");
        assert!(off.abs() < limit, "djembe at {st}: {off} cents");
    }
}

#[test]
fn a_harder_stroke_starts_sharp_on_a_slack_head() {
    for (key, hz, least, most) in [(HIGH, 180.0, 0.0, 12.0), (LOW, 127.0, 15.0, 60.0)] {
        let start = |velocity| pitch(&stroke(key, velocity, 0.3, &[]), hz, 0.01, 0.08);
        let glide = cents(start(1.0), start(0.25));
        println!("{key}: {glide:.1} cents");
        assert!((least..most).contains(&glide), "{key}: {glide} cents");
    }
}

#[test]
fn a_rim_shot_is_brighter_and_longer_than_an_open_stroke() {
    let open = stroke(HIGH, 1.0, 1.5, &[]);
    let rim = stroke(RIM_SHOT, 1.0, 1.5, &[]);
    let bright = centroid(&rim, 0.0, 0.05) / centroid(&open, 0.0, 0.05);
    let long = falls(&rim, 20.0) / falls(&open, 20.0);
    let note = db(at(&rim, 180.0, 0.02, 0.1) / at(&rim, 364.9, 0.02, 0.1));
    println!("rim shot: centroid x{bright:.2}, 20 dB x{long:.2}, note {note:.1} dB");
    assert!(bright > 2.5 && long > 1.4 && note < -15.0);
}

#[test]
fn the_shell_is_a_short_dry_tick() {
    let open = falls(&stroke(SHELL, 1.0, 0.5, &[]), 20.0);
    let damped = falls(&stroke(SHELL, 1.0, 0.5, &[("damping", 1.0)]), 20.0);
    println!("shell: 20 dB in {open:.3} s, damped {damped:.3} s");
    assert!((0.03..0.08).contains(&open) && damped <= open / 3.0);
}

#[test]
fn the_djembe_has_a_bass_a_tone_and_a_slap() {
    let bass = stroke(BASS, 1.0, 2.0, &[]);
    let tone = stroke(TONE, 1.0, 1.0, &[]);
    let slap = stroke(SLAP, 1.0, 1.0, &[]);
    let long = t60(&bass, 76.8, 0.1, 0.5, 0.2);
    let deep = centroid(&bass, 0.05, 0.2);
    assert!((0.8..1.3).contains(&long), "bass rings {long} s");
    assert!((60.0..135.0).contains(&deep), "bass at {deep} Hz");

    let note = pitch(&tone, 343.0, 0.02, 0.15);
    let air = db(at(&tone, 76.8, 0.0, 0.1) / at(&tone, 343.0, 0.0, 0.1));
    let short = falls(&tone, 20.0);
    assert!(cents(note, 343.0).abs() < 3.0, "tone at {note} Hz");
    assert!((0.035..0.10).contains(&short), "tone falls in {short} s");

    let second = db(at(&slap, 539.5, 0.0, 0.1) / at(&slap, 343.0, 0.0, 0.1));
    let order = [&bass, &tone, &slap].map(|sound| centroid(sound, 0.0, 0.05));
    println!(
        "bass {long:.2} s {deep:.0} Hz; tone {note:.1} Hz, air {air:.1} dB, {short:.3} s; \
         slap's second {second:.1} dB; centroids {order:.0?}"
    );
    assert!(air < -11.0, "the air under a tone is at {air} dB");
    assert!(second > -6.0, "the slap's second mode is at {second} dB");
    assert!(order[0] * 1.15 < order[1] && order[1] * 1.15 < order[2]);
}

#[test]
fn no_two_strokes_are_alike_and_a_roll_does_not_build_up() {
    for key in [BASS, TONE, SLAP, RIM_SHOT, HIGH, LOW] {
        let every = |seconds: f64, count: u32| {
            let gap = frames(seconds);
            let notes: Vec<NoteEvent> = (0..count)
                .map(|index| NoteEvent::note_on(index * gap as u32, key, 1.0))
                .collect();
            let sound = rig(&[]).render(gap * count as usize, &notes);
            sound.chunks(gap).map(peak).collect::<Vec<f32>>()
        };
        let alone = every(3.0, 8);
        let most = alone.iter().copied().fold(0.0, f32::max);
        let least = alone.iter().copied().fold(f32::MAX, f32::min);
        let spread = db(f64::from(most / least));
        let roll = every(1.0 / 16.0, 32).into_iter().fold(0.0, f32::max);
        let build = db(f64::from(roll / most));
        println!("{key}: spread {spread:.1} dB, a roll {build:+.1} dB");
        assert!((0.3..3.0).contains(&spread), "{key}: {spread} dB");
        assert!(build < 3.0, "{key}: {build} dB");
    }
}

/// Every pad once and again, rolls held and let go, controls and pedals moved.
fn everything(rate: f64) -> Vec<NoteEvent> {
    let mut events = Vec::new();
    for (index, pad) in PADS.iter().chain(PADS).enumerate() {
        let frame = (index as f64 * 0.013 * rate) as u32 + index as u32;
        events.push(NoteEvent::note_on(frame, pad.key, 0.9));
        events.push(NoteEvent::NoteOff {
            frame: frame + (0.2 * rate) as u32,
            key: pad.key,
        });
    }
    for (index, value) in [0.4, 0.05, 0.9, 1.0].into_iter().enumerate() {
        events.push(NoteEvent::Controller {
            frame: ((0.05 + 0.1 * index as f64) * rate) as u32,
            number: 11,
            value,
        });
    }
    events.sort_by_key(NoteEvent::frame);
    events
}

#[test]
fn a_render_is_the_same_at_every_block_size_and_after_a_reset() {
    let render = |rig: &mut Rig| rig.render_stereo(30_000, &everything(RATE));
    let known = render(&mut rig_at(RATE, 1024));
    assert!(peak(&known.0) > 0.01);
    for block in [1, 64, 250] {
        assert!(
            render(&mut rig_at(RATE, block)) == known,
            "blocks of {block}"
        );
    }
    let mut again = rig_at(RATE, 512);
    render(&mut again);
    again.instrument.reset();
    assert!(render(&mut again) == known, "after a reset");
}

#[test]
fn every_pad_sounds_softly_and_stays_finite_at_both_ends_of_every_control() {
    for pad in PADS {
        let sound = stroke(pad.key, 0.05, 0.3, &[]);
        assert!(peak(&sound) > 1.0e-5, "{} at {}", pad.name, peak(&sound));
    }
    for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        for end in [0.0, 1.0] {
            let mut rig = rig_at(rate, 512);
            let controls: Vec<_> = rig
                .instrument
                .parameters()
                .iter()
                .map(|param| (param.key.to_string(), param.min, param.max))
                .collect();
            for (key, low, high) in controls {
                rig.set_param(&key, low + end * (high - low));
            }
            let sound = rig.render((0.6 * rate) as usize, &everything(rate));
            assert!(sound.iter().all(|sample| sample.is_finite()));
            assert!(peak(&sound) < 20.0, "{rate} {end}: {}", peak(&sound));
        }
    }
}

#[test]
fn playing_allocates_nothing() {
    use auris_core::{
        AudioBuffer, Instrument, ParamId, Parameterized, PrepareContext, ProcessContext,
    };
    let mut kit = instrument(&[DRUMS]);
    kit.prepare(&PrepareContext::new(RATE, 512, 2));
    let mut out = AudioBuffer::new(2, 512, RATE);
    let events = everything(RATE);
    let blocks: Vec<Vec<NoteEvent>> = (0..60)
        .map(|block| {
            events
                .iter()
                .filter(|event| event.frame() / 512 == block)
                .map(|event| event.with_frame(event.frame() % 512))
                .collect()
        })
        .collect();
    let controls = kit.parameters().len() as u32;
    let count = count_allocations(|| {
        for (index, events) in blocks.iter().enumerate() {
            for id in 0..controls {
                kit.set_param(ParamId(id), (index % 3) as f32 * 0.5);
            }
            let ctx = ProcessContext::realtime(RATE, 512, index as u64 * 512, 120.0, true);
            kit.process(events, &mut out, &ctx);
        }
    });
    assert_eq!(count, 0);
}

#[test]
fn silence_and_a_stroke_into_it_do_not_click() {
    for key in [TONE, HIGH, LOW, FIELD, PRESS, TENOR, MALLETS] {
        let own = max_step(&stroke(key, 1.0, 0.2, &[]));
        let sound = rig(&[]).render(
            frames(0.3),
            &[
                hit(key, 1.0),
                NoteEvent::AllSoundOff { frame: 4_000 },
                NoteEvent::note_on(4_040, key, 1.0),
                NoteEvent::AllSoundOff { frame: 9_000 },
            ],
        );
        let step = max_step(&sound);
        assert!(step < 1.5 * own, "{key}: {step} for {own}");
        assert!(
            peak(&sound[9_100..]) == 0.0,
            "{key} goes on after a silence"
        );
        assert!(
            peak(&sound[4_100..8_000]) > 0.1 * peak(&sound),
            "{key} is lost"
        );
    }
}

#[test]
fn a_touch_on_the_head_moves_the_stroke() {
    let struck = |at: f32| {
        let mut rig = rig(&[]);
        let place = NoteEvent::Controller {
            frame: 0,
            number: auris_core::motion::TOUCH_CONTROLLER,
            value: at,
        };
        centroid(
            &rig.render(frames(0.4), &[place, hit(HIGH, 0.8)]),
            0.0,
            0.05,
        )
    };
    let (middle, rim) = (struck(0.02), struck(0.98));
    println!("middle {middle:.0} Hz, rim {rim:.0} Hz");
    assert!(rim > 1.3 * middle);
}

#[test]
fn a_tuning_that_moves_under_a_roll_makes_no_step() {
    let render = |still: Option<f32>| {
        let mut rig = rig(&[("timbale_tune", still.unwrap_or(0.0))]);
        let mut sound = Vec::new();
        for block in 0..96 {
            if still.is_none() {
                rig.set_param("timbale_tune", (block as f32 * 0.1).sin() * 5.0);
            }
            let notes = if block % 6 == 0 {
                vec![hit(LOW, 0.8)]
            } else {
                Vec::new()
            };
            sound.extend(rig.render(512, &notes));
        }
        max_step(&sound)
    };
    // A tighter head moves faster, so the moving one is held to the fastest it passes.
    let still = [-5.0, 0.0, 5.0]
        .map(|st| render(Some(st)))
        .into_iter()
        .fold(0.0, f32::max);
    let moved = render(None);
    assert!(moved < 1.3 * still, "{moved} for {still}");
}

#[test]
fn width_places_the_drums() {
    let mut narrow = rig(&[("width", 0.0)]);
    narrow.render(4_800, &[]);
    let (left, right) = narrow.render_stereo(4_800, &[hit(HIGH, 1.0), hit(BASS, 1.0)]);
    let apart = left
        .iter()
        .zip(&right)
        .fold(0.0, |most: f32, (l, r)| most.max((l - r).abs()));
    assert!(apart < 1.0e-3 * peak(&left), "{apart}");
    let (left, right) = rig(&[]).render_stereo(4_800, &[hit(HIGH, 1.0)]);
    assert!(peak(&right) > 2.0 * peak(&left));
}

/// Loudness of the octave around `hz` in a window.
pub(super) fn octave(sound: &[f32], hz: f32, from: f64, length: f64) -> f64 {
    let mut band = sound.to_vec();
    for _ in 0..4 {
        Biquad::new(BiquadCoefficients::bandpass(RATE, hz, 1.4)).process_block(&mut band);
    }
    let part = &band[frames(from)..frames(from + length)];
    db(f64::from(rms(part)))
}

const DRY: &[(&str, f32)] = &[("field_wires", 0.0)];

#[test]
fn the_field_drum_starts_sharp_and_falls() {
    let low = |sound: &[f32], from: f64, near: f64| pitch(sound, near, from, 0.15);
    let loud = stroke(FIELD, 1.0, 2.0, DRY);
    let soft = stroke(FIELD, 0.3, 2.0, DRY);
    let wired = stroke(FIELD, 1.0, 2.0, &[]);
    let rest = low(&loud, 1.5, 55.0);
    let rise = |sound: &[f32], near| 100.0 * (low(sound, 0.0, near) / rest - 1.0);
    let (ff, p) = (rise(&loud, 62.0), rise(&soft, 56.0));
    let later = 100.0 * (low(&loud, 0.33, 56.0) / rest - 1.0);
    let held = low(&wired, 1.5, 54.0);
    println!(
        "rests at {rest:.1} Hz, starts {ff:+.1} %, softly {p:+.1} %, {later:+.1} % at .4 s; on wires {held:.1} Hz"
    );
    assert!((54.5..55.7).contains(&rest) && (rest - held).abs() < 1.2);
    assert!((9.0..20.0).contains(&ff) && (0.3..3.0).contains(&p));
    assert!(later < 3.6, "{later}");
}

#[test]
fn the_field_drum_rings_as_long_as_recorded() {
    let sound = stroke(FIELD, 1.0, 2.0, DRY);
    let long = |hz, apart| {
        60.0 * apart / (octave(&sound, hz, 0.1, 0.15) - octave(&sound, hz, 0.1 + apart, 0.15))
    };
    let (low, middle, high) = (long(63.0, 1.0), long(250.0, 0.4), long(500.0, 0.3));
    println!("63 Hz {low:.2} s, 250 Hz {middle:.2} s, 500 Hz {high:.2} s");
    assert!((1.8..2.9).contains(&low));
    assert!((1.0..1.9).contains(&middle));
    assert!((0.6..1.2).contains(&high));
}

#[test]
fn the_wires_come_late_and_buzz_on() {
    for velocity in [0.4, 0.8, 1.0] {
        let (on, off) = (
            stroke(FIELD, velocity, 1.0, &[]),
            stroke(FIELD, velocity, 1.0, DRY),
        );
        let more = |hz| octave(&on, hz, 0.0, 0.3) - octave(&off, hz, 0.0, 0.3);
        let long = |sound: &[f32]| {
            12.0 / (octave(sound, 4_000.0, 0.08, 0.05) - octave(sound, 4_000.0, 0.28, 0.05))
        };
        let last = |sound: &[f32]| {
            (0..20)
                .map(|slot| octave(sound, 8_000.0, 0.005 * f64::from(slot), 0.01))
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(0.0, |(slot, _)| 5.0 * slot as f64 + 5.0)
        };
        println!(
            "{velocity}: 4 kHz {:+.1} dB, 8 kHz {:+.1} dB, rings {:.2} s for {:.2}, loudest at {:.0} ms for {:.0}",
            more(4_000.0),
            more(8_000.0),
            long(&on),
            long(&off),
            last(&on),
            last(&off)
        );
        assert!(more(4_000.0) > 2.0 && more(8_000.0) > 8.0);
        assert!((0.4..1.6).contains(&long(&on)) && long(&off) < 0.25);
        assert!((15.0..75.0).contains(&last(&on)) && last(&off) < 20.0);
    }
}

#[test]
fn the_tenor_drum_keeps_its_note() {
    for velocity in [0.55, 1.0] {
        let sound = stroke(TENOR, velocity, 1.0, &[]);
        let (start, rest) = (
            pitch(&sound, 121.5, 0.02, 0.15),
            pitch(&sound, 121.5, 0.6, 0.3),
        );
        println!("{velocity}: {start:.1} Hz, then {rest:.1} Hz");
        assert!((rest - 121.5).abs() < 1.0);
        assert!((start / rest - 1.0).abs() < 0.006, "{start} for {rest}");
    }
    for st in [-5.0, 5.0] {
        let hz = 121.5 * (f64::from(st) / 12.0).exp2();
        let found = pitch(
            &stroke(TENOR, 0.5, 1.0, &[("tenor_tune", st)]),
            hz,
            0.5,
            0.4,
        );
        // The air between the heads does not follow.
        assert!(cents(found, hz).abs() < 60.0, "{found} for {hz}");
    }
}

#[test]
fn a_soft_beater_is_dark() {
    let level = |hardness| {
        let sound = stroke(
            FIELD,
            0.55,
            0.5,
            &[("field_wires", 0.0), ("hardness", hardness)],
        );
        octave(&sound, 1_000.0, 0.0, 0.3)
    };
    let darker = level(0.0) - level(0.5);
    println!("soft beater: {darker:.1} dB at 1 kHz");
    assert!(darker < -5.0);
}

#[test]
fn a_harder_stroke_is_louder_on_every_pad() {
    for pad in PADS {
        let mut last = f32::MIN;
        for step in 0..8 {
            let velocity = 0.15 + 0.85 * step as f32 / 7.0;
            let sound = stroke(pad.key, velocity, 0.6, &[]);
            let level = rms(&sound);
            assert!(level > last, "{} at {velocity}", pad.name);
            last = level;
        }
    }
}

/// Decibels of the 1 to 6 kHz band every two milliseconds, smoothed by 60 Hz to both sides.
fn envelope(sound: &[f32]) -> Vec<f64> {
    let pull = |hz: f64| 1.0 - (-std::f64::consts::TAU * hz / RATE).exp();
    let (mut a, mut b, mut c, mut d) = (0.0, 0.0, 0.0, 0.0);
    let mut power: Vec<f64> = sound
        .iter()
        .map(|sample| {
            a += pull(6_000.0) * (f64::from(*sample) - a);
            b += pull(6_000.0) * (a - b);
            c += pull(1_000.0) * (b - c);
            d += pull(1_000.0) * (b - c - d);
            (b - c - d).powi(2)
        })
        .collect();
    let smooth = pull(60.0);
    let mut held = 0.0;
    for value in &mut power {
        held += smooth * (*value - held);
        *value = held;
    }
    for value in power.iter_mut().rev() {
        held += smooth * (*value - held);
        *value = held;
    }
    power
        .iter()
        .step_by(96)
        .map(|power| 10.0 * power.log10())
        .collect()
}

#[test]
fn a_roll_breathes_and_is_no_machine() {
    for (key, velocity, rate) in [
        (PRESS, 0.3, 1.0),
        (PRESS, 0.55, 1.0),
        (PRESS, 1.0, 1.0),
        (PRESS, 0.8, 2.0),
        (MALLETS, 0.8, 1.0),
    ] {
        let sound = stroke(key, velocity, 4.5, &[("roll_rate", rate)]);
        let level = envelope(&sound)[250..2_100].to_vec();
        let mean = level.iter().sum::<f64>() / level.len() as f64;
        let level: Vec<f64> = level.iter().map(|value| value - mean).collect();
        let square: f64 = level.iter().map(|value| value * value).sum();
        let ripple = (square / level.len() as f64).sqrt();
        let again = (75..300)
            .map(|lag| {
                let same = level.iter().zip(&level[lag..]).map(|(a, b)| a * b);
                same.sum::<f64>() / square
            })
            .fold(0.0, f64::max);
        println!("{key} at {velocity}: ripple {ripple:.1} dB, repeats itself {again:.2}");
        assert!((1.5..4.5).contains(&ripple), "{key}: {ripple} dB");
        assert!(again < 0.6, "{key}: {again}");
    }
}

#[test]
fn a_released_roll_stops_and_the_drum_rings_on() {
    for key in [PRESS, MALLETS] {
        let off = NoteEvent::NoteOff { frame: 24_000, key };
        let sound = rig(&[]).render(frames(1.5), &[hit(key, 0.8), off]);
        let part = |from: f64, to: f64| peak(&sound[frames(from)..frames(to)]);
        assert!(part(0.8, 1.0) < 0.5 * part(0.2, 0.5) && part(0.8, 1.0) > 0.0);
        assert!(part(1.2, 1.5) < part(0.8, 1.0));
    }
}

#[test]
fn a_second_stroke_adds_to_what_rings() {
    for key in [FIELD, TENOR] {
        let gains: Vec<f64> = (0..10)
            .map(|phase| {
                let again = 24_000 + phase * 86;
                let sound = rig(&[]).render(
                    40_000,
                    &[hit(key, 0.7), NoteEvent::note_on(again, key, 0.7)],
                );
                let again = again as usize;
                let (before, after) = (again - 960..again, again + 480..again + 1_440);
                db(f64::from(rms(&sound[after]) / rms(&sound[before])))
            })
            .collect();
        let mean = gains.iter().sum::<f64>() / 10.0;
        println!(
            "{key}: {mean:+.1} dB, least {:+.1}",
            gains.iter().copied().fold(99.0, f64::min)
        );
        assert!(mean > 3.0);
    }
}

/// The switch is read by the next stroke, so a stroke hardly heard turns it.
#[test]
fn the_wires_switch_quietly_under_a_ringing_head() {
    let mut rig = rig(DRY);
    let mut sound = rig.render(frames(0.4), &[hit(FIELD, 1.0)]);
    for wires in [1.0, 0.0, 1.0] {
        rig.set_param("field_wires", wires);
        sound.extend(rig.render(frames(0.2), &[hit(FIELD, 0.01)]));
    }
    // Two rounds of the note, or its own wave would be read as steps.
    let levels: Vec<f64> = sound[frames(0.3)..]
        .windows(1_760)
        .step_by(240)
        .map(|part| db(f64::from(rms(part))))
        .collect();
    let rise = levels
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .fold(f64::MIN, f64::max);
    println!("switching the wires: {rise:+.2} dB at most");
    assert!(rise < 1.0, "{rise} dB");
}

/// Shared scale of the section: a field stroke peaks with a djembe tone.
#[test]
fn the_drums_are_balanced() {
    let level = |key, velocity, params| db(f64::from(peak(&stroke(key, velocity, 0.6, params))));
    let tone = level(TONE, 0.8, &[]);
    let field = level(FIELD, 0.8, &[]) - tone;
    println!("field {field:+.1} dB re the tone");
    for pad in PADS {
        println!(
            "{}: {:+.1} dB re the tone at 1",
            pad.name,
            level(pad.key, 1.0, &[]) - level(TONE, 1.0, &[])
        );
    }
    assert!(field.abs() < 1.5);
}
