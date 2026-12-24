//! The strings measured against numbers taken from recordings: the mutes, the electric
//! instruments and the large sections.

use auris_core::plugin::pitch_to_hz;
use auris_core::{NoteEvent, Parameterized, PrepareContext};

use super::super::{Model, Physical};
use super::*;
use crate::test_support::{Rig, goertzel};

mod electrics;
mod sections;

const RATE: usize = 48_000;

/// Physical Strings with `params` set over its defaults.
fn strings(params: &[(&str, f32)], rate: f64) -> Rig {
    let mut instrument = Physical::new(Model::Violin);
    for (key, value) in params {
        assert!(instrument.set_param_by_key(key, *value), "{key}");
    }
    Rig::new(Box::new(instrument), rate, 256, 2)
}

fn on(key: u8, velocity: f32) -> NoteEvent {
    NoteEvent::note_on(0, key, velocity)
}

fn off(key: u8) -> NoteEvent {
    NoteEvent::NoteOff { frame: 0, key }
}

fn hz(key: u8) -> f64 {
    f64::from(pitch_to_hz(f32::from(key)))
}

fn energy(samples: &[f32]) -> f64 {
    samples.iter().map(|s| f64::from(*s).powi(2)).sum()
}

fn db(power: f64) -> f64 {
    10.0 * power.max(1.0e-30).log10()
}

/// Runs `work` on every one of `items`, a few at a time.
fn each<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let lanes = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 8));
    let part = items.len().div_ceil(lanes).max(1);
    std::thread::scope(|scope| {
        let running: Vec<_> = items
            .chunks(part)
            .map(|part| scope.spawn(|| part.iter().map(&work).collect::<Vec<R>>()))
            .collect();
        running
            .into_iter()
            .flat_map(|lane| lane.join().unwrap())
            .collect()
    })
}

/// The largest step, in decibels, between neighbouring milliseconds of the level of `samples`
/// over one period of `key`.
fn largest_step(samples: &[f32], key: u8) -> f64 {
    let period = (RATE as f64 / hz(key)).round() as usize;
    let levels: Vec<f64> = (0..samples.len() - period)
        .step_by(RATE / 1_000)
        .map(|at| db(energy(&samples[at..at + period]) / period as f64))
        .collect();
    levels
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f64::max)
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    (values[(values.len() - 1) / 2] + values[values.len() / 2]) / 2.0
}

/// How far, in cents, the partial of `samples` nearest `hz` is from it: how fast its phase
/// slips. Good to within a quarter of a tone low down and better above.
fn cents_from(samples: &[f32], rate: f64, hz: f64) -> f64 {
    let half = samples.len() / 2;
    let phase = |start: usize| {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, sample) in samples[start..start + half].iter().enumerate() {
            let window = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / half as f64).cos();
            let (sin, cos) = (std::f64::consts::TAU * hz * (start + n) as f64 / rate).sin_cos();
            re += f64::from(*sample) * window * cos;
            im -= f64::from(*sample) * window * sin;
        }
        im.atan2(re)
    };
    let apart = (0.1 * rate) as usize;
    let slipped = phase(apart) - phase(0);
    let turns = slipped / std::f64::consts::TAU;
    let off = (turns - turns.round()) / (apart as f64 / rate);
    1_200.0 * (1.0 + off / hz).log2()
}

/// The mean power spectrum of a sound at 48 kHz, in bins `bin` hertz apart.
struct Spectrum {
    power: Vec<f64>,
    bin: f64,
}

const WINDOW: usize = 32_768;

impl Spectrum {
    fn of(samples: &[f32]) -> Self {
        Self::with(samples, WINDOW, WINDOW)
    }

