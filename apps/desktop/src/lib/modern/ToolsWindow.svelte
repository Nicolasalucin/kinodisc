<!--
  "Disc tools" of the modern interface (version 3 of the mock-up), by task:
  which discs can be made now, then three blocks (convert the videos, build
  the DVD, burn), each with its programs and its install button; warnings
  folded. The report and the installers are the same as the classic window.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { commands, type ToolId, type ToolInstallOption } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import { localizeError } from "../i18n/diagnostics";
  import { t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import MIcon from "./MIcon.svelte";
  import Window from "./Window.svelte";

  let { onClose }: { onClose: () => void } = $props();

  onMount(() => {
    void projectStore.refreshToolsDoctor();
  });

  const report = $derived(projectStore.toolsReport);
  const tools = $derived(report?.tools ?? []);
  const found = (id: ToolId) => tools.some((tool) => tool.id === id && tool.found);

  const PURPOSE: Record<ToolId, string> = {
    ffmpeg: "Convierte los vídeos y el sonido al formato del disco.",
    ffprobe: "Lee de qué está hecho cada archivo.",
    dvdauthor: "Arma la estructura del DVD-Video.",
    spumux: "Pone los botones del menú y los subtítulos en el DVD.",
    xorriso: "Graba el disco.",
    growisofs: "Graba el disco.",
    dvdRwMediaInfo: "Lee qué disco hay en la grabadora.",
  };
  const BLOCKS: Array<{ id: string; title: string; tools: ToolId[] }> = [
    { id: "convert", title: "Convertir los vídeos", tools: ["ffmpeg", "ffprobe"] },
    { id: "dvd", title: "Armar el DVD", tools: ["dvdauthor", "spumux"] },
    { id: "burn", title: "Grabar", tools: ["xorriso", "growisofs", "dvdRwMediaInfo"] },
  ];

  // Windows and macOS burn through the system (IMAPI, drutil): the Linux
  // burning programs are not listed there.
  const systemBurns = $derived(!/linux|freebsd/i.test(report?.platform ?? ""));
  const canDvd = $derived(found("ffmpeg") && found("ffprobe") && found("dvdauthor") && found("spumux"));
  const canHd = $derived(found("ffmpeg") && found("ffprobe"));

  /** The Rust probe reports in Spanish; show it in the interface language. */
  function localizeToolMessage(message: string): string {
    const run = /^no se pudo ejecutar: (.*)$/s.exec(message);
    if (run) return t("no se pudo ejecutar: {error}", { error: run[1] });
    const code = /^el comando terminó con código (.*) y no mostró un banner reconocible$/.exec(message);
    if (code) return t("el comando terminó con código {code} y no mostró un banner reconocible", { code: code[1] });
    return t(message);
  }

  function localizeToolWarning(warning: string): string {
    const version = /^(.+?) se encontró en (.+) pero no se pudo extraer una versión\.$/.exec(warning);
    if (version) return t("{tool} se encontró en {path} pero no se pudo extraer una versión.", { tool: version[1], path: version[2] });
    const separator = warning.indexOf(": ");
    if (separator > 0) return `${warning.slice(0, separator)}: ${localizeToolMessage(warning.slice(separator + 2))}`;
    return t(warning);
  }

  let options = $state<ToolInstallOption[]>([]);
  let installing = $state<string | null>(null);
  let installNotice = $state<string | null>(null);
  let installError = $state<string | null>(null);

  $effect(() => {
    const missing = report?.missingRequired ?? [];
    if (missing.length === 0) {
      options = [];
      return;
    }
    void commands
      .toolchainInstallOptions([...missing])
      .then((result) => (options = result))
      .catch(() => (options = []));
  });

  async function install(option: ToolInstallOption) {
    installing = option.tool;
    installError = null;
    installNotice = null;
    try {
      const result = await unwrap(commands.toolchainInstall(option.tool));
      installNotice = t("{tool} {version} instalado y verificado (SHA-256).", { tool: result.tool, version: result.version });
      await projectStore.refreshToolsDoctor();
    } catch (cause) {
      installError = localizeError(messageOf(cause));
    } finally {
      installing = null;
    }
  }

  /** One archive can provide several tools (ffmpeg + ffprobe). */
  function offersFor(ids: ToolId[]): { automatic: ToolInstallOption[]; manual: ToolInstallOption[] } {
    const mine = options.filter((option) => ids.includes(option.tool as ToolId));
    const automatic = mine.filter(
      (option, index) => option.automatic && mine.findIndex((other) => other.automatic && other.version === option.version) === index,
    );
    return { automatic, manual: mine.filter((option) => !option.automatic) };
  }
</script>

<Window title={t("Herramientas de disco")} sub={report?.platform ?? ""} width={640} onclose={onClose}>
  {#if projectStore.toolsError}
    <p class="m-note m-note-bad" role="alert">{projectStore.toolsError}</p>
  {:else if projectStore.toolsBusy && !report}
    <p class="m-say">{t("Comprobando herramientas…")}</p>
  {:else if report}
    <h3 class="group">{t("Qué discos se pueden hacer ya")}</h3>
    <div class="can">
      {#each [{ name: "DVD-Video", ok: canDvd }, { name: "Blu-ray", ok: canHd }, { name: "AVCHD", ok: canHd }] as disc (disc.name)}
        <span class={`m-chip ${disc.ok ? "m-chip-ok" : "m-chip-bad"}`}>
          <MIcon name={disc.ok ? "check" : "warn"} size={12} />{disc.name}
        </span>
      {/each}
    </div>

    {#each BLOCKS as block (block.id)}
      {@const mine = tools.filter((tool) => block.tools.includes(tool.id) && !(block.id === "burn" && systemBurns && !tool.found && !tool.required))}
      {@const offers = offersFor(block.tools)}
      {#if mine.length > 0 || block.id === "burn"}
        <section class="m-box tool-block">
          <header class="m-head">{t(block.title)}</header>
          {#if block.id === "burn" && (systemBurns || mine.length === 0)}
            <p class="m-say small">{t("En este sistema la grabación la hace Kinodisc con el sistema operativo: no hace falta otro programa.")}</p>
          {/if}
          <ul class="tools">
            {#each mine as tool (tool.id)}
              <li>
                <span class={`dot ${tool.found ? "ok" : tool.required ? "bad" : "off"}`} aria-hidden="true"></span>
                <span class="what">
                  <b>{tool.name}{#if tool.required}<small class="req">{t("requerida")}</small>{/if}</b>
                  <small>{t(PURPOSE[tool.id])}</small>
                  {#if tool.path}<small class="mono" title={tool.path}>{tool.path}</small>{/if}
                  {#if tool.error && tool.required}<small class="warn">{localizeToolMessage(tool.error)}</small>{/if}
                </span>
                <span class="ver">{tool.version ?? (tool.found ? t("versión desconocida") : tool.required ? t("no encontrada") : t("opcional, no instalada"))}</span>
              </li>
            {/each}
          </ul>
          {#if block.id === "convert"}
            <p class="m-say small">
              {#if report.hardwareEncoders?.h264?.length}
                {t("Aceleración por hardware")}: {report.hardwareEncoders.h264.join(", ")}. {t("Los encoders se confirman con un frame de prueba; si fallan, el render cae a CPU.")}
              {:else}
                {t("No se detectaron encoders H.264 por hardware; se usará libx264.")}
              {/if}
            </p>
          {/if}
          {#if block.id === "dvd"}
            <p class="m-say small">{t("Blu-ray y AVCHD no los necesitan: Kinodisc arma esos discos con su propio código.")}</p>
          {/if}
          {#each offers.automatic as option (option.tool)}
            <div class="offer">
              <span>
                <b>{t("Instalar {tool} automáticamente", { tool: option.tool === "ffprobe" ? "FFmpeg" : option.tool })}</b>
                <small>{t("Versión {version} · {size} MB · se comprueba su SHA-256 · {license}", { version: option.version ?? "", size: Math.round((option.sizeBytes ?? 0) / 1_000_000), license: option.license ?? "" })}</small>
              </span>
              <button type="button" class="m-btn m-btn-sm m-btn-go" onclick={() => install(option)} disabled={installing !== null}>
                {installing === option.tool ? t("Descargando…") : t("Instalar")}
              </button>
            </div>
          {/each}
          {#each offers.manual as option (option.tool)}
            {#if option.hint}
              <p class="m-say small">{option.tool}: <code>{option.hint}</code></p>
            {/if}
          {/each}
        </section>
      {/if}
    {/each}

    {#if report.missingRequired.length > 0}
      <p class="m-note m-note-bad">{t("Instala o añade al PATH: {tools}.", { tools: report.missingRequired.join(", ") })}</p>
    {/if}
    {#if installNotice}<p class="m-note m-note-ok" role="status">{installNotice}</p>{/if}
    {#if installError}<p class="m-note m-note-bad" role="alert">{installError}</p>{/if}

    {#if report.warnings.length > 0}
      <details class="m-acc">
        <summary>{t("Avisos")}<span>{report.warnings.length}</span></summary>
        <ul class="warns">
          {#each report.warnings as warning, index (index)}
            <li>{localizeToolWarning(warning)}</li>
          {/each}
        </ul>
      </details>
    {/if}
  {:else}
    <p class="m-say">{t("No se pudo obtener el informe.")}</p>
  {/if}

  {#snippet footer()}
    <!-- Not `disabled` while checking: the window gives this button the focus
         as it opens, and a disabled button drops it to the page (F-1017). -->
    <button type="button" class="m-btn" aria-disabled={projectStore.toolsBusy}
      onclick={() => { if (!projectStore.toolsBusy) void projectStore.refreshToolsDoctor(); }}>
      <MIcon name="refresh" size={14} />{projectStore.toolsBusy ? t("Comprobando…") : t("Volver a comprobar")}
    </button>
    <span class="m-grow"></span>
    <button type="button" class="m-btn m-btn-go" onclick={onClose}>{t("Cerrar")}</button>
  {/snippet}
</Window>

<style>
  .group {
    margin: 0;
    padding: 10px 10px 4px;
    color: var(--m-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .can {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 0 10px 10px;
  }
  .can .m-chip {
    gap: 4px;
    height: 22px;
    font-size: 12px;
  }
  .tool-block {
    margin: 0 10px 10px;
  }
  .tools {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 6px 0;
    list-style: none;
  }
  .tools li {
    display: grid;
    grid-template-columns: 10px minmax(0, 1fr) auto;
    align-items: start;
    gap: 8px;
    padding: 4px 10px;
  }
  .dot {
    width: 8px;
    height: 8px;
    margin-top: 5px;
    border-radius: 50%;
  }
  .dot.ok {
    background: var(--m-ok);
  }
  .dot.bad {
    background: var(--m-danger);
  }
  .dot.off {
    background: var(--m-muted);
  }
  .what {
    display: grid;
    min-width: 0;
    gap: 1px;
  }
  .what small {
    overflow: hidden;
    color: var(--m-muted);
    font-size: 12px;
    text-overflow: ellipsis;
  }
  .req {
    margin-left: 6px;
    color: var(--m-muted);
    font-weight: 400;
  }
  .mono {
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    white-space: nowrap;
  }
  .what small.warn {
    color: var(--m-amber);
  }
  .ver {
    color: var(--m-muted);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .small {
    font-size: 12px;
    line-height: 1.45;
  }
  .offer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin: 0 10px 10px;
    padding: 8px;
    border: 1px solid var(--m-blue);
    border-radius: 4px;
    background: var(--m-blue-soft);
  }
  .offer span {
    display: grid;
    gap: 2px;
  }
  .offer small {
    color: var(--m-on-soft);
    font-size: 12px;
  }
  code {
    padding: 1px 4px;
    border-radius: 3px;
    background: var(--m-well);
  }
  .warns {
    display: grid;
    gap: 4px;
    margin: 0;
    padding: 6px 10px 10px 26px;
    color: var(--m-amber);
    font-size: 12px;
  }
</style>
