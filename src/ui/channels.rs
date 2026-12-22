//! Canaux : en ajouter un avec son lien, sa clé ou l'image de son QR code, les partager, et supprimer un canal ou un contact.

use super::*;
use crate::card::{self, hashtag_secret, read_channel, ChannelCard, Problem};

/// Trois façons d'ajouter un canal.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    /// Avec le lien, la clé ou le QR code que l'on a reçus.
    Join,
    /// Un canal privé tout neuf, avec une clé tirée au hasard.
    Create,
    /// Un canal public dont la clé vient du nom, comme `#randonnee`.
    Hashtag,
}

pub struct Joining {
    pub way: Way,
    pub text: String,
    pub name: String,
    /// Clé d'un canal créé ici.
    fresh: [u8; 16],
    focus: bool,
    /// Place demandée au module, en attente de sa réponse.
    pub waiting: Option<u8>,
    /// Image de QR code en cours de choix ou de lecture.
    picture: Option<mpsc::Receiver<Option<Result<String, &'static str>>>>,
    /// Ce que l'image n'a pas permis de lire.
    picture_problem: Option<&'static str>,
}

/// Ce qui est en train d'être supprimé du module.
#[derive(Clone, PartialEq)]
pub enum Gone {
    Channel { index: u8, name: String, secret: [u8; 16] },
    Contact { key: Key, name: String },
}

pub struct Deleting {
    pub what: Gone,
    pub waiting: bool,
}

/// Ce dont le QR code est montré.
#[derive(Clone)]
pub enum Shared {
    Channel {
        name: String,
        secret: [u8; 16],
    },
    /// Un contact, ou notre propre module.
    Contact {
        name: String,
        key: Key,
        kind: NodeKind,
        mine: bool,
    },
}

/// Actions proposées sur une conversation : clic droit dans la liste, ou bouton en haut de la conversation.
pub enum ConvAct {
    Pin,
    Mute,
    Share,
    Delete,
    Profile,
    Export,
}

impl Joining {
    pub fn new(way: Way, text: String) -> Self {
        let mut fresh = [0; 16];
        // Sans hasard, pas de canal privé : on ne propose alors que les autres façons.
        let _ = aws_lc_rs::rand::fill(&mut fresh);
        let name = read_channel(&text).map(|c| c.name).unwrap_or_default();
        Joining { way, text, name, fresh, focus: true, waiting: None, picture: None, picture_problem: None }
    }

    /// Le canal tel qu'il serait enregistré, ou ce qui manque encore.
    fn wanted(&self) -> Result<ChannelCard, Option<String>> {
        let name = self.name.trim();
        match self.way {
            Way::Join => {
                let card = read_channel(&self.text).map_err(|problem| (!self.text.trim().is_empty()).then(|| explain(problem)))?;
                Ok(ChannelCard { name: name.to_owned(), secret: card.secret })
            }
            Way::Create => Ok(ChannelCard { name: name.to_owned(), secret: self.fresh }),
            Way::Hashtag => {
                let name = format!("#{}", name.trim_start_matches('#'));
                Ok(ChannelCard { secret: hashtag_secret(&name.to_lowercase()), name })
            }
        }
    }
}

fn explain(problem: Problem) -> String {
    match problem {
        Problem::Contact => t!(
            "Ce lien est celui d'un contact, pas d'un canal. Ajoutez-le depuis l'onglet Voisins.",
            "This link is for a contact, not a channel. Add it from the Nodes tab.",
            "Deze link is van een contact, niet van een kanaal. Voeg het toe vanaf het tabblad Nodes."
        )
        .into(),
        Problem::Short(n) => tf!(
            "La clé du canal est incomplète : il manque {n} caractères sur 32.",
            "The channel key is incomplete: {n} of its 32 characters are missing.",
            "De sleutel van het kanaal is onvolledig: er ontbreken {n} van de 32 tekens."
        ),
        Problem::Long => t!(
            "La clé du canal est trop longue. Elle doit faire 32 caractères.",
            "The channel key is too long. It should be 32 characters.",
            "De sleutel van het kanaal is te lang. Hij moet 32 tekens tellen."
        )
        .into(),
        Problem::NoKey | Problem::Channel => t!(
            "Il n'y a pas de clé de canal dans ce texte. C'est une suite de 32 lettres et chiffres, souvent dans un lien meshcore://channel/add.",
            "There is no channel key in this text. It is a run of 32 letters and digits, often inside a meshcore://channel/add link.",
            "Er staat geen kanaalsleutel in deze tekst. Dat is een reeks van 32 letters en cijfers, vaak in een meshcore://channel/add-link."
        )
        .into(),
    }
}

