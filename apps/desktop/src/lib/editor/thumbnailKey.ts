/**
 * Key of a button thumbnail in the preview tables. A thumbnail at frame 0
 * uses the asset id (the poster frame every screen already loads); scene
 * buttons point at a chapter frame and get their own entry.
 */
export interface ThumbnailRef {
  asset: string;
  inFrame?: number;
  fps?: { num: number; den: number };
}

export function thumbnailKey(thumbnail: ThumbnailRef): string {
  const frame = thumbnail.inFrame ?? 0;
  return frame > 0 ? `${thumbnail.asset}@${frame}` : thumbnail.asset;
}

/** Milliseconds of the thumbnail frame, or null for the poster frame. */
export function thumbnailTimeMs(thumbnail: ThumbnailRef): number | null {
  const frame = thumbnail.inFrame ?? 0;
  const fps = thumbnail.fps;
  if (frame <= 0 || !fps || fps.num <= 0) return null;
  return Math.round((frame * fps.den * 1000) / fps.num);
}

interface CutProject {
  assets: { id: string; probe: { durationMs?: number | null } }[];
  episodes: { id: string; video: string; trimStartMs?: number | null; trimEndMs?: number | null }[];
  menus: {
    buttons: {
      action: { kind: string; episode?: string };
      thumbnail?: { asset: string; inFrame: number; fps: { num: number; den: number } } | null;
      motionPreview?: { sourceStartMs: number; loopDurationMs: number } | null;
    }[];
  }[];
}

/**
 * Keeps every episode card's picture and moving loop inside its episode's
 * cut: a thumbnail counts from the start of the file, so three episodes cut
 * from one film all showed its first seconds (1.3.7). A still picture outside
 * the cut moves a tenth of the cut in (10 s at most), as the compositor's
 * poster; a loop outside starts at the cut. A frame chosen inside the cut is kept; a loop that would run past the end is shortened (1 s at
 * least). Mirrors `kinodisc_menu::fit_thumbnails_to_cuts`, which the render
 * also applies. Returns whether anything changed.
 */
export function fitThumbnailsToCuts(project: CutProject): boolean {
  const cuts = new Map(
    project.episodes.map((episode) => [
      episode.id,
      {
        video: episode.video,
        start: Math.round(episode.trimStartMs ?? 0),
        end: episode.trimEndMs ?? null,
        fileMs: project.assets.find((asset) => asset.id === episode.video)?.probe.durationMs ?? null,
      },
    ]),
  );
  let changed = false;
  for (const menu of project.menus) {
    for (const button of menu.buttons) {
      if (button.action.kind !== "playEpisode" || !button.action.episode) continue;
      const cut = cuts.get(button.action.episode);
      if (!cut) continue;
      const outside = (ms: number) => ms < cut.start || (cut.end !== null && ms >= cut.end);
      const thumbnail = button.thumbnail;
      if (thumbnail && thumbnail.asset === cut.video && thumbnail.fps.num > 0) {
        const ms = Math.floor((thumbnail.inFrame * 1000 * thumbnail.fps.den) / thumbnail.fps.num);
        if (outside(ms)) {
          // The compositor's poster rule (a tenth in, 10 s at most), inside the cut.
          const last = cut.end ?? cut.fileMs;
          const offset = last === null ? 1000 : Math.min(10_000, Math.floor(Math.max(0, last - cut.start) / 10));
          // Rounded up: the first picture at or after that instant.
          thumbnail.inFrame = Math.ceil(((cut.start + offset) * thumbnail.fps.num) / (1000 * Math.max(1, thumbnail.fps.den)));
          changed = true;
        }
      }
      const motion = button.motionPreview;
      if (motion && (!thumbnail || thumbnail.asset === cut.video)) {
        if (outside(motion.sourceStartMs)) {
          motion.sourceStartMs = cut.start;
          changed = true;
        }
        if (cut.end !== null) {
          const room = Math.max(1000, cut.end - motion.sourceStartMs);
          if (motion.loopDurationMs > room) {
            motion.loopDurationMs = room;
            changed = true;
          }
        }
      }
    }
  }
  return changed;
}
