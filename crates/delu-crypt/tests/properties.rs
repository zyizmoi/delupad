//! Property sweeps for `delu-crypt` over deterministic pseudo-random inputs
//! (a small LCG, no extra dependency): round-trips hold for every generated
//! case, and any single-byte tamper or truncation fails closed.

use delu_crypt::{
    BlobId, HistoryRoot, JoinPayload, KeyRecord, Kind, PairContext, PairingId, RecoveryKey,
    VaultId, VaultKey, WrapPayload, device_fingerprint, generate_pairing_secret,
    generate_signing_key, generate_wrap_secret, open, open_join, open_wrap, pair_key, seal,
    seal_join, seal_key_record, seal_wrap, signing_public_bytes, wrap_public_bytes,
};
use delu_ports::SequenceRandomSource;

/// xorshift64 star: deterministic test bytes, never shipped randomness.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            out.extend_from_slice(&self.next().to_le_bytes());
        }
        out.truncate(len);
        out
    }

    fn below(&mut self, bound: usize) -> usize {
        let bound64 = u64::try_from(bound.max(1)).unwrap_or(u64::MAX);
        usize::try_from(self.next() % bound64).unwrap_or(0)
    }
}

const KINDS: [Kind; 6] = [
    Kind::DataBlob,
    Kind::Manifest,
    Kind::SnapshotManifest,
    Kind::SecretBundle,
    Kind::ShareData,
    Kind::ShareManifest,
];

#[test]
fn envelope_roundtrip_and_single_byte_tamper_always_fails() {
    let mut lcg = Lcg(0x1234_5678_9ABC_DEF1);
    for case in 0..40u16 {
        let len = lcg.below(40_000);
        let content = lcg.bytes(len);
        let key_bytes: [u8; 32] = lcg.bytes(32).try_into().unwrap();
        let vault = VaultId::from_bytes(lcg.bytes(16).try_into().unwrap());
        let blob = BlobId::from_bytes(lcg.bytes(16).try_into().unwrap());
        let kind = KINDS[usize::from(case % 6)];
        let epoch = case;
        let mut rng = SequenceRandomSource::new(lcg.bytes(24));
        let sealed = seal(&mut rng, &key_bytes, kind, epoch, vault, blob, &content).unwrap();
        let opened = open(&key_bytes, kind, vault, blob, &sealed).unwrap();
        assert_eq!(
            opened.plaintext.as_slice(),
            content.as_slice(),
            "case {case}"
        );
        assert_eq!((opened.kind, opened.epoch), (kind, epoch));

        // One flipped byte anywhere (header, nonce, ciphertext, tag) refuses.
        let pos = lcg.below(sealed.len());
        let mut tampered = sealed.clone();
        tampered[pos] ^= 1 << lcg.below(8);
        assert!(
            open(&key_bytes, kind, vault, blob, &tampered).is_err(),
            "case {case} pos {pos}"
        );

        // Truncations at the format seams refuse.
        for len in [0usize, 1, 27, 28, 43] {
            assert!(
                open(
                    &key_bytes,
                    kind,
                    vault,
                    blob,
                    &sealed[..len.min(sealed.len())]
                )
                .is_err(),
                "case {case} len {len}"
            );
        }
        let almost = sealed.len() - 1;
        assert!(
            open(&key_bytes, kind, vault, blob, &sealed[..almost]).is_err(),
            "case {case} almost-full"
        );
    }
}

#[test]
fn recovery_keys_roundtrip_in_every_spelling() {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut lcg = Lcg(0xDEAD_BEEF_CAFE_F00D);
    for _ in 0..200 {
        let raw: [u8; 16] = lcg.bytes(16).try_into().unwrap();
        let key = RecoveryKey::from_bytes(raw);
        assert_eq!(RecoveryKey::parse(&key.to_code()), Ok(key.clone()));
        assert_eq!(RecoveryKey::parse(&key.to_string()), Ok(key.clone()));
        assert_eq!(
            RecoveryKey::parse(&key.to_code().to_lowercase()),
            Ok(key.clone())
        );

        // Setting a reserved low bit of the checksum character is
        // non-canonical, always.
        let mut code = key.to_code().into_bytes();
        let last = code.len() - 1;
        let pos = ALPHABET.iter().position(|&b| b == code[last]).unwrap();
        code[last] = ALPHABET[pos | 1];
        assert_eq!(
            RecoveryKey::parse(core::str::from_utf8(&code).unwrap()),
            Err(delu_crypt::Error::RecoveryKeyNonCanonical)
        );
        // A first character above 7 overflows 128 bits, always.
        let mut overflow = key.to_code();
        overflow.replace_range(0..1, "8");
        assert_eq!(
            RecoveryKey::parse(&overflow),
            Err(delu_crypt::Error::RecoveryKeyNonCanonical)
        );
    }
}

