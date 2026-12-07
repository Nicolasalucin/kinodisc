//! Kinodisc's own DVD-Video authoring (1.3.9, item K, experimental).
//!
//! It replaces DVDAuthor for discs without a menu, an intro or subtitles:
//! the title MPEG-PS files FFmpeg writes with `-f dvd` (one NAV pack, zeroed,
//! at the start of every GOP) become `VIDEO_TS` with
//!
//! - every NAV pack filled in (PCI and DSI: sector numbers, VOBU start and
//!   end times, reference-picture ends, cell elapsed time, the search table
//!   of the cell, the first audio pack of each stream);
//! - one cell and one program per chapter, cut at the first VOBU that starts
//!   at or after the chapter;
//! - `VIDEO_TS.IFO` (first-play PGC that jumps to title 1, title table,
//!   title-set attributes) and `VTS_01_0.IFO` (chapters, one PGC per title
//!   whose post command jumps to the next title or exits, time map, cell
//!   address table, VOBU address map), with their `.BUP` copies;
//! - the title VOBs in files under 1 GiB.
//!
//! Layouts follow the public DVD-Video structure notes of
//! dvd.sourceforge.net/dvdinfo (IFO, VMG, VTS, PGC, PCI and DSI pages) and
//! the field widths of libdvdread's `ifo_types.h` and `nav_types.h`
//! (GPL-2.0-or-later, read as a reference; no code copied). The DVD tools
//! stay the default; this one is chosen per project.

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const SECTOR: usize = 2048;
/// Largest VOB file: just under 1 GiB.
const VOB_FILE_SECTORS: u64 = 524_287;
/// The search-table spans of the DSI, in half seconds, farthest first.
const SRI_SPANS: [u64; 19] = [
    240, 120, 60, 20, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1,
];

