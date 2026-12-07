//! Audio fingerprints to find the intro and the credits that the episodes
//! of a series share (1.3.9, item H). Kinodisc's own code: FFmpeg only
//! decodes the sound (mono, 11 025 Hz); Chromaprint is not needed, since not
//! every FFmpeg build has it.
//!
//! Every 25 ms the energy of 17 bands between 300 and 2 000 Hz gives a
//! 16-bit print: bit `b` says whether the difference between bands `b` and
//! `b + 1` grew since the previous step (the Haitsma–Kalker idea). Two
//! episodes share a passage where their prints agree, frame after frame,
//! at one offset.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::MediaError;

/// Samples per second of the decoded sound.
pub const RATE: u32 = 11_025;
/// One print every `HOP` samples (25 ms). With 0.1 s two episodes could be
/// out of step by up to 50 ms, which flipped enough bits to split or miss a
/// real opening (QA m-139fw, Food Wars: 5 of 11 found whole).
pub const HOP: usize = 276;
/// Prints per second (about 40).
const PER_SECOND: usize = 40;
const WINDOW: usize = 2_048;
const BANDS: usize = 17;
/// Shortest shared passage that counts as an intro or credits (15 s).
const MIN_FRAMES: usize = 15 * PER_SECOND;
/// Frames averaged when deciding whether two passages agree (2 s).
const SMOOTH: usize = 2 * PER_SECOND;
/// A break in the agreement this short (a sound effect over the song) does
/// not end the passage (3 s).
const MAX_GAP: usize = 3 * PER_SECOND;
/// Offsets (best voted, at least 1 s apart) checked in full.
const OFFSETS_CHECKED: usize = 8;
/// Mean differing bits per print under which two frames agree (of 16).
const MAX_BIT_ERRORS: f32 = 4.5;

/// Milliseconds of print `index`.
pub fn frame_ms(index: usize) -> u64 {
    (index as u64 * HOP as u64 * 1_000) / u64::from(RATE)
}

/// In-place radix-2 FFT (`re`/`im` of a power-of-two length).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f32::consts::PI / len as f32;
        let (w_re, w_im) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(len) {
            let (mut cur_re, mut cur_im) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let t_re = re[b] * cur_re - im[b] * cur_im;
                let t_im = re[b] * cur_im + im[b] * cur_re;
                re[b] = re[a] - t_re;
                im[b] = im[a] - t_im;
                re[a] += t_re;
                im[a] += t_im;
                let next = cur_re * w_re - cur_im * w_im;
                cur_im = cur_re * w_im + cur_im * w_re;
                cur_re = next;
            }
        }
        len <<= 1;
    }
}

/// The FFT bins that make up each band (log-spaced from 300 to 2 000 Hz).
fn band_edges() -> [usize; BANDS + 1] {
    let mut edges = [0usize; BANDS + 1];
    let (low, high) = (300.0f32, 2_000.0f32);
    for (index, edge) in edges.iter_mut().enumerate() {
        let hz = low * (high / low).powf(index as f32 / BANDS as f32);
        *edge = (hz * WINDOW as f32 / RATE as f32).round() as usize;
    }
    edges
}

/// One 16-bit print per `HOP` samples of mono sound at `RATE`.
pub fn fingerprint_samples(samples: &[f32]) -> Vec<u16> {
    if samples.len() < WINDOW {
        return Vec::new();
    }
    let edges = band_edges();
    let hann: Vec<f32> = (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / WINDOW as f32).cos())
        .collect();
    let mut prints = Vec::new();
    let mut previous: Option<[f32; BANDS]> = None;
    let mut re = vec![0f32; WINDOW];
    let mut im = vec![0f32; WINDOW];
    let mut start = 0;
    while start + WINDOW <= samples.len() {
        for i in 0..WINDOW {
            re[i] = samples[start + i] * hann[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        let mut energy = [0f32; BANDS];
        for (band, value) in energy.iter_mut().enumerate() {
            for bin in edges[band]..edges[band + 1].max(edges[band] + 1) {
                *value += re[bin] * re[bin] + im[bin] * im[bin];
            }
            *value = (*value + 1e-9).ln();
        }
        if let Some(before) = previous {
            let mut bits = 0u16;
            for band in 0..BANDS - 1 {
                let now = energy[band] - energy[band + 1];
                let then = before[band] - before[band + 1];
                if now - then > 0.0 {
                    bits |= 1 << band;
                }
            }
            prints.push(bits);
        }
        previous = Some(energy);
        start += HOP;
    }
    prints
}

/// A passage two episodes share: where it starts in each and how long it
/// is, in prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedPassage {
    pub start_a: usize,
    pub start_b: usize,
    pub frames: usize,
}

