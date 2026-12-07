//! Chromaprint's audio fingerprint, written again in Rust for Kinodisc so
//! that no extra library is needed (1.3.9, item H). The method and its
//! constants come from Chromaprint by Lukáš Lalinský
//! (<https://github.com/acoustid/chromaprint>, MIT licence; see
//! THIRD-PARTY-NOTICES.md), its default configuration («TEST2»):
//!
//! - mono sound at 11 025 Hz, a Hamming-windowed FFT of 4096 samples every
//!   1365 samples (about 0.124 s);
//! - the energy of the bins from 28 to 3520 Hz folded into the 12 notes of
//!   the scale (chroma);
//! - a 5-step smoothing over time (0.25, 0.75, 1, 0.75, 0.25), then each
//!   row scaled to length 1 (rows quieter than 0.01 become zero);
//! - 16 classifiers, each a Haar-like filter over 16 rows of that chroma
//!   image whose value (the log ratio of two areas) is cut into 4 levels by
//!   three thresholds, Gray-coded into 2 bits: a 32-bit print per row.

use crate::fingerprint::fft;

/// Samples per FFT frame.
const FRAME: usize = 4_096;
/// Samples between frames (Chromaprint: frame size minus an overlap of
/// two thirds).
pub const HOP: usize = FRAME - (FRAME - FRAME / 3);
const SAMPLE_RATE: f64 = 11_025.0;
const MIN_FREQ: f64 = 28.0;
const MAX_FREQ: f64 = 3_520.0;
const NOTES: usize = 12;
const SMOOTHING: [f64; 5] = [0.25, 0.75, 1.0, 0.75, 0.25];
/// The widest classifier, in rows.
const WIDEST: usize = 16;
/// Samples from the start of a print's first frame to the end of the sound
/// it depends on: the smoothing and the widest filter, plus one frame.
pub const SPAN_SAMPLES: usize = (SMOOTHING.len() - 1 + WIDEST - 1) * HOP + FRAME;

struct Classifier {
    kind: u8,
    y: usize,
    height: usize,
    width: usize,
    thresholds: [f64; 3],
}

const fn c(
    kind: u8,
    y: usize,
    height: usize,
    width: usize,
    t0: f64,
    t1: f64,
    t2: f64,
) -> Classifier {
    Classifier {
        kind,
        y,
        height,
        width,
        thresholds: [t0, t1, t2],
    }
}

/// Chromaprint's `kClassifiersTest2`.
const CLASSIFIERS: [Classifier; 16] = [
    c(0, 4, 3, 15, 1.98215, 2.35817, 2.63523),
    c(4, 4, 6, 15, -1.03809, -0.651211, -0.282167),
    c(1, 0, 4, 16, -0.298702, 0.119262, 0.558497),
    c(3, 8, 2, 12, -0.105439, 0.0153946, 0.135898),
    c(3, 4, 4, 8, -0.142891, 0.0258736, 0.200632),
    c(4, 0, 3, 5, -0.826319, -0.590612, -0.368214),
    c(1, 2, 2, 9, -0.557409, -0.233035, 0.0534525),
    c(2, 7, 3, 4, -0.0646826, 0.00620476, 0.0784847),
    c(2, 6, 2, 16, -0.192387, -0.029699, 0.215855),
    c(2, 1, 3, 2, -0.0397818, -0.00568076, 0.0292026),
    c(5, 10, 1, 15, -0.53823, -0.369934, -0.190235),
    c(3, 6, 2, 10, -0.124877, 0.0296483, 0.139239),
    c(2, 1, 1, 14, -0.101475, 0.0225617, 0.231971),
    c(3, 5, 6, 4, -0.0799915, -0.00729616, 0.063262),
    c(1, 9, 2, 12, -0.272556, 0.019424, 0.302559),
    c(3, 4, 2, 14, -0.164292, -0.0321188, 0.0846339),
];

/// Summed-area table of the chroma image (rows = time, 12 columns).
struct Integral {
    sums: Vec<[f64; NOTES]>,
}

impl Integral {
    fn new(rows: &[[f64; NOTES]]) -> Self {
        let mut sums = Vec::with_capacity(rows.len());
        let mut previous = [0f64; NOTES];
        for row in rows {
            let mut current = [0f64; NOTES];
            let mut running = 0.0;
            for (column, value) in row.iter().enumerate() {
                running += value;
                current[column] = previous[column] + running;
            }
            sums.push(current);
            previous = current;
        }
        Self { sums }
    }

    /// Sum of rows `r1..r2` and columns `c1..c2`.
    fn area(&self, r1: usize, c1: usize, r2: usize, c2: usize) -> f64 {
        if r1 == r2 || c1 == c2 {
            return 0.0;
        }
        let at = |row: usize, column: usize| -> f64 {
            if row == 0 || column == 0 {
                0.0
            } else {
                self.sums[row - 1][column - 1]
            }
        };
        at(r2, c2) - at(r1, c2) - at(r2, c1) + at(r1, c1)
    }
}

