//! The contacts of the open drums on their own, without the kit around them.

use super::*;

/// A drum's head, its hands and nothing else.
struct Bench {
    bank: Bank,
    hands: Hands,
    rate: f32,
}

/// What a bench heard: pascal and newtons for each sample.
struct Heard {
    sound: Vec<f32>,
    force: Vec<f32>,
}

#[derive(Clone, Copy, Debug)]
struct Setting {
    semitones: f32,
    damping: f32,
    strength: f32,
    hardness: f32,
}

const PLAIN: Setting = Setting {
    semitones: 0.0,
    damping: 1.0,
    strength: 1.0,
    hardness: 0.5,
};

const ROWS: [(&str, &OpenHead, &Stroke, usize); 6] = [
    ("high open", &TIMBALE_HIGH, &HIGH_STROKES[0], 128),
    ("high rim shot", &TIMBALE_HIGH, &HIGH_STROKES[1], 128),
    ("low open", &TIMBALE_LOW, &LOW_STROKES[0], 128),
    ("djembe bass", &DJEMBE, &DJEMBE_STROKES[0], 96),
    ("djembe tone", &DJEMBE, &DJEMBE_STROKES[1], 96),
    ("djembe slap", &DJEMBE, &DJEMBE_STROKES[2], 96),
];

impl Bench {
    fn new(head: &OpenHead, modes: usize, rate: f32, setting: Setting, slots: usize) -> Self {
        let mut bank = Bank::new(head, &Bessel::new(), rate);
        bank.tune(modes, setting.semitones, setting.damping);
        Self {
            bank,
            hands: Hands::new(slots, rate),
            rate,
        }
    }

    /// Plays strokes at their times for `seconds`; `watch` sees the bench after each sample.
    fn play(
        &mut self,
        mut strokes: Vec<(f32, Throw)>,
        seconds: f32,
        mut watch: impl FnMut(&Self),
    ) -> Heard {
        strokes.reverse();
        let frames = (seconds * self.rate) as usize;
        let mut heard = Heard {
            sound: Vec::with_capacity(frames),
            force: Vec::with_capacity(frames),
        };
        for frame in 0..frames {
            if frame % 32 == 0 {
                let energy = self.bank.settle();
                if !self.hands.is_busy() {
                    self.bank.glide(energy);
                }
            }
            while strokes
                .last()
                .is_some_and(|stroke| frame >= (stroke.0 * self.rate).round() as usize)
            {
                let (_, throw) = strokes.pop().unwrap();
                self.hands.throw(throw, &self.bank);
            }
            let direct = self.hands.step(&mut self.bank);
            heard.sound.push(self.bank.listen() + direct);
            heard.force.push(self.hands.force());
            watch(self);
        }
        heard
    }
}

fn plain(stroke: &Stroke, setting: Setting) -> Throw {
    stroke.throw(setting.strength, setting.hardness, None, None)
}

fn peak(values: &[f32]) -> f32 {
    values
        .iter()
        .fold(0.0, |top: f32, value| top.max(value.abs()))
}

/// Milliseconds from the first to the last push.
fn contact(force: &[f32], rate: f32) -> f32 {
    let first = force.iter().position(|force| *force > 0.0);
    let last = force.iter().rposition(|force| *force > 0.0);
    first
        .zip(last)
        .map_or(0.0, |(a, b)| (b - a + 1) as f32 / rate * 1.0e3)
}

/// The prototype's peak force and contact time of each stroke, from its table.
#[test]
fn every_stroke_presses_as_hard_and_as_long_as_designed() {
    let known = [
        (68.0, 3.9, 4.2),
        (110.0, 1.3, 1.5),
        (45.0, 5.3, 5.7),
        // The prototype has 11.2 to 12.5 with 96 to 128 modes: the palm grazes the head once more.
        (213.0, 10.8, 12.8),
        // Four fingers of 3.1 to 3.5 ms that land within .3.
        (226.0, 3.3, 3.8),
        (130.0, 2.2, 2.6),
    ];
    for ((name, head, stroke, modes), (newtons, shortest, longest)) in ROWS.iter().zip(known) {
        let mut bench = Bench::new(head, *modes, 48_000.0, PLAIN, SLOTS);
        let heard = bench.play(vec![(0.0, plain(stroke, PLAIN))], 0.3, |_| {});
        let (force, time) = (peak(&heard.force), contact(&heard.force, 48_000.0));
        let loud = 20.0 * peak(&heard.sound).log10();
        println!("{name}: {force:.1} N for {newtons}, {time:.2} ms, {loud:.1} dB re 1 Pa");
        assert!((force / newtons - 1.0).abs() < 0.03, "{name}: {force} N");
        assert!((shortest..=longest).contains(&time), "{name}: {time} ms");
    }
}

