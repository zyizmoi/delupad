//! Known-answer test vectors for `delu-crypt` (§7.3: "test vectors committed").
//!
//! Every format is pinned byte-for-byte here. The hex below was produced by
//! sealing with fixed keys and a fixed `SequenceRandomSource` stream, then
//! frozen: if a format changes, these tests must change with a spec revision
//! (§7), never silently. Reproduce by re-running the same fixed inputs.

use delu_crypt::{
    BlobId, CHANGE_TRAILER_LEN, HistoryRoot, JoinPayload, KeyRecord, Kind, ManualPake, PairContext,
    PairingId, Recipient, RecoveryKey, Spake2Pake, VaultId, VaultKey, WrapPayload,
    adopt_rotated_key, canonical_request, content_hash, device_fingerprint,
    device_fingerprint_text, enrol_public_bytes, generate_signing_key, generate_wrap_secret,
    manual_pair_key, nonce_text, open, open_join, open_slot, open_vault_key_at_epoch, open_wrap,
    pair_key, seal, seal_join, seal_key_chain_link, seal_key_record, seal_slot, seal_wrap,
    sign_change, sign_recover, sign_recovery_delete, sign_request, sign_wrap_key,
    signing_public_bytes, verify_change, verify_recover, verify_recovery_delete, verify_request,
    verify_wrap_key, verify_wrap_signature, wrap_public_bytes, wrap_vault_key,
};
use delu_ports::SequenceRandomSource;

const ENVELOPE_HEADER: &str = "01010001090909090909090909090909090909090909090909090909";
const ENVELOPE_SHA256: &str = "8da76240d823d8f31d51ba2277c1855b8a14b3cd7fc5ca45c7710cd94394fc41";
const ENVELOPE_EMPTY_SHA256: &str =
    "09e91451da072381bccb1e37f66bb61682e5b1a003fe7e6bcfb1b777d9932ab8";
