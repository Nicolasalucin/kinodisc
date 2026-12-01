import { confirm } from "@tauri-apps/plugin-dialog";
import { t } from "../i18n/index.svelte";

/**
 * Asks before a destructive action and waits for the answer.
 * (`window.confirm` does not block in the webview: the action ran while the
 * question was still on screen, QA 1.2.)
 */
export async function confirmReplace(question: string): Promise<boolean> {
  try {
    return await confirm(question, {
      kind: "warning",
      okLabel: t("Reemplazar"),
      cancelLabel: t("Cancelar"),
    });
  } catch {
    return false;
  }
}

/** Asks before going on with something that changes what is open. */
export async function confirmContinue(question: string, okLabel: string): Promise<boolean> {
  try {
    return await confirm(question, { kind: "warning", okLabel, cancelLabel: t("Cancelar") });
  } catch {
    return false;
  }
}

export async function confirmDelete(question: string): Promise<boolean> {
  try {
    return await confirm(question, {
      kind: "warning",
      okLabel: t("Eliminar"),
      cancelLabel: t("Cancelar"),
    });
  } catch {
    return false;
  }
}
