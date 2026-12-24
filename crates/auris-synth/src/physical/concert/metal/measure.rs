//! The way the recordings of tam-tams were measured, for the tests: octave bands, a short
//! envelope, how long after the stroke it is highest, and how fast it falls from there.

use std::f64::consts::TAU;

pub(super) const RATE: f64 = 48_000.0;

pub(super) const OCTAVES: [f64; 9] = [
    63.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0,
];

pub(super) fn samples(seconds: f64) -> usize {
    (seconds * RATE) as usize
}

pub(super) fn db(power: f64) -> f64 {
    10.0 * power.max(1.0e-30).log10()
}

pub(super) fn mean_square(sound: &[f32]) -> f64 {
    sound.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / sound.len() as f64
}

/// Prints a measurement beside its limits and holds it to them.
pub(super) fn check(what: &str, value: f64, low: f64, high: f64) {
    println!("{what}: {value:.2} ({low} to {high})");
    assert!(
        (low..=high).contains(&value),
        "{what}: {value:.2} ({low} to {high})"
    );
}

/// Fourier transform in place; the length is a power of two.
fn transform(re: &mut [f64], im: &mut [f64], back: bool) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut span = 1;
    while span < n {
        let turn = if back { TAU } else { -TAU } / (2 * span) as f64;
        for k in 0..span {
            let (sine, cosine) = (turn * k as f64).sin_cos();
            for a in (k..n).step_by(2 * span) {
                let b = a + span;
                let x = re[b] * cosine - im[b] * sine;
                let y = re[b] * sine + im[b] * cosine;
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                re[a] += x;
                im[a] += y;
            }
        }
        span *= 2;
    }
}

/// A sound taken apart once, to look at any part of it.
pub(super) struct Spectrum {
    re: Vec<f64>,
    im: Vec<f64>,
    rate: f64,
    length: usize,
    /// Silence put before it, for filters that look both ways.
    lead: usize,
}

impl Spectrum {
    pub(super) fn new(sound: &[f32], rate: f64) -> Self {
        let lead = (0.5 * rate) as usize;
        let n = (sound.len() + 2 * lead).next_power_of_two();
        let mut re = vec![0.0; n];
        for (to, from) in re[lead..].iter_mut().zip(sound) {
            *to = f64::from(*from);
        }
        let mut im = vec![0.0; n];
        transform(&mut re, &mut im, false);
        Self {
            re,
            im,
            rate,
            length: sound.len(),
            lead,
        }
    }

    /// What lies between `low` and `high`, with no shift in time: a Butterworth filter of the
    /// third order, run both ways.
    pub(super) fn band(&self, low: f64, high: f64) -> Vec<f64> {
        let n = self.re.len();
        let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
        for bin in 1..n / 2 {
            let hz = bin as f64 * self.rate / n as f64;
            let off = (hz * hz - low * high) / (hz * (high - low));
            let gain = 2.0 / (n as f64 * (1.0 + off.powi(6)));
            re[bin] = gain * self.re[bin];
            im[bin] = gain * self.im[bin];
        }
        transform(&mut re, &mut im, true);
        re[self.lead..self.lead + self.length].to_vec()
    }

    pub(super) fn octave(&self, centre: f64) -> Band {
        let high = (centre * 1.41).min(0.49 * self.rate);
        Band::new(&self.band(centre / 1.41, high), centre, self.rate)
    }
}

/// How the power in one band goes.
pub(super) struct Band {
    /// Seconds from one value to the next.
    hop: f64,
    power: Vec<f64>,
    highest: usize,
}

impl Band {
    fn new(sound: &[f64], centre: f64, rate: f64) -> Self {
        let window = ((4.0 / centre).max(0.010) * rate) as usize;
        let hop = window / 4;
        let mut sums = vec![0.0; sound.len() + 1];
        for (n, x) in sound.iter().enumerate() {
            sums[n + 1] = sums[n] + x * x;
        }
        let power: Vec<f64> = (0..sound.len() - window)
            .step_by(hop)
            .map(|n| (sums[n + window] - sums[n]) / window as f64)
            .collect();
        let highest = (0..power.len())
            .max_by(|a, b| power[*a].total_cmp(&power[*b]))
            .unwrap_or(0);
        Self {
            hop: hop as f64 / rate,
            power,
            highest,
        }
    }

    pub(super) fn level(&self) -> f64 {
        db(self.power[self.highest])
    }

    /// Level of the whole of it, which is far steadier than that of its highest moment.
    pub(super) fn mean(&self) -> f64 {
        db(self.power.iter().sum::<f64>() / self.power.len() as f64)
    }

    /// Milliseconds after the stroke at which it is loudest.
    pub(super) fn blooms(&self) -> f64 {
        1_000.0 * self.hop * (self.highest as f64 + 2.0)
    }