/// The longest passage `a` and `b` share (at least 15 s), if any.
pub fn longest_shared(a: &[u16], b: &[u16]) -> Option<SharedPassage> {
    if a.len() < MIN_FRAMES || b.len() < MIN_FRAMES {
        return None;
    }
    // Offsets voted by prints that are exactly equal.
    let mut index: HashMap<u16, Vec<usize>> = HashMap::new();
    for (i, print) in a.iter().enumerate() {
        index.entry(*print).or_default().push(i);
    }
    let mut votes: HashMap<isize, u32> = HashMap::new();
    for (j, print) in b.iter().enumerate() {
        if let Some(positions) = index.get(print) {
            // Very common prints (silence) say nothing about the offset.
            if positions.len() > 256 {
                continue;
            }
            for i in positions {
                *votes.entry(*i as isize - j as isize).or_default() += 1;
            }
        }
    }
    let mut ranked: Vec<(isize, u32)> = votes.into_iter().collect();
    ranked.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
    // The best voted offsets, one per second of offset (neighbouring offsets
    // are the same passage), each also tried one frame either side.
    let mut chosen: Vec<isize> = Vec::new();
    for (offset, _) in ranked {
        if chosen.len() == OFFSETS_CHECKED {
            break;
        }
        if chosen
            .iter()
            .all(|other| other.abs_diff(offset) >= PER_SECOND)
        {
            chosen.push(offset);
        }
    }
    let candidates: Vec<isize> = chosen
        .iter()
        .flat_map(|offset| [*offset - 1, *offset, *offset + 1])
        .collect();
    let mut best: Option<SharedPassage> = None;
    for offset in candidates {
        let first_b = if offset < 0 { (-offset) as usize } else { 0 };
        let first_a = (first_b as isize + offset) as usize;
        if first_a >= a.len() || first_b >= b.len() {
            continue;
        }
        let length = (a.len() - first_a).min(b.len() - first_b);
        if length < MIN_FRAMES {
            continue;
        }
        let errors: Vec<f32> = (0..length)
            .map(|k| (a[first_a + k] ^ b[first_b + k]).count_ones() as f32)
            .collect();
        // A frame agrees when the 2 s around it differ by few bits.
        let mut prefix = Vec::with_capacity(length + 1);
        prefix.push(0.0f32);
        for error in &errors {
            prefix.push(prefix.last().copied().unwrap_or(0.0) + error);
        }
        let window = SMOOTH.min(length);
        let agree: Vec<bool> = (0..length)
            .map(|k| {
                let from = k.saturating_sub(SMOOTH / 2).min(length - window);
                (prefix[from + window] - prefix[from]) / window as f32 <= MAX_BIT_ERRORS
            })
            .collect();
        // Runs of agreeing frames, joined across short breaks.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut k = 0;
        while k < length {
            if agree[k] {
                let start = k;
                while k < length && agree[k] {
                    k += 1;
                }
                match runs.last_mut() {
                    Some(last) if start - last.1 <= MAX_GAP => last.1 = k,
                    _ => runs.push((start, k)),
                }
            } else {
                k += 1;
            }
        }
        // The 2 s average starts a run late and ends it early: move each
        // edge out while the next quarter second still agrees.
        let edge = PER_SECOND / 4;
        let mean = |from: usize, to: usize| (prefix[to] - prefix[from]) / (to - from) as f32;
        for (start, end) in runs.iter_mut() {
            while *start >= edge && mean(*start - edge, *start) <= MAX_BIT_ERRORS {
                *start -= edge;
            }
            while *end + edge <= length && mean(*end, *end + edge) <= MAX_BIT_ERRORS {
                *end += edge;
            }
        }
        for (start, end) in runs {
            let run = end - start;
            if run >= MIN_FRAMES && best.is_none_or(|best| run > best.frames) {
                best = Some(SharedPassage {
                    start_a: first_a + start,
                    start_b: first_b + start,
                    frames: run,
                });
            }
        }
    }
    best
}

