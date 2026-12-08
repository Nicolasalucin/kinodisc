<!--
  Intro and credits (1.3.9, item H): compares the sound of each episode
  with the next, lists the intro and the credits they share, and cuts the
  ones the person leaves marked. Nothing is cut before «Recortar lo marcado».
-->
<script lang="ts">
  import { t } from "../i18n/index.svelte";
  import { projectStore, type RepeatRow } from "../stores/project.svelte";
  import { formatDuration } from "../utils/format";
  import MIcon from "./MIcon.svelte";
  import Window from "./Window.svelte";

  let { onclose }: { onclose: () => void } = $props();

  let rows = $state<RepeatRow[] | null>(null);
  let cutIntro = $state<Record<string, boolean>>({});
  let cutCredits = $state<Record<string, boolean>>({});
  let searching = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);

  const withSound = $derived(
    projectStore.episodes.filter((episode) => (projectStore.assetFor(episode.video)?.probe.audio.length ?? 0) > 0).length,
  );
  // Episodes whose file marks chapters: one is enough to search (nightly.4).
  const withMarks = $derived(
    projectStore.episodes.filter((episode) => {
      const probe = projectStore.assetFor(episode.video)?.probe;
      return (probe?.audio.length ?? 0) > 0 && (probe?.chapters?.length ?? 0) >= 2;
    }).length,
  );
  const canSearch = $derived(withSound >= 2 || withMarks > 0);
  const marked = $derived(
    rows ? rows.filter((row) => (row.intro && cutIntro[row.episodeId]) || (row.credits && cutCredits[row.episodeId])).length : 0,
  );

  function span(pair: [number, number]): string {
    return `${formatDuration(pair[0])} – ${formatDuration(pair[1])}`;
  }

  async function search() {
    if (searching) return;
    searching = true;
    error = null;
    notice = null;
    try {
      const found = await projectStore.detectRepeats();
      if (!found) {
        error = projectStore.error;
        return;
      }
      rows = found;
      // An episode trimmed by hand keeps its trim unless it is marked (F-1297).
      cutIntro = Object.fromEntries(found.map((row) => [row.episodeId, row.intro !== null && !projectStore.episodeHasTrim(row.episodeId, "start")]));
      cutCredits = Object.fromEntries(found.map((row) => [row.episodeId, row.credits !== null && !projectStore.episodeHasTrim(row.episodeId, "end")]));
      if (found.every((row) => !row.intro && !row.credits && !row.introLater && !row.creditsEarlier)) {
        notice = t("No se encontró ningún tramo que se repita entre episodios.");
      }
    } finally {
      searching = false;
    }
  }

  function apply() {
    if (!rows) return;
    const { cut, refused } = projectStore.applyRepeats(
      rows.map((row) => ({ row, intro: cutIntro[row.episodeId] ?? false, credits: cutCredits[row.episodeId] ?? false })),
    );
    error = refused > 0 ? t("{count} recortes no se hicieron porque dejaban el vídeo demasiado corto.", { count: refused }) : null;
    notice = t("{count} recortes hechos. Se deshacen con Deshacer.", { count: cut });
  }
</script>

