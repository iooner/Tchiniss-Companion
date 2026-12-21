//! Module simulé : répond octet pour octet comme le micrologiciel Companion.
//! Sert au mode démo et aux tests ; les personnes et les relais sont inventés, placés autour de Liège.

use crate::protocol::{Key, CONTACT_BODY};
use crate::session::{now, Link, WriteAck};
use std::time::Duration;
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::time::sleep;

/// Notification à pousser tout de suite, et message à mettre en attente.
type Later = (Option<Vec<u8>>, Option<Vec<u8>>);

struct Node {
    name: &'static str,
    kind: u8,
    path: u8,
    ago: u32,
    at: (f64, f64),
}

const NODES: [Node; 9] = [
    Node { name: "Pierre", kind: 1, path: 1, ago: 240, at: (50.6335, 5.5640) },
    Node { name: "Relais Citadelle", kind: 2, path: 0, ago: 420, at: (50.6525, 5.5745) },
    Node { name: "Paul", kind: 1, path: 2, ago: 5_400, at: (0.0, 0.0) },
    Node { name: "Relais Cointe", kind: 2, path: 1, ago: 9_000, at: (50.6215, 5.5665) },
    Node { name: "Capteur serre", kind: 4, path: 1, ago: 14_000, at: (50.6300, 5.5890) },
    Node { name: "Salon d'Outremeuse", kind: 3, path: 2, ago: 30_000, at: (50.6405, 5.5840) },
    Node { name: "Juda", kind: 1, path: 0xFF, ago: 190_000, at: (0.0, 0.0) },
    Node { name: "Relais Sart-Tilman", kind: 2, path: 4, ago: 260_000, at: (50.5860, 5.5600) },
    Node { name: "Relais Robermont", kind: 2, path: 3, ago: 900_000, at: (50.6290, 5.6080) },
];

const CHANNELS: [(&str, [u8; 16]); 2] = [("Public", [0x11; 16]), ("#randonnée", [0x22; 16])];
/// Du plus proche au plus lointain.
const RELAYS: [&str; 4] = ["Relais Citadelle", "Relais Cointe", "Relais Robermont", "Relais Sart-Tilman"];
/// Rapports signal/bruit (multipliés par 4) des copies remises par le module.
const CHANNEL_SNR: u8 = 22;
const DIRECT_SNR: u8 = 28;

/// Luc n'est pas dans le module : on ne le connaît que par ses messages et son annonce, signée pour de vrai.
fn luc() -> aws_lc_rs::signature::Ed25519KeyPair {
    aws_lc_rs::signature::Ed25519KeyPair::from_seed_unchecked(&[0x4C; 32]).expect("graine de 32 octets")
}

pub fn advert_of_luc(at: u32) -> Vec<u8> {
    let pair = luc();
    let about = [&[0x81u8][..], b"Luc"].concat();
    let head = [&key_of("Luc")[..], &at.to_le_bytes()].concat();
    let signature = pair.sign(&[&head[..], &about].concat());
    radio(4, &["Relais Robermont", "Relais Citadelle"], CHANNEL_SNR, -70, &[&head[..], signature.as_ref(), &about].concat())
}

