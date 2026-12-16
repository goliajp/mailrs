//! Bitcoin addresses whose own checksum holds: legacy and script
//! addresses by base58check, segwit addresses by bech32 or bech32m.

use sha2::{Digest, Sha256};

const BASE58: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// A legacy (P2PKH) or script (P2SH) Bitcoin address whose base58check
/// checksum holds.
pub(super) fn is_base58_address(word: &str) -> bool {
    if !(26..=35).contains(&word.len()) || !(word.starts_with('1') || word.starts_with('3')) {
        return false;
    }
    let mut bytes = [0u8; 25];
    for c in word.bytes() {
        let Some(mut carry) = BASE58.iter().position(|&a| a == c).map(|d| d as u32) else {
            return false;
        };
        for b in bytes.iter_mut().rev() {
            carry += u32::from(*b) * 58;
            *b = (carry & 0xff) as u8;
            carry >>= 8;
        }
        if carry != 0 {
            return false;
        }
    }
    let check = Sha256::digest(Sha256::digest(&bytes[..21]));
    check[..4] == bytes[21..]
}

const BECH32: &[u8] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";

/// A segwit Bitcoin address (`bc1…`) whose bech32 or bech32m checksum
/// holds.
pub(super) fn is_bech32_address(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    if !(14..=74).contains(&lower.len()) || !lower.starts_with("bc1") {
        return false;
    }
    if word != lower && word != word.to_ascii_uppercase() {
        return false;
    }
    let Some(data) = lower[3..]
        .bytes()
        .map(|c| BECH32.iter().position(|&a| a == c).map(|d| d as u8))
        .collect::<Option<Vec<u8>>>()
    else {
        return false;
    };
    let mut values = vec![3u8, 3, 0, 2, 3];
    values.extend(&data);
    let check = polymod(&values);
    check == 1 || check == 0x2bc8_30a3
}

fn polymod(values: &[u8]) -> u32 {
    const GEN: [u32; 5] = [
        0x3b6a_57b2,
        0x2650_8e6d,
        0x1ea1_19fa,
        0x3d42_33dd,
        0x2a14_62b3,
    ];
    let mut chk: u32 = 1;
    for &v in values {
        let top = chk >> 25;
        chk = ((chk & 0x01ff_ffff) << 5) ^ u32::from(v);
        for (i, g) in GEN.iter().enumerate() {
            if (top >> i) & 1 == 1 {
                chk ^= g;
            }
        }
    }
    chk
}
