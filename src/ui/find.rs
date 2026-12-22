//! Retrouver un message, et garder une conversation dans un fichier texte.

use super::*;

/// Minuscules sans accents : « Été » se trouve en cherchant « ete ».
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => out.push('a'),
            'ç' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => out.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            '’' | '‘' => out.push('\''),
            c => out.push(c),
        }
    }
    out
}

/// Messages qui contiennent le texte cherché, ou dont l'auteur porte ce nom : les plus récents d'abord.
pub fn matching<'a>(history: &'a History, wanted: &str) -> Vec<&'a Message> {
    let wanted = fold(wanted.trim());
    if wanted.is_empty() {
        return vec![];
    }
    history.messages.iter().rev().filter(|m| fold(&m.text).contains(&wanted) || m.author.as_deref().is_some_and(|a| fold(a).contains(&wanted))).take(200).collect()
}

/// La conversation en texte simple, lisible partout : une ligne par message, avec la date, l'heure et l'auteur.
pub fn export_text(name: &str, messages: &[&Message], at: i64) -> String {
    let format = t!("%d/%m/%Y %H:%M", "%Y-%m-%d %H:%M", "%d-%m-%Y %H:%M");
    let mut text = tf!("Conversation « {name} »", "Conversation “{name}”", "Gesprek ‘{name}’");
    text.push('\n');
    text.push_str(&tf!("Exportée de {} le {}", "Exported from {} on {}", "Geëxporteerd uit {} op {}", crate::APP_NAME, local(at).format(format)));
    text.push_str("\n\n");
    for m in messages {
        let who = if m.mine() { t!("Vous", "You", "Jij") } else { m.author.as_deref().unwrap_or(name) };
        let date = local(shown_at(m)).format(format);
        let head = tf!("{date}  {who} : ", "{date}  {who}: ", "{date}  {who}: ");
        // Les lignes suivantes d'un même message sont décalées, pour rester lisibles.
        let indent = " ".repeat(head.chars().count());
        for (i, line) in m.text.lines().enumerate() {
            text.push_str(if i == 0 { &head } else { &indent });
            text.push_str(line);
            text.push('\n');
        }
        if m.text.is_empty() {
            text.push_str(&head);
            text.push('\n');
        }
    }
    text
}

/// Un nom de fichier valable partout.
pub fn file_name(name: &str, at: i64) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|#".contains(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = if clean.is_empty() { t!("Conversation", "Conversation", "Gesprek").to_owned() } else { clean };
    format!("{clean} {}.txt", local(at).format("%Y-%m-%d"))
}

