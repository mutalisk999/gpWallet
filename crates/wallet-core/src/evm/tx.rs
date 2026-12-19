use alloy::consensus::{SignableTransaction, TxEip1559, TxLegacy};
use alloy::eips::eip2718::Encodable2718;
use alloy::network::TxSignerSync;
use alloy::primitives::{Address, Bytes, TxKind, U256};
use alloy::signers::local::PrivateKeySigner;
use alloy::signers::Signer;

use crate::error::{Result, WalletError};
use crate::i18n::tf;

/// Fee parameters for a transfer. EIP-1559 (type 2) unless the chain falls back to legacy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeeQuote {
    Eip1559 {
        max_fee_per_gas: u128,
        max_priority_fee_per_gas: u128,
    },
    Legacy {
        gas_price: u128,
    },
}

impl FeeQuote {
    /// Upper bound of what the transaction may pay per gas unit.
    pub fn max_fee_per_gas(&self) -> u128 {
        match *self {
            FeeQuote::Eip1559 {
                max_fee_per_gas, ..
            } => max_fee_per_gas,
            FeeQuote::Legacy { gas_price } => gas_price,
        }
    }

    /// Maximum total fee (gas_limit × max fee per gas).
    pub fn max_total_fee(&self, gas_limit: u64) -> U256 {
        U256::from(self.max_fee_per_gas()).saturating_mul(U256::from(gas_limit))
    }

    /// Lower-bound/Wait: fee displayed before sending. Uses max fee for EIP-1559 so
    /// users are never shown less than they might pay.
    pub fn estimated_total_fee(&self, gas_limit: u64) -> U256 {
        self.max_total_fee(gas_limit)
    }
}

/// Compute EIP-1559 caps from a base fee and a priority fee.
/// max_fee = 2 × base_fee + priority (saturating), which tolerates base fee growth.
pub fn compute_eip1559_fees(base_fee: u128, priority_fee: u128) -> (u128, u128) {
    let max_fee = base_fee.saturating_mul(2).saturating_add(priority_fee);
    (max_fee, priority_fee)
}

/// Add a 20% safety buffer to an estimated gas limit (at least 21,000).
pub fn gas_with_buffer(estimate: u64) -> u64 {
    let buffered = estimate.saturating_add(estimate / 5);
    buffered.max(21_000)
}

#[derive(Clone, Debug)]
pub struct RawTransaction {
    /// EIP-2718 encoded transaction bytes (type byte + RLP payload for typed txs).
    pub raw: Vec<u8>,
    /// 0x-prefixed lowercase transaction hash.
    pub txid: String,
}

