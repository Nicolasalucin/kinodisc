<!--
  The menu editor of the modern interface (version 2 of the mock-up): the
  menus of the disc and what can be added on the left, the canvas in the
  middle, and the properties in four tabs on the right (Button, Background,
  Sound, Animation). Everything the classic menu workspace offers is here.
-->
<script lang="ts">
  import type { Menu_Serialize } from "../api/bindings";
  import CanvasStage from "../editor/CanvasStage.svelte";
  import { t } from "../i18n/index.svelte";
  import { projectStore } from "../stores/project.svelte";
  import { confirmDelete } from "../utils/confirm";
  import MenuProps from "./MenuProps.svelte";
  import { menuView, sayBad, sayOk } from "./menuView.svelte";
  import MIcon from "./MIcon.svelte";
  import TemplateWindow from "./TemplateWindow.svelte";

  const project = $derived(projectStore.project);
  const menu = $derived(projectStore.activeMenu);
  const menus = $derived(project?.menus ?? []);
  const selected = $derived(projectStore.selectedButton);

  // A line that was said goes after a while; an error stays longer.
  $effect(() => {
    const said = menuView.said;
    if (!said) return;
    const timer = setTimeout(() => (menuView.said = null), said.bad ? 10_000 : 4_000);
    return () => clearTimeout(timer);
  });
  // «Duplicar» (button, context menu, Ctrl+D) reports a full menu through the
  // store, which shows a toast that outlives the screen: say it on this
  // screen's own line instead, like «Añadir botón» (F-1366).
  $effect(() => {
    const error = projectStore.error;
    if (error && error === t("No queda lugar para otro botón: achica o mueve los botones, o aplica una plantilla de varias páginas.")) {
      projectStore.error = null;
      sayBad(error);
    }
  });
  // A line said here belongs to this screen: leaving it drops the line (F-1280).
  $effect(() => () => {
    menuView.said = null;
  });

  // An empty menu of a project with videos opens the templates once.
  let offered = false;
  $effect(() => {
    if (offered || !menu) return;
    offered = true;
    if (menu.buttons.length === 0 && projectStore.episodes.length > 0) menuView.templatesOpen = true;
  });

  function roleName(item: Menu_Serialize): string {
    return item.role === "root"
      ? t("se abre al poner el disco")
      : item.role === "chapterSelect"
        ? t("Capítulos")
        : item.role === "episodeSelect"
          ? t("Episodios")
          : t("Submenú");
  }

  function addButton() {
    if (!projectStore.addButton("classicFrame")) {
      projectStore.error = null;
      sayBad(t("No queda lugar para otro botón: achica o mueve los botones, o aplica una plantilla de varias páginas."));
    } else {
      menuView.tab = "button";
      sayOk(t("Botón añadido."));
    }
  }

  function addText() {
    projectStore.addTextItem();
    menuView.tab = "button";
  }

  function addMenu() {
    if (projectStore.addMenu()) {
      menuView.tab = "button";
      sayOk(t("Menú añadido: tiene un botón «Volver» y el menú anterior un botón que lo abre."));
    }
  }

  async function removeMenu(item: Menu_Serialize) {
    if (!(await confirmDelete(t("¿Eliminar la pantalla de menú «{menu}»? Los botones que la abrían volverán al menú principal.", { menu: item.name })))) return;
    projectStore.removeMenu(item.id);
  }

  // A double click on a menu renames it in place, like the classic list.
  let renaming = $state<string | null>(null);

  function commitRename(id: string, value: string) {
    if (renaming !== id) return;
    renaming = null;
    if (value.trim()) projectStore.renameMenu(id, value);
  }

  function focusOnMount(node: HTMLInputElement) {
    node.focus();
    node.select();
  }

  function openIntro() {
    if (project?.rootMenu) projectStore.selectMenu(project.rootMenu);
    menuView.tab = "sound";
  }

  // Right-click menu on a canvas button.
  let context = $state<{ x: number; y: number } | null>(null);
  $effect(() => {
    if (!context) return;
    const close = () => (context = null);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") context = null;
    };
    window.addEventListener("pointerdown", close);
    window.addEventListener("blur", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", close);
      window.removeEventListener("blur", close);
      window.removeEventListener("keydown", onKey);
    };
  });
  type ContextEntry = { label: string; run: () => unknown; hint?: string } | "separator";
  const contextEntries: ContextEntry[] = [
    { label: "Duplicar", run: () => projectStore.duplicateSelectedButton(), hint: "Ctrl+D" },
    { label: "Eliminar", run: () => projectStore.deleteSelectedButton(), hint: "Supr" },
    "separator",
    { label: "Centrar horizontalmente", run: () => projectStore.arrangeButtons("centerH") },
    { label: "Centrar verticalmente", run: () => projectStore.arrangeButtons("centerV") },
    { label: "Traer al frente", run: () => projectStore.restackSelectedButton("front") },
    { label: "Enviar atrás", run: () => projectStore.restackSelectedButton("back") },
    "separator",
    { label: "Alinear todos arriba", run: () => projectStore.arrangeButtons("alignTop") },
    { label: "Alinear todos al centro", run: () => projectStore.arrangeButtons("alignMiddle") },
    { label: "Distribuir en horizontal", run: () => projectStore.arrangeButtons("distributeH") },
    { label: "Distribuir en vertical", run: () => projectStore.arrangeButtons("distributeV") },
  ];

  const previewStates = [
    { id: "normal" as const, label: "Normal" },
    { id: "highlight" as const, label: "Resaltado" },
    { id: "select" as const, label: "Selección" },
  ];

  /**
   * Keyboard editing of the canvas: arrows move the selected button or item
   * (Shift = 4× faster), [ and ] select the previous/next button, Delete
   * removes it and Escape deselects. Ignored while typing or in a window.
   */
  function onCanvasKey(event: KeyboardEvent) {
    if (!menu) return;
    // With the right-click menu open, Escape only closes it (QA ui-137h:
    // it also cleared the selection) and no other key edits the canvas.
    if (context) {
      if (event.key === "Escape") {
        context = null;
        event.preventDefault();
      }
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const target = event.target instanceof Element ? event.target : null;
    if (target?.closest("input, textarea, select, [contenteditable='true']")) return;
    if (document.querySelector("[role=dialog][aria-modal=true]")) return;
    const buttons = menu.buttons;
    if (event.key === "[" || event.key === "]") {
      if (buttons.length === 0) return;
      const current = buttons.findIndex((button) => button.id === projectStore.selectedButtonId);
      const next = (current + (event.key === "]" ? 1 : -1) + buttons.length) % buttons.length;
      projectStore.selectedButtonId = buttons[current < 0 ? 0 : next].id;
      projectStore.selectedItemId = null;
      event.preventDefault();
      return;
    }
    const step = Math.max(2, menu.canvas.gridPx || 8) * (event.shiftKey ? 4 : 1);
    const moves: Record<string, [number, number]> = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step],
    };
    const item = projectStore.selectedItem;
    if (item) {
      if (event.key === "Escape") projectStore.selectItem(null);
      else if (event.key === "Delete") projectStore.deleteSelectedItem();
      else {
        const move = moves[event.key];
        if (!move) return;
        projectStore.updateItem(item.id, {
          rect: { ...item.rect, x: Math.max(0, (item.rect.x ?? 0) + move[0]), y: Math.max(0, (item.rect.y ?? 0) + move[1]) },
        });
      }
      event.preventDefault();
      return;
    }
    if (!selected) return;
    if (event.key === "Escape") {
      projectStore.selectedButtonId = null;
      event.preventDefault();
      return;
    }
    if (event.key === "Delete") {
      projectStore.deleteSelectedButton();
      event.preventDefault();
      return;
    }
    const move = moves[event.key];
    if (!move) return;
    event.preventDefault();
    const rect = selected.rect;
    const accepted = projectStore.updateButtonRect(selected.id, {
      x: (rect.x ?? 0) + move[0],
      y: (rect.y ?? 0) + move[1],
      w: rect.w ?? 0,
      h: rect.h ?? 0,
    });
    if (!accepted) sayBad(t("El botón se solapa con otro o no deja los 4 px de separación: muévelo o hazlo más chico."));
  }

  function itemName(item: { kind: string; text?: string }): string {
    if (item.kind === "text") return item.text?.trim() || t("Texto");
    return item.kind === "image" ? t("Imagen") : t("Forma");
  }