impl App {
    /// Liste des messages trouvés, à la place des conversations.
    pub(super) fn found_messages(&mut self, ui: &mut Ui) {
        let p = self.p;
        let Some(history) = self.history_ref() else { return };
        let found = matching(history, &self.msg_search);
        let mut open = None;
        ScrollArea::vertical().id_salt("found").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if found.is_empty() {
                self.hint(ui, t!("Aucun message ne contient ce texte.", "No message contains this text.", "Geen enkel bericht bevat deze tekst."));
            }
            for m in found {
                let name = self.conv_name(&m.conv);
                let glyph = if m.conv.starts_with('#') { Glyph::Channel } else { Glyph::Node(self.live.as_ref().and_then(|l| l.node_of(&m.conv)).map_or(NodeKind::Chat, |n| n.contact.kind)) };
                let who = if m.mine() { Some(t!("Vous", "You", "Jij")) } else { m.author.as_deref() };
                let line = who.map_or(m.text.clone(), |w| tf!("{w} : {}", "{w}: {}", "{w}: {}", m.text));
                let when = short_time(shown_at(m));
                let response = row(ui, &p, Row { glyph, name: &name, line: &line, when: &when, badge: 0, selected: false, faded: false, pinned: false, muted: false, check: None });
                if response.clicked() {
                    open = Some((m.conv.clone(), m.id));
                }
            }
            ui.add_space(12.0);
        });
        if let Some((conv, id)) = open {
            self.open_chat(conv);
            self.focus_composer = false;
            (self.jump, self.flash) = (Some(id), Some((id, Instant::now())));
        }
    }

    /// Champ de recherche des messages, au-dessus de la liste des conversations.
    pub(super) fn message_search(&mut self, ui: &mut Ui) {
        let p = self.p;
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let field = TextEdit::singleline(&mut self.msg_search)
                .id_salt("message-search")
                .hint_text(RichText::new(t!("Chercher dans les messages", "Search messages", "Zoeken in berichten")).color(p.muted))
                .margin(vec2(12.0, 8.0))
                .desired_width(side() - 32.0);
            let field = ui.add(field);
            if field.has_focus() && ui.input(|i| i.key_pressed(Keyboard::Escape)) {
                self.msg_search.clear();
            }
        });
    }

    /// Choix du fichier puis écriture, sans figer l'application.
    pub(super) fn export(&mut self, conv: &str) {
        let Some(history) = self.history_ref() else { return };
        let name = self.conv_name(conv);
        let messages: Vec<&Message> = history.messages.iter().filter(|m| m.conv == conv).collect();
        let at = now() as i64;
        let text = export_text(&name, &messages, at);
        let file = file_name(&name, at);
        let (answer, waiting) = mpsc::channel();
        let title = t!("Exporter la conversation", "Export the conversation", "Het gesprek exporteren");
        let kind = t!("Texte", "Text", "Tekst");
        let started = std::thread::Builder::new().name("export".into()).spawn(move || {
            let choice = rfd::AsyncFileDialog::new().set_title(title).set_file_name(file).add_filter(kind, &["txt"]).save_file();
            let Some(path) = futures::executor::block_on(choice).map(|f| f.path().to_owned()) else { return };
            let _ = answer.send(std::fs::write(&path, text).map(|_| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).map_err(|_| ()));
        });
        if started.is_ok() {
            self.exporting = Some(waiting);
        }
    }

    pub(super) fn exported(&mut self) {
        let Some(waiting) = &self.exporting else { return };
        match waiting.try_recv() {
            Ok(Ok(file)) => {
                self.exporting = None;
                self.say(tf!("Conversation enregistrée dans « {file} ».", "Conversation saved in “{file}”.", "Gesprek opgeslagen in ‘{file}’."));
            }
            Ok(Err(())) => {
                self.exporting = None;
                self.say(t!(
                    "Le fichier n'a pas pu être écrit à cet endroit. Essayez un autre dossier.",
                    "The file could not be written there. Try another folder.",
                    "Het bestand kon daar niet worden geschreven. Probeer een andere map."
                ));
            }
            Err(mpsc::TryRecvError::Disconnected) => self.exporting = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_case_and_accents() {
        let mut history = History::default();
        for (author, text) in [(Some("Élodie"), "On se voit à l'Été ?"), (None, "Rien à voir"), (Some("Luc"), "CAFÉ demain")] {
            history.receive(channel_conv("Public"), author.map(Into::into), text.into(), 1_800_000_000, 1_800_000_000, None, None);
        }
        let texts = |wanted: &str| matching(&history, wanted).iter().map(|m| m.text.clone()).collect::<Vec<_>>();
        assert_eq!(texts("ete"), ["On se voit à l'Été ?"]);
        assert_eq!(texts("café"), ["CAFÉ demain"]);
        assert_eq!(texts("elodie"), ["On se voit à l'Été ?"], "l'auteur compte aussi");
        assert!(texts("  ").is_empty());
        assert_eq!(fold("Œuf L’été"), "oeuf l'ete");
    }

    #[test]
    fn an_export_has_one_line_per_message() {
        crate::lang::set(crate::lang::Lang::French);
        let at = Local.with_ymd_and_hms(2026, 12, 22, 14, 3, 0).unwrap().timestamp();
        let mine = Message { status: Status::Delivered, text: "Bonjour\nà tous".into(), at: at as u32, seen: at, ..Default::default() };
        let theirs = Message { author: Some("Luc".into()), text: "Salut".into(), at: at as u32 + 60, seen: at + 60, ..Default::default() };
        let text = export_text("Public", &[&mine, &theirs], at);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "Conversation « Public »");
        assert_eq!(lines[3], "22/12/2026 14:03  Vous : Bonjour");
        assert_eq!(lines[4], format!("{}à tous", " ".repeat("22/12/2026 14:03  Vous : ".chars().count())));
        assert_eq!(lines[5], "22/12/2026 14:04  Luc : Salut");
        assert_eq!(file_name("Rando/vélo #1", at), "Rando vélo 1 2026-12-22.txt");
    }
}
