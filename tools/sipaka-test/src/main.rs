//! Host-side proof of `os/src/sipaka.rs`.
//!
//! The module is `no_std` and lives inside PID 1, where a mistake surfaces as a
//! silent rejection from a carrier. So the same source is compiled here, with std,
//! and checked against published vectors: MD5 from RFC 1321 and the HTTP Digest
//! example from RFC 2617 s3.5. If those pass, the arithmetic the IMS REGISTER will
//! depend on is right before any of it touches the network.

#[allow(dead_code)]
mod sipaka {
    include!("../../../os/src/sipaka.rs");
}

use sipaka::*;

fn hex(b: &[u8]) -> String {
    let mut s = String::new();
    for x in b {
        s.push_str(&format!("{:02x}", x));
    }
    s
}

fn check_md5(label: &str, input: &[u8], expect: &str) {
    let got = hex(&md5(&[input]));
    assert_eq!(got, expect, "MD5({}) mismatch: got {}", label, got);
    println!("ok   MD5({:?}) = {}", label, got);
}

fn main() {
    // ---- RFC 1321 sA.5 test suite ------------------------------------------
    check_md5("", b"", "d41d8cd98f00b204e9800998ecf8427e");
    check_md5("abc", b"abc", "900150983cd24fb0d6963f7d28e17f72");
    check_md5(
        "message digest",
        b"message digest",
        "f96b697d7cb7938d525a2f31aaf161d0",
    );
    check_md5(
        "a-z",
        b"abcdefghijklmnopqrstuvwxyz",
        "c3fcd3d76192e4007dfb496cca67e13b",
    );
    check_md5(
        "A-Za-z0-9",
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
        "d174ab98d277d9f5a5611c2c9f419d9f",
    );
    check_md5(
        "digits",
        b"12345678901234567890123456789012345678901234567890123456789012345678901234567890",
        "57edf4a22be3c955ac49da2e2107b67a",
    );

    // Streaming must equal one-shot, and must cross the 64-byte block boundary
    // in the middle of a fragment -- that is where a chunking bug hides.
    let long = b"12345678901234567890123456789012345678901234567890123456789012345678901234567890";
    let mut h = Md5::new();
    h.update(&long[..43]);
    h.update(&long[43..]);
    assert_eq!(hex(&h.finalize()), "57edf4a22be3c955ac49da2e2107b67a");
    println!("ok   MD5 split across the block boundary");

    // ---- RFC 2617 s3.5 HTTP Digest example ---------------------------------
    let mut out = [0u8; 32];
    let n = digest_response(
        b"testrealm@host.com",
        b"dcd98b7102dd2f0e8b11d0f600bfb0c093",
        b"Mufasa",
        b"/dir/index.html",
        b"GET",
        b"Circle Of Life",
        true,
        b"00000001",
        b"0a4f113b",
        &mut out,
    );
    let got = core::str::from_utf8(&out[..n]).unwrap();
    assert_eq!(got, "6629fae49393a05397450978507c4ef1", "RFC 2617 response");
    println!("ok   RFC 2617 digest response = {}", got);

    // ---- base64 ------------------------------------------------------------
    let mut buf = [0u8; 64];
    let n = b64_decode(b"YWJj", &mut buf);
    assert_eq!(&buf[..n], b"abc");
    let n = b64_decode(b"AAECAwQFBgcICQoLDA0ODw==", &mut buf);
    assert_eq!(n, 16);
    assert_eq!(buf[..4], [0x00, 0x01, 0x02, 0x03]);
    println!("ok   base64 decode, padded and unpadded");

    // ---- a realistic IMS 401 ----------------------------------------------
    let resp: &[u8] = b"SIP/2.0 401 Unauthorized\r\n\
Via: SIP/2.0/TCP [2600:0381::1]:5060;branch=z9hG4bK1\r\n\
WWW-Authenticate: Digest realm=\"ims.mnc410.mcc310.3gppnetwork.org\", \
nonce=\"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJygpKissLS4v\", \
algorithm=AKAv1-MD5, qop=\"auth\", stale=false, opaque=\"cm9tYW5jZQ==\"\r\n\
Content-Length: 0\r\n\r\n";
    let mut w = WwwAuth::new();
    assert!(parse_www_authenticate(resp, &mut w), "401 not parsed");
    assert_eq!(
        &w.realm[..w.realm_len],
        b"ims.mnc410.mcc310.3gppnetwork.org"
    );
    assert!(w.akav1, "algorithm=AKAv1-MD5 not detected");
    assert!(w.qop_auth, "qop=auth not detected");
    assert!(!w.stale);
    let n = b64_decode(&w.nonce[..w.nonce_len], &mut buf);
    assert_eq!(n, 48, "nonce should decode to RAND||AUTN||serverdata");
    println!("ok   401 challenge: realm, AKAv1-MD5, qop, stale, 48-byte nonce");

    // The password for AKAv1-MD5 is CK||IK, 32 bytes. Nothing special happens in
    // the arithmetic -- which is the point: it reuses the verified Digest path.
    let ck = [0x11u8; 16];
    let ik = [0x22u8; 16];
    let mut key = [0u8; 32];
    key[..16].copy_from_slice(&ck);
    key[16..].copy_from_slice(&ik);
    let n = digest_response(
        &w.realm[..w.realm_len],
        &w.nonce[..w.nonce_len],
        b"+13632206146",
        b"sip:ims.mnc410.mcc310.3gppnetwork.org",
        b"REGISTER",
        &key,
        true,
        b"00000001",
        b"vx-cnonce",
        &mut out,
    );
    assert_eq!(n, 32);
    println!(
        "ok   AKAv1-MD5 response over CK||IK = {}",
        core::str::from_utf8(&out[..n]).unwrap()
    );

    println!("\nall sipaka checks passed");
}