/// Lit le QR code d'une image. Une photo d'écran ou de papier convient, si le code y est net.
fn read_picture(path: &std::path::Path) -> Result<String, &'static str> {
    let unreadable = t!(
        "Cette image ne s'ouvre pas. Choisissez une image PNG ou JPEG.",
        "This picture cannot be opened. Choose a PNG or JPEG picture.",
        "Deze afbeelding kan niet worden geopend. Kies een PNG- of JPEG-afbeelding."
    );
    let picture = image::ImageReader::open(path).ok().and_then(|r| r.with_guessed_format().ok()).and_then(|r| r.decode().ok()).ok_or(unreadable)?;
    // Les photos très grandes sont réduites : la lecture reste rapide et tout aussi sûre.
    let picture = if picture.width().max(picture.height()) > 1600 { picture.thumbnail(1600, 1600) } else { picture };
    let grey = picture.to_luma8();
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(grey.width() as usize, grey.height() as usize, |x, y| grey.get_pixel(x as u32, y as u32).0[0]);
    let found = prepared.detect_grids().into_iter().find_map(|grid| grid.decode().ok().map(|(_, text)| text));
    found.ok_or(t!(
        "Aucun QR code lisible dans cette image. Essayez une image plus nette, où le code est bien droit.",
        "No readable QR code in this picture. Try a sharper picture where the code is straight.",
        "Geen leesbare QR-code in deze afbeelding. Probeer een scherpere afbeelding waarin de code recht staat."
    ))
}

impl App {
    /// Première place libre du module pour un canal.
    fn free_slot(&self) -> Option<u8> {
        let live = self.live.as_ref()?;
        let max = live.device.as_ref().map_or(8, |d| d.max_channels);
        (0..max).find(|i| !live.channels.iter().any(|c| c.0 == *i))
    }

    /// Places libres, dans l'ordre, pour remettre plusieurs canaux.
    pub(super) fn free_slots(&self) -> Vec<u8> {
        let Some(live) = self.live.as_ref() else { return vec![] };
        let max = live.device.as_ref().map_or(8, |d| d.max_channels);
        (0..max).filter(|i| !live.channels.iter().any(|c| c.0 == *i)).collect()
    }

    pub(super) fn channel_secret(&self, name: &str) -> Option<[u8; 16]> {
        self.live.as_ref()?.secrets.get(name).copied()
    }

    pub(super) fn channel_index(&self, name: &str) -> Option<u8> {
        self.live.as_ref()?.channels.iter().find(|c| c.1 == name).map(|c| c.0)
    }

