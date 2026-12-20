//! Par où est passé un message.
//! Le module n'annonce que le nombre de sauts, mais il transmet aussi les paquets radio qu'il entend.
//! On rapproche ici ces paquets, qui portent la liste des relais, des messages de la conversation.

use crate::protocol::{open_channel_text, Carried, Key, Packet};
use crate::store::{History, Message, Route};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

pub type Secrets = HashMap<String, [u8; 16]>;

const KEEP: usize = 300;
const KEEP_FOR: Duration = Duration::from_secs(180);
/// Délai pendant lequel un relais peut encore répéter un message privé que l'on vient d'envoyer.
const ECHO: Duration = Duration::from_secs(60);
const MAX_ROUTES: usize = 12;

#[derive(Default)]
pub struct Trace {
    /// Paquets entendus dont le message n'est pas encore arrivé.
    recent: VecDeque<(Instant, Packet)>,
    /// Messages privés tout juste envoyés.
    sent: Vec<(u64, Instant)>,
}

impl Trace {
    pub fn sending(&mut self, id: u64) {
        self.sent.retain(|(other, at)| *other != id && at.elapsed() < ECHO);
        self.sent.push((id, Instant::now()));
    }

    /// Un paquet vient d'être entendu. Renvoie `true` s'il complète un message déjà affiché.
    pub fn hear(&mut self, packet: Packet, history: &mut History, secrets: &Secrets, me: &Key) -> bool {
        if !matches!(packet.kind, Carried::Channel | Carried::Direct) {
            return false;
        }
        let print = packet.fingerprint();
        let known = history.messages.iter().rev().take(KEEP).find(|m| m.packet == Some(print) || same_channel_text(m, &packet, secrets)).map(|m| m.id);
        let id = known.or_else(|| self.echo_of(&packet, history, me));
        if let Some(m) = id.and_then(|id| history.messages.iter_mut().rev().find(|m| m.id == id)) {
            m.packet = Some(print);
            return add_route(m, &packet);
        }
        self.recent.retain(|(at, _)| at.elapsed() < KEEP_FOR);
        if self.recent.len() >= KEEP {
            self.recent.pop_front();
        }
        self.recent.push_back((Instant::now(), packet));
        false
    }

    /// Un message vient d'arriver : on retrouve les paquets qui l'ont apporté.
    pub fn claim(&mut self, m: &mut Message, secrets: &Secrets, me: &Key) {
        let carrier = self.recent.iter().find(|(_, p)| if p.kind == Carried::Channel { same_channel_text(m, p, secrets) } else { carries_direct(m, p, me) });
        let Some(print) = carrier.map(|(_, p)| p.fingerprint()) else { return };
        m.packet = Some(print);
        self.recent.retain(|(_, p)| {
            let mine = p.fingerprint() == print;
            if mine {
                add_route(m, p);
            }
            !mine
        });
        // La copie retenue par le module passe en premier.
        if let Some(i) = m.routes.iter().position(|r| Some(r.snr) == m.snr && (!r.flood || m.hops == Some(r.relays.len() as u8))) {
            m.routes[..=i].rotate_right(1);
        }
    }

    /// Répétition, par un relais, d'un message privé que nous venons d'envoyer.
    fn echo_of(&self, p: &Packet, history: &History, me: &Key) -> Option<u64> {
        if p.kind != Carried::Direct || !p.flood || p.payload.get(1) != Some(&me[0]) {
            return None;
        }
        let to = format!("@{:02x}", p.payload[0]);
        self.sent.iter().rev().filter(|(_, at)| at.elapsed() < ECHO).map(|(id, _)| *id).find(|id| history.messages.iter().rev().any(|m| m.id == *id && m.packet.is_none() && m.conv.starts_with(&to)))
    }
}

/// Le texte et l'horodatage déchiffrés sont ceux du message : aucun doute possible.
fn same_channel_text(m: &Message, p: &Packet, secrets: &Secrets) -> bool {
    let Some(secret) = m.conv.strip_prefix('#').filter(|_| p.kind == Carried::Channel).and_then(|name| secrets.get(name)) else { return false };
    let Some((at, text)) = open_channel_text(&p.payload, secret) else { return false };
    if at != m.at {
        return false;
    }
    match &m.author {
        Some(author) => text == format!("{author}: {}", m.text),
        None => text == m.text || (m.mine() && text.split_once(": ").is_some_and(|(_, sent)| sent == m.text)),
    }
}

/// Un message privé ne se relit pas : on exige le même expéditeur, le même signal et le même nombre de sauts.
fn carries_direct(m: &Message, p: &Packet, me: &Key) -> bool {
    let path = if p.flood { Some(p.relays.len() as u8) } else { None };
    p.kind == Carried::Direct && p.payload.len() > 2 && p.payload[0] == me[0] && m.conv.starts_with(&format!("@{:02x}", p.payload[1])) && Some(p.snr) == m.snr && path == m.hops
}

