<!--
  "Jobs" of the modern interface (the approved mock-up): one window with two
  tabs, the queue of discs to make one after the other and the jobs already
  done. The queue logic is the one of the classic queue window, copied
  unchanged so that the classic window stays as it is.
-->
<script lang="ts">
  import { announceFinished } from "../ui/finish";
  import { ui } from "../ui/state.svelte";
  import { Channel } from "@tauri-apps/api/core";
  import { open } from "@tauri-apps/plugin-dialog";
  import { commands, type JobEvent_Deserialize } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import { localizeRenderError } from "../i18n/diagnostics";
  import { formatDecimal, t } from "../i18n/index.svelte";
  import { compositeProjectMenus } from "../production";
  import { projectStore } from "../stores/project.svelte";
  import { rememberedContent, rememberedFilmPulldown } from "../utils/encoder";
  import { formatBytes, nativePath, safeFileName } from "../utils/format";
  import { i18n } from "../i18n/index.svelte";
  import { localizeJobSummary } from "../i18n/diagnostics";
  import { onMount } from "svelte";
  import MIcon from "./MIcon.svelte";
  import Window from "./Window.svelte";

  interface Props {
    /** The tab shown first: the queue or the finished jobs. */
    tab?: "queue" | "history";
    onClose: () => void;
  }

  let { tab: firstTab = "queue", onClose }: Props = $props();
  // svelte-ignore state_referenced_locally
  let tab = $state<"queue" | "history">(firstTab);

  type Status = "pending" | "running" | "done" | "failed" | "cancelled";
  interface Item {
    path: string;
    name: string;
    status: Status;
    iso?: string;
    error?: string;
  }

  const STORAGE_KEY = "kinodisc_batch_queue";

  function load(): Item[] {
    try {
      const parsed = JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? "[]") as Item[];
      // A queue interrupted by closing the app resumes from its pending items.
      return parsed.map((item) => (item.status === "running" ? { ...item, status: "pending" } : item));
    } catch {
      return [];
    }
  }

  let items = $state<Item[]>(load());
  let running = $state(false);
  let stopRequested = $state(false);
  let error = $state<string | null>(null);

  $effect(() => {
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(items));
    } catch {
      // Best effort.
    }
  });

  const basename = (path: string) => path.replace(/^.*[\\/]/, "");
  const folder = (path: string) => path.replace(/[\\/][^\\/]*$/, "");
  const pending = $derived(items.filter((item) => item.status === "pending").length);

  function add(path: string) {
    if (items.some((item) => item.path === path)) return;
    items = [...items, { path, name: basename(path).replace(/\.(?:json|kinodisc)$/i, ""), status: "pending" }];
  }

  function addCurrent() {
    if (projectStore.projectPath) add(projectStore.projectPath);
    else error = t("Guarda el proyecto antes de añadirlo a la cola.");
  }

  async function addFiles() {
    const picked = await open({
      multiple: true,
      filters: [{ name: t("Proyecto de Kinodisc"), extensions: ["json"] }],
    });
    const paths = Array.isArray(picked) ? picked : typeof picked === "string" ? [picked] : [];
    for (const path of paths) add(path);
  }

  function move(index: number, delta: number) {
    const target = index + delta;
    if (target < 0 || target >= items.length) return;
    const next = [...items];
    [next[index], next[target]] = [next[target], next[index]];
    items = next;
  }

  function remove(index: number) {
    items = items.filter((_, position) => position !== index);
  }

  function retry(index: number) {
    items[index] = { ...items[index], status: "pending", error: undefined };
  }

  function clearFinished() {
    items = items.filter((item) => item.status === "pending" || item.status === "running");
  }

  async function runQueue() {
    running = true;
    ui.locked = true;
    stopRequested = false;
    error = null;
    try {
      for (let index = 0; index < items.length; index += 1) {
        if (stopRequested) break;
        if (items[index].status !== "pending") continue;
        items[index] = { ...items[index], status: "running" };
        try {
          await projectStore.openProject(items[index].path);
          await projectStore.hydrateProjectPreviews();
          const project = projectStore.project;
          if (!project) throw new Error(t("No hay un proyecto abierto."));
          projectStore.resetRender();
          projectStore.rendering = true;
          await compositeProjectMenus(project, {
            backgroundColor: projectStore.menuBackgroundColor,
            previewUrls: projectStore.previewUrls,
            framePaths: projectStore.framePaths,
          });
          const channel = new Channel<JobEvent_Deserialize>();
          channel.onmessage = (event) => projectStore.applyJobEvent(event);
          // The image goes next to the project file, named after that file:
          // two projects with the same title in one folder keep their own image.
          const output = nativePath(folder(items[index].path));
          const isoName = `${safeFileName(items[index].name)}.iso`;
          const outcome = await unwrap(
            // Each project keeps the content type chosen for it.
            commands.renderStart(project, output, "auto", isoName, null, rememberedContent(project.id), rememberedFilmPulldown(project.id), null, channel),
          );
          items[index] = { ...items[index], status: "done", iso: outcome.isoPath };
        } catch (cause) {
          items[index] = {
            ...items[index],
            status: stopRequested ? "cancelled" : "failed",
            error: plainError(messageOf(cause)),
          };
        } finally {
          projectStore.rendering = false;
        }
      }
    } finally {
      running = false;
      ui.locked = false;
    }
    const failed = stopRequested || items.some((item) => item.status === "failed");
    void projectStore.refreshJobHistory();
    await announceFinished(!failed);
  }

  async function stop() {
    stopRequested = true;
    try {
      await unwrap(commands.renderCancel());
    } catch {
      // Nothing running.
    }
  }

  function statusLabel(status: Status): string {
    switch (status) {
      case "pending":
        return t("En espera");
      case "running":
        return t("Generando…");
      case "done":
        return t("Listo");
      case "failed":
        return t("Error");
      default:
        return t("Cancelado");
    }
  }


  // ---- Finished jobs (read from the database every time they are shown) ----

  let historyError = $state<string | null>(null);
  onMount(() => {
    void projectStore.refreshJobHistory();
  });

  function formatDate(value: string): string {
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return value;
    return date.toLocaleString(i18n.locale, { day: "2-digit", month: "short", hour: "2-digit", minute: "2-digit" });
  }

  function jobStatus(status: string): string {
    return status === "completed" ? t("Completado") : status === "cancelled" ? t("Cancelado") : status === "failed" ? t("Fallido") : status;
  }

  async function openIso(path: string | null) {
    if (!path) return;
    historyError = null;
    try {
      await unwrap(commands.openFolder(path));
    } catch (cause) {
      historyError = messageOf(cause);
    }
  }

  // A file that is not a Kinodisc project fails with the reader's raw words.
  function plainError(message: string): string {
    if (/valid UTF-8|expected value|missing field|no se pudo leer o escribir el proyecto/i.test(message)) {
      return t("Este archivo no es un proyecto de Kinodisc.");
    }
    return localizeRenderError(message);
  }

  // The finished jobs are read again each time their tab is shown.
  $effect(() => {
    if (tab === "history") void projectStore.refreshJobHistory();
  });

  function tabKey(event: KeyboardEvent) {
    if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
    event.preventDefault();
    tab = tab === "queue" ? "history" : "queue";
    (event.currentTarget as HTMLElement).parentElement?.querySelector<HTMLElement>(`[data-tab="${tab}"]`)?.focus();
  }
