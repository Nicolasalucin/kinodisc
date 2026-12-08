import { ProjectHistory } from "./history.svelte";
import {
  commands,
  type AspectRatio,
  type AuthoringMode,
  type AvchdResolution,
  type BitratePlan_Serialize,
  type BurnProgress,
  type BurnReport,
  type ButtonAction,
  type AudioFormat,
  type ButtonShapeMask,
  type IdleAction,
  type ButtonStyleKind,
  type Chapter_Serialize,
  type EncodingPriority,
  type EpisodeAudio_Serialize,
  type Episode_Serialize,
  type FrameRange,
  type FrameRate,
  type JobEvent,
  type JobStage,
  type JobHistoryEntry_Serialize,
  type LayerBreakMode,
  type MediaAsset_Serialize,
  type MediaKind,
  type MediaProbe_Serialize,
  type VideoFilters_Serialize,
  type MenuButton_Serialize,
  type MenuTemplateId,
  type PlayerPreset,
  type Menu_Serialize,
  type SlideMotion,
  type MotionMenuConfig_Serialize,
  type OpticalDevice,
  type Project_Serialize,
  type RecentProject_Serialize,
  type SubtitleStyle_Serialize,
  type SubtitleTrack_Serialize,
  type ToolchainReport,
  type DiscUsage,
  type VerifyReport_Serialize,
  type TvStandard,
  type VideoScaleMode,
  type RepeatSearch,
} from "../api/bindings";
import { messageOf, unwrap } from "../api/client";
import { hasGap, normalizeRect } from "../editor/exportMenu";
import {
  localizeDiagnostic,
  localizeJobStage,
  localizeJobSummary,
  localizeLogLine,
  localizeMessage,
  localizeRenderError,
} from "../i18n/diagnostics";
import { i18n, t } from "../i18n/index.svelte";
import { languageEntry, normalizeLanguageCode } from "../i18n/languages";
import { hexToRgb, rgbToHex } from "../utils/color";
import { isPlaceholderAsset } from "../utils/assets";
import { fitThumbnailsToCuts, thumbnailKey, thumbnailTimeMs } from "../editor/thumbnailKey";

export type StudioMode =
  | "menu"
  | "trim"
  | "simulator"
  | "vmMap"
  | "tracks"
  | "motion"
  | "vbr";
export type PreviewState = "normal" | "highlight" | "select";

/**
 * One episode searched for a shared intro and credits (ms from the start of
 * its video). `intro` and `credits` can be cut; `introLater` (after a scene
 * the episode opens with) and `creditsEarlier` (far from the end) are only
 * reported.
 */
export interface RepeatRow {
  episodeId: string;
  number: number;
  title: string;
  intro: [number, number] | null;
  credits: [number, number] | null;
  introLater: [number, number] | null;
  creditsEarlier: [number, number] | null;
  /** The intro or the credits came from the file's chapter marks (nightly.4). */
  introFromMarks: boolean;
  creditsFromMarks: boolean;
  /** What follows the credits up to the end of the video (ms): a preview or a scene. */
  afterCreditsMs: number;
}
export type MediaTab = "media" | "layouts" | "styles";
export type LayoutKind = "grid2" | "grid3" | "list" | "direct" | "clear";

const NTSC_RATE: FrameRate = { num: 30_000, den: 1_001 };
const PAL_RATE: FrameRate = { num: 25, den: 1 };

function defaultSubtitleStyle(): SubtitleStyle_Serialize {
  return {
    fontFamily: "sans-serif",
    fontPath: null,
    fontWeight: 400,
    italic: false,
    fontSizePercent: 4.5,
    outlinePercent: 0.18,
    shadowOffsetPercent: 0.12,
    fillColor: "#FFFFFF",
    outlineColor: "#000000",
    shadowColor: "#000000A0",
    alignment: "bottomCenter",
    safeAreaPercent: 5,
    maxLines: 3,
    bottomPercent: null,
  };
}
const AVCHD_BUDGET = {
  targetFillPpm: 999_000,
  headerMarginPpm: 0,
  muxOverheadPpm: 50_000,
  navOverheadPpm: 10_000,
  fixedReserveBytes: 0,
  minVideoKbps: 1_000,
  maxVideoKbps: 24_000,
  defaultAc3Kbps: 192,
};
/** Concurrent ffmpeg frame extractions for UI thumbnails. */
const THUMBNAIL_CONCURRENCY = 3;
/** Head-switching lines the tape preset crops (`TAPE_HEAD_SWITCH_LINES` in Rust). */
export const TAPE_HEAD_SWITCH_LINES = 8;
/** The range of a fixed episode rate, as `kinodisc-cli project bitrate`. */
export const FIXED_RATE_MIN_KBPS = 300;
export const FIXED_RATE_MAX_KBPS = 40_000;
const DVD_BUDGET = {
  targetFillPpm: 999_000,
  headerMarginPpm: 0,
  muxOverheadPpm: 25_000,
  navOverheadPpm: 10_000,
  fixedReserveBytes: 0,
  minVideoKbps: 2_500,
  maxVideoKbps: 9_800,
  defaultAc3Kbps: 192,
};

function even(value: number): number {
  return Math.round(value / 2) * 2;
}

function canvasFor(standard: TvStandard, aspect: AspectRatio) {
  return {
    width: 720,
    height: standard === "pal" ? 576 : 480,
    tvStandard: standard,
    aspect,
    safeMarginPx: 36,
    gridPx: 8,
  };
}

/**
 * Menu canvas for the project's disc. HD discs (AVCHD/Blu-ray 1080/720) edit
 * menus at the final resolution so HD artwork is never squeezed into the
 * 720x480 DVD canvas.
 */
function canvasForProject(project: Project_Serialize) {
  const video = project.disc.video;
  if (project.disc.mode === "avchd" && video.kind === "avchd") {
    if (video.resolution === "1080p" || video.resolution === "1080i") {
      return { width: 1920, height: 1080, tvStandard: project.disc.standard, aspect: "sixteenNine" as AspectRatio, safeMarginPx: 96, gridPx: 8 };
    }
    if (video.resolution === "720p") {
      return { width: 1280, height: 720, tvStandard: project.disc.standard, aspect: "sixteenNine" as AspectRatio, safeMarginPx: 64, gridPx: 8 };
    }
  }
  return canvasFor(project.disc.standard, project.disc.aspect);
}

/** Loudness every track is levelled to by "even volume" (kinodisc-domain default). */
const EVEN_VOLUME = { targetLufs: -16, truePeakDb: -1.5, lra: 11 };

/** Slice of the whole-job progress bar each production stage fills (%). */
const STAGE_SPAN: Record<JobStage, [number, number]> = {
  probe: [0, 3],
  plan: [3, 5],
  encodeIntro: [5, 8],
  encodeEpisodes: [8, 84],
  encodeMenus: [84, 88],
  author: [88, 94],
  iso: [94, 99],
  verify: [99, 100],
  burn: [0, 100],
};

/**
 * Disc volume label for a project name, as the backend makes it for a new
 * project: ASCII capitals and digits, accents reduced to the base letter,
 * other runs of characters as one "_", at most 32 characters.
 */
