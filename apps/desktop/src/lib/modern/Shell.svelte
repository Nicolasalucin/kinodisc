<script lang="ts">
  import * as actions from "../actions";
  import Inspector from "../components/Inspector.svelte";
  import Lazy from "../components/Lazy.svelte";
  import MediaPanel from "../components/MediaPanel.svelte";
  import StoryboardBar from "../components/StoryboardBar.svelte";
  import { localizeError } from "../i18n/diagnostics";
  import { i18n, LOCALES, t, type Locale } from "../i18n/index.svelte";
  import { projectStore, type StudioMode } from "../stores/project.svelte";
  import MIcon from "./MIcon.svelte";
  import { ui } from "../ui/state.svelte";
  import { openUpdate } from "../ui/updates";
  import DiscMap from "./DiscMap.svelte";
  import { aspectChoosable, CAPACITY_NAME, formatOf } from "./discFormat";
    import EpisodeColumn from "./EpisodeColumn.svelte";
  import JobsWindow from "./JobsWindow.svelte";
  import MediaColumn from "./MediaColumn.svelte";
  import MediaScreen from "./MediaScreen.svelte";
  import { watchPlan } from "./planWatch.svelte";
  import ToolsWindow from "./ToolsWindow.svelte";
  import Welcome from "./Welcome.svelte";
  import Window from "./Window.svelte";

  /**
   * The frame of the modern interface: the top bar with the stages of a disc,
   * the screen of the current stage, the disc strip and the status line. It
   * also holds what the classic header holds besides its buttons: the plan
   * watch, the notices and the tools, queue and history windows.
   *
   * The stages that are not redesigned yet show the classic screen inside
   * this frame, with the modern palette.
   */
  watchPlan();

  const LANGUAGE_NAMES: Record<Locale, string> = {
    es: "Español",
    en: "English",
    pt: "Português",
    fr: "Français",
    de: "Deutsch",
    it: "Italiano",
    ja: "日本語",
  };

  // Screens load on first use.
  const screens = {
    menu: () => import("./MenuScreen.svelte"),
    trim: () => import("./EditScreen.svelte"),
    simulator: () => import("./PreviewScreen.svelte"),
    vmMap: () => import("../components/VmMap.svelte"),
    tracks: () => import("./AudioScreen.svelte"),
    motion: () => import("../components/MotionPanel.svelte"),
    vbr: () => import("./SpaceScreen.svelte"),
  };

  const project = $derived(projectStore.project);
  const hasEpisodes = $derived((project?.episodes.length ?? 0) > 0);

  // The media library takes the place of the edit screen while it is open;
  // another stage or another project closes it.
  let libraryOpen = $state(false);
  $effect(() => {
    if (projectStore.studioMode !== "trim" || !project) libraryOpen = false;
  });

  // The disc settings belong to a project: when it closes, so do they, and
  // they do not come back with the next project.
  $effect(() => {
    if (!project && ui.discSettings) ui.discSettings = false;
  });

  const stages = $derived<Array<{ id: StudioMode; label: string; hint: string; count: number | null; expert: boolean }>>([
    { id: "trim", label: "Vídeos", hint: "Recorte y capítulos", count: project?.episodes.length ?? 0, expert: false },
    { id: "menu", label: "Menú", hint: "Diseño del menú del disco", count: project?.menus.length ?? 0, expert: false },
    { id: "tracks", label: "Audio y subtítulos", hint: "Pistas, idiomas y desfases", count: null, expert: false },
    { id: "vbr", label: "Espacio y calidad", hint: "Curva, prioridad y capacidad", count: null, expert: false },
    { id: "simulator", label: "Vista previa", hint: "Prueba el disco con un mando virtual", count: null, expert: false },
    { id: "motion", label: "Animación", hint: "Menús y botones de vídeo", count: null, expert: true },
    { id: "vmMap", label: "Mapa VM", hint: "Flujo de navegación del DVD", count: null, expert: true },
  ]);

  // An AVCHD/Blu-ray project never runs DVDAuthor or Spumux (the production
  // window applies the same rule).
  const missingTools = $derived(
    (projectStore.toolsReport?.missingRequired ?? []).filter(
      (tool) => !(project?.disc.mode === "avchd" && (tool === "dvdauthor" || tool === "spumux")),
    ),
  );
</script>

