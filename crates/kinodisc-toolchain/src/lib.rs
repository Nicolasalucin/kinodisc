//! Detection and verification of the external tools used by Kinodisc.
//!
//! The detector intentionally treats usage banners as valid evidence for tools
//! such as `dvdauthor`, `spumux`, `growisofs` and `dvd+rw-mediainfo`, which do
//! not implement a conventional `--version` flag.

pub mod legacy;
pub mod provision;
pub mod update;
use serde::{Deserialize, Serialize};
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Protocols allowed for local media inputs passed to FFmpeg/FFprobe. Keeping
/// the list explicit blocks `http`, `concat`, `subfile` and similar protocols
/// that a crafted playlist or IPC path could otherwise trigger.
pub const MEDIA_PROTOCOL_WHITELIST: &str = "file,pipe";

/// `CREATE_NO_WINDOW`: the release desktop build uses the Windows GUI
/// subsystem, so a console child spawned without it opens its own console
/// window (and closing that window kills the child).
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `std::process::Command` that never opens a console window on Windows.
/// Wrap it with `tokio::process::Command::from` for async spawns.
pub fn background_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ToolId {
    Ffmpeg,
    Ffprobe,
    Dvdauthor,
    Spumux,
    Xorriso,
    Growisofs,
    DvdRwMediaInfo,
}

impl ToolId {
    pub const ALL: [Self; 7] = [
        Self::Ffmpeg,
        Self::Ffprobe,
        Self::Dvdauthor,
        Self::Spumux,
        Self::Xorriso,
        Self::Growisofs,
        Self::DvdRwMediaInfo,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Ffmpeg => "ffmpeg",
            Self::Ffprobe => "ffprobe",
            Self::Dvdauthor => "dvdauthor",
            Self::Spumux => "spumux",
            Self::Xorriso => "xorriso",
            Self::Growisofs => "growisofs",
            Self::DvdRwMediaInfo => "dvd+rw-mediainfo",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    pub id: ToolId,
    pub name: String,
    pub required: bool,
    pub found: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub exit_code: Option<i32>,
    pub detail: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum HardwareEncoder {
    NvencH264,
    QsvH264,
    VaapiH264,
    AmfH264,
    VideoToolboxH264,
}

impl HardwareEncoder {
    pub const fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::NvencH264 => "h264_nvenc",
            Self::QsvH264 => "h264_qsv",
            Self::VaapiH264 => "h264_vaapi",
            Self::AmfH264 => "h264_amf",
            Self::VideoToolboxH264 => "h264_videotoolbox",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::NvencH264 => "NVIDIA NVENC",
            Self::QsvH264 => "Intel Quick Sync",
            Self::VaapiH264 => "VA-API",
            Self::AmfH264 => "AMD AMF",
            Self::VideoToolboxH264 => "Apple VideoToolbox",
        }
    }

    pub fn supported_on(self, platform: &str) -> bool {
        match self {
            Self::NvencH264 => matches!(platform, "linux" | "windows"),
            Self::QsvH264 => matches!(platform, "linux" | "windows"),
            Self::VaapiH264 => platform == "linux",
            Self::AmfH264 => platform == "windows",
            Self::VideoToolboxH264 => platform == "macos",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct EncoderCapabilities {
    pub h264: Vec<HardwareEncoder>,
    pub hevc: Vec<HardwareEncoder>,
    pub probed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EncoderPreference {
    /// The first working hardware encoder, otherwise x264 `medium`.
    #[default]
    Auto,
    /// x264 `fast`. Measured on two film excerpts (cmp-150): `medium` needs
    /// 2 to 4 % fewer bits for the same quality in about the same time.
    CpuFast,
    /// x264 `medium` (the historical "CPU only" choice).
    CpuOnly,
    /// x264 `slow`: about 1.4 times the time of `medium` (cmp-150, one
    /// encode per clip).
    CpuSlow,
    /// x264 `slower`: 6 to 10 % fewer bits than `fast` for the same quality,
    /// about 1.7 times the time (bluray-compat caps its extra refs and
    /// B-frames).
    CpuSlower,
    /// x264 `veryslow`: 8 to 12 % fewer bits than `fast`, 2.2 to 2.7 times
    /// the time. The stream stays inside the disc's limits (cmp-150).
    CpuSlowest,
    Prefer(HardwareEncoder),
}

impl EncoderPreference {
    /// The x264 preset used when the CPU encodes (always the case for
    /// interlaced or PsF video, and when no hardware encoder works).
    pub const fn x264_preset(self) -> &'static str {
        match self {
            Self::CpuFast => "fast",
            Self::CpuSlow => "slow",
            Self::CpuSlower => "slower",
            Self::CpuSlowest => "veryslow",
            Self::Auto | Self::CpuOnly | Self::Prefer(_) => "medium",
        }
    }
}

/// What the video is, to tune the encoder for it. It changes the picture
/// (not the disc size), so it is part of the episode cache key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ContentType {
    /// Live action: x264 defaults. Measured in 1.3 (SSIM/VMAF, 480i to
    /// 1080p): `aq-mode=3` lost 0.3–0.8 dB against them, so it is not used.
    #[default]
    Film,
    /// Cartoons and anime: flat areas and sharp lines (x264 `animation`
    /// tune). A light `hqdn3d` before encoding was measured and dropped:
    /// it lost up to 1.5 dB at 720p and 1080p.
    Animation,
    /// Grainy or noisy home video and film: keep the grain (x264 `grain`).
    Grain,
}

impl ContentType {
    /// The x264 `-tune`, if any.
    pub const fn x264_tune(self) -> Option<&'static str> {
        match self {
            Self::Film => None,
            Self::Animation => Some("animation"),
            Self::Grain => Some("grain"),
        }
    }

    /// Short name for cache keys and the CLI.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Film => "film",
            Self::Animation => "animation",
            Self::Grain => "grain",
        }
    }
}

/// How much of the processor a render may take. It never changes the disc:
/// only how many episodes encode at the same time, how many threads each
/// encoder gets and the priority of the encoder processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CpuUsage {
    /// One episode at a time, half the threads, lower priority: the computer
    /// stays usable and the render takes longer.
    Background,
    /// The historical behaviour, plus two SD H.264 episodes at a time on
    /// computers with 8 or more threads.
    #[default]
    Balanced,
    /// As many episodes at a time as keep every core busy.
    Full,
}

impl CpuUsage {
    /// Threads the computer reports (2 when it cannot tell).
    pub fn logical_cores() -> usize {
        std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(2)
    }

    /// The `-threads` value for each encoder, or `None` to let FFmpeg pick.
    pub fn encoder_threads(self) -> Option<usize> {
        match self {
            Self::Background => Some((Self::logical_cores() / 2).max(1)),
            Self::Balanced | Self::Full => None,
        }
    }

