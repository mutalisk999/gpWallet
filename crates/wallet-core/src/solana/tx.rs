//! Legacy Solana transaction construction and ed25519 signing.

use crate::error::{Result, WalletError};
use crate::i18n::t;
use crate::solana::keys::sign_message;
use crate::solana::pubkey::{ata_program_id, program_id, system_program_id};

/// Base fee charged per signature (lamports).
pub const BASE_FEE_LAMPORTS: u64 = 5_000;
/// Compute unit limit requested for generated transactions.
pub const DEFAULT_CU_LIMIT: u32 = 200_000;
/// Rent-exempt minimum balance of an associated token account (lamports).
pub const ATA_RENT_LAMPORTS: u64 = 2_039_280;
/// Compute budget program id.
pub const COMPUTE_BUDGET_PROGRAM: &str = "ComputeBudget111111111111111111111111111111";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountMeta {
    pub pubkey: [u8; 32],
    pub is_signer: bool,
    pub is_writable: bool,
}

#[derive(Clone, Debug)]
pub struct SolInstruction {
    pub program_id: [u8; 32],
    pub accounts: Vec<AccountMeta>,
    pub data: Vec<u8>,
}

/// A signed transaction ready to broadcast (wire format + base58 signature).
#[derive(Clone, Debug)]
pub struct SignedTransaction {
    pub raw: Vec<u8>,
    /// Base58 of the first signature, which is also the transaction id.
    pub signature: String,
}

#[derive(Clone, Copy)]
struct KeyEntry {
    key: [u8; 32],
    signer: bool,
    writable: bool,
}

fn add_key(entries: &mut Vec<KeyEntry>, key: [u8; 32], signer: bool, writable: bool) {
    if let Some(entry) = entries.iter_mut().find(|e| e.key == key) {
        entry.signer |= signer;
        entry.writable |= writable;
    } else {
        entries.push(KeyEntry {
            key,
            signer,
            writable,
        });
    }
}

/// Solana "shortvec" (compact-u16) length encoding.
pub fn encode_shortvec(mut value: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(2);
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return out;
        }
        byte |= 0x80;
        out.push(byte);
    }
}

/// Compile a canonical legacy message (header, account keys, blockhash, instructions).
pub fn compile_message(
    payer: [u8; 32],
    instructions: &[SolInstruction],
    blockhash: &[u8; 32],
) -> Result<Vec<u8>> {
    let mut entries = vec![KeyEntry {
        key: payer,
        signer: true,
        writable: true,
    }];
    for ix in instructions {
        add_key(&mut entries, ix.program_id, false, false);
        for meta in &ix.accounts {
            add_key(&mut entries, meta.pubkey, meta.is_signer, meta.is_writable);
        }
    }
    // Canonical order: signer-writable, signer-readonly, writable, readonly.
    let category = |e: &KeyEntry| -> u8 {
        match (e.signer, e.writable) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        }
    };
    entries.sort_by_key(category);
    if entries.first().map(|e| e.key) != Some(payer) {
        return Err(WalletError::other(t("交易账户排序失败")));
    }

    let num_required = entries.iter().filter(|e| e.signer).count();
    let num_readonly_signed = entries.iter().filter(|e| e.signer && !e.writable).count();
    let num_readonly_unsigned = entries
        .iter()
        .filter(|e| !e.signer && !e.writable)
        .count();

    let mut message = Vec::with_capacity(256);
    message.push(num_required as u8);
    message.push(num_readonly_signed as u8);
    message.push(num_readonly_unsigned as u8);
    message.extend_from_slice(&encode_shortvec(entries.len()));
    for entry in &entries {
        message.extend_from_slice(&entry.key);
    }
    message.extend_from_slice(blockhash);
    message.extend_from_slice(&encode_shortvec(instructions.len()));
    for ix in instructions {
        let program_index = entries
            .iter()
            .position(|e| e.key == ix.program_id)
            .ok_or_else(|| WalletError::other(t("交易程序地址缺失")))? as u8;
        message.push(program_index);
        message.extend_from_slice(&encode_shortvec(ix.accounts.len()));
        for meta in &ix.accounts {
            let index = entries
                .iter()
                .position(|e| e.key == meta.pubkey)
                .ok_or_else(|| WalletError::other(t("交易账户地址缺失")))? as u8;
            message.push(index);
        }
        message.extend_from_slice(&encode_shortvec(ix.data.len()));
        message.extend_from_slice(&ix.data);
    }
    Ok(message)
}