#[derive(Debug, Error)]
pub enum NativeAuthorError {
    #[error("error de E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}: no es un MPEG-PS de DVD (falta el paquete de navegación al comienzo)")]
    NotDvdStream(String),
    #[error("{0}: no tiene vídeo con marcas de tiempo")]
    NoVideo(String),
    #[error("la autoría propia no admite {0}; usa DVDAuthor para este disco")]
    Unsupported(&'static str),
    #[error("demasiados {what}: {count} (máximo {max})")]
    TooMany {
        what: &'static str,
        count: usize,
        max: usize,
    },
}

/// One audio stream of the titles (the same in every title).
#[derive(Debug, Clone)]
pub struct NativeAudio {
    /// ISO 639-1 code, or "" when unknown.
    pub language: String,
    pub channels: u8,
}

#[derive(Debug, Clone)]
pub struct NativeTitle {
    /// MPEG-PS written by FFmpeg with `-f dvd`.
    pub path: PathBuf,
    /// Chapter starts in ms from the start of the title (0 is added).
    pub chapters_ms: Vec<u64>,
}

#[derive(Debug, Clone)]
pub struct NativeDisc {
    pub pal: bool,
    pub wide: bool,
    /// 720, 704 or 352.
    pub width: u16,
    pub audio: Vec<NativeAudio>,
    pub titles: Vec<NativeTitle>,
}

/// What was written.
#[derive(Debug, Clone, Default)]
pub struct NativeReport {
    pub titles: usize,
    pub cells: usize,
    pub vobus: usize,
    pub vob_files: usize,
    pub sectors: u64,
}

// ---------------------------------------------------------------------
// Scanning a title
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct Vobu {
    /// Sector of the NAV pack, from the start of the title file.
    sector: u64,
    /// Sectors in this VOBU (NAV pack included).
    length: u64,
    /// SCR base (90 kHz) of the NAV pack.
    scr: u64,
    start_pts: u64,
    end_pts: u64,
    /// Ends of the first three reference pictures (I, P), relative sectors.
    refs: [u32; 3],
    /// First pack of each audio stream (relative sector), by stream index.
    audio: [Option<u32>; 8],
}

#[derive(Debug, Clone)]
struct ScannedTitle {
    vobus: Vec<Vobu>,
    sectors: u64,
    first_pts: u64,
    end_pts: u64,
}

fn read_pts(bytes: &[u8]) -> u64 {
    (u64::from(bytes[0] & 0x0E) << 29)
        | (u64::from(bytes[1]) << 22)
        | (u64::from(bytes[2] & 0xFE) << 14)
        | (u64::from(bytes[3]) << 7)
        | (u64::from(bytes[4]) >> 1)
}

/// SCR base of an MPEG-2 pack header.
fn read_scr(pack: &[u8]) -> u64 {
    let b = &pack[4..10];
    (u64::from(b[0] & 0x38) << 27)
        | (u64::from(b[0] & 0x03) << 28)
        | (u64::from(b[1]) << 20)
        | (u64::from(b[2] & 0xF8) << 12)
        | (u64::from(b[2] & 0x03) << 13)
        | (u64::from(b[3]) << 5)
        | (u64::from(b[4]) >> 3)
}

fn is_nav(pack: &[u8]) -> bool {
    pack[14..18] == [0, 0, 1, 0xBB] && pack[0x26..0x2A] == [0, 0, 1, 0xBF]
}

/// The PES packets of a pack: (stream id, payload start, payload end, PTS).
fn pes_packets(pack: &[u8]) -> Vec<(u8, usize, usize, Option<u64>)> {
    let mut out = Vec::new();
    let stuffing = usize::from(pack[13] & 0x07);
    let mut at = 14 + stuffing;
    while at + 6 <= pack.len() {
        if pack[at..at + 3] != [0, 0, 1] {
            break;
        }
        let id = pack[at + 3];
        let length = usize::from(u16::from_be_bytes([pack[at + 4], pack[at + 5]]));
        let end = (at + 6 + length).min(pack.len());
        if id == 0xBB || id == 0xBE || id == 0xBF {
            at = end;
            continue;
        }
        if at + 9 > end {
            break;
        }
        let header = usize::from(pack[at + 8]);
        let pts = (pack[at + 7] & 0x80 != 0 && at + 14 <= end).then(|| read_pts(&pack[at + 9..]));
        let start = (at + 9 + header).min(end);
        out.push((id, start, end, pts));
        at = end;
    }
    out
}

fn scan_title(path: &Path) -> Result<ScannedTitle, NativeAuthorError> {
    let name = path.display().to_string();
    let mut reader = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut pack = vec![0u8; SECTOR];
    let mut sector = 0u64;
    let mut vobus: Vec<Vobu> = Vec::new();
    let mut pts_seen: Vec<u64> = Vec::new();
    // Video elementary stream state across packs: the last three bytes,
    // the picture type being read and how many reference pictures ended.
    let mut tail = [0xFFu8; 3];
    let mut current_reference = false;
    let mut refs_done = 0usize;
    let mut video_in_vobu = false;
    loop {
        match reader.read_exact(&mut pack) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        }
        if pack[..4] != [0, 0, 1, 0xBA] {
            return Err(NativeAuthorError::NotDvdStream(name));
        }
        if is_nav(&pack) {
            if let Some(last) = vobus.last_mut() {
                last.length = sector - last.sector;
            }
            vobus.push(Vobu {
                sector,
                scr: read_scr(&pack),
                start_pts: u64::MAX,
                ..Vobu::default()
            });
            current_reference = false;
            refs_done = 0;
            video_in_vobu = false;
        } else if let Some(vobu) = vobus.last_mut() {
            let relative = (sector - vobu.sector) as u32;
            for (id, start, end, pts) in pes_packets(&pack) {
                match id {
                    0xE0 => {
                        if let Some(pts) = pts {
                            pts_seen.push(pts);
                            if !video_in_vobu {
                                // Closed GOPs: the first picture of a VOBU
                                // (its I picture) is also the first shown.
                                vobu.start_pts = pts;
                                video_in_vobu = true;
                            }
                        }
                        for &byte in &pack[start..end] {
                            if tail == [0, 0, 1] {
                                // A start code: a new picture (0x00) or a
                                // sequence/GOP header (also ends a picture).
                                if current_reference && refs_done < 3 {
                                    vobu.refs[refs_done] = relative;
                                    refs_done += 1;
                                }
                                current_reference = false;
                                if byte == 0x00 {
                                    // The type follows (read on the next bytes).
                                    current_reference = true;
                                }
                            }
                            tail = [tail[1], tail[2], byte];
                        }
                        // Read the picture type of a picture header that
                        // started in this pack (2 bytes after its start code).
                        let payload = &pack[start..end];
                        for at in 0..payload.len().saturating_sub(5) {
                            if payload[at..at + 4] == [0, 0, 1, 0] {
                                let kind = (payload[at + 5] >> 3) & 0x07;
                                // 1 = I, 2 = P: reference pictures; 3 = B.
                                current_reference = kind == 1 || kind == 2;
                            }
                        }
                    }
                    0xBD => {
                        if start < end {
                            let sub = pack[start];
                            if (0x80..0x88).contains(&sub) {
                                let index = usize::from(sub - 0x80);
                                vobu.audio[index].get_or_insert(relative);
                            }
                        }
                    }
                    0xC0..=0xC7 => {
                        let index = usize::from(id - 0xC0);
                        vobu.audio[index].get_or_insert(relative);
                    }
                    _ => {}
                }
            }
        } else {
            return Err(NativeAuthorError::NotDvdStream(name));
        }
        sector += 1;
    }
    if let Some(last) = vobus.last_mut() {
        last.length = sector - last.sector;
    }
    if vobus.is_empty() {
        return Err(NativeAuthorError::NotDvdStream(name));
    }
    pts_seen.sort_unstable();
    pts_seen.dedup();
    let (Some(&first_pts), Some(&last_pts)) = (pts_seen.first(), pts_seen.last()) else {
        return Err(NativeAuthorError::NoVideo(name));
    };
    let frame = pts_seen
        .windows(2)
        .last()
        .map_or(3003, |pair| pair[1] - pair[0])
        .clamp(1, 7_200);
    let end_pts = last_pts + frame;
    // A VOBU without a PTS takes its predecessor's end.
    let count = vobus.len();
    for index in 0..count {
        if vobus[index].start_pts == u64::MAX {
            vobus[index].start_pts = if index == 0 {
                first_pts
            } else {
                vobus[index - 1].start_pts
            };
        }
    }
    for index in 0..count {
        vobus[index].end_pts = if index + 1 < count {
            vobus[index + 1].start_pts.max(vobus[index].start_pts)
        } else {
            end_pts
        };
        // A reference picture that never ended inside the VOBU ends with it.
        let last_sector = (vobus[index].length.saturating_sub(1)) as u32;
        for slot in &mut vobus[index].refs {
            if *slot == 0 {
                *slot = last_sector;
            }
        }
    }
    Ok(ScannedTitle {
        vobus,
        sectors: sector,
        first_pts: vobus_first(first_pts),
        end_pts,
    })
}