export function volumeLabelFor(name: string): string {
  const base = name
    .replace(/ß/g, "ss")
    .replace(/[æÆ]/g, "ae")
    .replace(/[œŒ]/g, "oe")
    .replace(/[øØ]/g, "o")
    .replace(/[łŁ]/g, "l")
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toUpperCase()
    .replace(/[^A-Z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "");
  return (base || "KINODISC").slice(0, 32).replace(/_+$/, "");
}

/** Rate that chapter and trim frames are counted in: the disc's own rate. */
function discFps(project: Project_Serialize): number {
  const video = project.disc.video;
  if (video.kind === "avchd") return video.frameRate.num / video.frameRate.den;
  return project.disc.standard === "pal" ? 25 : 30_000 / 1_001;
}

/**
 * Chapters and trims are stored in disc-rate frames. When the disc rate
 * changes (PAL/NTSC, DVD/HD), recount them so they keep the same time.
 */
function retimeDiscFrames(project: Project_Serialize, fromFps: number): void {
  const toFps = discFps(project);
  if (!(fromFps > 0) || Math.abs(fromFps - toFps) < 1e-6) return;
  const recount = (frame: number) => Math.round((frame * toFps) / fromFps);
  const recountRange = (range: FrameRange | null | undefined) =>
    range ? { start: recount(range.start), end: recount(range.end) } : range ?? null;
  for (const episode of project.episodes) {
    for (const chapter of episode.chapters) chapter.atFrame = recount(chapter.atFrame);
    episode.trim = recountRange(episode.trim);
  }
  if (project.firstPlay) project.firstPlay.trim = recountRange(project.firstPlay.trim);
}


/**
 * The Rust core names generated content in Spanish ("Menú principal", the
 * template "‹ Anterior"/"Siguiente ›" buttons). Those names end up on the
 * disc, so they follow the interface language. Only untouched default names
 * are renamed; anything the user typed is kept. Nav buttons keep their ‹/›
 * arrows, which is how the template engine recognises them.
 */
/** Names the Rust templates give their menus (see kinodisc-menu templates.rs). */
const TEMPLATE_MENU_NAMES = new Set([
  "Cinema Dark",
  "Multi-Page TV Series Grid",
  "Classic Editorial",
  "Retro CRT",
  "Minimalist",
  "Boda",
  "Cumpleaños",
  "Viaje",
  "Deportes",
  "Vacaciones",
  "Cine antiguo",
  "Naturaleza",
  "Documental",
  "Infantil",
  "Elegante",
  "Lista de episodios",
  "Índice de temporada",
  "Índice compacto",
]);

/**
 * Generated names saved in another interface language ("Menu principal" from
 * a Portuguese session), mapped back to the Spanish source so they follow
 * the current language too (QA 1.2.4).
 */
const GENERATED_NAME_SOURCES: Record<string, string> = {
  "Avanti ›": "Siguiente ›",
  "Back": "Volver",
  "Cenas": "Escenas",
  "Début": "Inicio",
  "Einstellungen": "Ajustes",
  "Hauptmenü": "Menú principal",
  "Impostazioni": "Ajustes",
  "Indietro": "Volver",
  "Inizio": "Inicio",
  "Main menu": "Menú principal",
  "Menu principal": "Menú principal",
  "Menu principale": "Menú principal",
  "Next ›": "Siguiente ›",
  "No subtitles": "Sin subtítulos",
  "Ohne Untertitel": "Sin subtítulos",
  "Próximo ›": "Siguiente ›",
  "Retour": "Volver",
  "Réglages": "Ajustes",
  "Sans sous-titres": "Sin subtítulos",
  "Scene": "Escenas",
  "Scenes": "Escenas",
  "Scènes": "Escenas",
  "Sem legendas": "Sin subtítulos",
  "Senza sottotitoli": "Sin subtítulos",
  "Settings": "Ajustes",
  "Start": "Inicio",
  "Suivant ›": "Siguiente ›",
  "Szenen": "Escenas",
  "Voltar": "Volver",
  "Weiter ›": "Siguiente ›",
  "Zurück": "Volver",
  "‹ Indietro": "‹ Anterior",
  "‹ Previous": "‹ Anterior",
  "‹ Précédent": "‹ Anterior",
  "‹ Zurück": "‹ Anterior",
  "‹ 前へ": "‹ Anterior",
  "シーン": "Escenas",
  "メインメニュー": "Menú principal",
  "字幕なし": "Sin subtítulos",
  "戻る": "Volver",
  "次へ ›": "Siguiente ›",
  "設定": "Ajustes",
  "開始": "Inicio",
};

function localizeGeneratedMenus(menus: Menu_Serialize[]): void {
  // Spanish too: the first templates have English names in the engine.
  const defaults: Record<string, string> = {
    "Menú principal": t("Menú principal"),
    "‹ Anterior": t("‹ Anterior"),
    "Siguiente ›": t("Siguiente ›"),
    "Volver": t("Volver"),
    "Escenas": t("Escenas"),
    "Ajustes": t("Ajustes"),
    "Sin subtítulos": t("Sin subtítulos"),
    "Inicio": t("Inicio"),
  };
  const localize = (name: string): string => {
    if (defaults[name]) return defaults[name];
    const source = GENERATED_NAME_SOURCES[name];
    if (source && defaults[source]) return defaults[source];
    // Generated scene pages and buttons: "Escenas · <episode>", "Escena 3".
    if (name.startsWith("Escenas · ")) return t("Escenas") + name.slice("Escenas".length);
    // Setup page buttons: "Audio: Español", "Subtítulos: Español".
    const audio = /^Audio: (.+)$/.exec(name);
    if (audio) return `${t("Audio")}: ${audio[1]}`;
    const subtitle = /^Subtítulos: (.+)$/.exec(name);
    if (subtitle) return `${t("Subtítulos")}: ${subtitle[1]}`;
    const scene = /^Escena (\d+)$/.exec(name);
    if (scene) return t("Escena {n}", { n: scene[1] });
    // Template pages ("Elegante · 2"). The engine finds its pages by their
    // template field, never by name, so renaming them is safe. "Extras" is
    // matched by name in Rust and must stay as it is.
    const page = /^(.+?)( · \d+)?$/.exec(name);
    if (page && TEMPLATE_MENU_NAMES.has(page[1])) return t(page[1]) + (page[2] ?? "");
    return name;
  };
  for (const menu of menus) {
    menu.name = localize(menu.name);
    for (const button of menu.buttons) {
      button.name = localize(button.name);
      // The words drawn on generated buttons ("‹ Anterior", "Escena 3").
      if (button.label) button.label.text = localize(button.label.text);
    }
    // Titles drawn on generated pages ("Escenas · <episode>") are burned
    // into the menu, so they follow the interface language too.
    for (const item of menu.items) {
      if (item.kind === "text" && item.id.startsWith("tpl:")) item.text = localize(item.text);
    }
  }
}

/**
 * Setup-page buttons read "Audio: English" / "Subtitles: Spanish" (the
 * language in the interface language) instead of "Audio: Track 2" or a file
 * name, when the track's language is known.
 */
function nameSetupButtonsByLanguage(menus: Menu_Serialize[], episodes: Episode_Serialize[]): void {
  const source = [...episodes]
    .sort((a, b) => a.number - b.number)
    .find((episode) => episode.audio.length > 1 || episode.subtitles.length > 0);
  if (!source) return;
  const languageName = (code: string): string | null => {
    if (!code || code === "und") return null;
    const entry = languageEntry(code);
    const names: Record<string, string> = {
      es: entry.nameEs,
      en: entry.nameEn,
      pt: entry.namePt,
      fr: entry.nameFr,
      de: entry.nameDe,
      it: entry.nameIt,
      ja: entry.nameJa,
    };
    return names[i18n.locale] ?? entry.nameEn;
  };
  // Bitmap subtitles the render skips would shift the on-disc numbering.
  const plainSubtitles = source.subtitles.every((track) => !track.bitmap);
  // The link to the setup page keeps an earlier name on re-run ("Settings"
  // after switching to Spanish): name it in the current language.
  const setupIds = new Set(
    menus
      .filter((menu) => menu.buttons.some((button) => button.action.kind === "setAudioTrack" || button.action.kind === "setSubtitleTrack"))
      .map((menu) => menu.id),
  );
  for (const menu of menus) {
    if (setupIds.has(menu.id)) continue;
    for (const button of menu.buttons) {
      if (button.action.kind !== "gotoMenu" || !setupIds.has(button.action.menu)) continue;
      const name = t("Ajustes");
      if (button.name === name || menu.buttons.some((other) => other !== button && other.name === name)) continue;
      if (button.label && button.label.text === button.name) button.label.text = name;
      button.name = name;
    }
  }
  for (const menu of menus) {
    const used = new Set(menu.buttons.map((button) => button.name));
    for (const button of menu.buttons) {
      const action = button.action;
      let name: string | null = null;
      if (action.kind === "setAudioTrack") {
        const language = languageName(source.audio[action.track]?.language ?? "");
        if (language) name = `${t("Audio")}: ${language}`;
      } else if (action.kind === "setSubtitleTrack" && action.track !== null && plainSubtitles) {
        const language = languageName(source.subtitles[action.track]?.language ?? "");
        if (language) name = `${t("Subtítulos")}: ${language}`;
      }
      if (!name || name === button.name) continue;
      // Names must stay unique within a menu.
      let unique = name;
      for (let n = 2; used.has(unique); n += 1) unique = `${name} ${n}`;
      used.delete(button.name);
      used.add(unique);
      if (button.label && button.label.text === button.name) button.label.text = unique;
      button.name = unique;
    }
  }
}

function readFlag(key: string): boolean {
  try {
    return typeof window !== "undefined" && window.localStorage.getItem(key) === "1";
  } catch {
    return false;
  }
}

/** Size factor of a menu canvas relative to the 720x480 DVD reference. */
/** `wanted`, or `wanted 2`, `wanted 3`… when a button of the menu already
 *  has that name: a menu cannot hold two buttons with one name. */
function freeButtonName(menu: Menu_Serialize, wanted: string): string {
  const taken = new Set(menu.buttons.map((button) => button.name));
  if (!taken.has(wanted)) return wanted;
  for (let number = 2; ; number += 1) {
    const name = `${wanted} ${number}`;
    if (!taken.has(name)) return name;
  }
}

function menuScale(menu: Menu_Serialize): number {
  return Math.max(1, menu.canvas.height / 480);
}

function freshId(value: unknown): string {
  return typeof value === "string" && value.trim().length > 0 ? value : crypto.randomUUID();
}

function optionalRef(value: unknown, valid: Set<string>): string | null {
  return typeof value === "string" && valid.has(value) ? value : null;
}

/**
 * Index of the one track that should be the default: the first one the
 * source flags as default, else the first track (`fallback`), else none.
 */
function singleDefaultIndex(flags: boolean[], fallback: boolean): number {
  const flagged = flags.indexOf(true);
  if (flagged >= 0) return flagged;
  return fallback && flags.length > 0 ? 0 : -1;
}

/**
 * Repairs projects produced by older builds or by partially edited UI state.
 * Required IDs are regenerated and dangling optional references become null,
 * so a single stale field can never abort a Tauri command.
 */
function normalizeProject(project: Project_Serialize): void {
  project.id = freshId(project.id);
  for (const asset of project.assets) {
    asset.id = freshId(asset.id);
  }
  const assetIds = new Set(project.assets.map((asset) => asset.id));
  const firstImage = project.assets.find((asset) => asset.kind === "image")?.id ?? null;
  const firstVideo = project.assets.find((asset) => asset.kind === "video")?.id ?? null;

  for (const episode of project.episodes) {
    episode.id = freshId(episode.id);
    if (!episode.video || !assetIds.has(episode.video)) {
      if (firstVideo) episode.video = firstVideo;
    }
    for (const chapter of episode.chapters) {
      chapter.id = freshId(chapter.id);
      chapter.thumbnail = optionalRef(chapter.thumbnail, assetIds);
    }
    if (episode.thumbnailPath !== null && !episode.thumbnailPath.trim()) {
      episode.thumbnailPath = null;
    }
    for (const track of episode.audio) {
      if (track.sourcePath !== null && !track.sourcePath.trim()) track.sourcePath = null;
      track.language = normalizeLanguageCode(track.language);
    }
    for (const track of episode.subtitles) {
      if (track.sourcePath !== null && !track.sourcePath.trim()) track.sourcePath = null;
      track.language = normalizeLanguageCode(track.language);
    }
    // Older builds could mark several tracks as the default; keep the first.
    const audioDefault = singleDefaultIndex(episode.audio.map((track) => track.default), true);
    episode.audio.forEach((track, index) => (track.default = index === audioDefault));
    const subtitleDefault = singleDefaultIndex(
      episode.subtitles.map((track) => track.isDefault),
      false,
    );
    episode.subtitles.forEach((track, index) => (track.isDefault = index === subtitleDefault));
  }
  const episodeIds = new Set(project.episodes.map((episode) => episode.id));
  const firstEpisode = project.episodes[0]?.id ?? null;

  for (const menu of project.menus) {
    menu.id = freshId(menu.id);
  }
  const menuIds = new Set(project.menus.map((menu) => menu.id));
  if (!project.rootMenu || !menuIds.has(project.rootMenu)) {
    project.rootMenu = project.menus[0]?.id ?? freshId(project.rootMenu);
  }

  if (project.firstPlay) {
    const firstPlay = project.firstPlay;
    if (!firstPlay.asset || !assetIds.has(firstPlay.asset)) {
      project.firstPlay = null;
    } else {
      firstPlay.targetMenu = menuIds.has(firstPlay.targetMenu)
        ? firstPlay.targetMenu
        : project.rootMenu;
      if (firstPlay.audio) {
        firstPlay.audio.language = normalizeLanguageCode(firstPlay.audio.language);
      }
    }
  }
  project.playAll.order = project.playAll.order.filter((id) => episodeIds.has(id));

  for (const menu of project.menus) {
    if (menu.background.kind === "static") {
      if (!assetIds.has(menu.background.asset)) {
        if (firstImage) menu.background.asset = firstImage;
      }
    } else if (!assetIds.has(menu.background.asset)) {
      if (firstVideo) menu.background.asset = firstVideo;
    }
    if (menu.audio && !assetIds.has(menu.audio.asset)) {
      menu.audio = null;
    }
    for (const button of menu.buttons) {
      button.id = freshId(button.id);
      if (button.thumbnail && !assetIds.has(button.thumbnail.asset)) {
        button.thumbnail = null;
      }
    }
    const buttonIds = new Set(menu.buttons.map((button) => button.id));
    for (const button of menu.buttons) {
      button.navOverride = {
        up: optionalRef(button.navOverride.up, buttonIds),
        down: optionalRef(button.navOverride.down, buttonIds),
        left: optionalRef(button.navOverride.left, buttonIds),
        right: optionalRef(button.navOverride.right, buttonIds),
      };
      switch (button.action.kind) {
        case "playEpisode":
          if (!episodeIds.has(button.action.episode)) {
            button.action = firstEpisode
              ? { kind: "playEpisode", episode: firstEpisode }
              : { kind: "playAll" };
          }
          break;
        case "jumpTitleChapter": {
          const action = button.action;
          const target = project.episodes.find(
            (episode) => episode.id === action.episode,
          );
          if (!target) {
            const chapterEpisode = project.episodes.find(
              (episode) => episode.chapters.length > 0,
            );
            button.action = chapterEpisode
              ? { kind: "jumpTitleChapter", episode: chapterEpisode.id, chapter: 0 }
              : firstEpisode
                ? { kind: "playEpisode", episode: firstEpisode }
                : { kind: "playAll" };
          } else if (target.chapters.length === 0) {
            // Un salto al primer capítulo de un título sin capítulos es
            // inválido; reproducir el episodio desde el inicio es la
            // intención más cercana.
            button.action = { kind: "playEpisode", episode: target.id };
          } else {
            button.action = {
              ...action,
              chapter: Math.min(action.chapter, target.chapters.length - 1),
            };
          }
          break;
        }
        case "gotoMenu":
          if (!menuIds.has(button.action.menu)) {
            button.action = { kind: "gotoMenu", menu: project.rootMenu };
          }
          break;
        default:
          break;
      }
    }
  }
}

/** Neutral picture fixes (`VideoFilters::default()` in kinodisc-domain). */
export function defaultVideoFilters(): VideoFilters_Serialize {
  return {
    rotate: "none",
    flipHorizontal: false,
    crop: null,
    brightness: 0,
    contrast: 0,
    saturation: 0,
    denoise: "off",
    deinterlace: "auto",
    sideFill: "bars",
  };
}

export function filtersAreNeutral(filters: VideoFilters_Serialize | undefined | null): boolean {
  if (!filters) return true;
  const crop = filters.crop;
  return (
    filters.rotate === "none" &&
    !filters.flipHorizontal &&
    (!crop || (crop.left === 0 && crop.top === 0 && crop.right === 0 && crop.bottom === 0)) &&
    filters.brightness === 0 &&
    filters.contrast === 0 &&
    filters.saturation === 0 &&
    filters.denoise === "off" &&
    filters.deinterlace === "auto" &&
    filters.sideFill === "bars"
  );
}

export function guessMediaKind(path: string, probe: MediaProbe_Serialize): MediaKind {
  const lower = path.toLowerCase();
  // FFprobe reads a still picture as a one-frame video stream ("png_pipe",
  // "image2"): without this a PNG became a video episode of no length
  // (QA ui-137f, F-353).
  if (/\.(png|jpe?g|webp|bmp)$/.test(lower) || /(^|,)(image2|[a-z0-9]+_pipe)(,|$)/.test(probe.formatName)) {
    return "image";
  }
  if (probe.video) return "video";
  if (probe.audio.length > 0) return "audio";
  if (/\.(srt|ass|ssa|vtt)$/.test(lower)) return "subtitle";
  return "image";
}

class ProjectStore {
  /**
   * The «Guardar» action (asks for a name the first time). `actions.ts`
   * registers it when it loads; the store cannot import `actions.ts`, which
   * imports the store (F-762: the dynamic import broke the build's chunks).
   */
  saveAction: (() => Promise<void>) | null = null;
  project = $state<Project_Serialize | null>(null);
  /** Undo/redo and unsaved-changes tracking. */
  readonly history = new ProjectHistory();
  projectPath = $state<string | null>(null);
  recentProjects = $state<RecentProject_Serialize[]>([]);
  recentProjectsBusy = $state(false);
  recentProjectsError = $state<string | null>(null);
  jobHistory = $state<JobHistoryEntry_Serialize[]>([]);
  jobHistoryBusy = $state(false);
  jobHistoryError = $state<string | null>(null);
  toolsReport = $state<ToolchainReport | null>(null);
  toolsBusy = $state(false);
  /** The format before a Blu-ray capacity made the project HD (F-1134). */
  private modeBeforeBluRay: AuthoringMode | null = null;
  toolsError = $state<string | null>(null);
  plan = $state<BitratePlan_Serialize | null>(null);
  planError = $state<string | null>(null);
  planBusy = $state(false);
  devices = $state<OpticalDevice[]>([]);
  /** Why the last drive search failed (shown instead of «no drives»). */
  deviceError = $state<string | null>(null);
  busy = $state(false);
  error = $state<string | null>(null);
  templateDiagnostics = $state<string[]>([]);

  menuBackgroundColor = $state("#0b1220");
  previewUrls = $state<Record<string, string>>({});
  /** Assets whose file is gone (moved, deleted, disconnected drive). */
  missingAssetIds = $state<string[]>([]);
  framePaths = $state<Record<string, string>>({});
  selectedButtonId = $state<string | null>(null);
  selectedMenuId = $state<string | null>(null);
  selectedEpisodeId = $state<string | null>(null);
  studioMode = $state<StudioMode>("menu");
  previewState = $state<PreviewState>("normal");
  showSafeAreas = $state(true);
  showNavigation = $state(true);
  mediaTab = $state<MediaTab>("media");
  productionOpen = $state(false);
  /** Guided tour panel. Opens automatically on first use. */
  guideOpen = $state(false);
  /**
   * Simple mode (default) hides the technical studios (VM map, motion, VBR)
   * so first-time users only see the everyday steps.
   */
  expertMode = $state(readFlag("kinodisc_expert_mode"));
  leftCollapsed = $state(false);
  rightCollapsed = $state(false);

  lastIso = $state<string | null>(null);
  /** Stage of the running job and the progress each part of it reported. */
  private stageKey: JobStage | null = null;
  private stageFractions: Partial<Record<JobStage, number>> = {};
  rendering = $state(false);
  renderStage = $state("");
  renderPercent = $state(0);
  renderLogs = $state<string[]>([]);
  renderError = $state<string | null>(null);
  renderSummary = $state<string | null>(null);
  renderVerification = $state<VerifyReport_Serialize | null>(null);
  /** The real size of each disc made in the last run. */
  renderUsages = $state<Array<DiscUsage & { folderBytes?: number }>>([]);
  burnProgress = $state<BurnProgress | null>(null);
  burnReport = $state<BurnReport | null>(null);
  burning = $state(false);
  burnError = $state<string | null>(null);

  private planSequence = 0;
  private thumbnailJobs = new Map<string, Promise<void>>();
  private thumbnailSlots = 0;
  private readonly thumbnailWaiters: Array<() => void> = [];

  get hasProject(): boolean {
    return this.project !== null;
  }

  get activeMenu(): Menu_Serialize | null {
    const project = this.project;
    if (!project) return null;
    return (
      project.menus.find((menu) => menu.id === this.selectedMenuId) ??
      project.menus[0] ??
      null
    );
  }

  selectedItemId = $state<string | null>(null);

  get selectedItem(): Menu_Serialize["items"][number] | null {
    const menu = this.activeMenu;
    return menu?.items.find((item) => item.id === this.selectedItemId) ?? null;
  }

  selectItem(id: string | null): void {
    this.selectedItemId = id;
    if (id) this.selectedButtonId = null;
  }

  /** Adds a text object centred on the active menu and selects it. */
  addTextItem(): void {
    const menu = this.activeMenu;
    if (!menu) return;
    const scale = menuScale(menu);
    const w = Math.round((menu.canvas.width * 0.6) / 2) * 2;
    const h = Math.round((56 * scale) / 2) * 2;
    const id = `text:${crypto.randomUUID()}`;
    // First horizontal band (top to bottom) that touches no button or item.
    // (The template background and decorative shapes are not "taken": they
    // covered the whole menu, so the text fell back behind the buttons.)
    const taken = [
      ...menu.buttons.map((button) => button.rect),
      ...menu.items.filter((item) => item.kind === "text" || item.kind === "image").map((item) => item.rect),
    ].map((rect) => ({ y: rect.y ?? 0, h: rect.h ?? 0 }));
    // Free vertical gaps between what is already on the menu; the text
    // takes the first gap that fits (shrinking to it if needed).
    const margin = Math.round(menu.canvas.height * 0.06);
    const blocks = taken
      .map((rect) => [rect.y, rect.y + rect.h] as const)
      .sort((a, b) => a[0] - b[0]);
    let cursor = margin;
    let y = Math.round((menu.canvas.height * 0.12) / 2) * 2;
    let height = h;
    for (const [top, bottom] of [...blocks, [menu.canvas.height - margin, menu.canvas.height] as const]) {
      const gap = top - cursor - 8;
      if (gap >= 28) {
        height = Math.min(h, Math.floor(gap / 2) * 2);
        y = Math.round((cursor + 4) / 2) * 2;
        break;
      }
      cursor = Math.max(cursor, bottom);
    }
    menu.items = [
      ...menu.items,
      {
        kind: "text",
        id,
        text: t("Nuevo texto"),
        rect: {
          x: Math.round((menu.canvas.width - w) / 4) * 2,
          y,
          w,
          h: height,
        },
        fontFamily: "Segoe UI",
        fontSize: Math.round(Math.min(36 * scale, height * 0.7)),
        color: "#ffffff",
        align: "center",
      },
    ];
    this.selectItem(id);
    this.touch();
  }

  updateItem(id: string, patch: Record<string, unknown>): void {
    const menu = this.activeMenu;
    if (!menu) return;
    menu.items = menu.items.map((item) =>
      item.id === id ? ({ ...item, ...patch } as typeof item) : item,
    );
    this.touch();
  }

  deleteSelectedItem(): void {
    const menu = this.activeMenu;
    if (!menu || !this.selectedItemId) return;
    menu.items = menu.items.filter((item) => item.id !== this.selectedItemId);
    this.selectedItemId = null;
    this.touch();
  }

  get selectedButton(): MenuButton_Serialize | null {
    const menu = this.activeMenu;
    if (!menu) return null;
    return menu.buttons.find((button) => button.id === this.selectedButtonId) ?? null;
  }

  get selectedEpisode(): Episode_Serialize | null {
    const project = this.project;
    if (!project) return null;
    return (
      project.episodes.find((episode) => episode.id === this.selectedEpisodeId) ??
      project.episodes[0] ??
      null
    );
  }

  get episodes(): Episode_Serialize[] {
    return this.project?.episodes ?? [];
  }

  get assets(): MediaAsset_Serialize[] {
    return this.project?.assets ?? [];
  }

  get backgroundPreviewUrl(): string | null {
    const menu = this.activeMenu;
    if (!menu) return null;
    return this.previewUrls[menu.background.asset] ?? null;
  }

  get thumbnailPreviewUrls(): Record<string, string> {
    return this.previewUrls;
  }

  get frameRate(): number {
    const project = this.project;
    if (!project) return 30000 / 1001;
    if (project.disc.video.kind === "avchd") {
      const rate = project.disc.video.frameRate;
      return rate.num / rate.den;
    }
    return project.disc.standard === "pal" ? 25 : 30000 / 1001;
  }

  get planPercent(): number {
    return this.plan ? Math.min(100, this.plan.fillPpm / 10_000) : 0;
  }

  get planUsedBytes(): number {
    if (!this.plan) return 0;
    return Math.round((this.plan.capacityBytes * this.plan.fillPpm) / 1_000_000);
  }

  /**
   * The planned size is always a ceiling: easy pictures reach the encoder's
   * best quality before they use the planned bitrate (QA 1.2.4: 168 MB
   * planned, 58 MB made; 1.3.0: a 2-hour DVD-5 planned at 99 % came out at
   * 71 %, with no warning in the plan).
   */
  get planIsCeiling(): boolean {
    return Boolean(this.plan);
  }

  /**
   * The video rate the episodes really get, averaged by length. The plan's
   * own `videoKbps` is the shared rate of the episodes without a fixed one,
   * and the disc's maximum when every episode is fixed or copied (F-1060:
   * a disc of 1000 kb/s episodes read 38.000 kb/s).
   */
  get planVideoKbps(): number {
    const plan = this.plan;
    if (!plan) return 0;
    const total = plan.perEpisode.reduce((sum, entry) => sum + entry.durationMs, 0);
    if (total <= 0) return plan.videoKbps;
    return Math.round(
      plan.perEpisode.reduce((sum, entry) => sum + entry.videoKbps * entry.durationMs, 0) / total,
    );
  }

  get qualityLabel(): string {
    const plan = this.plan;
    const videoKbps = this.planVideoKbps;
    if (!plan) return t("Sin plan");
    if (!plan.feasible) return t("No cabe");
    if (plan.mode === "avchd") {
      if (!plan.avchd) return t("Alta definición");
      const resolution = plan.avchd.resolution;
      // The same three words as DVD, at bitrates fitting each picture size.
      const [excellent, good] =
        resolution === "480i" || resolution === "576i"
          ? [3_000, 1_500]
          : resolution === "720p"
            ? [8_000, 4_500]
            : [15_000, 9_000];
      const rating =
        videoKbps >= excellent ? t("Excelente") : videoKbps >= good ? t("Buena") : t("Básica");
      return `${resolution} · ${rating}`;
    }
    if (plan.profile === "halfD1") return t("Extendida Half-D1");
    if (videoKbps >= 7_000) return t("Excelente");
    if (videoKbps >= 4_500) return t("Buena");
    return t("Básica");
  }

  setProject(project: Project_Serialize): void {
    this.missingAssetIds = [];
    this.modeBeforeBluRay = null;
    normalizeProject(project);
    localizeGeneratedMenus(project.menus);
    // Projects created by older builds kept HD menus on a 720x480 canvas, which
    // squeezed 1920x1080 backgrounds. Upgrade them to the disc resolution.
    const target = canvasForProject(project);
    for (const menu of project.menus) {
      if (menu.canvas.width !== target.width || menu.canvas.height !== target.height) {
        this.rescaleMenu(menu, target);
      }
    }
    // Episode cards show their own cut (1.3.7); before the baseline, so opening
    // an older project does not count as a change.
    fitThumbnailsToCuts(project);
    this.project = project;
    // Results, errors and notices of another project do not carry over.
    if (!this.rendering) {
      this.resetRender();
      this.lastIso = null;
    }
    this.syncPlayAll();
    this.history.reset(project);
    this.planSequence += 1;
    this.plan = null;
    this.planError = null;
    this.planBusy = false;
    this.error = null;
    this.selectedMenuId = project.menus[0]?.id ?? null;
    this.selectedEpisodeId = project.episodes[0]?.id ?? null;
    this.selectedButtonId = project.menus[0]?.buttons[0]?.id ?? null;
    this.studioMode = project.menus.length > 0 && project.episodes.length > 0 ? "menu" : "trim";
    this.previewState = "normal";
    this.previewUrls = {};
    this.framePaths = {};
    void this.hydrateProjectPreviews();
  }

  setExpertMode(enabled: boolean): void {
    this.expertMode = enabled;
    try {
      window.localStorage.setItem("kinodisc_expert_mode", enabled ? "1" : "0");
    } catch {
      // Best effort.
    }
    if (!enabled && ["vmMap", "motion", "vbr"].includes(this.studioMode)) {
      this.studioMode = "menu";
    }
  }

  /** True until the user finishes or dismisses the guided tour once. */
  get guidePending(): boolean {
    return !readFlag("kinodisc_guide_done");
  }

  clearProject(): void {
    this.project = null;
    this.missingAssetIds = [];
    this.history.reset(null);
    this.projectPath = null;
    this.plan = null;
    this.planError = null;
    this.error = null;
    this.selectedButtonId = null;
    this.selectedMenuId = null;
    this.selectedEpisodeId = null;
    this.lastIso = null;
    this.previewUrls = {};
    this.framePaths = {};
    this.planSequence += 1;
    this.planBusy = false;
    this.busy = false;
    this.productionOpen = false;
    this.resetRender();
  }

  touch(): void {
    if (!this.project) return;
    // Episode cards show their own cut (1.3.7): after a new cut or template.
    if (fitThumbnailsToCuts(this.project)) void this.loadFrameThumbnails();
    this.project.modifiedAt = new Date().toISOString();
    this.history.schedule(() => this.project);
  }

  get canUndo(): boolean {
    return this.history.canUndo;
  }

  get canRedo(): boolean {
    return this.history.canRedo;
  }

  /** True when the project differs from the last saved/opened version. */
  get dirty(): boolean {
    return this.history.dirty;
  }

  undo(): void {
    this.restoreSnapshot(this.history.undo());
  }

  redo(): void {
    this.restoreSnapshot(this.history.redo());
  }

  private restoreSnapshot(snapshot: string | null): void {
    if (!snapshot || !this.project) return;
    const restored = JSON.parse(snapshot) as Project_Serialize;
    restored.modifiedAt = new Date().toISOString();
    this.project = restored;
    // Keep selections that still exist; fall back to the first item.
    if (!restored.menus.some((menu) => menu.id === this.selectedMenuId)) {
      this.selectedMenuId = restored.menus[0]?.id ?? null;
    }
    const menu = restored.menus.find((item) => item.id === this.selectedMenuId);
    if (!menu?.buttons.some((button) => button.id === this.selectedButtonId)) {
      this.selectedButtonId = null;
    }
    if (!restored.episodes.some((episode) => episode.id === this.selectedEpisodeId)) {
      this.selectedEpisodeId = restored.episodes[0]?.id ?? null;
    }
    this.plan = null;
  }

  /** A label typed by the user (made safe: ASCII capitals, digits, "_"). */
  setVolumeLabel(label: string): void {
    if (!this.project) return;
    this.project.disc.volumeLabel = volumeLabelFor(label.trim() ? label : this.project.name);
    this.touch();
  }

  renameProject(name: string): void {
    if (!this.project) return;
    // The disc label follows the name unless the user set their own.
    const followsName =
      this.project.disc.volumeLabel === volumeLabelFor(this.project.name) ||
      this.project.disc.volumeLabel === "KINODISC";
    this.project.name = name;
    if (followsName) this.project.disc.volumeLabel = volumeLabelFor(name);
    this.touch();
  }

  selectMenu(menuId: string): void {
    this.selectedMenuId = menuId;
    this.studioMode = "menu";
    const menu = this.project?.menus.find((item) => item.id === menuId);
    this.selectedButtonId = menu?.buttons[0]?.id ?? null;
  }

  selectEpisode(episodeId: string): void {
    this.selectedEpisodeId = episodeId;
    this.studioMode = "trim";
    this.previewState = "normal";
  }

  /** Chooses the episode without leaving the current stage (modern interface). */
  chooseEpisode(episodeId: string): void {
    this.selectedEpisodeId = episodeId;
  }

  assetFor(id: string): MediaAsset_Serialize | null {
    return this.project?.assets.find((asset) => asset.id === id) ?? null;
  }

  assetPath(asset: MediaAsset_Serialize): string | null {
    return asset.source.kind === "external"
      ? asset.source.absolutePath
      : (asset.relativePath ?? null);
  }

  previewForAsset(assetId: string | null | undefined): string | null {
    return assetId ? (this.previewUrls[assetId] ?? null) : null;
  }

  episodeSourcePath(episode: Episode_Serialize): string | null {
    const asset = this.assetFor(episode.video);
    return asset ? this.assetPath(asset) : null;
  }

  episodeSourceDuration(episode: Episode_Serialize): number {
    return this.assetFor(episode.video)?.probe.durationMs ?? 0;
  }

  /** Frame rate of the episode's source video, when the probe has one. */
  episodeSourceFrameRate(episode: Episode_Serialize): FrameRate | null {
    const rate = this.assetFor(episode.video)?.probe.video?.frameRate;
    return rate && rate.num > 0 && rate.den > 0 ? rate : null;
  }

  episodeEffectiveDuration(episode: Episode_Serialize): number {
    const source = this.episodeSourceDuration(episode);
    const start = episode.trimStartMs ?? 0;
    const end = episode.trimEndMs ?? source;
    return Math.max(0, end - start);
  }

  episodePreview(episode: Episode_Serialize): string | null {
    return this.previewUrls[episode.video] ?? null;
  }

  /** Huella reactiva de todas las entradas que afectan al plan de bitrate. */
  get planSignature(): string {
    const project = this.project;
    if (!project) return "";
    return JSON.stringify({
      id: project.id,
      disc: {
        capacity: project.disc.capacity,
        standard: project.disc.standard,
        aspect: project.disc.aspect,
        video: project.disc.video,
        audio: project.disc.audio,
      },
      budget: project.budget,
      assets: project.assets.map((asset) => ({
        id: asset.id,
        kind: asset.kind,
        duration: asset.probe.durationMs,
      })),
      firstPlay: project.firstPlay
        ? {
            asset: project.firstPlay.asset,
            trim: project.firstPlay.trim,
            audio: project.firstPlay.audio,
          }
        : null,
      menus: project.menus.map((menu) => ({
        id: menu.id,
        duration: menu.timing.durationMs,
        audio: Boolean(menu.audio),
        motion: menu.motionConfig,
      })),
      episodes: project.episodes.map((episode) => ({
        id: episode.id,
        video: episode.video,
        trimStart: episode.trimStartMs,
        trimEnd: episode.trimEndMs,
        trim: episode.trim,
        priority: episode.encodingPriority,
        videoMode: episode.videoMode,
        // Picture fixes turn off Blu-ray stream copy, which changes the plan.
        filters: episode.filters,
        chapters: episode.chapters.length,
        audio: episode.audio.map((track) => ({
          stream: track.sourceStream,
          path: track.sourcePath,
          kbps: track.ac3Kbps,
          format: track.format,
          delay: track.delayMs,
          default: track.default,
        })),
        subtitles: episode.subtitles.map((track) => ({
          stream: track.sourceStream,
          path: track.sourcePath,
          delay: track.delayMs,
          forced: track.isForced,
          default: track.isDefault,
        })),
      })),
    });
  }

  episodeForAsset(assetId: string): Episode_Serialize | null {
    return this.project?.episodes.find((episode) => episode.video === assetId) ?? null;
  }

  addAsset(
    path: string,
    probe: MediaProbe_Serialize,
    kind: MediaKind,
    previewUrl: string | null = null,
  ): string {
    if (!this.project) throw new Error(t("No hay proyecto abierto."));
    // Picking a file that is already in the library reuses it instead of
    // adding a second copy (Windows paths compare without case and with
    // either slash; a file inside the project folder is stored relative to
    // it, F-1024).
    const windows = /^[a-z]:[\\/]|^[\\/]{2}/i.test(path);
    const norm = (value: string) => {
      const slashes = value.replace(/\\/g, "/");
      return windows ? slashes.toLowerCase() : slashes;
    };
    const folder = this.projectPath ? this.projectPath.replace(/[\\/][^\\/]*$/, "") : null;
    const absolute = (asset: MediaAsset_Serialize): string | null => {
      const other = this.assetPath(asset);
      if (other === null || asset.source.kind === "external" || !folder) return other;
      return `${folder}/${other}`;
    };
    const existing = this.project.assets.find((asset) => {
      const other = absolute(asset);
      return asset.kind === kind && other !== null && norm(other) === norm(path);
    });
    if (existing) {
      existing.probe = probe;
      if (previewUrl) this.previewUrls[existing.id] = previewUrl;
      return existing.id;
    }
    const id = crypto.randomUUID();
    const asset: MediaAsset_Serialize = {
      id,
      displayName: path.split(/[\\/]/).pop() ?? path,
      source: { kind: "external", absolutePath: path },
      relativePath: null,
      sha256: "0".repeat(64),
      bytes: probe.sizeBytes ?? 0,
      kind,
      probe,
      proxy: null,
      importedAt: new Date().toISOString(),
    };
    this.project.assets = [...this.project.assets, asset];
    if (previewUrl) {
      this.previewUrls[id] = previewUrl;
    }
    return id;
  }

  async importMedia(paths: string[]): Promise<number> {
    const project = this.project;
    if (!project || paths.length === 0) return 0;
    this.busy = true;
    this.error = null;
    const failures: string[] = [];
    let imported = 0;
    for (const path of paths) {
      try {
        const probe = await unwrap(commands.mediaProbeFile(path));
        const kind = guessMediaKind(path, probe);
        let preview: string | null = null;
        if (kind === "image") {
          try {
            preview = await unwrap(commands.readImageDataUrl(path));
          } catch {
            preview = null;
          }
        }
        // Opening/creating another project while probes are in flight must not
        // append the rest of this batch to that project.
        if (this.project !== project) break;
        const assetId = this.addAsset(path, probe, kind, preview);
        imported += 1;
        if (kind === "video") {
          // Thumbnails fill in asynchronously (bounded by withThumbnailSlot);
          // the import itself only waits for the probes.
          void this.ensureVideoThumbnail(assetId);
        }
      } catch (cause) {
        // A plain sentence for people; the tool's own message goes to the log.
        const name = path.split(/[\\/]/).pop() ?? path;
        console.warn(`import ${name}: ${messageOf(cause)}`);
        failures.push(
          t("«{name}» no se puede leer: no es un vídeo, una imagen o un audio válido, o está dañado.", { name }),
        );
      }
    }
    this.busy = false;
    if (this.project !== project) return imported;
    if (failures.length > 0) {
      this.error =
        failures.length === 1
          ? failures[0]
          : t("No se pudieron importar {count} archivo(s): {detail}", { count: failures.length, detail: failures[0] });
    }
    this.touch();
    return imported;
  }

  /**
   * Builds a slideshow video from photos (+ optional music) and adds it as
   * a new episode. Resolution and frame rate follow the disc.
   */
  async createSlideshow(options: {
    images: string[];
    secondsPerImage: number;
    crossfadeSeconds: number;
    music: string | null;
    title: string;
    /** A slow zoom and pan on each photo (1.3.9). */
    motion?: SlideMotion;
  }): Promise<boolean> {
    const project = this.project;
    if (!project) return false;
    const video = project.disc.video;
    const fps =
      video.kind === "avchd"
        ? video.frameRate.num / video.frameRate.den
        : project.disc.standard === "pal"
          ? 25
          : 30000 / 1001;
    this.busy = true;
    this.error = null;
    try {
      const outcome = await unwrap(
        commands.slideshowCreate({
          images: options.images,
          secondsPerImage: options.secondsPerImage,
          crossfadeSeconds: options.crossfadeSeconds,
          music: options.music,
          widescreen: project.disc.aspect === "sixteenNine",
          fps,
          motion: options.motion ?? "none",
        }),
      );
      if (this.project !== project) return false;
      this.busy = false;
      await this.importMedia([outcome.path]);
      const asset = project.assets.find((item) => this.assetPath(item) === outcome.path);
      if (!asset) return false;
      this.nameGeneratedAsset(outcome.path, options.title);
      const episode = this.episodeForAsset(asset.id) ?? this.addEpisodeFromAsset(asset.id);
      if (episode) {
        episode.title = options.title;
        this.selectEpisode(episode.id);
        this.touch();
      }
      return Boolean(episode);
    } catch (cause) {
      this.error = messageOf(cause);
      return false;
    } finally {
      this.busy = false;
    }
  }

  /** Generated videos (slideshows, joins) live in the cache under a hash
   *  name: show the episode title in Media instead. */
  private nameGeneratedAsset(path: string, title: string): void {
    const asset = this.project?.assets.find((item) => this.assetPath(item) === path);
    if (!asset) return;
    asset.displayName = `${title.replace(/[\\/:*?"<>|]/g, "_")}.mp4`;
    this.touch();
  }

  /** Joins clips into one video and adds it as an episode with a chapter
   *  at the start of every clip. */
  async createJoin(clips: string[], title: string): Promise<boolean> {
    const project = this.project;
    if (!project) return false;
    this.busy = true;
    this.error = null;
    try {
      const outcome = await unwrap(
        commands.joinCreate({
          clips,
          widescreen: project.disc.aspect === "sixteenNine",
          fps: this.frameRate,
        }),
      );
      if (this.project !== project) return false;
      this.busy = false;
      const added = await this.addImportedTitles([
        { path: outcome.path, title, chapterStartsMs: outcome.clipStartsMs },
      ]);
      this.nameGeneratedAsset(outcome.path, title);
      return added > 0;
    } catch (cause) {
      this.error = messageOf(cause);
      return false;
    } finally {
      this.busy = false;
    }
  }

  /** Imports copied disc titles as episodes, keeping their chapters. */
  async addImportedTitles(
    titles: Array<{ path: string; title: string; chapterStartsMs: Array<number | null> }>,
  ): Promise<number> {
    const project = this.project;
    if (!project || titles.length === 0) return 0;
    await this.importMedia(titles.map((title) => title.path));
    if (this.project !== project) return 0;
    const video = project.disc.video;
    const fps =
      video.kind === "avchd"
        ? video.frameRate.num / video.frameRate.den
        : project.disc.standard === "pal"
          ? 25
          : 30000 / 1001;
    let added = 0;
    for (const imported of titles) {
      const asset = project.assets.find((item) => this.assetPath(item) === imported.path);
      if (!asset) continue;
      const episode = this.episodeForAsset(asset.id) ?? this.addEpisodeFromAsset(asset.id);
      if (!episode) continue;
      episode.title = imported.title;
      if (imported.chapterStartsMs.length > 1) {
        episode.chapters = imported.chapterStartsMs.map((ms, index) => ({
          // f64 values arrive as number | null (NaN); treat null as 0.

          id: crypto.randomUUID(),
          title: t("Capítulo {n}", { n: index + 1 }),
          atFrame: Math.round(((ms ?? 0) * fps) / 1000),
          thumbnail: null,
        }));
      }
      added += 1;
    }
    this.touch();
    return added;
  }

  async addImageAssetFromPath(path: string): Promise<string | null> {
    const project = this.project;
    if (!project) return null;
    try {
      const probe = await unwrap(commands.mediaProbeFile(path));
      const preview = await unwrap(commands.readImageDataUrl(path));
      if (this.project !== project) return null;
      const assetId = this.addAsset(path, probe, "image", preview);
      this.touch();
      return assetId;
    } catch (cause) {
      this.error = messageOf(cause);
      return null;
    }
  }

  private async withThumbnailSlot<T>(task: () => Promise<T>): Promise<T> {
    if (this.thumbnailSlots >= THUMBNAIL_CONCURRENCY) {
      // The releasing job hands its slot over directly.
      await new Promise<void>((resolve) => this.thumbnailWaiters.push(resolve));
    } else {
      this.thumbnailSlots += 1;
    }
    try {
      return await task();
    } finally {
      const next = this.thumbnailWaiters.shift();
      if (next) next();
      else this.thumbnailSlots -= 1;
    }
  }

  /** Marks the assets whose file is missing; returns how many. */
  async checkMissingAssets(): Promise<number> {
    const project = this.project;
    if (!project) {
      this.missingAssetIds = [];
      return 0;
    }
    const assets = project.assets.filter(
      (asset) => !isPlaceholderAsset(asset) && this.assetPath(asset) !== null,
    );
    try {
      const missing = await unwrap(
        commands.mediaMissing(assets.map((asset) => this.assetPath(asset) ?? "")),
      );
      if (this.project !== project) return 0;
      this.missingAssetIds = assets.filter((_, index) => missing[index]).map((asset) => asset.id);
    } catch {
      this.missingAssetIds = [];
    }
    return this.missingAssetIds.length;
  }

  isAssetMissing(assetId: string): boolean {
    return this.missingAssetIds.includes(assetId);
  }

  /**
   * Points a missing asset at its new location (same id, so episodes,
   * buttons and menus keep working). Other missing files with the same name
   * in the new folder are relinked too, as when a whole folder moved.
   * Returns how many assets were relinked.
   */
  async relinkAsset(assetId: string, newPath: string): Promise<number> {
    const project = this.project;
    const asset = this.assetFor(assetId);
    if (!project || !asset) return 0;
    const probe = await unwrap(commands.mediaProbeFile(newPath));
    if (this.project !== project) return 0;
    const relink = (target: MediaAsset_Serialize, path: string, targetProbe: MediaProbe_Serialize) => {
      target.source = { kind: "external", absolutePath: path };
      target.relativePath = null;
      target.displayName = path.split(/[\\/]/).pop() ?? path;
      target.probe = targetProbe;
      target.bytes = targetProbe.sizeBytes ?? target.bytes;
      delete this.previewUrls[target.id];
    };
    relink(asset, newPath, probe);
    let count = 1;
    const folder = newPath.slice(0, Math.max(newPath.lastIndexOf("/"), newPath.lastIndexOf("\\")) + 1);
    const others = project.assets.filter(
      (other) => other.id !== assetId && this.missingAssetIds.includes(other.id),
    );
    if (folder && others.length > 0) {
      const candidates = others.map((other) => {
        const name = (this.assetPath(other) ?? other.displayName).split(/[\/]/).pop() ?? "";
        return folder + name;
      });
      const absent = await unwrap(commands.mediaMissing(candidates)).catch(() => candidates.map(() => true));
      for (let index = 0; index < others.length; index += 1) {
        if (absent[index]) continue;
        try {
          const otherProbe = await unwrap(commands.mediaProbeFile(candidates[index]));
          relink(others[index], candidates[index], otherProbe);
          count += 1;
        } catch {
          // Same name but unreadable: leave it marked as missing.
        }
      }
    }
    project.assets = [...project.assets];
    this.touch();
    const stillMissing = await this.checkMissingAssets();
    if (stillMissing === 0) this.error = null;
    for (const item of project.assets) {
      if (item.kind === "video" && !this.missingAssetIds.includes(item.id)) {
        void this.ensureVideoThumbnail(item.id);
      }
    }
    return count;
  }

  /** Changes some of an episode's picture fixes (rotate, crop, colour…). */
  updateEpisodeFilters(episodeId: string, patch: Partial<VideoFilters_Serialize>): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    episode.filters = { ...(episode.filters ?? defaultVideoFilters()), ...patch };
    this.touch();
  }

  /**
   * «Cinta VHS / cámara vieja» (1.3.9), as `Episode::apply_tape_preset` in
   * Rust: interlacing kept, light noise reduction, the head-switching noise
   * at the bottom cropped and high priority. Settings that already exist,
   * chosen together; not measured to improve the picture.
   */
  applyTapePreset(episodeId: string): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    const filters = episode.filters ?? defaultVideoFilters();
    const crop = filters.crop ?? { left: 0, top: 0, right: 0, bottom: 0 };
    episode.filters = {
      ...filters,
      deinterlace: "auto",
      denoise: "light",
      crop: { ...crop, bottom: Math.max(crop.bottom, TAPE_HEAD_SWITCH_LINES) },
    };
    // A fixed rate stays: it is the user's own choice (F-971).
    episode.encodingPriority = "high";
    this.plan = null;
    this.touch();
  }

  async ensureVideoThumbnail(assetId: string, timestampMs?: number): Promise<void> {
    if (this.previewUrls[assetId]) return;
    const existing = this.thumbnailJobs.get(assetId);
    if (existing) return existing;
    const asset = this.assetFor(assetId);
    if (!asset || asset.kind !== "video") return;
    const path = this.assetPath(asset);
    if (!path) return;
    const job = (async () => {
      try {
        const duration = asset.probe.durationMs ?? 0;
        const target =
          timestampMs ?? (duration > 0 ? Math.min(duration * 0.1, 10_000) : 1_000);
        const framePath = await this.withThumbnailSlot(async () =>
          // Skip jobs that were queued for a project that is no longer open.
          this.assetFor(assetId)
            ? unwrap(commands.mediaExtractFrame(path, Math.max(0, Math.round(target)), null))
            : null,
        );
        if (!framePath) return;
        const dataUrl = await unwrap(commands.readImageDataUrl(framePath));
        // The project may have been closed or replaced while ffmpeg ran.
        if (!this.assetFor(assetId)) return;
        this.previewUrls[assetId] = dataUrl;
        this.framePaths[assetId] = framePath;
      } catch {
        // La miniatura es opcional: un fallo no debe bloquear la importación.
      } finally {
        this.thumbnailJobs.delete(assetId);
      }
    })();
    this.thumbnailJobs.set(assetId, job);
    return job;
  }

  /**
   * Scene buttons show the frame at their chapter, not the poster: load
   * those frames for the editor the way the export does (keyed by
   * `thumbnailKey`).
   */
  async loadFrameThumbnails(): Promise<void> {
    const project = this.project;
    if (!project) return;
    for (const menu of project.menus) {
      for (const button of menu.buttons) {
        const thumbnail = button.thumbnail;
        const at = thumbnail ? thumbnailTimeMs(thumbnail) : null;
        if (!thumbnail || at === null) continue;
        const key = thumbnailKey(thumbnail);
        if (this.previewUrls[key]) continue;
        const asset = this.assetFor(thumbnail.asset);
        const path = asset && asset.kind === "video" ? this.assetPath(asset) : null;
        if (!path) continue;
        try {
          const frame = await unwrap(commands.mediaExtractFrame(path, at, null));
          const dataUrl = await unwrap(commands.readImageDataUrl(frame));
          if (this.project !== project) return;
          this.previewUrls[key] = dataUrl;
        } catch {
          // The poster frame stays as the fallback.
        }
      }
    }
  }

  async hydrateProjectPreviews(): Promise<void> {
    const project = this.project;
    if (!project) return;
    void this.loadFrameThumbnails();
    for (const asset of project.assets) {
      // The empty starting background has no file: never read it (F-847).
      if (asset.kind === "image" && !isPlaceholderAsset(asset)) {
        const path = this.assetPath(asset);
        if (!path || this.previewUrls[asset.id]) continue;
        try {
          const dataUrl = await unwrap(commands.readImageDataUrl(path));
          if (this.project !== project) return;
          this.previewUrls[asset.id] = dataUrl;
        } catch {
          // Ignorar assets movidos o inaccesibles.
        }
      }
    }
    for (const episode of project.episodes) {
      if (!episode.thumbnailPath || this.previewUrls[episode.video]) continue;
      try {
        const dataUrl = await unwrap(commands.readImageDataUrl(episode.thumbnailPath));
        if (this.project !== project) return;
        this.previewUrls[episode.video] = dataUrl;
        this.framePaths[episode.video] = episode.thumbnailPath;
      } catch {
        // La miniatura se regenerará bajo demanda.
      }
    }
    if (this.project !== project) return;
    for (const asset of project.assets) {
      if (asset.kind === "video" && !this.previewUrls[asset.id]) {
        void this.ensureVideoThumbnail(asset.id);
      }
    }
  }

  /** Copies the subtitle and audio tracks of one episode to another
   *  (same video): files and streams alike, styles included. */
  copyEpisodeTracks(fromId: string, toId: string): void {
    const from = this.project?.episodes.find((item) => item.id === fromId);
    const to = this.project?.episodes.find((item) => item.id === toId);
    if (!from || !to) return;
    to.subtitles = from.subtitles.map((track) => ({ ...track, style: { ...track.style } }));
    to.audio = from.audio.map((track) => ({ ...track }));
    this.touch();
  }

  addEpisodeFromAsset(assetId: string): Episode_Serialize | null {
    const project = this.project;
    const asset = project?.assets.find((item) => item.id === assetId);
    if (!project || !asset || asset.kind !== "video") return null;
    const number =
      project.episodes.reduce((highest, episode) => Math.max(highest, episode.number), 0) + 1;
    const title = asset.displayName.replace(/\.[^.]+$/, "") || t("Episodio {number}", { number });
    const sourceChapters = asset.probe.chapters ?? [];
    const importedChapters = sourceChapters
      .map((chapter, index) => ({
        id: crypto.randomUUID(),
        title: chapter.title.trim() || t("Capítulo {number}", { number: index + 1 }),
        atFrame: Math.max(0, Math.round((chapter.startMs / 1000) * this.frameRate)),
        thumbnail: null,
      }))
      .filter((chapter, index, all) =>
        chapter.atFrame >= 0 &&
        all.findIndex((candidate) => Math.abs(candidate.atFrame - chapter.atFrame) < 1) === index,
      );
    const episode: Episode_Serialize = {
      id: crypto.randomUUID(),
      number,
      title,
      video: assetId,
      trim: null,
      trimStartMs: null,
      trimEndMs: null,
      scaleMode: "contain",
      thumbnailTimeMs: null,
      thumbnailPath: this.framePaths[assetId] ?? null,
      chapters: [
        {
          id: crypto.randomUUID(),
          title: t("Inicio"),
          atFrame: 0,
          thumbnail: null,
        },
        ...importedChapters.filter((chapter) => chapter.atFrame > 0),
      ].sort((a, b) => a.atFrame - b.atFrame),
      audio: asset.probe.audio.map((stream, index) => ({
        sourceStream: stream.index,
        sourcePath: null,
        language: stream.language ?? "und",
        label: stream.title?.trim() ||
          (stream.commentary
            ? t("Comentario {number}", { number: index + 1 })
            : t("Pista {number}", { number: index + 1 })),
        gainDb: 0,
        // 384 kb/s for 5.1 (owner, 2026-11-28), as `import.rs`.
        ac3Kbps: stream.channels >= 6 ? 384 : 192,
        delayMs: 0,
        format: stream.channels >= 6 ? "ac3Surround51" : "ac3Stereo",
        // The default audio is always the first track (the disc plays it first);
        // the source flags only decide the subtitle default.
        default: index === 0,
        commentary: stream.commentary,
        mastering: { loudness: this.evenVolume ? { ...EVEN_VOLUME } : null, channelMode: "source", codec: null, passthrough: false },
      })),
      subtitles: (asset.probe.subtitleTracks ?? []).map((stream, index, streams) => ({
        sourceStream: stream.index,
        sourcePath: null,
        language: stream.language ?? "und",
        label: stream.title?.trim() || t("Subtítulo {number}", { number: index + 1 }),
        delayMs: 0,
        isForced: stream.forced,
        // Off at the start even when the file marks one as default: on a
        // Spanish film with Spanish audio that showed subtitles nobody asked
        // for (F-474). Forced tracks still show (isForced).
        isDefault: false,
        bitmap: stream.bitmap,
        burnIn: false,
        style: defaultSubtitleStyle(),
      })),
      encodingPriority: "medium",
      // A series goes on to the next episode (1.3); the Inspector changes it.
      postAction: "nextEpisode",
      encodeOverride: null,
      videoMode: "auto",
      filters: defaultVideoFilters(),
    };
    project.episodes = [...project.episodes, episode];
    this.selectedEpisodeId = episode.id;
    this.syncPlayAll();
    // A menu the user has not designed yet (no template, only episode
    // buttons) gets one button per episode, so every video can be chosen on
    // the disc. A full menu is left alone; validation then warns about it.
    const menu = this.activeMenu;
    if (
      menu &&
      !menu.template &&
      menu.buttons.every((button) => button.action.kind === "playEpisode")
    ) {
      const previousError = this.error;
      // A full menu is laid out again instead; either way the "no free
      // space" message of the first attempt is not the user's business.
      if (!this.addButton("thumbnailCard")) {
        this.regridEpisodeCards(menu, episode);
        this.error = previousError;
      }
    }
    this.touch();
    return episode;
  }

  /**
   * The automatic menu is full: lay every episode card out again on a grid
   * with smaller cards, centred, and add the new episode's card (QA 1.2.4:
   * the fifth imported video got no button). Gives up below a readable card
   * size; validation then warns and a multi-page template fits the rest.
   */
  private regridEpisodeCards(menu: Menu_Serialize, episode: Episode_Serialize): boolean {
    const scale = menuScale(menu);
    const count = menu.buttons.length + 1;
    const gap = Math.round(16 * scale);
    // Inside the 10 % title-safe area: the cards carry the episode names.
    const marginX = Math.round(menu.canvas.width * 0.1);
    const marginY = Math.round(menu.canvas.height * 0.1);
    const usableW = menu.canvas.width - marginX * 2;
    const usableH = menu.canvas.height - marginY * 2;
    const minWidth = Math.round(120 * scale);
    let best: { columns: number; rows: number; w: number; h: number } | null = null;
    for (let columns = 1; columns <= count; columns += 1) {
      const rows = Math.ceil(count / columns);
      const byWidth = (usableW - gap * (columns - 1)) / columns;
      const byHeight = ((usableH - gap * (rows - 1)) / rows) * (240 / 150);
      const w = Math.floor(Math.min(byWidth, byHeight, 240 * scale) / 2) * 2;
      if (w < minWidth) continue;
      if (!best || w > best.w) best = { columns, rows, w, h: Math.floor((w * 150) / 240 / 2) * 2 };
    }
    if (!best) return false;
    const { columns, rows, w, h } = best;
    const top = Math.round((menu.canvas.height - (rows * h + (rows - 1) * gap)) / 2 / 2) * 2;
    // Every row is centred, the last (shorter) one too.
    const slot = (index: number) => {
      const row = Math.floor(index / columns);
      const inRow = Math.min(columns, count - row * columns);
      const left = Math.round((menu.canvas.width - (inRow * w + (inRow - 1) * gap)) / 2 / 2) * 2;
      return { x: left + (index % columns) * (w + gap), y: top + row * (h + gap), w, h };
    };
    // The name shrinks with the card, so long titles stay apart (QA 1.2.4:
    // three "Big Buck Bunny…" cards on an 11-video menu).
    const fontSize = Math.max(12, Math.round((22 * scale * w) / (240 * scale)));
    const numberOf = (button: MenuButton_Serialize) => {
      const action = button.action;
      const target = action.kind === "playEpisode" ? this.episodes.find((item) => item.id === action.episode) : null;
      return target?.number ?? Number.MAX_SAFE_INTEGER;
    };
    const ordered = [...menu.buttons].sort((a, b) => numberOf(a) - numberOf(b));
    ordered.forEach((button, index) => {
      button.rect = { ...button.rect, ...slot(index) };
      button.fontSize = Math.min(button.fontSize, fontSize);
    });
    const button = this.makeButton(
      slot(ordered.length),
      "thumbnailCard",
      { kind: "playEpisode", episode: episode.id },
      episode.title,
      episode,
      scale,
    );
    button.fontSize = Math.min(button.fontSize, fontSize);
    menu.buttons = [...menu.buttons, button];
    this.selectedButtonId = button.id;
    this.syncPlayAll();
    return true;
  }

  updateEpisode(episodeId: string, patch: Partial<Episode_Serialize>): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    const previousTitle = episode.title;
    Object.assign(episode, patch);
    if (patch.title !== undefined && patch.title !== previousTitle) {
      this.renameEpisodeButtons(episodeId, previousTitle, episode.title);
    }
    this.touch();
  }

  /**
   * Buttons that play an episode carry its title until the user types another
   * name. Renaming the episode renames those buttons (and their drawn label)
   * too; a button the user renamed by hand keeps its own text.
   */
  private renameEpisodeButtons(episodeId: string, previous: string, next: string): void {
    if (!this.project || !next.trim()) return;
    for (const menu of this.project.menus) {
      for (const button of menu.buttons) {
        if (button.action.kind !== "playEpisode" || button.action.episode !== episodeId) continue;
        if (button.name === previous) button.name = next;
        if (button.label && button.label.text === previous) button.label.text = next;
      }
    }
  }

  setEpisodeTrimStart(episodeId: string, ms: number | null): boolean {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return false;
    const duration = this.episodeSourceDuration(episode);
    const start = ms === null ? null : Math.max(0, Math.min(duration, Math.round(ms)));
    if (start !== null && episode.trimEndMs !== null && start >= episode.trimEndMs) {
      this.error = t("El inicio del recorte debe ser anterior al fin.");
      return false;
    }
    // The half second the end already has to keep from the start. A video
    // file is often a little longer than its pictures, so a start on its
    // last instants would leave nothing to encode.
    const end = episode.trimEndMs ?? duration;
    if (start !== null && start > 0 && start > end - 500) {
      this.error = t("El fin del recorte debe ser al menos 0,5 s posterior al inicio.");
      return false;
    }
    episode.trimStartMs = start;
    this.error = null;
    this.touch();
    return true;
  }

  setEpisodeTrimEnd(episodeId: string, ms: number | null): boolean {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return false;
    const duration = this.episodeSourceDuration(episode);
    const end = ms === null ? null : Math.max(0, Math.min(duration, Math.round(ms)));
    if (end !== null && end <= (episode.trimStartMs ?? 0) + 500) {
      this.error = t("El fin del recorte debe ser al menos 0,5 s posterior al inicio.");
      return false;
    }
    episode.trimEndMs = end;
    this.error = null;
    this.touch();
    return true;
  }

  resetEpisodeTrim(episodeId: string): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    episode.trimStartMs = null;
    episode.trimEndMs = null;
    this.error = null;
    this.touch();
  }

  setEpisodeScaleMode(episodeId: string, mode: VideoScaleMode): void {
    this.updateEpisode(episodeId, { scaleMode: mode });
  }

  setEpisodeThumbnail(episodeId: string, framePath: string, previewUrl: string): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    episode.thumbnailPath = framePath;
    this.previewUrls[episode.video] = previewUrl;
    this.framePaths[episode.video] = framePath;
    // Every menu (template pages included) showing this episode gets the frame.
    for (const menu of this.project?.menus ?? []) {
      for (const button of menu.buttons) {
        if (button.action.kind === "playEpisode" && button.action.episode === episode.id) {
          button.thumbnail = this.episodeThumbnailSpec(episode);
          if (button.styleKind === "textOnly" || button.styleKind === "hotspot") {
            button.styleKind = "thumbnailCard";
          }
        }
      }
    }
    this.touch();
  }

  private episodeThumbnailSpec(episode: Episode_Serialize): NonNullable<MenuButton_Serialize["thumbnail"]> {
    const fps = this.frameRate;
    const rate =
      Math.abs(fps - 25) < 0.01
        ? { num: 25, den: 1 }
        : Math.abs(fps - 24000 / 1001) < 0.01
          ? { num: 24_000, den: 1_001 }
          : { num: 30_000, den: 1_001 };
    const timeMs = episode.thumbnailTimeMs ?? 0;
    return {
      asset: episode.video,
      inFrame: Math.max(0, Math.round((timeMs / 1000) * (rate.num / rate.den))),
      durationFrames: 0,
      fps: rate,
    };
  }

  /** One-click thumbnail: the episode's chosen frame (or its first frame). */
  useEpisodeThumbnail(buttonId: string, episodeId: string): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    const button = this.activeMenu?.buttons.find((item) => item.id === buttonId);
    if (!episode || !button) return;
    button.thumbnail = this.episodeThumbnailSpec(episode);
    if (button.styleKind === "textOnly" || button.styleKind === "hotspot") {
      button.styleKind = "thumbnailCard";
    }
    void this.ensureVideoThumbnail(episode.video, episode.thumbnailTimeMs ?? undefined);
    this.touch();
  }

  setEpisodeAudio(episodeId: string, sourceStream: number): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    const chosen = episode.audio.find((audio) => audio.sourceStream === sourceStream);
    if (!chosen) return;
    episode.audio = [chosen, ...episode.audio.filter((audio) => audio !== chosen)].map(
      (audio, index) => ({ ...audio, default: index === 0 }),
    );
    this.touch();
  }

  setEpisodePriority(episodeId: string, priority: EncodingPriority): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    episode.encodingPriority = priority;
    // A priority puts the episode back in the shared budget.
    episode.encodeOverride = null;
    this.plan = null;
    this.touch();
  }

  /**
   * A fixed video rate for one episode (kb/s), out of the shared budget; the
   * other episodes share what is left. `null` puts it back in the budget.
   * The plan lowers a rate above the disc's cap and says so.
   */
  setEpisodeFixedRate(episodeId: string, kbps: number | null): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    if (kbps === null || !Number.isFinite(kbps)) {
      episode.encodeOverride = null;
    } else {
      const videoKbps = Math.round(Math.min(FIXED_RATE_MAX_KBPS, Math.max(FIXED_RATE_MIN_KBPS, kbps)));
      episode.encodeOverride = { videoKbps, maxrateKbps: episode.encodeOverride?.maxrateKbps ?? null };
    }
    this.plan = null;
    this.touch();
  }

  addEpisodeAudioTrack(episodeId: string, sourceStream: number): boolean {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return false;
    if (episode.audio.some((audio) => audio.sourceStream === sourceStream)) return false;
    const stream = this.assetFor(episode.video)?.probe.audio.find(
      (audio) => audio.index === sourceStream,
    );
    episode.audio = [
      ...episode.audio,
      {
        sourceStream,
        sourcePath: null,
        language: stream?.language ?? "und",
        label: stream?.title?.trim() ||
          (stream?.commentary
            ? t("Comentario {number}", { number: episode.audio.length + 1 })
            : t("Pista {number}", { number: episode.audio.length + 1 })),
        gainDb: 0,
        ac3Kbps: (stream?.channels ?? 2) >= 6 ? 384 : 192,
        delayMs: 0,
        format: (stream?.channels ?? 2) >= 6 ? "ac3Surround51" : "ac3Stereo",
        default: episode.audio.length === 0,
        commentary: stream?.commentary ?? false,
        mastering: { loudness: this.evenVolume ? { ...EVEN_VOLUME } : null, channelMode: "source", codec: null, passthrough: false },
      },
    ];
    this.touch();
    return true;
  }

  updateEpisodeAudioTrack(
    episodeId: string,
    index: number,
    patch: Partial<EpisodeAudio_Serialize>,
  ): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    const current = episode?.audio[index];
    if (!episode || !current) return;
    const format: AudioFormat = patch.format ?? current.format;
    episode.audio = episode.audio.map((audio, position) => {
      if (position !== index) {
        return patch.default ? { ...audio, default: false } : audio;
      }
      return {
        ...audio,
        ...patch,
        format,
        // 5.1 needs at least 192 kbps; a stereo track switched to 5.1 takes
        // the 5.1 default (384) unless a rate is given with the switch.
        ac3Kbps:
          format === "ac3Surround51"
            ? Math.max(
                current.format !== "ac3Surround51" && patch.ac3Kbps === undefined ? 384 : 192,
                patch.ac3Kbps ?? current.ac3Kbps,
              )
            : (patch.ac3Kbps ?? current.ac3Kbps),
        delayMs: patch.delayMs ?? current.delayMs,
        gainDb: patch.gainDb ?? current.gainDb,
        default: patch.default ?? current.default,
      };
    });
    if (patch.default) this.setDefaultEpisodeAudio(episodeId, index);
    this.touch();
  }

  setDefaultEpisodeAudio(episodeId: string, index: number): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    const chosen = episode?.audio[index];
    if (!episode || !chosen) return;
    // The default track moves to the front (players start with track 1).
    // Names the app generated ("Track 2") follow their new position.
    const auto = (number: number) => t("Pista {number}", { number });
    const order = [index, ...episode.audio.map((_, position) => position).filter((p) => p !== index)];
    episode.audio = order.map((from, to) => {
      const audio = episode.audio[from];
      return {
        ...audio,
        default: from === index,
        label: audio.label === auto(from + 1) ? auto(to + 1) : audio.label,
      };
    });
    this.touch();
  }

  removeEpisodeAudioTrack(episodeId: string, index: number): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode || episode.audio.length <= index) return;
    const wasDefault = episode.audio[index].default;
    episode.audio = episode.audio.filter((_, position) => position !== index);
    if (wasDefault && episode.audio.length > 0) {
      episode.audio[0] = { ...episode.audio[0], default: true };
    }
    this.touch();
  }

  /**
   * Adds a subtitle from a file (`sourcePath`) or from one of the video's own
   * subtitle streams (`sourcePath` null, `sourceStream` = its stream index).
   * Returns false when the episode already has that file or stream (F-795:
   * the sidecar .srt came in with the video and was added again by hand).
   */
  addEpisodeSubtitleTrack(
    episodeId: string,
    sourcePath: string | null,
    language = "und",
    label?: string,
    sourceStream = 0,
    bitmap = false,
  ): boolean {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return false;
    if (sourcePath === null) {
      // Only a real subtitle stream of the video (stream 0 is usually video).
      const asset = this.assetFor(episode.video);
      if (!asset?.probe.subtitleTracks?.some((stream) => stream.index === sourceStream)) return false;
    }
    const same = (path: string | null) => (path ?? "").replace(/\\/g, "/").toLowerCase();
    const already = episode.subtitles.some((existing) =>
      sourcePath === null
        ? existing.sourcePath === null && existing.sourceStream === sourceStream
        : existing.sourcePath !== null && same(existing.sourcePath) === same(sourcePath),
    );
    if (already) return false;
    const track: SubtitleTrack_Serialize = {
      sourceStream,
      sourcePath,
      language,
      label: label ?? t("Subtítulo {number}", { number: episode.subtitles.length + 1 }),
      delayMs: 0,
      isForced: false,
      // Off at the start; the viewer turns them on (owner, 2026-11-28).
      isDefault: false,
      bitmap,
      burnIn: false,
      style: defaultSubtitleStyle(),
    };
    episode.subtitles = [...episode.subtitles, track];
    this.touch();
    return true;
  }

  updateEpisodeSubtitleTrack(
    episodeId: string,
    index: number,
    patch: Partial<SubtitleTrack_Serialize>,
  ): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode || !episode.subtitles[index]) return;
    episode.subtitles = episode.subtitles.map((track, position) => {
      if (position !== index) {
        return patch.isDefault ? { ...track, isDefault: false } : track;
      }
      return { ...track, ...patch };
    });
    this.touch();
  }

  /**
   * AVCHD and Blu-ray: draws the subtitle track at `index` into the picture
   * in every episode (or stops). A disc needs the same subtitle streams in
   * every episode, so the choice is the same for all; one track at most.
   */
  setSubtitleBurnIn(index: number, on: boolean): void {
    if (!this.project) return;
    for (const episode of this.project.episodes) {
      episode.subtitles = episode.subtitles.map((track, position) => ({
        ...track,
        burnIn: on && position === index && !track.bitmap,
      }));
    }
    this.touch();
  }

  /**
   * The look of the subtitle track at `index` (size, position…), in every
   * episode: the episodes of a disc share their subtitle tracks.
   */
  setSubtitleStyle(index: number, patch: Partial<SubtitleStyle_Serialize>): void {
    if (!this.project) return;
    for (const episode of this.project.episodes) {
      episode.subtitles = episode.subtitles.map((track, position) =>
        position === index && !track.bitmap ? { ...track, style: { ...track.style, ...patch } } : track,
      );
    }
    this.touch();
  }

  /** Makes one subtitle the default, or none (`null`: subtitles start off). */
  setDefaultEpisodeSubtitle(episodeId: string, index: number | null): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode || (index !== null && !episode.subtitles[index])) return;
    episode.subtitles = episode.subtitles.map((track, position) => ({
      ...track,
      isDefault: position === index,
    }));
    this.touch();
  }

  removeEpisodeSubtitleTrack(episodeId: string, index: number): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    // Removing the default subtitle leaves none: subtitles are optional.
    episode.subtitles = episode.subtitles.filter((_, position) => position !== index);
    this.touch();
  }

  chapterTimeMs(episode: Episode_Serialize, chapter: Chapter_Serialize): number {
    return Math.round((chapter.atFrame / this.frameRate) * 1000);
  }

  addChapterAt(episodeId: string, sourceMs: number): boolean {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return false;
    const start = episode.trimStartMs ?? 0;
    if (sourceMs < start) return false;
    const offset = sourceMs - start;
    const duration = this.episodeEffectiveDuration(episode);
    if (offset >= duration - 500) return false;
    if (episode.chapters.some((chapter) => Math.abs(this.chapterTimeMs(episode, chapter) - offset) < 1000)) {
      return false;
    }
    const atFrame = Math.round((offset / 1000) * this.frameRate);
    const chapterId = crypto.randomUUID();
    episode.chapters = [
      ...episode.chapters,
      {
        id: chapterId,
        title: t("Capítulo {number}", { number: episode.chapters.length + 1 }),
        atFrame,
        thumbnail: null,
      },
    ].sort((a, b) => a.atFrame - b.atFrame);
    // Buttons store chapter *indices*: shift those at/after the insertion point
    // so they keep targeting the same chapter.
    const inserted = episode.chapters.findIndex((chapter) => chapter.id === chapterId);
    this.shiftChapterActions(episodeId, inserted, 1);
    this.touch();
    return true;
  }

  removeChapter(episodeId: string, chapterId: string): void {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return;
    const removed = episode.chapters.findIndex((chapter) => chapter.id === chapterId);
    if (removed < 0) return;
    episode.chapters = episode.chapters.filter((chapter) => chapter.id !== chapterId);
    this.shiftChapterActions(episodeId, removed + 1, -1);
    this.clampChapterActions(episodeId, episode);
    this.touch();
  }

  private shiftChapterActions(episodeId: string, from: number, delta: number): void {
    for (const menu of this.project?.menus ?? []) {
      for (const button of menu.buttons) {
        if (
          button.action.kind === "jumpTitleChapter" &&
          button.action.episode === episodeId &&
          button.action.chapter >= from
        ) {
          button.action = {
            ...button.action,
            chapter: Math.max(0, button.action.chapter + delta),
          };
        }
      }
    }
  }

  /**
   * Chapters every 5/10 minutes or in four parts. Returns how many chapters
   * the episode has afterwards; a video shorter than the step keeps its
   * chapters (returns 0) instead of losing them.
   */
  autoChapters(episodeId: string, mode: "5min" | "10min" | "quarters"): number {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return 0;
    const duration = this.episodeEffectiveDuration(episode);
    const offsets: number[] = [0];
    if (mode === "quarters") {
      for (let index = 1; index < 4; index += 1) offsets.push((duration * index) / 4);
    } else {
      const step = (mode === "5min" ? 5 : 10) * 60_000;
      for (let offset = step; offset < duration - 500; offset += step) offsets.push(offset);
    }
    if (offsets.length < 2) return 0;
    episode.chapters = offsets.map((offset, index) => ({
      id: crypto.randomUUID(),
      title: index === 0 ? t("Inicio") : t("Capítulo {number}", { number: index + 1 }),
      atFrame: Math.round((offset / 1000) * this.frameRate),
      thumbnail: null,
    }));
    this.clampChapterActions(episodeId, episode);
    this.touch();
    return episode.chapters.length;
  }

  /**
   * Chapters at scene changes (FFmpeg scene score). The minimum gap follows
   * the length (5–30 s) and the count the disc limit (99 DVD, 999 Blu-ray).
   * Returns the number of chapters, or null when detection failed.
   */
  async sceneChapters(episodeId: string, sensitivity = 0.5): Promise<number | null> {
    const project = this.project;
    const episode = project?.episodes.find((item) => item.id === episodeId);
    const asset = episode ? this.assetFor(episode.video) : null;
    const path = asset ? this.assetPath(asset) : null;
    if (!project || !episode || !path) return null;
    const duration = this.episodeEffectiveDuration(episode);
    const minGap = Math.round(Math.min(30_000, Math.max(5_000, duration / 8)));
    const result = await commands.mediaDetectScenes(
      path,
      sensitivity,
      minGap,
      Math.round(episode.trimStartMs ?? 0),
      episode.trimEndMs === null ? null : Math.round(episode.trimEndMs),
      project.disc.mode === "dvdVideo" ? 99 : 999,
    );
    if (result.status === "error") {
      this.error = t("No se pudieron detectar las escenas: {error}", { error: result.error });
      return null;
    }
    if (this.project !== project) return null;
    // Nothing but the start: no scene was found. The chapters the episode
    // has (made by hand, or by another button) stay as they are.
    if (result.data.length <= 1) return result.data.length;
    episode.chapters = result.data.map((offset, index) => ({
      id: crypto.randomUUID(),
      title: index === 0 ? t("Inicio") : t("Capítulo {number}", { number: index + 1 }),
      atFrame: Math.round((offset / 1000) * this.frameRate),
      thumbnail: null,
    }));
    this.clampChapterActions(episodeId, episode);
    this.touch();
    return episode.chapters.length;
  }

  /**
   * Finds the intro and the credits the episodes share, by their sound
   * (1.3.9, item H). Episodes in disc order, each compared with the next;
   * those without a video file or sound are left out. Returns one row per
   * searched episode, or null (with `error`) when the search failed.
   */
  /**
   * «Intro y créditos» can search: two episodes to compare by sound, or one
   * whose file marks chapters (nightly.4).
   */
  get canSearchRepeats(): boolean {
    const episodes = this.project?.episodes ?? [];
    return (
      episodes.length >= 2 ||
      episodes.some((episode) => (this.assetFor(episode.video)?.probe.chapters?.length ?? 0) >= 2)
    );
  }

  async detectRepeats(): Promise<RepeatRow[] | null> {
    const project = this.project;
    if (!project) return null;
    const searched: Array<{ episode: Episode_Serialize; input: RepeatSearch }> = [];
    for (const episode of [...project.episodes].sort((a, b) => a.number - b.number)) {
      const asset = this.assetFor(episode.video);
      const path = asset ? this.assetPath(asset) : null;
      const duration = asset?.probe.durationMs ?? 0;
      if (!asset || !path || duration <= 0 || asset.probe.audio.length === 0) continue;
      const stream = episode.audio[0]?.sourceStream;
      const audioIndex = Math.max(0, asset.probe.audio.findIndex((item) => item.index === stream));
      searched.push({ episode, input: { path, audioIndex, durationMs: Math.round(duration), chapters: asset.probe.chapters ?? [] } });
    }
    // One episode is enough when its file marks the opening and the ending.
    const withMarks = searched.some((item) => (item.input.chapters?.length ?? 0) >= 2);
    if (searched.length === 0 || (searched.length < 2 && !withMarks)) {
      this.error = t("Hacen falta dos episodios de la misma serie con sonido (la intro se reconoce porque se repite), o un vídeo con capítulos que marquen la apertura y el cierre.");
      return null;
    }
    const result = await commands.mediaDetectRepeats(searched.map((item) => item.input));
    if (result.status === "error") {
      this.error = t("No se pudo comparar el sonido: {error}", { error: result.error });
      return null;
    }
    if (this.project !== project) return null;
    this.error = null;
    return searched.map(({ episode }, index) => {
      const found = result.data[index];
      return {
        episodeId: episode.id,
        number: episode.number,
        title: episode.title,
        intro: found?.intro ?? null,
        credits: found?.credits ?? null,
        introLater: found?.introLater ?? null,
        creditsEarlier: found?.creditsEarlier ?? null,
        introFromMarks: found?.introFromMarks ?? false,
        creditsFromMarks: found?.creditsFromMarks ?? false,
        afterCreditsMs: found?.credits ? Math.max(0, (this.assetFor(episode.video)?.probe.durationMs ?? 0) - found.credits[1]) : 0,
      };
    });
  }

  /**
   * Cuts what was chosen in the rows of `detectRepeats`: the start after the
   * intro, the end where the credits begin. Returns how many cuts were made
   * and how many were refused (a cut that would leave too little video).
   */
  /** Whether an episode already has a trim at its start or end (F-1297). */
  episodeHasTrim(episodeId: string, side: "start" | "end"): boolean {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return false;
    return side === "start" ? (episode.trimStartMs ?? 0) > 0 : episode.trimEndMs !== null;
  }

  applyRepeats(choices: Array<{ row: RepeatRow; intro: boolean; credits: boolean }>): { cut: number; refused: number } {
    let cut = 0;
    let refused = 0;
    for (const { row, intro, credits } of choices) {
      // The end first: a new start is checked against the end.
      if (credits && row.credits) {
        if (this.setEpisodeTrimEnd(row.episodeId, row.credits[0])) cut += 1;
        else refused += 1;
      }
      if (intro && row.intro) {
        if (this.setEpisodeTrimStart(row.episodeId, row.intro[1])) cut += 1;
        else refused += 1;
      }
    }
    if (refused === 0) this.error = null;
    return { cut, refused };
  }

  /** Imports FFprobe chapters into the active trim range. */
  importMediaChapters(episodeId: string): number {
    const episode = this.project?.episodes.find((item) => item.id === episodeId);
    if (!episode) return 0;
    const asset = this.assetFor(episode.video);
    const source = asset?.probe.chapters ?? [];
    const start = episode.trimStartMs ?? 0;
    const end = episode.trimEndMs ?? this.episodeSourceDuration(episode);
    const existing = new Set(episode.chapters.map((chapter) => chapter.atFrame));
    const imported: Chapter_Serialize[] = [];
    for (const chapter of source) {
      if (chapter.startMs < start || chapter.startMs >= end) continue;
      const atFrame = Math.round(((chapter.startMs - start) / 1000) * this.frameRate);
      if (atFrame < 0 || existing.has(atFrame)) continue;
      if (imported.some((candidate) => Math.abs(candidate.atFrame - atFrame) < 1)) continue;
      imported.push({
        id: crypto.randomUUID(),
        title: chapter.title.trim() || t("Capítulo {number}", { number: imported.length + 1 }),
        atFrame,
        thumbnail: null,
      });
    }
    if (imported.length === 0) return 0;
    episode.chapters = [...episode.chapters, ...imported].sort((a, b) => a.atFrame - b.atFrame);
    if (!episode.chapters.some((chapter) => chapter.atFrame === 0)) {
      episode.chapters.unshift({
        id: crypto.randomUUID(),
        title: t("Inicio"),
        atFrame: 0,
        thumbnail: null,
      });
    }
    this.clampChapterActions(episodeId, episode);
    this.touch();
    return imported.length;
  }

  moveEpisode(episodeId: string, delta: number): void {
    const project = this.project;
    if (!project) return;
    const index = project.episodes.findIndex((episode) => episode.id === episodeId);
    const target = index + delta;
    if (index < 0 || target < 0 || target >= project.episodes.length) return;
    const [episode] = project.episodes.splice(index, 1);
    project.episodes.splice(target, 0, episode);
    project.episodes = project.episodes.map((item, position) => ({
      ...item,
      number: position + 1,
    }));
    this.syncPlayAll();
    this.touch();
  }

  removeEpisode(episodeId: string): void {
    const project = this.project;
    if (!project) return;
    project.episodes = project.episodes.filter((episode) => episode.id !== episodeId);
    project.episodes = project.episodes.map((item, position) => ({
      ...item,
      number: position + 1,
    }));
    const fallback = project.episodes[0] ?? null;
    const chapterFallback =
      project.episodes.find((episode) => episode.chapters.length > 0) ?? null;
    const pointsAtDeleted = (action: ButtonAction) =>
      (action.kind === "playEpisode" || action.kind === "jumpTitleChapter") &&
      action.episode === episodeId;
    for (const menu of project.menus) {
      // The episode's own buttons go with it (QA 1.2: a "clip" button stayed
      // and silently played episode 1). Only a menu's last button is
      // retargeted below, so no menu is left empty.
      const removed = new Set(
        menu.buttons.filter((button) => pointsAtDeleted(button.action)).map((button) => button.id),
      );
      if (removed.size > 0 && removed.size < menu.buttons.length) {
        menu.buttons = menu.buttons
          .filter((button) => !removed.has(button.id))
          .map((button) => {
            const nav = button.navOverride;
            const keep = (id: string | null) => (id !== null && removed.has(id) ? null : id);
            return { ...button, navOverride: { up: keep(nav.up), down: keep(nav.down), left: keep(nav.left), right: keep(nav.right) } };
          });
        if (this.selectedButtonId && removed.has(this.selectedButtonId)) this.selectedButtonId = null;
      }
      for (const button of menu.buttons) {
        if (
          button.action.kind === "playEpisode" &&
          button.action.episode === episodeId
        ) {
          button.action = fallback
            ? { kind: "playEpisode", episode: fallback.id }
            : { kind: "playAll" };
        } else if (
          button.action.kind === "jumpTitleChapter" &&
          button.action.episode === episodeId
        ) {
          button.action = chapterFallback
            ? { kind: "jumpTitleChapter", episode: chapterFallback.id, chapter: 0 }
            : fallback
              ? { kind: "playEpisode", episode: fallback.id }
              : { kind: "playAll" };
        }
      }
    }
    this.syncPlayAll();
    this.selectedEpisodeId = project.episodes[0]?.id ?? null;
    this.touch();
  }

  setMenuBackground(assetId: string): void {
    const menu = this.activeMenu;
    if (!menu || !assetId.trim()) return;
    menu.background = { kind: "static", asset: assetId };
    this.dropTemplateBackdrop(menu);
    this.touch();
  }

  /** A picture or video chosen as background replaces the template's own
   *  colour (`tpl:bg`); its decoration stays. */
  private dropTemplateBackdrop(menu: Menu_Serialize): void {
    if (menu.items.some((item) => item.kind === "shape" && item.id === "tpl:bg")) {
      menu.items = menu.items.filter((item) => !(item.kind === "shape" && item.id === "tpl:bg"));
    }
  }

  /// Selects a video asset as the animated menu background. Passing `null`
  /// restores a static background using the first image asset available.
  setMenuBackgroundVideo(assetId: string | null): void {
    const menu = this.activeMenu;
    if (!menu) return;
    if (assetId) {
      menu.background = {
        kind: "videoLoop",
        asset: assetId,
        inFrame: 0,
        outFrame: 0,
        loopForever: true,
        muteSource: true,
      };
      this.dropTemplateBackdrop(menu);
    } else {
      const fallback =
        this.project?.assets.find((asset) => asset.kind === "image")?.id ??
        (menu.background.kind === "static" ? menu.background.asset : null);
      if (fallback) menu.background = { kind: "static", asset: fallback };
    }
    this.touch();
  }

  setMenuTransition(assetId: string | null, durationMs = 1_500): void {
    const menu = this.activeMenu;
    if (!menu) return;
    menu.transition = assetId
      ? { asset: assetId, durationMs: Math.max(100, Math.round(durationMs)), easing: "linear" }
      : null;
    this.touch();
  }

  updateMenuTransition(patch: Partial<NonNullable<Menu_Serialize["transition"]>>): void {
    const menu = this.activeMenu;
    if (!menu?.transition) return;
    menu.transition = { ...menu.transition, ...patch };
    this.touch();
  }

  /** True when every audio track of the disc is levelled to the same loudness. */
  get evenVolume(): boolean {
    const tracks = (this.project?.episodes ?? []).flatMap((episode) => episode.audio);
    return tracks.length > 0 && tracks.every((track) => track.mastering.loudness !== null);
  }

  /**
   * Same loudness for every episode (EBU R 128 style, -16 LUFS), so the
   * viewer does not reach for the remote between videos. Levelled tracks
   * are re-encoded; turning it off restores the source levels.
   */
  setEvenVolume(enabled: boolean): void {
    const project = this.project;
    if (!project) return;
    for (const episode of project.episodes) {
      episode.audio = episode.audio.map((track) => ({
        ...track,
        mastering: {
          ...track.mastering,
          loudness: enabled ? { ...EVEN_VOLUME } : null,
          passthrough: enabled ? false : track.mastering.passthrough,
        },
      }));
    }
    this.plan = null;
    this.touch();
  }

  /**
   * Root menu: what the disc does when nobody chooses anything for the
   * menu's duration (wait, Play All or the intro). Every format since 1.3.
   */
  setMenuIdleAction(action: IdleAction): void {
    const project = this.project;
    const root = project?.menus.find((menu) => menu.id === project.rootMenu);
    if (!root) return;
    // `autoPlay` is the pre-1.3 flag; `idleAction` replaces it.
    root.timing = { ...root.timing, autoPlay: false, idleAction: action };
    this.touch();
  }

  /** The video played when the disc starts (and on idle), or none. */
  setIntro(assetId: string | null): void {
    const project = this.project;
    if (!project) return;
    project.firstPlay = assetId
      ? {
          asset: assetId,
          trim: null,
          audio: null,
          targetMenu: project.rootMenu,
          skippable: true,
          encodeOverride: null,
          atStart: true,
        }
      : null;
    this.touch();
  }

  /** Whether the intro plays when the disc starts (else only when idle). */
  setIntroAtStart(atStart: boolean): void {
    const firstPlay = this.project?.firstPlay;
    if (!firstPlay) return;
    firstPlay.atStart = atStart;
    this.touch();
  }

  setMenuAudio(assetId: string | null): void {
    const menu = this.activeMenu;
    if (!menu) return;
    menu.audio = assetId
      ? {
          asset: assetId,
          gainDb: 0,
          fadeInMs: 0,
          fadeOutMs: 0,
          loopAudio: true,
        }
      : null;
    this.touch();
  }

  setMenuAudioOption(
    key: "gainDb" | "fadeInMs" | "fadeOutMs" | "loopAudio",
    value: number | boolean,
  ): void {
    const menu = this.activeMenu;
    if (!menu?.audio) return;
    Object.assign(menu.audio, { [key]: value });
    this.touch();
  }

  setMenuScaleMode(mode: Menu_Serialize["scaleMode"]): void {
    const menu = this.activeMenu;
    if (!menu) return;
    menu.scaleMode = mode;
    this.touch();
  }

  setMenuDim(percent: number): void {
    const menu = this.activeMenu;
    if (!menu) return;
    menu.dimPercent = Math.max(0, Math.min(80, Math.round(percent)));
    this.touch();
  }

  setMenuBlur(px: number): void {
    const menu = this.activeMenu;
    if (!menu) return;
    menu.blurPx = Math.max(0, Math.min(20, Math.round(px)));
    this.touch();
  }

  setSubpictureColor(index: 0 | 1 | 2 | 3, hex: string, alpha?: number): void {
    const menu = this.activeMenu;
    if (!menu) return;
    const color = menu.subpicture.palette.colors[index];
    color.rgb = hexToRgb(hex);
    if (alpha !== undefined) color.alpha = Math.max(0, Math.min(100, Math.round(alpha)));
    this.touch();
  }

  paletteHex(index: 0 | 1 | 2 | 3): string {
    const menu = this.activeMenu;
    if (!menu) return "#ffffff";
    return rgbToHex(menu.subpicture.palette.colors[index].rgb);
  }

  private makeButton(
    rect: { x: number; y: number; w: number; h: number },
    styleKind: ButtonStyleKind,
    action: MenuButton_Serialize["action"],
    name: string,
    episode: Episode_Serialize | null = null,
    scale = 1,
  ): MenuButton_Serialize {
    return {
      id: crypto.randomUUID(),
      name,
      rect,
      z: 0,
      action,
      thumbnail:
        styleKind === "thumbnailCard" && episode
          ? {
              asset: episode.video,
              inFrame: 0,
              durationFrames: 0,
              fps: { num: 30_000, den: 1_001 },
            }
          : null,
      label: null,
      styleKind,
      fontFamily: "Inter",
      fontSize: Math.round(22 * scale),
      fontWeight: "bold",
      textColor: "#FFFFFF",
      shadowColor: "#000000",
      fillColor: "#0F172A",
      shapeMask: "rectangle",
      motionPreview: null,
      navOverride: { up: null, down: null, left: null, right: null },
      enabled: true,
      paper: false,
    };
  }

  addButton(styleKind: ButtonStyleKind = "classicFrame"): boolean {
    const menu = this.activeMenu;
    if (!menu) return false;
    const episode = this.selectedEpisode ?? this.episodes[0] ?? null;
    const action: MenuButton_Serialize["action"] = episode
      ? { kind: "playEpisode", episode: episode.id }
      : { kind: "playAll" };
    const name = freeButtonName(menu, episode?.title ?? t("Reproducir todo"));
    const scale = menuScale(menu);
    const buttonWidth = Math.round((styleKind === "thumbnailCard" ? 240 : 200) * scale);
    const buttonHeight = Math.round((styleKind === "thumbnailCard" ? 150 : 64) * scale);
    const gap = Math.round(16 * scale);
    const marginX = Math.round(menu.canvas.width * 0.08);
    const marginY = Math.round(menu.canvas.height * 0.1);
    const columns = Math.max(
      1,
      Math.floor((menu.canvas.width - marginX * 2 + gap) / (buttonWidth + gap)),
    );
    const rows = Math.max(
      1,
      Math.floor((menu.canvas.height - marginY * 2 + gap) / (buttonHeight + gap)),
    );
    // Titles and other text on the menu count as taken too, so a new button
    // never lands on top of the template title (decorative shapes and the
    // template background may sit under buttons).
    const occupied = [
      ...menu.buttons.map((existing) => existing.rect),
      ...menu.items.filter((item) => item.kind === "text").map((item) => item.rect),
    ].map((rect) => normalizeRect(rect, menu.canvas.width, menu.canvas.height));
    // The tidy grid first; if every grid place is taken (template cards sit
    // where they like), any free place inside the action-safe area, every
    // 8 px, then the same at smaller sizes (F-1396: a 3-card DVD menu was
    // refused with room to spare).
    const safe = Math.max(menu.canvas.safeMarginPx ?? 0, 0);
    const step = Math.max(8, Math.round(8 * scale));
    const even = (value: number) => Math.round(value / 2) * 2;
    const places: { x: number; y: number; w: number; h: number }[] = [];
    for (let row = 0; row < rows; row += 1) {
      for (let column = 0; column < columns; column += 1) {
        places.push({ x: marginX + column * (buttonWidth + gap), y: marginY + row * (buttonHeight + gap), w: buttonWidth, h: buttonHeight });
      }
    }
    for (const factor of [1, 0.8, 0.65]) {
      const w = even(buttonWidth * factor);
      const h = even(buttonHeight * factor);
      for (let y = safe; y + h <= menu.canvas.height - safe; y += step) {
        for (let x = safe; x + w <= menu.canvas.width - safe; x += step) {
          places.push({ x: even(x), y: even(y), w, h });
        }
      }
    }
    for (const place of places) {
      const candidate = normalizeRect(place, menu.canvas.width, menu.canvas.height);
      if (!occupied.every((existing) => hasGap(candidate, existing, 8))) continue;
      const button = this.makeButton(
        {
          x: candidate.x0,
          y: candidate.y0,
          w: candidate.x1 - candidate.x0,
          h: candidate.y1 - candidate.y0,
        },
        styleKind,
        action,
        name,
        episode,
        scale,
      );
      menu.buttons = [...menu.buttons, button];
      this.selectedButtonId = button.id;
      this.syncPlayAll();
      this.touch();
      return true;
    }
    this.error = t("No queda lugar para otro botón: achica o mueve los botones, o aplica una plantilla de varias páginas.");
    return false;
  }

  updateButton(id: string, patch: Partial<MenuButton_Serialize>): void {
    const button = this.activeMenu?.buttons.find((item) => item.id === id);
    if (!button) return;
    Object.assign(button, patch);
    this.touch();
  }

  updateButtonName(id: string, name: string): void {
    this.updateButton(id, { name });
  }

  updateButtonAction(id: string, action: MenuButton_Serialize["action"]): void {
    this.updateButton(id, { action });
    this.syncPlayAll();
  }

  updateButtonRect(
    id: string,
    rect: { x: number; y: number; w: number; h: number },
  ): boolean {
    const menu = this.activeMenu;
    if (!menu) return false;
    const button = menu.buttons.find((item) => item.id === id);
    if (!button) return false;
    const normalized = normalizeRect(rect, menu.canvas.width, menu.canvas.height);
    for (const other of menu.buttons) {
      if (other.id === id) continue;
      const otherRect = normalizeRect(other.rect, menu.canvas.width, menu.canvas.height);
      if (!hasGap(normalized, otherRect)) return false;
    }
    button.rect = {
      x: normalized.x0,
      y: normalized.y0,
      w: normalized.x1 - normalized.x0,
      h: normalized.y1 - normalized.y0,
    };
    this.touch();
    return true;
  }

  setButtonNavOverride(
    id: string,
    direction: "up" | "down" | "left" | "right",
    targetId: string | null,
  ): void {
    const button = this.activeMenu?.buttons.find((item) => item.id === id);
    if (!button) return;
    button.navOverride = { ...button.navOverride, [direction]: targetId };
    this.touch();
  }

  /**
   * Adds a new menu screen (submenu). It copies the look of the current menu,
   * gets a "Back" button and the current menu gets a button that opens it, so
   * the new screen is reachable right away.
   */
  addMenu(name?: string): Menu_Serialize | null {
    const project = this.project;
    if (!project) return null;
    const source = this.activeMenu ?? project.menus[0] ?? null;
    if (!source) {
      // The first menu of a disc without menus: «Sin menú» off.
      this.setMenuless(false);
      return project.menus[0] ?? null;
    }
    const index = project.menus.length;
    const menuName = name?.trim() || t("Menú {number}", { number: index + 1 });
    const menu: Menu_Serialize = {
      ...structuredClone($state.snapshot(source) as Menu_Serialize),
      id: crypto.randomUUID(),
      name: menuName,
      role: "submenu",
      placement: { kind: "vtsm", titleset: 1 },
      items: [],
      buttons: [],
      template: null,
      transition: null,
    };
    const scale = menuScale(menu);
    const w = Math.round(200 * scale);
    const h = Math.round(64 * scale);
    const margin = Math.round(menu.canvas.width * 0.08);
    const back = this.makeButton(
      this.evenRect(
        { x: margin, y: menu.canvas.height - Math.round(menu.canvas.height * 0.1) - h, w, h },
        menu.canvas.width,
        menu.canvas.height,
      ),
      "classicFrame",
      { kind: "gotoMenu", menu: source.id },
      t("Volver"),
      null,
      scale,
    );
    menu.buttons = [back];
    project.menus = [...project.menus, menu];
    // Link the new screen from the menu the user was editing.
    this.selectedMenuId = source.id;
    const before = source.buttons.length;
    if (this.addButton("classicFrame")) {
      const link = source.buttons[source.buttons.length - 1];
      if (source.buttons.length > before && link) {
        link.action = { kind: "gotoMenu", menu: menu.id };
        link.name = menuName;
      }
    }
    this.selectedMenuId = menu.id;
    this.selectedButtonId = back.id;
    this.studioMode = "menu";
    this.error = null;
    this.syncPlayAll();
    this.touch();
    return menu;
  }

  renameMenu(menuId: string, name: string): void {
    const menu = this.project?.menus.find((item) => item.id === menuId);
    if (!menu || !name.trim()) return;
    menu.name = name.trim();
    this.touch();
  }

  /** The menus «Sin menú» put aside, so turning it off gives them back (this session). */
  /**
   * «Sin menú» (1.3.9): the disc starts the first episode by itself and plays
   * them one after another, on DVD as on AVCHD and Blu-ray. The menus are
   * kept in the project (`hiddenMenus`, saved with it): turned off, they come
   * back, or a new main menu is made (F-1461: they were kept in memory only
   * and a saved project lost them).
   */
  setMenuless(on: boolean): void {
    const project = this.project;
    if (!project) return;
    if (on) {
      if (project.menus.length === 0) return;
      project.hiddenMenus = structuredClone($state.snapshot(project.menus) as Menu_Serialize[]);
      project.menus = [];
      this.selectedMenuId = null;
      this.selectedButtonId = null;
    } else {
      if (project.menus.length > 0) return;
      const hidden = project.hiddenMenus ?? [];
      if (hidden.some((menu) => menu.id === project.rootMenu)) {
        project.menus = hidden;
      } else {
        this.createRootMenu(project);
      }
      project.hiddenMenus = [];
      this.selectedMenuId = project.rootMenu;
      this.selectedButtonId = this.activeMenu?.buttons[0]?.id ?? null;
    }
    this.plan = null;
    this.syncPlayAll();
    this.touch();
  }

  /** Removes a non-root menu; buttons that opened it go back to the root. */
  removeMenu(menuId: string): boolean {
    const project = this.project;
    if (!project || menuId === project.rootMenu) return false;
    if (!project.menus.some((menu) => menu.id === menuId)) return false;
    project.menus = project.menus.filter((menu) => menu.id !== menuId);
    for (const menu of project.menus) {
      for (const button of menu.buttons) {
        if (button.action.kind === "gotoMenu" && button.action.menu === menuId) {
          button.action = { kind: "gotoMenu", menu: project.rootMenu };
        }
      }
    }
    if (this.selectedMenuId === menuId) {
      this.selectedMenuId = project.rootMenu;
      this.selectedButtonId = this.activeMenu?.buttons[0]?.id ?? null;
    }
    this.syncPlayAll();
    this.touch();
    return true;
  }

  /**
   * Layout tools: centre the selected button, or align / distribute every
   * button of the menu. Rejected (with a message) when buttons would touch,
   * because DVD/HDMV highlights need 4 px between buttons.
   */
  arrangeButtons(
    mode: "centerH" | "centerV" | "alignTop" | "alignMiddle" | "distributeH" | "distributeV",
  ): boolean {
    const menu = this.activeMenu;
    if (!menu) return false;
    const rects = new Map(
      menu.buttons.map((button) => [
        button.id,
        { x: button.rect.x ?? 0, y: button.rect.y ?? 0, w: button.rect.w ?? 0, h: button.rect.h ?? 0 },
      ]),
    );
    const even = (value: number) => Math.max(0, Math.round(value / 2) * 2);
    const selected = this.selectedButtonId ? rects.get(this.selectedButtonId) : undefined;
    if (mode === "centerH" || mode === "centerV") {
      if (!selected) return false;
      if (mode === "centerH") selected.x = even((menu.canvas.width - selected.w) / 2);
      else selected.y = even((menu.canvas.height - selected.h) / 2);
    } else {
      const list = [...rects.values()];
      if (list.length < 2) return false;
      if (mode === "alignTop") {
        const top = Math.min(...list.map((rect) => rect.y));
        for (const rect of list) rect.y = even(top);
      } else if (mode === "alignMiddle") {
        const middle = list.reduce((sum, rect) => sum + rect.y + rect.h / 2, 0) / list.length;
        for (const rect of list) rect.y = even(middle - rect.h / 2);
      } else {
        const horizontal = mode === "distributeH";
        const sorted = [...list].sort((a, b) => (horizontal ? a.x - b.x : a.y - b.y));
        const first = sorted[0];
        const last = sorted[sorted.length - 1];
        const span = horizontal ? last.x + last.w - first.x : last.y + last.h - first.y;
        const used = sorted.reduce((sum, rect) => sum + (horizontal ? rect.w : rect.h), 0);
        const gap = (span - used) / (sorted.length - 1);
        let cursor = horizontal ? first.x : first.y;
        for (const rect of sorted) {
          if (horizontal) rect.x = even(cursor);
          else rect.y = even(cursor);
          cursor += (horizontal ? rect.w : rect.h) + gap;
        }
      }
    }
    // Validate: inside the canvas and 4 px apart.
    const all = [...rects.values()];
    const inside = all.every(
      (rect) => rect.x + rect.w <= menu.canvas.width && rect.y + rect.h <= menu.canvas.height,
    );
    const apart = all.every((a, index) =>
      all.slice(index + 1).every(
        (b) => a.x + a.w + 4 <= b.x || b.x + b.w + 4 <= a.x || a.y + a.h + 4 <= b.y || b.y + b.h + 4 <= a.y,
      ),
    );
    if (!inside || !apart) {
      this.error = t("No se puede: los botones quedarían pegados o fuera del menú. Sepáralos un poco antes.");
      return false;
    }
    for (const button of menu.buttons) {
      const rect = rects.get(button.id);
      if (rect) button.rect = { ...button.rect, ...rect };
    }
    this.touch();
    return true;
  }

  /** Moves the selected button in front of / behind the others. */
  restackSelectedButton(direction: "front" | "back"): void {
    const menu = this.activeMenu;
    const button = menu?.buttons.find((item) => item.id === this.selectedButtonId);
    if (!menu || !button) return;
    const levels = menu.buttons.map((item) => item.z);
    button.z = direction === "front" ? Math.max(...levels) + 1 : Math.min(...levels) - 1;
    this.touch();
  }

  /** Copies the selected button next to it (new id, same action). */
  duplicateSelectedButton(): boolean {
    const menu = this.activeMenu;
    const source = menu?.buttons.find((button) => button.id === this.selectedButtonId);
    if (!menu || !source) return false;
    const copy = JSON.parse(JSON.stringify(source)) as typeof source;
    copy.id = crypto.randomUUID();
    // A copy of a copy is numbered («X (copia) 2»), not stacked (F-1444).
    const copyMark = ` (${t("copia")})`;
    const at = source.name.lastIndexOf(copyMark);
    const base = at >= 0 && /^( \d+)?$/.test(source.name.slice(at + copyMark.length)) ? source.name.slice(0, at) : source.name;
    copy.name = freeButtonName(menu, `${base}${copyMark}`);
    // The copy goes to the free place nearest to the original that keeps the
    // 4 px gap to every button (QA ui-137h: a fixed 16 px offset overlapped).
    const width = menu.canvas.width;
    const height = menu.canvas.height;
    const from = normalizeRect(source.rect, width, height);
    const w = from.x1 - from.x0;
    const h = from.y1 - from.y0;
    // Buttons and the texts of the menu (the title) are taken, as for
    // «Añadir botón»; the copy stays inside the action-safe area (F-1426: a
    // copy landed on the template title).
    const others = [
      ...menu.buttons.map((button) => button.rect),
      ...menu.items.filter((item) => item.kind === "text").map((item) => item.rect),
    ].map((rect) => normalizeRect(rect, width, height));
    const safe = even(Math.max(menu.canvas.safeMarginPx ?? 0, 0));
    const step = Math.max(2, even(8 * menuScale(menu)));
    // The menu's own spacing first (the gap a new button gets), then the
    // 4 px minimum when nothing else fits.
    const find = (gap: number) => {
      let found: { x: number; y: number; distance: number } | null = null;
      for (let y = safe; y + h <= height - safe; y += step) {
        for (let x = safe; x + w <= width - safe; x += step) {
          const candidate = { x0: x, y0: y, x1: x + w, y1: y + h };
          if (!others.every((other) => hasGap(candidate, other, gap))) continue;
          const distance = Math.hypot(x - from.x0, y - from.y0);
          if (!found || distance < found.distance) found = { x, y, distance };
        }
      }
      return found;
    };
    const best = find(Math.max(4, Math.round(16 * menuScale(menu)))) ?? find(4);
    if (!best) {
      this.error = t("No queda lugar para otro botón: achica o mueve los botones, o aplica una plantilla de varias páginas.");
      return false;
    }
    copy.rect = { x: best.x, y: best.y, w, h };
    copy.navOverride = { up: null, down: null, left: null, right: null };
    menu.buttons = [...menu.buttons, copy];
    this.selectedButtonId = copy.id;
    this.syncPlayAll();
    this.touch();
    return true;
  }

  deleteSelectedButton(): void {
    const menu = this.activeMenu;
    if (!menu || !this.selectedButtonId) return;
    const removed = this.selectedButtonId;
    menu.buttons = menu.buttons.filter((button) => button.id !== removed);
    // Overrides that targeted the deleted button would survive as dangling IDs;
    // Rust reports E_NAV_OVERRIDE_INVALID and the render aborts.
    for (const button of menu.buttons) {
      const nav = button.navOverride;
      if (nav.up === removed || nav.down === removed || nav.left === removed || nav.right === removed) {
        button.navOverride = {
          up: nav.up === removed ? null : nav.up,
          down: nav.down === removed ? null : nav.down,
          left: nav.left === removed ? null : nav.left,
          right: nav.right === removed ? null : nav.right,
        };
      }
    }
    this.selectedButtonId = menu.buttons[0]?.id ?? null;
    this.syncPlayAll();
    this.touch();
  }

  applyLayout(kind: LayoutKind): boolean {
    const menu = this.activeMenu;
    if (!menu) return false;
    if (kind === "clear") {
      menu.buttons = [];
      this.selectedButtonId = null;
      this.touch();
      return true;
    }
    const episodes = this.episodes;
    if (episodes.length === 0) {
      this.error = t("Importa y añade al menos un episodio antes de autogenerar el menú.");
      return false;
    }
    // Pages that only this menu's old buttons reached (a template's other
    // pages) go with them (QA ui-137h: they stayed, unreachable).
    const reachedBefore = this.reachableMenus();
    const width = menu.canvas.width;
    const height = menu.canvas.height;
    const marginX = even(width * 0.06);
    const marginY = even(height * 0.08);
    const gap = even(Math.max(16, width * 0.025));
    const buttons: MenuButton_Serialize[] = [];

    if (kind === "grid2" || kind === "grid3") {
      const columns = kind === "grid2" ? 2 : Math.min(3, episodes.length);
      const rows = Math.ceil(episodes.length / columns);
      const cellWidth = Math.floor((width - marginX * 2 - gap * (columns - 1)) / columns);
      const cellHeight = Math.floor((height - marginY * 2 - gap * (rows - 1)) / rows);
      episodes.forEach((episode, index) => {
        const column = index % columns;
        const row = Math.floor(index / columns);
        const rect = {
          x: marginX + column * (cellWidth + gap),
          y: marginY + row * (cellHeight + gap),
          w: cellWidth,
          h: cellHeight,
        };
        buttons.push(
          this.makeButton(
            this.evenRect(rect, width, height),
            "thumbnailCard",
            { kind: "playEpisode", episode: episode.id },
            episode.title,
            episode,
          ),
        );
      });
    } else if (kind === "list") {
      const columns = episodes.length > 6 ? 2 : 1;
      const rows = Math.ceil(episodes.length / columns);
      const cardWidth = Math.floor(
        (width - marginX * 2 - gap * (columns - 1)) / columns,
      );
      const cardHeight = Math.floor((height - marginY * 2 - gap * (rows - 1)) / rows);
      episodes.forEach((episode, index) => {
        const column = Math.floor(index / rows);
        const row = index % rows;
        const rect = {
          x: marginX + column * (cardWidth + gap),
          y: marginY + row * (cardHeight + gap),
          w: cardWidth,
          h: cardHeight,
        };
        buttons.push(
          this.makeButton(
            this.evenRect(rect, width, height),
            "thumbnailCard",
            { kind: "playEpisode", episode: episode.id },
            episode.title,
            episode,
          ),
        );
      });
    } else {
      const playWidth = even(Math.min(width * 0.42, 360));
      const playHeight = even(Math.min(height * 0.18, 92));
      buttons.push(
        this.makeButton(
          this.evenRect(
            {
              x: (width - playWidth) / 2,
              y: marginY,
              w: playWidth,
              h: playHeight,
            },
            width,
            height,
          ),
          "playBadge",
          { kind: "playAll" },
          t("Reproducir todo"),
        ),
      );
      const top = marginY + playHeight + gap;
      const columns = Math.min(2, episodes.length);
      const rows = Math.ceil(episodes.length / columns);
      const cellWidth = Math.floor((width - marginX * 2 - gap * (columns - 1)) / columns);
      const cellHeight = Math.floor((height - top - marginY - gap * (rows - 1)) / rows);
      episodes.forEach((episode, index) => {
        const column = index % columns;
        const row = Math.floor(index / columns);
        buttons.push(
          this.makeButton(
            this.evenRect(
              {
                x: marginX + column * (cellWidth + gap),
                y: top + row * (cellHeight + gap),
                w: cellWidth,
                h: cellHeight,
              },
              width,
              height,
            ),
            "textOnly",
            { kind: "playEpisode", episode: episode.id },
            episode.title,
          ),
        );
      });
    }
    menu.buttons = buttons;
    if (this.dropMenusNoLongerReached(reachedBefore)) {
      // The template's page mark ("Title · 1/2") no longer holds with one page.
      for (const item of menu.items) {
        if (item.kind === "text" && item.id === "tpl:title") item.text = item.text.replace(/ · \d+\/\d+$/, "");
      }
    }
    this.selectedButtonId = buttons[0]?.id ?? null;
    this.error = null;
    this.syncPlayAll();
    this.touch();
    for (const episode of episodes) {
      void this.ensureVideoThumbnail(episode.video);
    }
    return true;
  }

  /** The menus the viewer can reach from the root menu through the buttons. */
  private reachableMenus(): Set<string> {
    const project = this.project;
    const reached = new Set<string>();
    if (!project) return reached;
    const queue = [project.rootMenu];
    while (queue.length > 0) {
      const id = queue.shift()!;
      if (reached.has(id)) continue;
      reached.add(id);
      const menu = project.menus.find((item) => item.id === id);
      for (const button of menu?.buttons ?? []) {
        if (button.action.kind === "gotoMenu" && !reached.has(button.action.menu)) queue.push(button.action.menu);
      }
    }
    return reached;
  }

  /**
   * Removes the menus that were reachable before a change and are not any
   * more. Menus that were already unreachable (being designed) stay.
   */
  private dropMenusNoLongerReached(before: Set<string>): boolean {
    const project = this.project;
    if (!project) return false;
    const after = this.reachableMenus();
    const lost = new Set([...before].filter((id) => !after.has(id) && id !== project.rootMenu));
    if (lost.size === 0) return false;
    project.menus = project.menus.filter((menu) => !lost.has(menu.id));
    for (const menu of project.menus) {
      for (const button of menu.buttons) {
        if (button.action.kind === "gotoMenu" && lost.has(button.action.menu)) {
          button.action = { kind: "gotoMenu", menu: project.rootMenu };
        }
      }
    }
    if (this.selectedMenuId && lost.has(this.selectedMenuId)) this.selectedMenuId = project.rootMenu;
    return true;
  }

  /**
   * Creates or refreshes the on-disc "Audio and subtitles" page, where the
   * viewer picks the language with the remote. False when there is nothing
   * to choose (one audio track and no subtitles).
   */
  async applySetupMenu(): Promise<boolean> {
    const project = this.project;
    if (!project) return false;
    this.busy = true;
    this.error = null;
    try {
      const before = project.menus.length;
      const result = await unwrap(commands.menuApplySetupMenu(project));
      localizeGeneratedMenus(result.menus);
      nameSetupButtonsByLanguage(result.menus, project.episodes);
      project.menus = result.menus;
      this.plan = null;
      this.touch();
      return result.menus.length > before || result.menus.some((menu) => menu.name === t("Ajustes"));
    } catch (cause) {
      this.error = messageOf(cause);
      return false;
    } finally {
      this.busy = false;
    }
  }

  /** Creates or refreshes the scene-selection menus from the chapters. */
  async applyChapterMenus(): Promise<boolean> {
    const project = this.project;
    if (!project) return false;
    this.busy = true;
    this.error = null;
    try {
      const result = await unwrap(commands.menuApplyChapterMenus(project));
      localizeGeneratedMenus(result.menus);
      project.menus = result.menus;
      void this.loadFrameThumbnails();
      this.templateDiagnostics = result.diagnostics.map(
        (diagnostic) => diagnostic.code + ": " + localizeDiagnostic(diagnostic),
      );
      this.plan = null;
      this.touch();
      return true;
    } catch (cause) {
      this.error = messageOf(cause);
      return false;
    } finally {
      this.busy = false;
    }
  }

  async applyMenuTemplate(templateId: MenuTemplateId): Promise<boolean> {
    const project = this.project;
    if (!project) return false;
    this.busy = true;
    this.error = null;
    this.templateDiagnostics = [];
    try {
      const result = await unwrap(commands.menuApplyTemplate(project, templateId));
      localizeGeneratedMenus(result.menus);
      // The empty background a menu-less project may lack (F-1020).
      project.assets.push(...result.newAssets);
      project.menus = result.menus;
      project.rootMenu = result.rootMenu;
      this.selectedMenuId = result.rootMenu;
      const root = result.menus.find((menu) => menu.id === result.rootMenu);
      this.selectedButtonId = root?.buttons[0]?.id ?? null;
      this.templateDiagnostics = result.diagnostics.map(
        (diagnostic) => diagnostic.code + ": " + localizeDiagnostic(diagnostic),
      );
      this.plan = null;
      this.touch();
      return true;
    } catch (cause) {
      this.error = messageOf(cause);
      return false;
    } finally {
      this.busy = false;
    }
  }

  /**
   * Keeps the play-all configuration aligned with the episode list and the
   * buttons that actually trigger it. Rust validation rejects stale episode
   * IDs and warns when a play-all button points at a disabled feature.
   */
  private syncPlayAll(): void {
    const project = this.project;
    if (!project) return;
    project.playAll.order = project.episodes.map((episode) => episode.id);
    project.playAll.enabled = project.menus.some((menu) =>
      menu.buttons.some((button) => button.action.kind === "playAll"),
    );
  }

  private clampChapterActions(episodeId: string, episode: Episode_Serialize): void {
    const project = this.project;
    if (!project) return;
    for (const menu of project.menus) {
      for (const button of menu.buttons) {
        if (
          button.action.kind !== "jumpTitleChapter" ||
          button.action.episode !== episodeId
        ) {
          continue;
        }
        if (episode.chapters.length === 0) {
          button.action = { kind: "playEpisode", episode: episodeId };
        } else {
          button.action = {
            ...button.action,
            chapter: Math.min(button.action.chapter, episode.chapters.length - 1),
          };
        }
      }
    }
  }

  /**
   * Reflows a menu when its canvas changes (DVD ↔ AVCHD). Every rectangle is
   * normalized and rounded to even pixels so the DVD subpicture masks remain
   * valid after the conversion.
   */
  private rescaleMenu(menu: Menu_Serialize, next: Menu_Serialize["canvas"]): void {
    // Normalize against the *previous* canvas, then scale both axes so a
    // DVD (720x480) layout maps proportionally onto an HD (1920x1080) canvas.
    const previousWidth = menu.canvas.width || next.width;
    const previousHeight = menu.canvas.height || next.height;
    const fx = next.width / previousWidth;
    const fy = next.height / previousHeight;
    const scale = (rect: MenuButton_Serialize["rect"]) => {
      const normalized = normalizeRect(rect, previousWidth, previousHeight);
      return this.evenRect(
        {
          x: normalized.x0 * fx,
          y: normalized.y0 * fy,
          w: (normalized.x1 - normalized.x0) * fx,
          h: (normalized.y1 - normalized.y0) * fy,
        },
        next.width,
        next.height,
      );
    };
    for (const button of menu.buttons) button.rect = scale(button.rect);
    for (const item of menu.items) item.rect = scale(item.rect);
    if (Math.abs(fy - 1) > 0.01) {
      const font = (size: number) => Math.max(8, Math.round(size * fy));
      for (const button of menu.buttons) {
        button.fontSize = font(button.fontSize);
        if (button.label?.fontSize) button.label.fontSize = font(button.label.fontSize);
      }
      for (const item of menu.items) {
        const text = item as { fontSize?: number | null };
        if (typeof text.fontSize === "number") text.fontSize = font(text.fontSize);
      }
    }
    menu.canvas = next;
  }

  private evenRect(
    rect: { x: number; y: number; w: number; h: number },
    width: number,
    height: number,
  ): { x: number; y: number; w: number; h: number } {
    const normalized = normalizeRect(rect, width, height);
    return {
      x: normalized.x0,
      y: normalized.y0,
      w: normalized.x1 - normalized.x0,
      h: normalized.y1 - normalized.y0,
    };
  }

  /**
   * The AVCHD settings a project had before it was switched to DVD-Video, so
   * switching back keeps 480i/576i and the aspect (QA 1.2.4: they came back
   * as 720p, and the settings have no resolution control).
   */
  private previousAvchd: { projectId: string; video: Project_Serialize["disc"]["video"]; aspect: Project_Serialize["disc"]["aspect"] } | null = null;

  setDiscMode(mode: AuthoringMode): void {
    const project = this.project;
    if (!project || project.disc.mode === mode) return;
    const fromFps = discFps(project);
    if (mode === "dvdVideo" && project.disc.video.kind === "avchd") {
      this.previousAvchd = {
        projectId: project.id,
        video: JSON.parse(JSON.stringify(project.disc.video)),
        aspect: project.disc.aspect,
      };
    }
    if (mode === "avchd") {
      project.disc.mode = "avchd";
      // HD keeps the TV standard: PAL sources stay at 25 fps (1080i), NTSC
      // projects get 720p 23.976 on DVD media (1080p on a Blu-ray capacity).
      const bluRay = project.disc.capacity === "bd25" || project.disc.capacity === "bd50";
      const pal = project.disc.standard === "pal";
      project.disc.video = {
        kind: "avchd",
        resolution: pal ? "1080i" : bluRay ? "1080p" : "720p",
        frameRate: pal ? { num: 25, den: 1 } : { num: 24_000, den: 1_001 },
        level: "level41",
        blurayCompat: true,
        // AVCHD on DVD media: 18 Mb/s (24 Mb/s is the memory-card figure).
        vbvMaxrateKbps: bluRay ? 38_000 : 18_000,
        vbvBufsizeKbps: bluRay ? 35_000 : 18_000,
        keyintFrames: 24,
        gopSeconds: 1,
        slices: 4,
        popupMenu: false,
      };
      project.disc.aspect = "sixteenNine";
      const previous = this.previousAvchd;
      if (previous && previous.projectId === project.id && previous.video.kind === "avchd") {
        const sd = previous.video.resolution === "480i" || previous.video.resolution === "576i";
        // A remembered SD format is kept only on DVD media (Blu-ray has no SD here).
        if (!bluRay || !sd) {
          project.disc.video = { ...previous.video, vbvMaxrateKbps: bluRay ? 38_000 : 18_000, vbvBufsizeKbps: bluRay ? 35_000 : 18_000 };
          project.disc.aspect = previous.aspect;
        }
      }
      project.budget = { ...AVCHD_BUDGET, maxVideoKbps: bluRay ? 38_000 : 18_000 };
      // AVCHD and Blu-ray play the intro too since 1.3: it is kept.
    } else {
      project.disc.mode = "dvdVideo";
      project.disc.video = {
        kind: "dvd",
        profile: "auto",
        autoHalfD1AfterMs: 9_000_000,
        maxVideoKbps: 9_800,
        minVideoKbps: 2_500,
        gopFrames: 12,
        bFrames: 2,
        twoPass: true,
        trellis: true,
        fullFirstPass: false,
        ownAuthoring: false,
      };
      project.budget = { ...DVD_BUDGET };
    }
    retimeDiscFrames(project, fromFps);
    // A disc without menus stays without (DVD can play on by itself too).
    for (const menu of project.menus) {
      this.rescaleMenu(menu, canvasForProject(project));
    }
    // The current tab stays: switching format from VBR quality, say, must
    // not jump to the menu editor.
    this.selectedMenuId = project.menus[0]?.id ?? null;
    this.touch();
    this.plan = null;
  }

  setStandard(standard: TvStandard): void {
    const project = this.project;
    if (!project || project.disc.mode === "avchd" || project.disc.standard === standard) return;
    const fromFps = discFps(project);
    project.disc.standard = standard;
    retimeDiscFrames(project, fromFps);
    for (const menu of project.menus) {
      // rescaleMenu normalizes against the *previous* canvas height before
      // scaling (no clipping of the lower rows) and also rescales menu items.
      this.rescaleMenu(menu, canvasForProject(project));
    }
    this.touch();
  }

  setAspect(aspect: AspectRatio): void {
    const project = this.project;
    if (!project || project.disc.aspect === aspect) return;
    // HD is always 16:9; AVCHD 480i/576i can be 4:3 like a DVD.
    const video = project.disc.video;
    const hd = video.kind === "avchd" && video.resolution !== "480i" && video.resolution !== "576i";
    if (project.disc.mode === "avchd" && hd) return;
    project.disc.aspect = aspect;
    for (const menu of project.menus) menu.canvas.aspect = aspect;
    this.touch();
  }

  /**
   * Disc size. A Blu-ray size turns a DVD project into HD; an HD project
   * keeps its resolution, frame rate and menus, and only gets the higher
   * Blu-ray bitrate limits (or the AVCHD ones back on DVD media).
   */
  /**
   * `restoreFormat`: the classic capacity select, where a Blu-ray size is
   * the only way to a Blu-ray; going back to a DVD size returns to the
   * format the project had (F-1134). The modern disc settings choose the
   * format themselves and leave it false.
   */
  setDiscCapacity(capacity: "dvd5" | "dvd9" | "bd25" | "bd50", restoreFormat = false): void {
    const project = this.project;
    if (!project || project.disc.capacity === capacity) return;
    const bluRay = capacity === "bd25" || capacity === "bd50";
    const wasBluRay = project.disc.capacity === "bd25" || project.disc.capacity === "bd50";
    project.disc.capacity = capacity;
    if (bluRay && !wasBluRay) {
      // A Blu-ray is HD: a DVD-Video project becomes HD, and going back to a
      // DVD capacity makes it DVD-Video again (F-1134: it stayed AVCHD).
      this.modeBeforeBluRay = project.disc.mode;
      if (project.disc.mode !== "avchd") this.setDiscMode("avchd");
    } else if (!bluRay && wasBluRay) {
      // Leaving the Blu-ray sizes always forgets the remembered format, so a
      // later trip (modern DVD → Blu-ray → AVCHD, then classic BD-25 → DVD-5)
      // cannot restore a stale one (F-1140).
      const before = this.modeBeforeBluRay;
      this.modeBeforeBluRay = null;
      if (restoreFormat && before === "dvdVideo") this.setDiscMode("dvdVideo");
    }
    const video = project.disc.video;
    if (project.disc.mode === "avchd" && video.kind === "avchd") {
      // AVCHD on a DVD blank is capped at 18 Mb/s (kinodisc_avchd::AVCHD_MAX_VIDEO_KBPS), as setDiscMode sets it.
      video.vbvMaxrateKbps = bluRay ? 38_000 : 18_000;
      video.vbvBufsizeKbps = bluRay ? 35_000 : 18_000;
      project.budget.minVideoKbps = 1_000;
      project.budget.maxVideoKbps = bluRay ? 38_000 : 18_000;
      project.budget.headerMarginPpm = 0;
      project.budget.muxOverheadPpm = 50_000;
    }
    this.plan = null;
    this.touch();
  }

  /**
   * Target player. Mirrors `PlayerPreset::apply` in kinodisc-domain: it only
   * tightens limits; compatibility warnings come back with the plan.
   */
  setPlayerPreset(preset: PlayerPreset): void {
    const project = this.project;
    if (!project) return;
    const video = project.disc.video;
    if (video.kind === "dvd" && (preset === "ps2" || preset === "dvdPlayer")) {
      const cap = preset === "ps2" ? 8_000 : 8_500;
      video.maxVideoKbps = Math.min(video.maxVideoKbps, cap);
      video.minVideoKbps = Math.min(video.minVideoKbps, cap);
    }
    if (video.kind === "avchd" && (preset === "bluRayPlayer" || preset === "playStation")) {
      video.vbvMaxrateKbps = Math.min(video.vbvMaxrateKbps, 35_000);
      const fps = video.frameRate.num / video.frameRate.den;
      const highFrameRate = video.resolution === "1080p" && fps > 31;
      if (!highFrameRate) video.level = "level41";
    }
    project.disc.playerPreset = preset;
    this.touch();
    this.plan = null;
  }

  setRegionMask(mask: number): void {
    const project = this.project;
    if (!project) return;
    project.disc.regionMask = Math.max(0, Math.min(0x3F, Math.round(mask)));
    this.plan = null;
    this.touch();
  }

  setLayerBreakMode(mode: LayerBreakMode): void {
    const project = this.project;
    if (!project || project.disc.layerBreakMode === mode) return;
    project.disc.layerBreakMode = mode;
    this.plan = null;
    this.touch();
  }

  /** AVCHD/Blu-ray: seconds between key frames (1, 2 or 3). */
  /**
   * Changes the HD resolution of a project that already exists (1.3.9: the
   * plan's «720p looks better at this rate» suggestion). The frame rate stays
   * when the new resolution has it; otherwise the one of the same TV system
   * (25 ↔ 50, 29.97 ↔ 59.94, 24 → 23.976). Chapters, trims and menus follow.
   */
  setAvchdResolution(resolution: "720p" | "1080i" | "1080p"): void {
    const project = this.project;
    if (!project || project.disc.video.kind !== "avchd") return;
    const video = project.disc.video;
    if (video.resolution === resolution) return;
    const fromFps = discFps(project);
    const rate = (num: number, den: number) => ({ num, den });
    const same = (a: { num: number; den: number }, num: number, den: number) => a.num * den === num * a.den;
    const allowed: Record<string, Array<{ num: number; den: number }>> = {
      "1080p": [rate(24_000, 1_001), rate(24, 1), rate(25, 1), rate(30_000, 1_001), rate(50, 1), rate(60_000, 1_001)],
      "1080i": [rate(30_000, 1_001), rate(25, 1)],
      "720p": [rate(24_000, 1_001), rate(50, 1), rate(60_000, 1_001)],
    };
    const current = video.frameRate;
    if (!allowed[resolution].some((option) => same(option, current.num, current.den))) {
      const pal = same(current, 25, 1) || same(current, 50, 1);
      const film = same(current, 24, 1) || same(current, 24_000, 1_001);
      video.frameRate =
        resolution === "1080i"
          ? pal ? rate(25, 1) : rate(30_000, 1_001)
          : film ? rate(24_000, 1_001) : pal ? rate(50, 1) : rate(60_000, 1_001);
    }
    video.resolution = resolution;
    retimeDiscFrames(project, fromFps);
    for (const menu of project.menus) {
      this.rescaleMenu(menu, canvasForProject(project));
    }
    this.plan = null;
    this.touch();
  }

  setGopSeconds(seconds: number): void {
    const project = this.project;
    if (!project || project.disc.video.kind !== "avchd") return;
    project.disc.video.gopSeconds = Math.min(3, Math.max(1, Math.round(seconds)));
    this.touch();
  }

  /** AVCHD and Blu-ray: a pop-up menu over each episode (1.3.9, experimental). */
  setPopupMenu(enabled: boolean): void {
    const project = this.project;
    if (!project || project.disc.video.kind !== "avchd") return;
    project.disc.video.popupMenu = enabled;
    this.touch();
  }

  /** DVD: the slow first pass (both are two passes). */
  setFullFirstPass(enabled: boolean): void {
    const project = this.project;
    if (!project || project.disc.video.kind !== "dvd") return;
    project.disc.video.fullFirstPass = enabled;
    this.touch();
  }

  /** DVD: Kinodisc's own authoring instead of DVDAuthor (1.3.9, experimental). */
  setOwnAuthoring(enabled: boolean): void {
    const project = this.project;
    if (!project || project.disc.video.kind !== "dvd") return;
    project.disc.video.ownAuthoring = enabled;
    this.touch();
  }

  updateMenuMotion(patch: Partial<MotionMenuConfig_Serialize>): void {
    const menu = this.activeMenu;
    if (!menu) return;
    const current: MotionMenuConfig_Serialize = menu.motionConfig ?? {
      durationMs: 15_000,
      loopEnabled: true,
      fadeInMs: 500,
      fadeOutMs: 500,
      audioVolume: 1,
    };
    menu.motionConfig = { ...current, ...patch };
    const duration = menu.motionConfig.durationMs;
    menu.timing.durationMs = Math.max(1_000, Math.min(600_000, Math.round(duration)));
    menu.timing.loopPlayback = menu.motionConfig.loopEnabled;
    this.touch();
  }

  disableMenuMotion(): void {
    const menu = this.activeMenu;
    if (!menu) return;
    menu.motionConfig = null;
    this.touch();
  }

  /**
   * Every episode card with a thumbnail, on every page, loops 10 s of its
   * episode (or stops). Mirrors `kinodisc_menu::set_all_thumbnail_motion`.
   */
  setAllThumbnailMotion(enabled: boolean): number {
    const project = this.project;
    if (!project) return 0;
    let changed = 0;
    for (const menu of project.menus) {
      let any = false;
      for (const button of menu.buttons) {
        const thumbnail = button.thumbnail;
        if (!thumbnail) continue;
        if (enabled) {
          button.motionPreview = {
            sourceStartMs:
              thumbnail.fps.num > 0
                ? Math.round((thumbnail.inFrame * 1000 * thumbnail.fps.den) / thumbnail.fps.num)
                : 0,
            loopDurationMs: 10_000,
          };
          any = true;
          changed += 1;
        } else if (button.motionPreview) {
          button.motionPreview = null;
          changed += 1;
        }
      }
      if (any && !menu.motionConfig) {
        // Keeps the page's duration (the root menu's idle wait).
        menu.motionConfig = {
          durationMs: Math.max(1_000, menu.timing.durationMs),
          loopEnabled: true,
          fadeInMs: 500,
          fadeOutMs: 500,
          audioVolume: 1,
        };
      }
    }
    this.touch();
    return changed;
  }

  updateButtonMotion(
    id: string,
    patch: Partial<NonNullable<MenuButton_Serialize["motionPreview"]>> | null,
  ): void {
    const button = this.activeMenu?.buttons.find((item) => item.id === id);
    if (!button) return;
    if (patch === null) {
      button.motionPreview = null;
    } else {
      if (!this.activeMenu?.motionConfig) {
        this.updateMenuMotion({});
      }
      button.motionPreview = {
        sourceStartMs: 0,
        loopDurationMs: 10_000,
        ...button.motionPreview,
        ...patch,
      };
    }
    this.touch();
  }

  private createRootMenu(project: Project_Serialize): void {
    const canvas = canvasForProject(project);
    let background = project.assets.find((asset) => asset.kind === "image");
    if (!background) {
      const backgroundId = crypto.randomUUID();
      background = {
        id: backgroundId,
        displayName: "background.png",
        source: { kind: "project" },
        relativePath: "assets/background.png",
        sha256: "0".repeat(64),
        bytes: 0,
        kind: "image",
        probe: {
          formatName: "png",
          durationMs: null,
          sizeBytes: null,
          bitrateBps: null,
          video: null,
          audio: [],
          subtitleStreams: 0,
          subtitleTracks: [],
          chapters: [],
        },
        proxy: null,
        importedAt: new Date().toISOString(),
      };
      project.assets = [...project.assets, background!];
    }
    const menu: Menu_Serialize = {
      id: crypto.randomUUID(),
      name: t("Menú Principal"),
      role: "root",
      placement: { kind: "vmgm" },
      canvas,
      background: { kind: "static", asset: background!.id },
      scaleMode: "cover",
      dimPercent: 0,
      blurPx: 0,
      audio: null,
      motionConfig: null,
      items: [],
      buttons: [],
      subpicture: {
        palette: {
          colors: [
            { rgb: [0, 0, 0], alpha: 0 },
            { rgb: [255, 255, 255], alpha: 15 },
            { rgb: [255, 220, 0], alpha: 15 },
            { rgb: [0, 120, 255], alpha: 15 },
          ],
        },
        force: true,
        autoOutline: false,
        highlightOpacity: 15,
        selectOpacity: 15,
      },
      timing: { durationMs: 30_000, loopPlayback: true, autoPlay: false, idleAction: "wait" },
      template: null,
      transition: null,
    };
    project.menus = [menu];
    project.rootMenu = menu.id;
    this.selectedMenuId = menu.id;
  }

  async calculatePlan(): Promise<void> {
    // Bump first so a response still in flight for an older project/state can
    // never overwrite the cleared plan below.
    const sequence = ++this.planSequence;
    const project = this.project;
    if (!project || project.episodes.length === 0) {
      this.plan = null;
      this.planError = null;
      this.planBusy = false;
      return;
    }
    this.planBusy = true;
    try {
      const result = await unwrap(commands.planCalculate(project));
      if (sequence !== this.planSequence) return;
      this.plan = result;
      this.planError = null;
    } catch (cause) {
      if (sequence !== this.planSequence) return;
      this.plan = null;
      this.planError = messageOf(cause);
    } finally {
      if (sequence === this.planSequence) this.planBusy = false;
    }
  }

  resetRender(): void {
    this.rendering = false;
    this.renderStage = "";
    this.renderPercent = 0;
    this.renderLogs = [];
    this.renderError = null;
    this.renderSummary = null;
    this.renderVerification = null;
    this.renderUsages = [];
    this.burnProgress = null;
    this.burnReport = null;
    this.burnError = null;
  }

  applyJobEvent(event: JobEvent): void {
    const kind = event.kind;
    switch (kind.type) {
      case "stageStarted": {
        const label = localizeJobStage(kind.label);
        this.renderStage = label;
        // One bar for the whole job: each stage owns a slice of it, so the
        // bar never restarts at 0 or sits at 100 % while work remains.
        this.renderPercent = Math.max(this.renderPercent, STAGE_SPAN[kind.stage][0]);
        this.stageKey = kind.stage;
        this.stageFractions = {};
        this.renderLogs = [...this.renderLogs, `▸ ${label}`].slice(-300);
        break;
      }
      case "progress": {
        // Within a stage the bar only moves forward (a new stage starts it at
        // 0). DVD menus are encoded while the episodes are: that stage shows
        // both, weighted, so quick menus do not read as "100 %".
        const fraction = Math.min(1, kind.permille / 1000);
        this.stageFractions[kind.stage] = Math.max(this.stageFractions[kind.stage] ?? 0, fraction);
        const episodes = this.stageFractions.encodeEpisodes;
        const menus = this.stageFractions.encodeMenus;
        // DVD encodes menus during this stage too: they count from the
        // start, so cached episodes do not fill the bar before the menus.
        const dvd = this.project?.disc.mode === "dvdVideo";
        const current =
          this.stageKey === "encodeEpisodes" && (dvd || menus !== undefined)
            ? 0.75 * (episodes ?? 0) + 0.25 * (menus ?? 0)
            : (this.stageFractions[this.stageKey ?? kind.stage] ?? fraction);
        // A finished stage stops just short of its slice's end: the next
        // stage (or "completed") moves the bar on.
        const [start, end] = STAGE_SPAN[this.stageKey ?? kind.stage];
        this.renderPercent = Math.max(this.renderPercent, start + Math.min(current, 0.97) * (end - start));
        break;
      }
      case "warning": {
        // The code stays out of the text. Several notes of one kind (one per
        // audio track, say) read the same once translated: shown once.
        const line = `⚠ ${localizeMessage(kind.code, kind.message)}`;
        if (!this.renderLogs.includes(line)) this.renderLogs = [...this.renderLogs, line].slice(-300);
        break;
      }
      case "log":
        this.renderLogs = [...this.renderLogs, localizeLogLine(kind.message)].slice(-300);
        break;
      case "artifact":
        if (kind.kind === "iso") this.lastIso = kind.path;
        this.renderLogs = [...this.renderLogs, `✓ ${kind.path}`].slice(-300);
        break;
      case "completed": {
        const summary = localizeJobSummary(kind.summary);
        this.renderSummary = summary;
        this.renderPercent = 100;
        this.renderStage = t("Completado");
        this.renderLogs = [...this.renderLogs, summary].slice(-300);
        break;
      }
      case "failed":
        // Rust failure text is technical and in Spanish; keep it as detail
        // under a localized headline.
        this.renderError = localizeRenderError(kind.message);
        this.renderStage = t("Error");
        this.renderLogs = [...this.renderLogs, `✕ ${localizeRenderError(kind.message)}`].slice(-300);
        break;
      case "cancelled":
        this.renderError = t("Generación cancelada.");
        this.renderStage = t("Cancelado");
        break;
    }
  }

  applyBurnProgress(progress: BurnProgress): void {
    this.burnProgress = progress;
  }

  async refreshDevices(): Promise<void> {
    this.busy = true;
    try {
      this.devices = await unwrap(commands.burnListDevices());
      this.error = null;
      this.deviceError = null;
    } catch (cause) {
      this.error = messageOf(cause);
      this.deviceError = messageOf(cause);
      this.devices = [];
    } finally {
      this.busy = false;
    }
  }

  private autosaveTimer: ReturnType<typeof setInterval> | null = null;

  /** Writes a crash-recovery copy every 30 s while there are unsaved changes. */
  startAutosave(): void {
    if (this.autosaveTimer) return;
    this.autosaveTimer = setInterval(() => void this.autosaveNow(), 30_000);
  }

  async autosaveNow(): Promise<void> {
    this.history.flush();
    const project = this.project;
    if (!project || !this.dirty) return;
    try {
      await unwrap(
        commands.autosaveWrite({
          projectId: project.id,
          name: project.name,
          path: this.projectPath,
          savedAt: new Date().toISOString(),
          projectJson: JSON.stringify(project),
        }),
      );
    } catch {
      // Recovery copies are best effort; the real save reports errors.
    }
  }

  async discardAutosave(projectId?: string): Promise<void> {
    const id = projectId ?? this.project?.id;
    if (!id) return;
    try {
      await unwrap(commands.autosaveDiscard(id));
    } catch {
      // Nothing to discard.
    }
  }

  /**
   * Asks before unsaved changes are lost (new/open/close). Returns true when
   * it is fine to continue.
   */
  confirmLoseChanges(): Promise<boolean> {
    // A second request while the question is open shares its answer.
    this.losePrompt ??= this.askLoseChanges().finally(() => {
      this.losePrompt = null;
    });
    return this.losePrompt;
  }

  private losePrompt: Promise<boolean> | null = null;

  private async askLoseChanges(): Promise<boolean> {
    this.history.flush();
    if (!this.project || !this.dirty) return true;
    const { message } = await import("@tauri-apps/plugin-dialog");
    const save = t("Guardar");
    const discard = t("Descartar cambios");
    const choice = await message(
      t("«{name}» tiene cambios sin guardar. ¿Quieres guardarlos antes de continuar?", {
        name: this.project.name,
      }),
      { title: "Kinodisc", kind: "warning", buttons: { yes: save, no: discard, cancel: t("Cancelar") } },
    );
    if (choice === save || choice === "Yes") {
      await this.saveAction?.();
      // Saving can be cancelled (no file chosen) or fail: then stay.
      return !this.dirty;
    }
    if (choice === discard || choice === "No") {
      await this.discardAutosave();
      return true;
    }
    return false;
  }

  /** Opens a crash-recovery copy; it stays "unsaved" until the user saves. */
  recoverAutosave(entry: { projectJson: string; path?: string | null }): void {
    const project = JSON.parse(entry.projectJson) as Project_Serialize;
    this.projectPath = entry.path ?? null;
    this.setProject(project);
    this.history.markUnsaved();
  }

  async newProject(
    name: string,
    standard: TvStandard,
    aspect: AspectRatio,
    mode: AuthoringMode,
    avchdResolution: AvchdResolution | null,
    avchdFrameRate: FrameRate | null,
  ): Promise<boolean> {
    // False: the user chose to stay with the project that has changes.
    if (!(await this.confirmLoseChanges())) return false;
    this.busy = true;
    this.error = null;
    try {
      const project = await unwrap(
        commands.projectNew(name, standard, aspect, mode, avchdResolution, avchdFrameRate),
      );
      this.projectPath = null;
      this.setProject(project);
      return true;
    } catch (cause) {
      this.error = messageOf(cause);
      throw cause;
    } finally {
      this.busy = false;
    }
  }

  /** `confirmed`: the unsaved-changes question was already answered (a
   * bundle asks it before unpacking). */
  async openProject(path: string, confirmed = false): Promise<void> {
    if (!confirmed && !(await this.confirmLoseChanges())) return;
    this.busy = true;
    this.error = null;
    try {
      const project = await unwrap(commands.projectOpen(path));
      this.projectPath = path;
      this.setProject(project);
      await this.refreshRecentProjects();
      const missing = await this.checkMissingAssets();
      if (missing > 0) {
        this.error = t(
          "Faltan {count} archivo(s) de este proyecto. En Medios están marcados «No se encuentra»: usa «Buscar archivo…».",
          { count: missing },
        );
      }
    } catch (cause) {
      this.error = messageOf(cause);
      throw cause;
    } finally {
      this.busy = false;
    }
  }

  async refreshRecentProjects(): Promise<void> {
    this.recentProjectsBusy = true;
    this.recentProjectsError = null;
    try {
      this.recentProjects = await unwrap(commands.recentProjectsList(12));
    } catch (cause) {
      // Keep the last known-good list: an empty list would falsely suggest
      // that the user never opened a project.
      this.recentProjectsError = messageOf(cause);
    } finally {
      this.recentProjectsBusy = false;
    }
  }

  async forgetRecentProject(path: string): Promise<void> {
    this.recentProjectsError = null;
    const previous = this.recentProjects;
    this.recentProjects = previous.filter((recent) => recent.filePath !== path);
    try {
      await unwrap(commands.recentProjectForget(path));
    } catch (cause) {
      this.recentProjects = previous;
      this.recentProjectsError = messageOf(cause);
    } finally {
      await this.refreshRecentProjects();
    }
  }

  async refreshJobHistory(): Promise<void> {
    this.jobHistoryBusy = true;
    this.jobHistoryError = null;
    try {
      this.jobHistory = await unwrap(commands.jobHistoryList(20));
    } catch (cause) {
      // Preserve the previous history instead of showing an empty list.
      this.jobHistoryError = messageOf(cause);
    } finally {
      this.jobHistoryBusy = false;
    }
  }

  async refreshToolsDoctor(): Promise<void> {
    this.toolsBusy = true;
    this.toolsError = null;
    try {
      this.toolsReport = await commands.toolsDoctor();
    } catch (cause) {
      this.toolsError = messageOf(cause);
      this.toolsReport = null;
    } finally {
      this.toolsBusy = false;
    }
  }

  async saveProject(path: string): Promise<void> {
    const project = this.project;
    if (!project) return;
    this.busy = true;
    this.error = null;
    try {
      await unwrap(commands.projectSave(path, project));
      this.projectPath = path;
      this.history.markSaved(project);
      void this.discardAutosave(project.id);
      await this.refreshRecentProjects();
    } catch (cause) {
      this.error = messageOf(cause);
      throw cause;
    } finally {
      this.busy = false;
    }
  }
}

export const projectStore = new ProjectStore();