</script>

<Window title={t("Trabajos")} width={640} busy={running} onclose={onClose}>
  <div class="m-tabs" role="tablist" aria-label={t("Trabajos")}>
    <button type="button" role="tab" id="jobs-queue" data-tab="queue" aria-selected={tab === "queue"} aria-controls="jobs-pane" tabindex={tab === "queue" ? 0 : -1} onclick={() => (tab = "queue")} onkeydown={tabKey}>
      {t("En cola")}{#if pending > 0}<small class="count">{pending}</small>{/if}
    </button>
    <button type="button" role="tab" id="jobs-history" data-tab="history" aria-selected={tab === "history"} aria-controls="jobs-pane" tabindex={tab === "history" ? 0 : -1} onclick={() => (tab = "history")} onkeydown={tabKey}>
      {t("Hechos")}
    </button>
  </div>

  <div id="jobs-pane" role="tabpanel" aria-labelledby={tab === "queue" ? "jobs-queue" : "jobs-history"} class="pane">
    {#if tab === "queue"}
      <p class="m-say small">{t("Genera varios discos seguidos, uno detrás de otro. Si se corta, lo que quedó en espera continúa después.")}</p>
      <p class="m-say small">{t("«Generar todo» abre cada proyecto de la cola, uno detrás de otro, en lugar del que tienes abierto; cada disco se guarda junto a su proyecto.")}</p>
      <div class="adds">
        <button type="button" class="m-btn m-btn-sm" onclick={addCurrent} disabled={running || !projectStore.project}><MIcon name="plus" size={12} />{t("Proyecto actual")}</button>
        <button type="button" class="m-btn m-btn-sm" onclick={addFiles} disabled={running}><MIcon name="plus" size={12} />{t("Añadir proyectos…")}</button>
        <span class="m-grow"></span>
        <button type="button" class="m-btn m-btn-sm m-btn-flat" onclick={clearFinished} disabled={running}>{t("Quitar terminados")}</button>
      </div>
      {#if items.length === 0}
        <p class="m-say empty">{t("La cola está vacía. Añade proyectos guardados para generarlos uno detrás de otro.")}</p>
      {:else}
        <ol class="list">
          {#each items as item, index (item.path)}
            <li>
              <span class="n">{index + 1}</span>
              <span class="what">
                <b title={item.path}>{item.name}</b>
                <small class={item.status} title={item.error ?? item.iso ?? ""}>{statusLabel(item.status)}{item.iso ? ` · ${item.iso}` : ""}{item.error ? ` · ${item.error}` : ""}</small>
              </span>
              {#if !running}
                <span class="btns">
                  {#if item.status === "failed" || item.status === "cancelled"}
                    <button type="button" class="m-btn m-btn-sm m-btn-icon" onclick={() => retry(index)} title={t("Reintentar")} aria-label={t("Reintentar")}><MIcon name="refresh" size={12} /></button>
                  {/if}
                  <button type="button" class="m-btn m-btn-sm m-btn-icon" onclick={() => move(index, -1)} disabled={index === 0} aria-label={t("Subir")} title={t("Subir")}><MIcon name="up" size={12} /></button>
                  <button type="button" class="m-btn m-btn-sm m-btn-icon" onclick={() => move(index, 1)} disabled={index === items.length - 1} aria-label={t("Bajar")} title={t("Bajar")}><MIcon name="down" size={12} /></button>
                  <button type="button" class="m-btn m-btn-sm m-btn-icon" onclick={() => remove(index)} aria-label={t("Quitar de la cola")} title={t("Quitar de la cola")}><MIcon name="close" size={12} /></button>
                </span>
              {/if}
            </li>
          {/each}
        </ol>
      {/if}
      {#if error}<p class="m-note m-note-bad" role="alert">{error}</p>{/if}
      {#if running}
        <div class="run">
          <div class="m-prog"><i style={`width:${projectStore.renderPercent}%`}></i></div>
          <small>{projectStore.renderStage} · {projectStore.renderPercent.toFixed(0)} %</small>
        </div>
      {/if}
    {:else}
      {#if historyError}<p class="m-note m-note-bad" role="alert">{historyError}</p>{/if}
      {#if projectStore.jobHistoryError}
        <p class="m-note m-note-warn">{t("No se pudo cargar el historial: {error}", { error: projectStore.jobHistoryError })}</p>
      {/if}
      {#if projectStore.jobHistory.length === 0}
        <p class="m-say empty">{projectStore.jobHistoryBusy ? t("Cargando historial…") : t("Todavía no hay trabajos de producción registrados.")}</p>
      {:else}
        <ul class="list done">
          {#each projectStore.jobHistory as job (job.id)}
            <li>
              <span class="what">
                <b>{job.projectName}</b>
                <small>
                  {job.discKind} · {formatDate(job.createdAt)}{job.durationSeconds !== null ? ` · ${formatDecimal(job.durationSeconds, 1)} s` : ""}{job.isoSizeBytes > 0 ? ` · ${formatBytes(job.isoSizeBytes)}` : ""}
                </small>
                {#if job.logSummary}<small class="sum">{localizeJobSummary(job.logSummary)}</small>{/if}
              </span>
              <span class="btns">
                <span class={`m-chip ${job.status === "completed" ? "m-chip-ok" : job.status === "failed" ? "m-chip-bad" : ""}`}>{jobStatus(job.status)}</span>
                {#if job.isoPath}
                  <button type="button" class="m-btn m-btn-sm" onclick={() => void openIso(job.isoPath)} title={job.isoPath}>{t("Abrir carpeta")}</button>
                {/if}
              </span>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
  </div>

  {#snippet footer()}
    {#if tab === "queue"}
      <span class="m-sub">{t("{count} en espera", { count: pending })}</span>
      <label class="check">
        <input type="checkbox" class="m-check" bind:checked={ui.shutdownWhenDone} />
        {t("Apagar al terminar")}
      </label>
      <span class="m-grow"></span>
      {#if running}
        <button type="button" class="m-btn m-btn-red" onclick={stop}>{t("Detener")}</button>
      {:else}
        <button type="button" class="m-btn" onclick={onClose}>{t("Cerrar")}</button>
        <button type="button" class="m-btn m-btn-go" onclick={runQueue} disabled={pending === 0}>{t("Generar todo")}</button>
      {/if}
    {:else}
      <span class="m-grow"></span>
      <button type="button" class="m-btn" onclick={() => void projectStore.refreshJobHistory()}><MIcon name="refresh" size={14} />{t("Actualizar")}</button>
      <button type="button" class="m-btn m-btn-go" onclick={onClose}>{t("Cerrar")}</button>
    {/if}
  {/snippet}
</Window>

<style>
  .pane {
    min-height: 220px;
  }
  .count {
    margin-left: 6px;
    color: var(--m-muted);
    font-weight: 400;
  }
  .small {
    font-size: 12px;
  }
  .adds {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 0 10px 8px;
  }
  .empty {
    padding: 28px 10px;
    text-align: center;
  }
  .list {
    display: grid;
    gap: 4px;
    margin: 0;
    padding: 0 10px 10px;
    list-style: none;
  }
  .list li {
    display: grid;
    grid-template-columns: 22px minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border: 1px solid var(--m-line-soft);
    border-radius: 4px;
  }
  .list.done li {
    grid-template-columns: minmax(0, 1fr) auto;
  }
  .n {
    color: var(--m-muted);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .what {
    display: grid;
    min-width: 0;
    gap: 2px;
  }
  .what b,
  .what small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .what small {
    color: var(--m-muted);
    font-size: 12px;
  }
  .what small.sum {
    white-space: normal;
  }
  .what small.running {
    color: var(--m-blue-text);
  }
  .what small.done {
    color: var(--m-ok);
  }
  .what small.failed {
    color: var(--m-danger);
  }
  .what small.cancelled {
    color: var(--m-amber);
  }
  .btns {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .run {
    display: grid;
    gap: 4px;
    padding: 0 10px 10px;
    color: var(--m-muted);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .pane :global(.m-note) {
    margin: 0 10px 10px;
  }
</style>