const SLOT_HEX: &str = "0100010000000000030000000110000102030405060708090a0b0c0d0e0f0001101112131415161718191a1b1c1d1e1f2021222324252627cc471c506059543bd0eff92762b48207e799be3c2cd685ddb7473dff812e48d1adb0901b8eb1aaadcc594a0fb1e4597e";
const ENROL_PUB: &str = "9efc516a3ea27c8bf1a9f6e1ccd6b6590cc68f299e702917588feff002baa86d";
const RECOVER_SIG: &str = "3946b10589436a1ef781a95ec085ff2117c3b45f648ecc577f4f5b769bb485eebd60cd9c92421cccf9e9a683eec48952d24b2324c8c9a714662b46adba41c705";
const RECOVERY_DELETE_SIG: &str = "242e8f27ca528cb931e4e19b10c166ee8bd75df91ee2f8a36b0cf9f902cb3fc8d1170b7fde24618ea781321baf518eeea5ff4f5c779af050b90e75c0dc060f03";
const PAIR_KEY: &str = "4b4515942208e5ceb833be52bd44a6ed7fee94bed02df2dbbb4cddc5cc3ddb72";
const JOIN_HEX: &str = "1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f157948af3209f5fe5fce022c2dab8487bc42eaef26e821114219c01610f0049d37767f64f7b6fb267e82ca7898d5abb91de45a06bfa5bf32a6f8ccfa55f8959c81a0bfc0e54652d6b2c6fe796281949b4227bc6d6bb1b92cd76d500d1c3398b6e00ff81007fce85cca3e45251b071e46d18b2b0da125e894b36e305c901a2efb04a3415648cf848ca6ec5cca36adf1faf618397afa7db2cd7908beeb0280b643f74f6d0f3f585ee52fc80b3ea20ba6a84bb6a2848bdf09ff";
const APPROVER_PUB: &str = "03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8";
/// A version 1 wrap: the bytes this vector pinned before the recovery public
/// key joined the payload. It is refused by its version.
const WRAP_V1_HEX: &str = "0103a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b87d9c24316539825c1896e57f28197746793ce60cbee3ad47da9d07b85fa55e2aa1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1db48257e1237976a74ad8cfedca00213408fe89ac6251f1b930245f242b5c31abfda3768f927db529fe9f0f6ee4ba469e432c93bb6fbb8ed5d04e87ed0a45d7b8485868788898a8b8c8d8e8f909192939495969798999a9b471661ec839b246fba5ac00ef64c69bb6b165e93d2bfbf746d5a16c57bbec7a5ad2f3f6119bcddc46a4dce9f10d7fb1fa3f1268d39fe56a71bc6e40ceca723b5a57c2b7f88dc4601a22a419480009bab3a087a203d36ce4c0b8245eee338218f24106fd1d9e3d19ebe39f724518037dd1ba3839ba07f7ee751c849259e9897df857f89fb9135b0a247d0003373c64c7504ffb2a7e70c917f60c4b12c1656a4823d09";
const WRAP_HEX: &str = "0203a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b87d9c24316539825c1896e57f28197746793ce60cbee3ad47da9d07b85fa55e2aa1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1db48257e1237976a74ad8cfedca00213408fe89ac6251f1b930245f242b5c31abfda3768f927db529fe9f0f6ee4ba469e432c93bb6fbb8ed5d04e87ed0a45d7b8485868788898a8b8c8d8e8f909192939495969798999a9b471661ec839b246fba5ac00ef64c69bb6b165e93d2bfbf746d5a16c57bbec7a5ad2f3f6119bcddc46a4dce9f10d7fb1fa3f181ca02dff3c06ca510f05a9659dc9b5e1d73d1b10e252b5ece49789dfba56a264e21f66398538676c7f1a0ed80b6cd9da2c33452da68102c5070efdc216d87f86579c5a496d3bedcc08d122eb414b052925f5f19ce8cfdfcc26a3ca9ddf4e4bb338b6462a243530e449d4dcfb9e8af0bacf4d4e39000a496bcff2991874e1cb106a0508614cdfab7e5dfd45202f49c02";
const WRAP_FP: &str = "56475aa75463474c0285df5dbf2bcab7";
const MANUAL_KEY: &str = "2a20cbb61c2a7da0e6e0d58a59eeb03d6d92cd59ad52bc5f5ef7f56e68f9c6c0";
const LINK_HEX: &str = "01000308080808080808080808080808080808080808080808080860ba3260742a0c0ff2c2e2557986006b20e8ba96b6e5dd9fa0e020081966e23fc34db03d2ed22fc7d9d2738a8edc0b0e";
const ROTATE_WRAP_HEX: &str = "01e72c28fe718e3a30afc47438da779d508d2dad5a265fafeb4f377e1d57fb098c358072d6365880d1aeea329adf9121383851ed21a28e3b75e965d0d2cd166254404142434445464748494a4b4c4d4e4f5051525354555657e24cf6f8c56f6639667d1e224e638d7c49a3982605672ae50d1a1316c77bf54d34ab0cbd38f082e9c3499437492617cd7525685abe91dc80abb231fde8289e5e21aeae3985da8d7b2dd5cf563f6f1bc2914fe74ecb1a257be67e7663dde8a1f1bd0736ef95728989e5d337ad1523e7c71f06";
const PAKE_MSG_A: &str = "41d7e252ddf92c8dddf4ee130cb21d25bfe785f86a5562b36b91327808bfc448a3";
const PAKE_MSG_B: &str = "42e7033029558ec8b3868e51155af4d3a8608867e6ed4db9dc179d870590108864";
const PAKE_KEY: &str = "def0f3f3aa4cbd08b45f1429cede877bc465d2881b91952861e5703552ce8cd2";
const CANONICAL: &str = "delu-sync-v1\nPUT\nhttps://sync.example\n/v1/vaults/v/blobs/b?x=1\n230d8358dc8e8890b4c58deeb62912ee2f20357ae92a5cc861b98e68fe31acb5\n1700000000000\nCQkJCQkJCQkJCQkJCQkJCQ\nxblA7T9lw5GWXegpX8XSXw";
const REQ_SIG: &str = "d77f09a4660605d1ac5525eb140f220fd6195d90ff4942daea5da0cc43ff3819fc7f06b3028c7f6c5352196e71b3c6b01a89a0865a33993555fc729ab4f0a005";
const REQ_PUB: &str = "ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7c";

