<script lang="ts">
  import { localizeError } from "../i18n/diagnostics";
  import { formatPercent, t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import { formatBytes, formatDuration } from "../utils/format";

  /**
   * The disc at the foot of every screen: one bar that fills as the disc
   * does, with how much is used of how much, the length and the quality.
   * (The owner chose a plain bar on 2026-11-27: with 50 episodes a block per
   * episode was too thin to tell one from another. The episode is chosen in
   * the columns of each stage.)
   */
  const project = $derived(projectStore.project);
  const plan = $derived(projectStore.plan);
  const capacity = $derived(
    plan?.capacityBytes ??
      ({ bd25: 25_000_000_000, bd50: 50_000_000_000, dvd9: 8_540_000_000, dvd5: 4_700_000_000 } as const)[
        project?.disc.capacity ?? "dvd5"
      ],
  );
  const used = $derived(projectStore.planUsedBytes);
  const failed = $derived(!plan && Boolean(projectStore.planError));
  const tooFull = $derived(Boolean(plan && !plan.feasible) || failed);
  const percent = $derived(capacity > 0 ? Math.min(100, (used * 100) / capacity) : 0);
</script>

{#if project}
  <section class="map" aria-label={t("Espacio usado en el disco")}>
    <b class="name">{t("Disco")}</b>
    <div
      class="bar"
      class:bad={tooFull}
      role="meter"
      aria-label={t("Espacio usado en el disco")}
      aria-valuemin="0"
      aria-valuemax="100"
      aria-valuenow={Math.round(percent)}
      aria-valuetext={plan ? `${formatBytes(used)} ${t("de")} ${formatBytes(capacity)}` : t("Sin plan")}
    >
      <i style={`width:${tooFull ? 100 : percent}%`}></i>
    </div>
    <p class="tot" class:bad={tooFull} title={failed ? `${t("No se pudo calcular el plan")}: ${localizeError(projectStore.planError ?? "")}` : undefined}>
      {#if plan}
        <b>{projectStore.planIsCeiling ? t("hasta {size}", { size: formatBytes(used) }) : formatBytes(used)}</b>
        {t("de")} {formatBytes(capacity)} · {formatPercent(percent)}
        <span class="sep">·</span>
        {formatDuration(plan.totalDurationMs)}
        <span class="q">{tooFull ? t("No cabe: reduce la calidad o usa varios discos") : projectStore.qualityLabel}</span>
      {:else if failed}
        <span class="q">{t("No se pudo calcular el plan")}: {localizeError(projectStore.planError ?? "")}</span>
      {:else}
        {projectStore.planBusy
          ? t("Calculando…")
          : project.episodes.length > 0
            ? t("El plan se actualiza automáticamente")
            : t("Añade vídeos para calcular el espacio")}
      {/if}
    </p>
  </section>
{/if}

<style>
  .map {
    display: grid;
    min-width: 0;
    grid-template-columns: auto minmax(120px, 1fr) minmax(0, auto);
    align-items: center;
    gap: 12px;
    padding: 0 12px 0 0;
    border-top: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .name {
    display: flex;
    height: 100%;
    align-items: center;
    padding: 0 12px;
    border-right: 1px solid var(--m-edge);
    background: var(--m-raised);
  }
  .bar {
    height: 12px;
    overflow: hidden;
    border: 1px solid var(--m-btn-edge);
    border-radius: 6px;
    background: var(--m-well);
  }
  .bar > i {
    display: block;
    height: 100%;
    border-radius: 6px 0 0 6px;
    background: linear-gradient(var(--m-blue), var(--m-blue-lo));
  }
  .bar.bad > i {
    background: var(--m-danger-fill);
  }
  .tot {
    margin: 0;
    color: var(--m-muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .tot b {
    color: var(--m-text);
  }
  .sep {
    margin: 0 4px;
  }
  .q {
    margin-left: 6px;
    color: var(--m-ok);
  }
  .tot.bad .q {
    color: var(--m-danger);
  }
  .tot {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* In a narrow window the quality word goes; a disc that does not fit
     keeps saying so in words, not only in red. */
  @media (max-width: 1240px) {
    .tot:not(.bad) .q {
      display: none;
    }
  }
</style>
