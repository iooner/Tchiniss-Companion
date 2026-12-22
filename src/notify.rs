//! Notification du système pour un message privé, avec ou sans son.

/// Montre la notification sans faire attendre l'application : le système peut mettre un moment à répondre.
pub fn show(title: &str, body: &str, sound: bool) {
    let (title, body) = (title.to_owned(), body.to_owned());
    let _ = std::thread::Builder::new().name("notification".into()).spawn(move || {
        #[cfg(target_os = "macos")]
        {
            // Sans cela, la notification serait présentée au nom du Finder.
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                let _ = notify_rust::set_application("io.iooner.tchiniss-companion");
            });
        }
        let mut notification = notify_rust::Notification::new();
        notification.summary(&title).body(&body);
        #[cfg(all(unix, not(target_os = "macos")))]
        notification.appname(crate::APP_NAME).icon(crate::linux::NAME);
        if sound {
            notification.sound_name(if cfg!(target_os = "macos") {
                "NSUserNotificationDefaultSoundName"
            } else if cfg!(windows) {
                "IM"
            } else {
                "message-new-instant"
            });
        }
        let _ = notification.show();
    });
}

/// Le texte d'une notification reste court : on garde des phrases entières, et au moins la première.
pub fn short(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut kept = 0;
    for (i, c) in flat.char_indices() {
        let end = i + c.len_utf8();
        let boundary = end == flat.len() || (matches!(c, '.' | '!' | '?' | '…') && flat[end..].starts_with(' '));
        if boundary && (kept == 0 || flat[..end].chars().count() <= 180) {
            kept = end;
        }
    }
    flat[..kept].to_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_message_keeps_whole_sentences() {
        let long = format!("Première phrase. {}. Fin.", "mot ".repeat(60).trim());
        assert_eq!(super::short(&long), "Première phrase.");
        assert_eq!(super::short("Salut !\n Ça va ?"), "Salut ! Ça va ?");
        let one = "x".repeat(300);
        assert_eq!(super::short(&one), one, "une seule phrase n'est jamais coupée");
    }
}
