use super::*;
use crate::btc::coin_select::Utxo;
use crate::hd::{self, BtcAddressType};
use crate::mnemonic;
use bitcoin::consensus::encode::deserialize_hex;
use bitcoin::key::TapTweak;
use bitcoin::script::Instruction;
use bitcoin::secp256k1::Message;
use bitcoin::sighash::{EcdsaSighashType, Prevouts, SighashCache, TapSighashType};
use bitcoin::{OutPoint, Txid};
use std::str::FromStr;
use zeroize::Zeroizing;

const ABANDON: &str =
    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

fn seed() -> Zeroizing<[u8; 64]> {
    mnemonic::seed_from_phrase(ABANDON, "").unwrap()
}

fn funding_tx(script_pubkey: &[u8], value: u64) -> Transaction {
    Transaction {
        version: transaction::Version::TWO,
        lock_time: absolute::LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint {
                txid: Txid::from_str(&"99".repeat(32)).unwrap(),
                vout: 0,
            },
            script_sig: ScriptBuf::new(),
            sequence: Sequence::MAX,
            witness: Witness::new(),
        }],
        output: vec![TxOut {
            value: Amount::from_sat(value),
            script_pubkey: ScriptBuf::from_bytes(script_pubkey.to_vec()),
        }],
    }
}

fn build_and_extract(kind: BtcAddressType) -> (SignedSpend, Transaction, Vec<u8>) {
    let seed = seed();
    let network = Network::Bitcoin;
    let recv = hd::derive_btc_address(&seed, network, kind, false, 0).unwrap();
    let change = hd::derive_btc_address(&seed, network, kind, true, 0).unwrap();
    let recipient = hd::derive_btc_address(&seed, network, kind, false, 7).unwrap();

    let value = 100_000u64;
    let prev = funding_tx(&recv.script_pubkey, value);
    let txid = prev.compute_txid().to_string();
    let utxo = Utxo {
        txid: txid.clone(),
        vout: 0,
        value,
        confirmed: true,
        change: false,
    };
    let key_source = hd::btc_key_source(&seed, network, kind, false, 0).unwrap();
    let prev_tx = if kind == BtcAddressType::P2pkh {
        Some(prev.clone())
    } else {
        None
    };
    let inputs = vec![SpendInput {
        utxo: &utxo,
        derived: &recv,
        key_source,
        prev_tx,
    }];
    let amount = 40_000u64;
    let fee = 1_000u64;
    let change_value = value - amount - fee;
    let spend = UnsignedSpend {
        inputs,
        recipient_script: &recipient.script_pubkey,
        amount,
        change: Some((&change, change_value)),
    };

    let signed = build_signed_tx(network, &spend, &seed).unwrap();
    // Re-parse the raw hex to make sure it is a valid consensus encoding.
    let parsed: Transaction = deserialize_hex(&signed.raw_hex).unwrap();
    assert_eq!(parsed.compute_txid().to_string(), signed.txid);
    assert_eq!(signed.fee, fee);
    assert_eq!(parsed.output.len(), 2);
    assert_eq!(parsed.output[0].value.to_sat(), amount);
    assert_eq!(parsed.output[1].value.to_sat(), change_value);
    (signed, prev, recv.script_pubkey)
}

#[test]
fn signs_p2pkh_and_signature_verifies() {
    let (signed, prev, prev_spk) = build_and_extract(BtcAddressType::P2pkh);
    let tx = &signed.tx;
    assert!(tx.input[0].witness.is_empty());
    let mut instrs = tx.input[0].script_sig.instructions();
    let sig_bytes = match instrs.next().unwrap().unwrap() {
        Instruction::PushBytes(b) => b.as_bytes().to_vec(),
        _ => panic!("expected push bytes"),
    };
    let pk_bytes = match instrs.next().unwrap().unwrap() {
        Instruction::PushBytes(b) => b.as_bytes().to_vec(),
        _ => panic!("expected push bytes"),
    };
    let sig = bitcoin::ecdsa::Signature::from_slice(&sig_bytes).unwrap();
    assert_eq!(sig.sighash_type, EcdsaSighashType::All);
    let cache = SighashCache::new(tx);
    let hash = cache
        .legacy_signature_hash(
            0,
            &ScriptBuf::from_bytes(prev_spk),
            EcdsaSighashType::All.to_u32(),
        )
        .unwrap();
    let msg = Message::from(hash);
    let secp = Secp256k1::verification_only();
    let pk = SecpPublicKey::from_slice(&pk_bytes).unwrap();
    secp.verify_ecdsa(&msg, &sig.signature, &pk).unwrap();
    assert_eq!(prev.output[0].value.to_sat(), 100_000);
}

