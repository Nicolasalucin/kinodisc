use crate::report::CheckList;
use crate::{be16, be32, fail_with, paths_with_prefix, read_file, read_prefix, warn_with};
use libmkiso::UdfReader;

pub(crate) fn verify(reader: &UdfReader<'_>, checks: &mut CheckList) {
    check_index(reader, checks);
    check_movie_object(reader, checks);
    check_playlists(reader, checks);
    check_playlist_marks(reader, checks);
    check_clips(reader, checks);
    check_streams(reader, checks);
    check_pgs_display_sets(reader, checks);
    crate::menu::check_bdmv_ig(reader, checks);
}

fn check_index(reader: &UdfReader<'_>, checks: &mut CheckList) {
    let path = "BDMV/index.bdmv";
    let bytes = match read_file(reader, path, 4 * 1024 * 1024) {
        Ok(bytes) => bytes,
        Err(error) => {
            fail_with(checks, "BDMV-INDEX", error, path, None);
            return;
        }
    };
    if bytes.len() < 40 || (&bytes[..8] != b"INDX0200" && &bytes[..8] != b"INDX0100") {
        fail_with(
            checks,
            "BDMV-INDEX",
            "Firma INDX0100/0200 ausente o truncada.".to_string(),
            path,
            None,
        );
        return;
    }
    let index_start = be32(&bytes, 8).unwrap_or(u32::MAX) as usize;
    if index_start + 4 > bytes.len() {
        fail_with(
            checks,
            "BDMV-INDEX",
            "index_start fuera del archivo.".to_string(),
            path,
            Some(index_start as u64),
        );
        return;
    }
    let index_len = be32(&bytes, index_start).unwrap_or(0) as usize;
    if index_len < 26 || index_start + 4 + index_len > bytes.len() {
        fail_with(
            checks,
            "BDMV-INDEX",
            "index_len incoherente.".to_string(),
            path,
            Some(index_start as u64),
        );
        return;
    }
    checks.pass(
        "BDMV-INDEX",
        "index.bdmv válido y tabla de títulos dentro de rango.",
    );
}

fn check_movie_object(reader: &UdfReader<'_>, checks: &mut CheckList) {
    let path = "BDMV/MovieObject.bdmv";
    let bytes = match read_file(reader, path, 16 * 1024 * 1024) {
        Ok(bytes) => bytes,
        Err(error) => {
            fail_with(checks, "BDMV-MOBJ", error, path, None);
            return;
        }
    };
    if bytes.len() < 50 || (&bytes[..8] != b"MOBJ0200" && &bytes[..8] != b"MOBJ0100") {
        fail_with(
            checks,
            "BDMV-MOBJ",
            "Firma MOBJ0100/0200 ausente o truncada.".to_string(),
            path,
            None,
        );
        return;
    }
    let data_len = be32(&bytes, 40).unwrap_or(u32::MAX) as usize;
    let num_objects = be16(&bytes, 48).unwrap_or(u16::MAX) as usize;
    if 44 + data_len != bytes.len() {
        fail_with(
            checks,
            "BDMV-MOBJ",
            format!("data_len={data_len} no coincide con el tamaño del archivo."),
            path,
            Some(40),
        );
        return;
    }
    let data_end = 44 + data_len;
    // tsMuxeR writes a 6-byte pad between data_len and the first object.
    let mut cursor = 50;
    for object in 0..num_objects {
        if cursor + 4 > bytes.len() {
            fail_with(
                checks,
                "BDMV-MOBJ",
                format!("El objeto {object} está truncado."),
                path,
                Some(cursor as u64),
            );
            return;
        }
        let commands = be16(&bytes, cursor + 2).unwrap_or(u16::MAX) as usize;
        let end = cursor + 4 + commands * 12;
        if end > bytes.len() {
            fail_with(
                checks,
                "BDMV-MOBJ",
                format!(
                    "El objeto {object} declara {} fuera de rango.",
                    kinodisc_domain::count(commands, "comando", "comandos")
                ),
                path,
                Some(cursor as u64),
            );
            return;
        }
        cursor = end;
    }
    if cursor > data_end {
        fail_with(
            checks,
            "BDMV-MOBJ",
            format!("Los MovieObjects exceden data_len ({data_len})."),
            path,
            Some(cursor as u64),
        );
        return;
    }
    checks.pass(
        "BDMV-MOBJ",
        format!("{num_objects} MovieObjects, comandos de 12 bytes dentro de rango."),
    );
}

