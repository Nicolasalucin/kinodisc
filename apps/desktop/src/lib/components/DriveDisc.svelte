<script lang="ts">
  /**
   * The disc in the chosen burner: kind, space left, and whether the disc
   * being made fits (owner, 2026-11-29: «leer el disco» and «si ve que la iso
   * pesa mas que el disco que tiene libre que te diga espacio insuficiente»).
   * Read only: it asks the drive, never writes. The engine checks the same
   * thing again right before burning.
   */
  import { commands, type MediaInfo } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import { t } from "../i18n/index.svelte";
  import { formatBytes } from "../utils/format";
  import { capacityAdvice, mediaLabel, mediaSpace } from "../burn/driveDisc";

  let {
    device,
    mediaPresent,
    capacity,
    plannedBytes = 0,
    refreshKey = 0,
    modern = false,
    onDiscSettings,
    noSpace = $bindable(false),
    fillBytes = $bindable(0),
  }: {
    device: string;
    mediaPresent: boolean;
    capacity: "dvd5" | "dvd9" | "bd25" | "bd50";
    /** What the disc to be made is planned to weigh; 0 when unknown. */
    plannedBytes?: number;
    /** Bumped by «Actualizar» to read the drive again. */
    refreshKey?: number;
    modern?: boolean;
    /** Opens «Ajustes del disco» (the one place where the capacity is set). */
    onDiscSettings?: () => void;
    noSpace?: boolean;
    /**
     * The blank's size when the disc can be filled to it (same size as the
     * project, writable), else 0: the render fills to it (owner,
     * 2026-11-29: «inserte disco para llenar completamente el disco»).
     */
    fillBytes?: number;
  } = $props();

  let media = $state<MediaInfo | null>(null);
  let readError = $state<string | null>(null);
  let reading = $state(false);
  let asked = 0;

  $effect(() => {
    // Read again when the drive, the disc or «Actualizar» changes.
    void refreshKey;
    const target = device;
    // No burner backend fills `mediaPresent` (it is always false in the
    // drive list), so the drive is always asked: it says itself when there
    // is no disc (BurnError::NoMedia, «no hay medio insertado»).
    void mediaPresent;
    media = null;
    readError = null;
    if (!target) return;
    const ticket = ++asked;
    reading = true;
    unwrap(commands.burnProbeMedia(target))
      .then((info) => {
        if (ticket === asked) media = info;
      })
      .catch((cause) => {
        if (ticket === asked) readError = messageOf(cause);
      })
      .finally(() => {
        if (ticket === asked) reading = false;
      });
  });

  /** The drive answered that it has no disc in it. */
  const noDisc = $derived(Boolean(readError && /no hay medio insertado/i.test(readError)));
  const space = $derived(media ? mediaSpace(media) : 0);
  const closed = $derived(Boolean(media && (!media.writable || media.status === "complete" || media.status === "closed")));
  const tooBig = $derived(Boolean(media && !closed && space > 0 && plannedBytes > space));
  // «No entra» only when the planned disc really does not fit (F-534).
  const advice = $derived.by(() => {
    const found = media && !closed ? capacityAdvice(capacity, space) : null;
    return found && (found.kind === "bigger" || tooBig) ? found : null;
  });
  // Classic screens use their own palette; the modern ones the --m tokens.
  // Rose, not red: the light theme remaps rose (theme.css), not red.
  const badClass = $derived(modern ? "bad" : "text-rose-200");
  const hintClass = $derived(modern ? "hint" : "text-amber-200");

  $effect(() => {
    noSpace = tooBig || closed;
  });
  $effect(() => {
    fillBytes = media && !closed && space > 0 && !capacityAdvice(capacity, space) ? space : 0;
  });
</script>

<div class={modern ? "drive-disc modern" : "drive-disc mt-2 text-[12px] leading-5"} aria-live="polite">
  {#if !device}
    <!-- nothing: the window already says there is no burner -->
  {:else if reading}
    <p>{t("Leyendo el disco de la grabadora…")}</p>
  {:else if noDisc}
    <p>{t("No hay ningún disco en la grabadora: pon un disco vacío y pulsa «Actualizar».")}</p>
  {:else if readError}
    <p>{t("No se pudo leer el disco de la grabadora ({error}). Puedes seguir: antes de grabar se vuelve a comprobar el disco.", { error: readError })}</p>
  {:else if media}
    <p>
      {closed
        ? t("En la grabadora: {disc} · sin espacio libre", { disc: mediaLabel(media) })
        : t("En la grabadora: {disc} · {free} libres", { disc: mediaLabel(media), free: formatBytes(space) })}{#if plannedBytes > 0} · {t("el disco previsto pesa {size}", { size: formatBytes(plannedBytes) })}{/if}
    </p>
    {#if closed}
      <p class={badClass}>{t("Este disco no se puede grabar: está lleno o cerrado. Pon un disco vacío (o borra uno regrabable).")}</p>
    {:else if tooBig}
      <p class={badClass}>
        {t("Espacio insuficiente en el disco: el disco previsto pesa {image} y el de la grabadora tiene {free} libres (faltan {missing}).", {
          image: formatBytes(plannedBytes),
          free: formatBytes(space),
          missing: formatBytes(plannedBytes - space),
        })}
      </p>
    {/if}
    {#if advice}
      <p class={advice.kind === "smaller" ? badClass : hintClass}>
        {advice.kind === "bigger"
          ? t("Este disco tiene {free} y el proyecto está para {project}: cambia la capacidad a {suggested} en «Ajustes del disco» para aprovecharlo entero.", {
              free: formatBytes(space),
              project: advice.projectName,
              suggested: advice.suggestedName,
            })
          : t("Este disco tiene {free} y el proyecto está para {project}: no entra. Cambia la capacidad a {suggested} en «Ajustes del disco» o pon un disco más grande.", {
              free: formatBytes(space),
              project: advice.projectName,
              suggested: advice.suggestedName,
            })}
        {#if onDiscSettings}
          <button type="button" class={modern ? "m-btn m-btn-sm" : "ui-btn ui-btn-sm ml-1"} onclick={onDiscSettings}>{t("Ajustes del disco")}</button>
        {/if}
      </p>
    {/if}
  {/if}
</div>

<style>
  .drive-disc p {
    margin: 0.15rem 0 0;
  }
  .drive-disc .bad {
    color: var(--m-danger);
  }
  .drive-disc .hint {
    color: var(--m-amber);
  }
  .drive-disc.modern {
    font-size: 12px;
    line-height: 1.45;
  }
</style>
