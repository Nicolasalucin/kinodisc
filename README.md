<p align="center">
  <img src="docs/screenshots/02-menu-editor.png" alt="Kinodisc menu editor" width="100%" />
</p>

<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128.png" alt="" width="96" />
</p>

<h1 align="center">Kinodisc</h1>

<p align="center">
  Turn your videos into a DVD, AVCHD or Blu-ray disc with real menus, like the ones on movies.<br />
  Import, design the menu, try it with a virtual remote, burn.
</p>

<p align="center">
  <a href="https://nicolasalucin.github.io/kinodisc/"><strong>Website and downloads: nicolasalucin.github.io/kinodisc</strong></a>
</p>

<p align="center">
  <a href="README.es.md">Español</a> · <strong>English</strong>
</p>

<p align="center">
  <a href="LICENSE"><img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-2b66d9?style=flat-square" /></a>
  <img alt="Windows x86_64 and i686" src="https://img.shields.io/badge/Windows-x86__64%20%7C%20i686-1a1b1e?style=flat-square&logo=windows" />
  <img alt="Linux x86_64 and i686" src="https://img.shields.io/badge/Linux-x86__64%20%7C%20i686-1a1b1e?style=flat-square&logo=linux" />
  <img alt="macOS" src="https://img.shields.io/badge/macOS-arm64%20%7C%20x86__64-1a1b1e?style=flat-square&logo=apple" />
</p>

---

Kinodisc (formerly *DVD Forge*) is a free desktop studio for making optical
discs that play on a living-room player: menus with thumbnails, chapters,
several audio and subtitle tracks, play all, scene selection — the whole disc,
checked before it is burned.

## What's new in 1.3.7

The first stable release since 1.2.6. Full list: [CHANGELOG.md](CHANGELOG.md).

- **A new interface**, redesigned screen by screen, in dark and light. The
  previous one is still there: View › Interface › Classic.
- **A help guide** that opens the first time: one step per stage of a disc.
- **Discs fill to 99.4 to 99.7 %** (the target is 99.9 %) in one encode: the space is shared among the
  episodes by how hard each one is (99.70 % and 99.41 % on two full test discs).
- **Frame-accurate editing**: zoom down to single frames, sound wave, level
  meter and the kind of each picture.
- **Subtitles on AVCHD and Blu-ray** land at their exact time (they came early
  before); HD titles no longer lose their first and last 1.4 s. New: subtitles
  drawn **in the picture**, always shown, for players that show no subtitle
  track.
- **24-picture films on NTSC DVDs are stored as 24 pictures**, and the
  colours on the disc are those of the video.
- **More quality for the same size** on AVCHD and Blu-ray: two-pass H.264 with
  B-frames, content type, GOP up to 3 s and "Compression: Maximum".
- **Kinodisc's own muxer** for AVCHD and Blu-ray; tsMuxeR is never used.

## What's new in 1.3 (nightlies)

- **More quality for the same size** on AVCHD and Blu-ray: two-pass H.264 with
  B-frames, about 20–30 % fewer bits for the same picture on SD, 15–35 % on HD.
- **Episodes go on to the next one**, and the next-chapter key reaches the next
  episode (R1 on a PS4).
- **Intro on AVCHD and Blu-ray**, when the disc starts and/or when nobody
  chooses anything on the menu.
- **Long-series templates**: 12, 18 or 24 episodes a page.
- **Content type** (film, animation, grainy video), **CPU maximum** encoder and
  a **GOP of 2 seconds** (3 s very experimental).
- **DVD-Video picks half resolution by bitrate**, not by length.
- **The CLI builds a whole disc**: new project, episodes, menu, intro,
  subtitles, GOP.

## What's new in 1.2

- **Auto-play**: a toggle on the DVD main menu starts playing everything when
  nobody chooses anything by the time the menu ends.
- **Even volume across the disc**: one checkbox in Audio and subtitles levels
  the volume of every episode.
- **Data disc**: **Disc › Data disc…** burns any folder (photos, documents,
  the original files) to a CD, DVD or Blu-ray that opens on a computer, and
  tells you which disc the folder fits.
- **Several copies in a row**: choose how many copies to burn; after each one
  the app asks for the next blank disc.
- **Audio and subtitles menu on the disc**: a generated Settings page lets the
  viewer pick the audio language and the subtitles with the remote.
- **Disc label** field in the disc settings.
- **A long list of fixes** found by independent QA passes over the whole app
  (see the [changelog](CHANGELOG.md)).

## What's new in 1.1

- **Fix the video**: rotate and mirror phone videos, crop black borders
  (detected for you), brightness/contrast/saturation, noise reduction,
  deinterlacing, and a **blurred background** behind vertical videos — with a
  live preview framed like the disc.
- **Join videos** into one episode (camcorder parts, a day of phone clips),
  with a chapter at the start of each.
- **Chapters at scene changes**, found automatically.
- **Test the quality** before producing: 10 seconds encoded exactly as on the
  disc, side by side with the original, with a plain verdict.
- **15 menu templates** (wedding, birthday, travel, sports, holidays, old film,
  nature, documentary, kids, elegant…), each with its own colours and
  decoration.