#[test]
fn signs_p2wpkh_and_signature_verifies() {
    let (signed, _prev, _spk) = build_and_extract(BtcAddressType::P2wpkh);
    let tx = &signed.tx;
    assert!(tx.input[0].script_sig.is_empty());
    assert_eq!(tx.input[0].witness.len(), 2);
    let sig_bytes = tx.input[0].witness.nth(0).unwrap();
    let pk_bytes = tx.input[0].witness.nth(1).unwrap();
    let sig = bitcoin::ecdsa::Signature::from_slice(sig_bytes).unwrap();
    assert_eq!(sig.sighash_type, EcdsaSighashType::All);
    let pk = SecpPublicKey::from_slice(pk_bytes).unwrap();
    let wpkh = bitcoin::CompressedPublicKey(pk);
    let spk = ScriptBuf::new_p2wpkh(&bitcoin::WPubkeyHash::from(&wpkh));
    let mut cache = SighashCache::new(tx);
    let hash = cache
        .p2wpkh_signature_hash(0, &spk, Amount::from_sat(100_000), EcdsaSighashType::All)
        .unwrap();
    let msg = Message::from(hash);
    let secp = Secp256k1::verification_only();
    secp.verify_ecdsa(&msg, &sig.signature, &pk).unwrap();
}

#[test]
fn signs_p2sh_p2wpkh_and_signature_verifies() {
    let (signed, _prev, _spk) = build_and_extract(BtcAddressType::P2shP2wpkh);
    let tx = &signed.tx;
    assert!(!tx.input[0].script_sig.is_empty());
    assert_eq!(tx.input[0].witness.len(), 2);
    // scriptSig must push exactly the 22-byte redeem script.
    let mut instrs = tx.input[0].script_sig.instructions();
    let redeem = match instrs.next().unwrap().unwrap() {
        Instruction::PushBytes(b) => b.as_bytes().to_vec(),
        _ => panic!("expected redeem push"),
    };
    assert_eq!(redeem.len(), 22);
    assert_eq!(redeem[0], 0x00);
    let sig_bytes = tx.input[0].witness.nth(0).unwrap();
    let pk_bytes = tx.input[0].witness.nth(1).unwrap();
    let sig = bitcoin::ecdsa::Signature::from_slice(sig_bytes).unwrap();
    let pk = SecpPublicKey::from_slice(pk_bytes).unwrap();
    let wpkh = bitcoin::CompressedPublicKey(pk);
    let script_code = ScriptBuf::new_p2wpkh(&bitcoin::WPubkeyHash::from(&wpkh));
    let mut cache = SighashCache::new(tx);
    let hash = cache
        .p2wpkh_signature_hash(
            0,
            &script_code,
            Amount::from_sat(100_000),
            EcdsaSighashType::All,
        )
        .unwrap();
    let msg = Message::from(hash);
    let secp = Secp256k1::verification_only();
    secp.verify_ecdsa(&msg, &sig.signature, &pk).unwrap();
}