/// PlayListMark tables: 14 bytes per mark, inside the declared length, and
/// (for single-PlayItem playlists) entry marks between IN and OUT time.
/// A malformed table silently breaks chapter skipping on players.
fn check_playlist_marks(reader: &UdfReader<'_>, checks: &mut CheckList) {
    let mut marks = 0usize;
    let mut playlists = 0usize;
    for path in paths_with_prefix(reader, "BDMV/PLAYLIST/") {
        if !path.ends_with(".mpls") {
            continue;
        }
        let Ok(bytes) = read_file(reader, &path, 16 * 1024 * 1024) else {
            continue;
        };
        match playlist_mark_problem(&bytes) {
            Ok(count) => {
                marks += count;
                playlists += 1;
            }
            Err(problem) => {
                fail_with(checks, "BDMV-MARKS", problem, &path, None);
                return;
            }
        }
    }
    checks.pass(
        "BDMV-MARKS",
        // Counted over every playlist (the movie and the menu or play-all
        // ones each carry marks), so it is not the disc's chapter count
        // (F-892).
        format!(
            "{} en {}, con estructura válida y dentro de su tramo.",
            kinodisc_domain::count(marks, "marca de capítulo", "marcas de capítulo"),
            kinodisc_domain::count(playlists, "lista de reproducción", "listas de reproducción")
        ),
    );
}

pub(crate) fn playlist_mark_problem(bytes: &[u8]) -> Result<usize, String> {
    let too_short = || "Tabla de marcas truncada.".to_string();
    let list_pos = be32(bytes, 8).ok_or_else(too_short)? as usize;
    let mark_pos = be32(bytes, 12).ok_or_else(too_short)? as usize;
    if mark_pos == 0 {
        return Ok(0);
    }
    let mark_len = be32(bytes, mark_pos).ok_or_else(too_short)? as usize;
    if mark_len == 0 {
        return Ok(0);
    }
    let count = be16(bytes, mark_pos + 4).ok_or_else(too_short)? as usize;
    if mark_len != 2 + count * 14 || mark_pos + 4 + mark_len > bytes.len() {
        return Err(format!(
            "La tabla de marcas declara {mark_len} bytes para {count} marcas (se esperaban {}).",
            2 + count * 14
        ));
    }
    let items = be16(bytes, list_pos + 6).unwrap_or(0);
    let range = (items == 1)
        .then(|| {
            let clip = list_pos + 12;
            Some((be32(bytes, clip + 12)?, be32(bytes, clip + 16)?))
        })
        .flatten();
    for index in 0..count {
        let entry = mark_pos + 6 + index * 14;
        let kind = bytes[entry + 1];
        let time = be32(bytes, entry + 4).ok_or_else(too_short)?;
        if kind != 1 && kind != 2 {
            return Err(format!(
                "La marca {index} tiene un tipo desconocido ({kind})."
            ));
        }
        if let Some((in_time, out_time)) = range {
            if kind == 1 && !(in_time..=out_time).contains(&time) {
                return Err(format!(
                    "La marca {index} ({time}) queda fuera de su tramo ({in_time}–{out_time})."
                ));
            }
        }
    }
    Ok(count)
}