- **Case cover and disc label** to print at real size (300 dpi PNG or print).
- **Notice when done** (sound and taskbar), optional **shut down when done**.
- **Relink moved videos**: missing files are marked and found again in their
  new folder.
- **About 5× faster DVD encoding** with the same quality, plus bug fixes found
  by a full walkthrough (interlaced videos with FFmpeg 9, new projects, CLI
  menus…).
- **FreeBSD**: prebuilt command-line tool in every release.

## What's new in 1.0

- **A new interface.** Light and dark themes that follow your system, a native
  menu bar, a toolbar, a status bar and compact, consistent panels.
- **Easier first steps.** Kinodisc downloads and verifies FFmpeg and DVDAuthor
  for you on Windows; an empty project tells you what to do first.
- **Undo/redo, autosave and recovery**, drag-and-drop of files and projects.
- **Real text on menus.** Titles and text objects are drawn and burned (they
  used to vanish); a font picker with live previews, colour palette and sizes.
- **Smart guides, alignment and a right-click menu** in the menu editor.
- **Several discs at once**: split a long project across discs or make one
  disc per episode; or write a VIDEO_TS/BDMV **folder** instead of an ISO.
- **Scene menus** generated from your chapters.
- **Photo slideshows** with cross-fades and music, added as an episode.
- **Disc inspector**: see what is on an ISO or VIDEO_TS/BDMV folder and import
  an unencrypted disc back as episodes.
- **Blu-ray episodes return to the menu** when they end (per-episode
  playlists) and chapter marks are now correct without tsMuxeR.
- **Faster DVDs**: episodes are encoded in parallel (about 40 % faster on a
  typical multi-core PC).
- **Hardened** against being used as a springboard by malware (see
  [docs/security/2026-11-review.md](docs/security/2026-11-review.md)).

Full list: [CHANGELOG.md](CHANGELOG.md).

## Screenshots

| | |
|---|---|
| ![Welcome](docs/screenshots/01-welcome.png) | ![Help guide](docs/screenshots/03-guide.png) |
| Welcome screen with the recent projects | The help guide that opens the first time |
| ![Videos](docs/screenshots/04-videos.png) | ![Preview](docs/screenshots/05-preview.png) |
| Frame-accurate trim, sound wave and chapters | Try the disc with a remote |
| ![Audio and subtitles](docs/screenshots/06-audio-subtitles.png) | ![Produce disc](docs/screenshots/07-production.png) |
| One row per audio and subtitle track | ISO, folder or burning, with the options of your disc |
| ![Picture](docs/screenshots/09-picture-fixes.png) | ![Try quality](docs/screenshots/10-quality-test.png) |
| Rotate, crop, colour, noise, blurred sides | Original and disc on one picture, with a slider |
| ![Templates](docs/screenshots/11-templates.png) | ![Space and quality](docs/screenshots/12-space.png) |
| Menu templates by kind | Each episode's share of the disc |

<p align="center"><img src="docs/screenshots/08-light-theme.png" alt="Light theme" width="80%" /></p>

## What it makes

| Disc | Video | Menus |
|---|---|---|
| **DVD-Video** (DVD-5, DVD-9 with layer break) | MPEG-2, two-pass, PAL/NTSC, 4:3/16:9 | Static and animated, subpicture highlights |
| **AVCHD** on DVD media | H.264 720p/1080i/1080p, AVCHD 2.0 50/60p | HDMV Interactive Graphics |
| **Blu-ray** (BD-25, BD-50) | H.264, smart stream copy of compatible files | HDMV Interactive Graphics |

Also: up to 8 audio tracks (AC-3) and 32 subtitle tracks per DVD title, SRT/ASS/VTT
subtitles rendered natively, PGS pass-through on Blu-ray, region codes, player
presets (PS2, PS3/4/5, old DVD players), Play All, scene menus, intro clips,
a structural verifier that checks every image before burning, and native
burning on Windows (IMAPI2), Linux/FreeBSD (growisofs/xorriso) and macOS.

## Install

