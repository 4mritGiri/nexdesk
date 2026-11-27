//! Time-based one-time passwords (RFC 6238, HMAC-SHA1, 6 digits, 30 s) for the vault's 2FA codes.
//! Dependency-free so the whole implementation can be read and tested in one place.

const PERIOD: u64 = 30;

/// Decode an RFC 4648 base32 key. Spaces, dashes and `=` padding are ignored; case does not matter.
pub fn base32_decode(s: &str) -> Option<Vec<u8>> {
    let mut bits: u32 = 0;
    let mut nbits = 0;
    let mut out = Vec::new();
    for c in s.chars() {
        let v = match c.to_ascii_uppercase() {
            'A'..='Z' => c.to_ascii_uppercase() as u32 - 'A' as u32,
            '2'..='7' => c as u32 - '2' as u32 + 26,
            ' ' | '-' | '=' => continue,
            _ => return None,
        };
        bits = (bits << 5) | v;
        nbits += 5;
        if nbits >= 8 {
            nbits -= 8;
            out.push((bits >> nbits) as u8);
            bits &= (1 << nbits) - 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The key from either a bare base32 string or an `otpauth://` URI (`...?secret=KEY&...`).
pub fn extract_key(input: &str) -> String {
    let t = input.trim();
    if t.starts_with("otpauth://") {
        if let Some(q) = t.split_once('?').map(|(_, q)| q) {
            for pair in q.split('&') {
                if let Some(v) = pair.strip_prefix("secret=") {
                    return v.to_string();
                }
            }
        }
    }
    t.to_string()
}

/// True when `input` holds a usable 2FA key.
pub fn is_valid_key(input: &str) -> bool {
    base32_decode(&extract_key(input)).is_some()
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..20].copy_from_slice(&sha1(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(msg);
    let inner_hash = sha1(&inner);
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&inner_hash);
    sha1(&outer)
}

/// RFC 4226 HOTP value for `counter`, zero-padded to `digits`.
pub fn hotp(key: &[u8], counter: u64, digits: u32) -> String {
    let mac = hmac_sha1(key, &counter.to_be_bytes());
    let off = (mac[19] & 0x0f) as usize;
    let bin = (u32::from(mac[off] & 0x7f) << 24)
        | (u32::from(mac[off + 1]) << 16)
        | (u32::from(mac[off + 2]) << 8)
        | u32::from(mac[off + 3]);
    let code = bin % 10u32.pow(digits);
    format!("{code:0width$}", width = digits as usize)
}

/// The 6-digit code valid at `unix_secs` for a base32 key or `otpauth://` URI.
pub fn code_at(secret: &str, unix_secs: u64) -> Option<String> {
    let key = base32_decode(&extract_key(secret))?;
    Some(hotp(&key, unix_secs / PERIOD, 6))
}

/// Seconds until the current code changes.
pub fn seconds_left(unix_secs: u64) -> u64 {
    PERIOD - unix_secs % PERIOD
}

/// Current time as seconds since the Unix epoch.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn sha1_known_answers() {
        assert_eq!(
            hex(&sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    }

    #[test]
    fn hotp_rfc4226_vectors() {
        let key = b"12345678901234567890";
        assert_eq!(hotp(key, 0, 6), "755224");
        assert_eq!(hotp(key, 1, 6), "287082");
        assert_eq!(hotp(key, 9, 6), "520489");
    }

    #[test]
    fn totp_rfc6238_vector() {
        let key = b"12345678901234567890";
        assert_eq!(hotp(key, 59 / 30, 8), "94287082");
    }

    #[test]
    fn base32_and_uri() {
        assert_eq!(
            base32_decode("GEZD GNBV-GY3T QOJQ"),
            Some(b"1234567890".to_vec())
        );
        assert_eq!(base32_decode("not base32!"), None);
        let uri = "otpauth://totp/x?issuer=y&secret=GEZDGNBVGY3TQOJQ&period=30";
        assert_eq!(extract_key(uri), "GEZDGNBVGY3TQOJQ");
        assert!(is_valid_key(uri));
        assert_eq!(seconds_left(60), 30);
        assert_eq!(seconds_left(89), 1);
    }
}
