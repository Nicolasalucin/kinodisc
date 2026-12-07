<script lang="ts">
  import { onMount } from "svelte";
  import { commands, type ToolInstallOption } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import * as actions from "../actions";
  import { i18n, t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import MIcon from "./MIcon.svelte";
  import { formatBytes } from "../utils/format";

  // First run: FFmpeg/DVDAuthor are downloaded and checked (SHA-256) by
  // Kinodisc itself; where there is no download, show the one command.
  let toInstall = $state<ToolInstallOption[]>([]);
  let manual = $state<ToolInstallOption[]>([]);
  let installing = $state<string | null>(null);
  let installError = $state<string | null>(null);
  let installed = $state(false);
  let opening = $state<string | null>(null);
  /** Thumbnails of the recent projects, by file path. */
  let thumbs = $state<Record<string, string>>({});

  const totalBytes = $derived(toInstall.reduce((sum, option) => sum + (option.sizeBytes ?? 0), 0));
  const recents = $derived(projectStore.recentProjects);

  onMount(() => {
    void checkTools();
  });

  $effect(() => {
    for (const recent of recents) {
      const path = recent.thumbnailPath;
      if (!path || recent.missing || thumbs[recent.filePath] !== undefined) continue;
      thumbs[recent.filePath] = "";
      void unwrap(commands.readImageDataUrl(path))
        .then((url) => (thumbs[recent.filePath] = url))
        .catch(() => undefined);
    }
  });

  async function checkTools() {
    try {
      const needed = await commands.toolchainNeedsInstall();
      toInstall = needed.length > 0 ? await commands.toolchainInstallOptions(needed) : [];
      const missing = (projectStore.toolsReport?.missingRequired ?? []).map((tool) => String(tool).toLowerCase());
      const missingManual = missing.filter((tool) => !needed.includes(tool));
      manual = missingManual.length > 0
        ? (await commands.toolchainInstallOptions(missingManual)).filter((option) => !option.automatic)
        : [];
    } catch {
      toInstall = [];
    }
  }

  async function installAll() {
    installError = null;
    try {
      for (const option of toInstall) {
        installing = option.tool;
        await unwrap(commands.toolchainInstall(option.tool));
      }
      installed = true;
      toInstall = [];
      await projectStore.refreshToolsDoctor();
    } catch (cause) {
      installError = messageOf(cause);
    } finally {
      installing = null;
    }
  }

  async function openRecent(path: string) {
    opening = path;
    try {
      // The store shows the (localized) error in the notice under the top bar.
      await projectStore.openProject(path);
    } catch {
      await projectStore.refreshRecentProjects();
    } finally {
      opening = null;
    }
  }

  function when(value: string): string {
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return value;
    return date.toLocaleString(i18n.locale, { day: "2-digit", month: "short", hour: "2-digit", minute: "2-digit" });
  }

  function toolName(tool: string): string {
    return tool === "ffmpeg" ? "FFmpeg" : tool === "dvdauthor" ? "DVDAuthor" : tool;
  }
</script>

<main class="welcome">
  <div class="hello">
    <h1>{t("Bienvenido a Kinodisc")}</h1>
    <p>{t("Convierte tus vídeos en un DVD o Blu-ray con menú: importa, diseña el menú, pruébalo y grábalo.")}</p>
  </div>

  {#if toInstall.length > 0}
    <section class="m-note m-note-warn tools">
      <MIcon name="warn" size={20} />
      <div class="welcome-col">
        <b>{t("Falta preparar las herramientas de vídeo")}</b>
        <p>
          {t("Kinodisc usa {tools} para convertir los vídeos. Se descargan una sola vez ({size}) y se comprueba que no hayan sido modificados.", {
            tools: toInstall.map((option) => toolName(option.tool)).join(", "),
            size: formatBytes(totalBytes),
          })}
        </p>
        {#if installError}<p class="bad" role="alert">{installError}</p>{/if}
      </div>
      <button type="button" class="m-btn m-btn-go m-btn-lg" onclick={installAll} disabled={installing !== null}>
        {installing ? t("Descargando {tool}…", { tool: installing }) : t("Descargar y preparar")}
      </button>
    </section>
  {:else if installed}
    <p class="m-note m-note-ok tools" role="status">
      <MIcon name="check" size={16} />{t("Herramientas listas. Ya puedes crear tu primer disco.")}
    </p>
  {/if}
  {#if manual.length > 0}
    <section class="m-note m-note-warn tools">
      <MIcon name="warn" size={20} />
      <div class="welcome-col">
        <b>{t("Instala estas herramientas")}</b>
        <ul>
          {#each manual as option}
            <li>{option.tool}{#if option.hint}: <code>{option.hint}</code>{/if}</li>
          {/each}
        </ul>
      </div>
    </section>
  {/if}

  <div class="two">
    <button type="button" class="big go" onclick={actions.newProject}>
      <MIcon name="plus" size={28} />
      <span><b>{t("Nuevo proyecto")}</b><small>{t("Elige DVD o Blu-ray y añade tus vídeos")}</small></span>
    </button>
    <button type="button" class="big" onclick={actions.openProject}>
      <MIcon name="folder" size={28} />
      <span><b>{t("Abrir proyecto…")}</b><small>{t("Un proyecto o un paquete .kinodisc")}</small></span>
    </button>
  </div>

  <section class="recents" aria-labelledby="recents-title">
    <h2 id="recents-title">{t("Proyectos recientes")}</h2>
    {#if projectStore.recentProjectsError}
      <p class="m-note m-note-warn">
        {t("No se pudieron cargar los proyectos recientes: {error}", { error: projectStore.recentProjectsError })}
      </p>
    {/if}
    {#if recents.length === 0}
      <p class="none">
        {projectStore.recentProjectsBusy ? t("Cargando recientes…") : t("Todavía no hay proyectos recientes.")}
      </p>
    {:else}
      <div class="cards">
        {#each recents as recent (recent.id)}
          <div class="card" class:missing={recent.missing}>
            <button
              type="button"
              class="open"
              onclick={() => void openRecent(recent.filePath)}
              disabled={opening !== null || recent.missing}
              title={recent.missing ? t("No se encuentra el archivo: {path}", { path: recent.filePath }) : recent.filePath}
            >
              <span class="thumb">
                {#if recent.missing}
                  <MIcon name="warn" size={26} />
                {:else if thumbs[recent.filePath]}
                  <img src={thumbs[recent.filePath]} alt="" draggable="false" />
                {:else}
                  <MIcon name="disc" size={30} />
                {/if}
              </span>
              <span class="text">
                <b>{opening === recent.filePath ? t("Abriendo…") : recent.name}</b>
                <small>{recent.missing ? t("No se encuentra") : `${recent.discKind}, ${when(recent.updatedAt)}`}</small>
              </span>
            </button>
            <button
              type="button"
              class="m-x forget"
              onclick={() => void projectStore.forgetRecentProject(recent.filePath)}
              title={t("Quitar de recientes")}
              aria-label={t("Quitar de recientes")}
            >
              <MIcon name="close" size={14} />
            </button>
          </div>
        {/each}
      </div>
    {/if}
  </section>
</main>

<style>
  /* A column that fills the window: only the recent projects scroll. */
  .welcome {
    display: flex;
    min-height: 0;
    flex-direction: column;
    gap: 14px;
    width: 100%;
    max-width: 1180px;
    margin: 0 auto;
    padding: 22px 28px 12px;
    overflow: hidden;
  }
  .welcome > * {
    flex: none;
  }
  .welcome > .recents {
    flex: 1 1 0;
  }
  .hello h1 {
    margin: 0 0 4px;
    font-size: 24px;
    font-weight: 600;
  }
  .hello p {
    margin: 0;
    max-width: 70ch;
    color: var(--m-muted);
    font-size: 14px;
  }
  .tools {
    align-items: center;
    margin: 0;
  }
  .tools .welcome-col {
    min-width: 0;
    flex: 1;
  }
  .tools p,
  .tools ul {
    margin: 2px 0 0;
    color: var(--m-text);
  }
  .tools ul {
    padding-left: 18px;
  }
  .tools code {
    padding: 1px 6px;
    border-radius: 3px;
    background: var(--m-well);
  }
  .bad {
    color: var(--m-danger);
  }
  .two {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }
  .big {
    display: grid;
    grid-template-columns: 34px minmax(0, 1fr);
    align-items: center;
    gap: 12px;
    padding: 14px 16px;
    border: 1px solid var(--m-btn-edge);
    border-radius: 5px;
    background: var(--m-raised);
    color: var(--m-text);
    text-align: left;
  }
  .big:hover {
    border-color: var(--m-line);
  }
  .big.go {
    border-color: var(--m-blue);
    background: var(--m-blue-soft);
    box-shadow: inset 0 0 0 1px var(--m-blue);
  }
  .big b {
    display: block;
    font-size: 16px;
  }
  .big small {
    color: var(--m-muted);
  }
  .big.go small {
    color: var(--m-on-soft);
  }
  .recents {
    display: grid;
    min-height: 0;
    grid-template-rows: auto minmax(0, 1fr);
    gap: 8px;
  }
  .recents h2 {
    margin: 0;
    color: var(--m-muted);
    font-size: 13px;
    font-weight: 600;
  }
  .none {
    margin: 0;
    color: var(--m-muted);
  }
  .cards {
    display: grid;
    min-height: 0;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    align-content: start;
    gap: 12px;
    overflow-y: auto;
    padding-bottom: 4px;
  }
  .card {
    position: relative;
    overflow: hidden;
    border: 1px solid var(--m-edge);
    border-radius: 4px;
    background: var(--m-panel);
  }
  .card:hover {
    border-color: var(--m-line);
  }
  .open {
    display: block;
    width: 100%;
    color: var(--m-text);
    text-align: left;
  }
  .open:disabled {
    cursor: default;
  }
  .thumb {
    display: grid;
    height: 96px;
    place-items: center;
    background: var(--m-well);
    color: var(--m-muted);
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .text {
    /* On the panel colour, never over the picture: readable on any image
       (F-634). */
    position: relative;
    z-index: 1;
    display: block;
    padding: 7px 10px 8px;
    background: var(--m-panel);
  }
  .text b,
  .text small {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .text small {
    color: var(--m-muted);
  }
  .missing .text b {
    color: var(--m-muted);
  }
  .forget {
    position: absolute;
    top: 6px;
    right: 6px;
    opacity: 0;
  }
  .card:hover .forget,
  .forget:focus-visible,
  .missing .forget {
    opacity: 1;
  }
</style>
