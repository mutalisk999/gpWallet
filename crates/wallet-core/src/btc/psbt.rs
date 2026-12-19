use std::collections::BTreeMap;

use bitcoin::bip32::KeySource;
use bitcoin::psbt::Psbt;
use bitcoin::script::{Builder, PushBytesBuf};
use bitcoin::secp256k1::{PublicKey as SecpPublicKey, Secp256k1, XOnlyPublicKey};
use bitcoin::{
    absolute, transaction, Amount, Network, PrivateKey, PublicKey, ScriptBuf, Sequence,
    Transaction, TxIn, TxOut, Witness,
};

use crate::btc::coin_select::Utxo;
use crate::error::{Result, WalletError};
use crate::hd::{self, BtcAddressType, DerivedBtcAddress};
use crate::i18n::{t, tf};

/// One input to be signed.
pub struct SpendInput<'a> {
    pub utxo: &'a Utxo,
    /// Public derivation data of the address that owns this UTXO.
    pub derived: &'a DerivedBtcAddress,
    /// BIP32 origin (fingerprint + path) used in PSBT metadata.
    pub key_source: KeySource,
    /// Full previous transaction; required for legacy P2PKH inputs.
    pub prev_tx: Option<Transaction>,
}

pub struct UnsignedSpend<'a> {
    pub inputs: Vec<SpendInput<'a>>,
    /// scriptPubKey of the recipient.
    pub recipient_script: &'a [u8],
    pub amount: u64,
    /// Change output (script data + value). `None` when change is dropped.
    pub change: Option<(&'a DerivedBtcAddress, u64)>,
}

pub struct SignedSpend {
    pub tx: Transaction,
    pub raw_hex: String,
    pub txid: String,
    pub fee: u64,
    pub vsize: u64,
}

impl SignedSpend {
    pub fn weight(&self) -> u64 {
        self.tx.weight().to_wu()
    }
}