    pub(super) fn join_window(&mut self, ctx: &egui::Context) {
        let Some(mut joining) = self.joining.take() else { return };
        if let Some(answer) = &joining.picture {
            match answer.try_recv() {
                Ok(Some(Ok(text))) => {
                    (joining.picture, joining.picture_problem, joining.way) = (None, None, Way::Join);
                    joining.name = read_channel(&text).map(|c| c.name).unwrap_or_default();
                    joining.text = text;
                }
                Ok(Some(Err(problem))) => (joining.picture, joining.picture_problem) = (None, Some(problem)),
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => joining.picture = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let p = self.p;
        let width = 460.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let mut close = false;
        let mut add = None;
        let mut open = None;
        let mut pick = false;
        let mut several = false;
        let modal = egui::Modal::new(egui::Id::unique("join-channel")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            let waiting = joining.waiting.is_some();
            ui.label(RichText::new(t!("Ajouter un canal", "Add a channel", "Een kanaal toevoegen")).font(bold(18.0)));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for (way, label) in [
                    (Way::Join, t!("Lien, clé ou QR code", "Link, key or QR code", "Link, sleutel of QR-code")),
                    (Way::Create, t!("Créer un canal privé", "Create a private channel", "Een privékanaal maken")),
                    (Way::Hashtag, t!("Canal public par nom", "Public channel by name", "Openbaar kanaal op naam")),
                ] {
                    if add::chip(ui, &p, label, joining.way == way) && !waiting {
                        (joining.way, joining.focus) = (way, true);
                    }
                }
            });
            ui.add_space(8.0);
            let say = |ui: &mut Ui, text: &str, color| {
                ui.add(egui::Label::new(RichText::new(text).color(color).size(13.5)).wrap());
            };
            if joining.way == Way::Join {
                say(
                    ui,
                    t!(
                        "Collez le lien ou la clé que l'on vous a donnés, ou choisissez l'image d'un QR code. Plusieurs liens collés d'un coup s'ajoutent ensemble.",
                        "Paste the link or key you were given, or choose a picture of a QR code. Several links pasted at once are added together.",
                        "Plak de link of sleutel die je gekregen hebt, of kies een afbeelding van een QR-code. Meerdere links tegelijk geplakt worden samen toegevoegd."
                    ),
                    p.muted,
                );
                ui.add_space(6.0);
                let edit = TextEdit::multiline(&mut joining.text)
                    .hint_text(RichText::new("meshcore://channel/add?name=…&secret=…").color(p.muted))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .margin(vec2(12.0, 10.0));
                let field = ui.add_enabled(!waiting, edit);
                if std::mem::take(&mut joining.focus) {
                    field.request_focus();
                }
                if field.changed() {
                    if let Some(card) = read_channel(&joining.text).ok().filter(|c| !c.name.is_empty()) {
                        joining.name = card.name;
                    }
                    if card::read_links(&joining.text).len() > 1 {
                        several = true;
                    }
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if button(ui, &p, t!("Coller", "Paste", "Plakken"), Look::Quiet, !waiting).clicked() {
                        joining.text.clear();
                        field.request_focus();
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                    let reading = joining.picture.is_some();
                    let label = if reading {
                        t!("Lecture de l'image…", "Reading the picture…", "Afbeelding lezen…")
                    } else {
                        t!("Choisir une image de QR code", "Choose a QR code picture", "Kies een afbeelding met QR-code")
                    };
                    pick = button(ui, &p, label, Look::Quiet, !waiting && !reading).clicked();
                });
                if let Some(problem) = joining.picture_problem {
                    say(ui, problem, p.warn);
                }
            } else {
                let text = match joining.way {
                    Way::Create => t!(
                        "Une clé secrète est créée pour ce canal. Seules les personnes avec qui vous la partagerez pourront le lire.",
                        "A secret key is created for this channel. Only the people you share it with will be able to read it.",
                        "Er wordt een geheime sleutel voor dit kanaal gemaakt. Alleen wie je die geeft, kan het lezen."
                    ),
                    _ => t!(
                        "Tous ceux qui choisissent le même nom se retrouvent dans ce canal. Il est public : qui devine le nom peut le lire.",
                        "Everyone who picks the same name meets in this channel. It is public: whoever guesses the name can read it.",
                        "Iedereen die dezelfde naam kiest, komt in dit kanaal terecht. Het is openbaar: wie de naam raadt, kan het lezen."
                    ),
                };
                say(ui, text, p.muted);
            }
            ui.add_space(8.0);
            ui.label(RichText::new(t!("Nom du canal", "Channel name", "Naam van het kanaal")).color(p.muted).size(13.0));
            ui.add_space(-4.0);
            ui.horizontal(|ui| {
                if joining.way == Way::Hashtag {
                    ui.label(RichText::new("#").font(medium(16.0)));
                }
                let hint = if joining.way == Way::Hashtag { "randonnee" } else { t!("Par exemple : Famille", "For example: Family", "Bijvoorbeeld: Familie") };
                let edit = TextEdit::singleline(&mut joining.name).hint_text(RichText::new(hint).color(p.muted)).font(medium(15.0)).margin(vec2(12.0, 8.0)).desired_width(f32::INFINITY);
                let field = ui.add_enabled(!waiting, edit);
                if joining.way != Way::Join && std::mem::take(&mut joining.focus) {
                    field.request_focus();
                }
            });

            // Ce qui empêche encore d'ajouter, dit simplement.
            let wanted = joining.wanted();
            let mut problem = match &wanted {
                Err(why) => why.clone(),
                Ok(c) if c.name.trim_start_matches('#').trim().is_empty() => None,
                Ok(c) if c.name.len() > 31 => Some(
                    t!(
                        "Ce nom est trop long pour le module. Raccourcissez-le un peu.",
                        "This name is too long for the module. Shorten it a little.",
                        "Deze naam is te lang voor de module. Maak hem wat korter."
                    )
                    .into(),
                ),
                Ok(c) if c.secret == [0; 16] => {
                    Some(t!("Cette clé est vide : elle ne protégerait rien.", "This key is empty: it would protect nothing.", "Deze sleutel is leeg: hij zou niets beschermen.").into())
                }
                Ok(_) => None,
            };
            let known = wanted.as_ref().ok().and_then(|c| self.live.as_ref()?.secrets.iter().find(|(_, s)| **s == c.secret).map(|(name, _)| name.clone()));
            if let Some(name) = &known {
                problem =
                    Some(tf!("Ce canal est déjà sur votre module, sous le nom « {name} ».", "This channel is already on your module, as “{name}”.", "Dit kanaal staat al op je module, als ‘{name}’."));
            } else if let Ok(c) = &wanted {
                if self.channel_index(&c.name).is_some() {
                    problem = Some(
                        t!(
                            "Un autre canal porte déjà ce nom. Choisissez-en un autre.",
                            "Another channel already has this name. Choose another one.",
                            "Een ander kanaal heeft al deze naam. Kies een andere."
                        )
                        .into(),
                    );
                }
            }
            let slot = self.free_slot();
            if slot.is_none() && problem.is_none() {
                problem = Some(
                    t!(
                        "Votre module n'a plus de place pour un canal. Supprimez-en un d'abord.",
                        "Your module has no room left for a channel. Delete one first.",
                        "Je module heeft geen plaats meer voor een kanaal. Verwijder er eerst een."
                    )
                    .into(),
                );
            }
            if let Some(problem) = &problem {
                ui.add_space(4.0);
                say(ui, problem, p.warn);
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let ready = self.online() && problem.is_none() && !waiting && wanted.as_ref().is_ok_and(|c| !c.name.trim_start_matches('#').trim().is_empty());
                let label = if waiting { t!("Ajout en cours…", "Adding…", "Bezig met toevoegen…") } else { t!("Ajouter le canal", "Add the channel", "Kanaal toevoegen") };
                if button(ui, &p, label, Look::Primary, ready).clicked() {
                    if let (Ok(c), Some(index)) = (&wanted, slot) {
                        add = Some((index, c.name.trim().to_owned(), c.secret));
                    }
                }
                if let Some(name) = &known {
                    if button(ui, &p, t!("Ouvrir ce canal", "Open this channel", "Dit kanaal openen"), Look::Quiet, true).clicked() {
                        open = Some(channel_conv(name));
                    }
                }
                close = button(ui, &p, t!("Annuler", "Cancel", "Annuleren"), Look::Link, true).clicked();
            });
        });
        if several {
            self.start_bulk_add(&joining.text);
            return;
        }
        if pick {
            joining.picture_problem = None;
            joining.picture = Some(self.pick_picture(ctx));
        }
        if let Some((index, name, secret)) = add {
            joining.waiting = Some(index);
            self.send(Command::SetChannel { index, name, secret });
        }
        if let Some(conv) = open {
            self.open_chat(conv);
            return;
        }
        if !close && !(modal.should_close() && joining.picture.is_none()) {
            self.joining = Some(joining);
        }
    }

    /// Choix d'une image dans une fenêtre du système, puis lecture du code, sans figer l'application.
    fn pick_picture(&self, ctx: &egui::Context) -> mpsc::Receiver<Option<Result<String, &'static str>>> {
        let (answer, waiting) = mpsc::channel();
        let ctx = ctx.clone();
        let title = t!("Choisir l'image d'un QR code", "Choose a QR code picture", "Kies een afbeelding met een QR-code");
        let kind = t!("Image", "Picture", "Afbeelding");
        let _ = std::thread::Builder::new().name("qr".into()).spawn(move || {
            let choice = rfd::AsyncFileDialog::new().set_title(title).add_filter(kind, &["png", "jpg", "jpeg"]).pick_file();
            let chosen = futures::executor::block_on(choice).map(|file| file.path().to_owned());
            let _ = answer.send(chosen.map(|path| read_picture(&path)));
            ctx.request_repaint();
        });
        waiting
    }

    /// Le module a pris le canal demandé : on l'ouvre.
    pub(super) fn channel_added(&mut self, index: u8, name: &str) {
        if self.joining.as_ref().is_some_and(|j| j.waiting == Some(index)) {
            self.joining = None;
            self.say(tf!("Canal « {name} » ajouté à votre module.", "Channel “{name}” added to your module.", "Kanaal ‘{name}’ toegevoegd aan je module."));
            self.open_chat(channel_conv(name));
        }
    }

    pub(super) fn channel_refused(&mut self, index: u8) {
        if let Some(joining) = self.joining.as_mut().filter(|j| j.waiting == Some(index)) {
            joining.waiting = None;
        }
    }

    pub(super) fn share_window(&mut self, ctx: &egui::Context) {
        let Some(shared) = self.sharing.clone() else { return };
        let p = self.p;
        let width = 420.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let (title, text, warn, link, key) = match &shared {
            Shared::Channel { name, secret } => {
                let public = *secret == card::PUBLIC_SECRET || (name.starts_with('#') && *secret == hashtag_secret(&name.to_lowercase()));
                let text = if public {
                    t!(
                        "Ce canal est public. Scannez ce code avec l'application MeshCore d'un téléphone, ou envoyez le lien.",
                        "This channel is public. Scan this code with the MeshCore app on a phone, or send the link.",
                        "Dit kanaal is openbaar. Scan deze code met de MeshCore-app op een telefoon, of stuur de link."
                    )
                } else {
                    t!(
                        "Qui scanne ce code ou reçoit ce lien pourra lire et écrire dans ce canal. Ne le donnez qu'à des personnes de confiance.",
                        "Whoever scans this code or gets this link can read and write in this channel. Only give it to people you trust.",
                        "Wie deze code scant of deze link krijgt, kan in dit kanaal lezen en schrijven. Geef hem alleen aan mensen die je vertrouwt."
                    )
                };
                (tf!("Partager « {name} »", "Share “{name}”", "‘{name}’ delen"), text, !public, card::channel_link(name, secret), hex(secret))
            }
            Shared::Contact { name, key, kind, mine } => {
                let title = if *mine { t!("Mon QR code", "My QR code", "Mijn QR-code").to_owned() } else { tf!("Partager {name}", "Share {name}", "{name} delen") };
                let text = if *mine {
                    t!(
                        "Pour vous ajouter à ses contacts, une personne scanne ce code avec l'application MeshCore de son téléphone, ou colle ce lien dans la sienne.",
                        "To add you to their contacts, someone scans this code with the MeshCore app on their phone, or pastes this link into theirs.",
                        "Om jou aan de contacten toe te voegen, scant iemand deze code met de MeshCore-app op de telefoon, of plakt deze link in de eigen app."
                    )
                } else {
                    t!(
                        "Scannez ce code avec l'application MeshCore d'un téléphone pour ajouter ce contact, ou envoyez le lien.",
                        "Scan this code with the MeshCore app on a phone to add this contact, or send the link.",
                        "Scan deze code met de MeshCore-app op een telefoon om dit contact toe te voegen, of stuur de link."
                    )
                };
                (title, text, false, card::contact_link(name, key, *kind), hex(key))
            }
        };
        let mut close = false;
        let mut copied = None;
        let modal = egui::Modal::new(egui::Id::unique("share")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            ui.add(egui::Label::new(RichText::new(&title).font(bold(18.0))).wrap());
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(text).color(if warn { p.warn } else { p.muted }).size(13.5)).wrap());
            ui.add_space(10.0);
            ui.vertical_centered(|ui| qr(ui, &link, 220.0));
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new(&link).font(egui::FontId::monospace(11.5)).color(p.muted)).wrap());
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                let channel = matches!(shared, Shared::Channel { .. });
                if button(ui, &p, t!("Copier le lien", "Copy the link", "Link kopiëren"), Look::Primary, true).clicked() {
                    ui.ctx().copy_text(link.clone());
                    copied =
                        Some(if channel { t!("Lien du canal copié.", "Channel link copied.", "Link van het kanaal gekopieerd.") } else { t!("Lien copié.", "Link copied.", "Link gekopieerd.") });
                }
                let label = if channel { t!("Copier la clé", "Copy the key", "Sleutel kopiëren") } else { t!("Copier la clé publique", "Copy public key", "Publieke sleutel kopiëren") };
                if button(ui, &p, label, Look::Quiet, true).clicked() {
                    ui.ctx().copy_text(key.clone());
                    copied = Some(if channel {
                        t!("Clé du canal copiée.", "Channel key copied.", "Sleutel van het kanaal gekopieerd.")
                    } else {
                        t!("Clé publique copiée.", "Public key copied.", "Publieke sleutel gekopieerd.")
                    });
                }
                close = button(ui, &p, t!("Fermer", "Close", "Sluiten"), Look::Link, true).clicked();
            });
        });
        if let Some(text) = copied {
            self.say(text);
        }
        if close || modal.should_close() {
            self.sharing = None;
        }
    }

    pub(super) fn delete_window(&mut self, ctx: &egui::Context) {
        let Some(deleting) = &self.deleting else { return };
        let (what, waiting) = (deleting.what.clone(), deleting.waiting);
        let p = self.p;
        let width = 420.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let (mut confirm, mut close) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("delete")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            let (title, text) = match &what {
                Gone::Channel { name, .. } => (
                    tf!("Supprimer le canal « {name} » ?", "Delete the channel “{name}”?", "Het kanaal ‘{name}’ verwijderen?"),
                    t!(
                        "Il sera retiré de votre module, et ses messages effacés de cet ordinateur. Pour le retrouver, il faudra à nouveau son lien ou sa clé.",
                        "It will be removed from your module, and its messages erased from this computer. To get it back, you will need its link or key again.",
                        "Het wordt van je module verwijderd en de berichten worden van deze computer gewist. Om het terug te krijgen, heb je opnieuw de link of sleutel nodig."
                    ),
                ),
                Gone::Contact { name, .. } => (
                    tf!("Supprimer {name} de vos contacts ?", "Delete {name} from your contacts?", "{name} uit je contacten verwijderen?"),
                    t!(
                        "Ce contact sera retiré de votre module, et votre conversation effacée de cet ordinateur. Vous pourrez l'ajouter à nouveau plus tard.",
                        "This contact will be removed from your module, and your conversation erased from this computer. You can add it again later.",
                        "Dit contact wordt van je module verwijderd en jullie gesprek wordt van deze computer gewist. Je kunt het later opnieuw toevoegen."
                    ),
                ),
            };
            ui.add(egui::Label::new(RichText::new(title).font(bold(18.0))).wrap());
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(text).color(p.muted).size(13.5)).wrap());
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let label = if waiting { t!("Suppression…", "Deleting…", "Bezig met verwijderen…") } else { t!("Supprimer", "Delete", "Verwijderen") };
                confirm = button(ui, &p, label, Look::Primary, self.online() && !waiting).clicked();
                close = button(ui, &p, t!("Annuler", "Cancel", "Annuleren"), Look::Quiet, true).clicked();
            });
        });
        if confirm {
            if let Some(deleting) = &mut self.deleting {
                deleting.waiting = true;
            }
            self.send(match what {
                Gone::Channel { index, .. } => Command::SetChannel { index, name: String::new(), secret: [0; 16] },
                Gone::Contact { key, .. } => Command::RemoveContact(key),
            });
        } else if close || (modal.should_close() && !waiting) {
            self.deleting = None;
        }
    }

    /// Le module a retiré le canal ou le contact : on efface aussi sa conversation.
    pub(super) fn deleted(&mut self, gone: Gone) {
        if self.deleting.as_ref().is_none_or(|d| d.what != gone) {
            return;
        }
        self.deleting = None;
        self.forget_gone(&gone);
        self.say(match &gone {
            Gone::Channel { name, .. } => tf!("Canal « {name} » supprimé.", "Channel “{name}” deleted.", "Kanaal ‘{name}’ verwijderd."),
            Gone::Contact { name, .. } => tf!("{name} a été retiré de vos contacts.", "{name} was removed from your contacts.", "{name} is uit je contacten verwijderd."),
        });
    }

    /// Efface la conversation d'un canal ou d'un contact que le module a retiré.
    pub(super) fn forget_gone(&mut self, gone: &Gone) {
        let conv = match gone {
            Gone::Channel { name, .. } => channel_conv(name),
            Gone::Contact { key, .. } => direct_conv(key),
        };
        if let Some(history) = self.history() {
            history.forget(&conv);
            match gone {
                Gone::Channel { secret, .. } => history.channels.remove(&hex(secret)),
                Gone::Contact { key, .. } => history.contacts.remove(&hex(key)).map(|c| c.name),
            };
        }
        self.drafts.remove(&conv);
        if let Some(selected) = &mut self.selecting {
            selected.remove(&conv);
        }
        if self.pane == Pane::Chat(conv) || matches!(gone, Gone::Contact { key, .. } if self.pane == Pane::Node(*key)) {
            self.pane = Pane::Empty;
        }
        self.sheet.clear();
        self.touch();
    }

    /// Demande confirmation avant de retirer une conversation du module.
    pub(super) fn ask_delete(&mut self, conv: &str) {
        let what = match conv.strip_prefix('#') {
            Some(name) => self.channel_index(name).zip(self.channel_secret(name)).map(|(index, secret)| Gone::Channel { index, name: name.to_owned(), secret }),
            None => self.live.as_ref().and_then(|l| l.node_of(conv)).filter(|n| n.saved).map(|n| Gone::Contact { key: n.contact.key, name: n.contact.name.clone() }),
        };
        self.deleting = what.map(|what| Deleting { what, waiting: false });
    }

    /// Ce que l'on peut faire d'une conversation. `None` tant que rien n'est choisi.
    pub(super) fn conv_menu(&self, ui: &mut Ui, conv: &str) -> Option<ConvAct> {
        let history = self.history_ref();
        let pinned = history.is_some_and(|h| h.pinned.contains(conv));
        let muted = history.is_some_and(|h| h.muted.contains(conv));
        let channel = conv.starts_with('#');
        let known = channel && self.channel_secret(&conv[1..]).is_some();
        let saved = self.live.as_ref().and_then(|l| l.node_of(conv)).is_some_and(|n| n.saved);
        let mut act = None;
        let mut item = |ui: &mut Ui, label: &str, enabled: bool, wanted: ConvAct| {
            if ui.add_enabled(enabled, egui::Button::new(RichText::new(label).size(13.5))).clicked() {
                act = Some(wanted);
                ui.close();
            }
        };
        item(
            ui,
            if pinned { t!("Retirer des favoris", "Remove from favourites", "Uit favorieten halen") } else { t!("Ajouter aux favoris", "Add to favourites", "Aan favorieten toevoegen") },
            true,
            ConvAct::Pin,
        );
        item(ui, if muted { t!("Retirer la sourdine", "Unmute", "Dempen opheffen") } else { t!("Mettre en sourdine", "Mute", "Dempen") }, true, ConvAct::Mute);
        if channel {
            item(ui, t!("Partager le canal", "Share the channel", "Kanaal delen"), known, ConvAct::Share);
            item(ui, t!("Supprimer le canal…", "Delete the channel…", "Kanaal verwijderen…"), known && self.online(), ConvAct::Delete);
        } else {
            item(ui, t!("Voir sa fiche", "View their page", "Pagina bekijken"), self.live.as_ref().and_then(|l| l.node_of(conv)).is_some(), ConvAct::Profile);
            item(ui, t!("Supprimer le contact…", "Delete the contact…", "Contact verwijderen…"), saved && self.online(), ConvAct::Delete);
        }
        let written = history.is_some_and(|h| h.messages.iter().any(|m| m.conv == conv));
        item(ui, t!("Exporter en fichier texte…", "Export as a text file…", "Exporteren als tekstbestand…"), written && self.exporting.is_none(), ConvAct::Export);
        act
    }

    pub(super) fn conv_act(&mut self, conv: &str, act: ConvAct) {
        match act {
            ConvAct::Pin | ConvAct::Mute => {
                let Some(history) = self.history() else { return };
                let set = if matches!(act, ConvAct::Pin) { &mut history.pinned } else { &mut history.muted };
                if !set.remove(conv) {
                    set.insert(conv.to_owned());
                }
                self.touch();
            }
            ConvAct::Share => {
                if let Some(secret) = conv.strip_prefix('#').and_then(|name| self.channel_secret(name)) {
                    self.sharing = Some(Shared::Channel { name: conv[1..].to_owned(), secret });
                }
            }
            ConvAct::Delete => self.ask_delete(conv),
            ConvAct::Export => self.export(conv),
            ConvAct::Profile => {
                if let Some(key) = self.live.as_ref().and_then(|l| l.node_of(conv)).map(|n| n.contact.key) {
                    self.see(sheet::Who::Key(key));
                }
            }
        }
    }
}

