//! One PGS segment per PES packet in a Blu-ray/AVCHD transport stream.
//!
//! FFmpeg's TS muxer writes a whole PGS display set (PCS, WDS, PDS, ODS,
//! END) in one PES packet. Disc muxers write each segment in its own PES
//! packet, with the display set's PTS (and DTS when there is one). On the
//! owner's PS4 no subtitle stream of a Kinodisc AVCHD disc showed; the same
//! segments, byte for byte, packed one per PES by tsMuxeR (Apache-2.0)
//! showed (test disc `ps4-sub3`, 2026-11-30).
//!
//! [`split_pg_pes_per_segment`] rewrites the file: every PES of a PG PID
//! (0x1200 to 0x121F) that holds more than one segment becomes one PES per
//! segment, packed in new TS packets at the place of the first packet of the
//! original PES. Everything else is copied unchanged. The arrival time
//! stamps of the new packets are copies; `fix_m2ts_in_place` rewrites all of
//! them from the PCR afterwards.

use crate::bdmv::{BdmvError, M2TS_PACKET_SIZE, TS_PACKET_SIZE};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

const PG_PID_FIRST: u16 = 0x1200;
const PG_PID_LAST: u16 = 0x121F;
const TS_PAYLOAD: usize = TS_PACKET_SIZE - 4;

struct PesRun {
    pid: u16,
    first: u64,
    packets: Vec<u64>,
    prefix: [u8; 4],
    data: Vec<u8>,
}

fn pid_of(ts: &[u8]) -> u16 {
    (u16::from(ts[1] & 0x1f) << 8) | u16::from(ts[2])
}

/// The TS payload of a packet, or `None` when it carries none.
fn payload(ts: &[u8]) -> Option<&[u8]> {
    let control = (ts[3] >> 4) & 0x03;
    if control & 0x01 == 0 {
        return None;
    }
    let start = if control & 0x02 != 0 {
        5 + usize::from(ts[4])
    } else {
        4
    };
    ts.get(start..)
}

/// The segments of a PGS elementary stream, or `None` if it does not parse.
fn segments(es: &[u8]) -> Option<Vec<&[u8]>> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < es.len() {
        let length = usize::from(u16::from_be_bytes([*es.get(at + 1)?, *es.get(at + 2)?]));
        let end = at.checked_add(3 + length)?;
        out.push(es.get(at..end)?);
        at = end;
    }
    Some(out)
}

/// One PES per segment, or `None` when the PES is not worth splitting (one
/// segment) or does not parse (it is then copied unchanged).
fn split_pes(pes: &[u8]) -> Option<Vec<Vec<u8>>> {
    if pes.len() < 9 || pes[0..3] != [0, 0, 1] {
        return None;
    }
    let header_length = usize::from(pes[8]);
    let es = pes.get(9 + header_length..)?;
    let parts = segments(es)?;
    if parts.len() < 2 {
        return None;
    }
    let header = &pes[6..9 + header_length];
    parts
        .into_iter()
        .map(|segment| {
            let length = u16::try_from(header.len() + segment.len()).ok()?;
            let mut out = Vec::with_capacity(6 + header.len() + segment.len());
            out.extend_from_slice(&pes[0..4]);
            out.extend_from_slice(&length.to_be_bytes());
            out.extend_from_slice(header);
            out.extend_from_slice(segment);
            Some(out)
        })
        .collect()
}

/// TS packets (with their 4-byte prefix) for one PES.
fn packetize(
    pes: &[u8],
    pid: u16,
    prefix: [u8; 4],
    counter: &mut u8,
) -> Vec<[u8; M2TS_PACKET_SIZE]> {
    let mut out = Vec::new();
    for (index, chunk) in pes.chunks(TS_PAYLOAD).enumerate() {
        let mut packet = [0xFFu8; M2TS_PACKET_SIZE];
        packet[..4].copy_from_slice(&prefix);
        let ts = &mut packet[4..];
        ts[0] = 0x47;
        ts[1] = (if index == 0 { 0x40 } else { 0 }) | ((pid >> 8) as u8 & 0x1f);
        ts[2] = pid as u8;
        let stuffing = TS_PAYLOAD - chunk.len();
        if stuffing == 0 {
            ts[3] = 0x10 | (*counter & 0x0f);
            ts[4..].copy_from_slice(chunk);
        } else {
            // Adaptation field of `stuffing` bytes: its length, then flags,
            // then 0xFF stuffing (already there).
            ts[3] = 0x30 | (*counter & 0x0f);
            ts[4] = (stuffing - 1) as u8;
            if stuffing > 1 {
                ts[5] = 0x00;
            }
            ts[4 + stuffing..].copy_from_slice(chunk);
        }
        *counter = (*counter + 1) & 0x0f;
        out.push(packet);
    }
    out
}

