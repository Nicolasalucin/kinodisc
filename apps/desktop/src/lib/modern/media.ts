/**
 * What the media column and the media library of the modern interface share:
 * the list, the words that describe a file, and what can be done with it.
 * The work itself is the store's, as in the classic media panel.
 */
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { commands, type MediaAsset_Serialize } from "../api/bindings";
import { messageOf, unwrap } from "../api/client";
import { t } from "../i18n/index.svelte";
import { projectStore } from "../stores/project.svelte";
import { isPlaceholderAsset } from "../utils/assets";
import { basename, formatBytes, formatDuration, formatFrameRate } from "../utils/format";
import type { GlyphName } from "./glyphs";

export type KindFilter = "all" | "video" | "audio" | "image";
export const KIND_FILTERS: KindFilter[] = ["all", "video", "audio", "image"];

export function kindFilterLabel(kind: KindFilter): string {
  if (kind === "video") return t("Vídeo");
  if (kind === "audio") return t("Audio");
  if (kind === "image") return t("Imagen");
  return t("Todo");
}

/** What an action answers: one line to show, good or bad. */
export interface Said {
  ok?: string;
  bad?: string;
}

/** The files of the project that match the search and the kind. */
export function listAssets(search: string, kind: KindFilter): MediaAsset_Serialize[] {
  const term = search.trim().toLowerCase();
  return projectStore.assets.filter((asset) => {
    // A new project carries an empty placeholder background: not a real file.
    if (isPlaceholderAsset(asset)) return false;
    if (kind !== "all" && asset.kind !== kind) return false;
    if (!term) return true;
    return (
      asset.displayName.toLowerCase().includes(term) ||
      asset.kind.includes(term) ||
      asset.probe.formatName.toLowerCase().includes(term)
    );
  });
}

export function kindName(asset: MediaAsset_Serialize): string {
  if (asset.kind === "video") return t("vídeo");
  if (asset.kind === "audio") return t("audio");
  if (asset.kind === "image") return t("imagen");
  return t("subs");
}

export function kindGlyph(asset: MediaAsset_Serialize): GlyphName {
  if (asset.kind === "video") return "film";
  if (asset.kind === "audio") return "music";
  if (asset.kind === "image") return "image";
  return "subs";
}

/** `1920×1080`, or nothing for a file without picture. */
export function pictureSize(asset: MediaAsset_Serialize): string {
  const video = asset.probe.video;
  return video ? `${video.width}×${video.height}` : "";
}

/** Pictures per second of a video (an image has none). */
export function pictureRate(asset: MediaAsset_Serialize): string {
  return asset.kind === "video" ? formatFrameRate(asset.probe.video?.frameRate) : "";
}

export function lengthOf(asset: MediaAsset_Serialize): string {
  return asset.kind === "image" || !asset.probe.durationMs ? "" : formatDuration(asset.probe.durationMs);
}

export function sizeOf(asset: MediaAsset_Serialize): string {
  const bytes = asset.probe.sizeBytes ?? asset.bytes;
  return bytes > 0 ? formatBytes(bytes) : "";
}

/** One short line under a file's name. */
export function specLine(asset: MediaAsset_Serialize): string {
  if (asset.kind === "video" && asset.probe.video) {
    return [`${asset.probe.video.height}p`, pictureRate(asset), lengthOf(asset)].filter(Boolean).join(" · ");
  }
  if (asset.kind === "audio") {
    const audio = asset.probe.audio[0];
    return [audio ? channelsName(audio.channels) : "", lengthOf(asset)].filter(Boolean).join(" · ");
  }
  if (asset.kind === "image") return pictureSize(asset) || sizeOf(asset);
  return sizeOf(asset);
}

export function channelsName(channels: number): string {
  if (channels === 1) return t("mono");
  if (channels === 2) return t("estéreo");
  if (channels === 6) return "5.1";
  return t("{count} canales", { count: channels });
}