/// Build, sign and finalize a BTC transaction spending `spend.inputs`.
pub fn build_signed_tx(
    network: Network,
    spend: &UnsignedSpend<'_>,
    seed: &[u8; 64],
) -> Result<SignedSpend> {
    if spend.inputs.is_empty() {
        return Err(WalletError::InvalidData(t("没有可花费的 UTXO").into()));
    }
    if spend.amount == 0 {
        return Err(WalletError::InvalidAmount(t("金额必须大于 0").into()));
    }
    let kind = spend.inputs[0].derived.kind;
    for input in &spend.inputs {
        if input.derived.kind != kind {
            return Err(WalletError::InvalidData(
                t("选中的 UTXO 地址类型不一致").into(),
            ));
        }
    }

    // --- outputs -----------------------------------------------------------
    let mut outputs = Vec::with_capacity(2);
    outputs.push(TxOut {
        value: Amount::from_sat(spend.amount),
        script_pubkey: ScriptBuf::from_bytes(spend.recipient_script.to_vec()),
    });
    if let Some((change_derived, value)) = spend.change {
        if value > 0 {
            outputs.push(TxOut {
                value: Amount::from_sat(value),
                script_pubkey: ScriptBuf::from_bytes(change_derived.script_pubkey.clone()),
            });
        }
    }

    // --- inputs ------------------------------------------------------------
    let mut tx_inputs = Vec::with_capacity(spend.inputs.len());
    let mut seen = std::collections::HashSet::new();
    for input in &spend.inputs {
        let outpoint = input.utxo.outpoint()?;
        if !seen.insert(outpoint) {
            return Err(WalletError::InvalidData(t("选中的 UTXO 存在重复").into()));
        }
        tx_inputs.push(TxIn {
            previous_output: outpoint,
            script_sig: ScriptBuf::new(),
            sequence: Sequence::ENABLE_RBF_NO_LOCKTIME,
            witness: Witness::new(),
        });
    }

    let tx = Transaction {
        version: transaction::Version::TWO,
        lock_time: absolute::LockTime::ZERO,
        input: tx_inputs,
        output: outputs,
    };

    let mut psbt = Psbt::from_unsigned_tx(tx)
        .map_err(|e| WalletError::InvalidData(tf("构建 PSBT 失败：{}", &[&e.to_string()])))?;

    for (i, input) in spend.inputs.iter().enumerate() {
        let psbt_in = &mut psbt.inputs[i];
        let spk = ScriptBuf::from_bytes(input.derived.script_pubkey.clone());
        psbt_in.witness_utxo = Some(TxOut {
            value: Amount::from_sat(input.utxo.value),
            script_pubkey: spk,
        });

        match kind {
            BtcAddressType::P2pkh => {
                let prev = input
                    .prev_tx
                    .clone()
                    .ok_or_else(|| WalletError::InvalidData(t("P2PKH 输入缺少前序交易").into()))?;
                if prev.compute_txid().to_string() != input.utxo.txid {
                    return Err(WalletError::InvalidData(t("前序交易与 UTXO 不匹配").into()));
                }
                psbt_in.non_witness_utxo = Some(prev);
                let pk = SecpPublicKey::from_slice(&input.derived.pubkey)
                    .map_err(|_| WalletError::Crypto)?;
                psbt_in
                    .bip32_derivation
                    .insert(pk, input.key_source.clone());
            }
            BtcAddressType::P2shP2wpkh => {
                let redeem = input.derived.redeem_script.clone().ok_or_else(|| {
                    WalletError::InvalidData(t("P2SH-P2WPKH 缺少 redeem script").into())
                })?;
                psbt_in.redeem_script = Some(ScriptBuf::from_bytes(redeem));
                let pk = SecpPublicKey::from_slice(&input.derived.pubkey)
                    .map_err(|_| WalletError::Crypto)?;
                psbt_in
                    .bip32_derivation
                    .insert(pk, input.key_source.clone());
            }
            BtcAddressType::P2wpkh => {
                let pk = SecpPublicKey::from_slice(&input.derived.pubkey)
                    .map_err(|_| WalletError::Crypto)?;
                psbt_in
                    .bip32_derivation
                    .insert(pk, input.key_source.clone());
            }
            BtcAddressType::P2tr => {
                let internal_bytes = input.derived.internal_key.ok_or(WalletError::Crypto)?;
                let xonly =
                    XOnlyPublicKey::from_slice(&internal_bytes).map_err(|_| WalletError::Crypto)?;
                psbt_in.tap_internal_key = Some(xonly);
                psbt_in
                    .tap_key_origins
                    .insert(xonly, (Vec::new(), input.key_source.clone()));
            }
        }
    }

    // --- sign --------------------------------------------------------------
    let secp = Secp256k1::new();
    if kind == BtcAddressType::P2tr {
        let mut keys: BTreeMap<XOnlyPublicKey, PrivateKey> = BTreeMap::new();
        for input in &spend.inputs {
            let secret = hd::derive_secret_for_path(seed, network, &input.key_source.1)?;
            let sk = hd::secret_key_from_bytes(&secret)?;
            let xonly =
                XOnlyPublicKey::from_slice(&input.derived.internal_key.ok_or(WalletError::Crypto)?)
                    .map_err(|_| WalletError::Crypto)?;
            keys.insert(xonly, PrivateKey::new(sk, network));
        }
        psbt.sign(&keys, &secp).map_err(|(_, errors)| {
            WalletError::other(tf("签名失败（{} 个输入）", &[&errors.len().to_string()]))
        })?;
    } else {
        let mut keys: BTreeMap<PublicKey, PrivateKey> = BTreeMap::new();
        for input in &spend.inputs {
            let secret = hd::derive_secret_for_path(seed, network, &input.key_source.1)?;
            let sk = hd::secret_key_from_bytes(&secret)?;
            let pk = PublicKey::new(SecpPublicKey::from_secret_key(&secp, &sk));
            keys.insert(pk, PrivateKey::new(sk, network));
        }
        psbt.sign(&keys, &secp).map_err(|(_, errors)| {
            WalletError::other(tf("签名失败（{} 个输入）", &[&errors.len().to_string()]))
        })?;
    }

    // --- finalize (rust-bitcoin 0.32 does not ship a PSBT finalizer) --------
    for i in 0..spend.inputs.len() {
        let psbt_in = &mut psbt.inputs[i];
        match kind {
            BtcAddressType::P2pkh => {
                if psbt_in.partial_sigs.len() != 1 {
                    return Err(WalletError::other(t("P2PKH 输入缺少唯一签名").to_string()));
                }
                let (pk, sig) = psbt_in
                    .partial_sigs
                    .iter()
                    .next()
                    .map(|(k, v)| (*k, *v))
                    .ok_or_else(|| WalletError::other(t("P2TR 输入缺少签名").to_string()))?;
                let script_sig = Builder::new()
                    .push_slice(push_bytes(sig.to_vec())?)
                    .push_slice(push_bytes(pk.to_bytes())?)
                    .into_script();
                psbt_in.final_script_sig = Some(script_sig);
            }
            BtcAddressType::P2shP2wpkh | BtcAddressType::P2wpkh => {
                if psbt_in.partial_sigs.len() != 1 {
                    return Err(WalletError::other(t("SegWit 输入缺少唯一签名").to_string()));
                }
                let (pk, sig) = psbt_in
                    .partial_sigs
                    .iter()
                    .next()
                    .map(|(k, v)| (*k, *v))
                    .ok_or_else(|| WalletError::other(t("SegWit 输入缺少签名").to_string()))?;
                let mut witness = Witness::new();
                witness.push(sig.to_vec());
                witness.push(pk.to_bytes());
                psbt_in.final_script_witness = Some(witness);
                if kind == BtcAddressType::P2shP2wpkh {
                    let redeem = psbt_in
                        .redeem_script
                        .clone()
                        .ok_or_else(|| WalletError::other(t("缺少 redeem script").to_string()))?;
                    psbt_in.final_script_sig = Some(
                        Builder::new()
                            .push_slice(push_bytes(redeem.as_bytes())?)
                            .into_script(),
                    );
                }
            }
            BtcAddressType::P2tr => {
                let sig = psbt_in
                    .tap_key_sig
                    .ok_or_else(|| WalletError::other(t("Taproot 输入缺少签名").to_string()))?;
                let mut witness = Witness::new();
                witness.push(sig.to_vec());
                psbt_in.final_script_witness = Some(witness);
            }
        }
    }

    let total_in: u64 = spend.inputs.iter().map(|i| i.utxo.value).sum();
    let total_out: u64 = psbt
        .unsigned_tx
        .output
        .iter()
        .map(|o| o.value.to_sat())
        .sum();
    if total_in <= total_out {
        return Err(WalletError::InvalidAmount(
            t("输入金额不足以支付输出与手续费").into(),
        ));
    }
    let expected_fee = total_in - total_out;

    let tx = psbt
        .extract_tx()
        .map_err(|e| WalletError::other(tf("提取已签名交易失败：{}", &[&e.to_string()])))?;

    if tx
        .input
        .iter()
        .any(|i| i.witness.is_empty() && i.script_sig.is_empty())
    {
        return Err(WalletError::other(t("签名结果缺少输入签名")));
    }

    let txid = tx.compute_txid().to_string();
    let raw_hex = bitcoin::consensus::encode::serialize_hex(&tx);
    let vsize = tx.vsize() as u64;
    let fee = expected_fee;

    Ok(SignedSpend {
        tx,
        raw_hex,
        txid,
        fee,
        vsize,
    })
}

fn push_bytes(data: impl AsRef<[u8]>) -> Result<PushBytesBuf> {
    PushBytesBuf::try_from(data.as_ref().to_vec()).map_err(|_| WalletError::Crypto)
}

#[cfg(test)]
#[path = "psbt_tests.rs"]
mod tests;
