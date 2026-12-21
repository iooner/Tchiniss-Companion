//! Menu macOS : le nom de l'application, la fenêtre « About » et « Quitter », qui demande d'abord confirmation. Aussi la pastille de l'icône du Dock.

use crate::ui::about::{Piece, CREDIT};
use crate::APP_NAME;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{class, define_class, msg_send, sel, ClassType};
use objc2_foundation::{NSRange, NSString};
use std::path::Path;
use std::sync::OnceLock;

/// Pour réveiller l'application quand « Quitter » est choisi dans le menu.
static WAKE: OnceLock<eframe::egui::Context> = OnceLock::new();

define_class!(
    // SAFETY : NSObject n'impose rien à ses sous-classes, et celle-ci n'a pas de Drop.
    #[unsafe(super(NSObject))]
    #[name = "TchinissAbout"]
    struct About;

    impl About {
        #[unsafe(method(show:))]
        fn show(&self, _sender: Option<&AnyObject>) {
            present();
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            crate::ui::quit::MENU_QUIT.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(ctx) = WAKE.get() {
                ctx.request_repaint();
            }
        }
    }
);

fn app() -> Retained<AnyObject> {
    // SAFETY : l'application partagée existe toujours ; appelé depuis le fil principal.
    unsafe { msg_send![class!(NSApplication), sharedApplication] }
}

/// Nombre affiché sur l'icône du Dock, comme le fait Mail. Rien à zéro.
pub fn badge(count: u32) {
    let label = (count > 0).then(|| NSString::from_str(&if count > 999 { "999+".to_owned() } else { count.to_string() }));
    // SAFETY : sélecteurs publics de NSApplication et NSDockTile ; une étiquette nulle enlève la pastille. Fil principal.
    unsafe {
        let tile: Retained<AnyObject> = msg_send![&*app(), dockTile];
        let _: () = msg_send![&*tile, setBadgeLabel: label.as_deref()];
    }
}

/// À appeler avant la création de la fenêtre : le menu reprend ce nom pour About, Hide et Quit.
pub fn name_process() {
    // SAFETY : sélecteurs publics de NSProcessInfo.
    unsafe {
        let info: Retained<AnyObject> = msg_send![class!(NSProcessInfo), processInfo];
        let _: () = msg_send![&*info, setProcessName: &*NSString::from_str(APP_NAME)];
    }
}

fn menu() -> Option<Retained<AnyObject>> {
    // SAFETY : sélecteurs publics de NSMenu ; chaque étape peut être nulle et est vérifiée.
    unsafe {
        let bar: Option<Retained<AnyObject>> = msg_send![&*app(), mainMenu];
        let first: Option<Retained<AnyObject>> = msg_send![&*bar?, itemAtIndex: 0isize];
        msg_send![&*first?, submenu]
    }
}

/// Fait ouvrir notre fenêtre par la première ligne du menu, et passer « Quitter » par notre question.
pub fn install(ctx: &eframe::egui::Context) {
    let _ = WAKE.set(ctx.clone());
    let Some(menu) = menu() else { return };
    // SAFETY : le menu ne retient pas sa cible ; on la garde donc en vie jusqu'à la fin du programme.
    unsafe {
        let target: Retained<About> = msg_send![About::class(), new];
        let target = Retained::into_raw(target);
        let item: Option<Retained<AnyObject>> = msg_send![&*menu, itemAtIndex: 0isize];
        if let Some(item) = item {
            let _: () = msg_send![&*item, setTarget: target];
            let _: () = msg_send![&*item, setAction: sel!(show:)];
        }
        // La ligne qui termine l'application, où qu'elle soit dans le menu.
        let count: isize = msg_send![&*menu, numberOfItems];
        for index in 0..count {
            let item: Option<Retained<AnyObject>> = msg_send![&*menu, itemAtIndex: index];
            let Some(item) = item else { continue };
            let action: Option<Sel> = msg_send![&*item, action];
            if action == Some(sel!(terminate:)) {
                let _: () = msg_send![&*item, setTarget: target];
                let _: () = msg_send![&*item, setAction: sel!(quit:)];
            }
        }
    }
}

