//! Protocole « Companion » de MeshCore : une trame Bluetooth = un message.
//! Référence : docs/companion_protocol.md et examples/companion_radio/MyMesh.cpp (projet MeshCore).

pub const SERVICE: &str = "6e400001-b5a3-f393-e0a9-e50e24dcca9e";
pub const WRITE_CHAR: &str = "6e400002-b5a3-f393-e0a9-e50e24dcca9e";
pub const NOTIFY_CHAR: &str = "6e400003-b5a3-f393-e0a9-e50e24dcca9e";

/// Limite d'un message radio, en octets.
pub const MAX_TEXT: usize = 160;
/// Corps d'un contact : clé, type, drapeaux, chemin, nom, dates et position.
pub const CONTACT_BODY: usize = 32 + 1 + 1 + 1 + 64 + 32 + 4 + 4 + 4 + 4;

pub type Key = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Chat,
    Repeater,
    Room,
    Sensor,
    Unknown,
}

impl NodeKind {
    pub fn from_byte(b: u8) -> Self {
        match b {
            1 => Self::Chat,
            2 => Self::Repeater,
            3 => Self::Room,
            4 => Self::Sensor,
            _ => Self::Unknown,
        }
    }
    pub fn byte(self) -> u8 {
        match self {
            Self::Unknown => 0,
            Self::Chat => 1,
            Self::Repeater => 2,
            Self::Room => 3,
            Self::Sensor => 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub key: Key,
    pub kind: NodeKind,
    pub favourite: bool,
    /// Nombre de sauts du chemin connu ; `None` tant que le module n'en connaît pas.
    pub hops: Option<u8>,
    pub name: String,
    /// Date de la dernière annonce, à l'horloge de l'émetteur.
    pub advert_at: u32,
    /// Date de la dernière mise à jour, à l'horloge de notre module.
    pub updated_at: u32,
    pub position: Option<(f64, f64)>,
    /// Trame d'origine, pour pouvoir réenregistrer le contact à l'identique.
    pub body: Vec<u8>,
}

impl Contact {
    /// Contact saisi à la main. Sans date d'annonce : sinon le module prendrait les vraies pour des répétitions.
    pub fn by_hand(key: &Key, kind: NodeKind, name: &str, position: Option<(f64, f64)>, now: u32) -> Self {
        let mut body = key.to_vec();
        // Chemin inconnu : le premier message le cherchera.
        body.extend_from_slice(&[kind.byte(), 0, 0xFF]);
        body.resize(CONTACT_BODY - 12, 0);
        let (lat, lon) = position.unwrap_or_default();
        for degrees in [lat, lon] {
            body.extend_from_slice(&((degrees * 1e6).round() as i32).to_le_bytes());
        }
        body.extend_from_slice(&now.to_le_bytes());
        let blank = Self { key: *key, kind, favourite: false, hops: None, name: String::new(), advert_at: 0, updated_at: now, position, body };
        blank.relabelled(name, kind)
    }

    /// Même contact, avec la date de l'annonce qui l'a fait connaître.
    pub fn announced(mut self, at: u32) -> Self {
        if let Some(slot) = self.body.get_mut(131..135) {
            slot.copy_from_slice(&at.to_le_bytes());
            self.advert_at = at;
        }
        self
    }

    /// Même contact, sous ce nom et ce type. L'appelant a vérifié que le nom tient dans 31 octets.
    pub fn relabelled(mut self, name: &str, kind: NodeKind) -> Self {
        let mut field = [0; 32];
        field.iter_mut().zip(name.bytes().take(31)).for_each(|(slot, b)| *slot = b);
        if let Some(slot) = self.body.get_mut(99..131) {
            slot.copy_from_slice(&field);
            self.body[32] = kind.byte();
        }
        (self.name, self.kind) = (name.to_owned(), kind);
        self
    }

    pub fn favoured(mut self, favourite: bool) -> Self {
        if let Some(flags) = self.body.get_mut(33) {
            *flags = *flags & !1 | favourite as u8;
            self.favourite = favourite;
        }
        self
    }

    /// Même contact, dont le chemin est à rechercher.
    pub fn without_route(mut self) -> Self {
        if let Some(len) = self.body.get_mut(34) {
            *len = 0xFF;
            self.hops = None;
        }
        self
    }

    /// Relais du chemin enregistré sur le module, du plus proche de nous au plus proche du contact.
    pub fn route(&self) -> Option<Vec<String>> {
        let len = *self.body.get(34)?;
        if len == 0xFF {
            return None;
        }
        relays(len, self.body.get(35..99)?)
    }
}

/// Ce que transporte un paquet radio entendu par le module.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Carried {
    Channel,
    Direct,
    Advert,
    Other,
}

/// Paquet radio brut, tel que l'antenne de notre module l'a reçu.
#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    pub kind: Carried,
    /// Diffusé de relais en relais. Sinon il suit une route déjà connue, dont le module ne dit rien.
    pub flood: bool,
    /// Débuts de clé des relais traversés, dans l'ordre. Le dernier est celui que nous avons capté.
    pub relays: Vec<String>,
    pub snr: f32,
    pub rssi: i16,
    pub payload: Vec<u8>,
}

