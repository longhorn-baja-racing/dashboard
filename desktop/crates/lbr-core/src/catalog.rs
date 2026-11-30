//! The signal catalog (`catalog.json`): names, value types, units, events and
//! every CAN frame layout. Nothing in this crate hard-codes a signal.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use crate::Error;

/// Catalogs bundled with the app, one per firmware catalog hash, newest first
/// (within a protocol version the first one is the current firmware's).
const BUNDLED: &[&str] = &[
    include_str!("../catalogs/catalog-468355421.json"),
    include_str!("../catalogs/catalog-2463738625.json"),
    include_str!("../catalogs/catalog-1222068407.json"),
    include_str!("../catalogs/catalog-580578432.json"),
];

#[derive(Debug, Clone, Deserialize)]
pub struct SignalInfo {
    pub id: u16,
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub unit: String,
    #[serde(default)]
    pub desc: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FieldInfo {
    pub signal: u16,
    pub name: String,
    pub offset: u8,
    pub enc: String,
    pub scale: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FrameInfo {
    pub id: u32,
    pub name: String,
    pub sender: u8,
    pub rate_hz: u32,
    pub dlc: u8,
    pub counter_offset: Option<u8>,
    pub fields: Vec<FieldInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CanIds {
    pub time_sync: u32,
    pub time_follow_up: u32,
    pub command: u32,
    pub event_base: u32,
    pub heartbeat_base: u32,
    pub health_base: u32,
    pub update_ctrl: u32,
    pub update_data: u32,
    pub update_status_base: u32,
    pub can_node_max: u32,
    /// CAN bit rate, bit/s (0 if the catalog does not say).
    #[serde(default)]
    pub bitrate: u32,
}

#[derive(Debug, Clone, Deserialize)]
struct CodeName {
    code: u32,
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct NodeEntry {
    id: u8,
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateTables {
    pub ops: Vec<String>,
    pub results: Vec<String>,
    pub states: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawCatalog {
    protocol_version: u32,
    catalog_hash: u32,
    signals: Vec<SignalInfo>,
    frames: Vec<FrameInfo>,
    can_ids: CanIds,
    encodings: Vec<String>,
    heartbeat_err_flags: serde_json::Map<String, serde_json::Value>,
    commands: Vec<CodeName>,
    update: UpdateTables,
    nodes: Vec<NodeEntry>,
    units: Vec<String>,
    value_types: Vec<String>,
    unavailable_reasons: Vec<String>,
    events: Vec<CodeName>,
}

/// A CAN field encoding: its size, raw format and the first reserved
/// "unavailable" raw value (8 reserved values from there up).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    I16,
    U16,
    U8,
    I32,
    U32,
}

impl Encoding {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "i16" => Self::I16,
            "u16" => Self::U16,
            "u8" => Self::U8,
            "i32" => Self::I32,
            "u32" => Self::U32,
            _ => return None,
        })
    }

    pub fn size(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 => 4,
        }
    }

    pub fn unavailable_base(self) -> i64 {
        match self {
            Self::I16 => -32768,
            Self::U16 => 0xFFF8,
            Self::U8 => 0xF8,
            Self::I32 => -2_147_483_648,
            Self::U32 => 0xFFFF_FFF8,
        }
    }
}

/// A frame field with its encoding resolved and its scale rounded to f32,
/// as the reference decoder uses it.
#[derive(Debug, Clone)]
pub struct Field {
    pub signal: u16,
    pub offset: usize,
    pub enc: Encoding,
    pub scale32: f64,
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub info: FrameInfo,
    pub fields: Vec<Field>,
}

/// Value type names, by the index the wire format uses.
pub const TYPE_F32: &str = "f32";
pub const TYPE_BOOL: &str = "bool";

#[derive(Debug, Clone)]
pub struct Catalog {
    pub protocol_version: u32,
    pub catalog_hash: u32,
    pub signals: HashMap<u16, SignalInfo>,
    /// Signals in catalog order.
    pub signal_list: Vec<SignalInfo>,
    pub frames: HashMap<u32, Frame>,
    pub ids: CanIds,
    pub value_types: Vec<String>,
    pub units: Vec<String>,
    pub reasons: Vec<String>,
    pub events: HashMap<u32, String>,
    pub event_ids: Vec<u16>,
    pub by_name: HashMap<String, u16>,
    pub nodes: HashMap<u8, String>,
    pub central: u8,
    pub commands: HashMap<u32, String>,
    /// Heartbeat error flag names and bits, in catalog order.
    pub err_flags: Vec<(String, u32)>,
    pub update: UpdateTables,
    raw: RawCatalog,
}

impl Catalog {
    pub fn from_json(text: &str) -> Result<Self, Error> {
        let raw: RawCatalog =
            serde_json::from_str(text).map_err(|e| Error::Catalog(format!("catalog.json: {e}")))?;
        let mut frames = HashMap::new();
        for f in &raw.frames {
            if f.rate_hz == 0 || f.rate_hz > 1_000_000 {
                return Err(Error::Catalog(format!("frame {:#x}: rate {} Hz is not usable", f.id, f.rate_hz)));
            }
            let mut fields = Vec::new();
            for fd in &f.fields {
                let enc = Encoding::parse(&fd.enc).ok_or_else(|| {
                    Error::Catalog(format!("frame {:#x}: unknown encoding {}", f.id, fd.enc))
                })?;
                fields.push(Field {
                    signal: fd.signal,
                    offset: fd.offset as usize,
                    enc,
                    scale32: fd.scale as f32 as f64,
                });
            }
            frames.insert(f.id, Frame { info: f.clone(), fields });
        }
        let central = raw
            .nodes
            .iter()
            .find(|n| n.name == "central")
            .map(|n| n.id)
            .ok_or_else(|| Error::Catalog("catalog has no central node".into()))?;
        let err_flags = raw
            .heartbeat_err_flags
            .iter()
            .map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0) as u32))
            .collect();
        Ok(Self {
            protocol_version: raw.protocol_version,
            catalog_hash: raw.catalog_hash,
            signals: raw.signals.iter().map(|s| (s.id, s.clone())).collect(),
            signal_list: raw.signals.clone(),
            frames,
            ids: raw.can_ids.clone(),
            value_types: raw.value_types.clone(),
            units: raw.units.clone(),
            reasons: raw.unavailable_reasons.clone(),
            events: raw.events.iter().map(|e| (e.code, e.name.clone())).collect(),
            event_ids: raw
                .signals
                .iter()
                .filter(|s| s.name == "EVENT" || s.name == "FAULT")
                .map(|s| s.id)
                .collect(),
            by_name: raw.signals.iter().map(|s| (s.name.clone(), s.id)).collect(),
            nodes: raw.nodes.iter().map(|n| (n.id, n.name.clone())).collect(),
            central,
            commands: raw.commands.iter().map(|c| (c.code, c.name.clone())).collect(),
            err_flags,
            update: raw.update.clone(),
            raw,
        })
    }

    pub fn from_file(path: &Path) -> Result<Self, Error> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::Catalog(format!("{}: {e}", path.display())))?;
        Self::from_json(&text)
    }

    /// Every catalog bundled with the app.
    pub fn bundled() -> Vec<Catalog> {
        BUNDLED
            .iter()
            .map(|t| Catalog::from_json(t).expect("bundled catalog parses"))
            .collect()
    }

    /// The newest bundled catalog (the current firmware's): the highest
    /// protocol version, and of those the one listed first.
    pub fn latest() -> Catalog {
        Self::bundled()
            .into_iter()
            .rev()
            .max_by_key(|c| c.protocol_version)
            .expect("at least one bundled catalog")
    }

    /// The bundled catalog with this hash, if any.
    pub fn bundled_with_hash(hash: u32) -> Option<Catalog> {
        Self::bundled().into_iter().find(|c| c.catalog_hash == hash)
    }

    /// `lbr_catalog_hash` recomputed from the content (docs/protocol.md "Catalog hash").
    pub fn computed_hash(&self) -> u32 {
        let mut h = crc32fast::Hasher::new();
        for s in &self.raw.signals {
            let ti = index_of(&self.raw.value_types, &s.type_name);
            let ui = index_of(&self.raw.units, &s.unit);
            h.update(&s.id.to_le_bytes());
            h.update(&[ti, ui]);
            h.update(s.name.as_bytes());
            h.update(&[0]);
        }
        for f in &self.raw.frames {
            h.update(&(f.id as u16).to_le_bytes());
            h.update(&[f.sender]);
            h.update(&(f.rate_hz as u16).to_le_bytes());
            h.update(&[f.dlc, f.counter_offset.unwrap_or(0xFF), f.fields.len() as u8]);
            for fd in &f.fields {
                h.update(&fd.signal.to_le_bytes());
                h.update(&[fd.offset, index_of(&self.raw.encodings, &fd.enc)]);
                h.update(&(fd.scale as f32).to_bits().to_le_bytes());
            }
            h.update(f.name.as_bytes());
            h.update(&[0]);
        }
        h.finalize()
    }

    pub fn node_name(&self, id: u8) -> String {
        self.nodes.get(&id).cloned().unwrap_or_else(|| format!("node{id}"))
    }

    pub fn type_name(&self, index: u8) -> &str {
        self.value_types.get(index as usize).map(String::as_str).unwrap_or("raw")
    }

    pub fn is_can_node(&self, node: i64) -> bool {
        node >= 1 && node <= self.ids.can_node_max as i64
    }

    pub fn is_event_signal(&self, signal: u16) -> bool {
        self.event_ids.contains(&signal)
    }

    pub fn reason_name(&self, code: u32) -> &str {
        self.reasons.get(code as usize).map(String::as_str).unwrap_or("?")
    }

    pub fn event_name(&self, code: u32) -> &str {
        self.events.get(&code).map(String::as_str).unwrap_or("?")
    }

    pub fn update_name(&self, table: &str, code: u8) -> String {
        let names = match table {
            "ops" => &self.update.ops,
            "results" => &self.update.results,
            _ => &self.update.states,
        };
        match names.get(code as usize) {
            Some(n) if !n.is_empty() => n.clone(),
            _ => format!("{}{}", &table[..table.len() - 1], code),
        }
    }
}

fn index_of(list: &[String], name: &str) -> u8 {
    list.iter().position(|x| x == name).unwrap_or(0) as u8
}
