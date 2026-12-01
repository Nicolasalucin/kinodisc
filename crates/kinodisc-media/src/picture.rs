//! The kind of the picture at a moment of a video (I, P or B), shown next to
//! the clock of the trim timeline. ffprobe reads a short interval around the
//! moment, never the whole file.

use crate::MediaError;
use kinodisc_toolchain::{resolve_binary, MEDIA_PROTOCOL_WHITELIST};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// How a picture is coded: whole (I), from earlier ones (P), or from earlier
/// and later ones (B).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureKind {
    I,
    P,
    B,
}

/// Seconds read before the moment. ffprobe starts an interval at a key
/// picture near the start it is given: the one before it in a file with an
/// index (MP4, Matroska), the one AFTER it in a file without (an MPEG
/// program stream). Two seconds are longer than the GOP of a disc stream and
/// of most cameras, so the picture of the moment is inside the interval.
const LEAD_SECONDS: f64 = 2.0;

/// Second try, when the first interval began after the moment: a file
/// without an index whose key pictures are further apart.
const FAR_LEAD_SECONDS: f64 = 12.0;

/// Seconds read after the moment. ffprobe ends an interval at the first
/// PACKET past its end, and packets come in coding order: a picture that
/// later B pictures lean on is read before them. One second is longer than
/// the longest run of B pictures an encoder makes (16 at 23.976 per second
/// are 0.71 s), so every picture up to the moment has been read by then.
const TAIL_SECONDS: f64 = 1.0;

/// The kind of the picture shown at `time_ms`, counted from the start of the
/// file as FFmpeg's `-ss` counts it (a file's own clock may start elsewhere).
/// `None` when ffprobe names no picture there: a stream without picture
/// types, no video, or a moment more than a second past the last picture.
pub async fn picture_kind_at(
    path: impl AsRef<Path>,
    time_ms: u64,
) -> Result<Option<PictureKind>, MediaError> {
    let path = path.as_ref();
    if !path.is_file() {
        return Err(MediaError::NotAFile(path.display().to_string()));
    }
    let start = start_seconds(path).await?;
    let target = start + time_ms as f64 / 1_000.0;
    let target_ms = (target * 1_000.0).round() as i64;
    for lead in [LEAD_SECONDS, FAR_LEAD_SECONDS] {
        let from_start = reads_from_start(start, target, lead);
        let csv = run_ffprobe(
            path,
            &[
                "-select_streams",
                "v:0",
                "-read_intervals",
                &read_interval(start, target, lead),
                "-show_entries",
                "frame=best_effort_timestamp_time,pict_type",
            ],
        )
        .await?;
        if let Some(kind) = pick_picture(&csv, target_ms, from_start) {
            return Ok(Some(kind));
        }
        if from_start {
            break;
        }
    }
    Ok(None)
}

/// Where the file's own clock starts, in seconds (0 when it does not say).
async fn start_seconds(path: &Path) -> Result<f64, MediaError> {
    let text = run_ffprobe(path, &["-show_entries", "format=start_time"]).await?;
    Ok(text
        .lines()
        .find_map(|line| line.trim().trim_end_matches(',').parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite())
        .unwrap_or(0.0))
}