impl Packet {
    /// Identique pour toutes les copies d'un même message, quel que soit leur chemin.
    pub fn fingerprint(&self) -> u64 {
        self.payload.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3))
    }

    /// Début de clé de l'émetteur capté en direct, s'il est identifiable.
    pub fn direct_source(&self) -> Option<String> {
        match self.relays.last() {
            Some(relay) => self.flood.then(|| relay.clone()),
            None if self.kind == Carried::Advert => self.payload.get(..32).map(hex),
            None => None,
        }
    }
}

/// Les 2 bits hauts donnent la taille de chaque empreinte, les 6 bits bas leur nombre.
fn relays(len: u8, path: &[u8]) -> Option<Vec<String>> {
    let size = (len >> 6) as usize + 1;
    // Taille réservée : le micrologiciel refuse aussi ces paquets.
    if size > 3 {
        return None;
    }
    Some(path.get(..size * (len & 0x3F) as usize)?.chunks(size).map(hex).collect())
}

/// Déchiffre un message de canal : horodatage et « nom: message ».
pub fn open_channel_text(payload: &[u8], secret: &[u8; 16]) -> Option<(u32, String)> {
    use aes::cipher::{BlockCipherDecrypt, KeyInit};
    // Empreinte du canal (1 octet), contrôle (2 octets), puis des blocs de 16 octets.
    let (sealed, rest) = payload.get(3..)?.as_chunks::<16>();
    if sealed.is_empty() || !rest.is_empty() {
        return None;
    }
    let cipher = aes::Aes128::new(&(*secret).into());
    let mut clear = Vec::with_capacity(sealed.len() * 16);
    for chunk in sealed {
        let mut block = aes::Block::from(*chunk);
        cipher.decrypt_block(&mut block);
        clear.extend_from_slice(&block);
    }
    let mut r = Reader(&clear);
    let at = r.u32()?;
    (r.u8()? >> 2 == 0).then(|| (at, text(r.rest())))
}

/// Réglages que le module n'accepte que tous ensemble : on relit les autres pour n'en changer qu'un.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sharing {
    pub manual_add: u8,
    pub telemetry: u8,
    /// 0 : la position n'est pas jointe aux annonces.
    pub position: u8,
    pub multi_acks: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelfInfo {
    pub key: Key,
    pub name: String,
    pub tx_power: i8,
    pub position: Option<(f64, f64)>,
    pub sharing: Sharing,
    pub freq_khz: u32,
    pub bandwidth_hz: u32,
    pub spreading: u8,
    pub coding: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceInfo {
    pub max_channels: u8,
    pub pin: Option<u32>,
    pub model: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    Ok,
    Error(u8),
    ContactsStart(u32),
    Contact(Contact),
    ContactsEnd,
    SelfInfo(SelfInfo),
    Sent {
        flood: bool,
        tag: u32,
        timeout_ms: u32,
    },
    Direct {
        from: [u8; 6],
        hops: Option<u8>,
        kind: u8,
        signer: Option<[u8; 4]>,
        at: u32,
        text: String,
        snr: Option<f32>,
    },
    Channel {
        index: u8,
        hops: Option<u8>,
        at: u32,
        text: String,
        snr: Option<f32>,
    },
    /// Donnée binaire de canal : on la retire de la file sans l'afficher.
    ChannelData,
    NoMoreMessages,
    Time(u32),
    Battery {
        mv: u16,
        used_kb: u32,
        total_kb: u32,
    },
    DeviceInfo(DeviceInfo),
    ChannelInfo {
        index: u8,
        name: String,
        secret: [u8; 16],
    },
    Advert(Key),
    PathUpdated(Key),
    Confirmed {
        tag: u32,
        trip_ms: u32,
    },
    MessageWaiting,
    Heard(Packet),
    /// Retour d'un test : le signal relevé à chaque étape, et chez nous en dernier.
    Trace {
        tag: u32,
        snrs: Vec<f32>,
    },
    NewAdvert(Contact),
    ContactDeleted(Key),
    ContactsFull,
    Other(u8),
}

impl Frame {
    /// Notification spontanée du module, sans rapport avec la commande en cours.
    pub fn is_push(&self) -> bool {
        use Frame::*;
        match self {
            Advert(_) | PathUpdated(_) | Confirmed { .. } | MessageWaiting | Heard(_) | Trace { .. } | NewAdvert(_) | ContactDeleted(_) | ContactsFull => true,
            Other(code) => *code >= 0x80,
            _ => false,
        }
    }
}

/// Lecteur borné : renvoie `None` dès qu'il manque des octets.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Some(head)
    }
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }
    fn i32(&mut self) -> Option<i32> {
        self.array().map(i32::from_le_bytes)
    }
    fn text(&mut self, n: usize) -> Option<String> {
        self.take(n).map(text)
    }
    fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
}