/// A list of changes padded to 1 KiB. The vector of the 16 KiB one, which is still read, is in
/// `envelope.rs` (`a_change_list_padded_to_16_kib_still_opens_and_verifies`), where it can be written.
const CHANGE_HASH: &str = "1a22e55c7a75d082fa121600afa05ab8a0d821a63efdebd66f55179a7bb6db56";
const CHANGE_TRAILER: &str = "ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7c511a97c7f5490ba88fff6401812c60d66deefb0e1c44565377ec70235d5e80def3f9c4f6a2cf69625b4ef9d88b50d26d17fcc509e56c4ad615298b0d3e3fbb02";
const WRAP_KEY_SIGNATURE: &str = "a2dcdd86f3a122474697afe0fb968240a73c9d889fc65e9bb28d88c84ca2162af4c880e07fdc9b73159b5181cfc5260933bf281e5571a466b7ecde4f1308f507";
const RECORD_SHA256: &str = "1ba5dcd709c502d9bd432620ca2fb7fc8896b46ef7edd78cf03cd9d153876a72";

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
    assert_eq!(opened.plaintext.as_slice(), b"note text");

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
    let (epoch, opened, _wrapping) = open_slot(vault, &recovery, &slot).unwrap();
    assert_eq!((epoch, opened), (1, vk));
}

