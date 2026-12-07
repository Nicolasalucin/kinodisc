<script lang="ts">
  import type { PlayerPreset, TvStandard } from "../api/bindings";
  import { t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import MIcon from "./MIcon.svelte";
  import { aspectChoosable, formatOf, KIND_NAME, kindOf, type DiscKind } from "./discFormat";
  import Window from "./Window.svelte";

  /**
   * The one place where the disc is set up after the project exists
   * (owner's rule, 1.3.7): the kind of disc is shown, fixed, with a button
   * to change it; below, only what that kind of disc has.
   */
  let { onClose }: { onClose: () => void } = $props();

  const project = $derived(projectStore.project);
  const disc = $derived(project?.disc ?? null);
  const kind = $derived<DiscKind>(disc ? kindOf(disc) : "dvd");

  let changing = $state(false);
  let nextKind = $state<DiscKind>("dvd");
  let nextStandard = $state<TvStandard>("ntsc");

  function startChange() {
    if (!disc) return;
    nextKind = kind;
    nextStandard = disc.standard;
    changing = true;
  }

  function applyChange() {
    if (!disc) return;
    const bluRayMedia = disc.capacity === "bd25" || disc.capacity === "bd50";
    if (nextKind === "dvd") {
      // DVD-Video only fits DVD capacities.
      if (bluRayMedia) projectStore.setDiscCapacity("dvd5");
      projectStore.setDiscMode("dvdVideo");
      projectStore.setStandard(nextStandard);
    } else if (nextKind === "bluray") {
      // A Blu-ray capacity turns a DVD project into HD by itself.
      if (!bluRayMedia) projectStore.setDiscCapacity("bd25");
    } else {
      projectStore.setDiscMode("avchd");
      if (bluRayMedia) projectStore.setDiscCapacity("dvd5");
    }
    changing = false;
  }

  const capacities = $derived(
    kind === "bluray"
      ? ([["bd25", t("BD-25 · 25 GB")], ["bd50", t("BD-50 · 50 GB")]] as const)
      : ([["dvd5", t("DVD-5 · 4,7 GB")], ["dvd9", t("DVD-9 · 8,5 GB")]] as const),
  );
</script>

<Window title={t("Ajustes del disco")} width={420} onclose={onClose}>
  {#if disc}
    <div class="kind">
      <MIcon name="disc" size={26} />
      <div>
        <b>{KIND_NAME[kind]}, {formatOf(disc)}</b>
        <small>{t("Lo elegiste al crear el proyecto")}</small>
      </div>
      <button type="button" class="m-btn m-btn-sm" aria-expanded={changing} onclick={() => (changing ? (changing = false) : startChange())}>
        {t("Cambiar…")}
      </button>
    </div>

    {#if changing}
      <div class="change">
        <div class="kinds" role="group" aria-label={t("Tipo de disco")}>
          <button type="button" class="m-tile" aria-pressed={nextKind === "dvd"} onclick={() => (nextKind = "dvd")}><b>DVD-Video</b></button>
          <button type="button" class="m-tile" aria-pressed={nextKind === "bluray"} onclick={() => (nextKind = "bluray")}><b>Blu-ray</b></button>
          <button type="button" class="m-tile" aria-pressed={nextKind === "avchd"} onclick={() => (nextKind = "avchd")}><b>AVCHD</b></button>
        </div>
        {#if nextKind === "dvd"}
          <div class="m-row">
            <span class="m-label" id="ds-standard">{t("Sistema de TV")}</span>
            <div class="m-seg" role="group" aria-labelledby="ds-standard">
              <button type="button" aria-pressed={nextStandard === "ntsc"} onclick={() => (nextStandard = "ntsc")}>NTSC</button>
              <button type="button" aria-pressed={nextStandard === "pal"} onclick={() => (nextStandard = "pal")}>PAL</button>
            </div>
          </div>
        {:else}
          <p class="m-say">{t("La resolución y las imágenes por segundo se eligen al crear el proyecto.")}</p>
        {/if}
        <p class="m-say">{t("Cambiar el tipo de disco adapta los menús y recalcula el espacio.")}</p>
        <div class="apply">
          <button type="button" class="m-btn" onclick={() => (changing = false)}>{t("Cancelar")}</button>
          <button
            type="button"
            class="m-btn m-btn-go"
            disabled={nextKind === kind && (nextKind !== "dvd" || nextStandard === disc.standard)}
            onclick={applyChange}
          >
            {t("Aplicar")}
          </button>
        </div>
      </div>
    {/if}

    <div class="m-rows">
      <div class="m-row">
        <span class="m-label" id="ds-capacity">{t("Capacidad")}</span>
        <div class="m-seg" role="group" aria-labelledby="ds-capacity">
          {#each capacities as [value, label]}
            <button type="button" aria-pressed={disc.capacity === value} onclick={() => projectStore.setDiscCapacity(value)}>{label}</button>
          {/each}
        </div>
      </div>
      {#if aspectChoosable(disc)}
        <div class="m-row">
          <span class="m-label" id="ds-aspect">{t("Pantalla")}</span>
          <div class="m-seg" role="group" aria-labelledby="ds-aspect">
            <button type="button" aria-pressed={disc.aspect === "fourThree"} onclick={() => projectStore.setAspect("fourThree")}>4:3</button>
            <button type="button" aria-pressed={disc.aspect === "sixteenNine"} onclick={() => projectStore.setAspect("sixteenNine")}>16:9</button>
          </div>
        </div>
      {/if}
      {#if kind === "dvd"}
        <div class="m-row">
          <label for="ds-region">{t("Región")}</label>
          <select
            id="ds-region"
            class="m-field"
            value={disc.regionMask}
            title={t("Región DVD")}
            onchange={(event) => projectStore.setRegionMask(Number(event.currentTarget.value))}
          >
            <option value={0}>{t("Región libre")}</option>
            <option value={1}>{t("Región 1")}</option>
            <option value={2}>{t("Región 2")}</option>
            <option value={4}>{t("Región 3")}</option>
            <option value={8}>{t("Región 4")}</option>
            <option value={16}>{t("Región 5")}</option>
            <option value={32}>{t("Región 6")}</option>
          </select>
        </div>
      {/if}
      <div class="m-row">
        <span class="m-label" id="ds-menu">{t("Menú del disco")}</span>
        <div class="m-seg" role="group" aria-labelledby="ds-menu">
          <button type="button" aria-pressed={(project?.menus.length ?? 0) > 0} onclick={() => projectStore.setMenuless(false)}>{t("Con menú")}</button>
          <button type="button" aria-pressed={(project?.menus.length ?? 0) === 0} onclick={() => projectStore.setMenuless(true)}>{t("Sin menú")}</button>
        </div>
      </div>
      <p class="m-hint">{t("Sin menú, el disco empieza solo y reproduce los episodios seguidos; al terminar el último, se detiene.")}</p>
      {#if project?.disc.video.kind === "avchd" && (project?.menus.length ?? 0) > 0}
        <div class="m-row">
          <span class="m-label" id="ds-popup">{t("Menú emergente")}</span>
          <div class="m-seg" role="group" aria-labelledby="ds-popup" aria-describedby="ds-popup-hint">
            <button type="button" aria-pressed={!project.disc.video.popupMenu} onclick={() => projectStore.setPopupMenu(false)}>{t("No")}</button>
            <button type="button" aria-pressed={project.disc.video.popupMenu === true} onclick={() => projectStore.setPopupMenu(true)}>{t("Sí")}</button>
          </div>
        </div>
        <p class="m-hint" id="ds-popup-hint">{t("Experimental: sobre cada episodio, «Menú», «Anterior», «Repetir» y «Siguiente», con la tecla de menú emergente del control remoto. No todos los reproductores tienen esa tecla; probado solo con el verificador.")}</p>
      {/if}
      {#if project?.disc.video.kind === "dvd"}
        <div class="m-row">
          <span class="m-label" id="ds-authoring">{t("Autoría del DVD")}</span>
          <div class="m-seg" role="group" aria-labelledby="ds-authoring" aria-describedby="ds-authoring-hint">
            <button type="button" aria-pressed={!project.disc.video.ownAuthoring} onclick={() => projectStore.setOwnAuthoring(false)}>{t("DVDAuthor")}</button>
            <button type="button" aria-pressed={project.disc.video.ownAuthoring === true} onclick={() => projectStore.setOwnAuthoring(true)}>{t("Propia (experimental)")}</button>
          </div>
        </div>
        <p class="m-hint" id="ds-authoring-hint">{t("La autoría propia de Kinodisc arma el DVD sin DVDAuthor. Por ahora solo discos sin menú, intro ni subtítulos; los demás siguen con DVDAuthor y se avisa. No probada todavía en un reproductor de DVD.")}</p>
      {/if}
      <div class="m-row">
        <label for="ds-player">{t("Reproductor")}</label>
        <select
          id="ds-player"
          class="m-field"
          value={disc.playerPreset ?? "any"}
          onchange={(event) => projectStore.setPlayerPreset(event.currentTarget.value as PlayerPreset)}
        >
          <option value="any">{t("Cualquier reproductor")}</option>
          <option value="ps2">PlayStation 2</option>
          <option value="playStation">PlayStation 3/4/5</option>
          <option value="bluRayPlayer">{t("Reproductor Blu-ray de salón")}</option>
          <option value="dvdPlayer">{t("Reproductor DVD antiguo")}</option>
        </select>
      </div>
      <p class="m-hint">{t("Ajusta el disco para un reproductor concreto (más compatible)")}</p>
      <div class="m-row">
        <label for="ds-label">{t("Etiqueta del disco")}</label>
        <input
          id="ds-label"
          class="m-field label"
          value={disc.volumeLabel}
          maxlength="32"
          onchange={(event) => {
            projectStore.setVolumeLabel(event.currentTarget.value);
            event.currentTarget.value = projectStore.project?.disc.volumeLabel ?? "";
          }}
        />
      </div>
      <p class="m-hint">{t("Nombre que muestra la computadora al insertar el disco: hasta 32 letras sin acentos, números y _. Si la dejas vacía, se usa el nombre del proyecto.")}</p>
    </div>
  {/if}

  {#snippet footer()}
    <span class="note">{t("Los cambios recalculan el espacio y la calidad automáticamente.")}</span>
    <span class="m-grow"></span>
    <button type="button" class="m-btn m-btn-go m-btn-lg" onclick={onClose}>{t("Cerrar")}</button>
  {/snippet}
</Window>

<style>
  .kind {
    display: grid;
    grid-template-columns: 28px minmax(0, 1fr) auto;
    align-items: center;
    gap: 10px;
    margin: 10px;
    padding: 10px 12px;
    border: 1px solid var(--m-blue);
    border-radius: 5px;
    background: var(--m-blue-soft);
  }
  .kind b {
    display: block;
    font-size: 15px;
  }
  .kind small {
    color: var(--m-on-soft);
  }
  .change {
    margin: 0 10px 6px;
    border: 1px solid var(--m-line);
    border-radius: 5px;
    background: var(--m-well);
  }
  .kinds {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 6px;
    padding: 8px;
  }
  .apply {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 0 8px 8px;
  }
  .label {
    text-transform: uppercase;
    font-variant-numeric: tabular-nums;
  }
  .note {
    min-width: 0;
  }
</style>
