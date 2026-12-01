/**
 * The icon set of the modern interface: 20x20 outlines drawn with a 1.75 px
 * stroke, Kinodisc's own (no icon font, no dependency). `MIcon.svelte` draws
 * them; the ones in `SOLID` are filled shapes.
 */
export const glyphs = {
  play: '<path d="M6 3.5v13l10.5-6.5z"/>',
  pause: '<rect x="5" y="4" width="3.5" height="12" rx=".6"/><rect x="11.5" y="4" width="3.5" height="12" rx=".6"/>',
  stepFwd: '<path d="M4 4v12l8.5-6z"/><rect x="13.5" y="4" width="2.5" height="12" rx=".6"/>',
  stepBack: '<path d="M16 4v12L7.5 10z"/><rect x="4" y="4" width="2.5" height="12" rx=".6"/>',
  toStart: '<path d="M4 4v12M17 10H8m3.5-3.5L8 10l3.5 3.5"/>',
  toEnd: '<path d="M16 4v12M3 10h9m-3.5-3.5L12 10l-3.5 3.5"/>',
  markIn: '<path d="M12.5 4H7.5v12h5"/>',
  markOut: '<path d="M7.5 4h5v12h-5"/>',
  flag: '<path d="M5 17V3.5h9.5l-2.2 3.2 2.2 3.3H5"/>',
  image: '<rect x="3" y="4" width="14" height="12" rx="1.5"/><path d="m3.5 14 4-4 3 3 2-2 4 4"/><circle cx="13" cy="7.7" r="1"/>',
  full: '<path d="M3.5 8V3.5H8M12 3.5h4.5V8M16.5 12v4.5H12M8 16.5H3.5V12"/>',
  undo: '<path d="M7.5 5 4 8.5 7.5 12M4 8.5h8a4 4 0 0 1 0 8h-2"/>',
  redo: '<path d="M12.5 5 16 8.5 12.5 12M16 8.5H8a4 4 0 0 0 0 8h2"/>',
  save: '<path d="M4.5 3.5h9l3 3v9a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1z"/><path d="M7 3.5V7h5.5V3.5M6.5 16.5V12h7v4.5"/>',
  caret: '<path d="m5.5 8 4.5 4.5L14.5 8"/>',
  plus: '<path d="M10 4v12M4 10h12"/>',
  close: '<path d="M5 5l10 10M15 5 5 15"/>',
  check: '<path d="m4.5 10.5 3.5 3.5 7.5-8"/>',
  disc: '<circle cx="10" cy="10" r="7"/><circle cx="10" cy="10" r="2"/>',
  folder: '<path d="M3 5.5h5l1.5 2H17v8.5H3z"/>',
  file: '<path d="M5 3h7l3 3v11H5zM12 3v3h3"/>',
  flame: '<path d="M10 17c3 0 5-2 5-5 0-3-2.4-4.2-3-7.5-2 1.6-2.6 3.2-2.6 4.8C8.6 8.8 8 7.9 8 7c-1.6 1.5-3 3.2-3 5 0 3 2 5 5 5z"/>',
  clock: '<circle cx="10" cy="10" r="7"/><path d="M10 6v4l3 2"/>',
  type: '<path d="M4 5V3.5h12V5M10 3.5v13M7.5 16.5h5"/>',
  button: '<rect x="3" y="6" width="14" height="8" rx="2"/><path d="M7 10h6"/>',
  grid: '<rect x="3" y="3" width="6" height="6" rx="1"/><rect x="11" y="3" width="6" height="6" rx="1"/><rect x="3" y="11" width="6" height="6" rx="1"/><rect x="11" y="11" width="6" height="6" rx="1"/>',
  music: '<path d="M8 15V4.5l8-1.5v10.5"/><circle cx="6" cy="15" r="2"/><circle cx="14" cy="13.5" r="2"/>',
  film: '<rect x="3" y="4" width="14" height="12" rx="1.5"/><path d="M7 4v12M13 4v12M3 8h4M3 12h4M13 8h4M13 12h4"/>',
  eye: '<path d="M2.5 10s3-5 7.5-5 7.5 5 7.5 5-3 5-7.5 5-7.5-5-7.5-5z"/><circle cx="10" cy="10" r="2"/>',
  trash: '<path d="M4 6h12M8 6V4h4v2M6 6l.7 10.5h6.6L14 6"/>',
  speaker: '<path d="M3.5 8h3l4-3.500v11l-4-3.500h-3zM13.5 7.500a3.5 3.500 0 0 1 0 5M15.500 5.500a6.5 6.500 0 0 1 0 9"/>',
  subs: '<rect x="2.5" y="4.5" width="15" height="11" rx="1.5"/><path d="M5.5 9.500h4M11.5 9.500h3M5.500 12.500h2M9.500 12.500h5"/>',
  up: '<path d="m5 12 5-5 5 5"/>',
  down: '<path d="m5 8 5 5 5-5"/>',
  left: '<path d="m12 5-5 5 5 5"/>',
  right: '<path d="m8 5 5 5-5 5"/>',
  refresh: '<path d="M16 10a6 6 0 1 1-2-4.500M16 3.500v3.200h-3.200"/>',
  warn: '<path d="M10 3 2.500 16.500h15zM10 8v4.200M10 14.600v.1"/>',
  help: '<circle cx="10" cy="10" r="7"/><path d="M7.800 8a2.300 2.300 0 1 1 3.300 2.100c-.700.400-1.100.800-1.100 1.600M10 14.300v.1"/>',
  more: '<circle cx="4.5" cy="10" r=".9"/><circle cx="10" cy="10" r=".9"/><circle cx="15.5" cy="10" r=".9"/>',
  search: '<circle cx="8.8" cy="8.8" r="5"/><path d="m12.6 12.6 4 4"/>',
  rotateLeft: '<path d="M4 4.5v4h4M4.6 8.5A6 6 0 1 1 4 12"/>',
  rotateRight: '<path d="M16 4.5v4h-4M15.4 8.5A6 6 0 1 0 16 12"/>',
  gauge: '<path d="M3.5 13.5a6.5 6.5 0 1 1 13 0M10 13.500l3.200-4.200"/>',
  minus: '<path d="M4 10h12"/>',
  sliders: '<path d="M3.5 6h7M14 6h2.5M3.5 14h2.5M9.5 14h7"/><circle cx="12.2" cy="6" r="1.8"/><circle cx="7.8" cy="14" r="1.8"/>',
  queue: '<path d="M3.5 5.5h13M3.5 10h13M3.5 14.5h7"/><path d="m13 12.3 3.5 2.2-3.5 2.2z"/>',
  importFile: '<path d="M10 3.500v9M6.500 9l3.500 3.500L13.500 9M4 14v2.500h12V14"/>',
} as const;

export type GlyphName = keyof typeof glyphs;

/** Filled shapes (the transport keys); the rest are outlines. */
export const SOLID: ReadonlySet<GlyphName> = new Set<GlyphName>(["play", "pause", "stepFwd", "stepBack"]);
