<script lang="ts">
  import { glyphs, SOLID, type GlyphName } from "./glyphs";

  let {
    name,
    size = 18,
    label = null,
  }: { name: GlyphName; size?: number; label?: string | null } = $props();

  const solid = $derived(SOLID.has(name));
</script>

<!-- The paths are constants of glyphs.ts: no text of the user or of a file
     ever reaches this markup. -->
<svg
  width={size}
  height={size}
  viewBox="0 0 20 20"
  fill={solid ? "currentColor" : "none"}
  stroke={solid ? "none" : "currentColor"}
  stroke-width="1.75"
  stroke-linecap="round"
  stroke-linejoin="round"
  role={label ? "img" : undefined}
  aria-label={label ?? undefined}
  aria-hidden={label ? undefined : "true"}
>
  {@html glyphs[name]}
</svg>

<style>
  svg {
    flex: none;
  }
</style>
