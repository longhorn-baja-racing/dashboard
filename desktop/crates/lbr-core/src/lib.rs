//! Longhorn Baja Racing telemetry core: decodes firmware `.lbrlog` session
//! logs and live link streams (protocol versions 4 and 5) into a columnar
//! session store the desktop app plots.
//!
//! The decoders follow the firmware's reference decoder
//! (`dev/tools/lbr_decode.py`) record for record; `tests/fixtures.rs` checks
//! them against the firmware's golden fixtures.

pub mod catalog;
pub mod csv;
pub mod derive;
pub mod fmt;
pub mod json;
pub mod log;
pub mod query;
pub mod records;
pub mod session;
pub mod stream;
pub mod synth;
pub mod terrain;

pub use catalog::Catalog;

/// CRC-32/IEEE, as every log record, packet and the catalog hash use.
pub fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}
pub use session::{load_log, load_log_file, Session};

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Io(String),
    Catalog(String),
    Log(String),
    CatalogMismatch { log: u32, catalog: u32 },
    Cancelled,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(m) | Error::Catalog(m) | Error::Log(m) => f.write_str(m),
            Error::CatalogMismatch { log, catalog } => write!(
                f,
                "this log was written with signal catalog {log}, which this app does not have \
                 (newest bundled: {catalog}). Put that firmware's catalog.json next to the log \
                 and open it again."
            ),
            Error::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for Error {}