    /// Encoders run below normal priority.
    pub const fn low_priority(self) -> bool {
        matches!(self, Self::Background)
    }
}

/// `BELOW_NORMAL_PRIORITY_CLASS`: other programs go first, the encoder takes
/// whatever processor time is left.
pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

/// The command for an encoder process: like [`background_command`], and at
/// a lower priority for [`CpuUsage::Background`] (Windows priority class;
/// `nice -n 10` elsewhere when `/usr/bin/nice` exists).
pub fn encoder_command(program: impl AsRef<std::ffi::OsStr>, usage: CpuUsage) -> Command {
    if !usage.low_priority() {
        return background_command(program);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(program);
        command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
        command
    }
    #[cfg(not(windows))]
    {
        // A fixed absolute path, never a PATH search; `nice` execs the
        // encoder, so the child (and kill_on_drop) is the encoder itself.
        let nice = Path::new("/usr/bin/nice");
        if nice.is_file() {
            let mut command = Command::new(nice);
            command.args(["-n", "10"]).arg(program.as_ref());
            command
        } else {
            background_command(program)
        }
    }
}

/// Whether this FFmpeg's MPEG-2 encoder has the `intra_dc_precision` private
/// option. Newer FFmpeg moved DC precision there and deprecated the generic
/// `-dc`; older releases only know `-dc` (GitHub issue #1: "Option
/// intra_dc_precision not found"). Both take 0/1/2 for 8/9/10 bits. Asked
/// once per binary; if FFmpeg cannot be asked, the modern name is kept.
pub fn mpeg2_has_intra_dc_precision(ffmpeg: &Path) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, bool>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(known) = cache.lock().ok().and_then(|map| map.get(ffmpeg).copied()) {
        return known;
    }
    let answer = background_command(ffmpeg)
        .args(["-hide_banner", "-h", "encoder=mpeg2video"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success() && !output.stdout.is_empty())
        .map(|output| mpeg2_help_has_intra_dc_precision(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or(true);
    if let Ok(mut map) = cache.lock() {
        map.insert(ffmpeg.to_path_buf(), answer);
    }
    answer
}

/// Reads `ffmpeg -h encoder=mpeg2video`: an encoder help without the option
/// (FFmpeg before the move) means `-dc`.
pub fn mpeg2_help_has_intra_dc_precision(help: &str) -> bool {
    if !help.contains("mpeg2video") {
        return true;
    }
    help.lines()
        .any(|line| line.trim_start().starts_with("-intra_dc_precision"))
}

/// Rewrites `-intra_dc_precision N` as `-dc N` for an FFmpeg without the
/// private option.
pub fn dc_precision_for_ffmpeg(args: &[String], has_intra_dc_precision: bool) -> Vec<String> {
    args.iter()
        .map(|arg| {
            if !has_intra_dc_precision && arg == "-intra_dc_precision" {
                "-dc".to_string()
            } else {
                arg.clone()
            }
        })
        .collect()
}

/// How a picture is put on the disc frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameFit {
    /// The whole picture, with bars where it does not reach.
    Contain,
    /// Fills the frame and crops what does not fit.
    Cover,
    /// Fills the frame, changing the picture's shape.
    Stretch,
}

/// FFmpeg filters that put any source on a `width`x`height` frame shown at
/// `aspect` (16:9, 4:3), resampling it once.
///
/// Until 1.3.1 the picture was fitted on a square-pixel canvas (854x480) and
/// then squeezed to the stored frame (720x480): two resamples. Measured on a
/// DVD at 2,000 kb/s (QA 1.3.2, `m-132`): one resample gave VMAF NEG 94.5
/// against 84.9, and SSIM 0.959 against 0.954.
///
/// The sizes come from the source's display aspect (`dar`), so anamorphic
/// sources need no step of their own. Widths are even; heights are even, or
/// multiples of four on interlaced frames so that bars and crops start on a
/// field boundary.
pub fn fit_filter(
    width: u32,
    height: u32,
    aspect: (u32, u32),
    fit: FrameFit,
    interlaced: bool,
) -> String {
    fn gcd(a: u32, b: u32) -> u32 {
        if b == 0 {
            a.max(1)
        } else {
            gcd(b, a % b)
        }
    }
    let divisor = gcd(aspect.0, aspect.1);
    let (an, ad) = (aspect.0 / divisor, aspect.1 / divisor);
    let flags = if interlaced {
        "flags=lanczos:interl=1"
    } else {
        "flags=lanczos"
    };
    let step = if interlaced { 4 } else { 2 };
    // True when the source is at least as wide as the disc picture.
    let wide = format!("gte(dar*{ad},{an})");
    match fit {
        FrameFit::Contain => format!(
            "scale=w='if({wide},{width},max(2,2*round({width}*dar*{ad}/{an}/2)))':\
h='if({wide},max({step},{step}*round({height}*{an}/(dar*{ad})/{step})),{height})':{flags},\
pad={width}:{height}:(ow-iw)/2:(oh-ih)/2"
        ),
        FrameFit::Cover => format!(
            "scale=w='if({wide},2*ceil({width}*dar*{ad}/{an}/2),{width})':\
h='if({wide},{height},{step}*ceil({height}*{an}/(dar*{ad})/{step}))':{flags},\
crop={width}:{height}"
        ),
        FrameFit::Stretch => format!("scale={width}:{height}:{flags}"),
    }
}

/// True for a frame at least 1280 wide or more than 576 high (1280x720 and
/// up, and also 1280x534 or 1024x768): the sizes whose pictures are BT.709 when the file
/// does not say (the rule players and FFmpeg-based tools follow).
pub fn is_hd_frame(width: u32, height: u32) -> bool {
    width >= 1280 || height > 576
}

/// True when FFprobe's `color_space` names a matrix.
pub fn has_matrix_tag(tag: Option<&str>) -> bool {
    tag.is_some_and(|tag| !matches!(tag.trim(), "" | "unknown" | "unspecified" | "reserved"))
}

/// Colour description of a disc picture: BT.601 on SD frames (the 525-line
/// and 625-line flavours share one matrix), BT.709 on HD frames.
///
/// Until 1.3.4 the encoders named no source matrix. FFmpeg then reads an
/// untagged picture as BT.601: a Blu-ray converted untagged HD video from
/// BT.601 to BT.709, and a DVD kept the BT.709 values of an HD video (QA
/// `cmp-143` and `pre-135`). Now every chain says what the source is
/// (`source_filter`), asks for the disc's matrix and limited range
/// (`output_args`: FFmpeg converts inside the chain, once) and tags the
/// frames (`tag_filter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiscColour {
    /// 525-line SD (DVD NTSC, AVCHD 480i): SMPTE 170M.
    Ntsc601,
    /// 625-line SD (DVD PAL, AVCHD 576i): BT.470BG.
    Pal601,
    /// HD frames.
    Hd709,
}

