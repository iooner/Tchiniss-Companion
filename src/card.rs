//! Lecture d'un contact partagé en texte : lien `meshcore://`, morceau de ce lien, clé seule ou annonce complète.
//! Le texte a souvent été copié de travers. On en tire ce qui est sûr, et la personne vérifie le reste.

use crate::protocol::{parse, Carried, Contact, Frame, Key, NodeKind, Packet};

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub key: Key,
    /// Vide si le texte n'en donne pas.
    pub name: String,
    pub kind: Option<NodeKind>,
    pub position: Option<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// Rien qui ressemble à une clé.
    NoKey,
    /// Nombre de caractères manquants.
    Short(usize),
    Long,
    /// Lien de canal, pas de contact.
    Channel,
}

/// Une clé publique s'écrit avec 64 caractères hexadécimaux.
const DIGITS: usize = 64;
/// En dessous, une suite de lettres peut être un mot ordinaire.
const LOOKS_LIKE_A_KEY: usize = 16;

pub fn read(text: &str) -> Result<Card, Problem> {
    let mut text = text.trim().replace("&amp;", "&");
    if !text.contains('=') && text.to_ascii_lowercase().contains("%3d") {
        text = decode(&text);
    }
    // Même longueur en octets : les positions valent pour les deux.
    let lower = text.to_ascii_lowercase();
    if lower.contains("channel/add") {
        return Err(Problem::Channel);
    }

    let named = lower.find("key=").map(|at| (at, &lower[at + 4..]));
    let found = match named {
        Some((_, rest)) => digits(rest, DIGITS),
        None => bare_key(&lower).ok_or(Problem::NoKey)?,
    };
    if let Some(card) = named.is_none().then(|| advert(&lower)).flatten() {
        return Ok(card);
    }
    let key = match found.len() {
        DIGITS => key_from(&found).ok_or(Problem::NoKey)?,
        0 => return Err(Problem::NoKey),
        n if n < DIGITS => return Err(Problem::Short(DIGITS - n)),
        _ => return Err(Problem::Long),
    };

    let name = match value(&text, &lower, "name") {
        Some(raw) => name_in(raw),
        None => named.and_then(|(at, _)| cut_name(&text[..at])).unwrap_or_default(),
    };
    let kind = value(&text, &lower, "type").and_then(|v| v.trim_start().chars().next()?.to_digit(10));
    let kind = kind.map(|n| NodeKind::from_byte(n as u8)).filter(|k| *k != NodeKind::Unknown);
    Ok(Card { key, name, kind, position: None })
}

/// Ce qui suit `nom=`, pourvu que ce soit bien le début d'un mot.
fn value<'a>(text: &'a str, lower: &str, name: &str) -> Option<&'a str> {
    let wanted = format!("{name}=");
    let whole = |at: usize| !lower[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
    lower.match_indices(&wanted).find(|(at, _)| whole(*at)).map(|(at, _)| &text[at + wanted.len()..])
}

/// Le nom s'arrête au paramètre suivant. En fin de lien, il s'arrête avec le lien.
fn name_in(raw: &str) -> String {
    let line = raw.split(['\n', '\r', '"', '<', '>']).next().unwrap_or_default();
    let name = match line.split_once('&') {
        Some((name, _)) => name,
        None if line.contains('%') => line.split_whitespace().next().unwrap_or_default(),
        None => line,
    };
    clean(name)
}

/// Lien copié sans son début : `ibaud&public_key=…` laisse quand même la fin du nom.
fn cut_name(before: &str) -> Option<String> {
    let before = before.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let part = before.strip_suffix('&')?.rsplit('&').next()?;
    let part = match part.split_once('=') {
        Some((left, right)) if "name".ends_with(left.to_ascii_lowercase().as_str()) => right,
        Some(_) => return None,
        None => part.rsplit(['?', '/', '\n']).next()?,
    };
    Some(clean(part))
}

fn clean(name: &str) -> String {
    let name = decode(&name.replace('+', " "));
    name.chars().filter(|c| !c.is_control() && *c != char::REPLACEMENT_CHARACTER).collect::<String>().trim().to_owned()
}