#[test]
fn a_contact_without_losses_makes_no_energy() {
    for (row, semitones) in [
        (0, -5.0),
        (0, 0.0),
        (0, 5.0),
        (1, 0.0),
        (2, -5.0),
        (3, 0.0),
        (4, -5.0),
        (5, 3.0),
    ] {
        let (name, head, stroke, modes) = ROWS[row];
        for rate in [44_100.0, 192_000.0] {
            let setting = Setting {
                semitones,
                damping: 0.0,
                ..PLAIN
            };
            let mut throw = plain(stroke, setting);
            (throw.pull, throw.rubbing, throw.loss) = (0.0, 0.0, 0.0);
            throw.landing = [0.0; GROUPS];
            let brought: f64 = throw.speed[..throw.lumps]
                .iter()
                .map(|speed| 0.5 * throw.mass * speed * speed)
                .sum();
            let mut bench = Bench::new(head, modes, rate, setting, SLOTS);
            let (mut most, mut left, mut rung) = (0.0_f64, None, 0.0_f64);
            bench.play(vec![(0.0, throw)], 0.2, |bench| {
                let energy: f64 = bench.bank.words().map(|w| 0.5 * f64::from(w * w)).sum();
                if bench.hands.is_busy() {
                    most = most.max(bench.hands.energy() + bench.bank.kept());
                } else {
                    rung = rung.max(energy / *left.get_or_insert(energy));
                }
            });
            let most = 100.0 * (most / brought - 1.0);
            let rung = 100.0 * (rung - 1.0);
            println!("{name} {semitones:+} st at {rate}: {most:+.4} %, gliding {rung:+.4} %");
            assert!(most < 0.1, "{name} at {rate}: {most} %");
            // Without any damping the poles' own rounding shows: 40 000 turns of 6e-8.
            assert!(
                rung < 0.5,
                "{name} at {rate}: {rung} % once the head rings alone"
            );
        }
    }
}

#[test]
fn a_stroke_is_the_same_at_every_rate() {
    for (name, head, stroke, modes) in ROWS {
        let strokes: Vec<(f32, f32)> = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0]
            .into_iter()
            .map(|rate| {
                let mut bench = Bench::new(head, modes, rate, PLAIN, SLOTS);
                let heard = bench.play(vec![(0.0, plain(stroke, PLAIN))], 0.1, |_| {});
                (peak(&heard.force), 20.0 * peak(&heard.sound).log10())
            })
            .collect();
        let spread = |of: fn(&(f32, f32)) -> f32| {
            let values = strokes.iter().map(of);
            values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
        };
        let force = spread(|stroke| stroke.0) / strokes[0].0;
        let loud = spread(|stroke| stroke.1);
        println!(
            "{name}: force within {:.2} %, peak {loud:.2} dB",
            100.0 * force
        );
        assert!(force < 0.01, "{name}: force {force}");
        let limit = if name == "high rim shot" { 1.6 } else { 0.5 };
        assert!(loud < limit, "{name}: {loud} dB");
    }
}

#[test]
fn every_hand_leaves_the_head() {
    for (name, head, stroke, modes) in ROWS {
        let mut longest = 0.0_f32;
        for semitones in [-5.0, 0.0, 3.0] {
            for hardness in [0.0, 1.0] {
                for velocity in [0.05, 0.2, 1.0] {
                    let setting = Setting {
                        semitones,
                        hardness,
                        strength: strength(velocity),
                        ..PLAIN
                    };
                    let mut bench = Bench::new(head, modes, 48_000.0, setting, SLOTS);
                    let mut busy = 0;
                    bench.play(vec![(0.0, plain(stroke, setting))], 0.06, |bench| {
                        busy += usize::from(bench.hands.is_busy());
                    });
                    let time = busy as f32 / 48.0;
                    longest = longest.max(time);
                    assert!(
                        time < 45.0,
                        "{name} {semitones} st, hardness {hardness}, velocity {velocity}: {time} ms"
                    );
                }
            }
        }
        println!("{name}: at most {longest:.1} ms");
    }
}