impl DiscColour {
    /// The colour of an intermediate or menu picture of this size.
    pub fn for_frame(width: u32, height: u32) -> Self {
        if is_hd_frame(width, height) {
            Self::Hd709
        } else if height == 576 || height == 288 {
            Self::Pal601
        } else {
            Self::Ntsc601
        }
    }

    /// Name of the matrix and of the primaries (FFmpeg and x264 use the same).
    pub fn matrix(self) -> &'static str {
        match self {
            Self::Ntsc601 => "smpte170m",
            Self::Pal601 => "bt470bg",
            Self::Hd709 => "bt709",
        }
    }

    /// FFmpeg's `-color_trc` name of the transfer function.
    pub fn transfer(self) -> &'static str {
        match self {
            Self::Ntsc601 => "smpte170m",
            Self::Pal601 => "gamma28",
            Self::Hd709 => "bt709",
        }
    }

    /// Output options. FFmpeg converts the picture to this matrix and to
    /// limited range where the source differs (measured equal to an explicit
    /// `scale` conversion, QA `pre-135`).
    pub fn output_args(self) -> Vec<String> {
        [
            "-color_primaries",
            self.matrix(),
            "-color_trc",
            self.transfer(),
            "-colorspace",
            self.matrix(),
            "-color_range",
            "tv",
        ]
        .iter()
        .map(|value| value.to_string())
        .collect()
    }

    /// Last filter of a chain. Encoders write primaries and transfer from
    /// the frames, not from the output options (QA `pre-135`: MPEG-2 kept
    /// the source's). Changes no pixel.
    pub fn tag_filter(self) -> String {
        // `setparams` calls gamma 2.8 `bt470bg`.
        let transfer = match self {
            Self::Pal601 => "bt470bg",
            other => other.transfer(),
        };
        format!(
            "setparams=color_primaries={}:color_trc={transfer}",
            self.matrix()
        )
    }

    /// First filter of a chain that reads a source video, or `None` when the
    /// source names its matrix. `tag` is FFprobe's `color_space`; `hd` is
    /// `is_hd_frame` of the source (false for a file known to be BT.601).
    /// An untagged BT.601 source takes the disc's own BT.601 name, so that
    /// nothing is converted.
    pub fn source_filter(self, tag: Option<&str>, hd: bool) -> Option<String> {
        if has_matrix_tag(tag) {
            return None;
        }
        let matrix = match (hd, self) {
            (true, _) => "bt709",
            (false, Self::Pal601) => "bt470bg",
            (false, _) => "smpte170m",
        };
        Some(format!("setparams=colorspace={matrix}"))
    }
}

/// Last audio filter before an AC-3 encode with `channels` channels: the
/// channel conversion done by FFmpeg's resampler with its matrix normalised
/// (`rematrix_maxval=1`, LFE left out). Without it, `-ac 2` on float audio
/// adds the centre and the surrounds at full weight: a 5.1 film mixed to
/// stereo came out 7.65 dB over FFmpeg's normalised downmix and clipped
/// (`fix-137s`, 1.3.7). A layout that does not change is left alone.
pub fn channel_layout_filter(channels: u8) -> String {
    let layout = match channels {
        1 => "mono",
        6 => "5.1",
        _ => "stereo",
    };
    format!("aresample=out_chlayout={layout}:rematrix_maxval=1")
}

/// `filter` after `head` (a `source_filter`), either of them optional.
pub fn chain_after(head: Option<String>, filter: Option<String>) -> Option<String> {
    match (head, filter) {
        (Some(head), Some(filter)) if !filter.trim().is_empty() => Some(format!("{head},{filter}")),
        (Some(head), _) => Some(head),
        (None, filter) => filter,
    }
}

/// Adds `-threads N` before the output path (the last argument) of an FFmpeg
/// encode, unless the arguments already set it.
pub fn with_thread_limit(args: &[String], threads: Option<usize>) -> Vec<String> {
    let mut args = args.to_vec();
    if let Some(threads) = threads {
        if args.len() > 1 && !args.iter().any(|arg| arg == "-threads") {
            let output = args.len() - 1;
            args.splice(
                output..output,
                ["-threads".to_string(), threads.to_string()],
            );
        }
    }
    args
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainReport {
    pub ok: bool,
    pub platform: String,
    pub tools: Vec<ToolStatus>,
    pub missing_required: Vec<ToolId>,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub hardware_encoders: EncoderCapabilities,
}

impl ToolchainReport {
    pub fn from_statuses(tools: Vec<ToolStatus>) -> Self {
        let missing_required: Vec<ToolId> = tools
            .iter()
            .filter(|tool| tool.required && !tool.found)
            .map(|tool| tool.id)
            .collect();
        let mut warnings = Vec::new();
        for tool in &tools {
            if tool.found && tool.version.is_none() && tool.id != ToolId::DvdRwMediaInfo {
                warnings.push(format!(
                    "{} se encontró en {} pero no se pudo extraer una versión.",
                    tool.name,
                    tool.path.as_deref().unwrap_or("PATH")
                ));
            }
            if let Some(error) = &tool.error {
                warnings.push(format!("{}: {error}", tool.name));
            }
        }

        Self {
            ok: missing_required.is_empty(),
            platform: format!("{}-{}", env::consts::OS, env::consts::ARCH),
            tools,
            missing_required,
            warnings,
            hardware_encoders: EncoderCapabilities::default(),
        }
    }

    pub fn tool(&self, id: ToolId) -> Option<&ToolStatus> {
        self.tools.iter().find(|tool| tool.id == id)
    }
}

struct ToolSpec {
    id: ToolId,
    name: &'static str,
    binary_names: &'static [&'static str],
    version_args: &'static [&'static str],
    accept_any_exit: bool,
    markers: &'static [&'static str],
    required: bool,
}

const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: ToolId::Ffmpeg,
        name: "FFmpeg",
        binary_names: &["ffmpeg"],
        version_args: &["-version"],
        accept_any_exit: false,
        markers: &["ffmpeg version"],
        required: true,
    },
    ToolSpec {
        id: ToolId::Ffprobe,
        name: "FFprobe",
        binary_names: &["ffprobe"],
        version_args: &["-version"],
        accept_any_exit: false,
        markers: &["ffprobe version"],
        required: true,
    },
    ToolSpec {
        id: ToolId::Dvdauthor,
        name: "DVDAuthor",
        binary_names: &["dvdauthor"],
        version_args: &["--version"],
        accept_any_exit: true,
        markers: &["DVDAuthor", "dvdauthor"],
        required: true,
    },
    ToolSpec {
        id: ToolId::Spumux,
        name: "Spumux",
        binary_names: &["spumux"],
        version_args: &["--version"],
        accept_any_exit: true,
        markers: &["DVDAuthor::spumux", "spumux"],
        required: true,
    },
    ToolSpec {
        id: ToolId::Xorriso,
        name: "xorriso",
        binary_names: &["xorriso"],
        version_args: &["-version"],
        accept_any_exit: false,
        markers: &["xorriso"],
        // DVD-Video ISOs are written natively since 0.9.0; xorriso is only a
        // burning fallback on Linux/FreeBSD.
        required: false,
    },
    ToolSpec {
        id: ToolId::Growisofs,
        name: "growisofs",
        binary_names: &["growisofs"],
        version_args: &["-version"],
        accept_any_exit: false,
        markers: &["growisofs"],
        required: true,
    },
    ToolSpec {
        id: ToolId::DvdRwMediaInfo,
        name: "dvd+rw-mediainfo",
        binary_names: &["dvd+rw-mediainfo"],
        version_args: &[],
        accept_any_exit: true,
        markers: &["usage:", "dvd+rw-mediainfo"],
        required: true,
    },
];