#[test]
fn signs_p2tr_key_path_and_schnorr_verifies() {
    let (signed, _prev, _spk) = build_and_extract(BtcAddressType::P2tr);
    let tx = &signed.tx;
    assert!(tx.input[0].script_sig.is_empty());
    assert_eq!(tx.input[0].witness.len(), 1);
    let sig_bytes = tx.input[0].witness.nth(0).unwrap();
    assert_eq!(
        sig_bytes.len(),
        64,
        "default sighash Schnorr signature has no sighash byte"
    );
    let sig = bitcoin::taproot::Signature::from_slice(sig_bytes).unwrap();
    assert_eq!(sig.sighash_type, TapSighashType::Default);

    // Output key that owns the UTXO = internal key tweaked with empty merkle root.
    let seed = seed();
    let recv =
        hd::derive_btc_address(&seed, Network::Bitcoin, BtcAddressType::P2tr, false, 0).unwrap();
    let internal = XOnlyPublicKey::from_slice(&recv.internal_key.unwrap()).unwrap();
    let secp = Secp256k1::verification_only();
    let (tweaked, _parity) = internal.tap_tweak(&secp, None);
    let output_key = tweaked.to_x_only_public_key();
    let spk = ScriptBuf::new_p2tr_tweaked(tweaked);

    let prevouts = [TxOut {
        value: Amount::from_sat(100_000),
        script_pubkey: spk,
    }];
    let prevouts = Prevouts::All(&prevouts);
    let mut cache = SighashCache::new(tx);
    let hash = cache
        .taproot_signature_hash(0, &prevouts, None, None, TapSighashType::Default)
        .unwrap();
    let msg = Message::from(hash);
    secp.verify_schnorr(&sig.signature, &msg, &output_key)
        .unwrap();
}

#[test]
fn rejects_missing_prev_tx_for_p2pkh_and_duplicate_inputs() {
    let seed = seed();
    let network = Network::Bitcoin;
    let recv = hd::derive_btc_address(&seed, network, BtcAddressType::P2pkh, false, 0).unwrap();
    let recipient =
        hd::derive_btc_address(&seed, network, BtcAddressType::P2pkh, false, 7).unwrap();
    let prev = funding_tx(&recv.script_pubkey, 100_000);
    let utxo = Utxo {
        txid: prev.compute_txid().to_string(),
        vout: 0,
        value: 100_000,
        confirmed: true,
        change: false,
    };
    let key_source = hd::btc_key_source(&seed, network, BtcAddressType::P2pkh, false, 0).unwrap();
    let spend = UnsignedSpend {
        inputs: vec![SpendInput {
            utxo: &utxo,
            derived: &recv,
            key_source: key_source.clone(),
            prev_tx: None,
        }],
        recipient_script: &recipient.script_pubkey,
        amount: 50_000,
        change: None,
    };
    assert!(build_signed_tx(network, &spend, &seed).is_err());

    let spend = UnsignedSpend {
        inputs: vec![
            SpendInput {
                utxo: &utxo,
                derived: &recv,
                key_source: key_source.clone(),
                prev_tx: Some(prev.clone()),
            },
            SpendInput {
                utxo: &utxo,
                derived: &recv,
                key_source,
                prev_tx: Some(prev),
            },
        ],
        recipient_script: &recipient.script_pubkey,
        amount: 50_000,
        change: None,
    };
    assert!(build_signed_tx(network, &spend, &seed).is_err());
}

#[test]
fn spends_multiple_change_and_receive_utxos_of_same_type() {
    let seed = seed();
    let network = Network::Bitcoin;
    let kind = BtcAddressType::P2wpkh;
    let recv = hd::derive_btc_address(&seed, network, kind, false, 0).unwrap();
    let change = hd::derive_btc_address(&seed, network, kind, true, 0).unwrap();
    let recipient = hd::derive_btc_address(&seed, network, kind, false, 7).unwrap();
    let u1 = Utxo {
        txid: "11".repeat(32),
        vout: 0,
        value: 50_000,
        confirmed: true,
        change: false,
    };
    let u2 = Utxo {
        txid: "22".repeat(32),
        vout: 1,
        value: 60_000,
        confirmed: true,
        change: true,
    };
    let ks_recv = hd::btc_key_source(&seed, network, kind, false, 0).unwrap();
    let ks_change = hd::btc_key_source(&seed, network, kind, true, 0).unwrap();
    let spend = UnsignedSpend {
        inputs: vec![
            SpendInput {
                utxo: &u1,
                derived: &recv,
                key_source: ks_recv,
                prev_tx: None,
            },
            SpendInput {
                utxo: &u2,
                derived: &change,
                key_source: ks_change,
                prev_tx: None,
            },
        ],
        recipient_script: &recipient.script_pubkey,
        amount: 100_000,
        change: None,
    };
    let signed = build_signed_tx(network, &spend, &seed).unwrap();
    assert_eq!(signed.fee, 10_000);
    assert!(signed.tx.input.iter().all(|i| i.witness.len() == 2));
}