{#snippet leftRail()}
  <button type="button" class="rail" onclick={() => (projectStore.leftCollapsed = false)} title={t("Mostrar biblioteca")}>
    <MIcon name="right" size={14} />
    <span>{t("Medios")}</span>
  </button>
{/snippet}

{#snippet rightRail()}
  <button type="button" class="rail right" onclick={() => (projectStore.rightCollapsed = false)} title={t("Mostrar propiedades")}>
    <span class="flip"><MIcon name="right" size={14} /></span>
    <span>{t("Propiedades")}</span>
  </button>
{/snippet}

<!-- The stages that are still the classic screens keep the classic columns. -->
{#snippet leftPanel()}
  {#if projectStore.leftCollapsed}
    {@render leftRail()}
  {:else}
    <MediaPanel />
  {/if}
{/snippet}

{#snippet rightPanel()}
  {#if projectStore.rightCollapsed}
    {@render rightRail()}
  {:else}
    <Inspector />
  {/if}
{/snippet}

<!-- The edit screen has its own: the media as cards and the episode. -->
{#snippet editLeft()}
  {#if projectStore.leftCollapsed}
    {@render leftRail()}
  {:else}
    <MediaColumn onLibrary={() => (libraryOpen = true)} />
  {/if}
{/snippet}

{#snippet editRight()}
  {#if projectStore.rightCollapsed}
    {@render rightRail()}
  {:else}
    <EpisodeColumn />
  {/if}
{/snippet}

<div class="m-app" class:with-project={Boolean(project)}>
  <header class="m-top">
    <div class="m-brand">
      <span class="m-brand-mark" aria-hidden="true"></span>
      {#if project}
        <input
          class="name"
          value={project.name}
          aria-label={t("Nombre del proyecto")}
          oninput={(event) => projectStore.renameProject(event.currentTarget.value)}
        />
        {#if projectStore.dirty}
          <span class="dirty" title={t("Hay cambios sin guardar")}>●</span>
        {/if}
      {:else}
        <span>Kinodisc</span>
      {/if}
    </div>

    {#if project}
      <nav class="m-stages" aria-label={t("Espacios de trabajo")}>
        {#each stages.filter((stage) => projectStore.expertMode || !stage.expert) as stage (stage.id)}
          <button
            type="button"
            class="m-stage"
            title={t(stage.hint)}
            aria-current={projectStore.studioMode === stage.id ? "page" : undefined}
            onclick={() => (projectStore.studioMode = stage.id)}
          >
            {t(stage.label)}{#if stage.count}<small>{stage.count}</small>{/if}
          </button>
        {/each}
        <button
          type="button"
          class="m-stage"
          title={hasEpisodes ? t("Producir disco (Ctrl+R)") : t("Añade al menos un vídeo para producir el disco")}
          aria-current={projectStore.productionOpen ? "page" : undefined}
          disabled={!hasEpisodes}
          onclick={actions.produce}
        >
          {t("Producir disco")}
        </button>
      </nav>
      <span class="m-grow"></span>
      <button
        type="button"
        class="badge"
        title={t("Ajustes del disco")}
        aria-label={`${t("Ajustes del disco")}: ${CAPACITY_NAME[project.disc.capacity]} · ${formatOf(project.disc)}`}
        onclick={() => ui.open("discSettings")}
      >
        <span class="gear" aria-hidden="true"><MIcon name="sliders" size={14} /></span>
        <i class="what">{t("Ajustes del disco")}:</i>
        <b>{CAPACITY_NAME[project.disc.capacity]}</b>
        <span>{formatOf(project.disc)}</span>
        {#if aspectChoosable(project.disc)}
          <span>{project.disc.aspect === "sixteenNine" ? "16:9" : "4:3"}</span>
        {/if}
      </button>
      <button type="button" class="m-btn m-btn-icon" onclick={actions.undo} disabled={!projectStore.canUndo} title={t("Deshacer (Ctrl+Z)")} aria-label={t("Deshacer")}>
        <MIcon name="undo" size={16} />
      </button>
      <button type="button" class="m-btn m-btn-icon" onclick={actions.redo} disabled={!projectStore.canRedo} title={t("Rehacer (Ctrl+Y)")} aria-label={t("Rehacer")}>
        <MIcon name="redo" size={16} />
      </button>
      <button type="button" class="m-btn m-btn-icon" onclick={actions.saveProject} title={t("Guardar (Ctrl+S)")} aria-label={t("Guardar")}>
        <MIcon name="save" size={16} />
      </button>
      <button type="button" class="m-btn m-btn-icon" onclick={() => (projectStore.guideOpen = !projectStore.guideOpen)} title={t("Guía paso a paso (F1)")} aria-label={t("Guía")}>
        <MIcon name="help" size={16} />
      </button>
    {:else}
      <span class="m-grow"></span>
      <button type="button" class="m-btn" onclick={() => (projectStore.guideOpen = true)}>
        <MIcon name="help" size={16} />{t("Guía paso a paso")}
      </button>
      <select
        class="m-field language"
        value={i18n.locale}
        aria-label={t("Idioma")}
        onchange={(event) => void i18n.setLocale(event.currentTarget.value as Locale)}
      >
        {#each LOCALES as locale (locale.id)}
          <option value={locale.id}>{LANGUAGE_NAMES[locale.id]}</option>
        {/each}
      </select>
      <button type="button" class="m-btn" onclick={() => ui.open("about")}>{t("Acerca de Kinodisc")}</button>
    {/if}

    <!-- Notices float under the top bar instead of pushing the screen down;
         the success notice fades by itself, errors stay until closed. -->
    {#if ui.notice && !projectStore.error}
      <div class="toast m-note m-note-ok" role="status">
        <span>{ui.notice}</span>
        <button type="button" class="m-x" onclick={() => (ui.notice = null)} aria-label={t("Cerrar")}><MIcon name="close" size={14} /></button>
      </div>
    {/if}
    {#if projectStore.error}
      <div class="toast m-note m-note-bad" role="alert">
        <span>{localizeError(projectStore.error)}</span>
        <button type="button" class="m-x" onclick={() => (projectStore.error = null)} aria-label={t("Cerrar")}><MIcon name="close" size={14} /></button>
      </div>
    {/if}
  </header>

  {#if !project}
    <Welcome />
  {:else}
    <!-- The main landmark of the window, with the project as its title. -->
    <main class="studio" aria-labelledby="studio-title">
      <h1 id="studio-title" class="m-sr">{project.name}</h1>
      {#if projectStore.studioMode === "trim"}
        <!-- The edit screen lays the side panels out itself: its deck and
             its lanes span the whole window under them. -->
        {#if libraryOpen}
          <MediaScreen onClose={() => (libraryOpen = false)} />
        {:else}
          <Lazy loader={screens.trim} props={{ left: editLeft, right: editRight }} />
        {/if}
      {:else if projectStore.studioMode === "menu"}
        <!-- The menu editor has its own columns: menus, canvas, four tabs. -->
        <Lazy loader={screens.menu} />
      {:else if projectStore.studioMode === "tracks"}
        <Lazy loader={screens.tracks} />
      {:else if projectStore.studioMode === "simulator"}
        <Lazy loader={screens.simulator} />
      {:else if projectStore.studioMode === "vbr"}
        <Lazy loader={screens.vbr} />
      {:else}
      {@render leftPanel()}

      <div class="stage">
        <div class="screen">
          {#if projectStore.studioMode === "vmMap"}
            <Lazy loader={screens.vmMap} />
          {:else if projectStore.studioMode === "motion"}
            <Lazy loader={screens.motion} />
          {/if}
        </div>
        <!-- The classic strip of menus and episodes stays under the stages
             that are still the classic screens; the edit screen has the
             disc strip for the episodes. -->
        <StoryboardBar />
      </div>

      {@render rightPanel()}
      {/if}
    </main>
    <DiscMap />
  {/if}

  <footer class="m-status">
    {#if project}
      <span>
        {t(project.episodes.length === 1 ? "{count} vídeo" : "{count} vídeos", { count: project.episodes.length })},
        {t(project.menus.length === 1 ? "{count} menú" : "{count} menús", { count: project.menus.length })}
      </span>
    {:else}
      <span>{t("También puedes arrastrar un proyecto o tus vídeos a esta ventana.")}</span>
    {/if}
    <span class="m-grow"></span>
    {#if ui.update}
      <button type="button" class="link" onclick={() => void openUpdate()} title={t("Abre la página de la versión nueva en el navegador")}>
        <MIcon name="importFile" size={14} />{t("Kinodisc {version} disponible", { version: ui.update.version })}
      </button>
    {/if}
    <button type="button" class="link" class:warn={missingTools.length > 0} onclick={() => ui.open("doctor")} title={t("Herramientas de disco")}>
      <MIcon name={missingTools.length > 0 ? "warn" : "check"} size={14} />
      {missingTools.length > 0 ? t("Faltan herramientas: revisar") : t("Revisar herramientas")}
    </button>
    {#if project}
      <button type="button" class="link" onclick={() => ui.open("queue")} title={t("La cola de discos y los trabajos hechos")}>
        <MIcon name="queue" size={14} />{t("Trabajos")}
      </button>
      <select
        class="lang"
        value={i18n.locale}
        aria-label={t("Idioma")}
        title={t("Idioma")}
        onchange={(event) => void i18n.setLocale(event.currentTarget.value as Locale)}
      >
        {#each LOCALES as locale (locale.id)}
          <option value={locale.id}>{LANGUAGE_NAMES[locale.id]}</option>
        {/each}
      </select>
    {/if}
  </footer>

  {#if ui.doctor}
    <ToolsWindow onClose={() => (ui.doctor = false)} />
  {/if}
  <!-- The queue and the history are the two tabs of one window. -->
  {#if ui.queue || ui.history}
    <JobsWindow tab={ui.queue ? "queue" : "history"} onClose={() => {
      ui.queue = false;
      ui.history = false;
    }} />
  {/if}
</div>

<style>
  .m-app {
    position: relative;
    flex: 1 1 0;
    grid-template-rows: 48px minmax(0, 1fr) 26px;
  }
  .m-app.with-project {
    grid-template-rows: 48px minmax(0, 1fr) 34px 26px;
  }
  .m-top {
    position: relative;
    z-index: 40;
  }
  .name {
    width: 170px;
    min-width: 70px;
    flex: 0 1 170px;
    padding: 3px 6px;
    border: 1px solid transparent;
    border-radius: 4px;
    outline: none;
    background: transparent;
    color: var(--m-text);
    font-weight: 600;
    text-overflow: ellipsis;
  }
  .name:hover {
    border-color: var(--m-line);
  }
  .name:focus {
    border-color: var(--m-blue);
    background: var(--m-well);
  }
  .dirty {
    color: var(--m-muted);
    font-size: 11px;
  }
  .m-brand {
    min-width: 0;
  }
  .m-stages {
    overflow-x: auto;
    scrollbar-width: none;
  }
  .m-stage small {
    color: inherit;
    font-weight: 400;
    opacity: 0.75;
  }
  .m-stage[aria-current="page"] {
    border-color: var(--m-blue-edge);
    background: linear-gradient(var(--m-blue), var(--m-blue-lo));
    color: #ffffff;
  }
  .m-stage:hover:not(:disabled):not([aria-current="page"]) {
    border-color: var(--m-line);
    filter: brightness(1.08);
  }
  .m-stage:disabled {
    cursor: not-allowed;
    opacity: 0.45;
  }
  .badge {
    display: flex;
    height: 32px;
    flex: none;
    align-items: center;
    overflow: hidden;
    border: 1px solid var(--m-btn-edge);
    border-radius: 5px;
    background: var(--m-well);
    color: var(--m-text);
    font-variant-numeric: tabular-nums;
  }
  .badge:hover {
    border-color: var(--m-line);
  }
  .badge b {
    padding: 0 10px;
  }
  .badge .gear {
    display: flex;
    padding-left: 9px;
    border: 0;
    color: var(--m-muted);
  }
  .badge .what {
    padding-left: 6px;
    color: var(--m-muted);
    font-style: normal;
  }
  .lang {
    height: 20px;
    flex: none;
    padding: 0 4px;
    border: 1px solid var(--m-btn-edge);
    border-radius: 3px;
    background: var(--m-well);
    color: var(--m-muted);
    font-size: 12px;
  }
  .badge span {
    display: flex;
    height: 100%;
    align-items: center;
    padding: 0 9px;
    border-left: 1px solid var(--m-line-soft);
    color: var(--m-muted);
  }
  .language {
    width: auto;
    height: 30px;
    flex: none;
  }
  .toast {
    position: absolute;
    top: 100%;
    left: 50%;
    z-index: 45;
    width: max-content;
    max-width: min(680px, 90vw);
    /* A long error is shown whole: it scrolls instead of being cut. */
    max-height: 40vh;
    align-items: flex-start;
    overflow-y: auto;
    margin: 8px 0 0;
    box-shadow: var(--m-shadow);
    transform: translateX(-50%);
  }
  .toast span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .m-sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }
  .studio {
    display: flex;
    min-height: 0;
    min-width: 0;
  }
  .stage {
    display: flex;
    min-width: 0;
    min-height: 0;
    flex: 1 1 0;
    flex-direction: column;
  }
  .screen {
    display: flex;
    min-height: 0;
    flex: 1 1 0;
  }
  .rail {
    display: flex;
    width: 30px;
    flex: none;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    border-right: 1px solid var(--m-edge);
    background: var(--m-panel);
    color: var(--m-muted);
  }
  .rail.right {
    border-right: 0;
    border-left: 1px solid var(--m-edge);
  }
  .rail:hover {
    color: var(--m-text);
  }
  .rail span:not(.flip) {
    font-size: 12px;
    writing-mode: vertical-rl;
  }
  .flip {
    transform: rotate(180deg);
  }
  .link {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 4px;
    color: var(--m-muted);
  }
  .link:hover {
    color: var(--m-text);
  }
  .link.warn {
    color: var(--m-amber);
  }
  /* Narrow windows (the minimum is 1024 px): the bar keeps one line. */
  @media (max-width: 1240px) {
    .m-stage {
      padding: 0 9px;
    }
    .name {
      flex-basis: 110px;
    }
    .badge span {
      display: none;
    }
  }
  @media (max-width: 1440px) {
    .badge .what {
      display: none;
    }
  }
</style>
