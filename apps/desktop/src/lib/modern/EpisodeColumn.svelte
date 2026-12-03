<!--
  The episode column of the edit screen: what the chosen episode is called,
  where it is cut, how its picture fits the disc, its sound, what happens
  when it ends, its thumbnail and its chapters. The same settings as the
  classic properties column, one row each.
-->
<script lang="ts">
  import type { Episode_Serialize, VideoScaleMode } from "../api/bindings";
  import { copyNote } from "../i18n/copyNotes";
  import { i18n, t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import { ac3Choices, ac3TrackValid } from "../utils/audio";
  import { confirmDelete } from "../utils/confirm";
  import { formatDuration, parseDecimal } from "../utils/format";
  import MIcon from "./MIcon.svelte";

  const project = $derived(projectStore.project);
  const episode = $derived(projectStore.selectedEpisode);
  // Another episode starts at the top of the column: kept scrolled, the
  // sticky header covered its cut fields (F-639).
  let scroller = $state<HTMLDivElement>();
  $effect(() => {
    void episode?.id;
    if (scroller) scroller.scrollTop = 0;
  });
  const planEntry = $derived(episode ? (projectStore.plan?.perEpisode.find((entry) => entry.episode === episode.id) ?? null) : null);
  const thumbnail = $derived(episode ? projectStore.episodePreview(episode) : null);
  let localError = $state<string | null>(null);

  // An error belongs to the episode it was made on.
  let errorEpisode: string | null = null;
  $effect(() => {
    const id = episode?.id ?? null;
    if (id !== errorEpisode) {
      errorEpisode = id;
      localError = null;
    }
  });

  function seconds(ms: number | null): string {
    return ms === null ? "" : (ms / 1000).toFixed(1);
  }

  function setTrim(field: "start" | "end", value: string, input: HTMLInputElement) {
    if (!episode) return;
    const ms = value.trim() === "" ? null : Math.round(parseDecimal(value) * 1000);
    if (ms !== null && (!Number.isFinite(ms) || ms < 0)) {
      input.value = seconds(field === "start" ? episode.trimStartMs : episode.trimEndMs);
      return;
    }
    const accepted =
      field === "start" ? projectStore.setEpisodeTrimStart(episode.id, ms) : projectStore.setEpisodeTrimEnd(episode.id, ms);
    localError = accepted ? null : projectStore.error;
    if (!accepted) {
      projectStore.error = null;
      input.value = seconds(field === "start" ? episode.trimStartMs : episode.trimEndMs);
    }
  }

  function setAudioBitrate(kbps: number) {
    if (!episode) return;
    const audio = episode.audio.map((track, index) => ({ ...track, ac3Kbps: index === 0 ? kbps : track.ac3Kbps }));
    projectStore.updateEpisode(episode.id, { audio });
  }

  function setThumbnailTime(value: string, input: HTMLInputElement) {
    if (!episode) return;
    const ms = value.trim() === "" ? null : Math.round(parseDecimal(value) * 1000);
    if (ms !== null && (!Number.isFinite(ms) || ms < 0)) {
      input.value = seconds(episode.thumbnailTimeMs);
      return;
    }
    projectStore.updateEpisode(episode.id, { thumbnailTimeMs: ms });
  }

  async function removeEpisode() {
    if (!episode) return;
    const target = episode;
    if (!(await confirmDelete(t("¿Eliminar el episodio «{episode}»?", { episode: target.title })))) return;
    projectStore.removeEpisode(target.id);
  }

  function chapterTime(chapter: Episode_Serialize["chapters"][number]): number {
    return episode ? (episode.trimStartMs ?? 0) + projectStore.chapterTimeMs(episode, chapter) : 0;
  }
</script>

<aside class="col" aria-label={t("Episodio")}>
  <header class="m-head">
    <span>{episode ? t("Episodio {number}", { number: episode.number }) : t("Episodio")}</span>
    <span class="m-grow"></span>
    {#if episode}<span class="m-sub">{episode.title}</span>{/if}
    <button type="button" class="m-btn m-btn-flat m-btn-icon" onclick={() => (projectStore.rightCollapsed = true)} title={t("Ocultar propiedades")} aria-label={t("Ocultar propiedades")}>
      <MIcon name="right" size={16} />
    </button>
  </header>

  {#if (project?.episodes.length ?? 0) > 0}
    <!-- Which episode, and its place on the disc (the disc strip used to do it). -->
    <div class="pick">
      <select
        class="m-field"
        aria-label={t("Episodio")}
        value={episode?.id ?? ""}
        onchange={(event) => projectStore.chooseEpisode(event.currentTarget.value)}
      >
        {#each project?.episodes ?? [] as item (item.id)}
          <option value={item.id}>{item.number} · {item.title}</option>
        {/each}
      </select>
      <button
        type="button"
        class="m-btn m-btn-icon m-btn-sm"
        disabled={!episode || episode.number <= 1}
        onclick={() => episode && projectStore.moveEpisode(episode.id, -1)}
        title={t("Mover el episodio antes")}
        aria-label={t("Mover el episodio antes")}
      ><MIcon name="up" size={14} /></button>
      <button
        type="button"
        class="m-btn m-btn-icon m-btn-sm"
        disabled={!episode || episode.number >= (project?.episodes.length ?? 0)}
        onclick={() => episode && projectStore.moveEpisode(episode.id, 1)}
        title={t("Mover el episodio después")}
        aria-label={t("Mover el episodio después")}
      ><MIcon name="down" size={14} /></button>
    </div>
  {/if}

  <div class="m-scroll" bind:this={scroller}>
    {#if !episode}
      <p class="m-say">{t("Elige un episodio en la lista de arriba o añade un vídeo desde los medios.")}</p>
    {:else}
      {#if localError}
        <p class="m-note m-note-bad" role="alert">{localError}</p>
      {/if}
      <div class="m-rows">
        <div class="m-row">
          <label for="ep-title">{t("Título")}</label>
          <input id="ep-title" class="m-field" value={episode.title} oninput={(event) => projectStore.updateEpisode(episode.id, { title: event.currentTarget.value })} />
        </div>
        <div class="m-row">
          <label for="ep-start">{t("Inicio (s)")}</label>
          <input
            id="ep-start"
            class="m-field m-num"
            type="text"
            inputmode="decimal"
            value={seconds(episode.trimStartMs)}
            placeholder="0.0"
            onchange={(event) => setTrim("start", event.currentTarget.value, event.currentTarget)}
          />
        </div>
        <div class="m-row">
          <label for="ep-end">{t("Fin (s)")}</label>
          <input
            id="ep-end"
            class="m-field m-num"
            type="text"
            inputmode="decimal"
            value={seconds(episode.trimEndMs)}
            placeholder={t("fin del vídeo")}
            onchange={(event) => setTrim("end", event.currentTarget.value, event.currentTarget)}
          />
        </div>
        <div class="m-row">
          <span class="m-label" title={t("Duración efectiva")}>{t("Duración")}</span>
          <span class="read">{formatDuration(projectStore.episodeEffectiveDuration(episode))}</span>
        </div>
      </div>

      <h3 class="group">{t("Imagen")}</h3>
      <div class="m-rows">
        <div class="m-row">
          <label for="ep-scale">{t("Escalado")}</label>
          <select
            id="ep-scale"
            class="m-field"
            value={episode.scaleMode}
            onchange={(event) => projectStore.setEpisodeScaleMode(episode.id, event.currentTarget.value as VideoScaleMode)}
          >
            <option value="contain">{t("Ajustar")}</option>
            <option value="cover">{t("Rellenar")}</option>
            <option value="stretch">{t("Estirar")}</option>
            {#if projectStore.expertMode || episode.scaleMode === "letterbox"}
              <option value="letterbox">{t("Buzón (heredado)")}</option>
            {/if}
            {#if projectStore.expertMode || episode.scaleMode === "cropFill"}
              <option value="cropFill">{t("Recorte y relleno (heredado)")}</option>
            {/if}
          </select>
        </div>
        {#if project?.disc.mode === "avchd"}
          <div class="m-row stack">
            <label for="ep-video">{t("Vídeo")}</label>
            <select
              id="ep-video"
              class="m-field"
              value={episode.videoMode ?? "auto"}
              onchange={(event) => projectStore.updateEpisode(episode.id, { videoMode: event.currentTarget.value as Episode_Serialize["videoMode"] })}
            >
              <option value="auto">{t("Automático: copiar si ya es compatible")}</option>
              <option value="copy">{t("Copiar sin recodificar")}</option>
              <option value="reencode">{t("Recodificar siempre")}</option>
            </select>
          </div>
          {#if planEntry?.streamCopyNote}
            <p class={`m-note ${planEntry.streamCopy ? "m-note-ok" : ""} inrow`}>{copyNote(planEntry.streamCopyCode, planEntry.streamCopyNote)}</p>
          {/if}
        {:else if project?.disc.mode === "dvdVideo"}
          <div class="m-row stack">
            <label for="ep-video">{t("Vídeo")}</label>
            <select
              id="ep-video"
              class="m-field"
              value={episode.videoMode === "copy" ? "copy" : "auto"}
              onchange={(event) => projectStore.updateEpisode(episode.id, { videoMode: event.currentTarget.value as Episode_Serialize["videoMode"] })}
            >
              <option value="auto">{t("Recodificar en dos pasadas")}</option>
              <option value="copy">{t("Copiar sin recodificar")}</option>
            </select>
          </div>
          {#if planEntry?.streamCopyNote}
            <p class={`m-note ${planEntry.streamCopy ? "m-note-ok" : ""} inrow`}>{copyNote(planEntry.streamCopyCode, planEntry.streamCopyNote, true)}</p>
          {/if}
        {/if}
        {#if planEntry}
          <div class="m-row">
            <span class="m-label">{t("Tasa de vídeo")}</span>
            <span class="read">{planEntry.videoKbps.toLocaleString(i18n.locale)} kb/s</span>
          </div>
        {/if}
      </div>

      {#if episode.audio.length > 0}
        <h3 class="group">{t("Sonido")}</h3>
        <div class="m-rows">
          <div class="m-row">
            <label for="ep-ac3" title={t("Tasa de bits AC-3")}>AC-3</label>
            <select id="ep-ac3" class="m-field" value={episode.audio[0].ac3Kbps} onchange={(event) => setAudioBitrate(Number(event.currentTarget.value))}>
              {#each ac3Choices(episode.audio[0].format === "ac3Surround51", episode.audio[0].ac3Kbps) as kbps (kbps)}
                <option value={kbps}>{kbps} kbps</option>
              {/each}
            </select>
          </div>
          {#if !ac3TrackValid(episode.audio[0])}
            <p class="m-note m-note-bad inrow" role="alert">{t("Esta tasa no se admite: elige otra de la lista (en 5.1, 192 kbps o más).")}</p>
          {/if}
        </div>
      {/if}

      <div class="m-rows after">
        <div class="m-row">
          <label for="ep-after">{t("Al terminar")}</label>
          <select
            id="ep-after"
            class="m-field"
            value={episode.postAction}
            onchange={(event) => projectStore.updateEpisode(episode.id, { postAction: event.currentTarget.value as Episode_Serialize["postAction"] })}
          >
            <option value="returnToMenu">{t("Volver al menú")}</option>
            <option value="nextEpisode">{t("Siguiente episodio")}</option>
            <option value="stop">{t("Detener")}</option>
          </select>
        </div>
      </div>

      <details class="m-acc">
        <summary>{t("Miniatura")}<span>{episode.thumbnailTimeMs === null && !episode.thumbnailPath ? t("automática") : t("elegida")}</span></summary>
        {#if thumbnail}
          <img class="thumb" src={thumbnail} alt="" draggable="false" />
        {/if}
        <div class="m-rows wide">
          <div class="m-row">
            <label for="ep-thumb">{t("Tiempo del fotograma (s)")}</label>
            <input
              id="ep-thumb"
              class="m-field m-num"
              type="text"
              inputmode="decimal"
              value={seconds(episode.thumbnailTimeMs)}
              placeholder={t("automático")}
              onchange={(event) => setThumbnailTime(event.currentTarget.value, event.currentTarget)}
            />
          </div>
        </div>
        {#if episode.thumbnailPath || episode.thumbnailTimeMs !== null}
          <div class="foot">
            <button type="button" class="m-btn m-btn-sm" onclick={() => projectStore.updateEpisode(episode.id, { thumbnailPath: null, thumbnailTimeMs: null })}>
              {t("Restablecer")}
            </button>
          </div>
        {/if}
      </details>

      <details class="m-acc">
        <summary>{t("Capítulos")}<span>{episode.chapters.length}</span></summary>
        <ul class="chapters">
          {#each episode.chapters as chapter, index (chapter.id)}
            <li>
              <span class="n">{index + 1}</span>
              <span class="name">{chapter.title}</span>
              <span class="at">{formatDuration(chapterTime(chapter))}</span>
              {#if index > 0}
                <button
                  type="button"
                  class="m-x"
                  onclick={() => projectStore.removeChapter(episode.id, chapter.id)}
                  aria-label={t("Eliminar capítulo {index}", { index: index + 1 })}
                  title={t("Eliminar capítulo {index}", { index: index + 1 })}
                >
                  <MIcon name="close" size={12} />
                </button>
              {:else}
                <span></span>
              {/if}
            </li>
          {/each}
        </ul>
      </details>

      <div class="foot end">
        <button type="button" class="m-btn m-btn-red" onclick={removeEpisode}>
          <MIcon name="trash" size={16} />{t("Eliminar episodio")}
        </button>
      </div>
    {/if}
  </div>
</aside>

<style>
  .col {
    --m-label: 104px;
    display: flex;
    width: 300px;
    min-height: 0;
    flex: none;
    flex-direction: column;
    border-left: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .pick {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    gap: 4px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--m-line-soft);
  }
  .group {
    margin: 0;
    padding: 8px 10px 0;
    color: var(--m-muted);
    font-size: 12px;
    font-weight: 600;
  }
  /* The «Vídeo» choice is long: label above, select across the column
     (F-885: «Copiar sin recodific…» was cut at 1280 px). */
  .m-row.stack {
    grid-template-columns: minmax(0, 1fr);
    gap: 4px;
  }
  .wide {
    --m-label: 170px;
  }
  .after {
    margin-top: 4px;
    border-top: 1px solid var(--m-line-soft);
  }
  .read {
    color: var(--m-text);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .col :global(.m-note) {
    margin: 6px 10px;
  }
  .col :global(.m-note.inrow) {
    margin-top: 2px;
    font-size: 12px;
  }
  .thumb {
    display: block;
    width: calc(100% - 20px);
    aspect-ratio: 16 / 9;
    margin: 8px 10px 2px;
    border: 1px solid var(--m-edge);
    border-radius: 3px;
    background: #000000;
    object-fit: contain;
  }
  .foot {
    display: flex;
    justify-content: flex-end;
    padding: 2px 10px 10px;
  }
  .foot.end {
    justify-content: stretch;
    padding-top: 12px;
    border-top: 1px solid var(--m-line-soft);
  }
  .foot.end :global(.m-btn) {
    width: 100%;
    justify-content: center;
  }
  .chapters {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 6px 10px 10px;
    list-style: none;
  }
  .chapters li {
    display: grid;
    min-height: 26px;
    grid-template-columns: 18px minmax(0, 1fr) auto 22px;
    align-items: center;
    gap: 6px;
    padding: 0 4px;
    border: 1px solid var(--m-line-soft);
    border-radius: 3px;
  }
  .chapters .n,
  .chapters .at {
    color: var(--m-muted);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .chapters .n {
    text-align: center;
  }
  .chapters .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