Download the installer for your system from the
[releases page](https://github.com/Nicolasalucin/kinodisc/releases):

| System | Files |
|---|---|
| Windows 10/11 (64- or 32-bit) | `.msi` or `-setup.exe`; portable CLI |
| Linux x86_64 | `.AppImage`, `.deb`, CLI tarball |
| Linux i686 | CLI tarball |
| macOS (Apple Silicon / Intel) | `.dmg`, CLI tarball |
| FreeBSD x86_64 | CLI tarball; desktop app from source |

Each release includes `SHA256SUMS.txt` to check the downloads.

### macOS: opening it the first time

Kinodisc is not signed by Apple yet, so macOS blocks it the first time you open
it: it says the developer cannot be verified, or even that the app "is damaged"
(it is not). You unblock it once:

- **macOS 15 (Sequoia) or later:** open Kinodisc, close the message and go to
  **System Settings › Privacy & Security**; at the bottom press
  **Open Anyway** and confirm.
- **macOS 14 or earlier:** in Applications, right-click (or Control-click)
  Kinodisc, choose **Open**, and press **Open** again in the message.
- **If it says the app is damaged:** in Terminal type
  `xattr -dr com.apple.quarantine /Applications/Kinodisc.app` and open it again.

### Video tools

- **Windows:** nothing to install. On first start Kinodisc offers to download
  FFmpeg and DVDAuthor (about 120 MB), checks their SHA-256 and keeps them in
  your user folder.
- **Linux:**
  ```bash
  # Debian / Ubuntu
  sudo apt install ffmpeg dvdauthor dvd+rw-tools xorriso
  # Fedora
  sudo dnf install ffmpeg dvdauthor dvd+rw-tools xorriso
  # Arch
  sudo pacman -S --needed ffmpeg dvdauthor dvd+rw-tools libisoburn
  ```
- **macOS:** `brew install ffmpeg dvdauthor`
- **FreeBSD:** `pkg install ffmpeg dvdauthor dvd+rw-tools xorriso`

Status bar › *Tools* shows what is installed and what is missing.

## Quick start

1. **New project** → choose DVD or Blu-ray/AVCHD.
2. **Import videos** (or drag them onto the window): each one becomes an episode.
3. Trim and add chapters in **Videos**; set languages in **Audio and subtitles**.
4. In **Menu**, pick a template, add a title, adjust buttons and fonts.
5. Try it in **Preview** with the virtual remote.
6. **Produce disc**: ISO, VIDEO_TS/BDMV folder, several discs, or burn directly.

Step-by-step guides: [English](docs/USER_GUIDE.md) · [Español](docs/GUIA-DE-USO.md).

## Command line

`kinodisc-cli` uses the same engine as the app, for scripts and batch work:

```bash
kinodisc-cli doctor                                  # tools and versions
kinodisc-cli toolchain install all                   # verified downloads (Windows)
kinodisc-cli render project.json -o out --folder     # ISO + VIDEO_TS/BDMV folder
kinodisc-cli render project.json --encoder cpu-slow  # H.264 encoder (auto, cpu-fast, cpu-medium, nvenc…)
kinodisc-cli render project.json --cpu background    # processor use (background, balanced, full)
kinodisc-cli project new disc.json episodes/ --mode avchd --template compact-index
kinodisc-cli project intro disc.json intro.mp4        # intro when the disc starts (--idle-only)
kinodisc-cli project menu disc.json --idle intro --idle-seconds 90
kinodisc-cli project subtitles disc.json subs/       # .srt matched to episodes by name
kinodisc-cli project gop disc.json 2                 # AVCHD/Blu-ray GOP (1, 2 or 3 s)
kinodisc-cli project passes disc.json full           # DVD: slower first pass (default: fast)
kinodisc-cli project bitrate disc.json 3 4500        # fixed video rate for episode 3 (auto: shared)
kinodisc-cli project menu disc.json --none          # no menu: the disc starts and plays on by itself
kinodisc-cli project picture disc.json all --preset vhs  # tape capture settings (not measured to improve)
kinodisc-cli split project.json --per-episode        # one project per disc
kinodisc-cli scenes project.json                     # add scene menus from chapters
kinodisc-cli template project.json multi-page-tv-grid  # apply a menu template (--list)
kinodisc-cli chapters project.json --scenes          # chapters at scene changes
kinodisc-cli join part1.mp4 part2.mp4 -o joined.mp4  # several clips into one video
kinodisc-cli slideshow photos/*.jpg --music song.mp3 -o out
kinodisc-cli inspect disc.iso --import imported/     # what is on a disc
kinodisc-cli batch queue.json --resume               # many discs in a row
kinodisc-cli verify out/disc.iso --deep              # structural check
kinodisc-cli burn out/disc.iso --device /dev/sr0
```

## Build from source

```bash
cd apps/desktop && npm ci && npm run tauri build     # desktop app
cargo build --release -p kinodisc-cli                # CLI
```

Rust (stable) and Node.js 22 are required. Engineering notes for contributors
and AI agents: [AGENTS.md](AGENTS.md).

## Privacy and security

Kinodisc works offline. It only connects to the internet to download the
video tools when you ask (pinned, checksummed files) and, at most once a day,
to ask GitHub whether a newer Kinodisc exists — nothing about you is sent, and
it can be turned off in Help. It never
runs programs from the current folder, refuses tools that were modified after
download, and opens only the files you choose.

## Acknowledgements

Thanks to these community members for finding bugs and suggesting improvements:
**OhItsStefan**, **Infinite_Silver483**, **Narrow-Chard4152**,
**Mirandopacuenca67**, **Carllito7** and **SpaceAce242**.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE). FFmpeg and DVDAuthor are
separate programs under their own licences.

## Disclaimer

Kinodisc is provided "as is", without any warranty (see sections 15 and 16 of
the [LICENSE](LICENSE)). The author is not responsible for discs that are
damaged, burned incorrectly or that do not play, for wasted blank media, or for
any loss of data. Burning depends on your drive, the discs and the player.
Check the image or the disc folder before you burn it, and keep your original
files.
