# Changelog

## 1.3.9 nightly.4 — not published yet

Kinodisc's own DVD authoring, a first experimental step away from DVDAuthor, and «Intro and credits» from the chapters a video file marks.

Episodes
- **Intro and credits from the file's chapters.** Many files from streaming services mark the opening and the ending as chapters, often without a name. «Intro and credits» (and `project detect-intro`) now also reads them: a chapter named «Opening», «Ending», «Credits» and the like, or an unnamed chapter of 75 to 100 s right before or right after the longest one (the story). The sound still comes first; the chapters fill in what it did not find, and the list says «from the file's chapters». So it also works on a single episode, or on episodes of different series. The same rules apply: an intro is cut only when it starts within 15 s, the credits to the end of the video. Measured on four episodes from streaming services (m-139int2, compared with a reading by eye to 0.5 s): from the chapters, one episode of each of three series got its ending to the frame and, where the opening starts the episode, its opening too; an opening after a scene was correctly left uncut, and a 124 s chapter with a scene and the opening together was not taken for an intro. By sound, two episodes of one series got their shared opening within 0.6 s and their ending within 0.1 s; the 37 s before that opening are a narrated prologue the two episodes share, with the staff names on screen, and go with it.
- **What follows the credits is pointed out.** When more than 15 s come after the ending (the preview of the next episode, or a scene), the list says «After the ending there are … more (a preview or a scene): check it», and `detect-intro` says it too; the cut still runs to the end, as before, and the box can be unticked. In the measurement, 47 s came after one ending (a dialogue scene and the end cards).
- «1 episode with sound» in the singular.

Fixes
- A copy of a copied menu button is numbered («Play (copy) 2») instead of stacking «(copy) (copy)».
- `project menu --template` on a disc without a menu drops the menus `--none` had kept.

Linux
- Flatpak (test package): the nightly.3 build stopped at DVDAuthor (the unpacked source had no usable `configure`); it is now regenerated as in the Windows build of DVDAuthor. x264 and FFmpeg already built there. Still not built on this PC.

DVD-Video
- **Own DVD authoring (experimental, off by default).** «DVD authoring: DVDAuthor / Own (experimental)» in the disc settings, and `project dvd-authoring <json> own|dvdauthor`. Kinodisc then writes the DVD structure itself: the navigation data inside the video (sector numbers, times, the search table of each chapter, the first audio pack), one chapter per cell, `VIDEO_TS.IFO` and `VTS_01_0.IFO` with their backups, and VOB files under 1 GiB. For now it makes discs without a menu, an intro or subtitles; any other disc still goes through DVDAuthor, and the log says why. DVDAuthor stays the default.
- Checked on this PC: a two-episode NTSC 16:9 disc without a menu made by the command line passed the built-in verifier (21 checks, none failed), Kinodisc's disc reader listed both titles, and FFmpeg's DVD-Video reader (libdvdread and libdvdnav) read their chapters and played them to the end, the jump from the first title to the second included. Later checked by the command line (rel-139n4a-a): NTSC 4:3 and PAL 16:9 discs, a 24-minute episode, and a title that runs from one VOB file into the next at 1 GiB, each passing the verifier and read to the end by FFmpeg's DVD-Video reader, with DVDAuthor never started. Not tested: any DVD player, a PS4, 5.1 audio, half resolution, a single title larger than 1 GiB.

## 1.3.9 nightly.3 — 2026-12-08

A pop-up menu on AVCHD and Blu-ray discs (experimental), and a test Flatpak for Linux.

Linux
- **Flatpak (test package).** The release now tries to build `kinodisc-<version>-x86_64.flatpak` with Kinodisc, FFmpeg with x264 and DVDAuthor 0.7.2 inside, and attaches it to the release when the build works. It does not include the burning tools: make an ISO and burn it with another program. It is not on Flathub. This package was written on Windows and has not been built yet; if it is missing from the release, its build failed. The source code it downloads is pinned: x264 to one commit of its «stable» branch, FFmpeg 7.1 to the commit of its tag, DVDAuthor by checksum; the Flatpak runtime follows its branch.

Discs
- **Pop-up menu (experimental, off by default).** «Pop-up menu» in the disc settings of an AVCHD or Blu-ray project with a menu, and `project menu <json> --popup on|off`: while an episode plays, the remote's pop-up menu key shows «Menú», «Anterior», «Repetir» and «Siguiente» over the picture. The menu travels inside the episodes' own stream, one per episode. Checked on a three-episode 720p Blu-ray: the built-in verifier passed, and the stream carries three pop-up compositions at the three episode starts, with 3, 4 and 3 buttons. Not every player has a pop-up key.