fn check_playlists(reader: &UdfReader<'_>, checks: &mut CheckList) {
    let playlists = paths_with_prefix(reader, "BDMV/PLAYLIST/");
    if playlists.is_empty() {
        fail_with(
            checks,
            "BDMV-MPLS",
            "No hay playlists en BDMV/PLAYLIST.".to_string(),
            "BDMV/PLAYLIST",
            None,
        );
        return;
    }
    let mut playitems = 0usize;
    for path in &playlists {
        if !path.ends_with(".mpls") {
            continue;
        }
        let Ok(bytes) = read_file(reader, path, 16 * 1024 * 1024) else {
            fail_with(
                checks,
                "BDMV-MPLS",
                format!("No se pudo leer {path}."),
                path,
                None,
            );
            continue;
        };
        if bytes.len() < 40 || (&bytes[..8] != b"MPLS0200" && &bytes[..8] != b"MPLS0100") {
            fail_with(
                checks,
                "BDMV-MPLS",
                "Firma MPLS0100/0200 inválida.".to_string(),
                path,
                None,
            );
            continue;
        }
        let list_pos = be32(&bytes, 8).unwrap_or(u32::MAX) as usize;
        if list_pos + 10 > bytes.len() {
            fail_with(
                checks,
                "BDMV-MPLS",
                "list_pos fuera de rango.".to_string(),
                path,
                Some(list_pos as u64),
            );
            continue;
        }
        let list_len = be32(&bytes, list_pos).unwrap_or(u32::MAX) as usize;
        if list_pos + 4 + list_len > bytes.len() {
            fail_with(
                checks,
                "BDMV-MPLS",
                "Playlist fuera de rango.".to_string(),
                path,
                Some(list_pos as u64),
            );
            continue;
        }
        let count = be16(&bytes, list_pos + 6).unwrap_or(u16::MAX) as usize;
        let mut cursor = list_pos + 10;
        let mut valid = true;
        for _ in 0..count {
            let Some(length) = be16(&bytes, cursor) else {
                valid = false;
                break;
            };
            let end = cursor + 2 + length as usize;
            if length < 7 || end > bytes.len() {
                valid = false;
                break;
            }
            let clip = String::from_utf8_lossy(&bytes[cursor + 2..cursor + 7]).to_string();
            let clip_path = format!("BDMV/CLIPINF/{clip}.clpi");
            if !crate::has(reader, &clip_path) {
                fail_with(
                    checks,
                    "BDMV-MPLS",
                    format!("La lista de reproducción nombra el clip inexistente {clip}."),
                    path,
                    Some(cursor as u64),
                );
                valid = false;
            }
            let in_time = be32(&bytes, cursor + 2 + 11).unwrap_or(0);
            let out_time = be32(&bytes, cursor + 2 + 15).unwrap_or(0);
            if out_time <= in_time {
                fail_with(
                    checks,
                    "BDMV-MPLS",
                    format!("Un tramo termina ({out_time}) antes de empezar ({in_time})."),
                    path,
                    Some(cursor as u64),
                );
                valid = false;
            }
            playitems += 1;
            cursor = end;
        }
        if valid {
            checks.pass(
                "BDMV-MPLS",
                format!(
                    "{path}: {} con su CLPI.",
                    kinodisc_domain::count(count, "tramo", "tramos")
                ),
            );
        }
    }
    if playitems == 0 {
        fail_with(
            checks,
            "BDMV-MPLS",
            "Las listas de reproducción no tienen tramos.".to_string(),
            "BDMV/PLAYLIST",
            None,
        );
    }
}

fn check_clips(reader: &UdfReader<'_>, checks: &mut CheckList) {
    let clips = paths_with_prefix(reader, "BDMV/CLIPINF/");
    let mut found = 0usize;
    for path in &clips {
        if !path.ends_with(".clpi") {
            continue;
        }
        found += 1;
        match read_file(reader, path, 16 * 1024 * 1024) {
            Ok(bytes)
                if bytes.len() >= 8
                    && (&bytes[..8] == b"HDMV0200" || &bytes[..8] == b"HDMV0100") => {}
            Ok(_) => fail_with(
                checks,
                "BDMV-CLPI",
                "Firma HDMV0100/0200 inválida.".to_string(),
                path,
                None,
            ),
            Err(error) => fail_with(checks, "BDMV-CLPI", error, path, None),
        }
    }
    if found == 0 {
        fail_with(
            checks,
            "BDMV-CLPI",
            "No hay archivos CLPI.".to_string(),
            "BDMV/CLIPINF",
            None,
        );
    } else {
        checks.pass("BDMV-CLPI", format!("{found} CLPI con firma HDMV válida."));
    }
}