    /// From windows of `width` samples, in transforms of `size`.
    fn with(samples: &[f32], width: usize, size: usize) -> Self {
        let mut analyser = auris_dsp::SpectrumAnalyzer::new(size);
        let width = samples.len().min(width);
        let window: Vec<f32> = (0..width)
            .map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / width as f32).cos())
            .collect();
        let mut sum = vec![0.0; analyser.bin_count()];
        let mut one = sum.clone();
        for part in samples.windows(width).step_by(width / 4) {
            assert!(analyser.mean_square_bins(part, &window, &mut one));
            for (sum, one) in sum.iter_mut().zip(&one) {
                *sum += one;
            }
        }
        Self {
            power: sum,
            bin: RATE as f64 / size as f64,
        }
    }

    /// The power from `low` to `high` hertz.
    fn band(&self, low: f64, high: f64) -> f64 {
        let bin = |hz: f64| ((hz / self.bin).ceil() as usize).min(self.power.len());
        self.power[bin(low)..bin(high)].iter().sum()
    }

    fn harmonic(&self, hz: f64, n: usize) -> f64 {
        let (at, half) = (hz * n as f64, (0.03 * n as f64).min(0.4) * hz);
        self.band(at - half.max(3.0), at + half.max(3.0))
    }

    /// The centre of the power of a note at `hz`, up to 16 kHz.
    fn centroid(&self, hz: f64) -> f64 {
        let (mut power, mut moment) = (0.0, 0.0);
        for (bin, value) in self.power.iter().enumerate() {
            let at = bin as f64 * self.bin;
            if (0.7 * hz..16_000.0).contains(&at) {
                power += value;
                moment += value * at;
            }
        }
        moment / power
    }

    /// The noise between the partials of a note at `hz` from `low` to `high`, in decibels under
    /// the whole: what lies halfway between them, taken to go on under them.
    fn noise(&self, hz: f64, low: f64, high: f64) -> f64 {
        let (mut sum, mut gaps, mut all) = (0.0, 0.0, 0.0);
        for (bin, value) in self.power.iter().enumerate() {
            let at = bin as f64 * self.bin;
            if at > low.max(hz) && at < high {
                all += 1.0;
                if ((at / hz).fract() - 0.5).abs() < 0.12 {
                    sum += value;
                    gaps += 1.0;
                }
            }
        }
        db(sum / gaps * all / self.band(0.7 * hz, 16_000.0))
    }
}

// --- Mutes --------------------------------------------------------------------------------

const MUTED: [(&str, f32); 3] = [("concert", 1.0), ("practice", 2.0), ("light", 3.0)];

#[test]
fn each_mute_takes_from_a_violin_what_it_was_measured_to() {
    let keys: Vec<u8> = vec![
        55, 57, 59, 61, 62, 64, 66, 68, 69, 71, 73, 75, 76, 79, 82, 86,
    ];
    let take = |mute: f32| -> Vec<f64> {
        each(&keys, |key| {
            let mut violin = strings(
                &[("instrument", 1.0), ("players", 1.0), ("mute", mute)],
                48_000.0,
            );
            energy(&violin.render(RATE * 5 / 2, &[on(*key, 0.8)])[RATE / 2..])
        })
    };
    let open = take(0.0);
    let less = |mute: f32| -> Vec<f64> {
        let muted = take(mute);
        let change = |range: std::ops::Range<usize>| {
            db(muted[range.clone()].iter().sum::<f64>() / open[range].iter().sum::<f64>())
        };
        vec![
            change(0..4),
            change(4..8),
            change(8..12),
            change(12..16),
            change(0..16),
        ]
    };
    let (concert, practice, light) = (less(1.0), less(2.0), less(3.0));
    println!("G D A E all: concert {concert:.1?} practice {practice:.1?} light {light:.1?}");
    for (got, wanted) in concert.iter().zip([2.0, 1.0, -5.0, -6.0]) {
        assert!((got - wanted).abs() < 2.5, "concert {concert:.1?}");
    }
    for (got, wanted) in light.iter().zip([0.0, 0.0, -2.0, -2.0]) {
        assert!((got - wanted).abs() < 2.5, "light {light:.1?}");
    }
    assert!((practice[4] + 15.0).abs() < 3.0, "practice {practice:.1?}");
}

/// What `mute` changes in the band an octave's `share` wide around each of `centres`, heard
/// through `body`: an impulse on the bridge.
fn muted_bands(body: usize, mute: f32, centres: &[f64], share: f64) -> Vec<f64> {
    let heard = |mute: f32| {
        let mut sordino = Sordino::default();
        sordino.prepare(48_000.0);
        sordino.reset(Kind::from_value(mute));
        let mut radiator = Radiator::default();
        let (spec, scale) = BODIES[body];
        radiator.prepare(spec, scale, 48_000.0);
        let mut out = Vec::new();
        for block in 0..RATE / 2 / TICK {
            let mut buses = [[[0.0; TICK]; 2]; 4];
            buses[body][0][0] = f32::from(u8::from(block == 0));
            sordino.process(&mut buses, TICK);
            let [mid, side] = &mut buses[body];
            radiator.process(mid, side, 1.0, 0.0);
            out.extend_from_slice(mid);
        }
        out
    };
    let (open, muted) = (heard(0.0), heard(mute));
    each(centres, |centre| {
        let mut power = [0.0; 2];
        for step in 0..24 {
            let at = centre * ((f64::from(step) + 0.5) / 24.0 * share - share * 0.5).exp2();
            power[0] += goertzel(&open, 48_000.0, at).powi(2);
            power[1] += goertzel(&muted, 48_000.0, at).powi(2);
        }
        db(power[1] / power[0])
    })
}

