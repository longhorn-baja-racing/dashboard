//! `.lbrlog` record scanning with the spec's recovery rules: skip garbage to
//! the next valid record; an incomplete record at the end is a truncated tail.

pub const LOG_SYNC: [u8; 2] = [0xA5, 0x5A];
pub const LOG_HEADER: usize = 6;
pub const LOG_TRAILER: usize = 4;
pub const LOG_MAX_PAYLOAD: usize = 2048;

/// One valid record found in a log.
#[derive(Debug, Clone, Copy)]
pub struct RawRecord<'a> {
    pub offset: usize,
    pub rtype: u8,
    pub payload: &'a [u8],
}

/// Iterates the valid records of a log, counting what it had to skip.
pub struct LogReader<'a> {
    data: &'a [u8],
    pos: usize,
    pub corrupt_regions: u64,
    pub skipped_bytes: u64,
    pub truncated_tail: u64,
    /// Offset and length of every skipped region, for the integrity report.
    pub regions: Vec<(usize, usize)>,
}

impl<'a> LogReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, corrupt_regions: 0, skipped_bytes: 0, truncated_tail: 0, regions: Vec::new() }
    }

    /// Bytes consumed so far (for progress).
    pub fn position(&self) -> usize {
        self.pos
    }

    fn record_at(&self, pos: usize) -> Option<(u8, &'a [u8], usize)> {
        let d = self.data;
        let left = d.len() - pos;
        if left < LOG_HEADER + LOG_TRAILER || d[pos] != LOG_SYNC[0] || d[pos + 1] != LOG_SYNC[1] || d[pos + 3] != 0 {
            return None;
        }
        let plen = d[pos + 4] as usize | (d[pos + 5] as usize) << 8;
        let n = LOG_HEADER + plen + LOG_TRAILER;
        if plen > LOG_MAX_PAYLOAD || left < n {
            return None;
        }
        let body = &d[pos + 2..pos + LOG_HEADER + plen];
        let crc = u32::from_le_bytes(d[pos + LOG_HEADER + plen..pos + n].try_into().unwrap());
        if crc != crc32fast::hash(body) {
            return None;
        }
        Some((d[pos + 2], &d[pos + LOG_HEADER..pos + LOG_HEADER + plen], n))
    }

    fn tail_candidate(&self, pos: usize) -> bool {
        let d = self.data;
        let left = d.len() - pos;
        if d[pos] != LOG_SYNC[0] || (left >= 2 && d[pos + 1] != LOG_SYNC[1]) {
            return false;
        }
        if left < LOG_HEADER {
            return true;
        }
        let plen = d[pos + 4] as usize | (d[pos + 5] as usize) << 8;
        plen <= LOG_MAX_PAYLOAD && left < LOG_HEADER + plen + LOG_TRAILER
    }

    fn any_record_after(&self, pos: usize) -> bool {
        // A record needs its sync bytes, so only those positions can match.
        let d = self.data;
        let mut q = pos + 1;
        while q + 1 < d.len() {
            match memchr(LOG_SYNC[0], &d[q..]) {
                None => return false,
                Some(i) => {
                    q += i;
                    if self.record_at(q).is_some() {
                        return true;
                    }
                    q += 1;
                }
            }
        }
        false
    }
}

fn memchr(needle: u8, hay: &[u8]) -> Option<usize> {
    hay.iter().position(|&b| b == needle)
}

impl<'a> Iterator for LogReader<'a> {
    type Item = RawRecord<'a>;

    fn next(&mut self) -> Option<RawRecord<'a>> {
        let mut in_garbage = false;
        while self.pos < self.data.len() {
            if let Some((rtype, payload, n)) = self.record_at(self.pos) {
                let offset = self.pos;
                self.pos += n;
                return Some(RawRecord { offset, rtype, payload });
            }
            if self.tail_candidate(self.pos) && !self.any_record_after(self.pos) {
                self.truncated_tail = (self.data.len() - self.pos) as u64;
                self.pos = self.data.len();
                return None;
            }
            if !in_garbage {
                self.corrupt_regions += 1;
                self.regions.push((self.pos, 0));
                in_garbage = true;
            }
            self.skipped_bytes += 1;
            if let Some(r) = self.regions.last_mut() {
                r.1 += 1;
            }
            self.pos += 1;
        }
        None
    }
}
