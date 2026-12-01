//! Disc-wide bitrate split (1.3.7). Every episode's analysis pass runs first;
//! the disc's room is then shared in proportion to the measured complexity
//! (the same quantiser, so about the same quality, for every episode), and
//! what each finished episode really takes on the disc corrects the shares of
//! the episodes still to encode. Only the last episodes, which nothing comes
//! after, keep their own error: a margin of `FINAL_WINDOW_MARGIN` of their
//! size covers it.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Margin for the episodes that finish last, which nothing after them can
/// correct. A 12-episode DVD with a 1 % margin landed 13.5 MB (0.29 %)
/// under its episodes' room, about half of it the subtitle reserve (QA
/// `iso-137f`).
const FINAL_WINDOW_MARGIN: f64 = 0.005;

/// What the finished episodes taught about the size model is applied to the
/// rest only within these bounds.
const CORRECTION_RANGE: (f64, f64) = (0.95, 1.10);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum FillState {
    Pending,
    Started { kbps: u32, predicted: f64 },
    Done { bytes: u64, predicted: Option<f64> },
}

#[derive(Debug, Clone)]
pub(crate) struct FillEntry {
    pub duration_ms: u64,
    /// Encoding priority (`EncodingPriority::weight`).
    pub weight: f64,
    /// Analysis-pass complexity (bits × quantiser scale); `None` when the
    /// encoder has no analysis pass (hardware, copy) or it could not be read.
    pub complexity: Option<f64>,
    pub min_kbps: u32,
    pub max_kbps: u32,
    /// Bytes on the disc that do not depend on the video rate (audio,
    /// subtitles, the container's fixed cost).
    pub fixed_bytes: f64,
    /// Bytes on the disc per kb/s of video (duration and container share).
    pub bytes_per_kbps: f64,
    pub state: FillState,
}

