<!--
  "Space and quality" of the modern interface (version 2 of the mock-up): a
  table with one row per episode (length, priority, video and audio rate,
  size, copied or re-encoded) and, on the right, the budget of the disc, the
  layer break and the encoding in force. The encoding settings themselves
  are chosen in "Produce disc" (one place per setting); here they are read.
-->
<script lang="ts">
  import { untrack } from "svelte";
  import * as actions from "../actions";
  import type { EncodingPriority } from "../api/bindings";
  import { copyNote } from "../i18n/copyNotes";
  import { localizeDiagnostic } from "../i18n/diagnostics";
  import { formatPercent, i18n, t } from "../i18n/index.svelte";
  import { FIXED_RATE_MAX_KBPS, projectStore } from "../stores/project.svelte";
  import { formatBytes, formatDuration } from "../utils/format";
  import { CAPACITY_NAME } from "./discFormat";
  import { pictureRate, pictureSize } from "./media";
  import MIcon from "./MIcon.svelte";
  import QualityWindow from "./QualityWindow.svelte";

  let testing = $state(false);
  const testEpisode = $derived(projectStore.selectedEpisode ?? projectStore.episodes[0] ?? null);

  const project = $derived(projectStore.project);
  const plan = $derived(projectStore.plan);
  const episodes = $derived(projectStore.episodes);
  const isAvchd = $derived(project?.disc.mode === "avchd");
  const dvdVideo = $derived(project?.disc.video.kind === "dvd" ? project.disc.video : null);
  const capacityBytes = $derived(plan?.capacityBytes ?? 0);
  const totalMs = $derived(episodes.reduce((sum, episode) => sum + projectStore.episodeEffectiveDuration(episode), 0));
  // An episode at the disc's maximum gets «up to» that rate: an easy video
  // uses less (F-1033: the table read 9.788 where the disc had 5.535).
  type PlannedEpisode = NonNullable<typeof plan>["perEpisode"][number];
  function atMax(entry: PlannedEpisode): boolean {
    return entry.maxVideoKbps > 0 && entry.videoKbps >= entry.maxVideoKbps;
  }
  const allAtMax = $derived((plan?.perEpisode.length ?? 0) > 0 && (plan?.perEpisode ?? []).every(atMax));
  function rateLabel(kbps: number, upTo: boolean): string {
    const rate = kbps.toLocaleString(i18n.locale);
    return upTo ? t("hasta {rate} kb/s", { rate }) : `${rate} kb/s`;
  }
  const averageKbps = $derived.by(() => {
    const entries = plan?.perEpisode ?? [];
    const total = entries.reduce((sum, entry) => sum + entry.durationMs, 0);
    if (!plan || total <= 0) return plan?.videoKbps ?? 0;
    return Math.round(entries.reduce((sum, entry) => sum + entry.videoKbps * entry.durationMs, 0) / total);
  });
  const estimatedTotal = $derived((plan?.perEpisode ?? []).reduce((sum, entry) => sum + entry.estimatedBytes, 0));
  const planWarnings = $derived((plan?.warnings ?? []).filter((warning) => warning.severity !== "info"));
  const layerBreakPercent = $derived(
    plan?.layerBreakSector !== undefined && plan?.layerBreakSector !== null && capacityBytes > 0
      ? Math.min(100, (plan.layerBreakSector * 2048 * 100) / capacityBytes)
      : null,
  );

  const priorities: Array<{ id: EncodingPriority; label: string; hint: string }> = [
    { id: "low", label: "Baja", hint: "Menos bits, más espacio" },
    { id: "medium", label: "Media", hint: "Equilibrio" },
    { id: "high", label: "Alta", hint: "Más bits, mejor calidad" },
  ];

  // The budget as one bar: video, audio, subtitles, menus and the rest.
  const parts = $derived.by(() => {
    if (!plan || plan.capacityBytes <= 0) return [];
    const of = (bytes: number) => Math.max(0, (bytes / plan.capacityBytes) * 100);
    return [
      { id: "video", label: "Reservado para vídeo", bytes: plan.videoBudgetBytes, width: of(plan.videoBudgetBytes) },
      { id: "audio", label: "Reservado para audio", bytes: plan.episodeAudioBytes, width: of(plan.episodeAudioBytes) },
      { id: "subs", label: "Reservado para subtítulos", bytes: plan.subtitleBytes, width: of(plan.subtitleBytes) },
      { id: "menus", label: "Reservado para menús e intro", bytes: plan.menusBytes + plan.introBytes, width: of(plan.menusBytes + plan.introBytes) },
    ];
  });

  // The curve: the video rate of each episode along the disc.
  const W = 640;
  const H = 150;
  const curve = $derived.by(() => {
    const entries = plan?.perEpisode ?? [];
    const total = entries.reduce((sum, entry) => sum + entry.durationMs, 0);
    if (entries.length === 0 || total <= 0) return null;
    const top = Math.max(1000, ...entries.map((entry) => entry.videoKbps)) * 1.15;
    let cursor = 0;
    let path = "";
    for (const entry of entries) {
      const x0 = (cursor / total) * W;
      cursor += entry.durationMs;
      const x1 = (cursor / total) * W;
      const y = H - (entry.videoKbps / top) * H;
      path += `${path ? " L" : "M"} ${x0.toFixed(1)} ${y.toFixed(1)} L ${x1.toFixed(1)} ${y.toFixed(1)}`;
    }
    const target = H - ((plan?.videoKbps ?? 0) / top) * H;
    const layer = layerBreakPercent === null ? null : (layerBreakPercent / 100) * W;
    return { path, area: `${path} L ${W} ${H} L 0 ${H} Z`, target, layer, top };
  });

  function profileName(): string {
    if (isAvchd) return "H.264/AVC";
    if (plan?.profile === "d1") return t("MPEG-2 · resolución completa (D1)");
    if (plan?.profile === "halfD1") return t("MPEG-2 · media resolución (Half-D1)");
    return plan?.profile ?? "—";
  }

  // "Fixed": the episode keeps its own rate, out of the shared budget.
  function fixedKbps(episode: (typeof episodes)[number]): number | null {
    return episode.encodeOverride?.videoKbps ?? null;
  }

  function fixRate(episode: (typeof episodes)[number], plannedKbps: number | undefined) {
    projectStore.setEpisodeFixedRate(episode.id, plannedKbps ?? plan?.videoKbps ?? (isAvchd ? 8_000 : 5_000));
  }

  // A rate typed above the most Kinodisc accepts, kept to say so (F-980).
  let tooHigh = $state<Record<string, { typed: number; max: number }>>({});

  // The most this disc takes per episode, kept while the plan is being
  // recomputed (each change clears it): a rate typed in that moment is held
  // to the last known maximum, not to 40.000 (F-1007).
  let maxSeen = $state<Record<string, number>>({});

  function maxFor(episodeId: string): number {
    const planned = plan?.perEpisode.find((entry) => entry.episode === episodeId);
    const max = planned?.maxVideoKbps || untrack(() => maxSeen[episodeId]) || FIXED_RATE_MAX_KBPS;
    return Math.min(FIXED_RATE_MAX_KBPS, max);
  }

  // When a plan arrives: remember its maxima, and lower a fixed rate that
  // passed one while there was no plan, with the same note.
  $effect(() => {
    if (!plan) return;
    const seen: Record<string, number> = {};
    for (const entry of plan.perEpisode) if (entry.maxVideoKbps > 0) seen[entry.episode] = entry.maxVideoKbps;
    untrack(() => {
      maxSeen = seen;
      for (const episode of episodes) {
        const fixed = fixedKbps(episode);
        const max = seen[episode.id];
        if (fixed === null || !max || fixed <= Math.min(FIXED_RATE_MAX_KBPS, max)) continue;
        const capped = Math.min(FIXED_RATE_MAX_KBPS, max);
        tooHigh = { ...tooHigh, [episode.id]: { typed: tooHigh[episode.id]?.typed ?? fixed, max: capped } };
        projectStore.setEpisodeFixedRate(episode.id, capped);
      }
    });
  });

  // The field shows the rate grouped like the rest of the screen («16.000»,
  // F-1003), so it reads whatever separators the person types.
  function rateFrom(input: HTMLInputElement): number | null {
    const digits = input.value.replace(/[^0-9]/g, "");
    const value = Number(digits);
    return digits !== "" && Number.isFinite(value) ? value : null;
  }

  function rateText(kbps: number | null): string {
    return kbps === null ? "" : kbps.toLocaleString(i18n.locale);
  }

  // A priority puts a fixed-rate episode back in the shared budget; say so
  // (F-1005) until the person fixes a rate again.
  let released = $state<Record<string, number>>({});

  function choosePriority(episode: (typeof episodes)[number], priority: EncodingPriority) {
    const fixed = fixedKbps(episode);
    const { [episode.id]: _, ...rest } = released;
    released = fixed !== null ? { ...rest, [episode.id]: fixed } : rest;
    if (fixed !== null) {
      const { [episode.id]: _gone, ...left } = tooHigh;
      tooHigh = left;
    }
    projectStore.setEpisodePriority(episode.id, priority);
  }
