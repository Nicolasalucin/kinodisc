use crate::geometry::{normalize_rect, CanvasSpec, FrameRate, LogicalRect, PixelRect};
use crate::ids::{AssetId, ButtonId, EpisodeId, MenuId};
use crate::navigation::{resolve_navigation, NavPolicy, NavigationGraph};
use serde::{Deserialize, Serialize};

/// Where a menu lives in the DVD-Video virtual machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MenuPlacement {
    Vmgm,
    Vtsm { titleset: u8 },
}

/// Functional role of a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum MenuRole {
    Root,
    EpisodeSelect,
    ChapterSelect,
    Submenu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum MenuScaleMode {
    #[default]
    Cover,
    Contain,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ButtonStyleKind {
    TextOnly,
    Hotspot,
    ThumbnailCard,
    GlassPill,
    #[default]
    ClassicFrame,
    PlayBadge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ButtonShapeMask {
    #[default]
    Rectangle,
    RoundedRect,
    Circle,
    Star,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ButtonMotionConfig {
    #[serde(default)]
    pub source_start_ms: u64,
    #[serde(default = "default_motion_loop_ms")]
    pub loop_duration_ms: u64,
}

fn default_motion_loop_ms() -> u64 {
    10_000
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MotionMenuConfig {
    #[serde(default = "default_motion_duration_ms")]
    pub duration_ms: u64,
    #[serde(default = "default_true")]
    pub loop_enabled: bool,
    #[serde(default)]
    pub fade_in_ms: u64,
    #[serde(default)]
    pub fade_out_ms: u64,
    #[serde(default = "default_audio_volume")]
    pub audio_volume: f32,
}

fn default_motion_duration_ms() -> u64 {
    15_000
}

fn default_audio_volume() -> f32 {
    1.0
}

impl Default for MotionMenuConfig {
    fn default() -> Self {
        Self {
            duration_ms: default_motion_duration_ms(),
            loop_enabled: true,
            fade_in_ms: 500,
            fade_out_ms: 500,
            audio_volume: 1.0,
        }
    }
}

/// Visual menu definition. Rasterized layers are produced by the frontend and
/// sent to the backend separately in `MenuCompileRequest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum MenuTemplateId {
    CinemaDark,
    MultiPageTvGrid,
    ClassicCriterion,
    RetroCrt,
    Minimalist,
    Wedding,
    Birthday,
    Travel,
    Sports,
    Holidays,
    OldFilm,
    Nature,
    Documentary,
    Kids,
    Elegant,
    /// Text lists for long series (1.3): 12, 18 and 24 episodes a page.
    EpisodeList,
    SeasonIndex,
    CompactIndex,
    /// Occasion templates drawn after physical objects (1.3.9): a theatre
    /// with curtains and a marquee, a film reel, a cork board with instant
    /// photos, a birthday with bunting, a travel postcard, a wedding card.
    CinemaMarquee,
    FilmReel,
    CorkBoard,
    BirthdayParty,
    Postcard,
    WeddingCard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MenuTemplatePage {
    pub template: MenuTemplateId,
    pub index: u16,
    pub count: u16,
    pub episode_capacity: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TransitionEasing {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MenuTransition {
    pub asset: AssetId,
    #[serde(default = "default_transition_ms")]
    pub duration_ms: u64,
    #[serde(default)]
    pub easing: TransitionEasing,
}

fn default_transition_ms() -> u64 {
    1_500
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Menu {
    pub id: MenuId,
    pub name: String,
    pub role: MenuRole,
    pub placement: MenuPlacement,
    pub canvas: CanvasSpec,
    pub background: MenuBackground,
    #[serde(default)]
    pub scale_mode: MenuScaleMode,
    #[serde(default)]
    pub dim_percent: u8,
    #[serde(default)]
    pub blur_px: u8,
    #[serde(default)]
    pub audio: Option<MenuAudio>,
    #[serde(default)]
    pub motion_config: Option<MotionMenuConfig>,
    #[serde(default)]
    pub items: Vec<MenuItem>,
    #[serde(default)]
    pub buttons: Vec<MenuButton>,
    #[serde(default)]
    pub subpicture: SubpictureSpec,
    #[serde(default)]
    pub timing: MenuTiming,
    #[serde(default)]
    pub template: Option<MenuTemplatePage>,
    #[serde(default)]
    pub transition: Option<MenuTransition>,
}

impl Menu {
    pub fn normalized_button_rects(&self) -> Result<Vec<(ButtonId, PixelRect)>, crate::Diagnostic> {
        self.buttons
            .iter()
            .map(|button| {
                normalize_rect(button.rect, self.canvas, 8)
                    .map(|rect| (button.id, rect))
                    .map_err(|diagnostic| diagnostic.with_entity(format!("button:{}", button.id)))
            })
            .collect()
    }

    pub fn navigation(&self, default_focus: Option<ButtonId>) -> NavigationGraph {
        resolve_navigation(
            self.id,
            &self.canvas,
            &self.buttons,
            &NavPolicy::default(),
            default_focus,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MenuBackground {
    Static {
        asset: AssetId,
    },
    VideoLoop {
        asset: AssetId,
        #[serde(default)]
        in_frame: u64,
        #[serde(default)]
        out_frame: u64,
        #[serde(default)]
        loop_forever: bool,
        #[serde(default)]
        mute_source: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MenuAudio {
    pub asset: AssetId,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub fade_in_ms: u32,
    #[serde(default)]
    pub fade_out_ms: u32,
    #[serde(default)]
    pub loop_audio: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MenuItem {
    Text(TextItem),
    Image(ImageItem),
    VideoThumbnail(VideoThumbnailItem),
    Shape(ShapeItem),
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TextItem {
    pub id: String,
    pub text: String,
    pub rect: LogicalRect,
    pub font_family: String,
    pub font_size: f32,
    pub color: String,
    #[serde(default)]
    pub align: TextAlign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImageItem {
    pub id: String,
    pub asset: AssetId,
    pub rect: LogicalRect,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VideoThumbnailItem {
    pub id: String,
    pub asset: AssetId,
    pub rect: LogicalRect,
    #[serde(default)]
    pub in_frame: u64,
    #[serde(default)]
    pub duration_frames: u64,
    #[serde(default)]
    pub fps: FrameRate,
    #[serde(default)]
    pub loop_forever: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ShapeItem {
    pub id: String,
    pub rect: LogicalRect,
    pub fill: String,
    #[serde(default)]
    pub stroke: Option<String>,
    #[serde(default)]
    pub stroke_width: f32,
    /// Outline of the shape (1.3.9; a plain rectangle before). Not `kind`:
    /// that is the tag of `MenuItem`.
    #[serde(default)]
    pub outline: ShapeKind,
    /// Corner radius of a rectangle, in canvas pixels.
    #[serde(default)]
    pub radius: f32,
    /// Second colour of a linear gradient from `fill` to `fill_to`.
    #[serde(default)]
    pub fill_to: Option<String>,
    /// Gradient direction in degrees: 0 top to bottom, 90 left to right.
    #[serde(default)]
    pub gradient_angle: f32,
    /// Length of the dashes of the stroke (0: a solid line).
    #[serde(default)]
    pub dash: f32,
    /// 0 to 1 (1: opaque).
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub shadow: Option<ShapeShadow>,
    /// A texture drawn inside the shape, over the fill.
    #[serde(default)]
    pub pattern: Option<ShapePattern>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ShapeKind {
    #[default]
    Rect,
    Ellipse,
    /// Point at the bottom (a pennant).
    TriangleDown,
    TriangleUp,
}

/// A soft shadow under the shape: the same outline moved by `dx`/`dy` and
/// faded over `blur` pixels.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ShapeShadow {
    pub color: String,
    #[serde(default)]
    pub opacity: f32,
    #[serde(default)]
    pub blur: f32,
    #[serde(default)]
    pub dx: f32,
    #[serde(default)]
    pub dy: f32,
}

/// Simple textures, drawn by code (no picture files): curtain folds,
/// stripes, ruled lines and dots.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ShapePattern {
    /// Bands of `color`, `width` wide every `period` pixels; `soft` shades
    /// them like the folds of a curtain; `vertical` runs them top to bottom.
    Stripes {
        color: String,
        period: f32,
        width: f32,
        #[serde(default)]
        vertical: bool,
        #[serde(default)]
        soft: bool,
        #[serde(default = "default_opacity")]
        opacity: f32,
    },
    /// Round dots of `radius` on a grid of `spacing`, every other row moved
    /// half a step.
    Dots {
        color: String,
        spacing: f32,
        radius: f32,
        #[serde(default = "default_opacity")]
        opacity: f32,
    },
}

impl ShapeItem {
    /// A plain filled rectangle (the shapes before 1.3.9).
    pub fn rect(id: impl Into<String>, rect: LogicalRect, fill: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            rect,
            fill: fill.into(),
            stroke: None,
            stroke_width: 0.0,
            outline: ShapeKind::Rect,
            radius: 0.0,
            fill_to: None,
            gradient_angle: 0.0,
            dash: 0.0,
            opacity: 1.0,
            shadow: None,
            pattern: None,
        }
    }
}

fn default_opacity() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MenuButton {
    pub id: ButtonId,
    pub name: String,
    pub rect: LogicalRect,
    #[serde(default)]
    pub z: i32,
    pub action: ButtonAction,
    #[serde(default)]
    pub thumbnail: Option<ThumbnailSpec>,
    #[serde(default)]
    pub label: Option<TextItem>,
    #[serde(default)]
    pub style_kind: ButtonStyleKind,
    #[serde(default = "default_font_family")]
    pub font_family: String,
    #[serde(default = "default_font_size")]
    pub font_size: u16,
    #[serde(default = "default_font_weight")]
    pub font_weight: String,
    #[serde(default = "default_text_color")]
    pub text_color: String,
    #[serde(default = "default_shadow_color")]
    pub shadow_color: String,
    #[serde(default = "default_fill_color")]
    pub fill_color: String,
    #[serde(default)]
    pub shape_mask: ButtonShapeMask,
    #[serde(default)]
    pub motion_preview: Option<ButtonMotionConfig>,
    #[serde(default)]
    pub nav_override: NavOverride,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// A paper card (1.3.9): a thumbnail card or a framed row drawn square,
    /// opaque and without the outline, on the paper the template draws
    /// around it. Other styles ignore it.
    #[serde(default)]
    pub paper: bool,
}

fn default_font_family() -> String {
    "sans-serif".to_string()
}

fn default_font_size() -> u16 {
    22
}

fn default_font_weight() -> String {
    "normal".to_string()
}

fn default_text_color() -> String {
    "#FFFFFF".to_string()
}

fn default_shadow_color() -> String {
    "#000000".to_string()
}

fn default_fill_color() -> String {
    "#0F172A".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailSpec {
    pub asset: AssetId,
    #[serde(default)]
    pub in_frame: u64,
    #[serde(default)]
    pub duration_frames: u64,
    #[serde(default)]
    pub fps: FrameRate,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NavOverride {
    #[serde(default, deserialize_with = "crate::ids::deserialize_optional_id")]
    #[specta(type = Option<ButtonId>)]
    pub up: Option<ButtonId>,
    #[serde(default, deserialize_with = "crate::ids::deserialize_optional_id")]
    #[specta(type = Option<ButtonId>)]
    pub down: Option<ButtonId>,
    #[serde(default, deserialize_with = "crate::ids::deserialize_optional_id")]
    #[specta(type = Option<ButtonId>)]
    pub left: Option<ButtonId>,
    #[serde(default, deserialize_with = "crate::ids::deserialize_optional_id")]
    #[specta(type = Option<ButtonId>)]
    pub right: Option<ButtonId>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ButtonAction {
    PlayEpisode {
        episode: EpisodeId,
    },
    PlayAll,
    GotoMenu {
        menu: MenuId,
    },
    PlayFirstPlay,
    JumpTitleChapter {
        episode: EpisodeId,
        chapter: u32,
    },
    SetAudioTrack {
        track: u8,
    },
    /// Selects a subtitle track (0-based) and shows it; `None` turns
    /// subtitles off.
    SetSubtitleTrack {
        track: Option<u8>,
    },
    Resume,
    #[default]
    Noop,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SubpictureSpec {
    #[serde(default)]
    pub palette: SubpicturePalette,
    #[serde(default = "default_true")]
    pub force: bool,
    #[serde(default)]
    pub auto_outline: bool,
    #[serde(default = "default_alpha")]
    pub highlight_opacity: u8,
    #[serde(default = "default_alpha")]
    pub select_opacity: u8,
}

fn default_alpha() -> u8 {
    15
}

impl Default for SubpictureSpec {
    fn default() -> Self {
        Self {
            palette: SubpicturePalette::default(),
            force: true,
            auto_outline: false,
            highlight_opacity: 15,
            select_opacity: 15,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SubpicturePalette {
    pub colors: [SubpictureColor; 4],
}

impl Default for SubpicturePalette {
    fn default() -> Self {
        Self {
            colors: [
                SubpictureColor::new([0, 0, 0], 0),
                SubpictureColor::new([255, 255, 255], 15),
                SubpictureColor::new([255, 220, 0], 15),
                SubpictureColor::new([0, 120, 255], 15),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SubpictureColor {
    pub rgb: [u8; 3],
    pub alpha: u8,
}

impl SubpictureColor {
    pub const fn new(rgb: [u8; 3], alpha: u8) -> Self {
        Self { rgb, alpha }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MenuTiming {
    pub duration_ms: u64,
    pub loop_playback: bool,
    /// Before 1.3: root menu only, Play All when nobody chooses anything.
    /// Read through [`MenuTiming::idle`]; new projects write `idle_action`.
    #[serde(default)]
    pub auto_play: bool,
    /// Root menu only: what the disc does when nobody chooses anything for
    /// `duration_ms` (DVD-Video, AVCHD and Blu-ray).
    #[serde(default)]
    pub idle_action: IdleAction,
}

/// What a root menu does once it has been shown for its whole duration with
/// no choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum IdleAction {
    /// Keep showing the menu.
    #[default]
    Wait,
    /// Start Play All.
    PlayAll,
    /// Play the intro (first-play video) and come back to the menu.
    Intro,
}

impl MenuTiming {
    /// The idle action, honouring the pre-1.3 `auto_play` flag.
    pub fn idle(&self) -> IdleAction {
        match self.idle_action {
            IdleAction::Wait if self.auto_play => IdleAction::PlayAll,
            action => action,
        }
    }
}

impl Default for MenuTiming {
    fn default() -> Self {
        Self {
            duration_ms: 30_000,
            loop_playback: true,
            auto_play: false,
            idle_action: IdleAction::Wait,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_action_reads_the_old_auto_play_flag() {
        let old: MenuTiming =
            serde_json::from_str(r#"{"durationMs":30000,"loopPlayback":true,"autoPlay":true}"#)
                .unwrap();
        assert_eq!(old.idle(), IdleAction::PlayAll);
        let none: MenuTiming =
            serde_json::from_str(r#"{"durationMs":30000,"loopPlayback":true}"#).unwrap();
        assert_eq!(none.idle(), IdleAction::Wait);
        let intro = MenuTiming {
            idle_action: IdleAction::Intro,
            auto_play: true,
            ..MenuTiming::default()
        };
        assert_eq!(intro.idle(), IdleAction::Intro);
        let json = serde_json::to_string(&intro).unwrap();
        assert!(json.contains(r#""idleAction":"intro""#), "{json}");
    }

    #[test]
    fn subtitle_action_round_trips_and_old_actions_still_load() {
        let on = ButtonAction::SetSubtitleTrack { track: Some(2) };
        let json = serde_json::to_string(&on).unwrap();
        assert_eq!(json, r#"{"kind":"setSubtitleTrack","track":2}"#);
        assert!(matches!(
            serde_json::from_str::<ButtonAction>(&json).unwrap(),
            ButtonAction::SetSubtitleTrack { track: Some(2) }
        ));
        let off = serde_json::to_string(&ButtonAction::SetSubtitleTrack { track: None }).unwrap();
        assert_eq!(off, r#"{"kind":"setSubtitleTrack","track":null}"#);
        assert!(matches!(
            serde_json::from_str::<ButtonAction>(&off).unwrap(),
            ButtonAction::SetSubtitleTrack { track: None }
        ));
        // Projects saved before this action existed.
        assert!(matches!(
            serde_json::from_str::<ButtonAction>(r#"{"kind":"setAudioTrack","track":1}"#).unwrap(),
            ButtonAction::SetAudioTrack { track: 1 }
        ));
    }

    #[test]
    fn old_shapes_open_and_new_shapes_keep_their_outline() {
        let old = r##"{"kind":"shape","id":"tpl:bg","rect":{"x":0,"y":0,"w":10,"h":10},"fill":"#102030"}"##;
        let MenuItem::Shape(shape) = serde_json::from_str::<MenuItem>(old).expect("old shape")
        else {
            panic!("not a shape");
        };
        assert_eq!(shape.outline, ShapeKind::Rect);
        assert_eq!(shape.opacity, 1.0);
        assert!(shape.pattern.is_none() && shape.shadow.is_none());
        let new = MenuItem::Shape(ShapeItem {
            outline: ShapeKind::Ellipse,
            pattern: Some(ShapePattern::Dots {
                color: "#ffffff".into(),
                spacing: 8.0,
                radius: 2.0,
                opacity: 0.5,
            }),
            ..ShapeItem::rect(
                "tpl:decor-dot",
                LogicalRect::new(1.0, 2.0, 3.0, 4.0),
                "#000000",
            )
        });
        let text = serde_json::to_string(&new).expect("save");
        assert!(
            text.contains(r#""kind":"shape""#) && text.contains(r#""outline":"ellipse""#),
            "{text}"
        );
        let MenuItem::Shape(back) = serde_json::from_str::<MenuItem>(&text).expect("load") else {
            panic!("not a shape");
        };
        assert_eq!(back.outline, ShapeKind::Ellipse);
        assert!(matches!(back.pattern, Some(ShapePattern::Dots { .. })));
    }
}