/** The sound tracks of a file in a few words: `2 pistas: aac 5.1, aac estéreo`. */
export function soundLine(asset: MediaAsset_Serialize): string {
  const tracks = asset.probe.audio;
  if (tracks.length === 0) return t("sin sonido");
  const names = tracks.map((track) => `${track.codec} ${channelsName(track.channels)}`).join(", ");
  return tracks.length === 1 ? names : `${t("{count} pistas", { count: tracks.length })}: ${names}`;
}

/** What the project uses a file for (empty when nothing uses it). */
export function usesOf(asset: MediaAsset_Serialize): string[] {
  const project = projectStore.project;
  if (!project) return [];
  const uses: string[] = [];
  const episode = projectStore.episodeForAsset(asset.id);
  if (episode) uses.push(t("Episodio {number}", { number: episode.number }));
  if (project.firstPlay?.asset === asset.id) uses.push(t("Intro"));
  if (project.menus.some((menu) => menu.background.kind === "static" && menu.background.asset === asset.id)) {
    uses.push(t("Fondo del menú"));
  }
  if (project.menus.some((menu) => menu.background.kind === "videoLoop" && menu.background.asset === asset.id)) {
    uses.push(t("Fondo animado"));
  }
  if (project.menus.some((menu) => menu.audio?.asset === asset.id)) uses.push(t("Música del menú"));
  if (project.menus.some((menu) => menu.transition?.asset === asset.id)) uses.push(t("Transición"));
  if (project.menus.some((menu) => menu.buttons.some((button) => button.thumbnail?.asset === asset.id))) {
    uses.push(t("Miniatura de un botón"));
  }
  return uses;
}

/** Another episode from the same video (two parts cut from one film, F-796). */
export function addAgainAsEpisode(asset: MediaAsset_Serialize): Said {
  const first = projectStore.episodeForAsset(asset.id);
  const episode = projectStore.addEpisodeFromAsset(asset.id);
  if (!episode) return { bad: t("No se pudo añadir el vídeo como episodio.") };
  // The same film's subtitles and audio files come along (F-834: the
  // second part had no subtitles until added by hand).
  if (first) projectStore.copyEpisodeTracks(first.id, episode.id);
  projectStore.selectEpisode(episode.id);
  return { ok: t("«{title}» añadido como episodio {number}.", { title: episode.title, number: episode.number }) };
}

/** Selects the episode of a video, or adds the video as a new episode. */
export function addAsEpisode(asset: MediaAsset_Serialize): Said {
  const existing = projectStore.episodeForAsset(asset.id);
  if (existing) {
    projectStore.selectEpisode(existing.id);
    return { ok: t("Episodio {number} seleccionado.", { number: existing.number }) };
  }
  const episode = projectStore.addEpisodeFromAsset(asset.id);
  if (!episode) return { bad: t("No se pudo añadir el vídeo como episodio.") };
  projectStore.selectEpisode(episode.id);
  return { ok: t("«{title}» añadido como episodio {number}.", { title: episode.title, number: episode.number }) };
}

async function useAsBackground(asset: MediaAsset_Serialize): Promise<Said> {
  if (!projectStore.activeMenu) return { bad: t("El proyecto no tiene un menú activo.") };
  if (!projectStore.previewForAsset(asset.id)) {
    const path = projectStore.assetPath(asset);
    if (path) {
      try {
        projectStore.previewUrls[asset.id] = await unwrap(commands.readImageDataUrl(path));
      } catch (cause) {
        return { bad: messageOf(cause) };
      }
    }
  }
  projectStore.setMenuBackground(asset.id);
  return { ok: t("«{name}» es ahora el fondo del menú.", { name: asset.displayName }) };
}

function useAsMotionBackground(asset: MediaAsset_Serialize): Said {
  if (!projectStore.activeMenu) return { bad: t("El proyecto no tiene un menú activo.") };
  projectStore.setMenuBackgroundVideo(asset.id);
  void projectStore.ensureVideoThumbnail(asset.id);
  return { ok: t("«{name}» será el fondo animado del menú.", { name: asset.displayName }) };
}

function useAsMusic(asset: MediaAsset_Serialize): Said {
  projectStore.setMenuAudio(asset.id);
  return { ok: t("«{name}» será la música del menú.", { name: asset.displayName }) };
}

