#!/usr/bin/env python3
"""Run every kinodisc-cli subcommand once, plus invalid inputs, for QA.

    python -I scripts/qa/cli_matrix.py <kinodisc-cli> <work dir>

Works on copies of fixtures/projects in <work dir>, with a fresh
XDG_DATA_HOME and KINODISC_CACHE_DIR per call. Does not render discs (the disc
baseline covers renders) and never burns: `burn` and `devices` only print
their help or the drive list. Prints a table and writes <work dir>/matrix.json.
An invalid value must exit non-zero and leave the project file unchanged.

Set KINODISC_TOOLCHAIN_DIR to a folder with ffmpeg, ffprobe, dvdauthor and
spumux: each call gets an empty data folder, so `doctor` (which exits 1 when
a required tool is missing) only passes with that variable set.
"""
import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
FIXTURES = REPO / "fixtures" / "projects"


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest() if Path(path).exists() else None


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    cli = Path(sys.argv[1]).resolve()
    work = Path(sys.argv[2]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    proj_dir = work / "projects"
    if not proj_dir.exists():
        shutil.copytree(FIXTURES, proj_dir)
    dvd = proj_dir / "minimal.json"
    avchd = proj_dir / "avchd-dvd5.json"
    bd = proj_dir / "bd25-menu.json"
    clip = proj_dir / "assets" / "episode-01.mp4"
    clip2 = proj_dir / "assets" / "episode-02.mp4"
    newp = work / "new.json"

    calls = 0

    def run(args, timeout=600):
        nonlocal calls
        calls += 1
        env = dict(os.environ)
        env["XDG_DATA_HOME"] = str(work / "env" / f"{calls}")
        env["KINODISC_CACHE_DIR"] = str(work / "env" / f"{calls}" / "cache")
        r = subprocess.run([str(cli), *map(str, args)], capture_output=True, text=True,
                           encoding="utf-8", errors="replace", env=env, timeout=timeout)
        return r.returncode, (r.stdout + r.stderr).strip()

    # (label, args, expect: "ok" | "fail", project the call must leave untouched or None)
    cases = [
        ("help", ["help"], "ok", None),
        ("version", ["version"], "ok", None),
        ("doctor", ["doctor"], "ok", None),
        ("doctor --json", ["doctor", "--json"], "ok", None),
        ("probe", ["probe", clip], "ok", None),
        ("probe --json", ["probe", clip, "--json"], "ok", None),
        ("plan dvd", ["plan", dvd], "ok", None),
        ("plan avchd", ["plan", avchd], "ok", None),
        ("plan bd", ["plan", bd, "-o", work / "plan-bd.json"], "ok", None),
        ("plan --probe", ["plan", dvd, "--probe"], "ok", None),
        ("template --list", ["template", "--list"], "ok", None),
        ("project new dvd", ["project", "new", newp, clip, clip2, "--name", "Matriz", "--mode", "dvd",
                             "--standard", "pal", "--aspect", "16:9", "--capacity", "dvd5"], "ok", None),
        ("project show", ["project", "show", newp], "ok", None),
        ("project add", ["project", "add", newp, clip], "ok", None),
        ("project menu", ["project", "menu", newp, "--template", "elegant", "--title", "Matriz",
                          "--idle", "play-all", "--idle-seconds", "30"], "ok", None),
        ("project intro", ["project", "intro", newp, proj_dir / "assets" / "intro.mp4"], "ok", None),
        ("project intro --remove", ["project", "intro", newp, "--remove"], "ok", None),
        ("project trim", ["project", "trim", newp, "1", "1", "-"], "ok", None),
        ("project episodes", ["project", "episodes", newp, "--after", "menu"], "ok", None),
        ("project passes", ["project", "passes", newp, "full"], "ok", None),
        ("project menu --none", ["project", "menu", newp, "--none"], "ok", None),
        ("project menu music without a menu", ["project", "menu", newp, "--idle", "wait"], "fail", newp),
        ("plan without a menu", ["plan", newp], "ok", None),
        ("project menu template again", ["project", "menu", newp, "--template", "elegant"], "ok", None),
        ("project bitrate", ["project", "bitrate", newp, "1", "3000", "--peak", "6000"], "ok", None),
        ("project bitrate auto", ["project", "bitrate", newp, "1", "auto"], "ok", None),
        ("project picture vhs", ["project", "picture", newp, "all", "--preset", "vhs"], "ok", None),
        ("project picture none", ["project", "picture", newp, "1", "--preset", "none"], "ok", None),
        ("project picture bad preset", ["project", "picture", newp, "1", "--preset", "betamax"], "fail", newp),
        ("project picture bad episode", ["project", "picture", newp, "99", "--preset", "vhs"], "fail", newp),
        ("template apply", ["template", newp, "compact-index", "-o", work / "templated.json"], "ok", None),
        ("scenes", ["scenes", newp, "-o", work / "scenes.json"], "ok", None),
        ("chapters --scenes", ["chapters", newp, "--scenes", "-o", work / "chapters.json"], "ok", None),
        ("split --per-episode", ["split", newp, "--per-episode"], "ok", None),
        ("split --compare", ["split", newp, "--compare", "3"], "ok", None),
        ("split --discs 2", ["split", newp, "--discs", "2"], "ok", None),
        ("split --discs too many", ["split", newp, "--discs", "99"], "fail", None),
        ("bundle export", ["bundle", "export", newp, "-o", work / "matriz.kinodisc"], "ok", None),
        ("bundle info", ["bundle", "info", work / "matriz.kinodisc"], "ok", None),
        ("bundle info --json", ["bundle", "info", work / "matriz.kinodisc", "--json"], "ok", None),
        ("bundle import", ["bundle", "import", work / "matriz.kinodisc", "-o", work / "imported"], "ok", None),
        ("join", ["join", clip, clip2, "-o", work / "joined.mp4"], "ok", None),
        ("slideshow", ["slideshow", proj_dir / "assets" / "background.png", proj_dir / "assets" / "background.png",
                       "-o", work / "slides", "--seconds", "2", "--fade", "0.5"], "ok", None),
        ("slideshow --motion soft", ["slideshow", proj_dir / "assets" / "background.png", proj_dir / "assets" / "background.png",
                                     "-o", work / "slides-motion", "--seconds", "2", "--fade", "0.5", "--motion", "soft"], "ok", None),
        ("slideshow --motion bad", ["slideshow", proj_dir / "assets" / "background.png", "-o", work / "slides-bad",
                                    "--motion", "wobble"], "fail", None),
        ("devices", ["devices"], "ok", None),
        ("devices --json", ["devices", "--json"], "ok", None),
        ("burn (no args)", ["burn"], "fail", None),
        ("project gop on avchd", ["project", "gop", avchd, "2"], "ok", None),
        # invalid inputs: refused, project unchanged
        ("project gop 9", ["project", "gop", avchd, "9"], "fail", avchd),
        ("project gop on dvd", ["project", "gop", dvd, "2"], "fail", dvd),
        ("project trim past the end", ["project", "trim", newp, "1", "99999", "-"], "fail", newp),
        ("project trim bad episode", ["project", "trim", newp, "99", "1", "2"], "fail", newp),
        ("project episodes bad", ["project", "episodes", newp, "--after", "nowhere"], "fail", newp),
        ("project passes bad", ["project", "passes", newp, "triple"], "fail", newp),
        ("project bitrate too low", ["project", "bitrate", newp, "1", "10"], "fail", newp),
        ("project bitrate peak below rate", ["project", "bitrate", newp, "1", "4000", "--peak", "3000"], "fail", newp),
        ("project bitrate bad episode", ["project", "bitrate", newp, "99", "3000"], "fail", newp),
        ("project bitrate auto with peak", ["project", "bitrate", newp, "1", "auto", "--peak", "5000"], "fail", newp),
        ("project menu bad template", ["project", "menu", newp, "--template", "no-such"], "fail", newp),
        ("project menu idle bad", ["project", "menu", newp, "--idle", "dance"], "fail", newp),
        ("project subtitles missing file", ["project", "subtitles", newp, work / "nope.srt"], "fail", newp),
        ("project new bad mode", ["project", "new", work / "bad.json", clip, "--mode", "vhs"], "fail", None),
        ("project new avchd pal 1080i", ["project", "new", work / "pal-hd.json", clip, "--mode", "avchd",
                                         "--standard", "pal", "--resolution", "1080i"], "ok", None),
        ("project new 480i pal refused", ["project", "new", work / "pal-480.json", clip, "--mode", "avchd",
                                          "--standard", "pal", "--resolution", "480i"], "fail", None),
        ("project new dvd with a resolution refused", ["project", "new", work / "dvd-576.json", clip, "--mode", "dvd",
                                                       "--standard", "ntsc", "--resolution", "576i"], "fail", None),
        ("plan missing file", ["plan", work / "nope.json"], "fail", None),
        ("probe missing file", ["probe", work / "nope.mp4"], "fail", None),
        ("render bad mode", ["render", newp, "--mode", "laserdisc"], "fail", newp),
        ("render bad encoder", ["render", newp, "--encoder", "turbo"], "fail", newp),
        ("render bad cpu", ["render", newp, "--cpu", "all"], "fail", newp),
        ("unknown command", ["frobnicate"], "fail", None),
    ]

    rows = []
    for label, args, expect, guarded in cases:
        before = sha(guarded) if guarded else None
        try:
            rc, out = run(args)
        except subprocess.TimeoutExpired:
            rc, out = -1, "timeout"
        after = sha(guarded) if guarded else None
        good = (rc == 0) if expect == "ok" else (rc != 0)
        untouched = before == after
        verdict = "PASS" if good and untouched else "FAIL"
        rows.append({"case": label, "args": [str(a) for a in args], "expect": expect, "rc": rc,
                     "project_untouched": untouched if guarded else None, "verdict": verdict,
                     "output": out[-1500:]})
        print(f"{verdict}  rc={rc:>3}  {label}" + ("" if untouched else "  (PROJECT CHANGED)"))

    (work / "matrix.json").write_text(json.dumps(rows, ensure_ascii=False, indent=1), encoding="utf-8")
    failed = [r for r in rows if r["verdict"] != "PASS"]
    print(f"\n{len(rows) - len(failed)}/{len(rows)} cases pass; details in {work / 'matrix.json'}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
