<!--
  The picture of an episode: orientation, borders, brightness, contrast,
  saturation, noise, interlacing and the sides of an upright video, with the
  frame under the playhead as the disc will show it. The same settings as the
  classic picture panel, one row each.
-->
<script lang="ts">
  import { commands, type Episode_Serialize, type VideoFilters_Serialize } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import { t } from "../i18n/index.svelte";
  import { defaultVideoFilters, filtersAreNeutral, projectStore } from "../stores/project.svelte";
  import MIcon from "./MIcon.svelte";
  import QualityWindow from "./QualityWindow.svelte";
  import Window from "./Window.svelte";

  interface Props {
    episode: Episode_Serialize;
    /** Source time of the frame to show (the playhead of the edit screen). */
    timeMs: number;
    onclose: () => void;
  }

  let { episode, timeMs, onclose }: Props = $props();

  const filters = $derived<VideoFilters_Serialize>(episode.filters ?? defaultVideoFilters());
  const neutral = $derived(filtersAreNeutral(filters));
  const asset = $derived(projectStore.assetFor(episode.video));
  const video = $derived(asset?.probe.video ?? null);
  const project = $derived(projectStore.project);
  const wide = $derived(project?.disc.aspect !== "fourThree");
  // Blu-ray/AVCHD 1080i and DVD keep interlacing; progressive discs do not.
  const progressive = $derived(project?.disc.video.kind === "avchd" ? project.disc.video.resolution !== "1080i" : false);
  // The shape shown after turning it: is it narrower than the TV picture?
  const narrow = $derived.by(() => {
    if (!video) return false;
    const sideways = filters.rotate === "clockwise" || filters.rotate === "counterClockwise";
    const width = sideways ? video.height : video.width;
    const height = sideways ? video.width : video.height;
    return height > 0 && width / height < (wide ? 16 / 9 : 4 / 3) * 0.97;
  });

  let preview = $state<string | null>(null);
  let previewBusy = $state(false);
  let comparing = $state(false);
  let detecting = $state(false);
  let error = $state<string | null>(null);
  let token = 0;

  function set(patch: Partial<VideoFilters_Serialize>) {
    projectStore.updateEpisodeFilters(episode.id, patch);
  }

  function rotate(step: 1 | -1) {
    const order = ["none", "clockwise", "half", "counterClockwise"] as const;
    const index = order.indexOf(filters.rotate);
    set({ rotate: order[(index + step + order.length) % order.length] });
  }

  function setCrop(side: "left" | "top" | "right" | "bottom", value: string) {
    const crop = filters.crop ?? { left: 0, top: 0, right: 0, bottom: 0 };
    const number = Math.max(0, Math.min(4000, Math.round(Number(value) || 0)));
    set({ crop: { ...crop, [side]: number } });
  }

  async function detectBorders() {
    const path = asset ? projectStore.assetPath(asset) : null;
    if (!path) return;
    detecting = true;
    error = null;
    try {
      const crop = await unwrap(commands.mediaDetectCrop(path));
      set({ crop });
      if (!crop) error = t("No se encontraron bordes negros.");
    } catch (cause) {
      error = messageOf(cause);
    } finally {
      detecting = false;
    }
  }

  // The frame follows every change, a moment after the last one.
  $effect(() => {
    const current = JSON.stringify(filters);
    const at = Math.max(0, Math.round(timeMs));
    const mode = episode.scaleMode;
    const path = asset ? projectStore.assetPath(asset) : null;
    if (!path) return;
    const mine = ++token;
    const timer = setTimeout(async () => {
      previewBusy = true;
      try {
        const png = await unwrap(commands.mediaFilterPreview(path, at, JSON.parse(current), wide, progressive, mode));
        const url = await unwrap(commands.readImageDataUrl(png));
        if (mine === token) preview = url;
      } catch (cause) {
        if (mine === token) error = messageOf(cause);
      } finally {
        if (mine === token) previewBusy = false;
      }
    }, 350);
    return () => clearTimeout(timer);
  });

  function turnName(): string {
    if (filters.rotate === "clockwise") return t("90° a la derecha");
    if (filters.rotate === "half") return t("180°");
    if (filters.rotate === "counterClockwise") return t("90° a la izquierda");
    return t("sin girar");
  }
