/**
 * H.264 encoder choices for AVCHD and Blu-ray (DVD-Video always uses
 * MPEG-2 on the CPU). The disc size never depends on this choice: the plan
 * already fills the disc, so the encoder only changes quality and time.
 */
import type {
  ContentType,
  EncoderPreference,
  HardwareEncoder,
  Project,
} from "../api/bindings";

export type EncoderChoice =
  | "auto"
  | "cpuFast"
  | "cpuOnly"
  | "cpuSlow"
  | "cpuSlower"
  | "cpuSlowest"
  | `hw:${HardwareEncoder}`;

export const HARDWARE_LABELS: Record<HardwareEncoder, string> = {
  nvencH264: "NVIDIA NVENC",
  qsvH264: "Intel Quick Sync",
  vaapiH264: "VA-API",
  amfH264: "AMD AMF",
  videoToolboxH264: "Apple VideoToolbox",
};

/** The value `render_start` expects. */
export function encoderPreference(choice: EncoderChoice): EncoderPreference {
  if (choice.startsWith("hw:"))
    return { prefer: choice.slice(3) as HardwareEncoder };
  return choice as EncoderPreference;
}

/**
 * Interlaced and PsF video always goes to x264: hardware encoders only write
 * progressive frames (the engine applies the same rule).
 */
export function cpuOnlyFormat(project: Project | null | undefined): boolean {
  const video = project?.disc.video;
  if (!video || video.kind !== "avchd") return false;
  if (
    video.resolution === "1080i" ||
    video.resolution === "480i" ||
    video.resolution === "576i"
  )
    return true;
  const fps = video.frameRate.num / video.frameRate.den;
  return (
    video.resolution === "1080p" &&
    (Math.abs(fps - 25) < 0.01 || Math.abs(fps - 29.97) < 0.01)
  );
}

/**
 * The recommended choice for the planned video bitrate: at a low bitrate
 * (many hours on one disc) the slow preset gives visibly fewer blocks; at a
 * comfortable one the medium preset is already close to it.
 */
export function recommendedEncoder(
  project: Project | null | undefined,
  videoKbps: number | null | undefined,
): EncoderChoice {
  const video = project?.disc.video;
  const hd =
    video?.kind === "avchd" &&
    !(video.resolution === "480i" || video.resolution === "576i");
  const low = hd ? 8000 : 2500;
  return videoKbps != null && videoKbps > 0 && videoKbps < low
    ? "cpuSlow"
    : "cpuOnly";
}

/**
 * What the videos are (film, animation, grainy home video): tunes the
 * encoder. Remembered per project on this computer; the quality sample and
 * the disc use the same value.
 */
/**
 * NTSC DVD: store 24 fps film as 24 pictures with repeat flags. On unless
 * the user turned it off for this project on this computer.
 */
function filmKey(projectId: string | null | undefined): string {
  return `kinodisc_film24_${projectId ?? ""}`;
}

export function rememberedFilmPulldown(
  projectId: string | null | undefined,
): boolean {
  try {
    return localStorage.getItem(filmKey(projectId)) !== "0";
  } catch {
    return true;
  }
}

export function rememberFilmPulldown(
  projectId: string | null | undefined,
  value: boolean,
): void {
  try {
    // Only the non-default choice is kept.
    if (value) localStorage.removeItem(filmKey(projectId));
    else localStorage.setItem(filmKey(projectId), "0");
  } catch {
    // Not remembered this time.
  }
}

function contentKey(projectId: string | null | undefined): string {
  return `kinodisc_content_${projectId ?? ""}`;
}

export function rememberedContent(
  projectId: string | null | undefined,
): ContentType {
  try {
    const value = localStorage.getItem(contentKey(projectId));
    if (value === "animation" || value === "grain") return value;
  } catch {
    // Storage unavailable: the default is fine.
  }
  return "film";
}

export function rememberContent(
  projectId: string | null | undefined,
  value: ContentType,
): void {
  try {
    // Only non-default choices are kept (no key per project forever).
    if (value === "film") localStorage.removeItem(contentKey(projectId));
    else localStorage.setItem(contentKey(projectId), value);
  } catch {
    // Not remembered this time.
  }
}

// The H.264 choice is remembered on this computer (F-1161: only «Máxima»
// was, under the «Compresión» flag; any other choice went back to
// «Automático» when the window was opened again). The old flag still reads.
const ENCODER_KEY = "kinodisc_encoder_choice";
const LEGACY_COMPRESSION_KEY = "kinodisc_compression";
const CHOICES: readonly string[] = ["auto", "cpuFast", "cpuOnly", "cpuSlow", "cpuSlower", "cpuSlowest"];

export function rememberedEncoderChoice(): EncoderChoice {
  try {
    const value = localStorage.getItem(ENCODER_KEY);
    if (value && (CHOICES.includes(value) || value.startsWith("hw:"))) return value as EncoderChoice;
    return localStorage.getItem(LEGACY_COMPRESSION_KEY) === "1" ? "cpuSlowest" : "auto";
  } catch {
    return "auto";
  }
}

export function rememberEncoderChoice(choice: EncoderChoice): void {
  try {
    localStorage.removeItem(LEGACY_COMPRESSION_KEY);
    if (choice === "auto") localStorage.removeItem(ENCODER_KEY);
    else localStorage.setItem(ENCODER_KEY, choice);
  } catch {
    // Not remembered this time.
  }
}
