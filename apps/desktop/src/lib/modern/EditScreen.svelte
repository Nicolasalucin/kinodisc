<script lang="ts" module>
  import type { AudioPeaks } from "../api/bindings";

  /** Filmstrips already extracted this session, by source path. */
  const filmstripCache = new Map<string, Array<string | null>>();
  /** Sound outlines already read this session, by source path and track. */
  const peaksCache = new Map<string, AudioPeaks>();
</script>

<script lang="ts">
  import { onDestroy, onMount, type Snippet } from "svelte";
  import * as actions from "../actions";
  import {
    commands,
    type Chapter_Serialize,
    type PictureKind,
    type PlaybackSupport_Serialize,
  } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import { t } from "../i18n/index.svelte";
  import { loadPlaybackSupport, previewUrlFor } from "../playback";
  import { projectStore } from "../stores/project.svelte";
  import { ui } from "../ui/state.svelte";
  import { formatDuration } from "../utils/format";
  import {
    frameDisplaySeconds,
    frameIndexAt,
    frameStartMs,
    rememberTimeStep,
    rememberedTimeStep,
    snapMs,
    stepMs,
    type TimeStep,
  } from "../utils/timeline";
  import MIcon from "./MIcon.svelte";
  import PictureWindow from "./PictureWindow.svelte";
  import RepeatsWindow from "./RepeatsWindow.svelte";

  /**
   * The «Vídeos» stage of the modern interface: the picture, the transport
   * keys with the clock, and the timeline in lanes (pictures, sound,
   * chapters) with a zoom. The trimming rules are those of the classic
   * `TrimmerStudio`: a frame is named by its start, the cut points move on
   * the chosen step, and the project store has the last word.
   */

  /**
   * The panels beside the picture (media on the left, properties on the
   * right). The deck and the lanes span the whole width under them.
   */
  let { left, right }: { left?: Snippet; right?: Snippet } = $props();

  /** Imports videos and adds each one as an episode right away. */
  async function importAndAdd() {
    const before = new Set(projectStore.assets.map((asset) => asset.id));
    await actions.importMedia();
    for (const asset of projectStore.assets) {
      if (!before.has(asset.id) && asset.kind === "video" && !projectStore.episodeForAsset(asset.id)) {
        projectStore.addEpisodeFromAsset(asset.id);
      }
    }
    const first = projectStore.episodes[0];
    if (first) projectStore.selectEpisode(first.id);
  }

  let videoEl: HTMLVideoElement | undefined = $state();
  let trackEl: HTMLDivElement | undefined = $state();
  let scrollerEl: HTMLDivElement | undefined = $state();
  let innerEl: HTMLDivElement | undefined = $state();
  let waveEl: HTMLCanvasElement | undefined = $state();
  let dragging: "in" | "out" | "playhead" | null = null;
  let previewPath = $state<string | null>(null);
  let videoSrc = $state<string | null>(null);
  let preparing = $state(false);
  let playing = $state(false);
  let videoFullscreen = $state(false);
  let currentTimeMs = $state(0);
  let localError = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let playbackSupport = $state<PlaybackSupport_Serialize | null>(null);
  let pictureOpen = $state(false);
  let repeatsOpen = $state(false);
  let prepareToken = 0;
  let seekFrame: number | null = null;

  const episode = $derived(projectStore.selectedEpisode);
  const sourcePath = $derived(episode ? projectStore.episodeSourcePath(episode) : null);
  const sourceDuration = $derived(episode ? projectStore.episodeSourceDuration(episode) : 0);
  const sourceRate = $derived(episode ? projectStore.episodeSourceFrameRate(episode) : null);
  let chosenStep = $state<TimeStep>(rememberedTimeStep());
  // Without a frame rate there is no frame grid: fall back to seconds.
  const timeStep = $derived<TimeStep>(chosenStep === "frame" && !sourceRate ? "second" : chosenStep);
  const currentFrame = $derived(sourceRate ? frameIndexAt(currentTimeMs, sourceRate) : null);

  function setTimeStep(step: TimeStep) {
    chosenStep = step;
    rememberTimeStep(step);
  }

  /** Seconds that make the `<video>` show the picture at `ms`. */
  function displaySeconds(ms: number): number {
    return sourceRate ? frameDisplaySeconds(ms, sourceRate) : ms / 1000;
  }

  // Filmstrip: 10 frames across the source, extracted once per file.
  const FILMSTRIP_FRAMES = 10;
  let filmstrip = $state<Array<string | null>>(Array(FILMSTRIP_FRAMES).fill(null));
  $effect(() => {
    const path = sourcePath;
    const duration = sourceDuration;
    filmstrip = Array(FILMSTRIP_FRAMES).fill(null);
    if (!path || duration <= 0) return;
    let cancelled = false;
    const cached = filmstripCache.get(path);
    if (cached) {
      filmstrip = cached;
      return;
    }
    void (async () => {
      const frames: Array<string | null> = Array(FILMSTRIP_FRAMES).fill(null);
      for (let index = 0; index < FILMSTRIP_FRAMES; index += 1) {
        if (cancelled) return;
        const at = Math.round((duration * (index + 0.5)) / FILMSTRIP_FRAMES);
        try {
          const png = await unwrap(commands.mediaExtractFrame(path, at, null));
          frames[index] = await unwrap(commands.readImageDataUrl(png));
        } catch {
          frames[index] = null;
        }
        if (!cancelled) filmstrip = [...frames];
      }
      filmstripCache.set(path, frames);
    })();
    return () => {
      cancelled = true;
    };
  });

  const startMs = $derived(episode?.trimStartMs ?? 0);
  const endMs = $derived(episode?.trimEndMs ?? sourceDuration);
  const effectiveMs = $derived(Math.max(0, endMs - startMs));
  const thumbnail = $derived(episode ? projectStore.episodePreview(episode) : null);

  // ----------------------------------------------------- sound: outline, meter
  const PEAK_BUCKETS = 4096;
  /** Height of the sound outline in px: its lane (38) less the border. */
  const WAVE_HEIGHT = 37;
  /** The track the disc gets first: its file and its place among the file's audio streams. */
  const soundSource = $derived.by(() => {
    if (!episode) return null;
    const track = episode.audio[0];
    if (!track) return null;
    if (track.sourcePath) return { path: track.sourcePath, index: 0 };
    const streams = projectStore.assetFor(episode.video)?.probe.audio ?? [];
    const index = streams.findIndex((stream) => stream.index === track.sourceStream);
    return sourcePath && index >= 0 ? { path: sourcePath, index } : null;
  });
  let peaks = $state<AudioPeaks | null>(null);
  let peaksBusy = $state(false);
  $effect(() => {
    const source = soundSource;
    const duration = Math.round(sourceDuration);
    peaks = null;
    peaksBusy = false;
    if (!source || duration <= 0) return;
    const key = `${source.path}\n${source.index}\n${duration}`;
    const cached = peaksCache.get(key);
    if (cached) {
      peaks = cached;
      return;
    }
    let cancelled = false;
    peaksBusy = true;
    void unwrap(commands.mediaAudioPeaks(source.path, source.index, duration, PEAK_BUCKETS))
      .then((found) => {
        peaksCache.set(key, found);
        if (!cancelled) peaks = found;
      })
      .catch(() => undefined)
      .finally(() => {
        if (!cancelled) peaksBusy = false;
      });
    return () => {
      cancelled = true;
    };
  });

  /** Level of both channels under the playhead, 0 to 1. */
  const level = $derived.by(() => {
    if (!peaks || sourceDuration <= 0) return [0, 0];
    const bucket = Math.min(peaks.buckets - 1, Math.max(0, Math.floor((currentTimeMs / sourceDuration) * peaks.buckets)));
    return [peaks.peaks[bucket * 2] / 255, peaks.peaks[bucket * 2 + 1] / 255];
  });

  // ------------------------------------------------- kind of picture (I, P, B)
  let pictureKind = $state<PictureKind | null>(null);
  $effect(() => {
    const path = sourcePath;
    const ms = Math.round(currentTimeMs);
    const moving = playing;
    pictureKind = null;
    if (!path || moving) return;
    let cancelled = false;
    // A moment after the playhead rests: ffprobe reads from the key picture before it.
    const timer = setTimeout(() => {
      void unwrap(commands.mediaPictureKind(path, ms))
        .then((kind) => {
          if (!cancelled) pictureKind = kind;
        })
        .catch(() => undefined);
    }, 350);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  });

  // --------------------------------------------------------------------- zoom
  /** 0 shows the whole video; 100 shows single frames. */
  let zoomStep = $state(0);
  let viewWidth = $state(800);
  let scrollLeft = $state(0);
  const FRAME_PX = 12;
  const zoomMax = $derived.by(() => {
    if (sourceDuration <= 0 || viewWidth <= 0) return 1;
    const unitMs = sourceRate ? (1000 * sourceRate.den) / sourceRate.num : 100;
    return Math.max(1, ((sourceDuration / unitMs) * FRAME_PX) / viewWidth);
  });
  const zoom = $derived(Math.pow(zoomMax, zoomStep / 100));
  const trackWidth = $derived(Math.max(viewWidth, Math.round(viewWidth * zoom)));

  onMount(() => {
    let active = true;
    void loadPlaybackSupport().then((support) => {
      if (active) playbackSupport = support;
    });
    const onFullscreenChange = () => {
      videoFullscreen = Boolean(videoEl) && document.fullscreenElement === videoEl;
    };
    document.addEventListener("fullscreenchange", onFullscreenChange);
    return () => {
      active = false;
      document.removeEventListener("fullscreenchange", onFullscreenChange);
    };
  });

  // The lanes follow the size of the window.
  $effect(() => {
    const scroller = scrollerEl;
    if (!scroller) return;
    const observer = new ResizeObserver(() => {
      viewWidth = Math.max(1, scroller.clientWidth);
    });
    observer.observe(scroller);
    viewWidth = Math.max(1, scroller.clientWidth);
    return () => observer.disconnect();
  });

  // The playhead stays in view: after a step, a seek or a change of zoom.
  $effect(() => {
    const scroller = scrollerEl;
    const inner = innerEl;
    const width = trackWidth;
    const at = sourceDuration > 0 ? (currentTimeMs / sourceDuration) * width : 0;
    if (!scroller || !inner || dragging) return;
    // A jump of the zoom changes the width of the track, and a scroll set
    // while the track still has its old width is cut to it. So the track
    // gets its width here, and the scroll right after it. No animation frame
    // and no timer: those do not run while the window is hidden, and the
    // playhead was then left out of view.
    inner.style.width = `${width}px`;
    if (at < scroller.scrollLeft + 24 || at > scroller.scrollLeft + scroller.clientWidth - 24) {
      scroller.scrollLeft = Math.max(0, at - scroller.clientWidth / 2);
      scrollLeft = scroller.scrollLeft;
    }
  });

  $effect(() => {
    const support = playbackSupport;
    const path = sourcePath;
    const token = ++prepareToken;
    previewPath = null;
    videoSrc = null;
    preparing = false;
    playing = false;
    currentTimeMs = 0;
    if (!path || !support?.supported) return;
    preparing = true;
    void (async () => {
      try {
        const prepared = await unwrap(commands.mediaPreparePreview(path));
        const url = await previewUrlFor(prepared);
        if (token === prepareToken) {
          previewPath = prepared;
          videoSrc = url;
        }
      } catch (cause) {
        if (token === prepareToken) localError = messageOf(cause);
      } finally {
        if (token === prepareToken) preparing = false;
      }
    })();
  });

  $effect(() => {
    const video = videoEl;
    const path = previewPath;
    const target = startMs;
    if (!video || !path) return;
    // Dragging the in-point updates startMs on every pointermove. Coalesce the
    // seeks to one per animation frame instead of hammering the decoder.
    if (seekFrame !== null) cancelAnimationFrame(seekFrame);
    seekFrame = requestAnimationFrame(() => {
      seekFrame = null;
      if (!videoEl || !previewPath) return;
      videoEl.currentTime = displaySeconds(target);
      currentTimeMs = target;
    });
    return () => {
      if (seekFrame !== null) {
        cancelAnimationFrame(seekFrame);
        seekFrame = null;
      }
    };
  });

  function onLoadedMetadata() {
    if (!videoEl) return;
    localError = null;
    videoEl.currentTime = displaySeconds(startMs);
    currentTimeMs = startMs;
  }

  function onVideoError() {
    const error = videoEl?.error;
    localError = t("No se pudo cargar el vídeo (código {code}): {detail}. Origen: {source}", {
      code: error?.code ?? "?",
      detail: error?.message || t("sin detalle de WebKit"),
      source: videoEl?.currentSrc || videoSrc || t("desconocido"),
    });
  }

  function onTimeUpdate() {
    if (!videoEl) return;
    const now = Math.round(videoEl.currentTime * 1000);
    // A paused seek lands in the middle of a picture: keep the time that
    // names that picture instead of the middle.
    if (!playing && sourceRate && frameIndexAt(now, sourceRate) === frameIndexAt(currentTimeMs, sourceRate)) return;
    currentTimeMs = now;
    if (playing && currentTimeMs >= endMs) {
      videoEl.pause();
      playing = false;
      currentTimeMs = endMs;
    }
  }

  async function togglePlay() {
    if (!videoEl) return;
    if (playing) {
      videoEl.pause();
      return;
    }
    if (currentTimeMs < startMs || currentTimeMs >= endMs) {
      videoEl.currentTime = startMs / 1000;
      currentTimeMs = startMs;
    }
    try {
      await videoEl.play();
    } catch (cause) {
      localError = messageOf(cause);
    }
  }

  async function toggleVideoFullscreen() {
    if (!videoEl) return;
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else {
        await videoEl.requestFullscreen();
      }
      // An earlier refusal is not the news any more (F-1032).
      if (localError === t("No se pudo poner el vídeo en pantalla completa; prueba de nuevo con un clic.")) localError = null;
    } catch {
      // The browser's own text («Permissions check failed») says nothing to
      // the person (F-1032).
      localError = t("No se pudo poner el vídeo en pantalla completa; prueba de nuevo con un clic.");
    }
  }

  function seek(ms: number) {
    const target = Math.max(0, Math.min(sourceDuration, ms));
    if (videoEl) videoEl.currentTime = displaySeconds(target);
    currentTimeMs = target;
  }

  function stepBy(direction: -1 | 1) {
    seek(stepMs(currentTimeMs, direction, timeStep, sourceRate));
  }

  function setStart(ms: number) {
    if (!episode) return;
    if (!projectStore.setEpisodeTrimStart(episode.id, ms)) {
      showStoreError();
    } else {
      localError = null;
      notice = t("Inicio en {time}.", { time: formatMs(ms) });
    }
  }

  function setEnd(ms: number) {
    if (!episode) return;
    if (!projectStore.setEpisodeTrimEnd(episode.id, ms)) {
      showStoreError();
    } else {
      localError = null;
      notice = t("Fin en {time}.", { time: formatMs(ms) });
    }
  }

  function resetTrim() {
    if (!episode) return;
    projectStore.resetEpisodeTrim(episode.id);
    localError = null;
    notice = t("Recorte restablecido.");
  }

  function markStart() {
    setStart(sourceRate ? frameStartMs(frameIndexAt(currentTimeMs, sourceRate), sourceRate) : currentTimeMs);
  }

  function markEnd() {
    setEnd(
      sourceRate
        ? Math.min(sourceDuration, frameStartMs(frameIndexAt(currentTimeMs, sourceRate) + 1, sourceRate))
        : currentTimeMs,
    );
  }

  function addChapter() {
    if (!episode) return;
    if (projectStore.addChapterAt(episode.id, currentTimeMs)) {
      notice = t("Capítulo añadido.");
      localError = null;
    } else {
      localError = t("No se puede poner un capítulo aquí: tiene que estar dentro del tramo elegido, a más de 1 s de otro capítulo y antes del último medio segundo.");
    }
  }

  // Chapters made by hand are replaced by an automatic set: say so, with
  // the way back (F-1025).
  function replacedNote(before: number, count: number): string {
    return before > 1 && count > 0 ? " " + t("Reemplazan a los {before} capítulos anteriores; Deshacer (Ctrl+Z) los vuelve.", { before }) : "";
  }

  function autoChapters(mode: "5min" | "10min" | "quarters") {
    if (!episode) return;
    const before = episode.chapters.length;
    const count = projectStore.autoChapters(episode.id, mode);
    localError = null;
    notice =
      count > 0
        ? t("{count} capítulos generados.", { count }) + replacedNote(before, count)
        : t("El vídeo dura menos de {minutes} min: los capítulos no cambiaron.", {
            minutes: mode === "10min" ? 10 : 5,
          });
  }

  let detectingScenes = $state(false);

  async function detectScenes() {
    if (!episode || detectingScenes) return;
    detectingScenes = true;
    localError = null;
    const before = episode.chapters.length;
    try {
      const count = await projectStore.sceneChapters(episode.id);
      if (count !== null && count <= 1) notice = t("No se encontraron cambios de escena claros; prueba «Cada 5 min» o añádelos a mano.");
      else if (count !== null) notice = t("{count} capítulos en los cambios de escena.", { count }) + replacedNote(before, count);
      else if (projectStore.error) showStoreError();
    } finally {
      detectingScenes = false;
    }
  }

  function importChapters() {
    if (!episode) return;
    const count = projectStore.importMediaChapters(episode.id);
    if (count > 0) {
      notice = t("Se importaron {count} capítulo(s) del archivo.", { count });
      localError = null;
    } else {
      localError = t("Este vídeo no trae capítulos propios dentro del tramo elegido.");
    }
  }

  function removeChapter(chapter: Chapter_Serialize) {
    if (!episode) return;
    projectStore.removeChapter(episode.id, chapter.id);
  }

  function chapterSourceTime(chapter: Chapter_Serialize): number {
    return episode ? startMs + projectStore.chapterTimeMs(episode, chapter) : 0;
  }

  async function captureThumbnail() {
    if (!episode || !sourcePath) return;
    localError = null;
    try {
      const framePath = await unwrap(
        commands.mediaExtractFrame(sourcePath, Math.max(0, Math.round(currentTimeMs)), null),
      );
      const dataUrl = await unwrap(commands.readImageDataUrl(framePath));
      projectStore.setEpisodeThumbnail(episode.id, framePath, dataUrl);
      projectStore.updateEpisode(episode.id, {
        thumbnailTimeMs: Math.max(0, Math.round(currentTimeMs)),
      });
      notice = t("Miniatura del episodio actualizada.");
    } catch (cause) {
      localError = messageOf(cause);
    }
  }

  /**
   * Shows the store's last error in this screen's notice instead of the
   * top bar, so one mistake leaves one message that the next success clears.
   */
  function showStoreError() {
    localError = projectStore.error;
    notice = null;
    projectStore.error = null;
  }

  // Success messages fade on their own; errors stay until the next success
  // or until closed.
  $effect(() => {
    if (!notice || localError) return;
    const shown = notice;
    const timer = setTimeout(() => {
      if (notice === shown) notice = null;
    }, 4000);
    return () => clearTimeout(timer);
  });

  function formatMs(ms: number): string {
    const totalSeconds = Math.max(0, Math.floor(ms / 1000));
    const hours = Math.floor(totalSeconds / 3600);
    const minutes = Math.floor((totalSeconds % 3600) / 60);
    const seconds = totalSeconds % 60;
    const millis = Math.max(0, Math.round(ms % 1000));
    return `${hours > 0 ? `${String(hours).padStart(2, "0")}:` : ""}${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}.${String(millis).padStart(3, "0")}`;
  }

  function percent(ms: number): number {
    return sourceDuration > 0 ? Math.max(0, Math.min(100, (ms / sourceDuration) * 100)) : 0;
  }

  function timelineMsAt(clientX: number): number {
    if (!trackEl || sourceDuration <= 0) return 0;
    const rect = trackEl.getBoundingClientRect();
    const ratio = rect.width > 0 ? (clientX - rect.left) / rect.width : 0;
    return Math.max(0, Math.min(sourceDuration, Math.round(ratio * sourceDuration)));
  }

  /** Pixels on the track between two moments. */
  function pixelsBetween(a: number, b: number): number {
    return sourceDuration > 0 ? (Math.abs(a - b) / sourceDuration) * trackWidth : Infinity;
  }

  function startTimelineDrag(event: PointerEvent): void {
    if (!episode || !trackEl || event.button !== 0) return;
    // A chapter flag is a button of its own.
    if (event.target instanceof Element && event.target.closest("button")) return;
    const ms = timelineMsAt(event.clientX);
    const toStart = pixelsBetween(ms, startMs);
    const toEnd = pixelsBetween(ms, endMs);
    // A cut point is taken within 10 px of it, at any zoom.
    if (toStart <= 10 && toStart <= toEnd) {
      dragging = "in";
    } else if (toEnd <= 10) {
      dragging = "out";
    } else {
      dragging = "playhead";
      seek(snapMs(ms, timeStep, sourceRate));
    }
    trackEl.setPointerCapture(event.pointerId);
    dragX = event.clientX;
    clearInterval(dragTimer);
    dragTimer = setInterval(scrollAtTheEdge, 40);
  }

  /** Where the pointer of the drag is, and the timer that scrolls the lanes
   *  while it rests near an edge (a pointer that does not move sends nothing). */
  let dragX = 0;
  let dragTimer: ReturnType<typeof setInterval> | undefined;
  onDestroy(() => clearInterval(dragTimer));

  function scrollAtTheEdge(): void {
    const scroller = scrollerEl;
    if (!dragging || !scroller || trackWidth <= viewWidth) return;
    const box = scroller.getBoundingClientRect();
    const before = scroller.scrollLeft;
    if (dragX > box.right - 24) scroller.scrollLeft += 16;
    else if (dragX < box.left + 24) scroller.scrollLeft -= 16;
    if (scroller.scrollLeft !== before) {
      scrollLeft = scroller.scrollLeft;
      dragTo(dragX);
    }
  }

  function moveTimelineDrag(event: PointerEvent): void {
    if (!dragging) return;
    dragX = event.clientX;
    dragTo(dragX);
  }

  /** Moves what is being dragged to the moment under `clientX`. */
  function dragTo(clientX: number): void {
    const ms = Math.max(0, Math.min(sourceDuration, snapMs(timelineMsAt(clientX), timeStep, sourceRate)));
    if (dragging === "in") {
      // The furthest start the project accepts, on a frame when there is a grid.
      const limit = Math.max(0, endMs - 500);
      setStart(Math.min(ms, sourceRate ? frameStartMs(frameIndexAt(limit, sourceRate), sourceRate) : limit));
    } else if (dragging === "out") {
      // The nearest end it accepts: more than half a second after the start.
      const limit = startMs + 501;
      const nearest = sourceRate ? frameStartMs(frameIndexAt(limit, sourceRate) + 1, sourceRate) : limit;
      setEnd(Math.max(ms, Math.min(sourceDuration, nearest)));
    } else {
      seek(ms);
    }
  }

  function endTimelineDrag(event: PointerEvent): void {
    dragging = null;
    clearInterval(dragTimer);
    if (trackEl?.hasPointerCapture(event.pointerId)) {
      trackEl.releasePointerCapture(event.pointerId);
    }
  }

  function onTimelineKeydown(event: KeyboardEvent): void {
    if (event.key === "ArrowLeft") {
      event.preventDefault();
      stepBy(-1);
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      stepBy(1);
    } else if (event.key === "Home") {
      event.preventDefault();
      seek(startMs);
    } else if (event.key === "End") {
      event.preventDefault();
      seek(endMs);
    }
  }

  // ---------------------------------------------------------------- the ruler
  const TICK_STEPS_MS = [100, 500, 1_000, 5_000, 10_000, 30_000, 60_000, 120_000, 300_000, 600_000, 1_800_000, 3_600_000];
  /** Marks of the part of the ruler in view (and a little around it). */
  const ticks = $derived.by(() => {
    if (sourceDuration <= 0 || trackWidth <= 0) return [];
    const msPerPx = sourceDuration / trackWidth;
    // A mark about every 90 px.
    const step = TICK_STEPS_MS.find((value) => value / msPerPx >= 90) ?? TICK_STEPS_MS[TICK_STEPS_MS.length - 1];
    const from = Math.max(0, Math.floor(((scrollLeft - 200) * msPerPx) / step));
    const to = Math.min(Math.floor(sourceDuration / step), Math.ceil(((scrollLeft + viewWidth + 200) * msPerPx) / step));
    const marks: Array<{ ms: number; label: string }> = [];
    for (let index = from; index <= to; index += 1) {
      const ms = index * step;
      marks.push({ ms, label: step < 1_000 ? formatMs(ms) : formatDuration(ms) });
    }
    return marks;
  });

  // ------------------------------------------------- the outline of the sound
  // Only the part in view is drawn: at full zoom the track is far wider than
  // any canvas could be.
  $effect(() => {
    const canvas = waveEl;
    const data = peaks;
    const width = viewWidth;
    const offset = scrollLeft;
    const total = trackWidth;
    const from = startMs;
    const to = endMs;
    const duration = sourceDuration;
    // Redrawn when the theme or the interface change the colours.
    void [ui.theme, ui.interface];
    if (!canvas) return;
    const ratio = window.devicePixelRatio || 1;
    const height = WAVE_HEIGHT;
    canvas.width = Math.max(1, Math.round(width * ratio));
    canvas.height = Math.max(1, Math.round(height * ratio));
    const context = canvas.getContext("2d");
    if (!context) return;
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    context.clearRect(0, 0, width, height);
    if (!data || duration <= 0) return;
    const style = getComputedStyle(canvas);
    const inside = style.getPropertyValue("--m-ok").trim() || "#45c08a";
    const outside = style.getPropertyValue("--m-line").trim() || "#3a3f47";
    const middle = height / 2;
    for (let x = 0; x < width; x += 1) {
      const ms = ((offset + x + 0.5) / total) * duration;
      const bucket = Math.min(data.buckets - 1, Math.max(0, Math.floor((ms / duration) * data.buckets)));
      const left = (data.peaks[bucket * 2] / 255) * (middle - 1);
      const right = (data.peaks[bucket * 2 + 1] / 255) * (middle - 1);
      context.fillStyle = ms >= from && ms <= to ? inside : outside;
      // Left channel upwards, right channel downwards; silence is a thin line.
      context.fillRect(x, middle - Math.max(0.5, left), 1, Math.max(0.5, left) + Math.max(0.5, right));
    }
  });
