#![allow(dead_code)]
#![forbid(unsafe_code)]
// SIP Digest authentication and the AKA composition IMS uses on top of it.
//
// Why this exists as its own module: the IMS registration this OS has to perform
// answers the P-CSCF's `401` with an `Authorization` header whose response is
// `AKAv1-MD5`, not plain `MD5`. That means two things have to be exactly right
// before any of it can work -- MD5 over the digest string, and the composition
// that substitutes CK||IK for the password -- and neither depends on the network,
// the modem or the handset. So they live here, in a form that can be exercised on
// a host against published test vectors instead of only inside PID 1 where a
// mistake shows up as a silent rejection from a carrier.
//
// Deliberately no allocation: every buffer is caller-provided, because this is
// compiled into a `no_std` binary.
//
// References: RFC 1321 (MD5), RFC 2617 (HTTP Digest), RFC 3310 (AKAv1-MD5),
// RFC 3329 and TS 24.229 (the security agreement these ride on).
//
// The leading comments are `//` rather than `//!` on purpose: tools/sipaka-test
// pulls this file in with `include!`, and a macro expansion cannot carry inner
// doc comments. Keeping them plain is what lets the same source be compiled both
// into PID 1 and into the host test.

/// Streaming MD5. Kept as a struct rather than a one-shot function because the
/// digest inputs are assembled from several pieces, and concatenating them into a
/// scratch buffer first is the kind of thing that silently truncates.
pub struct Md5 {
    state: [u32; 4],
    len: u64,
    buf: [u8; 64],
    buf_len: usize,
}

/// Per-round left-rotation amounts, RFC 1321 s3.4.
const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, //
    5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, //
    4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, //
    6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

/// `floor(2^32 * abs(sin(i + 1)))`, RFC 1321 s3.4. These are constants, not
/// something computed at run time: there is no floating point in this binary and
/// no reason to drag libm in for a table.
const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a,
    0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be,
    0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340,
    0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8,
    0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c,
    0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
    0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92,
    0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1,
    0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

impl Md5 {
    pub fn new() -> Md5 {
        Md5 {
            state: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476],
            len: 0,
            buf: [0u8; 64],
            buf_len: 0,
        }
    }

    fn block(&mut self, b: &[u8; 64]) {
        let mut m = [0u32; 16];
        let mut i = 0;
        while i < 16 {
            m[i] = (b[i * 4] as u32)
                | ((b[i * 4 + 1] as u32) << 8)
                | ((b[i * 4 + 2] as u32) << 16)
                | ((b[i * 4 + 3] as u32) << 24);
            i += 1;
        }
        let (mut a, mut bb, mut c, mut d) =
            (self.state[0], self.state[1], self.state[2], self.state[3]);
        let mut i = 0;
        while i < 64 {
            let (f, g) = if i < 16 {
                ((bb & c) | (!bb & d), i)
            } else if i < 32 {
                ((d & bb) | (!d & c), (5 * i + 1) % 16)
            } else if i < 48 {
                (bb ^ c ^ d, (3 * i + 5) % 16)
            } else {
                (c ^ (bb | !d), (7 * i) % 16)
            };
            let tmp = d;
            d = c;
            c = bb;
            let sum = a
                .wrapping_add(f)
                .wrapping_add(MD5_K[i])
                .wrapping_add(m[g]);
            bb = bb.wrapping_add(sum.rotate_left(MD5_S[i]));
            a = tmp;
            i += 1;
        }
        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(bb);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = if data.len() < need { data.len() } else { need };
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let blk = self.buf;
                self.block(&blk);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut blk = [0u8; 64];
            blk.copy_from_slice(&data[..64]);
            self.block(&blk);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 16] {
        let bits = self.len.wrapping_mul(8);
        self.update(&[0x80]);
        while self.buf_len != 56 {
            self.update(&[0x00]);
        }
        // Length in bits, little endian. update() has been bumping self.len, so
        // use the value captured before padding.
        self.update(&bits.to_le_bytes());
        let mut out = [0u8; 16];
        let mut i = 0;
        while i < 4 {
            let w = self.state[i].to_le_bytes();
            out[i * 4..i * 4 + 4].copy_from_slice(&w);
            i += 1;
        }
        out
    }
}

