//! Base64, as HTTP carries credentials, hashes and signatures.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const PAD: char = '=';
/// Bytes in a group, and the characters that spell it.
const GROUP_BYTES: usize = 3;
const GROUP_CHARS: usize = 4;

/// `bytes` spelt in base64, padded.
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(GROUP_BYTES) * GROUP_CHARS);
    for group in bytes.chunks(GROUP_BYTES) {
        let bits = group.iter().enumerate().fold(0u32, |bits, (at, &byte)| bits | (u32::from(byte) << (16 - 8 * at)));
        for at in 0..GROUP_CHARS {
            let digit = (bits >> (18 - 6 * at)) & 63;
            out.push(if at <= group.len() { char::from(ALPHABET[digit as usize]) } else { PAD });
        }
    }
    out
}

/// The bytes `text` spells; none when it is not base64.
pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut bits = 0u32;
    let mut count = 0;
    let mut padded = false;
    for byte in text.bytes() {
        if byte == b'=' {
            padded = true;
            continue;
        }
        if padded {
            return None;
        }
        let n = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(n);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spells_and_reads_every_padding() {
        let pairs: [(&[u8], &str); 5] =
            [(b"", ""), (b"f", "Zg=="), (b"fo", "Zm8="), (b"foo", "Zm9v"), (b"foob", "Zm9vYg==")];
        for (bytes, text) in pairs {
            assert_eq!((encode(bytes), decode(text).as_deref()), (text.to_string(), Some(bytes)));
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode(&encode(&all)), Some(all));
        assert_eq!((decode("Zg=a"), decode("Z!")), (None, None));
    }
}