fn subtract_log(a: f64, b: f64) -> f64 {
    ((1.0 + a) / (1.0 + b)).ln()
}

impl Classifier {
    fn value(&self, image: &Integral, x: usize) -> f64 {
        let (y, w, h) = (self.y, self.width, self.height);
        let area = |r1, c1, r2, c2| image.area(r1, c1, r2, c2);
        match self.kind {
            0 => subtract_log(area(x, y, x + w, y + h), 0.0),
            1 => {
                let h2 = h / 2;
                subtract_log(area(x, y + h2, x + w, y + h), area(x, y, x + w, y + h2))
            }
            2 => {
                let w2 = w / 2;
                subtract_log(area(x + w2, y, x + w, y + h), area(x, y, x + w2, y + h))
            }
            3 => {
                let (w2, h2) = (w / 2, h / 2);
                subtract_log(
                    area(x, y + h2, x + w2, y + h) + area(x + w2, y, x + w, y + h2),
                    area(x, y, x + w2, y + h2) + area(x + w2, y + h2, x + w, y + h),
                )
            }
            4 => {
                let h3 = h / 3;
                subtract_log(
                    area(x, y + h3, x + w, y + 2 * h3),
                    area(x, y, x + w, y + h3) + area(x, y + 2 * h3, x + w, y + h),
                )
            }
            _ => {
                let w3 = w / 3;
                subtract_log(
                    area(x + w3, y, x + 2 * w3, y + h),
                    area(x, y, x + w3, y + h) + area(x + 2 * w3, y, x + w, y + h),
                )
            }
        }
    }

    fn level(&self, value: f64) -> u32 {
        let [t0, t1, t2] = self.thresholds;
        let level = if value < t1 {
            if value < t0 {
                0
            } else {
                1
            }
        } else if value < t2 {
            2
        } else {
            3
        };
        // Gray code.
        [0, 1, 3, 2][level]
    }
}

/// One 32-bit print every `HOP` samples of mono sound at 11 025 Hz.
pub fn prints(samples: &[f32]) -> Vec<u32> {
    if samples.len() < FRAME {
        return Vec::new();
    }
    let index_of = |hz: f64| (FRAME as f64 * hz / SAMPLE_RATE).round() as usize;
    let first_bin = index_of(MIN_FREQ).max(1);
    let last_bin = index_of(MAX_FREQ).min(FRAME / 2);
    let note_of: Vec<usize> = (0..last_bin)
        .map(|bin| {
            let hz = bin as f64 * SAMPLE_RATE / FRAME as f64;
            let octave = (hz / (440.0 / 16.0)).log2();
            ((NOTES as f64 * (octave - octave.floor())) as usize).min(NOTES - 1)
        })
        .collect();
    // Chromaprint scales the int16 samples by 1/32767 in the window; these
    // samples are already in -1..1.
    let window: Vec<f32> = (0..FRAME)
        .map(|i| {
            (0.54 - 0.46 * (i as f64 * 2.0 * std::f64::consts::PI / (FRAME - 1) as f64).cos())
                as f32
        })
        .collect();
    let mut re = vec![0f32; FRAME];
    let mut im = vec![0f32; FRAME];
    let mut chroma: Vec<[f64; NOTES]> = Vec::new();
    let mut start = 0;
    while start + FRAME <= samples.len() {
        for i in 0..FRAME {
            re[i] = samples[start + i] * window[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        let mut row = [0f64; NOTES];
        for bin in first_bin..last_bin {
            row[note_of[bin]] += f64::from(re[bin] * re[bin] + im[bin] * im[bin]);
        }
        chroma.push(row);
        start += HOP;
    }
    if chroma.len() < SMOOTHING.len() {
        return Vec::new();
    }
    let smoothed: Vec<[f64; NOTES]> = (0..=chroma.len() - SMOOTHING.len())
        .map(|first| {
            let mut row = [0f64; NOTES];
            for (step, weight) in SMOOTHING.iter().enumerate() {
                for note in 0..NOTES {
                    row[note] += chroma[first + step][note] * weight;
                }
            }
            let norm = row.iter().map(|value| value * value).sum::<f64>().sqrt();
            if norm < 0.01 {
                [0f64; NOTES]
            } else {
                row.map(|value| value / norm)
            }
        })
        .collect();
    if smoothed.len() < WIDEST {
        return Vec::new();
    }
    let image = Integral::new(&smoothed);
    (0..=smoothed.len() - WIDEST)
        .map(|x| {
            CLASSIFIERS.iter().fold(0u32, |bits, classifier| {
                (bits << 2) | classifier.level(classifier.value(&image, x))
            })
        })
        .collect()
}