/// Linux-only helpers are not required on macOS/Windows because those systems
/// use `drutil`/`hdiutil` and IMAPI2 respectively.
pub fn tool_supported_on(id: ToolId, platform: &str) -> bool {
    match id {
        ToolId::Growisofs | ToolId::DvdRwMediaInfo => {
            matches!(platform, "linux" | "freebsd")
        }
        _ => matches!(platform, "linux" | "macos" | "windows" | "freebsd"),
    }
}

/// xorriso is never required: DVD-Video ISOs are written natively.
pub const fn tool_required(id: ToolId) -> bool {
    !matches!(id, ToolId::Xorriso)
}

/// Adds the platform executable suffix and keeps the bare name as a fallback.
/// Keeping both makes the resolver testable on Linux while preferring `.exe` on
/// Windows.
pub fn platform_binary_candidates(name: &str, platform: &str) -> Vec<String> {
    if platform == "windows" {
        vec![format!("{name}.exe"), name.to_string()]
    } else {
        vec![name.to_string()]
    }
}

/// Returns the ordered search path for a platform. Portable locations
/// (`KINODISC_TOOLCHAIN_DIR` and directories beside the executable) are
/// checked before packaged resources, system prefixes and PATH.
pub fn search_directories_for_platform(
    platform: &str,
    exe_dir: Option<&Path>,
    cwd: &Path,
    resource_root: Option<&Path>,
    path_dirs: &[PathBuf],
) -> Vec<PathBuf> {
    let toolchain_dir = legacy::env_var_os("KINODISC_TOOLCHAIN_DIR").map(PathBuf::from);
    let mut directories = search_directories_with(
        platform,
        env::consts::ARCH,
        exe_dir,
        cwd,
        resource_root,
        toolchain_dir.as_deref(),
        path_dirs,
    );
    // Tools installed with one click live in the per-user folder; they come
    // right after an explicit KINODISC_TOOLCHAIN_DIR and before PATH.
    if let Some(user_dir) = provision::user_toolchain_dir() {
        let position = toolchain_dir
            .as_deref()
            .map(|root| {
                directories
                    .iter()
                    .position(|directory| !directory.starts_with(root))
                    .unwrap_or(directories.len())
            })
            .unwrap_or(0);
        if !directories.contains(&user_dir) {
            directories.insert(position, user_dir);
        }
    }
    directories
}

/// Pure search-path builder used by runtime resolution and tests.
#[allow(clippy::too_many_arguments)]
pub fn search_directories_with(
    platform: &str,
    arch: &str,
    exe_dir: Option<&Path>,
    cwd: &Path,
    resource_root: Option<&Path>,
    toolchain_dir: Option<&Path>,
    path_dirs: &[PathBuf],
) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    let mut push = |path: PathBuf| {
        if !directories
            .iter()
            .any(|existing: &PathBuf| existing == &path)
        {
            directories.push(path);
        }
    };
    let platform_variants = [
        platform.to_string(),
        format!("{platform}-{arch}"),
        format!("{arch}-{platform}"),
    ];
    let add_variants = |push: &mut dyn FnMut(PathBuf), root: &Path| {
        for variant in &platform_variants {
            push(root.join(variant));
        }
    };

    if let Some(root) = toolchain_dir {
        push(root.to_path_buf());
        add_variants(&mut push, root);
        push(root.join("toolchain"));
        push(root.join("bin"));
        push(root.join("toolchain").join(platform));
        push(root.join("bin").join(platform));
    }
    if let Some(exe_dir) = exe_dir {
        push(exe_dir.join("toolchain"));
        add_variants(&mut push, &exe_dir.join("toolchain"));
        push(exe_dir.join("bin"));
        push(exe_dir.join("bin").join(platform));
        push(exe_dir.join("resources").join("toolchains").join(platform));
        push(
            exe_dir
                .join("resources")
                .join("toolchains")
                .join(format!("{platform}-{arch}")),
        );
        if platform == "macos" {
            push(
                exe_dir
                    .join("..")
                    .join("Resources")
                    .join("toolchains")
                    .join(platform),
            );
        }
    }
    if let Some(root) = resource_root {
        push(root.join("toolchains").join(platform));
        push(root.join("toolchains").join(format!("{platform}-{arch}")));
    }
    // Never search the current working directory: a project or download
    // folder must not be able to plant a fake ffmpeg/dvdauthor.
    let _ = cwd;
    match platform {
        "macos" => {
            push(PathBuf::from("/opt/homebrew/bin"));
            push(PathBuf::from("/usr/local/bin"));
        }
        "linux" => push(PathBuf::from("/usr/local/bin")),
        "freebsd" => {
            push(PathBuf::from("/usr/local/bin"));
            push(PathBuf::from("/usr/local/sbin"));
            push(PathBuf::from("/sbin"));
            push(PathBuf::from("/usr/sbin"));
        }
        _ => {}
    }
    for directory in path_dirs {
        push(directory.clone());
    }
    directories
}

/// Runtime search path used by `detect_toolchain`.
pub fn default_search_directories() -> Vec<PathBuf> {
    let platform = env::consts::OS;
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let resource_root = legacy::env_var_os("KINODISC_RESOURCE_DIR").map(PathBuf::from);
    let path_dirs = env::var_os("PATH")
        .map(|value| env::split_paths(&value).collect::<Vec<PathBuf>>())
        .unwrap_or_default();
    search_directories_for_platform(
        platform,
        exe_dir.as_deref(),
        &cwd,
        resource_root.as_deref(),
        &path_dirs,
    )
}

/// Returns the resolved path of a tool, or `None` when no executable was found.
pub fn find_binary(name: &str) -> Option<PathBuf> {
    find_binary_in_dirs(&[name], env::consts::OS, &default_search_directories())
}

