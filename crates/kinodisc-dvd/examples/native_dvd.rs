//! Authors a menu-less DVD from FFmpeg `-f dvd` title files with Kinodisc's
//! own authoring (1.3.9, experimental), for checks while developing it.
//!
//! ```text
//! cargo run -p kinodisc-dvd --example native_dvd -- <VIDEO_TS dir> <ntsc|pal> <16:9|4:3> <chapter s> <title.mpg> [...]
//! ```
//!
//! Every title gets a chapter every `<chapter s>` seconds (0: none) and one
//! stereo AC-3 track.

use kinodisc_dvd::native_author::{author, NativeAudio, NativeDisc, NativeTitle};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, standard, aspect, every, titles @ ..] = args.as_slice() else {
        eprintln!("uso: native_dvd <VIDEO_TS> <ntsc|pal> <16:9|4:3> <capítulo s> <título.mpg> ...");
        std::process::exit(2);
    };
    let every: u64 = every.parse()?;
    let titles = titles
        .iter()
        .map(|path| NativeTitle {
            path: PathBuf::from(path),
            chapters_ms: if every == 0 {
                Vec::new()
            } else {
                (1..200).map(|n| n * every * 1000).collect()
            },
        })
        .collect();
    let disc = NativeDisc {
        pal: standard == "pal",
        wide: aspect == "16:9",
        width: 720,
        audio: vec![NativeAudio {
            language: "es".to_string(),
            channels: 2,
        }],
        titles,
    };
    let report = author(&disc, &PathBuf::from(out))?;
    println!("{report:?}");
    Ok(())
}
