//! Known-answer test vectors for `delu-crypt` (§7.3: "test vectors committed").
//!
//! Every format is pinned byte-for-byte here. The hex below was produced by
//! sealing with fixed keys and a fixed `SequenceRandomSource` stream, then
//! frozen: if a format changes, these tests must change with a spec revision
//! (§7), never silently. Reproduce by re-running the same fixed inputs.

use delu_crypt::{
    BlobId, JoinPayload, Kind, ManualPake, PairContext, PairingId, RecoveryKey, Spake2Pake,
    VaultId, VaultKey, WrapPayload, canonical_request, content_hash, device_fingerprint,
    device_fingerprint_text, enrol_public_bytes, generate_signing_key, generate_wrap_secret,
    manual_pair_key, nonce_text, open, open_join, open_slot, open_vault_key_at_epoch, open_wrap,
    pair_key, seal, seal_join, seal_key_chain_link, seal_slot, seal_wrap, sign_enrolment,
    sign_request, signing_public_bytes, unwrap_vault_key, verify_enrolment, verify_request,
    wrap_public_bytes, wrap_vault_key,
};
use delu_ports::SequenceRandomSource;

const ENVELOPE_HEADER: &str = "01010001090909090909090909090909090909090909090909090909";
const ENVELOPE_SHA256: &str = "8da76240d823d8f31d51ba2277c1855b8a14b3cd7fc5ca45c7710cd94394fc41";
const ENVELOPE_EMPTY_SHA256: &str =
    "09e91451da072381bccb1e37f66bb61682e5b1a003fe7e6bcfb1b777d9932ab8";
const SLOT_HEX: &str = "0100010000000000030000000110000102030405060708090a0b0c0d0e0f0001101112131415161718191a1b1c1d1e1f2021222324252627cc471c506059543bd0eff92762b48207e799be3c2cd685ddb7473dff812e48d15882b453b7ddd6b3ff13cebf291a3b26";
const ENROL_PUB: &str = "10b0fcc96abcda3dfffad3617c1977ca04a29d1c976e9d918f6d0540b9d3805e";
const ENROL_SIG: &str = "3956ab5fc60090cd4b6c72b8673e38d234f4eaf5e3b0c274411e99856a62b821d918c639dcc9d5e48af2ccae4ee6e4abbb1ec837bd4a788931e2db10ed031a0a";
const PAIR_KEY: &str = "4b4515942208e5ceb833be52bd44a6ed7fee94bed02df2dbbb4cddc5cc3ddb72";
const JOIN_HEX: &str = "1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f925c30d1cd1fd7031bb8c9db069acd49c2b2c25c43429816bc7d31802e1ddaa1c783a9cb9ce08a66e038cb1c7283e275baa0cb317a7257a291a65caf0fa87f49cae1120211252d4120b4078dd04a97ad88b8aa5f598b7a017991b028f63726119c91c497bf6366768f909c52bf6244b6bf82e51b62e8eb4e";
const APPROVER_PUB: &str = "03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8";
const WRAP_HEX: &str = "0103a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b87d9c24316539825c1896e57f28197746793ce60cbee3ad47da9d07b85fa55e2a8485868788898a8b8c8d8e8f909192939495969798999a9b9743d872442abf0ec3ccc75669be8fb2a136cc4a402ba1d62b0383f1f97ed5d9a1a9b02b26923f8d8ac4e514d5a0d501da47d9fc4c23161c098ea567f4deb1e6777496a9e1687a75b2a93ab731fa56ef5eb1b0ec5b5dff95670051f00b1d45158965f1b8a9a1ae9f85d50ce7ccb33475de6430e44bc63bf37ae20166a1e0b7a365f3a17aae749646287d2dfdc75cf9490c0940293c06cad27ffc9a89700e6b9b9b04";
const WRAP_FP: &str = "56475aa75463474c0285df5dbf2bcab7";
const MANUAL_KEY: &str = "2a20cbb61c2a7da0e6e0d58a59eeb03d6d92cd59ad52bc5f5ef7f56e68f9c6c0";
const LINK_HEX: &str = "01000308080808080808080808080808080808080808080808080860ba3260742a0c0ff2c2e2557986006b20e8ba96b6e5dd9fa0e020081966e23f9caa32ebfd43255214a1501244510a28";
const ROTATE_WRAP_HEX: &str = "358072d6365880d1aeea329adf9121383851ed21a28e3b75e965d0d2cd166254404142434445464748494a4b4c4d4e4f5051525354555657e24cf6f8c56f6639667d1e224e638d7c49a3982605672ae50d1a1316c77bf54d34ab0cbd38f082e9c3499437492617cd7525";
const PAKE_MSG_A: &str = "41d7e252ddf92c8dddf4ee130cb21d25bfe785f86a5562b36b91327808bfc448a3";
const PAKE_MSG_B: &str = "42e7033029558ec8b3868e51155af4d3a8608867e6ed4db9dc179d870590108864";
const PAKE_KEY: &str = "def0f3f3aa4cbd08b45f1429cede877bc465d2881b91952861e5703552ce8cd2";
const CANONICAL: &str = "delu-sync-v1\nPUT\nhttps://sync.example\n/v1/vaults/v/blobs/b?x=1\n230d8358dc8e8890b4c58deeb62912ee2f20357ae92a5cc861b98e68fe31acb5\n1700000000000\nCQkJCQkJCQkJCQkJCQkJCQ\nxblA7T9lw5GWXegpX8XSXw";
const REQ_SIG: &str = "d77f09a4660605d1ac5525eb140f220fd6195d90ff4942daea5da0cc43ff3819fc7f06b3028c7f6c5352196e71b3c6b01a89a0865a33993555fc729ab4f0a005";
const REQ_PUB: &str = "ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7c";