/// Sign `instructions` as a single-signer transaction.
pub fn sign_transaction(
    payer: [u8; 32],
    instructions: &[SolInstruction],
    blockhash: &[u8; 32],
    secret: &[u8; 32],
) -> Result<SignedTransaction> {
    let message = compile_message(payer, instructions, blockhash)?;
    let signature = sign_message(secret, &message);
    let mut raw = encode_shortvec(1);
    raw.extend_from_slice(&signature);
    raw.extend_from_slice(&message);
    Ok(SignedTransaction {
        raw,
        signature: bs58::encode(signature).into_string(),
    })
}

/// Priority fee in lamports for `price` (micro-lamports per CU) and `cu_limit`.
pub fn priority_fee_lamports(price_micro_lamports_per_cu: u64, cu_limit: u32) -> u64 {
    let numerator = (price_micro_lamports_per_cu as u128) * (cu_limit as u128);
    ((numerator + 999_999) / 1_000_000) as u64
}

fn compute_budget_program() -> [u8; 32] {
    program_id(COMPUTE_BUDGET_PROGRAM).unwrap_or([0u8; 32])
}

/// `SetComputeUnitLimit` compute-budget instruction.
pub fn set_compute_unit_limit(limit: u32) -> SolInstruction {
    let mut data = vec![2u8];
    data.extend_from_slice(&limit.to_le_bytes());
    SolInstruction {
        program_id: compute_budget_program(),
        accounts: Vec::new(),
        data,
    }
}

/// `SetComputeUnitPrice` compute-budget instruction (micro-lamports per CU).
pub fn set_compute_unit_price(price: u64) -> SolInstruction {
    let mut data = vec![3u8];
    data.extend_from_slice(&price.to_le_bytes());
    SolInstruction {
        program_id: compute_budget_program(),
        accounts: Vec::new(),
        data,
    }
}

/// System program `Transfer` instruction.
pub fn system_transfer(from: [u8; 32], to: [u8; 32], lamports: u64) -> SolInstruction {
    let mut data = 2u32.to_le_bytes().to_vec();
    data.extend_from_slice(&lamports.to_le_bytes());
    SolInstruction {
        program_id: system_program_id(),
        accounts: vec![
            AccountMeta {
                pubkey: from,
                is_signer: true,
                is_writable: true,
            },
            AccountMeta {
                pubkey: to,
                is_signer: false,
                is_writable: true,
            },
        ],
        data,
    }
}

/// SPL Token `Transfer` instruction.
pub fn spl_transfer(
    source: [u8; 32],
    destination: [u8; 32],
    owner: [u8; 32],
    amount: u64,
    token_program: [u8; 32],
) -> SolInstruction {
    let mut data = vec![3u8];
    data.extend_from_slice(&amount.to_le_bytes());
    SolInstruction {
        program_id: token_program,
        accounts: vec![
            AccountMeta {
                pubkey: source,
                is_signer: false,
                is_writable: true,
            },
            AccountMeta {
                pubkey: destination,
                is_signer: false,
                is_writable: true,
            },
            AccountMeta {
                pubkey: owner,
                is_signer: true,
                is_writable: false,
            },
        ],
        data,
    }
}

