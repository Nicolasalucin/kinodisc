<!--
  The template gallery of the modern interface (version 2 of the mock-up):
  the kinds on the left (film and series, occasions, long series, basic
  layouts), the templates of that kind in the middle and, on the right, how
  the chosen one looks, the extra menus and the button that applies it.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { commands, type MenuTemplateId, type MenuTemplateInfo } from "../api/bindings";
  import { messageOf } from "../api/client";
  import { t } from "../i18n/index.svelte";
  import { projectStore, type LayoutKind } from "../stores/project.svelte";
  import { sayOk } from "./menuView.svelte";
  import Window from "./Window.svelte";

  let { onclose }: { onclose: () => void } = $props();

  type Group = "all" | "film" | "occasion" | "series" | "basic";
  const GROUP_OF: Record<MenuTemplateId, Exclude<Group, "all" | "basic">> = {
    cinemaDark: "film",
    classicCriterion: "film",
    retroCrt: "film",
    minimalist: "film",
    elegant: "film",
    oldFilm: "film",
    documentary: "film",
    wedding: "occasion",
    birthday: "occasion",
    travel: "occasion",
    sports: "occasion",
    holidays: "occasion",
    nature: "occasion",
    kids: "occasion",
    multiPageTvGrid: "series",
    episodeList: "series",
    seasonIndex: "series",
    compactIndex: "series",
    cinemaMarquee: "film",
    filmReel: "film",
    corkBoard: "occasion",
    birthdayParty: "occasion",
    postcard: "occasion",
    weddingCard: "occasion",
  };
  const LAYOUTS: Array<{ kind: LayoutKind; title: string; hint: string; columns: number; rows: number }> = [
    { kind: "grid2", title: "Cuadrícula de 2 columnas", hint: "Miniaturas grandes, todos los episodios en una página", columns: 2, rows: 2 },
    { kind: "grid3", title: "Cuadrícula de 3 columnas", hint: "Miniaturas medianas, todos los episodios en una página", columns: 3, rows: 2 },
    { kind: "list", title: "Lista cinematográfica", hint: "Cine y series", columns: 1, rows: 4 },
    { kind: "direct", title: "Reproducción directa", hint: "Reproducción + capítulos", columns: 1, rows: 2 },
    { kind: "clear", title: "Lienzo limpio", hint: "Diseño manual", columns: 1, rows: 0 },
  ];

  let templates = $state<MenuTemplateInfo[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let applying = $state<string | null>(null);
  let group = $state<Group>("all");
  let chosen = $state<string | null>(null);

  onMount(() => {
    void (async () => {
      try {
        templates = await commands.menuTemplates();
      } catch (cause) {
        error = messageOf(cause);
      } finally {
        loading = false;
      }
    })();
  });

  const groups = $derived<Array<{ id: Group; label: string; count: number }>>([
    { id: "all", label: "Todas", count: templates.length },
    { id: "film", label: "Cine y series", count: templates.filter((item) => GROUP_OF[item.id] === "film").length },
    { id: "occasion", label: "Ocasiones", count: templates.filter((item) => GROUP_OF[item.id] === "occasion").length },
    { id: "series", label: "Series largas", count: templates.filter((item) => GROUP_OF[item.id] === "series").length },
    { id: "basic", label: "Diseño básico", count: LAYOUTS.length },
  ]);
  const shown = $derived(group === "all" ? templates : templates.filter((item) => GROUP_OF[item.id] === group));
  const template = $derived(templates.find((item) => item.id === chosen) ?? null);
  const layout = $derived(LAYOUTS.find((item) => item.kind === chosen) ?? null);
  const noEpisodes = $derived((projectStore.project?.episodes.length ?? 0) === 0);
  const hasMenu = $derived(Boolean(projectStore.activeMenu));
  const hasChapters = $derived((projectStore.project?.episodes ?? []).some((episode) => episode.chapters.length >= 2));
  const hasLanguages = $derived(
    (projectStore.project?.episodes ?? []).some((episode) => episode.audio.length > 1 || episode.subtitles.length > 0),
  );

  function swatch(rgb: [number, number, number] | undefined, fallback: string): string {
    return rgb ? `rgb(${rgb[0]},${rgb[1]},${rgb[2]})` : fallback;
  }

  async function applyChosen() {
    error = null;
    if (template) {
      applying = template.id;
      const ok = await projectStore.applyMenuTemplate(template.id);
      applying = null;
      if (!ok) {
        error = projectStore.error;
        return;
      }
      sayOk(t("Plantilla aplicada."));
      if (projectStore.templateDiagnostics.length === 0) onclose();
    } else if (layout) {
      if (!projectStore.applyLayout(layout.kind)) {
        error = projectStore.error ?? t("No se pudo aplicar la plantilla.");
        return;
      }
      sayOk(t(layout.kind === "clear" ? "Lienzo vaciado." : "Plantilla aplicada."));
      onclose();
    }
  }

  async function makeScenes() {
    error = null;
    if (!hasChapters) {
      error = t("Para crear menús de escenas, un episodio necesita al menos dos capítulos (por ejemplo con «Cada 5 min» o «Por escenas» en Vídeos).");
      return;
    }
    applying = "scenes";
    const ok = await projectStore.applyChapterMenus();
    applying = null;
    if (!ok) error = projectStore.error;
    else {
      sayOk(t("Menús de escenas creados."));
      onclose();
    }
  }

  async function makeSetup() {
    error = null;
    if (!hasLanguages) {
      error = t("El menú de audio y subtítulos necesita un vídeo con más de un idioma de audio o con subtítulos.");
      return;
    }
    applying = "setup";
    const ok = await projectStore.applySetupMenu();
    applying = null;
    if (!ok) error = projectStore.error ?? t("No hay idiomas ni subtítulos entre los que elegir.");
    else {
      sayOk(t("Menú de audio y subtítulos creado."));
      onclose();
    }
  }
</script>

{#snippet cells(columns: number, rows: number, back: string, front: string, dim: string)}
  <span class="mini" style={`background:${back}; grid-template-columns: repeat(${Math.max(1, Math.min(columns, 4))}, 1fr)`}>
    {#each Array(Math.min(columns * rows, 8)) as _, index (index)}
      <i style={`background:${index === 0 ? front : dim}`}></i>
    {/each}
  </span>
{/snippet}

<Window title={t("Plantillas de menú")} sub={t("Aplicación no destructiva con paginación automática.")} width={940} onclose={onclose}>
  <div class="body">
    <nav class="kinds" aria-label={t("Tipo")}>
      {#each groups as item (item.id)}
        <button type="button" aria-pressed={group === item.id} onclick={() => (group = item.id)}>
          <span>{t(item.label)}</span><small>{item.count}</small>
        </button>
      {/each}
    </nav>

    <div class="list">
      {#if noEpisodes}
        <p class="m-note m-note-warn">{t("Añade al menos un vídeo: la plantilla crea un botón por episodio.")}</p>
      {/if}
      {#if loading}
        <p class="m-say">{t("Cargando plantillas…")}</p>
      {:else if group === "basic"}
        <p class="m-say small">{t("Genera una composición completa a partir de los episodios y ajusta después en el lienzo.")}</p>
        <div class="cards">
          {#each LAYOUTS as item (item.kind)}
            <button type="button" class="card" aria-pressed={chosen === item.kind} disabled={!hasMenu} onclick={() => (chosen = item.kind)}>
              {@render cells(item.columns, item.rows, "#101317", "#3d7df0", "#3a404a")}
              <b>{t(item.title)}</b>
              <small>{t(item.hint)}</small>
            </button>
          {/each}
        </div>
      {:else}
        <div class="cards">
          {#each shown as item (item.id)}
            <button type="button" class="card" aria-pressed={chosen === item.id} onclick={() => (chosen = item.id)}>
              {@render cells(
                item.columns,
                item.rows,
                swatch(item.palette.colors[0]?.rgb, "#101014"),
                swatch(item.palette.colors[2]?.rgb, "#5a5a64"),
                swatch(item.palette.colors[1]?.rgb, "#5a5a64"),
              )}
              <b>{t(item.name)}</b>
              <small>{item.columns}×{item.rows}</small>
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <div class="side" role="group" aria-label={t("Así queda")}>
      <h3>{t("Así queda")}</h3>
      {#if template}
        <div class="big">
          {@render cells(
            template.columns,
            template.rows,
            swatch(template.palette.colors[0]?.rgb, "#101014"),
            swatch(template.palette.colors[2]?.rgb, "#5a5a64"),
            swatch(template.palette.colors[1]?.rgb, "#5a5a64"),
          )}
        </div>
        <b class="name">{t(template.name)}</b>
        <p class="desc">{t(template.description)}</p>
        <p class="desc">{t("{count} episodios por página", { count: template.episodeCapacity })}{template.thumbnail ? ` · ${t("con miniaturas")}` : ""}</p>
        {#if !noEpisodes}
          {@const pages = Math.max(1, Math.ceil((projectStore.project?.episodes.length ?? 0) / Math.max(1, template.episodeCapacity)))}
          <p class="desc will">{t(pages === 1 ? "Se crea {pages} página de menú para tus {count} episodios; reemplaza los menús de ahora." : "Se crean {pages} páginas de menú para tus {count} episodios; reemplazan los menús de ahora.", { pages, count: projectStore.project?.episodes.length ?? 0 })}</p>
        {/if}
      {:else if layout}
        <div class="big">{@render cells(layout.columns, layout.rows, "#101317", "#3d7df0", "#3a404a")}</div>
        <b class="name">{t(layout.title)}</b>
        <p class="desc">{t(layout.hint)}</p>
      {:else}
        <p class="desc">{t("Elige una plantilla para ver cómo queda.")}</p>
      {/if}

      <button
        type="button"
        class="m-btn m-btn-go apply"
        disabled={applying !== null || (!template && !layout) || (Boolean(template) && noEpisodes)}
        onclick={applyChosen}
      >{applying && applying === chosen ? t("Aplicando…") : t("Aplicar")}</button>

      <h3>{t("Menús extra")}</h3>
      <button type="button" class="m-btn" onclick={makeScenes} disabled={applying !== null || noEpisodes || !hasChapters} title={t("Crea un menú con un botón por capítulo para cada episodio")}>
        {applying === "scenes" ? t("Aplicando…") : t("Menús de escenas")}
      </button>
      {#if !hasChapters && !noEpisodes}
        <p class="why">{t("Hace falta un episodio con al menos dos capítulos: márcalos en Vídeos («Cada 5 min», «Por escenas» o «Añadir capítulo aquí»).")}</p>
      {/if}
      <button type="button" class="m-btn" onclick={makeSetup} disabled={applying !== null || noEpisodes || !hasLanguages} title={t("Crea una página donde se eligen el idioma del audio y los subtítulos con el control remoto")}>
        {applying === "setup" ? t("Aplicando…") : t("Crear página de audio y subtítulos")}
      </button>
      {#if !hasLanguages && !noEpisodes}
        <p class="why">{t("Hace falta un vídeo con dos pistas de audio o con subtítulos: añádelos en «Audio y subtítulos».")}</p>
      {/if}

      {#if error}
        <p class="m-note m-note-bad" role="alert">{error}</p>
      {/if}
      {#each projectStore.templateDiagnostics as diagnostic, index (index)}
        <p class="m-note m-note-warn">{t(diagnostic)}</p>
      {/each}
    </div>
  </div>
</Window>

<style>
  .body {
    display: grid;
    min-height: 0;
    grid-template-columns: 170px minmax(0, 1fr) 240px;
    height: min(560px, calc(100vh - 160px));
  }
  .kinds {
    display: grid;
    align-content: start;
    gap: 2px;
    padding: 8px;
    border-right: 1px solid var(--m-edge);
  }
  .kinds button {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    padding: 7px 10px;
    border: 1px solid transparent;
    border-radius: 4px;
    color: var(--m-text);
    text-align: left;
  }
  .kinds button:hover {
    background: var(--m-well);
  }
  .kinds button[aria-pressed="true"] {
    border-color: var(--m-blue);
    background: var(--m-blue-soft);
  }
  .kinds small {
    color: var(--m-muted);
    font-variant-numeric: tabular-nums;
  }
  .kinds button[aria-pressed="true"] small {
    color: var(--m-on-soft);
  }
  .list {
    min-height: 0;
    overflow-y: auto;
    padding: 8px;
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 8px;
  }
  .card {
    display: grid;
    min-width: 0;
    align-content: start;
    gap: 3px;
    overflow: hidden;
    padding: 6px;
    border: 1px solid var(--m-btn-edge);
    border-radius: 5px;
    background: var(--m-well);
    color: var(--m-text);
    text-align: left;
  }
  .card:hover:not(:disabled) {
    border-color: var(--m-line);
  }
  .card:disabled {
    opacity: 0.45;
  }
  .card[aria-pressed="true"] {
    border-color: var(--m-blue);
    box-shadow: inset 0 0 0 1px var(--m-blue);
  }
  .card b {
    /* Long names wrap to a second line instead of being cut (F-627). */
    overflow-wrap: anywhere;
    font-size: 12px;
    line-height: 1.3;
  }
  .card small {
    color: var(--m-muted);
    font-size: 11px;
  }
  .mini {
    display: grid;
    width: 100%;
    min-width: 0;
    box-sizing: border-box;
    aspect-ratio: 16 / 9;
    align-content: center;
    gap: 4px;
    /* The drawing stays inside its card (F-626). */
    overflow: hidden;
    padding: 10%;
    border-radius: 3px;
  }
  .mini i {
    display: block;
    height: 14px;
    border-radius: 2px;
  }
  .side {
    display: flex;
    min-height: 0;
    flex-direction: column;
    gap: 8px;
    overflow-y: auto;
    padding: 8px 10px;
    border-left: 1px solid var(--m-edge);
  }
  .side h3 {
    margin: 4px 0 0;
    color: var(--m-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .big .mini i {
    height: 18px;
  }
  .name {
    font-size: 13px;
  }
  .will {
    color: var(--m-text);
  }
  .desc {
    margin: 0;
    color: var(--m-muted);
    font-size: 12px;
    line-height: 1.4;
  }
  .side .m-btn {
    width: 100%;
  }
  .why {
    margin: -4px 0 0;
    color: var(--m-muted);
    font-size: 12px;
    line-height: 1.4;
  }
  .side :global(.m-note) {
    margin: 0;
  }
  .small {
    font-size: 12px;
  }
  @media (max-width: 1100px) {
    .body {
      grid-template-columns: 150px minmax(0, 1fr) 210px;
    }
  }
</style>