</script>

<Window title={t("Imagen")} sub={episode.title} width={520} {onclose}>
  <div class="shot" style={`aspect-ratio: ${wide ? "16 / 9" : "4 / 3"}`}>
    {#if preview}
      <img src={preview} alt={t("Vista previa con los ajustes")} draggable="false" />
    {/if}
    {#if previewBusy}
      <span class="busy">{t("Actualizando…")}</span>
    {/if}
  </div>
  <p class="m-say under">{t("Así se verá en el disco, en el fotograma del cabezal.")}</p>
  {#if error}
    <p class="m-note m-note-warn pwnote" role="status">{error}</p>
  {/if}

  <div class="m-rows">
    <div class="m-row">
      <span class="m-label" id="pw-tape">{t("Ajuste rápido")}</span>
      <div class="line">
        <button type="button" class="m-btn m-btn-sm" aria-describedby="pw-tape-hint" onclick={() => projectStore.applyTapePreset(episode.id)}>
          {t("Cinta VHS / cámara vieja")}
        </button>
      </div>
    </div>
    <p class="m-hint" id="pw-tape-hint">{t("Conserva el entrelazado, reduce el ruido (suave), recorta 8 líneas abajo (el ruido del cabezal) y le da prioridad alta en el disco. Son ajustes de esta ventana elegidos juntos: no está medido que mejoren la imagen.")}</p>

    <div class="m-row">
      <span class="m-label" id="pw-turn">{t("Orientación")}</span>
      <div class="line" role="group" aria-labelledby="pw-turn">
        <button type="button" class="m-btn m-btn-sm" onclick={() => rotate(-1)} title={t("Girar a la izquierda")}>
          <MIcon name="rotateLeft" size={14} />{t("Izquierda")}
        </button>
        <button type="button" class="m-btn m-btn-sm" onclick={() => rotate(1)} title={t("Girar a la derecha")}>
          <MIcon name="rotateRight" size={14} />{t("Derecha")}
        </button>
        <button type="button" class="m-btn m-btn-sm" aria-pressed={filters.flipHorizontal} onclick={() => set({ flipHorizontal: !filters.flipHorizontal })}>
          {t("Espejo")}
        </button>
        <span class="now">{turnName()}</span>
      </div>
    </div>

    <div class="m-row top">
      <span class="m-label" id="pw-crop">{t("Recortar bordes (px)")}</span>
      <div>
        <div class="crop" role="group" aria-labelledby="pw-crop">
          {#each [["left", "Izq."], ["top", "Arriba"], ["right", "Der."], ["bottom", "Abajo"]] as [side, label] (side)}
            <label>
              <span>{t(label)}</span>
              <input
                type="number"
                min="0"
                step="2"
                class="m-field m-num"
                value={filters.crop?.[side as "left"] ?? 0}
                onchange={(event) => setCrop(side as "left", event.currentTarget.value)}
              />
            </label>
          {/each}
        </div>
        <button type="button" class="m-btn m-btn-sm detect" onclick={detectBorders} disabled={detecting}>
          {detecting ? t("Buscando…") : t("Detectar bordes negros")}
        </button>
      </div>
    </div>

    {#each [["brightness", "Brillo"], ["contrast", "Contraste"], ["saturation", "Saturación"]] as [key, label] (key)}
      {@const value = filters[key as "brightness"]}
      <div class="m-row">
        <label for={`pw-${key}`}>{t(label)}</label>
        <div class="slide">
          <input
            id={`pw-${key}`}
            class="m-range"
            type="range"
            min="-100"
            max="100"
            step="5"
            {value}
            title={t("Doble clic para volver a 0")}
            ondblclick={() => set({ [key]: 0 })}
            oninput={(event) => set({ [key]: Number(event.currentTarget.value) })}
          />
          <span class="m-num">{value > 0 ? "+" : ""}{value}</span>
        </div>
      </div>
    {/each}

    <div class="m-row">
      <span class="m-label" id="pw-noise">{t("Reducir ruido")}</span>
      <div class="m-seg" role="group" aria-labelledby="pw-noise">
        {#each [["off", "No"], ["light", "Suave"], ["strong", "Fuerte"]] as [value, label] (value)}
          <button type="button" aria-pressed={filters.denoise === value} onclick={() => set({ denoise: value as "off" })}>{t(label)}</button>
        {/each}
      </div>
    </div>
    <p class="m-hint">{t("En las pruebas no ahorró bits: en vídeos limpios empeora la imagen y en vídeos con ruido el fuerte pierde calidad.")}</p>

    <div class="m-row">
      <span class="m-label" id="pw-lace">{t("Desentrelazar")}</span>
      <div class="m-seg" role="group" aria-labelledby="pw-lace">
        {#each [["auto", "Automático"], ["on", "Sí"], ["off", "No"]] as [value, label] (value)}
          <button type="button" aria-pressed={filters.deinterlace === value} onclick={() => set({ deinterlace: value as "auto" })}>{t(label)}</button>
        {/each}
      </div>
    </div>
    <p class="m-hint">{t("Automático: solo si el vídeo es entrelazado y el disco no.")}</p>

    {#if narrow && (episode.scaleMode === "letterbox" || episode.scaleMode === "contain")}
      <div class="m-row">
        <span class="m-label" id="pw-sides">{t("Laterales del vídeo vertical")}</span>
        <div class="m-seg" role="group" aria-labelledby="pw-sides">
          <button type="button" aria-pressed={filters.sideFill === "bars"} onclick={() => set({ sideFill: "bars" })}>{t("Barras negras")}</button>
          <button type="button" aria-pressed={filters.sideFill === "blur"} onclick={() => set({ sideFill: "blur" })}>{t("Fondo desenfocado")}</button>
        </div>
      </div>
    {/if}
  </div>

  {#if !neutral && project?.disc.video.kind === "avchd"}
    <p class="m-note pwnote" role="status">{t("Con ajustes de imagen el vídeo se recodifica (no se copia).")}</p>
  {/if}

  {#if comparing}
    <QualityWindow {episode} atMs={Math.max(0, Math.round(timeMs - (episode.trimStartMs ?? 0)))} onclose={() => (comparing = false)} />
  {/if}

  {#snippet footer()}
    <button type="button" class="m-btn" onclick={() => set(defaultVideoFilters())} disabled={neutral}>{t("Restablecer")}</button>
    <button type="button" class="m-btn" onclick={() => (comparing = true)} title={t("Codifica 10 segundos como en el disco y los compara con el original")}>
      <MIcon name="gauge" size={16} />{t("Probar calidad")}
    </button>
    <span class="m-grow"></span>
    <button type="button" class="m-btn m-btn-go m-btn-lg" onclick={onclose}>{t("Cerrar")}</button>
  {/snippet}
</Window>

<style>
  .shot {
    position: relative;
    max-height: 250px;
    margin: 10px auto 0;
    overflow: hidden;
    border: 1px solid var(--m-edge);
    border-radius: 3px;
    background: #000000;
  }
  .shot img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .busy {
    position: absolute;
    top: 6px;
    right: 6px;
    padding: 2px 6px;
    border-radius: 3px;
    background: rgb(0 0 0 / 70%);
    color: #ffffff;
    font-size: 11px;
  }
  .under {
    padding-top: 4px;
    padding-bottom: 4px;
    font-size: 12px;
    text-align: center;
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
  }
  .now {
    margin-left: 4px;
    color: var(--m-muted);
    font-size: 12px;
  }
  .m-row.top {
    align-items: start;
  }
  .m-row.top > .m-label {
    padding-top: 22px;
  }
  .crop {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 4px;
  }
  .crop label {
    display: grid;
    gap: 2px;
    color: var(--m-muted);
    font-size: 11px;
  }
  .detect {
    margin-top: 6px;
  }
  .slide {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 40px;
    align-items: center;
    gap: 8px;
  }
  .slide span {
    color: var(--m-muted);
    text-align: right;
  }
  .pwnote {
    margin: 6px 10px;
  }
</style>