</script>

<svelte:window onkeydown={onCanvasKey} />

<div class="screen">
  {#if projectStore.leftCollapsed}
    <button type="button" class="rail" onclick={() => (projectStore.leftCollapsed = false)} title={t("Mostrar menús")}>
      <MIcon name="right" size={14} /><span>{t("Menús")}</span>
    </button>
  {:else}
  <aside class="col left" aria-label={t("Menús")}>
    <header class="m-head">
      <span>{t("Menús")}</span>
      <span class="m-sub">{menus.length}</span>
      <span class="m-grow"></span>
      <button type="button" class="m-btn m-btn-flat m-btn-icon" onclick={() => (projectStore.leftCollapsed = true)} title={t("Ocultar menús")} aria-label={t("Ocultar menús")}>
        <MIcon name="left" size={16} />
      </button>
    </header>
    <div class="m-scroll">
      <ul class="menus">
        {#if project?.firstPlay}
          <li>
            <button type="button" class="row" onclick={openIntro} title={t("La intro se reproduce al poner el disco, antes del menú.")}>
              <MIcon name="play" size={14} />
              <span class="name">{t("Inicio")}</span>
              <span class="m-chip">{t("Intro")}</span>
            </button>
          </li>
        {/if}
        {#each menus as item (item.id)}
          <li class:on={item.id === menu?.id}>
            {#if renaming === item.id}
              <input
                class="m-field rename"
                value={item.name}
                aria-label={t("Nombre del menú")}
                use:focusOnMount
                onkeydown={(event) => {
                  if (event.key === "Enter") commitRename(item.id, event.currentTarget.value);
                  else if (event.key === "Escape") {
                    event.stopPropagation();
                    renaming = null;
                  }
                }}
                onblur={(event) => commitRename(item.id, event.currentTarget.value)}
              />
            {:else}
              <button
                type="button"
                class="row"
                aria-current={item.id === menu?.id ? "true" : undefined}
                title={t("{menu} · doble clic para renombrar", { menu: item.name })}
                onclick={() => projectStore.selectMenu(item.id)}
                ondblclick={() => (renaming = item.id)}
              >
                <MIcon name="grid" size={14} />
                <span class="name">{item.name}</span>
                <span class="sub">{t(item.buttons.length === 1 ? "{count} botón" : "{count} botones", { count: item.buttons.length })} · {roleName(item)}</span>
              </button>
            {/if}
            {#if item.id !== project?.rootMenu}
              <button
                type="button"
                class="m-x drop"
                onclick={() => removeMenu(item)}
                title={t("Eliminar pantalla de menú")}
                aria-label={t("Eliminar «{name}»", { name: item.name })}
              ><MIcon name="close" size={12} /></button>
            {/if}
          </li>
        {/each}
      </ul>

      <div class="adds">
        <button type="button" class="m-btn m-btn-go" onclick={addButton} disabled={!menu}>
          <MIcon name="plus" size={14} />{t("Añadir botón")}
        </button>
        <button type="button" class="m-btn" onclick={addText} disabled={!menu} title={t("Añadir un título o texto al menú")}>
          <MIcon name="type" size={14} />{t("Añadir texto")}
        </button>
        <button type="button" class="m-btn" onclick={() => (menuView.templatesOpen = true)} disabled={!project}>
          <MIcon name="grid" size={14} />{t("Plantillas…")}
        </button>
        <button type="button" class="m-btn" onclick={addMenu} disabled={!project} title={t("Añadir otra pantalla de menú (submenú) enlazada desde la actual")}>
          <MIcon name="plus" size={14} />{t("Nuevo menú")}
        </button>
      </div>

      {#if menu && (menu.buttons.length > 0 || menu.items.length > 0)}
        <h2 class="group">{t("En este menú")}</h2>
        <ul class="layers">
          {#each menu.buttons as button (button.id)}
            <li>
              <button
                type="button"
                class="row"
                aria-current={button.id === projectStore.selectedButtonId && !projectStore.selectedItemId ? "true" : undefined}
                onclick={() => {
                  projectStore.selectedButtonId = button.id;
                  projectStore.selectedItemId = null;
                  menuView.tab = "button";
                }}
              >
                <MIcon name="button" size={14} />
                <span class="name" class:off={!button.enabled}>{button.name}</span>
              </button>
            </li>
          {/each}
          {#each menu.items as item (item.id)}
            <li>
              <button
                type="button"
                class="row"
                aria-current={item.id === projectStore.selectedItemId ? "true" : undefined}
                onclick={() => {
                  projectStore.selectItem(item.id);
                  menuView.tab = "button";
                }}
              >
                <MIcon name={item.kind === "text" ? "type" : "image"} size={14} />
                <span class="name">{itemName(item)}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </aside>
  {/if}

  <section class="center">
    <div class="bar">
      <b class="title">{menu?.name ?? "—"}</b>
      {#if menu}
        <span class="m-chip">{menu.canvas.width}×{menu.canvas.height}</span>
      {/if}
      <span class="m-grow"></span>
      {#if menu}
        <div class="m-seg" role="group" aria-label={t("Estado de los botones")}>
          {#each previewStates as state (state.id)}
            <button type="button" aria-pressed={projectStore.previewState === state.id} onclick={() => (projectStore.previewState = state.id)}>
              {t(state.label)}
            </button>
          {/each}
        </div>
        <button
          type="button"
          class="m-btn m-btn-sm"
          aria-pressed={projectStore.showSafeAreas}
          class:on={projectStore.showSafeAreas}
          onclick={() => (projectStore.showSafeAreas = !projectStore.showSafeAreas)}
          title={t("Área segura de TV")}
        >{t("Área segura")}</button>
        <button
          type="button"
          class="m-btn m-btn-sm"
          aria-pressed={projectStore.showNavigation}
          class:on={projectStore.showNavigation}
          onclick={() => (projectStore.showNavigation = !projectStore.showNavigation)}
          title={t("Guías de navegación del mando")}
        >{t("Mando")}</button>
      {/if}
    </div>

    {#if menuView.said}
      <p class={`m-note ${menuView.said.bad ? "m-note-bad" : "m-note-ok"} said`} role={menuView.said.bad ? "alert" : "status"}>
        <span>{menuView.said.bad ?? menuView.said.ok}</span>
        <button type="button" class="m-x" onclick={() => (menuView.said = null)} aria-label={t("Cerrar")}><MIcon name="close" size={12} /></button>
      </p>
    {/if}

    <div class="canvas">
      {#if menu}
        <CanvasStage
          {menu}
          backgroundColor={projectStore.menuBackgroundColor}
          backgroundUrl={projectStore.backgroundPreviewUrl}
          thumbnails={projectStore.thumbnailPreviewUrls}
          selectedButtonId={projectStore.selectedButtonId}
          focusButtonId={projectStore.selectedButtonId}
          previewState={projectStore.previewState}
          showSafeAreas={projectStore.showSafeAreas}
          showNavigation={projectStore.showNavigation}
          onSelect={(id) => {
            projectStore.selectedButtonId = id;
            projectStore.selectedItemId = null;
            if (id) menuView.tab = "button";
          }}
          onContextMenu={(_, x, y) => {
            context = { x: Math.min(x, window.innerWidth - 260), y: Math.min(y, window.innerHeight - 380) };
          }}
          selectedItemId={projectStore.selectedItemId}
          onSelectItem={(id) => {
            projectStore.selectItem(id);
            if (id) menuView.tab = "button";
          }}
          onMoveItem={(id, rect) => projectStore.updateItem(id, { rect })}
          onChange={(id, rect) => {
            const accepted = projectStore.updateButtonRect(id, rect);
            if (!accepted) sayBad(t("El botón se solapa con otro o no deja los 4 px de separación: muévelo o hazlo más chico."));
            return accepted;
          }}
        />
      {:else}
        <div class="empty">
          <MIcon name="grid" size={28} />
          <b>{t("No hay un menú activo")}</b>
          <span>{t("Este disco no tiene menú (reproducción continua). Crea una pantalla de menú con «Nuevo menú».")}</span>
        </div>
      {/if}
    </div>

    {#if menu}
      <footer class="status">
        {#if selected}
          <span class="pick">{selected.name}</span>
        {:else}
          <span>{t(menu.buttons.length === 1 ? "{count} botón" : "{count} botones", { count: menu.buttons.length })} · {t(menu.audio ? "música activa" : "sin música")}</span>
        {/if}
        <span class="m-grow"></span>
        <span class="keys" title={t("Teclado: flechas mueven (Mayús = más rápido) · [ ] cambian de botón · Supr borra · Esc deselecciona.")}>
          {t("Flechas mueven · [ ] cambian de botón · Supr borra · Ctrl+D duplica")}
        </span>
      </footer>
    {/if}
  </section>

  {#if projectStore.rightCollapsed}
    <button type="button" class="rail right" onclick={() => (projectStore.rightCollapsed = false)} title={t("Mostrar propiedades")}>
      <span class="flip"><MIcon name="right" size={14} /></span><span>{t("Propiedades")}</span>
    </button>
  {:else}
    <MenuProps />
  {/if}
</div>

{#if context}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="context"
    style={`left:${context.x}px; top:${context.y}px`}
    role="menu"
    tabindex="-1"
    onpointerdown={(event) => event.stopPropagation()}
    oncontextmenu={(event) => event.preventDefault()}
  >
    {#each contextEntries as entry, index (index)}
      {#if entry === "separator"}
        <hr />
      {:else}
        <button
          type="button"
          role="menuitem"
          onclick={() => {
            context = null;
            void entry.run();
          }}
        >
          <span>{t(entry.label)}</span>
          {#if entry.hint}<small>{t(entry.hint)}</small>{/if}
        </button>
      {/if}
    {/each}
  </div>
{/if}

{#if menuView.templatesOpen}
  <TemplateWindow onclose={() => (menuView.templatesOpen = false)} />
{/if}

<style>
  .screen {
    display: flex;
    min-width: 0;
    min-height: 0;
    flex: 1 1 0;
  }
  .col {
    display: flex;
    min-height: 0;
    flex: none;
    flex-direction: column;
    background: var(--m-panel);
  }
  .left {
    width: 220px;
    border-right: 1px solid var(--m-edge);
  }
  .menus,
  .layers {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 6px;
    list-style: none;
  }
  .menus li,
  .layers li {
    position: relative;
  }
  .row {
    display: grid;
    width: 100%;
    min-height: 30px;
    grid-template-columns: 16px minmax(0, 1fr);
    align-items: center;
    column-gap: 8px;
    padding: 4px 8px;
    border: 1px solid transparent;
    border-radius: 4px;
    color: var(--m-text);
    text-align: left;
  }
  .menus .row {
    padding-right: 28px;
  }
  .row:hover {
    background: var(--m-well);
  }
  .row[aria-current="true"] {
    border-color: var(--m-blue);
    background: var(--m-blue-soft);
  }
  .row :global(svg) {
    color: var(--m-muted);
  }
  .row .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row .name.off {
    color: var(--m-muted);
    text-decoration: line-through;
  }
  .row .sub {
    grid-column: 2;
    color: var(--m-muted);
    font-size: 11px;
  }
  .row[aria-current="true"] .sub {
    color: var(--m-on-soft);
  }
  .row .m-chip {
    grid-column: 2;
    justify-self: start;
  }
  .drop {
    position: absolute;
    top: 6px;
    right: 4px;
  }
  .rename {
    margin: 2px 0;
  }
  .rail {
    display: flex;
    width: 30px;
    flex: none;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    border-right: 1px solid var(--m-edge);
    background: var(--m-panel);
    color: var(--m-muted);
  }
  .rail.right {
    border-right: 0;
    border-left: 1px solid var(--m-edge);
  }
  .rail:hover {
    color: var(--m-text);
  }
  .rail span:not(.flip) {
    font-size: 12px;
    writing-mode: vertical-rl;
  }
  .flip {
    transform: rotate(180deg);
  }
  .adds {
    display: grid;
    gap: 6px;
    padding: 6px 8px 10px;
    border-bottom: 1px solid var(--m-line-soft);
  }
  .adds .m-btn {
    justify-content: flex-start;
  }
  .group {
    margin: 0;
    padding: 10px 10px 0;
    color: var(--m-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .center {
    display: flex;
    min-width: 0;
    min-height: 0;
    flex: 1 1 0;
    flex-direction: column;
    background: var(--m-frame);
  }
  .bar {
    display: flex;
    min-height: 40px;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 4px 10px;
    border-bottom: 1px solid var(--m-edge);
    background: var(--m-panel);
  }
  .title {
    min-width: 0;
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bar .m-btn.on {
    border-color: var(--m-blue);
    color: var(--m-blue-text);
  }
  .said {
    flex: none;
    align-items: flex-start;
    justify-content: space-between;
  }
  .canvas {
    display: flex;
    min-height: 0;
    flex: 1 1 0;
    flex-direction: column;
    padding: 12px;
  }
  .empty {
    display: grid;
    flex: 1;
    place-content: center;
    justify-items: center;
    gap: 6px;
    border: 1px dashed var(--m-line);
    border-radius: 6px;
    color: var(--m-muted);
    text-align: center;
  }
  .empty b {
    color: var(--m-text);
  }
  .status {
    display: flex;
    height: 28px;
    flex: none;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
    border-top: 1px solid var(--m-edge);
    background: var(--m-panel);
    color: var(--m-muted);
    font-size: 12px;
  }
  .status .pick {
    color: var(--m-text);
  }
  .keys {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .context {
    position: fixed;
    z-index: 60;
    display: grid;
    width: 250px;
    padding: 4px 0;
    border: 1px solid var(--m-btn-edge);
    border-radius: 5px;
    background: var(--m-raised);
    box-shadow: var(--m-shadow);
  }
  .context button {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 12px;
    color: var(--m-text);
    text-align: left;
  }
  .context button:hover {
    background: var(--m-blue-soft);
  }
  .context small {
    color: var(--m-muted);
  }
  .context hr {
    margin: 4px 0;
    border: 0;
    border-top: 1px solid var(--m-line-soft);
  }
  @media (max-width: 1240px) {
    .left {
      width: 196px;
    }
    .keys {
      display: none;
    }
  }
</style>