fn vobus_first(pts: u64) -> u64 {
    pts
}

// ---------------------------------------------------------------------
// Layout of the title set
// ---------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Cell {
    /// Index range of the cell's VOBUs in the title.
    first: usize,
    last: usize,
}

#[derive(Debug, Clone)]
struct LaidTitle {
    scan: ScannedTitle,
    /// Sector of the title's first pack in the VOBS.
    base: u64,
    cells: Vec<Cell>,
}

fn cells_for(scan: &ScannedTitle, chapters_ms: &[u64]) -> Vec<Cell> {
    let mut starts = vec![0usize];
    let mut chapters: Vec<u64> = chapters_ms.to_vec();
    chapters.sort_unstable();
    for ms in chapters {
        let target = scan.first_pts + ms * 90;
        if let Some(index) = scan.vobus.iter().position(|vobu| vobu.start_pts >= target) {
            if index > *starts.last().unwrap_or(&0) {
                starts.push(index);
            }
        }
    }
    let count = scan.vobus.len();
    starts
        .iter()
        .enumerate()
        .map(|(n, &first)| Cell {
            first,
            last: starts.get(n + 1).map_or(count - 1, |next| next - 1),
        })
        .collect()
}

/// BCD time with the frame-rate bits (11 = 30 fps, 01 = 25 fps).
fn bcd_time(ticks_90k: u64, pal: bool) -> [u8; 4] {
    let fps = if pal { 25 } else { 30 };
    let total_frames = ticks_90k * fps / 90_000;
    let frames = total_frames % fps;
    let seconds = total_frames / fps;
    let bcd = |value: u64| (((value / 10) % 10) << 4 | (value % 10)) as u8;
    [
        bcd((seconds / 3600).min(99)),
        bcd((seconds / 60) % 60),
        bcd(seconds % 60),
        bcd(frames) | if pal { 0x40 } else { 0xC0 },
    ]
}

fn put16(buffer: &mut [u8], at: usize, value: u16) {
    buffer[at..at + 2].copy_from_slice(&value.to_be_bytes());
}

