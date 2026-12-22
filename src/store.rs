//! Conversations et dernier module utilisé, gardés uniquement sur cet ordinateur.

use crate::protocol::{hex, Key};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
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
    /// Stations dont nous avons entendu l'annonce, par clé complète, même si le module ne les garde pas.
    #[serde(default)]
    pub stations: HashMap<String, Station>,
    /// Contacts enregistrés dans le module, par clé complète. Il reste le seul à décider de cette liste.
    #[serde(default)]
    pub contacts: HashMap<String, Saved>,
    /// Canaux vus sur le module, par clé, pour pouvoir les y remettre. Ceux supprimés depuis l'application s'en vont.
    #[serde(default)]
    pub channels: BTreeMap<String, String>,
    /// Conversations épinglées en haut de la liste.
    #[serde(default)]
    pub pinned: BTreeSet<Conv>,
    /// Conversations en sourdine : ni compteur ni pastille.
    #[serde(default)]
    pub muted: BTreeSet<Conv>,
}

/// De quoi remettre un contact dans un module, et nommer une conversation si le module l'a oublié.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub kind: u8,
    pub favourite: bool,
    pub position: Option<(f64, f64)>,
    /// Faux pour un contact que le module n'a plus, gardé tant qu'il a une conversation.
    pub here: bool,
}

/// Ce qu'une station dit d'elle-même dans son annonce.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Station {
    pub name: String,
    pub kind: u8,
    pub position: Option<(f64, f64)>,
    /// À l'horloge de la station.
    pub advert_at: u32,
    /// À la nôtre.
    pub seen: i64,
    /// Relais traversés par la première copie entendue ; vide si elle est arrivée en direct.
    #[serde(default)]
    pub relays: Option<Vec<String>>,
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

    /// Oublie tout d'une conversation supprimée.
    pub fn forget(&mut self, conv: &str) {
        self.messages.retain(|m| m.conv != conv);
        self.unread.remove(conv);
        self.pinned.remove(conv);
        self.muted.remove(conv);
    }

    /// Messages non lus qui comptent : ceux des conversations en sourdine sont lus plus tard, sans y être invité.
    pub fn unread_total(&self) -> u32 {
        self.unread.iter().filter(|(conv, _)| !self.muted.contains(*conv)).map(|(_, n)| n).sum()
    }

    pub fn last(&self, conv: &str) -> Option<&Message> {
        self.messages.iter().rev().find(|m| m.conv == conv)
    }
}

/// Ce qu'une sauvegarde a apporté.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Added {
    pub messages: usize,
    /// Messages trop anciens pour tenir dans l'historique.
    pub left_out: usize,
}

/// Le même message, dans l'historique et dans une sauvegarde.
type Same = (Conv, Option<String>, String, u32, bool);

fn same(m: &Message) -> Same {
    (m.conv.clone(), m.author.clone(), m.text.clone(), m.at, m.mine())
}

impl History {
    /// Ajoute ce qui manque ici, sans rien retirer de ce qui s'y trouve.
    fn absorb(&mut self, other: History) -> Added {
        let known: HashSet<Same> = self.messages.iter().map(same).collect();
        let talks: HashSet<Conv> = self.messages.iter().map(|m| m.conv.clone()).collect();
        let mut new: Vec<Message> = other.messages.into_iter().filter(|m| !known.contains(&same(m))).collect();
        new.sort_by_key(|m| m.seen);
        let left_out = new.len().saturating_sub(KEEP.saturating_sub(self.messages.len()));
        new.drain(..left_out);
        let added = Added { messages: new.len(), left_out };
        if !new.is_empty() {
            let first = self.next_id();
            self.messages.extend(new.into_iter().zip(first..).map(|(m, id)| Message { id, ..m }));
            self.messages.sort_by_key(|m| m.seen);
        }
        self.unread.extend(other.unread.into_iter().filter(|(conv, _)| !talks.contains(conv)));
        newest(&mut self.direct, other.direct, |h| h.at);
        newest(&mut self.tests, other.tests, |t| t.at);
        newest(&mut self.stations, other.stations, |s| s.seen);
        for (key, contact) in other.contacts {
            self.contacts.entry(key).or_insert(Saved { here: false, ..contact });
        }
        self.place = self.place.or(other.place);
        for (secret, name) in other.channels {
            self.channels.entry(secret).or_insert(name);
        }
        self.pinned.extend(other.pinned);
        self.muted.extend(other.muted);
        added
    }