#[test]
fn envelope_vector() {
    let (vault, blob) = (VaultId::from_bytes([1; 16]), BlobId::from_bytes([2; 16]));
    let mut rng = SequenceRandomSource::new(vec![9u8; 24]);
    let sealed = seal(
        &mut rng,
        &[7u8; 32],
        Kind::DataBlob,
        1,
        vault,
        blob,
        b"note text",
    )
    .unwrap();
    assert_eq!(sealed.len(), 16428);
    assert_eq!(hex_of(&sealed[..28]), ENVELOPE_HEADER);
    assert_eq!(content_hash(&sealed).to_string(), ENVELOPE_SHA256);
    let opened = open(&[7u8; 32], Kind::DataBlob, vault, blob, &sealed).unwrap();
    assert_eq!(opened.plaintext, b"note text");

    let mut rng = SequenceRandomSource::new(vec![9u8; 24]);
    let empty = seal(
        &mut rng,
        &[7u8; 32],
        Kind::SnapshotManifest,
        2,
        vault,
        blob,
        b"",
    )
    .unwrap();
    assert_eq!(content_hash(&empty).to_string(), ENVELOPE_EMPTY_SHA256);
}

fn hex_of(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        if let Some(&hi) = HEX.get(usize::from(b >> 4)) {
            out.push(char::from(hi));
        }
        if let Some(&lo) = HEX.get(usize::from(b & 0x0f)) {
            out.push(char::from(lo));
        }
    }
    out
}

#[test]
fn recovery_key_vectors() {
    assert_eq!(
        RecoveryKey::from_bytes([0; 16]).to_code(),
        "0000000000000000000000000088"
    );
    assert_eq!(
        RecoveryKey::from_bytes([0xff; 16]).to_code(),
        "7ZZZZZZZZZZZZZZZZZZZZZZZZZ7G"
    );
    assert_eq!(
        RecoveryKey::from_bytes([9; 16]).to_code(),
        "09144GJ289144GJ289144GJ28924"
    );
    assert_eq!(
        RecoveryKey::from_bytes([9; 16]).to_string(),
        "0914-4GJ2-8914-4GJ2-8914-4GJ2-8924"
    );
    assert_eq!(
        *RecoveryKey::parse("7ZZZ-ZZZZ-ZZZZ-ZZZZ-ZZZZ-ZZZZ-ZZ7G")
            .unwrap()
            .as_bytes(),
        [0xff; 16]
    );
}

