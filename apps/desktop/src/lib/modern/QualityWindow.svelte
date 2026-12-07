<!--
  "Try quality" of the modern interface (the approved mock-up): ten seconds
  of the episode coded exactly as on the disc, shown on one picture split by
  a slider (original on the left, disc on the right), with several picture
  filters marked at once. Nothing changes in the episode until «Apply to the
  episode». The encoding options (speed, content, GOP) are measured in
  "Produce disc", where they are chosen.
-->
<script lang="ts">
  import {
    commands,
    type Denoise,
    type Episode_Serialize,
    type OptionComparison,
    type Project,
    type QualitySample,
    type VideoFilters_Serialize,
  } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import { formatDecimal, i18n, t } from "../i18n/index.svelte";
  import { defaultVideoFilters, projectStore } from "../stores/project.svelte";
  import { encoderPreference, recommendedEncoder, rememberedContent } from "../utils/encoder";
  import MIcon from "./MIcon.svelte";
  import Window from "./Window.svelte";

  interface Props {
    episode: Episode_Serialize;
    /** Offset inside the episode where the 10 s sample starts. */
    atMs?: number;
    onclose: () => void;
  }

  let { episode, atMs, onclose }: Props = $props();

  // The filters marked here; the episode keeps its own until applied.
  // svelte-ignore state_referenced_locally
  let marked = $state<VideoFilters_Serialize>(structuredClone($state.snapshot(episode.filters ?? defaultVideoFilters())));
  let sample = $state<QualitySample | null>(null);
  let original = $state<string | null>(null);
  let disc = $state<string | null>(null);
  let split = $state(50);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let detecting = $state(false);
  let noise = $state<OptionComparison | null>(null);
  let noiseBusy = $state(false);

  const project = $derived(projectStore.project);
  const asset = $derived(projectStore.assetFor(episode.video));
  const video = $derived(asset?.probe.video ?? null);
  const wide = $derived(project?.disc.aspect !== "fourThree");
  const kbps = $derived(
    projectStore.plan?.perEpisode.find((entry) => entry.episode === episode.id)?.videoKbps ?? projectStore.plan?.videoKbps ?? 0,
  );
  const start = $derived(atMs ?? Math.max(0, Math.round(projectStore.episodeEffectiveDuration(episode) / 2 - 5_000)));
  const narrow = $derived.by(() => {
    if (!video) return false;
    const sideways = marked.rotate === "clockwise" || marked.rotate === "counterClockwise";
    const width = sideways ? video.height : video.width;
    const height = sideways ? video.width : video.height;
    return height > 0 && width / height < (wide ? 16 / 9 : 4 / 3) * 0.97;
  });
  const changed = $derived(JSON.stringify(marked) !== JSON.stringify(episode.filters ?? defaultVideoFilters()));
  const cropOn = $derived(Boolean(marked.crop && (marked.crop.left || marked.crop.top || marked.crop.right || marked.crop.bottom)));

  const verdict = $derived.by(() => {
    const psnr = sample?.psnrDb ?? 0;
    if (psnr >= 42) return { label: t("Excelente: la compresión no se nota"), tone: "ok" };
    if (psnr >= 38) return { label: t("Muy buena: solo se nota mirando muy de cerca"), tone: "ok" };
    if (psnr >= 34) return { label: t("Buena: puede notarse en escenas con mucho movimiento"), tone: "warn" };
    return { label: t("Se notará la compresión: usa un disco más grande o reparte en varios discos"), tone: "bad" };
  });

  /** The project as it would be with the marked filters on this episode. */
  function withMarked(): Project | null {
    if (!project) return null;
    const copy = structuredClone($state.snapshot(project)) as Project;
    const target = copy.episodes?.find((item) => item.id === episode.id);
    if (target) target.filters = structuredClone($state.snapshot(marked));
    return copy;
  }

  async function run() {
    const candidate = withMarked();
    if (!candidate || busy) return;
    if (!kbps) {
      error = t("Primero se tiene que calcular el plan del disco.");
      return;
    }
    busy = true;
    error = null;
    notice = null;
    try {
      const result = await unwrap(
        commands.renderQualitySample(candidate, episode.id, start, kbps, encoderPreference(recommendedEncoder(candidate, kbps)), rememberedContent(candidate.id)),
      );
      sample = result;
      original = await unwrap(commands.readImageDataUrl(result.originalPng));
      disc = await unwrap(commands.readImageDataUrl(result.discPng));
    } catch (cause) {
      error = messageOf(cause);
    } finally {
      busy = false;
    }
  }

  // The first sample uses what the episode has now.
  $effect(() => {
    if (project && !sample && !busy && !error) void run();
  });

  async function toggleCrop(on: boolean) {
    if (!on) {
      marked.crop = null;
      return;
    }
    const path = asset ? projectStore.assetPath(asset) : null;
    if (!path) return;
    detecting = true;
    try {
      const crop = await unwrap(commands.mediaDetectCrop(path));
      marked.crop = crop;
      if (!crop) notice = t("No se encontraron bordes negros.");
    } catch (cause) {
      error = messageOf(cause);
    } finally {
      detecting = false;
    }
  }

  async function measureNoise() {
    if (!project || noiseBusy || !kbps) return;
    noiseBusy = true;
    try {
      const options = (["off", "light", "strong"] as Denoise[])
        .filter((level) => level !== (episode.filters?.denoise ?? "off"))
        .map((level) => ({ kind: "denoise" as const, level }));
      noise = await unwrap(
        commands.renderCompareOptions(project, episode.id, start, kbps, encoderPreference(recommendedEncoder(project, kbps)), rememberedContent(project.id), options),
      );
    } catch (cause) {
      error = messageOf(cause);
    } finally {
      noiseBusy = false;
    }
  }

  function savingText(percent: number | null): string {
    const value = Math.round(percent ?? 0);
    if (Math.abs(value) < 1) return t("sin cambio");
    if (value >= 75) return t("ahorra más de 75 %");
    if (value <= -75) return t("gasta más de 75 % más");
    return value > 0 ? t("ahorra ~{percent} %", { percent: value }) : t("gasta ~{percent} % más", { percent: -value });
  }

  function apply() {
    projectStore.updateEpisodeFilters(episode.id, structuredClone($state.snapshot(marked)));
    notice = t("Aplicado a este episodio.");
  }

  function clock(ms: number): string {
    const total = Math.round(ms / 1000);
    return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
  }