/// Where an episode's intro and credits are (milliseconds from the start
/// of its video, before any trim).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repeats {
    pub intro: Option<(u64, u64)>,
    pub credits: Option<(u64, u64)>,
}

/// An intro starting this close to the start is cut; a later one comes
/// after a scene the episode needs, so it stays.
pub const INTRO_CUT_WITHIN_MS: u64 = 15_000;
/// Credits ending at most this far before the end of the video are cut;
/// a repeated passage earlier than that is not the credits.
pub const CREDITS_CUT_WITHIN_MS: u64 = 90_000;

impl Repeats {
    /// The intro, when it is safe to cut (it opens the episode).
    pub fn cuttable_intro(&self) -> Option<(u64, u64)> {
        self.intro
            .filter(|(start, _)| *start <= INTRO_CUT_WITHIN_MS)
    }

    /// The credits, when it is safe to cut them (they close the episode).
    pub fn cuttable_credits(&self, duration_ms: u64) -> Option<(u64, u64)> {
        self.credits
            .filter(|(_, end)| duration_ms.saturating_sub(*end) <= CREDITS_CUT_WITHIN_MS)
    }
}

/// The intro (in the first `head_ms`) and the credits (in the last
/// `tail_ms`) of every episode, each compared with its neighbour. `heads`
/// and `tails` are the prints of those parts; `tail_starts` where each tail
/// begins (ms).
pub fn repeats_of(heads: &[Vec<u16>], tails: &[Vec<u16>], tail_starts: &[u64]) -> Vec<Repeats> {
    let count = heads.len();
    let mut out = vec![Repeats::default(); count];
    if count < 2 {
        return out;
    }
    // Each episode is compared with the one before and the one after; the
    // longer passage wins (one neighbour can differ: a recap, a special
    // ending; QA m-139fw).
    let longest = |parts: &[Vec<u16>], index: usize| {
        [
            index.checked_sub(1),
            Some(index + 1).filter(|next| *next < count),
        ]
        .into_iter()
        .flatten()
        .filter_map(|other| longest_shared(&parts[index], &parts[other]))
        .max_by_key(|shared| (shared.frames, usize::MAX - shared.start_a))
    };
    for index in 0..count {
        if let Some(shared) = longest(heads, index) {
            out[index].intro = Some((
                frame_ms(shared.start_a),
                frame_ms(shared.start_a + shared.frames),
            ));
        }
        if let Some(shared) = longest(tails, index) {
            let base = tail_starts[index];
            out[index].credits = Some((
                base + frame_ms(shared.start_a),
                base + frame_ms(shared.start_a + shared.frames),
            ));
        }
    }
    out
}

