/** Interface state shared by the toolbar, the native menu and shortcuts. */
export type ThemePreference = "system" | "light" | "dark";

const THEME_KEY = "kinodisc_theme";

function readTheme(): ThemePreference {
  try {
    const value = window.localStorage.getItem(THEME_KEY);
    if (value === "light" || value === "dark") return value;
  } catch {
    // Storage may be unavailable.
  }
  return "system";
}

/**
 * Which interface is on screen: the redesigned one of 1.3.7 or the one
 * before it. Both use the same stores, dialogs flags and menu bar.
 */
export type InterfaceKind = "modern" | "classic";

const INTERFACE_KEY = "kinodisc_interface";

function readInterface(): InterfaceKind {
  try {
    if (window.localStorage.getItem(INTERFACE_KEY) === "classic") return "classic";
  } catch {
    // Storage may be unavailable.
  }
  return "modern";
}

const DIALOGS = [
  "newProject",
  "about",
  "queue",
  "doctor",
  "inspector",
  "slideshow",
  "join",
  "cover",
  "history",
  "recent",
  "dataDisc",
  "eraseDisc",
  // Modern interface only: the classic one has these settings in its header.
  "discSettings",
] as const;
export type DialogName = (typeof DIALOGS)[number];

class UiState {
  newProject = $state(false);
  about = $state(false);
  queue = $state(false);
  doctor = $state(false);
  inspector = $state(false);
  slideshow = $state(false);
  join = $state(false);
  cover = $state(false);
  history = $state(false);
  recent = $state(false);
  dataDisc = $state(false);
  eraseDisc = $state(false);
  discSettings = $state(false);
  /** A dialog is working (queue, data disc, join, slideshow): `open` does nothing. */
  locked = $state(false);
  /** An image to burn, handed to the production dialog (data discs). */
  burnIso = $state<string | null>(null);
  notice = $state<string | null>(null);
  /** A .kinodisc being unpacked (progress window); null when none. */
  bundleImport = $state<{
    name: string;
    done: number;
    total: number;
    file: string;
    filesDone: number;
    filesTotal: number;
    started: number;
  } | null>(null);
  /** "Shut down when done" for the current production or queue (never kept). */
  shutdownWhenDone = $state(false);
  /** Seconds left before shutting down; null when no countdown is running. */
  shutdownCountdown = $state<number | null>(null);
  /** A newer Kinodisc release (status bar notice), or null. */
  update = $state<{ version: string; url: string } | null>(null);
  theme = $state<ThemePreference>(readTheme());
  interface = $state<InterfaceKind>(readInterface());
  fullscreen = $state(false);

  /** The control that opened the current dialog; focus goes back to it. */
  private opener: HTMLElement | null = null;

  /**
   * Opens one dialog and closes the others, so a dialog chosen from the menu
   * is never hidden behind one that was already open.
   */
  open(dialog: DialogName): void {
    // Closing a dialog that is working would hide a job that keeps running.
    if (this.locked) return;
    if (!this.anyDialog) {
      const active = document.activeElement;
      this.opener = active instanceof HTMLElement && active !== document.body ? active : null;
    }
    for (const name of DIALOGS) this[name] = false;
    this[dialog] = true;
  }

  get anyDialog(): boolean {
    return DIALOGS.some((name) => this[name]);
  }

  /** After the last dialog closes (Escape included), focus returns. */
  restoreFocus(): void {
    const opener = this.opener;
    this.opener = null;
    if (opener?.isConnected) opener.focus();
  }

  setTheme(theme: ThemePreference): void {
    this.theme = theme;
    applyTheme(theme);
    try {
      window.localStorage.setItem(THEME_KEY, theme);
    } catch {
      // Best effort.
    }
  }

  setInterface(kind: InterfaceKind): void {
    this.interface = kind;
    applyInterface(kind);
    try {
      window.localStorage.setItem(INTERFACE_KEY, kind);
    } catch {
      // Best effort.
    }
  }
}

/** `<html data-ui="modern|classic">`: the modern palette and pieces hang from it. */
export function applyInterface(kind: InterfaceKind): void {
  document.documentElement.setAttribute("data-ui", kind);
}

export function applyTheme(theme: ThemePreference): void {
  const root = document.documentElement;
  if (theme === "system") root.removeAttribute("data-theme");
  else root.setAttribute("data-theme", theme);
  // The title bar and native menu bar follow the window theme on Windows.
  void import("@tauri-apps/api/window")
    .then(({ getCurrentWindow }) => getCurrentWindow().setTheme(theme === "system" ? null : theme))
    .catch(() => undefined);
}

export const ui = new UiState();

// Before the first paint, so the window never shows the other palette.
if (typeof document !== "undefined") applyInterface(ui.interface);
