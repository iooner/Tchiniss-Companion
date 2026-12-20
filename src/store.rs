//! Conversations et dernier module utilisé, gardés uniquement sur cet ordinateur.

use crate::protocol::{hex, Key};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const KEEP: usize = 3000;

/// `#nom` pour un canal, `@préfixe` pour une personne.
pub type Conv = String;

pub fn channel_conv(name: &str) -> Conv {
    format!("#{name}")
}

pub fn direct_conv(prefix: &[u8]) -> Conv {
    format!("@{}", hex(&prefix[..6]))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Received,
    Sending,
    Sent,
    Delivered,
    /// Aucun accusé de réception dans le délai annoncé par le module.
    Unconfirmed,
    Failed,
}

/// Une copie d'un message entendue par le module, avec les relais qu'elle a traversés.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub relays: Vec<String>,
    pub flood: bool,
    pub snr: f32,
    pub rssi: i16,
}

/// Comment le module a envoyé un de nos messages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Via {
    Flood,
    Path(Vec<String>),
}

/// Dernière fois qu'une station a été captée sans intermédiaire.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    pub at: i64,
    pub snr: f32,
    pub rssi: i16,
}

/// Résultat du dernier test d'une liaison : le signal relevé par le relais, ou rien s'il n'a pas répondu.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinkTest {
    pub at: i64,
    pub snr: Option<f32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Message {
    pub id: u64,
    pub conv: Conv,
    pub status: Status,
    #[serde(default)]
    pub author: Option<String>,
    pub text: String,
    /// Horodatage transmis avec le message.
    pub at: u32,
    /// Moment où cet ordinateur l'a vu : sert à l'ordre et à l'affichage.
    pub seen: i64,
    #[serde(default)]
    pub hops: Option<u8>,
    #[serde(default)]
    pub tags: Vec<u32>,
    #[serde(default)]
    pub attempt: u8,
    #[serde(default)]
    pub snr: Option<f32>,
    #[serde(default)]
    pub routes: Vec<Route>,
    /// Empreinte du paquet radio qui a porté ce message.
    #[serde(default)]
    pub packet: Option<u64>,
    #[serde(default)]
    pub via: Option<Via>,
    #[serde(default)]
    pub trip_ms: Option<u32>,
}

impl Message {
    pub fn mine(&self) -> bool {
        self.status != Status::Received
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub unread: HashMap<Conv, u32>,
    /// Stations captées en direct, par début de clé.
    #[serde(default)]
    pub direct: HashMap<String, Heard>,
    #[serde(default)]
    pub tests: HashMap<String, LinkTest>,
    /// Position du module indiquée sur la carte. Elle n'est jamais envoyée.
    #[serde(default)]
    pub place: Option<(f64, f64)>,
}

impl History {
    pub fn next_id(&self) -> u64 {
        self.messages.iter().map(|m| m.id).max().unwrap_or(0) + 1
    }

    /// Ajoute un message reçu. Renvoie `false` si c'est une répétition du réseau.
    #[allow(clippy::too_many_arguments)]
    pub fn receive(&mut self, conv: Conv, author: Option<String>, text: String, at: u32, seen: i64, hops: Option<u8>, snr: Option<f32>) -> bool {
        let known = self.messages.iter().rev().take(400).any(|m| !m.mine() && m.at == at && m.conv == conv && m.text == text && m.author == author);
        if known {
            return false;
        }
        let id = self.next_id();
        self.messages.push(Message { id, conv, author, text, at, seen, hops, snr, ..Default::default() });
        if self.messages.len() > KEEP {
            self.messages.drain(..self.messages.len() - KEEP);
        }
        true
    }

    pub fn last(&self, conv: &str) -> Option<&Message> {
        self.messages.iter().rev().find(|m| m.conv == conv)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct KnownModule {
    pub id: String,
    pub name: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub last: Option<KnownModule>,
    /// Un historique par identité de module.
    #[serde(default)]
    pub modules: HashMap<String, History>,
}

pub fn folder() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TCHINISS_DATA") {
        return Some(dir.into());
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(home()?.join(".local/share")))?
    };
    Some(current_or_old(&base))
}