    /// Seconds to -60 dB, from the first twenty after the highest.
    pub(super) fn rings(&self) -> f64 {
        let fall = &self.power[self.highest..];
        // What an exponential would still hold where the sound was cut.
        let half = &fall[fall.len() / 2..];
        let slope = (half[0] / half[half.len() - 1]).ln() / (half.len() - 1) as f64;
        let mut left = half[half.len() - 1] / slope.max(1.0e-9);
        let mut curve: Vec<f64> = fall
            .iter()
            .rev()
            .map(|power| {
                left += power;
                db(left)
            })
            .collect();
        curve.reverse();
        let points: Vec<(f64, f64)> = curve
            .iter()
            .enumerate()
            .filter(|(_, level)| (1.0..=21.0).contains(&(curve[0] - **level)))
            .map(|(n, level)| (n as f64 * self.hop, *level))
            .collect();
        let count = points.len() as f64;
        let x = points.iter().map(|p| p.0).sum::<f64>() / count;
        let y = points.iter().map(|p| p.1).sum::<f64>() / count;
        let above: f64 = points.iter().map(|p| (p.0 - x) * (p.1 - y)).sum();
        let below: f64 = points.iter().map(|p| (p.0 - x).powi(2)).sum();
        -60.0 * below / above
    }
}

fn hann(k: usize, n: usize) -> f64 {
    0.5 - 0.5 * (TAU * k as f64 / n as f64).cos()
}

/// Mean frequency and level of the tenth of a second around `seconds`.
pub(super) fn colour_at(sound: &[f32], seconds: f64) -> (f64, f64) {
    let part = &sound[samples(seconds - 0.05)..samples(seconds + 0.05)];
    let shaped: Vec<f32> = part
        .iter()
        .enumerate()
        .map(|(k, x)| x * hann(k, part.len()) as f32)
        .collect();
    let spectrum = Spectrum::new(&shaped, RATE);
    let width = RATE / spectrum.re.len() as f64;
    let (mut sum, mut all) = (0.0, 0.0);
    for bin in (40.0 / width) as usize..(20_000.0 / width) as usize {
        let power = spectrum.re[bin].powi(2) + spectrum.im[bin].powi(2);
        sum += power * bin as f64 * width;
        all += power;
    }
    (sum / all, db(mean_square(part)))
}

/// Spectral lines in each hundred hertz from 1 to 3 kHz that stand ten decibels over what is
/// around them, in the second from `from`.
pub(super) fn lines(sound: &[f32], from: f64) -> f64 {
    let second = &sound[samples(from)..samples(from + 1.0)];
    let shaped: Vec<f64> = second
        .iter()
        .enumerate()
        .map(|(k, x)| f64::from(*x) * hann(k, second.len()))
        .collect();
    let levels: Vec<f64> = (1_000..=3_000)
        .map(|hz| {
            let (sine, cosine) = (TAU * f64::from(hz) / RATE).sin_cos();
            let (mut c, mut s, mut re, mut im) = (1.0, 0.0, 0.0, 0.0);
            for x in &shaped {
                re += x * c;
                im += x * s;
                (c, s) = (c * cosine - s * sine, s * cosine + c * sine);
            }
            db(re * re + im * im)
        })
        .collect();
    let found = (1..levels.len() - 1)
        .filter(|&k| {
            let mut near = levels[k.saturating_sub(50)..(k + 51).min(levels.len())].to_vec();
            near.sort_by(f64::total_cmp);
            levels[k] > levels[k - 1]
                && levels[k] >= levels[k + 1]
                && levels[k] - near[near.len() / 2] > 10.0
        })
        .count();
    found as f64 / 20.0
}

/// How unevenly the power between `low` and `high` goes from the fourth second on, in decibels
/// once its slow drift is taken out, and how much it repeats itself 40 to 900 ms on.
pub(super) fn ripple(sound: &[f32], low: f64, high: f64) -> (f64, f64) {
    let keep = (-TAU * 25.0 / RATE).exp();
    let mut power: Vec<f64> = Spectrum::new(sound, RATE)
        .band(low, high)
        .iter()
        .map(|x| x * x)
        .collect();
    let mut state = 0.0;
    for x in &mut power {
        state = keep * state + (1.0 - keep) * *x;
        *x = state;
    }
    for x in power.iter_mut().rev() {
        state = keep * state + (1.0 - keep) * *x;
        *x = state;
    }
    let levels: Vec<f64> = power.iter().step_by(480).map(|p| db(*p)).collect();
    let levels = &levels[400..levels.len() - 50];
    let level: Vec<f64> = (0..levels.len())
        .map(|n| {
            let near = &levels[n.saturating_sub(25)..(n + 25).min(levels.len())];
            levels[n] - near.iter().sum::<f64>() / near.len() as f64
        })
        .collect();
    let together = |by: usize| -> f64 { level.iter().zip(&level[by..]).map(|(a, b)| a * b).sum() };
    let own = together(0);
    let repeats = (4..=90)
        .filter(|by| together(*by) > together(by - 1) && together(*by) >= together(by + 1))
        .map(|by| together(by) / own)
        .fold(0.0, f64::max);
    ((own / level.len() as f64).sqrt(), repeats)
}