fn check_streams(reader: &UdfReader<'_>, checks: &mut CheckList) {
    let streams = paths_with_prefix(reader, "BDMV/STREAM/");
    let mut checked = 0usize;
    let mut pmt_streams = Vec::new();
    let mut ats_bad = Vec::new();
    let mut sit_missing = Vec::new();
    for path in &streams {
        if !path.ends_with(".m2ts") {
            continue;
        }
        checked += 1;
        let prefix = match read_prefix(reader, path, 192 * 512) {
            Ok(prefix) => prefix,
            Err(error) => {
                fail_with(checks, "BDMV-M2TS", error, path, None);
                continue;
            }
        };
        if prefix.len() < 192 || prefix[4] != 0x47 {
            fail_with(
                checks,
                "BDMV-M2TS",
                "El flujo no empieza con un paquete M2TS (sincronía 0x47 en la posición 4)."
                    .to_string(),
                path,
                Some(4),
            );
            continue;
        }
        let mut sync_ok = true;
        for offset in (0..prefix.len().saturating_sub(191)).step_by(192) {
            if prefix[offset + 4] != 0x47 {
                sync_ok = false;
                break;
            }
        }
        if !sync_ok {
            fail_with(
                checks,
                "BDMV-M2TS",
                "Se perdió la sincronía de paquetes de 192 bytes.".to_string(),
                path,
                None,
            );
            continue;
        }
        pmt_streams.extend(parse_pmt_streams(&prefix));
        let backward = ats_backward_steps(&prefix);
        if backward > 0 {
            ats_bad.push(format!(
                "{path} ({backward} de {} paquetes)",
                prefix.len() / 192
            ));
        }
        if pat_announces_sit(&prefix) == Some(false) {
            sit_missing.push(path.clone());
        }
    }
    if ats_bad.is_empty() {
        checks.pass(
            "BDMV-ATS",
            "Los tiempos de llegada (ATS) de los paquetes avanzan siempre.",
        );
    } else {
        fail_with(
            checks,
            "BDMV-ATS",
            format!(
                "Los tiempos de llegada (ATS) retroceden en {}: los reproductores de hardware rechazan el disco. Vuelve a generarlo con Kinodisc 1.2.6 o posterior.",
                ats_bad.join(", ")
            ),
            "BDMV/STREAM",
            None,
        );
    }
    if sit_missing.is_empty() {
        checks.pass(
            "BDMV-SIT",
            "La PAT anuncia la tabla de selección (SIT, PID 0x1F).",
        );
    } else {
        warn_with(
            checks,
            "BDMV-SIT",
            format!(
                "La PAT no anuncia la tabla de selección (SIT) en {}.",
                sit_missing.join(", ")
            ),
            "BDMV/STREAM",
            None,
        );
    }
    if checked == 0 {
        fail_with(
            checks,
            "BDMV-M2TS",
            "No hay flujos M2TS.".to_string(),
            "BDMV/STREAM",
            None,
        );
        return;
    }
    checks.pass(
        "BDMV-M2TS",
        format!(
            "{} con sincronía 0x47 cada 192 bytes.",
            kinodisc_domain::count(checked, "flujo", "flujos")
        ),
    );

    let has_video = pmt_streams
        .iter()
        .any(|stream| matches!(stream, 0x02 | 0x1b | 0x24));
    let has_audio = pmt_streams
        .iter()
        .any(|stream| matches!(stream, 0x03 | 0x04 | 0x0f | 0x81 | 0x82 | 0x86));
    if has_video && has_audio {
        checks.pass("BDMV-PID", "PAT/PMT declaran video y audio.");
    } else {
        warn_with(
            checks,
            "BDMV-PID",
            format!(
                "No se pudieron confirmar vídeo y audio en el PMT (tipos de flujo: {pmt_streams:?})."
            ),
            "BDMV/STREAM",
            None,
        );
    }

    if has_audio {
        checks.pass(
            "BDMV-AUDIO-STREAM",
            "El PMT declara al menos un flujo de audio (AC-3/DTS/LPCM/DTS-HD).".to_string(),
        );
    } else {
        warn_with(
            checks,
            "BDMV-AUDIO-STREAM",
            "No se encontró un flujo de audio en el PMT inspeccionado.".to_string(),
            "BDMV/STREAM",
            None,
        );
    }
    let has_ig = pmt_streams.contains(&0x91);
    let has_pgs = pmt_streams.contains(&0x90);
    if has_ig {
        checks.pass(
            "BDMV-IG",
            "El PMT declara un flujo de gráficos interactivos (IG, 0x91).",
        );
    } else {
        // A disc made without a menu has no IG stream: that is not a fault
        // (it warned on every menu-less disc, F-575).
        checks.skip(
            "BDMV-IG",
            "Sin flujo de gráficos interactivos (IG, 0x91): el disco no tiene menú interactivo."
                .to_string(),
        );
    }
    // Only a PGS stream (0x90) is a subtitle; the menu's IG (0x91) is not
    // (1.3 QA: discs without subtitles passed on their menu stream). A disc
    // without subtitles is fine, so it is skipped rather than warned.
    if has_pgs {
        checks.pass(
            "BDMV-PGS",
            "El PMT declara un flujo de subtítulos PGS (0x90).",
        );
    } else {
        checks.skip(
            "BDMV-PGS",
            "El disco no lleva subtítulos PGS en los PMT inspeccionados.",
        );
    }
}