async fn run_ffprobe(path: &Path, arguments: &[&str]) -> Result<String, MediaError> {
    let mut command = Command::from(kinodisc_toolchain::background_command(resolve_binary(
        "ffprobe",
    )));
    command
        .args(["-v", "error"])
        .arg("-protocol_whitelist")
        .arg(MEDIA_PROTOCOL_WHITELIST)
        .args(arguments)
        .args(["-of", "csv=p=0"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // The read starts at a key picture near the moment: seconds at most.
    let output = tokio::time::timeout(Duration::from_secs(120), command.output())
        .await
        .map_err(|_| MediaError::Timeout)??;
    if !output.status.success() {
        return Err(MediaError::FfprobeFailed {
            code: output.status.code().unwrap_or(-1),
            stderr: String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(400)
                .collect(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Whether the interval for this moment begins at the first picture of the
/// file (then a moment before every picture read shows the first one).
fn reads_from_start(start: f64, target: f64, lead: f64) -> bool {
    target - lead <= start
}

/// The `-read_intervals` value: from `lead` seconds before the moment (from
/// the beginning of the file when that is before its start) to
/// `TAIL_SECONDS` after it. Both ends are times of the file's own clock; an
/// end written with `+` would be counted from wherever the read began.
pub fn read_interval(start: f64, target: f64, lead: f64) -> String {
    let end = (target + TAIL_SECONDS).max(0.001);
    if reads_from_start(start, target, lead) {
        format!("%{end:.3}")
    } else {
        format!("{:.3}%{end:.3}", target - lead)
    }
}

/// `time,kind` lines of ffprobe, in milliseconds of the file's own clock.
pub fn parse_pictures(csv: &str) -> Vec<(i64, PictureKind)> {
    csv.lines()
        .filter_map(|line| {
            let mut fields = line.trim().split(',');
            let seconds = fields.next()?.trim().parse::<f64>().ok()?;
            let kind = match fields.next()?.trim() {
                "I" => PictureKind::I,
                "P" => PictureKind::P,
                "B" => PictureKind::B,
                _ => return None,
            };
            seconds
                .is_finite()
                .then_some(((seconds * 1_000.0).round() as i64, kind))
        })
        .collect()
}

/// How long before the moment the picture on screen may have started. A
/// read past the end of a file lists pictures of its last GOP whatever the
/// moment asked for: an older picture than this is not the one on screen.
const MAX_AGE_MS: i64 = 1_000;

/// The picture on screen at `target_ms`: the last one that starts at or
/// before it (1 ms of slack for the rounding of the caller's figure) and not
/// more than `MAX_AGE_MS` before it. When every picture read starts later:
/// the first one if the read began at the start of the file (`from_start`),
/// and nothing otherwise, because the read began after the moment and its
/// picture was never listed.
pub fn pick_picture(csv: &str, target_ms: i64, from_start: bool) -> Option<PictureKind> {
    let mut pictures = parse_pictures(csv);
    pictures.sort_by_key(|(time, _)| *time);
    match pictures
        .iter()
        .rev()
        .find(|(time, _)| *time <= target_ms + 1)
    {
        Some((time, kind)) => (target_ms - time <= MAX_AGE_MS).then_some(*kind),
        None => pictures
            .first()
            .filter(|_| from_start)
            .map(|(_, kind)| *kind),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str =
        "0.000000,I\n0.125125,P\n0.041708,B\n0.083417,B\n0.250250,P\n0.166833,B\n0.208542,B\n";

    #[test]
    fn pictures_are_read_from_the_csv() {
        let pictures = parse_pictures(CSV);
        assert_eq!(pictures.len(), 7);
        assert_eq!(pictures[0], (0, PictureKind::I));
        assert_eq!(pictures[1], (125, PictureKind::P));
        assert_eq!(pictures[2], (42, PictureKind::B));
        // A file's clock may start below zero.
        assert_eq!(parse_pictures("-0.021000,I\n"), vec![(-21, PictureKind::I)]);
    }

    #[test]
    fn the_picture_on_screen_is_the_last_one_started() {
        assert_eq!(pick_picture(CSV, 0, true), Some(PictureKind::I));
        assert_eq!(pick_picture(CSV, 41, true), Some(PictureKind::B));
        assert_eq!(pick_picture(CSV, 60, true), Some(PictureKind::B));
        assert_eq!(pick_picture(CSV, 125, true), Some(PictureKind::P));
        assert_eq!(pick_picture(CSV, 130, true), Some(PictureKind::P));
        assert_eq!(pick_picture(CSV, 1_200, false), Some(PictureKind::P));
        // Well past the last picture read there is nothing to name.
        assert_eq!(pick_picture(CSV, 9_000, false), None);
        assert_eq!(pick_picture(CSV, 9_000, true), None);
    }

    #[test]
    fn a_read_that_began_after_the_moment_names_nothing() {
        // A program stream: the read began at the key picture after the
        // moment (7.26 s) although 6.9 s was asked for.
        let late = "7.260000,I\n7.300000,B\n7.340000,B\n7.380000,P\n";
        assert_eq!(pick_picture(late, 7_000, false), None);
        assert_eq!(pick_picture(late, 7_300, false), Some(PictureKind::B));
        // From the start of a file whose clock begins at 0.54 s, a moment
        // before the first picture shows that picture.
        let first = "0.540000,I\n0.580000,B\n";
        assert_eq!(pick_picture(first, 530, true), Some(PictureKind::I));
    }

    #[test]
    fn the_interval_reaches_back_and_past_the_moment() {
        // In the middle of a file: two seconds before, one after.
        assert_eq!(read_interval(0.0, 10.0, LEAD_SECONDS), "8.000%11.000");
        assert!(!reads_from_start(0.0, 10.0, LEAD_SECONDS));
        // Near the start: from the beginning, with no start to seek to.
        assert_eq!(read_interval(0.53, 1.15, LEAD_SECONDS), "%2.150");
        assert!(reads_from_start(0.53, 1.15, LEAD_SECONDS));
        // The far try of the same moment in a longer file.
        assert_eq!(read_interval(0.0, 30.0, FAR_LEAD_SECONDS), "18.000%31.000");
        // The end is never written with a plus sign: that form is counted
        // from the key picture the read began at, not from the moment.
        assert!(!read_interval(0.0, 10.0, LEAD_SECONDS).contains('+'));
    }

    #[test]
    fn lines_without_a_kind_are_left_out() {
        assert_eq!(pick_picture("", 0, true), None);
        assert_eq!(pick_picture("N/A,I\n0.5,?\n", 500, true), None);
        assert_eq!(
            pick_picture("1.000000,I,extra\n", 0, true),
            Some(PictureKind::I)
        );
    }
}
