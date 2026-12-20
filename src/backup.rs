//! Copie de sauvegarde : un seul fichier, que l'on range où l'on veut et que l'on relit plus tard.

use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

const FORMAT: u32 = 1;
/// Bien au-delà de ce que l'application peut enregistrer.
const LIMIT: u64 = 200 << 20;

#[derive(Serialize)]
struct Out<'a> {
    app: &'a str,
    format: u32,
    at: i64,
    data: &'a Store,
}

#[derive(Deserialize)]
struct Head {
    app: String,
    format: u32,
}

#[derive(Deserialize)]
pub struct Backup {
    pub at: i64,
    pub data: Store,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// Le fichier ne s'ouvre pas.
    Unreadable,
    /// Ce n'est pas une sauvegarde de cette application, ou elle est abîmée.
    Foreign,
    /// Faite par une version plus récente.
    Newer,
}

/// Écrit la copie, puis la relit : une sauvegarde qui ne se relit pas ne sert à rien.
pub fn write(path: &Path, store: &Store, at: i64) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(&Out { app: crate::APP_NAME, format: FORMAT, at, data: store })?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    if std::fs::read(path)? != bytes {
        return Err(std::io::Error::other("relecture"));
    }
    Ok(())
}

pub fn read(path: &Path) -> Result<Backup, Problem> {
    let size = std::fs::metadata(path).map_err(|_| Problem::Unreadable)?.len();
    if size > LIMIT {
        return Err(Problem::Foreign);
    }
    let bytes = std::fs::read(path).map_err(|_| Problem::Unreadable)?;
    let head: Head = serde_json::from_slice(&bytes).map_err(|_| Problem::Foreign)?;
    if head.app != crate::APP_NAME {
        return Err(Problem::Foreign);
    }
    if head.format > FORMAT {
        return Err(Problem::Newer);
    }
    let mut backup: Backup = serde_json::from_slice(&bytes).map_err(|_| Problem::Foreign)?;
    backup.data.clean();
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_reads_back_and_other_files_are_refused() {
        let folder = std::env::temp_dir().join(format!("companion-backup-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("copie.json");
        assert_eq!(read(&path).err(), Some(Problem::Unreadable));

        let mut store = Store::default();
        store.history(&[7; 32]).receive("#Public".into(), Some("Léa".into()), "Salut 🌲".into(), 10, 20, None, None);
        write(&path, &store, 1234).unwrap();
        let mut back = read(&path).unwrap();
        assert_eq!((back.at, back.data.history(&[7; 32]).messages[0].text.as_str()), (1234, "Salut 🌲"));

        let whole = std::fs::read_to_string(&path).unwrap();
        for (text, problem) in [
            ("{}".to_owned(), Problem::Foreign),
            ("une photo".into(), Problem::Foreign),
            (whole[..whole.len() - 9].into(), Problem::Foreign),
            (whole.replace(crate::APP_NAME, "Autre"), Problem::Foreign),
            (whole.replace("\"format\":1", "\"format\":2"), Problem::Newer),
        ] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(read(&path).err(), Some(problem));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