/// Packets whose arrival time stamp (low 30 bits of the 4-byte header, a
/// 27 MHz clock that wraps) is earlier than the one before. A BDAV muxer
/// never goes back; FFmpeg's VBR M2TS mode (Kinodisc ≤ 1.2.5) does almost
/// every packet.
fn ats_backward_steps(prefix: &[u8]) -> usize {
    let stamps: Vec<u32> = prefix
        .as_chunks::<192>()
        .0
        .iter()
        .map(|packet| {
            u32::from_be_bytes([packet[0], packet[1], packet[2], packet[3]]) & 0x3FFF_FFFF
        })
        .collect();
    stamps
        .windows(2)
        .filter(|pair| (pair[1].wrapping_sub(pair[0]) & 0x3FFF_FFFF) > 0x2000_0000)
        .count()
}

/// Whether the first PAT lists program 0 on PID 0x1F (the SIT that BDAV
/// streams carry); `None` when the prefix has no PAT.
fn pat_announces_sit(prefix: &[u8]) -> Option<bool> {
    for packet in prefix.as_chunks::<192>().0 {
        let ts = &packet[4..];
        let pid = (((ts[1] & 0x1F) as u16) << 8) | ts[2] as u16;
        if pid != 0 || ts[1] & 0x40 == 0 || ts[3] & 0x10 == 0 {
            continue;
        }
        let start = if ts[3] & 0x20 != 0 {
            5 + ts[4] as usize
        } else {
            4
        };
        let section = ts.get(start + 1 + *ts.get(start)? as usize..)?;
        if section.len() < 12 || section[0] != 0 {
            return None;
        }
        let length = (((section[1] & 0x0F) as usize) << 8) | section[2] as usize;
        let entries = section.get(8..(3 + length).saturating_sub(4))?;
        return Some(entries.as_chunks::<4>().0.iter().any(|entry| {
            u16::from_be_bytes([entry[0], entry[1]]) == 0
                && (((entry[2] & 0x1F) as u16) << 8 | entry[3] as u16) == 0x1F
        }));
    }
    None
}

#[derive(Debug, Clone, Copy)]
struct PgsSegment {
    kind: u8,
    pts: u32,
}

/// How much of each stream the PGS check reads.
const PGS_SCAN_BYTES: usize = 128 * 1024 * 1024;