#[test]
fn recovery_vectors() {
    // Enrolment authority derives from the recovery key (review slice2 I1),
    // never from the vault key: salt 0..16, cheap Argon2 params for the vector.
    let cheap = delu_crypt::SlotParams {
        memory_kib: 16 * 1024,
        iterations: 1,
        lanes: 1,
    };
    let recovery = RecoveryKey::from_bytes([9; 16]);
    let salt: Vec<u8> = (0u8..16).collect();
    let wrapping = delu_crypt::recovery_wrapping_key(&recovery, &salt, cheap).unwrap();
    let vault = VaultId::from_bytes([5; 16]);
    let (challenge, ed, x) = ([9u8; 32], [0xA1u8; 32], [0xB2u8; 32]);
    let public = enrol_public_bytes(&wrapping, vault).unwrap();
    assert_eq!(hex_of(&public), ENROL_PUB);
    let keep = [[0xC1u8; 16]];
    let signature = sign_recover(&wrapping, vault, &challenge, &ed, &x, &keep).unwrap();
    assert_eq!(hex_of(&signature), RECOVER_SIG);
    assert_eq!(
        verify_recover(vault, &public, &challenge, &ed, &x, &keep, &signature),
        Ok(())
    );
    let delete = sign_recovery_delete(&wrapping, vault, &challenge).unwrap();
    assert_eq!(hex_of(&delete), RECOVERY_DELETE_SIG);
    assert_eq!(
        verify_recovery_delete(vault, &public, &challenge, &delete),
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
        wrap_signature: [0xD4; 64],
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
        recovery_public: [7; 32],
    };
    // The recipient secrets are fixed-source draws (0xB2 static, 0xC3 ephemeral),
    // so the test reconstructs them exactly as the generator did.
    let mut rcpt_rng = SequenceRandomSource::new(vec![0xB2u8; 32]);
    let recipient = generate_wrap_secret(&mut rcpt_rng).unwrap();
    let mut eph_rng = SequenceRandomSource::new(vec![0xC3u8; 32]);
    let recipient_eph = generate_wrap_secret(&mut eph_rng).unwrap();
    let wrap_joiner = JoinPayload {
        ed_public: [0xA1; 32],
        x25519_public: wrap_public_bytes(&recipient),
        wrap_signature: [0xD4; 64],
        ephemeral_public: wrap_public_bytes(&recipient_eph),
        device_name: "Phone".into(),
    };
    let mut rng = SequenceRandomSource::new((100u8..=255).cycle().take(128).collect::<Vec<u8>>());
    let sealed_wrap = seal_wrap(&mut rng, &key, ctx, &approver, &wrap_joiner, &payload).unwrap();
    assert_eq!(hex_of(&sealed_wrap), WRAP_HEX);
    let fingerprint = device_fingerprint(&signing_public_bytes(&approver));
    assert_eq!(hex_of(&fingerprint), WRAP_FP);
    let opened = open_wrap(
        &recipient,
        &recipient_eph,
        &joiner.ed_public,
        &key,
        ctx,
        fingerprint,
        &sealed_wrap,
    )
    .unwrap();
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
    let mut rotator_rng = SequenceRandomSource::new(vec![0xD0u8; 32]);
    let rotator = generate_signing_key(&mut rotator_rng).unwrap();
    let wrapped = wrap_vault_key(
        &mut rng,
        &rotator,
        &wrap_public_bytes(&device_secret),
        &VaultKey::from_bytes([6; 32]),
        5,
        vault,
    )
    .unwrap();
    assert_eq!(hex_of(&wrapped), ROTATE_WRAP_HEX);
    let mut link_rng = SequenceRandomSource::new(vec![8u8; 24]);
    let link5 = seal_key_chain_link(
        &mut link_rng,
        &VaultKey::from_bytes([6; 32]),
        5,
        &VaultKey::from_bytes([5; 32]),
        vault,
    )
    .unwrap();
    assert_eq!(
        adopt_rotated_key(
            &device_secret,
            vault,
            5,
            &[signing_public_bytes(&rotator)],
            &VaultKey::from_bytes([5; 32]),
            &link5,
            &wrapped,
        ),
        Ok(VaultKey::from_bytes([6; 32]))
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
fn manual_hello_vector() {
    // Layout pinned against the PAKE responder message above: version ||
    // approver_ed || approver_x || head || pake_len BE || pake_msg_b.
    let hello = delu_crypt::ApproverHello {
        approver_ed_public: [3u8; 32],
        approver_x25519_public: [6u8; 32],
        head_manifest_id: BlobId::from_bytes([8; 16]),
        pake_message: (0..PAKE_MSG_B.len() / 2)
            .map(|i| u8::from_str_radix(&PAKE_MSG_B[2 * i..2 * i + 2], 16).unwrap())
            .collect(),
    };
    let expected = format!(
        "01{}{}{}{}{}",
        "03".repeat(32),
        "06".repeat(32),
        "08".repeat(16),
        "0021",
        PAKE_MSG_B
    );
    assert_eq!(hex_of(&hello.encode()), expected);
    assert_eq!(
        delu_crypt::ApproverHello::decode(&hello.encode()),
        Ok(hello.clone())
    );
    let mut tampered = hello.encode();
    tampered[0] = 9;
    assert!(matches!(
        delu_crypt::ApproverHello::decode(&tampered),
        Err(delu_crypt::Error::UnknownVersion(9))
    ));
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

#[test]
fn signed_change_vector() {
    let (vault, blob) = (VaultId::from_bytes([1; 16]), BlobId::from_bytes([2; 16]));
    let device = generate_signing_key(&mut SequenceRandomSource::repeated(4)).unwrap();
    let mut rng = SequenceRandomSource::new(vec![9u8; 24]);
    let envelope = seal(&mut rng, &[7u8; 32], Kind::Manifest, 1, vault, blob, b"{}").unwrap();
    assert_eq!(envelope.len(), 28 + 1024 + 16);
    let (stored, hash) = sign_change(&device, vault, blob, envelope.clone()).unwrap();
    assert_eq!(stored.len(), envelope.len() + CHANGE_TRAILER_LEN);
    assert_eq!(hex_of(&hash), CHANGE_HASH);
    assert_eq!(hex_of(&stored[envelope.len()..]), CHANGE_TRAILER);
    assert_eq!(
        verify_change(&stored, vault, blob).unwrap().signer,
        signing_public_bytes(&device)
    );
}

/// With the identity point as a key, `R` the identity and `s` zero satisfy the
/// plain Ed25519 equation for every message. The strict check refuses keys of
/// small order, so one trailer cannot sign everything.
#[test]
fn a_key_of_small_order_signs_nothing() {
    let (vault, blob) = (VaultId::from_bytes([1; 16]), BlobId::from_bytes([2; 16]));
    let mut rng = SequenceRandomSource::new(vec![9u8; 24]);
    let mut stored = seal(&mut rng, &[7u8; 32], Kind::Manifest, 1, vault, blob, b"{}").unwrap();
    let mut identity = [0u8; 32];
    identity[0] = 1;
    stored.extend_from_slice(&identity); // the signer
    stored.extend_from_slice(&identity); // R
    stored.extend_from_slice(&[0; 32]); // s
    assert_eq!(
        verify_change(&stored, vault, blob),
        Err(delu_crypt::Error::BadSignature)
    );
}

#[test]
fn wrap_key_signature_vector() {
    let device = generate_signing_key(&mut SequenceRandomSource::repeated(4)).unwrap();
    let signature = sign_wrap_key(&device, &[3; 32]);
    assert_eq!(hex_of(&signature), WRAP_KEY_SIGNATURE);
    verify_wrap_key(&signing_public_bytes(&device), &[3; 32], &signature).unwrap();
}

#[test]
fn key_record_vector() {
    let vault = VaultId::from_bytes([4; 16]);
    let signer = generate_signing_key(&mut SequenceRandomSource::repeated(4)).unwrap();
    let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(1024).collect::<Vec<u8>>());
    let stays = generate_wrap_secret(&mut rng).unwrap();
    let recovery = generate_wrap_secret(&mut rng).unwrap();
    let record = seal_key_record(
        &mut rng,
        vault,
        &signer,
        &VaultKey::from_bytes([1; 32]),
        &VaultKey::from_bytes([2; 32]),
        2,
        [6; 32],
        &wrap_public_bytes(&recovery),
        HistoryRoot {
            blob_id: BlobId::from_bytes([11; 16]),
            hash: [12; 32],
        },
        &[Recipient {
            fingerprint: [7; 16],
            x25519_public: wrap_public_bytes(&stays),
        }],
        &[[8; 16]],
    )
    .unwrap();
    // Version 2, epoch 2, the signer, then the record before.
    assert_eq!(hex_of(&record[..3]), "020002");
    assert_eq!(&record[35..67], &[6; 32]);
    assert_eq!(content_hash(&record).to_string(), RECORD_SHA256);
    let parsed = KeyRecord::parse(&record).unwrap();
    assert!(parsed.signed_by(vault, &[signing_public_bytes(&signer)]));
    assert!(parsed.confirmed_by(vault, &VaultKey::from_bytes([2; 32])));
    assert_eq!(parsed.previous(), &[6; 32]);
    assert_eq!(parsed.root().hash, [12; 32]);
}

#[test]
fn a_version_1_wrap_is_refused_by_its_version() {
    let ctx = pair_ctx();
    let key = pair_key(&[11u8; 32], ctx).unwrap();
    let old: Vec<u8> = (0..WRAP_V1_HEX.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&WRAP_V1_HEX[i..i + 2], 16).unwrap())
        .collect();
    let mut rcpt_rng = SequenceRandomSource::new(vec![0xB2u8; 32]);
    let recipient = generate_wrap_secret(&mut rcpt_rng).unwrap();
    let mut eph_rng = SequenceRandomSource::new(vec![0xC3u8; 32]);
    let recipient_eph = generate_wrap_secret(&mut eph_rng).unwrap();
    let mut fingerprint = [0u8; 16];
    for (i, byte) in fingerprint.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&WRAP_FP[2 * i..2 * i + 2], 16).unwrap();
    }
    assert_eq!(
        open_wrap(
            &recipient,
            &recipient_eph,
            &[0xA1; 32],
            &key,
            ctx,
            fingerprint,
            &old,
        )
        .map(|opened| opened.payload),
        Err(delu_crypt::Error::UnknownVersion(1))
    );
    let mut approver_public = [0u8; 32];
    approver_public.copy_from_slice(&old[1..33]);
    assert_eq!(
        verify_wrap_signature(&approver_public, ctx, &old).map(|_| ()),
        Err(delu_crypt::Error::UnknownVersion(1))
    );
}
