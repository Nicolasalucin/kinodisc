use kinodisc_domain::{AspectRatio, DvdProfile, FrameRate, TvStandard};
use kinodisc_dvd::{AudioEncodeConfig, DvdEncoder, EncodeRequest, VideoEncodeConfig};
use kinodisc_toolchain::resolve_binary;
use std::path::Path;
use std::process::Command;

/// Mean brightness (0 to 255) of the first picture of a video file.
fn first_picture_brightness(file: &Path) -> f64 {
    let output = Command::new(resolve_binary("ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(file)
        .args(["-frames:v", "1", "-vf", "scale=64:48,format=gray"])
        .args(["-f", "rawvideo", "-"])
        .output()
        .expect("ffmpeg");
    assert!(
        output.status.success(),
        "first picture of {}",
        file.display()
    );
    assert_eq!(output.stdout.len(), 64 * 48);
    output
        .stdout
        .iter()
        .map(|value| f64::from(*value))
        .sum::<f64>()
        / (64.0 * 48.0)
}

/// Seconds of silence before the first sound of an audio file.
fn first_sound_seconds(file: &Path) -> f64 {
    let output = Command::new(resolve_binary("ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(file)
        .args(["-ac", "1", "-ar", "8000", "-f", "s16le", "-"])
        .output()
        .expect("ffmpeg");
    assert!(output.status.success(), "sound of {}", file.display());
    let first = output
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .position(|sample| i16::from_le_bytes(*sample).unsigned_abs() > 3_000)
        .expect("a sound");
    first as f64 / 8_000.0
}

/// A cut at the start of a file without an index (an MPEG program stream).
/// FFmpeg's seek lands there on the key picture after the time asked for;
/// before 1.3.7 the second pass then met more pictures than the first one
/// had counted and the encode failed with "Operation not permitted".
///
/// The clip tells its own time: the picture fades in from black over its 12 s
/// (about 18 levels a second, under noise so that its pictures are as large
/// as a real video's and the seek lands where it would), and the sound is
/// silent until second 6.
#[tokio::test]
#[ignore = "requiere ffmpeg y ffprobe"]
async fn a_cut_in_a_program_stream_starts_at_the_cut() {
    let dir = std::env::temp_dir().join(format!("kinodisc-cut-smoke-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let source = dir.join("source.mpg");
    let made = Command::new(resolve_binary("ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i"])
        .arg(
            "color=c=white:size=720x480:rate=25:duration=12,fade=t=in:st=0:d=12,noise=alls=30:allf=t+u",
        )
        .args(["-f", "lavfi", "-i"])
        .arg("aevalsrc=exprs='if(gte(t,6),0.5*sin(2*PI*440*t),0)':sample_rate=48000:duration=12")
        .args([
            "-c:v",
            "mpeg2video",
            "-b:v",
            "4000k",
            "-g",
            "12",
            "-bf",
            "2",
            "-sc_threshold",
            "1000000000",
        ])
        .args(["-c:a", "mp2", "-b:a", "224k", "-f", "mpeg"])
        .arg(&source)
        .status()
        .expect("ffmpeg");
    assert!(made.success(), "source clip");

    let request = EncodeRequest {
        input: source.clone(),
        output_dir: dir.clone(),
        stem: "cut".to_string(),
        video: VideoEncodeConfig {
            video_kbps: 4_000,
            maxrate_kbps: 8_000,
            profile: DvdProfile::D1,
            standard: TvStandard::Ntsc,
            aspect: AspectRatio::FourThree,
            gop_frames: 18,
            b_frames: 2,
            interlaced: false,
            top_field_first: true,
            scale_mode: kinodisc_domain::VideoScaleMode::Stretch,
            pre_filter: None,
            full_first_pass: false,
            film_pulldown: false,
        },
        audio_tracks: vec![AudioEncodeConfig {
            source_stream: 1,
            bitrate_kbps: 192,
            channels: 2,
            sample_rate: 48_000,
            pre_filter: None,
            gain_db: 0.0,
            delay_ms: 0,
            duration_ms: 0,
            silent: false,
        }],
        trim: None,
        trim_start_ms: Some(4_000),
        trim_end_ms: Some(10_000),
        fps: FrameRate::NTSC,
        passlog: dir.join("cut.passlog"),
    };
    let outputs = DvdEncoder::default()
        .encode(&request)
        .await
        .expect("the cut episode encodes");

    // Six seconds at 29.97 pictures per second.
    let pictures = String::from_utf8_lossy(
        &Command::new(resolve_binary("ffprobe"))
            .args(["-v", "error", "-select_streams", "v:0", "-count_packets"])
            .args(["-show_entries", "stream=nb_read_packets", "-of", "csv=p=0"])
            .arg(&outputs.video_m2v)
            .output()
            .expect("ffprobe")
            .stdout,
    )
    .trim()
    .trim_end_matches(',')
    .parse::<u64>()
    .expect("picture count");
    assert!((179..=181).contains(&pictures), "{pictures} pictures");

    // The first picture is the one at second 4 of the source, not the key
    // picture after it: a third of a second later is 6 levels up.
    let brightness = first_picture_brightness(&outputs.video_m2v);
    let at_the_cut = first_picture_brightness_at(&source, 4.0);
    assert!(
        (brightness - at_the_cut).abs() < 2.0,
        "first picture {brightness}, the source at the cut {at_the_cut}"
    );

    // The sound starts 2 s into the episode, where it does in the source.
    let sound = first_sound_seconds(&outputs.audio_ac3[0]);
    assert!((sound - 2.0).abs() < 0.08, "first sound at {sound} s");

    let _ = std::fs::remove_dir_all(dir);
}

/// Brightness of the source's picture at `seconds`, read from the start of
/// the file so that no seek is involved.
fn first_picture_brightness_at(source: &Path, seconds: f64) -> f64 {
    let output = Command::new(resolve_binary("ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(source)
        .args(["-ss", &format!("{seconds:.3}"), "-frames:v", "1"])
        .args(["-vf", "scale=64:48,format=gray", "-f", "rawvideo", "-"])
        .output()
        .expect("ffmpeg");
    assert!(output.status.success());
    assert_eq!(output.stdout.len(), 64 * 48);
    output
        .stdout
        .iter()
        .map(|value| f64::from(*value))
        .sum::<f64>()
        / (64.0 * 48.0)
}
