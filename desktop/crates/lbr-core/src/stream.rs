//! Live link streams (USB serial, WiFi/Ethernet TCP, UDP): COBS framing,
//! transport packets and per-link sequence tracking.

use crate::catalog::Catalog;
use crate::records::{self, BusDecoder, Record, REC_CAN_FRAME, REC_KEY, REC_SAMPLE, REC_TEXT, REC_VALUE};

pub const PKT_HEADER: usize = 16;
pub const PKT_CRC: usize = 4;
pub const PKT_VERSION: u8 = 1;
/// The longest run without a delimiter kept while waiting for one.
pub const MAX_FRAME: usize = 4096;

pub fn link_name(link: u8) -> &'static str {
    match link {
        0 => "LoRa",
        1 => "USB",
        2 => "WiFi",
        3 => "BLE",
        4 => "cockpit",
        _ => "unknown",
    }
}

pub fn cobs_decode(b: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let code = b[i] as usize;
        i += 1;
        if code == 0 || i + code - 1 > b.len() {
            return Err("bad COBS".into());
        }
        out.extend_from_slice(&b[i..i + code - 1]);
        i += code - 1;
        if code != 0xFF && i < b.len() {
            out.push(0);
        }
    }
    Ok(out)
}

pub fn cobs_encode(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len() + b.len() / 254 + 2);
    let mut code_at = 0;
    out.push(0);
    let mut code = 1u8;
    for &x in b {
        if x == 0 {
            out[code_at] = code;
            code_at = out.len();
            out.push(0);
            code = 1;
        } else {
            out.push(x);
            code += 1;
            if code == 0xFF {
                out[code_at] = code;
                code_at = out.len();
                out.push(0);
                code = 1;
            }
        }
    }
    out[code_at] = code;
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct PacketHeader {
    pub link: u8,
    pub source: u8,
    pub seq: u32,
    pub t_us: u64,
}

/// A packet's records as (type, payload).
pub type RawPacketRecords<'a> = Vec<(u8, &'a [u8])>;

/// Parse a transport packet (already COBS-decoded) into its header and records.
pub fn parse_packet(pkt: &[u8]) -> Result<(PacketHeader, RawPacketRecords<'_>), String> {
    if pkt.len() < PKT_HEADER + PKT_CRC || pkt[0] != PKT_VERSION {
        return Err("bad packet header".into());
    }
    let body = pkt.len() - PKT_CRC;
    let crc = u32::from_le_bytes(pkt[body..].try_into().unwrap());
    if crc != crc32fast::hash(&pkt[..body]) {
        return Err("bad packet CRC".into());
    }
    let mut records = Vec::new();
    let mut pos = PKT_HEADER;
    while pos < body {
        if pos + 2 > body || pos + 2 + pkt[pos + 1] as usize > body {
            return Err("bad record framing".into());
        }
        let len = pkt[pos + 1] as usize;
        records.push((pkt[pos], &pkt[pos + 2..pos + 2 + len]));
        pos += 2 + len;
    }
    if records.len() != pkt[3] as usize {
        return Err("record count mismatch".into());
    }
    let header = PacketHeader {
        link: pkt[1],
        source: pkt[2],
        seq: u32::from_le_bytes(pkt[4..8].try_into().unwrap()),
        t_us: u64::from_le_bytes(pkt[8..16].try_into().unwrap()),
    };
    Ok((header, records))
}

/// A record carried in a packet, decoded the way the reference decoder does
/// for streams: CAN frames, text and car logic outputs; others kept raw.
#[derive(Debug, Clone, PartialEq)]
pub struct PacketRecord {
    pub rtype: u8,
    pub len: usize,
    pub payload: Vec<u8>,
    pub record: Option<Record>,
}

