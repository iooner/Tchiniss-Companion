//! Nouveautés, montrées une seule fois après une mise à jour.

use super::*;
use crate::update::rank;

/// Version des dernières nouveautés. Une version qui ne change rien de visible garde celles d'avant.
const ABOUT: &str = "1.1.4";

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
            since: "1.1.4",
            title: t!("Pastille sur l'icône", "Badge on the icon", "Bolletje op het icoon"),
            text: t!(
                "Sur Mac, l'icône de l'application dans le Dock montre combien de messages vous n'avez pas encore lus.",
                "On a Mac, the app's icon in the Dock shows how many messages you have not read yet.",
                "Op een Mac toont het icoon van de app in het Dock hoeveel berichten je nog niet hebt gelezen."
            ),
        },
        Note {
            since: "1.1.3",
            title: t!("Mises à jour automatiques", "Automatic updates", "Automatische updates"),
            text: t!(
                "Les nouvelles versions se téléchargent seules et s'installent quand vous quittez l'application.",
                "New versions download by themselves and install when you quit the app.",
                "Nieuwe versies worden vanzelf gedownload en geïnstalleerd wanneer je de app afsluit."
            ),
        },
        Note {
            since: "1.1.2",
            title: t!("Messages non lus", "Unread messages", "Ongelezen berichten"),
            text: t!("Leur nombre s'affiche dans le titre de la fenêtre.", "Their number is shown in the window title.", "Het aantal staat in de titel van het venster."),
        },
        Note {
            since: "1.1.2",
            title: t!("Roue dentée", "Gear button", "Tandwiel"),
            text: t!(
                "En bas de la fenêtre, elle réunit la sauvegarde, la version et ces nouveautés.",
                "At the bottom of the window, it brings together backup, version and this list.",
                "Onderaan het venster vind je er de back-up, de versie en deze lijst."
            ),
        },
        Note {
            since: "1.1.2",
            title: t!("Horloge du module", "Module clock", "Klok van de module"),
            text: t!("Mettez-la à l'heure en un clic, depuis la page de votre module.", "Set it in one click, from your module's page.", "Zet ze met één klik juist, op de pagina van je module."),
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
        assert_eq!((count(None), count(Some("1.1.0")), count(Some("1.1.2")), count(Some("1.1.3")), count(Some(ABOUT))), (5, 5, 2, 1, 5));
    }
}