Fixes
- **«No menu» no longer loses the menus.** Since nightly.1, the menus of a disc set to «No menu» were kept only while the project was open: saved and reopened, «With menu» brought back an empty main menu. They are now kept in the project file (`hiddenMenus`, also with `project menu --none`) and come back with «With menu».
- Menu templates keep every button inside the TV's action-safe area: with three episodes, the default «Cinema tickets» put the third card past it on a DVD, and the «Extras» link could sit past it too. Cards and decorations of a template can move a few pixels inward (at most 8 px for a card and 14 px for a decoration in the QA measurement). A new test checks the 24 templates with 13 episode counts from 1 to 30, in 4:3 and 16:9. A menu made before keeps its places until the template is applied again.
- «On how many discs?» shows the same video rate as the plan (it showed the shared rate, 9800 kb/s, where the plan said 9788).
- Intro and credits: the note says that a cut at the start leaves only the intro unmarked, and a cut at the end only the credits. While the search runs, the window says it can be closed when it is done, and «Close» in the modern window waits too.
- `project detect-intro --apply` run a second time says that nothing was left to cut; a test now covers what `--apply` cuts and keeps.
- `project show` lists each episode's trims; `split --compare` says when more discs were asked than it can compare.
- «Maximum» and «Normal» compression say that they change the encoder in the advanced options.
- «Add button» and «Duplicate» give the same message when the menu is full, in one place (the menu editor's own line in both interfaces, not a toast or the header alert), and it goes away when you leave the screen.
- «Add button» finds any free place inside the action-safe area, and a smaller size when the usual one does not fit: it only tried ten places of a fixed grid, so a DVD menu with three template cards refused a button with room to spare. «Duplicate» also keeps the copy inside the safe area and off the menu title (a copy could land on the title).
- Adding a chapter where one cannot go says why (inside the chosen part, more than 1 s from another chapter, before the last half second).
- On an NTSC DVD without 24 fps videos, the frame-rate choice says why it is off.
- `render` on the command line says when the pop-up menu went on the disc, and prints the warnings that were only in `render.json` (such as a pop-up menu left out of a disc without a menu).
- The pop-up menu choice reads «No / Yes» in both interfaces (the classic one said «Yes (experimental)»; the hint says it is experimental).

Not tested yet: the pop-up menu on any player (a PS4 included), with a remote, and with subtitles on the same disc.

## 1.3.9 nightly.2 — 2026-12-07

New menu templates and every older one redrawn, a choice of how many discs a project goes on, and finding the intro and the credits a season repeats.

A new app icon (a disc with a film strip), in the app, the installers and the website.

Menu templates
- **Six new templates after real objects**: a cinema with curtains and a marquee, a film strip, photos pinned on a cork board, a birthday with bunting and balloons, a travel postcard, and wedding stationery.
- **The eighteen older templates are redrawn**, each after an object instead of dark rounded cards: cinema tickets, a TV guide page, a book's contents, a teletext page, a Swiss poster, an envelope with a wax seal, sprinkles, a map with luggage tags, a football pitch, a beach, a silent-film intertitle, a field notebook, a newspaper, a chalkboard, art deco, a cassette label, a library card and a station departures board. Their ids, columns and rows are the same as before (the names shown in the list changed to the object each one draws), so projects that use them open as they were; applying one again gives the new look. The teletext page has no thumbnails now, as a teletext page had none.
- Menu shapes can now be ellipses and triangles, with rounded corners, a gradient, a stripe or dot texture, a dashed outline, a soft shadow and transparency. The app, its discs and the command line draw them with the same rules (the six new templates drawn by both, once: 0.5 to 1.1 % of the pixels differ, mostly because the app's text comes out a little wider).
- «Paper» cards: a template can draw its episode cards square, opaque and without the grey outline. Projects made before keep their cards as they were.
- On HD menus the name under a thumbnail had a strip sized for a DVD menu, so long names shrank to small text; the strip now grows with the menu's height (DVD menus are unchanged).

Discs
- **«On how many discs?»** In the produce window, «Choose how many» lists the plan for 1, 2, 3… discs, with the video rate each one gets, and splits the episodes evenly. Command line: `split <json> --discs N` and `split <json> --compare [N]`.

Episodes
- **Intro and credits.** «Intro and credits…» (in Videos, and in the classic trim panel) compares the sound of each episode with the one before and the one after and lists the passages they share. The intro is offered for cutting when it starts in the first 15 s of the episode; an intro cut starts at the very beginning, so what comes before it (at most 15 s) goes too. The credits are offered when they end at most 4 minutes before the end, and then the cut runs to the end, with the preview of the next episode. Anything else is only shown (an intro after an opening scene cannot be cut: a trim only removes the start or the end of a video). Nothing is cut until you press «Cut the marked ones», and Undo brings it back. An episode that already has a trim is left unmarked, and the command line's `--apply` never replaces one. Command line: `project detect-intro <json> [--apply]`. It uses its own sound fingerprint and needs nothing besides FFmpeg. Measured on 14 episodes of an anime series (two seasons, one run each, against where the two neighbouring episodes' sound matches): every intro found, 13 of the 13 that could be checked within 1 s at both ends; every credits sequence found, the start within 3 s on 14 of 14 and within 1 s on 8; no wrong cut offered; about 7 seconds for six episodes. Chromaprint's method, written in Rust and measured the same way, ended every intro 1.5 to 2.2 s late and offered one credits cut 3 s early, so it was not kept. No series with the intro at the very start was measured, so cutting an intro has not been tried on real episodes.

Fixes
- `verify --json` of a data disc: the «no VIDEO_TS or BDMV» check now reads `skipped` with severity `info` (it read `fail` and `error` while the verdict was `pass`).
- The planned size of an HD disc («up to N MB») now counts the menus, the intro and the disc's structure, not only the episodes: a BD-25 with a few seconds of video came out at 5.4 MB with 3.9 MB planned.
- A 1080p Blu-ray at 25 or 29.97 frames (recorded as PsF) said the graphics card was not used because the disc «is interlaced»; the log now says what PsF is.
- The queue named a project saved as `name.kinodisc` `name.kinodisc.iso`; it is `name.iso` now, as for `.json` projects.
- «Join videos» says that added videos are sorted by name and that the arrows change the order; on a DVD project, «Join videos» and «Photo slideshow» say the video is made in HD and converted when the disc is produced.
- «Data disc» says why spaces in the label turn into «_».
- The size lines of a render say where each figure comes from: «Expected space on the disc after the first pass: about …» at the start, and at the end the command line's «the plan, worked out before encoding, expected …» (it said «up to», but on a tiny disc encoded on the CPU the image came out 1 to 5 % bigger than the plan).
- «Import from file» (chapters) is now «Import from the video»: it never opened a file, it takes the chapters the video already has; the message when there are none says so.
- Classic interface: the disc settings pop-up and the menu templates drop-down close with Escape, and the templates drop-down has a close button.
- The produce window remembers the H.264 encoder chosen in the advanced options (only «Maximum» compression was remembered; any other choice went back to «Automatic» when the window was opened again).
- «Shut down the computer when done» says, once ticked, that the computer shuts down 60 s after a disc made without errors and that it can be cancelled until then.
- The GOP (seconds between full pictures, HD discs) is chosen only in the produce window's advanced options: the classic properties panel had a second selector for it. «Try quality» can still apply a GOP it compared, and now says where it is changed.
- «No free space left with the 4 px minimum gap» (adding or duplicating a menu button) now reads «There is no room on this menu for another button without touching the others».

Not tested yet: the new and redrawn templates on a real player and a TV; cutting an intro that opens the episode, on a real series.

## 1.3.9 nightly.1 — 2026-12-07

Discs without a menu on DVD too, a fixed rate per episode, seasons with different subtitle tracks on Blu-ray and AVCHD, moving photo slideshows and a picture preset for tapes.

Discs
- **No menu.** A DVD can now have no menu, like AVCHD and Blu-ray: the disc starts the first episode by itself (after the intro, if there is one), plays the episodes one after another and stops after the last. «Disc menu: With a menu / No menu» in the disc settings (and the classic header); `project menu <json> --none` on the command line, `--template` to give it a menu again.
- **Fixed rate per episode.** «Fixed» next to Low/Medium/High in Space and quality gives an episode its own video rate in kb/s (like every rate, a ceiling: a video that is easy to compress uses less); the other episodes share what is left of the disc. A rate above the disc's maximum is lowered and said. Command line: `project bitrate <json> <N> <kbps>|auto [--peak <kbps>]`. The project file already had a place for it, but nothing read it.
- **Blu-ray and AVCHD subtitles go by position**, like the audio already did: each episode's first subtitle track goes to the disc's first subtitle stream, and so on; an episode without a track there leaves the stream empty while it plays. Until now the subtitles were left out of the whole disc unless every episode had the same tracks, and which episode came first changed the result. A stream whose episodes use different languages is named after the first one, with a warning.
- A new HD project asked for in PAL stays PAL (25 frames per second; 50 for 720p). The command line used to make it NTSC without saying so; it now refuses 480i in PAL and 576i in NTSC.

Encoding
- **Suggestions with a button, never a change by itself.** On an HD disc that limits the quality (or whose episodes have a low fixed rate), the produce window suggests a full picture every 2 or 3 s instead of every 1 s (in earlier tests about 5 % and 7 % fewer bits on film, 15 % and 20 % on animation, for the same quality; both are outside the Blu-ray standard, 3 s is experimental). Under 1300 kb/s on 1080 lines it suggests 720p: with x264 on two clips of 60 and 75 seconds (anime and CG), 720p scored 0.8 and 2.8 VMAF points more at 1000 kb/s; at 2000 kb/s 1080p was 1.5 points ahead on the anime clip and the two were even on the CG clip (0.01 points). Single runs.
- **«Automatic» encoder on low-rate HD discs.** On the test PC's graphics card (AMD) the H.264 encoder landed 9 % under to 66 % over the asked rate at 1000-2000 kb/s, and 6 to 7 % under at 3500-8000 kb/s (clips of 60 and 75 seconds; on a 20-second clip it went 7.3 % over at 4000 kb/s and 5.7 % over at 5000 kb/s); x264 in two passes stayed within 1 % on the 60- and 75-second clips (1.8 % under at 4000 kb/s on the 20-second one). «Automatic» now keeps a disc whose episodes get less than 3500 kb/s on x264, and the log says so. A graphics card chosen by name is still used. Other graphics cards (NVIDIA, Intel) were not measured.
- The command line prints which H.264 encoder made the disc, and why the graphics card was not used when it was not (a low rate, a full disc or fixed rates, or an interlaced disc, which the card cannot write).
- `plan` prints the average of the rates the episodes are given, weighted by length (ceilings, like every rate; it printed the disc's maximum when every episode had a fixed rate), and `project bitrate` says at once when a rate is above the disc's maximum.
- `project new --mode dvd` refuses `--resolution` (it was dropped without a word: a DVD's picture size comes from NTSC or PAL).
- x264's two-pass statistics files no longer stay in the output folder of an HD disc.

Picture and slideshows
- **«VHS tape / old camcorder»** in the picture window and `project picture <json> <N|all> --preset vhs`: keeps the interlacing, light noise reduction, at least 8 lines cropped at the bottom (head-switching noise) and high priority. These are existing settings chosen together; it is not measured to improve the picture.
- **Moving photos in slideshows** (off by default): a slow zoom and pan on each photo, gentle (8 %) or strong (18 %), always the same way for the same photo order. `slideshow … --motion none|soft|strong` (none is the default).

Messages
- A Blu-ray is called Blu-ray, not AVCHD, in the produce result, the plan, the preview, the map and the command line's plan and render. A disc read from outside (`inspect`, `verify`, the disc inspector) still says «Blu-ray o AVCHD»: both use the same structure.
- The log says at the encode step when «Copy» was refused for an episode (the reason stays in the plan's warning).
- A subtitle line in italic or bold whose font has no such face on the computer is drawn regular, now with a warning.
- `verify --strict` says that a warning is what made it fail.
- The produce window's average video rate, the quality word and the classic panels count each episode's real rate, fixed ones included (a disc of 1000 kb/s episodes read 38,000 kb/s).
- Space and quality says «up to N kb/s» for an episode at the disc's maximum: an easy video uses less (on a short test disc the table used to show the maximum as if it were the episode's rate).
- Full-screen and thumbnail messages in plain words: «Thumbnail» on the last frame of a video takes that frame instead of failing, and a refused full screen says so in the app's language instead of the browser's English text.
- In the app, importing a video that is already in the project, from its own folder, no longer adds it twice (the command line's `project add` still does); an automatic set of chapters says how many chapters it replaced and that Undo brings them back.
- Accessibility: windows open at the top and give the focus to a control in view, section headings are in order, and dialogs no longer repeat the page's banner and footer landmarks.
- The 1.3.8 note on log translations counted the lines seen on six test discs; a check now compares every translation template with the lines the engine can write, in both directions, and runs with the translation check.

Not tested yet: every item above on a real player; the slideshow motion's speed and look; subtitles by position on a PS4.

## 1.3.8 nightly — 2026-12-04

Burning on Windows, the disc in the burner, subtitle looks, MPEG-2 copied as it is on DVD, and a progress window when a `.kinodisc` is opened.

DVD-Video
- "Copy without re-encoding" in an episode's Video setting. A DVD-ready MPEG-2 (Main Profile @ Main Level, yuv420p, 720 or 704 wide at the DVD's height, the disc's frame rate and aspect) goes on the disc as it is, byte for byte. Its headers are read when the file is added, so the plan already says when a copy will be refused; when the disc is made, the copied stream is checked again (video buffer at most 1,835,008 bits, declared peak 9.8 Mb/s, GOP at most 36 fields in NTSC and 30 in PAL, coded frame rate). A stream that breaks them is encoded in two passes, and the log says why. Measured: copies of 720- and 704-wide NTSC files, and refusals for a long GOP, a large buffer and a high peak.
- With the default choice («Re-encode in two passes»), the plan notes when an MPEG-2 could be copied; by default a DVD is still encoded in two passes.
- verify: a new DVD-VIDEO-VBV rule warns when a title's MPEG-2 asks for a larger video buffer than the DVD allows.

Burning
- The produce window reads the disc in the burner (the drive list always said "no disc", so it asked for a blank that was already there). Found and confirmed by the owner on a Windows PC with a DVD burner.
- AVCHD on a DVD-5 blank: the plan counts the fill against the blank that was read. Not tested: Blu-ray with a read blank, and the window saying "disc full" from 99.5 % (added because the owner's slightly smaller DVD-R was full while the window said 98.5 %).
- Windows: when the burner search fails, the produce window says why instead of "No optical drives were detected", also in "ISO only"; a "Refresh" button under it searches again. A burner whose drive letter IMAPI2 does not report is looked up through its `\\.\CdRomN` device.
- Command line: the help names bundles `.kinodisc`, the extension the app opens.

Subtitles
- "How the subtitles look" sets the typeface, bold, italic, shadow, letter and outline colours and outline thickness (until now only size and position). Lines marked italic in the subtitle file are drawn in italic.

Projects
- Opening a `.kinodisc` shows a progress window while it unpacks (size done and total, the file, the time left, Cancel), and the project opens only when every file is written and checked. The owner had reported the app looking frozen for minutes with an 11 GB package.

Other
- Spanish messages write decimals with a comma (2,1 %, 0,07 GB, 29,97 imágenes por segundo), and singular forms with one.
- Accessibility: the disc settings button is named by the text it shows; window title bars and headings no longer repeat page landmarks.
- On six test discs in Spanish, 24 engine log lines matched a translation template in the app (0 unmatched; stage labels and warnings are not counted here), and each of those templates has an English value; lines printed by dvdauthor and spumux are not translated. The HD first-pass and encode lines no longer name AVCHD on a Blu-ray.

Not tested: no burner, blank disc or disc player was used in QA (discs were checked with the built-in verifier). Not tested at all: the IMAPI2 and `\\.\CdRomN` messages, Refresh after connecting a burner, «disc full» from 99.5 %, Erase disc; copies in PAL, at 23.976, in 4:3, with a trim or picture fixes, on a half-resolution disc or inside a full disc; the coded frame-rate refusal, and a file that breaks the buffer or peak only after its first minute; the effect on the disc of the typeface, bold, shadow, colours and outline thickness; the copy note on screen (checked in the plan output); the burn speed, job time and PSNR texts. The progress window was tested in the app on an earlier 1.3.8 build (a 1,133,658,770-byte package, once to the end and once cancelled at 40.6 %, which left the folder empty); its text changed after that test.

## 1.3.7 — 2026-12-01

The first normal (not nightly) release since 1.2.6. It gathers everything of the 1.3 versions published as nightlies (listed below) with a new interface on top.

### Since 1.2.6, in short

Interface
- A new interface, redesigned screen by screen, in dark and light; the old one stays under View › Interface › Classic.
- A help guide that opens the first time, one step per stage of a disc (F1 opens it again).
- A new edit screen: frame-accurate timeline with zoom down to single frames, sound wave, level meter, picture kind (I/P/B) and chapter flags.
- Media as cards or as a table; the episode in its own column; a "Picture" window with the frame as the disc will show it.
- Menu editor in four tabs; menu templates grouped by kind, including three for long series (12, 18 and 24 episodes a page).
- Audio and subtitles, and space and quality, as tables; a preview with a large TV and a drawn remote.
- Produce disc in three columns, with only the options of the project's kind of disc; New project asks only for the kind of disc and its format.
- Try quality with a slider and several picture filters at once; the queue and the history in one Jobs window; disc tools grouped by task.
- The frames per second of each video in the media list; a disc bar that fills as the disc does.

Disc size and picture quality
- Discs fill to 99.4 to 99.7 % in one encode (the target is 99.9 %): every first pass runs first, the space is shared by how hard each episode is, and each finished episode corrects the ones still to come (99.70 % and 99.41 % on two full test discs).
- With a burner, the produce window reads the blank disc's real size and fills it; it warns before burning when the disc is too small, full or closed.
- H.264 (AVCHD, Blu-ray): two passes, B-frames, up to 4 reference frames, content type (film, animation, grain), GOP of 1, 2 or 3 seconds, and "Compression: Maximum" (x264 veryslow: on two test excerpts, 8 to 12 % fewer bits than "CPU fast" for the same quality, at 2.2 to 2.7 times the time).
- DVD: a 24-picture film on an NTSC DVD is stored as 24 pictures with repeat flags (3 to 7 % fewer bytes for the same quality in our measurements); full picture width kept down to 1000 kb/s; pictures resized once to the exact disc frame; easy video (animation) uses more of its planned rate on a DVD (1.3.4).
- Colours: the disc uses the colour coding of each video (BT.601 or BT.709) and converts full-range video; HD menus and slideshows in BT.709.
- Subtitles in the picture on AVCHD and Blu-ray, for players that show no subtitle track.
- 5.1 audio imported at 384 kb/s and mixed down to stereo without clipping; a track that is stereo in any episode is stereo in all.

Discs
- AVCHD and Blu-ray discs are always built by Kinodisc's own muxer; tsMuxeR is never used.
- Intro video and "if nobody chooses" (stay, play all, intro and back) on every format; episodes go on to the next one.
- Animated episode thumbnails on menus, each showing its own cut.
- The verifier reads the DVD's video (rate, GOP length, field order).
- The CLI can build a whole disc: `project new`, `project add`, `project menu`, `project gop`, `--help` on every command.

Fixed (many of them also in 1.2.6)
- Subtitles on AVCHD and Blu-ray did not show on a PS4 (each subtitle went in one big packet; now one piece per packet, as disc muxers do), came early, and «on at the start» did nothing; HD titles began 1.4 s early and lost their last 1.4 s.
- DVD audio channels declared from the first episode only; 5.1 downmix clipping.
- A DVD with an episode cut at its start could fail; pictures imported as zero-length videos; duplicated button names.
- "Fill, cropping" on DVD distorted the picture; 16:9 DVDs had a black column at the side.
- AVCHD and Blu-ray discs with a menu failed when tsMuxeR was installed (1.3.0); animated DVD menus could stop near their end.
- A render that cannot find a file now names it before encoding; a trim that leaves no video is stopped before encoding.

Not tested: real DVD and Blu-ray players beyond the owner's PS4 and one DVD player, burning with a real burner, and the look of the interface on Linux and macOS.

**A new interface.** Every screen of the app was redesigned, one at a time, and each design was chosen by the project owner from three. The interface of 1.3.6 is still there: View › Interface › Classic switches to it, and back.

### Added

- **The modern interface** (the default): a top bar with the stages of a disc (Videos, Menu, Audio and subtitles, Space and quality, Preview, Produce disc), a bar at the bottom that fills as the disc does (used, capacity, length and quality), and a status line with the tools, the jobs and the language. Dark and light themes. The Inter typeface is bundled with the app (OFL-1.1) instead of the fonts of each system. Only Windows was looked at; Linux and macOS were not.
- **A new edit screen**: the picture with a two-bar sound level meter, transport keys, the step (frame, second, minute), and a clock with the frame number and the kind of picture under the playhead (I, P or B, read with ffprobe); lanes across the whole window with a ruler, the picture strip with the cut points, the sound wave and the chapter flags; zoom from the whole video down to single frames, with the playhead kept in view. On four test videos (MPEG-2 in Matroska, MPEG-2 program stream, a program stream with key pictures 3 s apart, H.264 in MP4), the picture kind matched ffprobe's reading of the whole file at every one of their pictures.
- **Media as cards and as a table**: the media column shows the files as cards; the library shows one row per file with its kind, picture size, pictures per second, length, size and what the project uses it for.
- **The episode column and the "Picture" window**: title, cut, scaling, video mode on HD discs, AC-3 rate, what happens at the end, thumbnail and chapters; orientation, borders, brightness, contrast, saturation, noise, interlacing and the sides of an upright video, with the frame as the disc will show it.
- **The menu editor in four tabs** (Button, Background, Sound, Animation), with the menus and what can be added on the left. **Menu templates by kind**: film and series, occasions, long series, basic layouts.
- **Audio and subtitles as a table**, one row per track, with the tracks over time under it.
- **Preview**: a large TV with a drawn remote, the focused button, the navigation warnings and a map of the disc to jump to any menu or episode.
- **Space and quality as a table**, one row per episode, with the disc's budget beside it.
- **Produce disc in three columns**: what to make and where, the disc and only the encoding options of that kind of disc, and the plan, progress and log. For Blu-ray and AVCHD, **"Measure the saving on this disc"** encodes 10 seconds of the chosen video with each encoder speed, content type and GOP length and says how many bits each saves for the same quality.
- **Try quality** compares the original and the disc on one picture split by a slider, and tries several picture filters at once (noise, deinterlacing, black borders, blurred sides, brightness, contrast, saturation) before applying them to the episode.
- **Jobs**: the queue and the finished jobs in one window, in two tabs.
- **Disc tools by task**: which discs can be made now, then converting the videos, building the DVD and burning, each with its programs.
- **"Not enough space on the disc"** when the image is bigger than what the blank disc in the burner has left: the burn stops before writing anything and says how big the image is, how much space the disc has and how much is missing (every system; it used to give the two sizes in bytes without an explanation). Before you start, the produce window now reads the disc in the chosen burner and shows what it is and how much space it has left, says when the planned disc does not fit or the disc is full or closed (and does not start), and says when the disc is of another size than the project (a dual-layer DVD in a DVD-5 project, for example) so you can change the capacity in "Disc settings". Not tried with a real burner.
- **Discs fill to 99.4 to 99.7 % in one encode (DVD, AVCHD and Blu-ray; the target is 99.9 %).** Before, a fixed 3 % reserve, 20 MB per DVD menu page and 20 kb/s per subtitle track were set aside, and the planned rate was the same for every episode; a 136-minute DVD came out at 92.3 %, and a short one at 55 % while the plan said 85.9 %. Now every episode's first pass runs first, the disc is shared by what each episode measured it needs (easy video that cannot use more bits gives them to the others), and the final passes run in disc order: what each finished episode really takes on the disc (the DVD program stream; on AVCHD and Blu-ray the episode packed as M2TS) corrects the rates of the ones still to encode. The real size of the DVD menus is counted; HD menus are estimated by kind of background. The disc never goes over its capacity: the last episodes keep a 0.5 % margin, since nothing comes after them. The plan's fill is now a share of the whole disc. Projects saved before keep working (their 99 % target and 3 % reserve are read as «fill the disc»); a lower target you set yourself is kept. Episodes whose new rate needs another DC precision redo their first pass. Measured on two full discs made with this code: a PAL DVD with twelve films (136 minutes, subtitles, animated menus) came out at 99.70 % of a DVD-5 (92.3 % before), and an AVCHD DVD-5 with eight feature films at 720p (nine menus, subtitles) at 99.41 %; both verified without warnings.
- **"Insert the blank disc to fill it completely"**: when you make only an ISO or a folder, the produce window asks for the blank disc in the burner, reads its real size and plans the disc to fill it; without a burner it says so and uses the standard size. Not tried with a real burner (this was written on a PC without one).
- **Subtitles in the picture (AVCHD and Blu-ray)**: a new column «In the picture» in Audio and subtitles (and `project subtitles --burn` in the CLI) draws a text subtitle track into the video of every episode, with the same look as the subtitle stream. It shows on any player and cannot be turned off. Useful on players that show no subtitle track; since the packing fix below, the owner's PS4 shows the normal subtitle tracks too (both turned on by hand and turned on by the disc).
- **Subtitle preview** in Audio and subtitles: a picture of the episode with a sample line where the subtitles will show and at their size, with the safe margin drawn; the letter size (3 to 8 % of the picture height), the position (bottom, centre, top) and, for lines at the bottom, their height from the bottom (1 to 40 %) are set there for the track in every episode. The preview uses the system's letters, so their shape can differ a little from the disc's; size and place follow the disc's drawing.
- **A help guide for the new interface** opens by itself the first time Kinodisc 1.3.7 starts: eight steps, one per stage of the top bar, each with a button that takes you there. It opens again with F1 or the "?" button. The classic interface keeps its own guide.
- **The GOP stays at 3 seconds at most.** The 3-second GOP was tried once by the owner on an AVCHD disc on a PS4 and looked smooth; its texts now say so (other players are still untested). Longer GOPs were measured and left out: at the same bitrate, 4 to 20 seconds gave no measurable quality gain over 3 seconds (at most +0.02 VMAF NEG on a 60-second film excerpt, and no trend on a dark, misty scene at 283 kb/s), while fast-forward jumps further and a read error lasts longer.
- **New project asks only for the kind of disc and its format**; everything else about the disc is in "Disc settings", the one place where it is set.

### Fixed

- **Subtitles on AVCHD and Blu-ray discs did not show on a PS4.** FFmpeg packs a whole subtitle (all its pieces) in one packet of the disc's stream; disc muxers put each piece in its own packet. The owner's PS4 showed none of our subtitles, and showed the same subtitles, byte for byte, packed one piece per packet by tsMuxeR. Kinodisc now repacks the subtitle streams itself after FFmpeg (own code; tsMuxeR is still never run). On the owner's PS4, a Kinodisc AVCHD disc now shows its subtitles, turned on with OPTIONS and turned on by the disc (2026-11-30). Earlier versions had the same defect.
- **"Subtitles on at the start" did nothing on AVCHD and Blu-ray discs.** The track was only flagged, and the disc never turned the subtitles on: that was left to the player. Each episode whose subtitle track is marked to show at the start now turns it on with a disc command when it starts; the others leave the viewer's choice as it is. Earlier versions had the same defect.
- **The last subtitle line of an AVCHD or Blu-ray episode could stay on screen over the next one**: a line running past the end of the episode lost its clearing. Lines are now cut 100 ms before the episode ends.
- **Subtitles on AVCHD and Blu-ray discs were shown early.** Each episode's subtitles were shifted earlier by the time of its first line (81.7 s in a film whose first line comes at 1:21), because FFmpeg moved the start of the subtitle file to zero. And only the first line opened a subtitle "epoch": every later line changed the window, the colours and the picture inside it, which a hardware decoder does not take (on a PS4 the track could be selected and no text appeared). Now the subtitle stream starts at zero with an empty set, and every line is a complete set of its own. Measured on test discs: 42 lines of two films land at their exact time (0 ms off). Not seen on a player other than the owner's PS4 (see the packing fix below). Episodes with subtitles are encoded again (the cache does not reuse the old ones). Earlier versions had the same defects.
- **AVCHD and Blu-ray titles started 1.4 s before their first picture and lost their last 1.4 s.** The title's start was fixed at a point 1.4 s before the first picture, so a title began with 1.4 s of nothing, ended 1.4 s before its last picture, and on a disc with several episodes in one stream the second episode began with the end of the first. Each title now starts at its first picture and ends after its last (measured on three test discs; the picture and sound streams are unchanged). Menus keep their timing. Earlier versions had the same defect.
- **DVD audio channels**: a DVD declares one set of audio attributes for all the titles of a title set, and Kinodisc declared the first episode's. A stereo film followed by 5.1 episodes was announced as stereo for all of them (measured on a test disc; what a player does with it was not tested). Now a track that is stereo in any episode is stereo in all of them (the 5.1 ones are downmixed), so every episode sounds alike on a TV or a stereo player; a track that is 5.1 in every episode stays 5.1. The app says when it downmixes.
- **5.1 mixed down to stereo no longer clips.** FFmpeg's `-ac 2` on the encoder's float audio adds the centre and the surrounds at full weight: a 5.1 film mixed to stereo came out 7.65 dB over a normalised downmix and hundreds of samples went past full scale (measured on Big Buck Bunny). Every episode track (DVD, AVCHD, Blu-ray) and the menu music now go through a normalised channel conversion as the last filter; the "downmix to stereo" option uses it too (its old formula also missed the side channels of a 5.1(side) file). Earlier versions used the same conversion whenever a 5.1 track was set to stereo (not measured on them).
- **5.1 tracks are imported at 384 kb/s** instead of 192: at 192 the six channels lost more than stereo on some passages (measured on Tears of Steel). About 86 MB more per hour of 5.1 audio.
- **Menu cards of episodes cut from one video** showed, and looped, the first seconds of the whole file, so three parts of one film had the same picture. Each card now shows and loops its own episode's cut; a picture or loop chosen inside the cut is kept, and a loop that would run past the end of a short cut is shortened.
- **A DVD with an episode cut at its start could fail.** With a source in an MPEG program stream cut a few seconds in, the second encoding pass stopped with "Operation not permitted". The cut now reads from 5 s before and drops the pictures up to the exact cut, for the picture and the sound. On 20 test DVDs, NTSC and PAL, every one was made and verified, and each cut title started at the cut or one picture after it (read from a timecode burned into the source: cuts at 1, 4 and 10 s started exactly there; a cut at 4.5 s started at 4.52 s, one picture later); the sound kept its place (0 ms on a tone clip, −10 ms on a film clip). Blu-ray and AVCHD were not changed; whether their first picture is the exact one was not measured.
- **A PNG or JPEG picture imported into a project could become a video episode with no length**, which broke the plan and the production. Pictures are now always pictures.
- "Add button" gave the new button the name of an existing one, and the plan then failed. New buttons get a free name ("name 2", "name 3").
- "By scenes" removed the chapters of an episode when it found no scene changes. They are now kept.
- "Duplicate" on a menu button put the copy 16 pixels away, on top of the original. The copy now goes to the nearest free place, keeping the menu's spacing, or the app says there is no room.
- A basic layout applied after a template that made several menu pages kept the other pages in the project, where no button reached them any more (one of them repeated an episode). They are now removed, and the "· 1/2" page mark goes from the title.
- The two folder fields of "Data disc" had no name for a screen reader.
- In the new interface, the top bar, the welcome screen, New project, "Disc settings", the window close buttons and the font, size, cover, join, erase and data-disc controls used the icons of the old interface (another size and stroke). They all use the new set now; the save icon was redrawn.
- "Disc settings" opened from "Produce disc" appeared behind it, and Escape did not close it.
- A cancelled production kept showing its last percentage (98.8 %) next to "Generation cancelled".
- The recent projects on the welcome screen never showed a picture: each card now shows the main menu's still background (or the first picture the project uses).
- In the templates window, some previews ran past their card and long names were cut; previews stay inside and names wrap.
- **Imported subtitles start off**, in the app and in the CLI: a file or a track inside the video no longer shows at the start just because the file marked it (a Spanish film with Spanish audio showed Spanish subtitles nobody asked for). «Al empezar» turns one on; the CLI has `--default`, plus `--label`, and `--lang` now wins over the language in the file name.
- **`kinodisc-cli project trim <project> <N> <start> <end>`** cuts an episode from the command line (seconds; `-` leaves a side uncut).
- **The AVCHD and Blu-ray plan says when the video rate falls below the project's minimum** (it went by silently; the DVD plan already refused it).
- **A DVD says when an episode's audio is labelled with another language**: every title of a DVD shares the language of each track (the first episode's), and an untagged track became «English» without a word.
- The verifier no longer warns about a missing menu stream on an AVCHD or Blu-ray made without a menu, and it reads up to 128 MiB of each stream to find the subtitles (it read 1 MiB, where only the empty start is).
- DVDAuthor and Spumux are told the TV standard, so the logs no longer say «no default video format».
- The intro and transition clips of a DVD mix 5.1 down to stereo with the same normalised conversion as the episodes.
- With a CPU encoder chosen, the render no longer test-runs the graphics card's encoders first.
- A button that leads to a missing episode or menu is named, with its menu, in the error.
- A project file without some budget fields opens with the defaults instead of being refused.
- New interface: choosing another episode scrolls its column back to the top (the cut fields were under the header); switching interface closes the guide and the produce window of the other one; the produce plan says «Vídeo (promedio)», since each episode gets its own rate; the quality test says its verdict comes from PSNR; the main area and the project title are marked for screen readers.
- The classic guide counted 7 steps in its header and said there were 6.
- **DVD subtitles looked grainy and too wide.** Their edges were drawn with a dot pattern, and on a 16:9 DVD the text was drawn for square pixels, so the TV stretched it (42 % wider in PAL, 21 % in NTSC). The text is now drawn at the width the TV shows and squeezed like the picture, and the edges use the DVD's four colours (letter, a halfway edge, outline, transparent). The same width correction applies to 480i/576i AVCHD.
- «Inspect disc» on an AVCHD or Blu-ray disc no longer imports the menu clip as a title, imports each clip once (the episodes of a series stay as its chapters), and shows each track's codec, channels and language instead of «audio» with 0 channels (in the app's disc inspector and in `inspect --json`). The disc inspector also shows the subtitle languages.
- `kinodisc-cli <command> --help` and `kinodisc-cli help <command>` show the help of that command only (also `project subtitles`, `project trim` and the other `project` subcommands); before, most printed the whole help.
- **DVD subtitles past the end of an episode.** A subtitle file longer than the episode (or a cut) wrote its later lines to the disc, and a line that ran past the end cleared after the title's last picture. DVD subtitles are now cut at the end of the episode, as AVCHD and Blu-ray already were.
- In full screen (F11) the window menu bar (Archivo, Edición…) stayed above the app on Windows and Linux; it is now hidden in full screen and comes back when you leave it.
- The warning for a 2-second GOP on a Blu-ray said it was tested on a PS4; it was not (the 3-second test was): it now says so.
- Classic interface: Escape with the guide open over the production window closed both; now only the guide.
- Recent projects on the welcome screen say the kind of disc («AVCHD 720p · DVD-5»), not only its size; projects saved before keep their old label until saved again.
- Saving a project with no videos failed with the code «[E_NO_EPISODES]»; the app now says to add a video first. The GOP list of Produce disc shows short names (1 s, 2 s, 3 s) with the saving written under it; the long names were cut in English.
- Escape now closes the help guide (and any window) when it is open over the preview or the media library; before, those screens took the key.
- Adding a subtitle file that the episode already has (the .srt that came in with the video) no longer makes a second identical track; the app says it is already there.
- Importing a video that is already in the project says so (it said «1 file imported»), and its menu in Media offers «Add again as an episode», to make two parts of one film; the new part keeps the film's subtitles and audio tracks. The «In the picture» column says it applies to all episodes.
- `kinodisc-cli render` printed each plan warning twice (in the plan summary and again while rendering); now once.
- `verify` and `inspect` say the disc type in words («DVD-Video», «Blu-ray o AVCHD») and the result («correcto») instead of internal names («DvdVideo», «Bdmv», «Pass»), and say «1 capítulo», «1 subtítulo» in the singular.
- `verify` and `inspect` with a path that does not exist name it (before: «path not found» from the system, or « no existe.» with an empty path).
- A video whose subtitle track runs past the picture was read as that long (a 30-second clip showed as 9:54, and its thumbnails failed): the length now comes from the picture and the sound (also in Matroska files, which keep it in a tag). `project show` prints each episode's length. Audio and subtitles no longer says the file has no subtitles when they are already in the list.
- The tabs "Media / Layouts / Styles" were drawn crowded together.
- With "reduce motion" set in the system, a size set by the app reached the screen one frame late, so a jump in zoom could leave the playhead out of view. The rule that shortens animations no longer does that.

## 1.3.6 nightly — 2026-11-27

**Nightly build**: new and not fully tested. No DVD or Blu-ray player has played these discs.

### Added

- **The app shows the frames per second of each video**: in the media list, next to the picture size, and in the production window of an NTSC DVD, where the film option says how many of the disc's videos run at each rate and whether it applies to them.
- **One simple choice in the production window, and the details behind "Advanced options".** For AVCHD and Blu-ray, "Compression" is Normal or Maximum. Maximum uses the slowest CPU setting of the encoder, so that more minutes fit on the same disc at the same quality: on four one-minute excerpts it needed 4 to 7 % fewer bits than the medium setting, in 2 to 2.7 times the time. The choice is remembered. The encoder list, the GOP length and the full first pass of DVD are now under "Advanced options".
- **A 24-picture film on an NTSC DVD is stored as 24 pictures** (list "Pictures per second" in the production window: "Keep the video's when the DVD allows it", the default, or "Always 29.97"; `--no-film-pulldown` in the CLI). Until now such a film was recorded at 29.97 pictures per second by encoding one picture in five twice. With the option the disc holds the film's own pictures and tells the player which fields to repeat, as film DVDs do. On four one-minute excerpts (Big Buck Bunny and Tears of Steel, one encode per setting) the same VMAF NEG score needed 3 to 7 % fewer bits; the repeated pictures had been taking 17 to 19 % of the bytes. Those figures were measured before one later change: the film is now encoded leaving two fields' worth of the DVD's buffer free (327 kbit of 1835 at the top rate of 9800 kb/s), because the repeated fields move the moment each picture leaves the player's buffer; the cost of that margin was not measured. **No player has played these discs yet**: if yours does not play them well, choose "Always 29.97" and tell us. It applies only to progressive videos at 23.976 or 24 pictures per second; the other videos of the disc are made as before.
- **The verifier reads the video of a DVD**: pictures per second, the length of the groups of pictures in fields, and whether the field order is unbroken (three new checks, `DVD-VIDEO-RATE`, `DVD-VIDEO-GOP` and `DVD-VIDEO-CADENCE`). Without `--deep` it reads the first 32 MB of each title set, and leaves out the group of pictures that limit cuts.
- **The trim timeline moves by frame, second or minute.** A list next to "Mark start" and "Mark end" chooses the step; the arrow keys, two new buttons and the cut points when you drag them move by it. The time above the timeline also shows the frame number. "Mark start" now keeps the picture on screen as the first one of the cut, and "Mark end" keeps it as the last one: until now the cut could begin one picture after the one shown. Frames follow the frame rate the file declares; a file with a variable frame rate was not tried.
- **A slower encoding choice for AVCHD and Blu-ray: "CPU maximum (x264 veryslow)".** On two one-minute excerpts (Big Buck Bunny and Tears of Steel, 720p sources enlarged to 1080p, one encode per setting) it needed 8 to 12 % fewer bits than "CPU fast" for the same VMAF NEG score, and took 2.2 to 2.7 times as long (averaged over the bitrates tried; 3.1 times at 6000 kb/s on one of the two). On 1080p at 23.976 pictures per second the stream kept the limits of the disc (a key frame every second, 4 slices, level 4.1). Other picture sizes were not measured. In the CLI: `--encoder cpu-veryslow`. The choice that was called "CPU maximum" (x264 slower) is now "CPU very slow".

### Fixed

- The Bitrate panel said "2-pass: No" for every AVCHD and Blu-ray project. The CPU encoder uses two passes there; a graphics-card encoder uses one. The panel now says that.
- The start of a trim could be set on the last instants of a video, which left nothing to encode. The editor now asks for at least half a second between the start and the end, as it already did when the end was moved. A project that already holds such a trim stops before encoding, with a message that names the episode; it used to fail after encoding with an error that did not.
- The encoder list of the production window gave savings that had not been measured ("~10 % fewer bits, ~1.5× the time" for x264 slower). It now gives the measured ones, from the same two excerpts: medium needs 2 to 4 % fewer bits than fast in the same time; slower needs 6 to 10 % fewer in about 1.7 times the time.

### Changed

- **Long DVDs keep the full picture width.** With the automatic profile, a disc whose video rate fell under 1800 kb/s (more than about 5 hours on a 4.7 GB disc) was made at half width (352 pixels). Measured again with the current encoder, on four one-minute excerpts and one with added grain (NTSC 16:9, VMAF NEG after bringing the half picture back to full width): between 1200 and 1800 kb/s the full width scored 0.86 to 5.3 points higher on four of the five and 0.58 to 2.3 higher from 1400 kb/s on the fifth, which at 1200 kb/s was 0.15 to 0.72 lower (each range covers the two ways tried of bringing the half picture back to full width, bicubic and lanczos). The automatic profile now keeps the full width down to 1200 kb/s, the lowest rate it accepted before. The same discs are accepted and refused as before; half width can still be chosen by hand. PAL was measured on one excerpt at two rates only, with the same result.
- **Kinodisc can no longer run tsMuxeR.** 1.3.5 stopped using it but kept a hidden test switch (`KINODISC_MUXER=tsmuxer`); with that switch set and no tsMuxeR on the PC, a render failed after encoding. The switch and the code behind it are gone, and the work folder no longer gets an `avchd.meta` file.

## 1.3.5 nightly — 2026-11-25

**Nightly build**: new and not fully tested. No DVD or Blu-ray player has played these discs.

### Fixed

- **The colours on the disc are those of the video.** A video is stored with one of two colour codings: BT.601 (SD) or BT.709 (HD). Kinodisc now works out which one the video uses (what the file says; when it says nothing, BT.709 for a picture at least 1280 wide or more than 576 high, and BT.601 for a smaller one), converts it to the coding of the disc (BT.601 on DVD and on AVCHD 480i/576i, BT.709 on HD discs) and writes that coding in the video. Before:
  - A Blu-ray or AVCHD made from an HD video that does not name its coding was converted as if the video were BT.601. On an excerpt of Tears of Steel, a file that does not name its coding and is taken here as BT.709, that moved red and green by 1 to 2 levels of 255 on average.
  - A DVD made from an HD video kept the BT.709 values. DVD video is BT.601: read that way, the colours of one picture of Big Buck Bunny were 1.7 to 4.6 levels of 255 off on average.
  - Measured on the encoded video. No player was tested.
  - A compatible video that an AVCHD or Blu-ray takes without re-encoding is copied as it is: nothing is converted, and if the file names no coding, the disc names none for it (seen on one 1080p file). A video that names a coding other than the disc's is no longer copied: it is re-encoded, so that it is converted.
- **Full-range video** (some phones and screen recordings: black at 0 and white at 255) is converted to the range discs use (16 to 235). It went to the disc unchanged. On the test video no sample is above 235 after the conversion; the encoded Blu-ray still has under 0.04 % of its samples above it (up to 245), added by the encoding.
- **HD menus and photo slideshows use BT.709**, like the film next to them on the disc, and say so. They were coded BT.601 at 1080 lines without saying it. Slideshows made with earlier versions are still read as BT.601, so their colours do not change. This is about the picture: the colours of the button highlights of HD menus and of Blu-ray subtitles are still worked out the old way, and were not measured.
- **Join videos**: a clip that does not name its colour coding, placed after one that does, was converted as if it were BT.601. Each clip is now read on its own terms.
- **A render that cannot find a menu background, the music or the transition clip of a menu, a subtitle file or an external sound file says which one**, before it encodes anything. Until now only the videos of the episodes and the intro were checked. The message of the app says "a file", not "a video".
- The "Not found" label in Media stays on one line.
- On a short window the production window brings its progress, and then its result or its error, into view.
- The Tab key stays inside the production window. It went on to the editor behind it. Closing the window gives the focus back to the button that opened it.
- `kinodisc-cli --help` lists `slideshow`.
- **Test quality**: after trying the filters, the figure under the picture changed from PSNR to SSIM while the verdict above it stayed the same. The two scales are not comparable (33.0 dB and 18.2 dB for the same sample of a DVD). It now keeps the PSNR of your settings and adds the SSIM next to it; with an option selected it shows the name and the SSIM of that option.
- The log of the production window named the image inside the work folder, which is removed at the end. The log in the window names the file or the disc folder that was kept, and the saved log of a disc folder ends with the folder that was made.
- Production window, light theme: the note about the hardware encoder had too little contrast (3.46 to 1), and the log could not be scrolled with the keyboard. Nor could the list of the structure check, when it is long enough to scroll.
- Audio and subtitles: the format and bitrate lists of an audio track had no name for a screen reader, and in the light theme the small text over the bar of each audio track had too little contrast (4.07 to 1). That text was partly transparent. It is now solid, and so are the matching text of the subtitle tracks and the amber text of other notes.

### Changed

- **AVCHD and Blu-ray discs are always made by Kinodisc's own muxer.** Until now a 64-bit PC with tsMuxeR installed used tsMuxeR. Kinodisc no longer starts tsMuxeR, and the disc tools window no longer lists it. Without tsMuxeR among the tools, Kinodisc already used its own muxer. With it, the disc is now the same one: 17 pairs of test discs came out byte for byte the same with tsMuxeR among the tools and without it.
- Videos encoded by earlier versions are encoded again the next time a project is produced: the cached copies have the old colours.

### Corrected

- The notes of 1.3.2 gave SSIM 0.955 to 0.983 for the excerpt of Big Buck Bunny at 2,000 kb/s. Measured again on raw files it is 0.955 to 0.982; the VMAF figures stand.

## 1.3.4 nightly — 2026-11-25

**Nightly build**: new and not fully tested. No DVD or Blu-ray player has played these discs.

### Changed

- **A DVD uses the room it has when the video is easy to compress.** Animation and other clean video stopped far below the planned bitrate (2,400 kb/s of a planned 4,500 on an excerpt of Big Buck Bunny), so a disc with room to spare came out half empty and below the quality it could have had. When the first pass shows that, Kinodisc now runs it again and encodes with a finer quantiser. Measured on that excerpt with the same FFmpeg arguments: 4,351 kb/s and VMAF NEG 95.35 instead of 94.20, with the worst frames better too. Measured on four film excerpts at 4,500 and 6,000 kb/s: where the rule applies the disc went from 40 to 73 % of the planned bitrate to 76 to 100 %, VMAF NEG rose 0.6 to 1.2 and the encode took about 12 % longer. Video that already reaches its bitrate is encoded as before. Still two passes; such episodes are encoded again.
- Known limits: video whose first pass lands between 85 and 100 % of the plan still ends a little under it (the finer quantiser would cost the hardest frames there), and very easy video cannot use all of a large disc: a one-minute cartoon planned at 9,800 kb/s used 4,558. The result window says when that happens.

### Added

- `--help` after any command of `kinodisc-cli` (`kinodisc-cli render --help`) shows how to use it. It answered "unknown option".

### Fixed

- The lists of the disc bar (format, size, TV system, screen, region) have a name for screen readers; they only had a tooltip.

## 1.3.3 nightly — 2026-11-25

**Nightly build**: new and not fully tested. No DVD or Blu-ray player has played these discs.

### Fixed

- **The menu editor and the simulator show DVD and AVCHD 480i/576i menus with the shape the TV gives them.** They were drawn 720 pixels wide as stored (3:2), so on a 16:9 TV everything came out 18.5 % wider than in the editor (11 % narrower on 4:3). The menu on the disc is the same; only the picture in the app changes.
- **AVCHD 480i/576i discs can be 4:3 again**: the choice is in the new-project window, in the disc bar and in `project new --aspect 4:3`. New projects were always made 16:9.
- "New project" asks about unsaved changes once, when the project is created. It asked twice after "Discard changes", and two questions could open at the same time.
- **A render that cannot find a video says which one**, before it encodes anything. It used to stop later with "the system cannot find the file specified".
- A render in "Background" mode also reads its videos at low priority.
- The small notes under a production or burning error and the "Not found" label of a missing video or project have more contrast (the label was below the accessibility minimum in the light theme).

## 1.3.2 nightly — 2026-11-25

**Nightly build**: new and not fully tested. No DVD or Blu-ray player has played these discs.

### Changed

- **DVD and AVCHD 480i/576i pictures fill the frame exactly and are resized once.** A 16:9 video used to be fitted on a 854-pixel picture and then squeezed to the disc's 720: it came out one pixel narrow, with a black column at its right edge. Quality metrics punish that offset heavily. On a 60-second excerpt of Big Buck Bunny at 2,000 kb/s VMAF went from 80.0 to 94.8 (SSIM 0.955 to 0.982); on a letterboxed film (Tears of Steel), which had no offset, it stayed at 93.6. So most of that gain is the corrected geometry, not a visibly sharper picture. Episodes already encoded are encoded again.
- **The second pass of a DVD encode is about twice as fast**, with a lighter motion comparison that measured the same picture (7.7 s instead of 17.0 s for one minute of video at 3,000 kb/s on a synthetic clip; the whole encode 42 % shorter). Still two passes.
- DVD episodes may peak at 8 Mb/s (it was the average plus 3 Mb/s), so the encoder reaches the planned bitrate more often.

### Fixed

- **"Fill, cropping" on DVD distorted every picture**: it was 18.5 % too wide on a 16:9 NTSC disc (42 % on PAL, 11 % too narrow on 4:3) and a 16:9 video lost 15.6 % of its width. The crop is now worked out on the displayed picture. AVCHD and Blu-ray were not affected.
- A disc folder shows its own size and what it would take on a disc; it showed the size of the temporary image.
- While the app asks whether to replace an image, the window no longer says it is generating, and nothing else can be started.

## 1.3.1 nightly — 2026-11-25

### Fixed (1.3.0 nightly)

- **AVCHD and Blu-ray discs with a menu failed when tsMuxeR was installed** (64-bit): *"el objeto del título 1 no termina reproduciendo la serie"*. The 1.3.0 nightly has this error; discs made without tsMuxeR are not affected.

### Changed

- **The GOP (1, 2 or 3 seconds) is in the production window** of AVCHD and Blu-ray projects, and the DVD first pass in the one of DVD projects; they were only in **Quality VBR**, which needs the expert mode. The 3-second GOP says that no player was tested, and the grain and noise settings say what they saved in testing: nothing clear.
- **DVD encodes start with a fast first pass.** Still two passes, which give the bits to the hard scenes; the first one now only measures the video with lighter tools. On a 60-second synthetic clip of easy and hard scenes it took 4.4 s instead of 37 s (the whole encode 25 s instead of 59 s at 4,500 kb/s) and lost about 0.1 VMAF on average, and up to 0.4 on the worst frames (1st percentile) in a second test; real films were not measured. **Full first pass (slower)** in the DVD quality panel, or `project passes <json> full`, brings back the 1.3.0 one. It replaces the **Trellis** checkbox, which the encoder never read.
- `project show` prints the disc's video settings.

### Fixed

- **A DVD with the same video twice failed its own verification**: both titles pointed at one file. Each title has its own now.
- **A card whose thumbnail was removed kept playing its episode** over its title on DVD menus.
- **Menus on AVCHD and Blu-ray are watched like the DVD ones**: a menu that stops advancing for three minutes is encoded again (up to three tries).
- Still DVD menus have all their frames (900 instead of 899 for 30 s in NTSC) and the sound ends with the picture.
- The production log says when a stuck animated menu is encoded again, and a failed encode shows the lines that explain it instead of FFmpeg's banner.
- The command line no longer asks for DVDAuthor to make an AVCHD or Blu-ray disc, and `doctor` names the optional programs that are missing.
- `project menu --background` refuses a file that is not a readable picture; it was accepted and the menu came out plain.
- A project saved with a byte order mark (Notepad, Windows PowerShell) opens.
- The last time on the quality chart was cut off.
- Japanese: the intro label in the menu list. English: "File size".
- The app asks before it replaces an image with the same name.
- Accessibility: the audio track list has a name, and two texts over the video preview have enough contrast.
- A failed DVD encode names the stage in words, the intro stage is not announced for discs without one, and `project new` accepts the same video twice.

- **The disc fill shown before encoding was read as the result.** It is an upper limit (easy pictures reach the encoder's best quality before they use the planned bitrate: a 2-hour DVD-5 planned at 99 % came out at 71 %). Every place that shows it now says *up to*, and when a disc is done the production window and the command line show what it really takes, next to the plan (`render.json` adds `plannedBytes` and `capacityBytes`).

## 1.3.0 nightly — 2026-11-23

**Nightly build**: new and not fully tested. The navigation was checked on a PS4 with five test discs; menus on other players, the CLI project commands and the long GOPs on Blu-ray players were only checked by the tests and the disc verifier. Keep 1.2.6 for discs that must work the first time. The app's update check does not offer nightly builds.

### Known limitations (PS4, AVCHD)

- An episode set to **return to the menu** cannot be fast-forwarded when it is started from the menu. Episodes that go on to the next one (the default) can, and R1 moves to the next episode.
- When the last episode ends, the PS4 goes to its home screen instead of the disc menu. The disc asks to go back to the menu; the PS4 does not do it.
- The wait before the menu plays the intro counts from when the menu appears: moving between buttons does not restart it (the disc cannot see the remote).

### Added

- **Intro on AVCHD and Blu-ray discs**, and a way to pick one in the app: **Intro** next to **Background** and **Music** on the main menu chooses the video; **When the disc starts** plays it before the menu (OK skips it), and the menu can also play it when nobody chooses anything (or only then). Until now only DVD-Video played an intro, and there was no button to set one. On AVCHD and Blu-ray the wait counts from when the menu appears (the disc cannot see the remote), so it is at least a minute.
- **If nobody chooses anything** on the main menu (after the menu's duration): stay on the menu, **play all**, or **play the intro and come back to the menu**. Every format (it replaces the DVD-only **Automatic playback**; old projects keep it as "play all").
- **Templates for long series**: *Episode list* (12 episodes a page), *Season index* (18) and *Compact index* (24), text only. Every template still makes as many pages as the episodes need.
- **Content type** in the production window (film, animation, grainy home video): tunes the H.264 encoder for cartoons and anime (x264 `animation`) or keeps the grain (x264 `grain`); film keeps the encoder defaults, which measured best. Remembered per project.
- **CPU maximum (x264 slower)** encoder option. Each encoder option now says what it saves against CPU fast for the same quality (measured: medium ~5 %, slow ~8 %, slower ~10 %; a 2-second GOP adds ~5 % on film and ~15 % on animation, 3 seconds ~7 % and ~20 %).
- **Animate all thumbnails** (Motion tab, or `kinodisc-cli project menu <project.json> --animate on`): every episode card on every menu page loops 10 seconds of its episode.
- **Try filters and options** in *Test the quality*: the same 10 seconds are encoded with each noise-reduction level and, on AVCHD and Blu-ray, each content type, encoder preset and GOP, with an estimate of the bits each saves for the same quality against the current settings and the picture of each one to compare.
- **GOP of 1, 2 or 3 seconds** for AVCHD and Blu-ray (Inspector, or `kinodisc-cli project gop <project.json> 2`): a full picture every 2 seconds instead of every second gives +0.2 to +0.9 dB at 300 kb/s for the same size, and a PS4 plays it on AVCHD discs (on a Blu-ray it gets a warning: the rule asks for 1 s). **3 seconds is very experimental**: not tested on any player.
- **The CLI can build a whole disc**: `kinodisc-cli project new <project.json> <videos|folder> [--mode] [--capacity] [--template]`, `project add` (the template is applied again with the new episodes), `project menu` (`--template`, `--background` image or video, `--music`, `--title`, `--idle wait|play-all|intro`, `--idle-seconds`), `project intro <video> [--idle-only]`, `project subtitles <project.json> <files|folder>` (text subtitles matched to episodes by file name, language from the name), `project episodes --after next|menu|stop` and `project show`. It uses the same code as the app. `render` takes `--content film|animation|grain` and `--encoder cpu-slower`.

### Changed

- **Better H.264 quality for the same size** (AVCHD and Blu-ray, CPU encoder): two passes, B-frames (3, strict pyramid, as Blu-ray allows), a one-second GOP, up to 4 reference frames at 1080 lines, and the content-type tuning. Hardware encoders get B-frames where the driver supports them.
- **Progressive video on 480i/576i AVCHD** is coded as progressive frames flagged interlaced, instead of fields: sharper for the same bits. Truly interlaced sources stay interlaced.
- **SD AVCHD is tagged with SD colours** (BT.601) instead of HD ones.
- **DVD-Video picks half resolution (Half-D1) by bitrate, not by length**: below 1.8 Mb/s of video, where half resolution measured sharper than full resolution on film; above it, full resolution. Before, any disc over 2.5 hours went to half resolution, even on a DVD-9 with bits to spare.
- **AVCHD on DVD media is capped at 18 Mb/s**, the AVCHD limit for DVD discs (24 Mb/s is the memory-card figure).
- **Episodes go on to the next one** by default (new episodes; the Inspector's *When it ends* changes it). On AVCHD and Blu-ray such an episode plays from its place in the whole series, so the player's next-chapter key (R1 on a PS4) reaches the next episode, and fast-forward works. An episode set to return to the menu plays on its own and comes back. (Giving every episode its own disc title was tried: a PS4 calls that disc "Unknown disc".)

### Fixed

- **Animated DVD menus could stop near their last frames** (about one try in five in testing). The menu now ends with its own last frame instead of a time limit, and a watchdog stops FFmpeg if the picture stops advancing for 75 seconds and encodes the menu again (up to four tries). In the final tests no menu stopped in 30 tries. Each menu now has exactly its frames (900 for 30 s in NTSC).
- **Menus left still after animating the thumbnails came out blank** (*Keep them still*): the thumbnails and titles are on the disc again.
- The **Disc tools** window takes the keyboard focus when it opens and keeps Tab inside, as the other dialogs do.
- **DVD menus with moving thumbnails never finished**: each card looped its whole episode to keep 10 seconds; it now reads only those seconds and repeats them a fixed number of times, and a stalled menu encode is stopped and tried again.
- **Moving thumbnails were hidden on the disc** when the menu used a template: its background was drawn above the cards. It now stays under them (only the texts go on top).
- **The verifier counted the menu stream as subtitles** on AVCHD and Blu-ray (*Subtitles* passed on discs without any); a disc without subtitles now shows it as skipped.
- **Generate ISO on AVCHD and Blu-ray asked for DVD tools** (DVDAuthor, Spumux) and the Linux burn tools when only making an image.
- **The GOP warnings** (3 seconds, or 2 on a Blu-ray) now show in the app's review, not only in `project show`.
- `project subtitles` warns when not every episode has the same subtitle tracks: AVCHD and Blu-ray discs then carry none.
- Accessibility: the media tabs, the episode strip, the asset rows (no button inside a button), the output-folder field's label, and the contrast of all secondary text (4.5:1 in both themes).
- The status bar no longer says DVD tools are missing on an AVCHD or Blu-ray project.

### Measured

Same size, 60-second film and animation clips, SSIM in dB (higher is better), 1.2.6 against the final 1.3.0 settings (x264 `slow`, single runs):

| Format | Video | 1.2.6 | 1.3.0 |
| --- | --- | --- | --- |
| 480i AVCHD | animation 400 kb/s | 14.3 | 15.7 |
| 480i AVCHD | film 1500 kb/s | 15.6 | 16.8 |
| 576i AVCHD | film 1500 kb/s | 15.3 | 16.5 |
| 720p | film 5000 kb/s | 18.7 | 19.3 |
| 1080i AVCHD | film 3000 kb/s | 15.3 | 16.2 |
| 1080p Blu-ray | film 3000 kb/s | 15.7 | 16.2 |
| 1080p Blu-ray | animation 8000 kb/s | 22.4 | 24.2 |

VMAF rises on every row too (+0.7 to +5.8). For the same quality that is roughly 20–30 % fewer bits on SD and 15–35 % on HD. The encode lands within 2.5 % of the planned size and takes 1.1–1.4× the time. `slower` adds only 0.02–0.09 dB for 22–39 % more time. Options that measured worse were left out: a light denoise for animation, `aq-mode=3` for film, 6 reference frames on SD (no change), and on MPEG-2 `qp_rd`/`cbp_rd`, `dark_mask`, denoise and a lower DC precision (`qcomp 0.7` gained under 0.15 dB). On a noisy source the picture fixes' light denoise is neutral and the strong one loses VMAF, so neither is applied automatically.

## 1.2.6 — 2026-11-22

### Fixed

- **AVCHD and Blu-ray discs play on hardware players.** A PS4 refused every AVCHD disc Kinodisc made ("this disc is not compatible") and played the same video muxed by tsMuxeR. Comparing the two showed what the native muxer (used when tsMuxeR is not installed, the usual case) got wrong, and it now writes what tsMuxeR writes. No video is encoded again: re-making a disc reuses the encoded episodes, and the disc keeps its size.
  - **Packet arrival times**: FFmpeg's M2TS gave every packet a time that jumped back and forth (it assumed a mux rate of 1 bit/s). They now follow the stream clock (PCR), at most 48 Mbit/s apart.
  - **Stream tables**: a Selection Information Table instead of the DVB service table, listed in the PAT; the HDMV video descriptor and the AC-3 audio descriptor in the PMT.
  - **Clip info**: the sequence info (clock PID, start and end) was empty, and the seek map had one fixed entry whatever the clip's length; it now has every key frame. The "HDMV" stream type block is filled in.
  - **Audio** was declared as mono with an invalid sample rate; it now says stereo or 5.1 at 48 kHz, read from the AC-3 stream itself.
  - **Index and playlists**: the application info blocks declared a length of 0; menus are marked as interactive.
  - **AVCHD discs (DVD media)** are written as AVCHD (version 0100, the AVCHD index extension, an `AUXDATA` folder) instead of a Blu-ray structure on a DVD, which Sony players refuse.
  - **File system**: the decisive fix. The same files played from tsMuxeR's image and were refused from Kinodisc's (the PS4 showed "the disc cannot be played"). The UDF metadata entries now use short allocation descriptors as UDF 2.50 asks, and `.m2ts` streams are recorded as real-time files aligned to 64 KiB, like tsMuxeR writes them.
  - **HD menus show their picture**: a static menu's picture (background, title, thumbnails, labels) was drawn as an interactive-graphics "in-effect", which players show only while the page appears: the PS4 showed a black menu with a bare highlight square. The picture is now part of the menu video, as on DVD menus, and the interactive graphics carry only the button highlights. Labels over a video background are drawn into the video too.
  The clip info and index Kinodisc writes are now byte for byte those of the tsMuxeR disc the PS4 played (a test checks it). Discs made with earlier versions should be made again.
- **Kinodisc reads tsMuxeR images**: the verifier stopped at their `.m2ts` ("unsupported UDF: special file type") and blocked burning them.
- **The verifier spots these discs**: a new check, *Packet arrival times* (`BDMV-ATS`), fails when the arrival times go back, and *Selection table* (`BDMV-SIT`) warns when the PAT does not list the SIT.

### Credits

- The AVCHD index extension and the SIT are copied from tsMuxeR (Apache 2.0), and the other structures follow its output: see `THIRD-PARTY-NOTICES.md`. The About window says so.
- Thanks to XfheDev, who reported the FFmpeg 8 DVD problem fixed in 1.2.4 (GitHub issue #1).

## 1.2.5 — 2026-11-22

### Added

- **A log of every production, burn and erase**, one text file each, in Kinodisc's data folder (`%LOCALAPPDATA%\org.kinodisc.app\logs` on Windows, `~/.local/share/org.kinodisc.app/logs` on Linux). A burn log says which image, drive, disc and speed were used, the structural check, the progress every 10 % of the burn and of the check, and how it ended; a production log lists its steps, warnings and result. Your home folder is written as `~`, so a log can be attached to a bug report as it is. The newest 30 are kept. Nothing is sent anywhere. **Open logs** in a burn, erase or production error opens the folder.
- **Copy details** after a failed burn also gives the drive, the speed, whether the disc was being checked, and how far it got.

### Fixed

- **The check after burning works on Windows.** Windows reports a UDF disc one sector shorter than it is and stops reading there, so every burn with **Verify** ended in "la verificación IMAPI2 no cubrió el ISO" although the disc had been written. Kinodisc now reads the drive directly (no cache, reads allowed to the end of the disc, the old file system dismounted when nobody else uses the drive), waits for a drive that is still settling after the burn, and compares the whole image. If a disc burned with an earlier version that showed this error looks empty, eject it and put it back in (Windows may still show what the disc held before the burn), then try it in the player.
- **When the check cannot read the whole disc it says how far it got**: bytes and sectors read, the error the system gave, the size the drive reports and the disc type, instead of a short sentence. The dialog explains that the burn itself finished. The same applies on Linux, macOS and FreeBSD.

## 1.2.4 — 2026-11-22

### Added

- **Processor use** in the production window, next to the encoder: **In the background** (one episode at a time, half the threads, low priority: the computer stays responsive), **Balanced** (recommended) or **Maximum** (every core, several episodes at once; a GPU encoder still works on one episode at a time). The disc quality and size are the same with any option; the choice is remembered. `kinodisc-cli render --cpu background|balanced|full`.
- **AVCHD and Blu-ray episodes encode side by side**, like DVD already did. One x264 encoder on 480i/576i keeps only about half of the processor busy. Measured on a 12-thread computer (x264 slow, 480i): one at a time used 54 % of the processor at 14.2× real time; two at a time (Balanced, on 8 threads or more) 83 % at 17.7× (25 % faster); three at a time (Maximum) 92 % at 18.4× (30 % faster). A GPU encoder still works alone.

### Fixed

- **AVCHD 480i/576i pictures have the right shape.** The aspect ratio was written as `setsar=32:27`, which FFmpeg reads as two separate settings, so the stream said 27:1 (a player that trusts it shows a picture about 40 times wider than tall). The picture was also fitted on the 720×480 frame as if its pixels were square: a 16:9 film got black bars and, once shown at 16:9, came out stretched by 18 %; a 4:3 series was stretched to the sides. Now it is fitted on the real display shape (854×480 for 16:9), as on DVD-Video: a 16:9 film fills the screen, and a 4:3 series keeps its shape with bars at the sides. The clip info also declares 16:9 or 4:3 (it said neither). Discs made with earlier versions in 480i/576i should be made again; the render cache does not reuse the old episodes.
- **Every imported video gets a menu button.** With the automatic menu, the fifth video imported into a project had no button (only a warning before producing). The cards are now laid out again, smaller, centred row by row and inside the title-safe area, with names that shrink with them (up to 16 videos on an NTSC menu, 12 on a PAL one, 20 in HD; for more, use a multi-page template).
- **Switching a project from AVCHD to DVD-Video and back keeps its AVCHD format** (480i stayed 480i; it used to come back as 720p, which the disc settings cannot change).
- **AVCHD 480i/576i menus have the same shape as the episodes** (the menu video said square pixels while the episodes said 16:9).
- **Audio languages are kept on AVCHD and Blu-ray.** When one video had no language and another said English, every title became "undetermined"; now the disc keeps English.
- **The planned size is shown as a ceiling ("up to …") when it is one.** Short discs are planned at the maximum bitrate, which easy pictures do not use up, so the image comes out smaller than planned (168 MB planned, 58 MB made). AVCHD and Blu-ray now show a quality word (Excellent, Good, Basic) like DVD, instead of only the resolution, and the header says SD for 480i/576i AVCHD.
- **In the background** now says so in the production log, and every step of an AVCHD or Blu-ray production runs at low priority (the menus, the joining of the episodes and the disc multiplexing used to run at normal priority).
- **A project with a problem says which one, in the interface language**, when producing and when saving, instead of "el proyecto tiene 1 errores de validación"; long messages are no longer cut to one line. An unsupported audio bitrate is also written under its track in the Tracks panel, not only in a tooltip.
- **Adding a button to a full menu explains what to do** (make the buttons smaller, move them or use a multi-page template), once, instead of the same terse error twice. The safe-area labels of the menu editor are no longer covered by the buttons.
- **The quality sample uses the encoder the production window recommends** (CPU slow for long discs), so it shows what the disc will look like.
- **Generated menu names follow the interface language** even when the project was made in another one ("Menu principal" from a Portuguese session shows "Main menu" in English). Portuguese: about 35 more words that were still in English, and "ISO + burn".
- **The Windows installer removes `export-bindings.exe`**, the developer tool 1.2.1 left next to the app.
- Test runs no longer leave folders in the user's Kinodisc cache.
- **Long AVCHD discs fit the disc again.** The plan counted the M2TS packaging as 5 % of the streams, but it also costs a fixed ~64 kbps (tables repeated ten times a second, a header per frame). At the low bitrates of many hours on one disc that is 15–20 %: 64 episodes planned for a DVD-5 came out at 5.08 GB (4.73 GB as Windows counts it) and could not be burned. The plan now reserves that space (measured on a real episode: estimate within 1 %), so those episodes get about 296 kbps instead of 362 kbps and the image fits. Short or high-bitrate discs barely change.
- **An image larger than its disc is reported when it is made** (`W_IMAGE_LARGER_THAN_DISC`), with its size and the disc's, instead of at the burner.
- **DVD-Video works with FFmpeg 8 and earlier** (GitHub issue #1: "Option intra_dc_precision not found"). That option only exists from FFmpeg 9; with an older FFmpeg, which most Linux distributions ship, every DVD menu and episode failed. Kinodisc now asks FFmpeg once and uses the older `-dc` option, which sets the same thing.

## 1.2.3 — 2026-11-21

### Added

- **Choose the H.264 encoder** for AVCHD and Blu-ray in the production window: Automatic, CPU fast (x264 `fast`, about 0.7× the time), CPU medium (x264 `medium`), CPU slow (x264 `slow`, about 2× the time, the best quality per byte) or each working GPU encoder (NVENC, Quick Sync, AMF, VA-API, VideoToolbox). The recommended option is marked: CPU slow when the disc holds many hours (a low bitrate), CPU medium otherwise. The disc size is the same with every option, because the plan already fills the disc; only quality and time change. Interlaced and PsF formats always use the CPU.
- **`kinodisc-cli render --encoder`** with the same choices: `auto`, `cpu-fast`, `cpu-medium`, `cpu-slow`, `nvenc`, `qsv`, `amf`, `vaapi`, `videotoolbox`.

### Fixed

- **Any standard AC-3 bitrate from 64 kbps works.** DVD and AVCHD only accepted 192 kbps and up, so the 128 kbps the app offered, or 96 kbps in a project, made the render fail with "bitrate AC-3 no soportado". Now 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384 and 448 kbps work. 5.1 needs at least 192 kbps, and switching a track to 5.1 raises a lower bitrate to 192. Many hours on one disc can now save space on audio and give it to the video.
- **A bad audio bitrate is reported before the render starts** (`E_AC3_KBPS`), in the app, in `kinodisc-cli plan` and in `render`, instead of failing in the middle. The project still opens in the app, the audio select is marked in red with the reason, and producing the disc waits until it is fixed.
- Portuguese: about twenty interface words that were still in English (episodes, burning, button styles…) are translated.

## 1.2.2 — 2026-11-21

### Added

- **`kinodisc-cli template`** applies a menu template from the command line, with the same engine as Menu › Templates in the app: `kinodisc-cli template project.json multi-page-tv-grid`. `kinodisc-cli template --list` lists the 15 templates. A whole disc (template, scene menus, render, verify) can now be made without opening the app, for example by a script or an AI assistant. The project is checked before it is saved; a broken one is never written.

### Fixed

- **The Scenes, Settings and Extras links never cover an episode button.** When every corner of the menu was taken (Retro CRT with 3 episodes, for example), a link was placed on top of a card and the disc could not be made. Now it looks for any free place in the safe area, smaller if needed. This applies in the app too.
- **The Windows installer no longer includes `export-bindings.exe`**, a developer tool that 1.2.1 installed next to the app by mistake.

## 1.2.1 — 2026-11-21

### Added

- **Erase rewritable discs.** Disc › Erase rewritable disc… makes a DVD-RW, DVD+RW or BD-RE ready to burn again, quick or full. It checks that the disc is rewritable before touching the drive.
- **Burn errors explain why.** A failed burn or erase says what went wrong in plain words (no disc, disc upside down, not empty, speed, drive locked, USB power…) and what to try. A used rewritable disc offers to erase it. **Copy details** copies a short technical report for asking for help; nothing is sent anywhere.

### Fixed

- **Data discs can be burned**, from the app and with `kinodisc-cli burn`. The check before burning refused every image without VIDEO_TS or BDMV, so the data discs made with Disc › Data disc… could only be saved, not burned. `kinodisc-cli verify` now says when an image is a data disc.
- **A data disc never replaces an existing file**: if the output folder already has an image with that label, Kinodisc asks for another label or folder.
- **Escape closes the dialog on top** (Erase disc over Produce disc), and the Data disc and Erase disc dialogs take the keyboard focus.

## 1.2.0 — 2026-11-19

New disc features, plus the fixes from several complete tests of the app by an independent QA pass. (1.1.3 was never released: its fixes are in this version.)

### Added

- **Auto-play.** A toggle on the main menu makes the DVD start playing everything when nobody chooses anything by the time the menu ends. Before, the menu waited forever.
- **Even volume across the disc.** One checkbox in Audio and subtitles levels the volume of every episode, so you don't reach for the remote between videos.
- **Data disc.** Disc › Data disc… burns any folder (photos, documents, the original files) to a CD, DVD or Blu-ray that opens on a computer. It tells you which disc the folder fits.
- **Several copies in a row.** Choose how many copies to burn; after each one the app asks for the next blank disc.
- **Audio and subtitles menu on the disc.** A generated Settings page lets the viewer pick the audio language and the subtitles with the remote, as on retail discs.
- **Disc label field** in the disc settings.

### Fixed

- **Choosing BD-25/BD-50 keeps your HD format.** A 1080i 25 fps project used to become 1080p 23.976 NTSC, with the menu squeezed to 480 lines. The resolution, frame rate and menus now stay as they are. Chapters and trims keep their times whenever the disc frame rate changes (PAL/NTSC, DVD/HD).
- **Every episode can be chosen on the disc.** Each video you add to a menu you have not designed yet gets its own button; before, only the first one did. The production dialog warns before you start when no button, Play All or "next episode" can start an episode.
- **One disc per episode works.** Discs 2 and later no longer fail when only the first episode had a button, and they no longer carry a scene menu that belongs to another disc.
- **Only the image is left in the output folder.**
  - The work files (encoded episodes, menus, the disc tree) go to a temporary folder. It is removed when the production ends, fails or is cancelled.
  - The ISO is named after the project ("Boda.iso", "Serie - Disc 2.iso") instead of `disc.iso`.
  - The output folder is remembered instead of going back to Videos.
  - Every disc of a multi-disc run is listed.
- **Default audio and subtitles.** The Default controls always show the real state, and a subtitle default can be turned off. The default subtitle is now switched on when the DVD title starts.
- **Preview.** Portrait videos are framed as on the disc: whole, with blurred sides if chosen, instead of zoomed. The remote works right after "Root menu", "Title" or "Back".
- **Closing the window while a disc is being made or burned asks first**, and stops the production cleanly. The unsaved-changes question offers Save.
- **Job history** shows past jobs when it opens (it always looked empty). Disc-folder jobs point to the folder.
- **Old results, errors and notices no longer stay on screen** after you open another project or try again.
- **The progress bar is honest.** It no longer reads 100% for minutes while episodes are still encoding, and it never goes backwards.
- **The structural verifier checks Blu-ray menu buttons.** It used to read the menu one byte too late and report "0 IG buttons".
- **The interface language everywhere.** The production log, the structural check list, errors, scene menus on the disc ("Scenes", "Start") and number formats ("4.7 GB", "1.8%" in English) are now translated. Spanish uses "computadora" throughout, and English uses US spelling.
- **Menus.**
  - Long button names shrink a little, then end in "…", instead of being squeezed until unreadable.
  - Emoji are drawn.
  - Long menu text shrinks to fit its box.
  - Scene buttons show their own chapter frame in the editor.
  - New buttons never land on the title.
  - The Scenes link is a full-size button.
  - With the arrows, Left from the second button goes back to the first.
- **Import.**
  - Imported videos become episodes, as the guide says.
  - Subtitle files saved next to a video ("name.es.srt") are added with their language.
  - A file that cannot be read is named in a plain sentence.
  - Picking a file again does not add a duplicate.
- **A video without sound gets silent audio tracks**, on DVD and on Blu-ray/AVCHD, matching the rest of the disc. A Blu-ray that mixed a soundless video with one that has sound used to fail.
- **Blu-ray/AVCHD audio and subtitles are kept.**
  - The disc's audio layout comes from the episode with the most tracks, so a one-track first video no longer drops the other languages.
  - Episodes with different audio or subtitles are reported before you produce.
  - Subtitles are no longer lost when an episode was reused from the cache.
- **1080i stays interlaced.** Hardware encoders write progressive video only, so 1080i and PsF now always use x264; with AMF a 1080i disc came out as 1080p25.
- **The disc label can be typed** in the disc settings, and it follows the project name when you rename the project.
- **Smaller fixes.**
  - "Every 5 min" on a short video keeps its chapters, and scene detection says when it finds nothing.
  - Burning without a drive, producing with a tool missing, and a menu without buttons are explained before you start.
  - Blu-ray no longer shows a "computed bitrate" alarm on short content, or DVD-9 hints. The average bitrate is the one the episodes really get.
  - The menu lead-in transition is marked as DVD-only.
  - Join, Cover and Inspect are in the Disc menu, where the guide points.
  - Volume labels keep the base letters of accented names ("SERIE_NANDU").
  - Relinked files keep their name.
  - Notices float instead of pushing the page and fade on their own. Opening a dialog closes the one already open, and closing a dialog returns focus to what opened it.
  - Labels wrap instead of being cut off, and the chart labels are readable.
  - The Japanese interface uses a proper font.
  - `kinodisc-cli verify` explains that folders go to `inspect`.
  - Project errors (overlapping buttons, for example) are explained before you produce.
  - Steps that report no progress of their own show a pulsing bar and the elapsed time.
  - The text Size of thumbnail buttons follows its control.
- **From a review of the code before this release:**
  - Split discs no longer keep scene pages of episodes that are on another disc.
  - A finished image is never lost when the earlier one with the same name is open: it is saved as "name (2).iso".
  - Disc folder mode no longer replaces an ISO you made earlier, and clears the old disc files in the folder first.
  - Two queued projects with the same name no longer overwrite each other.
  - Closing the window during a burn stops the burner first.
  - A dialog that is working (queue, join, slideshow, data disc) is not closed by opening another from the menu.
  - A Blu-ray that mixes a soundless video with pass-through DTS or LPCM audio no longer fails.
  - The preview shows a rotated and mirrored video the way the disc does.
- **From the QA of this release:**
  - Deleting an episode or a menu screen waits for your answer: before, it was already gone while the question was on screen, and Cancel did not bring it back.
  - Deleting an episode also removes its menu buttons, instead of leaving a button that played another episode.
  - The Settings link on the main menu takes the current language when the audio and subtitles menu is made again.

## 1.1.2 — 2026-11-18

Fixes reported while recording the promo videos.

### Fixed

- **One default audio track**: a video with two audio tracks flagged as
  default (eng + spa, for example) no longer makes both tracks "Default". The
  first track is the default audio, and only one subtitle track can be the
  default. Older projects are repaired when opened.
- **Photo slideshows keep stream copy**: the slideshow video was full-range
  `yuvj420p` (straight from the JPEGs), so the Videos tab warned "The colour
  format is not yuv420p" and the disc re-encoded it. Slideshows and joined
  videos are now limited-range `yuv420p`.
- **The animated menu preview shows the shape mask**: Rectangle, Rounded
  corners, Circle and Star now change the preview (and the button list
  thumbnails) the way the exported menu draws them.
- **Trimmer messages no longer pile up or move the layout**: an error such as
  "The trim end must be at least 0.5 s after the start" is shown once, in the
  trimmer, and clears with the next action that works. Messages float over
  the page and success messages fade after a few seconds.
- **No alarming bitrate figures on short projects**: when the content is too
  short to fill the disc, the VBR panel shows only that (`W_UNDERFILL`), not
  "411998 kbps exceeds the maximum". The per-episode DVD mux limit is now a
  note (`I_EPISODE_BITRATE_CAP`) instead of a warning, since the episode
  table already shows each episode's bitrate.
- **Disc settings always show Format**: on BD-25/BD-50 the Format field used
  to disappear, so you could not go back to DVD-Video from there. Choosing
  DVD-Video on a Blu-ray capacity now switches to a DVD-5. Changing the
  format no longer jumps to the Menu tab.
- **Paths use one kind of separator**: an output folder typed as `C:/Discs`
  no longer gives "C:/Discs\disc.iso".
- **Decimals follow the app, not Windows**: trim start/end, the thumbnail
  time and the slideshow fields showed "6,0" in English on a Spanish system.
  They show "6.0" and accept either "6.0" or "6,0".

## 1.1.1 — 2026-11-18

A real app icon and a round of polish found while recording the promo video.

### Fixed

- **App icon**: Kinodisc now has its own icon (a disc with a play button)
  instead of a plain square, in every size for Windows, macOS and Linux, and
  in the toolbar, the welcome screen and About. Source:
  `apps/desktop/src-tauri/icons/source/kinodisc.svg`.
- **Template pages follow the interface language** ("Elegant · 2" instead of
  "Elegante · 2").
- **No false navigation notices on templates**: uneven grids (3 + 2) no
  longer show "A manual navigation link prevents perfectly symmetric
  navigation" when there is no manual link. The automatic adjustment is now
  informative (`I_NAV_ROUTE_ADJUSTED`); the notice remains for real manual
  links.
- **Renaming an episode renames its menu buttons** that still had the old
  title; buttons you renamed yourself keep their text.
- **The production result is translated** ("ISO created: … (61.2 MB)" with a
  readable size) in the log and in Job history.
- **Output folder must be a full path**: "C:Discs" or "Discs" used to write
  the disc into whatever folder the app was started from.

## 1.1.0 — 2026-11-17

Fix the video, join clips, chapters at scene changes, a quality test, 15 menu
templates, printable covers and labels, a FreeBSD CLI, and a full walkthrough
of the app with its bugs fixed.

### New

- **Fix the video** (Videos › Picture): rotate/mirror, crop (with black
  border detection), brightness/contrast/saturation, noise reduction,
  deinterlacing and a blurred background for vertical videos. One FFmpeg
  chain is shared by the DVD and Blu-ray encoders and by the preview, so the
  preview matches the disc. Older projects open unchanged.
- **Join videos** into one episode with a chapter per clip (`kinodisc-cli
  join`); different sizes, frame rates and silent clips are fine.
- **Chapters at scene changes** (*By scenes*, `kinodisc-cli chapters
  --scenes`).
- **Test quality**: 10 s encoded exactly as on the disc at the planned
  bitrate, side by side with the original, with PSNR and a plain verdict.
- **15 menu templates**: Wedding, Birthday, Travel, Sports, Holidays, Old
  film, Nature, Documentary, Kids and Elegant join the five from 1.0; each has
  its own background colour and decoration.
- **Case cover and disc label** at 300 dpi (DVD 273×183 mm or Blu-ray
  262×148 mm with spine; 118 mm label), saved as PNG or printed at real size.
- **Notice when done** (sound, taskbar) and **shut down when done** with a
  60-second cancel.
- **Relink moved videos**: missing files are reported on open, marked in
  Media and found again in their new folder.
- **Update check**: at most once a day, one request to GitHub, nothing sent;
  shown in the status bar, can be turned off in Help.
- **CLI menus**: discs rendered from the command line now have the same menu
  artwork as the app (titles, labels, thumbnails, items).
- **FreeBSD**: a prebuilt `kinodisc-cli` in every release; CI runs the whole
  headless test suite in a FreeBSD VM.

### Fixes (walkthrough)

- Interlaced sources failed with FFmpeg 9 (removed `-top`); fixed in 1.0.1
  and now also deinterlaced automatically for progressive Blu-ray discs.
- New projects could not be produced (fixed in 1.0.1).
- The menu cache ignored the composed artwork; a changed thumbnail or font
  could reuse an old menu.
- The space meter emptied after applying a template, undo or disc changes.
- Joining clips whose parameters change midway stalled FFmpeg.
- Minimalist template: dark text on the dark canvas.
- One-episode discs and last pages centre their buttons.
- Production dialog layout, readable overlay labels in the light theme,
  developer wording removed from the preview, "font" vs "source" in
  translations, duplicated error messages.
- "Classic Criterion" is now "Classic Editorial" (trademark).

### Performance

- DVD encoding about **5× faster** at the same quality (light statistics
  pass): 4 videos of 1:50 went from 365 s to 66 s.

## 1.0.1 — 2026-11-17

Fixes found by a full walkthrough of 1.0.0. Upgrading is recommended.

### Fixes

- **New projects can be produced again.** A project created in the app
  failed with "Could not load «background.png»" because its empty starting
  background was read as an image; the menu is now composed on its
  background colour (and the empty background is never packaged).
- **Interlaced videos** (camcorders, TV recordings) failed to encode with
  FFmpeg 9, the version Kinodisc downloads: the removed `-top` option is
  replaced by the `setfield` filter on DVD, AVCHD/Blu-ray and HD menus.
- Templates no longer write their own name ("Retro CRT") as the menu title:
  they use the project name, or the title you typed.
- Vertical phone videos keep their side bars in the trimmer, the episode
  strip and thumbnails, as they appear on the disc.
- A recent project whose file was moved or deleted is marked "Not found"
  with a remove button, instead of a raw system error shown twice.
- Translated errors no longer append the Spanish original.
- The episode thumbnail panel no longer shows an internal file name.

### Performance

- DVD encoding is about **5x faster** for the same quality: the first of
  the two passes only gathers statistics now (it trial-encoded every frame
  several times). A 1:50 project with four videos: 365 s → 66 s.
- Cheap quality options for MPEG-2 (intra VLC table, more motion
  predictors): about +0.35 dB on long discs. Previously encoded episodes are
  re-encoded once.

## 1.0.0 — 2026-11-17

DVD Forge is now **Kinodisc**: a redesigned, professional interface, many
discs at once, scene menus, photo slideshows, a disc inspector, real text on
menus, faster DVD encoding and security hardening.

### New name

- The app, CLI (`kinodisc-cli`), crates (`kinodisc-*`) and repository
  (`github.com/Nicolasalucin/kinodisc`; old links redirect) are now Kinodisc.
- Upgrades keep working: the per-user folder `org.dvdforge.desktop`
  (recent projects, history, render cache, tools) moves once to
  `org.kinodisc.app`, `DVDFORGE_*`/`DVD_FORGE_*` environment variables are
  still read, and `.dvdforge-bundle` packages still open (new ones are
  `.kinodisc`).

### Interface

- Light and dark themes that follow the system (View › Theme to force one),
  system font, no text under 11 px, own icon set, one design system for
  every screen.
- Native menu bar (File, Edit, View, Disc, Help) with recent files, theme,
  language and shortcuts; toolbar; status bar with disc space and tools.
- Undo/redo, unsaved-changes marker and prompt, crash-recovery autosave every
  30 s; Save writes to the current file (Save as asks); drag and drop of
  projects and media onto the window.
- Welcome screen with one-click verified tool setup; a new project opens on
  Videos with "Start by adding your videos"; templates explain they need
  episodes; 16:9 and PAL/NTSC from the system region by default.
- Menu editor: text objects, smart guides, right-click menu (duplicate,
  delete, centre, front/back, align, distribute), templates in a drop-down.
- Properties: font picker with live previews, size stepper, weight toggle,
  colour fields with palette, recents and hex; button preview; clearer
  action, thumbnail and D-pad navigation sections.
- Media as a compact list with type filter and a row menu; sequence frames
  reorder by drag and drop; trimmer filmstrip with dimmed cuts and chapter
  marks; disc settings in one panel; About dialog with credits.

### New features

- **Disc folder** output (VIDEO_TS/BDMV), byte-identical to the ISO, in the
  app and with `kinodisc-cli render --folder`.
- **Several discs**: fill each disc or one disc per episode; template menus
  are regenerated per disc and each root menu shows `N / M`
  (`kinodisc-cli split`).
- **Scene menus** generated from chapters (`kinodisc-cli scenes`).
- **Photo slideshows** with cross-fades and music (`kinodisc-cli slideshow`).
- **Disc inspector** for ISO and VIDEO_TS/BDMV folders, with import of
  unencrypted titles as episodes (`kinodisc-cli inspect`).
- **Blu-ray/AVCHD**: each episode has its own playlist and returns to the
  menu (or continues) when it ends; chapter buttons play inside the episode.

### Fixes

- Menu items (template titles, text, images, shapes) were never drawn in the
  editor nor burned on the disc.
- Native Blu-ray muxer wrote a malformed chapter-mark table (wrong chapters
  on every disc built without tsMuxeR); verifier check `BDMV-MARKS` added.
- Preview: the menu was not visible inside the virtual TV.
- Dialogs without `role="dialog"` let editor shortcuts act while typing.
- Inspector parsers hardened against 32-bit offset overflow (seeded tests).

### Performance

- DVD episodes are encoded in parallel (a quarter of the cores, 1–3 jobs;
  `KINODISC_ENCODE_JOBS`): 4 cold episodes 121 s → 73 s on a 12-core PC.
- Start-up JavaScript 378 kB → 259 kB; first paint ≈ 130 ms.

### Security

- No tool lookup in the current folder; per-file SHA-256 of downloaded tools
  checked before use, planted DLLs refused; absolute System32 `curl`/`tar`;
  image-only IPC reads, folder-only "open folder"; CI actions pinned to
  commit SHAs with least privilege; `SHA256SUMS.txt` in releases. Details in
  `docs/security/2026-11-review.md`.

### Credits

Thanks to OhItsStefan, Infinite_Silver483, Narrow-Chard4152,
Mirandopacuenca67 and Carllito7 for finding bugs and suggesting improvements.

## 0.9.0 — 2026-11-17

DVD-Video now works on Windows with one-click tools, a disc queue in the
app, player presets, a much faster start-up, keyboard accessibility and
robustness tests.

### DVD-Video without external ISO tools

- New native **UDF 1.02 + ISO 9660 bridge** writer for DVD-Video
  (`dvdforge-iso::write_dvd_video_iso`): canonical contiguous layout the
  IFO sector offsets rely on, streamed payload, cancellable, deterministic
  with `SOURCE_DATE_EPOCH`. `genisoimage`/`mkisofs`/xorriso are no longer
  needed (`DVDFORGE_DVD_ISO_BUILDER=external` keeps the old path).
  Verified with `dvdforge-verify --deep`, Windows mounting (byte-identical
  VOBs) and libmkiso's independent UDF and ISO 9660 readers.
- **DVDAuthor/Spumux for Windows with one click**: built from the official
  0.7.2 sources by a new CI workflow and published as the
  `tools-dvdauthor-0.7.2` pre-release; **Health → Install** downloads it,
  checks size and SHA-256 and installs it with its DLLs. A full DVD-Video
  renders on Windows with only one-click-installed tools.

### Disc queue in the app

- **📋 Queue**: add the current or any saved projects, reorder, retry and
  **Produce all**; each project is rendered next to its file. The queue
  survives restarts and can be stopped.

### Player presets

- **Player** selector: PlayStation 2, PlayStation 3/4/5, living-room
  Blu-ray player, older DVD player. Tightens bitrate/level limits and adds
  `W_PLAYER_PRESET_STRICT` / `E_PLAYER_PRESET_CONFLICT` notes to the plan.

### Faster start-up and accessibility

- Languages other than Spanish/English and every secondary screen (menu
  canvas, editing, tracks, simulator, VM map, motion, VBR, production) load
  on demand: start-up JavaScript **1072 kB → 376 kB**.
- Visible keyboard focus, `prefers-reduced-motion`, Escape closes dialogs,
  and the menu canvas can be edited with the keyboard (arrows, Shift,
  `[ ]`, Delete, Esc).
- Fix: dialogs opened from the header (Health, Queue, History) were clipped
  and drawn under the canvas.

### Robustness

- Seeded fuzz-style tests in the normal test suite: corrupted DVD images
  for the verifier, HDMV PMT/MovieObject/command parsers, malformed
  SRT/ASS/VTT and corrupted bundles. They found and fixed a verifier crash
  on truncated images.
- CI now fails if any of the 6 languages or any diagnostic code is missing
  a translation (`npm run i18n:check`).

## 0.8.0 — 2026-11-17

Move projects between computers, render many discs in one go, resume
interrupted renders and install FFmpeg with one click.

### Project bundles

- New **📦 Bundle** button and `dvdforge-cli bundle export|import|info`: the
  project plus every video, external audio, subtitle and font file in one
  `.dvdforge-bundle` (deterministic tar + zstd, manifest with size and
  SHA-256 of every file, all paths rewritten to `assets/…`).
- **Open** accepts bundles and unpacks them into a chosen folder. Import
  verifies every file while streaming, rejects path traversal, refuses
  non-empty folders and removes everything if a check fails.
- New codes `E_BUNDLE_CORRUPT`, `E_BUNDLE_SCHEMA`, `E_BUNDLE_DESTINATION`,
  `E_BUNDLE_IO`, `W_BUNDLE_EXTERNAL_ASSET`.

### Batch render queue

- `dvdforge-cli batch <queue.json> [--json] [--resume] [--fail-fast]` renders
  several projects one after another, saves progress to
  `<queue>.state.json` after every item and resumes skipping finished
  items. New codes `E_BATCH_QUEUE`, `E_BATCH_ITEM`, `W_BATCH_PARTIAL`.

### Resume interrupted renders

- Episodes finished by an earlier (interrupted or failed) render are reused
  from the Smart Cache; the log now says which ones and how many, the CLI
  prints these notices, and the production dialog explains that producing
  again does not start over. Verified by killing a render in the middle of
  an episode.

### One-click FFmpeg

- **Health → Install automatically** and `dvdforge-cli toolchain install
  ffmpeg` download the pinned FFmpeg 9.0.2 essentials build (Windows x86_64),
  check its size and SHA-256 before extracting, extract only `ffmpeg.exe` and
  `ffprobe.exe` into the per-user folder (searched before PATH) and record
  their provenance. Other systems get the package-manager command.
- New codes `E_TOOLCHAIN_UNAVAILABLE`, `E_TOOLCHAIN_DOWNLOAD`,
  `E_TOOLCHAIN_CHECKSUM`, `E_TOOLCHAIN_ARCHIVE`, `E_TOOLCHAIN_IO`.

### Engineering

- All new texts and codes are translated in the 6 interface languages
  (`npm run i18n:check` clean). 302 workspace tests pass; clippy clean.
- Known limitation: DVD-Video ISOs still need `genisoimage`/`mkisofs`
  (xorriso) installed; Blu-ray/AVCHD use the built-in UDF writer.

## 0.7.0 — 2026-11-16

Community feedback release: frame rates, menus, localization, audio, direct
import and a guided, family-friendly interface.

### Blu-ray/AVCHD frame rates

- 1080p now accepts **25 and 29.97 fps**, encoded as **PsF** (x264
  fake-interlaced, signalled as 1080i) so every Blu-ray player accepts it, and
  **50/59.94 fps** (AVCHD 2.0 Progressive, H.264 Level 4.2) with the new
  `W_AVCHD_1080P_HFR` compatibility warning.
- The encoder honours the configured H.264 level instead of a fixed 4.1.
- **Fix:** the native BDMV muxer wrote a hardcoded 480p/23.976 video
  attribute in every MPLS/CLPI; it now writes the project's real format/rate.

### Menus

- **Fix:** with FFmpeg 9 and no tsMuxeR (the usual Windows setup) every HDMV
  menu failed to attach (`first pts and dts value must be set`) and the disc
  was silently produced without menus. The native path now muxes the menu
  video from Matroska with real timestamps.
- HD menus are edited on a **1920×1080 / 1280×720 canvas** that matches the
  disc, instead of a 720×480 DVD canvas that squeezed HD backgrounds. Older
  projects are upgraded on open; layouts, fonts and templates scale.
- New **+ Menu screen** action (submenu with Back button, linked from the
  current menu); rename by double click, delete from the menu list. The
  misleading "+ Add" button next to the menus is now "+ Episode".
- Button fonts: any font installed on the computer (searchable picker).
- Thumbnails: menu tools (thumbnails, layouts, button styles) are no longer
  disabled on Blu-ray/AVCHD; one-click "use the episode image" and "pick the
  exact frame" from the Inspector; labelled 📸 Thumbnail button in the trimmer.

### Smart Stream Copy (roadmap v0.7.0)

- `Episode.videoMode` (auto/copy/reencode, default auto). Compliant H.264
  sources (High/Main, allowed level, yuv420p, exact resolution, frame rate —
  including field-rate camcorder 1080i —, scan and bitrate, no start trim) are
  put on AVCHD/Blu-ray discs **without re-encoding**.
- The planner budgets copied episodes at their real bitrate and shares the
  remaining space among re-encoded ones; cache keys include the decision.
- FFprobe import records video profile, level and bitrate. New
  `W_STREAM_COPY_FALLBACK`; the Inspector shows ⚡ copied / ↻ re-encoded and why.
- DVD-Video stream copy is not included yet.

### Audio

- Tracks pointing at a stream the source file does not have are remapped
  (`W_AUDIO_STREAM_REMAPPED`) or replaced by silence (`W_AUDIO_SOURCE_SILENT`)
  instead of failing FFmpeg.
- AVCHD/Blu-ray episodes with different audio languages/track counts are
  adapted to the first episode (`W_AUDIO_LAYOUT_ADAPTED`) instead of aborting.

### Localization

- The English interface is complete; remaining hardcoded Spanish strings are
  translated. Every Rust diagnostic code (139) has an English meaning, so
  warnings, logs and simulator notices follow the interface language.
- Default disc content names ("Main menu", "Next ›") follow the interface
  language. `npm run i18n:check` reports missing keys and codes.

### Family-friendly interface

- Step-by-step **❓ Guide** that opens on first run and jumps to each screen.
- **Simple mode** by default; Animation, VM map and VBR are behind
  **Expert mode**. Plain-language welcome screen and new-project dialog.
- New user guides: `docs/GUIA-DE-USO.md` (Spanish) and `docs/USER_GUIDE.md`.

### Engineering

- `ENCODER_REV` 7. Stream-copy and PsF/HFR unit tests, audio reconciliation
  tests, a stream-copy smoke render, and backend-agnostic BD smoke tests.
- Clippy (Rust 1.100) clean; `cargo test --workspace` green.

## 0.6.0 — 2026-10-31

### Menu Designer 2.0

- Added five curated templates: Cinema Dark, Multi-Page TV Series Grid,
  Classic Criterion, Retro CRT and Minimalist.
- Templates are defined in Rust (`dvdforge-menu::templates`) and exposed to the
  desktop through `menu_templates` / `menu_apply_template`.
- Non-destructive pagination: episodes are partitioned by template capacity,
  page 0 stays the VMGM root, later pages are VTSM EpisodeSelect menus with
  Prev/Next GotoMenu actions, and custom buttons/items/assets are preserved on
  Extras pages.
- Added `W_TEMPLATE_CAPACITY`, `W_MENU_PAGE_OVERFLOW` and
  `W_TEMPLATE_ASSET_MISSING` validation diagnostics.
- Added a template gallery and page-aware menu studio state.

### Motion and transitions

- Added `Menu.transition`: a pre-rendered intro clip with duration/easing
  metadata rendered as a pre-roll before the menu loop.
- DVD and HDMV menu clips concatenate the transition, fade at the boundary,
  delay overlays and audio, and offset the SPU/IG start to the transition end.
- Menu cache identity now includes motion/transition sources, durations and
  easing; `ENCODER_REV` is 6.

### Navigation

- Added deterministic D-Pad symmetry normalization and reachability fallback,
  with `E_NAV_ROUTE_CONFLICT` / `W_NAV_ROUTE_APPROX`.
- Added a canonical `routeHash` to `NavigationGraph`; the simulator displays
  the same route fingerprint used by DVD and HDMV authoring.

### Verification

- Added `BDMV-IG-BUTTONS`, `BDMV-IG-NAV` and `BDMV-MOTION-THUMB`.
- Added `DVD-SPU-BUTTONS` for menu SPU/button structure.
- Extended the smoke suite with DVD/BD multi-page template renders and DVD/BD
  motion-transition renders; all ignored tests pass locally with `bd_info` and
  `dvdforge-verify`.

## 0.5.0 — 2026-10-30

### Native subtitles

- New workspace crate `dvdforge-subtitle` parses SRT, ASS/SSA and WebVTT in
  Rust and rasterizes styled text with `ab_glyph`/`image`.
- Blu-ray/AVCHD text tracks are now rendered to HDMV PGS `.sup` display sets
  and muxed into the combined MKV instead of being ignored.
- DVD subtitles are rasterized to native four-color PNGs and authored through
  Spumux `<spu>` XML, replacing the hardcoded TextSub path; ASS/SSA colors,
  sizes and alignments are preserved by the parser.
- Added font resolution through `fontdb` with explicit project-relative font
  paths, deterministic font fingerprints, safe-area layout, outline/shadow,
  forced cues and bounded 1080p rasterization.
- Persisted `SubtitleTrack.style` (font, size, outline/shadow, colors,
  alignment, safe area, max lines) with schema defaults and regenerated IPC
  bindings; DVD and AVCHD render each track with its own style.

### Audio mastering

- Added per-track `AudioMastering`: optional EBU R128 `loudnorm`, source/stereo/
  5.1 channel modes, explicit up/downmix matrices, codec preference and
  pass-through metadata.
- DVD and AVCHD apply loudness/channel pre-filters, gain and delay in one
  `-af`/`-filter:a:N` chain; the AVCHD encoder now honors per-track bitrate and
  channel layout.
- AVCHD supports multiple audio tracks end to end: FFmpeg per-stream mapping,
  tsMuxeR meta lines, native PMT/MPLS/CLPI descriptors and language registration.
- DTS/LPCM/AC-3 pass-through is selected when `AudioMastering` has no active
  filters and the probed source codec matches; otherwise AC-3 re-encoding is
  used.
- Mastering fields and measured target values are included in the render cache
  key; `ENCODER_REV` was bumped.

### Verification and tests

- Added parser, layout, PGS, four-color Spumux and FFmpeg PGS smoke coverage.
- Validated generated PGS with FFmpeg and Spumux output with DVDAuthor 0.7.2.
- Added verifier checks `BDMV-PGS-DS`, `BDMV-PGS-TS`,
  `BDMV-AUDIO-STREAM`, `DVD-SPU-SEQ` and `DVD-SPU-PALETTE`.
- Added native multi-audio BDMV and tsMuxeR meta/argument tests.
- Preserved v0.4.1 audio warning fixes and all existing i686/native BDMV tests.

## 0.4.1 — 2026-10-30

### Bug fixes

- Episode `gain_db` is now applied to DVD and AVCHD/Blu-ray audio instead of
  only being included in the cache hash.
- DVD and AVCHD audio delay filters are composed into one `-af` chain; negative
  delays pad the track back to the known program duration instead of truncating
  the tail.
- AVCHD/Blu-ray now honors the per-track AC-3 bitrate and channel layout
  (`AudioFormat::Ac3Stereo`/`Ac3Surround51`) instead of always using the
  project-wide channel count.
- External ASS/SSA/VTT subtitle tracks are converted to SRT through FFmpeg before
  Spumux authoring, with an explicit `W_SUBTITLE_STYLE_LOST` warning, instead of
  being fed to Spumux as if they were SubRip.
- Unsupported external subtitle extensions now fail with a clear message instead
  of producing a corrupt subtitle stream.
- `W_AVCHD_SUBTITLES_IGNORED` no longer fires for PGS tracks that are
  stream-copied; it is limited to text/non-PGS bitmap tracks.
- `W_SUBTITLE_STREAM_SOURCE` only applies to text tracks that need FFmpeg
  extraction, not to embedded PGS.
- Added regression tests for gain, padded negative delay, AVCHD filters and PGS
  warning behavior.

## 0.4.0 — 2026-10-30

### Performance and 32-bit memory

- All large media/ISO/M2TS paths use bounded 64 KiB–1 MiB streaming buffers:
  source fingerprints, subtitle/label hashes, UDF payloads, menu M2TS injection
  and burn verification no longer allocate whole files.
- `dvdforge-hdmv` adds `inject_ig_into_menu_m2ts_file`/`_stream`, processing
  192-byte M2TS packets through a 192 KiB buffer and checked `u32` packet counts.
- `vendor/libmkiso` shares node paths with `Arc<str>`, pre-reserves object
  storage, uses 1 MiB payload/digest buffers and adds a file-backed
  `FileSource`. The >4 GiB sparse test no longer reads the image into memory,
  and a 50 GiB BD-50 layout test was added.
- 32-bit Windows builds carry `/LARGEADDRESSAWARE`; i686 core tests and the
  vendored libmkiso tests run in CI.

### Toolchain and native authoring

- `DVDFORGE_TOOLCHAIN_DIR` and portable `toolchain/`/`bin/` directories beside
  the executable are searched before resources, system prefixes and PATH.
- tsMuxeR is optional. A native Rust + FFmpeg BDMV muxer builds the movie
  M2TS, `index.bdmv`, `MovieObject.bdmv`, MPLS, CLPI, chapter marks and HDMV IG
  menu clips when tsMuxeR is unavailable or the host is 32-bit.
- `MuxBackend` and `DVDFORGE_MUXER` select auto/native/tsMuxeR; 64-bit hosts
  keep the tsMuxeR default.

### Blu-ray PGS pass-through

- Active `hdmv_pgs_subtitle` tracks are stream-copied into AVCHD/Blu-ray and
  registered in MPLS STN and CLPI program/sequence info.
- DVD-Video keeps `W_BITMAP_SUBTITLE_UNSUPPORTED`; non-PGS bitmap codecs still
  warn. PGS delay emits `W_PGS_DELAY_IGNORED` and mixed episode layouts emit
  `W_PGS_LAYOUT_MISMATCH`.
- Cache inputs include PGS metadata; `ENCODER_REV` is now 3.

### FreeBSD

- New `dvdforge-burn` FreeBSD backend: `camcontrol` enumeration/eject,
  `dvd+rw-mediainfo` probing, `growisofs` burning with `xorriso` fallback and
  bounded read-back verification.
- FreeBSD tool discovery and system prefixes; CI compiles the headless
  workspace in a native FreeBSD VM and cross-checks the pure crates.

### Release

- Release profile uses thin LTO, one codegen unit and stripped symbols.
- CI/release matrix covers Windows x86_64/i686 (x86 WebView2), Linux
  x86_64/i686 and macOS arm64/x86_64. Publishes
  `dvdforge-cli-i686-pc-windows-msvc.zip` and
  `dvdforge-cli-i686-unknown-linux.tar.gz`.
- Workspace, desktop package and Tauri bundle versions bumped to 0.4.0.

## 0.3.0 — 2026-10-30

### Safety

- New `dvdforge-verify` read-only structural verifier for UDF, BDMV and
  DVD-Video images.
- `dvdforge-cli verify <iso> [--deep] [--json] [--strict]`.
- Render and burn now run structural verification automatically; a failed
  verification blocks burning.
- DVD-9 layer break is applied to the VTS PGC cell (SPLIP flag) and aligned to
  16-sector ECC blocks.
- Project save validates the project before writing.

### Performance

- Smart render cache v2 with `ArtifactKind`, full `fp2:` SHA-256 source
  fingerprints, canonical `inputs_hash`, encoder revision and toolchain hash.
- Menu videos and intro clips are cached in addition to episode artifacts.
- SQLite migration to `artifact_cache_v2`, cache stats and LRU pruning.
- MPEG-2 two-pass tuning: Lanczos scaling, RD/Trellis, dynamic DC precision,
  closed GOPs and exact PAL/NTSC GOP lengths.
- AVCHD H.264 hardware encoding (NVENC, QSV, VAAPI, AMF, VideoToolbox) with
  one-frame driver smoke tests and automatic CPU/libx264 fallback.

### Media import and UX

- FFprobe chapters, audio titles/default/commentary and subtitle stream
  metadata (language, title, default, forced, bitmap) are imported from MKV/MP4.
- Chapters can be imported from the source file inside the active trim range.
- Bitmap subtitles (PGS/VobSub/DVB) are detected and rejected with a diagnostic
  instead of breaking the Spumux text pipeline.
- IPC errors for recent projects, job history, menu previews and project save
  are surfaced instead of being silently discarded.

### Tests and release

- Added >4 GiB sparse UDF 2.50 and Tag 266 EFE tests.
- Added HDMV 12-byte opcode round-trips, IG TS reassembly and multi-width PGS
  slot tests.
- Added DVD IFO/BUP and PGC verifier tests, layer-break tests, cache-key
  invalidation tests and mid-file fingerprint tests.
- Version bumped to 0.3.0 across the workspace, desktop package and Tauri
  bundle.
