<!--
  The preview of the modern interface (version 1 of the mock-up): a large
  TV and, on the right, a drawn remote with the focus; the warnings and the
  map of the disc are folded. The navigation and playback logic is the one
  of the classic simulator, copied unchanged so that the classic screen
  stays as it is.
-->
<script lang="ts">
  import MIcon from "./MIcon.svelte";
  import { t } from "../i18n/index.svelte";
  import { localizeDiagnostic } from "../i18n/diagnostics";
  import { onDestroy, onMount } from "svelte";
  import {
    commands,
    type Episode_Serialize,
    type NavDirection,
    type NavigationGraph_Serialize,
    type PlaybackSupport_Serialize,
  } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import CanvasStage from "../editor/CanvasStage.svelte";
  import { loadPlaybackSupport, previewUrlFor } from "../playback";
  import { projectStore } from "../stores/project.svelte";
  import { formatDuration } from "../utils/format";

  interface PlaybackItem {
    episodeId: string;
    offsetMs?: number;
  }

  let currentMenuId = $state<string | null>(null);
  let focusId = $state<string | null>(null);
  let graph = $state<NavigationGraph_Serialize | null>(null);
  let graphError = $state<string | null>(null);
  let activation = $state<"highlight" | "select">("highlight");
  let notice = $state<string | null>(null);
  let loading = $state(false);
  let isPlaying = $state(false);
  let playerSrc = $state<string | null>(null);
  let playerStartMs = $state(0);
  let playerEndMs = $state(0);
  let currentTimeMs = $state(0);
  let currentEpisode = $state<Episode_Serialize | null>(null);
  let queue = $state<PlaybackItem[]>([]);
  let queueIndex = $state(0);
  let pendingPlay = false;
  let advanceGuard = false;
  let graphToken = 0;
  let graphTimer: ReturnType<typeof setTimeout> | null = null;
  let activationTimer: ReturnType<typeof setTimeout> | null = null;
  let videoEl: HTMLVideoElement | undefined = $state();
  let tvStageDvd: HTMLDivElement | undefined = $state();
  let tvStageAvchd: HTMLDivElement | undefined = $state();
  let tvFullscreen = $state(false);
  let playbackSupport = $state<PlaybackSupport_Serialize | null>(null);
  const previewCache = new Map<string, string>();

  const project = $derived(projectStore.project);
  const isAvchd = $derived(project?.disc.mode === "avchd");
  const isBluRay = $derived(
    project?.disc.capacity === "bd25" || project?.disc.capacity === "bd50",
  );
  const discLabel = $derived(isAvchd ? (isBluRay ? "Blu-ray" : "AVCHD") : "DVD");
  // No menus (AVCHD, Blu-ray or DVD): the disc plays the episodes in a row.
  const isContinuous = $derived((project?.menus.length ?? 0) === 0);
  const episodes = $derived(
    [...(project?.episodes ?? [])].sort((a, b) => a.number - b.number),
  );
  const currentMenu = $derived(
    project?.menus.find((menu) => menu.id === currentMenuId) ??
      project?.menus.find((menu) => menu.id === project.rootMenu) ??
      project?.menus[0] ??
      null,
  );
  const backgroundUrl = $derived(
    currentMenu?.background.kind === "static"
      ? projectStore.previewForAsset(currentMenu.background.asset)
      : null,
  );
  const focusButton = $derived(
    currentMenu?.buttons.find((button) => button.id === focusId) ?? null,
  );
  const warnings = $derived(
    (graph?.warnings ?? []).filter((warning) => warning.severity !== "info"),
  );

  // Only serialise the fields that affect menu.navigation(). Reading the whole
  // project inside a synchronous effect made it rerun for every unrelated edit
  // and reset the focus on each pass.
  const graphSignature = $derived.by(() => {
    const menu = currentMenu;
    if (!menu) return "";
    return JSON.stringify({
      id: menu.id,
      canvas: menu.canvas,
      buttons: menu.buttons.map((button) => ({
        id: button.id,
        rect: button.rect,
        enabled: button.enabled,
        navOverride: button.navOverride,
        action: button.action,
      })),
    });
  });

  $effect(() => {
    const signature = graphSignature;
    if (graphTimer) {
      clearTimeout(graphTimer);
      graphTimer = null;
    }
    if (!signature) {
      graphToken += 1;
      graph = null;
      graphError = null;
      focusId = null;
      return;
    }
    graphTimer = setTimeout(() => {
      graphTimer = null;
      void loadGraph();
    }, 120);
  });

  onDestroy(() => {
    if (graphTimer) clearTimeout(graphTimer);
    if (activationTimer) clearTimeout(activationTimer);
  });

  onMount(() => {
    let active = true;
    void loadPlaybackSupport().then((support) => {
      if (active) playbackSupport = support;
    });
    const onFullscreenChange = () => {
      tvFullscreen = Boolean(document.fullscreenElement);
    };
    document.addEventListener("fullscreenchange", onFullscreenChange);
    return () => {
      active = false;
      document.removeEventListener("fullscreenchange", onFullscreenChange);
    };
  });

  onMount(() => {
    const handler = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (target && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;
      // A window on top (the guide, F1) takes the keys: Escape closes it,
      // not the preview (F-793).
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
      if (event.key === "Escape" && tvFullscreen) {
        // Deja que el navegador salga de fullscreen sin disparar goBack.
        return;
      }
      if (event.key === "Escape" || event.key === "Backspace") {
        event.preventDefault();
        goBack();
        return;
      }
      if (playerSrc) {
        if (event.key === " ") {
          event.preventDefault();
          void togglePause();
        } else if (event.key === "ArrowLeft") {
          event.preventDefault();
          seekPlayer(-5_000);
        } else if (event.key === "ArrowRight") {
          event.preventDefault();
          seekPlayer(5_000);
        }
        return;
      }
      if (!currentMenu) return;
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        activateFocus();
        return;
      }
      const direction = keyDirection(event.key);
      if (direction) {
        event.preventDefault();
        navigate(direction);
      }
    };
    window.addEventListener("keydown", handler);
    return () => {
      window.removeEventListener("keydown", handler);
      if (activationTimer) clearTimeout(activationTimer);
    };
  });

  async function loadGraph() {
    const menu = currentMenu;
    const token = ++graphToken;
    graphError = null;
    if (!menu) {
      graph = null;
      focusId = null;
      return;
    }
    const previousFocus = graph?.menuId === menu.id ? focusId : null;
    try {
      const result = await commands.menuNavigation(menu, null);
      if (token !== graphToken) return;
      graph = result;
      focusId =
        previousFocus && result.nodes.some((node) => node.button === previousFocus)
          ? previousFocus
          : (result.defaultFocus ?? result.nodes[0]?.button ?? null);
      activation = "highlight";
    } catch (cause) {
      if (token === graphToken) graphError = messageOf(cause);
    }
  }

  /**
   * After changing menu (or coming back to the same one), focus its first
   * button like a player does; without focus the remote did nothing.
   */
  function resetFocus() {
    activation = "highlight";
    if (graph && graph.menuId === currentMenuId) {
      focusId = graph.defaultFocus ?? graph.nodes[0]?.button ?? null;
    } else {
      focusId = null;
      refreshGraph();
    }
  }

  function refreshGraph() {
    if (graphTimer) {
      clearTimeout(graphTimer);
      graphTimer = null;
    }
    void loadGraph();
  }

  function keyDirection(key: string): NavDirection | null {
    if (key === "ArrowUp") return "up";
    if (key === "ArrowDown") return "down";
    if (key === "ArrowLeft") return "left";
    if (key === "ArrowRight") return "right";
    return null;
  }

  function navigate(direction: NavDirection) {
    if (!graph || !focusId) return;
    const edge = graph.edges.find(
      (candidate) => candidate.from === focusId && candidate.direction === direction,
    );
    if (!edge) {
      notice = t("Sin salida {direction} desde este botón.", { direction: t(directionLabel(direction)) });
      return;
    }
    focusId = edge.to;
    activation = "highlight";
    notice = null;
  }

  function directionLabel(direction: NavDirection): string {
    return t({ up: "arriba", down: "abajo", left: "izquierda", right: "derecha" }[direction]);
  }

  function actionLabel(kind: string): string {
    switch (kind) {
      case "playEpisode":
        return t("Reproducir episodio");
      case "playAll":
        return t("Reproducir todo");
      case "gotoMenu":
        return t("Ir a menú");
      case "jumpTitleChapter":
        return t("Ir a capítulo");
      case "playFirstPlay":
        return t("Reproducir inicio");
      case "setAudioTrack":
        return t("Cambiar pista de audio");
      case "setSubtitleTrack":
        return t("Elegir subtítulos");
      case "resume":
        return t("Reanudar");
      default:
        return t("Sin acción");
    }
  }

  function activateFocus() {
    if (focusId) activateButton(focusId);
  }

  function activateButton(id: string) {
    const button = currentMenu?.buttons.find((candidate) => candidate.id === id);
    if (!button || !button.enabled) return;
    activation = "select";
    if (activationTimer) clearTimeout(activationTimer);
    activationTimer = setTimeout(() => {
      activation = "highlight";
    }, 180);
    const action = button.action;
    switch (action.kind) {
      case "playEpisode":
        void startQueue([{ episodeId: action.episode }]);
        break;
      case "playAll":
        void startQueue(episodes.map((episode) => ({ episodeId: episode.id })));
        break;
      case "gotoMenu":
        currentMenuId = action.menu;
        resetFocus();
        break;
      case "playFirstPlay": {
        const first = project?.firstPlay;
        const episode = first
          ? project?.episodes.find((item) => item.video === first.asset)
          : episodes[0];
        if (episode) void startQueue([{ episodeId: episode.id }]);
        else notice = t("No hay contenido para el inicio.");
        break;
      }
      case "jumpTitleChapter": {
        const episode = project?.episodes.find((item) => item.id === action.episode);
        const chapter = episode?.chapters[action.chapter];
        const offset = episode && chapter ? projectStore.chapterTimeMs(episode, chapter) : 0;
        if (episode) {
          void startQueue([{ episodeId: episode.id, offsetMs: offset }]);
        } else {
          notice = t("El capítulo no existe.");
        }
        break;
      }
      case "setAudioTrack":
        notice = t("El reproductor usará la pista {track}.", { track: action.track + 1 });
        break;
      case "setSubtitleTrack":
        notice =
          action.track === null
            ? t("El reproductor apagará los subtítulos.")
            : t("El reproductor mostrará el subtítulo {track}.", { track: action.track + 1 });
        break;
      case "resume":
        notice = t("Resume no tiene estado previo en el simulador.");
        break;
      case "noop":
        notice = t("Este botón no tiene acción.");
        break;
    }
  }

  async function startQueue(items: PlaybackItem[]) {
    if (items.length === 0) {
      notice = t("No hay episodios para reproducir.");
      return;
    }
    const support = playbackSupport ?? (await loadPlaybackSupport());
    playbackSupport = support;
    if (!support.supported) {
      notice = `${support.detail}${support.installHint ? ` ${support.installHint}` : ""}`;
      return;
    }
    queue = items;
    queueIndex = 0;
    notice = null;
    await playCurrentItem();
  }

  async function playCurrentItem() {
    const item = queue[queueIndex];
    if (!item || !project) {
      stopPlayback();
      return;
    }
    const episode = project.episodes.find((candidate) => candidate.id === item.episodeId);
    if (!episode) {
      notice = t("El episodio ya no existe.");
      stopPlayback();
      return;
    }
    const path = projectStore.episodeSourcePath(episode);
    if (!path) {
      notice = t("No se puede acceder al archivo del episodio.");
      stopPlayback();
      return;
    }
    loading = true;
    try {
      const prepared =
        previewCache.get(path) ?? (await unwrap(commands.mediaPreparePreview(path)));
      previewCache.set(path, prepared);
      currentEpisode = episode;
      const start = (episode.trimStartMs ?? 0) + (item.offsetMs ?? 0);
      playerStartMs = start;
      playerEndMs = episode.trimEndMs ?? projectStore.episodeSourceDuration(episode);
      currentTimeMs = start;
      const src = await previewUrlFor(prepared);
      if (videoEl && playerSrc === src) {
        videoEl.currentTime = start / 1000;
        await videoEl.play();
        isPlaying = true;
        pendingPlay = false;
      } else {
        playerSrc = src;
        pendingPlay = true;
      }
    } catch (cause) {
      notice = messageOf(cause);
      stopPlayback();
    } finally {
      loading = false;
    }
  }

  function onPlayerLoaded() {
    if (!videoEl) return;
    videoEl.currentTime = playerStartMs / 1000;
    if (pendingPlay) {
      pendingPlay = false;
      void videoEl
        .play()
        .then(() => {
          isPlaying = true;
        })
        .catch((cause) => {
          notice = messageOf(cause);
        });
    }
  }

  function onPlayerTime() {
    if (!videoEl) return;
    currentTimeMs = Math.round(videoEl.currentTime * 1000);
    if (isPlaying && currentTimeMs >= playerEndMs) {
      void advancePlayback();
    }
  }

  async function advancePlayback() {
    if (advanceGuard) return;
    advanceGuard = true;
    videoEl?.pause();
    isPlaying = false;
    if (queueIndex + 1 < queue.length) {
      queueIndex += 1;
      await playCurrentItem();
    } else {
      stopPlayback();
    }
    advanceGuard = false;
  }

  function stopPlayback() {
    videoEl?.pause();
    isPlaying = false;
    playerSrc = null;
    currentEpisode = null;
    queue = [];
    queueIndex = 0;
    currentTimeMs = 0;
    pendingPlay = false;
    loading = false;
  }

  async function togglePause() {
    if (!videoEl) return;
    if (videoEl.paused) {
      if (currentTimeMs >= playerEndMs) videoEl.currentTime = playerStartMs / 1000;
      try {
        await videoEl.play();
        isPlaying = true;
      } catch (cause) {
        notice = messageOf(cause);
      }
    } else {
      videoEl.pause();
      isPlaying = false;
    }
  }

  function seekPlayer(deltaMs: number) {
    if (!videoEl) return;
    const target = Math.max(playerStartMs, Math.min(playerEndMs, currentTimeMs + deltaMs));
    videoEl.currentTime = target / 1000;
    currentTimeMs = target;
  }

  function goBack() {
    if (playerSrc) {
      stopPlayback();
      return;
    }
    if (currentMenu && project && currentMenu.id !== project.rootMenu) {
      currentMenuId = project.rootMenu;
      resetFocus();
      notice = null;
      return;
    }
    notice = t("Ya estás en el menú raíz.");
  }

  function goRoot() {
    if (!project) return;
    stopPlayback();
    currentMenuId = project.rootMenu || project.menus[0]?.id || null;
    resetFocus();
    notice = t("Menú raíz.");
  }

  function goTitle() {
    if (!project) return;
    stopPlayback();
    const titleMenu =
      project.menus.find((menu) => menu.role === "episodeSelect") ??
      project.menus.find((menu) => menu.placement.kind === "vtsm") ??
      null;
    if (!titleMenu) {
      notice = t("Este proyecto no tiene un menú de títulos.");
      return;
    }
    currentMenuId = titleMenu.id;
    resetFocus();
    notice = t("Menú de títulos.");
  }

  async function toggleTvFullscreen() {
    const element = isContinuous ? tvStageAvchd : tvStageDvd;
    if (!element) return;
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else {
        await element.requestFullscreen();
      }
      // An earlier failure is not the news any more (F-1019).
      if (notice === t("No se pudo poner la vista previa en pantalla completa; prueba de nuevo con un clic.")) notice = null;
    } catch {
      // The browser's own text («Permissions check failed») says nothing
      // to the person (F-1016).
      notice = t("No se pudo poner la vista previa en pantalla completa; prueba de nuevo con un clic.");
    }
  }

  function episodeTitle(episode: Episode_Serialize): string {
    return `E${episode.number} · ${episode.title}`;
  }

  function progressPercent(): number {
    const duration = playerEndMs - playerStartMs;
    return duration > 0
      ? Math.max(0, Math.min(100, ((currentTimeMs - playerStartMs) / duration) * 100))
      : 0;
  }

  // The player frames the video like the disc does: the episode's scaling
  // (fit, fill, stretch), its blurred sides, a half turn and mirroring.
  const playerFit = $derived(
    currentEpisode?.scaleMode === "cover" || currentEpisode?.scaleMode === "cropFill"
      ? "object-cover"
      : currentEpisode?.scaleMode === "stretch"
        ? "object-fill"
        : "object-contain",
  );
  let playerBoxWidth = $state(0);
  let playerBoxHeight = $state(0);
  const playerTransform = $derived.by(() => {
    const filters = currentEpisode?.filters;
    const quarter = filters?.rotate === "clockwise" || filters?.rotate === "counterClockwise";
    const parts: string[] = [];
    if (quarter) parts.push("translate(-50%, -50%)");
    // The disc turns the picture first and mirrors it after. CSS applies the
    // list right to left, so with a quarter turn the mirror goes before it.
    if (quarter && filters?.flipHorizontal) parts.push("scaleX(-1)");
    if (filters?.rotate === "clockwise") parts.push("rotate(90deg)");
    if (filters?.rotate === "counterClockwise") parts.push("rotate(-90deg)");
    if (filters?.rotate === "half") parts.push("rotate(180deg)");
    if (!quarter && filters?.flipHorizontal) parts.push("scaleX(-1)");
    const transform = parts.length > 0 ? `transform: ${parts.join(" ")};` : "";
    // A quarter turn swaps the box: the video is laid out tall, then turned.
    return quarter
      ? `left: 50%; top: 50%; right: auto; bottom: auto; width: ${playerBoxHeight}px; height: ${playerBoxWidth}px; ${transform}`
      : transform;
  });
  const playerBackdrop = $derived(
    currentEpisode?.filters?.sideFill === "blur"
      ? projectStore.previewForAsset(currentEpisode.video)
      : null,
  );

  function playEpisodeDirect(episode: Episode_Serialize) {
    void startQueue([{ episodeId: episode.id }]);
  }

  /** Jumps to a menu from the map of the disc. */
  function showMenu(menuId: string) {
    stopPlayback();
    currentMenuId = menuId;
    resetFocus();
    notice = null;
  }
