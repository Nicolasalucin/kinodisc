/**
 * Walkthrough builds only. `vite.config.ts` points "@tauri-apps/api/core"
 * at this file when VITE_WALKTHROUGH=1 (the QA build, which also opens the
 * DevTools port); no other build includes it.
 *
 * A QA run presses every control of the app. Tauri does not let a page
 * replace `window.__TAURI_INTERNALS__.invoke`, so the net sits here, where
 * the app's own calls and the dialog plugin's pass:
 *
 * - every call is noted in `window.__qaCalls` (command, arguments, outcome);
 * - the commands that reach outside the app are refused and never sent:
 *   shutting the computer down, installing tools, burning and erasing a
 *   disc, opening a folder, the logs or a web page;
 * - native dialogs are never opened (a script cannot answer them): they are
 *   answered from `window.__qaDialogs`, in order. An entry is a path, a list
 *   of paths or `null` for «open» and «save», and `true` or `false` for a
 *   question. With nothing queued the answer is «cancelled».
 *
 * A QA script that calls a command itself uses `window.__qaInvoke`, which is
 * this same guarded function.
 */
import { invoke as tauriInvoke } from "../../node_modules/@tauri-apps/api/core.js";
import type { InvokeArgs, InvokeOptions } from "../../node_modules/@tauri-apps/api/core.js";

export * from "../../node_modules/@tauri-apps/api/core.js";

const REFUSED = new Set([
  "system_shutdown",
  "toolchain_install",
  "burn_start",
  "burn_erase",
  "open_folder",
  "logs_open",
  "open_release_page",
]);
const KEPT_CALLS = 4000;

interface QaCall {
  command: string;
  args: string;
  at: number;
  outcome: "pending" | "ok" | "error" | "refused" | "dialog";
  result?: string;
}
interface QaWindow {
  __qaShim?: boolean;
  __qaCalls?: QaCall[];
  __qaDialogs?: unknown[];
  /** The guarded `invoke`, for a QA script that calls a command itself. */
  __qaInvoke?: typeof invoke;
}

const qa = window as unknown as QaWindow;
qa.__qaShim = true;
qa.__qaCalls ??= [];
qa.__qaDialogs ??= [];

function brief(value: unknown, limit: number): string {
  let text: string;
  try {
    text = JSON.stringify(value) ?? String(value);
  } catch {
    text = String(value);
  }
  return text.length > limit ? `${text.slice(0, limit)}…` : text;
}

function note(command: string, args: unknown): QaCall {
  const calls = (qa.__qaCalls ??= []);
  const call: QaCall = { command, args: brief(args, 1200), at: Date.now(), outcome: "pending" };
  calls.push(call);
  if (calls.length > KEPT_CALLS) calls.splice(0, calls.length - KEPT_CALLS);
  return call;
}

/** The label of the button a question dialog would return for yes or no. */
function buttonLabel(buttons: unknown, yes: boolean): string {
  if (buttons && typeof buttons === "object") {
    const custom = buttons as { OkCancelCustom?: string[]; YesNoCancelCustom?: string[]; OkCustom?: string };
    if (custom.OkCancelCustom) return custom.OkCancelCustom[yes ? 0 : 1];
    if (custom.YesNoCancelCustom) return custom.YesNoCancelCustom[yes ? 0 : 1];
    if (custom.OkCustom) return custom.OkCustom;
  }
  if (buttons === "YesNo" || buttons === "YesNoCancel") return yes ? "Yes" : "No";
  if (buttons === "OkCancel") return yes ? "Ok" : "Cancel";
  return "Ok";
}

function answerDialog(command: string, args: InvokeArgs | undefined): unknown {
  const queue = (qa.__qaDialogs ??= []);
  const queued = queue.length > 0;
  const answer = queued ? queue.shift() : null;
  if (command !== "plugin:dialog|message") return answer ?? null;
  if (typeof answer === "string") return answer;
  return buttonLabel((args as { buttons?: unknown } | undefined)?.buttons, answer === true);
}

export async function invoke<T>(command: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  const call = note(command, args);
  if (REFUSED.has(command)) {
    call.outcome = "refused";
    // A text, not an Error: the generated bindings turn a rejected text into
    // the same error result a failing command gives.
    return Promise.reject(`QA: ${command} refused`);
  }
  if (command.startsWith("plugin:dialog|")) {
    const answer = answerDialog(command, args);
    call.outcome = "dialog";
    call.result = brief(answer, 400);
    return answer as T;
  }
  try {
    const result = await tauriInvoke<T>(command, args, options);
    call.outcome = "ok";
    call.result = brief(result, 400);
    return result;
  } catch (error) {
    call.outcome = "error";
    call.result = brief(error instanceof Error ? error.message : error, 400);
    throw error;
  }
}

qa.__qaInvoke = invoke;