/// Sign an EIP-1559 or legacy transaction locally with a raw 32-byte private key.
#[allow(clippy::too_many_arguments)]
pub fn sign_transaction(
    secret: &[u8; 32],
    chain_id: u64,
    nonce: u64,
    gas_limit: u64,
    fee: FeeQuote,
    to: Address,
    value: U256,
    input: Vec<u8>,
) -> Result<RawTransaction> {
    let mut signer = PrivateKeySigner::from_slice(secret).map_err(|_| WalletError::Crypto)?;
    signer.set_chain_id(Some(chain_id));

    match fee {
        FeeQuote::Eip1559 {
            max_fee_per_gas,
            max_priority_fee_per_gas,
        } => {
            let mut tx = TxEip1559 {
                chain_id,
                nonce,
                gas_limit,
                max_fee_per_gas,
                max_priority_fee_per_gas,
                to: TxKind::Call(to),
                value,
                access_list: Default::default(),
                input: Bytes::from(input),
            };
            let sig = signer
                .sign_transaction_sync(&mut tx)
                .map_err(|e| WalletError::other(tf("EVM 签名失败：{}", &[&e.to_string()])))?;
            let signed = tx.into_signed(sig);
            let txid = format!("0x{}", hex::encode(signed.hash().as_slice()));
            let raw = signed.encoded_2718();
            Ok(RawTransaction { raw, txid })
        }
        FeeQuote::Legacy { gas_price } => {
            let mut tx = TxLegacy {
                chain_id: Some(chain_id),
                nonce,
                gas_price,
                gas_limit,
                to: TxKind::Call(to),
                value,
                input: Bytes::from(input),
            };
            let sig = signer
                .sign_transaction_sync(&mut tx)
                .map_err(|e| WalletError::other(tf("EVM 签名失败：{}", &[&e.to_string()])))?;
            let signed = tx.into_signed(sig);
            let txid = format!("0x{}", hex::encode(signed.hash().as_slice()));
            let raw = signed.encoded_2718();
            Ok(RawTransaction { raw, txid })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy::consensus::Signed;
    use alloy::eips::eip2718::Decodable2718;
    use alloy::primitives::keccak256;

    const SECRET: [u8; 32] = [0x11; 32];

    #[test]
    fn gas_buffer_rules() {
        assert_eq!(gas_with_buffer(21_000), 25_200);
        assert_eq!(gas_with_buffer(50_000), 60_000);
        assert_eq!(gas_with_buffer(100), 21_000);
    }

    #[test]
    fn eip1559_fee_cap() {
        assert_eq!(compute_eip1559_fees(10, 2), (22, 2));
        assert_eq!(compute_eip1559_fees(0, 0), (0, 0));
        assert_eq!(compute_eip1559_fees(u128::MAX, 1), (u128::MAX, 1));
    }

    #[test]
    fn signs_eip1559_transaction() {
        let to = "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"
            .parse::<Address>()
            .unwrap();
        let rt = sign_transaction(
            &SECRET,
            1,
            7,
            21_000,
            FeeQuote::Eip1559 {
                max_fee_per_gas: 30_000_000_000,
                max_priority_fee_per_gas: 1_000_000_000,
            },
            to,
            U256::from(1_000_000_000_000_000_000u128),
            vec![],
        )
        .unwrap();
        assert_eq!(rt.raw[0], 0x02, "EIP-1559 type byte");
        assert_eq!(
            rt.txid,
            format!("0x{}", hex::encode(keccak256(&rt.raw).as_slice()))
        );
        assert_eq!(rt.txid.len(), 66);

        // Decode the broadcast payload and recover the signer to prove the
        // signature is valid for the expected key.
        let mut slice = rt.raw.as_slice();
        let signed = Signed::<TxEip1559>::decode_2718(&mut slice).unwrap();
        assert!(slice.is_empty());
        let expected = PrivateKeySigner::from_slice(&SECRET).unwrap().address();
        assert_eq!(
            signed
                .signature()
                .recover_address_from_prehash(&signed.signature_hash())
                .unwrap(),
            expected
        );
        assert_eq!(signed.tx().nonce, 7);
        assert_eq!(signed.tx().chain_id, 1);
    }

    #[test]
    fn signs_legacy_transaction() {
        let to = "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"
            .parse::<Address>()
            .unwrap();
        let rt = sign_transaction(
            &SECRET,
            97,
            0,
            60_000,
            FeeQuote::Legacy {
                gas_price: 3_000_000_000,
            },
            to,
            U256::ZERO,
            vec![0xa9, 0x05, 0x9c, 0xbb],
        )
        .unwrap();
        assert_ne!(rt.raw[0], 0x02, "legacy tx starts with an RLP list prefix");
        assert_eq!(
            rt.txid,
            format!("0x{}", hex::encode(keccak256(&rt.raw).as_slice()))
        );

        let mut slice = rt.raw.as_slice();
        let signed = Signed::<TxLegacy>::decode_2718(&mut slice).unwrap();
        assert!(slice.is_empty());
        let expected = PrivateKeySigner::from_slice(&SECRET).unwrap().address();
        assert_eq!(
            signed
                .signature()
                .recover_address_from_prehash(&signed.signature_hash())
                .unwrap(),
            expected
        );
        assert_eq!(signed.tx().chain_id, Some(97));
    }

    #[test]
    fn fee_quote_totals() {
        let f = FeeQuote::Eip1559 {
            max_fee_per_gas: 100,
            max_priority_fee_per_gas: 1,
        };
        assert_eq!(f.max_total_fee(21_000), U256::from(2_100_000u64));
        let l = FeeQuote::Legacy { gas_price: 5 };
        assert_eq!(l.estimated_total_fee(1_000), U256::from(5_000u64));
    }
}