fn position(lat: i32, lon: i32) -> Option<(f64, f64)> {
    let (lat, lon) = (lat as f64 / 1e6, lon as f64 / 1e6);
    let valid = (lat, lon) != (0.0, 0.0) && lat.abs() <= 90.0 && lon.abs() <= 180.0;
    valid.then_some((lat, lon))
}

/// Les 6 bits bas donnent le nombre de sauts ; 0xFF veut dire « inconnu ».
fn hops(path_len: u8) -> Option<u8> {
    (path_len != 0xFF).then_some(path_len & 0x3F)
}

fn snr(byte: u8) -> f32 {
    byte as i8 as f32 / 4.0
}

pub fn parse_contact(body: &[u8]) -> Option<Contact> {
    let mut r = Reader(body);
    let key = r.array()?;
    let kind = NodeKind::from_byte(r.u8()?);
    let favourite = r.u8()? & 1 != 0;
    let hops = hops(r.u8()?);
    r.take(64)?;
    let name = r.text(32)?;
    let advert_at = r.u32()?;
    let position = position(r.i32()?, r.i32()?);
    let updated_at = r.u32()?;
    Some(Contact { key, kind, favourite, hops, name, advert_at, updated_at, position, body: body[..CONTACT_BODY].to_vec() })
}

pub fn parse(data: &[u8]) -> Option<Frame> {
    let mut r = Reader(data);
    let code = r.u8()?;
    Some(match code {
        0x00 => Frame::Ok,
        0x01 => Frame::Error(r.u8().unwrap_or(0)),
        0x02 => Frame::ContactsStart(r.u32()?),
        0x03 => Frame::Contact(parse_contact(r.rest())?),
        0x04 => Frame::ContactsEnd,
        0x05 => {
            r.u8()?;
            let tx_power = r.u8()? as i8;
            r.u8()?;
            let key = r.array()?;
            let position = position(r.i32()?, r.i32()?);
            let [multi_acks, shared, telemetry, manual_add] = r.array()?;
            Frame::SelfInfo(SelfInfo {
                sharing: Sharing { manual_add, telemetry, position: shared, multi_acks },
                key,
                tx_power,
                position,
                freq_khz: r.u32()?,
                bandwidth_hz: r.u32()?,
                spreading: r.u8()?,
                coding: r.u8()?,
                name: text(r.rest()),
            })
        }
        0x06 => {
            let flood = r.u8()? == 1;
            Frame::Sent { flood, tag: r.u32()?, timeout_ms: r.u32()? }
        }
        0x07 | 0x10 => {
            let snr = if code == 0x10 {
                let s = snr(r.u8()?);
                r.take(2)?;
                Some(s)
            } else {
                None
            };
            let from = r.array()?;
            let hops = hops(r.u8()?);
            let kind = r.u8()?;
            let at = r.u32()?;
            let signer = if kind == 2 { Some(r.array()?) } else { None };
            Frame::Direct { from, hops, kind, signer, at, text: text(r.rest()), snr }
        }
        0x08 | 0x11 => {
            let snr = if code == 0x11 {
                let s = snr(r.u8()?);
                r.take(2)?;
                Some(s)
            } else {
                None
            };
            let index = r.u8()?;
            let hops = hops(r.u8()?);
            r.u8()?;
            Frame::Channel { index, hops, at: r.u32()?, text: text(r.rest()), snr }
        }
        0x09 => Frame::Time(r.u32()?),
        0x0A => Frame::NoMoreMessages,
        0x0C => Frame::Battery { mv: r.u16()?, used_kb: r.u32().unwrap_or(0), total_kb: r.u32().unwrap_or(0) },
        0x0D => {
            let level = r.u8()?;
            if level < 3 {
                return Some(Frame::DeviceInfo(DeviceInfo { max_channels: 8, ..Default::default() }));
            }
            r.u8()?;
            let max_channels = r.u8()?;
            let pin = Some(r.u32()?);
            r.take(12)?;
            Frame::DeviceInfo(DeviceInfo { max_channels, pin, model: r.text(40)?, version: r.text(20)? })
        }
        0x0F => Frame::Error(1),
        0x12 => Frame::ChannelInfo { index: r.u8()?, name: r.text(32)?, secret: r.array()? },
        0x1B => Frame::ChannelData,
        0x80 => Frame::Advert(r.array()?),
        0x81 => Frame::PathUpdated(r.array()?),
        0x82 => Frame::Confirmed { tag: r.u32()?, trip_ms: r.u32().unwrap_or(0) },
        0x83 => Frame::MessageWaiting,
        0x88 => parse_heard(r.rest()).unwrap_or(Frame::Other(0x88)),
        0x89 => {
            r.u8()?;
            let (len, size) = (r.u8()?, r.u8()? & 3);
            let tag = r.u32()?;
            r.take(4 + len as usize)?;
            Frame::Trace { tag, snrs: r.take((len >> size) as usize + 1)?.iter().map(|b| snr(*b)).collect() }
        }
        0x8A => Frame::NewAdvert(parse_contact(r.rest())?),
        0x8F => Frame::ContactDeleted(r.array()?),
        0x90 => Frame::ContactsFull,
        other => Frame::Other(other),
    })
}

