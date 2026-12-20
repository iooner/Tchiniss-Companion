//! Langue de l'interface. Chaque texte est écrit là où il sert, dans les trois langues : `t!("français", "anglais", "néerlandais")`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Lang {
    French,
    English,
    Dutch,
}

impl Lang {
    /// Chaque langue, son nom et le code affiché.
    pub const ALL: [(Lang, &'static str, &'static str); 3] = [(Lang::French, "Français", "FR"), (Lang::Dutch, "Nederlands", "NL"), (Lang::English, "English", "EN")];

    pub fn from_code(code: &str) -> Self {
        let code = code.to_lowercase();
        if code.starts_with("fr") {
            Lang::French
        } else if code.starts_with("nl") {
            Lang::Dutch
        } else {
            Lang::English
        }
    }

    /// Celle de l'ordinateur ; l'anglais pour qui ne parle ni français ni néerlandais.
    pub fn of_computer() -> Self {
        if cfg!(test) {
            return Lang::French;
        }
        Self::from_code(&sys_locale::get_locale().unwrap_or_default())
    }
}

#[cfg(not(test))]
mod current {
    use super::Lang;
    use std::sync::atomic::{AtomicU8, Ordering};
    static CHOICE: AtomicU8 = AtomicU8::new(0);

    pub fn get() -> Lang {
        match CHOICE.load(Ordering::Relaxed) {
            0 => Lang::French,
            1 => Lang::English,
            _ => Lang::Dutch,
        }
    }
    pub fn set(lang: Lang) {
        CHOICE.store(lang as u8, Ordering::Relaxed);
    }
}

/// Les essais tournent en parallèle : chacun a sa langue, le français au départ.
#[cfg(test)]
mod current {
    use super::Lang;
    use std::cell::Cell;
    thread_local!(static CHOICE: Cell<Lang> = const { Cell::new(Lang::French) });

    pub fn get() -> Lang {
        CHOICE.get()
    }
    pub fn set(lang: Lang) {
        CHOICE.set(lang);
    }
}

pub use current::{get, set};

/// Un texte fixe dans la langue choisie.
macro_rules! t {
    ($fr:literal, $en:literal, $nl:literal $(,)?) => {
        match $crate::lang::get() {
            $crate::lang::Lang::French => $fr,
            $crate::lang::Lang::English => $en,
            $crate::lang::Lang::Dutch => $nl,
        }
    };
}

/// Comme `format!`, avec un modèle par langue et les mêmes valeurs pour toutes.
macro_rules! tf {
    ($fr:literal, $en:literal, $nl:literal $($values:tt)*) => {
        match $crate::lang::get() {
            $crate::lang::Lang::French => format!($fr $($values)*),
            $crate::lang::Lang::English => format!($en $($values)*),
            $crate::lang::Lang::Dutch => format!($nl $($values)*),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_starts_in_the_language_of_the_computer() {
        for (code, lang) in
            [("fr-BE", Lang::French), ("fr_FR.UTF-8", Lang::French), ("FR", Lang::French), ("nl-BE", Lang::Dutch), ("nl_NL.UTF-8", Lang::Dutch), ("de-BE", Lang::English), ("", Lang::English)]
        {
            assert_eq!(Lang::from_code(code), lang, "{code}");
        }
    }

    #[test]
    fn texts_follow_the_chosen_language() {
        let n = 2;
        for (lang, name, count) in [(Lang::French, "Voisins", "2 sur 9"), (Lang::English, "Nodes", "2 of 9"), (Lang::Dutch, "Buren", "2 van 9")] {
            set(lang);
            assert_eq!((t!("Voisins", "Nodes", "Buren"), tf!("{n} sur {}", "{n} of {}", "{n} van {}", 9)), (name, count.into()));
            assert_eq!(get(), lang);
        }
    }
}
