<!--
  Intro and credits in the classic interface (1.3.9, item H): the same
  search and cuts as the modern RepeatsWindow, in a classic dialog.
-->
<script lang="ts">
  import { t } from "../i18n/index.svelte";
  import { projectStore, type RepeatRow } from "../stores/project.svelte";
  import { formatDuration } from "../utils/format";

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

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "Escape" && !searching) onclose();
  }
</script>

<svelte:window {onkeydown} />

<div class="fixed inset-0 z-50 flex items-center justify-center p-4">
  <button type="button" aria-label={t("Cerrar")} class="ui-backdrop" onclick={() => !searching && onclose()}></button>
  <div class="ui-dialog max-h-[90vh] w-full max-w-2xl" role="dialog" aria-modal="true" aria-labelledby="repeats-title">
    <div class="border-b border-slate-800 px-5 py-4">
      <h2 id="repeats-title" class="text-base font-semibold text-white">{t("Intro y créditos")}</h2>
      <p class="mt-1 text-xs text-slate-400">
        {t("Kinodisc compara el sonido de cada episodio con el siguiente y lee los capítulos que marque el archivo: la intro y los créditos se pueden recortar. Revisa la lista antes de recortar.")}
      </p>
    </div>

    <div class="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-4 text-sm text-slate-200">
      {#if error}
        <p class="rounded-md bg-rose-500/10 px-3 py-2 text-xs text-rose-200" role="alert">{error}</p>
      {/if}
      {#if notice}
        <p class="rounded-md bg-slate-800/60 px-3 py-2 text-xs text-slate-200" role="status">{notice}</p>
      {/if}

      {#if searching}
        <p class="text-xs text-slate-400" role="status">{t("Escuchando {count} episodios… puede tardar unos segundos por episodio. La ventana se puede cerrar cuando termine.", { count: withSound })}</p>
      {:else if rows}
        <table class="w-full border-collapse text-xs">
          <caption class="sr-only">{t("Tramos repetidos por episodio")}</caption>
          <thead>
            <tr class="text-left text-slate-400">
              <th scope="col" class="border-b border-slate-800 py-1.5 pr-2 font-semibold">{t("Episodio")}</th>
              <th scope="col" class="border-b border-slate-800 py-1.5 pr-2 font-semibold">{t("Intro")}</th>
              <th scope="col" class="border-b border-slate-800 py-1.5 font-semibold">{t("Créditos")}</th>
            </tr>
          </thead>
          <tbody>
            {#each rows as row (row.episodeId)}
              <tr>
                <th scope="row" class="max-w-[180px] truncate border-b border-slate-800 py-1.5 pr-2 text-left font-normal">
                  <span class="inline-block min-w-[22px] text-slate-400 tabular-nums">{row.number}</span>{row.title}
                </th>
                <td class="border-b border-slate-800 py-1.5 pr-2">
                  {#if row.intro}
                    <label class="flex items-center gap-1.5 tabular-nums">
                      <input type="checkbox" bind:checked={cutIntro[row.episodeId]} />
                      <span>{t("Recortar {span}", { span: span(row.intro) })}</span>{#if row.introFromMarks}<span class="text-xs text-slate-400">· {t("según los capítulos del archivo")}</span>{/if}
                    </label>
                  {:else if row.introLater}
                    <span class="text-slate-400">{t("{span}, después de una escena: no se recorta", { span: span(row.introLater) })}</span>
                  {:else}
                    <span class="text-slate-400">{t("No encontrada")}</span>
                  {/if}
                </td>
                <td class="border-b border-slate-800 py-1.5">
                  {#if row.credits}
                    <label class="flex items-center gap-1.5 tabular-nums">
                      <input type="checkbox" bind:checked={cutCredits[row.episodeId]} />
                      <span>{t("Recortar desde {time}", { time: formatDuration(row.credits[0]) })}</span>{#if row.creditsFromMarks}<span class="text-xs text-slate-400">· {t("según los capítulos del archivo")}</span>{/if}{#if row.afterCreditsMs > 15000}<span class="block text-xs text-amber-200">{t("Después del cierre hay {time} más (avance o escena): revísalo.", { time: formatDuration(row.afterCreditsMs) })}</span>{/if}
                    </label>
                  {:else if row.creditsEarlier}
                    <span class="text-slate-400">{t("{span}, lejos del final: no se recorta", { span: span(row.creditsEarlier) })}</span>
                  {:else}
                    <span class="text-slate-400">{t("No encontrados")}</span>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
        <p class="text-xs text-slate-400">
          {t("Solo se ofrece recortar una intro que empieza en los primeros 15 s: se recorta desde el principio del episodio hasta que termina. Los créditos se ofrecen si terminan a menos de 4 minutos del final: se recortan desde ahí hasta el final, con el avance del episodio siguiente. Los tiempos son del vídeo completo.")}
        </p>
        {#if rows?.some((row) => projectStore.episodeHasTrim(row.episodeId, "start") || projectStore.episodeHasTrim(row.episodeId, "end"))}
          <p class="text-xs text-slate-400">{t("Si un episodio ya tiene un recorte al principio, su intro queda sin marcar; si lo tiene al final, sus créditos. Márcalos si quieres reemplazar el recorte.")}</p>
        {/if}
      {/if}
    </div>

    <div class="flex flex-wrap justify-end gap-2 border-t border-slate-800 px-5 py-3">
      <!-- Not `disabled` while searching: the pressed button would drop the focus to the page. -->
      <button type="button" class="ui-btn mr-auto aria-disabled:cursor-not-allowed aria-disabled:opacity-40" onclick={search} disabled={!canSearch} aria-disabled={searching}>
        {searching ? t("Buscando…") : rows ? t("Buscar de nuevo") : t("Buscar")}
      </button>
      <button type="button" class="ui-btn ui-btn-ghost" onclick={onclose} disabled={searching}>{t("Cerrar")}</button>
      <button type="button" class="ui-btn ui-btn-primary" onclick={apply} disabled={!rows || marked === 0 || searching}>
        {t("Recortar lo marcado")}
      </button>
    </div>
  </div>
</div>
