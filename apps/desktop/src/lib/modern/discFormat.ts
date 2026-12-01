import type { AvchdResolution, FrameRate, Project_Serialize, TvStandard } from "../api/bindings";

/** The three kinds of disc a project can be. Blu-ray is HD on BD media. */
export type DiscKind = "dvd" | "bluray" | "avchd";

export interface FpsOption {
  key: string;
  /** What the rate is for: film, or a television system. */
  note: "film" | "TV PAL" | "TV NTSC" | null;
  rate: FrameRate;
}

const FPS_23_976: FrameRate = { num: 24_000, den: 1_001 };
const FPS_24: FrameRate = { num: 24, den: 1 };
const FPS_25: FrameRate = { num: 25, den: 1 };
const FPS_29_97: FrameRate = { num: 30_000, den: 1_001 };
const FPS_50: FrameRate = { num: 50, den: 1 };
const FPS_59_94: FrameRate = { num: 60_000, den: 1_001 };

export const RESOLUTIONS: AvchdResolution[] = ["1080p", "1080i", "720p", "480i", "576i"];

/** Frame rates a resolution allows on AVCHD and Blu-ray (same table as the classic dialog). */
export function fpsOptionsFor(resolution: AvchdResolution): FpsOption[] {
  if (resolution === "1080p") {
    return [
      { key: "23.976", note: "film", rate: FPS_23_976 },
      { key: "24", note: "film", rate: FPS_24 },
      { key: "25", note: "TV PAL", rate: FPS_25 },
      { key: "29.97", note: "TV NTSC", rate: FPS_29_97 },
      { key: "50", note: null, rate: FPS_50 },
      { key: "59.94", note: null, rate: FPS_59_94 },
    ];
  }
  if (resolution === "1080i") {
    return [
      { key: "29.97", note: null, rate: FPS_29_97 },
      { key: "25", note: null, rate: FPS_25 },
    ];
  }
  if (resolution === "720p") {
    return [
      { key: "23.976", note: null, rate: FPS_23_976 },
      { key: "50", note: null, rate: FPS_50 },
      { key: "59.94", note: null, rate: FPS_59_94 },
    ];
  }
  if (resolution === "480i") return [{ key: "29.97", note: null, rate: FPS_29_97 }];
  return [{ key: "25", note: null, rate: FPS_25 }];
}

export function fpsKeyOf(rate: FrameRate): string {
  const value = rate.num / rate.den;
  return Number.isInteger(value) ? String(value) : value.toFixed(3).replace(/0+$/, "");
}

/** The television system an HD format belongs to. */
export function standardOfHd(resolution: AvchdResolution, fpsKey: string): TvStandard {
  if (resolution === "480i") return "ntsc";
  return resolution === "576i" || fpsKey === "25" || fpsKey === "50" ? "pal" : "ntsc";
}

const PAL_REGIONS = new Set([
  "AR", "UY", "PY", "ES", "PT", "GB", "IE", "FR", "DE", "IT", "NL", "BE", "LU", "AT", "CH",
  "DK", "SE", "NO", "FI", "IS", "PL", "CZ", "SK", "HU", "RO", "BG", "GR", "HR", "SI", "RS",
  "TR", "RU", "UA", "AU", "NZ", "ZA", "IN", "CN", "HK", "SG", "MY", "ID", "IL", "EG", "SA", "AE",
]);

/** PAL or NTSC from the system region (es-AR, es-ES, pt-PT... use PAL). */
export function defaultStandard(): TvStandard {
  const tags = [...(navigator.languages ?? []), navigator.language].filter(Boolean);
  for (const tag of tags) {
    const region = tag.split(/[-_]/)[1]?.toUpperCase();
    if (region) return PAL_REGIONS.has(region) ? "pal" : "ntsc";
  }
  return "ntsc";
}

type Disc = Project_Serialize["disc"];

export function kindOf(disc: Disc): DiscKind {
  if (disc.mode !== "avchd") return "dvd";
  return disc.capacity === "bd25" || disc.capacity === "bd50" ? "bluray" : "avchd";
}

export const KIND_NAME: Record<DiscKind, string> = { dvd: "DVD-Video", bluray: "Blu-ray", avchd: "AVCHD" };

export const CAPACITY_NAME = { dvd5: "DVD-5", dvd9: "DVD-9", bd25: "BD-25", bd50: "BD-50" } as const;

/** "NTSC" or "PAL" for a DVD; "1080p 23.976" for HD. */
export function formatOf(disc: Disc): string {
  const video = disc.video;
  if (video.kind === "avchd") return `${video.resolution} ${fpsKeyOf(video.frameRate)}`;
  return disc.standard === "pal" ? "PAL" : "NTSC";
}

/** Whether the picture shape can be chosen (HD is always 16:9). */
export function aspectChoosable(disc: Disc): boolean {
  const video = disc.video;
  return video.kind !== "avchd" || video.resolution === "480i" || video.resolution === "576i";
}
