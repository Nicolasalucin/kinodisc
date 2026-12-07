//! Pure domain models and algorithms for Kinodisc.
//!
//! This crate deliberately contains no I/O and no process execution. Geometry,
//! navigation, project validation and capacity budgeting live here so they can
//! be tested without FFmpeg, dvdauthor or a display server.

pub mod budget;
pub mod diagnostic;
pub mod filters;
pub mod geometry;
pub mod ids;
pub mod language;
pub mod menu;
pub mod navigation;
pub mod presets;
pub mod project;

pub use budget::{AvchdPlanDetails, BitratePlan, BudgetPolicy, EpisodeBitrate, PlanFallback};
pub use diagnostic::{Diagnostic, Severity};
pub use filters::{CropMargins, Deinterlace, Denoise, Rotation, SideFill, VideoFilters};
pub use geometry::{
    even_ceil, even_floor, has_gap, normalize_rect, validate_layout, AspectRatio, CanvasSpec,
    FrameRange, FrameRate, LogicalRect, PixelRect, Point, TvStandard,
};
pub use ids::{AssetId, ButtonId, ChapterId, EpisodeId, JobId, MenuId, PlanId, ProjectId};
pub use language::{LanguageCode, LanguageInfo};
pub use menu::{
    ButtonAction, ButtonMotionConfig, ButtonShapeMask, ButtonStyleKind, IdleAction, ImageItem,
    Menu, MenuAudio, MenuBackground, MenuButton, MenuItem, MenuPlacement, MenuRole, MenuScaleMode,
    MenuTemplateId, MenuTemplatePage, MenuTiming, MenuTransition, MotionMenuConfig, NavOverride,
    ShapeItem, ShapeKind, ShapePattern, ShapeShadow, SubpictureColor, SubpicturePalette,
    SubpictureSpec, TextAlign, TextItem, ThumbnailSpec, TransitionEasing, VideoThumbnailItem,
};
pub use navigation::{
    resolve_navigation, EdgeSource, NavDirection, NavEdge, NavNode, NavPolicy, NavigationGraph,
};
pub use presets::PlayerPreset;
pub use project::{
    ac3_bitrate_supported, bdmv_frame_rate_code, AssetSource, AudioCodec, AudioDefaults,
    AudioFormat, AudioMastering, AudioStreamInfo, AuthoringMode, AvchdResolution, AvchdVideoConfig,
    BurnPreferences, ChannelMode, Chapter, DiscCapacity, DiscConfig, DvdProfile, DvdVideoConfig,
    EncodeOverride, EncodingPriority, Episode, EpisodeAudio, FirstPlay, H264Level, HdScan,
    LayerBreakMode, LoudnessTarget, MediaAsset, MediaChapter, MediaKind, MediaProbe, Mpeg2Facts,
    PlayAllConfig, PostAction, Project, ProxyInfo, SubtitleAlignment, SubtitleStreamInfo,
    SubtitleStyle, SubtitleTrack, VideoConfig, VideoEncodeMode, VideoScaleMode, VideoStreamInfo,
    AC3_BITRATES_KBPS, AC3_MIN_SURROUND_KBPS,
};

/// A number with `places` decimals and a decimal comma, as Spanish
/// messages write it («2,1 %», «0,07 GB»; F-881).
pub fn decimal(value: f64, places: usize) -> String {
    format!("{value:.places$}").replace('.', ",")
}

/// A size for the summary lines: in MB (one decimal) when `in_mb`, else in
/// GB (two decimals). One line uses one unit (F-1119).
pub fn size_text(bytes: u64, in_mb: bool) -> String {
    if in_mb {
        format!("{} MB", decimal(bytes as f64 / 1e6, 1))
    } else {
        format!("{} GB", decimal(bytes as f64 / 1e9, 2))
    }
}

/// A share of the disc: one decimal, two under 1 % so a short disc does not
/// read «0,0 %» (F-1112, F-1113).
pub fn percent_text(percent: f64) -> String {
    decimal(percent, if percent < 1.0 { 2 } else { 1 })
}

/// A path for a message, without Windows' long-path prefix (`\\?\`), which
/// only confuses (F-1114).
pub fn display_path(path: &std::path::Path) -> String {
    let text = path.display().to_string();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text
    }
}

/// «1 capítulo», «2 capítulos»: a count with the word in singular or plural
/// (F-889).
pub fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

#[cfg(test)]
mod decimal_tests {
    #[test]
    fn a_count_of_one_is_singular() {
        assert_eq!(super::count(1, "capítulo", "capítulos"), "1 capítulo");
        assert_eq!(super::count(0, "capítulo", "capítulos"), "0 capítulos");
        assert_eq!(super::count(3, "botón", "botones"), "3 botones");
    }

    #[test]
    fn spanish_messages_use_a_decimal_comma() {
        assert_eq!(super::decimal(2.14, 1), "2,1");
        assert_eq!(super::decimal(29.97, 3), "29,970");
        assert_eq!(super::decimal(98.0, 0), "98");
    }
}