/// Rewrites `path` so every PG PES holds one segment. Returns how many PES
/// packets were split (0 leaves the file untouched).
pub fn split_pg_pes_per_segment(path: &Path) -> Result<usize, BdmvError> {
    // Pass 1: collect the PG PES runs.
    let mut runs: Vec<PesRun> = Vec::new();
    let mut open: HashMap<u16, PesRun> = HashMap::new();
    {
        let mut reader = BufReader::with_capacity(1 << 20, File::open(path)?);
        let mut packet = [0u8; M2TS_PACKET_SIZE];
        let mut index = 0u64;
        loop {
            match reader.read_exact(&mut packet) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
            let ts = &packet[4..];
            if ts[0] == 0x47 {
                let pid = pid_of(ts);
                if (PG_PID_FIRST..=PG_PID_LAST).contains(&pid) {
                    if ts[1] & 0x40 != 0 {
                        if let Some(done) = open.remove(&pid) {
                            runs.push(done);
                        }
                        let mut prefix = [0u8; 4];
                        prefix.copy_from_slice(&packet[..4]);
                        open.insert(
                            pid,
                            PesRun {
                                pid,
                                first: index,
                                packets: Vec::new(),
                                prefix,
                                data: Vec::new(),
                            },
                        );
                    }
                    if let Some(run) = open.get_mut(&pid) {
                        run.packets.push(index);
                        if let Some(bytes) = payload(ts) {
                            run.data.extend_from_slice(bytes);
                        }
                    }
                }
            }
            index += 1;
        }
        runs.extend(open.into_values());
    }

    // The replacement packets, at the place of each run's first packet.
    let mut counters: HashMap<u16, u8> = HashMap::new();
    let mut replace: HashMap<u64, Vec<[u8; M2TS_PACKET_SIZE]>> = HashMap::new();
    let mut skip: HashSet<u64> = HashSet::new();
    let mut split = 0usize;
    runs.sort_by_key(|run| run.first);
    for run in &runs {
        let counter = counters.entry(run.pid).or_insert(0);
        let parts = split_pes(&run.data);
        if parts.is_some() {
            split += 1;
        }
        let pieces = parts.unwrap_or_else(|| vec![run.data.clone()]);
        let mut packets = Vec::new();
        for pes in &pieces {
            packets.extend(packetize(pes, run.pid, run.prefix, counter));
        }
        replace.insert(run.first, packets);
        skip.extend(run.packets.iter().copied());
    }
    if split == 0 {
        return Ok(0);
    }

    // Pass 2: write the new file next to the old one, then replace it.
    let temporary = path.with_extension("m2ts.pgsplit");
    {
        let mut reader = BufReader::with_capacity(1 << 20, File::open(path)?);
        let mut writer = BufWriter::with_capacity(1 << 20, File::create(&temporary)?);
        let mut packet = [0u8; M2TS_PACKET_SIZE];
        let mut index = 0u64;
        loop {
            match reader.read_exact(&mut packet) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
            if let Some(packets) = replace.get(&index) {
                for new in packets {
                    writer.write_all(new)?;
                }
            } else if !skip.contains(&index) {
                writer.write_all(&packet)?;
            }
            index += 1;
        }
        writer.flush()?;
    }
    std::fs::rename(&temporary, path)?;
    Ok(split)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![kind];
        out.extend_from_slice(&(body.len() as u16).to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    fn pes(es: &[u8]) -> Vec<u8> {
        // PTS only: flags 0x84 0x80, header length 5.
        let header = [0x84u8, 0x80, 5, 0x21, 0x00, 0x01, 0x00, 0x01];
        let mut out = vec![0, 0, 1, 0xBD];
        out.extend_from_slice(&((header.len() + es.len()) as u16).to_be_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(es);
        out
    }

    #[test]
    fn a_display_set_becomes_one_pes_per_segment() {
        let mut es = segment(0x16, &[1; 19]);
        es.extend(segment(0x17, &[2; 10]));
        es.extend(segment(0x15, &[3; 400]));
        es.extend(segment(0x80, &[]));
        let parts = split_pes(&pes(&es)).expect("split");
        assert_eq!(parts.len(), 4);
        for part in &parts {
            assert_eq!(&part[0..4], &[0, 0, 1, 0xBD]);
            let length = usize::from(u16::from_be_bytes([part[4], part[5]]));
            assert_eq!(length, part.len() - 6);
            // Same header (PTS) on every piece.
            assert_eq!(&part[6..14], &[0x84, 0x80, 5, 0x21, 0x00, 0x01, 0x00, 0x01]);
        }
        assert_eq!(parts[2][14], 0x15);
        assert_eq!(parts[3].len(), 14 + 3);
        // A single segment is left alone.
        assert!(split_pes(&pes(&segment(0x80, &[]))).is_none());
    }

    #[test]
    fn packets_carry_the_whole_pes_with_stuffing() {
        let data: Vec<u8> = (0..400u32).map(|value| value as u8).collect();
        let mut counter = 14u8;
        let packets = packetize(&data, 0x1200, [1, 2, 3, 4], &mut counter);
        assert_eq!(packets.len(), 3);
        assert_eq!(counter, 1);
        let mut rebuilt = Vec::new();
        for (index, packet) in packets.iter().enumerate() {
            assert_eq!(&packet[..4], &[1, 2, 3, 4]);
            let ts = &packet[4..];
            assert_eq!(pid_of(ts), 0x1200);
            assert_eq!(ts[1] & 0x40 != 0, index == 0);
            rebuilt.extend_from_slice(payload(ts).unwrap());
        }
        assert_eq!(rebuilt, data);
    }
}
