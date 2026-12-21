//! A minimal decoder for Databento Binary Encoding (DBN), uncompressed, for
//! OHLCV records only. We request DBN because it is the format Databento bills
//! by (uncompressed DBN bytes) and documents most precisely; the official
//! crates would pull in a large dependency tree for 60 lines of parsing.
//!
//! Layout (little-endian): `b"DBN"`, a version byte, a `u32` metadata length,
//! the metadata, then records. Every record starts with a 16-byte header:
//! `length: u8` (record size in 4-byte words), `rtype: u8`,
//! `publisher_id: u16`, `instrument_id: u32`, `ts_event: u64` (ns since the
//! epoch). OHLCV records add `open`, `high`, `low`, `close` as `i64`
//! fixed-point (1 unit = 1e-9) and `volume: u64`: 56 bytes in all.

use candela_model::Bar;

use crate::{Error, Result};

/// Size of one OHLCV record in bytes.
pub const OHLCV_RECORD_LEN: usize = 56;

const HEADER_LEN: usize = 16;
/// `rtype` values of OHLCV records (1s, 1m, 1h, 1d, eod, and the legacy one).
const OHLCV_RTYPES: [u8; 6] = [0x20, 0x21, 0x22, 0x23, 0x24, 0x11];
/// `rtype` of an in-stream error message.
const RTYPE_ERROR: u8 = 0x15;
/// Fixed-point price scale.
const PRICE_SCALE: f64 = 1e9;
/// Null price marker.
const UNDEF_PRICE: i64 = i64::MAX;
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

/// Decoded OHLCV bars plus what the stream contained.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Decoded {
    /// Bars, in stream order, `time` = `ts_event` in ms.
    pub bars: Vec<Bar>,
    /// OHLCV records read (including ones without prices).
    pub records: u64,
}

/// Decodes an uncompressed DBN stream of OHLCV records. Other record types
/// (symbol mappings, system messages) are skipped; an error record fails.
pub fn decode_ohlcv(bytes: &[u8]) -> Result<Decoded> {
    if bytes.starts_with(&ZSTD_MAGIC) {
        return Err(Error::Parse("DBN stream is zstd-compressed".into()));
    }
    if bytes.len() < 8 || &bytes[..3] != b"DBN" {
        return Err(Error::Parse("not a DBN stream".into()));
    }
    let meta_len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let mut pos = 8usize
        .checked_add(meta_len)
        .filter(|&p| p <= bytes.len())
        .ok_or_else(|| Error::Parse("truncated DBN metadata".into()))?;
    let mut out = Decoded::default();
    while pos < bytes.len() {
        let len = usize::from(bytes[pos]) * 4;
        if len < HEADER_LEN || pos + len > bytes.len() {
            return Err(Error::Parse("truncated DBN record".into()));
        }
        let rec = &bytes[pos..pos + len];
        let rtype = rec[1];
        if OHLCV_RTYPES.contains(&rtype) {
            if len < OHLCV_RECORD_LEN {
                return Err(Error::Parse("short OHLCV record".into()));
            }
            out.records += 1;
            let ts_event = u64_at(rec, 8);
            let [open, high, low, close] = [16, 24, 32, 40].map(|o| i64_at(rec, o));
            if [open, high, low, close].contains(&UNDEF_PRICE) {
                pos += len;
                continue;
            }
            let px = |v: i64| v as f64 / PRICE_SCALE;
            out.bars.push(Bar {
                time: i64::try_from(ts_event / 1_000_000)
                    .map_err(|_| Error::Parse("timestamp out of range".into()))?,
                open: px(open),
                high: px(high),
                low: px(low),
                close: px(close),
                volume: u64_at(rec, 48) as f64,
            });
        } else if rtype == RTYPE_ERROR {
            let text: String = rec[HEADER_LEN..]
                .iter()
                .take_while(|&&b| b != 0)
                .map(|&b| char::from(b))
                .take(200)
                .collect();
            return Err(Error::Stream(format!("Databento: {text}")));
        }
        pos += len;
    }
    Ok(out)
}

fn u64_at(rec: &[u8], at: usize) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&rec[at..at + 8]);
    u64::from_le_bytes(b)
}

fn i64_at(rec: &[u8], at: usize) -> i64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&rec[at..at + 8]);
    i64::from_le_bytes(b)
}

