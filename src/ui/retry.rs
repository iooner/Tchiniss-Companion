//! Renvoi automatique d'un message privé resté sans confirmation : après 15 secondes, puis 1 minute, puis 3 minutes.

use super::*;

/// Attente avant chaque nouvel essai.
pub const DELAYS: [u64; 3] = [15, 60, 180];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Retry {
    /// Moment du prochain essai, une fois le message resté sans confirmation.
    pub due: Option<Instant>,
    /// Essais automatiques déjà faits.
    pub done: usize,
}

impl App {
    /// Un message privé part : il sera renvoyé seul s'il reste sans confirmation.
    pub(super) fn watch_delivery(&mut self, id: u64) {
        if !self.store.no_auto_resend {
            self.retry.insert(id, Retry { due: None, done: 0 });
        }
    }

    /// Secondes avant le prochain essai, pour l'afficher sous le message.
    pub(super) fn retry_in(&self, id: u64) -> Option<u64> {
        let due = self.retry.get(&id)?.due?;
        Some(due.saturating_duration_since(Instant::now()).as_secs_f32().ceil() as u64)
    }

    pub(super) fn cancel_retry(&mut self, id: u64) {
        self.retry.remove(&id);
    }

    /// Programme les essais et lance ceux dont l'heure est venue.
    pub(super) fn retry_due(&mut self, ctx: &egui::Context) {
        if self.retry.is_empty() {
            return;
        }
        let now = Instant::now();
        let online = self.online();
        let mut resend = vec![];
        let statuses: HashMap<u64, Status> = self.history_ref().map(|h| h.messages.iter().filter(|m| self.retry.contains_key(&m.id)).map(|m| (m.id, m.status)).collect()).unwrap_or_default();
        self.retry.retain(|id, retry| match statuses.get(id) {
            Some(Status::Unconfirmed) => match retry.due {
                None if retry.done < DELAYS.len() => {
                    retry.due = Some(now + Duration::from_secs(DELAYS[retry.done]));
                    true
                }
                // Trois essais sans réponse : la personne garde le bouton « Renvoyer ».
                None => false,
                Some(due) if due <= now && online => {
                    resend.push(*id);
                    (retry.due, retry.done) = (None, retry.done + 1);
                    true
                }
                Some(_) => true,
            },
            Some(Status::Sending | Status::Sent) => true,
            // Reçu, non envoyé ou effacé : plus rien à faire.
            _ => false,
        });
        for id in resend {
            self.resend(id);
        }
        if self.retry.values().any(|r| r.due.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    /// Même horodatage, essai suivant : le destinataire ne verra pas de doublon.
    pub(super) fn resend(&mut self, id: u64) {
        // Le chemin connu n'a pas abouti : on l'oublie, pour que le message cherche une autre route.
        let lost = self.history_ref().and_then(|h| h.messages.iter().find(|m| m.id == id)).filter(|m| m.status == Status::Unconfirmed && matches!(m.via, Some(Via::Path(_)))).map(|m| m.conv.clone());
        let node = lost.and_then(|conv| self.live.as_mut()?.nodes.iter_mut().find(|n| conv == direct_conv(&n.contact.key)));
        if let Some(node) = node {
            node.contact = node.contact.clone().without_route();
            let key = node.contact.key;
            self.send(Command::ForgetPath(key));
        }
        self.update_message(id, |m| {
            m.status = Status::Sending;
            m.attempt = m.attempt.wrapping_add(1);
            m.packet = None;
        });
        self.transmit(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unconfirmed_message_is_sent_again_three_times_at_most() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { demo: true, ..Default::default() });
        super::super::channels::tests::wait(&mut app, &ctx, |app| app.phase == Phase::Ready);
        // Personne derrière cette clé : chaque essai échoue tout de suite, sans attendre la radio simulée.
        let conv = direct_conv(&[7; 32]);
        let history = app.history().unwrap();
        let id = history.next_id();
        history.messages.push(Message { id, conv, status: Status::Unconfirmed, text: "Tu me reçois ?".into(), at: now(), seen: now() as i64, ..Default::default() });
        app.watch_delivery(id);
        app.retry_due(&ctx);
        let first = app.retry_in(id).expect("un essai est prévu");
        assert!((14..=15).contains(&first), "{first}");
        for (step, wait) in DELAYS.iter().enumerate() {
            assert!(app.retry_in(id).unwrap() <= *wait);
            let retry = app.retry.get_mut(&id).unwrap();
            assert_eq!((retry.done, retry.due.is_some()), (step, true));
            retry.due = Some(Instant::now());
            app.retry_due(&ctx);
            // Sans module enregistré, l'envoi échoue tout de suite : on le remet « sans confirmation » pour la suite.
            assert_eq!(app.retry.get(&id).map(|r| r.done), Some(step + 1));
            app.update_message(id, |m| m.status = Status::Unconfirmed);
            app.retry_due(&ctx);
        }
        assert!(!app.retry.contains_key(&id), "pas de quatrième essai");

        // Annulé, il ne repart pas ; reçu, il n'est plus suivi.
        app.watch_delivery(id);
        app.retry_due(&ctx);
        app.cancel_retry(id);
        assert_eq!(app.retry_in(id), None);
        app.watch_delivery(id);
        app.update_message(id, |m| m.status = Status::Delivered);
        app.retry_due(&ctx);
        assert!(app.retry.is_empty());
    }
}
