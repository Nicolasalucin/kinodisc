<!--
  "Produce disc" of the modern interface (the approved mock-up): what to make
  and where, the disc in force (read only, changed in the disc settings) and
  only the encoding of that kind of disc, and the plan, progress and log.
  The production and burning logic is the one of the classic window, copied
  unchanged so that the classic window stays as it is.
-->
<script lang="ts">
  import { formatFrameRate, isAbsolutePath, nativePath } from "../utils/format";
  import { announceFinished } from "../ui/finish";
  import { ui } from "../ui/state.svelte";
  import MIcon from "../modern/MIcon.svelte";
  import type { GlyphName } from "../modern/glyphs";
  import { aspectChoosable, CAPACITY_NAME, formatOf } from "../modern/discFormat";
  import BurnErrorBox from "../components/BurnErrorBox.svelte";
  import DriveDisc from "../components/DriveDisc.svelte";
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
    type DiscCountOption,
    type OptionComparison,
    type SampleOption,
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
  function rememberedSplit(): DiscSplit {
    try {
      const value = localStorage.getItem(splitKey);
      return value === "fitToDisc" || value === "perEpisode" || value === "even" ? value : "single";
    } catch {
      return "single";
    }
  }
  // «¿En cuántos discos?» (1.3.9): the plan with 1 to 4 discs of about the
  // same length; the one chosen is what «Producir» splits into.
  let evenDiscs = $state(2);
  let discOptions = $state<DiscCountOption[] | null>(null);
  let discOptionsError = $state<string | null>(null);
  let discOptionsToken = 0;
  $effect(() => {
    const current = projectStore.project;
    if (discSplit !== "even" || !current) return;
    const mine = ++discOptionsToken;
    const snapshot = $state.snapshot(current) as typeof current;
    discOptionsError = null;
    void unwrap(commands.planDiscCounts(snapshot, 4))
      .then((options) => {
        if (mine !== discOptionsToken) return;
        discOptions = options;
        if (!options.some((option) => option.discs === evenDiscs)) {
          evenDiscs = options.find((option) => option.feasible)?.discs ?? options[options.length - 1]?.discs ?? 1;
        }
      })
      .catch((cause) => {
        if (mine === discOptionsToken) discOptionsError = messageOf(cause);
      });
  });
  function rateWord(kbps: number): string {
    const video = projectStore.project?.disc.video;
    if (video?.kind === "avchd") {
      const [excellent, good] =
        video.resolution === "480i" || video.resolution === "576i"
          ? [3_000, 1_500]
          : video.resolution === "720p"
            ? [8_000, 4_500]
            : [15_000, 9_000];
      return kbps >= excellent ? t("Excelente") : kbps >= good ? t("Buena") : t("Básica");
    }
    return kbps >= 7_000 ? t("Excelente") : kbps >= 4_500 ? t("Buena") : t("Básica");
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
    // The window takes the focus, on its first control in view (F-1018: it
    // stayed on the button that opened it, behind the window).
    void tick().then(() => {
      const box = dialogBox;
      if (!box || box.contains(document.activeElement)) return;
      const bottom = box.getBoundingClientRect().bottom;
      const first = [
        ...box.querySelectorAll<HTMLElement>(
          'button, [href], input, select, textarea, summary, [tabindex]:not([tabindex="-1"])',
        ),
      ].find(
        (item) =>
          !item.hasAttribute("disabled") &&
          !item.classList.contains("m-x") &&
          item.getClientRects().length > 0 &&
          item.getBoundingClientRect().bottom <= bottom,
      );
      first?.focus({ preventScroll: true });
    });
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

  // ---- Modern additions (1.3.7) ------------------------------------------

  /** "Measure the saving": 10 s of the chosen episode with each encoding option. */
  let measuring = $state(false);
  let measured = $state<OptionComparison | null>(null);
  let measureError = $state<string | null>(null);
  const measureEpisode = $derived(projectStore.selectedEpisode ?? project?.episodes[0] ?? null);

  async function measureSavings() {
    const current = projectStore.project;
    const episode = measureEpisode;
    if (!current || !episode || measuring || current.disc.video.kind !== "avchd") return;
    const kbps =
      projectStore.plan?.perEpisode.find((entry) => entry.episode === episode.id)?.videoKbps ??
      projectStore.plan?.videoKbps ??
      0;
    if (!kbps) {
      measureError = t("Primero se tiene que calcular el plan del disco.");
      return;
    }
    const options: SampleOption[] = [];
    for (const item of ["film", "animation", "grain"] as ContentType[]) {
      if (item !== contentType) options.push({ kind: "content", content: item });
    }
    const using = encoderChoice === "auto" ? recommendedEncoder(current, kbps) : encoderChoice;
    for (const encoder of ["cpuFast", "cpuOnly", "cpuSlow", "cpuSlower", "cpuSlowest"] as const) {
      if (encoder !== using) options.push({ kind: "preset", encoder });
    }
    const gop = current.disc.video.gopSeconds ?? 1;
    for (const seconds of [1, 2, 3]) {
      if (seconds !== gop) options.push({ kind: "gop", seconds });
    }
    measuring = true;
    measureError = null;
    try {
      const duration = projectStore.episodeEffectiveDuration(episode);
      measured = await unwrap(
        commands.renderCompareOptions(
          current,
          episode.id,
          Math.max(0, Math.round(duration / 2 - 5_000)),
          kbps,
          encoderPreference(using),
          contentType,
          options,
        ),
      );
    } catch (cause) {
      measureError = messageOf(cause);
    } finally {
      measuring = false;
    }
  }

  function measuredLabel(option: SampleOption): string {
    switch (option.kind) {
      case "content":
        return option.content === "film"
          ? t("Película o serie filmada")
          : option.content === "animation"
            ? t("Animación o anime")
            : t("Vídeo casero o con mucho grano");
      case "preset":
        return option.encoder === "cpuFast"
          ? t("CPU rápido (x264 fast)")
          : option.encoder === "cpuOnly"
            ? t("CPU medio (x264 medium)")
            : option.encoder === "cpuSlow"
              ? t("CPU lento (x264 slow)")
              : option.encoder === "cpuSlower"
                ? t("CPU muy lento (x264 slower)")
                : t("CPU máximo (x264 veryslow)");
      case "gop":
        return t("GOP de {seconds} s", { seconds: option.seconds });
      default:
        return "";
    }
  }

  function savingText(percent: number | null): string {
    const value = Math.round(percent ?? 0);
    if (Math.abs(value) < 1) return t("sin cambio");
    if (value >= 75) return t("ahorra más de 75 %");
    if (value <= -75) return t("gasta más de 75 % más");
    return value > 0 ? t("ahorra ~{percent} %", { percent: value }) : t("gasta ~{percent} % más", { percent: -value });
  }

  /** Applies a measured option: one choice per kind. */
  function applyMeasured(option: SampleOption) {
    if (option.kind === "content") contentType = option.content;
    else if (option.kind === "preset" && typeof option.encoder === "string") encoderChoice = option.encoder as EncoderChoice;
    else if (option.kind === "gop") projectStore.setGopSeconds(option.seconds);
    measured = null;
  }

  /** Where the disc goes, in full, as the production names it. */
  const target = $derived.by(() => {
    if (!outputDir || mode === "existing") return null;
    const separator = outputDir.includes("\\") ? "\\" : "/";
    const folder = outputDir.replace(/[\\/]+$/, "");
    const name = safeFileName(project?.name ?? "", t("Disco"));
    if (mode === "folder") return `${folder}${separator}${name}`;
    if (discSplit !== "single") return `${folder}${separator}${name} - ${t("Disco {index}", { index: 1 })}.iso, …`;
    return `${folder}${separator}${name}.iso`;
  });

  // The warnings about tracks that differ between episodes name them.
  const LAYOUT_CODES = new Set(["W_AVCHD_AUDIO_LAYOUT", "W_AUDIO_LAYOUT_MISMATCH", "W_PGS_SLOT_LANGUAGES"]);
  const layoutOdd = $derived.by(() => {
    const episodes = project?.episodes ?? [];
    const warned = (projectStore.plan?.warnings ?? []).some((warning) => LAYOUT_CODES.has(warning.code));
    if (!warned || episodes.length < 2) return [];
    const sign = (episode: (typeof episodes)[number]) =>
      `${episode.audio.map((track) => `${track.format}:${track.language}`).join("|")}#${episode.subtitles.length > 0}`;
    const counts = new Map<string, number>();
    for (const episode of episodes) counts.set(sign(episode), (counts.get(sign(episode)) ?? 0) + 1);
    const common = [...counts].sort((a, b) => b[1] - a[1])[0]?.[0];
    return episodes.filter((episode) => sign(episode) !== common);
  });

  function openTracks() {
    const first = layoutOdd[0];
    close();
    if (first) projectStore.chooseEpisode(first.id);
    projectStore.studioMode = "tracks";
  }

  const modeGlyphs: Record<string, GlyphName> = { iso: "disc", folder: "folder", isoBurn: "flame", existing: "file" };

  /** Share of the disc used; «disco lleno» when it is full (owner, 2026-12-03). */
  function usePercent(usage: { imageBytes: number; capacityBytes: number }): string {
    const share = (usage.imageBytes * 100) / Math.max(1, usage.capacityBytes);
    return share >= 99.5 ? t("{percent}, disco lleno", { percent: formatPercent(share) }) : formatPercent(share);
  }
</script>

<!-- Escape belongs to a dialog opened on top (erase disc), if any. -->
<svelte:window onkeydown={(event) => { if (event.key === "Escape" && !ui.anyDialog) close(); }} />

<div class="m-veil">
  <button type="button" class="m-shade" aria-label={t("Cerrar producción")} onclick={close} tabindex="-1"></button>
  <div bind:this={dialogBox} class="m-win produce" role="dialog" aria-modal="true" aria-labelledby="produce-title">
    <div class="m-head">
      <span id="produce-title">{t("Producir disco")}</span>
      <span class="m-sub">
        {isBluRay ? "Blu-ray" : isAvchd ? "AVCHD" : "DVD-Video"} · {t((project?.episodes.length ?? 0) === 1 ? "{count} vídeo" : "{count} vídeos", { count: project?.episodes.length ?? 0 })}
      </span>
      <span class="m-grow"></span>
      <button type="button" class="m-btn m-btn-flat m-btn-icon" onclick={close} disabled={busy} aria-label={t("Cerrar")}><MIcon name="close" size={16} /></button>
    </div>

    <div class="m-scroll body">
      {#if projectStore.burnError && !localError && !projectStore.renderError}
        <div class="top-error" bind:this={errorBox}>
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
        <div class="m-note m-note-bad top-error stack" role="alert" bind:this={errorBox}>
          <span>{localError ?? projectStore.renderError ?? projectStore.burnError}</span>
          {#if projectStore.renderError}
            <small>{t("Si vuelves a generar el disco, los episodios que ya estaban codificados se reutilizan: no se empieza de cero.")}</small>
            <span><button type="button" class="m-btn m-btn-sm" onclick={openLogs}>{t("Abrir registros")}</button></span>
            {#if logsError}<small>{logsError}</small>{/if}
          {/if}
        </div>
      {/if}

      <div class="cols">
        <!-- 1: what to make and where -->
        <div class="colm">
          <section class="m-box">
            <header class="m-head">{t("Qué hacer")}</header>
            <div class="modes">
              {#each modes as item (item.id)}
                <button type="button" class="m-tile" aria-pressed={mode === item.id} disabled={busy || Boolean(waitingIso)} onclick={() => (mode = item.id)}>
                  <MIcon name={modeGlyphs[item.id]} size={18} />
                  <b>{t(item.title)}</b>
                  <small>{t(item.hint)}</small>
                </button>
              {/each}
            </div>
          </section>

          <section class="m-box">
            <header class="m-head">{mode === "existing" ? t("Imagen ISO") : t("Salida")}</header>
            <div class="m-rows">
              {#if mode === "existing"}
                <div class="m-row">
                  <label for="pr-iso">{t("Archivo")}</label>
                  <div class="pick">
                    <input id="pr-iso" class="m-field mono" bind:value={existingIso} placeholder={t("/ruta/al/disco.iso")} disabled={busy} />
                    <button type="button" class="m-btn m-btn-sm" onclick={chooseExistingIso} disabled={busy}>{t("Elegir…")}</button>
                  </div>
                </div>
              {:else}
                <div class="m-row">
                  <label for="pr-out">{t("Carpeta")}</label>
                  <div class="pick">
                    <input id="pr-out" class="m-field mono" bind:value={outputDir} disabled={busy} aria-label={t("Carpeta de salida")} />
                    <button type="button" class="m-btn m-btn-sm" onclick={chooseOutput} disabled={busy}>{t("Elegir…")}</button>
                  </div>
                </div>
                <p class="m-hint">
                  {!defaultsReady
                    ? t("Preparando carpeta predeterminada…")
                    : mode === "folder"
                      ? t("La carpeta del disco se creará aquí con el nombre del proyecto.")
                      : discSplit !== "single" && mode === "iso"
                        ? t("Los ISO se escribirán aquí con el nombre del proyecto y el número de disco.")
                        : t("El ISO se escribirá aquí con el nombre del proyecto.")}
                </p>
                {#if target}
                  <p class="m-hint mono where">{t("Se guarda en: {path}", { path: target })}</p>
                {/if}
                {#if defaultsReady && !rememberedOutput()}
                  <p class="m-hint">{t("Si no eliges otra carpeta, se guarda en tu carpeta de vídeos.")}</p>
                {/if}
                {#if mode === "iso" || mode === "folder"}
                  <div class="m-row">
                    <span class="m-label" title={t("Si no entra todo, repártelo en varios discos o crea uno por episodio")}>{t("Discos")}</span>
                    <div class="m-seg" role="group" aria-label={t("Discos")}>
                      {#each [{ id: "single" as const, label: "Uno solo" }, { id: "fitToDisc" as const, label: "Varios" }, { id: "perEpisode" as const, label: "Por episodio" }, { id: "even" as const, label: "Elegir cuántos" }] as split (split.id)}
                        <button type="button" aria-pressed={discSplit === split.id} disabled={busy} onclick={() => (discSplit = split.id)}>{t(split.label)}</button>
                      {/each}
                    </div>
                  </div>
                  {#if discSplit === "even"}
                    <div class="counts" role="radiogroup" aria-label={t("¿En cuántos discos?")}>
                      {#if discOptionsError}
                        <p class="m-note m-note-warn" role="status">{discOptionsError}</p>
                      {:else if !discOptions}
                        <p class="m-hint">{t("Calculando…")}</p>
                      {:else}
                        {#each discOptions as option (option.discs)}
                          <label class="count">
                            <input type="radio" name="even-discs" value={option.discs} checked={evenDiscs === option.discs} disabled={busy}
                              onchange={() => (evenDiscs = option.discs)} />
                            <b>{t(option.discs === 1 ? "1 disco" : "{count} discos", { count: option.discs })}</b>
                            <span>{option.feasible
                              ? t("{rate} kb/s de vídeo · {quality}", { rate: option.lowestVideoKbps.toLocaleString(i18n.locale), quality: rateWord(option.lowestVideoKbps) })
                              : t("No entra")}</span>
                            <small>{t("episodios por disco: {list}", { list: option.episodes.join(" + ") })}</small>
                          </label>
                        {/each}
                      {/if}
                    </div>
                    <p class="m-hint">{t("Reparte los episodios en orden, en discos de duración parecida. La tasa es la del disco que menos recibe; más discos, más calidad.")}</p>
                  {/if}
                {/if}
              {/if}
              <div class="m-row">
                <span class="m-label"></span>
                <label class="check">
                  <input type="checkbox" class="m-check" bind:checked={ui.shutdownWhenDone} disabled={busy && !ui.shutdownWhenDone} />
                  {t("Apagar la computadora al terminar")}
                </label>
              </div>
              {#if ui.shutdownWhenDone}
                <!-- F-1163: say what the box does once it is on. -->
                <p class="m-hint">{t("Si el disco sale bien, la computadora se apaga 60 s después; hasta entonces puedes cancelarlo.")}</p>
              {/if}
            </div>
          </section>

          {#if mode === "iso"}
            <section class="m-box">
              <header class="m-head">{t("Disco a llenar")}</header>
              <div class="m-rows">
                {#if devices.length === 0}
                  {#if projectStore.deviceError}
                    <p class="m-say small warn">{t("No se pudo buscar la grabadora: {error}", { error: projectStore.deviceError })}</p>
                  {/if}
                  <p class="m-say small">{t("No hay grabadora: el disco se llena al tamaño estándar de su tipo.")}</p>
                  <button type="button" class="m-btn m-btn-sm" onclick={refreshDevices} disabled={refreshing || busy}>{refreshing ? "…" : t("Actualizar")}</button>
                {:else}
                  <p class="m-say small">{t("Inserta en la grabadora el disco vacío que vas a usar y pulsa «Actualizar»: Kinodisc lee su tamaño real y lo llena por completo.")}</p>
                  <div class="m-row">
                    <label for="pr-fill-dev">{t("Unidad")}</label>
                    <div class="pick">
                      <select id="pr-fill-dev" class="m-field" value={effectiveDevice} onchange={(event) => (selectedDevice = event.currentTarget.value)} disabled={busy}>
                        {#each devices as device (device.id)}
                          <option value={device.id}>{device.id} · {device.vendor} {device.model}</option>
                        {/each}
                      </select>
                      <button type="button" class="m-btn m-btn-sm" onclick={refreshDevices} disabled={refreshing || busy}>{refreshing ? "…" : t("Actualizar")}</button>
                    </div>
                  </div>
                  {#if effectiveDevice && project}
                    <div class="m-row">
                      <span class="m-label">{t("Disco")}</span>
                      <DriveDisc
                        modern
                        device={effectiveDevice}
                        mediaPresent={devices.find((item) => item.id === effectiveDevice)?.mediaPresent ?? false}
                        capacity={project.disc.capacity}
                        refreshKey={driveRefresh}
                        onDiscSettings={busy ? undefined : () => ui.open("discSettings")}
                        bind:fillBytes={driveFillBytes}
                      />
                    </div>
                  {/if}
                  <p class="m-say small">
                    {driveFillBytes > 0
                      ? t("Se llena el disco de la grabadora: {size}.", { size: formatBytes(driveFillBytes) })
                      : t("Sin un disco vacío del mismo tipo en la grabadora se usa el tamaño estándar.")}
                  </p>
                {/if}
              </div>
            </section>
          {/if}

          {#if needsBurn}
            <section class="m-box">
              <header class="m-head">{t("Grabación")}</header>
              <div class="m-rows">
                <div class="m-row">
                  <label for="pr-dev">{t("Unidad")}</label>
                  <div class="pick">
                    {#if devices.length === 0}
                      <span class="warn">{projectStore.deviceError ? t("No se pudo buscar la grabadora: {error}", { error: projectStore.deviceError }) : t("No se detectaron unidades ópticas. Puedes generar el ISO y grabarlo después.")}</span>
                    {:else}
                      <select id="pr-dev" class="m-field" value={effectiveDevice} onchange={(event) => (selectedDevice = event.currentTarget.value)} disabled={busy}>
                        {#each devices as device (device.id)}
                          <option value={device.id}>{device.id} · {device.vendor} {device.model}</option>
                        {/each}
                      </select>
                    {/if}
                    <button type="button" class="m-btn m-btn-sm" onclick={refreshDevices} disabled={refreshing || busy}>{refreshing ? "…" : t("Actualizar")}</button>
                  </div>
                </div>
                {#if effectiveDevice && project}
                  <div class="m-row">
                    <span class="m-label">{t("Disco")}</span>
                    <DriveDisc
                      modern
                      device={effectiveDevice}
                      mediaPresent={devices.find((item) => item.id === effectiveDevice)?.mediaPresent ?? false}
                      capacity={project.disc.capacity}
                      plannedBytes={mode === "existing" ? 0 : projectStore.planUsedBytes}
                      refreshKey={driveRefresh}
                      onDiscSettings={busy ? undefined : () => ui.open("discSettings")}
                      bind:noSpace={driveNoSpace}
                      bind:fillBytes={driveFillBytes}
                    />
                  </div>
                {/if}
                <div class="m-row">
                  <label for="pr-speed">{t("Velocidad")}</label>
                  <select id="pr-speed" class="m-field" value={effectiveSpeed} onchange={(event) => (speed = Number(event.currentTarget.value))} disabled={busy}>
                    {#each speedOptions as option (option)}
                      <option value={option}>{option}x{isBluRay ? ` · ${formatDecimal(option * 4.495, 1)} MB/s` : ""}</option>
                    {/each}
                  </select>
                </div>
                <div class="m-row">
                  <label for="pr-copies">{t("Copias")}</label>
                  <input id="pr-copies" class="m-field m-num narrow" type="number" min="1" max={MAX_COPIES} step="1" value={copies} disabled={busy || Boolean(waitingIso)}
                    onchange={(event) => {
                      copies = clampCopies(event.currentTarget.valueAsNumber);
                      event.currentTarget.value = String(copies);
                    }} />
                </div>
                <div class="m-row">
                  <span class="m-label"></span>
                  <span class="checks">
                    <label class="check"><input type="checkbox" class="m-check" bind:checked={verify} disabled={busy} />{t("Verificar por lectura SHA-256")}</label>
                    <label class="check"><input type="checkbox" class="m-check" bind:checked={eject} disabled={busy} />{t("Expulsar al terminar")}</label>
                  </span>
                </div>
              </div>
            </section>
          {/if}
        </div>

        <!-- 2: the disc (read only) and its encoding -->
        <div class="colm">
          <section class="m-box">
            <header class="m-head">
              {t("Disco")}
              <span class="m-grow"></span>
              <button type="button" class="m-btn m-btn-sm" onclick={() => ui.open("discSettings")} disabled={busy}>{t("Ajustes del disco")}</button>
            </header>
            {#if project}
              <p class="discline">
                <b>{CAPACITY_NAME[project.disc.capacity]}</b>
                <span>{formatOf(project.disc)}</span>
                {#if aspectChoosable(project.disc)}<span>{project.disc.aspect === "sixteenNine" ? "16:9" : "4:3"}</span>{/if}
              </p>
            {/if}
          </section>

          {#if mode !== "existing"}
            <section class="m-box">
              <header class="m-head">{t("Codificación")}<span class="m-sub">{isAvchd ? "H.264" : "MPEG-2"}</span></header>
              <div class="m-rows">
                {#if isAvchd}
                  <div class="m-row">
                    <span class="m-label">{t("Compresión")}</span>
                    <div class="m-seg" role="group" aria-label={t("Compresión")}>
                      <button type="button" aria-pressed={compression === "normal"} disabled={busy} onclick={() => setCompression("normal")}>{t("Normal")}</button>
                      <button type="button" aria-pressed={compression === "max"} disabled={busy} onclick={() => setCompression("max")}>{t("Máxima")}</button>
                      {#if compression === "custom"}<button type="button" aria-pressed="true" disabled>{t("Personalizada")}</button>{/if}
                    </div>
                  </div>
                  <p class="m-hint">{t("«Máxima» usa el ajuste más lento del codificador por CPU (x264 veryslow): en las pruebas, 4 a 7 % menos bits que el medio para la misma calidad, con 2 a 2,7 veces el tiempo. «Normal» usa la placa de vídeo si hay una, o el ajuste medio. Las dos cambian el «Codificador» de las opciones avanzadas.")}</p>
                  <details class="m-acc adv" open={compression === "custom"}>
                    <summary>{t("Opciones avanzadas")}<span>{encoderOptions.find((option) => option.value === encoderChoice)?.label ?? ""}</span></summary>
                    <div class="m-row">
                      <label for="pr-enc">{t("Codificador")}</label>
                      <select id="pr-enc" class="m-field" bind:value={encoderChoice} disabled={busy}>
                        {#each encoderOptions as option (option.value)}
                          <option value={option.value}>{option.label}</option>
                        {/each}
                      </select>
                    </div>
                    <p class="m-hint">
                      {t("El tamaño del disco es el mismo con cualquier opción: el plan ya reparte todo el espacio. Cambian la calidad y el tiempo.")}
                      {#if cpuOnly}{t("Este formato (entrelazado o PsF) se codifica siempre por CPU.")}{/if}
                      {#if hardwareEncoder}{t("Aceleración: {encoder} (fallback automático a CPU)", { encoder: hardwareEncoder })}{/if}
                    </p>
                  </details>
                  <div class="m-row">
                    <span class="m-label">{t("Pasadas")}</span>
                    <span class="read">{t("Sí con CPU; una con GPU")}</span>
                  </div>
                  <div class="m-row">
                    <span class="m-label">{t("Tipo de contenido")}</span>
                    <div class="m-seg" role="group" aria-label={t("Tipo de contenido")}>
                      {#each [{ id: "film" as ContentType, label: "Película o serie" }, { id: "animation" as ContentType, label: "Animación" }, { id: "grain" as ContentType, label: "Casero o con grano" }] as item (item.id)}
                        <button type="button" aria-pressed={contentType === item.id} disabled={busy} onclick={() => (contentType = item.id)}>{t(item.label)}</button>
                      {/each}
                    </div>
                  </div>
                  <p class="m-hint">
                    {#if contentType === "animation"}
                      {t("Ajusta el codificador a colores planos y líneas definidas: en animación, ~5–10 % menos bits para la misma calidad.")}
                    {:else if contentType === "grain"}
                      {t("Conserva el grano de la imagen en lugar de alisarlo. En las pruebas no dio un ahorro claro.")}
                    {:else}
                      {t("Los ajustes normales del codificador.")}
                    {/if}
                  </p>
                  {#if project?.disc.video.kind === "avchd"}
                    <div class="m-row">
                      <label for="pr-gop">{t("GOP")}</label>
                      <select id="pr-gop" class="m-field" value={String(project.disc.video.gopSeconds ?? 1)} disabled={busy}
                        onchange={(event) => projectStore.setGopSeconds(Number(event.currentTarget.value))}>
                        <option value="1">{t("1 s (norma Blu-ray)")}</option>
                        <option value="2">{t("2 s")}</option>
                        <option value="3">{t("3 s (experimental)")}</option>
                      </select>
                    </div>
                    {#if project.disc.video.resolution !== "720p" && projectStore.plan?.warnings.some((warning) => warning.code === "I_SUGGEST_720P")}
                      <p class="m-note suggest" role="status">
                        <span>{t("Sugerencia: con tan poca tasa de vídeo, 720p se ve mejor que la resolución que elegiste (en las pruebas, a 1000 kb/s 720p sacó 0,8 y 2,8 puntos VMAF más; a 2000 kb/s ya no).")}</span>
                        <button type="button" class="m-btn m-btn-sm" disabled={busy} onclick={() => projectStore.setAvchdResolution("720p")}>{t("Cambiar a 720p (elegiste {resolution})", { resolution: project.disc.video.resolution })}</button>
                      </p>
                    {/if}
                    {#if (project.disc.video.gopSeconds ?? 1) === 1 && projectStore.plan?.warnings.some((warning) => warning.code === "I_SUGGEST_GOP_2")}
                      <p class="m-note suggest" role="status">
                        <span>{t("Sugerencia: este disco limita la calidad. Con una imagen completa cada 2 o 3 s en lugar de cada 1 s, la misma calidad necesita menos bits (en las pruebas: 2 s, ~5 % en película y ~15 % en animación; 3 s, ~7 % y ~20 %). Las dos salen de la norma Blu-ray (1 s); 3 s es experimental y se vio bien en una PS4.")}</span>
                        <button type="button" class="m-btn m-btn-sm" disabled={busy} onclick={() => projectStore.setGopSeconds(2)}>{t("Usar 2 s")}</button>
                        <button type="button" class="m-btn m-btn-sm" disabled={busy} onclick={() => projectStore.setGopSeconds(3)}>{t("Usar 3 s")}</button>
                      </p>
                    {/if}
                    {#if (project.disc.video.gopSeconds ?? 1) === 2}
                      <p class="m-hint">{t("2 s: ~5 % menos bits en película, ~15 % en animación")}</p>
                    {:else if (project.disc.video.gopSeconds ?? 1) === 3}
                      <p class="m-hint">{t("3 s: ~7 % menos bits en película, ~20 % en animación (experimental: se vio bien en una PS4)")}</p>
                    {/if}
                    <p class="m-hint">{t("Cada cuánto va una imagen completa. Más segundos dan más calidad a bitrate bajo; adelantar salta de a esa distancia.")}</p>
                  {/if}
                {:else}
                  <div class="m-row">
                    <span class="m-label">{t("Resolución")}</span>
                    <span class="read">{projectStore.plan?.profile === "halfD1" ? t("Automática: media (Half-D1)") : t("Automática: completa (D1)")}</span>
                  </div>
                  <div class="m-row">
                    <span class="m-label">{t("Pasadas")}</span>
                    <span class="read">{t("2 pasadas")}</span>
                  </div>
                  {#if project?.disc.video.kind === "dvd"}
                    <div class="m-row">
                      <span class="m-label">{t("Primera pasada")}</span>
                      <div class="m-seg" role="group" aria-label={t("Primera pasada")}>
                        <button type="button" aria-pressed={!(project.disc.video.fullFirstPass ?? false)} disabled={busy} onclick={() => projectStore.setFullFirstPass(false)}>{t("Rápida")}</button>
                        <button type="button" aria-pressed={project.disc.video.fullFirstPass ?? false} disabled={busy} onclick={() => projectStore.setFullFirstPass(true)}>{t("Completa (más lenta)")}</button>
                      </div>
                    </div>
                    <p class="m-hint">{t("Analiza el vídeo con más detalle antes de codificarlo. Tarda bastante más y en las pruebas la calidad casi no cambió.")}</p>
                  {/if}
                  {#if ntscDvd && (project?.episodes.length ?? 0) > 0}
                    <div class="m-row">
                      <span class="m-label">{t("Imágenes por segundo")}</span>
                      <div class="m-seg" role="group" aria-label={t("Imágenes por segundo")}>
                        <button type="button" aria-pressed={filmPulldown && filmSources > 0} disabled={busy || filmSources === 0} title={filmSources === 0 ? t("Ninguno es de 24 imágenes por segundo: todos se graban a 29,97.") : undefined} onclick={() => (filmPulldown = true)}>{t("Mantener las del vídeo")}</button>
                        <button type="button" aria-pressed={!(filmPulldown && filmSources > 0)} disabled={busy || filmSources === 0} title={filmSources === 0 ? t("Ninguno es de 24 imágenes por segundo: todos se graban a 29,97.") : undefined} onclick={() => (filmPulldown = false)}>{t("Siempre 29,97")}</button>
                      </div>
                    </div>
                    <p class="m-hint">
                      {t("Vídeos del disco: {list}.", { list: rateSummary })}
                      {#if filmSources === 0}
                        {t("Ninguno es de 24 imágenes por segundo: todos se graban a 29,97.")}
                      {:else if filmPulldown && filmSources < (project?.episodes.length ?? 0)}
                        {t("Los de 24 se guardan en 24; los demás se graban a 29,97.")}
                      {/if}
                    </p>
                    <p class="m-hint">{t("Un DVD NTSC reproduce 29,97 imágenes por segundo. Un vídeo de 24 se puede guardar con sus 24 imágenes y el reproductor repite los campos: en las pruebas, 3 a 7 % menos bits a igual calidad. Ningún reproductor se probó todavía con estos discos: si el tuyo no los reproduce bien, elige «Siempre 29,97».")}</p>
                  {/if}
                {/if}
                <div class="m-row">
                  <span class="m-label">{t("Uso del procesador")}</span>
                  <div class="m-seg" role="group" aria-label={t("Uso del procesador")}>
                    {#each [{ id: "background" as CpuUsage, label: "Segundo plano" }, { id: "balanced" as CpuUsage, label: "Equilibrado" }, { id: "full" as CpuUsage, label: "Máximo" }] as item (item.id)}
                      <button type="button" aria-pressed={cpuUsage === item.id} disabled={busy} onclick={() => (cpuUsage = item.id)}>{t(item.label)}</button>
                    {/each}
                  </div>
                </div>
                <p class="m-hint">
                  {#if cpuUsage === "background"}
                    {t("Un episodio a la vez, con la mitad de los hilos y prioridad baja: puedes seguir usando la computadora.")}
                  {:else if cpuUsage === "full"}
                    {t("Codifica varios episodios a la vez para ocupar todo el procesador; la computadora puede ir lenta mientras tanto.")}
                  {:else}
                    {project?.disc.video.kind === "avchd" && project.disc.video.resolution !== "480i" && project.disc.video.resolution !== "576i" ? t("En alta definición se codifica un episodio a la vez en este modo; varios a la vez solo en definición estándar.") : t("Codifica más de un episodio a la vez cuando un solo codificador no llena el procesador (DVD y AVCHD en definición estándar).")}
                  {/if}
                  {#if hardwareEncoder && cpuUsage !== "background"}{t("Con la GPU se codifica un episodio a la vez.")}{/if}
                  {t("La calidad y el tamaño del disco son los mismos con cualquier opción.")}
                </p>
              </div>

              {#if isAvchd}
                <details class="m-acc">
                  <summary>{t("Medir el ahorro en este disco")}<span>{t("10 segundos de tus vídeos")}</span></summary>
                  <p class="m-say small">
                    {measureEpisode
                      ? t("Codifica 10 segundos de «{title}» con cada opción y dice cuántos bits ahorra para la misma calidad. Tarda unos minutos.", { title: measureEpisode.title })
                      : t("Añade un vídeo para medir.")}
                  </p>
                  <div class="foot">
                    <button type="button" class="m-btn m-btn-sm" onclick={measureSavings} disabled={busy || measuring || !measureEpisode}>
                      <MIcon name="gauge" size={14} />{measuring ? t("Midiendo…") : t("Medir")}
                    </button>
                  </div>
                  {#if measureError}<p class="m-note m-note-bad" role="alert">{measureError}</p>{/if}
                  {#if measured}
                    <table class="m-tbl saving">
                      <thead><tr><th>{t("Opción")}</th><th>{t("Bits para la misma calidad")}</th><th><span class="sr">{t("Aplicar")}</span></th></tr></thead>
                      <tbody>
                        {#each measured.options as row, index (index)}
                          <tr>
                            <td>{measuredLabel(row.option)}</td>
                            <td class:good={(row.savingPercent ?? 0) >= 1} class:bad={(row.savingPercent ?? 0) <= -1}>{savingText(row.savingPercent)}</td>
                            <td><button type="button" class="m-btn m-btn-sm" onclick={() => applyMeasured(row.option)} disabled={busy}>{t("Usar")}</button></td>
                          </tr>
                        {/each}
                      </tbody>
                    </table>
                    <p class="m-say small">{t("Medido en 10 segundos de un solo vídeo: en otros vídeos el ahorro puede ser distinto.")}</p>
                  {/if}
                </details>
              {/if}
            </section>
          {/if}
        </div>

        <!-- 3: plan, progress and log -->
        <div class="colm">
          <section class="m-box">
            <header class="m-head">{t("Plan")}</header>
            {#if layoutOdd.length > 0}
              <div class="m-note m-note-warn stack first" role="status">
                <span>{t("No todos los episodios tienen las mismas pistas de audio o subtítulos; el aviso del plan dice qué hace el disco con eso. Episodios con otras pistas: {list}.", { list: layoutOdd.map((episode) => `${episode.number} «${episode.title}»`).join(", ") })}</span>
                <span><button type="button" class="m-btn m-btn-sm" onclick={openTracks} disabled={busy}>{t("Ir a «Audio y subtítulos»")}</button></span>
              </div>
            {/if}
            <div class="m-rows">
              {#if chosenDiscs && chosenDiscs.discs > 1}
                <div class="m-row"><span class="m-label">{t("Discos")}</span><span class="read">{t("{count} discos", { count: chosenDiscs.discs })} · {t("episodios por disco: {list}", { list: chosenDiscs.episodes.join(" + ") })}</span></div>
                <div class="m-row"><span class="m-label">{t("Vídeo")}</span><span class="read" class:bad={!chosenDiscs.feasible}>{chosenDiscs.feasible ? t("hasta {rate} kb/s en el disco que menos recibe", { rate: chosenDiscs.lowestVideoKbps.toLocaleString(i18n.locale) }) : t("No entra")}</span></div>
                <div class="m-row"><span class="m-label">{t("Calidad")}</span><span class="read">{chosenDiscs.feasible ? rateWord(chosenDiscs.lowestVideoKbps) : "—"}</span></div>
              {:else if projectStore.plan}
                {#if discSplit === "fitToDisc" || discSplit === "perEpisode"}
                  <p class="m-say small">{t("Esto es el proyecto en un solo disco; cada disco calcula su propio plan al producirlo.")}</p>
                {/if}
                <div class="m-row"><span class="m-label">{t("Ocupación")}</span><span class="read" class:bad={!projectStore.plan.feasible}>{projectStore.planIsCeiling ? t("hasta {size}", { size: formatPercent(projectStore.planPercent) }) : formatPercent(projectStore.planPercent)}</span></div>
                <div class="m-row" title={t("Es el promedio: cada episodio recibe su propia tasa según lo difícil que sea.")}><span class="m-label">{t("Vídeo (promedio)")}</span><span class="read">{projectStore.planVideoKbps.toLocaleString(i18n.locale)} kb/s</span></div>
                <div class="m-row"><span class="m-label">{t("Calidad")}</span><span class="read">{projectStore.qualityLabel}</span></div>
              {:else}
                <p class="m-say small">{t("El plan se calculará automáticamente al generar el disco.")}</p>
              {/if}
            </div>
            {#if unreachable.length > 0}
              <div class="m-note m-note-warn stack" role="status">
                <b>{t("Revisa antes de generar")}</b>
                {#each unreachable as warning, index (index)}<span>{localizeDiagnostic(warning)}</span>{/each}

              </div>
            {/if}
            {#if !needsBurn}
              <p class="m-say small">
                {mode === "folder"
                  ? t("Se creará una carpeta con VIDEO_TS (DVD) o BDMV (Blu-ray), lista para copiarla a un USB, un reproductor multimedia o Kodi.")
                  : discSplit === "single" || (chosenDiscs?.discs ?? 2) === 1
                    ? t("Se creará una imagen .iso lista para grabar con cualquier herramienta del sistema.")
                    : t("Se creará una imagen .iso por disco, lista para grabar con cualquier herramienta del sistema.")}
              </p>
            {/if}
          </section>

          <div class="m-box" bind:this={progressCard}>
            <div class="m-head">
              {t("Progreso")}
              <span class="m-grow"></span>
              <span class="m-sub">{projectStore.burning ? formatPercent(burnPercent) : formatPercent(renderPercent)}{#if busy && elapsedLabel} · {elapsedLabel}{/if}</span>
            </div>
            <div class="prog">
              <div class="m-prog" class:failed={Boolean(projectStore.renderError || projectStore.burnError)} class:stalled>
                <i style={`width:${projectStore.burning ? burnPercent : renderPercent}%`}></i>
              </div>
              <p class="line">
                {#if projectStore.rendering}
                  {projectStore.renderStage || t("Generando…")}
                {:else if projectStore.burning}
                  {#if seriesTotal > 1}{t("Copia {index} de {count}", { index: seriesDone + 1, count: seriesTotal })} · {/if}{t("Grabando en")} {effectiveDevice || t("la unidad")} · {formatBytes(projectStore.burnProgress?.writtenBytes ?? 0)} {t("de")} {formatBytes(projectStore.burnProgress?.totalBytes ?? 0)}
                {:else if projectStore.renderSummary}
                  {projectStore.renderSummary}
                {:else if !(localError || projectStore.renderError || projectStore.burnError)}
                  {t("Listo para comenzar.")}
                {/if}
              </p>
              {#if projectStore.burnReport}
                <p class="ok">
                  {t("Grabación completada")} · {projectStore.burnReport.backend} · {formatDecimal(projectStore.burnReport.elapsedMs / 1000, 1)} s{#if projectStore.burnReport.verified} · {t("verificada")}{/if}
                </p>
              {/if}
              {#if seriesTotal > 1 && !busy && !waitingIso}
                <p class={seriesDone === seriesTotal ? "ok" : "warn"}>{t("Copias grabadas: {done} de {total}", { done: seriesDone, total: seriesTotal })}</p>
              {/if}
              {#each projectStore.renderUsages as usage, index (index)}
                <p class="line">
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
                    {t("El plan preveía hasta {planned}: el codificador no usó todo el bitrate.", { planned: formatBytes(usage.plannedBytes) })}
                  {/if}
                </p>
              {/each}
              {#if projectStore.renderVerification}
                <details class="m-acc inner">
                  <summary>{t("Verificación estructural")}<span>{verdictLabel(projectStore.renderVerification.verdict)}</span></summary>
                  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
                  <div class="logbox" role="region" aria-label={t("Verificación estructural")} tabindex="0">
                    {#each checkRows as row (row.key)}
                      <p class:bad={row.check.status === "fail"} class:warn={row.check.status === "warn"} class:ok={row.check.status === "pass"} title={row.details}>
                        {localizeCheck(row.check)}{row.count > 1 ? ` ×${row.count}` : ""}
                      </p>
                    {/each}
                  </div>
                </details>
              {/if}
              {#if projectStore.lastIso}
                <div class="made">
                  <span class="mono" title={producedList.join(" · ") || projectStore.lastIso}>
                    {#if producedList.length > 1}
                      {#each producedList as produced (produced)}<span>{basename(produced)}</span>{/each}
                    {:else}
                      <span>{basename(projectStore.lastIso)}</span>
                    {/if}
                  </span>
                  <button type="button" class="m-btn m-btn-sm" onclick={openOutput}>{t("Abrir carpeta")}</button>
                </div>
              {/if}
            </div>
          </div>

          {#if projectStore.renderLogs.length > 0}
            <details class="m-acc m-box">
              <summary>{t("Registro")}<span>{projectStore.renderLogs.length} {t("líneas")}</span></summary>
              <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
              <div class="logbox" role="region" aria-label={t("Registro")} tabindex="0">
                {#each projectStore.renderLogs as line, index (index)}
                  <p>{line}</p>
                {/each}
              </div>
            </details>
          {/if}
        </div>
      </div>
    </div>

    {#if blocker}
      <p class="m-note m-note-warn bar" role="status">{blocker}</p>
    {/if}
    {#if waitingIso && !busy}
      <div class="m-note bar between" role="status">
        <span>{t("La copia {done} de {total} está lista. Inserta otro disco virgen y pulsa «Continuar».", { done: seriesDone, total: seriesTotal })}</span>
        <span class="btns">
          <button type="button" class="m-btn m-btn-sm" onclick={stopSeries} disabled={refreshing}>{t("Detener")}</button>
          <button type="button" class="m-btn m-btn-sm m-btn-go" onclick={continueSeries} disabled={refreshing}>{t("Continuar")}</button>
        </span>
      </div>
    {/if}
    <div class="m-foot">
      {#if busy}
        <button type="button" class="m-btn m-btn-red" onclick={cancel}>{t("Cancelar")}</button>
        <span class="m-sub">{projectStore.rendering ? t("Generación en curso") : t("Grabación en curso")}</span>
      {:else}
        <button type="button" class="m-btn" onclick={openOutput}>{t("Abrir carpeta")}</button>
      {/if}
      <span class="m-grow"></span>
      <button type="button" class="m-btn" onclick={close} disabled={busy}>{t("Cerrar")}</button>
      <button type="button" class="m-btn m-btn-go" onclick={start} disabled={!canStart}>{startLabel}</button>
    </div>
  </div>
</div>

<style>
  .counts {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 2px 0 4px calc(var(--m-label, 128px) + 10px);
  }
  .count {
    display: grid;
    grid-template-columns: 18px 76px minmax(0, 1fr);
    align-items: baseline;
    column-gap: 8px;
  }
  .count small {
    grid-column: 3;
    color: var(--m-muted);
  }
  .suggest {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .suggest span {
    flex: 1 1 auto;
  }
  .produce {
    width: min(1240px, 100%);
    max-height: calc(100vh - 32px);
  }
  .body {
    padding: 10px;
  }
  .top-error {
    margin: 0 0 10px;
  }
  .stack {
    flex-direction: column;
    gap: 4px;
  }
  .stack small {
    color: var(--m-muted);
  }
  .cols {
    display: grid;
    grid-template-columns: minmax(280px, 1fr) minmax(320px, 1.25fr) minmax(280px, 1fr);
    align-items: start;
    gap: 10px;
  }
  .colm {
    display: grid;
    min-width: 0;
    gap: 10px;
  }
  .colm :global(.m-box) {
    --m-label: 118px;
  }
  .modes {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
    padding: 8px;
  }
  .modes .m-tile {
    grid-template-columns: 22px minmax(0, 1fr);
    column-gap: 6px;
    padding: 8px;
  }
  .modes .m-tile :global(svg) {
    grid-row: span 2;
    color: var(--m-muted);
  }
  .modes .m-tile[aria-pressed="true"] :global(svg) {
    color: var(--m-blue-text);
  }
  .modes .m-tile b {
    font-size: 12px;
  }
  .modes .m-tile small {
    font-size: 11px;
    line-height: 1.35;
  }
  .pick {
    display: flex;
    min-width: 0;
    align-items: center;
    gap: 6px;
  }
  .mono {
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: 12px;
  }
  .narrow {
    width: 90px;
  }
  .where {
    overflow-wrap: anywhere;
  }
  .m-box > .first {
    margin-top: 10px;
  }
  .adv {
    margin: 0 -10px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .checks {
    display: grid;
    gap: 6px;
  }
  .warn {
    color: var(--m-amber);
    font-size: 12px;
  }
  .discline {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin: 0;
    padding: 10px;
  }
  .discline b,
  .discline span {
    padding: 3px 8px;
    border: 1px solid var(--m-line-soft);
    border-radius: 3px;
    background: var(--m-well);
  }
  .discline span {
    color: var(--m-muted);
  }
  .read {
    color: var(--m-text);
    font-variant-numeric: tabular-nums;
  }
  .read.bad,
  .bad {
    color: var(--m-danger);
  }
  .good,
  .ok {
    color: var(--m-ok);
  }
  .m-box > :global(.m-note) {
    margin: 0 10px 10px;
  }
  .small {
    font-size: 12px;
    line-height: 1.45;
  }
  .foot {
    display: flex;
    justify-content: flex-end;
    padding: 0 10px 8px;
  }
  .saving {
    margin: 0 0 4px;
  }
  .saving td {
    padding: 4px 10px;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  .prog {
    display: grid;
    gap: 6px;
    padding: 10px;
  }
  .prog p {
    margin: 0;
    font-size: 12px;
    line-height: 1.45;
  }
  .prog .line {
    color: var(--m-muted);
    overflow-wrap: anywhere;
  }
  .m-prog.failed > i {
    background: var(--m-danger);
  }
  .m-prog.stalled > i {
    opacity: 0.6;
  }
  .made {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 8px;
    border: 1px solid var(--m-line-soft);
    border-radius: 4px;
  }
  .made > span {
    display: grid;
    min-width: 0;
  }
  .made > span span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .inner {
    border: 1px solid var(--m-line-soft);
    border-radius: 4px;
  }
  .logbox {
    max-height: 170px;
    overflow-y: auto;
    margin: 0 8px 8px;
    padding: 6px 8px;
    border: 1px solid var(--m-edge);
    border-radius: 3px;
    background: var(--m-well);
    color: var(--m-muted);
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: 12px;
    line-height: 1.45;
  }
  .logbox p {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .bar {
    flex: none;
    margin: 0;
    border-radius: 0;
  }
  .between {
    align-items: center;
    justify-content: space-between;
    border-top: 1px solid var(--m-blue);
  }
  .btns {
    display: flex;
    gap: 6px;
  }
  @media (max-width: 1180px) {
    .cols {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    }
    .cols > .colm:last-child {
      grid-column: 1 / -1;
      order: -1;
    }
  }
</style>