pub fn key_of(name: &str) -> Key {
    if name == "Luc" {
        use aws_lc_rs::signature::KeyPair;
        return luc().public_key().as_ref().try_into().expect("clé de 32 octets");
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut key = [0u8; 32];
    for (i, slot) in key.iter_mut().enumerate() {
        for b in name.bytes().chain([i as u8]) {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        *slot = (h >> 24) as u8;
    }
    key
}

fn padded(out: &mut Vec<u8>, text: &str, len: usize) {
    let bytes = &text.as_bytes()[..text.len().min(len - 1)];
    out.extend_from_slice(bytes);
    out.resize(out.len() + len - bytes.len(), 0);
}

fn contact_frame(code: u8, node: &Node) -> Vec<u8> {
    let mut f = vec![code];
    f.extend_from_slice(&key_of(node.name));
    f.extend_from_slice(&[node.kind, (node.name == "Pierre") as u8, node.path]);
    let mut path: Vec<u8> = RELAYS.iter().take((node.path & 0x3F) as usize).map(|r| key_of(r)[0]).collect();
    path.resize(64, 0);
    f.extend_from_slice(&path);
    padded(&mut f, node.name, 32);
    let seen = now().saturating_sub(node.ago);
    f.extend_from_slice(&seen.to_le_bytes());
    f.extend_from_slice(&((node.at.0 * 1e6) as i32).to_le_bytes());
    f.extend_from_slice(&((node.at.1 * 1e6) as i32).to_le_bytes());
    f.extend_from_slice(&seen.to_le_bytes());
    debug_assert_eq!(f.len(), 1 + CONTACT_BODY);
    f
}

fn direct(from: &str, at: u32, path: u8, text: &str) -> Vec<u8> {
    let mut f = vec![0x10, DIRECT_SNR, 0, 0];
    f.extend_from_slice(&key_of(from)[..6]);
    f.extend_from_slice(&[path, 0]);
    f.extend_from_slice(&at.to_le_bytes());
    f.extend_from_slice(text.as_bytes());
    f
}

/// Contenu radio d'un message de canal, chiffré comme le fait le micrologiciel.
pub fn channel_payload(secret: &[u8; 16], at: u32, text: &str) -> Vec<u8> {
    use aes::cipher::{BlockCipherEncrypt, KeyInit};
    let mut clear = at.to_le_bytes().to_vec();
    clear.push(0);
    clear.extend_from_slice(text.as_bytes());
    clear.resize(clear.len().next_multiple_of(16), 0);
    let cipher = aes::Aes128::new(&(*secret).into());
    let mut payload = vec![secret[0], 0, 0];
    for chunk in clear.as_chunks::<16>().0 {
        let mut block = aes::Block::from(*chunk);
        cipher.encrypt_block(&mut block);
        payload.extend_from_slice(&block);
    }
    payload
}

/// Contenu radio d'un message privé ; le reste est illisible pour l'application, donc quelconque.
fn direct_payload(to: &Key, from: &Key, seed: u32) -> Vec<u8> {
    [&[to[0], from[0]][..], &seed.to_le_bytes(), &[0x5A; 14]].concat()
}

/// Paquet capté par l'antenne, après être passé par ces relais.
fn radio(kind: u8, relays: &[&str], snr_x4: u8, rssi: i8, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![0x88, snr_x4, rssi as u8, (kind << 2) | 1, relays.len() as u8];
    f.extend(relays.iter().map(|r| key_of(r)[0]));
    f.extend_from_slice(payload);
    f
}

fn channel(index: u8, at: u32, path: u8, text: &str) -> Vec<u8> {
    let mut f = vec![0x11, CHANNEL_SNR, 0, 0, index, path, 0];
    f.extend_from_slice(&at.to_le_bytes());
    f.extend_from_slice(text.as_bytes());
    f
}

pub fn start() -> Link {
    let (tx, mut writes) = mpsc::unbounded_channel::<(Vec<u8>, WriteAck)>();
    let (frames, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut name = "Balcon".to_owned();
        let mut pin = 123_456u32;
        let mut place = [50_641_500i32.to_le_bytes(), 5_571_500i32.to_le_bytes()].concat();
        let mut sharing = [0, 1, 0, 0];
        let mut next_tag = 100u32;
        // Contacts ajoutés à la main : personne derrière, donc jamais de réponse.
        let mut added: Vec<Vec<u8>> = vec![];
        let mut removed: Vec<Key> = vec![];
        let mut slots: Vec<(String, [u8; 16])> = (0..8).map(|i| CHANNELS.get(i).map_or((String::new(), [0; 16]), |(n, s)| ((*n).to_owned(), *s))).collect();
        let t = now();
        let me = key_of("Balcon");
        let secret = CHANNELS[0].1;
        for (ago, text, copies) in [
            (
                5_200,
                t!("Paul: Quelqu'un capte depuis Cointe ?", "Paul: Can anyone hear me from Cointe?", "Paul: Hoort iemand mij vanuit Cointe?"),
                vec![(vec!["Relais Cointe", "Relais Citadelle"], CHANNEL_SNR, -71)],
            ),
            (
                4_900,
                t!("Pierre: Oui, très bien, un seul saut par la Citadelle.", "Pierre: Yes, loud and clear, one hop through the Citadelle.", "Pierre: Ja, heel goed, met één sprong via de Citadelle."),
                vec![(vec!["Relais Citadelle"], CHANNEL_SNR, -72), (vec!["Relais Citadelle", "Relais Cointe"], 6, -97), (vec!["Relais Citadelle", "Relais Robermont", "Relais Cointe"], 4, -99)],
            ),
            (
                900,
                t!("Luc: Bonjour à tous, premier essai ici.", "Luc: Hello everyone, first test here.", "Luc: Hallo allemaal, eerste test hier."),
                vec![(vec!["un relais resté muet", "Relais Robermont", "Relais Citadelle"], CHANNEL_SNR, -70)],
            ),
        ] {
            for (relays, snr, rssi) in copies {
                let _ = frames.send(radio(5, &relays, snr, rssi, &channel_payload(&secret, t - ago, text)));
            }
        }
        for seed in [1, 2] {
            let _ = frames.send(radio(2, &["Relais Citadelle"], DIRECT_SNR, -73, &direct_payload(&me, &key_of("Pierre"), seed)));
        }
        let _ = frames.send(advert_of_luc(t - 1_000));
        let mut queue = std::collections::VecDeque::from([
            channel(0, t - 5_200, 2, t!("Paul: Quelqu'un capte depuis Cointe ?", "Paul: Can anyone hear me from Cointe?", "Paul: Hoort iemand mij vanuit Cointe?")),
            channel(
                0,
                t - 4_900,
                1,
                t!("Pierre: Oui, très bien, un seul saut par la Citadelle.", "Pierre: Yes, loud and clear, one hop through the Citadelle.", "Pierre: Ja, heel goed, met één sprong via de Citadelle."),
            ),
            channel(0, t - 900, 3, t!("Luc: Bonjour à tous, premier essai ici.", "Luc: Hello everyone, first test here.", "Luc: Hallo allemaal, eerste test hier.")),
            channel(
                1,
                t - 7_300,
                2,
                t!("Paul: Départ samedi 9 h devant les Guillemins.", "Paul: We leave Saturday at 9 am from Guillemins station.", "Paul: We vertrekken zaterdag om 9 uur aan het station Guillemins."),
            ),
            direct("Pierre", t - 600, 1, t!("Tu as installé l'antenne ?", "Did you put up the antenna?", "Heb je de antenne geplaatst?")),
            direct("Pierre", t - 240, 1, t!("Je passe ce soir si tu veux la régler.", "I can drop by tonight if you want to tune it.", "Ik kom vanavond langs als je ze wilt afstellen.")),
        ]);
        // Trames différées (accusés, réponses), remises dans la file du module simulé.
        let (later_tx, mut later) = mpsc::unbounded_channel::<Later>();
        let _ = frames.send(radio(4, &[], 38, -71, &key_of("Relais Citadelle")));
        loop {
            let (frame, ack) = tokio::select! {
                Some(write) = writes.recv() => write,
                Some((push, message)) = later.recv() => {
                    if let Some(message) = message {
                        queue.push_back(message);
                    }
                    if frames.send(push.unwrap_or(vec![0x83])).is_err() { return }
                    continue;
                }
                else => return,
            };
            let _ = ack.send(Ok(()));
            sleep(Duration::from_millis(25)).await;
            let reply = match frame[0] {
                1 => self_info(&name, &place, &sharing),
                14 => {
                    place = frame[1..9].to_vec();
                    vec![0]
                }
                38 => {
                    sharing = [frame[4], frame[3], frame[2], frame[1]];
                    vec![0]
                }
                22 => device_info(pin),
                6 | 7 | 13 => vec![0],
                5 => [&[9u8][..], &now().to_le_bytes()].concat(),
                8 => {
                    name = String::from_utf8_lossy(&frame[1..]).into_owned();
                    vec![0]
                }
                20 => {
                    let mut f = vec![0x0C];
                    f.extend_from_slice(&3960u16.to_le_bytes());
                    f.extend_from_slice(&312u32.to_le_bytes());
                    f.extend_from_slice(&1408u32.to_le_bytes());
                    f
                }
                4 => {
                    let kept: Vec<&Node> = NODES.iter().filter(|n| !removed.contains(&key_of(n.name))).collect();
                    let _ = frames.send([&[2u8][..], &((kept.len() + added.len()) as u32).to_le_bytes()].concat());
                    for node in kept {
                        let _ = frames.send(contact_frame(3, node));
                    }
                    for body in &added {
                        let _ = frames.send([&[3u8][..], body].concat());
                    }
                    [&[4u8][..], &now().to_le_bytes()].concat()
                }
                30 => NODES.iter().find(|n| key_of(n.name)[..] == frame[1..]).map_or(vec![1, 2], |n| contact_frame(3, n)),
                31 if frame[1] < 8 => {
                    let mut f = vec![0x12, frame[1]];
                    let (name, secret) = &slots[frame[1] as usize];
                    padded(&mut f, name, 32);
                    f.extend_from_slice(secret);
                    f
                }
                32 if frame.len() >= 50 && frame[1] < 8 => {
                    let name = String::from_utf8_lossy(&frame[2..34]).trim_end_matches('\0').to_owned();
                    slots[frame[1] as usize] = (name, frame[34..50].try_into().unwrap());
                    vec![0]
                }
                32 => vec![1, 2],
                15 => {
                    let key: Key = frame[1..33].try_into().unwrap();
                    let known = NODES.iter().any(|n| key_of(n.name) == key) && !removed.contains(&key);
                    let before = added.len();
                    added.retain(|body| body[..32] != key);
                    if known {
                        removed.push(key);
                    }
                    if known || added.len() < before {
                        vec![0]
                    } else {
                        vec![1, 2]
                    }
                }
                10 => queue.pop_front().unwrap_or(vec![0x0A]),
                3 if slots.get(frame[2] as usize).is_some_and(|s| !s.0.is_empty()) => {
                    let at = u32::from_le_bytes(frame[3..7].try_into().unwrap());
                    let text = format!("{name}: {}", String::from_utf8_lossy(&frame[7..]));
                    let payload = channel_payload(&slots[frame[2] as usize].1, at, &text);
                    let later = later_tx.clone();
                    tokio::spawn(async move {
                        sleep(Duration::from_millis(900)).await;
                        let _ = later.send((Some(radio(5, &["Relais Citadelle"], 30, -70, &payload)), None));
                        sleep(Duration::from_millis(600)).await;
                        let _ = later.send((Some(radio(5, &["Relais Citadelle", "Relais Cointe"], 5, -98, &payload)), None));
                    });
                    vec![0]
                }
                2 => match NODES.iter().find(|n| key_of(n.name)[..6] == frame[7..13]) {
                    None if added.iter().any(|body| body[..6] == frame[7..13]) => {
                        next_tag += 1;
                        [&[6u8, 1][..], &next_tag.to_le_bytes(), &6000u32.to_le_bytes()].concat()
                    }
                    None => vec![1, 2],
                    Some(node) => {
                        next_tag += 1;
                        if node.path != 0xFF {
                            let text = String::from_utf8_lossy(&frame[13..]).into_owned();
                            answer(later_tx.clone(), node.name, next_tag, text);
                        }
                        let mut f = vec![6, (node.path == 0xFF) as u8];
                        f.extend_from_slice(&next_tag.to_le_bytes());
                        f.extend_from_slice(&6000u32.to_le_bytes());
                        f
                    }
                },
                37 => {
                    let wanted = u32::from_le_bytes(frame[1..5].try_into().unwrap());
                    if wanted == 0 || (100_000..=999_999).contains(&wanted) {
                        pin = wanted;
                        vec![0]
                    } else {
                        vec![1, 6]
                    }
                }
                9 => {
                    if !NODES.iter().any(|n| key_of(n.name)[..] == frame[1..33]) {
                        added.retain(|body| body[..32] != frame[1..33]);
                        added.push(frame[1..].to_vec());
                    }
                    vec![0]
                }
                // Seul le relais le plus proche entend le module simulé.
                36 => {
                    let tag: [u8; 4] = frame[1..5].try_into().unwrap();
                    let hash = frame[10..].to_vec();
                    if key_of("Relais Citadelle").starts_with(&hash) {
                        let later = later_tx.clone();
                        let size = frame[9];
                        tokio::spawn(async move {
                            sleep(Duration::from_millis(700)).await;
                            let back = [&[0x89, 0, hash.len() as u8, size][..], &tag, &[0; 4], &hash, &[26, 36]].concat();
                            let _ = later.send((Some(back), None));
                        });
                    }
                    [&[6u8, 0][..], &tag, &1200u32.to_le_bytes()].concat()
                }
                19 => return, // redémarrage : la liaison tombe
                _ => vec![1, 1],
            };
            if frames.send(reply).is_err() {
                return;
            }
        }
    });
    Link { tx, rx }
}

fn answer(later: UnboundedSender<Later>, from: &'static str, tag: u32, text: String) {
    tokio::spawn(async move {
        sleep(Duration::from_millis(1400)).await;
        let mut confirmed = vec![0x82];
        confirmed.extend_from_slice(&tag.to_le_bytes());
        confirmed.extend_from_slice(&1400u32.to_le_bytes());
        let _ = later.send((Some(confirmed), None));
        sleep(Duration::from_millis(2200)).await;
        let _ = later.send((Some(radio(2, &["Relais Citadelle"], DIRECT_SNR, -74, &direct_payload(&key_of("Balcon"), &key_of(from), tag))), None));
        let _ = later.send((None, Some(direct(from, now(), 1, &tf!("(démo) Bien reçu : {text}", "(demo) Got it: {text}", "(demo) Goed ontvangen: {text}")))));
    });
}

fn self_info(name: &str, place: &[u8], sharing: &[u8; 4]) -> Vec<u8> {
    let mut f = vec![5, 1, 22, 22];
    f.extend_from_slice(&key_of("Balcon"));
    f.extend_from_slice(place);
    f.extend_from_slice(sharing);
    f.extend_from_slice(&869_618u32.to_le_bytes());
    f.extend_from_slice(&62_500u32.to_le_bytes());
    f.extend_from_slice(&[8, 8]);
    f.extend_from_slice(name.as_bytes());
    f
}

fn device_info(pin: u32) -> Vec<u8> {
    let mut f = vec![0x0D, 11, 175, 8];
    f.extend_from_slice(&pin.to_le_bytes());
    padded(&mut f, t!("démo", "demo", "demo"), 12);
    padded(&mut f, t!("Module simulé", "Simulated module", "Gesimuleerde module"), 40);
    padded(&mut f, t!("démo", "demo", "demo"), 20);
    f.extend_from_slice(&[0, 0]);
    f
}