function useAsButtonThumbnail(asset: MediaAsset_Serialize): Said {
  const button = projectStore.selectedButton;
  if (!button) return { bad: t("Selecciona un botón del menú para asignarle una miniatura.") };
  projectStore.updateButton(button.id, {
    thumbnail: {
      asset: asset.id,
      inFrame: 0,
      durationFrames: 0,
      fps: projectStore.project?.disc.standard === "pal" ? { num: 25, den: 1 } : { num: 30_000, den: 1_001 },
    },
    styleKind: button.styleKind === "hotspot" || button.styleKind === "textOnly" ? "thumbnailCard" : button.styleKind,
  });
  if (asset.kind === "video") void projectStore.ensureVideoThumbnail(asset.id);
  return { ok: t("Miniatura asignada a «{name}».", { name: button.name }) };
}

/** Lets the user point a missing file at its new place. */
export async function locate(asset: MediaAsset_Serialize): Promise<Said> {
  const extension = asset.displayName.split(".").pop()?.toLowerCase();
  const selected = await openDialog({
    multiple: false,
    title: t("Buscar «{name}»", { name: basename(asset.displayName) }),
    filters: [
      ...(extension ? [{ name: basename(asset.displayName), extensions: [extension] }] : []),
      { name: t("Todos los archivos"), extensions: ["*"] },
    ],
  });
  if (!selected || Array.isArray(selected)) return {};
  try {
    const count = await projectStore.relinkAsset(asset.id, selected);
    return { ok: t("Se volvieron a vincular {count} archivo(s).", { count }) };
  } catch (cause) {
    return { bad: messageOf(cause) };
  }
}

export interface MediaAction {
  id: string;
  label: string;
  icon: GlyphName;
  /** The one the file is most likely wanted for. */
  main?: boolean;
  disabled?: boolean;
  hint?: string;
  run: () => Said | Promise<Said>;
}

/** Everything a file can be used for, the same offers as the classic panel. */
export function actionsFor(asset: MediaAsset_Serialize): MediaAction[] {
  const project = projectStore.project;
  const noMenus = !project || project.menus.length === 0;
  const list: MediaAction[] = [];
  if (projectStore.isAssetMissing(asset.id)) {
    list.push({ id: "locate", label: t("Buscar archivo…"), icon: "folder", main: true, run: () => locate(asset) });
  }
  if (asset.kind === "video") {
    const episode = projectStore.episodeForAsset(asset.id);
    list.push({
      id: "episode",
      label: episode ? t("Ir al episodio {number}", { number: episode.number }) : t("Añadir como episodio"),
      icon: episode ? "check" : "plus",
      main: !projectStore.isAssetMissing(asset.id),
      run: () => addAsEpisode(asset),
    });
    if (episode) {
      list.push({
        id: "episode-again",
        label: t("Añadir otra vez como episodio"),
        icon: "plus",
        hint: t("Para hacer otra parte del mismo vídeo: después recorta cada episodio."),
        run: () => addAgainAsEpisode(asset),
      });
    }
  }
  if (asset.kind === "image") {
    list.push({ id: "background", label: t("Usar como fondo del menú"), icon: "image", disabled: noMenus, run: () => useAsBackground(asset) });
  }
  if (asset.kind === "video") {
    list.push({ id: "motion", label: t("Usar como fondo animado"), icon: "film", disabled: noMenus, run: () => useAsMotionBackground(asset) });
  }
  if (asset.kind === "audio") {
    list.push({ id: "music", label: t("Usar como música del menú"), icon: "music", disabled: noMenus, run: () => useAsMusic(asset) });
  }
  if (!noMenus && (asset.kind === "image" || asset.kind === "video")) {
    const button = projectStore.selectedButton;
    list.push({
      id: "thumbnail",
      label: t("Usar como miniatura del botón"),
      icon: "button",
      disabled: !button,
      hint: button ? "" : t("Selecciona un botón del menú para asignarle una miniatura."),
      run: () => useAsButtonThumbnail(asset),
    });
  }
  return list;
}
