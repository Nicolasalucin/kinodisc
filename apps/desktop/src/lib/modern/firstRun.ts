/**
 * The help guide of the modern interface opens by itself once: the first
 * time Kinodisc 1.3.7 (or later) starts in the modern interface. People who
 * used an earlier version see it once too, because the screens changed.
 *
 * Test builds (VITE_WALKTHROUGH=1) do not open it by themselves, so that a
 * test driver is not blocked by it, unless the test asks for it with
 * `localStorage.kinodisc_qa_first_run = "1"`.
 */
const KEY = "kinodisc_guide_137_seen";

function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function guideSeen(): boolean {
  return read(KEY) === "1";
}

export function markGuideSeen(): void {
  try {
    window.localStorage.setItem(KEY, "1");
  } catch {
    // Without storage the guide may open again next time: harmless.
  }
}

export function shouldOpenGuideAtStart(): boolean {
  if (guideSeen()) return false;
  if (import.meta.env.VITE_WALKTHROUGH === "1") return read("kinodisc_qa_first_run") === "1";
  return true;
}