/// MD5 of a list of slices, concatenated.
pub fn md5(parts: &[&[u8]]) -> [u8; 16] {
    let mut h = Md5::new();
    for p in parts {
        h.update(p);
    }
    h.finalize()
}

/// Lowercase hex into `dst`, returning the number of bytes written.
pub fn hex_lower(dst: &mut [u8], src: &[u8]) -> usize {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut n = 0;
    for &b in src {
        if n + 2 > dst.len() {
            break;
        }
        dst[n] = HEX[(b >> 4) as usize];
        dst[n + 1] = HEX[(b & 0xf) as usize];
        n += 2;
    }
    n
}

/// What the `401` told us. Fixed arrays: the header is bounded and this runs in a
/// process that cannot allocate.
pub struct WwwAuth {
    pub realm: [u8; 96],
    pub realm_len: usize,
    pub nonce: [u8; 160],
    pub nonce_len: usize,
    pub opaque: [u8; 96],
    pub opaque_len: usize,
    /// True when the challenge asks for `algorithm=AKAv1-MD5`, which changes what
    /// the password is (see `digest_response`).
    pub akav1: bool,
    /// True when `qop="auth"` is offered, which changes the response shape.
    pub qop_auth: bool,
    pub stale: bool,
}

impl WwwAuth {
    pub fn new() -> WwwAuth {
        WwwAuth {
            realm: [0u8; 96],
            realm_len: 0,
            nonce: [0u8; 160],
            nonce_len: 0,
            opaque: [0u8; 96],
            opaque_len: 0,
            akav1: false,
            qop_auth: false,
            stale: false,
        }
    }
}

fn trim_quotes(v: &[u8]) -> &[u8] {
    let mut s = 0;
    let mut e = v.len();
    while s < e && (v[s] == b' ' || v[s] == b'\t') {
        s += 1;
    }
    while e > s && (v[e - 1] == b' ' || v[e - 1] == b'\t' || v[e - 1] == b'\r') {
        e -= 1;
    }
    if e > s + 1 && v[s] == b'"' && v[e - 1] == b'"' {
        s += 1;
        e -= 1;
    }
    &v[s..e]
}

fn copy_into(dst: &mut [u8], src: &[u8]) -> usize {
    let n = src.len().min(dst.len());
    dst[..n].copy_from_slice(&src[..n]);
    n
}

/// Parse a `WWW-Authenticate: Digest ...` header out of a whole SIP response.
///
/// Finds the header case-insensitively, then the parameters inside it. Returns
/// false only when there is no Digest challenge at all -- a 401 without one is a
/// different failure and the caller should say so.
pub fn parse_www_authenticate(msg: &[u8], out: &mut WwwAuth) -> bool {
    // Locate the header name.
    const NAME: &[u8] = b"www-authenticate:";
    let mut at = None;
    let mut i = 0;
    while i + NAME.len() <= msg.len() {
        let mut k = 0;
        let mut ok = true;
        while k < NAME.len() {
            let a = msg[i + k];
            let b = NAME[k];
            if a.to_ascii_lowercase() != b {
                ok = false;
                break;
            }
            k += 1;
        }
        if ok {
            at = Some(i + NAME.len());
            break;
        }
        i += 1;
    }
    let start = match at {
        Some(s) => s,
        None => return false,
    };
    // The header ends at the next newline that is not a continuation.
    let mut end = start;
    while end < msg.len() && msg[end] != b'\n' {
        end += 1;
    }
    let line = &msg[start..end];

    // Skip the auth scheme token ("Digest") before the parameter list.
    //
    // The value after the colon starts with the scheme, so the first
    // `name=value` pair is really `Digest realm=...` and a parser that begins at
    // the space reads the key as "Digest realm" and matches nothing. Caught by
    // tools/sipaka-test's realistic 401, not by inspection.
    let mut p = 0usize;
    while p < line.len() && (line[p] == b' ' || line[p] == b'\t') {
        p += 1;
    }
    {
        let word = p;
        while p < line.len() && line[p].is_ascii_alphabetic() {
            p += 1;
        }
        if p == word {
            // No scheme word; fall back to the start so nothing is lost.
            p = word;
        } else {
            // Only treat it as a scheme if a parameter follows, not another '='.
            if p < line.len() && line[p] == b'=' {
                p = word;
            } else {
                while p < line.len() && (line[p] == b' ' || line[p] == b'\t') {
                    p += 1;
                }
            }
        }
    }
    while p < line.len() {
        while p < line.len() && (line[p] == b' ' || line[p] == b',' || line[p] == b'\t') {
            p += 1;
        }
        let ks = p;
        while p < line.len() && line[p] != b'=' && line[p] != b',' {
            p += 1;
        }
        let key = trim_quotes(&line[ks..p]);
        if p < line.len() && line[p] == b',' {
            continue;
        }
        if p >= line.len() {
            break;
        }
        p += 1; // skip '='
        let vs = p;
        let mut in_q = false;
        while p < line.len() {
            if line[p] == b'"' {
                in_q = !in_q;
            } else if line[p] == b',' && !in_q {
                break;
            }
            p += 1;
        }
        let val = trim_quotes(&line[vs..p]);

        let eq = |a: &[u8], b: &[u8]| -> bool {
            if a.len() != b.len() {
                return false;
            }
            let mut j = 0;
            while j < a.len() {
                if a[j].to_ascii_lowercase() != b[j].to_ascii_lowercase() {
                    return false;
                }
                j += 1;
            }
            true
        };
        if eq(key, b"realm") {
            out.realm_len = copy_into(&mut out.realm, val);
        } else if eq(key, b"nonce") {
            out.nonce_len = copy_into(&mut out.nonce, val);
        } else if eq(key, b"opaque") {
            out.opaque_len = copy_into(&mut out.opaque, val);
        } else if eq(key, b"algorithm") {
            out.akav1 = eq(val, b"akav1-md5");
        } else if eq(key, b"qop") {
            // qop may be a list: `auth,auth-int`.
            let mut j = 0;
            while j + 4 <= val.len() {
                if eq(&val[j..j + 4], b"auth") {
                    out.qop_auth = true;
                    break;
                }
                j += 1;
            }
        } else if eq(key, b"stale") {
            out.stale = eq(val, b"true");
        }
    }
    out.realm_len > 0 && out.nonce_len > 0
}

