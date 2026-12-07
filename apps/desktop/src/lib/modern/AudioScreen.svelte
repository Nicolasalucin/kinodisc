<!--
  "Audio and subtitles" of the modern interface (version 3 of the mock-up):
  a table with one row per track and everything of that track, the tracks
  over time under it, and a summary on the right. The episode is chosen in
  the disc strip or in the list at the top. The scaling of the video lives
  in the episode column of the edit screen (one place per setting).
-->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import type { AudioFormat } from "../api/bindings";
  import { i18n, t } from "../i18n/index.svelte";
  import { languageEntry, languageLabel, LANGUAGES, normalizeLanguageCode } from "../i18n/languages";
  import { projectStore } from "../stores/project.svelte";
  import { ui } from "../ui/state.svelte";
  import { ac3Choices, ac3TrackValid } from "../utils/audio";
  import { basename, formatDuration } from "../utils/format";
  import SubtitlePreview from "./SubtitlePreview.svelte";
  import MIcon from "./MIcon.svelte";

  const episodes = $derived(projectStore.episodes);
  const episode = $derived(projectStore.selectedEpisode ?? null);
  const asset = $derived(episode ? projectStore.assetFor(episode.video) : null);
  const duration = $derived(episode ? projectStore.episodeEffectiveDuration(episode) : 0);
  const availableAudio = $derived(
    asset?.probe.audio.filter((stream) => !episode?.audio.some((track) => track.sourceStream === stream.index)) ?? [],
  );
  const availableSubtitles = $derived(
    asset?.probe.subtitleTracks?.filter(
      (stream) => !episode?.subtitles.some((track) => track.sourcePath === null && track.sourceStream === stream.index),
    ) ?? [],
  );
  const defaultAudio = $derived(episode?.audio.find((track) => track.default) ?? episode?.audio[0]);
  const defaultSubtitle = $derived(episode?.subtitles.find((track) => track.isDefault) ?? null);
  const hasAudioTracks = $derived(projectStore.episodes.some((item) => item.audio.length > 0));
  const isAvchd = $derived(projectStore.project?.disc.mode === "avchd");
  const isBluRay = $derived(
    projectStore.project?.disc.capacity === "bd25" || projectStore.project?.disc.capacity === "bd50",
  );
  const formatName = $derived(isAvchd ? (isBluRay ? "Blu-ray" : "AVCHD") : "DVD-Video");
  // AVCHD and Blu-ray: one more column, «En la imagen».
  const columns = $derived(isAvchd ? 9 : 8);
  const anyBurned = $derived(isAvchd && projectStore.episodes.some((item) => item.subtitles.some((track) => track.burnIn)));
  let audioToAdd = $state("");
  // Said when a typed delay was past the limit and was brought to it.
  let clampNote = $state<string | null>(null);

  function delayFrom(input: HTMLInputElement): number {
    const typed = Math.round(Number(input.value) || 0);
    const kept = clampDelay(typed);
    clampNote = kept !== typed ? t("El desfase se ajustó a {ms} ms: el límite es de −10 000 a 10 000 ms.", { ms: `${kept < 0 ? "−" : ""}${String(Math.abs(kept)).replace(/\B(?=(\d{3})+(?!\d))/g, " ")}` }) : null;
    input.value = String(kept);
    return kept;
  }

  // Without a chosen episode the first one is shown.
  $effect(() => {
    if (!projectStore.selectedEpisode && episodes.length > 0) projectStore.chooseEpisode(episodes[0].id);
  });

  function languageOptions(current: string) {
    const known = LANGUAGES.some((language) => language.code === current);
    const list = LANGUAGES.map((language) => ({ code: language.code, label: languageLabel(language.code, i18n.locale) }));
    return known ? list : [{ code: current, label: current }, ...list];
  }

  function clampDelay(value: number): number {
    return Math.max(-10_000, Math.min(10_000, Math.round(value)));
  }

  function addAudio() {
    if (!episode) return;
    const stream = audioToAdd ? Number(audioToAdd) : availableAudio[0]?.index;
    if (stream === undefined) return;
    if (projectStore.addEpisodeAudioTrack(episode.id, stream)) audioToAdd = "";
  }

  function makeDefaultAudio(index: number) {
    if (!episode) return;
    const track = episode.audio[index];
    if (!track || track.default) return;
    const entry = languageEntry(track.language);
    const names = { es: entry.nameEs, en: entry.nameEn, pt: entry.namePt, fr: entry.nameFr, de: entry.nameDe, it: entry.nameIt, ja: entry.nameJa };
    const label = track.language === "und" ? track.label : (names[i18n.locale as keyof typeof names] ?? entry.nameEn);
    projectStore.setDefaultEpisodeAudio(episode.id, index);
    // The rows reorder under the cursor: say where the track went.
    ui.notice = t("«{label}» es ahora la pista 1: es la que suena al empezar.", { label });
  }

  async function addSubtitleFile() {
    if (!episode) return;
    const picked = await open({ multiple: false, filters: [{ name: t("Subtítulos"), extensions: ["srt", "ass", "ssa", "vtt"] }] });
    if (typeof picked !== "string") return;
    const name = basename(picked);
    if (!projectStore.addEpisodeSubtitleTrack(episode.id, picked, normalizeLanguageCode(name.match(/\.([a-z]{2,3})\./i)?.[1]), name)) {
      ui.notice = t("Ese subtítulo ya está en este episodio.");
    }
  }

  function addEmbeddedSubtitle() {
    const stream = availableSubtitles[0];
    if (!episode || !stream) return;
    projectStore.addEpisodeSubtitleTrack(
      episode.id,
      null,
      normalizeLanguageCode(stream.language ?? "und"),
      stream.title?.trim() || undefined,
      stream.index,
      stream.bitmap ?? false,
    );
  }

  function shiftedBar(delayMs: number): string {
    const offset = duration <= 0 ? 0 : Math.max(-100, Math.min(100, (delayMs / duration) * 100));
    return offset >= 0 ? `left:${offset}%; width:${Math.max(0, 100 - offset)}%;` : `left:0%; width:${Math.max(0, 100 + offset)}%;`;
  }

  function signed(ms: number): string {
    return `${ms > 0 ? "+" : ""}${ms} ms`;
  }
