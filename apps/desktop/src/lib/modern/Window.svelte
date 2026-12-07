<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { t } from "../i18n/index.svelte";
  import MIcon from "./MIcon.svelte";

  /**
   * A window over the screen: title bar, a body that scrolls when the app
   * window is small, and a foot with the buttons. It takes the focus, keeps
   * Tab inside and closes with Escape. `role="dialog" aria-modal="true"` is
   * what the editor shortcuts look for to stand down.
   */
  interface Props {
    title: string;
    sub?: string;
    /** Width in px; the window never gets wider, and shrinks with the app window. */
    width?: number;
    /** While true the window cannot be closed (a job is running). */
    busy?: boolean;
    onclose: () => void;
    children: Snippet;
    footer?: Snippet;
  }

  let { title, sub = "", width = 400, busy = false, onclose, children, footer }: Props = $props();

  const id = $props.id();
  let win = $state<HTMLDivElement>();

  function focusable(): HTMLElement[] {
    if (!win) return [];
    return [
      ...win.querySelectorAll<HTMLElement>(
        'button, [href], input, select, textarea, summary, [tabindex]:not([tabindex="-1"])',
      ),
    ].filter((item) => !item.hasAttribute("disabled"));
  }

  onMount(() => {
    // The control that opened the window gets the focus back when it closes.
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    // The first control of the body; the close button when there is none.
    const items = focusable();
    const control = (item: HTMLElement) => !item.classList.contains("m-x") && !item.classList.contains("m-scroll");
    // Without scrolling: the first control may be far down the body, and
    // the window has to open at its top (F-1015).
    (items.find(control) ?? items[0])?.focus({ preventScroll: true });
    const keepTabInside = (event: KeyboardEvent) => {
      if (event.key !== "Tab" || !win) return;
      const list = focusable();
      if (list.length === 0) return;
      const first = list[0];
      const last = list[list.length - 1];
      const inside = win.contains(document.activeElement);
      if (event.shiftKey && (document.activeElement === first || !inside)) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (document.activeElement === last || !inside)) {
        event.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", keepTabInside, true);
    return () => {
      document.removeEventListener("keydown", keepTabInside, true);
      // After the window is gone from the page (the opener may sit under it).
      queueMicrotask(() => {
        if (opener && opener.isConnected) opener.focus();
      });
    };
  });

  /** Escape closes only the window on top: a window opened inside this one
   *  (a quality test over the picture window) closes first, alone. */
  function onKey(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented || !win) return;
    const open = document.querySelectorAll('[role="dialog"][aria-modal="true"]');
    if (open.length > 0 && open[open.length - 1] !== win) return;
    event.preventDefault();
    close();
  }

  function close() {
    if (!busy) onclose();
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="m-veil">
  <button type="button" class="m-shade" aria-label={t("Cerrar")} tabindex="-1" onclick={close}></button>
  <div
    bind:this={win}
    class="m-win"
    style={`max-width: ${width}px`}
    role="dialog"
    aria-modal="true"
    aria-labelledby={`${id}-title`}
  >
    <div class="m-head">
      <h2 id={`${id}-title`}>{title}</h2>
      {#if sub}<span class="m-sub">{sub}</span>{/if}
      <button type="button" class="m-x" onclick={close} disabled={busy} aria-label={t("Cerrar")}>
        <MIcon name="close" size={14} />
      </button>
    </div>
    <!-- The body scrolls: keyboard users reach it with Tab (axe scrollable-region-focusable). -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="m-scroll" role="region" aria-labelledby={`${id}-title`} tabindex="0">
      {@render children()}
    </div>
    {#if footer}
      <div class="m-foot">{@render footer()}</div>
    {/if}
  </div>
</div>

<style>
  h2 {
    margin: 0;
    flex: none;
    font: inherit;
  }
</style>