</script>

<section class="edit">
  {#if episode}
    <header class="m-head bar">
      <span class="m-chip m-chip-blue">E{episode.number}</span>
      <span class="title">{episode.title}</span>
      <span class="m-sub">{t("Fuente")} {formatDuration(sourceDuration)}</span>
      <span class="trim">{t("Recorte")} {formatDuration(effectiveMs)}</span>
      <span class="m-grow"></span>
      <button type="button" class="m-btn m-btn-sm" onclick={resetTrim}>{t("Restablecer")}</button>
    </header>

    {#if localError || notice}
      <!-- Floats over the picture so showing or hiding it never moves the layout. -->
      <div class={`say m-note ${localError ? "m-note-bad" : "m-note-ok"}`} role={localError ? "alert" : "status"}>
        <span>{localError ?? notice}</span>
        <button
          type="button"
          class="m-x"
          onclick={() => {
            localError = null;
            notice = null;
          }}
          aria-label={t("Cerrar")}
        >
          <MIcon name="close" size={14} />
        </button>
      </div>
    {/if}
  {/if}

  <div class="work">
    {#if left}<div class="side">{@render left()}</div>{/if}
  {#if !episode}
    <div class="empty">
      {#if projectStore.episodes.length === 0}
        <div class="start">
          <MIcon name="film" size={40} />
          <h2>{t("Empieza añadiendo tus vídeos")}</h2>
          <p>{t("Cada vídeo será un episodio del disco. Después eliges una plantilla de menú y produces el disco.")}</p>
          <div class="start-buttons">
            <button type="button" class="m-btn m-btn-go m-btn-lg" onclick={() => importAndAdd()}>
              <MIcon name="importFile" />{t("Importar vídeos…")}
            </button>
            <button type="button" class="m-btn m-btn-lg" onclick={() => ui.open("slideshow")}>
              <MIcon name="image" />{t("Presentación de fotos")}
            </button>
            <button type="button" class="m-btn m-btn-lg" onclick={() => ui.open("join")}>
              <MIcon name="film" />{t("Unir vídeos…")}
            </button>
          </div>
          <p>{t("También puedes arrastrar los archivos a esta ventana.")}</p>
        </div>
      {:else}
        <div class="start">
          <h2>{t("Selecciona un episodio")}</h2>
          <p>{t("Elige un episodio en la columna de la derecha, o un vídeo en los medios, para recortarlo y marcar capítulos.")}</p>
        </div>
      {/if}
    </div>
  {:else}
    <div class="view">
      <!-- A TV-shaped frame: the video never sets the height, so vertical or
           odd-sized sources show with bars, as the disc will. -->
      <div class="screen">
        {#if playbackSupport === null}
          <p class="msg">{t("Comprobando soporte de reproducción…")}</p>
        {:else if !playbackSupport.supported}
          {#if thumbnail}<img src={thumbnail} alt="" class="ghost" />{/if}
          <div class="nosupport">
            <b>{t("Vista previa de vídeo no disponible")}</b>
            <p>{playbackSupport.detail}</p>
            {#if playbackSupport.installHint}<code>{playbackSupport.installHint}</code>{/if}
            <p>{t("Puedes recortar, añadir capítulos y capturar fotogramas igualmente.")}</p>
          </div>
        {:else if videoSrc}
          <video
            bind:this={videoEl}
            src={videoSrc}
            preload="metadata"
            playsinline
            controls={videoFullscreen}
            onloadedmetadata={onLoadedMetadata}
            onerror={onVideoError}
            ontimeupdate={onTimeUpdate}
            onplay={() => (playing = true)}
            onpause={() => (playing = false)}
            onended={() => (playing = false)}
          >
            <track kind="captions" />
          </video>
        {:else}
          <p class="msg">{preparing ? t("Preparando vista previa…") : t("Sin vista previa disponible")}</p>
        {/if}
      </div>
      <div
        class="meter"
        role="meter"
        aria-label={t("Nivel de audio")}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(Math.max(level[0], level[1]) * 100)}
      >
        <i style={`height: ${Math.round(level[0] * 100)}%`}></i>
        <i style={`height: ${Math.round(level[1] * 100)}%`}></i>
      </div>
    </div>
  {/if}
    {#if right}<div class="side">{@render right()}</div>{/if}
  </div>

  {#if episode}
    <div class="deck">
      <div class="keys">
        <button type="button" class="m-btn m-btn-icon key" onclick={() => seek(startMs)} title={t("Ir al inicio del recorte")} aria-label={t("Ir al inicio del recorte")}>
          <MIcon name="toStart" />
        </button>
        <button type="button" class="m-btn m-btn-icon key" onclick={() => stepBy(-1)} title={t("Retroceder un paso")} aria-label={t("Retroceder un paso")}>
          <MIcon name="stepBack" />
        </button>
        <button type="button" class="m-btn m-btn-go key play" onclick={togglePlay} disabled={!videoSrc} title={playing ? t("Pausa") : t("Reproducir")} aria-label={playing ? t("Pausa") : t("Reproducir")}>
          <MIcon name={playing ? "pause" : "play"} />
        </button>
        <button type="button" class="m-btn m-btn-icon key" onclick={() => stepBy(1)} title={t("Avanzar un paso")} aria-label={t("Avanzar un paso")}>
          <MIcon name="stepFwd" />
        </button>
        <button type="button" class="m-btn m-btn-icon key" onclick={() => seek(endMs)} title={t("Ir al fin del recorte")} aria-label={t("Ir al fin del recorte")}>
          <MIcon name="toEnd" />
        </button>
      </div>
      <div class="clock">
        <strong>{formatMs(currentTimeMs)}</strong>
        {#if currentFrame !== null}<span>{t("fotograma {n}", { n: currentFrame })}</span>{/if}
        <span class="kind">{pictureKind ? t("imagen {kind}", { kind: pictureKind.toUpperCase() }) : ""}</span>
      </div>
      <div class="keys end">
        <button type="button" class="m-btn m-btn-icon key mark" onclick={markStart} title={t("Marcar inicio")} aria-label={t("Marcar inicio")}>
          <MIcon name="markIn" />
        </button>
        <button type="button" class="m-btn m-btn-icon key mark" onclick={markEnd} title={t("Marcar fin")} aria-label={t("Marcar fin")}>
          <MIcon name="markOut" />
        </button>
        <button type="button" class="m-btn m-btn-icon key mark" onclick={addChapter} title={t("Añadir capítulo aquí")} aria-label={t("Añadir capítulo aquí")}>
          <MIcon name="flag" />
        </button>
        <button type="button" class="m-btn m-btn-icon key" onclick={captureThumbnail} disabled={!sourcePath} title={t("Usar este fotograma como miniatura del episodio en los menús")} aria-label={t("Miniatura")}>
          <MIcon name="image" />
        </button>
        <button type="button" class="m-btn m-btn-icon key" onclick={toggleVideoFullscreen} disabled={!videoSrc} title={videoFullscreen ? t("Salir de pantalla completa") : t("Pantalla completa del vídeo")} aria-label={t("Pantalla completa del vídeo")}>
          <MIcon name="full" />
        </button>
      </div>
    </div>

    <div class="lanes">
      <div class="names">
        <span class="m-num">{formatDuration(sourceDuration)}</span>
        <span>{t("Imagen")}</span>
        <span>{t("Sonido")}</span>
        <span>{t("Capítulos")} {episode.chapters.length}</span>
      </div>
      <div class="scroller" bind:this={scrollerEl} onscroll={() => (scrollLeft = scrollerEl?.scrollLeft ?? 0)}>
        <div class="inner" bind:this={innerEl} style={`width: ${trackWidth}px`}>
        <!-- The chapter flags are buttons: they stay outside the slider. -->
        <div
          bind:this={trackEl}
          class="track"
          role="slider"
          tabindex="0"
          aria-label={t("Línea de tiempo de recorte")}
          aria-valuemin={0}
          aria-valuemax={sourceDuration}
          aria-valuenow={currentTimeMs}
          aria-valuetext={currentFrame !== null
            ? `${formatMs(currentTimeMs)}, ${t("fotograma {n}", { n: currentFrame })}`
            : formatMs(currentTimeMs)}
          onpointerdown={startTimelineDrag}
          onpointermove={moveTimelineDrag}
          onpointerup={endTimelineDrag}
          onpointercancel={endTimelineDrag}
          onkeydown={onTimelineKeydown}
        >
          <div class="lane ruler">
            {#each ticks as tick (tick.ms)}
              <span style={`left: ${percent(tick.ms)}%`}>{tick.label}</span>
            {/each}
          </div>
          <div class="lane picture">
            <div class="strip">
              {#each filmstrip as frame}
                <div>{#if frame}<img src={frame} alt="" draggable="false" />{/if}</div>
              {/each}
            </div>
            <div class="cut" style={`left: 0; width: ${percent(startMs)}%`}></div>
            <div class="cut" style={`right: 0; width: ${Math.max(0, 100 - percent(endMs))}%`}></div>
            <span class="handle in" style={`left: ${percent(startMs)}%`} aria-hidden="true"></span>
            <span class="handle out" style={`left: ${percent(endMs)}%`} aria-hidden="true"></span>
          </div>
          <div class="lane sound">
            <!-- As wide as the part in view and moved along with the scroll:
                 the drawing is always of what is on screen. -->
            <canvas
              bind:this={waveEl}
              class="wave"
              style={`width: ${viewWidth}px; transform: translateX(${scrollLeft}px)`}
              aria-hidden="true"
            ></canvas>
            {#if !soundSource}
              <span class="soundnote" style={`width: ${viewWidth}px; transform: translateX(${scrollLeft}px)`}>{t("Sin sonido (el disco lleva silencio)")}</span>
            {:else if peaksBusy}
              <span class="soundnote" style={`width: ${viewWidth}px; transform: translateX(${scrollLeft}px)`}>{t("Leyendo el sonido…")}</span>
            {/if}
          </div>
        </div>
          <div class="lane chapters">
            {#each episode.chapters as chapter, index (chapter.id)}
              <span class="flag" style={`left: ${percent(chapterSourceTime(chapter))}%`}>
                <button type="button" class="go" onclick={() => seek(chapterSourceTime(chapter))} title={`${chapter.title}, ${formatMs(chapterSourceTime(chapter))}`}>
                  {index + 1} {chapter.title}
                </button>
                {#if index > 0}
                  <button type="button" class="del" onclick={() => removeChapter(chapter)} title={t("Eliminar capítulo")} aria-label={t("Eliminar capítulo")}>
                    <MIcon name="close" size={11} />
                  </button>
                {/if}
              </span>
            {/each}
          </div>
          <div class="playhead" style={`left: ${percent(currentTimeMs)}%`} aria-hidden="true"></div>
        </div>
      </div>
      <div class="names zoomname"><span>{t("Zoom")}</span></div>
      <div class="zoom">
        <span>{t("todo")}</span>
        <input class="m-range" type="range" min="0" max="100" step="1" bind:value={zoomStep} aria-label={t("Zoom")} disabled={zoomMax <= 1} />
        <span>{t("fotogramas")}</span>
      </div>
    </div>

    <div class="tools">
      <span class="chapters-label" id="edit-step">{t("Paso")}</span>
      <div class="m-seg step" role="group" aria-labelledby="edit-step" title={t("Las flechas, estos botones y los puntos de corte se mueven con este paso")}>
        <button type="button" aria-pressed={timeStep === "frame"} disabled={!sourceRate} onclick={() => setTimeStep("frame")}>{t("Fotograma")}</button>
        <button type="button" aria-pressed={timeStep === "second"} onclick={() => setTimeStep("second")}>{t("Segundo")}</button>
        <button type="button" aria-pressed={timeStep === "minute"} onclick={() => setTimeStep("minute")}>{t("Minuto")}</button>
      </div>
      <label>
        <span>{t("Pista de audio")}</span>
        <select
          class="m-field"
          value={episode.audio[0]?.sourceStream ?? 0}
          disabled={episode.audio.length === 0}
          onchange={(event) => projectStore.setEpisodeAudio(episode.id, Number(event.currentTarget.value))}
        >
          {#each episode.audio as audio}
            <option value={audio.sourceStream}>{audio.label} · {audio.language}</option>
          {:else}
            <!-- A video without sound: the disc gets a silent track. -->
            <option value={0}>{t("Sin sonido (el disco lleva silencio)")}</option>
          {/each}
        </select>
      </label>
      <button type="button" class="m-btn m-btn-sm" onclick={() => (pictureOpen = true)}>
        <MIcon name="image" size={16} />{t("Imagen…")}
      </button>
      <button
        type="button"
        class="m-btn m-btn-sm"
        onclick={() => {
          if (!projectStore.canSearchRepeats) {
            localError = null;
            notice = t("Hacen falta dos episodios de la misma serie con sonido (la intro se reconoce porque se repite), o un vídeo con capítulos que marquen la apertura y el cierre.");
          } else repeatsOpen = true;
        }}
        aria-disabled={!projectStore.canSearchRepeats}
        title={!projectStore.canSearchRepeats ? t("Hacen falta dos episodios de la misma serie con sonido (la intro se reconoce porque se repite), o un vídeo con capítulos que marquen la apertura y el cierre.") : t("Busca la intro y los créditos que se repiten entre episodios para recortarlos")}
      >
        {t("Intro y créditos…")}
      </button>
      <span class="m-grow"></span>
      <span class="chapters-label">{t("Capítulos")}</span>
      <button type="button" class="m-btn m-btn-sm" onclick={() => autoChapters("5min")}>{t("Cada 5 min")}</button>
      <button type="button" class="m-btn m-btn-sm" onclick={() => autoChapters("10min")}>{t("Cada 10 min")}</button>
      <button type="button" class="m-btn m-btn-sm" onclick={() => autoChapters("quarters")}>{t("4 partes")}</button>
      <button type="button" class="m-btn m-btn-sm" onclick={detectScenes} disabled={detectingScenes} title={t("Pone un capítulo en cada cambio de escena")}>
        {detectingScenes ? t("Buscando escenas…") : t("Por escenas")}
      </button>
      <button type="button" class="m-btn m-btn-sm" onclick={importChapters} title={t("Usa los capítulos que ya trae el archivo de vídeo (por ejemplo, un MKV o un MP4 con capítulos).")}>{t("Importar del vídeo")}</button>
    </div>

    {#if pictureOpen}
      <PictureWindow {episode} timeMs={currentTimeMs} onclose={() => (pictureOpen = false)} />
    {/if}
    {#if repeatsOpen}
      <RepeatsWindow onclose={() => (repeatsOpen = false)} />
    {/if}
  {/if}
</section>

<style>
  /* A column: the bar, the picture between the side panels (the only part
     that gives way), then the deck, the lanes and the tools at full width. */
  .edit {
    position: relative;
    display: flex;
    min-width: 0;
    min-height: 0;
    flex: 1 1 0;
    flex-direction: column;
    background: var(--m-frame);
  }
  .edit > :global(*) {
    flex: none;
  }
  .edit > .work {
    display: grid;
    min-height: 0;
    flex: 1 1 0;
    grid-template-columns: auto minmax(0, 1fr) auto;
  }
  .side {
    display: flex;
    min-height: 0;
    overflow: hidden;
  }
  .empty {
    display: grid;
    place-items: center;
    padding: 24px;
  }
  .start {
    display: grid;
    max-width: 520px;
    justify-items: center;
    gap: 8px;
    color: var(--m-muted);
    text-align: center;
  }
  .start h2 {
    margin: 4px 0 0;
    color: var(--m-text);
    font-size: 18px;
    font-weight: 600;
  }
  .start p {
    margin: 0;
  }
  .start-buttons {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
    margin: 8px 0;
  }
  .bar {
    min-width: 0;
  }
  .bar .title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bar .trim {
    color: var(--m-blue-text);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .say {
    position: absolute;
    top: 40px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 30;
    max-width: min(520px, calc(100% - 24px));
    align-items: center;
    margin: 0;
    box-shadow: var(--m-shadow);
  }
  .view {
    display: grid;
    min-height: 0;
    grid-template-columns: minmax(0, 1fr) 22px;
    gap: 8px;
    padding: 8px;
    background: var(--m-well);
  }
  .screen {
    position: relative;
    display: grid;
    min-height: 0;
    place-items: center;
    overflow: hidden;
    /* The picture is always shown on black, in both themes. */
    background: #000000;
    color: #ffffffbf;
  }
  .screen video,
  .screen .ghost {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .screen .ghost {
    opacity: 0.25;
  }
  .msg {
    margin: 0;
    font-size: 12px;
  }
  .nosupport {
    position: relative;
    max-width: 440px;
    padding: 14px;
    border: 1px solid var(--m-amber);
    border-radius: 5px;
    background: var(--m-panel);
    color: var(--m-muted);
    text-align: center;
  }
  .nosupport b {
    color: var(--m-amber);
  }
  .nosupport p {
    margin: 6px 0 0;
  }
  .nosupport code {
    display: block;
    margin-top: 8px;
    padding: 4px 8px;
    border-radius: 3px;
    background: var(--m-well);
    color: var(--m-text);
    overflow-wrap: anywhere;
    text-align: left;
  }
  .meter {
    display: grid;
    grid-template-columns: 1fr 1fr;
    align-items: end;
    gap: 3px;
    padding: 2px;
    border: 1px solid var(--m-btn-edge);
    border-radius: 3px;
    background: var(--m-panel);
  }
  .meter i {
    display: block;
    min-height: 1px;
    border-radius: 1px;
    background: var(--m-ok);
  }
  .deck {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    gap: 12px;
    padding: 6px 8px;
    border-top: 1px solid var(--m-edge);
    border-bottom: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .keys {
    display: flex;
    min-width: 0;
    align-items: center;
    gap: 6px;
  }
  .keys.end {
    justify-content: flex-end;
  }
  .key {
    width: 36px;
    height: 32px;
  }
  .key.play {
    width: 50px;
    padding: 0;
  }
  .key.mark {
    color: var(--m-amber);
  }
  .step {
    flex: none;
  }
  .clock {
    display: flex;
    align-items: baseline;
    gap: 12px;
    padding: 4px 14px;
    border: 1px solid var(--m-btn-edge);
    border-radius: 4px;
    background: var(--m-well);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .clock strong {
    color: var(--m-amber);
    font-size: 20px;
    font-weight: 600;
    line-height: 1;
  }
  .clock span {
    color: var(--m-muted);
    font-size: 12px;
  }
  .clock .kind {
    min-width: 58px;
  }
  .lanes {
    display: grid;
    grid-template-columns: 104px minmax(0, 1fr);
    background: var(--m-panel);
  }
  .names {
    display: grid;
    grid-template-rows: 22px 44px 38px 26px;
    border-right: 1px solid var(--m-edge);
    color: var(--m-muted);
    font-size: 12px;
  }
  .names span {
    display: flex;
    align-items: center;
    overflow: hidden;
    padding: 0 10px;
    border-bottom: 1px solid var(--m-edge);
    white-space: nowrap;
  }
  .names.zoomname {
    grid-template-rows: 26px;
  }
  .names.zoomname span {
    border-bottom: 0;
  }
  /* The lanes scroll with the zoom, the playhead and the drags; the bar of
     the system is hidden because its height differs between systems. */
  .scroller {
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
  }
  .scroller::-webkit-scrollbar {
    display: none;
  }
  .inner {
    position: relative;
  }
  .track {
    display: grid;
    grid-template-rows: 22px 44px 38px;
    cursor: crosshair;
    touch-action: none;
    user-select: none;
  }
  .lane.chapters {
    height: 26px;
  }
  .lane {
    position: relative;
    overflow: hidden;
    border-bottom: 1px solid var(--m-edge);
    background: var(--m-well);
  }
  .ruler span {
    position: absolute;
    top: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    padding-left: 4px;
    border-left: 1px solid var(--m-line);
    color: var(--m-muted);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    pointer-events: none;
    white-space: nowrap;
  }
  .strip {
    position: absolute;
    inset: 0;
    display: flex;
    pointer-events: none;
  }
  .strip div {
    min-width: 0;
    height: 100%;
    flex: 1 1 0;
    overflow: hidden;
    background: #000000;
  }
  .strip img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  /* Outside the cut: dimmed. */
  .cut {
    position: absolute;
    top: 0;
    bottom: 0;
    background: rgba(11, 12, 14, 0.7);
    pointer-events: none;
  }
  .handle {
    position: absolute;
    top: 0;
    bottom: 0;
    z-index: 2;
    width: 8px;
    background: var(--m-amber);
    cursor: ew-resize;
  }
  /* Both handles are drawn inside the part that is kept, so they show at
     the ends of the lane too. */
  .handle.in {
    border-radius: 3px 0 0 3px;
  }
  .handle.out {
    border-radius: 0 3px 3px 0;
    transform: translateX(-100%);
  }
  /* The outline and its note share one cell and stay in view while the
     track scrolls under them. */
  .lane.sound {
    display: grid;
    justify-items: start;
  }
  .wave,
  .soundnote {
    grid-area: 1 / 1;
    justify-self: start;
    height: 37px;
    pointer-events: none;
  }
  .wave {
    display: block;
  }
  .soundnote {
    display: flex;
    align-items: center;
    padding-left: 10px;
    color: var(--m-muted);
    font-size: 12px;
    pointer-events: none;
  }
  .flag {
    position: absolute;
    top: 3px;
    display: flex;
    height: 20px;
    max-width: 180px;
    align-items: center;
    border: 1px solid var(--m-btn-edge);
    border-left: 2px solid var(--m-amber);
    border-radius: 0 3px 3px 0;
    background: var(--m-raised);
    font-size: 11px;
  }
  .flag .go {
    min-width: 0;
    overflow: hidden;
    padding: 0 6px;
    color: var(--m-text);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .flag .del {
    display: none;
    width: 18px;
    height: 18px;
    place-items: center;
    color: var(--m-muted);
  }
  .flag:hover .del,
  .flag:focus-within .del {
    display: grid;
  }
  .flag .del:hover {
    color: var(--m-danger);
  }
  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    z-index: 3;
    width: 2px;
    margin-left: -1px;
    background: var(--m-text);
    pointer-events: none;
  }
  .zoom {
    display: flex;
    height: 26px;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
    color: var(--m-muted);
    font-size: 12px;
  }
  .zoom .m-range {
    flex: 1 1 0;
  }
  .tools {
    display: flex;
    min-width: 0;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 8px;
    padding: 6px 8px;
    border-top: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .tools label {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--m-muted);
  }
  .tools .m-field {
    width: auto;
    max-width: 200px;
    height: 26px;
  }
  .chapters-label {
    color: var(--m-muted);
  }
</style>