/// Dessine le QR code en noir sur blanc, même en thème sombre : c'est ainsi que les téléphones le lisent le mieux.
fn qr(ui: &mut Ui, text: &str, size: f32) {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else { return };
    let modules = code.width();
    let colors = code.to_colors();
    // Marge blanche de 4 modules, exigée par la norme.
    let cell = (size / (modules + 8) as f32).floor().max(1.0);
    let side = cell * (modules + 8) as f32;
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t!("QR code du canal", "Channel QR code", "QR-code van het kanaal")));
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, egui::Color32::WHITE);
    for (i, color) in colors.iter().enumerate() {
        if *color == qrcode::Color::Dark {
            let (x, y) = ((i % modules + 4) as f32, (i / modules + 4) as f32);
            painter.rect_filled(Rect::from_min_size(rect.min + vec2(x * cell, y * cell), vec2(cell, cell)), 0.0, egui::Color32::BLACK);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Le code dessiné se relit, comme avec un téléphone.
    #[test]
    fn the_drawn_code_reads_back_as_the_link() {
        let link = card::channel_link("Rando & vélo", &[0xab; 16]);
        let code = qrcode::QrCode::new(link.as_bytes()).unwrap();
        let (modules, colors) = (code.width(), code.to_colors());
        let (cell, side) = (6, (modules + 8) * 6);
        let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| {
            let (mx, my) = ((x / cell) as isize - 4, (y / cell) as isize - 4);
            let dark = mx >= 0 && my >= 0 && (mx as usize) < modules && (my as usize) < modules && colors[my as usize * modules + mx as usize] == qrcode::Color::Dark;
            if dark {
                0
            } else {
                255
            }
        });
        let read: Vec<String> = prepared.detect_grids().into_iter().filter_map(|g| g.decode().ok().map(|(_, text)| text)).collect();
        assert_eq!(read, std::slice::from_ref(&link));
        assert_eq!(read_channel(&link).map(|c| c.name), Ok("Rando & vélo".into()));
    }

    pub(crate) fn wait(app: &mut App, ctx: &egui::Context, done: impl Fn(&App) -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        while !done(app) {
            assert!(Instant::now() < limit, "le module simulé n'a pas répondu");
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(980.0, 680.0))), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                app.tick(&ui.ctx().clone());
                app.draw(ui);
            });
            output.textures_delta.clear();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Un canal ajouté s'ouvre et est retenu pour la sauvegarde ; supprimé, il emporte sa conversation.
    #[test]
    fn a_channel_comes_and_goes_with_its_conversation() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        wait(&mut app, &ctx, |app| app.phase == Phase::Ready);
        assert_eq!(app.demo_history.channels.len(), 2, "les canaux du module ne sont pas retenus");

        let secret = [0x5a; 16];
        let mut joining = Joining::new(Way::Join, card::channel_link("Famille", &secret));
        assert_eq!(joining.name, "Famille");
        let index = app.free_slot().expect("place libre");
        joining.waiting = Some(index);
        app.joining = Some(joining);
        app.send(Command::SetChannel { index, name: "Famille".into(), secret });
        wait(&mut app, &ctx, |app| app.joining.is_none());
        let conv = channel_conv("Famille");
        assert!(app.pane == Pane::Chat(conv.clone()), "le canal ajouté ne s'ouvre pas");
        assert_eq!(app.demo_history.channels.get(&hex(&secret)).map(String::as_str), Some("Famille"));

        // En sourdine : ni compteur, ni nombre dans le titre.
        app.conv_act(&conv, ConvAct::Pin);
        app.conv_act(&conv, ConvAct::Mute);
        app.pane = Pane::Empty;
        app.receive(conv.clone(), Some("Jo".into()), "Coucou".into(), now(), Some(0), None);
        assert!(!app.demo_history.unread.contains_key(&conv));
        assert!(app.demo_history.pinned.contains(&conv));

        app.open_chat(conv.clone());
        app.ask_delete(&conv);
        assert!(matches!(&app.deleting, Some(Deleting { what: Gone::Channel { index: i, .. }, .. }) if *i == index));
        app.deleting.as_mut().unwrap().waiting = true;
        app.send(Command::SetChannel { index, name: String::new(), secret: [0; 16] });
        wait(&mut app, &ctx, |app| app.deleting.is_none());
        let h = &app.demo_history;
        assert!(!h.channels.contains_key(&hex(&secret)) && !h.pinned.contains(&conv) && !h.muted.contains(&conv));
        assert!(!h.messages.iter().any(|m| m.conv == conv), "les messages du canal restent");
        assert!(app.pane == Pane::Empty && !app.live.as_ref().unwrap().channels.iter().any(|c| c.1 == "Famille"));
        assert_eq!(app.free_slot(), Some(index), "la place n'est pas rendue");
    }

    #[test]
    fn a_deleted_contact_leaves_the_module_and_the_list() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        wait(&mut app, &ctx, |app| app.phase == Phase::Ready);
        let key = crate::sim::key_of("Pierre");
        let conv = direct_conv(&key);
        assert!(app.demo_history.messages.iter().any(|m| m.conv == conv));
        app.pane = Pane::Node(key);
        app.ask_delete(&conv);
        assert!(matches!(&app.deleting, Some(Deleting { what: Gone::Contact { name, .. }, .. }) if name == "Pierre"));
        app.deleting.as_mut().unwrap().waiting = true;
        app.send(Command::RemoveContact(key));
        wait(&mut app, &ctx, |app| app.deleting.is_none());
        assert!(app.live.as_ref().unwrap().node(&key).is_none_or(|n| !n.saved));
        assert!(!app.demo_history.messages.iter().any(|m| m.conv == conv));
        assert!(!app.demo_history.contacts.contains_key(&hex(&key)));
        assert!(app.pane == Pane::Empty);
        // Un voisin pas enregistré ne se supprime pas.
        app.ask_delete(&conv);
        assert!(app.deleting.is_none());
    }

    /// Une capture d'écran ou une photo du code, en PNG comme en JPEG, redonne le lien.
    #[test]
    fn a_qr_code_picture_gives_back_the_link() {
        let link = card::channel_link("Famille", &[0x5a; 16]);
        let code = qrcode::QrCode::new(link.as_bytes()).unwrap();
        let (modules, colors) = (code.width(), code.to_colors());
        // Le code, blanc autour, au milieu d'une image grise plus grande, comme une capture de la fenêtre.
        let picture = image::GrayImage::from_fn(600, 500, |x, y| {
            let (mx, my) = ((x as isize - 150) / 5 - 4, (y as isize - 100) / 5 - 4);
            let inside = (-4..modules as isize + 4).contains(&mx) && (-4..modules as isize + 4).contains(&my) && x >= 150 && y >= 100;
            let dark = inside && mx >= 0 && my >= 0 && (mx as usize) < modules && (my as usize) < modules && colors[my as usize * modules + mx as usize] == qrcode::Color::Dark;
            image::Luma([if dark {
                20
            } else if inside {
                250
            } else {
                120
            }])
        });
        let folder = std::env::temp_dir();
        for name in ["companion-qr.png", "companion-qr.jpg"] {
            let path = folder.join(format!("{}-{name}", std::process::id()));
            picture.save(&path).unwrap();
            let read = read_picture(&path);
            let _ = std::fs::remove_file(&path);
            assert_eq!(read.as_deref(), Ok(link.as_str()), "{name}");
        }
        assert!(read_picture(&folder.join("companion-absent.png")).is_err());
    }

    #[test]
    fn each_way_gives_its_key() {
        let mut joining = Joining::new(Way::Hashtag, String::new());
        joining.name = "test".into();
        assert_eq!(joining.wanted().map(|c| (c.name, hex(&c.secret))), Ok(("#test".into(), "9cd8fcf22a47333b591d96a2b848b73f".into())));
        joining.way = Way::Create;
        let created = joining.wanted().unwrap();
        assert_eq!(created.name, "test");
        assert_ne!(created.secret, [0; 16]);
        assert_ne!(created.secret, Joining::new(Way::Create, String::new()).fresh, "chaque canal créé a sa propre clé");
        let joining = Joining::new(Way::Join, "meshcore://channel/add?name=Famille&secret=0102030405060708090a0b0c0d0e0f10".into());
        assert_eq!(joining.name, "Famille");
        assert_eq!(joining.wanted().map(|c| c.secret[15]), Ok(0x10));
        assert_eq!(Joining::new(Way::Join, String::new()).wanted().map(|c| c.secret), Err(None), "rien d'écrit : rien à reprocher");
    }
}