fn check_pgs_display_sets(reader: &UdfReader<'_>, checks: &mut CheckList) {
    let streams = paths_with_prefix(reader, "BDMV/STREAM/");
    let mut inspected = 0usize;
    let mut display_sets = 0usize;
    let mut chronological = true;
    let mut last_pts = 0u32;
    for path in streams.iter().filter(|path| path.ends_with(".m2ts")) {
        // The first subtitle of a film may come minutes in: read far enough
        // to reach it (it read 1 MiB, where only the empty anchor is, F-490).
        let Ok(prefix) = read_prefix(reader, path, PGS_SCAN_BYTES) else {
            continue;
        };
        let Some(pid) = pgs_pid(&prefix) else {
            continue;
        };
        let segments = pgs_segments(&prefix, pid);
        if segments.is_empty() {
            continue;
        }
        inspected += 1;
        let mut has_pcs = false;
        let mut has_object = false;
        let mut has_end = false;
        for segment in &segments {
            if segment.kind == 0x16 {
                if has_pcs && has_end {
                    display_sets += 1;
                }
                has_pcs = true;
                has_object = false;
                has_end = false;
            } else if segment.kind == 0x15 {
                has_object = true;
            } else if segment.kind == 0x80 {
                has_end = true;
                if has_pcs && has_object {
                    display_sets += 1;
                    has_pcs = false;
                    has_object = false;
                }
            }
            if segment.pts < last_pts {
                chronological = false;
            }
            last_pts = segment.pts;
        }
        if has_pcs && has_end && has_object {
            display_sets += 1;
        }
    }
    if inspected == 0 {
        checks.skip(
            "BDMV-PGS-DS",
            "Sin datos PGS en los primeros 128 MiB de cada flujo; no se puede validar ningún grupo de subtítulos.".to_string(),
        );
        return;
    }
    if display_sets > 0 {
        checks.pass(
            "BDMV-PGS-DS",
            format!(
                "{} PGS con PCS/ODS/END en los primeros 128 MiB de {}.",
                kinodisc_domain::count(display_sets, "grupo de subtítulos", "grupos de subtítulos"),
                kinodisc_domain::count(inspected, "flujo", "flujos")
            ),
        );
    } else {
        checks.skip(
            "BDMV-PGS-DS",
            "El PID PGS no tiene grupos de subtítulos completos en la parte inspeccionada."
                .to_string(),
        );
        return;
    }
    if chronological {
        checks.pass(
            "BDMV-PGS-TS",
            "Los PTS/DTS de los segmentos PGS son monotónicos.".to_string(),
        );
    } else {
        warn_with(
            checks,
            "BDMV-PGS-TS",
            "Los PTS/DTS de los segmentos PGS retroceden.".to_string(),
            "BDMV/STREAM",
            None,
        );
    }
}

fn pgs_pid(prefix: &[u8]) -> Option<u16> {
    for offset in (0..prefix.len().saturating_sub(191)).step_by(192) {
        let packet = &prefix[offset + 4..offset + 192];
        if packet.len() < 188 || packet[0] != 0x47 {
            continue;
        }
        let pusi = packet[1] & 0x40 != 0;
        if !pusi {
            continue;
        }
        let adaptation = (packet[3] >> 4) & 0x03;
        let mut payload = 4;
        if adaptation == 3 {
            payload += 1 + packet[4] as usize;
        } else if adaptation == 2 {
            continue;
        }
        if payload >= packet.len() {
            continue;
        }
        let pointer = packet[payload] as usize;
        let section = payload + 1 + pointer;
        if section + 12 > packet.len() || packet[section] != 0x02 {
            continue;
        }
        let program_info =
            (((packet[section + 10] & 0x0f) as usize) << 8) | packet[section + 11] as usize;
        let mut cursor = section + 12 + program_info;
        let end = (section
            + 3
            + ((((packet[section + 1] & 0x0f) as usize) << 8) | packet[section + 2] as usize))
            .min(packet.len());
        while cursor + 5 <= end {
            let stream_type = packet[cursor];
            let pid = (((packet[cursor + 1] & 0x1f) as u16) << 8) | packet[cursor + 2] as u16;
            if stream_type == 0x90 {
                return Some(pid);
            }
            let info_len =
                (((packet[cursor + 3] & 0x0f) as usize) << 8) | packet[cursor + 4] as usize;
            cursor += 5 + info_len;
        }
        return None;
    }
    None
}

fn pgs_segments(prefix: &[u8], pid: u16) -> Vec<PgsSegment> {
    let mut segments = Vec::new();
    let mut current = Vec::new();
    let mut pts = 0u32;
    for offset in (0..prefix.len().saturating_sub(191)).step_by(192) {
        let packet = &prefix[offset + 4..offset + 192];
        if packet.len() < 188 || packet[0] != 0x47 {
            continue;
        }
        let packet_pid = (((packet[1] & 0x1f) as u16) << 8) | packet[2] as u16;
        if packet_pid != pid {
            continue;
        }
        let pusi = packet[1] & 0x40 != 0;
        let adaptation = (packet[3] >> 4) & 0x03;
        let mut start = 4;
        if adaptation == 3 {
            start += 1 + packet[4] as usize;
        } else if adaptation == 2 {
            continue;
        }
        if start >= packet.len() {
            continue;
        }
        if pusi {
            if !current.is_empty() {
                append_segments(&current, pts, &mut segments);
            }
            let payload = &packet[start..];
            if payload.len() < 9 || payload[..3] != [0, 0, 1] {
                current.clear();
                continue;
            }
            pts = decode_pts(payload);
            let header_len = payload[8] as usize;
            let data = 9 + header_len;
            current = if data <= payload.len() {
                payload[data..].to_vec()
            } else {
                Vec::new()
            };
        } else {
            current.extend_from_slice(&packet[start..]);
        }
    }
    if !current.is_empty() {
        append_segments(&current, pts, &mut segments);
    }
    segments
}

