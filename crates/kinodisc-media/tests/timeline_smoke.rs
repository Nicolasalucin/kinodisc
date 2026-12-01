use kinodisc_media::picture::{parse_pictures, picture_kind_at, PictureKind};
use kinodisc_media::waveform::audio_peaks;
use kinodisc_toolchain::resolve_binary;
use std::path::Path;
use std::process::Command;

fn ffprobe_csv(clip: &Path, arguments: &[&str]) -> String {
    let output = Command::new(resolve_binary("ffprobe"))
        .args(["-v", "error"])
        .args(arguments)
        .args(["-of", "csv=p=0"])
        .arg(clip)
        .output()
        .expect("ffprobe");
    assert!(
        output.status.success(),
        "ffprobe failed on {}",
        clip.display()
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Where the file's clock starts (ms) and every picture of the file by
/// display time (ms of that clock), read without any interval.
fn whole_file_pictures(clip: &Path) -> (i64, Vec<(i64, PictureKind)>) {
    let start = ffprobe_csv(clip, &["-show_entries", "format=start_time"])
        .lines()
        .find_map(|line| line.trim().trim_end_matches(',').parse::<f64>().ok())
        .unwrap_or(0.0);
    let mut pictures = parse_pictures(&ffprobe_csv(
        clip,
        &[
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=best_effort_timestamp_time,pict_type",
        ],
    ));
    pictures.sort_by_key(|(time, _)| *time);
    ((start * 1_000.0).round() as i64, pictures)
}

/// Asks for the kind in the middle of the time each picture is on screen
/// and compares it with the whole-file list.
async fn check_every_picture(clip: &Path) {
    let (start, pictures) = whole_file_pictures(clip);
    assert!(pictures.len() >= 90, "{}", clip.display());
    for kind in [PictureKind::I, PictureKind::P, PictureKind::B] {
        assert!(
            pictures.iter().any(|(_, found)| *found == kind),
            "{} has no {kind:?} picture",
            clip.display()
        );
    }
    for (number, (time, kind)) in pictures.iter().enumerate() {
        let next = pictures
            .get(number + 1)
            .map_or(time + 40, |(time, _)| *time);
        let middle = (time + next) / 2 - start;
        if middle < 0 {
            continue;
        }
        assert_eq!(
            picture_kind_at(clip, middle as u64).await.expect("kind"),
            Some(*kind),
            "picture {number} at {middle} ms of {}",
            clip.display()
        );
    }
}

fn make_video(clip: &Path, seconds: u32, codec: &[&str]) {
    let made = Command::new(resolve_binary("ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i"])
        .arg(format!("testsrc2=size=320x240:rate=24:duration={seconds}"))
        .args(codec)
        // MPEG-2: no extra key pictures at the cuts of the test pattern.
        // (x264 stops using B pictures when it is given this.)
        .args(if codec.contains(&"mpeg2video") {
            &["-sc_threshold", "1000000000"][..]
        } else {
            &[]
        })
        .arg(clip)
        .status()
        .expect("ffmpeg");
    assert!(made.success(), "ffmpeg could not make {}", clip.display());
}

/// A 4 s clip made by FFmpeg: MPEG-2 video at 24 pictures per second with a
/// GOP of 12 and two B pictures (I B B P B B P...), and a sound track that
/// is silent for 2 s and then a full-scale tone on the left channel only.
/// Then three more clips for the kinds of picture: a program stream, one
/// with key pictures far apart, and H.264 in MP4.
#[tokio::test]
#[ignore = "requiere ffmpeg y ffprobe"]
async fn the_timeline_reads_the_sound_and_the_picture_kinds() {
    let dir = std::env::temp_dir().join(format!("kinodisc-timeline-smoke-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let clip = dir.join("clip.mkv");
    let made = Command::new(resolve_binary("ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24:duration=4",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "aevalsrc=exprs='if(gte(t,2),0.95*sin(2*PI*440*t),0)|0':sample_rate=48000:duration=4",
        ])
        .args([
            "-c:v",
            "mpeg2video",
            "-b:v",
            "1500k",
            "-g",
            "12",
            "-bf",
            "2",
        ])
        .args(["-sc_threshold", "1000000000"])
        .args(["-c:a", "pcm_s16le"])
        .arg(&clip)
        .status()
        .expect("ffmpeg");
    assert!(made.success(), "ffmpeg could not make the clip");

    // Sound: 16 buckets of 250 ms. The first 2 s are silent on both channels;
    // the last 2 s carry the tone on the left one and nothing on the right.
    let peaks = audio_peaks(&clip, 0, 4_000, 16).await.expect("peaks");
    assert_eq!(peaks.buckets, 16);
    assert_eq!(peaks.peaks.len(), 32);
    for bucket in 0..7 {
        assert!(
            peaks.peaks[bucket * 2] <= 2,
            "left of bucket {bucket}: {:?}",
            peaks.peaks
        );
    }
    for bucket in 9..16 {
        assert!(
            peaks.peaks[bucket * 2] >= 200,
            "left of bucket {bucket}: {:?}",
            peaks.peaks
        );
    }
    for bucket in 0..16 {
        assert!(
            peaks.peaks[bucket * 2 + 1] <= 2,
            "right of bucket {bucket}: {:?}",
            peaks.peaks
        );
    }
    // A track the file does not have is an error, not an empty outline.
    assert!(matches!(
        audio_peaks(&clip, 1, 4_000, 16).await,
        Err(kinodisc_media::MediaError::NoAudioTrack(2))
    ));

    // Pictures: every one of the clip against the list of the whole file.
    check_every_picture(&clip).await;
    // Half a second past the end the picture on screen is still the last
    // one; a minute past it there is nothing to name.
    let last = whole_file_pictures(&clip).1.last().expect("pictures").1;
    assert_eq!(
        picture_kind_at(&clip, 4_400).await.expect("kind"),
        Some(last)
    );
    assert_eq!(picture_kind_at(&clip, 60_000).await.expect("kind"), None);

    // A program stream has no index and its clock does not start at 0:
    // ffprobe begins a read at the key picture AFTER the time asked for.
    let program = dir.join("program.mpg");
    make_video(
        &program,
        4,
        &[
            "-c:v",
            "mpeg2video",
            "-b:v",
            "1500k",
            "-g",
            "12",
            "-bf",
            "2",
        ],
    );
    assert!(whole_file_pictures(&program).0 > 100);
    check_every_picture(&program).await;

    // The same with key pictures 3 s apart: further than the first read
    // reaches back, so the second, longer read has to find the picture.
    let sparse = dir.join("sparse.mpg");
    make_video(
        &sparse,
        8,
        &[
            "-c:v",
            "mpeg2video",
            "-b:v",
            "1500k",
            "-g",
            "72",
            "-bf",
            "2",
        ],
    );
    check_every_picture(&sparse).await;

    // H.264 in MP4: an index, key pictures 3 s apart, runs of 3 B pictures.
    let film = dir.join("film.mp4");
    make_video(
        &film,
        6,
        &[
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-g",
            "72",
            "-bf",
            "3",
            // A fixed run of B pictures: left alone, x264 uses none here.
            "-x264-params",
            "b-adapt=0",
        ],
    );
    check_every_picture(&film).await;

    let _ = std::fs::remove_dir_all(&dir);
}
