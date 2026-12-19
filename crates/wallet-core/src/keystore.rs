use std::fs;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{Result, WalletError};

const KEYSTORE_VERSION: u32 = 1;
const KDF_ALGORITHM: &str = "argon2id";
const CIPHER_ALGORITHM: &str = "aes-256-gcm";
const AAD: &[u8] = b"gpwallet-keystore-v1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;

/// Production Argon2id parameters (64 MiB, 3 passes, 1 lane).
pub const DEFAULT_M_COST_KIB: u32 = 64 * 1024;
pub const DEFAULT_T_COST: u32 = 3;
pub const DEFAULT_P_COST: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KdfParams {
    pub algorithm: String,
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub salt: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CipherData {
    pub algorithm: String,
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KeystoreFile {
    pub version: u32,
    pub kdf: KdfParams,
    pub cipher: CipherData,
}

#[derive(Serialize, Deserialize)]
struct SecretPayload {
    mnemonic: String,
    #[serde(default)]
    passphrase: String,
}

/// Decrypted secret material, zeroized on drop. Never derives `Debug`/`Clone`.
pub struct DecryptedWallet {
    pub mnemonic: Zeroizing<String>,
    pub passphrase: Zeroizing<String>,
}

/// Minimum local password policy.
pub fn validate_password(password: &str) -> Result<()> {
    if password.chars().count() < 8 {
        return Err(WalletError::InvalidData("密码至少需要 8 个字符".into()));
    }
    Ok(())
}

fn random_bytes(len: usize) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; len];
    getrandom::fill(&mut buf).map_err(|_| WalletError::Crypto)?;
    Ok(buf)
}

fn derive_key(
    password: &str,
    salt: &[u8],
    m_kib: u32,
    t: u32,
    p: u32,
) -> Result<Zeroizing<[u8; KEY_LEN]>> {
    let params = Params::new(m_kib, t, p, Some(KEY_LEN))
        .map_err(|_| WalletError::InvalidData("密钥派生参数无效".into()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|_| WalletError::Crypto)?;
    Ok(key)
}

fn encrypt_payload(
    mnemonic: &str,
    passphrase: &str,
    password: &str,
    m_kib: u32,
    t: u32,
    p: u32,
) -> Result<KeystoreFile> {
    validate_password(password)?;
    let salt = random_bytes(SALT_LEN)?;
    let nonce_bytes = random_bytes(NONCE_LEN)?;
    let key = derive_key(password, &salt, m_kib, t, p)?;

    let payload = SecretPayload {
        mnemonic: mnemonic.to_string(),
        passphrase: passphrase.to_string(),
    };
    let mut plaintext =
        Zeroizing::new(serde_json::to_vec(&payload).map_err(|_| WalletError::Crypto)?);
    // Do not leave the original copies around longer than necessary.
    let mut payload = payload;
    payload.mnemonic.zeroize();
    payload.passphrase.zeroize();

    let key_arr: [u8; KEY_LEN] = *key;
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key_arr));
    let nonce_arr: [u8; NONCE_LEN] = nonce_bytes
        .as_slice()
        .try_into()
        .map_err(|_| WalletError::Crypto)?;
    let nonce = Nonce::from(nonce_arr);
    // encrypt_in_place replaces the plaintext buffer with ciphertext||tag.
    let buf: &mut Vec<u8> = &mut plaintext;
    cipher
        .encrypt_in_place(&nonce, AAD, buf)
        .map_err(|_| WalletError::Crypto)?;

    Ok(KeystoreFile {
        version: KEYSTORE_VERSION,
        kdf: KdfParams {
            algorithm: KDF_ALGORITHM.into(),
            m_cost_kib: m_kib,
            t_cost: t,
            p_cost: p,
            salt: hex::encode(&salt),
        },
        cipher: CipherData {
            algorithm: CIPHER_ALGORITHM.into(),
            nonce: hex::encode(&nonce_bytes),
            ciphertext: hex::encode(plaintext.as_slice()),
        },
    })
}

fn decrypt_payload(file: &KeystoreFile, password: &str) -> Result<DecryptedWallet> {
    if file.version != KEYSTORE_VERSION
        || file.kdf.algorithm != KDF_ALGORITHM
        || file.cipher.algorithm != CIPHER_ALGORITHM
    {
        return Err(WalletError::InvalidData("不支持的密钥库格式".into()));
    }
    let salt =
        hex::decode(&file.kdf.salt).map_err(|_| WalletError::InvalidData("密钥库损坏".into()))?;
    let nonce_bytes = hex::decode(&file.cipher.nonce)
        .map_err(|_| WalletError::InvalidData("密钥库损坏".into()))?;
    let mut ciphertext = hex::decode(&file.cipher.ciphertext)
        .map_err(|_| WalletError::InvalidData("密钥库损坏".into()))?;
    if nonce_bytes.len() != NONCE_LEN {
        return Err(WalletError::InvalidData("密钥库损坏".into()));
    }

    let key = derive_key(
        password,
        &salt,
        file.kdf.m_cost_kib,
        file.kdf.t_cost,
        file.kdf.p_cost,
    )?;
    let key_arr: [u8; KEY_LEN] = *key;
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key_arr));
    let nonce_arr: [u8; NONCE_LEN] = nonce_bytes
        .as_slice()
        .try_into()
        .map_err(|_| WalletError::InvalidData("密钥库损坏".into()))?;
    let nonce = Nonce::from(nonce_arr);
    // Any failure here (wrong password or tampered file) is intentionally indistinguishable.
    cipher
        .decrypt_in_place(&nonce, AAD, &mut ciphertext)
        .map_err(|_| WalletError::InvalidPassword)?;

    let plaintext = Zeroizing::new(ciphertext);
    let payload: SecretPayload =
        serde_json::from_slice(plaintext.as_slice()).map_err(|_| WalletError::InvalidPassword)?;
    Ok(DecryptedWallet {
        mnemonic: Zeroizing::new(payload.mnemonic),
        passphrase: Zeroizing::new(payload.passphrase),
    })
}

