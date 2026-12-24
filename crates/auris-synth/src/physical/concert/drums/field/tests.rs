//! The drums with two heads on their own, without the kit around them.

use super::super::tests::octave;
use super::*;
use crate::test_support::rms;

const RATES: [f32; 3] = [44_100.0, 48_000.0, 192_000.0];

fn drum(kind: &'static Kind, rate: f32, controls: Controls) -> ClosedDrum {
    let mut drum = ClosedDrum::new(kind, &Bessel::new(), rate);
    drum.control(&controls);
    drum
}

/// Joules in the heads, their stretch and the crowd.
fn heads(drum: &ClosedDrum) -> f64 {
    let square = |lanes: &[Lane]| -> f64 {
        lanes
            .iter()
            .flatten()
            .map(|value| 0.5 * f64::from(value * value))
            .sum()
    };
    let swing: f64 = drum.share[..drum.real]
        .iter()
        .flatten()
        .zip(drum.im.iter().flatten())
        .map(|(share, im)| f64::from(share * im * im))
        .sum();
    let (stretch, most) = (f64::from(drum.stretch()), f64::from(STRETCHED));
    let y = stretch * swing / most;
    square(&drum.re) + square(&drum.im) + most * most / (2.0 * stretch) * (y - y.ln_1p())
}

/// Newtons at every step of one stick's contact.
fn contact(drum: &mut ClosedDrum) -> Vec<f32> {
    let mut force = Vec::new();
    while drum.is_struck() {
        drum.step();
        force.push(drum.force);
    }
    let last = force.iter().rposition(|force| *force > 0.0).unwrap();
    force.truncate(last + 1);
    force
}

fn most(values: &[f32]) -> f32 {
    values.iter().copied().fold(0.0, f32::max)
}

/// The prototype's forces and contact times come with it.
#[test]
fn a_stick_keeps_its_energy_while_the_head_stretches() {
    for (name, kind, speed, newtons, long) in [
        ("field", &FIELD, 0.35, 0.4, 14.5),
        ("field", &FIELD, 1.7, 2.3, 13.3),
        ("field", &FIELD, 3.3, 4.8, 12.7),
        ("field", &FIELD, 7.0, 11.1, 12.1),
        ("tenor", &TENOR, 0.35, 1.3, 14.1),
        ("tenor", &TENOR, 1.9, 7.8, 11.8),
        ("tenor", &TENOR, 4.0, 17.1, 11.2),
    ] {
        let mut forces = Vec::new();
        for rate in RATES {
            let mut drum = drum(kind, rate, Controls::REST);
            drum.retune();
            for (cosine, sine) in drum.cosine.iter_mut().zip(&mut drum.sine) {
                for (cosine, sine) in cosine.iter_mut().zip(sine) {
                    let size = cosine.hypot(*sine).max(f32::MIN_POSITIVE);
                    (*cosine, *sine) = (*cosine / size, *sine / size);
                }
            }
            drum.throw(speed, 0);
            let force = contact(&mut drum);
            let brought = 0.5 * f64::from(kind.mass * speed * speed);
            let left = 0.5 * f64::from(kind.mass) * f64::from(drum.sticks[0].exit_speed()).powi(2);
            let kept = (heads(&drum) + left) / brought;
            let time = 1.0e3 * force.len() as f32 / drum.inner;
            let hardest = most(&force);
            println!("{name} {speed} m/s at {rate}: {kept:.4}, {hardest:.1} N, {time:.1} ms");
            assert!((kept - 1.0).abs() < 0.01, "{name} at {speed}: {kept}");
            assert!(force[1..].iter().all(|force| *force > 0.0), "{name} skips");
            assert!((hardest / newtons - 1.0).abs() < 0.12, "{hardest} N");
            assert!((time / long - 1.0).abs() < 0.04, "{time} ms");
            forces.push(hardest);
        }
        let least = forces.iter().copied().fold(f32::MAX, f32::min);
        assert!(most(&forces) / least < 1.035, "{name}: {forces:?}");
    }
}

#[test]
fn every_contact_ends_by_itself() {
    for kind in [&FIELD, &TENOR] {
        for hardness in [0.0, 0.5, 1.0] {
            for strength in [0.05_f32, 0.3, 1.0] {
                let controls = Controls {
                    hardness,
                    ..Controls::REST
                };
                let mut drum = drum(kind, 48_000.0, controls);
                drum.throw(kind.speed * strength.powf(1.25), 1);
                let force = contact(&mut drum);
                let time = force.len() as f32 / drum.inner;
                let last = force[force.len() - 1] / most(&force);
                assert!(time < 0.035, "{hardness} {strength}: {time} s");
                assert!(last < 0.02, "{hardness} {strength}: lets go at {last}");
            }
        }
    }
}