<Window title={t("Intro y créditos")} sub={withSound === 1 ? t("1 episodio con sonido") : t("{count} episodios con sonido", { count: withSound })} width={620} busy={searching} {onclose}>
  <p class="m-say lead">
    {t("Kinodisc compara el sonido de cada episodio con el siguiente y lee los capítulos que marque el archivo: la intro y los créditos se pueden recortar. Revisa la lista antes de recortar.")}
  </p>

  {#if error}
    <p class="m-note m-note-warn rnote" role="alert">{error}</p>
  {/if}
  {#if notice}
    <p class="m-note rnote" role="status">{notice}</p>
  {/if}

  {#if searching}
    <p class="m-say lead" role="status">{t("Escuchando {count} episodios… puede tardar unos segundos por episodio. La ventana se puede cerrar cuando termine.", { count: withSound })}</p>
  {:else if rows}
    <table class="rtable">
      <caption class="sr">{t("Tramos repetidos por episodio")}</caption>
      <thead>
        <tr>
          <th scope="col">{t("Episodio")}</th>
          <th scope="col">{t("Intro")}</th>
          <th scope="col">{t("Créditos")}</th>
        </tr>
      </thead>
      <tbody>
        {#each rows as row (row.episodeId)}
          <tr>
            <th scope="row"><span class="num">{row.number}</span> {row.title}</th>
            <td>
              {#if row.intro}
                <label class="pick">
                  <input type="checkbox" class="m-check" bind:checked={cutIntro[row.episodeId]} />
                  <span>{t("Recortar {span}", { span: span(row.intro) })}</span>{#if row.introFromMarks}<span class="why">· {t("según los capítulos del archivo")}</span>{/if}
                </label>
              {:else if row.introLater}
                <span class="why">{t("{span}, después de una escena: no se recorta", { span: span(row.introLater) })}</span>
              {:else}
                <span class="none">{t("No encontrada")}</span>
              {/if}
            </td>
            <td>
              {#if row.credits}
                <label class="pick">
                  <input type="checkbox" class="m-check" bind:checked={cutCredits[row.episodeId]} />
                  <span>{t("Recortar desde {time}", { time: formatDuration(row.credits[0]) })}</span>{#if row.creditsFromMarks}<span class="why">· {t("según los capítulos del archivo")}</span>{/if}{#if row.afterCreditsMs > 15000}<span class="why">{t("Después del cierre hay {time} más (avance o escena): revísalo.", { time: formatDuration(row.afterCreditsMs) })}</span>{/if}
                </label>
              {:else if row.creditsEarlier}
                <span class="why">{t("{span}, lejos del final: no se recorta", { span: span(row.creditsEarlier) })}</span>
              {:else}
                <span class="none">{t("No encontrados")}</span>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    <p class="m-hint rhint">
      {t("Solo se ofrece recortar una intro que empieza en los primeros 15 s: se recorta desde el principio del episodio hasta que termina. Los créditos se ofrecen si terminan a menos de 4 minutos del final: se recortan desde ahí hasta el final, con el avance del episodio siguiente. Los tiempos son del vídeo completo.")}
    </p>
    {#if rows?.some((row) => projectStore.episodeHasTrim(row.episodeId, "start") || projectStore.episodeHasTrim(row.episodeId, "end"))}
      <p class="m-hint rhint">{t("Si un episodio ya tiene un recorte al principio, su intro queda sin marcar; si lo tiene al final, sus créditos. Márcalos si quieres reemplazar el recorte.")}</p>
    {/if}
  {/if}

  {#snippet footer()}
    <!-- Not `disabled` while searching: the pressed button would drop the focus to the page. -->
    <button type="button" class="m-btn" onclick={search} disabled={!canSearch} aria-disabled={searching}>
      <MIcon name="search" size={16} />{rows ? t("Buscar de nuevo") : t("Buscar")}
    </button>
    <span class="m-grow"></span>
    <button type="button" class="m-btn" onclick={() => !searching && onclose()} aria-disabled={searching}>{t("Cerrar")}</button>
    <button type="button" class="m-btn m-btn-go m-btn-lg" onclick={apply} disabled={!rows || marked === 0 || searching}>
      {t("Recortar lo marcado")}
    </button>
  {/snippet}
</Window>

<style>
  .lead {
    padding: 8px 10px 4px;
    font-size: 13px;
  }
  .rnote {
    margin: 6px 10px;
  }
  .rtable {
    width: calc(100% - 20px);
    margin: 6px 10px;
    border-collapse: collapse;
    font-size: 12px;
  }
  .rtable th,
  .rtable td {
    padding: 5px 6px;
    border-bottom: 1px solid var(--m-edge);
    text-align: left;
    vertical-align: middle;
  }
  .rtable thead th {
    color: var(--m-muted);
    font-weight: 600;
  }
  .rtable tbody th {
    max-width: 200px;
    overflow: hidden;
    font-weight: 400;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .num {
    display: inline-block;
    min-width: 22px;
    color: var(--m-muted);
    font-variant-numeric: tabular-nums;
  }
  .pick {
    display: flex;
    align-items: center;
    gap: 6px;
    font-variant-numeric: tabular-nums;
  }
  .why,
  .none {
    color: var(--m-muted);
  }
  .rhint {
    margin: 4px 10px 8px;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }
</style>
