//! The assistant's live state on disk (`thread.json`, `told.json`, `events.json`,
//! `standing.json`): one way to read and write them.
//!
//! Missing, a file reads as empty. Unreadable (cut short, hand-edited), it is moved aside to
//! `<name>.json.bad` before anything is written over it, and the error is logged: the user's
//! standing orders or thread are never lost in silence.

use anyhow::Result;
use serde::{Serialize, de::DeserializeOwned};
use std::path::Path;

/// The file as written; missing, the default; unreadable, the default and the file kept aside.
pub fn load<T: DeserializeOwned + Default>(file: &Path) -> T {
    let raw = match std::fs::read(file) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            tracing::warn!("assistant: {} not read: {e}", file.display());
            return T::default();
        }
    };
    match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(e) => {
            let aside = file.with_extension("json.bad");
            tracing::warn!("assistant: {} unreadable ({e}), kept as {}", file.display(), aside.display());
            if let Err(e) = std::fs::rename(file, &aside) {
                tracing::warn!("assistant: {} not kept aside: {e}", file.display());
            }
            T::default()
        }
    }
}

/// Written whole, through a temporary file renamed over it (never half a file).
pub fn save<T: Serialize>(file: &Path, value: &T) -> Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&tmp, file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_file_is_kept_aside_not_lost() {
        let dir = std::env::temp_dir().join(format!("prism-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("standing.json");
        std::fs::write(&file, "{ cut").unwrap();
        let read: Vec<u32> = load(&file);
        assert!(read.is_empty());
        assert_eq!(std::fs::read_to_string(dir.join("standing.json.bad")).unwrap(), "{ cut");
        save(&file, &vec![1u32]).unwrap();
        assert_eq!(load::<Vec<u32>>(&file), vec![1]);
        assert_eq!(load::<Vec<u32>>(&dir.join("none.json")), Vec::<u32>::new());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