#[test]
fn ids_roundtrip_for_random_bytes() {
    let mut lcg = Lcg(0x0BAD_F00D_1234_5678);
    for _ in 0..200 {
        let raw: [u8; 16] = lcg.bytes(16).try_into().unwrap();
        let vault = VaultId::from_bytes(raw);
        let text = vault.to_string();
        assert_eq!(text.len(), 26);
        assert_eq!(text.parse::<VaultId>(), Ok(vault));
        assert_eq!(text.parse::<BlobId>().map(|id| id.as_bytes()), Ok(raw));
        assert_eq!(text.parse::<PairingId>().map(|id| id.as_bytes()), Ok(raw));
        assert_eq!(text.to_lowercase().parse::<VaultId>(), Ok(vault));
    }
}

#[test]
fn join_and_wrap_roundtrip_for_random_devices() {
    let mut lcg = Lcg(0xFEED_FACE_1357_9BDF);
    for case in 0..8u16 {
        let stream = lcg.bytes(1024);
        let mut rng = SequenceRandomSource::new(stream);
        let ctx = PairContext {
            vault_id: VaultId::from_bytes(lcg.bytes(16).try_into().unwrap()),
            pairing_id: PairingId::from_bytes(lcg.bytes(16).try_into().unwrap()),
        };
        let secret = generate_pairing_secret(&mut rng).unwrap();
        let key = pair_key(&secret, ctx).unwrap();
        let approver = generate_signing_key(&mut rng).unwrap();
        let joiner_secret = generate_wrap_secret(&mut rng).unwrap();
        let joiner_ed = generate_signing_key(&mut rng).unwrap();
        let eph = generate_wrap_secret(&mut rng).unwrap();
        let joiner = JoinPayload {
            ed_public: signing_public_bytes(&joiner_ed),
            x25519_public: wrap_public_bytes(&joiner_secret),
            wrap_signature: [5; 64],
            ephemeral_public: wrap_public_bytes(&eph),
            device_name: format!("Device {case}"),
        };
        let sealed_join = seal_join(&mut rng, &key, ctx, &joiner).unwrap();
        assert_eq!(open_join(&key, ctx, &sealed_join), Ok(joiner.clone()));

        let payload = WrapPayload {
            vault_key: VaultKey::from_bytes(lcg.bytes(32).try_into().unwrap()),
            epoch: case + 1,
            head_manifest_id: BlobId::from_bytes(lcg.bytes(16).try_into().unwrap()),
            recovery_public: lcg.bytes(32).try_into().unwrap(),
        };
        let sealed_wrap = seal_wrap(&mut rng, &key, ctx, &approver, &joiner, &payload).unwrap();
        let fingerprint = device_fingerprint(&signing_public_bytes(&approver));
        let opened = open_wrap(
            &joiner_secret,
            &eph,
            &joiner.ed_public,
            &key,
            ctx,
            fingerprint,
            &sealed_wrap,
        )
        .unwrap();
        assert_eq!(opened.payload, payload, "case {case}");

        // A different pairing secret refuses the join at authentication.
        let wrong = pair_key(&[0xEE; 32], ctx).unwrap();
        assert!(open_join(&wrong, ctx, &sealed_join).is_err());
        assert!(
            open_wrap(
                &joiner_secret,
                &eph,
                &joiner.ed_public,
                &wrong,
                ctx,
                fingerprint,
                &sealed_wrap
            )
            .is_err()
        );
    }
}

#[test]
fn a_key_record_keeps_its_root_and_a_changed_one_fails_its_signature_and_tag() {
    let mut lcg = Lcg(0x0BAD_5EED_1234_5678);
    let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(1 << 16).collect::<Vec<u8>>());
    let signer = generate_signing_key(&mut rng).unwrap();
    let recovery = wrap_public_bytes(&generate_wrap_secret(&mut rng).unwrap());
    let trusted = [signing_public_bytes(&signer)];
    let (old, new) = (VaultKey::from_bytes([1; 32]), VaultKey::from_bytes([2; 32]));
    for case in 0..24u16 {
        let vault = VaultId::from_bytes(lcg.bytes(16).try_into().unwrap());
        let root = (case % 4 != 0).then(|| HistoryRoot {
            blob_id: BlobId::from_bytes(lcg.bytes(16).try_into().unwrap()),
            hash: lcg.bytes(32).try_into().unwrap(),
        });
        let bytes = seal_key_record(
            &mut rng,
            vault,
            &signer,
            &old,
            &new,
            2,
            [0; 32],
            &recovery,
            root,
            &[],
            &[[8; 16]],
            &[],
        )
        .unwrap();
        let record = KeyRecord::parse(&bytes).unwrap();
        assert_eq!(record.root(), root.as_ref(), "case {case}");
        assert!(record.signed_by(vault, &trusted));
        assert!(record.confirmed_by(vault, &new));
        let Some(root) = root else { continue };
        let id = root.blob_id.as_bytes();
        let at = bytes
            .windows(16)
            .position(|window| window == id)
            .expect("the id is in the record");
        // Any byte of the id or of the hash after it.
        let changed = at + lcg.below(16 + 32);
        let mut bent = bytes.clone();
        bent[changed] ^= 1 << lcg.below(8);
        let bent = KeyRecord::parse(&bent).unwrap();
        assert_ne!(bent.root(), Some(&root), "byte {changed}");
        assert!(!bent.signed_by(vault, &trusted), "byte {changed}");
        assert!(!bent.confirmed_by(vault, &new), "byte {changed}");
    }
}