#[test]
fn the_wires_make_no_energy() {
    for stiffer in [1.0, 1_000.0] {
        for speed in [3.3, 7.0] {
            let mut drum = drum(&FIELD, 48_000.0, Controls::REST);
            drum.retune();
            drum.wires.as_mut().unwrap()[0].stiffen(stiffer);
            drum.meet_wires();
            drum.wired = true;
            drum.throw(speed, 0);
            contact(&mut drum);
            let all = |drum: &ClosedDrum| {
                let crowd: f32 = drum.re[drum.real..]
                    .iter()
                    .chain(&drum.im[drum.real..])
                    .flatten()
                    .map(|value| 0.5 * value * value)
                    .sum();
                heads(drum) as f32 - crowd + drum.wires.as_ref().unwrap()[0].energy()
            };
            let start = all(&drum);
            let mut top = 0.0_f32;
            for _ in 0..50_000 {
                drum.step();
                top = top.max(all(&drum));
            }
            println!("x{stiffer} {speed} m/s: {start} J, then {:.4}", top / start);
            assert!(top < 1.02 * start && all(&drum) < 0.05 * start);
        }
    }
}

#[test]
fn an_untouched_drum_is_exactly_at_rest() {
    let mut drum = drum(&FIELD, 48_000.0, Controls::REST);
    drum.retune();
    drum.wired = true;
    for _ in 0..200_000 {
        assert!(drum.step() == 0.0);
    }
    assert!(drum.wires.unwrap()[0].energy() == 0.0);
}

/// Plays a drum by itself, with controller 11 at `expression`.
fn play(drum: &mut ClosedDrum, seconds: f32, expression: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut sound = vec![0.0; (seconds * drum.rate) as usize / TICK * TICK];
    for (tick, out) in sound.chunks_mut(TICK).enumerate() {
        let now = (tick * TICK) as f32 / drum.rate;
        drum.render(out, Some(expression(now)));
    }
    sound
}

fn note(velocity: f32, seed: u32) -> Note {
    Note {
        key: 0,
        pitch: 0.0,
        velocity,
        pan: 0.0,
        touch: None,
        stolen: false,
        seed,
    }
}

fn decibels(sound: &[f32]) -> f32 {
    20.0 * rms(sound).log10()
}

#[test]
fn a_stroke_is_the_same_at_every_rate() {
    for (kind, wires) in [(&FIELD, true), (&FIELD, false), (&TENOR, true)] {
        let levels = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0].map(|rate| {
            let controls = Controls {
                wires,
                ..Controls::REST
            };
            let mut drum = drum(kind, rate, controls);
            drum.strike(0, &note(1.0, 0), false, Quality::Standard);
            decibels(&play(&mut drum, 0.5, |_| 1.0))
        });
        println!("{levels:.2?}");
        for level in levels {
            assert!((level - levels[0]).abs() < 0.3, "{levels:?}");
        }
    }
}

/// Controller 11 is how hard the sticks strike: turned down, the roll is one with weaker strokes.
#[test]
fn a_roll_turned_down_is_a_roll_played_softly() {
    for (expression, limit) in [(0.3_f32, 0.5), (0.03, 2.0)] {
        // Both under .5, where a press has as many bounces.
        let render = |velocity: f32, expression: f32| {
            let mut drum = drum(&FIELD, 48_000.0, Controls::REST);
            drum.strike(1, &note(velocity, 3), false, Quality::Standard);
            play(&mut drum, 3.0, |_| expression)
        };
        let coloured = render(0.45, expression);
        let softly = render(0.45 * expression.powf(0.8), 1.0);
        for hz in [63.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0] {
            let apart = octave(&coloured, hz, 1.0, 1.9) + 20.0 * f64::from(expression).log10()
                - octave(&softly, hz, 1.0, 1.9);
            println!("{expression} at {hz} Hz: {apart:+.2} dB");
            assert!(apart.abs() < limit, "{expression} at {hz} Hz: {apart} dB");
        }
    }
}

/// What the shell would make of it is `sound` times the controller.
#[test]
fn a_swell_does_not_lift_what_already_rings() {
    let mut drum = drum(&FIELD, 48_000.0, Controls::REST);
    drum.strike(1, &note(0.8, 3), false, Quality::Standard);
    let swell = |now: f32| if now < 1.0 { 0.2 } else { 1.0 };
    play(&mut drum, 1.0, swell);
    drum.release();
    // As the sticks leave, the controller jumps.
    let before = play(&mut drum, 0.06, |_| 0.2);
    let after = play(&mut drum, 0.06, |_| 1.0);
    let rise = decibels(&after) - decibels(&before) + 20.0 * 5.0_f32.log10();
    println!("tail {rise:+.2} dB");
    assert!(rise < 0.5, "{rise} dB");
}