/// Remplace les `%xx`. Un code coupé en deux est laissé de côté.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let code = bytes.get(i + 1..i + 3).and_then(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None if i + 3 > bytes.len() => break,
            None => {
                out.push(b'%');
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Chiffres hexadécimaux au début du texte. Une clé coupée par des espaces ou des retours à la ligne
/// est recollée, tant que le morceau suivant est lui aussi entièrement hexadécimal.
fn digits(text: &str, enough: usize) -> String {
    let mut all = String::new();
    for piece in text.split(|c: char| c.is_whitespace() || c == ':' || c == '-').filter(|p| !p.is_empty()) {
        let end = piece.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(piece.len());
        // « …e2&type=1 » termine la clé ; « bonjour » n'en fait pas partie.
        let ends_here = end < piece.len();
        if ends_here && !all.is_empty() && piece[end..].starts_with(|c: char| c.is_alphanumeric()) {
            break;
        }
        all.push_str(&piece[..end]);
        if ends_here || all.len() >= enough {
            break;
        }
    }
    all
}

/// La plus longue suite qui ressemble à une clé, sans rien qui l'annonce.
fn bare_key(lower: &str) -> Option<String> {
    let starts = lower.char_indices().filter(|(i, c)| c.is_ascii_hexdigit() && !lower[..*i].ends_with(|c: char| c.is_alphanumeric()));
    let found = starts.map(|(i, _)| digits(&lower[i..], DIGITS)).filter(|d| d.len() >= LOOKS_LIKE_A_KEY);
    // À longueur égale, la première : une suite plus loin n'en serait qu'un morceau.
    found.reduce(|best, next| if next.len() == DIGITS && best.len() != DIGITS || (best.len() != DIGITS && next.len() > best.len()) { next } else { best })
}

fn bytes_from(digits: &str) -> Option<Vec<u8>> {
    (0..digits.len()).step_by(2).map(|i| u8::from_str_radix(digits.get(i..i + 2)?, 16).ok()).collect()
}

pub fn key_from(digits: &str) -> Option<Key> {
    bytes_from(digits)?.try_into().ok()
}

/// `meshcore://` suivi d'une annonce radio complète, telle que le module sait l'exporter.
fn advert(lower: &str) -> Option<Card> {
    let start = lower.find("://").map_or(0, |at| at + 3);
    let raw = bytes_from(&digits(&lower[start..], usize::MAX))?;
    let Some(Frame::Heard(packet)) = parse(&[&[0x88, 0, 0][..], &raw].concat()) else { return None };
    announced(&packet).map(|(card, _)| card)
}

/// Contenu d'une annonce radio, avec sa date à l'horloge de l'émetteur.
pub fn announced(packet: &Packet) -> Option<(Card, u32)> {
    if packet.kind != Carried::Advert {
        return None;
    }
    // Clé, date, signature, puis ce que la station dit d'elle-même.
    let key = packet.payload.get(..32)?.try_into().ok()?;
    let at = u32::from_le_bytes(packet.payload.get(32..36)?.try_into().ok()?);
    let about = packet.payload.get(SIGNED_FROM..)?;
    let flags = *about.first()?;
    let mut rest = &about[1..];
    let mut take = |present: bool, n: usize| -> Option<&[u8]> {
        let (head, tail) = rest.split_at_checked(if present { n } else { 0 })?;
        rest = tail;
        Some(head)
    };
    let place = take(flags & 0x10 != 0, 8)?;
    take(flags & 0x20 != 0, 2)?;
    take(flags & 0x40 != 0, 2)?;
    let name = if flags & 0x80 != 0 { String::from_utf8_lossy(rest).into_owned() } else { String::new() };
    let number = |at: usize| Some(i32::from_le_bytes(place.get(at..at + 4)?.try_into().ok()?) as f64 / 1e6);
    let kind = Some(NodeKind::from_byte(flags & 0x0F)).filter(|k| *k != NodeKind::Unknown);
    let card = Card { key, name: clean(&name.replace('%', "%25").replace('+', "%2b")), kind, position: number(0).zip(number(4)).filter(|at| *at != (0.0, 0.0)) };
    Some((card, at))
}

/// Clé, date et signature occupent le début d'une annonce.
const SIGNED_FROM: usize = 32 + 4 + 64;

/// L'annonce a bien été signée avec la clé qu'elle porte : le module fait la même vérification.
pub fn authentic(packet: &Packet) -> bool {
    use aws_lc_rs::signature::{UnparsedPublicKey, ED25519};
    let Some((head, about)) = packet.payload.split_at_checked(SIGNED_FROM) else { return false };
    // Le micrologiciel ne signe et ne vérifie que les 32 premiers octets de la description.
    let signed = [&head[..36], &about[..about.len().min(32)]].concat();
    UnparsedPublicKey::new(&ED25519, &head[..32]).verify(&signed, &head[36..]).is_ok()
}

/// Le module garde 31 octets d'un nom.
pub const NAME_LIMIT: usize = 31;

impl Card {
    pub fn contact(&self, name: &str, kind: NodeKind, now: u32) -> Contact {
        Contact::by_hand(&self.key, kind, name, self.position, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Inventée : elle ne désigne aucun module.
    const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const NAME: &str = "%f0%9f%87%a7%f0%9f%87%aaBalcon.exemple.be";

    fn card(name: &str, kind: Option<NodeKind>) -> Result<Card, Problem> {
        Ok(Card { key: key_from(KEY).unwrap(), name: name.into(), kind, position: None })
    }

    #[test]
    fn a_whole_link_gives_everything() {
        let wanted = card("🇧🇪Balcon.exemple.be", Some(NodeKind::Chat));
        assert_eq!(read(&format!("meshcore://contact/add?name={NAME}&public_key={KEY}&type=1")), wanted);
        assert_eq!(read(&format!("  Voici : meshcore://contact/add?type=1&amp;public_key={}&amp;name={NAME} à bientôt", KEY.to_uppercase())), wanted);
        assert_eq!(read(&format!("meshcore%3A%2F%2Fcontact%2Fadd%3Fname%3DRelais%26public_key%3D{KEY}%26type%3D2")), card("Relais", Some(NodeKind::Repeater)));
    }

    #[test]
    fn a_piece_of_a_link_is_enough_while_the_key_is_whole() {
        let kind = Some(NodeKind::Chat);
        assert_eq!(read(&format!("contact/add?name={NAME}&public_key={KEY}&type=1")), card("🇧🇪Balcon.exemple.be", kind));
        assert_eq!(read(&format!("name=Jo+et+Lou&public_key={KEY}")), card("Jo et Lou", None));
        // Début coupé au milieu du nom, puis au milieu d'un emoji, puis au milieu du mot « public_key ».
        assert_eq!(read(&format!("con.exemple.be&public_key={KEY}&type=1")), card("con.exemple.be", kind));
        assert_eq!(read(&format!("7%a7%f0%9f%87%aaBalcon&public_key={KEY}&type=1")), card("7🇪Balcon", kind));
        assert_eq!(read(&format!("me=Balcon&public_key={KEY}")), card("Balcon", None));
        assert_eq!(read(&format!("blic_key={KEY}&type=3")), card("", Some(NodeKind::Room)));
        assert_eq!(read(&format!("contact/add?public_key={KEY}&ty")), card("", None));
        // Une clé seule, un texte autour, des morceaux.
        assert_eq!(read(KEY), card("", None));
        assert_eq!(read(&format!("ma clé : {KEY}, merci")), card("", None));
        assert_eq!(read(&format!("{}\n{} de moi", &KEY[..40], &KEY[40..])), card("", None));
        assert_eq!(read(&KEY.as_bytes().chunks(8).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(" ")), card("", None));
    }

    #[test]
    fn what_is_missing_is_told_instead_of_guessed() {
        assert_eq!(read(&format!("meshcore://contact/add?name=A&public_key={}&type=1", &KEY[..60])), Err(Problem::Short(4)));
        assert_eq!(read(&format!("{}&type=1", &KEY[10..])), Err(Problem::Short(10)));
        assert_eq!(read(&format!("public_key={KEY}ab")), Err(Problem::Long));
        assert_eq!(read(&format!("{KEY}ab")), Err(Problem::Long));
        assert_eq!(read("meshcore://channel/add?name=Public&secret=8b3387e9c5cdea6ac9e5edbaa115cd72"), Err(Problem::Channel));
        for text in ["", "bonjour", "name=Balcon&type=1", "public_key=", "facade decade", "%", "%f", "é=é&key=é", "meshcore://"] {
            assert_eq!(read(text), Err(Problem::NoKey), "{text}");
        }
    }

    #[test]
    fn an_exported_advert_is_understood() {
        let mut raw = vec![0x11, 0x00];
        raw.extend_from_slice(&key_from(KEY).unwrap());
        raw.extend_from_slice(&[9; 4 + 64]);
        raw.push(0x92);
        raw.extend_from_slice(&50_640_000i32.to_le_bytes());
        raw.extend_from_slice(&5_570_000i32.to_le_bytes());
        raw.extend_from_slice("Relais 100 % + é".as_bytes());
        let wanted = Card { key: key_from(KEY).unwrap(), name: "Relais 100 % + é".into(), kind: Some(NodeKind::Repeater), position: Some((50.64, 5.57)) };
        assert_eq!(read(&format!("meshcore://{}", crate::protocol::hex(&raw))), Ok(wanted));
    }

    #[test]
    fn only_adverts_signed_with_their_own_key_are_trusted() {
        let Some(Frame::Heard(packet)) = parse(&crate::sim::advert_of_luc(1_700_000_000)) else { panic!() };
        let (card, at) = announced(&packet).unwrap();
        assert_eq!((card.name.as_str(), card.kind, at, card.key), ("Luc", Some(NodeKind::Chat), 1_700_000_000, crate::sim::key_of("Luc")));
        assert!(authentic(&packet));
        for i in [0, 33, 40, 101] {
            let mut forged = packet.clone();
            forged.payload[i] ^= 1;
            assert!(!authentic(&forged), "octet {i}");
        }
    }

    #[test]
    fn the_saved_contact_says_the_same_thing() {
        let contact = card("🇧🇪Balcon", Some(NodeKind::Chat)).unwrap().contact("🇧🇪Balcon", NodeKind::Chat, 1_700_000_000);
        assert_eq!((contact.name.as_str(), contact.kind, contact.hops, contact.advert_at), ("🇧🇪Balcon", NodeKind::Chat, None, 0));
        assert_eq!(contact.body.len(), crate::protocol::CONTACT_BODY);
        assert_eq!(crate::protocol::parse_contact(&contact.body), Some(contact));
    }
}