    /// Retient la liste de contacts que le module vient de donner. Renvoie `true` si elle a changé.
    pub fn remember(&mut self, now: HashMap<String, Saved>) -> bool {
        let talks: HashSet<&str> = self.messages.iter().filter_map(|m| m.conv.strip_prefix('@')).collect();
        let gone = self.contacts.iter().filter(|(key, _)| !now.contains_key(*key) && key.get(..12).is_some_and(|start| talks.contains(start)));
        let mut list: HashMap<String, Saved> = gone.map(|(key, c)| (key.clone(), Saved { here: false, ..c.clone() })).collect();
        list.extend(now);
        let changed = list != self.contacts;
        self.contacts = list;
        changed
    }

    /// Le nom d'une personne que le module ne connaît plus.
    pub fn name_of(&self, conv: &str) -> Option<&str> {
        let start = conv.strip_prefix('@')?;
        self.contacts.iter().find(|(key, c)| key.starts_with(start) && !c.name.is_empty()).map(|(_, c)| c.name.as_str())
    }

    /// Écarte d'un fichier venu d'ailleurs ce que l'application n'aurait jamais écrit.
    fn clean(&mut self) {
        let hexa = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit());
        let conv = |conv: &str| conv.starts_with('#') || conv.strip_prefix('@').is_some_and(|key| key.len() == 12 && hexa(key));
        let time = |t: i64| (0..=i64::from(u32::MAX)).contains(&t);
        let place = |at: &(f64, f64)| at.0.abs() <= 90.0 && at.1.abs() <= 180.0;
        let path = |relays: &[String]| relays.iter().all(|r| hexa(r));
        self.messages.retain(|m| conv(&m.conv) && time(m.seen));
        for m in &mut self.messages {
            m.routes.retain(|r| path(&r.relays));
            m.via = m.via.take().filter(|v| !matches!(v, Via::Path(relays) if !path(relays)));
        }
        self.unread.retain(|c, _| conv(c));
        self.direct.retain(|key, h| hexa(key) && time(h.at));
        self.tests.retain(|key, t| hexa(key) && time(t.at));
        self.place = self.place.filter(place);
        self.stations.retain(|key, s| key.len() == 64 && hexa(key) && time(s.seen) && s.relays.as_deref().is_none_or(path));
        for s in self.stations.values_mut() {
            s.position = s.position.filter(place);
        }
        self.contacts.retain(|key, _| key.len() == 64 && hexa(key));
        self.channels.retain(|secret, name| secret.len() == 32 && hexa(secret) && !name.is_empty() && name.len() <= 31);
        self.pinned.retain(|c| conv(c));
        self.muted.retain(|c| conv(c));
        for c in self.contacts.values_mut() {
            c.position = c.position.filter(place);
            while c.name.len() > crate::card::NAME_LIMIT {
                c.name.pop();
            }
        }
    }
}

/// Pour chaque clé, garde ce qui a été relevé en dernier.
fn newest<T>(ours: &mut HashMap<String, T>, theirs: HashMap<String, T>, at: impl Fn(&T) -> i64) {
    for (key, value) in theirs {
        if ours.get(&key).is_none_or(|mine| at(mine) < at(&value)) {
            ours.insert(key, value);
        }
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
    /// Rien tant que la personne n'a pas choisi : on suit alors l'ordinateur.
    #[serde(default)]
    pub lang: Option<crate::lang::Lang>,
    #[serde(default)]
    pub shade: Shade,
    /// Ne plus proposer la position de l'ordinateur au lancement.
    #[serde(default)]
    pub no_place_offer: bool,
    /// Version dont les nouveautés ont déjà été vues.
    #[serde(default)]
    pub seen: Option<String>,
    /// Ne plus demander confirmation avant de quitter.
    #[serde(default)]
    pub no_quit_question: bool,
    /// Pas de notification du système pour les messages privés.
    #[serde(default)]
    pub no_notifications: bool,
    /// Notifications sans son.
    #[serde(default)]
    pub silent: bool,
    /// Ne pas renvoyer seul un message privé resté sans confirmation.
    #[serde(default)]
    pub no_auto_resend: bool,
    /// Ne pas proposer « Traduire » sous les messages.
    #[serde(default)]
    pub no_translate: bool,
    /// La personne a accepté que le texte à traduire parte chez le service de traduction. Propre à cet ordinateur.
    #[serde(default)]
    pub translate_agreed: bool,
    /// Adresse donnée au service de traduction pour une limite plus haute. Vide : aucune.
    #[serde(default)]
    pub translate_email: String,
    /// Largeur choisie pour la colonne des conversations, en points.
    #[serde(default)]
    pub side: Option<f32>,
}

/// Apparence choisie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Shade {
    #[default]
    Computer,
    Day,
    Night,
}