impl FillEntry {
    pub fn predict(&self, kbps: u32) -> f64 {
        self.fixed_bytes + self.bytes_per_kbps * f64::from(kbps)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FillController {
    /// Bytes the episodes may take together on the disc.
    pub target_bytes: u64,
    pub entries: Vec<FillEntry>,
    /// Episodes encoded at the same time: the last ones cannot be corrected.
    pub window: usize,
}

impl FillController {
    pub fn new(target_bytes: u64, entries: Vec<FillEntry>, window: usize) -> Self {
        Self {
            target_bytes,
            entries,
            window: window.max(1),
        }
    }

    /// Real size over predicted size of the finished episodes, bounded.
    fn correction(&self) -> f64 {
        let (real, predicted) = self
            .entries
            .iter()
            .filter_map(|entry| match entry.state {
                FillState::Done {
                    bytes,
                    predicted: Some(predicted),
                } if predicted > 0.0 => Some((bytes as f64, predicted)),
                _ => None,
            })
            .fold((0.0, 0.0), |(r, p), (real, predicted)| {
                (r + real, p + predicted)
            });
        if predicted <= 0.0 {
            return 1.0;
        }
        (real / predicted).clamp(CORRECTION_RANGE.0, CORRECTION_RANGE.1)
    }

    /// Complexity per millisecond of each entry; entries without one take
    /// the mean of the others (or 1: an even split when none has one).
    fn density(&self) -> Vec<f64> {
        let known: Vec<f64> = self
            .entries
            .iter()
            .filter_map(|entry| {
                entry
                    .complexity
                    .filter(|value| *value > 0.0)
                    .map(|value| value / entry.duration_ms.max(1) as f64)
            })
            .collect();
        let fallback = if known.is_empty() {
            1.0
        } else {
            known.iter().sum::<f64>() / known.len() as f64
        };
        self.entries
            .iter()
            .map(|entry| {
                entry
                    .complexity
                    .filter(|value| *value > 0.0)
                    .map(|value| value / entry.duration_ms.max(1) as f64)
                    .unwrap_or(fallback)
            })
            .collect()
    }

    /// Video kb/s for every pending entry (others: their current rate or 0),
    /// sharing what is left of the target after the finished episodes (their
    /// real size) and the ones being encoded (their corrected prediction).
    pub fn allocation(&self) -> Vec<u32> {
        let k = self.correction();
        let mut used = 0.0;
        for entry in &self.entries {
            match entry.state {
                FillState::Done { bytes, .. } => used += bytes as f64,
                FillState::Started { predicted, .. } => used += predicted * k,
                FillState::Pending => {}
            }
        }
        let pending: Vec<usize> = (0..self.entries.len())
            .filter(|index| self.entries[*index].state == FillState::Pending)
            .collect();
        let mut out: Vec<u32> = self
            .entries
            .iter()
            .map(|entry| match entry.state {
                FillState::Started { kbps, .. } => kbps,
                _ => 0,
            })
            .collect();
        if pending.is_empty() {
            return out;
        }
        // The last `window` episodes still to finish have nothing after them.
        let not_done: Vec<usize> = (0..self.entries.len())
            .filter(|index| !matches!(self.entries[*index].state, FillState::Done { .. }))
            .collect();
        let tail = &not_done[not_done.len().saturating_sub(self.window)..];
        let duration = |set: &[usize]| -> f64 {
            set.iter()
                .map(|index| self.entries[*index].duration_ms as f64)
                .sum()
        };
        let mut room = self.target_bytes as f64 - used;
        let tail_share = duration(tail) / duration(&not_done).max(1.0);
        room -= room.max(0.0) * tail_share * FINAL_WINDOW_MARGIN;

        let density = self.density();
        let rate = |index: usize, lambda: f64| -> u32 {
            let entry = &self.entries[index];
            let wanted = entry.weight.max(0.01) * density[index] * lambda;
            (wanted
                .round()
                .clamp(f64::from(entry.min_kbps), f64::from(entry.max_kbps))) as u32
        };
        let total = |lambda: f64| -> f64 {
            pending
                .iter()
                .map(|index| self.entries[*index].predict(rate(*index, lambda)) * k)
                .sum()
        };
        // Rates grow with lambda: find the largest lambda that fits.
        let mut low = 0.0f64;
        let mut high = 1.0f64;
        let ceiling: f64 = pending
            .iter()
            .map(|index| self.entries[*index].predict(self.entries[*index].max_kbps) * k)
            .sum();
        if ceiling <= room {
            for index in &pending {
                out[*index] = self.entries[*index].max_kbps;
            }
            return out;
        }
        while total(high) < room && high < 1e30 {
            high *= 2.0;
        }
        for _ in 0..200 {
            let middle = (low + high) / 2.0;
            if total(middle) <= room {
                low = middle;
            } else {
                high = middle;
            }
        }
        for index in &pending {
            out[*index] = rate(*index, low);
        }
        out
    }

    pub fn start(&mut self, index: usize, kbps: u32) {
        let predicted = self.entries[index].predict(kbps);
        self.entries[index].state = FillState::Started { kbps, predicted };
    }

    pub fn finish(&mut self, index: usize, bytes: u64) {
        let predicted = match self.entries[index].state {
            FillState::Started { predicted, .. } => Some(predicted),
            _ => None,
        };
        self.entries[index].state = FillState::Done { bytes, predicted };
    }

    /// Bytes the episodes take, finished ones measured, the rest predicted.
    pub fn expected_bytes(&self) -> f64 {
        let k = self.correction();
        self.entries
            .iter()
            .map(|entry| match entry.state {
                FillState::Done { bytes, .. } => bytes as f64,
                FillState::Started { predicted, .. } => predicted * k,
                FillState::Pending => entry.predict(entry.min_kbps) * k,
            })
            .sum()
    }
}

/// Rates chosen by earlier renders of the same disc, so an interrupted or
/// repeated render finds its finished episodes in the cache again.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct FillMemory {
    pub kbps: HashMap<String, u32>,
}

pub(crate) fn memory_path(cache_root: &Path, disc_key: &str) -> PathBuf {
    cache_root.join("fill").join(format!("{disc_key}.json"))
}

pub(crate) fn load_memory(path: &Path) -> FillMemory {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(crate) fn save_memory(path: &Path, memory: &FillMemory) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(memory) {
        let temporary = path.with_extension("json.tmp");
        if std::fs::write(&temporary, bytes).is_ok() {
            let _ = std::fs::rename(&temporary, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(minutes: u64, complexity: Option<f64>) -> FillEntry {
        let duration_ms = minutes * 60_000;
        FillEntry {
            duration_ms,
            weight: 1.0,
            complexity,
            min_kbps: 500,
            max_kbps: 9_800,
            fixed_bytes: 0.0,
            bytes_per_kbps: duration_ms as f64 / 8.0,
            state: FillState::Pending,
        }
    }

    #[test]
    fn an_even_split_fills_the_target() {
        // Two 60-minute episodes, 4 GB: about 4,400 kb/s each, minus the
        // margin of the last episode.
        let controller =
            FillController::new(4_000_000_000, vec![entry(60, None), entry(60, None)], 1);
        let rates = controller.allocation();
        assert_eq!(rates[0], rates[1]);
        let bytes: f64 = rates
            .iter()
            .zip(&controller.entries)
            .map(|(kbps, entry)| entry.predict(*kbps))
            .sum();
        assert!(bytes <= 4_000_000_000.0, "{bytes}");
        assert!(bytes > 3_970_000_000.0, "{bytes}");
    }

    #[test]
    fn complexity_shares_the_room() {
        // The second episode is twice as complex: it gets about twice the
        // rate (same quantiser).
        let controller = FillController::new(
            3_000_000_000,
            vec![entry(60, Some(1.0e9)), entry(60, Some(2.0e9))],
            1,
        );
        let rates = controller.allocation();
        let ratio = f64::from(rates[1]) / f64::from(rates[0]);
        assert!((ratio - 2.0).abs() < 0.01, "{rates:?}");
    }

    #[test]
    fn a_capped_episode_gives_its_room_to_the_others() {
        let mut easy = entry(60, Some(1.0e9));
        easy.max_kbps = 1_000;
        let controller = FillController::new(3_000_000_000, vec![easy, entry(60, Some(1.0e9))], 1);
        let rates = controller.allocation();
        assert_eq!(rates[0], 1_000);
        assert!(rates[1] > 4_000, "{rates:?}");
    }

    #[test]
    fn a_finished_episode_corrects_the_rest() {
        let entries = vec![entry(60, None), entry(60, None), entry(60, None)];
        let mut controller = FillController::new(6_000_000_000, entries, 1);
        let first = controller.allocation()[0];
        controller.start(0, first);
        // It came out 5 % larger than predicted: the others get less.
        let predicted = controller.entries[0].predict(first);
        controller.finish(0, (predicted * 1.05) as u64);
        let rates = controller.allocation();
        assert!(rates[1] < first, "{first} {rates:?}");
        let total: f64 = (predicted * 1.05)
            + rates[1..]
                .iter()
                .zip(&controller.entries[1..])
                .map(|(kbps, entry)| entry.predict(*kbps) * 1.05)
                .sum::<f64>();
        assert!(total <= 6_000_000_000.0, "{total}");
    }

    #[test]
    fn nothing_goes_over_the_maximum() {
        let controller = FillController::new(u64::MAX / 4, vec![entry(10, None)], 1);
        assert_eq!(controller.allocation(), vec![9_800]);
    }
}
