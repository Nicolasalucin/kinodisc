import { onDestroy } from "svelte";
import { projectStore } from "../stores/project.svelte";

/**
 * The bitrate plan follows every edit, a moment after typing stops. The
 * classic header (`StudioHeader.svelte`) holds the same watch; only one of
 * the two interfaces is mounted at a time. Call it while a component starts.
 */
export function watchPlan(): void {
  let last = "";
  let timer: ReturnType<typeof setTimeout> | null = null;

  $effect(() => {
    const signature = projectStore.planSignature;
    const project = projectStore.project;
    if (!project) return;
    // Some edits (template, undo, priority, disc settings) clear the plan
    // without changing the signature: recalculate whenever it is missing.
    const missing =
      project.episodes.length > 0 &&
      projectStore.plan === null &&
      !projectStore.planBusy &&
      !projectStore.planError;
    if (signature === last && !missing) return;
    last = signature;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      void projectStore.calculatePlan();
    }, 650);
  });

  onDestroy(() => {
    if (timer) clearTimeout(timer);
  });
}
