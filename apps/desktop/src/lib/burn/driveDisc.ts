/** What the disc in the burner is and whether the project's capacity matches it. */
import type { MediaInfo } from "../api/bindings";
import { t } from "../i18n/index.svelte";

type Capacity = "dvd5" | "dvd9" | "bd25" | "bd50";

const KIND: Record<MediaInfo["kind"], string> = {
  dvdR: "DVD-R",
  dvdPlusR: "DVD+R",
  dvdRw: "DVD-RW",
  dvdPlusRw: "DVD+RW",
  dvdRom: "DVD-ROM",
  dvdRam: "DVD-RAM",
  bdR: "BD-R",
  bdRe: "BD-RE",
  bdRom: "BD-ROM",
  unknown: "",
};

/** A DVD over 8 GB or a Blu-ray over 40 GB has two layers. */
const DVD_DUAL_LAYER_BYTES = 8_000_000_000;
const BD_DUAL_LAYER_BYTES = 40_000_000_000;

/** The space the disc has left: free sectors when known, else its size. */
export function mediaSpace(media: MediaInfo): number {
  return media.freeBytes > 0 ? media.freeBytes : media.capacityBytes;
}

export function mediaLabel(media: MediaInfo): string {
  const blu = media.kind === "bdR" || media.kind === "bdRe" || media.kind === "bdRom";
  const dual = media.capacityBytes > (blu ? BD_DUAL_LAYER_BYTES : DVD_DUAL_LAYER_BYTES);
  const name = KIND[media.kind] ? `${KIND[media.kind]}${dual ? " DL" : ""}` : t("Disco");
  const state =
    media.status === "blank"
      ? t("vacío")
      : media.status === "appendable"
        ? t("con espacio libre")
        : media.status === "complete" || media.status === "closed"
          ? t("lleno o cerrado")
          : "";
  return state ? `${name} ${state}` : name;
}

const NAME: Record<Capacity, string> = {
  dvd5: "DVD-5 (4,7 GB)",
  dvd9: "DVD-9 (8,5 GB)",
  bd25: "BD-25 (25 GB)",
  bd50: "BD-50 (50 GB)",
};

export interface CapacityAdvice {
  /** bigger: the disc has room for the next size up; smaller: the project does not fit. */
  kind: "bigger" | "smaller";
  projectName: string;
  suggestedName: string;
  suggested: Capacity;
}

/**
 * Whether the disc in the drive is of another size than the project, within
 * the same family (DVD or Blu-ray): changing the family would change the
 * kind of disc, which is set when the project is made.
 */
export function capacityAdvice(capacity: Capacity, space: number): CapacityAdvice | null {
  const make = (kind: CapacityAdvice["kind"], suggested: Capacity): CapacityAdvice => ({
    kind,
    projectName: NAME[capacity],
    suggestedName: NAME[suggested],
    suggested,
  });
  if (space <= 0) return null;
  if (capacity === "dvd5" && space >= DVD_DUAL_LAYER_BYTES && space < 20_000_000_000) return make("bigger", "dvd9");
  if (capacity === "dvd9" && space < DVD_DUAL_LAYER_BYTES) return make("smaller", "dvd5");
  if (capacity === "bd25" && space >= BD_DUAL_LAYER_BYTES) return make("bigger", "bd50");
  if (capacity === "bd50" && space < BD_DUAL_LAYER_BYTES) return make("smaller", "bd25");
  return null;
}