fn put32(buffer: &mut [u8], at: usize, value: u32) {
    buffer[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

/// Fills the PCI and DSI of one NAV pack.
fn fill_nav(
    pack: &mut [u8],
    title: &LaidTitle,
    title_number: u16,
    cell_index: usize,
    vobu_index: usize,
    pal: bool,
) {
    let vobus = &title.scan.vobus;
    let vobu = &vobus[vobu_index];
    let cell = &title.cells[cell_index];
    let lbn = (title.base + vobu.sector) as u32;
    let elapsed = bcd_time(vobu.start_pts - vobus[cell.first].start_pts, pal);
    // PCI general information.
    let pci = 0x2D;
    pack[pci..0x400].fill(0);
    put32(pack, pci, lbn);
    put32(pack, pci + 0x0C, vobu.start_pts as u32);
    put32(pack, pci + 0x10, vobu.end_pts as u32);
    pack[pci + 0x18..pci + 0x1C].copy_from_slice(&elapsed);
    // DSI general information.
    let dsi = 0x407;
    pack[dsi..SECTOR].fill(0);
    put32(pack, dsi, vobu.scr as u32);
    put32(pack, dsi + 0x04, lbn);
    put32(pack, dsi + 0x08, (vobu.length - 1) as u32);
    for (slot, value) in vobu.refs.iter().enumerate() {
        put32(pack, dsi + 0x0C + slot * 4, *value);
    }
    put16(pack, dsi + 0x18, title_number);
    pack[dsi + 0x1B] = (cell_index + 1) as u8;
    pack[dsi + 0x1C..dsi + 0x20].copy_from_slice(&elapsed);
    put32(pack, dsi + 0x2C, title.scan.first_pts as u32);
    put32(pack, dsi + 0x30, title.scan.end_pts as u32);
    // Search information within the cell.
    let offset = |other: usize| -> u32 {
        let distance = vobus[other].sector.abs_diff(vobu.sector) as u32;
        0x8000_0000 | (distance & 0x3FFF_FFFF)
    };
    let next = (vobu_index < cell.last).then(|| vobu_index + 1);
    let previous = (vobu_index > cell.first).then(|| vobu_index - 1);
    put32(pack, dsi + 0x0EA, next.map_or(0xBFFF_FFFF, offset));
    for (slot, span) in SRI_SPANS.iter().enumerate() {
        let target = vobu.start_pts + span * 45_000;
        let found = (vobu_index + 1..=cell.last).find(|index| vobus[*index].start_pts >= target);
        put32(
            pack,
            dsi + 0x0EE + slot * 4,
            found.map_or(0x3FFF_FFFF, offset),
        );
    }
    put32(pack, dsi + 0x13A, next.map_or(0x3FFF_FFFF, offset));
    put32(pack, dsi + 0x13E, previous.map_or(0x3FFF_FFFF, offset));
    for (slot, span) in SRI_SPANS.iter().rev().enumerate() {
        let target = vobu.start_pts.saturating_sub(span * 45_000);
        let found = (cell.first..vobu_index)
            .rev()
            .find(|index| vobus[*index].start_pts <= target && vobu.start_pts >= span * 45_000);
        put32(
            pack,
            dsi + 0x142 + slot * 4,
            found.map_or(0x3FFF_FFFF, offset),
        );
    }
    put32(pack, dsi + 0x18E, previous.map_or(0xBFFF_FFFF, offset));
    // First pack of each audio stream in this VOBU.
    for (stream, first) in vobu.audio.iter().enumerate() {
        let value = match first {
            Some(relative) => (*relative as u16) & 0x3FFF,
            None => 0x3FFF,
        };
        put16(pack, dsi + 0x192 + stream * 2, value);
    }
}

// ---------------------------------------------------------------------
// IFO tables
// ---------------------------------------------------------------------

fn pad_sector(buffer: &mut Vec<u8>) {
    let rest = buffer.len() % SECTOR;
    if rest != 0 {
        buffer.resize(buffer.len() + SECTOR - rest, 0);
    }
}

fn video_attributes(disc: &NativeDisc) -> [u8; 2] {
    let aspect = if disc.wide { 3 } else { 0 };
    // 16:9: letterbox on a 4:3 TV only (bits 1-0 = 2).
    let display = if disc.wide { 2 } else { 0 };
    let first = (1 << 6) | (u8::from(disc.pal) << 4) | (aspect << 2) | display;
    let size = match disc.width {
        704 => 1,
        352 => 2,
        _ => 0,
    };
    [first, size << 2]
}

fn audio_attributes(audio: &NativeAudio) -> [u8; 8] {
    let language = audio.language.as_bytes();
    let has_language = language.len() == 2;
    let mut out = [0u8; 8];
    // AC-3 (0), language type 1 when a code is given.
    out[0] = u8::from(has_language) << 2;
    out[1] = audio.channels.clamp(1, 8) - 1;
    if has_language {
        out[2] = language[0];
        out[3] = language[1];
    }
    out
}

/// One PGC: no programs (first play) or the title's cells.
fn build_pgc(
    pre: &[[u8; 8]],
    post: &[[u8; 8]],
    title: Option<&LaidTitle>,
    title_number: u16,
    audio_streams: usize,
    pal: bool,
) -> Vec<u8> {
    let mut pgc = vec![0u8; 0xEC];
    if let Some(title) = title {
        let cells = title.cells.len();
        pgc[2] = cells as u8;
        pgc[3] = cells as u8;
        let duration = title.scan.end_pts - title.scan.first_pts;
        pgc[4..8].copy_from_slice(&bcd_time(duration, pal));
        for stream in 0..audio_streams.min(8) {
            pgc[0x0C + stream * 2] = 0x80 | stream as u8;
        }
    }
    // Commands.
    let commands_at = pgc.len();
    put16(&mut pgc, 0xE4, commands_at as u16);
    let mut table = vec![0u8; 8];
    put16(&mut table, 0, pre.len() as u16);
    put16(&mut table, 2, post.len() as u16);
    for command in pre.iter().chain(post) {
        table.extend_from_slice(command);
    }
    let end = (table.len() - 1) as u16;
    put16(&mut table, 6, end);
    pgc.extend_from_slice(&table);
    let Some(title) = title else {
        return pgc;
    };
    // Program map: program n starts at cell n.
    let map_at = pgc.len();
    put16(&mut pgc, 0xE6, map_at as u16);
    for cell in 1..=title.cells.len() {
        pgc.push(cell as u8);
    }
    if pgc.len() % 2 == 1 {
        pgc.push(0);
    }
    // Cell playback information.
    let playback_at = pgc.len();
    put16(&mut pgc, 0xE8, playback_at as u16);
    let vobus = &title.scan.vobus;
    for cell in &title.cells {
        let mut entry = [0u8; 24];
        let duration = vobus[cell.last].end_pts - vobus[cell.first].start_pts;
        entry[4..8].copy_from_slice(&bcd_time(duration, pal));
        let first = (title.base + vobus[cell.first].sector) as u32;
        let last_start = (title.base + vobus[cell.last].sector) as u32;
        let last = (title.base + vobus[cell.last].sector + vobus[cell.last].length - 1) as u32;
        put32(&mut entry, 8, first);
        put32(&mut entry, 16, last_start);
        put32(&mut entry, 20, last);
        pgc.extend_from_slice(&entry);
    }
    // Cell positions.
    let position_at = pgc.len();
    put16(&mut pgc, 0xEA, position_at as u16);
    for (index, _) in title.cells.iter().enumerate() {
        let mut entry = [0u8; 4];
        put16(&mut entry, 0, title_number);
        entry[3] = (index + 1) as u8;
        pgc.extend_from_slice(&entry);
    }
    pgc
}

/// `JumpTT n` (first play and VMG menus only) and `Exit` (DVD VM jump group).
fn jump_title(title: u16) -> [u8; 8] {
    [0x30, 0x02, 0, 0, 0, title as u8, 0, 0]
}

/// `JumpVTS_TT n`: a title of the same title set, the jump a title's own
/// commands may use (`JumpTT` there stops libdvdnav).
fn jump_vts_title(title: u16) -> [u8; 8] {
    [0x30, 0x03, 0, 0, 0, title as u8, 0, 0]
}

const EXIT: [u8; 8] = [0x30, 0x01, 0, 0, 0, 0, 0, 0];

struct VtsTables {
    ifo: Vec<u8>,
}

fn build_vts_ifo(disc: &NativeDisc, titles: &[LaidTitle], vobs_sectors: u64) -> VtsTables {
    // Tables, each sector-aligned, after the VTSI_MAT sector.
    let mut tables: Vec<Vec<u8>> = Vec::new();

    // VTS_PTT_SRPT.
    let count = titles.len();
    let mut ptt = vec![0u8; 8 + 4 * count];
    put16(&mut ptt, 0, count as u16);
    for (index, title) in titles.iter().enumerate() {
        let at = ptt.len() as u32;
        put32(&mut ptt, 8 + 4 * index, at);
        for program in 1..=title.cells.len() {
            let mut entry = [0u8; 4];
            put16(&mut entry, 0, (index + 1) as u16);
            put16(&mut entry, 2, program as u16);
            ptt.extend_from_slice(&entry);
        }
    }
    let last = (ptt.len() - 1) as u32;
    put32(&mut ptt, 4, last);
    tables.push(ptt);

    // VTS_PGCIT.
    let mut pgcit = vec![0u8; 8 + 8 * count];
    put16(&mut pgcit, 0, count as u16);
    for (index, title) in titles.iter().enumerate() {
        let post = if index + 1 < count {
            jump_vts_title((index + 2) as u16)
        } else {
            EXIT
        };
        let pgc = build_pgc(
            &[],
            &[post],
            Some(title),
            (index + 1) as u16,
            disc.audio.len(),
            disc.pal,
        );
        let at = pgcit.len() as u32;
        // Entry PGC of title index+1.
        pgcit[8 + 8 * index] = 0x80 | ((index + 1) as u8 & 0x7F);
        put32(&mut pgcit, 8 + 8 * index + 4, at);
        pgcit.extend_from_slice(&pgc);
    }
    let last = (pgcit.len() - 1) as u32;
    put32(&mut pgcit, 4, last);
    tables.push(pgcit);

    // VTS_TMAPTI: one map per PGC.
    let mut tmapt = vec![0u8; 8 + 4 * count];
    put16(&mut tmapt, 0, count as u16);
    for (index, title) in titles.iter().enumerate() {
        let at = tmapt.len() as u32;
        put32(&mut tmapt, 8 + 4 * index, at);
        let vobus = &title.scan.vobus;
        let duration_s = (title.scan.end_pts - title.scan.first_pts) / 90_000;
        let unit = duration_s.div_ceil(2048).max(1);
        let entries = (duration_s / unit) as usize;
        let mut map = vec![0u8; 4];
        map[0] = unit as u8;
        put16(&mut map, 2, entries as u16);
        for entry in 1..=entries {
            let target = title.scan.first_pts + entry as u64 * unit * 90_000;
            let found = vobus
                .iter()
                .rposition(|vobu| vobu.start_pts <= target)
                .unwrap_or(0);
            let mut value = [0u8; 4];
            put32(&mut value, 0, (title.base + vobus[found].sector) as u32);
            map.extend_from_slice(&value);
        }
        tmapt.extend_from_slice(&map);
    }
    let last = (tmapt.len() - 1) as u32;
    put32(&mut tmapt, 4, last);
    tables.push(tmapt);

    // VTS_C_ADT.
    let cell_total: usize = titles.iter().map(|title| title.cells.len()).sum();
    let mut cadt = vec![0u8; 8];
    put16(&mut cadt, 0, count as u16);
    for (index, title) in titles.iter().enumerate() {
        let vobus = &title.scan.vobus;
        for (cell_index, cell) in title.cells.iter().enumerate() {
            let mut entry = [0u8; 12];
            put16(&mut entry, 0, (index + 1) as u16);
            entry[2] = (cell_index + 1) as u8;
            put32(
                &mut entry,
                4,
                (title.base + vobus[cell.first].sector) as u32,
            );
            let end = title.base + vobus[cell.last].sector + vobus[cell.last].length - 1;
            put32(&mut entry, 8, end as u32);
            cadt.extend_from_slice(&entry);
        }
    }
    debug_assert_eq!(cadt.len(), 8 + 12 * cell_total);
    let last = (cadt.len() - 1) as u32;
    put32(&mut cadt, 4, last);
    tables.push(cadt);

    // VTS_VOBU_ADMAP.
    let mut admap = vec![0u8; 4];
    for title in titles {
        for vobu in &title.scan.vobus {
            let mut value = [0u8; 4];
            put32(&mut value, 0, (title.base + vobu.sector) as u32);
            admap.extend_from_slice(&value);
        }
    }
    let last = (admap.len() - 1) as u32;
    put32(&mut admap, 0, last);
    tables.push(admap);

    // VTSI_MAT in sector 0, then the tables.
    let mut sectors_at = Vec::with_capacity(tables.len());
    let mut next = 1u32;
    for table in &tables {
        sectors_at.push(next);
        next += table.len().div_ceil(SECTOR) as u32;
    }
    let ifo_sectors = next;
    let mut mat = vec![0u8; SECTOR];
    mat[..12].copy_from_slice(b"DVDVIDEO-VTS");
    let total = u64::from(ifo_sectors) * 2 + vobs_sectors;
    put32(&mut mat, 0x0C, (total - 1) as u32);
    put32(&mut mat, 0x1C, ifo_sectors - 1);
    put16(&mut mat, 0x20, 0x0011);
    put32(&mut mat, 0x80, 0x03D7);
    put32(&mut mat, 0xC4, ifo_sectors);
    put32(&mut mat, 0xC8, sectors_at[0]);
    put32(&mut mat, 0xCC, sectors_at[1]);
    put32(&mut mat, 0xD4, sectors_at[2]);
    put32(&mut mat, 0xE0, sectors_at[3]);
    put32(&mut mat, 0xE4, sectors_at[4]);
    let video = video_attributes(disc);
    mat[0x100..0x102].copy_from_slice(&video);
    mat[0x200..0x202].copy_from_slice(&video);
    put16(&mut mat, 0x202, disc.audio.len() as u16);
    for (index, audio) in disc.audio.iter().enumerate() {
        mat[0x204 + index * 8..0x20C + index * 8].copy_from_slice(&audio_attributes(audio));
    }
    let mut ifo = mat;
    for mut table in tables {
        pad_sector(&mut table);
        ifo.extend_from_slice(&table);
    }
    VtsTables { ifo }
}

fn build_vmg_ifo(disc: &NativeDisc, titles: &[LaidTitle], vts_mat: &[u8]) -> Vec<u8> {
    let count = titles.len();
    // TT_SRPT.
    let mut tt = vec![0u8; 8 + 12 * count];
    put16(&mut tt, 0, count as u16);
    let last = (tt.len() - 1) as u32;
    put32(&mut tt, 4, last);
    // VMG_VTS_ATRT: one title set.
    let attributes = &vts_mat[0x100..0x3D8];
    let mut atrt = vec![0u8; 12];
    put16(&mut atrt, 0, 1);
    put32(&mut atrt, 8, 12);
    let entry_last = (8 + attributes.len() - 1) as u32;
    let mut entry = vec![0u8; 8];
    put32(&mut entry, 0, entry_last);
    entry[4..8].copy_from_slice(&vts_mat[0x22..0x26]);
    entry.extend_from_slice(attributes);
    atrt.extend_from_slice(&entry);
    let last = (atrt.len() - 1) as u32;
    put32(&mut atrt, 4, last);

    // Sector 0: VMGI_MAT (0x000-0x3FF) and the first-play PGC at 0x400.
    let tt_sector = 1u32;
    let atrt_sector = tt_sector + tt.len().div_ceil(SECTOR) as u32;
    let ifo_sectors = atrt_sector + atrt.len().div_ceil(SECTOR) as u32;
    let mut mat = vec![0u8; SECTOR];
    mat[..12].copy_from_slice(b"DVDVIDEO-VMG");
    put32(&mut mat, 0x0C, ifo_sectors * 2 - 1);
    put32(&mut mat, 0x1C, ifo_sectors - 1);
    put16(&mut mat, 0x20, 0x0011);
    put16(&mut mat, 0x26, 1);
    put16(&mut mat, 0x28, 1);
    mat[0x2A] = 1;
    put16(&mut mat, 0x3E, 1);
    mat[0x40..0x48].copy_from_slice(b"KINODISC");
    // The VMGI ends after the first-play PGC (libdvdread checks
    // first_play_pgc < vmgi_last_byte).
    put32(&mut mat, 0x80, 0x7FF);
    put32(&mut mat, 0x84, 0x400);
    put32(&mut mat, 0xC4, tt_sector);
    put32(&mut mat, 0xD0, atrt_sector);
    mat[0x100..0x102].copy_from_slice(&video_attributes(disc));
    let first_play = build_pgc(&[jump_title(1)], &[], None, 0, 0, disc.pal);
    mat[0x400..0x400 + first_play.len()].copy_from_slice(&first_play);

    // Titles start right after the VMG (IFO and BUP; no VIDEO_TS.VOB).
    let vts_start = ifo_sectors * 2;
    for (index, title) in titles.iter().enumerate() {
        let at = 8 + 12 * index;
        // One sequential PGC; jumps in its pre/post commands.
        tt[at] = 0x10;
        tt[at + 1] = 1;
        put16(&mut tt, at + 2, title.cells.len() as u16);
        tt[at + 6] = 1;
        tt[at + 7] = (index + 1) as u8;
        put32(&mut tt, at + 8, vts_start);
    }
    let mut ifo = mat;
    pad_sector(&mut tt);
    pad_sector(&mut atrt);
    ifo.extend_from_slice(&tt);
    ifo.extend_from_slice(&atrt);
    ifo
}

/// The disc of an authoring request, or why this authoring cannot make it
/// (then DVDAuthor does). `half_d1`: the titles are 352 wide.
pub fn disc_for(
    request: &crate::AuthoringRequest<'_>,
    half_d1: bool,
) -> Result<NativeDisc, &'static str> {
    if !request.menus.is_empty() {
        return Err("el disco tiene menú");
    }
    if request.intro.is_some() || request.project.first_play.is_some() {
        return Err("el disco tiene intro");
    }
    if request
        .episodes
        .iter()
        .any(|episode| !episode.subtitles.is_empty())
    {
        return Err("el disco tiene subtítulos");
    }
    let Some(first) = request.episodes.first() else {
        return Err("el disco no tiene episodios");
    };
    let same_audio = request.episodes.iter().all(|episode| {
        episode.audio.len() == first.audio.len()
            && episode
                .audio
                .iter()
                .zip(&first.audio)
                .all(|(a, b)| a.channels == b.channels && a.language == b.language)
    });
    if !same_audio {
        return Err("los episodios tienen pistas de audio distintas");
    }
    let fps = request.project.disc.standard.frame_rate();
    let rate = if fps.num > 0 {
        f64::from(fps.num) / f64::from(fps.den.max(1))
    } else {
        29.97
    };
    Ok(NativeDisc {
        pal: request.project.disc.standard == kinodisc_domain::TvStandard::Pal,
        wide: request.project.disc.aspect == kinodisc_domain::AspectRatio::SixteenNine,
        width: if half_d1 { 352 } else { 720 },
        audio: first
            .audio
            .iter()
            .map(|track| NativeAudio {
                language: crate::authoring::language_code(&track.language).to_string(),
                channels: track.channels,
            })
            .collect(),
        titles: request
            .episodes
            .iter()
            .map(|episode| NativeTitle {
                path: episode.path.clone(),
                chapters_ms: episode
                    .chapters
                    .iter()
                    .filter(|chapter| chapter.at_frame > 0)
                    .map(|chapter| (chapter.at_frame as f64 * 1000.0 / rate).round() as u64)
                    .collect(),
            })
            .collect(),
    })
}

/// Writes `VIDEO_TS` for `disc` into `video_ts` (created; must be empty).
pub fn author(disc: &NativeDisc, video_ts: &Path) -> Result<NativeReport, NativeAuthorError> {
    if disc.titles.is_empty() {
        return Err(NativeAuthorError::Unsupported("un disco sin títulos"));
    }
    if disc.titles.len() > 99 {
        return Err(NativeAuthorError::TooMany {
            what: "títulos",
            count: disc.titles.len(),
            max: 99,
        });
    }
    if disc.audio.len() > 8 {
        return Err(NativeAuthorError::TooMany {
            what: "pistas de audio",
            count: disc.audio.len(),
            max: 8,
        });
    }
    fs::create_dir_all(video_ts)?;
    // Scan every title and lay them out in one VOBS.
    let mut laid = Vec::with_capacity(disc.titles.len());
    let mut base = 0u64;
    for title in &disc.titles {
        let scan = scan_title(&title.path)?;
        let cells = cells_for(&scan, &title.chapters_ms);
        if cells.len() > 99 {
            return Err(NativeAuthorError::TooMany {
                what: "capítulos",
                count: cells.len(),
                max: 99,
            });
        }
        let sectors = scan.sectors;
        laid.push(LaidTitle { scan, base, cells });
        base += sectors;
    }
    let vobs_sectors = base;
    let vts = build_vts_ifo(disc, &laid, vobs_sectors);
    let vmg = build_vmg_ifo(disc, &laid, &vts.ifo[..SECTOR]);

    // The VOBs, NAV packs filled, in files under 1 GiB.
    let mut file_number = 1u32;
    let mut in_file = 0u64;
    let open = |number: u32| -> std::io::Result<BufWriter<File>> {
        Ok(BufWriter::with_capacity(
            1 << 20,
            File::create(video_ts.join(format!("VTS_01_{number}.VOB")))?,
        ))
    };
    let mut writer = open(file_number)?;
    let mut vobus_total = 0usize;
    for (title_index, title) in laid.iter().enumerate() {
        let mut reader =
            BufReader::with_capacity(1 << 20, File::open(&disc.titles[title_index].path)?);
        let mut pack = vec![0u8; SECTOR];
        let mut vobu_index = 0usize;
        let mut cell_index = 0usize;
        for sector in 0..title.scan.sectors {
            reader.read_exact(&mut pack)?;
            if vobu_index < title.scan.vobus.len() && title.scan.vobus[vobu_index].sector == sector
            {
                while title.cells[cell_index].last < vobu_index {
                    cell_index += 1;
                }
                fill_nav(
                    &mut pack,
                    title,
                    (title_index + 1) as u16,
                    cell_index,
                    vobu_index,
                    disc.pal,
                );
                vobu_index += 1;
                vobus_total += 1;
            }
            if in_file == VOB_FILE_SECTORS {
                writer.flush()?;
                file_number += 1;
                writer = open(file_number)?;
                in_file = 0;
            }
            writer.write_all(&pack)?;
            in_file += 1;
        }
    }
    writer.flush()?;
    for (name, bytes) in [
        ("VIDEO_TS.IFO", &vmg),
        ("VIDEO_TS.BUP", &vmg),
        ("VTS_01_0.IFO", &vts.ifo),
        ("VTS_01_0.BUP", &vts.ifo),
    ] {
        fs::write(video_ts.join(name), bytes)?;
    }
    Ok(NativeReport {
        titles: laid.len(),
        cells: laid.iter().map(|title| title.cells.len()).sum(),
        vobus: vobus_total,
        vob_files: file_number as usize,
        sectors: (vmg.len() * 2 + vts.ifo.len() * 2) as u64 / SECTOR as u64 + vobs_sectors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_bcd_with_the_frame_rate_bits() {
        // 1 h 2 min 3 s and 4 frames at 30 fps.
        let ticks = ((3600 + 2 * 60 + 3) * 30 + 4) * 3_000;
        assert_eq!(bcd_time(ticks, false), [0x01, 0x02, 0x03, 0xC4]);
        assert_eq!(
            bcd_time(90_000 * 59 + 3_600 * 24, true),
            [0x00, 0x00, 0x59, 0x64]
        );
    }

    #[test]
    fn video_and_audio_attributes() {
        let disc = NativeDisc {
            pal: false,
            wide: true,
            width: 720,
            audio: vec![],
            titles: vec![],
        };
        // MPEG-2, NTSC, 16:9, letterbox only; 720 wide.
        assert_eq!(video_attributes(&disc), [0x4E, 0x00]);
        let pal43 = NativeDisc {
            pal: true,
            wide: false,
            width: 352,
            ..disc
        };
        assert_eq!(video_attributes(&pal43), [0x50, 0x08]);
        let audio = audio_attributes(&NativeAudio {
            language: "es".into(),
            channels: 6,
        });
        assert_eq!(audio, [0x04, 0x05, b'e', b's', 0, 0, 0, 0]);
    }

    #[test]
    fn scr_and_pts_are_read() {
        // Pack header of an FFmpeg DVD stream (SCR 0 + mux delay).
        let mut pack = vec![0u8; 14];
        pack[..14].copy_from_slice(&[
            0, 0, 1, 0xBA, 0x44, 0x00, 0x04, 0x00, 0x04, 0x01, 0x01, 0x89, 0xC3, 0xF8,
        ]);
        assert_eq!(read_scr(&pack), 0);
        // PTS 90000 coded as 0x21 0x00 0x05 0xBF 0x21.
        assert_eq!(read_pts(&[0x21, 0x00, 0x05, 0xBF, 0x21]), 90_000);
    }
}