/// Encodes bars as a DBN stream (version 2, empty metadata body), for tests
/// and fixtures. Prices are rounded to the nearest 1e-9.
pub fn encode_ohlcv(bars: &[Bar], instrument_id: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + bars.len() * OHLCV_RECORD_LEN);
    out.extend_from_slice(b"DBN\x02");
    out.extend_from_slice(&0u32.to_le_bytes());
    for bar in bars {
        out.push((OHLCV_RECORD_LEN / 4) as u8);
        out.push(0x21);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&instrument_id.to_le_bytes());
        out.extend_from_slice(&(bar.time as u64 * 1_000_000).to_le_bytes());
        for p in [bar.open, bar.high, bar.low, bar.close] {
            out.extend_from_slice(&((p * PRICE_SCALE).round() as i64).to_le_bytes());
        }
        out.extend_from_slice(&(bar.volume as u64).to_le_bytes());
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn bar(time: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> Bar {
        Bar {
            time,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: v,
        }
    }

    /// One hand-built record: ES at 4500.25 / 4501.00 / 4499.75 / 4500.50, 1234 lots,
    /// 2025-12-01T15:30:00Z, after a metadata block and a symbol-mapping record.
    #[test]
    fn decodes_hand_built_stream() {
        let mut s = b"DBN\x02".to_vec();
        s.extend_from_slice(&4u32.to_le_bytes());
        s.extend_from_slice(&[9, 9, 9, 9]); // metadata body, skipped
        // A 24-byte non-OHLCV record (rtype 0x16 symbol mapping), skipped.
        s.push(6);
        s.push(0x16);
        s.extend_from_slice(&[0u8; 22]);
        // The OHLCV record.
        s.push(14);
        s.push(0x21);
        s.extend_from_slice(&1u16.to_le_bytes());
        s.extend_from_slice(&5482u32.to_le_bytes());
        s.extend_from_slice(&1_764_603_000_000_000_000u64.to_le_bytes());
        for p in [
            4_500_250_000_000i64,
            4_501_000_000_000,
            4_499_750_000_000,
            4_500_500_000_000,
        ] {
            s.extend_from_slice(&p.to_le_bytes());
        }
        s.extend_from_slice(&1234u64.to_le_bytes());
        let d = decode_ohlcv(&s).unwrap();
        assert_eq!(d.records, 1);
        assert_eq!(
            d.bars,
            vec![bar(
                1_764_603_000_000,
                4500.25,
                4501.0,
                4499.75,
                4500.5,
                1234.0
            )]
        );
    }

    #[test]
    fn round_trips_and_skips_null_prices() {
        let bars = vec![
            bar(60_000, 1.5, 2.25, 1.0, 2.0, 10.0),
            bar(120_000, 0.000_05, 0.0001, 0.000_05, 0.0001, 3.0),
        ];
        let mut enc = encode_ohlcv(&bars, 7);
        assert_eq!(enc.len(), 8 + 2 * OHLCV_RECORD_LEN);
        assert_eq!(decode_ohlcv(&enc).unwrap().bars, bars);
        // Null open on the second record.
        let at = 8 + OHLCV_RECORD_LEN + 16;
        enc[at..at + 8].copy_from_slice(&i64::MAX.to_le_bytes());
        let d = decode_ohlcv(&enc).unwrap();
        assert_eq!((d.records, d.bars.len()), (2, 1));
    }

    #[test]
    fn rejects_bad_streams() {
        assert!(decode_ohlcv(b"{}").is_err());
        assert!(decode_ohlcv(&[0x28, 0xB5, 0x2F, 0xFD, 0, 0, 0, 0]).is_err());
        let mut enc = encode_ohlcv(&[bar(0, 1.0, 1.0, 1.0, 1.0, 1.0)], 1);
        enc.truncate(enc.len() - 1);
        assert!(decode_ohlcv(&enc).is_err());
        // An in-stream error record.
        let mut err = b"DBN\x02\0\0\0\0".to_vec();
        err.push(8);
        err.push(RTYPE_ERROR);
        err.extend_from_slice(&[0u8; 14]);
        err.extend_from_slice(b"boom\0\0\0\0\0\0\0\0\0\0\0\0");
        assert!(matches!(decode_ohlcv(&err), Err(Error::Stream(m)) if m.contains("boom")));
        // Empty: just the prelude.
        assert_eq!(
            decode_ohlcv(b"DBN\x02\0\0\0\0").unwrap(),
            Decoded::default()
        );
    }
}