/// Prints of `length_ms` of audio track `audio_index` from `start_ms`.
pub async fn fingerprint_file(
    path: impl AsRef<Path>,
    audio_index: u32,
    start_ms: u64,
    length_ms: u64,
) -> Result<Vec<u16>, MediaError> {
    let path = path.as_ref();
    if !path.is_file() {
        return Err(MediaError::NotAFile(path.display().to_string()));
    }
    let mut command = Command::from(kinodisc_toolchain::background_command(
        kinodisc_toolchain::resolve_binary("ffmpeg"),
    ));
    command
        .args(["-hide_banner", "-nostats", "-loglevel", "error"])
        .args(["-ss", &format!("{:.3}", start_ms as f64 / 1_000.0)])
        .arg("-protocol_whitelist")
        .arg(kinodisc_toolchain::MEDIA_PROTOCOL_WHITELIST)
        .arg("-i")
        .arg(path)
        .args(["-t", &format!("{:.3}", length_ms as f64 / 1_000.0)])
        .arg("-map")
        .arg(format!("0:a:{audio_index}"))
        .args(["-vn", "-sn", "-dn", "-ac", "1", "-ar"])
        .arg(RATE.to_string())
        .args(["-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| MediaError::Io(std::io::Error::other("ffmpeg sin salida estándar")))?;
    let read = async {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).await?;
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((bytes, status))
    };
    let (bytes, status) = tokio::time::timeout(Duration::from_secs(10 * 60), read)
        .await
        .map_err(|_| MediaError::Timeout)??;
    if !status.success() {
        return Err(MediaError::FfmpegFailed {
            code: status.code().unwrap_or(-1),
            stderr: String::new(),
        });
    }
    let samples: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect();
    Ok(fingerprint_samples(&samples))
}

/// How much of the start and the end of each episode is searched.
pub const HEAD_MS: u64 = 6 * 60_000;
pub const TAIL_MS: u64 = 5 * 60_000;

/// One episode to search: its video file, which audio track, and how long
/// it is (ms).
#[derive(Debug, Clone)]
pub struct EpisodeSound {
    pub path: std::path::PathBuf,
    pub audio_index: u32,
    pub duration_ms: u64,
}

/// Finds the intro and the credits of every episode (in order, as on the
/// disc), comparing each with its neighbour.
pub async fn detect_repeats(episodes: &[EpisodeSound]) -> Result<Vec<Repeats>, MediaError> {
    let mut heads = Vec::with_capacity(episodes.len());
    let mut tails = Vec::with_capacity(episodes.len());
    let mut tail_starts = Vec::with_capacity(episodes.len());
    for episode in episodes {
        // In a short video the two parts would overlap and the intro would
        // also be found as the "credits": each gets at most half.
        let half = episode.duration_ms / 2;
        let head = HEAD_MS.min(half);
        heads.push(fingerprint_file(&episode.path, episode.audio_index, 0, head).await?);
        let tail_start = episode.duration_ms.saturating_sub(TAIL_MS).max(half);
        tails.push(
            fingerprint_file(
                &episode.path,
                episode.audio_index,
                tail_start,
                episode.duration_ms - tail_start,
            )
            .await?,
        );
        tail_starts.push(tail_start);
    }
    Ok(repeats_of(&heads, &tails, &tail_starts))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic noise-like "music": a sum of tones whose pitches change
    /// every 0.3 s, from `seed`.
    fn music(seconds: f32, seed: u32) -> Vec<f32> {
        let mut state = seed.wrapping_mul(2_654_435_761).max(1);
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let total = (seconds * RATE as f32) as usize;
        let step = (0.3 * RATE as f32) as usize;
        let mut out = Vec::with_capacity(total);
        let mut tones = [0f32; 3];
        for i in 0..total {
            if i % step == 0 {
                for tone in &mut tones {
                    *tone = 300.0 + (next() % 1_700) as f32;
                }
            }
            let t = i as f32 / RATE as f32;
            out.push(
                tones
                    .iter()
                    .map(|hz| (2.0 * std::f32::consts::PI * hz * t).sin())
                    .sum::<f32>()
                    / 3.0,
            );
        }
        out
    }

    #[test]
    fn the_same_theme_is_found_at_different_places() {
        let theme = music(40.0, 7);
        // Episode A: 20 s of its own, the theme, 30 s of its own.
        let mut a = music(20.0, 1);
        a.extend(&theme);
        a.extend(music(30.0, 2));
        // Episode B: the theme right away, then 50 s of its own.
        let mut b = theme.clone();
        b.extend(music(50.0, 3));
        let pa = fingerprint_samples(&a);
        let pb = fingerprint_samples(&b);
        let shared = longest_shared(&pa, &pb).expect("shared theme");
        let start_a = frame_ms(shared.start_a);
        let start_b = frame_ms(shared.start_b);
        let length = frame_ms(shared.frames);
        assert!((19_000..=21_500).contains(&start_a), "{start_a}");
        assert!(start_b <= 1_500, "{start_b}");
        assert!((36_000..=41_000).contains(&length), "{length}");
    }

    #[test]
    fn a_theme_out_of_step_and_with_a_break_is_found_whole() {
        // The theme starts 17 ms off any print boundary in A, and 1 s of it
        // is covered by another sound. (Noise is not added: this synthetic
        // music leaves most bands silent, which real music does not.)
        let theme = music(60.0, 31);
        let mut a = music(20.017, 4);
        let mut covered = theme.clone();
        let from = (30.0 * RATE as f32) as usize;
        for (i, sample) in music(1.0, 99).into_iter().enumerate() {
            covered[from + i] = sample;
        }
        a.extend(&covered);
        a.extend(music(20.0, 5));
        let mut b = music(7.0, 6);
        b.extend(&theme);
        b.extend(music(15.0, 7));
        let shared =
            longest_shared(&fingerprint_samples(&a), &fingerprint_samples(&b)).expect("theme");
        let start_a = frame_ms(shared.start_a);
        let length = frame_ms(shared.frames);
        assert!(start_a.abs_diff(20_017) <= 1_000, "{start_a}");
        assert!(length.abs_diff(60_000) <= 2_000, "{length}");
    }

    #[test]
    fn different_music_shares_nothing() {
        let pa = fingerprint_samples(&music(60.0, 11));
        let pb = fingerprint_samples(&music(60.0, 12));
        assert_eq!(longest_shared(&pa, &pb), None);
    }

    #[test]
    fn neighbours_give_intro_and_credits() {
        let intro = music(30.0, 21);
        let credits = music(25.0, 22);
        let mut heads = Vec::new();
        let mut tails = Vec::new();
        for seed in 0..3 {
            let mut head = music(5.0 + seed as f32 * 3.0, 100 + seed);
            head.extend(&intro);
            head.extend(music(20.0, 200 + seed));
            heads.push(fingerprint_samples(&head));
            let mut tail = music(15.0, 300 + seed);
            tail.extend(&credits);
            tails.push(fingerprint_samples(&tail));
        }
        let found = repeats_of(&heads, &tails, &[600_000, 600_000, 600_000]);
        for (seed, repeats) in found.iter().enumerate() {
            let (start, end) = repeats.intro.expect("intro");
            let expected = 5_000 + seed as u64 * 3_000;
            assert!(start.abs_diff(expected) <= 1_500, "{seed}: {start}");
            assert!((end - start).abs_diff(30_000) <= 2_500, "{seed}: {end}");
            let (credits_start, _) = repeats.credits.expect("credits");
            assert!(
                credits_start.abs_diff(615_000) <= 1_500,
                "{seed}: {credits_start}"
            );
        }
    }

    #[test]
    fn only_an_opening_intro_and_closing_credits_are_cut() {
        let found = Repeats {
            intro: Some((10_000, 100_000)),
            credits: Some((1_200_000, 1_290_000)),
        };
        assert_eq!(found.cuttable_intro(), Some((10_000, 100_000)));
        // Credits ending 90 s before the end of a 23-min video: cut.
        assert!(found.cuttable_credits(1_380_000).is_some());
        // 91 s before the end: a passage in the middle, kept.
        assert!(found.cuttable_credits(1_381_000).is_none());
        let after_a_scene = Repeats {
            intro: Some((120_000, 210_000)),
            credits: None,
        };
        assert_eq!(after_a_scene.cuttable_intro(), None);
        assert_eq!(after_a_scene.cuttable_credits(1_380_000), None);
    }
}
