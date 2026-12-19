use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::{Result, WalletError};
use crate::i18n::t;

/// Build a temp-file name that cannot collide with a concurrent writer's temp
/// file (two writers sharing `<file>.tmp` can interleave or truncate each
/// other's data).
fn unique_tmp_name(file_name: &str) -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_ok() {
        return format!("{file_name}.{}.tmp", hex::encode(bytes));
    }
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("{file_name}.{}.{seq}.tmp", std::process::id())
}

pub(crate) fn write_bytes_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| WalletError::Io(t("无效的文件路径").into()))?;
    let tmp = path.with_file_name(unique_tmp_name(file_name));
    let result = (|| -> Result<()> {
        {
            use std::io::Write;
            let mut f = fs::File::create(&tmp)?;
            f.write_all(contents)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        // Best-effort cleanup of the temp file; the original error is returned.
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Read and deserialize a JSON file. Returns `Ok(None)` when the file does not exist.
pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let data = match fs::read(path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(WalletError::Io(e.to_string())),
    };
    let value = serde_json::from_slice(&data)?;
    Ok(Some(value))
}

pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let data = serde_json::to_vec_pretty(value)?;
    write_bytes_atomic(path, &data)
}

/// Current unix timestamp in seconds.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_atomic_writes_leave_valid_complete_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.json");
        let handles: Vec<_> = (0..8u32)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let value = serde_json::json!({ "writer": i, "pad": "x".repeat(4096) });
                    write_json(&path, &value).unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let loaded: serde_json::Value = read_json(&path).unwrap().unwrap();
        assert!(loaded["writer"].as_u64().is_some());
        assert_eq!(loaded["pad"].as_str().unwrap().len(), 4096);
        // No temp files are left behind.
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn read_json_missing_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.json");
        let value: Option<serde_json::Value> = read_json(&path).unwrap();
        assert!(value.is_none());
    }
}
