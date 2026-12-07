use crate::diagnostic::Diagnostic;
use crate::geometry::FrameRate;
use crate::ids::EpisodeId;
use crate::project::{
    AuthoringMode, AvchdResolution, DiscCapacity, DvdProfile, EncodingPriority, H264Level,
    LayerBreakMode,
};
use serde::{Deserialize, Serialize};

/// Capacity policy shared by the planner and the UI.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
// A field missing from a project file takes the default instead of refusing
// the project («missing field», F-558).
#[serde(rename_all = "camelCase", default)]
pub struct BudgetPolicy {
    /// Share of the nominal capacity to fill. 999_000 = 99.9 %; 990_000 and
    /// above mean «fill the disc» (`disc_fill_ppm`).
    pub target_fill_ppm: u32,
    /// Reserve on top of the disc structure the planner counts itself
    /// (IFO, file system, menus). 0 by default; the 30_000 (3 %) saved by
    /// earlier versions is read as 0 (`extra_reserve_ppm`).
    pub header_margin_ppm: u32,
    /// MPEG-PS + NAV estimate applied to elementary streams. 25_000 = 2.5 %.
    pub mux_overhead_ppm: u32,
    /// NAV overhead applied when measuring an already muxed `.mpg`. 10_000 = 1 %.
    pub nav_overhead_ppm: u32,
    pub fixed_reserve_bytes: u64,
    pub min_video_kbps: u32,
    pub max_video_kbps: u32,
    pub default_ac3_kbps: u16,
}

impl Default for BudgetPolicy {
    fn default() -> Self {
        Self {
            target_fill_ppm: DISC_FILL_PPM,
            header_margin_ppm: 0,
            mux_overhead_ppm: 25_000,
            nav_overhead_ppm: 10_000,
            fixed_reserve_bytes: 0,
            min_video_kbps: 2_500,
            max_video_kbps: 9_800,
            default_ac3_kbps: 192,
        }
    }
}

/// What the disc is filled to when the project asks for a full disc: 99.9 %
/// of the nominal capacity. The nominal DVD-5 (4,700,000,000 bytes) is
/// already under the smallest blank (DVD+R, 4,700,372,992 bytes).
pub const DISC_FILL_PPM: u32 = 999_000;
/// The fill target and header reserve saved by versions before 1.3.7 (99 %
/// of the capacity minus a fixed 3 %): they meant «as full as it goes», with
/// reserves that measured 141 MB where the structure took 0.8 MB (QA
/// `iso-137e`).
pub const LEGACY_TARGET_FILL_PPM: u32 = 990_000;
pub const LEGACY_HEADER_MARGIN_PPM: u32 = 30_000;

impl BudgetPolicy {
    /// The share of the nominal capacity to fill: `DISC_FILL_PPM` for a
    /// full disc (the usual target and anything above it), or the
    /// project's own lower target.
    pub fn disc_fill_ppm(&self) -> u32 {
        if self.target_fill_ppm >= LEGACY_TARGET_FILL_PPM {
            DISC_FILL_PPM
        } else {
            self.target_fill_ppm
        }
    }

    /// The reserve asked on top of the structure the planner counts; the
    /// 3 % default of earlier versions counts as none.
    pub fn extra_reserve_ppm(&self) -> u32 {
        if self.header_margin_ppm == LEGACY_HEADER_MARGIN_PPM {
            0
        } else {
            self.header_margin_ppm
        }
    }

    /// Bytes the disc may hold, before the structure (IFO, menus) is taken
    /// out: the fill target of `bytes`, minus the extra and fixed reserves.
    pub fn fill_bytes(&self, bytes: u64) -> u64 {
        let bytes = bytes as u128;
        let target = bytes * self.disc_fill_ppm() as u128 / 1_000_000;
        let extra = bytes * self.extra_reserve_ppm() as u128 / 1_000_000;
        target
            .saturating_sub(extra)
            .saturating_sub(self.fixed_reserve_bytes as u128) as u64
    }

    /// Maximum bytes available for VOBs (menus and IFO included) on a DVD.
    /// This is the number the planner must not exceed.
    pub fn effective_vob_bytes(&self, capacity: DiscCapacity) -> u64 {
        self.fill_bytes(capacity.nominal_bytes())
    }

    pub fn header_margin_bytes(&self, capacity: DiscCapacity) -> u64 {
        (capacity.nominal_bytes() as u128 * self.extra_reserve_ppm() as u128 / 1_000_000) as u64
    }

    pub fn mux_factor(&self) -> f64 {
        1.0 + self.mux_overhead_ppm as f64 / 1_000_000.0
    }

    pub fn nav_factor(&self) -> f64 {
        1.0 + self.nav_overhead_ppm as f64 / 1_000_000.0
    }

