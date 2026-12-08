<script lang="ts">
  import { formatFrameRate, isAbsolutePath, nativePath } from "../utils/format";
  import { announceFinished } from "../ui/finish";
  import { ui } from "../ui/state.svelte";
  import Icon from "../ui/Icon.svelte";
  import BurnErrorBox from "./BurnErrorBox.svelte";
  import DriveDisc from "./DriveDisc.svelte";
  import type { IconName } from "../ui/icons";
  const modeIcons: Record<string, IconName> = { iso: "disc", folder: "folder", isoBurn: "burn", existing: "open" };
  import { i18n, t, formatDecimal, formatPercent } from "../i18n/index.svelte";
  import { localizeCheck, localizeDiagnostic, localizeProjectErrors, localizeRenderError } from "../i18n/diagnostics";
  import { Channel } from "@tauri-apps/api/core";
  import { videoDir } from "@tauri-apps/api/path";
  import { open } from "@tauri-apps/plugin-dialog";
  import { onMount, tick } from "svelte";
  import {
    commands,
    type BurnProgress_Deserialize,
    type ContentType,
    type CpuUsage,
    type JobEvent_Deserialize,
  } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import { compositeProjectMenus } from "../production";
  import { projectStore } from "../stores/project.svelte";
  import { basename, formatBytes, safeFileName } from "../utils/format";
  import { confirmReplace } from "../utils/confirm";
  import {
    cpuOnlyFormat,
    encoderPreference,
    HARDWARE_LABELS,
    recommendedEncoder,
    rememberContent,
    rememberFilmPulldown,
    rememberedContent,
    rememberedFilmPulldown,
    rememberedEncoderChoice,
    rememberEncoderChoice,
    type EncoderChoice,
  } from "../utils/encoder";

  // The output folder is remembered between productions (on this computer).
  const OUTPUT_KEY = "kinodisc_output_dir";
  function rememberedOutput(): string {
    try {
      return localStorage.getItem(OUTPUT_KEY) ?? "";
    } catch {
      return "";
    }
  }
  function rememberOutput(path: string) {
    try {
      localStorage.setItem(OUTPUT_KEY, path);
    } catch {
      // Storage can be unavailable; the default folder is used next time.
    }
  }

  // Episodes no menu button can start: shown before producing the disc.
  // and Blu-ray subtitle streams that mix languages.
  const PREFLIGHT = new Set([
    "W_EPISODE_NO_BUTTON",
    "W_PGS_SLOT_LANGUAGES",
    "W_AVCHD_AUDIO_LAYOUT",
    // Long GOPs outside what was tested on players.
    "W_GOP_3_EXPERIMENTAL",
    "W_LONG_GOP_BLU_RAY",
  ]);
  const unreachable = $derived(
    projectStore.plan?.warnings.filter((warning) => PREFLIGHT.has(warning.code)) ?? [],
  );

  type ProductionMode = "iso" | "folder" | "isoBurn" | "existing";

  let mode = $state<ProductionMode>("iso");
  let outputDir = $state("");
  let existingIso = $state("");
  let selectedDevice = $state("");
  let speed = $state(4);
  let verify = $state(true);
  let eject = $state(true);
  let localError = $state<string | null>(null);
  let producedList = $state<string[]>([]);
  let refreshing = $state(false);
  // The disc in the burner (read only): «Actualizar» reads it again.
  let driveRefresh = $state(0);
  let driveNoSpace = $state(false);
  /** The blank in the burner, when the disc can be filled to it. */
  let driveFillBytes = $state(0);
  let defaultsReady = $state(false);
  let cancelRequested = $state(false);
  /** The "replace the image?" question is open. */
  let asking = $state(false);
  // Several copies in a row: the same image is burned again once the user
  // has swapped the disc. `waitingIso` is set while the dialog waits for that.
  const MAX_COPIES = 20;
  let copies = $state(1);
  let seriesTotal = $state(1);
  let seriesDone = $state(0);
  let waitingIso = $state<string | null>(null);
  function clampCopies(value: number): number {
    return Number.isFinite(value) ? Math.min(MAX_COPIES, Math.max(1, Math.round(value))) : 1;
  }
  // The simple choice: "max" is the slowest CPU setting, remembered on this
  // computer; anything else picked in the advanced list is "custom".
  const ADVANCED_KEY = "kinodisc_production_advanced";
  function rememberedFlag(key: string): boolean {
    try {
      return localStorage.getItem(key) === "1";
    } catch {
      return false;
    }
  }
  function rememberFlag(key: string, value: boolean): void {
    try {
      if (value) localStorage.setItem(key, "1");
      else localStorage.removeItem(key);
    } catch {
      // Not remembered this time.
    }
  }
  let encoderChoice = $state<EncoderChoice>(rememberedEncoderChoice());
  const compression = $derived<"normal" | "max" | "custom">(
    encoderChoice === "auto" ? "normal" : encoderChoice === "cpuSlowest" ? "max" : "custom",
  );
  function setCompression(value: string) {
    if (value === "max") encoderChoice = "cpuSlowest";
    else if (value === "normal") encoderChoice = "auto";
  }
  $effect(() => {
    rememberEncoderChoice(encoderChoice);
  });
  let advancedOpen = $state(rememberedFlag(ADVANCED_KEY));
  $effect(() => {
    rememberFlag(ADVANCED_KEY, advancedOpen);
  });
  // How much of the processor the render takes; remembered on this computer.
  const CPU_KEY = "kinodisc_cpu_usage";
  function rememberedCpu(): CpuUsage {
    try {
      const value = localStorage.getItem(CPU_KEY);
      if (value === "background" || value === "balanced" || value === "full") return value;
    } catch {
      // Storage unavailable: the default is fine.
    }
    return "balanced";
  }
  let cpuUsage = $state<CpuUsage>(rememberedCpu());
  $effect(() => {
    const value = cpuUsage;
    try {
      localStorage.setItem(CPU_KEY, value);
    } catch {
      // Not remembered, still used for this render.
    }
  });
  let contentType = $state<ContentType>(rememberedContent(projectStore.project?.id));
  $effect(() => {
    rememberContent(projectStore.project?.id, contentType);
  });
  let filmPulldown = $state(rememberedFilmPulldown(projectStore.project?.id));
  $effect(() => {
    rememberFilmPulldown(projectStore.project?.id, filmPulldown);
  });
  // "One disc per episode" and the like are remembered per project.
  type DiscSplit = "single" | "fitToDisc" | "perEpisode" | "even";
  const splitKey = `kinodisc_split_${projectStore.project?.id ?? ""}`;
  // «¿En cuántos discos?» (1.3.9), as in the modern produce window.
  let evenDiscs = $state(2);
  let discOptions = $state<Array<{ discs: number; feasible: boolean; lowestVideoKbps: number; episodes: number[] }> | null>(null);
  let discOptionsToken = 0;
  $effect(() => {
    const current = projectStore.project;
    if (discSplit !== "even" || !current) return;
    const mine = ++discOptionsToken;
    void unwrap(commands.planDiscCounts($state.snapshot(current) as typeof current, 4))
      .then((options) => {
        if (mine !== discOptionsToken) return;
        discOptions = options;
        if (!options.some((option) => option.discs === evenDiscs)) {
          evenDiscs = options.find((option) => option.feasible)?.discs ?? options[options.length - 1]?.discs ?? 1;
        }
      })
      .catch(() => {
        if (mine === discOptionsToken) discOptions = [];
      });
  });
  function rememberedSplit(): DiscSplit {
    try {
      const value = localStorage.getItem(splitKey);
      return value === "fitToDisc" || value === "perEpisode" || value === "even" ? value : "single";
    } catch {
      return "single";
    }
  }
  let discSplit = $state<DiscSplit>(rememberedSplit());
  // F-1232: the Plan box follows the number of discs chosen.
  const chosenDiscs = $derived(
    discSplit === "even" ? (discOptions?.find((option) => option.discs === evenDiscs) ?? null) : null,
  );
  $effect(() => {
    try {
      // Only non-default choices are kept (no key per project forever).
      if (discSplit === "single") localStorage.removeItem(splitKey);
      else localStorage.setItem(splitKey, discSplit);
    } catch {
      // Not remembered this time.
    }
  });

  const project = $derived(projectStore.project);
  const devices = $derived(projectStore.devices);
  const isAvchd = $derived(project?.disc.mode === "avchd");
  const ntscDvd = $derived(Boolean(project) && project?.disc.mode !== "avchd" && project?.disc.standard === "ntsc");
  // How many of the disc's videos run at each rate, for the film option.
  const rateSummary = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const episode of project?.episodes ?? []) {
      const fps = formatFrameRate(projectStore.episodeSourceFrameRate(episode)) || "?";
      counts.set(fps, (counts.get(fps) ?? 0) + 1);
    }
    return [...counts].map(([fps, count]) => `${count} × ${fps} fps`).join(" · ");
  });
  // Episodes an NTSC DVD can store as film: progressive, 23.976 or 24 pictures per second.
  const filmSources = $derived(
    project && project.disc.mode !== "avchd" && project.disc.standard === "ntsc"
      ? project.episodes.filter((episode) => {
          const video = projectStore.assetFor(episode.video)?.probe.video;
          if (!video || video.frameRate.den <= 0) return false;
          const fps = video.frameRate.num / video.frameRate.den;
          return fps >= 23.9 && fps <= 24.1 && (video.fieldOrder ?? "progressive") === "progressive";
        }).length
      : 0,
  );
  // Interlaced/PsF formats never use the GPU (the engine keeps them on x264).
  const cpuOnly = $derived(cpuOnlyFormat(project));
  const hardwareEncoders = $derived(isAvchd && !cpuOnly ? (projectStore.toolsReport?.hardwareEncoders?.h264 ?? []) : []);
  const recommended = $derived(recommendedEncoder(project, projectStore.plan ? projectStore.planVideoKbps : null));
  /** What the chosen option will actually use, for the header line. */
  const hardwareEncoder = $derived.by(() => {
    if (!isAvchd || cpuOnly) return null;
    if (encoderChoice === "auto") return hardwareEncoders[0] ? HARDWARE_LABELS[hardwareEncoders[0]] : null;
    return encoderChoice.startsWith("hw:") ? HARDWARE_LABELS[encoderChoice.slice(3) as keyof typeof HARDWARE_LABELS] : null;
  });
  const encoderOptions = $derived.by(() => {
    const mark = (choice: EncoderChoice, label: string) =>
      choice === recommended ? `${label} · ${t("recomendado")}` : label;
    const options: Array<{ value: EncoderChoice; label: string }> = [
      {
        value: "auto",
        label: hardwareEncoders.length
          ? t("Automático ({encoder}; si falla, CPU medio)", { encoder: HARDWARE_LABELS[hardwareEncoders[0]] })
          : t("Automático (CPU medio)"),
      },
      { value: "cpuFast", label: mark("cpuFast", t("CPU rápido (x264 fast): la base")) },
      { value: "cpuOnly", label: mark("cpuOnly", t("CPU medio (x264 medium): 2 a 4 % menos bits que el rápido, el mismo tiempo")) },
      { value: "cpuSlow", label: mark("cpuSlow", t("CPU lento (x264 slow): entre el medio y el muy lento, ~1,4× el tiempo")) },
      { value: "cpuSlower", label: mark("cpuSlower", t("CPU muy lento (x264 slower): 6 a 10 % menos bits que el rápido, ~1,7× el tiempo")) },
      { value: "cpuSlowest", label: mark("cpuSlowest", t("CPU máximo (x264 veryslow): 8 a 12 % menos bits que el rápido, 2,2 a 2,7× el tiempo")) },
      ...hardwareEncoders.map((encoder) => ({
        value: `hw:${encoder}` as EncoderChoice,
        label: t("{encoder} (GPU): lo más rápido, menos calidad a tasas bajas", { encoder: HARDWARE_LABELS[encoder] }),
      })),
    ];
    return options;
  });
  // A GPU option that no longer applies (format changed) falls back to auto.
  $effect(() => {
    if (encoderChoice.startsWith("hw:") && !encoderOptions.some((option) => option.value === encoderChoice)) {
      encoderChoice = "auto";
    }
  });
  const isBluRay = $derived(
    project?.disc.capacity === "bd25" || project?.disc.capacity === "bd50",
  );
  const speedOptions = $derived(isBluRay ? [1, 2, 4, 6, 8] : [2, 4, 8, 16]);
  const effectiveDevice = $derived(
    devices.some((device) => device.id === selectedDevice)
      ? selectedDevice
      : (devices[0]?.id ?? ""),
  );
  const effectiveSpeed = $derived(
    speedOptions.includes(speed) ? speed : (speedOptions[0] ?? 4),
  );
  const busy = $derived(projectStore.rendering || projectStore.burning);
  // Several discs share one bar: disc 2 of 3 runs from 33 % to 67 %.
  let partIndex = $state(1);
  let partCount = $state(1);
  const renderPercent = $derived(
    Math.min(100, Math.max(0, ((partIndex - 1) * 100 + projectStore.renderPercent) / Math.max(1, partCount))),
  );
  const burnPercent = $derived(
    Math.min(100, Math.max(0, projectStore.burnProgress?.percent ?? 0)),
  );
  const needsBurn = $derived(mode === "isoBurn" || mode === "existing");
  /** What "Copy details" adds to a burn error: drive, settings, how far it got. */
  const burnExtra = $derived.by(() => {
    const drive = devices.find((item) => item.id === effectiveDevice);
    const progress = projectStore.burnProgress;
    return [
      drive ? `drive: ${[drive.vendor, drive.model].filter(Boolean).join(" ") || "?"} (${drive.bus})` : "",
      `speed: ${effectiveSpeed}x · verify: ${verify ? "on" : "off"}`,
      progress
        ? `progress: ${(progress.percent ?? 0).toFixed(1)} % (${progress.writtenBytes}/${progress.totalBytes} bytes)`
        : "",
    ];
  });

  /** The folder with one log per production, burn and erase. */
  let logsError = $state<string | null>(null);
  async function openLogs() {
    try {
      await unwrap(commands.logsOpen());
      logsError = null;
    } catch (cause) {
      // Shown under the production error, which stays visible.
      logsError = messageOf(cause);
    }
  }
  // What stops this mode from working at all, said before the user starts.
  // Only the tools this disc uses: AVCHD/Blu-ray never run DVDAuthor or
  // Spumux, and the Linux burn tools matter only when burning (1.3 QA).
  const missingTools = $derived(
    (projectStore.toolsReport?.missingRequired ?? []).filter((tool) => {
      if (project?.disc.mode === "avchd" && (tool === "dvdauthor" || tool === "spumux")) return false;
      if (!needsBurn && (tool === "growisofs" || tool === "dvdRwMediaInfo")) return false;
      return true;
    }),
  );
  const emptyMenu = $derived(
    project?.menus.find((menu) => !menu.buttons.some((button) => button.enabled)) ?? null,
  );
  const blocker = $derived(
    busy
      ? null
      : needsBurn && !effectiveDevice
        ? t("No hay ninguna grabadora conectada. Conecta una y pulsa «Actualizar», o elige «Solo ISO».")
        : needsBurn && driveNoSpace
          ? t("El disco de la grabadora no sirve para este disco: mira el aviso junto a la unidad.")
        : mode !== "existing" && projectStore.planError && localizeProjectErrors(projectStore.planError)
          ? localizeProjectErrors(projectStore.planError)
        : mode !== "existing" && emptyMenu
          ? emptyMenu.id === project?.rootMenu
            ? t("El menú principal «{name}» no tiene botones: añade al menos uno (o aplica una plantilla) antes de generar el disco.", {
                name: emptyMenu.name,
              })
            : t("El menú «{name}» no tiene botones: añade al menos uno o bórralo antes de generar el disco.", {
                name: emptyMenu.name,
              })
        : mode !== "existing" && missingTools.length > 0
          ? t("Faltan herramientas para generar el disco ({tools}). Instálalas desde «Disco › Herramientas de disco…».", {
              tools: missingTools.join(", "),
            })
          : null,
  );
  const canStart = $derived(
    !busy &&
      !asking &&
      // Between copies only «Continuar» / «Detener» move things on.
      !waitingIso &&
      !blocker &&
      (mode === "existing"
        ? existingIso.trim().length > 0
        : Boolean(project && project.episodes.length > 0 && outputDir.trim())),
  );
  const startLabel = $derived(
    busy
      ? projectStore.burning
        ? t("Grabando…")
        : t("Generando…")
      : mode === "existing"
        ? t("Grabar ISO")
        : mode === "isoBurn"
          ? t("Generar y grabar")
          : mode === "folder"
            ? t("Generar carpeta")
            : t("Generar ISO"),
  );
  const modes: Array<{
    id: ProductionMode;
    title: string;
    hint: string;
    icon: string;
  }> = [
    { id: "iso", title: "Solo ISO", hint: "Genera la imagen para guardarla o copiarla", icon: "◉" },
    { id: "folder", title: "Carpeta del disco", hint: "VIDEO_TS o BDMV para reproductores, USB o Kodi", icon: "▦" },
    { id: "isoBurn", title: "ISO + grabar", hint: "Genera y envía el disco en un flujo", icon: "▷" },
    { id: "existing", title: "ISO existente", hint: "Graba una imagen ya generada", icon: "▤" },
  ];

  function verdictLabel(verdict: string): string {
    if (verdict === "pass") return t("correcta");
    if (verdict === "warn") return t("con avisos");
    if (verdict === "fail") return t("con errores");
    return verdict;
  }

  // Another mode starts clean: an earlier result ("Disc folder ready") does
  // not stay under "ISO only".
  let shownMode: ProductionMode | null = null;
  $effect(() => {
    const current = mode;
    if (shownMode !== null && shownMode !== current && !busy) {
      // Bar, log, result and errors all start over.
      projectStore.resetRender();
      projectStore.lastIso = null;
      producedList = [];
      partIndex = 1;
      partCount = 1;
      seriesTotal = 1;
      seriesDone = 0;
      waitingIso = null;
    }
    shownMode = current;
  });

  // Some steps (menus, subtitles) report no progress of their own: the
  // bar pulses and the elapsed time keeps moving, so it never looks frozen.
  let now = $state(Date.now());
  let startedAt = 0;
  let lastPercent = -1;
  let lastChange = 0;
  $effect(() => {
    if (!busy) {
      startedAt = 0;
      return;
    }
    startedAt ||= Date.now();
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
  $effect(() => {
    const percent = projectStore.burning ? burnPercent : renderPercent;
    if (percent !== lastPercent) {
      lastPercent = percent;
      lastChange = Date.now();
    }
  });
  const stalled = $derived(busy && now - lastChange > 4000);

  // On a short window the progress card starts below the fold: bring it
  // into view when a production starts and again when its result arrives
  // (QA 1.3.4: at 1280x629 the result needed a scroll).
  let progressCard = $state<HTMLDivElement>();
  // An error is shown at the top of the window, above the settings.
  let errorBox = $state<HTMLDivElement>();
  // A modal dialog keeps Tab inside, like the disc tools window (QA rel-147:
  // Tab went on to the editor behind). A dialog opened on top has its own.
  let dialogBox = $state<HTMLDivElement>();
  $effect(() => {
    const box = dialogBox;
    if (!box) return;
    const keepTabInside = (event: KeyboardEvent) => {
      if (event.key !== "Tab" || ui.anyDialog) return;
      const items = [
        ...box.querySelectorAll<HTMLElement>(
          'button, [href], input, select, textarea, summary, [tabindex]:not([tabindex="-1"])',
        ),
      ].filter((item) => !item.hasAttribute("disabled") && item.getClientRects().length > 0);
      if (items.length === 0) return;
      const first = items[0];
      const last = items[items.length - 1];
      const inside = box.contains(document.activeElement);
      if (event.shiftKey && (document.activeElement === first || !inside)) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (document.activeElement === last || !inside)) {
        event.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", keepTabInside, true);
    return () => document.removeEventListener("keydown", keepTabInside, true);
  });
  $effect(() => {
    const failed = Boolean(localError || projectStore.renderError || projectStore.burnError);
    const target = failed && !busy ? errorBox : progressCard;
    if (!(busy || failed || projectStore.lastIso) || !target) return;
    void tick().then(() => target.scrollIntoView({ block: "nearest" }));
  });
  const elapsedLabel = $derived.by(() => {
    // Read the clock first: returning before it would drop the dependency
    // and the label would never update (QA 1.1.3).
    const current = now;
    if (!busy || !startedAt) return "";
    const seconds = Math.max(0, Math.floor((current - startedAt) / 1000));
    return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  });

  // The same check run on several files (one per playlist, say) is one
  // line with a count; the technical details stay in the tooltip.
  const checkRows = $derived.by(() => {
    const rows: Array<{ key: string; check: { id: string; status: string; message: string }; count: number; details: string }> = [];
    for (const check of projectStore.renderVerification?.checks ?? []) {
      const key = `${check.id}:${check.status}`;
      const row = rows.find((item) => item.key === key);
      if (row) {
        row.count += 1;
        row.details += ` · ${check.message}`;
      } else {
        rows.push({ key, check, count: 1, details: `${check.id}: ${check.message}` });
      }
    }
    return rows;
  });

  // A folder typed or chosen is remembered even if nothing is produced.
  $effect(() => {
    const folder = outputDir.trim();
    if (defaultsReady && folder && isAbsolutePath(folder)) rememberOutput(nativePath(folder));
  });

  onMount(() => {
    // The plan (and its warnings, such as episodes without a button) is
    // ready before anything is produced.
    // Always recomputed: menus may have changed since the last plan (a
    // deleted button, say).
    if (projectStore.project?.episodes.length && !projectStore.rendering) void projectStore.calculatePlan();
    // A ready image handed over (data disc): straight to "Existing ISO".
    if (ui.burnIso) {
      mode = "existing";
      existingIso = ui.burnIso;
      ui.burnIso = null;
    }
    // The dialog opens clean: an earlier result or error is in the job
    // history (Disc › Job history…), not shown again here.
    if (!projectStore.rendering && !projectStore.burning) {
      projectStore.resetRender();
      projectStore.lastIso = null;
    }
    void prepareDefaults();
  });

  // Closing gives the focus back to the control that opened the window
  // (QA fix-135e: it was left on the page).
  const opener = document.activeElement;
  onMount(() => () => {
    if (opener instanceof HTMLElement && opener !== document.body && opener.isConnected) opener.focus();
  });

  async function prepareDefaults() {
    if (!outputDir) outputDir = rememberedOutput();
    if (!outputDir) {
      try {
        outputDir = await videoDir();
      } catch {
        outputDir = "";
      }
    }
    defaultsReady = true;
    if (devices.length === 0) await refreshDevices();
  }

  async function refreshDevices() {
    refreshing = true;
    try {
      await projectStore.refreshDevices();
    } finally {
      refreshing = false;
      driveRefresh += 1;
    }
  }

  async function chooseOutput() {
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked === "string") {
      outputDir = picked;
      rememberOutput(nativePath(picked));
    }
  }

  async function chooseExistingIso() {
    const picked = await open({
      multiple: false,
      filters: [{ name: t("Imagen ISO"), extensions: ["iso"] }],
    });
    if (typeof picked === "string") existingIso = picked;
  }

  function close() {
    if (busy || asking) return;
    projectStore.productionOpen = false;
  }

  /** Runs the production, then announces the end (sound, taskbar, shutdown). */
  async function start() {
    if (busy || asking || waitingIso) return;
    await run();
    // Between copies nothing has ended yet: no chime, no shutdown.
    if (waitingIso) return;
    await announceEnd();
  }

  async function announceEnd() {
    const failed =
      cancelRequested || Boolean(projectStore.renderError || projectStore.burnError || localError);
    await announceFinished(!failed);
  }

  async function run() {
    localError = null;
    cancelRequested = false;
    seriesTotal = 1;
    seriesDone = 0;
    waitingIso = null;
    if (mode === "existing") {
      await burnIso(existingIso.trim());
      return;
    }
    const current = project;
    if (!current) {
      localError = t("No hay un proyecto abierto.");
      return;
    }
    if (!outputDir.trim()) {
      localError = t("Elige una carpeta de salida.");
      return;
    }
    // "C:Discos" or "Discos" would land in whatever folder the app started in.
    if (!isAbsolutePath(outputDir.trim())) {
      localError = t("Escribe la ruta completa de la carpeta de salida o elígela con «Elegir…».");
      return;
    }
    projectStore.resetRender();
    partIndex = 1;
    partCount = 1;
    projectStore.lastIso = null;
    producedList = [];
    projectStore.rendering = true;
    const root = nativePath(outputDir.trim()).replace(/[\\/]+$/, "");
    rememberOutput(root);
    try {
      // One project, or one per disc when splitting.
      let parts: Array<{ project: typeof current; fileName: string; index: number; count: number }> = [
        { project: current, fileName: "", index: 1, count: 1 },
      ];
      if (discSplit !== "single" && mode !== "isoBurn") {
        const split = await unwrap(
          discSplit === "even"
            ? commands.projectSplitEven(current, evenDiscs)
            : commands.projectSplit(current, discSplit),
        );
        parts = split.parts.map((part) => ({
          // The engine names parts "… - Disco N"; use the interface language.
          project: {
            ...(part.project as typeof current),
            name:
              part.count > 1
                ? `${current.name} - ${t("Disco {index}", { index: part.index })}`
                : part.project.name,
          },
          fileName: part.fileName,
          index: part.index,
          count: part.count,
        }));
        for (const diagnostic of split.diagnostics) {
          projectStore.renderLogs = [
            ...projectStore.renderLogs,
            `${diagnostic.severity === "info" ? "ℹ" : "⚠"} ${localizeDiagnostic(diagnostic)}`,
          ].slice(-300);
        }
      }
      // An image with the same name is replaced only if the user says so.
      // Disc folders use a temporary image name.
      if (mode !== "folder") {
        const existing: string[] = [];
        for (const part of parts) {
          const base = safeFileName(current.name, t("Disco"));
          const name = `${part.count > 1 ? `${base} - ${t("Disco {index}", { index: part.index })}` : base}.iso`;
          if (await commands.renderIsoExists(root, name)) existing.push(name);
        }
        if (existing.length > 0) {
          const question =
            existing.length === 1
              ? t("Ya hay una imagen llamada «{name}» en la carpeta de salida. ¿Reemplazarla?", { name: existing[0] })
              : t("Ya hay {count} imágenes con esos nombres en la carpeta de salida. ¿Reemplazarlas?", { count: existing.length });
          // Nothing is being generated yet, and nothing else may start.
          projectStore.rendering = false;
          asking = true;
          const replace = await confirmReplace(question).finally(() => (asking = false));
          projectStore.rendering = replace;
          if (!replace) {
            cancelRequested = true;
            projectStore.renderStage = t("Cancelado");
            projectStore.renderSummary = t("Generación cancelada.");
            // A cancelled job is not shown as almost done.
            projectStore.renderPercent = 0;
            partIndex = 1;
            return;
          }
        }
      }
      const outputs: string[] = [];
      let elapsedMs = 0;
      for (const part of parts) {
        if (cancelRequested) break;
        const multi = part.count > 1;
        const prefix = multi ? t("Disco {index} de {count}", { index: part.index, count: part.count }) + " · " : "";
        projectStore.renderPercent = 0;
        partIndex = part.index;
        partCount = part.count;
        projectStore.renderStage = prefix + t("Componiendo menús");
        const warnings = await compositeProjectMenus(part.project, {
          backgroundColor: projectStore.menuBackgroundColor,
          previewUrls: projectStore.previewUrls,
          framePaths: projectStore.framePaths,
        });
        for (const warning of warnings) {
          projectStore.renderLogs = [...projectStore.renderLogs, `⚠ ${warning}`].slice(-300);
        }
        if (cancelRequested) break;
        // The image is named after the project ("Boda.iso", "Serie - Disc 2.iso");
        // the render keeps its work files in a folder it removes at the end.
        const baseName = safeFileName(current.name, t("Disco"));
        const partName = multi
          ? `${baseName} - ${t("Disco {index}", { index: part.index })}`
          : baseName;
        const channel = new Channel<JobEvent_Deserialize>();
        channel.onmessage = (event) => {
          projectStore.applyJobEvent(event);
          if (multi && projectStore.renderStage && !projectStore.renderStage.startsWith(prefix)) {
            projectStore.renderStage = prefix + projectStore.renderStage;
          }
        };
        // A disc folder only needs the image for a moment: it gets a temporary
        // name, so an "<name>.iso" made earlier is neither replaced nor removed.
        const isoName = mode === "folder" ? `${partName}.kinodisc-tmp.iso` : `${partName}.iso`;
        const outcome = await unwrap(
          commands.renderStart(part.project, root, encoderPreference(encoderChoice), isoName, cpuUsage, contentType, filmPulldown && filmSources > 0, mode !== "folder" && driveFillBytes > 0 ? driveFillBytes : null, channel),
        );
        elapsedMs += outcome.elapsedMs;
        projectStore.renderVerification = outcome.verification ?? null;
        let produced = outcome.isoPath;
        let folderBytes: number | undefined;
        if (mode === "folder") {
          projectStore.renderStage = prefix + t("Creando la carpeta del disco");
          const exported = await unwrap(
            commands.renderExportFolder(outcome.isoPath, root, partName, true, outcome.jobId),
          );
          produced = exported.folder;
          folderBytes = exported.bytes ?? undefined;
        }
        projectStore.renderUsages = [...projectStore.renderUsages, { ...outcome.usage, folderBytes }];
        outputs.push(produced);
        producedList = [...outputs];
        // The engine's lines name the image inside its work folder, which is
        // gone by now: the log names what was kept. A disc folder is not an
        // image: its "ISO generado" line goes and the "✓" line names the folder.
        const workPath: string | null = projectStore.lastIso;
        if (workPath && workPath !== produced) {
          projectStore.renderLogs = projectStore.renderLogs
            .filter((line) => mode !== "folder" || line.startsWith("✓ ") || !line.includes(workPath))
            .map((line) => line.split(workPath).join(produced));
        }
        projectStore.lastIso = produced;
        // The engine's own summary names its (already removed) work folder.
        projectStore.renderSummary = t("Listo: {path}", { path: produced });
      }
      if (cancelRequested) {
        projectStore.renderStage = t("Cancelado");
        projectStore.renderSummary = t("Generación cancelada.");
        // A cancelled job is not shown as almost done.
        projectStore.renderPercent = 0;
        partIndex = 1;
        return;
      }
      projectStore.renderPercent = 100;
      projectStore.renderStage = t("Listo");
      const seconds = formatDecimal(elapsedMs / 1000, 1);
      if (outputs.length > 1) {
        projectStore.renderSummary = t("{count} discos generados en {seconds} s", { count: outputs.length, seconds });
      } else if (mode === "folder") {
        projectStore.renderSummary = t("Carpeta del disco lista en {seconds} s", { seconds });
      } else if (!projectStore.renderSummary) {
        projectStore.renderSummary = t("ISO generado en {seconds} s", { seconds });
      }
      if (mode === "isoBurn" && outputs[0]) {
        if (!effectiveDevice) {
          localError = t("El ISO está listo, pero no hay una unidad seleccionada para grabarlo.");
          return;
        }
        projectStore.rendering = false;
        await burnIso(outputs[0]);
      }
    } catch (cause) {
      if (cancelRequested) {
        projectStore.renderError = null;
        projectStore.renderStage = t("Cancelado");
        projectStore.renderSummary = t("Generación cancelada.");
        // A cancelled job is not shown as almost done.
        projectStore.renderPercent = 0;
        partIndex = 1;
      } else {
        // The error is the result: no "ISO created" or verification left
        // over from an earlier disc of the same run.
        projectStore.renderSummary = null;
        projectStore.renderVerification = null;
        projectStore.renderUsages = [];
        projectStore.renderStage = t("Error");
        projectStore.renderError = localizeRenderError(messageOf(cause));
      }
    } finally {
      projectStore.rendering = false;
    }
  }

  /** Burns the first copy; the others wait for the user to swap the disc. */
  async function burnIso(isoPath: string) {
    seriesTotal = clampCopies(copies);
    seriesDone = 0;
    waitingIso = null;
    await burnCopy(isoPath);
  }

  /** Burns the next copy of the series and, if more remain, waits. */
  async function burnCopy(isoPath: string) {
    const last = seriesDone + 1 >= seriesTotal;
    // The disc comes out between copies even with "eject" off: the next
    // blank one has to go in.
    if (!(await burnOnce(isoPath, eject || !last))) return;
    seriesDone += 1;
    if (seriesDone < seriesTotal) waitingIso = isoPath;
  }

  /** «Continuar»: the new disc is in; burn the same image again. */
  async function continueSeries() {
    const isoPath = waitingIso;
    if (!isoPath || busy || refreshing) return;
    localError = null;
    cancelRequested = false;
    // The drive is asked again so the new disc is seen.
    await refreshDevices();
    if (waitingIso !== isoPath) return;
    if (!effectiveDevice) {
      // Still waiting: the user can reconnect the drive and try again.
      localError = t("No se detectó ninguna unidad grabable. Conecta una unidad y pulsa «Actualizar».");
      return;
    }
    waitingIso = null;
    await burnCopy(isoPath);
    if (!waitingIso) await announceEnd();
  }

  /** «Detener»: the copies already burned are the result. */
  function stopSeries() {
    if (busy) return;
    waitingIso = null;
    localError = null;
  }

  /** Burns one disc; true when it was written. */
  async function burnOnce(isoPath: string, ejectAfter: boolean): Promise<boolean> {
    localError = null;
    if (!isoPath) {
      localError = t("Elige un archivo ISO.");
      return false;
    }
    if (!effectiveDevice) {
      localError = t("No se detectó ninguna unidad grabable. Conecta una unidad y pulsa «Actualizar».");
      return false;
    }
    projectStore.burnError = null;
    projectStore.burnReport = null;
    projectStore.burnProgress = null;
    projectStore.burning = true;
    const channel = new Channel<BurnProgress_Deserialize>();
    channel.onmessage = (event) => projectStore.applyBurnProgress(event);
    try {
      const report = await unwrap(
        commands.burnStart(isoPath, effectiveDevice, effectiveSpeed, verify, ejectAfter, channel),
      );
      projectStore.burnReport = report;
      projectStore.lastIso = isoPath;
      return true;
    } catch (cause) {
      if (cancelRequested) {
        projectStore.burnError = null;
        projectStore.renderSummary = t("Grabación cancelada.");
      } else {
        projectStore.burnError = messageOf(cause);
      }
      return false;
    } finally {
      projectStore.burning = false;
    }
  }

  async function cancel() {
    localError = null;
    cancelRequested = true;
    projectStore.renderStage = t("Cancelando…");
    // A render/burn task may not exist yet (for example while the editor is
    // compositing layers). The flag above stops the flow before it starts.
    try {
      if (projectStore.rendering) await unwrap(commands.renderCancel());
    } catch {
      // "No hay una generación activa" is expected during composition.
    }
    try {
      if (projectStore.burning) await unwrap(commands.burnCancel());
    } catch {
      // The burn may have finished between the click and the command.
    }
  }

  async function openOutput() {
    const target =
      mode === "existing" && existingIso
        ? existingIso
        : (projectStore.lastIso ?? outputDir);
    if (!target) {
      localError = t("Todavía no hay una carpeta de salida.");
      return;
    }
    try {
      await unwrap(commands.openFolder(target));
    } catch (cause) {
      localError = messageOf(cause);
    }
  }

  /** Share of the disc used; «disco lleno» when it is full (owner, 2026-12-03). */
  function usePercent(usage: { imageBytes: number; capacityBytes: number }): string {
    const share = (usage.imageBytes * 100) / Math.max(1, usage.capacityBytes);
    return share >= 99.5 ? t("{percent}, disco lleno", { percent: formatPercent(share) }) : formatPercent(share);
  }
</script>

<!-- Escape belongs to a dialog opened on top (erase disc), if any. -->
<svelte:window onkeydown={(event) => { if (event.key === "Escape" && !ui.anyDialog && !projectStore.guideOpen) close(); }} />

<div class="fixed inset-0 z-50 flex items-center justify-center p-4">
  <button
    type="button"
    aria-label={t("Cerrar producción")}
    onclick={close}
    class="ui-backdrop"
  ></button>

  <div bind:this={dialogBox} class="ui-dialog max-h-[92vh] w-full max-w-4xl" role="dialog" aria-modal="true" aria-labelledby="production-title">
    <div class="ui-dialog-header">
      <div>
        <h2 id="production-title" class="text-[16px] font-semibold text-slate-50">{t("Generar y grabar disco")}</h2>
        <p class="ui-hint mt-0.5">
          {isBluRay ? "Blu-ray HDMV" : isAvchd ? "AVCHD HD" : t("DVD-Video interactivo")} ·
          {project?.episodes.length ?? 0}
          {t((project?.episodes.length ?? 0) === 1 ? "episodio" : "episodios")}
        </p>
        {#if hardwareEncoder}
          <p class="mt-1 text-[11px] text-emerald-300">
            {t("Aceleración: {encoder} (fallback automático a CPU)", { encoder: hardwareEncoder })}
          </p>
        {:else if isAvchd && projectStore.toolsReport}
          <p class="mt-1 text-[11px] text-slate-500">
            {t("Codificación H.264 en CPU (libx264).")}
          </p>
        {/if}
      </div>
      <button
        type="button"
        onclick={close}
        disabled={busy}
        class="ui-btn ui-btn-sm ui-btn-ghost ui-btn-icon"
        aria-label={t("Cerrar")}
      ><Icon name="close" size={15} /></button>
    </div>

    <div class="min-h-0 flex-1 overflow-y-auto px-5 py-4">
      {#if projectStore.burnError && !localError && !projectStore.renderError}
        <div class="mb-4" bind:this={errorBox}>
          <BurnErrorBox
            message={projectStore.burnError}
            action={t("Grabar")}
            device={effectiveDevice}
            image={mode === "existing" ? existingIso : projectStore.lastIso}
            extra={burnExtra}
            onerase={() => ui.open("eraseDisc")}
          />
        </div>
      {:else if localError || projectStore.renderError || projectStore.burnError}
        <div class="mb-4 rounded-md bg-rose-500/10 px-3 py-2 text-[12px] leading-5 text-rose-200" role="alert" bind:this={errorBox}>
          {localError ?? projectStore.renderError ?? projectStore.burnError}
          {#if projectStore.renderError}
            <p class="mt-1 text-[11px] text-rose-100/90">
              {t("Si vuelves a generar el disco, los episodios que ya estaban codificados se reutilizan: no se empieza de cero.")}
            </p>
            <button type="button" class="ui-btn ui-btn-sm ui-btn-ghost mt-2" onclick={openLogs}>{t("Abrir registros")}</button>
            {#if logsError}
              <p class="mt-1 break-words text-[11px] text-rose-100/90">{logsError}</p>
            {/if}
          {/if}
        </div>
      {/if}

      <div class="grid gap-2 sm:grid-cols-4">
        {#each modes as item}
          <button
            type="button"
            onclick={() => (mode = item.id)}
            disabled={busy || Boolean(waitingIso)}
            aria-pressed={mode === item.id}
            class={`rounded-md border p-3 text-left disabled:opacity-50 ${
              mode === item.id ? "border-cyan-500 bg-cyan-500/10" : "border-slate-700 hover:border-slate-500"
            }`}
          >
            <Icon name={modeIcons[item.id]} size={20} class={mode === item.id ? "text-cyan-400" : "text-slate-400"} />
            <p class="mt-1.5 text-[13px] font-semibold text-slate-50">{t(item.title)}</p>
            <p class="mt-0.5 text-[12px] leading-5 text-slate-400">{t(item.hint)}</p>
          </button>
        {/each}
      </div>

      {#if mode === "iso" || mode === "folder"}
        <label class="mt-3 flex items-center justify-between gap-3 rounded-md border border-slate-700 p-3 text-[13px] text-slate-300">
          <span>
            <span class="font-semibold text-slate-100">{t("Discos")}</span>
            <span class="ui-label">{t("Si no entra todo, repártelo en varios discos o crea uno por episodio")}</span>
          </span>
          <select bind:value={discSplit} disabled={busy} class="ui-input ui-input-sm">
            <option value="single">{t("Un solo disco")}</option>
            <option value="fitToDisc">{t("Varios discos (llenar cada uno)")}</option>
            <option value="perEpisode">{t("Un disco por episodio")}</option>
            <option value="even">{t("Elegir cuántos")}</option>
          </select>
        </label>
        {#if discSplit === "even"}
          <label class="mt-2 flex items-center justify-between gap-3 text-[13px] text-slate-300">
            <span>{t("¿En cuántos discos?")}</span>
            <select bind:value={evenDiscs} disabled={busy || !discOptions} class="ui-input ui-input-sm">
              {#each discOptions ?? [] as option (option.discs)}
                <option value={option.discs}>
                  {t(option.discs === 1 ? "1 disco" : "{count} discos", { count: option.discs })} ·
                  {option.feasible ? t("{rate} kb/s de vídeo", { rate: option.lowestVideoKbps.toLocaleString(i18n.locale) }) : t("No entra")}
                </option>
              {/each}
            </select>
          </label>
          <p class="ui-hint mt-1">{t("Reparte los episodios en orden, en discos de duración parecida. La tasa es la del disco que menos recibe; más discos, más calidad.")}</p>
        {/if}
      {/if}

      {#if mode === "iso"}
        <div class="mt-3 rounded-md border border-slate-700 p-3 text-[13px] text-slate-300">
          <span class="font-semibold text-slate-100">{t("Disco a llenar")}</span>
          {#if devices.length === 0}
            <p class="mt-1 text-[12px] leading-5">{t("No hay grabadora: el disco se llena al tamaño estándar de su tipo.")}</p>
          {:else}
            <p class="mt-1 text-[12px] leading-5">{t("Inserta en la grabadora el disco vacío que vas a usar y pulsa «Actualizar»: Kinodisc lee su tamaño real y lo llena por completo.")}</p>
            <div class="mt-2 flex items-center gap-2">
              <select
                class="ui-input ui-input-sm flex-1"
                aria-label={t("Unidad")}
                value={effectiveDevice}
                onchange={(event) => (selectedDevice = event.currentTarget.value)}
                disabled={busy}
              >
                {#each devices as device}
                  <option value={device.id}>{device.id} · {device.vendor} {device.model}</option>
                {/each}
              </select>
              <button type="button" onclick={refreshDevices} disabled={refreshing || busy} class="ui-btn ui-btn-sm">
                {refreshing ? "…" : t("Actualizar")}
              </button>
            </div>
            {#if effectiveDevice && project}
              <DriveDisc
                device={effectiveDevice}
                mediaPresent={devices.find((item) => item.id === effectiveDevice)?.mediaPresent ?? false}
                capacity={project.disc.capacity}
                refreshKey={driveRefresh}
                bind:fillBytes={driveFillBytes}
              />
            {/if}
            <p class="mt-1 text-[12px] leading-5">
              {driveFillBytes > 0
                ? t("Se llena el disco de la grabadora: {size}.", { size: formatBytes(driveFillBytes) })
                : t("Sin un disco vacío del mismo tipo en la grabadora se usa el tamaño estándar.")}
            </p>
          {/if}
        </div>
      {/if}

      <label class="mt-3 flex items-center gap-2 text-[13px] text-slate-300">
        <input type="checkbox" class="ui-check" bind:checked={ui.shutdownWhenDone} disabled={busy && !ui.shutdownWhenDone} />
        {t("Apagar la computadora al terminar")}
      </label>
      {#if ui.shutdownWhenDone}
        <!-- F-1163: say what the box does once it is on. -->
        <p class="ui-hint mt-1">{t("Si el disco sale bien, la computadora se apaga 60 s después; hasta entonces puedes cancelarlo.")}</p>
      {/if}

      {#if mode !== "existing"}
        <button
          type="button"
          class="ui-btn ui-btn-sm mt-3"
          aria-expanded={advancedOpen}
          onclick={() => (advancedOpen = !advancedOpen)}
        >
          {advancedOpen ? "▾" : "▸"} {t("Opciones avanzadas")}
        </button>
      {/if}

      {#if isAvchd && mode !== "existing"}
        <div class="mt-3 rounded-md border border-slate-700 px-3 py-2">
          <label class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
            <span class="text-[13px] text-slate-300">{t("Compresión")}</span>
            <select
              class="ui-input ui-input-sm min-w-0 max-w-full"
              value={compression}
              disabled={busy}
              onchange={(event) => setCompression(event.currentTarget.value)}
            >
              <option value="normal">{t("Normal")} · {t("recomendado")}</option>
              <option value="max">{t("Máxima: más minutos en el mismo disco con la misma calidad (tarda bastante más)")}</option>
              {#if compression === "custom"}
                <option value="custom">{t("Personalizada (opciones avanzadas)")}</option>
              {/if}
            </select>
          </label>
          <p class="ui-hint mt-1.5">{t("«Máxima» usa el ajuste más lento del codificador por CPU (x264 veryslow): en las pruebas, 4 a 7 % menos bits que el medio para la misma calidad, con 2 a 2,7 veces el tiempo. «Normal» usa la placa de vídeo si hay una, o el ajuste medio. Las dos cambian el «Codificador» de las opciones avanzadas.")}</p>
          {#if advancedOpen}
            <label class="mt-2 flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
              <span class="text-[13px] text-slate-300">{t("Codificación H.264")}</span>
              <select class="ui-input ui-input-sm min-w-0 max-w-full" bind:value={encoderChoice} disabled={busy}>
                {#each encoderOptions as option (option.value)}
                  <option value={option.value}>{option.label}</option>
                {/each}
              </select>
            </label>
            <p class="ui-hint mt-1.5">
              {t("El tamaño del disco es el mismo con cualquier opción: el plan ya reparte todo el espacio. Cambian la calidad y el tiempo.")}
              {#if cpuOnly}
                {t("Este formato (entrelazado o PsF) se codifica siempre por CPU.")}
              {/if}
            </p>
          {/if}
          <label class="mt-2 flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
            <span class="text-[13px] text-slate-300">{t("Tipo de contenido")}</span>
            <select class="ui-input ui-input-sm min-w-0 max-w-full" bind:value={contentType} disabled={busy}>
              <option value="film">{t("Película o serie filmada")}</option>
              <option value="animation">{t("Animación o anime")}</option>
              <option value="grain">{t("Vídeo casero o con mucho grano")}</option>
            </select>
          </label>
          <p class="ui-hint mt-1.5">
            {#if contentType === "animation"}
              {t("Ajusta el codificador a colores planos y líneas definidas: en animación, ~5–10 % menos bits para la misma calidad.")}
            {:else if contentType === "grain"}
              {t("Conserva el grano de la imagen en lugar de alisarlo. En las pruebas no dio un ahorro claro.")}
            {:else}
              {t("Los ajustes normales del codificador.")}
            {/if}
          </p>
          {#if advancedOpen && project?.disc.video.kind === "avchd"}
            <label class="mt-2 flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
              <span class="text-[13px] text-slate-300">{t("GOP")}</span>
              <select
                class="ui-input ui-input-sm min-w-0 max-w-full"
                value={String(project.disc.video.gopSeconds ?? 1)}
                disabled={busy}
                onchange={(event) => projectStore.setGopSeconds(Number(event.currentTarget.value))}
              >
                <option value="1">{t("1 s (norma Blu-ray)")}</option>
                <option value="2">{t("2 s: ~5 % menos bits en película, ~15 % en animación")}</option>
                <option value="3">{t("3 s: ~7 % menos bits en película, ~20 % en animación (experimental: se vio bien en una PS4)")}</option>
              </select>
            </label>
            <p class="ui-hint mt-1.5">{t("Cada cuánto va una imagen completa. Más segundos dan más calidad a bitrate bajo; adelantar salta de a esa distancia.")}</p>
          {/if}
        </div>
      {/if}

      {#if advancedOpen && !isAvchd && mode !== "existing" && project?.disc.video.kind === "dvd"}
        <div class="mt-3 rounded-md border border-slate-700 px-3 py-2">
          <label class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
            <span class="text-[13px] text-slate-300">{t("Primera pasada completa (más lenta)")}</span>
            <input
              type="checkbox"
              class="ui-check"
              checked={project.disc.video.fullFirstPass ?? false}
              disabled={busy}
              onchange={(event) => projectStore.setFullFirstPass(event.currentTarget.checked)}
            />
          </label>
          <p class="ui-hint mt-1.5">{t("Analiza el vídeo con más detalle antes de codificarlo. Tarda bastante más y en las pruebas la calidad casi no cambió.")}</p>
        </div>
      {/if}

      {#if ntscDvd && (project?.episodes.length ?? 0) > 0 && mode !== "existing"}
        <div class="mt-3 rounded-md border border-slate-700 px-3 py-2">
          <label class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
            <span class="text-[13px] text-slate-300">{t("Imágenes por segundo")}</span>
            <select
              class="ui-input ui-input-sm min-w-0 max-w-full"
              value={filmPulldown && filmSources > 0 ? "keep" : "force"}
              disabled={busy || filmSources === 0}
              title={filmSources === 0 ? t("Ninguno es de 24 imágenes por segundo: todos se graban a 29,97.") : undefined}
              onchange={(event) => (filmPulldown = event.currentTarget.value === "keep")}
            >
              <option value="keep">{t("Mantener las del vídeo cuando el DVD lo permite")} · {t("recomendado")}</option>
              <option value="force">{t("Siempre 29,97")}</option>
            </select>
          </label>
          <p class="ui-hint mt-1.5">
            {t("Vídeos del disco: {list}.", { list: rateSummary })}
            {#if filmSources === 0}
              {t("Ninguno es de 24 imágenes por segundo: todos se graban a 29,97.")}
            {:else if filmPulldown && filmSources < (project?.episodes.length ?? 0)}
              {t("Los de 24 se guardan en 24; los demás se graban a 29,97.")}
            {/if}
          </p>
          <p class="ui-hint mt-1.5">{t("Un DVD NTSC reproduce 29,97 imágenes por segundo. Un vídeo de 24 se puede guardar con sus 24 imágenes y el reproductor repite los campos: en las pruebas, 3 a 7 % menos bits a igual calidad. Ningún reproductor se probó todavía con estos discos: si el tuyo no los reproduce bien, elige «Siempre 29,97».")}</p>
        </div>
      {/if}

      {#if mode !== "existing"}
        <div class="mt-3 rounded-md border border-slate-700 px-3 py-2">
          <label class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
            <span class="text-[13px] text-slate-300">{t("Uso del procesador")}</span>
            <select class="ui-input ui-input-sm min-w-0 max-w-full" bind:value={cpuUsage} disabled={busy}>
              <option value="background">{t("En segundo plano: la computadora sigue ágil, tarda más")}</option>
              <option value="balanced">{t("Equilibrado")} · {t("recomendado")}</option>
              <option value="full">{t("Máximo: todos los núcleos, varios episodios a la vez")}</option>
            </select>
          </label>
          <p class="ui-hint mt-1.5">
            {#if cpuUsage === "background"}
              {t("Un episodio a la vez, con la mitad de los hilos y prioridad baja: puedes seguir usando la computadora.")}
            {:else if cpuUsage === "full"}
              {t("Codifica varios episodios a la vez para ocupar todo el procesador; la computadora puede ir lenta mientras tanto.")}
            {:else}
              {project?.disc.video.kind === "avchd" && project.disc.video.resolution !== "480i" && project.disc.video.resolution !== "576i" ? t("En alta definición se codifica un episodio a la vez en este modo; varios a la vez solo en definición estándar.") : t("Codifica más de un episodio a la vez cuando un solo codificador no llena el procesador (DVD y AVCHD en definición estándar).")}
            {/if}
            {#if hardwareEncoder && cpuUsage !== "background"}
              {t("Con la GPU se codifica un episodio a la vez.")}
            {/if}
            {t("La calidad y el tamaño del disco son los mismos con cualquier opción.")}
          </p>
        </div>
      {/if}

      <div class="mt-4 grid gap-4 lg:grid-cols-[minmax(0,1fr)_320px]">
        <div class="min-w-0 space-y-3">
          {#if mode === "existing"}
            <div class="rounded-md border border-slate-700 p-3">
              <div class="flex items-center justify-between">
                <span class="ui-section-title">{t("Imagen ISO")}</span>
                <button
                  type="button"
                  onclick={chooseExistingIso}
                  disabled={busy}
                  class="ui-btn ui-btn-sm"
                >
                  {t("Elegir…")}
                </button>
              </div>
              <input
                class="ui-input mt-2 w-full font-mono"
                bind:value={existingIso}
                placeholder={t("/ruta/al/disco.iso")}
                disabled={busy}
              />
              {#if existingIso}
                <p class="mt-1 truncate text-[11px] text-slate-500">{basename(existingIso)}</p>
              {/if}
            </div>
          {:else}
            <div class="rounded-md border border-slate-700 p-3">
              <div class="flex items-center justify-between">
                <span class="ui-section-title">{t("Carpeta de salida")}</span>
                <button
                  type="button"
                  onclick={chooseOutput}
                  disabled={busy}
                  class="ui-btn ui-btn-sm"
                >
                  {t("Elegir…")}
                </button>
              </div>
              <input
                class="ui-input mt-2 w-full font-mono"
                bind:value={outputDir}
                disabled={busy}
                aria-label={t("Carpeta de salida")}
              />
              <p class="mt-1 text-[11px] text-slate-500">
                {!defaultsReady
                  ? t("Preparando carpeta predeterminada…")
                  : mode === "folder"
                    ? t("La carpeta del disco se creará aquí con el nombre del proyecto.")
                    : discSplit !== "single" && mode === "iso"
                      ? t("Los ISO se escribirán aquí con el nombre del proyecto y el número de disco.")
                      : t("El ISO se escribirá aquí con el nombre del proyecto.")}
              </p>
            </div>
          {/if}

          <div class="rounded-md border border-slate-700 p-3" bind:this={progressCard}>
            <div class="flex items-center justify-between">
              <span class="ui-section-title">
                {t("Progreso")}
              </span>
              <span class="font-mono text-[12px] text-slate-300">
                {projectStore.burning
                  ? formatPercent(burnPercent)
                  : formatPercent(renderPercent)}
                {#if busy && elapsedLabel}<span class="ml-1 text-slate-500">· {elapsedLabel}</span>{/if}
              </span>
            </div>
            <div class="ui-meter mt-2">
              <div
                class={`h-full rounded-full transition-all duration-300 ${
                  projectStore.renderError || projectStore.burnError
                    ? "bg-rose-500"
                    : "bg-cyan-500"
                } ${stalled ? "animate-pulse" : ""}`}
                style={`width: ${projectStore.burning ? burnPercent : renderPercent}%`}
              ></div>
            </div>
            <p class="mt-1.5 truncate text-[11px] text-slate-500">
              {#if projectStore.rendering}
                {projectStore.renderStage || t("Generando…")}
              {:else if projectStore.burning}
                {#if seriesTotal > 1}{t("Copia {index} de {count}", { index: seriesDone + 1, count: seriesTotal })} · {/if}{t("Grabando en")} {effectiveDevice || t("la unidad")} · {formatBytes(projectStore.burnProgress?.writtenBytes ?? 0)} {t("de")} {formatBytes(projectStore.burnProgress?.totalBytes ?? 0)}
              {:else if projectStore.renderSummary}
                {projectStore.renderSummary}
              {:else}
                {t("Listo para comenzar.")}
              {/if}
            </p>
            {#if projectStore.burnReport}
              <p class="mt-1 text-[11px] text-emerald-300">
                {t("Grabación completada")} · {projectStore.burnReport.backend} · {formatDecimal(projectStore.burnReport.elapsedMs / 1000, 1)} s
                {#if projectStore.burnReport.verified}· {t("verificada")}{/if}
              </p>
            {/if}
            {#if seriesTotal > 1 && !busy && !waitingIso}
              <!-- The series ended (all copies, «Detener» or an error). -->
              <p class={`mt-1 text-[11px] ${seriesDone === seriesTotal ? "text-emerald-300" : "text-amber-300"}`}>
                {t("Copias grabadas: {done} de {total}", { done: seriesDone, total: seriesTotal })}
              </p>
            {/if}
            {#each projectStore.renderUsages as usage, index}
              <p class="mt-1 text-[11px] text-slate-300">
                {#if projectStore.renderUsages.length > 1}{t("Disco {index}", { index: index + 1 })} · {/if}{#if usage.folderBytes !== undefined}{t("La carpeta ocupa {size}. En un disco serían {disc} de {capacity} ({percent}).", {
                  size: formatBytes(usage.folderBytes),
                  disc: formatBytes(usage.imageBytes),
                  capacity: formatBytes(usage.capacityBytes),
                  percent: usePercent(usage),
                })}{:else}{t("El disco ocupa {size} de {capacity} ({percent}).", {
                  size: formatBytes(usage.imageBytes),
                  capacity: formatBytes(usage.capacityBytes),
                  percent: usePercent(usage),
                })}{/if}
                {#if usage.imageBytes < usage.plannedBytes * 0.95}
                  <span class="text-slate-400">{t("El plan preveía hasta {planned}: el codificador no usó todo el bitrate.", { planned: formatBytes(usage.plannedBytes) })}</span>
                {/if}
              </p>
            {/each}
            {#if projectStore.renderVerification}
              <details class="mt-2 rounded-lg border border-slate-800 bg-slate-950/60 px-2 py-1.5">
                <summary class="cursor-pointer select-none text-[11px] text-slate-400">
                  {t("Verificación estructural")} · {verdictLabel(projectStore.renderVerification.verdict)}
                </summary>
                <!-- The list scrolls: keyboard users reach it with Tab (axe scrollable-region-focusable). -->
                <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
                <div class="mt-1 max-h-32 overflow-y-auto" role="region" aria-label={t("Verificación estructural")} tabindex="0">
                <ul class="space-y-0.5 font-mono text-[11px]">
                  {#each checkRows as row (row.key)}
                    <li class:text-rose-300={row.check.status === "fail"} class:text-amber-300={row.check.status === "warn"} class:text-emerald-300={row.check.status === "pass"} class:text-slate-500={row.check.status === "skipped"}>
                      <span title={row.details}>{localizeCheck(row.check)}{row.count > 1 ? ` ×${row.count}` : ""}</span>
                    </li>
                  {/each}
                </ul>
                </div>
              </details>
            {/if}
            {#if projectStore.lastIso}
              <div class="mt-2 flex items-center justify-between gap-2 rounded-lg border border-slate-800 px-2 py-1.5">
                <span class="min-w-0 font-mono text-[11px] text-slate-400" title={producedList.join(" · ") || projectStore.lastIso}>
                  {#if producedList.length > 1}
                    <!-- Every disc of a multi-disc run, not only the last one. -->
                    {#each producedList as produced (produced)}
                      <span class="block truncate">{basename(produced)}</span>
                    {/each}
                  {:else}
                    <span class="block truncate">{basename(projectStore.lastIso)}</span>
                  {/if}
                </span>
                <button
                  type="button"
                  onclick={openOutput}
                  class="ui-btn ui-btn-sm shrink-0"
                >
                  {t("Abrir carpeta")}
                </button>
              </div>
            {/if}
          </div>

          {#if projectStore.renderLogs.length > 0}
            <details class="rounded-xl border border-slate-800 p-3">
              <summary class="ui-section-title cursor-pointer select-none">
                {t("Registro")} · {projectStore.renderLogs.length} {t("líneas")}
              </summary>
              <!-- A scrolling region must take the keyboard focus (axe: scrollable-region-focusable). -->
              <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
              <div
                class="mt-2 max-h-44 overflow-y-auto rounded-lg border border-slate-800 bg-slate-950 p-2 font-mono text-[12px] leading-5 text-slate-500"
                role="region"
                aria-label={t("Registro")}
                tabindex="0"
              >
                {#each projectStore.renderLogs as line}
                  <p class="whitespace-pre-wrap">{line}</p>
                {/each}
              </div>
            </details>
          {/if}
        </div>

        <div class="space-y-3">
          {#if needsBurn}
            <div class="rounded-md border border-slate-700 p-3">
              <div class="flex items-center justify-between">
                <span class="ui-section-title">{t("Unidad")}</span>
                <button
                  type="button"
                  onclick={refreshDevices}
                  disabled={refreshing || busy}
                  class="ui-btn ui-btn-sm"
                >
                  {refreshing ? "…" : t("Actualizar")}
                </button>
              </div>
              {#if devices.length === 0}
                <p class="mt-2 rounded-md bg-amber-500/10 px-2.5 py-1.5 text-[12px] leading-5 text-amber-200">
                  {projectStore.deviceError ? t("No se pudo buscar la grabadora: {error}", { error: projectStore.deviceError }) : t("No se detectaron unidades ópticas. Puedes generar el ISO y grabarlo después.")}
                </p>
              {:else}
                <select
                  class="ui-input mt-2 w-full"
                  aria-label={t("Unidad")}
                  value={effectiveDevice}
                  onchange={(event) => (selectedDevice = event.currentTarget.value)}
                  disabled={busy}
                >
                  {#each devices as device}
                    <option value={device.id}>
                      {device.id} · {device.vendor} {device.model}
                    </option>
                  {/each}
                </select>
              {/if}
              {#if effectiveDevice && project}
                <DriveDisc
                  device={effectiveDevice}
                  mediaPresent={devices.find((item) => item.id === effectiveDevice)?.mediaPresent ?? false}
                  capacity={project.disc.capacity}
                  plannedBytes={mode === "existing" ? 0 : projectStore.planUsedBytes}
                  refreshKey={driveRefresh}
                  bind:noSpace={driveNoSpace}
                  bind:fillBytes={driveFillBytes}
                />
              {/if}
            </div>

            <div class="rounded-md border border-slate-700 p-3">
              <label class="ui-label">
                <span class="ui-section-title mb-1 block">{t("Velocidad")}</span>
                <select
                  class="ui-input w-full"
                  value={effectiveSpeed}
                  onchange={(event) => (speed = Number(event.currentTarget.value))}
                  disabled={busy}
                >
                  {#each speedOptions as option}
                    <option value={option}>
                      {option}x{isBluRay ? ` · ${formatDecimal(option * 4.495, 1)} MB/s` : ""}
                    </option>
                  {/each}
                </select>
              </label>
              <label class="ui-label mt-2">
                <span class="ui-section-title mb-1 block">{t("Copias")}</span>
                <input
                  type="number"
                  min="1"
                  max={MAX_COPIES}
                  step="1"
                  class="ui-input w-full tabular-nums"
                  value={copies}
                  onchange={(event) => {
                    copies = clampCopies(event.currentTarget.valueAsNumber);
                    event.currentTarget.value = String(copies);
                  }}
                  disabled={busy || Boolean(waitingIso)}
                />
              </label>
              <label class="mt-2 flex items-center gap-1.5 text-[11px] text-slate-400">
                <input type="checkbox" bind:checked={verify} disabled={busy} class="ui-check accent-cyan-500" />
                {t("Verificar por lectura SHA-256")}
              </label>
              <label class="mt-1 flex items-center gap-1.5 text-[11px] text-slate-400">
                <input type="checkbox" bind:checked={eject} disabled={busy} class="ui-check accent-cyan-500" />
                {t("Expulsar al terminar")}
              </label>
            </div>
          {:else}
            <div class="rounded-md border border-slate-700 p-3">
              <p class="ui-section-title">{t("Salida")}</p>
              <p class="mt-1.5 text-[12px] leading-5 text-slate-500">
                {#if mode === "folder"}
                  {t("Se creará una carpeta con VIDEO_TS (DVD) o BDMV (Blu-ray), lista para copiarla a un USB, un reproductor multimedia o Kodi.")}
                {:else if discSplit === "single" || (chosenDiscs?.discs ?? 2) === 1}
                  {t("Se creará una imagen .iso lista para grabar con cualquier herramienta del sistema.")}
                {:else}
                  {t("Se creará una imagen .iso por disco, lista para grabar con cualquier herramienta del sistema.")}
                {/if}
              </p>
            </div>
          {/if}

          <div class="rounded-md border border-slate-700 p-3">
            <p class="ui-section-title">{t("Plan")}</p>
            {#if chosenDiscs && chosenDiscs.discs > 1}
              <div class="mt-1.5 flex items-center justify-between gap-2 text-[11px]">
                <span class="text-slate-500">{t("Discos")}</span>
                <span class="text-right text-slate-300">{t("{count} discos", { count: chosenDiscs.discs })} · {t("episodios por disco: {list}", { list: chosenDiscs.episodes.join(" + ") })}</span>
              </div>
              <div class="mt-1 flex items-center justify-between gap-2 text-[11px]">
                <span class="text-slate-500">{t("Objetivo de vídeo")}</span>
                <span class={chosenDiscs.feasible ? "text-right font-mono text-slate-300" : "text-right font-mono text-rose-300"}>{chosenDiscs.feasible ? t("hasta {rate} kb/s en el disco que menos recibe", { rate: chosenDiscs.lowestVideoKbps.toLocaleString(i18n.locale) }) : t("No entra")}</span>
              </div>
            {:else if projectStore.plan}
              {#if discSplit === "fitToDisc" || discSplit === "perEpisode"}
                <p class="mt-1.5 text-[11px] leading-4 text-slate-500">{t("Esto es el proyecto en un solo disco; cada disco calcula su propio plan al producirlo.")}</p>
              {/if}
              <div class="mt-1.5 flex items-center justify-between text-[11px]">
                <span class="text-slate-500">{t("Ocupación")}</span>
                <span class={projectStore.plan.feasible ? "font-mono text-emerald-300" : "font-mono text-rose-300"}>
                  {projectStore.planIsCeiling ? t("hasta {size}", { size: formatPercent(projectStore.planPercent) }) : formatPercent(projectStore.planPercent)}
                </span>
              </div>
              <div class="mt-1 flex items-center justify-between text-[11px]">
                <span class="text-slate-500">{t("Objetivo de vídeo")}</span>
                <span class="font-mono text-slate-300">{projectStore.planVideoKbps.toLocaleString(i18n.locale)} kbps</span>
              </div>
              <div class="mt-1 flex items-center justify-between text-[11px]">
                <span class="text-slate-500">{t("Calidad")}</span>
                <span class="text-slate-300">{projectStore.qualityLabel}</span>
              </div>
            {:else}
              <p class="mt-1.5 text-[12px] leading-5 text-slate-500">
                {t("El plan se calculará automáticamente al generar el disco.")}
              </p>
            {/if}
          </div>
          {#if unreachable.length > 0}
            <div class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3" role="status">
              <p class="ui-section-title text-amber-300">{t("Revisa antes de generar")}</p>
              <ul class="mt-1.5 space-y-1 text-[12px] leading-5 text-slate-300">
                {#each unreachable as warning}
                  <li>{localizeDiagnostic(warning)}</li>
                {/each}
              </ul>
            </div>
          {/if}
        </div>
      </div>
    </div>

    {#if blocker}
      <p class="border-t border-amber-500/30 bg-amber-500/10 px-5 py-2 text-[12px] text-amber-200" role="status">
        {blocker}
      </p>
    {/if}
    {#if waitingIso && !busy}
      <!-- Between copies: the dialog is idle until the disc is swapped. -->
      <div
        class="flex flex-wrap items-center justify-between gap-2 border-t border-cyan-500/30 bg-cyan-500/10 px-5 py-2.5"
        role="status"
      >
        <p class="min-w-0 flex-1 text-[12px] leading-5 text-cyan-200">
          {t("La copia {done} de {total} está lista. Inserta otro disco virgen y pulsa «Continuar».", {
            done: seriesDone,
            total: seriesTotal,
          })}
        </p>
        <div class="flex shrink-0 items-center gap-2">
          <button type="button" onclick={stopSeries} disabled={refreshing} class="ui-btn ui-btn-sm">
            {t("Detener")}
          </button>
          <button type="button" onclick={continueSeries} disabled={refreshing} class="ui-btn ui-btn-sm ui-btn-primary">
            {t("Continuar")}
          </button>
        </div>
      </div>
    {/if}
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t border-slate-800 px-5 py-3">
      <div class="flex items-center gap-2">
        {#if busy}
          <button
            type="button"
            onclick={cancel}
            class="ui-btn ui-btn-danger"
          >
            {t("Cancelar")}
          </button>
          <span class="text-[11px] text-slate-500">
            {projectStore.rendering ? t("Generación en curso") : t("Grabación en curso")}
          </span>
        {:else}
          <button
            type="button"
            onclick={openOutput}
            class="ui-btn"
          >
            {t("Abrir carpeta")}
          </button>
        {/if}
      </div>
      <div class="flex items-center gap-2">
        <button
          type="button"
          onclick={close}
          disabled={busy}
          class="ui-btn"
        >
          {t("Cerrar")}
        </button>
        <button
          type="button"
          onclick={start}
          disabled={!canStart}
          class="ui-btn ui-btn-primary"
        >
          {startLabel}
        </button>
      </div>
    </div>
  </div>
</div>
