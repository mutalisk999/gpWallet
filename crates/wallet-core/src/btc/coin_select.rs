use bitcoin::{OutPoint, Txid};

use crate::error::{Result, WalletError};
use crate::hd::BtcAddressType;
use crate::i18n::{t, tf};

/// A spendable BTC UTXO.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Utxo {
    pub txid: String,
    pub vout: u32,
    pub value: u64,
    pub confirmed: bool,
    /// True when this UTXO belongs to the legacy change address (branch 1) rather than the receive address.
    pub change: bool,
}

impl Utxo {
    pub fn outpoint(&self) -> Result<OutPoint> {
        let txid: Txid = self
            .txid
            .parse()
            .map_err(|_| WalletError::InvalidData(t("UTXO 交易 ID 无效").into()))?;
        Ok(OutPoint {
            txid,
            vout: self.vout,
        })
    }
}

/// Safety margin applied to estimated vsize when computing fees.
pub const FEE_VSIZE_MARGIN_PERCENT: u64 = 10;

fn varint_len(n: u64) -> u64 {
    if n < 0xfd {
        1
    } else if n <= 0xffff {
        3
    } else if n <= 0xffff_ffff {
        5
    } else {
        9
    }
}

fn input_sizes(kind: BtcAddressType) -> (u64, u64, bool) {
    // (script_sig_len, witness_len, is_segwit)
    match kind {
        // scriptSig: push(72-byte sig) + push(33-byte pubkey)
        BtcAddressType::P2pkh => (107, 0, false),
        // scriptSig: push(22-byte redeem script); witness: count, sig, pubkey
        BtcAddressType::P2shP2wpkh => (23, 108, true),
        // witness: count, sig, pubkey
        BtcAddressType::P2wpkh => (0, 108, true),
        // witness: count, 64-byte Schnorr signature (default sighash)
        BtcAddressType::P2tr => (0, 66, true),
    }
}

/// Estimate the virtual size of a transaction with `n_inputs` inputs of `kind`
/// and outputs described by their scriptPubKey bytes.
pub fn estimate_vsize(kind: BtcAddressType, n_inputs: usize, output_scripts: &[&[u8]]) -> u64 {
    let (script_sig_len, witness_len, segwit) = input_sizes(kind);
    let n_in = n_inputs as u64;
    let n_out = output_scripts.len() as u64;

    let mut base = 4 + 4 + varint_len(n_in) + varint_len(n_out);
    for _ in 0..n_inputs {
        base += 32 + 4 + 4 + varint_len(script_sig_len) + script_sig_len;
    }
    for script in output_scripts {
        let len = script.len() as u64;
        base += 8 + varint_len(len) + len;
    }

    let mut witness = 0u64;
    if segwit && n_inputs > 0 {
        // segwit marker + flag
        witness += 2 + n_in * witness_len;
    }
    let weight = base * 4 + witness;
    weight.div_ceil(4)
}

/// vsize plus the safety margin used for fee computation.
pub fn padded_vsize(vsize: u64) -> u64 {
    vsize + (vsize * FEE_VSIZE_MARGIN_PERCENT).div_ceil(100)
}