pub fn decode_packet_records(cat: &Catalog, dec: &mut BusDecoder, recs: &[(u8, &[u8])]) -> Vec<PacketRecord> {
    recs.iter()
        .map(|&(rtype, p)| {
            let record = match rtype {
                REC_CAN_FRAME => Some(
                    records::decode_can_record(cat, dec, p)
                        .map(Record::CanFrame)
                        .unwrap_or_else(|error| Record::Malformed { error }),
                ),
                REC_TEXT => Some(Record::Text(records::latin1(p))),
                // Cockpit datagrams carry SAMPLE records (latest value per signal).
                REC_SAMPLE => Some(
                    records::decode_sample(cat, p)
                        .map(Record::Sample)
                        .unwrap_or_else(|error| Record::Malformed { error }),
                ),
                REC_KEY | REC_VALUE => Some(
                    records::decode_output_record(cat, dec, rtype, p)
                        .unwrap_or_else(|error| Record::Malformed { error }),
                ),
                _ => None,
            };
            PacketRecord { rtype, len: p.len(), payload: p.to_vec(), record }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Packet {
    pub header: PacketHeader,
    pub records: Vec<PacketRecord>,
}

/// Link counters, reported in the UI so every loss is visible.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct LinkStats {
    pub bytes: u64,
    pub packets: u64,
    pub rejected_frames: u64,
    pub lost_packets: u64,
    pub duplicate_packets: u64,
    pub restarts: u64,
    pub last_error: Option<String>,
}

/// Incremental decoder for a COBS byte stream (USB serial, TCP) or for
/// whole datagrams (UDP). Keeps partial frames across reads and tracks the
/// per-link packet sequence.
pub struct StreamDecoder {
    pub dec: BusDecoder,
    buf: Vec<u8>,
    overflow: bool,
    last_seq: Option<(u8, u8, u32)>,
    pub stats: LinkStats,
}

impl Default for StreamDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamDecoder {
    pub fn new() -> Self {
        Self { dec: BusDecoder::new(), buf: Vec::new(), overflow: false, last_seq: None, stats: LinkStats::default() }
    }

    /// Feed bytes from a COBS stream; returns the packets completed by them.
    pub fn push_bytes(&mut self, cat: &Catalog, bytes: &[u8]) -> Vec<Packet> {
        self.stats.bytes += bytes.len() as u64;
        let mut out = Vec::new();
        for &b in bytes {
            if b == 0 {
                if self.overflow {
                    self.reject("frame longer than the largest packet".into());
                } else if !self.buf.is_empty() {
                    let frame = std::mem::take(&mut self.buf);
                    match cobs_decode(&frame) {
                        Ok(pkt) => {
                            if let Some(p) = self.packet(cat, &pkt) {
                                out.push(p);
                            }
                        }
                        Err(e) => self.reject(e),
                    }
                }
                self.buf.clear();
                self.overflow = false;
            } else if self.buf.len() >= MAX_FRAME {
                self.overflow = true;
            } else if !self.overflow {
                self.buf.push(b);
            }
        }
        out
    }

    /// Feed one datagram holding one packet (no COBS), as on the UDP links.
    pub fn push_datagram(&mut self, cat: &Catalog, datagram: &[u8]) -> Option<Packet> {
        self.stats.bytes += datagram.len() as u64;
        self.packet(cat, datagram)
    }

    fn reject(&mut self, why: String) {
        self.stats.rejected_frames += 1;
        self.stats.last_error = Some(why);
    }

    fn packet(&mut self, cat: &Catalog, pkt: &[u8]) -> Option<Packet> {
        let (header, recs) = match parse_packet(pkt) {
            Ok(x) => x,
            Err(e) => {
                self.reject(e);
                return None;
            }
        };
        self.stats.packets += 1;
        if let Some((link, source, last)) = self.last_seq {
            if link == header.link && source == header.source {
                let delta = header.seq.wrapping_sub(last) as i32;
                match delta {
                    1 => {}
                    0 => {
                        self.stats.duplicate_packets += 1;
                        return None;
                    }
                    d if d > 1 => self.stats.lost_packets += (d - 1) as u64,
                    _ => self.stats.restarts += 1,
                }
            }
        }
        self.last_seq = Some((header.link, header.source, header.seq));
        let records = decode_packet_records(cat, &mut self.dec, &recs);
        Some(Packet { header, records })
    }
}

/// Decode a whole captured stream, as `lbr_decode.py stream` does.
pub fn decode_stream(cat: &Catalog, data: &[u8]) -> (Vec<Packet>, u64) {
    let mut packets = Vec::new();
    let mut bad = 0;
    let mut dec = BusDecoder::new();
    // Only frames closed by a delimiter count; a trailing partial frame does not.
    let complete = match data.iter().rposition(|&b| b == 0) {
        Some(i) => &data[..i],
        None => &[][..],
    };
    for frame in complete.split(|&b| b == 0).filter(|f| !f.is_empty()) {
        match cobs_decode(frame).and_then(|pkt| {
            let (h, recs) = parse_packet(&pkt)?;
            let records = decode_packet_records(cat, &mut dec, &recs);
            Ok(Packet { header: h, records })
        }) {
            Ok(p) => packets.push(p),
            Err(_) => bad += 1,
        }
    }
    (packets, bad)
}