/// Dossier qui contient celui des données.
fn base() -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    Some(if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else {
        // Vide ou relatif, il ne compte pas, comme le prévoit la norme XDG.
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(home()?.join(".local/share")))?
    })
}

pub fn folder() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TCHINISS_DATA") {
        return Some(dir.into());
    }
    Some(current_or_old(&base()?, NAME, OLD_NAMES))
}

/// Nom du dossier des données, puis ceux qu'il a portés avant, du plus récent au plus ancien.
/// « mesh-companion » date d'avant le nom Tchiniss Companion ; sous Linux, le nom avec espace date d'avant la 1.1.6.
#[cfg(any(target_os = "macos", windows))]
const NAME: &str = crate::APP_NAME;
#[cfg(any(target_os = "macos", windows))]
const OLD_NAMES: &[&str] = &["mesh-companion"];
#[cfg(not(any(target_os = "macos", windows)))]
const NAME: &str = crate::linux::NAME;
#[cfg(not(any(target_os = "macos", windows)))]
const OLD_NAMES: &[&str] = &[crate::linux::OLD_NAME, "mesh-companion"];

/// L'ancien dossier sert encore tant qu'il n'a pas pu être renommé : les conversations restent visibles.
fn current_or_old(base: &Path, name: &str, old_names: &[&str]) -> PathBuf {
    let new = base.join(name);
    if new.exists() {
        return new;
    }
    old_names.iter().map(|old| base.join(old)).find(|old| old.is_dir()).unwrap_or(new)
}

/// Donne au dossier des conversations son nom actuel. À faire une fois, au lancement.
pub fn adopt_old_folder() {
    if std::env::var_os("TCHINISS_DATA").is_some() {
        return;
    }
    if let Some(base) = base() {
        // Sous Linux, certaines personnes ont déjà renommé le dossier à la main : les deux peuvent avoir des messages.
        adopt(&base, NAME, OLD_NAMES, cfg!(not(any(target_os = "macos", windows))));
    }
}

/// Renomme un ancien dossier, ou, si le nouveau existe déjà, y ajoute ses conversations quand `merge` le permet.
/// L'ancien dossier est alors gardé de côté, jamais effacé. Un lien posé à la main n'est pas touché.
fn adopt(base: &Path, name: &str, old_names: &[&str], merge: bool) {
    let new = base.join(name);
    for old in old_names.iter().map(|old| base.join(old)) {
        let real = std::fs::symlink_metadata(&old).is_ok_and(|m| m.is_dir());
        if !real {
            continue;
        }
        if std::fs::symlink_metadata(&new).is_err() {
            let _ = std::fs::rename(&old, &new);
            continue;
        }
        let same = std::fs::canonicalize(&old).ok().is_some_and(|o| std::fs::canonicalize(&new).ok() == Some(o));
        if merge && !same {
            merge_into(&old, &new, name);
        }
    }
}

