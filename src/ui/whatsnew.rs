//! Nouveautés, montrées une seule fois après une mise à jour.

use super::*;
use crate::update::rank;

/// Version des dernières nouveautés. Une version qui ne change rien de visible garde celles d'avant.
const ABOUT: &str = "1.1.8";

struct Note {
    /// Version qui l'a apportée : qui en saute une voit aussi ce qu'elle changeait.
    since: &'static str,
    title: &'static str,
    text: &'static str,
}

/// Trois à cinq nouveautés, sans détail technique : un titre et une phrase. Les plus anciennes s'en vont.
fn notes() -> [Note; 5] {
    [
        Note {
            since: "1.1.7",
            title: t!("Plusieurs à la fois", "Several at once", "Meerdere tegelijk"),
            text: t!(
                "Collez une liste de liens pour ajouter plusieurs canaux ou contacts d'un coup. « Sélectionner », en haut des listes, en supprime plusieurs après une seule confirmation.",
                "Paste a list of links to add several channels or contacts at once. “Select”, at the top of the lists, deletes several after a single confirmation.",
                "Plak een lijst met links om meerdere kanalen of contacten tegelijk toe te voegen. Met ‘Selecteren’, bovenaan de lijsten, verwijder je er meerdere na één bevestiging."
            ),
        },
        Note {
            since: "1.1.8",
            title: t!("Traduire", "Translate", "Vertalen"),
            text: t!(
                "Sous un message écrit dans une autre langue, « Traduire » le traduit d'un clic. Avant la première traduction, l'application dit où part le texte.",
                "Under a message written in another language, “Translate” translates it in one click. Before the first translation, the app tells you where the text goes.",
                "Onder een bericht in een andere taal vertaalt ‘Vertalen’ het met één klik. Voor de eerste vertaling zegt de app waar de tekst naartoe gaat."
            ),
        },
        Note {
            since: "1.1.7",
            title: t!("Messages privés", "Private messages", "Privéberichten"),
            text: t!(
                "Ils vous sont signalés par le système, avec un son, sauf en sourdine. Sans confirmation, ils repartent seuls après 15 secondes, 1 minute puis 3 minutes.",
                "The system tells you about them, with a sound, unless muted. With no confirmation, they go out again by themselves after 15 seconds, 1 minute and then 3 minutes.",
                "Het systeem meldt ze je, met een geluid, behalve als ze gedempt zijn. Zonder bevestiging vertrekken ze vanzelf opnieuw na 15 seconden, 1 minuut en dan 3 minuten."
            ),
        },
        Note {
            since: "1.1.7",
            title: t!("Recherche et export", "Search and export", "Zoeken en exporteren"),
            text: t!(
                "Retrouvez un message en tapant quelques mots au-dessus des conversations. Le menu « ⋯ » d'une conversation l'enregistre dans un fichier texte.",
                "Find a message by typing a few words above the conversations. A conversation's “⋯” menu saves it as a text file.",
                "Vind een bericht terug door enkele woorden boven de gesprekken te typen. Het menu ‘⋯’ van een gesprek bewaart het in een tekstbestand."
            ),
        },
        Note {
            since: "1.1.7",
            title: t!("Près de l'horloge", "Next to the clock", "Naast de klok"),
            text: t!(
                "L'icône de l'application, près de l'horloge, montre les messages non lus et rouvre la fenêtre. Un point rouge signale ce qui est arrivé pendant que la fenêtre était réduite.",
                "The app's icon, next to the clock, shows unread messages and reopens the window. A red dot shows what arrived while the window was minimised.",
                "Het pictogram van de app, naast de klok, toont ongelezen berichten en opent het venster opnieuw. Een rode stip toont wat er binnenkwam terwijl het venster geminimaliseerd was."
            ),
        },
    ]
}

/// Celles que la personne n'a pas encore vues, ou toutes si elle demande à les revoir.
fn unseen(seen: Option<&str>) -> Vec<Note> {
    let all = || notes().into_iter();
    let new: Vec<Note> = all().filter(|note| rank(note.since) > seen.and_then(rank)).collect();
    if new.is_empty() {
        all().collect()
    } else {
        new
    }
}

/// Jamais à la première installation : tout y est nouveau.
pub fn due(seen: Option<&str>, first_time: bool) -> bool {
    match seen {
        Some(seen) => rank(seen) < rank(ABOUT),
        None => !first_time,
    }
}

impl App {
    pub(super) fn whats_new_window(&mut self, ctx: &egui::Context) {
        if !self.whats_new {
            return;
        }
        let p = self.p;
        let width = 440.0_f32.min(ctx.content_rect().width() - 96.0);
        let frame = egui::Frame::new().fill(p.bg).corner_radius(16.0).stroke(Stroke::new(1.0, p.line)).inner_margin(24.0);
        let mut done = false;
        let modal = egui::Modal::new(egui::Id::unique("whats-new")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            ui.label(RichText::new(tf!("Quoi de neuf dans la version {}", "What's new in version {}", "Wat is er nieuw in versie {}", ABOUT)).font(bold(18.0)));
            ui.add_space(8.0);
            for Note { title, text, .. } in unseen(self.store.seen.as_deref()) {
                ui.horizontal_top(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 20.0), Sense::hover());
                    ui.painter().circle_filled(pos2(rect.left() + 5.0, rect.center().y), 4.0, p.accent);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(title).font(medium(15.0)));
                        ui.add(egui::Label::new(RichText::new(text).color(p.muted).size(13.5)).wrap());
                    });
                });
                ui.add_space(6.0);
            }
            ui.add_space(6.0);
            done = button(ui, &p, t!("C'est parti", "Let's go", "Aan de slag"), Look::Primary, true).clicked();
        });
        if done || modal.should_close() {
            self.whats_new = false;
            self.store.seen = Some(crate::VERSION.into());
            self.touch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_is_shown_once_after_an_update_and_never_at_first() {
        assert!(!due(None, true), "première installation");
        // Les versions 1.0 et 1.1.0 ne retenaient pas ce qui avait été vu.
        assert!(due(None, false) && due(Some("1.1.0"), false));
        assert!(!due(Some(ABOUT), false) && !due(Some("9.0.0"), false));
        assert!(rank(ABOUT) <= rank(crate::VERSION), "nouveautés d'une version qui n'existe pas encore");
        assert_eq!(notes().iter().map(|n| rank(n.since)).max(), Some(rank(ABOUT)));
        let count = |seen| unseen(seen).len();
        assert_eq!((count(None), count(Some("1.1.0")), count(Some("1.1.4")), count(Some(ABOUT))), (5, 5, 5, 5));
    }
}