fn decode_pts(pes: &[u8]) -> u32 {
    if pes.len() < 14 || pes[7] & 0x80 == 0 {
        return 0;
    }
    ((u32::from(pes[9] >> 1) & 0x07) << 30)
        | (u32::from(pes[10]) << 22)
        | ((u32::from(pes[11]) >> 1) << 15)
        | (u32::from(pes[12]) << 7)
        | (u32::from(pes[13]) >> 1)
}

fn append_segments(data: &[u8], pts: u32, segments: &mut Vec<PgsSegment>) {
    let mut cursor = 0usize;
    while cursor + 3 <= data.len() {
        let kind = data[cursor];
        let length = u16::from_be_bytes([data[cursor + 1], data[cursor + 2]]) as usize;
        if cursor + 3 + length > data.len() {
            break;
        }
        segments.push(PgsSegment { kind, pts });
        cursor += 3 + length;
    }
}

fn parse_pmt_streams(prefix: &[u8]) -> Vec<u8> {
    let mut pmt_pids = Vec::new();
    let mut streams = Vec::new();
    for offset in (0..prefix.len().saturating_sub(191)).step_by(192) {
        let packet = &prefix[offset + 4..offset + 192];
        if packet.len() < 188 || packet[0] != 0x47 {
            continue;
        }
        let _pid = ((packet[1] as u16 & 0x1f) << 8) | packet[2] as u16;
        let pusi = packet[1] & 0x40 != 0;
        let adaptation = (packet[3] >> 4) & 0x03;
        let mut payload = 4;
        if adaptation == 3 {
            payload += 1 + packet[4] as usize;
        } else if adaptation == 2 {
            continue;
        }
        if payload >= packet.len() || !pusi {
            continue;
        }
        let pointer = packet[payload] as usize;
        let section = payload + 1 + pointer;
        if section + 8 > packet.len() {
            continue;
        }
        let table_id = packet[section];
        let section_length =
            (((packet[section + 1] & 0x0f) as usize) << 8) | packet[section + 2] as usize;
        let end = (section + 3 + section_length).min(packet.len());
        if table_id == 0x00 {
            let mut cursor = section + 8;
            while cursor + 4 <= end {
                let program = u16::from_be_bytes([packet[cursor], packet[cursor + 1]]);
                let pmt = (((packet[cursor + 2] & 0x1f) as u16) << 8) | packet[cursor + 3] as u16;
                if program != 0 {
                    pmt_pids.push(pmt);
                }
                cursor += 4;
            }
        } else if table_id == 0x02 {
            let program_info =
                (((packet[section + 10] & 0x0f) as usize) << 8) | packet[section + 11] as usize;
            let mut cursor = section + 12 + program_info;
            while cursor + 5 <= end {
                streams.push(packet[cursor]);
                let info_len =
                    (((packet[cursor + 3] & 0x0f) as usize) << 8) | packet[cursor + 4] as usize;
                cursor += 5 + info_len;
            }
        }
    }
    // A PMT PID is only useful as a signal that PAT parsing succeeded; PIDs are
    // not repeated in the PMT stream table, so keep the stream types only.
    let _ = pmt_pids;
    streams.sort_unstable();
    streams.dedup();
    streams
}

#[cfg(test)]
mod mark_tests {
    use super::{ats_backward_steps, pat_announces_sit, playlist_mark_problem};

