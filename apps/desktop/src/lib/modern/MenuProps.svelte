<!--
  The properties column of the modern menu editor, in four tabs: the chosen
  button (or text, or the menu when nothing is chosen), the background, the
  sound and intro, and the animation. What is essential is in view; the
  rest is folded, with one line that says what is inside.
-->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import {
    commands,
    type ButtonAction,
    type ButtonShapeMask,
    type ButtonStyleKind,
    type Episode_Serialize,
    type IdleAction,
    type MenuButton_Serialize,
  } from "../api/bindings";
  import { messageOf, unwrap } from "../api/client";
  import { normalizeRect } from "../editor/exportMenu";
  import { t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import ColorField from "../ui/ColorField.svelte";
  import FontPicker from "../ui/FontPicker.svelte";
  import SizeField from "../ui/SizeField.svelte";
  import { basename, formatDuration } from "../utils/format";
  import { menuView, sayBad, sayOk, type MenuTab } from "./menuView.svelte";
  import MIcon from "./MIcon.svelte";

  const project = $derived(projectStore.project);
  const menu = $derived(projectStore.activeMenu);
  const button = $derived(projectStore.selectedButton);
  const item = $derived(projectStore.selectedItem);
  const episodes = $derived(projectStore.episodes);
  const menus = $derived(project?.menus ?? []);
  const isAvchd = $derived(project?.disc.mode === "avchd");
  const isRoot = $derived(Boolean(menu && menu.id === project?.rootMenu));
  const videoAssets = $derived((project?.assets ?? []).filter((asset) => asset.kind === "video"));
  let busy = $state(false);

  const tabs: Array<{ id: MenuTab; label: string }> = [
    { id: "button", label: "Botón" },
    { id: "background", label: "Fondo" },
    { id: "sound", label: "Sonido" },
    { id: "motion", label: "Animación" },
  ];

  function tabKey(event: KeyboardEvent, index: number) {
    const delta = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (!delta) return;
    event.preventDefault();
    const next = tabs[(index + delta + tabs.length) % tabs.length];
    menuView.tab = next.id;
    (event.currentTarget as HTMLElement).parentElement?.querySelector<HTMLElement>(`[data-tab="${next.id}"]`)?.focus();
  }

  // ---- Button -------------------------------------------------------------

  const styles: Array<{ kind: ButtonStyleKind; label: string }> = [
    { kind: "thumbnailCard", label: "Miniatura" },
    { kind: "classicFrame", label: "Clásico" },
    { kind: "glassPill", label: "Cristal" },
    { kind: "playBadge", label: "Insignia Play" },
    { kind: "textOnly", label: "Solo texto" },
    { kind: "hotspot", label: "Zona activa" },
  ];
  const actionKinds: Array<{ id: ButtonAction["kind"]; label: string }> = [
    { id: "playEpisode", label: "Reproducir episodio" },
    { id: "playAll", label: "Reproducir todo" },
    { id: "gotoMenu", label: "Ir a menú" },
    { id: "jumpTitleChapter", label: "Ir a capítulo" },
    { id: "playFirstPlay", label: "Inicio" },
    { id: "setAudioTrack", label: "Pista de audio" },
    { id: "setSubtitleTrack", label: "Subtítulos" },
    { id: "resume", label: "Reanudar" },
    { id: "noop", label: "Sin acción" },
  ];

  // Fonts that stay legible on a TV; only the installed ones are offered.
  const curatedFonts = [
    "Segoe UI", "Arial", "Verdana", "Tahoma", "Trebuchet MS", "Calibri",
    "Georgia", "Times New Roman", "Impact", "Helvetica", "Roboto", "Noto Sans",
    "DejaVu Sans", "Inter",
  ];
  let systemFonts = $state<string[]>([]);
  $effect(() => {
    void commands
      .systemFonts()
      .then((fonts) => (systemFonts = fonts))
      .catch(() => (systemFonts = []));
  });
  const recommendedFonts = $derived(
    systemFonts.length === 0 ? ["system-ui"] : curatedFonts.filter((family) => systemFonts.includes(family)),
  );

  const rect = $derived(
    menu && button ? normalizeRect(button.rect, menu.canvas.width, menu.canvas.height) : { x0: 0, y0: 0, x1: 0, y1: 0 },
  );

  function commitRect(field: "x" | "y" | "w" | "h", value: number, input: HTMLInputElement) {
    if (!button || !menu) return;
    const current = normalizeRect(button.rect, menu.canvas.width, menu.canvas.height);
    const now = { x: current.x0, y: current.y0, w: current.x1 - current.x0, h: current.y1 - current.y0 };
    if (!Number.isFinite(value)) {
      input.value = String(now[field]);
      return;
    }
    const next = { ...now, [field]: value };
    if (!projectStore.updateButtonRect(button.id, next)) {
      sayBad(t("El botón se solapa con otro o no deja los 4 px de separación: muévelo o hazlo más chico."));
      input.value = String(now[field]);
    }
  }

  function setActionKind(kind: ButtonAction["kind"]) {
    if (!button) return;
    const fallback = projectStore.selectedEpisode ?? episodes[0];
    const withChapters =
      fallback && fallback.chapters.length > 0 ? fallback : episodes.find((episode) => episode.chapters.length > 0);
    if ((kind === "playEpisode" || kind === "jumpTitleChapter") && !fallback) {
      sayBad(t("Añade un episodio antes de asignar esta acción."));
      return;
    }
    if (kind === "jumpTitleChapter" && !withChapters) {
      sayBad(t("Añade un capítulo a un episodio antes de asignar esta acción."));
      return;
    }
    const targetMenu = menu?.id ?? project?.rootMenu ?? menus[0]?.id;
    if (kind === "gotoMenu" && !targetMenu) {
      sayBad(t("El proyecto no tiene ningún menú de destino."));
      return;
    }
    let action: MenuButton_Serialize["action"];
    switch (kind) {
      case "playEpisode":
        action = { kind, episode: fallback!.id };
        break;
      case "gotoMenu":
        action = { kind, menu: targetMenu! };
        break;
      case "jumpTitleChapter":
        action = { kind, episode: withChapters!.id, chapter: 0 };
        break;
      case "setAudioTrack":
      case "setSubtitleTrack":
        action = { kind, track: 0 };
        break;
      default:
        action = { kind };
    }
    projectStore.updateButtonAction(button.id, action);
  }

  function patchAction(patch: Record<string, string | number | null>) {
    if (!button) return;
    if (button.action.kind === "jumpTitleChapter" && typeof patch.episode === "string") {
      const target = episodes.find((episode) => episode.id === patch.episode);
      if (!target || target.chapters.length === 0) {
        sayBad(t("El episodio seleccionado no tiene capítulos."));
        return;
      }
    }
    projectStore.updateButtonAction(button.id, { ...button.action, ...patch } as MenuButton_Serialize["action"]);
  }

  function chaptersOf(action: ButtonAction): Episode_Serialize["chapters"] {
    if (action.kind !== "jumpTitleChapter") return [];
    return episodes.find((episode) => episode.id === action.episode)?.chapters ?? [];
  }

  function setStyle(kind: ButtonStyleKind) {
    if (!button) return;
    projectStore.updateButton(button.id, { styleKind: kind });
    // A thumbnail card without a picture takes the episode's (as the classic Styles tab).
    const episode = buttonEpisode ?? projectStore.selectedEpisode;
    if (kind === "thumbnailCard" && !button.thumbnail && episode) {
      projectStore.updateButton(button.id, {
        thumbnail: { asset: episode.video, inFrame: 0, durationFrames: 0, fps: { num: 30_000, den: 1_001 } },
      });
    }
  }

  /** The episode this button plays, for one-click thumbnails. */
  const buttonEpisode = $derived.by(() => {
    const action = button?.action;
    if (!action || (action.kind !== "playEpisode" && action.kind !== "jumpTitleChapter")) return null;
    return episodes.find((episode) => episode.id === action.episode) ?? null;
  });
  const thumbnailAsset = $derived(button?.thumbnail ? projectStore.assetFor(button.thumbnail.asset) : null);

  function actionLine(action: ButtonAction): string {
    const label = actionKinds.find((kind) => kind.id === action.kind)?.label ?? "Sin acción";
    if (action.kind === "playEpisode" || action.kind === "jumpTitleChapter") {
      const episode = episodes.find((item) => item.id === action.episode);
      return episode ? `${t(label)}: ${episode.number}` : t(label);
    }
    if (action.kind === "gotoMenu") {
      return `${t(label)}: ${menus.find((item) => item.id === action.menu)?.name ?? "—"}`;
    }
    return t(label);
  }

  const navSet = $derived(button ? Object.values(button.navOverride ?? {}).some(Boolean) : false);

  // ---- Background ---------------------------------------------------------

  const menuScaleModes: Array<{ id: "cover" | "contain" | "stretch"; label: string }> = [
    { id: "cover", label: "Rellenar" },
    { id: "contain", label: "Ajustar" },
    { id: "stretch", label: "Estirar" },
  ];
  const backgroundName = $derived.by(() => {
    const asset = menu ? projectStore.assetFor(menu.background.asset) : null;
    return asset && projectStore.backgroundPreviewUrl ? basename(asset.displayName) : null;
  });

  async function pickBackground() {
    if (!menu) return;
    const picked = await open({
      multiple: false,
      filters: [{ name: t("Imagen de fondo"), extensions: ["png", "jpg", "jpeg", "webp"] }],
    });
    if (typeof picked !== "string") return;
    busy = true;
    try {
      const assetId = await projectStore.addImageAssetFromPath(picked);
      if (!assetId) throw new Error(projectStore.error ?? t("No se pudo importar la imagen."));
      projectStore.setMenuBackground(assetId);
      sayOk(t("Fondo actualizado."));
    } catch (cause) {
      sayBad(messageOf(cause));
    } finally {
      busy = false;
    }
  }

  // ---- Sound --------------------------------------------------------------

  const idleAction = $derived<IdleAction>(
    menu?.timing.idleAction && menu.timing.idleAction !== "wait"
      ? menu.timing.idleAction
      : menu?.timing.autoPlay
        ? "playAll"
        : "wait",
  );
  const hasIntro = $derived(Boolean(project?.firstPlay));
  const introName = $derived(
    project?.firstPlay ? basename(projectStore.assetFor(project.firstPlay.asset)?.displayName ?? t("Intro")) : null,
  );
  const musicName = $derived(
    menu?.audio ? basename(projectStore.assetFor(menu.audio.asset)?.displayName ?? t("Música")) : null,
  );
  const idleSeconds = $derived(
    isAvchd
      ? Math.max(60, Math.round((menu?.timing.durationMs ?? 30_000) / 1000))
      : Math.round((menu?.timing.durationMs ?? 30_000) / 1000),
  );

  async function pickMusic() {
    if (!menu) return;
    const picked = await open({
      multiple: false,
      filters: [{ name: t("Música"), extensions: ["mp3", "wav", "flac", "ogg", "ac3"] }],
    });
    if (typeof picked !== "string") return;
    busy = true;
    try {
      const probe = await unwrap(commands.mediaProbeFile(picked));
      projectStore.setMenuAudio(projectStore.addAsset(picked, probe, "audio"));
      sayOk(t("Música del menú actualizada."));
    } catch (cause) {
      sayBad(messageOf(cause));
    } finally {
      busy = false;
    }
  }

  async function pickIntro() {
    const picked = await open({
      multiple: false,
      filters: [{ name: t("Vídeo de intro"), extensions: ["mp4", "mkv", "mov", "m4v", "avi", "mpg", "mpeg", "ts", "m2ts", "webm"] }],
    });
    if (typeof picked !== "string") return;
    busy = true;
    try {
      const probe = await unwrap(commands.mediaProbeFile(picked));
      if (!probe.video) throw new Error(t("Ese archivo no tiene vídeo."));
      projectStore.setIntro(projectStore.addAsset(picked, probe, "video"));
      sayOk(t("Intro actualizada: se reproduce al poner el disco, antes del menú."));
    } catch (cause) {
      sayBad(messageOf(cause));
    } finally {
      busy = false;
    }
  }

  function removeIntro() {
    projectStore.setIntro(null);
    if (idleAction === "intro") projectStore.setMenuIdleAction("wait");
    sayOk(t("Intro quitada."));
  }

  // ---- Animation ----------------------------------------------------------

  const motion = $derived(menu?.motionConfig ?? null);
  const transition = $derived(menu?.transition ?? null);
  const buttonMotion = $derived(button?.motionPreview ?? null);
  const shapeMasks: Array<{ id: ButtonShapeMask; label: string }> = [
    { id: "rectangle", label: "Rectángulo" },
    { id: "roundedRect", label: "Bordes redondeados" },
    { id: "circle", label: "Círculo" },
    { id: "star", label: "Estrella" },
  ];

  function setMotionNumber(key: "durationMs" | "fadeInMs" | "fadeOutMs" | "audioVolume", value: number) {
    if (!Number.isFinite(value)) return;
    projectStore.updateMenuMotion({ [key]: Math.max(0, value) });
  }

  function enableButtonMotion(target: MenuButton_Serialize, enabled: boolean) {
    projectStore.updateButtonMotion(
      target.id,
      enabled
        ? {
            sourceStartMs:
              target.motionPreview?.sourceStartMs ??
              (target.thumbnail && target.thumbnail.fps.num > 0
                ? Math.round((target.thumbnail.inFrame * 1000 * target.thumbnail.fps.den) / target.thumbnail.fps.num)
                : 0),
            loopDurationMs: target.motionPreview?.loopDurationMs ?? 10_000,
          }
        : null,
    );
  }

  function setButtonMotion(target: MenuButton_Serialize, key: "sourceStartMs" | "loopDurationMs", value: number) {
    if (!Number.isFinite(value)) return;
    projectStore.updateButtonMotion(target.id, { [key]: Math.max(0, Math.round(value)) });
  }

  function animateAll(on: boolean) {
    const changed = projectStore.setAllThumbnailMotion(on);
    if (!on) sayOk(t("Miniaturas quietas."));
    else if (changed) sayOk(t("{count} miniaturas en movimiento, en todas las páginas.", { count: changed }));
    else sayBad(t("Ninguna página tiene miniaturas: usa una plantilla con miniaturas."));
  }
</script>

<aside class="col" aria-label={t("Propiedades")}>
  <div class="tabrow">
  <div class="m-tabs" role="tablist" aria-label={t("Propiedades del menú")}>
    {#each tabs as tab, index (tab.id)}
      <button
        type="button"
        role="tab"
        id={`mt-${tab.id}`}
        data-tab={tab.id}
        aria-selected={menuView.tab === tab.id}
        aria-controls="menu-pane"
        tabindex={menuView.tab === tab.id ? 0 : -1}
        onclick={() => (menuView.tab = tab.id)}
        onkeydown={(event) => tabKey(event, index)}
      >{t(tab.label)}</button>
    {/each}
  </div>
  <button type="button" class="m-btn m-btn-flat m-btn-icon hide" onclick={() => (projectStore.rightCollapsed = true)} title={t("Ocultar propiedades")} aria-label={t("Ocultar propiedades")}>
    <MIcon name="right" size={16} />
  </button>
  </div>

  <div class="m-scroll pane" id="menu-pane" role="tabpanel" aria-labelledby={`mt-${menuView.tab}`}>
    {#if !menu}
      <p class="m-say">{t("Este disco no tiene menú (reproducción continua). Crea una pantalla de menú con «Nuevo menú».")}</p>
    {:else if menuView.tab === "button"}
      {#if item}
        <h3 class="group">{t("Texto u objeto")}</h3>
        <div class="m-rows">
          {#if item.kind === "text"}
            <div class="m-row top">
              <label for="mi-text">{t("Texto")}</label>
              <textarea id="mi-text" class="m-field" rows="2" value={item.text} oninput={(event) => projectStore.updateItem(item.id, { text: event.currentTarget.value })}></textarea>
            </div>
          {:else if item.kind === "image"}
            <div class="m-row">
              <label for="mi-op">{t("Opacidad")}</label>
              <div class="slide">
                <input id="mi-op" class="m-range" type="range" min="0.1" max="1" step="0.05" value={item.opacity ?? 1}
                  oninput={(event) => projectStore.updateItem(item.id, { opacity: Number(event.currentTarget.value) })} />
                <span>{Math.round((item.opacity ?? 1) * 100)} %</span>
              </div>
            </div>
          {/if}
        </div>
        {#if item.kind === "text"}
          <div class="pad">
            <FontPicker label={t("Tipo de letra")} value={item.fontFamily} recommended={recommendedFonts} installed={systemFonts}
              onchange={(family) => projectStore.updateItem(item.id, { fontFamily: family })} />
            <div class="two">
              <SizeField label={t("Tamaño")} value={item.fontSize ?? 32} max={160} onchange={(size) => projectStore.updateItem(item.id, { fontSize: size })} />
              <div>
                <span class="ui-label">{t("Alineación")}</span>
                <div class="m-seg" role="group" aria-label={t("Alineación")}>
                  {#each [{ id: "left", label: "Izq." }, { id: "center", label: "Centro" }, { id: "right", label: "Der." }] as align (align.id)}
                    <button type="button" aria-pressed={item.align === align.id} onclick={() => projectStore.updateItem(item.id, { align: align.id })}>{t(align.label)}</button>
                  {/each}
                </div>
              </div>
            </div>
            <ColorField label={t("Color")} value={item.color} onchange={(hex) => projectStore.updateItem(item.id, { color: hex })} />
          </div>
        {:else if item.kind === "shape"}
          <div class="pad two">
            <ColorField label={t("Relleno")} value={item.fill} onchange={(hex) => projectStore.updateItem(item.id, { fill: hex })} />
            <ColorField label={t("Borde")} value={item.stroke ?? "#000000"} onchange={(hex) => projectStore.updateItem(item.id, { stroke: hex, strokeWidth: item.strokeWidth || 2 })} />
          </div>
        {/if}
        <details class="m-acc" open>
          <summary>{t("Posición y tamaño")}<span>{Math.round(item.rect.x ?? 0)}, {Math.round(item.rect.y ?? 0)}</span></summary>
          <div class="xywh">
            {#each [["x", "X"], ["y", "Y"], ["w", "W"], ["h", "H"]] as [field, label] (field)}
              <label>
                <span>{label}</span>
                <input class="m-field m-num" type="number" value={Math.round((item.rect as Record<string, number | null>)[field] ?? 0)}
                  onchange={(event) => projectStore.updateItem(item.id, { rect: { ...item.rect, [field]: Math.max(0, Math.round(Number(event.currentTarget.value) / 2) * 2) } })} />
              </label>
            {/each}
          </div>
        </details>
        <div class="foot">
          <button type="button" class="m-btn m-btn-red" onclick={() => projectStore.deleteSelectedItem()}><MIcon name="trash" size={14} />{t("Eliminar")}</button>
        </div>
      {:else if button}
        <div class="m-rows">
          <div class="m-row">
            <label for="mb-name">{t("Etiqueta")}</label>
            <input id="mb-name" class="m-field" value={button.name} oninput={(event) => projectStore.updateButtonName(button.id, event.currentTarget.value)} />
          </div>
          <div class="m-row">
            <label for="mb-action">{t("Al pulsar")}</label>
            <select id="mb-action" class="m-field" value={button.action.kind} onchange={(event) => setActionKind(event.currentTarget.value as ButtonAction["kind"])}>
              {#each actionKinds as action (action.id)}
                <option value={action.id}>{t(action.label)}</option>
              {/each}
            </select>
          </div>
          {#if button.action.kind === "playEpisode"}
            <div class="m-row">
              <label for="mb-ep">{t("Episodio")}</label>
              <select id="mb-ep" class="m-field" value={button.action.episode} onchange={(event) => patchAction({ episode: event.currentTarget.value })}>
                {#each episodes as episode (episode.id)}
                  <option value={episode.id}>{episode.number} · {episode.title}</option>
                {/each}
              </select>
            </div>
          {:else if button.action.kind === "gotoMenu"}
            <div class="m-row">
              <label for="mb-menu">{t("Menú")}</label>
              <select id="mb-menu" class="m-field" value={button.action.menu} onchange={(event) => patchAction({ menu: event.currentTarget.value })}>
                {#each menus as target (target.id)}
                  <option value={target.id}>{target.name}</option>
                {/each}
              </select>
            </div>
          {:else if button.action.kind === "jumpTitleChapter"}
            <div class="m-row">
              <label for="mb-cep">{t("Episodio")}</label>
              <select id="mb-cep" class="m-field" value={button.action.episode} onchange={(event) => patchAction({ episode: event.currentTarget.value, chapter: 0 })}>
                {#each episodes as episode (episode.id)}
                  <option value={episode.id}>{episode.number} · {episode.title}</option>
                {/each}
              </select>
            </div>
            <div class="m-row">
              <label for="mb-ch">{t("Capítulo")}</label>
              <select id="mb-ch" class="m-field" value={button.action.chapter} onchange={(event) => patchAction({ chapter: Number(event.currentTarget.value) })}>
                {#each chaptersOf(button.action) as chapter, index (chapter.id)}
                  <option value={index}>{index + 1} · {chapter.title}</option>
                {/each}
              </select>
            </div>
          {:else if button.action.kind === "setAudioTrack"}
            <div class="m-row">
              <label for="mb-at">{t("Pista de audio")}</label>
              <input id="mb-at" class="m-field m-num" type="number" min="1" max="8" value={button.action.track + 1}
                onchange={(event) => patchAction({ track: Math.min(7, Math.max(0, Number(event.currentTarget.value) - 1)) })} />
            </div>
          {:else if button.action.kind === "setSubtitleTrack"}
            <div class="m-row">
              <label for="mb-st">{t("Subtítulos")}</label>
              <select id="mb-st" class="m-field" value={button.action.track === null ? "off" : String(button.action.track)}
                onchange={(event) => patchAction({ track: event.currentTarget.value === "off" ? null : Number(event.currentTarget.value) })}>
                <option value="off">{t("Sin subtítulos")}</option>
                {#each Array.from({ length: 8 }, (_, index) => index) as index (index)}
                  <option value={String(index)}>{t("Subtítulo {number}", { number: index + 1 })}</option>
                {/each}
              </select>
            </div>
          {:else}
            <p class="m-hint">
              {button.action.kind === "playAll"
                ? t("Reproduce todos los episodios en orden.")
                : button.action.kind === "playFirstPlay"
                  ? t("Reproduce el contenido de inicio.")
                  : button.action.kind === "resume"
                    ? t("Reanuda desde el último punto (sin estado en el simulador).")
                    : t("Este botón no ejecuta ninguna acción.")}
            </p>
          {/if}
        </div>

        <h3 class="group">{t("Estilo")}</h3>
        <div class="styles" role="group" aria-label={t("Estilo")}>
          {#each styles as style (style.kind)}
            <button type="button" class="m-tile" aria-pressed={button.styleKind === style.kind} onclick={() => setStyle(style.kind)}>{t(style.label)}</button>
          {/each}
        </div>

        <details class="m-acc">
          <summary>{t("Texto")}<span>{button.fontFamily} · {button.fontSize} px</span></summary>
          <div class="pad">
            <div class="sample" style={`background:${button.fillColor}`}>
              <span style={`font-family:"${button.fontFamily.replaceAll('"', "")}", system-ui, sans-serif; font-weight:${button.fontWeight === "bold" ? 700 : 400}; font-size:${Math.min(30, Math.max(12, button.fontSize * 0.75))}px; color:${button.textColor}; text-shadow: 0 1px 2px ${button.shadowColor}`}>
                {button.label?.text || button.name || t("Texto del botón")}
              </span>
            </div>
            <FontPicker label={t("Tipo de letra")} value={button.fontFamily} recommended={recommendedFonts} installed={systemFonts}
              onchange={(family) => projectStore.updateButton(button.id, { fontFamily: family })} />
            <div class="two">
              <SizeField label={t("Tamaño")} value={button.fontSize} onchange={(size) => projectStore.updateButton(button.id, { fontSize: size })} />
              <div>
                <span class="ui-label">{t("Peso")}</span>
                <div class="m-seg" role="group" aria-label={t("Peso")}>
                  {#each [{ id: "normal" as const, label: "Normal" }, { id: "bold" as const, label: "Negrita" }] as option (option.id)}
                    <button type="button" aria-pressed={button.fontWeight === option.id} onclick={() => projectStore.updateButton(button.id, { fontWeight: option.id })}>{t(option.label)}</button>
                  {/each}
                </div>
              </div>
            </div>
            <div class="three">
              <ColorField label={t("Texto")} value={button.textColor} onchange={(hex) => projectStore.updateButton(button.id, { textColor: hex })} />
              <ColorField label={t("Relleno")} value={button.fillColor} onchange={(hex) => projectStore.updateButton(button.id, { fillColor: hex })} />
              <ColorField label={t("Sombra")} value={button.shadowColor} onchange={(hex) => projectStore.updateButton(button.id, { shadowColor: hex })} />
            </div>
          </div>
        </details>

        <details class="m-acc">
          <summary>{t("Posición y tamaño")}<span>{rect.x0}, {rect.y0} · {rect.x1 - rect.x0}×{rect.y1 - rect.y0}</span></summary>
          <div class="xywh">
            {#each [
              { field: "x" as const, label: "X", value: rect.x0 },
              { field: "y" as const, label: "Y", value: rect.y0 },
              { field: "w" as const, label: "W", value: rect.x1 - rect.x0 },
              { field: "h" as const, label: "H", value: rect.y1 - rect.y0 },
            ] as cell (cell.field)}
              <label>
                <span>{cell.label}</span>
                <input class="m-field m-num" type="number" step="2" value={cell.value}
                  onchange={(event) => commitRect(cell.field, Number(event.currentTarget.value), event.currentTarget)} />
              </label>
            {/each}
          </div>
          <p class="m-say small">{t("Los botones no pueden solaparse y dejan 4 px entre ellos.")}</p>
        </details>

        <details class="m-acc">
          <summary>{t("Miniatura")}<span>{thumbnailAsset ? basename(thumbnailAsset.displayName) : t("ninguna")}</span></summary>
          {#if button.thumbnail}
            {#if projectStore.previewForAsset(button.thumbnail.asset)}
              <img class="thumb" src={projectStore.previewForAsset(button.thumbnail.asset)} alt="" draggable="false" />
            {/if}
            <div class="foot">
              <button type="button" class="m-btn m-btn-sm" onclick={() => projectStore.updateButton(button.id, { thumbnail: null })}>{t("Quitar miniatura")}</button>
            </div>
          {:else}
            <p class="m-say small">{t("Sin miniatura. Usa la del episodio, o «Miniatura de un botón» en el menú de un archivo de Medios.")}</p>
          {/if}
          {#if buttonEpisode}
            <div class="foot">
              <button type="button" class="m-btn m-btn-sm" onclick={() => buttonEpisode && projectStore.useEpisodeThumbnail(button.id, buttonEpisode.id)}>
                <MIcon name="film" size={14} />{t("Del episodio")}
              </button>
              <button
                type="button"
                class="m-btn m-btn-sm"
                title={t("Abre el recorte del episodio para elegir el fotograma exacto")}
                onclick={() => {
                  if (!buttonEpisode) return;
                  projectStore.selectEpisode(buttonEpisode.id);
                  projectStore.studioMode = "trim";
                }}
              ><MIcon name="image" size={14} />{t("Fotograma…")}</button>
            </div>
          {/if}
        </details>

        <details class="m-acc">
          <summary>{t("Navegación con el mando")}<span>{navSet ? t("elegida") : t("automática")}</span></summary>
          <div class="pad">
            <div class="dpad">
              {#each [
                { key: "up" as const, label: "↑", cell: "u" },
                { key: "left" as const, label: "←", cell: "l" },
                { key: "right" as const, label: "→", cell: "r" },
                { key: "down" as const, label: "↓", cell: "d" },
              ] as direction (direction.key)}
                <label class={direction.cell} title={t("Botón al pulsar {arrow}", { arrow: direction.label })}>
                  <span>{direction.label}</span>
                  <select
                    class="m-field"
                    aria-label={t("Botón al pulsar {arrow}", { arrow: direction.label })}
                    value={button.navOverride[direction.key] ?? ""}
                    onchange={(event) => projectStore.setButtonNavOverride(button.id, direction.key, event.currentTarget.value || null)}
                  >
                    <option value="">{t("Auto")}</option>
                    {#each menu.buttons.filter((other) => other.id !== button.id) as other (other.id)}
                      <option value={other.id}>{other.name}</option>
                    {/each}
                  </select>
                </label>
              {/each}
              <b class="c">{button.name}</b>
            </div>
          </div>
        </details>

        <div class="m-rows edge">
          <label class="check">
            <input type="checkbox" class="m-check" checked={button.enabled} onchange={(event) => projectStore.updateButton(button.id, { enabled: event.currentTarget.checked })} />
            {t("Activo")}
          </label>
        </div>
        <div class="foot">
          <button type="button" class="m-btn" onclick={() => projectStore.duplicateSelectedButton()}>{t("Duplicar")}</button>
          <button type="button" class="m-btn m-btn-red" onclick={() => projectStore.deleteSelectedButton()}><MIcon name="trash" size={14} />{t("Eliminar botón")}</button>
        </div>
      {:else}
        <div class="m-rows">
          <div class="m-row">
            <label for="mm-name">{t("Nombre del menú")}</label>
            <input id="mm-name" class="m-field" value={menu.name} onchange={(event) => projectStore.renameMenu(menu.id, event.currentTarget.value)} />
          </div>
        </div>
        {#if menu.buttons.length === 0}
          <p class="m-note m-note-warn">{t("Este menú no tiene botones: aplica una plantilla o añade uno.")}</p>
          <div class="foot">
            <button type="button" class="m-btn m-btn-go" onclick={() => (menuView.templatesOpen = true)}>{t("Plantillas…")}</button>
          </div>
        {:else}
          <p class="m-say">{t("Selecciona un botón en el lienzo para editar su estilo, acción y navegación.")}</p>
        {/if}
      {/if}
    {:else if menuView.tab === "background"}
      <p class="m-say">{t("El fondo del menú y los colores con que se marcan los botones.")}</p>
      <div class="m-rows">
        <div class="m-row">
          <span class="m-label">{t("Imagen")}</span>
          <div class="pick">
            <span class="file">{backgroundName ?? t("ninguna")}</span>
            <button type="button" class="m-btn m-btn-sm" onclick={pickBackground} disabled={busy}>{t("Elegir…")}</button>
          </div>
        </div>
        <div class="m-row">
          <label for="mf-video">{t("Fondo animado")}</label>
          <select
            id="mf-video"
            class="m-field"
            value={menu.background.kind === "videoLoop" ? menu.background.asset : ""}
            onchange={(event) => {
              const assetId = event.currentTarget.value || null;
              projectStore.setMenuBackgroundVideo(assetId);
              if (assetId) void projectStore.ensureVideoThumbnail(assetId);
            }}
          >
            <option value="">{t("Imagen estática")}</option>
            {#each videoAssets as asset (asset.id)}
              <option value={asset.id}>{basename(asset.displayName)}</option>
            {/each}
          </select>
        </div>
        {#if videoAssets.length === 0}
          <p class="m-hint">{t("Importa un vídeo desde la biblioteca para usarlo como fondo en bucle.")}</p>
        {:else if menu.background.kind === "videoLoop"}
          <p class="m-hint">{t("El clip se repite en bucle y se codifica en el menú HD o DVD animado.")}</p>
        {/if}
        <div class="m-row">
          <label for="mf-scale">{t("Ajuste del fondo")}</label>
          <select id="mf-scale" class="m-field" value={menu.scaleMode} onchange={(event) => projectStore.setMenuScaleMode(event.currentTarget.value as "cover" | "contain" | "stretch")}>
            {#each menuScaleModes as mode (mode.id)}
              <option value={mode.id}>{t(mode.label)}</option>
            {/each}
          </select>
        </div>
        <div class="m-row">
          <label for="mf-dim">{t("Oscurecer")}</label>
          <div class="slide">
            <input id="mf-dim" class="m-range" type="range" min="0" max="80" step="1" value={menu.dimPercent} oninput={(event) => projectStore.setMenuDim(Number(event.currentTarget.value))} />
            <span>{menu.dimPercent} %</span>
          </div>
        </div>
        <div class="m-row">
          <label for="mf-blur">{t("Desenfoque")}</label>
          <div class="slide">
            <input id="mf-blur" class="m-range" type="range" min="0" max="20" step="1" value={menu.blurPx} oninput={(event) => projectStore.setMenuBlur(Number(event.currentTarget.value))} />
            <span>{menu.blurPx} px</span>
          </div>
        </div>
      </div>
      <div class="pad">
        <ColorField label={t("Color base del lienzo")} value={projectStore.menuBackgroundColor} onchange={(hex) => (projectStore.menuBackgroundColor = hex)} />
        <div class="two">
          <ColorField label={t("Resaltado")} value={projectStore.paletteHex(1)} onchange={(hex) => projectStore.setSubpictureColor(1, hex)} />
          <ColorField label={t("Selección")} value={projectStore.paletteHex(2)} onchange={(hex) => projectStore.setSubpictureColor(2, hex)} />
        </div>
      </div>
    {:else if menuView.tab === "sound"}
      <p class="m-say">{t("Música del menú e intro, y qué pasa si nadie elige nada.")}</p>
      <h3 class="group">{t("Música del menú")}</h3>
      <div class="m-rows">
        <div class="m-row">
          <span class="m-label">{t("Archivo")}</span>
          <div class="pick">
            <span class="file">{musicName ?? t("sin música")}</span>
            <button type="button" class="m-btn m-btn-sm" onclick={pickMusic} disabled={busy}>{t("Elegir…")}</button>
            {#if menu.audio}
              <button type="button" class="m-btn m-btn-sm" onclick={() => projectStore.setMenuAudio(null)}>{t("Quitar")}</button>
            {/if}
          </div>
        </div>
        {#if menu.audio}
          <div class="m-row">
            <label for="ms-gain">{t("Ganancia")}</label>
            <div class="slide">
              <input id="ms-gain" class="m-range" type="range" min="-30" max="10" step="1" value={menu.audio.gainDb ?? 0}
                oninput={(event) => projectStore.setMenuAudioOption("gainDb", Number(event.currentTarget.value))} />
              <span>{menu.audio.gainDb ?? 0} dB</span>
            </div>
          </div>
          <div class="m-row">
            <span class="m-label"></span>
            <label class="check">
              <input type="checkbox" class="m-check" checked={menu.audio.loopAudio} onchange={(event) => projectStore.setMenuAudioOption("loopAudio", event.currentTarget.checked)} />
              {t("Repetir en bucle")}
            </label>
          </div>
        {/if}
      </div>

      {#if isRoot}
        <h3 class="group">{t("Intro")}</h3>
        <div class="m-rows">
          <div class="m-row">
            <span class="m-label">{t("Vídeo")}</span>
            <div class="pick">
              <span class="file">{introName ?? t("sin intro")}</span>
              <button type="button" class="m-btn m-btn-sm" onclick={pickIntro} disabled={busy}>{t("Elegir…")}</button>
              {#if hasIntro}
                <button type="button" class="m-btn m-btn-sm" onclick={removeIntro} disabled={busy}>{t("Quitar")}</button>
              {/if}
            </div>
          </div>
          {#if hasIntro}
            <div class="m-row">
              <span class="m-label"></span>
              <label class="check" title={t("La intro se reproduce al poner el disco, antes del menú. Sin marcar, solo la pasa el menú si nadie elige nada.")}>
                <input type="checkbox" class="m-check" checked={project?.firstPlay?.atStart ?? true} disabled={busy} onchange={(event) => projectStore.setIntroAtStart(event.currentTarget.checked)} />
                {t("Al poner el disco")}
              </label>
            </div>
          {/if}
          <div class="m-row">
            <label for="ms-idle">{t("Si nadie elige nada")}</label>
            <select id="ms-idle" class="m-field" value={idleAction} disabled={busy} onchange={(event) => projectStore.setMenuIdleAction(event.currentTarget.value as IdleAction)}>
              <option value="wait">{t("Esperar en el menú")}</option>
              <option value="playAll">{t("Reproducir todo")}</option>
              <option value="intro" disabled={!hasIntro}>{t("Pasar la intro y volver al menú")}</option>
            </select>
          </div>
          <p class="m-hint">
            {isAvchd
              ? t("Después de {seconds} s en el menú principal sin elegir nada. En AVCHD y Blu-ray cuenta desde que aparece el menú: moverse entre los botones no lo reinicia.", { seconds: idleSeconds })
              : t("Después de {seconds} s en el menú principal sin elegir nada.", { seconds: idleSeconds })}
          </p>
        </div>
      {:else}
        <p class="m-say small">{t("La intro y qué pasa si nadie elige nada se ajustan en el menú principal.")}</p>
      {/if}
    {:else}
      <p class="m-say">{t("Menú animado: cuánto dura, cómo entra y sale, y si las miniaturas se mueven.")}</p>
      <div class="m-rows">
        <div class="m-row">
          <span class="m-label">{t("Menú animado")}</span>
          {#if motion}
            <button type="button" class="m-btn m-btn-sm" onclick={() => projectStore.disableMenuMotion()}>{t("Desactivar animación")}</button>
          {:else}
            <button type="button" class="m-btn m-btn-sm m-btn-go" onclick={() => projectStore.updateMenuMotion({})}>{t("Activar menú animado")}</button>
          {/if}
        </div>
        {#if motion}
          <div class="m-row">
            <label for="ma-dur">{t("Duración")}</label>
            <div class="slide">
              <input id="ma-dur" class="m-range" type="range" min="1000" max="120000" step="500" value={motion.durationMs}
                oninput={(event) => setMotionNumber("durationMs", Number(event.currentTarget.value))} />
              <span>{formatDuration(motion.durationMs)}</span>
            </div>
          </div>
          <div class="m-row">
            <span class="m-label"></span>
            <label class="check">
              <input type="checkbox" class="m-check" checked={motion.loopEnabled} onchange={(event) => projectStore.updateMenuMotion({ loopEnabled: event.currentTarget.checked })} />
              {t("Repetir en bucle")}
            </label>
          </div>
          <div class="m-row">
            <label for="ma-in">{t("Entrada (ms)")}</label>
            <input id="ma-in" class="m-field m-num" type="number" min="0" step="50" value={motion.fadeInMs} onchange={(event) => setMotionNumber("fadeInMs", Number(event.currentTarget.value))} />
          </div>
          <div class="m-row">
            <label for="ma-out">{t("Salida (ms)")}</label>
            <input id="ma-out" class="m-field m-num" type="number" min="0" step="50" value={motion.fadeOutMs} onchange={(event) => setMotionNumber("fadeOutMs", Number(event.currentTarget.value))} />
          </div>
          <div class="m-row">
            <label for="ma-vol">{t("Volumen de música")}</label>
            <div class="slide">
              <input id="ma-vol" class="m-range" type="range" min="0" max="1" step="0.05" value={motion.audioVolume ?? 1}
                oninput={(event) => setMotionNumber("audioVolume", Number(event.currentTarget.value))} />
              <span>{Math.round((motion.audioVolume ?? 1) * 100)} %</span>
            </div>
          </div>
        {:else}
          <p class="m-hint">{t("El menú estático se muestra indefinidamente. Actívalo para definir un bucle con entrada/salida y música.")}</p>
        {/if}
      </div>

      <h3 class="group">{t("Botones de vídeo")}</h3>
      <div class="foot start">
        <button type="button" class="m-btn m-btn-sm" onclick={() => animateAll(true)} title={t("Cada miniatura de episodio, en todas las páginas, muestra 10 segundos de su episodio en bucle")}>{t("Animar todas las miniaturas")}</button>
        <button type="button" class="m-btn m-btn-sm" onclick={() => animateAll(false)}>{t("Dejarlas quietas")}</button>
      </div>
      {#if button}
        <div class="m-rows">
          <div class="m-row">
            <label for="ma-mask">{t("Máscara de forma")}</label>
            <select id="ma-mask" class="m-field" value={button.shapeMask} onchange={(event) => projectStore.updateButton(button.id, { shapeMask: event.currentTarget.value as ButtonShapeMask })}>
              {#each shapeMasks as shape (shape.id)}
                <option value={shape.id}>{t(shape.label)}</option>
              {/each}
            </select>
          </div>
          <div class="m-row">
            <span class="m-label"></span>
            <label class="check">
              <input type="checkbox" class="m-check" checked={buttonMotion !== null} onchange={(event) => enableButtonMotion(button, event.currentTarget.checked)} />
              {t("Vídeo en bucle")}
            </label>
          </div>
          {#if buttonMotion}
            <div class="m-row">
              <label for="ma-bs">{t("Inicio (ms)")}</label>
              <input id="ma-bs" class="m-field m-num" type="number" min="0" step="100" value={buttonMotion.sourceStartMs} onchange={(event) => setButtonMotion(button, "sourceStartMs", Number(event.currentTarget.value))} />
            </div>
            <div class="m-row">
              <label for="ma-bl">{t("Bucle (ms)")}</label>
              <input id="ma-bl" class="m-field m-num" type="number" min="500" step="500" value={buttonMotion.loopDurationMs} onchange={(event) => setButtonMotion(button, "loopDurationMs", Number(event.currentTarget.value))} />
            </div>
          {/if}
        </div>
      {:else}
        <p class="m-say small">{t("Selecciona un botón para darle forma o vídeo en bucle.")}</p>
      {/if}

      <details class="m-acc">
        <summary>{t("Transición de entrada")}<span>{transition ? formatDuration(transition.durationMs) : t("ninguna")}</span></summary>
        <p class="m-say small">{t("Clip pregrabado que se reproduce antes del bucle interactivo del menú raíz.")}</p>
        {#if isAvchd}
          <p class="m-note m-note-warn">{t("Solo en DVD-Video: los menús de Blu-ray y AVCHD no tienen transición de entrada.")}</p>
        {/if}
        <div class="m-rows">
          <div class="m-row">
            <label for="ma-clip">{t("Clip")}</label>
            <select id="ma-clip" class="m-field" disabled={isAvchd} value={transition?.asset ?? ""}
              onchange={(event) => projectStore.setMenuTransition(event.currentTarget.value || null, transition?.durationMs ?? 1_500)}>
              <option value="">{t("Sin transición")}</option>
              {#each videoAssets as asset (asset.id)}
                <option value={asset.id}>{basename(asset.displayName)}</option>
              {/each}
            </select>
          </div>
          {#if transition}
            <div class="m-row">
              <label for="ma-td">{t("Duración (ms)")}</label>
              <input id="ma-td" class="m-field m-num" type="number" min="100" step="100" value={transition.durationMs}
                onchange={(event) => projectStore.updateMenuTransition({ durationMs: Math.max(100, Number(event.currentTarget.value)) })} />
            </div>
            <div class="m-row">
              <label for="ma-te">{t("Curva")}</label>
              <select id="ma-te" class="m-field" value={transition.easing}
                onchange={(event) => projectStore.updateMenuTransition({ easing: event.currentTarget.value as typeof transition.easing })}>
                <option value="linear">{t("Lineal")}</option>
                <option value="easeIn">{t("Lenta al empezar")}</option>
                <option value="easeOut">{t("Lenta al terminar")}</option>
                <option value="easeInOut">{t("Lenta en los dos extremos")}</option>
              </select>
            </div>
          {/if}
        </div>
      </details>
      <p class="m-say small">{t("La duración del menú se sincroniza con el proyecto. La composición combina el fondo, la música y los fragmentos de vídeo de los botones.")}</p>
    {/if}
  </div>
</aside>

<style>
  .col {
    --m-label: 112px;
    display: flex;
    width: 320px;
    min-height: 0;
    flex: none;
    flex-direction: column;
    border-left: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .m-tabs > button[role="tab"] {
    padding: 6px 10px;
  }
  .tabrow {
    display: flex;
    flex: none;
    align-items: flex-end;
    border-bottom: 1px solid var(--m-edge);
  }
  .tabrow > .m-tabs {
    min-width: 0;
    flex: 1 1 auto;
    border-bottom: 0;
  }
  .tabrow > .hide {
    margin: 0 4px 4px 0;
  }
  .pane :global(.m-note) {
    margin: 6px 10px;
  }
  .group {
    margin: 0;
    padding: 10px 10px 2px;
    color: var(--m-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .m-row.top {
    align-items: start;
  }
  .pad {
    display: grid;
    gap: 10px;
    padding: 8px 10px 10px;
  }
  .two {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    align-items: end;
    gap: 8px;
  }
  .three {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 6px;
  }
  .slide {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 52px;
    align-items: center;
    gap: 8px;
  }
  .slide span {
    color: var(--m-text);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .styles {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 6px;
    padding: 6px 10px 10px;
  }
  .styles .m-tile {
    min-height: 34px;
    padding: 6px;
    font-size: 12px;
    text-align: center;
  }
  .sample {
    display: flex;
    height: 52px;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    padding: 0 10px;
    border: 1px solid var(--m-edge);
    border-radius: 4px;
  }
  .sample span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .xywh {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 6px;
    padding: 8px 10px 4px;
  }
  .xywh label {
    display: grid;
    gap: 2px;
    color: var(--m-muted);
    font-size: 11px;
    text-align: center;
  }
  .xywh input {
    text-align: center;
  }
  .small {
    font-size: 12px;
  }
  .thumb {
    display: block;
    width: calc(100% - 20px);
    aspect-ratio: 16 / 9;
    margin: 8px 10px 0;
    border: 1px solid var(--m-edge);
    border-radius: 3px;
    background: #000000;
    object-fit: contain;
  }
  .dpad {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    grid-template-areas: ". u ." "l c r" ". d .";
    align-items: center;
    gap: 6px;
  }
  .dpad label {
    position: relative;
  }
  .dpad label span {
    position: absolute;
    top: 50%;
    left: 6px;
    color: var(--m-muted);
    pointer-events: none;
    transform: translateY(-50%);
  }
  .dpad select {
    padding-left: 20px;
  }
  .dpad .u {
    grid-area: u;
  }
  .dpad .l {
    grid-area: l;
  }
  .dpad .r {
    grid-area: r;
  }
  .dpad .d {
    grid-area: d;
  }
  .dpad .c {
    grid-area: c;
    overflow: hidden;
    padding: 5px 4px;
    border-radius: 4px;
    background: var(--m-blue-soft);
    font-weight: 600;
    text-align: center;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .edge {
    border-top: 1px solid var(--m-line-soft);
    padding: 8px 10px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--m-text);
  }
  .pick {
    display: flex;
    min-width: 0;
    align-items: center;
    gap: 6px;
  }
  .file {
    min-width: 0;
    flex: 1 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 6px;
    padding: 6px 10px 10px;
  }
  .foot.start {
    justify-content: flex-start;
  }
</style>