/// Texte de la signature, et emplacement des liens compté comme macOS, en unités UTF-16.
fn credit() -> (String, Vec<(NSRange, &'static str)>) {
    let (mut text, mut links) = (String::new(), vec![]);
    for piece in &CREDIT {
        if !text.is_empty() {
            // Deux lignes équilibrées : la fenêtre est trop étroite pour une seule, et couperait un nom.
            text.push(if matches!(piece, Piece::Text("by")) { '\n' } else { ' ' });
        }
        let start = text.encode_utf16().count();
        match piece {
            Piece::Text(part) => text.push_str(part),
            Piece::Heart => text.push('❤'),
            Piece::Flag => text.push_str("🇧🇪"),
            Piece::Link(part, address) => {
                text.push_str(part);
                links.push((NSRange::new(start, text.encode_utf16().count() - start), *address));
            }
        }
        if matches!(piece, Piece::Heart) {
            // Demande la version en couleur du cœur.
            text.push('\u{fe0f}');
        }
    }
    (text, links)
}

fn present() {
    let (text, links) = credit();
    let all = NSRange::new(0, text.encode_utf16().count());
    let key = NSString::from_str;
    // SAFETY : classes et sélecteurs publics d'AppKit, avec les types documentés, sur le fil principal.
    unsafe {
        let empty: Retained<AnyObject> = msg_send![class!(NSMutableAttributedString), new];
        let plain: Retained<AnyObject> = msg_send![&*empty, mutableString];
        let _: () = msg_send![&*plain, setString: &*key(&text)];
        let credits = empty;

        let font: Retained<AnyObject> = msg_send![class!(NSFont), systemFontOfSize: 12.0f64];
        let color: Retained<AnyObject> = msg_send![class!(NSColor), labelColor];
        let style: Retained<AnyObject> = msg_send![class!(NSMutableParagraphStyle), new];
        let _: () = msg_send![&*style, setAlignment: 1isize]; // centré
        for (name, value) in [("NSFont", &font), ("NSColor", &color), ("NSParagraphStyle", &style)] {
            let _: () = msg_send![&*credits, addAttribute: &*key(name), value: &**value, range: all];
        }
        for (range, address) in links {
            let url: Option<Retained<AnyObject>> = msg_send![class!(NSURL), URLWithString: &*key(address)];
            if let Some(url) = url {
                let blue: Retained<AnyObject> = msg_send![class!(NSColor), linkColor];
                let line: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithInteger: 1isize];
                for (name, value) in [("NSLink", &url), ("NSColor", &blue), ("NSUnderline", &line)] {
                    let _: () = msg_send![&*credits, addAttribute: &*key(name), value: &**value, range: range];
                }
            }
        }

        let options: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), new];
        for (name, value) in [("ApplicationName", APP_NAME), ("ApplicationVersion", env!("CARGO_PKG_VERSION")), ("Version", "")] {
            let _: () = msg_send![&*options, setObject: &*key(value), forKey: &*key(name)];
        }
        let _: () = msg_send![&*options, setObject: &*credits, forKey: &*key("Credits")];
        // Sans cela, macOS montre l'icône du dossier qui contient le programme.
        let icon: Option<Retained<AnyObject>> = msg_send![&*app(), applicationIconImage];
        if let Some(icon) = icon {
            let _: () = msg_send![&*options, setObject: &*icon, forKey: &*key("ApplicationIcon")];
        }
        let _: () = msg_send![&*app(), orderFrontStandardAboutPanelWithOptions: &*options];
    }
}

/// Contrôle : choisit « About » dans le menu, comme un clic.
pub fn choose() {
    if let Some(menu) = menu() {
        // SAFETY : la ligne 0 existe, c'est celle que `install` a réglée.
        unsafe { msg_send![&*menu, performActionForItemAtIndex: 0isize] }
    }
}

