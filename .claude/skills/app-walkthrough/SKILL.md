---
name: app-walkthrough
description: Use the real desktop app the way a normal person would — open it, try to finish real tasks (make a DVD of holiday videos, burn a TV season, make an ISO/VIDEO_TS folder with every chapter), watch where they get stuck, and list missing features against DVDStyler and similar tools. Use when asked to "see how a user uses the app", "what is missing", "usability test", "dogfood", or before/after any UI rework. Drives the built Tauri app through the WebView2 debugging port (no extra dependencies).
---

# App walkthrough (real user, real app)

Goal: evidence, not opinions. Every finding comes from something you *did* in
the running app (clicked, typed, waited, looked at a screenshot). A pass with no
interaction is **Incomplete**. Pair with the `ux-audit` skill for its
checklists; this skill is the DVD-authoring-specific, desktop-specific part.

## 1. Build and launch the walkthrough build (Windows)

The debug build exposes WebView2's DevTools port **only** through this
config; release builds never do (see the `desktop-hardening` skill).

```bash
cd apps/desktop
VITE_WALKTHROUGH=1 npx tauri build --debug --no-bundle --config ../../.claude/skills/app-walkthrough/scripts/walkthrough-config.json
```

`VITE_WALKTHROUGH=1` is part of the command: without it the page has no
`window.__kd` (`{ projectStore, actions, ui }`) and no safety net (below).
Check `window.__qaShim === true` after every launch; if it is not, the build
is the wrong one: stop.

Launch with a project (or none, for a first-run test):

```powershell
$env:KINODISC_PROJECT = "<path to a project.json>"   # omit for first run
Start-Process "<repo>\target\debug\kinodisc-desktop.exe"
```

Reset first-run state when testing onboarding:
`node scripts/cdp.mjs eval "localStorage.clear(); location.reload()"`.

## 2. Drive it

`scripts/cdp.mjs` (Node ≥ 22, no packages):

```bash
node scripts/cdp.mjs eval "<js>"                 # run JS in the page, print JSON result
node scripts/cdp.mjs shot out.png "<js>"         # optional JS, wait 1.5 s, 1600x900 screenshot
```

Useful helpers to prepend to `<js>`:

```js
window.__click=(t)=>{const n=x=>x.innerText.replace(/\s+/g,' ').trim();
 const bs=[...document.querySelectorAll('button,[role=button]')];
 const b=bs.find(x=>n(x)===t)||bs.find(x=>n(x).includes(t)); if(b){b.click();return true}return false};
window.__set=(sel,val)=>{sel.value=val;sel.dispatchEvent(new Event('change',{bubbles:true}))};
```

Keyboard: `window.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape'}))`.
### The safety net of the walkthrough build

In this build every call to the backend passes through
`apps/desktop/src/walkthrough/core.ts` (Tauri does not let a page replace
`window.__TAURI_INTERNALS__.invoke`, so the net is compiled in):

- `window.__qaCalls` lists every call: `command`, `args` (text), `at`,
  `outcome` (`ok`, `error`, `refused`, `dialog`, `pending`) and `result`.
- Refused and never sent: `system_shutdown` (it turns the PC off at once),
  `toolchain_install`, `burn_start`, `burn_erase`, `open_folder`,
  `logs_open`, `open_release_page`. The control that asked gets an error; in
  the report it is «refused by the QA build», with the arguments it carried.
- Native dialogs never open. They are answered from `window.__qaDialogs`, in
  order: push a path (or a list of paths, or `null`) before pressing a
  control that opens «open» or «save», and `true` or `false` before one that
  asks a question. With nothing queued the answer is «cancelled».

So a file or a project can be chosen through the app's own buttons. What
stays untested is the native dialog window itself, and whatever depends on
the scope a real dialog grants: say so. `KINODISC_PROJECT` still opens a
project at launch.

Always **Read the screenshot** after a step; judge what a person would see.

### Press every control: the inventory (required in FIX CHECK and FINAL runs)

The owner asked that QA touches every function (2026-12-07). The personas find
friction; the inventory proves nothing was skipped. `scripts/inventory.mjs`:

```bash
node scripts/inventory.mjs snap  <run>/inventory.json <screen>     # on each screen and each open dialog
node scripts/inventory.mjs click <run>/inventory.json "<key>"      # press one control by its key
node scripts/inventory.mjs mark  <run>/inventory.json "<key>" ok|fail|na "<what happened / why n/a>"
node scripts/inventory.mjs report <run>/inventory.json             # exit 1 while anything is untested
```

- Open every screen and dialog and `snap` it under a short screen name:
  - modern interface: Welcome, NewProject, DiscSettings, Videos (EditScreen,
    MediaColumn, EpisodeColumn), Media, Picture, Quality, Menu (MenuProps tabs,
    Templates), Audio (SubtitlePreview), Space, Preview, Produce, Jobs, Tools,
    Guide;
  - the menu-bar dialogs: Slideshow, Join, DataDisc, EraseDisc, Cover,
    DiscInspector, About, BundleImport;
  - every app-bar menu (File, Edit, View, Disc, Help);
  - the classic interface (View › Interface › Classic) the same way.
  - Snap again after a control reveals more (a fold opened, a tab changed).
- Press each control and `mark` it with what happened. `na` needs a reason
  (refused by the QA build, needs a burner, destructive and covered by a
  unit test…). A `fail` is a finding.
- Do this in Spanish in both themes, windowed, fullscreen and after
  switching. English and Japanese only on the screens that changed.
- The report quotes the `report` table. Coverage below 100 % without a reason
  for every control makes the run **Incomplete**.

## 3. Personas and tasks

Run at least two personas per pass, in the interface language they would use.
The full task list and the missing-feature checklist are in
[references/personas-and-tasks.md](references/personas-and-tasks.md).

For each task record: steps taken, where you hesitated or got lost (that is
the finding), time/clicks, errors, and whether it was completed.

## 4. Report

Write `docs/walkthroughs/<date>-<persona>.md`:

- Verdict: Completed / Completed with friction / Blocked / Incomplete.
- Findings ranked by impact on a real person (Blocker, Major, Minor, Polish),
  each with steps to reproduce, screenshot path, and the suspected file.
- Missing features (checklist results), each marked Have / Partial / Missing.
- What worked well (keep it).

Fix-and-verify: after fixing a finding, rerun that task and attach the new
screenshot. Close the app when done (`taskkill /IM kinodisc-desktop.exe /F`).
