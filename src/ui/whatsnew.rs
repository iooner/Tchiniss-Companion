//! Nouveautés, montrées une seule fois après une mise à jour.

use super::*;
use crate::update::rank;

/// Version des dernières nouveautés. Une version qui ne change rien de visible garde celles d'avant.
const ABOUT: &str = "1.1.5";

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
            since: "1.1.5",
            title: t!("Canaux", "Channels", "Kanalen"),
            text: t!(
                "Ajoutez un canal avec son lien, sa clé ou l'image de son QR code, créez-en un, et partagez-le d'un clic. Votre module a aussi son QR code, sur sa page.",
                "Add a channel with its link, its key or a picture of its QR code, create one, and share it in one click. Your module has its own QR code too, on its page.",
                "Voeg een kanaal toe met de link, de sleutel of een afbeelding van de QR-code, maak er een, en deel het met één klik. Ook je module heeft een QR-code, op de eigen pagina."
            ),
        },
        Note {
            since: "1.1.5",
            title: t!("Favoris et sourdine", "Favourites and mute", "Favorieten en dempen"),
            text: t!(
                "Un clic droit sur une conversation la garde en haut de la liste, ou la fait taire : ni compteur, ni pastille.",
                "Right-click a conversation to keep it at the top of the list, or to silence it: no counter, no badge.",
                "Klik met de rechtermuisknop op een gesprek om het bovenaan te houden, of om het te dempen: geen teller, geen bolletje."
            ),
        },
        Note {
            since: "1.1.5",
            title: t!("Supprimer", "Delete", "Verwijderen"),
            text: t!(
                "Retirez un canal ou un contact de votre module, après confirmation.",
                "Remove a channel or a contact from your module, after confirming.",
                "Verwijder een kanaal of een contact van je module, na bevestiging."
            ),
        },
        Note {
            since: "1.1.5",
            title: t!("Colonne ajustable", "Adjustable column", "Aanpasbare kolom"),
            text: t!(
                "Tirez sur le bord de la liste des conversations pour l'élargir. Un double-clic la remet comme avant.",
                "Drag the edge of the conversation list to widen it. A double-click puts it back.",
                "Sleep aan de rand van de gesprekkenlijst om ze breder te maken. Dubbelklikken zet ze terug."
            ),
        },
        Note {
            since: "1.1.5",
            title: t!("Avant de quitter", "Before quitting", "Voor het afsluiten"),
            text: t!(
                "L'application demande confirmation avant de se fermer. Les canaux du module sont aussi dans la sauvegarde.",
                "The app asks before it closes. Your module's channels are now in the backup too.",
                "De app vraagt eerst of je wilt afsluiten. De kanalen van je module zitten nu ook in de back-up."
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