/// Contrôle : écrit les lignes du menu, et une image de la fenêtre « About » telle qu'elle est dessinée.
pub fn inspect(file: &Path) -> Option<()> {
    let menu = menu()?;
    // SAFETY : sélecteurs publics ; les objets qui peuvent être nuls sont vérifiés.
    unsafe {
        let count: isize = msg_send![&*menu, numberOfItems];
        for i in 0..count {
            let item: Retained<AnyObject> = msg_send![&*menu, itemAtIndex: i];
            let title: Retained<NSString> = msg_send![&*item, title];
            println!("menu : {title}");
        }
        let running: Retained<AnyObject> = msg_send![class!(NSRunningApplication), currentApplication];
        let name: Option<Retained<NSString>> = msg_send![&*running, localizedName];
        println!("application : {}", name?);
        // 0 : jamais demandée, 2 : refusée, 3 : accordée. La lire ne demande rien à la personne.
        let bluetooth: isize = msg_send![class!(CBManager), authorization];
        println!("autorisation Bluetooth : {bluetooth}");

        let windows: Retained<AnyObject> = msg_send![&*app(), windows];
        let count: usize = msg_send![&*windows, count];
        for i in 0..count {
            let window: Retained<AnyObject> = msg_send![&*windows, objectAtIndex: i];
            let panel: bool = msg_send![&*window, isKindOfClass: class!(NSPanel)];
            let visible: bool = msg_send![&*window, isVisible];
            if !panel || !visible {
                continue;
            }
            let number: isize = msg_send![&*window, windowNumber];
            println!("fenêtre : {number}");
            let content: Retained<AnyObject> = msg_send![&*window, contentView];
            print_links(&content);
            let data: Retained<AnyObject> = msg_send![&*content, dataWithPDFInsideRect: bounds(&content)];
            let done: bool = msg_send![&*data, writeToFile: &*NSString::from_str(&file.to_string_lossy()), atomically: true];
            return done.then_some(());
        }
    }
    None
}

/// Contrôle : relève les liens réellement présents dans les textes de la fenêtre.
fn print_links(view: &AnyObject) {
    // SAFETY : sélecteurs publics de NSView, NSTextView et NSAttributedString ; positions dans les bornes du texte.
    unsafe {
        let text: bool = msg_send![view, isKindOfClass: class!(NSTextView)];
        if text {
            let selectable: bool = msg_send![view, isSelectable];
            let storage: Retained<AnyObject> = msg_send![view, textStorage];
            let length: usize = msg_send![&*storage, length];
            let mut last = String::new();
            for at in 0..length {
                let link: Option<Retained<AnyObject>> = msg_send![&*storage, attribute: &*NSString::from_str("NSLink"), atIndex: at, effectiveRange: std::ptr::null_mut::<NSRange>()];
                let address = match link {
                    Some(link) => {
                        let shown: Retained<NSString> = msg_send![&*link, description];
                        shown.to_string()
                    }
                    None => String::new(),
                };
                if address != last && !address.is_empty() {
                    println!("lien : {address} (cliquable : {selectable})");
                }
                last = address;
            }
        }
        let children: Retained<AnyObject> = msg_send![view, subviews];
        let count: usize = msg_send![&*children, count];
        for i in 0..count {
            let child: Retained<AnyObject> = msg_send![&*children, objectAtIndex: i];
            print_links(&child);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Frame([f64; 4]);

// SAFETY : même disposition que CGRect, quatre CGFloat.
unsafe impl objc2::encode::Encode for Frame {
    const ENCODING: objc2::Encoding =
        objc2::Encoding::Struct("CGRect", &[objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]), objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING])]);
}

fn bounds(view: &AnyObject) -> Frame {
    // SAFETY : `bounds` renvoie un CGRect.
    unsafe { msg_send![view, bounds] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_credit_reads_as_asked_and_links_cover_the_names() {
        let (text, links) = credit();
        assert_eq!(text, "Crafted with ❤️ in 🇧🇪\nby iooner @ Liège Hackerspace");
        let units: Vec<u16> = text.encode_utf16().collect();
        let covered: Vec<(String, &str)> = links.iter().map(|(r, a)| (String::from_utf16(&units[r.location..r.location + r.length]).unwrap(), *a)).collect();
        assert_eq!(covered, [("iooner".to_owned(), "https://iooner.io"), ("Liège Hackerspace".to_owned(), "https://lghs.be")]);
    }
}