#[test]
fn a_muted_violin_has_the_measured_shape_and_not_a_low_passs() {
    // Third octaves of the change each mute makes, from the recordings of Zenodo record
    // 15109018: means of three sixths of an octave, from 250 Hz up.
    let centres = [
        250.0, 315.0, 397.0, 500.0, 630.0, 794.0, 1_000.0, 1_260.0, 1_587.0, 2_000.0, 2_520.0,
        3_175.0, 4_000.0, 5_040.0,
    ];
    let measured: [[f64; 14]; 3] = [
        [
            5.7, 3.2, -0.8, -5.6, -1.2, -3.5, -10.1, -12.9, -13.1, -12.0, -12.6, -11.9, -6.3, -2.8,
        ],
        [
            -8.8, -14.8, -16.2, -19.2, -17.1, -14.0, -12.9, -11.1, -14.2, -17.6, -17.1, -16.0,
            -14.6, -12.7,
        ],
        [
            -0.3, 0.3, 0.4, -1.6, 0.1, 1.4, -0.6, -1.7, -4.7, -9.6, -12.7, -12.9, -9.2, -5.1,
        ],
    ];
    let sixths: Vec<f64> = centres
        .iter()
        .flat_map(|centre: &f64| [-1.0, 0.0, 1.0].map(|n: f64| centre * (n / 6.0).exp2()))
        .collect();
    for (((name, mute), measured), limit) in MUTED.into_iter().zip(measured).zip([5.0, 4.0, 3.0]) {
        let bands = muted_bands(0, mute, &sixths, 1.0 / 6.0);
        let thirds: Vec<f64> = bands
            .chunks(3)
            .map(|part| {
                db(part
                    .iter()
                    .map(|level| 10.0_f64.powf(level / 10.0))
                    .sum::<f64>()
                    / 3.0)
            })
            .collect();
        println!("{name}: {thirds:.1?}");
        for ((got, wanted), centre) in thirds.iter().zip(measured).zip(centres) {
            assert!(
                (got - wanted).abs() < limit,
                "{name} at {centre} Hz: {got:.1} dB, measured {wanted}"
            );
        }
    }
}

#[test]
fn a_concert_mute_lifts_each_body_low_down_and_cuts_it_above() {
    for (body, low, high) in [
        (0, (252.0, 3.4), (504.0, -7.6)),
        (1, (200.0, 5.2), (400.0, -10.7)),
        (2, (79.0, 2.6), (504.0, -13.8)),
        (3, (79.0, 0.9), (100.0, -8.5)),
    ] {
        let got = muted_bands(body, 1.0, &[low.0, high.0], 1.0 / 3.0);
        println!("body {body}: {got:.1?}");
        assert!(
            (got[0] - low.1).abs() < 1.5 && (got[1] - high.1).abs() < 1.5,
            "body {body}: {got:.1?} against {} and {}",
            low.1,
            high.1
        );
    }
}

#[test]
fn a_mute_goes_on_and_comes_off_a_sounding_string_without_a_click() {
    let mut worst = Vec::new();
    for (name, mute) in MUTED {
        for ringing in [false, true] {
            let take = |moved: bool| {
                let mut violin = strings(
                    &[
                        ("instrument", 1.0),
                        ("players", 1.0),
                        ("vibrato", 0.0),
                        ("release", 3.0),
                    ],
                    48_000.0,
                );
                violin.render(RATE, &[on(55, 0.8)]);
                if ringing {
                    violin.render(4_800, &[off(55)]);
                }
                let mut heard = violin.render(2_400, &[]);
                for value in [mute, 0.0] {
                    if moved {
                        violin.set_param("mute", value);
                    }
                    heard.extend(violin.render(4_800, &[]));
                }
                largest_step(&heard, 55)
            };
            worst.push((name, ringing, take(true) - take(false)));
        }
    }
    println!("{worst:.2?}");
    assert!(worst.iter().all(|step| step.2 < 1.0), "{worst:.2?}");
}
