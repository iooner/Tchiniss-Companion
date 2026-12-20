//! Position de l'ordinateur, demandée au système uniquement quand la personne clique.
//!
//! macOS ne pose sa question d'autorisation qu'à une application complète, avec son dossier `.app`.
//! Ce programme peut être un simple fichier : il prépare donc une petite application auxiliaire,
//! copie de lui-même, qui demande la position, la lui transmet et se ferme.

use std::sync::mpsc::Receiver;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: (f64, f64),
    /// Rayon d'incertitude annoncé par le système, en mètres.
    pub within: f64,
}

pub type Answer = Result<Place, String>;

pub const AVAILABLE: bool = cfg!(target_os = "macos");

pub fn locate(ctx: eframe::egui::Context) -> Receiver<Answer> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new().name("position".into()).spawn(move || {
        let _ = tx.send(ask());
        ctx.request_repaint();
    });
    rx
}

#[cfg(not(target_os = "macos"))]
fn ask() -> Answer {
    Err(t!(
        "La position de l'ordinateur n'est pas disponible sur ce système.",
        "The computer's position is not available on this system.",
        "De positie van de computer is niet beschikbaar op dit systeem."
    )
    .into())
}

#[cfg(target_os = "macos")]
fn ask() -> Answer {
    mac::run_helper("--locate")
        .map_err(|_| {
            t!(
                "La recherche de position n'a pas pu démarrer. Cliquez plutôt sur la carte.",
                "The position search could not start. Click on the map instead.",
                "Het zoeken naar de positie kon niet starten. Klik in plaats daarvan op de kaart."
            )
            .to_owned()
        })
        .and_then(|text| read(&text))
}

/// Réponse de l'application auxiliaire : « lat lon rayon », ou un mot en cas d'échec.
#[cfg(any(target_os = "macos", test))]
fn read(text: &str) -> Answer {
    let numbers: Vec<f64> = text.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    match (numbers[..].as_ref(), text.trim()) {
        ([lat, lon, within], _) if lat.abs() <= 90.0 && lon.abs() <= 180.0 => Ok(Place { at: (*lat, *lon), within: *within }),
        (_, "refus") => Err(t!(
            "macOS n'autorise pas Tchiniss Companion à connaître votre position. Vous pouvez l'autoriser dans Réglages Système, Confidentialité et sécurité, Service de localisation.",
            "macOS does not allow Tchiniss Companion to know your position. You can allow it in System Settings, Privacy & Security, Location Services.",
            "macOS staat Tchiniss Companion niet toe om je positie te kennen. Je kunt dit toestaan in Systeeminstellingen, Privacy en beveiliging, Locatievoorzieningen."
        )
        .into()),
        (_, "coupe") => Err(t!(
            "Le service de localisation de ce Mac est désactivé. Vous pouvez l'activer dans Réglages Système, Confidentialité et sécurité.",
            "Location Services are turned off on this Mac. You can turn them on in System Settings, Privacy & Security.",
            "Locatievoorzieningen staan uit op deze Mac. Je kunt ze inschakelen in Systeeminstellingen, Privacy en beveiliging."
        )
        .into()),
        _ => Err(t!(
            "Votre ordinateur n'a pas trouvé sa position. Cliquez plutôt sur la carte.",
            "Your computer could not find its position. Click on the map instead.",
            "Je computer kon zijn positie niet vinden. Klik in plaats daarvan op de kaart."
        )
        .into()),
    }
}

#[cfg(target_os = "macos")]
pub use mac::{answer_for_parent, run_helper};

#[cfg(target_os = "macos")]
mod mac {
    use crate::lang::Lang;
    use objc2::encode::{Encode, Encoding};
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use std::io::{Error, Result};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// À augmenter si l'auxiliaire change : le refaire oblige macOS à redemander l'autorisation.
    const VERSION: &str = "1";

    #[link(name = "CoreLocation", kind = "framework")]
    extern "C" {}

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Coordinate {
        lat: f64,
        lon: f64,
    }

    // SAFETY : même disposition que CLLocationCoordinate2D.
    unsafe impl Encode for Coordinate {
        const ENCODING: Encoding = Encoding::Struct("CLLocationCoordinate2D", &[f64::ENCODING, f64::ENCODING]);
    }