/// Associated-token-account `CreateIdempotent` instruction.
pub fn create_ata_idempotent(
    payer: [u8; 32],
    ata: [u8; 32],
    owner: [u8; 32],
    mint: [u8; 32],
    token_program: [u8; 32],
) -> SolInstruction {
    SolInstruction {
        program_id: ata_program_id(),
        accounts: vec![
            AccountMeta {
                pubkey: payer,
                is_signer: true,
                is_writable: true,
            },
            AccountMeta {
                pubkey: ata,
                is_signer: false,
                is_writable: true,
            },
            AccountMeta {
                pubkey: owner,
                is_signer: owner == payer,
                is_writable: false,
            },
            AccountMeta {
                pubkey: mint,
                is_signer: false,
                is_writable: false,
            },
            AccountMeta {
                pubkey: system_program_id(),
                is_signer: false,
                is_writable: false,
            },
            AccountMeta {
                pubkey: token_program,
                is_signer: false,
                is_writable: false,
            },
        ],
        data: vec![1u8],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solana::keys::verifying_key;
    use crate::solana::pubkey::{associated_token_address, token_program_id};
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};

    #[test]
    fn shortvec_encoding_matches_spec() {
        assert_eq!(encode_shortvec(0), vec![0x00]);
        assert_eq!(encode_shortvec(127), vec![0x7f]);
        assert_eq!(encode_shortvec(128), vec![0x80, 0x01]);
        assert_eq!(encode_shortvec(300), vec![0xac, 0x02]);
        assert_eq!(encode_shortvec(16_383), vec![0xff, 0x7f]);
        assert_eq!(encode_shortvec(16_384), vec![0x80, 0x80, 0x01]);
    }

    #[test]
    fn priority_fee_rounds_up() {
        assert_eq!(priority_fee_lamports(0, DEFAULT_CU_LIMIT), 0);
        assert_eq!(priority_fee_lamports(1, 200_000), 1);
        assert_eq!(priority_fee_lamports(1_000, 200_000), 200);
        assert_eq!(priority_fee_lamports(1_000_000, 200_000), 200_000);
    }

    #[test]
    fn builds_and_signs_sol_transfer() {
        let secret = [7u8; 32];
        let payer = verifying_key(&secret);
        let recipient = [9u8; 32];
        let blockhash = [1u8; 32];
        let instructions = vec![
            set_compute_unit_limit(DEFAULT_CU_LIMIT),
            set_compute_unit_price(1_000),
            system_transfer(payer, recipient, 1_000_000_000),
        ];
        let signed = sign_transaction(payer, &instructions, &blockhash, &secret).unwrap();

        // Wire format: shortvec(1), 64-byte signature, message.
        assert_eq!(signed.raw[0], 1);
        let signature = &signed.raw[1..65];
        let message = &signed.raw[65..];
        let verifying = VerifyingKey::from_bytes(&payer).unwrap();
        verifying
            .verify(message, &Signature::from_slice(signature).unwrap())
            .unwrap();
        assert_eq!(signed.signature, bs58::encode(signature).into_string());

        // header: 1 signer, 0 readonly signers, 2 readonly unsigned (system + compute budget).
        assert_eq!(&message[..3], &[1, 0, 2]);
        let key_count = message[3] as usize;
        assert_eq!(key_count, 4);
        let keys_start = 4;
        assert_eq!(&message[keys_start..keys_start + 32], &payer);
        assert_eq!(
            &message[keys_start + 32..keys_start + 64],
            &recipient,
            "writable keys come before readonly keys"
        );
        // Blockhash follows the key list.
        let blockhash_start = keys_start + key_count * 32;
        assert_eq!(&message[blockhash_start..blockhash_start + 32], &blockhash);
        // The system transfer instruction carries its 12-byte payload.
        let mut expected = 2u32.to_le_bytes().to_vec();
        expected.extend_from_slice(&1_000_000_000u64.to_le_bytes());
        assert!(message.windows(expected.len()).any(|w| w == expected));
    }

    #[test]
    fn builds_spl_transfer_with_ata_creation() {
        let payer = [5u8; 32];
        let recipient = [6u8; 32];
        let mint = [8u8; 32];
        let token_program = token_program_id();
        let source = associated_token_address(&payer, &mint, &token_program);
        let destination = associated_token_address(&recipient, &mint, &token_program);
        let instructions = vec![
            set_compute_unit_limit(DEFAULT_CU_LIMIT),
            set_compute_unit_price(0),
            create_ata_idempotent(payer, destination, recipient, mint, token_program),
            spl_transfer(source, destination, payer, 42, token_program),
        ];
        let message = compile_message(payer, &instructions, &[2u8; 32]).expect("compile succeeds");
        // 1 signer + 2 writable token accounts + 6 readonly (cu, ata program,
        // recipient, mint, system, token program).
        assert_eq!(&message[..3], &[1, 0, 6]);
        assert_eq!(message[3] as usize, 9);
        // Both ATA addresses appear in the key list.
        let keys = &message[4..4 + 9 * 32];
        assert!(keys.windows(32).any(|w| w == source));
        assert!(keys.windows(32).any(|w| w == destination));
        // Transfer instruction data: [3] + u64 LE amount.
        let mut expected = vec![3u8];
        expected.extend_from_slice(&42u64.to_le_bytes());
        assert!(message.windows(expected.len()).any(|w| w == expected));
    }
}