    fn playlist(marks: &[(u8, u32)], declared: Option<u32>) -> Vec<u8> {
        let mut bytes = vec![0u8; 58];
        bytes[..8].copy_from_slice(b"MPLS0200");
        bytes[8..12].copy_from_slice(&58u32.to_be_bytes());
        // PlayList: length, reserved, 1 item, 0 subpaths, item(len, clip...).
        let mut list = vec![0u8; 4 + 6 + 2 + 20];
        list[6..8].copy_from_slice(&1u16.to_be_bytes());
        list[10..12].copy_from_slice(&34u16.to_be_bytes());
        let clip = 12;
        list[clip + 12..clip + 16].copy_from_slice(&1000u32.to_be_bytes());
        list[clip + 16..clip + 20].copy_from_slice(&5000u32.to_be_bytes());
        let len = (list.len() - 4) as u32;
        list[..4].copy_from_slice(&len.to_be_bytes());
        bytes.extend_from_slice(&list);
        let mark_pos = bytes.len() as u32;
        bytes[12..16].copy_from_slice(&mark_pos.to_be_bytes());
        let mark_len = declared.unwrap_or(2 + marks.len() as u32 * 14);
        bytes.extend_from_slice(&mark_len.to_be_bytes());
        bytes.extend_from_slice(&(marks.len() as u16).to_be_bytes());
        for (kind, time) in marks {
            bytes.extend_from_slice(&[0, *kind, 0, 0]);
            bytes.extend_from_slice(&time.to_be_bytes());
            bytes.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0, 0]);
        }
        bytes
    }

    #[test]
    fn mark_tables_are_checked() {
        assert_eq!(
            playlist_mark_problem(&playlist(&[(1, 1000), (1, 3000)], None)),
            Ok(2)
        );
        // The pre-1.0 native writer declared 8 + 12 per mark.
        assert!(playlist_mark_problem(&playlist(&[(1, 1000), (1, 3000)], Some(32))).is_err());
        assert!(playlist_mark_problem(&playlist(&[(1, 9000)], None)).is_err());
        assert!(playlist_mark_problem(&playlist(&[(7, 1000)], None)).is_err());
    }

    fn packet(ats: u32, pid: u16, section: Option<&[u8]>) -> Vec<u8> {
        let mut packet = vec![0xFFu8; 192];
        packet[..4].copy_from_slice(&ats.to_be_bytes());
        packet[4] = 0x47;
        packet[5] = if section.is_some() { 0x40 } else { 0 } | (pid >> 8) as u8;
        packet[6] = pid as u8;
        packet[7] = 0x10;
        if let Some(section) = section {
            packet[8] = 0;
            packet[9..9 + section.len()].copy_from_slice(section);
        }
        packet
    }

    #[test]
    fn arrival_times_going_back_are_counted_but_the_clock_wrap_is_not() {
        let rising: Vec<u8> = [0x3FFF_FD00u32, 0x3FFF_FE60, 0x3FFF_FFC0, 0x0120, 0x0480]
            .iter()
            .flat_map(|ats| packet(*ats, 0x1011, None))
            .collect();
        assert_eq!(ats_backward_steps(&rising), 0);
        // Kinodisc 1.2.5: each packet ~879 million ticks later, wrapping.
        let ffmpeg: Vec<u8> = [341_154_009u32, 146_964_735, 1_026_517_284, 832_328_010]
            .iter()
            .flat_map(|ats| packet(*ats, 0x1011, None))
            .collect();
        assert_eq!(ats_backward_steps(&ffmpeg), 3);
    }

    #[test]
    fn the_pat_has_to_announce_the_sit() {
        // tsMuxeR: program 0 -> 0x1F, program 1 -> 0x100.
        let tsmuxer = [
            0x00, 0xb0, 0x11, 0x00, 0x00, 0xc1, 0x00, 0x00, 0x00, 0x00, 0xe0, 0x1f, 0x00, 0x01,
            0xe1, 0x00, 0x23, 0x5a, 0xab, 0x82,
        ];
        assert_eq!(pat_announces_sit(&packet(0, 0, Some(&tsmuxer))), Some(true));
        // FFmpeg: only program 1.
        let ffmpeg = [
            0x00, 0xb0, 0x0d, 0x00, 0x01, 0xc1, 0x00, 0x00, 0x00, 0x01, 0xe1, 0x00, 0, 0, 0, 0,
        ];
        assert_eq!(pat_announces_sit(&packet(0, 0, Some(&ffmpeg))), Some(false));
        assert_eq!(pat_announces_sit(&packet(0, 0x1011, None)), None);
    }
}