fn write_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| WalletError::Io("无效的文件路径".into()))?;
    let tmp = path.with_file_name(format!("{file_name}.tmp"));
    {
        use std::io::Write;
        let mut f = fs::File::create(&tmp)?;
        f.write_all(contents)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Create and persist an encrypted keystore for the given mnemonic/passphrase.
pub fn create_keystore(
    path: &Path,
    mnemonic: &str,
    passphrase: &str,
    password: &str,
) -> Result<()> {
    create_keystore_with_params(
        path,
        mnemonic,
        passphrase,
        password,
        DEFAULT_M_COST_KIB,
        DEFAULT_T_COST,
        DEFAULT_P_COST,
    )
}

pub(crate) fn create_keystore_with_params(
    path: &Path,
    mnemonic: &str,
    passphrase: &str,
    password: &str,
    m_kib: u32,
    t: u32,
    p: u32,
) -> Result<()> {
    let file = encrypt_payload(mnemonic, passphrase, password, m_kib, t, p)?;
    let json = serde_json::to_vec_pretty(&file)?;
    write_atomic(path, &json)
}

/// Read and decrypt a keystore. Wrong password and corrupt files return `InvalidPassword`.
pub fn unlock_keystore(path: &Path, password: &str) -> Result<DecryptedWallet> {
    let data = fs::read(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            WalletError::KeystoreNotFound
        } else {
            WalletError::Io(e.to_string())
        }
    })?;
    let file: KeystoreFile =
        serde_json::from_slice(&data).map_err(|_| WalletError::InvalidData("密钥库损坏".into()))?;
    decrypt_payload(&file, password)
}

pub fn keystore_exists(path: &Path) -> bool {
    path.is_file()
}

/// Remove the local keystore (used by the "forgot password / reset" flow).
pub fn remove_keystore(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(WalletError::Io(e.to_string())),
    }
}

/// Default app data directory (`%APPDATA%\gpWallet` on Windows).
pub fn default_data_dir() -> Result<PathBuf> {
    let dirs = directories::ProjectDirs::from("com", "gpwallet", "gpWallet")
        .ok_or_else(|| WalletError::Io("无法确定应用数据目录".into()))?;
    Ok(dirs.data_dir().to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mnemonic;

    fn tmp_path(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("keystore.json")
    }

    #[test]
    fn roundtrip_and_wrong_password() {
        let dir = tempfile::tempdir().unwrap();
        let path = tmp_path(&dir);
        let phrase = mnemonic::generate(12).unwrap();
        create_keystore_with_params(&path, &phrase, "pass phrase", "password123", 8 * 1024, 1, 1)
            .unwrap();
        assert!(keystore_exists(&path));

        let dec = unlock_keystore(&path, "password123").unwrap();
        assert_eq!(dec.mnemonic.as_str(), phrase.as_str());
        assert_eq!(dec.passphrase.as_str(), "pass phrase");

        assert!(matches!(
            unlock_keystore(&path, "wrong-password"),
            Err(WalletError::InvalidPassword)
        ));
    }

    #[test]
    fn tampered_ciphertext_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = tmp_path(&dir);
        create_keystore_with_params(&path, "some mnemonic", "", "password123", 8 * 1024, 1, 1)
            .unwrap();
        let mut file: KeystoreFile = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let mut ct = hex::decode(&file.cipher.ciphertext).unwrap();
        ct[0] ^= 0x01;
        file.cipher.ciphertext = hex::encode(ct);
        fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        assert!(matches!(
            unlock_keystore(&path, "password123"),
            Err(WalletError::InvalidPassword)
        ));
    }

    #[test]
    fn tampered_salt_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = tmp_path(&dir);
        create_keystore_with_params(&path, "some mnemonic", "", "password123", 8 * 1024, 1, 1)
            .unwrap();
        let mut file: KeystoreFile = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let mut salt = hex::decode(&file.kdf.salt).unwrap();
        salt[0] ^= 0xff;
        file.kdf.salt = hex::encode(salt);
        fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        assert!(unlock_keystore(&path, "password123").is_err());
    }

    #[test]
    fn missing_file_and_password_policy() {
        let dir = tempfile::tempdir().unwrap();
        let path = tmp_path(&dir);
        assert!(matches!(
            unlock_keystore(&path, "whatever"),
            Err(WalletError::KeystoreNotFound)
        ));
        assert!(validate_password("short").is_err());
        assert!(validate_password("longenough").is_ok());
        assert!(create_keystore_with_params(&path, "m", "", "short", 8 * 1024, 1, 1).is_err());
    }
}
