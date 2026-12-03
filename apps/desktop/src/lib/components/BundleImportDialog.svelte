<script lang="ts">
  // Unpacking a .kinodisc: how far it is and how long is left; the project
  // opens only when every file is written and checked (owner, 2026-12-03:
  // «una barra de progreso de cuanto se esta descomprimiendo todo y ahi
  // cuando termine que te abra el proyecto»).
  import { commands } from "../api/bindings";
  import { t } from "../i18n/index.svelte";
  import { ui } from "../ui/state.svelte";
  import { formatBytes } from "../utils/format";

  let cancelling = $state(false);
  let now = $state(Date.now());

  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  const job = $derived(ui.bundleImport);
  const percent = $derived(
    job && job.total > 0 ? Math.min(100, (job.done / job.total) * 100) : 0,
  );
  /** Seconds left at the speed so far; null until there is a fair measure. */
  const secondsLeft = $derived.by(() => {
    if (!job || job.total <= 0 || job.done <= 0) return null;
    const elapsed = (now - job.started) / 1000;
    if (elapsed < 3 || job.done < job.total * 0.01) return null;
    return Math.max(0, ((job.total - job.done) * elapsed) / job.done);
  });

  /** The whole phrase, so «menos de un minuto» needs no «unos» (F-898). */
  function timeLeft(seconds: number): string {
    if (seconds < 60) return t("Queda menos de un minuto");
    const minutes = Math.round(seconds / 60);
    const time =
      minutes < 60
        ? t("{count} min", { count: minutes })
        : t("{hours} h {minutes} min", { hours: Math.floor(minutes / 60), minutes: minutes % 60 });
    return t("quedan unos {time}", { time });
  }

  async function cancel(): Promise<void> {
    cancelling = true;
    await commands.bundleImportCancel();
  }
</script>

{#if job}
  <div class="fixed inset-0 z-[55] flex items-center justify-center p-4">
    <div class="ui-backdrop"></div>
    <div class="ui-dialog w-full max-w-[460px]" role="dialog" aria-modal="true" aria-labelledby="bundle-import-title">
      <div class="ui-dialog-header">
        <h2 id="bundle-import-title" class="ui-title">{t("Abriendo «{name}»", { name: job.name })}</h2>
      </div>
      <div class="flex flex-col gap-2 px-4 py-3 text-[13px]">
        <p class="text-slate-300">
          {t("Descomprimiendo y comprobando cada archivo. El proyecto se abre cuando termina.")}
        </p>
        <div
          class="bundle-bar"
          role="progressbar"
          aria-label={t("Descompresión del paquete")}
          aria-valuemin="0"
          aria-valuemax="100"
          aria-valuenow={Math.round(percent)}
        >
          <span class="bg-cyan-500" style={`width:${percent}%`}></span>
        </div>
        <p class="tabular-nums">
          {t("{done} de {total}", { done: formatBytes(job.done), total: formatBytes(job.total) })}
          · {Math.floor(percent)} %
          {#if secondsLeft !== null}
            · {timeLeft(secondsLeft)}
          {/if}
        </p>
        {#if job.filesTotal > 0}
          <p class="truncate text-slate-400" title={job.file}>
            {t("Archivo {number} de {count}: {name}", {
              number: Math.min(job.filesDone + 1, job.filesTotal),
              count: job.filesTotal,
              name: job.file.replace(/^.*\//, ""),
            })}
          </p>
        {/if}
      </div>
      <div class="ui-dialog-footer">
        <button type="button" class="ui-btn" onclick={cancel} disabled={cancelling}>
          {cancelling ? t("Cancelando…") : t("Cancelar")}
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .bundle-bar {
    height: 10px;
    border-radius: 5px;
    overflow: hidden;
    background: color-mix(in srgb, currentColor 18%, transparent);
  }
  .bundle-bar span {
    display: block;
    height: 100%;
    transition: width 0.3s ease-out;
  }
</style>
