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
    /// Lien de contact, pas de canal.
    Contact,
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

/// Au plus `limit` octets, sans couper une lettre.
pub fn shortened(text: &str, limit: usize) -> &str {
    let mut end = text.len().min(limit);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Canal tiré d'un lien `meshcore://channel/add`, ou d'une clé seule. Le nom est vide si le texte n'en donne pas.
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelCard {
    pub name: String,
    pub secret: [u8; 16],
}

/// Une clé de canal s'écrit avec 32 caractères hexadécimaux, ou 24 en base64.
pub fn read_channel(text: &str) -> Result<ChannelCard, Problem> {
    let mut text = text.trim().replace("&amp;", "&");
    if !text.contains('=') && text.to_ascii_lowercase().contains("%3d") {
        text = decode(&text);
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("contact/add") || lower.contains("public_key") {
        return Err(Problem::Contact);
    }
    let name = value(&text, &lower, "name").map(name_in).unwrap_or_default();
    let raw = value(&text, &lower, "secret").map_or(text.as_str(), |v| v.split(['&', ' ', '\n']).next().unwrap_or_default());
    let found = digits(&raw.to_ascii_lowercase(), 32);
    if found.len() == 32 {
        let mut secret = [0; 16];
        for (i, byte) in secret.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&found[i * 2..i * 2 + 2], 16).map_err(|_| Problem::NoKey)?;
        }
        return Ok(ChannelCard { name, secret });
    }
    if let Some(secret) = base64(raw.trim()).and_then(|b| <[u8; 16]>::try_from(b).ok()) {
        return Ok(ChannelCard { name, secret });
    }
    // Quelques lettres de a à f dans un mot ne font pas une clé commencée, sauf après « secret= ».
    let started = value(&text, &lower, "secret").is_some() || found.len() >= 16;
    match found.len() {
        0 => Err(Problem::NoKey),
        _ if !started => Err(Problem::NoKey),
        n if n < 32 => Err(Problem::Short(32 - n)),
        _ => Err(Problem::Long),
    }
}

fn base64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let text = text.trim_end_matches('=');
    if text.len() < 22 {
        return None;
    }
    let mut out = vec![];
    let (mut bits, mut count) = (0u32, 0);
    for c in text.bytes() {
        bits = bits << 6 | ALPHABET.iter().position(|a| *a == c)? as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

/// Clé du canal « Public », la même sur tous les modules MeshCore.
pub const PUBLIC_SECRET: [u8; 16] = [0x8b, 0x33, 0x87, 0xe9, 0xc5, 0xcd, 0xea, 0x6a, 0xc9, 0xe5, 0xed, 0xba, 0xa1, 0x15, 0xcd, 0x72];

/// Nom écrit pour un lien : lettres et chiffres tels quels, le reste encodé.
fn encoded(name: &str) -> String {
    name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Lien à partager, compris par les applications MeshCore.
pub fn channel_link(name: &str, secret: &[u8; 16]) -> String {
    format!("meshcore://channel/add?name={}&secret={}", encoded(name), crate::protocol::hex(secret))
}

/// Lien d'un contact, comme celui que montrent les applications MeshCore.
pub fn contact_link(name: &str, key: &Key, kind: NodeKind) -> String {
    format!("meshcore://contact/add?name={}&public_key={}&type={}", encoded(name), crate::protocol::hex(key), kind.byte())
}

/// Les canaux publics par nom, comme `#randonnee`, ont pour clé le début de l'empreinte de leur nom.
pub fn hashtag_secret(name: &str) -> [u8; 16] {
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, name.as_bytes());
    digest.as_ref()[..16].try_into().expect("16 octets")
}

/// Un lien d'une liste collée d'un coup.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Contact(Card),
    Channel(ChannelCard),
}

/// Chaque lien `meshcore://` d'un texte, dans l'ordre. Un lien illisible donne ce qui l'empêche d'être lu.
pub fn read_links(text: &str) -> Vec<Result<Link, Problem>> {
    // Même longueur en octets : les positions valent pour les deux.
    let lower = text.to_ascii_lowercase();
    let starts: Vec<usize> = lower.match_indices("meshcore://").map(|(at, _)| at).collect();
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&start, end)| {
            let piece = &text[start..end];
            if piece.to_ascii_lowercase().contains("channel/add") {
                read_channel(piece).map(Link::Channel)
            } else {
                read(piece).map(Link::Contact)
            }
        })
        .collect()
}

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
    fn a_pasted_list_gives_each_link() {
        let channel = channel_link("Rando vélo", &[0x11; 16]);
        let list = format!("Contacts du club :\n- meshcore://contact/add?name=Jo&public_key={KEY}&type=1\n- {channel}\nMESHCORE://contact/add?name=Coupé&public_key=0123");
        let links = read_links(&list);
        assert_eq!(links.len(), 3);
        assert_eq!(links[0], card("Jo", Some(NodeKind::Chat)).map(Link::Contact));
        assert_eq!(links[1], Ok(Link::Channel(ChannelCard { name: "Rando vélo".into(), secret: [0x11; 16] })));
        assert_eq!(links[2], Err(Problem::Short(60)));
        // Collés sans rien entre eux, ils se lisent aussi.
        assert_eq!(read_links(&format!("{channel}{channel}")).len(), 2);
        assert!(read_links(KEY).is_empty(), "une clé seule n'est pas une liste de liens");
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
    fn a_channel_is_read_from_its_link_or_its_key() {
        let public = [0x8b, 0x33, 0x87, 0xe9, 0xc5, 0xcd, 0xea, 0x6a, 0xc9, 0xe5, 0xed, 0xba, 0xa1, 0x15, 0xcd, 0x72];
        let card = |name: &str| Ok(ChannelCard { name: name.into(), secret: public });
        assert_eq!(read_channel("meshcore://channel/add?name=Public&secret=8b3387e9c5cdea6ac9e5edbaa115cd72"), card("Public"));
        assert_eq!(read_channel("8B33 87E9 C5CD EA6A C9E5 EDBA A115 CD72"), card(""));
        assert_eq!(read_channel("izOH6cXN6mrJ5e26oRXNcg=="), card(""));
        assert_eq!(read_channel(&channel_link("Rando & vélo", &public)), card("Rando & vélo"));
        assert_eq!(read_channel("secret=8b3387e9c5cdea6ac9e5edbaa115"), Err(Problem::Short(4)));
        assert_eq!(read_channel(&format!("meshcore://contact/add?name=A&public_key={KEY}")), Err(Problem::Contact));
        assert_eq!(read_channel("bonjour"), Err(Problem::NoKey));
    }

    #[test]
    fn a_contact_link_reads_back() {
        let key = key_from(KEY).unwrap();
        let link = contact_link("Balcon & co", &key, NodeKind::Repeater);
        assert_eq!(read(&link), Ok(Card { key, name: "Balcon & co".into(), kind: Some(NodeKind::Repeater), position: None }));
    }

    /// Exemple donné par la documentation du protocole.
    #[test]
    fn a_hashtag_channel_key_comes_from_its_name() {
        assert_eq!(crate::protocol::hex(&hashtag_secret("#test")), "9cd8fcf22a47333b591d96a2b848b73f");
        assert_eq!(shortened("aé", 2), "a");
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