    /// Le texte que macOS montre avec sa question, dans l'une ou l'autre langue.
    fn plist(lang: Lang) -> String {
        let reason = match lang {
            Lang::French => "Pour placer votre module MeshCore sur la carte.",
            Lang::English => "To place your MeshCore module on the map.",
            Lang::Dutch => "Om je MeshCore-module op de kaart te zetten.",
        };
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>io.iooner.tchiniss-companion.position</string>
<key>CFBundleName</key><string>Tchiniss Companion</string>
<key>CFBundleExecutable</key><string>companion-position</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>{VERSION}</string>
<key>LSUIElement</key><true/>
<key>NSLocationUsageDescription</key><string>{reason}</string>
<key>NSLocationWhenInUseUsageDescription</key><string>{reason}</string>
</dict></plist>
"#
        )
    }

    fn helper(folder: &Path) -> Result<PathBuf> {
        let app = folder.join("Tchiniss Companion.app");
        let info = app.join("Contents/Info.plist");
        // Changer de langue ne le refait pas : l'autorisation déjà donnée reste valable.
        if std::fs::read_to_string(&info).is_ok_and(|text| Lang::ALL.iter().any(|(lang, ..)| text == plist(*lang))) {
            return Ok(app);
        }
        let programs = app.join("Contents/MacOS");
        std::fs::create_dir_all(&programs)?;
        // Le contenu seul : une copie ordinaire garderait la marque « téléchargé », et macOS bloquerait l'auxiliaire.
        let program = programs.join("companion-position");
        std::fs::write(&program, std::fs::read(std::env::current_exe()?)?)?;
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        std::fs::write(&info, plist(crate::lang::get()))?;
        let signed = Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app).output()?;
        if !signed.status.success() {
            // Sans ce fichier, la prochaine demande recommencera la préparation.
            let _ = std::fs::remove_file(&info);
            return Err(Error::other("signature"));
        }
        Ok(app)
    }

    /// Lance l'auxiliaire, attend sa fin et renvoie sa réponse.
    pub fn run_helper(mode: &str) -> Result<String> {
        let folder = crate::store::folder().ok_or_else(|| Error::other("dossier"))?;
        crate::store::prepare(&folder)?;
        let app = helper(&folder)?;
        let file = folder.join(format!("position-{}.txt", std::process::id()));
        let opened = Command::new("/usr/bin/open").arg("-W").arg("-n").arg(&app).arg("--args").arg(mode).arg(&file).output();
        let answer = std::fs::read_to_string(&file);
        // La position ne reste pas dans un fichier.
        let _ = std::fs::remove_file(&file);
        opened?;
        answer
    }

    /// Côté auxiliaire. `request` à faux ne lit que l'état des autorisations, sans rien demander.
    pub fn answer_for_parent(file: &Path, request: bool) {
        let text = autoreleasepool(|_| if request { search() } else { state() });
        let _ = std::fs::write(file, text);
    }

    fn manager() -> Retained<AnyObject> {
        // SAFETY : classe et sélecteurs publics de CoreLocation ; `new` renvoie un objet non nul.
        unsafe { msg_send![class!(CLLocationManager), new] }
    }

    fn enabled() -> bool {
        // SAFETY : méthode de classe sans argument qui renvoie un BOOL.
        unsafe { msg_send![class!(CLLocationManager), locationServicesEnabled] }
    }

    fn permission(manager: &AnyObject) -> i32 {
        // SAFETY : propriété de type CLAuthorizationStatus, un int32.
        unsafe { msg_send![manager, authorizationStatus] }
    }

    fn state() -> String {
        format!("actif={} autorisation={}", enabled(), permission(&manager()))
    }

    fn search() -> String {
        if !enabled() {
            return "coupe".into();
        }
        let manager = manager();
        // SAFETY : sélecteurs publics, appelés depuis le fil principal qui fait tourner la boucle.
        unsafe {
            let _: () = msg_send![&*manager, requestWhenInUseAuthorization];
            let _: () = msg_send![&*manager, startUpdatingLocation];
        }
        let until = Instant::now() + Duration::from_secs(90);
        let mut first: Option<Instant> = None;
        while Instant::now() < until {
            turn(0.2);
            if matches!(permission(&manager), 1 | 2) {
                return "refus".into();
            }
            if let Some((at, within)) = latest(&manager) {
                // On laisse quelques secondes au système pour affiner.
                let since = first.get_or_insert_with(Instant::now);
                if within <= 60.0 || since.elapsed() > Duration::from_secs(5) {
                    return format!("{} {} {}", at.lat, at.lon, within);
                }
            }
        }
        "rien".into()
    }

    fn latest(manager: &AnyObject) -> Option<(Coordinate, f64)> {
        // SAFETY : `location` est nul ou un CLLocation ; les propriétés lues ont ces types.
        unsafe {
            let location: Option<Retained<AnyObject>> = msg_send![manager, location];
            let location = location?;
            let within: f64 = msg_send![&*location, horizontalAccuracy];
            let at: Coordinate = msg_send![&*location, coordinate];
            (within >= 0.0).then_some((at, within))
        }
    }

    fn turn(seconds: f64) {
        autoreleasepool(|_| {
            // SAFETY : fait avancer la boucle du fil courant pendant la durée donnée.
            unsafe {
                let until: Retained<AnyObject> = msg_send![class!(NSDate), dateWithTimeIntervalSinceNow: seconds];
                let run: Retained<AnyObject> = msg_send![class!(NSRunLoop), currentRunLoop];
                let _: () = msg_send![&*run, runUntilDate: &*until];
            }
        });
        // Une boucle sans rien à attendre rend la main aussitôt.
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_answers_are_understood() {
        assert_eq!(read("50.63 5.57 35\n"), Ok(Place { at: (50.63, 5.57), within: 35.0 }));
        assert!(read("refus").unwrap_err().contains("Réglages"));
        for text in ["", "rien", "95 5 10", "50.6 5.5"] {
            assert!(read(text).is_err(), "{text}");
        }
    }
}
