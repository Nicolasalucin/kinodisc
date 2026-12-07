use kinodisc_subtitle::{
    cues::{parse_text, SubtitleFormat},
    pgs::render_pgs,
    raster::RasterOptions,
    spumux::render_spumux_assets,
    SubtitleStyle,
};

#[test]
fn parses_srt_ass_and_vtt() {
    let srt = "1\n00:00:01,000 --> 00:00:03,000\nHello <i>world</i>\n";
    let parsed = parse_text(SubtitleFormat::Srt, srt).expect("srt");
    assert_eq!(parsed.cues.len(), 1);
    assert_eq!(parsed.cues[0].text, "Hello world");

    let ass = "[Script Info]\nScriptType: v4.00+\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, OutlineColour, BackColour, Bold, Italic, Alignment\nStyle: Default,Arial,48,&H00FFFFFF,&H00000000,&H00000000,0,0,2\n[Events]\nFormat: Layer, Start, End, Style, Text\nDialogue: 0,0:00:01.00,0:00:03.00,Default,Hello\n";
    let parsed = parse_text(SubtitleFormat::Ass, ass).expect("ass");
    assert_eq!(parsed.cues.len(), 1);
    assert_eq!(parsed.cues[0].style.font_size_px, Some(48.0));

    let vtt = "WEBVTT\n\n00:00:01.000 --> 00:00:03.000\nHello\n";
    let parsed = parse_text(SubtitleFormat::Vtt, vtt).expect("vtt");
    assert_eq!(parsed.cues.len(), 1);
}

/// (kind, pts, composition_state or 0xFF, object count) for every segment.
fn pgs_segments(pgs: &[u8]) -> Vec<(u8, u32, u8, u8)> {
    let mut segments = Vec::new();
    let mut at = 0usize;
    while at + 13 <= pgs.len() {
        assert_eq!(&pgs[at..at + 2], b"PG");
        let pts = u32::from_be_bytes([pgs[at + 2], pgs[at + 3], pgs[at + 4], pgs[at + 5]]);
        let kind = pgs[at + 10];
        let length = u16::from_be_bytes([pgs[at + 11], pgs[at + 12]]) as usize;
        let payload = &pgs[at + 13..at + 13 + length];
        let (state, objects) = if kind == 0x16 {
            (payload[7], payload[10])
        } else {
            (0xFF, 0)
        };
        segments.push((kind, pts, state, objects));
        at += 13 + length;
    }
    assert_eq!(at, pgs.len());
    segments
}

#[test]
fn an_empty_stream_is_one_empty_epoch_at_zero() {
    let pgs = kinodisc_subtitle::empty_pgs(1920, 1080).expect("empty pgs");
    // A composition segment (epoch start, no objects) and its end segment.
    assert_eq!(
        pgs_segments(&pgs),
        vec![(0x16, 0, 0x80, 0), (0x80, 0, 0xFF, 0)]
    );
}

#[test]
fn pgs_starts_at_zero_and_every_cue_is_an_epoch_start() {
    let parsed = parse_text(
        SubtitleFormat::Srt,
        "1\n00:01:21,664 --> 00:01:24,000\nUno\n\n2\n00:01:24,959 --> 00:01:26,753\nDos\n\n3\n00:01:38,180 --> 00:01:40,432\nTres\n",
    )
    .expect("srt");
    let style = SubtitleStyle::default();
    let options = RasterOptions {
        width: 1280,
        height: 720,
        style: &style,
        display_width: None,
    };
    let pgs = render_pgs(&parsed.cues, &options).expect("pgs");
    let pcs: Vec<_> = pgs_segments(&pgs)
        .into_iter()
        .filter(|segment| segment.0 == 0x16)
        .collect();
    // Anchor at PTS 0: Epoch Start, nothing on screen.
    assert_eq!(pcs[0], (0x16, 0, 0x80, 0));
    let shown: Vec<_> = pcs.iter().filter(|segment| segment.3 > 0).collect();
    assert_eq!(shown.len(), 3);
    assert_eq!(shown[0].1, 81_664 * 90);
    assert!(shown.iter().all(|segment| segment.2 == 0x80));
    // Clears are Normal display sets with no object.
    assert!(pcs
        .iter()
        .filter(|segment| segment.3 == 0 && segment.1 > 0)
        .all(|segment| segment.2 == 0x00));
}

#[test]
fn a_cue_marked_italic_is_drawn_in_italic() {
    // F-859: <i> on one cue used to be parsed and then drawn upright.
    let parsed = parse_text(
        SubtitleFormat::Srt,
        "1\n00:00:01,000 --> 00:00:03,000\nKinodisc lluvia\n\n2\n00:00:04,000 --> 00:00:06,000\n<i>Kinodisc lluvia</i>\n",
    )
    .expect("srt");
    assert!(!parsed.cues[0].style.italic);
    assert!(parsed.cues[1].style.italic);
    let style = SubtitleStyle::default();
    let options = RasterOptions {
        width: 1280,
        height: 720,
        style: &style,
        display_width: None,
    };
    let rasters =
        kinodisc_subtitle::raster::rasterize_cues(&parsed.cues, &options).expect("raster");
    assert_eq!(rasters.len(), 2);
    let (upright, italic) = (&rasters[0], &rasters[1]);
    // Same text: an italic face gives a different picture (shape or width).
    assert!(
        upright.width != italic.width || upright.fill != italic.fill,
        "the italic cue was drawn exactly like the upright one"
    );
}

#[test]
fn renders_pgs_and_spumux_assets() {
    let parsed = parse_text(
        SubtitleFormat::Srt,
        "1\n00:00:01,000 --> 00:00:03,000\nKinodisc\n",
    )
    .expect("srt");
    let style = SubtitleStyle::default();
    let options = RasterOptions {
        width: 1280,
        height: 720,
        style: &style,
        display_width: None,
    };
    let pgs = render_pgs(&parsed.cues, &options).expect("pgs");
    assert!(pgs.starts_with(b"PG"));
    assert!(pgs.windows(2).any(|window| window == b"PG"));

    let dir = std::env::temp_dir().join(format!("kinodisc-subtitle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let assets = render_spumux_assets(&parsed.cues, &options, &dir, "track").expect("spumux");
    assert!(assets.xml.contains("<spu "));
    assert_eq!(assets.png_paths.len(), 1);
    let image = image::open(&assets.png_paths[0]).expect("png").to_rgba8();
    let mut colors = std::collections::HashSet::new();
    for pixel in image.pixels() {
        colors.insert(pixel.0);
    }
    assert!(colors.len() <= 4, "{} colors", colors.len());
    let _ = std::fs::remove_dir_all(dir);
}