</script>

<div class="screen">
  <section class="main">
    <header class="m-head">
      <span>{t("Audio y subtítulos")}</span>
      {#if episode}
        <span class="m-sub">
          <b class="which">«{episode.title}»</b> · {t("{count} de audio", { count: episode.audio.length })}, {t("{count} de subtítulos", { count: episode.subtitles.length })}
        </span>
      {/if}
      <span class="m-grow"></span>
      {#if episodes.length > 0}
        <label class="pick">
          <span>{t("Episodio")}</span>
          <select class="m-field" value={episode?.id ?? ""} onchange={(event) => projectStore.chooseEpisode(event.currentTarget.value)}>
            {#each episodes as item (item.id)}
              <option value={item.id}>{item.number} · {item.title}</option>
            {/each}
          </select>
        </label>
      {/if}
    </header>

    {#if !episode}
      <div class="empty">
        <MIcon name="speaker" size={28} />
        <b>{t("Selecciona un episodio")}</b>
        <span>{t("Añade un vídeo en la etapa Vídeos para editar sus pistas de audio y subtítulos.")}</span>
      </div>
    {:else}
      <div class="m-scroll">
        <table class="m-tbl tracks">
          <thead>
            <tr>
              <th>{t("Pista")}</th>
              <th>{t("Idioma")}</th>
              <th>{t("Formato")}</th>
              <th>{t("Tasa")}</th>
              <th>{t("Desfase (ms)")}</th>
              <th title={t("La pista predeterminada suena al empezar y pasa a ser la primera del disco.")}>{t("Al empezar")}</th>
              <th>{t("Forzado")}</th>
              {#if isAvchd}
                <th title={`${t("En la imagen (todos los episodios)")}. ${t("Dibuja el subtítulo en la imagen: se ve en cualquier reproductor y no se puede apagar.")}`}>{t("En la imagen")}</th>
              {/if}
              <th><span class="sr">{t("Eliminar")}</span></th>
            </tr>
          </thead>
          <tbody>
            {#each episode.audio as track, index (index)}
              <tr>
                <td class="name">
                  <span class="m-chip kind a">A{index + 1}</span>
                  <input class="m-field" value={track.label} aria-label={t("Etiqueta de audio")}
                    oninput={(event) => projectStore.updateEpisodeAudioTrack(episode.id, index, { label: event.currentTarget.value })} />
                  {#if track.commentary}<span class="m-chip">{t("Comentario")}</span>{/if}
                </td>
                <td>
                  <select class="m-field lang" value={track.language} aria-label={t("Idioma de la pista de audio {number}", { number: index + 1 })}
                    onchange={(event) => projectStore.updateEpisodeAudioTrack(episode.id, index, { language: normalizeLanguageCode(event.currentTarget.value) })}>
                    {#each languageOptions(track.language) as language (language.code)}
                      <option value={language.code}>{language.label}</option>
                    {/each}
                  </select>
                </td>
                <td>
                  <div class="m-seg" role="group" aria-label={t("Formato")}>
                    {#each [{ id: "ac3Stereo" as AudioFormat, label: "2.0" }, { id: "ac3Surround51" as AudioFormat, label: "5.1" }] as format (format.id)}
                      <button type="button" aria-pressed={track.format === format.id}
                        onclick={() => projectStore.updateEpisodeAudioTrack(episode.id, index, { format: format.id })}>{format.label}</button>
                    {/each}
                  </div>
                </td>
                <td>
                  <select class="m-field rate" class:bad={!ac3TrackValid(track)} value={track.ac3Kbps} aria-label={t("Tasa de bits AC-3")} aria-invalid={!ac3TrackValid(track)}
                    onchange={(event) => projectStore.updateEpisodeAudioTrack(episode.id, index, { ac3Kbps: Number(event.currentTarget.value) })}>
                    {#each ac3Choices(track.format === "ac3Surround51", track.ac3Kbps) as kbps (kbps)}
                      <option value={kbps}>{kbps} kb/s</option>
                    {/each}
                  </select>
                </td>
                <td>
                  <span class="delay">
                    <input class="m-field m-num" type="number" step="10" min="-10000" max="10000" value={track.delayMs}
                      aria-label={t("Desfase de la pista de audio {number} en ms", { number: index + 1 })}
                      onchange={(event) => projectStore.updateEpisodeAudioTrack(episode.id, index, { delayMs: delayFrom(event.currentTarget) })} />
                    <small>ms</small>
                  </span>
                </td>
                <td>
                  <label class="flag">
                    <input type="radio" class="m-check" name="audio-default" checked={track.default}
                      aria-label={t("Suena al empezar: pista de audio {number}", { number: index + 1 })}
                      onchange={() => makeDefaultAudio(index)} />
                    <span>{track.default ? t("Sí") : t("No")}</span>
                  </label>
                </td>
                <td><span class="none">—</span></td>
                {#if isAvchd}<td><span class="none">—</span></td>{/if}
                <td>
                  <button type="button" class="m-x" onclick={() => projectStore.removeEpisodeAudioTrack(episode.id, index)}
                    title={t("Eliminar pista")} aria-label={t("Eliminar la pista de audio {number}", { number: index + 1 })}><MIcon name="close" size={12} /></button>
                </td>
              </tr>
              {#if !ac3TrackValid(track)}
                <tr class="alert"><td colspan={columns}><p class="m-note m-note-bad" role="alert">{t("Esta tasa no se admite: elige otra de la lista (en 5.1, 192 kbps o más).")}</p></td></tr>
              {/if}
            {/each}
            {#each episode.subtitles as track, index (index)}
              <tr>
                <td class="name">
                  <span class="m-chip kind s">S{index + 1}</span>
                  <input class="m-field" value={track.label} aria-label={t("Etiqueta de subtítulo")}
                    oninput={(event) => projectStore.updateEpisodeSubtitleTrack(episode.id, index, { label: event.currentTarget.value })} />
                </td>
                <td>
                  <select class="m-field lang" value={track.language} aria-label={t("Idioma del subtítulo {number}", { number: index + 1 })}
                    onchange={(event) => projectStore.updateEpisodeSubtitleTrack(episode.id, index, { language: normalizeLanguageCode(event.currentTarget.value) })}>
                    {#each languageOptions(track.language) as language (language.code)}
                      <option value={language.code}>{language.label}</option>
                    {/each}
                  </select>
                </td>
                <td class="src" title={track.sourcePath ?? ""}>
                  {track.sourcePath ? t("archivo {ext}", { ext: (track.sourcePath.split(".").pop() ?? "").toLowerCase() }) : t("dentro del vídeo")}{track.bitmap ? ` · ${t("imagen")}` : ""}
                </td>
                <td><span class="none">—</span></td>
                <td>
                  <span class="delay">
                    <input class="m-field m-num" type="number" step="10" min="-10000" max="10000" value={track.delayMs}
                      aria-label={t("Desfase del subtítulo {number} en ms", { number: index + 1 })}
                      onchange={(event) => projectStore.updateEpisodeSubtitleTrack(episode.id, index, { delayMs: delayFrom(event.currentTarget) })} />
                    <small>ms</small>
                  </span>
                </td>
                <td>
                  <label class="flag">
                    <input type="checkbox" class="m-check" checked={track.isDefault}
                      title={t("El subtítulo predeterminado se muestra al empezar; sin ninguno, empiezan apagados.")}
                      aria-label={t("Se muestra al empezar: subtítulo {number}", { number: index + 1 })}
                      onchange={() => projectStore.setDefaultEpisodeSubtitle(episode.id, track.isDefault ? null : index)} />
                    <span>{track.isDefault ? t("Sí") : t("No")}</span>
                  </label>
                </td>
                <td>
                  <input type="checkbox" class="m-check" checked={track.isForced}
                    aria-label={t("Forzado: subtítulo {number}", { number: index + 1 })}
                    onchange={(event) => projectStore.updateEpisodeSubtitleTrack(episode.id, index, { isForced: event.currentTarget.checked })} />
                </td>
                {#if isAvchd}
                  <td>
                    {#if track.bitmap}
                      <span class="none" title={t("Este subtítulo ya es una imagen: no se puede dibujar en el vídeo.")}>—</span>
                    {:else}
                      <input type="checkbox" class="m-check" checked={track.burnIn ?? false}
                        title={t("Dibuja el subtítulo en la imagen en todos los episodios: se ve en cualquier reproductor y no se puede apagar.")}
                        aria-label={t("En la imagen: subtítulo {number}", { number: index + 1 })}
                        onchange={(event) => projectStore.setSubtitleBurnIn(index, event.currentTarget.checked)} />
                    {/if}
                  </td>
                {/if}
                <td>
                  <button type="button" class="m-x" onclick={() => projectStore.removeEpisodeSubtitleTrack(episode.id, index)}
                    title={t("Eliminar subtítulo")} aria-label={t("Eliminar el subtítulo {number}", { number: index + 1 })}><MIcon name="close" size={12} /></button>
                </td>
              </tr>
            {/each}
            {#if episode.audio.length === 0 && episode.subtitles.length === 0}
              <tr><td colspan={columns} class="m-say">{t("Sin pistas. Añade audio del vídeo o un archivo de subtítulos.")}</td></tr>
            {/if}
          </tbody>
        </table>

        <p class="m-say small">{t("Desfase: de −10 000 a 10 000 ms. Con un número positivo la pista llega más tarde que la imagen; con uno negativo, antes.")}</p>
        {#if clampNote}<p class="m-note m-note-warn" role="status">{clampNote}</p>{/if}
        {#if isAvchd}
          <p class="m-say small">{t("En Blu-ray y AVCHD las pistas van por posición: la primera pista de audio o de subtítulos de cada episodio va a la primera del disco, y así. Si una temporada tiene otro idioma, ponlo en el mismo lugar; un episodio sin esa pista la deja vacía mientras se reproduce.")}</p>
        {/if}
        {#if anyBurned}
          <p class="m-say small">{t("Los subtítulos marcados «En la imagen» se dibujan en el vídeo de todos los episodios: se ven en cualquier reproductor, también en una PS4, pero no se pueden apagar ni cambiar de idioma.")}</p>
        {/if}

        <div class="adds">
          <select class="m-field add" aria-label={t("Pista de audio para añadir")} bind:value={audioToAdd} disabled={availableAudio.length === 0}>
            <option value="">{availableAudio.length === 0 ? t("El vídeo no tiene más audio") : t("Audio del vídeo…")}</option>
            {#each availableAudio as stream (stream.index)}
              <option value={String(stream.index)}>#{stream.index} · {stream.language ?? "und"} · {stream.codec}</option>
            {/each}
          </select>
          <button type="button" class="m-btn m-btn-sm" onclick={addAudio} disabled={availableAudio.length === 0}><MIcon name="plus" size={12} />{t("Audio")}</button>
          <span class="sep"></span>
          <button type="button" class="m-btn m-btn-sm" onclick={addSubtitleFile}><MIcon name="plus" size={12} />{t("Añadir subtítulos (.srt, .ass, .vtt)…")}</button>
          <button type="button" class="m-btn m-btn-sm" onclick={addEmbeddedSubtitle} disabled={availableSubtitles.length === 0}
            title={availableSubtitles.length === 0 ? t("El vídeo no tiene más subtítulos internos.") : t("Añade un subtítulo que ya viene dentro del vídeo.")}>
            <MIcon name="plus" size={12} />{t("Subtítulos del vídeo")}
          </button>
        </div>
        {#if availableAudio.length === 0 || availableSubtitles.length === 0}
          <p class="m-say small why">
            {#if availableAudio.length === 0}{t("No se puede añadir audio: el vídeo no tiene otras pistas de sonido.")}{/if}
            {#if availableSubtitles.length === 0}
              <!-- Say which case it is: all already added, or none in the file (F-651). -->
              {(asset?.probe.subtitleTracks?.length ?? 0) > 0
                ? t("Los subtítulos del vídeo ya están en la lista; puedes añadir otros desde un archivo.")
                : t("No se pueden añadir subtítulos del vídeo: el archivo no trae ninguno; añádelos desde un archivo.")}
            {/if}
          </p>
        {/if}

        <SubtitlePreview {episode} />

        <h2 class="group">{t("Línea de tiempo")} · {formatDuration(duration)}</h2>
        <div class="lanes">
          <span class="lab">{t("Vídeo")}</span>
          <span class="lane"><i class="v" style="left:0; width:100%"></i><em>{asset ? basename(asset.displayName) : ""}</em></span>
          {#each episode.audio as track, index (index)}
            <span class="lab">A{index + 1}</span>
            <span class="lane"><i class="a" style={shiftedBar(track.delayMs)}></i><em>{track.language.toUpperCase()} · {track.format === "ac3Surround51" ? "5.1" : "2.0"}{track.delayMs ? ` · ${signed(track.delayMs)}` : ""}</em></span>
          {/each}
          {#each episode.subtitles as track, index (index)}
            <span class="lab">S{index + 1}</span>
            <span class="lane"><i class="s" style={shiftedBar(track.delayMs)}></i><em>{track.language.toUpperCase()}{track.delayMs ? ` · ${signed(track.delayMs)}` : ""}</em></span>
          {/each}
          <span></span>
          <span class="ticks"><span>00:00</span><span>{formatDuration(duration / 2)}</span><span>{formatDuration(duration)}</span></span>
        </div>
      </div>
    {/if}
  </section>

  <aside class="side" aria-label={t("Resumen")}>
    <header class="m-head"><span>{episode ? t("Resumen del episodio {number}", { number: episode.number }) : t("Resumen")}</span></header>
    <div class="m-scroll">
      {#if episode}
        <div class="m-rows">
          <div class="m-row"><span class="m-label">{t("Duración")}</span><span class="read">{formatDuration(duration)}</span></div>
          <div class="m-row"><span class="m-label">{t("Audio por defecto")}</span><span class="read">{defaultAudio?.label ?? "—"}</span></div>
          <div class="m-row"><span class="m-label">{t("Subtítulo por defecto")}</span><span class="read">{defaultSubtitle?.label ?? t("apagados")}</span></div>
        </div>
      {/if}
      <label class="even">
        <input type="checkbox" class="m-check" checked={projectStore.evenVolume} disabled={!hasAudioTracks}
          onchange={(event) => {
            projectStore.setEvenVolume(event.currentTarget.checked);
            // The box shows what the disc really has, not the last click.
            event.currentTarget.checked = projectStore.evenVolume;
          }} />
        <span>
          {t("Volumen parejo en todo el disco")}
          <small>{t("Iguala el volumen de todos los episodios, para no subir y bajar el control entre uno y otro.")}</small>
        </span>
      </label>
      <details class="m-acc">
        <summary>{t("Compatibilidad")}<span>{formatName}</span></summary>
        <p class="m-say small">{isAvchd ? t("{format} prioriza la primera pista AC-3. Mantén una pista como predeterminada y usa desfases de ±10 s para corregir desincronizaciones.", { format: formatName }) : t("DVD-Video admite hasta 8 pistas de audio y 32 subimágenes. Mantén una pista como predeterminada y usa desfases de ±10 s para corregir desincronizaciones.")}</p>
      </details>
      {#if episode}
        <details class="m-acc">
          <summary>{t("Rutas de origen")}<span>{1 + episode.subtitles.filter((track) => track.sourcePath).length}</span></summary>
          <ul class="paths">
            <li title={asset?.displayName ?? ""}>{t("Vídeo")}: {asset?.displayName ?? "—"}</li>
            {#each episode.subtitles as track, index (index)}
              <li title={track.sourcePath ?? ""}>S{index + 1}: {track.sourcePath ?? t("dentro del vídeo")}</li>
            {/each}
          </ul>
        </details>
      {/if}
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
  .main > .m-head {
    height: 40px;
  }
  .pick {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 400;
  }
  .pick span {
    color: var(--m-muted);
  }
  .pick select {
    width: 240px;
  }
  .empty {
    display: grid;
    flex: 1;
    place-content: center;
    justify-items: center;
    gap: 6px;
    color: var(--m-muted);
    text-align: center;
  }
  .empty b {
    color: var(--m-text);
  }
  .tracks td {
    padding: 4px 8px;
    vertical-align: middle;
  }
  .tracks th {
    padding: 6px 8px;
  }
  .name {
    display: flex;
    min-width: 116px;
    align-items: center;
    gap: 6px;
  }
  .kind {
    flex: none;
    font-weight: 600;
  }
  .kind.a {
    border-color: var(--m-amber);
    color: var(--m-amber);
  }
  .kind.s {
    border-color: var(--m-blue);
    color: var(--m-blue-text);
  }
  .tracks select {
    min-width: 0;
    width: 100%;
  }
  /* Wide enough for «Indeterminado / Original (und)» and «192 kb/s» (F-983, F-991). */
  .tracks select.lang {
    min-width: 230px;
  }
  .tracks select.rate {
    min-width: 104px;
  }
  .tracks td:nth-child(2) {
    min-width: 136px;
  }
  .tracks td:nth-child(4) {
    min-width: 98px;
  }
  .rate {
    width: 98px;
    padding-right: 4px;
  }
  .rate.bad {
    border-color: var(--m-danger);
  }
  .delay {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .delay input {
    width: 72px;
  }
  /* A narrow window (1024 px): the summary gets narrower and the cells
     tighter, so that the whole table stays in view. */
  @media (max-width: 1240px) {
    .side {
      width: 220px;
    }
    .tracks td,
    .tracks th {
      padding-right: 5px;
      padding-left: 5px;
    }
  }
  .delay small,
  .none,
  .src {
    color: var(--m-muted);
  }
  .src {
    white-space: nowrap;
  }
  .which {
    color: var(--m-text);
    font-weight: 600;
  }
  .flag {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .flag span {
    color: var(--m-muted);
  }
  .small {
    font-size: 12px;
  }
  .why {
    padding-top: 0;
  }
  .main :global(.m-note) {
    margin: 0 10px 6px;
  }
  .alert td {
    padding: 0 8px 6px;
    border-bottom: 0;
  }
  .alert :global(.m-note) {
    margin: 0;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  .adds {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 10px;
  }
  .add {
    width: 220px;
  }
  .sep {
    width: 1px;
    height: 20px;
    margin: 0 4px;
    background: var(--m-line-soft);
  }
  .group {
    margin: 0;
    padding: 10px 10px 4px;
    border-top: 1px solid var(--m-line-soft);
    color: var(--m-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .lanes {
    display: grid;
    grid-template-columns: 52px minmax(0, 1fr);
    align-items: center;
    gap: 4px 8px;
    padding: 4px 10px 14px;
  }
  .lab {
    color: var(--m-muted);
    font-size: 12px;
  }
  .lane {
    position: relative;
    height: 24px;
    overflow: hidden;
    border: 1px solid var(--m-edge);
    border-radius: 3px;
    background: var(--m-well);
  }
  .lane i {
    position: absolute;
    top: 0;
    bottom: 0;
  }
  .lane .v {
    background: var(--m-blue-soft);
  }
  .lane .a {
    background: var(--m-amber-soft);
  }
  .lane .s {
    background: var(--m-ok-soft);
  }
  .lane em {
    position: absolute;
    top: 50%;
    left: 8px;
    overflow: hidden;
    max-width: calc(100% - 16px);
    font-size: 12px;
    font-style: normal;
    text-overflow: ellipsis;
    white-space: nowrap;
    transform: translateY(-50%);
  }
  .ticks {
    display: flex;
    justify-content: space-between;
    color: var(--m-muted);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .side {
    --m-label: 120px;
    display: flex;
    width: 280px;
    min-height: 0;
    flex: none;
    flex-direction: column;
    border-left: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .side > .m-head {
    height: 40px;
  }
  .read {
    overflow: hidden;
    color: var(--m-text);
    text-align: right;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .even {
    display: flex;
    gap: 8px;
    margin: 4px 10px 10px;
    padding: 8px;
    border: 1px solid var(--m-line-soft);
    border-radius: 4px;
  }
  .even small {
    display: block;
    margin-top: 2px;
    color: var(--m-muted);
    font-size: 12px;
    line-height: 1.4;
  }
  .small {
    font-size: 12px;
    line-height: 1.45;
  }
  .paths {
    display: grid;
    gap: 4px;
    margin: 0;
    padding: 6px 10px 10px;
    color: var(--m-muted);
    font-size: 12px;
    list-style: none;
  }
  .paths li {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