/// Premier nom du dossier, avant que l'application ne s'appelle Tchiniss Companion.
const OLD_FOLDER: &str = "mesh-companion";

/// L'ancien dossier sert encore tant qu'il n'a pas pu être renommé : les conversations restent visibles.
fn current_or_old(base: &Path) -> PathBuf {
    let (new, old) = (base.join(crate::APP_NAME), base.join(OLD_FOLDER));
    if !new.exists() && old.exists() {
        old
    } else {
        new
    }
}

/// Donne au dossier des conversations le nom de l'application. À faire une fois, au lancement.
pub fn adopt_old_folder() {
    if let Some(old) = folder().filter(|f| f.ends_with(OLD_FOLDER)) {
        let _ = std::fs::rename(&old, old.with_file_name(crate::APP_NAME));
    }
}

/// Crée le dossier et le réserve à la personne : les conversations y sont en clair.
pub fn prepare(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

impl Store {
    pub fn load() -> Self {
        let Some(path) = folder().map(|f| f.join("conversations.json")) else { return Self::default() };
        Self::read(&path)
    }

    fn read(path: &Path) -> Self {
        let read = match std::fs::read(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            read => read.ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()),
        };
        read.unwrap_or_else(|| {
            // Fichier illisible : on le met de côté, sous un nom libre, plutôt que de l'écraser.
            let aside = (1..).map(|n| path.with_extension(format!("illisible-{n}.json"))).find(|p| !p.exists());
            if let Some(aside) = aside {
                let _ = std::fs::rename(path, aside);
            }
            Self::default()
        })
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(folder) = folder() else { return Ok(()) };
        prepare(&folder)?;
        let temporary = folder.join("conversations.json.tmp");
        std::fs::write(&temporary, serde_json::to_vec(self)?)?;
        std::fs::rename(temporary, folder.join("conversations.json"))
    }

    pub fn history(&mut self, key: &Key) -> &mut History {
        self.modules.entry(hex(key)).or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_radio_messages_are_kept_once() {
        let mut h = History::default();
        let mut add = |text: &str, at| h.receive("#Public".into(), Some("Léa".into()), text.into(), at, 0, None, None);
        assert!(add("Salut", 10));
        assert!(!add("Salut", 10));
        assert!(add("Salut", 11));
        assert_eq!(h.messages.len(), 2);
    }

    #[test]
    fn an_unreadable_file_is_set_aside_every_time() {
        let folder = std::env::temp_dir().join(format!("companion-test-{}", std::process::id()));
        prepare(&folder).unwrap();
        let path = folder.join("conversations.json");
        for text in ["abîmé une fois", "abîmé deux fois"] {
            std::fs::write(&path, text).unwrap();
            assert!(Store::read(&path).modules.is_empty() && !path.exists());
        }
        let kept = |n: u8| std::fs::read_to_string(folder.join(format!("conversations.illisible-{n}.json"))).unwrap();
        assert_eq!((kept(1).as_str(), kept(2).as_str()), ("abîmé une fois", "abîmé deux fois"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_old_folder_is_used_until_it_is_renamed() {
        let base = std::env::temp_dir().join(format!("companion-folder-{}", std::process::id()));
        let (old, new) = (base.join(OLD_FOLDER), base.join(crate::APP_NAME));
        assert_eq!(current_or_old(&base), new);
        prepare(&old).unwrap();
        assert_eq!(current_or_old(&base), old);
        std::fs::rename(&old, &new).unwrap();
        assert_eq!(current_or_old(&base), new);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn history_survives_a_round_trip() {
        let mut s = Store::default();
        s.history(&[1; 32]).receive("@00".into(), None, "é".into(), 1, 2, Some(3), None);
        let mut back: Store = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(back.history(&[1; 32]).messages[0].hops, Some(3));
    }
}