fn merge_into(old: &Path, new: &Path, name: &str) {
    let file = old.join("conversations.json");
    if file.is_file() {
        let theirs = Store::read(&file);
        let mut ours = Store::read(&new.join("conversations.json"));
        let last = ours.last.take().or_else(|| theirs.last.clone());
        ours.absorb(theirs);
        ours.last = last;
        if ours.save_in(new).is_err() {
            return;
        }
    }
    let aside = (1..).map(|n| old.with_file_name(format!("{name}.ancien-{n}"))).find(|p| std::fs::symlink_metadata(p).is_err());
    if let Some(aside) = aside {
        let _ = std::fs::rename(old, aside);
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
        self.save_in(&folder)
    }

    fn save_in(&self, folder: &Path) -> std::io::Result<()> {
        prepare(folder)?;
        let temporary = folder.join("conversations.json.tmp");
        std::fs::write(&temporary, serde_json::to_vec(self)?)?;
        std::fs::rename(temporary, folder.join("conversations.json"))
    }

    pub fn history(&mut self, key: &Key) -> &mut History {
        self.modules.entry(hex(key)).or_default()
    }

    pub fn count(&self) -> usize {
        self.modules.values().map(|h| h.messages.len()).sum()
    }

    /// Les contacts de tous les modules, une seule fois chacun.
    pub fn contacts(&self) -> HashMap<&str, &Saved> {
        self.modules.values().flat_map(|h| &h.contacts).filter(|(_, c)| c.here).map(|(key, c)| (key.as_str(), c)).collect()
    }

    /// Les canaux de tous les modules, par clé, une seule fois chacun.
    pub fn channels(&self) -> BTreeMap<&str, &str> {
        self.modules.values().flat_map(|h| &h.channels).map(|(secret, name)| (secret.as_str(), name.as_str())).collect()
    }

    /// Les envois restés en suspens n'auront plus de réponse.
    pub fn settle(&mut self) {
        for message in self.modules.values_mut().flat_map(|h| &mut h.messages) {
            match message.status {
                Status::Sending => message.status = Status::Failed,
                Status::Sent if !message.tags.is_empty() => message.status = Status::Unconfirmed,
                _ => {}
            }
        }
    }

    /// Vérifie une sauvegarde avant de s'en servir.
    pub fn clean(&mut self) {
        self.modules.retain(|key, _| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()));
        self.modules.values_mut().for_each(History::clean);
        self.settle();
    }

    /// Ajoute le contenu d'une sauvegarde. Les réglages déjà choisis ici restent les mêmes.
    /// Le dernier module n'est pas repris : son identifiant Bluetooth change d'un ordinateur à l'autre.
    pub fn absorb(&mut self, other: Store) -> Added {
        let mut added = Added::default();
        for (key, history) in other.modules {
            let one = self.modules.entry(key).or_default().absorb(history);
            added.messages += one.messages;
            added.left_out += one.left_out;
        }
        self.lang = self.lang.or(other.lang);
        if self.shade == Shade::Computer {
            self.shade = other.shade;
        }
        self.no_place_offer |= other.no_place_offer;
        self.no_quit_question |= other.no_quit_question;
        self.no_notifications |= other.no_notifications;
        self.silent |= other.silent;
        self.no_auto_resend |= other.no_auto_resend;
        // L'accord et l'adresse pour la traduction ne viennent jamais d'une sauvegarde : ils se donnent sur chaque ordinateur.
        self.no_translate |= other.no_translate;
        self.side = self.side.or(other.side);
        added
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
        let (old, new) = (base.join(OLD_NAMES[0]), base.join(NAME));
        assert_eq!(current_or_old(&base, NAME, OLD_NAMES), new);
        prepare(&old).unwrap();
        assert_eq!(current_or_old(&base, NAME, OLD_NAMES), old);
        adopt(&base, NAME, OLD_NAMES, false);
        assert!(new.is_dir() && !old.exists());
        assert_eq!(current_or_old(&base, NAME, OLD_NAMES), new);
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Linux : dossier « Tchiniss Companion » d'avant la 1.1.6, et parfois un « tchiniss-companion » créé à la main.
    #[test]
    fn linux_data_moves_to_its_new_name_without_losing_anything() {
        let olds = &["Tchiniss Companion", "mesh-companion"];
        let base = std::env::temp_dir().join(format!("companion-donnees-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let say = |folder: &Path, text: &str, at: u32| {
            let mut store = Store::read(&folder.join("conversations.json"));
            store.history(&[1; 32]).receive("#Public".into(), None, text.into(), at, at as i64, None, None);
            store.save_in(folder).unwrap();
        };
        let texts = |folder: &Path| Store::read(&folder.join("conversations.json")).history(&[1; 32]).messages.iter().map(|m| m.text.clone()).collect::<Vec<_>>();
        let (old, new) = (base.join("Tchiniss Companion"), base.join("tchiniss-companion"));

        // Seulement l'ancien : il est renommé.
        say(&old, "un", 1);
        adopt(&base, "tchiniss-companion", olds, true);
        assert_eq!((old.exists(), texts(&new)), (false, vec!["un".to_owned()]));

        // Les deux, chacun avec ses messages : tout se retrouve dans le nouveau, l'ancien est gardé de côté.
        say(&old, "deux", 2);
        adopt(&base, "tchiniss-companion", olds, true);
        assert_eq!(texts(&new), ["un", "deux"]);
        assert!(!old.exists() && base.join("tchiniss-companion.ancien-1/conversations.json").is_file());
        adopt(&base, "tchiniss-companion", olds, true);
        assert_eq!(texts(&new), ["un", "deux"], "une seconde fois ne change rien");

        // Un lien posé à la main, de l'ancien nom vers le nouveau : rien à faire.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("tchiniss-companion", &old).unwrap();
            adopt(&base, "tchiniss-companion", olds, true);
            assert!(std::fs::symlink_metadata(&old).unwrap().file_type().is_symlink());
            assert_eq!(texts(&new), ["un", "deux"]);
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_backup_adds_what_is_missing_and_erases_nothing() {
        let key = [1; 32];
        let say = |s: &mut Store, text: &str, at: u32| s.history(&key).receive("#Public".into(), None, text.into(), at, at as i64, None, None);
        let (mut here, mut saved) = (Store::default(), Store::default());
        for (text, at) in [("un", 1), ("deux", 2), ("quatre", 4)] {
            say(&mut saved, text, at);
        }
        for (text, at) in [("deux", 2), ("trois", 3)] {
            say(&mut here, text, at);
        }
        let mine = here.history(&key).messages[1].id;
        (here.shade, saved.shade, saved.lang) = (Shade::Night, Shade::Day, Some(crate::lang::Lang::English));
        let bytes = serde_json::to_vec(&saved).unwrap();
        assert_eq!(here.absorb(saved), Added { messages: 2, left_out: 0 });
        let texts = |s: &mut Store| s.history(&key).messages.iter().map(|m| m.text.clone()).collect::<Vec<_>>();
        assert_eq!(texts(&mut here), ["un", "deux", "trois", "quatre"]);
        assert_eq!(here.history(&key).messages.iter().find(|m| m.id == mine).unwrap().text, "trois");
        assert_eq!(here.history(&key).messages.iter().map(|m| m.id).collect::<HashSet<_>>().len(), 4);
        assert_eq!((here.shade, here.lang), (Shade::Night, Some(crate::lang::Lang::English)));
        // Une seconde fois ne change plus rien.
        assert_eq!(here.absorb(serde_json::from_slice(&bytes).unwrap()), Added::default());
    }

    #[test]
    fn contacts_follow_the_module_but_conversations_keep_their_names() {
        let saved = |name: &str| Saved { name: name.into(), kind: 1, favourite: false, position: None, here: true };
        let (written, silent) = (hex(&[0xAA; 32]), hex(&[0xBB; 32]));
        let mut s = Store::default();
        let h = s.history(&[1; 32]);
        h.receive(direct_conv(&[0xAA; 32]), None, "Salut".into(), 1, 1, None, None);
        let both: HashMap<_, _> = [(written.clone(), saved("Pierre")), (silent.clone(), saved("Paul"))].into();
        assert!(h.remember(both.clone()) && !h.remember(both));
        assert_eq!(s.contacts().len(), 2);
        // Le module les a oubliés tous les deux.
        let h = s.history(&[1; 32]);
        assert!(h.remember(HashMap::new()) && !h.contacts.contains_key(&silent));
        assert_eq!(h.name_of(&direct_conv(&[0xAA; 32])), Some("Pierre"));
        assert!(s.contacts().is_empty());
    }

    #[test]
    fn a_full_history_keeps_its_own_messages() {
        let key = [1; 32];
        let (mut here, mut saved) = (Store::default(), Store::default());
        for at in 0..KEEP as u32 - 1 {
            here.history(&key).receive("#Public".into(), None, "ici".into(), at, at as i64, None, None);
        }
        for at in 0..3 {
            saved.history(&key).receive("#Public".into(), None, "copie".into(), at, at as i64, None, None);
        }
        assert_eq!(here.absorb(saved), Added { messages: 1, left_out: 2 });
        let count = |text: &str| here.modules[&hex(&key)].messages.iter().filter(|m| m.text == text).count();
        assert_eq!((count("ici"), count("copie")), (KEEP - 1, 1));
    }

    #[test]
    fn a_backup_is_cleaned_before_use() {
        let mut s = Store::default();
        let h = s.history(&[1; 32]);
        for conv in ["", "@é", "@0011", "#Public", "@001122334455"] {
            h.receive(conv.into(), None, "x".into(), 1, 2, None, None);
        }
        h.receive("#Public".into(), None, "y".into(), 1, i64::MIN, None, None);
        h.messages[3].status = Status::Sending;
        h.place = Some((500.0, 0.0));
        s.modules.insert("zz".into(), History::default());
        s.clean();
        let h = &s.modules[&hex(&[1; 32])];
        assert_eq!(h.messages.iter().map(|m| (m.conv.as_str(), m.status)).collect::<Vec<_>>(), [("#Public", Status::Failed), ("@001122334455", Status::Received)]);
        assert!(h.place.is_none() && s.modules.len() == 1);
    }

    #[test]
    fn history_survives_a_round_trip() {
        let mut s = Store::default();
        s.history(&[1; 32]).receive("@00".into(), None, "é".into(), 1, 2, Some(3), None);
        let mut back: Store = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(back.history(&[1; 32]).messages[0].hops, Some(3));
    }
}
