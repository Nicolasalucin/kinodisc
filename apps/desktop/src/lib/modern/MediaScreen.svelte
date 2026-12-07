<!--
  The media library: every file of the project in a table, one row each, with
  what it is and what the project uses it for; at the right, the chosen file
  and what can be done with it.
-->
<script lang="ts">
  import * as actions from "../actions";
  import type { MediaAsset_Serialize } from "../api/bindings";
  import { messageOf } from "../api/client";
  import { t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import { basename, formatBytes } from "../utils/format";
  import {
    actionsFor,
    addAsEpisode,
    KIND_FILTERS,
    kindFilterLabel,
    kindGlyph,
    kindName,
    lengthOf,
    listAssets,
    locate,
    pictureRate,
    pictureSize,
    sizeOf,
    soundLine,
    usesOf,
    type KindFilter,
    type Said,
  } from "./media";
  import MIcon from "./MIcon.svelte";

  let { onClose }: { onClose: () => void } = $props();

  let search = $state("");
  let kind = $state<KindFilter>("all");
  let busy = $state(false);
  let said = $state<Said | null>(null);
  let chosenId = $state<string | null>(null);

  const project = $derived(projectStore.project);
  const all = $derived(listAssets("", "all"));
  const assets = $derived(listAssets(search, kind));
  const totalBytes = $derived(all.reduce((sum, asset) => sum + (asset.probe.sizeBytes ?? asset.bytes ?? 0), 0));
  // The chosen file; when nothing is chosen, the one of the selected episode.
  const chosen = $derived(
    assets.find((asset) => asset.id === chosenId) ??
      assets.find((asset) => asset.id === projectStore.selectedEpisode?.video) ??
      assets[0] ??
      null,
  );
  const chosenUses = $derived(chosen ? usesOf(chosen) : []);
  const chosenPath = $derived(chosen ? projectStore.assetPath(chosen) : null);

  $effect(() => {
    if (!said?.ok) return;
    const timer = setTimeout(() => (said = null), 5000);
    return () => clearTimeout(timer);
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

  function choose(asset: MediaAsset_Serialize) {
    chosenId = asset.id;
  }

  function onKey(event: KeyboardEvent) {
    // A window on top (the guide, F1) closes first (F-793).
    if (event.key === "Escape" && !document.querySelector('[role="dialog"][aria-modal="true"]')) onClose();
  }
</script>

<svelte:window onkeydown={onKey} />

<section class="lib" aria-label={t("Medios")}>
  <header class="bar">
    <button type="button" class="m-btn" onclick={onClose}>
      <MIcon name="left" size={16} />{t("Volver a la edición")}
    </button>
    <input class="m-field search" placeholder={t("Buscar medios…")} bind:value={search} aria-label={t("Buscar medios…")} />
    <div class="m-seg" role="group" aria-label={t("Tipo de medio")}>
      {#each KIND_FILTERS as filter (filter)}
        <button type="button" aria-pressed={kind === filter} onclick={() => (kind = filter)}>{kindFilterLabel(filter)}</button>
      {/each}
    </div>
    <span class="m-grow"></span>
    <span class="count">
      {t(all.length === 1 ? "{count} archivo" : "{count} archivos", { count: all.length })}{#if totalBytes > 0}, {formatBytes(totalBytes)}{/if}
    </span>
    <button type="button" class="m-btn m-btn-go" onclick={importMedia} disabled={busy || !project} title={t("Importar medios (Ctrl+I)")}>
      <MIcon name="importFile" size={16} />{t("Importar")}
    </button>
  </header>

  {#if said}
    <p class={`m-note ${said.bad ? "m-note-bad" : "m-note-ok"}`} role={said.bad ? "alert" : "status"}>{said.bad ?? said.ok}</p>
  {/if}

  <div class="body">
    <div class="m-box media-table">
      <div class="m-scroll">
        {#if assets.length === 0}
          <div class="none">
            <MIcon name="importFile" size={28} />
            <b>{all.length === 0 ? t("Sin medios") : search.trim() ? t("Nada coincide con la búsqueda") : t("No hay archivos de este tipo")}</b>
            <span>{t("Importa vídeo, audio o imágenes, o arrástralos a la ventana.")}</span>
          </div>
        {:else}
          <table class="m-tbl">
            <thead>
              <tr>
                <th class="pic"><span class="sr">{t("Miniatura")}</span></th>
                <th>{t("Archivo")}</th>
                <th>{t("Tipo")}</th>
                <th class="num">{t("Imagen")}</th>
                <th class="num">{t("Imágenes/s")}</th>
                <th class="num">{t("Duración")}</th>
                <th class="num">{t("Tamaño")}</th>
                <th>{t("Se usa como")}</th>
              </tr>
            </thead>
            <tbody>
              {#each assets as asset (asset.id)}
                {@const preview = projectStore.previewForAsset(asset.id)}
                {@const missing = projectStore.isAssetMissing(asset.id)}
                {@const uses = usesOf(asset)}
                <!-- The mouse chooses the row anywhere; the keyboard, by the
                     button of its name. -->
                <!-- svelte-ignore a11y_click_events_have_key_events -->
                <tr
                  aria-current={chosen?.id === asset.id ? "true" : undefined}
                  class:missing
                  onclick={() => choose(asset)}
                  ondblclick={() => asset.kind === "video" && !missing && tell(addAsEpisode(asset))}
                >
                  <td class="pic">
                    <span class="thumb">
                      {#if preview}
                        <img src={preview} alt="" draggable="false" />
                      {:else}
                        <MIcon name={missing ? "warn" : kindGlyph(asset)} size={16} />
                      {/if}
                    </span>
                  </td>
                  <td class="file">
                    <!-- The row is chosen from the keyboard with this button. -->
                    <button type="button" onclick={() => choose(asset)} title={asset.displayName}>{basename(asset.displayName)}</button>
                  </td>
                  <td>{kindName(asset)}</td>
                  <td class="num">{pictureSize(asset)}</td>
                  <td class="num">{pictureRate(asset)}</td>
                  <td class="num">{lengthOf(asset)}</td>
                  <td class="num">{sizeOf(asset)}</td>
                  <td class="use">
                    {#if missing}
                      <button type="button" class="m-btn m-btn-sm" onclick={() => tell(locate(asset))}>
                        <MIcon name="folder" size={14} />{t("No se encuentra: buscar…")}
                      </button>
                    {:else if uses.length > 0}
                      {uses.join(", ")}
                    {:else if asset.kind === "video"}
                      <button type="button" class="m-btn m-btn-sm" onclick={() => tell(addAsEpisode(asset))}>{t("Añadir como episodio")}</button>
                    {:else}
                      <span class="unused">{t("Sin usar")}</span>
                    {/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
        <p class="drop">{t("Arrastra vídeos, audio o imágenes a la ventana, o usa «Importar». Doble clic en un vídeo lo añade como episodio.")}</p>
      </div>
    </div>

    <aside class="m-box detail" aria-label={t("Archivo elegido")}>
      {#if chosen}
        {@const preview = projectStore.previewForAsset(chosen.id)}
        <header class="m-head">
          <span class="chosen" title={chosen.displayName}>{basename(chosen.displayName)}</span>
          <span class="m-grow"></span>
          <span class="m-sub">{chosenUses[0] ?? t("Sin usar")}</span>
        </header>
        <div class="m-scroll">
          <div class="big">
            {#if preview}
              <img src={preview} alt="" draggable="false" />
            {:else}
              <MIcon name={kindGlyph(chosen)} size={32} />
            {/if}
          </div>
          <dl class="facts">
            {#if pictureSize(chosen)}
              <dt>{t("Imagen")}</dt>
              <dd>{pictureSize(chosen)}{#if pictureRate(chosen)}, {pictureRate(chosen)} {t("imágenes/s")}{/if}</dd>
            {/if}
            {#if lengthOf(chosen)}
              <dt>{t("Duración")}</dt>
              <dd>{lengthOf(chosen)}</dd>
            {/if}
            {#if chosen.probe.video && chosen.kind === "video"}
              <dt>{t("Vídeo")}</dt>
              <dd>{chosen.probe.video.codec}</dd>
            {/if}
            {#if chosen.kind !== "image"}
              <dt>{t("Sonido")}</dt>
              <dd>{soundLine(chosen)}</dd>
            {/if}
            {#if chosen.kind === "video"}
              <dt>{t("Subtítulos")}</dt>
              <dd>{chosen.probe.subtitleStreams > 0 ? t("{count} dentro del vídeo", { count: chosen.probe.subtitleStreams }) : t("ninguno")}</dd>
            {/if}
            <dt>{t("Tamaño")}</dt>
            <dd>{sizeOf(chosen) || "—"}</dd>
            {#if chosenUses.length > 0}
              <dt>{t("Se usa como")}</dt>
              <dd>{chosenUses.join(", ")}</dd>
            {/if}
          </dl>
          <div class="acts">
            {#each actionsFor(chosen) as action (action.id)}
              <button
                type="button"
                class={`m-btn ${action.main ? "m-btn-go" : ""}`}
                disabled={action.disabled}
                title={action.hint ?? ""}
                onclick={() => tell(action.run())}
              >
                <MIcon name={action.icon} size={16} />{action.label}
              </button>
            {/each}
          </div>
          <details class="m-acc">
            <summary>{t("Archivo")}<span>{chosen.probe.formatName}</span></summary>
            <p class="path">{chosenPath ?? chosen.displayName}</p>
          </details>
        </div>
      {:else}
        <p class="m-say">{t("Elige un archivo de la tabla para ver sus datos y lo que puedes hacer con él.")}</p>
      {/if}
    </aside>
  </div>
</section>

<style>
  .lib {
    display: flex;
    min-width: 0;
    min-height: 0;
    flex: 1 1 0;
    flex-direction: column;
    gap: 8px;
    padding: 8px;
    background: var(--m-frame);
  }
  .bar {
    display: flex;
    min-width: 0;
    flex: none;
    align-items: center;
    gap: 8px;
  }
  .search {
    width: 220px;
    min-width: 120px;
    flex: 0 1 220px;
  }
  .count {
    flex: none;
    color: var(--m-muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .lib > :global(.m-note) {
    margin: 0;
  }
  .body {
    display: grid;
    min-height: 0;
    flex: 1 1 0;
    grid-template-columns: minmax(0, 1fr) 288px;
    gap: 8px;
  }
  .media-table,
  .detail {
    display: flex;
    min-height: 0;
    flex-direction: column;
    overflow: hidden;
  }
  .m-tbl th {
    position: sticky;
    top: 0;
    z-index: 1;
  }
  .m-tbl tbody tr {
    cursor: default;
  }
  .m-tbl tbody tr:hover > td {
    background: var(--m-raised);
  }
  .m-tbl tbody tr[aria-current="true"] > td,
  .m-tbl tbody tr[aria-current="true"]:hover > td {
    background: var(--m-blue-soft);
  }
  .pic {
    width: 58px;
    padding-right: 0;
  }
  .thumb {
    display: grid;
    width: 48px;
    height: 27px;
    place-items: center;
    overflow: hidden;
    border-radius: 2px;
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
  .file button {
    max-width: 240px;
    overflow: hidden;
    color: var(--m-text);
    font-weight: 600;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .num {
    font-variant-numeric: tabular-nums;
    text-align: right;
    white-space: nowrap;
  }
  /* What a file is used for may take two lines: the table never gets wider
     than its box (QA ui-137f, F-358). */
  .use {
    min-width: 120px;
  }
  .unused {
    color: var(--m-muted);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .drop {
    margin: 10px;
    padding: 12px;
    border: 1px dashed var(--m-line);
    border-radius: 4px;
    color: var(--m-muted);
    text-align: center;
  }
  .none {
    display: grid;
    justify-items: center;
    gap: 6px;
    padding: 40px 12px 8px;
    color: var(--m-muted);
    text-align: center;
  }
  .none b {
    color: var(--m-text);
    font-weight: 600;
  }
  .chosen {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .big {
    display: grid;
    aspect-ratio: 16 / 9;
    place-items: center;
    margin: 10px 10px 4px;
    overflow: hidden;
    border: 1px solid var(--m-edge);
    border-radius: 3px;
    background: #000000;
    color: var(--m-muted);
  }
  .big img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .facts {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 6px 10px;
    margin: 0;
    padding: 6px 10px 10px;
  }
  .facts dt {
    color: var(--m-muted);
  }
  .facts dd {
    margin: 0;
    overflow-wrap: anywhere;
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .acts {
    display: grid;
    gap: 6px;
    padding: 0 10px 10px;
  }
  .acts :global(.m-btn) {
    justify-content: flex-start;
  }
  .path {
    margin: 0;
    padding: 0 10px 10px 34px;
    color: var(--m-muted);
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  /* The minimum window: the file's data go under the table's toolbar. */
  @media (max-width: 1100px) {
    .body {
      grid-template-columns: minmax(0, 1fr) 248px;
    }
    .search {
      flex-basis: 140px;
    }
  }
</style>