</script>

<!-- It closes even while a sample is coding (QA ui-137j: Escape did nothing
     then); a late result goes nowhere. -->
<Window title={t("Probar calidad")} sub={episode.title} width={980} {onclose}>
  <div class="body">
    <div class="view">
      <div class="pic" style={`aspect-ratio: ${wide ? "16 / 9" : "4 / 3"}; --split: ${split}%`}>
        {#if original && disc}
          <img class="orig" src={original} alt={t("Original")} draggable="false" />
          <img class="disc" src={disc} alt={t("En el disco")} draggable="false" />
          <span class="cut" aria-hidden="true"></span>
          <span class="tag l">{t("Original")}</span>
          <span class="tag r">{t("En el disco")}</span>
        {:else}
          <span class="wait">{busy ? t("Codificando 10 segundos…") : t("Sin muestra todavía")}</span>
        {/if}
        {#if busy && original}<span class="wait over">{t("Codificando 10 segundos…")}</span>{/if}
      </div>
      <label class="slider">
        <span>{t("Original")}</span>
        <input class="m-range" type="range" min="0" max="100" step="1" bind:value={split} aria-label={t("Línea entre el original y el disco")} />
        <span>{t("En el disco")}</span>
      </label>
      <p class="m-say small">
        {t("10 segundos codificados exactamente como en el disco, a {kbps} kbps.", { kbps: kbps.toLocaleString(i18n.locale) })}
        {#if sample?.startMs !== null && sample?.startMs !== undefined}{t("Desde {time}.", { time: clock(sample.startMs) })}{/if}
      </p>
      {#if sample}
        <p class={`verdict ${verdict.tone}`}>
          <b>{verdict.label}</b>
          {#if sample.psnrDb !== null}<span>{t("Según el PSNR: {value} dB", { value: formatDecimal(sample.psnrDb, 1) })}</span>{/if}
        </p>
      {/if}
      {#if error}<p class="m-note m-note-bad" role="alert">{error}</p>{/if}
      {#if notice}<p class="m-note m-note-ok" role="status">{notice}</p>{/if}
    </div>

    <div role="group" class="filters" aria-label={t("Filtros")}>
      <h3>{t("Filtros que se prueban juntos")}</h3>
      <div class="m-rows">
        <div class="m-row">
          <span class="m-label" id="qw-noise">{t("Reducir ruido")}</span>
          <div class="m-seg" role="group" aria-labelledby="qw-noise">
            {#each [["off", "No"], ["light", "Suave"], ["strong", "Fuerte"]] as [value, label] (value)}
              <button type="button" aria-pressed={marked.denoise === value} disabled={busy} onclick={() => (marked.denoise = value as Denoise)}>{t(label)}</button>
            {/each}
          </div>
        </div>
        <div class="m-row">
          <span class="m-label" id="qw-lace">{t("Desentrelazar")}</span>
          <div class="m-seg" role="group" aria-labelledby="qw-lace">
            {#each [["auto", "Automático"], ["on", "Sí"], ["off", "No"]] as [value, label] (value)}
              <button type="button" aria-pressed={marked.deinterlace === value} disabled={busy} onclick={() => (marked.deinterlace = value as "auto")}>{t(label)}</button>
            {/each}
          </div>
        </div>
        <div class="m-row">
          <span class="m-label"></span>
          <label class="check">
            <input type="checkbox" class="m-check" checked={cropOn} disabled={busy || detecting} onchange={(event) => void toggleCrop(event.currentTarget.checked)} />
            {detecting ? t("Buscando…") : t("Recortar los bordes negros")}
          </label>
        </div>
        {#if narrow}
          <div class="m-row">
            <span class="m-label"></span>
            <label class="check">
              <input type="checkbox" class="m-check" checked={marked.sideFill === "blur"} disabled={busy} onchange={(event) => (marked.sideFill = event.currentTarget.checked ? "blur" : "bars")} />
              {t("Fondo desenfocado en los laterales")}
            </label>
          </div>
        {/if}
        {#each [["brightness", "Brillo"], ["contrast", "Contraste"], ["saturation", "Saturación"]] as [key, label] (key)}
          {@const value = marked[key as "brightness"]}
          <div class="m-row">
            <label for={`qw-${key}`}>{t(label)}</label>
            <div class="slide">
              <input id={`qw-${key}`} class="m-range" type="range" min="-100" max="100" step="5" {value} disabled={busy}
                title={t("Doble clic para volver a 0")}
                ondblclick={() => (marked[key as "brightness"] = 0)}
                oninput={(event) => (marked[key as "brightness"] = Number(event.currentTarget.value))} />
              <span class="m-num">{value > 0 ? "+" : ""}{value}</span>
            </div>
          </div>
        {/each}
      </div>
      <div class="foot">
        <button type="button" class="m-btn" onclick={() => (marked = structuredClone($state.snapshot(episode.filters ?? defaultVideoFilters())))} disabled={busy || !changed}>{t("Como está ahora")}</button>
        <button type="button" class="m-btn m-btn-go" onclick={run} disabled={busy || !project}><MIcon name="refresh" size={14} />{t("Probar lo marcado")}</button>
      </div>

      <details class="m-acc">
        <summary>{t("Ahorro de reducir ruido")}<span>{t("tarda unos minutos")}</span></summary>
        <p class="m-say small">{t("En las pruebas no ahorró bits: en vídeos limpios empeora la imagen y en vídeos con ruido el fuerte pierde calidad.")}</p>
        <div class="foot">
          <button type="button" class="m-btn m-btn-sm" onclick={measureNoise} disabled={noiseBusy || busy}>{noiseBusy ? t("Midiendo…") : t("Medir")}</button>
        </div>
        {#if noise}
          <ul class="noise">
            {#each noise.options as row, index (index)}
              <li>
                <span>{row.option.kind === "denoise" ? (row.option.level === "off" ? t("Sin quitar ruido") : row.option.level === "light" ? t("Quitar ruido: suave") : t("Quitar ruido: fuerte")) : ""}</span>
                <b>{savingText(row.savingPercent)}</b>
              </li>
            {/each}
          </ul>
        {/if}
      </details>
    </div>
  </div>

  {#snippet footer()}
    <span class="m-sub">{changed ? t("Lo marcado todavía no está en el episodio.") : t("Lo marcado es lo que tiene el episodio.")}</span>
    <span class="m-grow"></span>
    <button type="button" class="m-btn" onclick={onclose}>{t("Cerrar")}</button>
    <button type="button" class="m-btn m-btn-go" onclick={apply} disabled={busy || !changed}>{t("Aplicar al episodio")}</button>
  {/snippet}
</Window>

<style>
  .body {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 330px;
    min-height: 0;
  }
  .view {
    min-width: 0;
    padding: 10px;
  }
  .pic {
    position: relative;
    overflow: hidden;
    border: 1px solid var(--m-edge);
    border-radius: 3px;
    background: #000000;
  }
  .pic img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .pic .disc {
    clip-path: inset(0 0 0 var(--split));
  }
  .cut {
    position: absolute;
    top: 0;
    bottom: 0;
    left: var(--split);
    width: 2px;
    background: #ffffff;
    box-shadow: 0 0 0 1px rgb(0 0 0 / 0.5);
  }
  .tag {
    position: absolute;
    top: 8px;
    padding: 2px 6px;
    border-radius: 3px;
    background: rgb(0 0 0 / 0.7);
    color: #ffffff;
    font-size: 12px;
  }
  .tag.l {
    left: 8px;
  }
  .tag.r {
    right: 8px;
  }
  .wait {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: #c6cad1;
  }
  .wait.over {
    background: rgb(0 0 0 / 0.45);
  }
  .slider {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px;
    padding: 8px 0 0;
    color: var(--m-muted);
    font-size: 12px;
  }
  .small {
    padding: 6px 0;
    font-size: 12px;
  }
  .verdict {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin: 0;
  }
  .verdict span {
    color: var(--m-muted);
    font-variant-numeric: tabular-nums;
  }
  .verdict.ok b {
    color: var(--m-ok);
  }
  .verdict.warn b {
    color: var(--m-amber);
  }
  .verdict.bad b {
    color: var(--m-danger);
  }
  .view :global(.m-note) {
    margin: 8px 0 0;
  }
  .filters {
    --m-label: 108px;
    min-width: 0;
    border-left: 1px solid var(--m-edge);
  }
  .filters h3 {
    margin: 0;
    padding: 10px 10px 2px;
    color: var(--m-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .slide {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 36px;
    align-items: center;
    gap: 8px;
  }
  .slide span {
    text-align: right;
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 6px;
    padding: 6px 10px 10px;
  }
  .noise {
    display: grid;
    gap: 4px;
    margin: 0;
    padding: 0 10px 10px;
    list-style: none;
  }
  .noise li {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    font-size: 12px;
  }
  @media (max-width: 1000px) {
    .body {
      grid-template-columns: minmax(0, 1fr);
    }
    .filters {
      border-top: 1px solid var(--m-edge);
      border-left: 0;
    }
  }
</style>
