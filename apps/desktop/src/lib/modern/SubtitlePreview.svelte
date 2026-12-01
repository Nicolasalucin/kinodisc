<script lang="ts">
  import type { Episode_Serialize, SubtitleAlignment } from "../api/bindings";
  import { i18n, t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";

  /**
   * Where a subtitle track shows on the TV and how big, over a picture of
   * the episode. The sizes follow what the disc's subtitle drawing does
   * (kinodisc-subtitle `raster.rs`): the letter size, the outline and the
   * shadow are shares of the picture height, and the line sits inside the
   * safe margin. The letters are the system's, so the shapes are close to
   * the disc's, not identical. Changes apply to this track in every episode
   * (the episodes of a disc share their subtitle tracks).
   */
  interface Props {
    episode: Episode_Serialize;
  }

  let { episode }: Props = $props();

  const tracks = $derived(episode.subtitles.map((track, index) => ({ track, index })).filter(({ track }) => !track.bitmap));
  let chosen = $state(0);
  const current = $derived(tracks.find((item) => item.index === chosen) ?? tracks[0] ?? null);
  const style = $derived(current?.track.style ?? null);
  const picture = $derived(projectStore.episodePreview(episode));
  const wide = $derived(projectStore.project?.disc.aspect !== "fourThree");

  let frame = $state<HTMLDivElement>();
  let height = $state(0);
  $effect(() => {
    if (!frame) return;
    const observer = new ResizeObserver(() => (height = frame?.clientHeight ?? 0));
    observer.observe(frame);
    return () => observer.disconnect();
  });

  const size = $derived(style?.fontSizePercent ?? 4.5);
  const outline = $derived(style?.outlinePercent ?? 0.18);
  const shadow = $derived(style?.shadowOffsetPercent ?? 0.12);
  const safe = $derived(style?.safeAreaPercent ?? 5);
  const alignment = $derived<SubtitleAlignment>(style?.alignment ?? "bottomCenter");
  const fontPx = $derived(Math.max(4, (height * size) / 100));
  const outlinePx = $derived(Math.min(12, Math.round((720 * outline) / 100)) * (height / 720));
  const shadowPx = $derived(Math.min(16, Math.round((720 * shadow) / 100)) * (height / 720));
  const marginPx = $derived(Math.max(4 * (height / 720), (height * safe) / 100));
  // Bottom lines: the chosen height from the bottom, or the safe margin.
  const bottomPercent = $derived(style?.bottomPercent ?? safe);
  const bottomPx = $derived((height * bottomPercent) / 100);

  const sample = $derived(t("Así se verán los subtítulos en la tele"));

  function setSize(value: number) {
    if (current) projectStore.setSubtitleStyle(current.index, { fontSizePercent: value });
  }
  function setAlignment(value: SubtitleAlignment) {
    if (current) projectStore.setSubtitleStyle(current.index, { alignment: value });
  }
  function setBottom(value: number) {
    if (current) projectStore.setSubtitleStyle(current.index, { bottomPercent: value });
  }
</script>

{#if current && style}
  <section class="preview" aria-label={t("Vista previa de los subtítulos")}>
    <div class="head">
      <h3 class="group">{t("Cómo se ven los subtítulos")}</h3>
      {#if tracks.length > 1}
        <select class="m-field pick" bind:value={chosen} aria-label={t("Pista de subtítulos")}>
          {#each tracks as item (item.index)}
            <option value={item.index}>S{item.index + 1} · {item.track.label}</option>
          {/each}
        </select>
      {/if}
    </div>
    <div class="body">
      <div class="frame" class:square={!wide} bind:this={frame}>
        {#if picture}<img src={picture} alt="" draggable="false" />{/if}
        <span class="safe" style={`inset:${marginPx}px`} aria-hidden="true"></span>
        <p
          class="line"
          class:top={alignment === "topCenter"}
          class:middle={alignment === "center"}
          class:left={alignment === "bottomLeft"}
          class:right={alignment === "bottomRight"}
          style={`--m:${marginPx}px; --b:${bottomPx}px; font-family:${style.fontFamily}, sans-serif; font-weight:${style.fontWeight}; font-style:${style.italic ? "italic" : "normal"}; font-size:${fontPx}px; color:${style.fillColor}; -webkit-text-stroke:${outlinePx * 2}px ${style.outlineColor}; text-shadow:${shadowPx}px ${shadowPx}px 0 ${style.shadowColor};`}
        >
          {sample}
        </p>
      </div>
      <div class="controls">
        <label class="m-label" for="sub-size">{t("Tamaño de la letra")}</label>
        <div class="size">
          <input
            id="sub-size"
            class="m-range"
            type="range"
            min="3"
            max="8"
            step="0.5"
            value={size}
            oninput={(event) => setSize(Number(event.currentTarget.value))}
          />
          <span>{t("{value} % de la altura", { value: size.toLocaleString(i18n.locale, { maximumFractionDigits: 1 }) })}</span>
        </div>
        <span class="m-label">{t("Posición")}</span>
        <div class="m-seg" role="group" aria-label={t("Posición")}>
          <button type="button" aria-pressed={alignment === "bottomCenter"} onclick={() => setAlignment("bottomCenter")}>{t("Abajo")}</button>
          <button type="button" aria-pressed={alignment === "center"} onclick={() => setAlignment("center")}>{t("Centro")}</button>
          <button type="button" aria-pressed={alignment === "topCenter"} onclick={() => setAlignment("topCenter")}>{t("Arriba")}</button>
        </div>
        {#if alignment === "bottomCenter" || alignment === "bottomLeft" || alignment === "bottomRight"}
          <label class="m-label" for="sub-bottom">{t("Altura desde abajo")}</label>
          <div class="size">
            <input
              id="sub-bottom"
              class="m-range"
              type="range"
              min="1"
              max="40"
              step="0.5"
              value={bottomPercent}
              oninput={(event) => setBottom(Number(event.currentTarget.value))}
            />
            <span>{t("{value} % de la altura", { value: bottomPercent.toLocaleString(i18n.locale, { maximumFractionDigits: 1 }) })}</span>
          </div>
        {/if}
        <p class="m-say small">{t("La línea punteada es el margen seguro: la tele no corta nada de lo que queda adentro. Vale para esta pista en todos los episodios. Las letras de la vista previa son las del sistema: en el disco la forma puede variar un poco; el tamaño y el lugar son los mismos.")}</p>
      </div>
    </div>
  </section>
{/if}

<style>
  .preview {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .pick {
    width: auto;
  }
  .body {
    display: grid;
    grid-template-columns: minmax(0, 420px) minmax(0, 1fr);
    gap: 14px;
    align-items: start;
  }
  .frame {
    position: relative;
    overflow: hidden;
    aspect-ratio: 16 / 9;
    border: 1px solid var(--m-edge);
    border-radius: 3px;
    background: #000;
  }
  .frame.square {
    aspect-ratio: 4 / 3;
  }
  .frame img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    opacity: 0.85;
  }
  .safe {
    position: absolute;
    border: 1px dashed rgba(255, 255, 255, 0.35);
    pointer-events: none;
  }
  .line {
    position: absolute;
    right: var(--m);
    bottom: var(--m);
    left: var(--m);
    bottom: var(--b);
    margin: 0;
    line-height: 1.15;
    paint-order: stroke fill;
    text-align: center;
  }
  .line.top {
    top: var(--m);
    bottom: auto;
  }
  .line.middle {
    top: 50%;
    bottom: auto;
    transform: translateY(-50%);
  }
  .line.left {
    text-align: left;
  }
  .line.right {
    text-align: right;
  }
  .controls {
    display: flex;
    min-width: 0;
    flex-direction: column;
    gap: 6px;
  }
  .size {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .size input {
    flex: 1;
  }
  @media (max-width: 1100px) {
    .body {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