#[test]
fn slot_vector_at_creation_params() {
    // One full-cost Argon2id run (64 MiB, 3 passes) per direction: this is the
    // creation-params vector, run rarely by design.
    let vault = VaultId::from_bytes([5; 16]);
    let recovery = RecoveryKey::from_bytes([9; 16]);
    let vk = VaultKey::from_bytes([3; 32]);
    let mut rng = SequenceRandomSource::new((0u8..=255).collect());
    let slot = seal_slot(&mut rng, vault, 1, &recovery, &vk).unwrap();
    assert_eq!(slot.len(), 104);
    assert_eq!(hex_of(&slot), SLOT_HEX);
    let (epoch, opened) = open_slot(vault, &recovery, &slot).unwrap();
    assert_eq!((epoch, opened), (1, vk));
}

#[test]
fn enrolment_vector() {
    let vk = VaultKey::from_bytes([3; 32]);
    let vault = VaultId::from_bytes([5; 16]);
    let (challenge, ed, x) = ([9u8; 32], [0xA1u8; 32], [0xB2u8; 32]);
    let public = enrol_public_bytes(&vk).unwrap();
    assert_eq!(hex_of(&public), ENROL_PUB);
    let signature = sign_enrolment(&vk, vault, &challenge, &ed, &x).unwrap();
    assert_eq!(hex_of(&signature), ENROL_SIG);
    assert_eq!(
        verify_enrolment(vault, &public, &challenge, &ed, &x, &signature),
        Ok(())
    );
}

fn pair_ctx() -> PairContext {
    PairContext {
        vault_id: VaultId::from_bytes([1; 16]),
        pairing_id: PairingId::from_bytes([2; 16]),
    }
}

#[test]
fn pairing_join_and_wrap_vectors() {
    let ctx = pair_ctx();
    let key = pair_key(&[11u8; 32], ctx).unwrap();
    assert_eq!(hex_of(&key[..]), PAIR_KEY);
    let joiner = JoinPayload {
        ed_public: [0xA1; 32],
        x25519_public: [0xB2; 32],
        ephemeral_public: [0xC3; 32],
        device_name: "Phone".into(),
    };
    let mut rng = SequenceRandomSource::new(vec![31u8; 24]);
    let sealed_join = seal_join(&mut rng, &key, ctx, &joiner).unwrap();
    assert_eq!(hex_of(&sealed_join), JOIN_HEX);
    assert_eq!(open_join(&key, ctx, &sealed_join), Ok(joiner.clone()));

    let mut rng = SequenceRandomSource::new((0u8..=255).collect());
    let approver = generate_signing_key(&mut rng).unwrap();
    assert_eq!(hex_of(&signing_public_bytes(&approver)), APPROVER_PUB);
    let payload = WrapPayload {
        vault_key: VaultKey::from_bytes([9; 32]),
        epoch: 4,
        head_manifest_id: BlobId::from_bytes([8; 16]),
    };
    // The recipient secret is 32 bytes of 0xB2 drawn from a fixed source, so
    // the test can reconstruct it exactly as the generator did.
    let mut rcpt_rng = SequenceRandomSource::new(vec![0xB2u8; 32]);
    let recipient = generate_wrap_secret(&mut rcpt_rng).unwrap();
    let mut rng = SequenceRandomSource::new((100u8..=255).cycle().take(128).collect::<Vec<u8>>());
    let sealed_wrap = seal_wrap(
        &mut rng,
        &key,
        ctx,
        &approver,
        &wrap_public_bytes(&recipient),
        &payload,
    )
    .unwrap();
    assert_eq!(hex_of(&sealed_wrap), WRAP_HEX);
    let fingerprint = device_fingerprint(&signing_public_bytes(&approver));
    assert_eq!(hex_of(&fingerprint), WRAP_FP);
    let opened = open_wrap(&recipient, &key, ctx, fingerprint, &sealed_wrap).unwrap();
    assert_eq!(opened.payload, payload);
    assert_eq!(hex_of(&opened.approver_public), APPROVER_PUB);

    let manual = manual_pair_key(
        &key,
        ctx,
        payload.head_manifest_id,
        &joiner.ed_public,
        &joiner.x25519_public,
        &signing_public_bytes(&approver),
        &[6u8; 32],
    )
    .unwrap();
    assert_eq!(hex_of(&manual[..]), MANUAL_KEY);
}