</script>

{#if testing && testEpisode}
  <QualityWindow episode={testEpisode} onclose={() => (testing = false)} />
{/if}

<div class="screen">
  <section class="main">
    <header class="m-head">
      <span>{t("Episodios")}</span>
      <span class="m-sub">{t("{count}, {length} en total", { count: episodes.length, length: formatDuration(totalMs) })}</span>
      <span class="m-grow"></span>
      {#if plan}
        <span class="m-chip m-chip-blue" title={allAtMax ? t("Es el máximo que admite este disco para el episodio: un vídeo fácil de comprimir usa menos.") : ""}>{allAtMax ? rateLabel(averageKbps, true) : `${averageKbps.toLocaleString(i18n.locale)} kb/s ${t("promedio")}`}</span>
        <span class={`m-chip ${plan.feasible ? "m-chip-ok" : "m-chip-bad"}`}>{t(plan.feasible ? "Viable" : "No viable")}</span>
      {/if}
      <span class="m-sub">{projectStore.planBusy ? t("Calculando plan…") : t("Plan automático")}</span>
      <button
        type="button"
        class="m-btn m-btn-sm"
        onclick={() => (testing = true)}
        disabled={!testEpisode || !plan}
        title={t("Codifica 10 segundos como en el disco y los compara con el original")}
      >
        <MIcon name="gauge" size={14} />{testEpisode ? t("Probar calidad de «{title}»", { title: testEpisode.title }) : t("Probar calidad")}
      </button>
    </header>

    <div class="m-scroll">
      {#if episodes.length === 0}
        <p class="m-say">{t("Añade episodios para generar la curva VBR.")}</p>
      {:else}
        <table class="m-tbl eps">
          <thead>
            <tr>
              <th>{t("Episodio")}</th>
              <th class="r">{t("Duración")}</th>
              <th title={t("El promedio global se mantiene; los bits se redistribuyen.")}>{t("Prioridad")}</th>
              <th class="r rate">{t("Tasa de vídeo")}</th>
              <th class="r">{t("Audio")}</th>
              <th class="r">{t("Tamaño")}</th>
              <th>{t("Vídeo")}</th>
            </tr>
          </thead>
          <tbody>
            {#each episodes as episode (episode.id)}
              {@const planned = plan?.perEpisode.find((entry) => entry.episode === episode.id)}
              {@const asset = projectStore.assetFor(episode.video)}
              <tr aria-selected={episode.id === projectStore.selectedEpisodeId}>
                <td>
                  <button type="button" class="ep" onclick={() => projectStore.chooseEpisode(episode.id)}>
                    <b>{episode.number}</b>
                    <span class="title">{episode.title}</span>
                    {#if asset}<small>{pictureSize(asset)} · {pictureRate(asset)}</small>{/if}
                  </button>
                </td>
                <td class="r num">{formatDuration(projectStore.episodeEffectiveDuration(episode))}</td>
                <td>
                  <div class="m-seg" role="group" aria-label={t("Prioridad del episodio {number}", { number: episode.number })}>
                    {#each priorities as option (option.id)}
                      <button type="button" title={t(option.hint)} aria-pressed={fixedKbps(episode) === null && episode.encodingPriority === option.id}
                        onclick={() => choosePriority(episode, option.id)}>{t(option.label)}</button>
                    {/each}
                    <button type="button" title={t("Tasa de vídeo fija: no entra en el reparto; los demás episodios se reparten lo que queda")}
                      aria-pressed={fixedKbps(episode) !== null}
                      onclick={() => { const { [episode.id]: _, ...rest } = released; released = rest; fixRate(episode, planned?.videoKbps); }}>{t("Fija")}</button>
                  </div>
                </td>
                <td class="r num rate">
                  {#if fixedKbps(episode) !== null}
                    <span class="rate-field">
                      <input class="m-field m-num" type="text" inputmode="numeric" autocomplete="off"
                        value={rateText(fixedKbps(episode))}
                        title={t("Este disco admite hasta {max} kb/s para este episodio", { max: maxFor(episode.id).toLocaleString(i18n.locale) })}
                        aria-label={t("Tasa de vídeo fija del episodio {number} en kb/s", { number: episode.number })}
                        onchange={(event) => {
                          const value = rateFrom(event.currentTarget);
                          if (value !== null) {
                            // The most this disc takes for the episode
                            // (F-997, F-999): the field keeps the rate the
                            // disc will really use.
                            const max = maxFor(episode.id);
                            const { [episode.id]: _, ...rest } = tooHigh;
                            tooHigh = value > max ? { ...rest, [episode.id]: { typed: value, max } } : rest;
                            projectStore.setEpisodeFixedRate(episode.id, Math.min(value, max));
                            event.currentTarget.value = rateText(fixedKbps(episode));
                          } else event.currentTarget.value = rateText(fixedKbps(episode));
                        }} />
                      <small>kb/s</small>
                    </span>
                  {:else}
                    {#if planned}<span title={atMax(planned) ? t("Es el máximo que admite este disco para el episodio: un vídeo fácil de comprimir usa menos.") : undefined}>{rateLabel(planned.videoKbps, atMax(planned))}</span>{:else}{t("sin plan")}{/if}
                  {/if}
                </td>
                <td class="r num">{planned ? `${planned.audioKbps.toLocaleString(i18n.locale)} kb/s` : "—"}</td>
                <td class="r num">{planned ? formatBytes(planned.estimatedBytes) : "—"}</td>
                <td>
                  {#if planned?.streamCopy}
                    <span class="m-chip m-chip-ok" title={copyNote(planned.streamCopyCode, planned.streamCopyNote ?? "")}>{t("se copia")}</span>
                  {:else if planned}
                    <span class="m-chip" title={planned.streamCopyNote ? copyNote(planned.streamCopyCode, planned.streamCopyNote) : ""}>{t("se codifica")}</span>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
          {#if plan}
            <tfoot>
              <tr>
                <td><b>{t("Total")}</b></td>
                <td class="r num">{formatDuration(totalMs)}</td>
                <td></td>
                <td class="r num">{rateLabel(averageKbps, allAtMax)}</td>
                <td></td>
                <td class="r num">{formatBytes(estimatedTotal)}</td>
                <td></td>
              </tr>
            </tfoot>
          {/if}
        </table>
        <!-- A rate typed above the most Kinodisc takes, said under the table
             so the row keeps its layout (F-980, F-990). -->
        {#each episodes as episode (episode.id)}
          {#if tooHigh[episode.id] && fixedKbps(episode) === tooHigh[episode.id].max}
            <p class="m-note m-note-warn" role="status">
              {t("Episodio {number}: {typed} kb/s pasa del máximo de este disco; queda en {max} kb/s.", { number: episode.number, typed: tooHigh[episode.id].typed.toLocaleString(i18n.locale), max: tooHigh[episode.id].max.toLocaleString(i18n.locale) })}
            </p>
          {/if}
          {#if released[episode.id] !== undefined && fixedKbps(episode) === null}
            <p class="m-note" role="status">
              {t("Episodio {number}: se quitó la tasa fija de {rate} kb/s; vuelve al reparto.", { number: episode.number, rate: released[episode.id].toLocaleString(i18n.locale) })}
            </p>
          {/if}
        {/each}
      {/if}

      {#if episodes.length > 1}
        <p class="m-say small">{t("Subir la prioridad de un episodio le da más bits y se los quita a los demás: el total del disco no cambia.")} {t("«Fija» le da una tasa propia; los demás se reparten lo que queda.")}</p>
      {/if}
      {#if plan && !plan.feasible}
        <p class="m-note m-note-bad" role="alert">{t("Buffer underflow probable: reduce la prioridad de los episodios largos o cambia a Half-D1 / DVD-9.")}</p>
      {/if}
      {#each planWarnings as warning (warning.code + warning.message)}
        <p class={`m-note ${warning.severity === "error" ? "m-note-bad" : "m-note-warn"}`} title={warning.code}>{localizeDiagnostic(warning)}</p>
      {/each}

      <details class="m-acc">
        <summary>{t("Curva de asignación")}<span>{t("objetivo")} {plan ? `${plan.videoKbps.toLocaleString(i18n.locale)} kb/s` : "—"}</span></summary>
        {#if curve}
          <svg class="curve" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label={t("Curva de asignación")}>
            <path d={curve.area} class="area" />
            <path d={curve.path} class="line" />
            <line x1="0" x2={W} y1={curve.target} y2={curve.target} class="target" />
            {#if curve.layer !== null}
              <line x1={curve.layer} x2={curve.layer} y1="0" y2={H} class="layer" />
            {/if}
          </svg>
          <p class="legend">
            <span><i class="sw line"></i>{t("tasa de cada episodio")}</span>
            <span><i class="sw target"></i>{t("objetivo")}</span>
            {#if curve.layer !== null}<span><i class="sw layer"></i>{t("corte de capa")}</span>{/if}
          </p>
        {:else}
          <p class="m-say">{t("El plan se actualizará automáticamente al cambiar el proyecto.")}</p>
        {/if}
      </details>
    </div>
  </section>

  <aside class="side" aria-label={t("Presupuesto")}>
    <header class="m-head"><span>{t("Presupuesto")}</span><span class="m-sub">{project ? CAPACITY_NAME[project.disc.capacity] : ""}</span></header>
    <div class="m-scroll">
      {#if plan}
        <p class="fill">
          <b>{formatBytes((plan.capacityBytes * plan.fillPpm) / 1_000_000)}</b>
          {t("de {size} que admite el disco", { size: formatBytes(plan.capacityBytes) })}
        </p>
        <div class="stack" role="img" aria-label={t("Llenado previsto")}>
          {#each parts as part (part.id)}
            <i class={part.id} style={`width:${part.width}%`}></i>
          {/each}
        </div>
        <div class="m-rows">
          {#each parts as part (part.id)}
            <div class="m-row"><span class="m-label"><i class={`dot ${part.id}`}></i>{t(part.label)}</span><span class="read">{formatBytes(part.bytes)}</span></div>
          {/each}
          <div class="m-row"><span class="m-label">{t("Capacidad")}</span><span class="read">{formatBytes(plan.capacityBytes)}</span></div>
          <div class="m-row"><span class="m-label">{t("Llenado previsto")}</span><span class="read" class:bad={!plan.feasible}>{t("hasta {size}", { size: formatPercent(plan.fillPpm / 10_000) })}</span></div>
        </div>
      {:else}
        <p class="m-say">{projectStore.planBusy ? t("Calculando plan…") : "—"}</p>
      {/if}

      {#if !isAvchd}
        <details class="m-acc">
          <summary>{t("Corte de capa")}<span>{plan?.layerBreakSector != null ? formatPercent(layerBreakPercent ?? 0) : t("solo DVD-9")}</span></summary>
          {#if plan?.layerBreakSector !== null && plan?.layerBreakSector !== undefined}
            <div class="m-rows">
              <div class="m-row"><span class="m-label">{t("Sector")}</span><span class="read">{plan.layerBreakSector}</span></div>
              <div class="m-row"><span class="m-label">{t("Modo")}</span><span class="read">{plan.layerBreakMode?.toUpperCase()}</span></div>
              <div class="m-row"><span class="m-label">{t("Bytes")}</span><span class="read">{formatBytes(plan.layerBreakSector * 2048)}</span></div>
            </div>
            <p class="m-say small">{t("Alineado a bloques ECC de 16 sectores. La autoría ajusta el corte de capa al PGC más cercano durante la grabación.")}</p>
          {:else}
            <p class="m-say small">{t("Selecciona DVD-9 para calcular el punto de cambio de capa PTP/OTP.")}</p>
          {/if}
        </details>
      {/if}

      <h2 class="group">{t("Codificación")}</h2>
      <div class="m-rows">
        <div class="m-row"><span class="m-label">{t("Perfil")}</span><span class="read">{profileName()}</span></div>
        <div class="m-row"><span class="m-label">{t("2 pasadas")}</span><span class="read">{isAvchd ? t("Sí con CPU; una con GPU") : dvdVideo?.twoPass ? t("Sí") : t("No")}</span></div>
        {#if dvdVideo}
          <div class="m-row"><span class="m-label">{t("Primera pasada")}</span><span class="read">{dvdVideo.fullFirstPass ? t("Completa") : t("Rápida")}</span></div>
        {/if}
      </div>
      <div class="foot">
        <button type="button" class="m-btn m-btn-sm" onclick={actions.produce} disabled={episodes.length === 0}>
          <MIcon name="disc" size={14} />{t("Cambiar en «Producir disco»")}
        </button>
      </div>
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
    background: var(--m-panel);
  }
  .main > .m-head,
  .side > .m-head {
    height: 40px;
  }
  .eps td {
    padding: 4px 10px;
    vertical-align: middle;
  }
  .r {
    text-align: right;
  }
  .num {
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  /* The fixed-rate field stays in its own column (F-979): the field on top,
     what the disc gets under it. */
  .eps .rate {
    min-width: 150px;
  }
  /* Baja, Media, Alta and Fija stay on one line (F-990). */
  .eps .m-seg {
    flex-wrap: nowrap;
    white-space: nowrap;
  }
  /* The field sits in the middle of its row and never past it (F-1011). */
  .rate-field {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    vertical-align: middle;
  }
  .rate-field input {
    width: 84px;
    flex: none;
  }
  .ep {
    display: grid;
    grid-template-columns: 22px minmax(0, 1fr);
    column-gap: 6px;
    min-width: 180px;
    color: var(--m-text);
    text-align: left;
  }
  .ep b {
    grid-row: span 2;
    color: var(--m-muted);
    font-variant-numeric: tabular-nums;
  }
  .ep .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ep small {
    color: var(--m-muted);
    font-size: 11px;
  }
  tr[aria-selected="true"] .ep small,
  tr[aria-selected="true"] .ep b {
    color: var(--m-on-soft);
  }
  tfoot td {
    padding: 6px 10px;
    border-top: 1px solid var(--m-edge);
    background: var(--m-raised);
  }
  .main :global(.m-note) {
    margin: 8px 10px 0;
  }
  .curve {
    display: block;
    width: calc(100% - 20px);
    height: 150px;
    margin: 8px 10px 0;
    border: 1px solid var(--m-edge);
    border-radius: 3px;
    background: var(--m-well);
  }
  .curve .area {
    fill: var(--m-blue-soft);
  }
  .curve .line {
    fill: none;
    stroke: var(--m-blue);
    stroke-width: 2;
    vector-effect: non-scaling-stroke;
  }
  .curve .target {
    stroke: var(--m-text);
    stroke-dasharray: 6 5;
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }
  .curve .layer {
    stroke: var(--m-amber);
    stroke-dasharray: 4 4;
    stroke-width: 1.5;
    vector-effect: non-scaling-stroke;
  }
  .legend {
    display: flex;
    gap: 14px;
    margin: 0;
    padding: 6px 10px 12px;
    color: var(--m-muted);
    font-size: 12px;
  }
  .legend span {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .sw {
    display: inline-block;
    width: 16px;
    height: 0;
    border-top: 2px solid var(--m-blue);
  }
  .sw.target {
    border-top: 1px dashed var(--m-text);
  }
  .sw.layer {
    border-top: 2px dashed var(--m-amber);
  }
  .side {
    --m-label: 128px;
    display: flex;
    width: 300px;
    min-height: 0;
    flex: none;
    flex-direction: column;
    border-left: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .fill {
    margin: 0;
    padding: 10px 10px 6px;
    color: var(--m-muted);
  }
  .fill b {
    color: var(--m-text);
    font-size: 15px;
  }
  .stack {
    display: flex;
    height: 14px;
    margin: 0 10px 4px;
    overflow: hidden;
    border: 1px solid var(--m-btn-edge);
    border-radius: 3px;
    background: var(--m-well);
  }
  .stack i,
  .dot {
    display: block;
  }
  .video {
    background: var(--m-blue);
  }
  .audio {
    background: var(--m-amber);
  }
  .subs {
    background: var(--m-ok);
  }
  .menus {
    background: var(--m-muted);
  }
  .dot {
    display: inline-block;
    width: 8px;
    height: 8px;
    margin-right: 6px;
    border-radius: 2px;
  }
  .read {
    color: var(--m-text);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .read.bad {
    color: var(--m-danger);
  }
  .group {
    margin: 0;
    padding: 10px 10px 0;
    border-top: 1px solid var(--m-line-soft);
    color: var(--m-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .small {
    font-size: 12px;
    line-height: 1.45;
  }
  .side {
    --m-label: 170px;
  }
  .foot {
    display: flex;
    justify-content: flex-end;
    padding: 4px 10px 12px;
  }
</style>
