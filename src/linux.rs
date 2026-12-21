//! Sous Linux, le programme, son dossier et celui des données portent un nom technique, en minuscules et sans
//! espace, pour la ligne de commande. Le nom affiché reste « Tchiniss Companion ».
//!
//! Jusqu'à la 1.1.5, tout s'appelait « Tchiniss Companion ». Au premier lancement, une installation à l'ancien nom est
//! rangée sous le nouveau, avec un lien à chaque ancienne place pour que les raccourcis existants marchent encore.
//! Ce que la personne a déjà renommé à la main est laissé tel quel, et rien n'est jamais écrasé.

use std::path::{Path, PathBuf};
use std::{fs, io};

/// Nom technique : programme, dossier d'installation, dossier des données et identifiant de fenêtre.
pub const NAME: &str = "tchiniss-companion";
/// Nom utilisé jusqu'à la 1.1.5.
pub const OLD_NAME: &str = "Tchiniss Companion";
/// Posé à côté du programme publié : c'est ainsi qu'on le distingue d'un programme construit depuis le code.
pub const DESKTOP: &str = "tchiniss-companion.desktop";
const DESKTOP_TEXT: &str = include_str!("../packaging/tchiniss-companion.desktop");
/// Fichiers livrés par les versions 1.0.0, puis 1.1.0 à 1.1.5. Modifiés par la personne, ils ne sont pas remplacés.
const OLD_DESKTOP_TEXTS: [&str; 2] = [
    "[Desktop Entry]\nType=Application\nName=Tchiniss Companion\nComment=Messagerie pour modules MeshCore\nExec=\"Tchiniss Companion\"\nIcon=tchiniss-companion\nStartupWMClass=Tchiniss Companion\nCategories=Network;InstantMessaging;\n",
    "[Desktop Entry]\nType=Application\nName=Tchiniss Companion\nComment=Messaging for MeshCore modules\nComment[fr]=Messagerie pour modules MeshCore\nComment[nl]=Berichten voor MeshCore-modules\nExec=\"Tchiniss Companion\"\nIcon=tchiniss-companion\nStartupWMClass=Tchiniss Companion\nCategories=Network;InstantMessaging;\n",
];

/// Programme publié, et non construit depuis le code : son fichier `.desktop` est à côté de lui.
pub fn packaged(exe: &Path) -> bool {
    exe.with_file_name(DESKTOP).is_file()
}

/// Quelque chose occupe déjà cette place, même un lien cassé.
pub fn taken(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Donne le nom `name` à `from`, et laisse à l'ancienne place un lien vers lui. Si le lien ne peut pas être posé,
/// tout est remis comme avant.
fn rename_with_link(from: &Path, name: &str) -> io::Result<PathBuf> {
    let to = from.with_file_name(name);
    if taken(&to) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, &to)?;
    if let Err(error) = std::os::unix::fs::symlink(name, from) {
        let _ = fs::rename(&to, from);
        return Err(error);
    }
    Ok(to)
}

/// Range une installation à l'ancien nom sous le nouveau, et renvoie la place du programme ensuite.
/// Sans effet sur un programme construit depuis le code, ou déjà rangé.
pub fn tidy(exe: &Path) -> PathBuf {
    let mut exe = exe.to_owned();
    if !packaged(&exe) {
        return exe;
    }
    if exe.file_name().is_some_and(|n| n == OLD_NAME) && !is_link(&exe) {
        if let Ok(renamed) = rename_with_link(&exe, NAME) {
            exe = renamed;
        }
    }
    let folder = exe.parent().filter(|f| f.file_name().is_some_and(|n| n == OLD_NAME) && !is_link(f)).map(Path::to_owned);
    if let (Some(folder), Some(file)) = (folder, exe.file_name().map(ToOwned::to_owned)) {
        if let Ok(renamed) = rename_with_link(&folder, NAME) {
            exe = renamed.join(file);
        }
    }
    let desktop = exe.with_file_name(DESKTOP);
    if fs::read_to_string(&desktop).is_ok_and(|text| OLD_DESKTOP_TEXTS.contains(&text.as_str())) {
        let _ = fs::write(&desktop, DESKTOP_TEXT);
    }
    exe
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("companion-linux-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Une installation comme celles des versions jusqu'à la 1.1.5.
    fn old_install(base: &Path, folder: &str, program: &str) -> PathBuf {
        let folder = base.join(folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(program), "programme").unwrap();
        fs::write(folder.join(DESKTOP), OLD_DESKTOP_TEXTS[1]).unwrap();
        folder.join(program)
    }

    #[test]
    fn the_shipped_desktop_file_uses_the_technical_name() {
        assert!(DESKTOP_TEXT.contains("\nName=Tchiniss Companion\n"));
        assert!(DESKTOP_TEXT.contains("\nExec=tchiniss-companion\n") && DESKTOP_TEXT.contains("\nStartupWMClass=tchiniss-companion\n"));
        assert!(!OLD_DESKTOP_TEXTS.contains(&DESKTOP_TEXT));
    }

    #[test]
    fn an_old_install_moves_to_the_new_names_and_old_paths_still_work() {
        let base = Folder::new("ancienne");
        let exe = old_install(&base.0, OLD_NAME, OLD_NAME);
        let new = tidy(&exe);
        assert_eq!(new, base.0.join("tchiniss-companion/tchiniss-companion"));
        assert_eq!(fs::read_to_string(&new).unwrap(), "programme");
        assert_eq!(fs::read_to_string(&exe).unwrap(), "programme", "l'ancien chemin ne mène plus au programme");
        assert!(is_link(&base.0.join(OLD_NAME)) && is_link(&new.with_file_name(OLD_NAME)));
        assert_eq!(fs::read_to_string(new.with_file_name(DESKTOP)).unwrap(), DESKTOP_TEXT);
        // Une seconde fois, depuis l'ancien chemin ou le nouveau, ne change plus rien.
        assert_eq!(tidy(&new), new);
        assert!(is_link(&base.0.join(OLD_NAME)));
    }

    #[test]
    fn what_was_renamed_by_hand_is_kept() {
        // Dossier déjà renommé, programme pas encore.
        let base = Folder::new("main");
        let exe = old_install(&base.0, "mes-apps", OLD_NAME);
        assert_eq!(tidy(&exe), base.0.join("mes-apps/tchiniss-companion"), "un dossier choisi par la personne garde son nom");
        // Programme renommé autrement, et fichier .desktop modifié.
        let exe = old_install(&base.0, "autre", "tchiniss");
        fs::write(exe.with_file_name(DESKTOP), "[Desktop Entry]\nExec=/opt/tchiniss\n").unwrap();
        assert_eq!(tidy(&exe), exe);
        assert_eq!(fs::read_to_string(exe.with_file_name(DESKTOP)).unwrap(), "[Desktop Entry]\nExec=/opt/tchiniss\n");
        // Le nouveau nom est déjà pris, par exemple par un lien posé à la main : rien n'est écrasé.
        let exe = old_install(&base.0, "pris", OLD_NAME);
        std::os::unix::fs::symlink(OLD_NAME, exe.with_file_name(NAME)).unwrap();
        assert_eq!(tidy(&exe), exe);
        assert_eq!(fs::read_to_string(&exe).unwrap(), "programme");
    }

    #[test]
    fn a_program_without_its_desktop_file_is_left_alone() {
        let base = Folder::new("code");
        let exe = base.0.join(OLD_NAME).join(OLD_NAME);
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "programme").unwrap();
        assert!(!packaged(&exe));
        assert_eq!(tidy(&exe), exe);
        assert!(!is_link(&exe));
    }
}
