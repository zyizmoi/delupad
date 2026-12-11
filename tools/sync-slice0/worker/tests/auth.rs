//! Native tests for the pure slice-0 signing helpers (RFC 8032 test vector 1).
use delu_sync_slice0_worker::auth;

fn hex_bytes(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

#[test]
fn rfc8032_vector1_verifies() {
    // TEST 1: empty message.
    let pk: [u8; 32] =
        hex_bytes("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
            .try_into()
            .expect("32 bytes");
    let sig = hex_bytes(concat!(
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155",
        "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    ));
    assert!(auth::verify(&pk, "", &sig));
    assert!(!auth::verify(&pk, "x", &sig));
    let mut bad = sig.clone();
    bad[0] ^= 1;
    assert!(!auth::verify(&pk, "", &bad));
}

#[test]
fn canonical_shape_binds_host_and_query() {
    let s = auth::canonical(
        "PUT",
        "/v1/blobs/abc?mode=r2",
        "x.workers.dev",
        "00ff",
        1700000000000,
        "nonce123",
        "fp123",
    );
    assert_eq!(
        s,
        "delu-sync-v1\nPUT\n/v1/blobs/abc?mode=r2\nx.workers.dev\n00ff\n1700000000000\nnonce123\nfp123"
    );
}

#[test]
fn fingerprint_is_22_chars_base64url() {
    let fp = auth::fingerprint(&[7u8; 32]);
    assert_eq!(fp.len(), 22); // 16 bytes, no padding
    assert!(
        fp.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    );
    assert_ne!(fp, auth::fingerprint(&[8u8; 32]));
}

#[test]
fn skew_window_edges() {
    let now = 1_700_000_000_000i64;
    assert!(auth::within_window(now, now));
    assert!(auth::within_window(now, now - 299_999));
    assert!(auth::within_window(now, now + 300_000));
    assert!(!auth::within_window(now, now - 300_001));
    assert!(!auth::within_window(now, now - 3_600_000));
}

#[test]
fn sha256_known_answer() {
    assert_eq!(
        auth::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        auth::sha256_hex(&[]),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}