    pub fn validate(&self) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();
        if self.target_fill_ppm > 1_000_000 {
            diagnostics.push(Diagnostic::error(
                "E_TARGET_FILL",
                "El objetivo de llenado no puede superar 1.000.000 ppm.",
            ));
        }
        if self.header_margin_ppm > 1_000_000 || self.mux_overhead_ppm > 1_000_000 {
            diagnostics.push(Diagnostic::error(
                "E_OVERHEAD_RANGE",
                "Los márgenes de cabecera y multiplexación deben estar entre 0 y 1.000.000 ppm.",
            ));
        }
        if self.header_margin_ppm as u64 + self.mux_overhead_ppm as u64 >= 1_000_000 {
            diagnostics.push(Diagnostic::error(
                "E_OVERHEAD_SUM",
                "La suma de márgenes deja el presupuesto de video en cero.",
            ));
        }
        if self.min_video_kbps == 0 || self.min_video_kbps > self.max_video_kbps {
            diagnostics.push(Diagnostic::error(
                "E_VIDEO_KBPS_RANGE",
                "El rango de bitrate de video no es válido.",
            ));
        }
        if !crate::project::AC3_BITRATES_KBPS.contains(&self.default_ac3_kbps) {
            diagnostics.push(Diagnostic::warning(
                "W_AC3_KBPS",
                "El bitrate AC-3 por defecto no es uno de los valores habituales de DVD.",
            ));
        }
        diagnostics
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AvchdPlanDetails {
    pub resolution: AvchdResolution,
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub interlaced: bool,
    pub level: H264Level,
    pub ts_overhead_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BitratePlan {
    pub mode: AuthoringMode,
    pub capacity_bytes: u64,
    pub header_margin_bytes: u64,
    pub target_bytes: u64,
    pub intro_bytes: u64,
    pub menus_bytes: u64,
    pub episode_audio_bytes: u64,
    pub subtitle_bytes: u64,
    pub ifo_bytes: u64,
    pub video_budget_bytes: u64,
    pub total_duration_ms: u64,
    pub video_kbps: u32,
    /// Perfil DVD; en AVCHD se mantiene como valor informativo heredado.
    pub profile: DvdProfile,
    pub avchd: Option<AvchdPlanDetails>,
    /// Sector ECC-aligned donde debería caer el cambio de capa en DVD-9.
    pub layer_break_sector: Option<u64>,
    pub layer_break_mode: Option<LayerBreakMode>,
    pub per_episode: Vec<EpisodeBitrate>,
    pub fill_ppm: u32,
    pub feasible: bool,
    pub fallback: Option<PlanFallback>,
    pub warnings: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeBitrate {
    pub episode: EpisodeId,
    pub duration_ms: u64,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    pub priority: EncodingPriority,
    pub estimated_bytes: u64,
    /// The video stream is copied as-is (no re-encode).
    #[serde(default)]
    pub stream_copy: bool,
    /// Why the stream is or is not copied (Spanish explanation).
    #[serde(default)]
    pub stream_copy_note: Option<String>,
    /// Stable code of the stream-copy decision (`COPY_OK`, `COPY_CODEC`…).
    #[serde(default)]
    pub stream_copy_code: Option<String>,
    /// The most video rate this disc allows this episode (kb/s): a fixed
    /// rate above it is lowered to it (1.3.9, F-997).
    #[serde(default)]
    pub max_video_kbps: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlanFallback {
    SwitchToHalfD1 { estimated_kbps: u32 },
    LowerAudioBitrate { from_kbps: u16, to_kbps: u16 },
    ReduceFillTarget { new_fill_ppm: u32 },
    SplitAcrossDiscs { suggested_discs: u8 },
    SwitchToAvchdSd { estimated_kbps: u32 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dvd5_effective_budget_matches_plan() {
        let policy = BudgetPolicy::default();
        assert_eq!(
            policy.effective_vob_bytes(DiscCapacity::Dvd5),
            4_695_300_000
        );
        assert_eq!(policy.header_margin_bytes(DiscCapacity::Dvd5), 0);
    }

    #[test]
    fn blu_ray_capacities_expose_nominal_and_effective_bytes() {
        assert_eq!(DiscCapacity::Bd25.nominal_bytes(), 25_000_000_000);
        assert_eq!(DiscCapacity::Bd50.nominal_bytes(), 50_000_000_000);
        assert_eq!(DiscCapacity::Bd25.effective_bytes(), 24_996_709_662);
        assert_eq!(DiscCapacity::Bd50.effective_bytes(), 49_993_419_325);
        assert!(DiscCapacity::Bd25.is_blu_ray());
        assert_eq!(DiscCapacity::Bd25.max_video_kbps(), 38_000);
        assert_eq!(DiscCapacity::Dvd9.max_video_kbps(), 9_800);
    }

    #[test]
    fn default_policy_is_valid() {
        let diagnostics = BudgetPolicy::default().validate();
        assert!(diagnostics.iter().all(|d| !d.is_error()));
    }

    #[test]
    fn earlier_defaults_mean_a_full_disc() {
        let earlier = BudgetPolicy {
            target_fill_ppm: LEGACY_TARGET_FILL_PPM,
            header_margin_ppm: LEGACY_HEADER_MARGIN_PPM,
            ..BudgetPolicy::default()
        };
        let now = BudgetPolicy::default();
        assert_eq!(
            earlier.effective_vob_bytes(DiscCapacity::Dvd5),
            now.effective_vob_bytes(DiscCapacity::Dvd5)
        );
        assert_eq!(now.effective_vob_bytes(DiscCapacity::Dvd5), 4_695_300_000);
        let own = BudgetPolicy {
            target_fill_ppm: 900_000,
            header_margin_ppm: 10_000,
            ..BudgetPolicy::default()
        };
        assert_eq!(own.effective_vob_bytes(DiscCapacity::Dvd5), 4_183_000_000);
    }

    #[test]
    fn rejects_impossible_overhead() {
        let policy = BudgetPolicy {
            header_margin_ppm: 600_000,
            mux_overhead_ppm: 500_000,
            ..BudgetPolicy::default()
        };
        let diagnostics = policy.validate();
        assert!(diagnostics.iter().any(|d| d.code == "E_OVERHEAD_SUM"));
    }
}