pub fn fee_for(vsize: u64, fee_rate_sat_vb: u64) -> u64 {
    padded_vsize(vsize).saturating_mul(fee_rate_sat_vb)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoinSelection {
    pub inputs: Vec<Utxo>,
    /// Fee actually paid (with change present, or inputs - amount when change is dropped).
    pub fee: u64,
    /// Change amount; 0 means no change output.
    pub change: u64,
    /// Estimated (unpadded) vsize.
    pub vsize: u64,
}

/// Largest-first coin selection with iterative fee estimation.
///
/// - Only confirmed UTXOs are considered.
/// - Change below `change_dust` is dropped and added to the fee.
pub fn select_coins(
    utxos: &[Utxo],
    kind: BtcAddressType,
    amount: u64,
    fee_rate_sat_vb: u64,
    recipient_script: &[u8],
    change_script: &[u8],
    change_dust: u64,
) -> Result<CoinSelection> {
    if amount == 0 {
        return Err(WalletError::InvalidAmount(t("金额必须大于 0").into()));
    }
    if fee_rate_sat_vb == 0 {
        return Err(WalletError::InvalidAmount(
            t("费率必须大于 0 sat/vB").into(),
        ));
    }

    let mut candidates: Vec<Utxo> = utxos
        .iter()
        .filter(|u| u.confirmed && u.value > 0)
        .cloned()
        .collect();
    candidates.sort_by(|a, b| {
        b.value
            .cmp(&a.value)
            .then_with(|| a.txid.cmp(&b.txid))
            .then_with(|| a.vout.cmp(&b.vout))
    });

    let total_available: u64 = candidates.iter().map(|u| u.value).sum();
    let mut selected: Vec<Utxo> = Vec::new();
    let mut total: u64 = 0;

    for utxo in candidates {
        total = total.saturating_add(utxo.value);
        selected.push(utxo);
        let n = selected.len();

        // Option 1: transaction with change output.
        let vsize_change = estimate_vsize(kind, n, &[recipient_script, change_script]);
        let fee_change = fee_for(vsize_change, fee_rate_sat_vb);
        if total >= amount.saturating_add(fee_change) {
            let change = total - amount - fee_change;
            if change >= change_dust {
                return Ok(CoinSelection {
                    inputs: selected,
                    fee: fee_change,
                    change,
                    vsize: vsize_change,
                });
            }
        }

        // Option 2: no change output (leftover goes to fee).
        let vsize_no_change = estimate_vsize(kind, n, &[recipient_script]);
        let fee_no_change = fee_for(vsize_no_change, fee_rate_sat_vb);
        if total >= amount.saturating_add(fee_no_change) {
            return Ok(CoinSelection {
                inputs: selected,
                fee: total - amount,
                change: 0,
                vsize: vsize_no_change,
            });
        }
    }

    // Insufficient funds: report what is needed using every confirmed UTXO without change.
    let all_vsize = estimate_vsize(kind, n_inputs_for_error(utxos), &[recipient_script]);
    let needed = amount.saturating_add(fee_for(all_vsize, fee_rate_sat_vb));
    Err(WalletError::InsufficientFunds(tf(
        "已确认余额 {} sat，需要约 {} sat（含手续费）",
        &[&total_available.to_string(), &needed.to_string()],
    )))
}

fn n_inputs_for_error(utxos: &[Utxo]) -> usize {
    utxos.iter().filter(|u| u.confirmed && u.value > 0).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(value: u64, i: u32) -> Utxo {
        Utxo {
            txid: format!("{:064x}", i + 1),
            vout: 0,
            value,
            confirmed: true,
            change: false,
        }
    }

    const RECIP: &[u8] = &[
        0x00, 0x14, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
    ];
    const CHANGE: &[u8] = &[
        0x00, 0x14, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40,
    ];

    #[test]
    fn vsize_estimates_are_stable() {
        // 1 P2WPKH in -> 2 P2WPKH out = 141 vB (10.5 overhead + 68 + 2*31).
        assert_eq!(
            estimate_vsize(BtcAddressType::P2wpkh, 1, &[RECIP, CHANGE]),
            141
        );
        // 1 P2TR in (57.5 vB) + 2 P2WPKH outputs (31 vB each) + 10.5 overhead = 130 vB.
        assert_eq!(
            estimate_vsize(BtcAddressType::P2tr, 1, &[RECIP, CHANGE]),
            130
        );
        // 1 P2PKH in (148 vB) + 2 P2WPKH outputs (31 vB each) + 10 vB = 220 vB.
        assert_eq!(
            estimate_vsize(BtcAddressType::P2pkh, 1, &[RECIP, CHANGE]),
            220
        );
        // More inputs always grow vsize.
        assert!(estimate_vsize(BtcAddressType::P2wpkh, 2, &[RECIP, CHANGE]) > 141);
    }

    #[test]
    fn selects_single_utxo_with_change() {
        let utxos = vec![u(100_000, 0), u(50_000, 1)];
        let sel = select_coins(
            &utxos,
            BtcAddressType::P2wpkh,
            30_000,
            10,
            RECIP,
            CHANGE,
            294,
        )
        .unwrap();
        assert_eq!(sel.inputs.len(), 1);
        assert_eq!(sel.inputs[0].value, 100_000);
        assert!(sel.change > 0);
        assert_eq!(
            sel.inputs.iter().map(|i| i.value).sum::<u64>(),
            30_000 + sel.fee + sel.change
        );
    }

    #[test]
    fn drops_dust_change_into_fee() {
        // Choose amount so leftover would be below dust at 1 sat/vB.
        // fee with change (1 in, 2 out, 10% margin) = 110 -> 121 sat.
        let utxos = vec![u(30_000 + 121 + 100, 0)];
        let sel = select_coins(
            &utxos,
            BtcAddressType::P2wpkh,
            30_000,
            1,
            RECIP,
            CHANGE,
            294,
        )
        .unwrap();
        assert_eq!(sel.change, 0);
        assert_eq!(sel.fee, 221);
    }

    #[test]
    fn ignores_unconfirmed_and_reports_insufficient() {
        let mut pending = u(1_000_000, 0);
        pending.confirmed = false;
        let err = select_coins(
            &[pending.clone()],
            BtcAddressType::P2wpkh,
            10_000,
            5,
            RECIP,
            CHANGE,
            294,
        )
        .unwrap_err();
        assert!(matches!(err, WalletError::InsufficientFunds(_)));
        assert!(
            select_coins(&[pending], BtcAddressType::P2wpkh, 0, 5, RECIP, CHANGE, 294).is_err()
        );
        assert!(select_coins(
            &[u(100_000, 1)],
            BtcAddressType::P2wpkh,
            10_000,
            0,
            RECIP,
            CHANGE,
            294
        )
        .is_err());
    }

    #[test]
    fn accumulates_multiple_utxos() {
        let utxos = vec![u(20_000, 0), u(20_000, 1), u(20_000, 2)];
        let sel =
            select_coins(&utxos, BtcAddressType::P2tr, 50_000, 5, RECIP, CHANGE, 330).unwrap();
        assert_eq!(sel.inputs.len(), 3);
        // 3 P2TR in + 2 outputs: vsize 245, padded 270, fee 1350.
        assert_eq!(sel.fee, 1_350);
        assert_eq!(sel.change, 8_650);
    }
}