</script>

{#snippet player()}
  <div class="player" bind:clientWidth={playerBoxWidth} bind:clientHeight={playerBoxHeight}>
    {#if playerBackdrop}
      <img src={playerBackdrop} alt="" aria-hidden="true" class="backdrop" />
    {/if}
    <video
      bind:this={videoEl}
      src={playerSrc}
      preload="metadata"
      playsinline
      class="absolute inset-0 h-full w-full {playerFit}"
      style={playerTransform}
      onloadedmetadata={onPlayerLoaded}
      ontimeupdate={onPlayerTime}
      onplay={() => (isPlaying = true)}
      onpause={() => (isPlaying = false)}
      onended={() => void advancePlayback()}
    >
      <track kind="captions" />
    </video>
    {#if currentEpisode}
      <span class="playing">{episodeTitle(currentEpisode)}</span>
    {/if}
  </div>
{/snippet}

{#snippet transport()}
  <div class="transport">
    <button type="button" class="m-btn m-btn-icon" onclick={() => seekPlayer(-5_000)} title={t("5 s atrás")} aria-label={t("5 s atrás")}><MIcon name="stepBack" size={16} /></button>
    <button type="button" class="m-btn m-btn-icon m-btn-go" onclick={togglePause} title={isPlaying ? t("Pausa") : t("Reproducir")} aria-label={isPlaying ? t("Pausa") : t("Reproducir")}>
      <MIcon name={isPlaying ? "pause" : "play"} size={16} />
    </button>
    <button type="button" class="m-btn m-btn-icon" onclick={() => seekPlayer(5_000)} title={t("5 s adelante")} aria-label={t("5 s adelante")}><MIcon name="stepFwd" size={16} /></button>
    <span class="m-prog bar"><i style={`width:${progressPercent()}%`}></i></span>
    <span class="clock">{formatDuration(currentTimeMs - playerStartMs)} / {formatDuration(Math.max(0, playerEndMs - playerStartMs))}</span>
  </div>
  <p class="under">
    {currentEpisode && (currentEpisode.trimStartMs || currentEpisode.trimEndMs !== null) ? t("Reproduciendo solo el rango recortado") : t("Reproduciendo")}
  </p>
{/snippet}

{#snippet remote(floating: boolean)}
  <div class="remote" class:floating>
    <div class="ring-dial">
      <button type="button" class="dir up" onclick={() => navigate("up")} aria-label={t("Arriba")} title={t("Arriba")}><MIcon name="up" size={16} /></button>
      <button type="button" class="dir left" onclick={() => navigate("left")} aria-label={t("Izquierda")} title={t("Izquierda")}><MIcon name="left" size={16} /></button>
      <button type="button" class="dir right" onclick={() => navigate("right")} aria-label={t("Derecha")} title={t("Derecha")}><MIcon name="right" size={16} /></button>
      <button type="button" class="dir down" onclick={() => navigate("down")} aria-label={t("Abajo")} title={t("Abajo")}><MIcon name="down" size={16} /></button>
      <button type="button" class="ok" onclick={activateFocus} title={t("OK")}>{t("OK")}</button>
    </div>
    <div class="keys">
      <button type="button" class="m-btn m-btn-sm" onclick={goRoot} title={t("Ir al menú raíz")}>{t("Menú raíz")}</button>
      <button type="button" class="m-btn m-btn-sm" onclick={goTitle} title={t("Ir al menú de títulos")}>{t("Título")}</button>
      <button type="button" class="m-btn m-btn-sm" onclick={goBack} title={t("Volver")}>{t("Volver")}</button>
      {#if floating}
        <button type="button" class="m-btn m-btn-sm" onclick={toggleTvFullscreen} title={t("Salir de pantalla completa")}>{t("Salir")}</button>
      {/if}
    </div>
  </div>
{/snippet}

<div class="screen">
  <section class="main">
    <header class="m-head">
      <span>{t("Vista previa")}</span>
      {#if isContinuous}
        <span class="m-chip m-chip-blue">{t("Sin menú: reproducción continua")}</span>
      {:else if currentMenu}
        <span class="m-chip">{currentMenu.name}</span>
      {/if}
      <span class="m-chip">{discLabel}</span>
      <span class="m-grow"></span>
      <button type="button" class="m-btn m-btn-sm" onclick={refreshGraph}><MIcon name="refresh" size={14} />{t("Actualizar")}</button>
      <button type="button" class="m-btn m-btn-sm" onclick={toggleTvFullscreen} title={t("Televisor a pantalla completa")}><MIcon name="full" size={14} />{t("Pantalla completa")}</button>
    </header>

    {#if notice || graphError}
      <p class={`m-note ${graphError ? "m-note-bad" : ""}`} role={graphError ? "alert" : "status"}>{graphError ?? notice}</p>
    {/if}
    {#if playbackSupport && !playbackSupport.supported}
      <div class="m-note m-note-warn stack" role="status">
        <b>{t("Reproducción de vídeo no disponible")}</b>
        <span>{playbackSupport.detail}</span>
        {#if playbackSupport.installHint}<code>{playbackSupport.installHint}</code>{/if}
        <span>{t("Los menús, el foco y la navegación siguen funcionando.")}</span>
      </div>
    {/if}

    {#if isContinuous}
      <div class="tvwrap">
        <div class="tv" bind:this={tvStageAvchd}>
          {#if playerSrc}
            {@render player()}
          {:else}
            <div class="idle">
              <b>{t("Sin menú: reproducción continua")}</b>
              <span>{t("Los episodios se reproducen en orden. No hay menú interactivo; usa la lista para empezar y los capítulos se respetan dentro de cada episodio.")}</span>
              <button type="button" class="m-btn m-btn-go" disabled={episodes.length === 0 || playbackSupport?.supported === false}
                onclick={() => void startQueue(episodes.map((episode) => ({ episodeId: episode.id })))}>{t("Reproducir todo")}</button>
            </div>
          {/if}
          {#if tvFullscreen}{@render remote(true)}{/if}
        </div>
      </div>
      {#if playerSrc}{@render transport()}{/if}
    {:else if currentMenu}
      <div class="tvwrap">
        <div class="tv" bind:this={tvStageDvd}>
          {#if playerSrc}
            {@render player()}
          {:else}
            <CanvasStage
              menu={currentMenu}
              backgroundColor={projectStore.menuBackgroundColor}
              backgroundUrl={backgroundUrl}
              thumbnails={projectStore.thumbnailPreviewUrls}
              selectedButtonId={focusId}
              focusButtonId={focusId}
              previewState={activation}
              editable={false}
              showSafeAreas={false}
              showNavigation={projectStore.showNavigation}
              navigationGraph={graph}
              onActivate={(id) => activateButton(id)}
            />
          {/if}
          {#if tvFullscreen}{@render remote(true)}{/if}
        </div>
      </div>
      {#if playerSrc}
        {@render transport()}
      {:else}
        <p class="under">{t("Flechas para navegar · Enter para activar · Retroceso para volver.")}</p>
      {/if}
    {:else}
      <div class="idle">
        <b>{t("Sin menú para simular")}</b>
        <span>{t("Crea un proyecto DVD-Video o Blu-ray/AVCHD para probar la navegación interactiva.")}</span>
      </div>
    {/if}
  </section>

  <aside class="side" aria-label={t("Mando")}>
    <header class="m-head"><span>{t("Mando")}</span><span class="m-sub">{discLabel}</span></header>
    <div class="m-scroll">
      {#if !isContinuous && currentMenu}
        {@render remote(false)}
        <p class="m-say small">{t("OK elige el botón marcado. «Volver» sale del vídeo o vuelve al menú principal.")}</p>
        <h3 class="group">{t("Foco")}</h3>
        {#if focusButton}
          <p class="focus"><b>{focusButton.name}</b><span>{actionLabel(focusButton.action.kind)}</span></p>
        {:else}
          <p class="m-say">{t("Sin botón enfocado")}</p>
        {/if}
        <details class="m-acc" open={warnings.length > 0}>
          <summary>{t("Avisos")}<span>{warnings.length}</span></summary>
          {#if warnings.length === 0}
            <p class="m-say small">{t("Sin avisos de navegación.")}</p>
          {:else}
            <ul class="warns">
              {#each warnings as warning, index (index)}
                <li>{localizeDiagnostic(warning)}</li>
              {/each}
            </ul>
          {/if}
        </details>
      {/if}
      <details class="m-acc" open={isContinuous}>
        <summary>{t("Mapa del disco")}<span>{t("{menus} menús, {episodes} episodios", { menus: project?.menus.length ?? 0, episodes: episodes.length })}</span></summary>
        <ul class="map">
          {#each project?.menus ?? [] as menu (menu.id)}
            <li>
              <button type="button" aria-current={!playerSrc && currentMenu?.id === menu.id ? "true" : undefined} onclick={() => showMenu(menu.id)}>
                <MIcon name="grid" size={14} /><span>{menu.name}</span>
              </button>
            </li>
          {/each}
          {#each episodes as episode (episode.id)}
            <li>
              <button type="button" aria-current={playerSrc && currentEpisode?.id === episode.id ? "true" : undefined}
                disabled={playbackSupport?.supported === false} onclick={() => playEpisodeDirect(episode)}>
                <MIcon name="play" size={14} /><span>{episodeTitle(episode)}</span>
                <small>{formatDuration(projectStore.episodeEffectiveDuration(episode))}</small>
              </button>
            </li>
          {/each}
        </ul>
      </details>
    </div>
  </aside>
</div>

<style>
  .screen {
    display: flex;
    min-width: 0;
    min-height: 0;
    flex: 1 1 0;
  }
  .main {
    display: flex;
    min-width: 0;
    min-height: 0;
    flex: 1 1 0;
    flex-direction: column;
    background: var(--m-frame);
  }
  .main > .m-head,
  .side > .m-head {
    height: 40px;
  }
  .main > :global(.m-note) {
    flex: none;
  }
  .stack {
    flex-direction: column;
    gap: 2px;
  }
  .stack code {
    overflow-wrap: anywhere;
  }
  .tvwrap {
    display: flex;
    min-height: 0;
    flex: 1 1 0;
    padding: 14px 14px 6px;
  }
  .tv {
    position: relative;
    display: flex;
    min-width: 0;
    min-height: 0;
    flex: 1 1 0;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    border: 10px solid #1c1d21;
    border-radius: 14px;
    background: #000000;
    box-shadow: 0 18px 40px rgb(0 0 0 / 0.45);
  }
  .player {
    position: absolute;
    inset: 0;
    overflow: hidden;
  }
  .backdrop {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    opacity: 0.7;
    filter: blur(24px);
    transform: scale(1.1);
  }
  .playing {
    position: absolute;
    top: 8px;
    right: 8px;
    padding: 2px 8px;
    border-radius: 4px;
    background: rgb(0 0 0 / 0.7);
    color: #ffffff;
    font-size: 12px;
  }
  .idle {
    display: grid;
    max-width: 440px;
    flex: 1;
    place-content: center;
    justify-items: center;
    gap: 8px;
    margin: auto;
    padding: 20px;
    color: #c6cad1;
    text-align: center;
  }
  .main > .idle {
    color: var(--m-muted);
  }
  .idle b {
    color: inherit;
    font-size: 14px;
  }
  .transport {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
    padding: 4px 14px 0;
  }
  .bar {
    flex: 1 1 auto;
  }
  .clock {
    color: var(--m-muted);
    font-variant-numeric: tabular-nums;
  }
  .under {
    flex: none;
    margin: 0;
    padding: 4px 14px 10px;
    color: var(--m-muted);
    font-size: 12px;
  }
  .side {
    display: flex;
    width: 280px;
    min-height: 0;
    flex: none;
    flex-direction: column;
    border-left: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .remote {
    display: grid;
    justify-items: center;
    gap: 12px;
    margin: 12px auto;
    padding: 16px 14px;
    width: 200px;
    border: 1px solid var(--m-btn-edge);
    border-radius: 28px;
    background: var(--m-raised);
  }
  .remote.floating {
    position: absolute;
    right: 18px;
    bottom: 18px;
    z-index: 30;
    margin: 0;
    background: rgb(20 22 26 / 0.85);
    color: #ffffff;
  }
  .ring-dial {
    position: relative;
    width: 148px;
    height: 148px;
    border: 1px solid var(--m-btn-edge);
    border-radius: 50%;
    background: var(--m-well);
  }
  .dir {
    position: absolute;
    display: grid;
    width: 36px;
    height: 36px;
    place-items: center;
    border-radius: 50%;
    color: var(--m-text);
  }
  .floating .dir {
    color: #ffffff;
  }
  .dir:hover {
    background: var(--m-blue-soft);
  }
  .up {
    top: 4px;
    left: 56px;
  }
  .down {
    bottom: 4px;
    left: 56px;
  }
  .left {
    top: 56px;
    left: 4px;
  }
  .right {
    top: 56px;
    right: 4px;
  }
  .ok {
    position: absolute;
    top: 44px;
    left: 44px;
    width: 60px;
    height: 60px;
    border: 1px solid var(--m-blue-edge);
    border-radius: 50%;
    background: linear-gradient(var(--m-blue), var(--m-blue-lo));
    color: #ffffff;
    font-weight: 700;
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 4px;
  }
  .group {
    margin: 0;
    padding: 6px 10px 0;
    color: var(--m-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .focus {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 6px 10px 10px;
  }
  .focus span {
    color: var(--m-muted);
    font-size: 12px;
  }
  .small {
    font-size: 12px;
  }
  .warns {
    display: grid;
    gap: 6px;
    margin: 0;
    padding: 6px 10px 10px 26px;
    color: var(--m-amber);
    font-size: 12px;
    line-height: 1.4;
  }
  .map {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 4px 6px 10px;
    list-style: none;
  }
  .map button {
    display: grid;
    width: 100%;
    grid-template-columns: 16px minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px;
    padding: 5px 8px;
    border: 1px solid transparent;
    border-radius: 4px;
    color: var(--m-text);
    text-align: left;
  }
  .map button:hover:not(:disabled) {
    background: var(--m-well);
  }
  .map button:disabled {
    opacity: 0.45;
  }
  .map button[aria-current="true"] {
    border-color: var(--m-blue);
    background: var(--m-blue-soft);
  }
  .map span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .map small {
    color: var(--m-muted);
    font-variant-numeric: tabular-nums;
  }
  .map button[aria-current="true"] small {
    color: var(--m-on-soft);
  }
</style>