/// Sum of squares over 4 kHz: twice through a one-pole high-pass.
fn bright(sound: &[f32]) -> f32 {
    let keep = (-std::f32::consts::TAU * 4_000.0 / 48_000.0).exp();
    let mut states = [(0.0_f32, 0.0_f32); 4];
    let energy: f32 = sound
        .iter()
        .map(|sample| {
            let mut value = *sample;
            for (input, output) in &mut states {
                *output = keep * (*output + value - *input);
                *input = value;
                value = *output;
            }
            value * value
        })
        .sum();
    10.0 * energy.log10()
}

#[test]
fn hands_on_top_of_each_other_are_solved_together() {
    let [bass, tone, slap] = [0, 1, 2].map(|row| plain(&DJEMBE_STROKES[row], PLAIN));
    let play = |strokes: &[(f32, Throw)], slots: usize| {
        let mut bench = Bench::new(&DJEMBE, 96, 48_000.0, PLAIN, slots);
        let mut ghosts = false;
        let heard = bench.play(strokes.to_vec(), 0.4, |bench| {
            ghosts |= bench.hands.has_ghost();
        });
        (heard.sound, ghosts)
    };
    let chord = [(0.0, bass), (0.0, tone), (0.0, slap)];
    let ((three, ghost), (four, _)) = (play(&chord, 3), play(&chord, 4));
    assert!(!ghost, "a chord of three needs no ghost");
    assert_eq!(three, four);

    let flurry = [(0.0, tone), (0.001, slap), (0.002, bass), (0.003, slap)];
    let ((three, ghost), (four, none)) = (play(&flurry, 3), play(&flurry, 4));
    assert!(ghost && !none);
    let louder = 20.0 * (peak(&three) / peak(&four)).log10();
    let brighter = bright(&three) - bright(&four);
    println!("a fourth hand: peak {louder:+.1} dB, over 4 kHz {brighter:+.1} dB");
    assert!(louder.abs() < 4.0 && brighter < 3.0, "{louder} {brighter}");
}

#[test]
fn no_stroke_breaks_a_head() {
    for (name, head, stroke, modes) in ROWS {
        let mut top = 0.0_f32;
        for rate in [44_100.0, 48_000.0, 192_000.0] {
            for (hardness, damping, semitones) in [
                (0.0, 1.0, -5.0),
                (1.0, 5.0, 5.0),
                (1.0, 1.0, 5.0),
                (0.0, 5.0, -5.0),
            ] {
                let setting = Setting {
                    semitones,
                    damping,
                    hardness,
                    ..PLAIN
                };
                let mut throw = plain(stroke, setting);
                throw.speed = [25.0; GROUPS];
                let mut bench = Bench::new(head, modes, rate, setting, SLOTS);
                let heard = bench.play(vec![(0.0, throw), (0.01, throw)], 0.1, |_| {});
                assert!(heard.sound.iter().all(|sample| sample.is_finite()));
                top = top.max(peak(&heard.sound));
            }
        }
        println!("{name}: {top:.0} Pa at 25 m/s");
        assert!(top < 1.0e4, "{name}: {top} Pa");
    }
}

#[test]
fn a_head_comes_to_exact_rest_without_denormal_numbers() {
    for (name, head, stroke, modes) in ROWS {
        let mut bench = Bench::new(head, modes, 48_000.0, PLAIN, SLOTS);
        let mut clock = 0;
        bench.play(vec![(0.0, plain(stroke, PLAIN))], 1.0, |bench| {
            clock += 1;
            if clock % 32 == 1 {
                let low = bench
                    .bank
                    .words()
                    .any(|word| word != 0.0 && !word.is_normal());
                assert!(!low, "{name}: a denormal number at {clock}");
            }
        });
        for _ in 0..19 * 1_500 {
            assert!(
                bench
                    .bank
                    .words()
                    .all(|word| word == 0.0 || word.is_normal())
            );
            bench.bank.settle();
            for _ in 0..32 {
                bench.bank.turn();
            }
        }
        assert!(
            bench.bank.words().all(|word| word == 0.0),
            "{name} still moves"
        );
    }
}
