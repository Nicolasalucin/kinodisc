<script lang="ts">
  import { glyphs, type GlyphName } from "../modern/glyphs";
  import { icons, type IconName } from "./icons";
  import { ui } from "./state.svelte";

  /**
   * The classic components shown inside the modern interface (font and size
   * fields, cover, join, erase and data-disc windows…) draw the modern glyph
   * of the same meaning, so one screen never mixes two icon sets. Names
   * without a modern glyph keep the classic drawing.
   */
  const MODERN: Partial<Record<IconName, GlyphName>> = {
    newFile: "file",
    open: "folder",
    save: "save",
    undo: "undo",
    redo: "redo",
    add: "plus",
    minus: "minus",
    import: "importFile",
    disc: "disc",
    burn: "flame",
    film: "film",
    menu: "grid",
    photo: "image",
    music: "music",
    play: "play",
    pause: "pause",
    gauge: "gauge",
    settings: "sliders",
    help: "help",
    warning: "warn",
    check: "check",
    close: "close",
    trash: "trash",
    text: "type",
    folder: "folder",
    search: "search",
    chevronDown: "down",
    chevronRight: "right",
    queue: "queue",
  };
  const SOLID_GLYPHS = new Set<GlyphName>(["play", "pause"]);

  let {
    name,
    size = 16,
    class: className = "",
    label = null,
  }: { name: IconName; size?: number; class?: string; label?: string | null } = $props();

  const glyph = $derived(ui.interface === "modern" ? MODERN[name] : undefined);
</script>

{#if glyph}
<!-- The paths are constants of glyphs.ts: no text of the user or of a file
     ever reaches this markup. -->
<svg
  width={size}
  height={size}
  viewBox="0 0 20 20"
  fill={SOLID_GLYPHS.has(glyph) ? "currentColor" : "none"}
  stroke={SOLID_GLYPHS.has(glyph) ? "none" : "currentColor"}
  stroke-width="1.75"
  stroke-linecap="round"
  stroke-linejoin="round"
  class={`shrink-0 ${className}`}
  role={label ? "img" : undefined}
  aria-label={label ?? undefined}
  aria-hidden={label ? undefined : "true"}
>
  {@html glyphs[glyph]}
</svg>
{:else}
<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.5"
  stroke-linecap="round"
  stroke-linejoin="round"
  class={`shrink-0 ${className}`}
  role={label ? "img" : undefined}
  aria-label={label ?? undefined}
  aria-hidden={label ? undefined : "true"}
>
  <path d={icons[name]} />
</svg>
{/if}
