<!--
  The media column of the edit screen: the files of the project as cards.
  Everything the classic media list offers is here (search, kind, import, add
  as episode, the uses in the menu, find a missing file); the full table is
  the media library, one button away.
-->
<script lang="ts">
  import * as actions from "../actions";
  import type { MediaAsset_Serialize } from "../api/bindings";
  import { messageOf } from "../api/client";
  import { t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import { basename } from "../utils/format";
  import {
    actionsFor,
    addAsEpisode,
    KIND_FILTERS,
    kindFilterLabel,
    kindGlyph,
    listAssets,
    locate,
    specLine,
    type KindFilter,
    type Said,
  } from "./media";
  import MIcon from "./MIcon.svelte";

  let { onLibrary }: { onLibrary: () => void } = $props();

  let search = $state("");
  let kind = $state<KindFilter>("all");
  let busy = $state(false);
  let said = $state<Said | null>(null);
  let menuFor = $state<string | null>(null);

  const project = $derived(projectStore.project);
  const all = $derived(listAssets("", "all"));
  const assets = $derived(listAssets(search, kind));

  // A line that was said belongs to its project and goes after a while.
  let saidProject: string | null = null;
  $effect(() => {
    const id = project?.id ?? null;
    if (id !== saidProject) {
      saidProject = id;
      said = null;
    }
  });
  $effect(() => {
    if (!said?.ok) return;
    const timer = setTimeout(() => (said = null), 5000);
    return () => clearTimeout(timer);
  });

  // The menu of a card closes on a press anywhere and on Escape.
  $effect(() => {
    if (!menuFor) return;
    const close = () => (menuFor = null);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") menuFor = null;
    };
    window.addEventListener("pointerdown", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", close);
      window.removeEventListener("keydown", onKey);
    };
  });

  async function importMedia() {
    busy = true;
    said = null;
    try {
      await actions.importMedia();
    } catch (cause) {
      said = { bad: messageOf(cause) };
    } finally {
      busy = false;
    }
  }

  function tell(answer: Said | Promise<Said>) {
    void Promise.resolve(answer).then((value) => {
      if (value.ok || value.bad) said = value;
    });
  }

  function pick(asset: MediaAsset_Serialize) {
    const episode = projectStore.episodeForAsset(asset.id);
    if (episode) projectStore.selectEpisode(episode.id);
  }
</script>

