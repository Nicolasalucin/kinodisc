# Kinodisc Roadmap

Last updated: 2026-12-07.

- **Stable:** 1.3.7 (2026-12-01).
- **Nightly:** 1.3.8 (2026-12-04): burning on Windows reads the disc in the
  burner, subtitle looks, MPEG-2 copied as it is on DVD, and a progress window
  when a `.kinodisc` is opened.
- **Full history:** [CHANGELOG.md](CHANGELOG.md).

The plan from v0.5 to v1.0 that this file used to hold (native subtitles,
audio mastering, menu designer, smart stream copy, ISO inspector, crash-safe
checkpoints, batch queue, toolchain provisioner, localization, fuzzing) has
shipped; each version's notes are in the changelog.

Versions are small and frequent: patches 1.3.x instead of one big 1.4.0. A
**nightly** gets new work first; it becomes **stable** after a full test round.

## Next: 1.3.9 nightlies, then 1.4.0 stable

1.3.9 comes out as several nightlies, each one tested on its own; 1.4.0 is the
stable version that gathers them after the owner's tests on a burner, a PS4 and
a DVD player. Every nightly is checked against a fixed set of reference discs
(DVD NTSC and PAL, DVD-9, MPEG-2 copy, AVCHD 720p and 1080i, Blu-ray with and
without nested menus) and a run of every command-line option, and the app test
presses every control.

**nightly.1** (in progress)
- A disc without a menu on DVD too: it starts by itself and plays on.
- A fixed video rate per episode (the `encodeOverride` the planner never read).
- Blu-ray and AVCHD subtitles by position, so seasons with different tracks
  keep them.
- Suggest 720p or a longer GOP when the video rate is low, once the thresholds
  are measured.
- A «VHS tape / old camcorder» picture preset; slow zoom and pan in photo
  slideshows.
- Fixes from the 1.3.8 test rounds (Blu-ray wording, log translation
  templates, PAL HD projects from the command line, smaller messages).

**nightly.2**
- Menu templates: the 18 redrawn and about ten new ones, shown first as a
  sample sheet.
- «On how many discs?»: the plan and a short sample for 1, 2, … discs.
- Find the intro and the credits shared by the episodes of a series and offer
  to cut them.

**nightly.3**
- An optional pop-up menu on Blu-ray and AVCHD (off by default; to be tried
  on a PS4).
- A Flatpak package built by CI (Flathub after 1.4.0).

**nightly.4**
- Kinodisc's own DVD authoring, optional and experimental; DVDAuthor stays the
  default until it is tried on a PS4 and a DVD player.

## Ideas being considered

Not promised and without dates. An idea becomes work only after its benefit is
measured: an option is offered only if it really saves space or time, and the
saving is shown next to it.

- **Partial smart rendering on DVD.** Re-encode only the GOPs around a cut and
  copy the rest of a DVD-ready MPEG-2.
- **Automatic frame rate on AVCHD and Blu-ray**, chosen from the source.
- **More x264 settings in advanced mode**, each one with its measured saving.
- **PAL speed-up** for 24-picture films on PAL discs.
- **A constant-quality mode for DVD** (suggested for VHS transfers): undecided.
- **Ultra HD and H.265:** not tested; no one on the project has the hardware.

## Rules every version keeps

1. **Universal compatibility first.** A disc stays inside its standard. NTSC or
   PAL is the user's choice and the app never changes it; anything outside a
   standard is optional, off by default and comes with a warning.
2. **Two encoding passes stay.** DVD (MPEG-2) and x264 encodes keep two passes;
   they can be made lighter, never removed. Copying a stream without
   re-encoding is not an encode.
3. **Native first.** tsMuxeR is never run (since 1.3.5), even when installed.
   New authoring features must work on the native Rust/FFmpeg path.
4. **Only measured claims.** Notes and the README state what was measured, on
   which video and how many times, and say what was not tested.
5. **Bounded memory.** No production path reads a whole ISO, M2TS, VOB or BD
   payload into memory; 32-bit builds remain release targets.
6. **Independent verifier.** `kinodisc-verify` never reuses writer code to
   check a disc. Its checks are read-only, have stable IDs, and warn, fail or
   block burning with the existing meaning.
7. **Project compatibility.** New project fields are optional
   (`#[serde(default)]`), so older projects keep opening.
8. **Diagnostics are product API.** Every failure path has a stable `E_*`/`W_*`
   code and a translated message. A code never gets a new meaning.
9. **Deterministic cache.** A field that changes the render goes into the
   episode's input hash, and the encoder revision is raised when the encoder
   arguments change.
10. **No silent skipping.** An unsupported combination gives a warning and a
    predictable result, never a half-made disc.

## Release quality bar

Every version, nightly or stable:

- All known defects are fixed first; only the owner can leave one for later.
- Fixes are checked one by one, then the final code gets the full app test
  (every screen, light and dark theme, the languages that changed) and **two
  complete passes** of the gates:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check --workspace --exclude kinodisc-desktop --target i686-unknown-linux-gnu
cargo test -p kinodisc-plan -p kinodisc-verify -p kinodisc-hdmv --target i686-unknown-linux-gnu
cd apps/desktop && npm run check && npm run i18n:check && npm run build && npm run bindings
cd vendor/libmkiso && cargo fmt -- --check && cargo test --all-features --locked
```

- Real discs are built in every format the change touches (DVD-Video, AVCHD,
  Blu-ray) and checked with `kinodisc-cli verify --deep`.
- The diff is scanned for secrets and personal data before anything is pushed.

## Out of scope

- BD-J authoring, AACS/BD+ or CSS encryption and decryption.
- 4K UHD Blu-ray, Dolby Vision and HDR10+ authoring.
- Online or cloud rendering, accounts, a hosted service.
- Kernel or driver work: burning uses the system's tools and APIs.
- Copying protected discs: the inspector refuses encrypted discs.

## Check and diagnostic IDs

- Verifier IDs are grouped by container: `UDF-*`, `BDMV-*`, `DVD-*`. A check may
  warn or fail, but its meaning does not change.
- Diagnostic codes are grouped by domain (`E_AUDIO_*`, `W_SUBTITLE_*`,
  `W_MENU_*`, `W_NAV_*`, `W_STREAM_COPY_*`, `W_RENDER_*`, `W_BATCH_*`,
  `E_TOOLCHAIN_*`, `W_PLAYER_*`, `W_AVCHD_*`, ...). An ID is never reused for a
  different meaning.
- Each version's notes list the IDs it adds.