/// Compute the `response` value of an `Authorization: Digest` header.
///
/// For `AKAv1-MD5` the password is **CK||IK**, the AKA key material, and the AKA
/// RES goes in the `response` field -- RFC 3310 s3.2. That substitution is the only
/// difference from RFC 2617, so the same arithmetic is used and `key` is simply
/// whatever the caller supplies (a password, or CK||IK).
///
/// `nc` is the 8-hex-digit nonce count, used only when `qop_auth`.
pub fn digest_response(
    realm: &[u8],
    nonce: &[u8],
    username: &[u8],
    uri: &[u8],
    method: &[u8],
    key: &[u8],
    qop_auth: bool,
    nc: &[u8],
    cnonce: &[u8],
    out: &mut [u8],
) -> usize {
    // HA1 = MD5(username:realm:password)
    let ha1 = md5(&[username, b":", realm, b":", key]);
    let mut ha1_hex = [0u8; 32];
    hex_lower(&mut ha1_hex, &ha1);

    // HA2 = MD5(method:uri)
    let ha2 = md5(&[method, b":", uri]);
    let mut ha2_hex = [0u8; 32];
    hex_lower(&mut ha2_hex, &ha2);

    let resp = if qop_auth {
        // MD5(HA1:nonce:nc:cnonce:qop:HA2)
        md5(&[
            &ha1_hex,
            b":",
            nonce,
            b":",
            nc,
            b":",
            cnonce,
            b":",
            b"auth",
            b":",
            &ha2_hex,
        ])
    } else {
        // MD5(HA1:nonce:HA2)
        md5(&[&ha1_hex, b":", nonce, b":", &ha2_hex])
    };
    hex_lower(out, &resp)
}

/// Decode base64 into `out`, returning bytes written. `=` padding ends it.
///
/// The 401's nonce is base64 of RAND||AUTN||server-data, so this is on the path
/// between "the challenge arrived" and "the SIM is asked to authenticate".
pub fn b64_decode(src: &[u8], out: &mut [u8]) -> usize {
    let mut n = 0usize;
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for &c in src {
        let v = match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue, // whitespace and anything else is skipped
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            if n < out.len() {
                out[n] = ((acc >> bits) & 0xff) as u8;
                n += 1;
            }
        }
    }
    n
}