<aside class="col" aria-label={t("Medios")}>
  <header class="m-head">
    <span>{t("Medios")}</span>
    <span class="m-sub">{t(all.length === 1 ? "{count} archivo" : "{count} archivos", { count: all.length })}</span>
    <span class="m-grow"></span>
    <button type="button" class="m-btn m-btn-flat m-btn-icon" onclick={onLibrary} title={t("Ver todos los medios en una tabla")} aria-label={t("Ver todos los medios en una tabla")}>
      <MIcon name="grid" size={16} />
    </button>
    <button type="button" class="m-btn m-btn-flat m-btn-icon" onclick={() => (projectStore.leftCollapsed = true)} title={t("Ocultar biblioteca")} aria-label={t("Ocultar biblioteca")}>
      <MIcon name="left" size={16} />
    </button>
  </header>

  <div class="find">
    <input class="m-field" placeholder={t("Buscar medios…")} bind:value={search} aria-label={t("Buscar medios…")} />
    <button type="button" class="m-btn m-btn-go" onclick={importMedia} disabled={busy || !project} title={t("Importar medios (Ctrl+I)")}>
      <MIcon name="importFile" size={16} />{t("Importar")}
    </button>
  </div>
  <div class="m-seg kinds" role="group" aria-label={t("Tipo de medio")}>
    {#each KIND_FILTERS as filter (filter)}
      <button type="button" aria-pressed={kind === filter} onclick={() => (kind = filter)}>{kindFilterLabel(filter)}</button>
    {/each}
  </div>

  {#if said}
    <p class={`m-note ${said.bad ? "m-note-bad" : "m-note-ok"}`} role={said.bad ? "alert" : "status"}>{said.bad ?? said.ok}</p>
  {/if}

  <div class="m-scroll list">
    {#if assets.length === 0}
      <div class="none">
        <MIcon name="importFile" size={26} />
        <b>{all.length === 0 ? t("Sin medios") : search.trim() ? t("Nada coincide con la búsqueda") : t("No hay archivos de este tipo")}</b>
        <span>{t("Importa vídeo, audio o imágenes, o arrástralos a la ventana.")}</span>
      </div>
    {:else}
      <ul class="cards">
        {#each assets as asset (asset.id)}
          {@const episode = projectStore.episodeForAsset(asset.id)}
          {@const preview = projectStore.previewForAsset(asset.id)}
          {@const missing = projectStore.isAssetMissing(asset.id)}
          {@const offers = actionsFor(asset).filter((action) => action.id !== "episode" && action.id !== "locate")}
          <li class="card" class:on={Boolean(episode) && episode?.id === projectStore.selectedEpisodeId} class:missing>
            <!-- The card selects its episode; a double click adds a video as
                 one. Its other buttons are siblings, not children. -->
            <button
              type="button"
              class="pick"
              onclick={() => pick(asset)}
              ondblclick={() => asset.kind === "video" && tell(addAsEpisode(asset))}
              title={asset.kind === "video" && !episode ? t("Doble clic para añadirlo como episodio") : asset.displayName}
            >
              <span class="thumb">
                {#if preview}
                  <img src={preview} alt="" draggable="false" />
                {:else}
                  <MIcon name={missing ? "warn" : kindGlyph(asset)} size={20} />
                {/if}
              </span>
              <span class="name">{basename(asset.displayName)}</span>
              <span class="spec">{missing ? t("No se encuentra") : specLine(asset)}</span>
            </button>
            {#if episode}
              <span class="m-chip m-chip-blue tag">E{episode.number}</span>
            {:else if asset.kind === "video" && !missing}
              <button type="button" class="m-btn m-btn-sm tag" onclick={() => tell(addAsEpisode(asset))} title={t("Añadir como episodio")}>
                <MIcon name="plus" size={12} />{t("Añadir")}
              </button>
            {/if}
            {#if missing}
              <button type="button" class="m-btn m-btn-sm more" onclick={() => tell(locate(asset))}>{t("Buscar archivo…")}</button>
            {:else if offers.length > 0}
              <button
                type="button"
                class="m-btn m-btn-sm m-btn-icon more"
                aria-label={t("Más acciones")}
                title={t("Más acciones")}
                aria-haspopup="menu"
                aria-expanded={menuFor === asset.id}
                onpointerdown={(event) => event.stopPropagation()}
                onclick={() => (menuFor = menuFor === asset.id ? null : asset.id)}
              >
                <MIcon name="more" size={14} />
              </button>
            {/if}
            {#if menuFor === asset.id}
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <div class="menu" role="menu" tabindex="-1" onpointerdown={(event) => event.stopPropagation()}>
                {#each offers as action (action.id)}
                  <button
                    type="button"
                    role="menuitem"
                    disabled={action.disabled}
                    title={action.hint ?? ""}
                    onclick={() => {
                      menuFor = null;
                      tell(action.run());
                    }}
                  >
                    <MIcon name={action.icon} size={16} />{action.label}
                  </button>
                {/each}
              </div>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</aside>

<style>
  .col {
    display: flex;
    width: 288px;
    min-height: 0;
    flex: none;
    flex-direction: column;
    border-right: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .find {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 6px;
    padding: 8px 8px 6px;
  }
  .kinds {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    margin: 0 8px 8px;
  }
  .col > :global(.m-note) {
    margin: 0 8px 8px;
  }
  .list {
    padding: 0 8px 8px;
  }
  .none {
    display: grid;
    justify-items: center;
    gap: 6px;
    padding: 28px 12px;
    color: var(--m-muted);
    text-align: center;
  }
  .none b {
    color: var(--m-text);
    font-weight: 600;
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .card {
    position: relative;
    border: 1px solid var(--m-btn-edge);
    border-radius: 4px;
    background: var(--m-well);
  }
  .card.on {
    border-color: var(--m-blue);
    box-shadow: inset 0 0 0 1px var(--m-blue);
  }
  .pick {
    display: grid;
    width: 100%;
    gap: 1px;
    padding: 0 0 6px;
    border-radius: 3px;
    color: var(--m-text);
    text-align: left;
  }
  .thumb {
    display: grid;
    aspect-ratio: 16 / 9;
    place-items: center;
    overflow: hidden;
    border-radius: 3px 3px 0 0;
    background: #000000;
    color: var(--m-muted);
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .missing .thumb {
    color: var(--m-amber);
  }
  .name,
  .spec {
    overflow: hidden;
    padding: 0 6px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    padding-top: 4px;
    font-size: 12px;
    font-weight: 600;
  }
  .spec {
    color: var(--m-muted);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .missing .spec {
    color: var(--m-amber);
  }
  .tag {
    position: absolute;
    top: 4px;
    left: 4px;
  }
  .more {
    position: absolute;
    top: 4px;
    right: 4px;
  }
  .menu {
    position: absolute;
    top: 30px;
    right: 0;
    z-index: 20;
    display: grid;
    width: 232px;
    padding: 4px 0;
    border: 1px solid var(--m-btn-edge);
    border-radius: 5px;
    background: var(--m-raised);
    box-shadow: var(--m-shadow);
  }
  /* A card of the first column opens its menu from its left edge, so that
     the menu stays inside the column. */
  .card:nth-child(odd) .menu {
    right: auto;
    left: 0;
  }
  .menu button {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    color: var(--m-text);
    text-align: left;
  }
  .menu button:hover:not(:disabled) {
    background: var(--m-blue-soft);
  }
  .menu button:disabled {
    color: var(--m-muted);
    opacity: 0.6;
  }
</style>