/// Finds the first executable candidate in the already ordered directories.
pub fn find_binary_in_dirs(
    binary_names: &[&str],
    platform: &str,
    directories: &[PathBuf],
) -> Option<PathBuf> {
    for directory in directories {
        for name in binary_names {
            for file_name in platform_binary_candidates(name, platform) {
                let candidate = directory.join(file_name);
                if is_executable(&candidate) && provision::is_trusted_binary(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Environment variable used to override the path of a tool, e.g. `ffmpeg`
/// maps to `KINODISC_FFMPEG` and `dvd+rw-mediainfo` to
/// `KINODISC_DVD_RW_MEDIAINFO`.
pub fn binary_env_var(name: &str) -> String {
    let suffix: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("KINODISC_{suffix}")
}

/// Resolves a tool binary for runtime use.
///
/// The lookup order is: explicit `KINODISC_<NAME>` override, packaged
/// `resources/toolchains/<platform>` directories, system prefixes and finally
/// `PATH`. When nothing is found the bare name is returned so the operating
/// system can still resolve it at spawn time.
pub fn resolve_binary(name: &str) -> PathBuf {
    if let Some(value) = legacy::env_var_os(&binary_env_var(name)) {
        let candidate = PathBuf::from(value);
        if is_executable(&candidate) {
            return candidate;
        }
    }
    find_binary(name).unwrap_or_else(|| PathBuf::from(name))
}

/// Runs a command with a hard deadline. The child is killed and reaped when
/// the timeout elapses so a hung tool cannot block the caller forever.
pub fn output_with_timeout(
    command: &mut Command,
    timeout: Duration,
) -> std::io::Result<std::process::Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("stdout no redirigido"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| std::io::Error::other("stderr no redirigido"))?;
    // Drain both pipes concurrently with the child. Windows anonymous pipes
    // hold only 4 KiB; polling try_wait without reading deadlocks the child as
    // soon as a version banner or diagnostic exceeds that buffer.
    let stdout_reader = std::thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut buffer = Vec::new();
        stdout.read_to_end(&mut buffer)?;
        Ok(buffer)
    });
    let stderr_reader = std::thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut buffer = Vec::new();
        stderr.read_to_end(&mut buffer)?;
        Ok(buffer)
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            // Don't join the readers: a grandchild that inherited the pipes
            // (wrapper script, `sh -c`) keeps them open after the kill and
            // would hold us past the deadline. The threads exit on EOF.
            drop(stdout_reader);
            drop(stderr_reader);
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("el comando superó el límite de {timeout:?}"),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let stdout = stdout_reader
        .join()
        .map_err(|_| std::io::Error::other("lector de stdout abortado"))??;
    let stderr = stderr_reader
        .join()
        .map_err(|_| std::io::Error::other("lector de stderr abortado"))??;
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

/// Detects every tool in `ToolId::ALL`, filtered by platform.
pub fn detect_toolchain() -> ToolchainReport {
    let platform = env::consts::OS;
    let directories = default_search_directories();
    // Each probe spawns a process (5 s timeout); run them in parallel so the
    // doctor costs max(probe) instead of sum(probes). Order is preserved.
    let statuses: Vec<ToolStatus> = std::thread::scope(|scope| {
        let probes: Vec<_> = SPECS
            .iter()
            .filter(|spec| tool_supported_on(spec.id, platform))
            .map(|spec| {
                let directories = &directories;
                scope.spawn(move || detect_tool(spec, platform, directories))
            })
            .collect();
        probes
            .into_iter()
            .map(|probe| {
                probe
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    let mut report = ToolchainReport::from_statuses(statuses);
    if let Some(ffmpeg) = report
        .tool(ToolId::Ffmpeg)
        .and_then(|tool| tool.path.as_deref())
    {
        report.hardware_encoders = detect_hardware_encoders(Path::new(ffmpeg));
    }
    report
}

/// Probes the FFmpeg hardware encoders available on this machine.
///
/// Presence in `ffmpeg -encoders` is not enough: the driver may be missing or
/// the GPU may be busy. Each encoder is confirmed with a one-frame lavfi smoke
/// test before it is reported as available. Results are cached per process.
pub fn detect_hardware_encoders(ffmpeg: &Path) -> EncoderCapabilities {
    static CACHE: std::sync::OnceLock<EncoderCapabilities> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| probe_hardware_encoders(ffmpeg))
        .clone()
}

fn probe_hardware_encoders(ffmpeg: &Path) -> EncoderCapabilities {
    let platform = env::consts::OS;
    let mut command = background_command(ffmpeg);
    command.args(["-hide_banner", "-encoders"]);
    let list = output_with_timeout(&mut command, Duration::from_secs(10))
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    let mut h264 = Vec::new();
    for encoder in [
        HardwareEncoder::NvencH264,
        HardwareEncoder::QsvH264,
        HardwareEncoder::VaapiH264,
        HardwareEncoder::AmfH264,
        HardwareEncoder::VideoToolboxH264,
    ] {
        if !encoder.supported_on(platform)
            || !list.contains(encoder.ffmpeg_name())
            || !hardware_smoke_test(ffmpeg, encoder)
        {
            continue;
        }
        h264.push(encoder);
    }
    EncoderCapabilities {
        h264,
        hevc: Vec::new(),
        probed_at: Some(format!(
            "{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0)
        )),
    }
}

fn hardware_smoke_test(ffmpeg: &Path, encoder: HardwareEncoder) -> bool {
    let mut command = background_command(ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error"]);
    if encoder == HardwareEncoder::VaapiH264 {
        command.args(["-vaapi_device", "/dev/dri/renderD128"]);
    }
    command.args([
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=256x256:r=24",
        "-frames:v",
        "1",
    ]);
    if encoder == HardwareEncoder::VaapiH264 {
        command.args(["-vf", "format=nv12,hwupload"]);
    }
    command.args(["-c:v", encoder.ffmpeg_name(), "-f", "null"]);
    command.arg(if cfg!(windows) { "NUL" } else { "/dev/null" });
    output_with_timeout(&mut command, Duration::from_secs(5))
        .is_ok_and(|output| output.status.success())
}

pub fn resolve_hardware_encoder(
    preference: EncoderPreference,
    capabilities: &EncoderCapabilities,
) -> Option<HardwareEncoder> {
    match preference {
        EncoderPreference::CpuFast
        | EncoderPreference::CpuOnly
        | EncoderPreference::CpuSlow
        | EncoderPreference::CpuSlower
        | EncoderPreference::CpuSlowest => None,
        EncoderPreference::Auto => capabilities.h264.first().copied(),
        EncoderPreference::Prefer(encoder) => {
            capabilities.h264.contains(&encoder).then_some(encoder)
        }
    }
}

fn detect_tool(spec: &ToolSpec, platform: &str, directories: &[PathBuf]) -> ToolStatus {
    let Some(path) = find_binary_in_dirs(spec.binary_names, platform, directories) else {
        return ToolStatus {
            id: spec.id,
            name: spec.name.to_string(),
            required: spec.required,
            found: false,
            path: None,
            version: None,
            exit_code: None,
            detail: None,
            error: Some(
                "no se encontró en recursos empaquetados, rutas del sistema ni PATH".to_string(),
            ),
        };
    };

    let output = output_with_timeout(
        background_command(&path).args(spec.version_args),
        Duration::from_secs(5),
    );
    match output {
        Ok(output) => {
            let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
            if !output.stderr.is_empty() {
                if !combined.is_empty() && !combined.ends_with('\n') {
                    combined.push('\n');
                }
                combined.push_str(&String::from_utf8_lossy(&output.stderr));
            }
            let detail = first_nonempty_line(&combined).map(|line| truncate(line, 240));
            let version = extract_version(spec.id, &combined);
            let marker_found = spec.markers.iter().any(|marker| {
                combined
                    .to_ascii_lowercase()
                    .contains(&marker.to_ascii_lowercase())
            });
            let exit_code = output.status.code();
            let accepted =
                accepted_status(output.status.success(), spec.accept_any_exit, marker_found);

            ToolStatus {
                id: spec.id,
                name: spec.name.to_string(),
                required: spec.required,
                found: accepted,
                path: Some(path.display().to_string()),
                version,
                exit_code,
                detail,
                error: if accepted {
                    None
                } else {
                    Some(format!(
                        "el comando terminó con código {:?} y no mostró un banner reconocible",
                        exit_code
                    ))
                },
            }
        }
        Err(error) => ToolStatus {
            id: spec.id,
            name: spec.name.to_string(),
            required: spec.required,
            found: false,
            path: Some(path.display().to_string()),
            version: None,
            exit_code: None,
            detail: None,
            error: Some(format!("no se pudo ejecutar: {error}")),
        },
    }
}

fn accepted_status(exit_success: bool, accept_any_exit: bool, marker_found: bool) -> bool {
    exit_success || accept_any_exit || marker_found
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

fn first_nonempty_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}

fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_string()
    } else {
        let mut truncated: String = value.chars().take(max).collect();
        truncated.push('…');
        truncated
    }
}

fn extract_version(id: ToolId, output: &str) -> Option<String> {
    match id {
        ToolId::Ffmpeg => extract_after(output, "ffmpeg version "),
        ToolId::Ffprobe => extract_after(output, "ffprobe version "),
        ToolId::Dvdauthor | ToolId::Spumux => extract_after(output, "version "),
        ToolId::Xorriso => extract_second_token(output, "xorriso ")
            .or_else(|| extract_after(output, "xorriso version ")),
        ToolId::Growisofs => extract_after(output, "version "),
        ToolId::DvdRwMediaInfo => None,
    }
    .map(|version| {
        version
            .trim_matches(|c: char| c.is_whitespace() || c == ',' || c == '.')
            .to_string()
    })
    .filter(|version| !version.is_empty())
}

fn extract_after(output: &str, marker: &str) -> Option<String> {
    let lower = output.to_ascii_lowercase();
    let marker_lower = marker.to_ascii_lowercase();
    let index = lower.find(&marker_lower)?;
    let rest = &output[index + marker.len()..];
    rest.split_whitespace().next().map(str::to_string)
}

fn extract_second_token(output: &str, prefix: &str) -> Option<String> {
    output
        .lines()
        .find(|line| line.trim_start().starts_with(prefix))
        .and_then(|line| line.split_whitespace().nth(1))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_fitted_with_one_resample() {
        // 720x480 shown at 16:9: bars for narrower or wider sources.
        let contain = fit_filter(720, 480, (16, 9), FrameFit::Contain, false);
        assert_eq!(
            contain,
            "scale=w='if(gte(dar*9,16),720,max(2,2*round(720*dar*9/16/2)))':\
h='if(gte(dar*9,16),max(2,2*round(480*16/(dar*9)/2)),480)':flags=lanczos,\
pad=720:480:(ow-iw)/2:(oh-ih)/2"
        );
        // The aspect is reduced (720x480 with 32:27 samples is 16:9).
        assert_eq!(
            fit_filter(720, 480, (720 * 32, 480 * 27), FrameFit::Contain, false),
            contain
        );
        // Interlaced: field-aware scaling and heights in fours.
        let interlaced = fit_filter(720, 576, (4, 3), FrameFit::Contain, true);
        assert!(interlaced.contains("flags=lanczos:interl=1"));
        assert!(interlaced.contains("max(4,4*round(576*4/(dar*3)/4))"));
        let cover = fit_filter(1280, 720, (16, 9), FrameFit::Cover, false);
        assert!(cover.ends_with("crop=1280:720"));
        assert!(cover.contains("2*ceil(1280*dar*9/16/2)"));
        assert_eq!(
            fit_filter(352, 480, (4, 3), FrameFit::Stretch, false),
            "scale=352:480:flags=lanczos"
        );
        for filter in [&contain, &interlaced, &cover] {
            assert_eq!(filter.matches("scale=").count(), 1);
        }
    }

    #[test]
    fn disc_colour_names_the_source_and_the_disc() {
        // A tagged source says its matrix itself.
        assert_eq!(DiscColour::Hd709.source_filter(Some("bt709"), true), None);
        assert_eq!(
            DiscColour::Ntsc601.source_filter(Some("bt470bg"), false),
            None
        );
        // Untagged: BT.709 for HD sizes, the disc's BT.601 name for SD.
        for tag in [None, Some("unknown"), Some("")] {
            assert_eq!(
                DiscColour::Ntsc601.source_filter(tag, true).as_deref(),
                Some("setparams=colorspace=bt709")
            );
        }
        assert_eq!(
            DiscColour::Pal601.source_filter(None, false).as_deref(),
            Some("setparams=colorspace=bt470bg")
        );
        assert_eq!(
            DiscColour::Hd709.source_filter(None, false).as_deref(),
            Some("setparams=colorspace=smpte170m")
        );
        assert!(is_hd_frame(1280, 534) && is_hd_frame(1920, 1080));
        assert!(!is_hd_frame(1024, 576));
        assert_eq!(DiscColour::for_frame(720, 576), DiscColour::Pal601);
        assert_eq!(DiscColour::for_frame(720, 480), DiscColour::Ntsc601);
        assert_eq!(DiscColour::for_frame(1920, 1080), DiscColour::Hd709);
        assert_eq!(
            DiscColour::Pal601.output_args().join(" "),
            "-color_primaries bt470bg -color_trc gamma28 -colorspace bt470bg -color_range tv"
        );
        assert_eq!(
            DiscColour::Pal601.tag_filter(),
            "setparams=color_primaries=bt470bg:color_trc=bt470bg"
        );
        assert_eq!(
            chain_after(Some("a".into()), Some("b".into())).as_deref(),
            Some("a,b")
        );
        assert_eq!(chain_after(None, Some("b".into())).as_deref(), Some("b"));
        assert_eq!(chain_after(Some("a".into()), None).as_deref(), Some("a"));
    }

    fn temp_dir(label: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = env::temp_dir().join(format!(
            "kinodisc-toolchain-{label}-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("temp dir");
        path
    }

    fn make_executable(path: &Path) {
        std::fs::write(path, "stub").expect("write stub");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(path, permissions).expect("permissions");
        }
    }

    #[test]
    fn platform_binary_names_prefer_exe_on_windows() {
        assert_eq!(
            platform_binary_candidates("ffmpeg", "windows"),
            vec!["ffmpeg.exe".to_string(), "ffmpeg".to_string()]
        );
        assert_eq!(
            platform_binary_candidates("ffmpeg", "linux"),
            vec!["ffmpeg".to_string()]
        );
        assert_eq!(
            platform_binary_candidates("dvdauthor", "macos"),
            vec!["dvdauthor".to_string()]
        );
    }

    #[test]
    fn older_ffmpeg_gets_dc_instead_of_intra_dc_precision() {
        let modern = "Encoder mpeg2video [MPEG-2 video]:\n    General capabilities: dr1 delay\nMPEG-2 video encoder AVOptions:\n  -intra_vlc         <boolean>    E..V....... Use MPEG-2 intra VLC table.\n  -intra_dc_precision <int>        E..V....... Precision of the DC coefficient - 8 (from -1 to 3) (default -1)\n";
        let older = "Encoder mpeg2video [MPEG-2 video]:\n    General capabilities: dr1 delay\nMPEG-2 video encoder AVOptions:\n  -intra_vlc         <boolean>    E..V....... Use MPEG-2 intra VLC table.\n  -luma_elim_threshold <int>      E..V....... single coefficient elimination\n";
        assert!(mpeg2_help_has_intra_dc_precision(modern));
        assert!(!mpeg2_help_has_intra_dc_precision(older));
        // Output that is not the encoder help keeps the modern name.
        assert!(mpeg2_help_has_intra_dc_precision("Unknown encoder"));
        let args: Vec<String> = ["-g", "18", "-intra_dc_precision", "1", "out.m2v"]
            .map(String::from)
            .to_vec();
        assert_eq!(dc_precision_for_ffmpeg(&args, true), args);
        assert_eq!(
            dc_precision_for_ffmpeg(&args, false),
            ["-g", "18", "-dc", "1", "out.m2v"]
                .map(String::from)
                .to_vec()
        );
    }

    #[test]
    fn cpu_usage_limits_threads_only_in_the_background() {
        assert_eq!(CpuUsage::default(), CpuUsage::Balanced);
        assert!(CpuUsage::Background.low_priority());
        assert!(!CpuUsage::Full.low_priority());
        assert_eq!(CpuUsage::Balanced.encoder_threads(), None);
        assert_eq!(CpuUsage::Full.encoder_threads(), None);
        let half = CpuUsage::Background.encoder_threads().expect("threads");
        assert!(half >= 1 && half <= CpuUsage::logical_cores());
        let args: Vec<String> = ["-i", "in.mkv", "-c:v", "libx264", "out.mkv"]
            .map(String::from)
            .to_vec();
        assert_eq!(with_thread_limit(&args, None), args);
        assert_eq!(
            with_thread_limit(&args, Some(3)),
            ["-i", "in.mkv", "-c:v", "libx264", "-threads", "3", "out.mkv"]
                .map(String::from)
                .to_vec()
        );
        let limited = with_thread_limit(&args, Some(3));
        assert_eq!(with_thread_limit(&limited, Some(2)), limited);
    }

    #[test]
    fn search_directories_order_portable_before_resources_and_path() {
        let cwd = Path::new("/work/app");
        let exe = Path::new("/work/app/bin");
        let resources = Path::new("/work/app/resources");
        let toolchain = Path::new("/portable/tools");
        let path_dirs = vec![PathBuf::from("/custom/bin")];
        let dirs = search_directories_with(
            "windows",
            "x86_64",
            Some(exe),
            cwd,
            Some(resources),
            Some(toolchain),
            &path_dirs,
        );
        assert_eq!(dirs[0], toolchain);
        let portable = dirs
            .iter()
            .position(|path| *path == exe.join("toolchain"))
            .expect("exe toolchain");
        let resource = dirs
            .iter()
            .position(|path| *path == resources.join("toolchains/windows"))
            .expect("resource toolchain");
        let custom = dirs
            .iter()
            .position(|path| path.as_path() == Path::new("/custom/bin"))
            .expect("PATH");
        assert!(portable < resource);
        assert!(resource < custom);
        assert!(dirs.contains(&exe.join("bin")));
        assert!(dirs.contains(&exe.join("toolchain/windows-x86_64")));
        assert_eq!(dirs.last(), Some(&PathBuf::from("/custom/bin")));
    }

    #[test]
    fn current_directory_is_never_searched_for_tools() {
        let cwd = Path::new("/downloads/untrusted-project");
        let dirs = search_directories_with(
            "windows",
            "x86_64",
            Some(Path::new("/program/kinodisc")),
            cwd,
            None,
            None,
            &[PathBuf::from("/usr/bin")],
        );
        assert!(!dirs.iter().any(|dir| dir.starts_with(cwd)), "{dirs:?}");
    }

    #[test]
    fn portable_toolchain_platform_variant_is_resolved() {
        let dir = temp_dir("portable-variant");
        let exe = dir.join("bin");
        let toolchain = exe.join("toolchain/linux-x86_64");
        std::fs::create_dir_all(&toolchain).expect("toolchain dir");
        make_executable(&toolchain.join("xorriso"));
        let dirs = search_directories_with("linux", "x86_64", Some(&exe), &dir, None, None, &[]);
        let found = find_binary_in_dirs(&["xorriso"], "linux", &dirs).expect("xorriso");
        assert_eq!(found, toolchain.join("xorriso"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn macos_and_linux_include_system_prefixes() {
        let cwd = Path::new("/work");
        let mac = search_directories_for_platform("macos", None, cwd, None, &[]);
        assert!(mac.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(mac.contains(&PathBuf::from("/usr/local/bin")));
        let linux = search_directories_for_platform("linux", None, cwd, None, &[]);
        assert!(linux.contains(&PathBuf::from("/usr/local/bin")));
        let freebsd = search_directories_with("freebsd", "x86_64", None, cwd, None, None, &[]);
        assert!(freebsd.contains(&PathBuf::from("/usr/local/bin")));
        assert!(freebsd.contains(&PathBuf::from("/sbin")));
    }

    #[test]
    fn find_binary_prefers_windows_exe() {
        let dir = temp_dir("exe-priority");
        make_executable(&dir.join("ffmpeg.exe"));
        make_executable(&dir.join("ffmpeg"));
        let found = find_binary_in_dirs(&["ffmpeg"], "windows", std::slice::from_ref(&dir))
            .expect("windows binary");
        assert!(found.ends_with("ffmpeg.exe"));
        let found = find_binary_in_dirs(&["ffmpeg"], "linux", std::slice::from_ref(&dir))
            .expect("linux binary");
        assert!(found.ends_with("ffmpeg"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn find_binary_uses_resource_directory() {
        let dir = temp_dir("resource");
        let resources = dir.join("resources");
        let windows = resources.join("toolchains/windows");
        std::fs::create_dir_all(&windows).expect("windows resource dir");
        make_executable(&windows.join("xorriso.exe"));
        let dirs = search_directories_for_platform("windows", None, &dir, Some(&resources), &[]);
        let found = find_binary_in_dirs(&["xorriso"], "windows", &dirs).expect("resource binary");
        assert_eq!(found, windows.join("xorriso.exe"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn linux_helpers_are_not_required_on_other_platforms() {
        assert!(tool_supported_on(ToolId::Growisofs, "linux"));
        assert!(tool_supported_on(ToolId::DvdRwMediaInfo, "linux"));
        assert!(!tool_supported_on(ToolId::Growisofs, "macos"));
        assert!(!tool_supported_on(ToolId::DvdRwMediaInfo, "windows"));
        assert!(tool_supported_on(ToolId::Growisofs, "freebsd"));
        assert!(tool_supported_on(ToolId::DvdRwMediaInfo, "freebsd"));
        assert!(tool_supported_on(ToolId::Xorriso, "windows"));
        assert!(tool_supported_on(ToolId::Ffmpeg, "macos"));
        assert!(tool_supported_on(ToolId::Ffmpeg, "freebsd"));
        assert!(!tool_required(ToolId::Xorriso));
        assert!(tool_required(ToolId::Ffmpeg));
    }

    #[test]
    fn extracts_ffmpeg_version() {
        let output = "ffmpeg version n9.0.2 Copyright (c) 2000-2026 the FFmpeg developers\n";
        assert_eq!(
            extract_version(ToolId::Ffmpeg, output).as_deref(),
            Some("n9.0.2")
        );
    }

    #[test]
    fn extracts_dvdauthor_version_from_usage_banner() {
        let output = "DVDAuthor::dvdauthor, version 0.7.2.\nBuild options: ...\n";
        assert_eq!(
            extract_version(ToolId::Dvdauthor, output).as_deref(),
            Some("0.7.2")
        );
    }

    #[test]
    fn extracts_xorriso_version() {
        let output = "xorriso 1.5.8.pl02 : RockRidge filesystem manipulator, libburnia project.\n";
        assert_eq!(
            extract_version(ToolId::Xorriso, output).as_deref(),
            Some("1.5.8.pl02")
        );
    }

    #[test]
    fn accepts_nonzero_exit_when_banner_is_present() {
        assert!(accepted_status(false, true, true));
        assert!(accepted_status(false, false, true));
        assert!(!accepted_status(false, false, false));
    }

    #[test]
    fn report_fails_when_required_tool_is_missing() {
        let report = ToolchainReport::from_statuses(vec![ToolStatus {
            id: ToolId::Ffmpeg,
            name: "FFmpeg".into(),
            required: true,
            found: false,
            path: None,
            version: None,
            exit_code: None,
            detail: None,
            error: Some("missing".into()),
        }]);
        assert!(!report.ok);
        assert_eq!(report.missing_required, vec![ToolId::Ffmpeg]);
    }

    #[test]
    fn hardware_preference_never_selects_a_gpu_in_cpu_only_mode() {
        let capabilities = EncoderCapabilities {
            h264: vec![HardwareEncoder::NvencH264],
            hevc: Vec::new(),
            probed_at: None,
        };
        for cpu in [
            EncoderPreference::CpuFast,
            EncoderPreference::CpuOnly,
            EncoderPreference::CpuSlow,
            EncoderPreference::CpuSlower,
            EncoderPreference::CpuSlowest,
        ] {
            assert_eq!(resolve_hardware_encoder(cpu, &capabilities), None);
        }
        assert_eq!(EncoderPreference::CpuFast.x264_preset(), "fast");
        assert_eq!(EncoderPreference::CpuOnly.x264_preset(), "medium");
        assert_eq!(EncoderPreference::Auto.x264_preset(), "medium");
        assert_eq!(EncoderPreference::CpuSlow.x264_preset(), "slow");
        assert_eq!(EncoderPreference::CpuSlower.x264_preset(), "slower");
        assert_eq!(EncoderPreference::CpuSlowest.x264_preset(), "veryslow");
        assert_eq!(
            resolve_hardware_encoder(EncoderPreference::Auto, &capabilities),
            Some(HardwareEncoder::NvencH264)
        );
        assert!(HardwareEncoder::VaapiH264.supported_on("linux"));
        assert!(!HardwareEncoder::VaapiH264.supported_on("windows"));
        assert!(HardwareEncoder::VideoToolboxH264.supported_on("macos"));
    }

    #[test]
    fn binary_override_env_var_normalizes_names() {
        assert_eq!(binary_env_var("ffmpeg"), "KINODISC_FFMPEG");
        assert_eq!(
            binary_env_var("dvd+rw-mediainfo"),
            "KINODISC_DVD_RW_MEDIAINFO"
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolve_binary_honors_the_explicit_override() {
        let directory = temp_dir("override");
        let binary = directory.join("custom-tool");
        std::fs::write(&binary, b"#!/bin/sh\nexit 0\n").expect("write");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let key = binary_env_var("kinodisc-custom-tool");
        env::set_var(&key, &binary);
        let resolved = resolve_binary("kinodisc-custom-tool");
        env::remove_var(&key);
        let _ = std::fs::remove_dir_all(&directory);
        assert_eq!(resolved, binary);
    }

    #[test]
    fn resolve_binary_falls_back_to_the_bare_name() {
        assert_eq!(
            resolve_binary("kinodisc-tool-that-does-not-exist"),
            PathBuf::from("kinodisc-tool-that-does-not-exist")
        );
    }

    #[cfg(unix)]
    #[test]
    fn output_with_timeout_drains_large_stdout_and_stderr() {
        let output = output_with_timeout(
            Command::new("sh").args(["-c", "seq 1 200000; seq 1 200000 >&2"]),
            Duration::from_secs(30),
        )
        .expect("large output");
        assert!(output.status.success());
        assert!(output.stdout.len() > 4 * 1024);
        assert!(output.stderr.len() > 4 * 1024);
        assert!(output.stdout.starts_with(b"1\n"));
        assert!(output.stderr.starts_with(b"1\n"));
    }

    #[cfg(unix)]
    #[test]
    fn output_with_timeout_kills_hung_commands() {
        let started = std::time::Instant::now();
        let error = output_with_timeout(
            Command::new("sh").args(["-c", "sleep 5"]),
            Duration::from_millis(100),
        )
        .expect_err("timeout");
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
