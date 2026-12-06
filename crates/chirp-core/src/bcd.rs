//! Binary-coded decimal helpers, equivalent to CHIRP bitwise's `lbcd`/`bbcd`.

/// Decode little-endian BCD (`lbcd`): byte 0 holds the two least significant digits.
pub fn lbcd_to_int(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0u64, |acc, b| {
        acc * 100 + ((b >> 4) as u64) * 10 + (b & 0x0F) as u64
    })
}

/// Decode big-endian BCD (`bbcd`).
pub fn bbcd_to_int(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0u64, |acc, b| {
        acc * 100 + ((b >> 4) as u64) * 10 + (b & 0x0F) as u64
    })
}

/// Encode `value` as little-endian BCD into `out`. Excess high digits are dropped.
pub fn int_to_lbcd(mut value: u64, out: &mut [u8]) {
    for b in out.iter_mut() {
        let pair = value % 100;
        *b = (((pair / 10) as u8) << 4) | (pair % 10) as u8;
        value /= 100;
    }
}

/// Encode `value` as big-endian BCD into `out`.
pub fn int_to_bbcd(value: u64, out: &mut [u8]) {
    int_to_lbcd(value, out);
    out.reverse();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut buf = [0u8; 4];
        int_to_lbcd(14652000, &mut buf);
        assert_eq!(buf, [0x00, 0x20, 0x65, 0x14]);
        assert_eq!(lbcd_to_int(&buf), 14652000);
        int_to_bbcd(1234, &mut buf[..2]);
        assert_eq!(&buf[..2], &[0x12, 0x34]);
        assert_eq!(bbcd_to_int(&buf[..2]), 1234);
    }
}
