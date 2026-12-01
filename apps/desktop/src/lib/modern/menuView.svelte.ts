/**
 * What the modern menu screen shows besides the project: the tab of the
 * properties column, the template window and the last line said. The menu
 * list, the canvas and the properties share it.
 */
export type MenuTab = "button" | "background" | "sound" | "motion";

export const menuView = $state({
  tab: "button" as MenuTab,
  templatesOpen: false,
  said: null as { ok?: string; bad?: string } | null,
});

export function sayOk(text: string) {
  menuView.said = { ok: text };
}

export function sayBad(text: string | null | undefined) {
  if (text) menuView.said = { bad: text };
}
