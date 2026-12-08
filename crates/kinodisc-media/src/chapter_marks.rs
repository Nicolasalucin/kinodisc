//! Intro and credits from the chapter marks a video file carries (1.3.9
//! nightly.4). Files from streaming services often mark the opening and the
//! ending as chapters, with or without a name. They let «Intro y créditos»
//! work on a single episode, or on episodes of different series, where the
//! sound has nothing to be compared with (owner, 2026-12-08: «es que queria
//! probar de diferentes series»).

use kinodisc_domain::MediaChapter;

use crate::fingerprint::{Repeats, HEAD_MS};

/// Openings and endings of TV series last about a minute and a half: the
/// three test files marked theirs at 90 s. An unnamed chapter outside this
/// range is not taken for one (a cold open and the opening in one chapter
/// ran 124 s and holds story).
pub const SONG_MIN_MS: u64 = 75_000;
pub const SONG_MAX_MS: u64 = 100_000;

/// A named chapter longer than this is not an opening or an ending.
const NAMED_MAX_MS: u64 = 5 * 60_000;

const INTRO_WORDS: &[&str] = &[
    "opening",
    "intro",
    "apertura",
    "abertura",
    "vorspann",
    "sigla",
    "オープニング",
];
const CREDITS_WORDS: &[&str] = &[
    "ending",
    "credits",
    "crédits",
    "créditos",
    "creditos",
    "outro",
    "abspann",
    "エンディング",
];

fn named(title: &str, words: &[&str], short: &str) -> bool {
    let title = title.to_lowercase();
    words.iter().any(|word| title.contains(word))
        || title
            .split(|c: char| !c.is_alphanumeric())
            .any(|token| token == short)
}

/// The intro and the credits the chapter marks show (milliseconds of the
/// whole video). Named chapters first («Opening», «Ending», …); otherwise,
/// the unnamed chapters right before and right after the longest one (the
/// story), when they last as long as a song.
pub fn repeats_from_chapters(chapters: &[MediaChapter], duration_ms: u64) -> Repeats {
    let mut spans: Vec<(u64, u64, &str)> = Vec::with_capacity(chapters.len());
    let mut sorted: Vec<&MediaChapter> = chapters.iter().collect();
    sorted.sort_by_key(|chapter| chapter.start_ms);
    for (index, chapter) in sorted.iter().enumerate() {
        let next = sorted.get(index + 1).map(|next| next.start_ms);
        let end = chapter
            .end_ms
            .or(next)
            .unwrap_or(duration_ms)
            .min(duration_ms.max(chapter.start_ms));
        if end > chapter.start_ms {
            spans.push((chapter.start_ms, end, chapter.title.as_str()));
        }
    }
    if spans.len() < 2 {
        return Repeats::default();
    }
    let length = |span: &(u64, u64, &str)| span.1 - span.0;

    let by_name = |words: &[&str], short: &str| {
        spans
            .iter()
            .find(|span| named(span.2, words, short) && length(span) <= NAMED_MAX_MS)
            .map(|span| (span.0, span.1))
    };
    let named_intro = by_name(INTRO_WORDS, "op");
    let named_credits = by_name(CREDITS_WORDS, "ed");
    if named_intro.is_some() || named_credits.is_some() {
        return Repeats {
            intro: named_intro.filter(|(start, _)| *start < HEAD_MS),
            credits: named_credits,
        };
    }

    let song = |span: &(u64, u64, &str)| (SONG_MIN_MS..=SONG_MAX_MS).contains(&length(span));
    let Some((main, _)) = spans
        .iter()
        .enumerate()
        .max_by_key(|(_, span)| length(span))
    else {
        return Repeats::default();
    };
    let intro = main
        .checked_sub(1)
        .map(|index| spans[index])
        .filter(|span| song(span) && span.0 < HEAD_MS)
        .map(|span| (span.0, span.1));
    let credits = spans
        .get(main + 1)
        .filter(|span| song(span))
        .map(|span| (span.0, span.1));
    Repeats { intro, credits }
}

/// The sound's findings, completed with the chapter marks where the sound
/// found nothing. The flags say which side came from the marks.
pub fn fill_from_marks(sound: Repeats, marks: Repeats) -> (Repeats, (bool, bool)) {
    let intro_from_marks = sound.intro.is_none() && marks.intro.is_some();
    let credits_from_marks = sound.credits.is_none() && marks.credits.is_some();
    (
        Repeats {
            intro: sound.intro.or(marks.intro),
            credits: sound.credits.or(marks.credits),
        },
        (intro_from_marks, credits_from_marks),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(starts_s: &[u64]) -> Vec<MediaChapter> {
        starts_s
            .iter()
            .map(|start| MediaChapter {
                start_ms: start * 1000,
                end_ms: None,
                title: String::new(),
                language: None,
            })
            .collect()
    }

    #[test]
    fn unnamed_marks_of_the_three_test_files() {
        // A cold open, the opening, the story, the ending, the preview.
        let first = repeats_from_chapters(&marks(&[0, 85, 175, 1278, 1368]), 1_415_042);
        assert_eq!(first.intro, Some((85_000, 175_000)));
        assert_eq!(first.credits, Some((1_278_000, 1_368_000)));
        assert_eq!(first.cuttable_intro(), None, "after a scene: not cut");
        assert!(first.cuttable_credits(1_415_042).is_some());
        // The opening at the start.
        let second = repeats_from_chapters(&marks(&[0, 90, 1330, 1420]), 1_420_010);
        assert_eq!(second.cuttable_intro(), Some((0, 90_000)));
        assert_eq!(second.credits, Some((1_330_000, 1_420_000)));
        // A cold open and the opening in one 124 s chapter: not an intro.
        let third = repeats_from_chapters(&marks(&[0, 124, 1325, 1415]), 1_420_138);
        assert_eq!(third.intro, None);
        assert_eq!(third.credits, Some((1_325_000, 1_415_000)));
    }

    #[test]
    fn named_marks_win_and_plain_chapters_give_nothing() {
        let mut named = marks(&[0, 30, 120, 1200, 1290]);
        named[1].title = "Opening".to_string();
        named[3].title = "Ending Credits".to_string();
        let found = repeats_from_chapters(&named, 1_400_000);
        assert_eq!(found.intro, Some((30_000, 120_000)));
        assert_eq!(found.credits, Some((1_200_000, 1_290_000)));
        // Chapters every five minutes are not songs.
        let plain = repeats_from_chapters(&marks(&[0, 300, 600, 900, 1200]), 1_400_000);
        assert_eq!(plain, Repeats::default());
        // No marks, or one: nothing.
        assert_eq!(repeats_from_chapters(&[], 1_400_000), Repeats::default());
        assert_eq!(
            repeats_from_chapters(&marks(&[0]), 1_400_000),
            Repeats::default()
        );
    }
}
