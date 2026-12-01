//! Paired H4 VRF controls for the Alice-only local-v2 devnet smoke test.
use quip_crypto_primitives::substrate::sr25519_fndsa512::Pair as H4;
use quip_protocol_runtime::Header;
use serde_json::{json, Value};
use sp_consensus_babe::{
    digests::{CompatibleDigestItem, PreDigest},
    make_vrf_transcript, Epoch,
};
use sp_core::{
    crypto::{VrfPublic, VrfSecret, VrfVersion, Wraps},
    Bytes, Pair,
};
use sp_runtime::{codec::DecodeAll, DigestItem};

fn primary_control(mut header: Header, epoch: Epoch) -> Option<Value> {
    let seal = header.digest.pop().unwrap().as_babe_seal().unwrap();
    let pre_hash = header.hash();
    let (item, digest) = header
        .digest
        .logs
        .iter_mut()
        .find_map(|item| {
            let digest = item.as_babe_pre_digest()?;
            Some((item, digest))
        })
        .expect("authored header contains a BABE pre-digest");
    let PreDigest::Primary(mut primary) = digest else {
        return None;
    };

    let alice = H4::from_string("//Alice", None).unwrap();
    let public = alice.public();
    assert_eq!(epoch.epoch_index, 0);
    assert_eq!(epoch.authorities, [(public.clone().into(), 1)]);
    assert_eq!(primary.authority_index, 0);
    assert!(
        *primary.slot >= *epoch.start_slot && *primary.slot - *epoch.start_slot < epoch.duration
    );
    assert!(H4::verify_v2(
        seal.as_inner_ref(),
        pre_hash.as_ref(),
        &public
    ));

    let slot = primary.slot;
    let transcript = make_vrf_transcript(&epoch.randomness, slot, epoch.epoch_index);
    assert_eq!(transcript.version(), VrfVersion::V2);
    let v1 = transcript.clone().with_version(VrfVersion::V1).into();
    let v2 = transcript.into();
    assert!(public.vrf_verify(&v2, &primary.vrf_signature));
    assert!(!public.vrf_verify(&v1, &primary.vrf_signature));

    // Use the same authority, slot and randomness. Keep the ordinary block seal v2.
    primary.vrf_signature = alice.vrf_sign(&v1);
    assert!(public.vrf_verify(&v1, &primary.vrf_signature));
    assert!(!public.vrf_verify(&v2, &primary.vrf_signature));
    *item = DigestItem::babe_pre_digest(PreDigest::Primary(primary));
    let hash = header.hash();
    let seal = alice.sign_v2(hash.as_ref()).unwrap();
    assert!(H4::verify_v2(&seal, hash.as_ref(), &public));
    header.digest.push(DigestItem::babe_seal(seal.into()));
    Some(
        json!({ "epoch": epoch.epoch_index, "slot": *slot, "hash": header.hash(), "header": header }),
    )
}

fn main() {
    let (header, epoch): (Header, Bytes) =
        serde_json::from_reader(std::io::stdin().lock()).unwrap();
    let epoch = Epoch::decode_all(&mut &epoch.0[..]).unwrap();
    println!(
        "{}",
        serde_json::to_string(&primary_control(header, epoch)).unwrap()
    );
}