#[test]
fn keychain_and_rotation_wrap_vectors() {
    let vault = VaultId::from_bytes([4; 16]);
    let mut rng = SequenceRandomSource::new(vec![8u8; 24]);
    let link = seal_key_chain_link(
        &mut rng,
        &VaultKey::from_bytes([3; 32]),
        3,
        &VaultKey::from_bytes([2; 32]),
        vault,
    )
    .unwrap();
    assert_eq!(hex_of(link.as_bytes()), LINK_HEX);
    assert_eq!(
        open_vault_key_at_epoch(
            &VaultKey::from_bytes([3; 32]),
            3,
            std::slice::from_ref(&link),
            vault,
            2
        ),
        Ok(VaultKey::from_bytes([2; 32]))
    );

    let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(256).collect::<Vec<u8>>());
    let device_secret = generate_wrap_secret(&mut rng).unwrap();
    let wrapped = wrap_vault_key(
        &mut rng,
        &wrap_public_bytes(&device_secret),
        &VaultKey::from_bytes([6; 32]),
        5,
        vault,
    )
    .unwrap();
    assert_eq!(hex_of(&wrapped), ROTATE_WRAP_HEX);
    assert_eq!(
        unwrap_vault_key(&device_secret, vault, &wrapped).map(|(e, k)| (e, *k.as_bytes())),
        Ok((5, [6u8; 32]))
    );
}

#[test]
fn pake_vector() {
    let ctx = pair_ctx();
    let mut rng_a = SequenceRandomSource::new((0u8..=255).cycle().take(128).collect::<Vec<u8>>());
    let mut rng_b = SequenceRandomSource::new((0..128u8).map(|i| 255 - i).collect::<Vec<u8>>());
    let (state_a, msg_a) = Spake2Pake::start_initiator(&mut rng_a, b"12345678", ctx).unwrap();
    let (state_b, msg_b) = Spake2Pake::start_responder(&mut rng_b, b"12345678", ctx).unwrap();
    assert_eq!(hex_of(&msg_a), PAKE_MSG_A);
    assert_eq!(hex_of(&msg_b), PAKE_MSG_B);
    assert_eq!(
        hex_of(&Spake2Pake::finish_initiator(state_a, &msg_b).unwrap()[..]),
        PAKE_KEY
    );
    assert_eq!(
        hex_of(&Spake2Pake::finish_responder(state_b, &msg_a).unwrap()[..]),
        PAKE_KEY
    );
}

#[test]
fn request_signing_vector() {
    let mut rng = SequenceRandomSource::repeated(4);
    let key = generate_signing_key(&mut rng).unwrap();
    let public = signing_public_bytes(&key);
    assert_eq!(hex_of(&public), REQ_PUB);
    let fingerprint = device_fingerprint_text(&public);
    assert_eq!(fingerprint, "xblA7T9lw5GWXegpX8XSXw");
    assert_eq!(nonce_text(&[9u8; 16]), "CQkJCQkJCQkJCQkJCQkJCQ");
    let canonical = canonical_request(
        "PUT",
        "https://sync.example",
        "/v1/vaults/v/blobs/b?x=1",
        b"body",
        1_700_000_000_000,
        &[9u8; 16],
        &fingerprint,
    )
    .unwrap();
    assert_eq!(canonical, CANONICAL);
    let signature = sign_request(&key, &canonical);
    assert_eq!(hex_of(&signature), REQ_SIG);
    assert_eq!(verify_request(&public, &canonical, &signature), Ok(()));
}