fn parse_heard(data: &[u8]) -> Option<Frame> {
    let mut r = Reader(data);
    let snr = snr(r.u8()?);
    // Le module tronque à 8 bits : un signal sous -128 dBm ressort positif.
    let rssi = match r.u8()? as i8 as i16 {
        wrapped if wrapped > 0 => wrapped - 256,
        rssi => rssi,
    };
    let header = r.u8()?;
    let kind = match (header >> 2) & 0x0F {
        0x02 => Carried::Direct,
        0x04 => Carried::Advert,
        0x05 => Carried::Channel,
        _ => Carried::Other,
    };
    let route = header & 0x03;
    if matches!(route, 0 | 3) {
        r.take(4)?;
    }
    let len = r.u8()?;
    let path = r.take(((len >> 6) as usize + 1) * (len & 0x3F) as usize)?;
    Some(Frame::Heard(Packet { kind, flood: route < 2, relays: relays(len, path)?, snr, rssi, payload: r.rest().to_vec() }))
}

pub mod cmd {
    use super::Key;

    pub fn app_start() -> Vec<u8> {
        let mut v = vec![1, 0, 0, 0, 0, 0, 0, 0];
        v.extend_from_slice(b"mesh-desktop");
        v
    }
    pub fn device_query() -> Vec<u8> {
        vec![22, 3]
    }
    pub fn get_time() -> Vec<u8> {
        vec![5]
    }
    pub fn set_time(now: u32) -> Vec<u8> {
        with_u32(6, now)
    }
    pub fn contacts() -> Vec<u8> {
        vec![4]
    }
    pub fn contact_by_key(key: &Key) -> Vec<u8> {
        let mut v = vec![30];
        v.extend_from_slice(key);
        v
    }
    pub fn save_contact(body: &[u8]) -> Vec<u8> {
        let mut v = vec![9];
        v.extend_from_slice(body);
        v
    }
    pub fn channel(index: u8) -> Vec<u8> {
        vec![31, index]
    }
    /// Range un canal à cette place. Un nom vide et une clé nulle libèrent la place.
    pub fn set_channel(index: u8, name: &str, secret: &[u8; 16]) -> Vec<u8> {
        let mut v = vec![32, index];
        let mut field = [0u8; 32];
        let name = crate::card::shortened(name, 31);
        field[..name.len()].copy_from_slice(name.as_bytes());
        v.extend_from_slice(&field);
        v.extend_from_slice(secret);
        v
    }
    pub fn remove_contact(key: &Key) -> Vec<u8> {
        [&[15], &key[..]].concat()
    }
    pub fn next_message() -> Vec<u8> {
        vec![10]
    }
    /// Demande à un relais direct de nous répondre avec le signal auquel il nous a reçus.
    pub fn test_link(tag: u32, hash: &[u8]) -> Vec<u8> {
        let mut v = with_u32(36, tag);
        v.extend_from_slice(&[0, 0, 0, 0, (hash.len() > 1) as u8]);
        v.extend_from_slice(hash);
        v
    }
    pub fn battery() -> Vec<u8> {
        vec![20]
    }
    pub fn send_direct(key: &Key, text: &str, at: u32, attempt: u8) -> Vec<u8> {
        let mut v = vec![2, 0, attempt & 3];
        v.extend_from_slice(&at.to_le_bytes());
        v.extend_from_slice(&key[..6]);
        v.extend_from_slice(text.as_bytes());
        v
    }
    /// Oublie le chemin vers ce contact : le prochain message le cherchera dans tout le réseau.
    pub fn forget_path(key: &Key) -> Vec<u8> {
        [&[13], &key[..]].concat()
    }
    pub fn send_channel(index: u8, text: &str, at: u32) -> Vec<u8> {
        let mut v = vec![3, 0, index];
        v.extend_from_slice(&at.to_le_bytes());
        v.extend_from_slice(text.as_bytes());
        v
    }
    pub fn advert(whole_mesh: bool) -> Vec<u8> {
        vec![7, whole_mesh as u8]
    }
    pub fn set_name(name: &str) -> Vec<u8> {
        let mut v = vec![8];
        v.extend_from_slice(name.as_bytes());
        v
    }
    pub fn set_position(lat: f64, lon: f64) -> Vec<u8> {
        let mut v = vec![14];
        for angle in [lat, lon] {
            v.extend_from_slice(&((angle * 1e6).round() as i32).to_le_bytes());
        }
        v
    }
    pub fn set_sharing(s: super::Sharing) -> Vec<u8> {
        vec![38, s.manual_add, s.telemetry, s.position, s.multi_acks]
    }
    pub fn set_pin(pin: u32) -> Vec<u8> {
        with_u32(37, pin)
    }
    pub fn reboot() -> Vec<u8> {
        let mut v = vec![19];
        v.extend_from_slice(b"reboot");
        v
    }
    fn with_u32(code: u8, value: u32) -> Vec<u8> {
        let mut v = vec![code];
        v.extend_from_slice(&value.to_le_bytes());
        v
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Octets disponibles pour un message. Sur un canal, le module ajoute « nom: » devant le texte.
pub fn text_limit(channel: bool, my_name: &str) -> usize {
    let prefix = if channel { my_name.len() + 2 } else { 0 };
    (MAX_TEXT - 1).saturating_sub(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_documented_channel_slot() {
        let f = cmd::set_channel(1, "SMS", &[7; 16]);
        assert_eq!((f.len(), &f[..5], &f[34..]), (50, &[0x20, 0x01, b'S', b'M', b'S'][..], &[7; 16][..]));
        assert!(f[5..34].iter().all(|b| *b == 0));
        assert_eq!(cmd::set_channel(2, "", &[0; 16]), [&[0x20, 2][..], &[0; 48]].concat());
        // Coupé avant le 32e octet, et jamais au milieu d'une lettre.
        let long = cmd::set_channel(3, &"é".repeat(20), &[1; 16]);
        assert_eq!((&long[2..32], long[32], long[33]), ("é".repeat(15).as_bytes(), 0, 0));
        assert_eq!(cmd::remove_contact(&[9; 32]), [&[15][..], &[9; 32]].concat());
    }

    #[test]
    fn reads_documented_channel_message() {
        // Exemple V3 : SNR 10 dB, canal 1, 2 sauts.
        let mut f = vec![0x11, 40, 0, 0, 1, 2, 0];
        f.extend_from_slice(&1234567890u32.to_le_bytes());
        f.extend_from_slice("Léa: Salut".as_bytes());
        assert_eq!(parse(&f), Some(Frame::Channel { index: 1, hops: Some(2), at: 1234567890, text: "Léa: Salut".into(), snr: Some(10.0) }));
    }

    #[test]
    fn writes_documented_channel_message() {
        // « Hello » sur le canal 1 à 1234567890, tel que donné par la documentation.
        assert_eq!(cmd::send_channel(1, "Hello", 1234567890), [0x03, 0x00, 0x01, 0xD2, 0x02, 0x96, 0x49, 0x48, 0x65, 0x6C, 0x6C, 0x6F]);
    }

    #[test]
    fn signed_message_skips_the_signer() {
        let mut f = vec![0x07, 1, 2, 3, 4, 5, 6, 0xFF, 2, 0, 0, 0, 0, 9, 9, 9, 9];
        f.extend_from_slice(b"ok");
        let Some(Frame::Direct { signer, text, hops, .. }) = parse(&f) else { panic!() };
        assert_eq!((signer, text.as_str(), hops), (Some([9; 4]), "ok", None));
    }

    fn heard(bytes: &[u8]) -> Packet {
        match parse(bytes) {
            Some(Frame::Heard(packet)) => packet,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn heard_packets_name_the_station_we_really_received() {
        let mut advert = vec![0x88, 0xF6, 0xA6, 0x11, 0x00];
        advert.extend_from_slice(&[7; 40]);
        let p = heard(&advert);
        assert_eq!((p.kind, p.snr, p.rssi, p.direct_source()), (Carried::Advert, -2.5, -90, Some("07".repeat(32))));
        // Un saut : c'est le relais que nous avons capté, pas l'auteur de l'annonce.
        advert[4] = 1;
        assert_eq!(heard(&advert).direct_source().as_deref(), Some("07"));
    }

    #[test]
    fn heard_packets_handle_wide_hashes_region_codes_and_weak_signals() {
        // Canal diffusé avec codes de région, deux relais de 2 octets, -130 dBm.
        let p = heard(&[0x88, 8, 126, 0x14, 1, 2, 3, 4, 0x42, 0xAA, 0xBB, 0xCC, 0xDD, 9, 9]);
        assert_eq!((p.kind, p.flood, p.rssi, p.relays, p.payload), (Carried::Channel, true, -130, vec!["aabb".into(), "ccdd".into()], vec![9, 9]));
        // Route déjà connue : le reste du chemin ne dit pas qui nous avons capté.
        assert_eq!(heard(&[0x88, 8, 0xA6, 0x0A, 1, 0xAA, 9]).direct_source(), None);
    }

    #[test]
    fn link_test_reads_both_directions() {
        // Disposition écrite par onTraceRecv() : un relais désigné par deux octets.
        let frame = [0x89, 0, 2, 1, 7, 0, 0, 0, 0, 0, 0, 0, 0xAA, 0xBB, 24, 0xF6];
        assert_eq!(parse(&frame), Some(Frame::Trace { tag: 7, snrs: vec![6.0, -2.5] }));
        assert_eq!(parse(&frame[..15]), None);
        assert_eq!(cmd::test_link(7, &[0xAA]), [36, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0xAA]);
    }

    #[test]
    fn opens_channel_text_sealed_by_another_tool() {
        // Bloc produit par openssl (aes-128-ecb) avec la clé du canal public.
        let key = [0x8b, 0x33, 0x87, 0xe9, 0xc5, 0xcd, 0xea, 0x6a, 0xc9, 0xe5, 0xed, 0xba, 0xa1, 0x15, 0xcd, 0x72];
        let sealed = [0, 0, 0, 0x5e, 0x63, 0xc6, 0x70, 0x6d, 0xcd, 0x2f, 0xaf, 0xa8, 0x73, 0xc7, 0x23, 0x7d, 0x57, 0xf2, 0x1c];
        assert_eq!(open_channel_text(&sealed, &key), Some((50, "Léa: Salut".into())));
    }

    #[test]
    fn never_panics_on_truncated_frames() {
        for code in 0..=255u8 {
            for len in 0..200 {
                let mut f = vec![0xA5; len];
                if let Some(first) = f.first_mut() {
                    *first = code;
                }
                let _ = parse(&f);
            }
        }
    }
}