fn add_route(m: &mut Message, p: &Packet) -> bool {
    let route = Route { relays: p.relays.clone(), flood: p.flood, snr: p.snr, rssi: p.rssi };
    if m.routes.len() >= MAX_ROUTES || m.routes.iter().any(|r| r.relays == route.relays && r.flood == route.flood) {
        return false;
    }
    m.routes.push(route);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{direct_conv, Status};

    const ME: Key = [0x23; 32];

    fn packet(channel: bool, relays: &[&str], snr: f32, payload: Vec<u8>) -> Packet {
        Packet { kind: if channel { Carried::Channel } else { Carried::Direct }, flood: true, relays: relays.iter().map(|r| r.to_string()).collect(), snr, rssi: -80, payload }
    }

    fn secrets() -> Secrets {
        HashMap::from([("Public".to_owned(), [7; 16]), ("Autre".to_owned(), [8; 16])])
    }

    fn arrive(h: &mut History, conv: &str, author: Option<&str>, text: &str, at: u32, hops: u8, snr: f32) -> usize {
        assert!(h.receive(conv.into(), author.map(Into::into), text.into(), at, at as i64, Some(hops), Some(snr)));
        h.messages.len() - 1
    }

    #[test]
    fn channel_message_gets_every_copy_heard_before_and_after() {
        let (mut t, mut h, s) = (Trace::default(), History::default(), secrets());
        let payload = crate::sim::channel_payload(&[7; 16], 50, "Léa: Salut");
        assert!(!t.hear(packet(true, &["aa", "bb"], 2.0, payload.clone()), &mut h, &s, &ME));
        assert!(!t.hear(packet(true, &["cc"], 5.0, payload.clone()), &mut h, &s, &ME));
        let i = arrive(&mut h, "#Public", Some("Léa"), "Salut", 50, 1, 5.0);
        t.claim(&mut h.messages[i], &s, &ME);
        // La copie retenue par le module d'abord, les autres ensuite.
        assert_eq!(h.messages[i].routes.iter().map(|r| r.relays.join(">")).collect::<Vec<_>>(), ["cc", "aa>bb"]);
        assert!(t.hear(packet(true, &["dd"], 1.0, payload.clone()), &mut h, &s, &ME));
        assert!(!t.hear(packet(true, &["dd"], 1.5, payload), &mut h, &s, &ME), "même chemin : pas de doublon");
        assert_eq!(h.messages[i].routes.len(), 3);
    }

    #[test]
    fn same_text_at_another_time_or_channel_is_not_mixed_up() {
        let (mut t, mut h, s) = (Trace::default(), History::default(), secrets());
        t.hear(packet(true, &["aa"], 2.0, crate::sim::channel_payload(&[7; 16], 49, "Léa: Salut")), &mut h, &s, &ME);
        t.hear(packet(true, &["bb"], 2.0, crate::sim::channel_payload(&[8; 16], 50, "Léa: Salut")), &mut h, &s, &ME);
        let i = arrive(&mut h, "#Public", Some("Léa"), "Salut", 50, 1, 2.0);
        t.claim(&mut h.messages[i], &s, &ME);
        assert!(h.messages[i].routes.is_empty());
    }

    #[test]
    fn direct_message_needs_sender_signal_and_hops_to_agree() {
        let (mut t, mut h, s) = (Trace::default(), History::default(), secrets());
        let conv = direct_conv(&[0x5a; 32]);
        t.hear(packet(false, &["aa"], 3.0, vec![0x23, 0x99, 1, 2, 3]), &mut h, &s, &ME); // autre expéditeur
        t.hear(packet(false, &["bb"], 4.0, vec![0x23, 0x5a, 4, 5, 6]), &mut h, &s, &ME); // autre signal
        t.hear(packet(false, &["cc"], 3.0, vec![0x23, 0x5a, 7, 8, 9]), &mut h, &s, &ME);
        let i = arrive(&mut h, &conv, None, "Coucou", 50, 1, 3.0);
        t.claim(&mut h.messages[i], &s, &ME);
        assert_eq!(h.messages[i].routes.iter().map(|r| r.relays.join(">")).collect::<Vec<_>>(), ["cc"]);
    }

    #[test]
    fn our_own_messages_collect_the_relays_that_repeat_them() {
        let (mut t, mut h, s) = (Trace::default(), History::default(), secrets());
        for (id, conv) in [(1, "#Public".to_owned()), (2, direct_conv(&[0x5a; 32]))] {
            h.messages.push(Message { id, conv, status: Status::Sent, text: "Essai".into(), at: 50, seen: 50, ..Default::default() });
        }
        assert!(t.hear(packet(true, &["aa"], 2.0, crate::sim::channel_payload(&[7; 16], 50, "Balcon: Essai")), &mut h, &s, &ME));
        let echo = || packet(false, &["bb"], 2.0, vec![0x5a, 0x23, 1, 2, 3]);
        assert!(!t.hear(echo(), &mut h, &s, &ME), "rien n'a été envoyé récemment");
        t.sending(2);
        assert!(t.hear(echo(), &mut h, &s, &ME));
        assert_eq!((h.messages[0].routes[0].relays[0].as_str(), h.messages[1].routes[0].relays[0].as_str()), ("aa", "bb"));
    }
}
