<script lang="ts">
  import type { AvchdResolution, TvStandard } from "../api/bindings";
  import { messageOf } from "../api/client";
  import * as actions from "../actions";
  import { t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import MIcon from "./MIcon.svelte";
  import { defaultStandard, fpsOptionsFor, RESOLUTIONS, standardOfHd, type DiscKind, type FpsOption } from "./discFormat";
  import Window from "./Window.svelte";

  /**
   * The start asks only for the kind of disc and its format (owner's rule,
   * 1.3.7): capacity, picture shape, region, player and label live in the
   * disc settings; the name is typed in the top bar or when saving.
   */
  let { onClose }: { onClose: () => void } = $props();

  let kind = $state<DiscKind>("dvd");
  let standard = $state<TvStandard>(defaultStandard());
  let resolution = $state<AvchdResolution>("1080p");
  let fpsKey = $state("23.976");
  let busy = $state(false);
  let localError = $state<string | null>(null);

  // A Blu-ray has no standard-definition format here; AVCHD on a DVD does.
  const resolutions = $derived(
    kind === "bluray" ? RESOLUTIONS.filter((item) => item !== "480i" && item !== "576i") : RESOLUTIONS,
  );
  const shownResolution = $derived(resolutions.includes(resolution) ? resolution : resolutions[0]);
  const fpsOptions = $derived(fpsOptionsFor(shownResolution));
  const shownFps = $derived(fpsOptions.find((option) => option.key === fpsKey) ?? fpsOptions[0]);

  function choose(next: DiscKind) {
    kind = next;
    // The usual format of each disc: 1080p on a Blu-ray, 720p on a DVD.
    resolution = next === "avchd" ? "720p" : "1080p";
    fpsKey = "23.976";
  }

  /** What the chosen rate is for ("23.976: cine"); the buttons carry only the number. */
  function fpsNote(option: FpsOption): string | null {
    if (option.note === "film") return `${option.key}: ${t("cine")}`;
    return option.note ? `${option.key}: ${option.note}` : null;
  }

  async function create() {
    busy = true;
    localError = null;
    try {
      const hd = kind !== "dvd";
      const created = await projectStore.newProject(
        kind === "dvd" ? t("Mi DVD") : kind === "bluray" ? t("Mi Blu-ray") : t("Mi AVCHD"),
        hd ? standardOfHd(shownResolution, shownFps.key) : standard,
        "sixteenNine",
        hd ? "avchd" : "dvdVideo",
        hd ? shownResolution : null,
        hd ? shownFps.rate : null,
      );
      if (!created) return;
      if (kind === "bluray") projectStore.setDiscCapacity("bd25");
      onClose();
    } catch (cause) {
      localError = messageOf(cause);
    } finally {
      busy = false;
    }
  }

  async function openExisting() {
    await actions.openProject();
    if (projectStore.project) onClose();
  }
</script>

<Window title={t("Nuevo proyecto")} width={520} {busy} onclose={onClose}>
  <p class="m-say">{t("Elige el tipo de disco. Si no estás seguro, DVD-Video funciona en casi cualquier reproductor.")}</p>
  {#if localError}
    <p class="m-note m-note-bad" role="alert">{localError}</p>
  {/if}

  <div class="kinds">
    <button type="button" class="m-tile" aria-pressed={kind === "dvd"} disabled={busy} onclick={() => choose("dvd")}>
      <b>DVD-Video</b><small>{t("Casi todos los reproductores")}</small>
    </button>
    <button type="button" class="m-tile" aria-pressed={kind === "bluray"} disabled={busy} onclick={() => choose("bluray")}>
      <b>Blu-ray</b><small>{t("HD, en disco Blu-ray")}</small>
    </button>
    <button type="button" class="m-tile" aria-pressed={kind === "avchd"} disabled={busy} onclick={() => choose("avchd")}>
      <b>AVCHD</b><small>{t("HD, en un DVD común")}</small>
    </button>
  </div>

  <div class="m-rows">
    {#if kind === "dvd"}
      <div class="m-row">
        <span class="m-label" id="np-standard">{t("Sistema de TV")}</span>
        <div class="m-seg" role="group" aria-labelledby="np-standard">
          <button type="button" aria-pressed={standard === "ntsc"} disabled={busy} onclick={() => (standard = "ntsc")}>NTSC, 720×480</button>
          <button type="button" aria-pressed={standard === "pal"} disabled={busy} onclick={() => (standard = "pal")}>PAL, 720×576</button>
        </div>
      </div>
      <p class="m-hint">
        {standard === "pal"
          ? t("Europa, Argentina, Uruguay, Paraguay, Australia, gran parte de Asia y África.")
          : t("América (salvo Argentina, Uruguay y Paraguay), Japón y Corea.")}
      </p>
    {:else}
      <div class="m-row">
        <span class="m-label" id="np-resolution">{t("Resolución")}</span>
        <div class="m-seg" role="group" aria-labelledby="np-resolution">
          {#each resolutions as item}
            <button type="button" aria-pressed={shownResolution === item} disabled={busy} onclick={() => (resolution = item)}>{item}</button>
          {/each}
        </div>
      </div>
      <div class="m-row">
        <span class="m-label" id="np-fps">{t("Imágenes por segundo")}</span>
        <div class="m-seg" role="group" aria-labelledby="np-fps">
          {#each fpsOptions as option}
            <button type="button" class="m-num" aria-pressed={shownFps.key === option.key} disabled={busy} onclick={() => (fpsKey = option.key)}>{option.key}</button>
          {/each}
        </div>
      </div>
      {#if fpsNote(shownFps)}
        <p class="m-hint">{fpsNote(shownFps)}</p>
      {/if}
      {#if shownResolution === "1080p" && (shownFps.key === "25" || shownFps.key === "29.97")}
        <p class="m-hint">
          {t("Ideal para TV y video casero. Se graba como PsF (imagen progresiva en señal 1080i), compatible con todos los reproductores Blu-ray.")}
        </p>
      {:else if shownResolution === "1080p" && (shownFps.key === "50" || shownFps.key === "59.94")}
        <p class="m-hint warn">
          <MIcon name="warn" size={14} />
          {t("Máxima fluidez (deportes, videojuegos, cámaras modernas). Es AVCHD 2.0: funciona en PS3/PS4/PS5 y reproductores actuales, pero algunos Blu-ray antiguos no lo reproducen.")}
        </p>
      {/if}
    {/if}
  </div>

  {#snippet footer()}
    <button type="button" class="m-btn m-btn-lg" disabled={busy} onclick={openExisting}>
      <MIcon name="folder" size={16} />{t("Abrir proyecto…")}
    </button>
    <span class="m-grow"></span>
    <button type="button" class="m-btn m-btn-lg" disabled={busy} onclick={onClose}>{t("Cancelar")}</button>
    <button type="button" class="m-btn m-btn-go m-btn-lg" disabled={busy} onclick={create}>
      <MIcon name="plus" size={16} />{busy ? t("Creando…") : t("Crear proyecto")}
    </button>
  {/snippet}
</Window>

<style>
  .kinds {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
    padding: 2px 10px 8px;
  }
  .kinds b {
    font-size: 14px;
  }
  .warn {
    color: var(--m-amber);
  }
  .warn :global(svg) {
    display: inline;
    vertical-align: -2px;
  }
</style>
