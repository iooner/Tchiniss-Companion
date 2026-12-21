#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod lang;

mod backup;
mod ble;
mod card;
mod geoloc;
mod install;
#[cfg(all(unix, any(not(target_os = "macos"), test)))]
mod linux;
#[cfg(target_os = "macos")]
#[cfg_attr(test, allow(dead_code))]
mod mac_about;
mod map;
mod protocol;
mod session;
mod sim;
mod store;
mod theme;
mod trace;
mod ui;
mod update;

use eframe::egui;
use std::path::PathBuf;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_NAME: &str = "Tchiniss Companion";
/// Identifiant de la fenêtre pour le système. Sous Linux, il correspond au fichier `.desktop`.
#[cfg(any(target_os = "macos", windows))]
const APP_ID: &str = APP_NAME;
#[cfg(not(any(target_os = "macos", windows)))]
const APP_ID: &str = linux::NAME;
/// Un nom générique pour les serveurs : rien sur la personne ni sur son module n'est transmis.
pub const USER_AGENT: &str = concat!("meshcore-desktop-companion/", env!("CARGO_PKG_VERSION"));

#[derive(Default, Clone)]
pub struct Options {
    /// Enregistre une image de la fenêtre dans ce fichier, puis quitte.
    pub screenshot: Option<PathBuf>,
    /// Ouvre directement le module simulé.
    pub demo: bool,
    /// Cherche les modules quelques secondes, sans fenêtre ni connexion, et écrit le résultat.
    pub probe: bool,
    /// Se connecte au premier module visible et le lit sans rien y changer.
    pub check: bool,
    /// Écran à montrer au démarrage, pour les vérifications.
    pub view: Option<String>,
    pub theme: Option<egui::Theme>,
    pub size: Option<egui::Vec2>,
    /// Langue imposée, sans toucher au réglage de la personne.
    pub lang: Option<lang::Lang>,
    /// Ouvre la fenêtre « About » depuis le menu, l'enregistre dans ce fichier PDF, puis quitte.
    pub check_about: Option<PathBuf>,
    /// Avec `--demo`, se met à jour depuis le numéro donné puis quitte. Sans elle, le fait sans fenêtre.
    pub check_install: Option<String>,
}

impl Options {
    /// Démonstration ou contrôle : ni lire ni écrire les conversations, ni toucher au Bluetooth.
    pub fn private(&self) -> bool {
        self.demo || self.screenshot.is_some() || self.check_about.is_some()
    }
}

fn options() -> Options {
    let mut options = Options::default();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_default().to_string_lossy().into_owned();
        match arg.to_string_lossy().as_ref() {
            "--screenshot" => options.screenshot = args.next().map(PathBuf::from),
            "--check-about" => options.check_about = args.next().map(PathBuf::from),
            "--check-install" => options.check_install = Some(value()),
            "--demo" => options.demo = true,
            "--probe" => options.probe = true,
            "--check" => options.check = true,
            "--view" => options.view = Some(value()),
            "--dark" => options.theme = Some(egui::Theme::Dark),
            "--light" => options.theme = Some(egui::Theme::Light),
            "--lang" => options.lang = Some(lang::Lang::from_code(&value())),
            "--size" => {
                options.size = value().split_once('x').and_then(|(w, h)| Some(egui::vec2(w.parse().ok()?, h.parse().ok()?)));
            }
            _ => {}
        }
    }
    options
}

fn main() -> eframe::Result {
    // Rôle d'auxiliaire : donner la position de l'ordinateur à l'application, puis se fermer.
    #[cfg(target_os = "macos")]
    {
        let mut args = std::env::args_os().skip(1);
        match args.next().as_deref().and_then(|a| a.to_str()) {
            Some(mode @ ("--locate" | "--locate-state")) => {
                if let Some(file) = args.next() {
                    geoloc::answer_for_parent(file.as_ref(), mode == "--locate");
                }
                return Ok(());
            }
            // Contrôle de l'auxiliaire, sans demander ni lire la position.
            Some("--check-locate") => {
                println!("{:?}", geoloc::run_helper("--locate-state"));
                return Ok(());
            }
            _ => {}
        }
    }
    // Contrôle : ce que GitHub propose à qui aurait la version donnée, sans rien télécharger.
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--check-update") {
        println!("{:?}", update::check(&args.next().unwrap_or_else(|| env!("CARGO_PKG_VERSION").into())));
        return Ok(());
    }
    let options = options();
    if let Some(ours) = options.check_install.as_ref().filter(|_| !options.demo) {
        println!("{:?}", update::check_install(ours));
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if options.screenshot.is_none() {
        own_permissions();
    }

    if options.probe {
        return probe();
    }
    if options.check {
        match ble::check() {
            Ok(report) => println!("{report}"),
            Err(why) => println!("échec : {why}"),
        }
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    mac_about::name_process();
    if !options.private() {
        // Sous Linux, une installation à l'ancien nom, avec espace, se range d'abord sous le nom technique.
        #[cfg(not(any(target_os = "macos", windows)))]
        if let Ok(exe) = std::env::current_exe() {
            linux::tidy(&exe);
        }
        store::adopt_old_folder();
        // L'ordinateur s'est éteint avant que l'application ne soit quittée : la version prête s'installe maintenant.
        if let Ok(place) = install::Place::find() {
            if matches!(place.apply(VERSION), Ok(Some(_))) && place.relaunch().is_ok() {
                return Ok(());
            }
        }
    }

    let quiet = options.screenshot.is_some() || options.check_about.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_app_id(APP_ID)
        .with_icon(icon())
        .with_inner_size(options.size.unwrap_or(egui::vec2(980.0, 680.0)))
        .with_min_inner_size([720.0, 500.0]);
    if quiet {
        viewport = viewport.with_active(false);
        // Windows dessine aussi une fenêtre cachée. Les autres systèmes s'arrêtent dès qu'elle est couverte.
        viewport = viewport.with_window_level(if cfg!(windows) { egui::WindowLevel::AlwaysOnBottom } else { egui::WindowLevel::AlwaysOnTop });
    }
    #[allow(unused_mut)]
    let mut native = eframe::NativeOptions { viewport, centered: !quiet, ..Default::default() };
    #[cfg(target_os = "macos")]
    if quiet {
        native.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            // Un contrôle ne prend pas la main et ne passe pas par le Dock.
            builder.with_activate_ignoring_other_apps(false).with_activation_policy(ActivationPolicy::Accessory);
        }));
    }
    eframe::run_native(APP_NAME, native, Box::new(move |cc| Ok(Box::new(ui::App::new(&cc.egui_ctx, options)))))
}

fn probe() -> eframe::Result {
    use session::{Command, Event, Phase};
    let (events, rx) = std::sync::mpsc::channel();
    let events = std::sync::Mutex::new(events);
    let tx = ble::spawn(std::sync::Arc::new(move |e| {
        if let Ok(events) = events.lock() {
            let _ = events.send(e);
        }
    }));
    let _ = tx.send(Command::Scan);
    let mut found = std::collections::BTreeMap::new();
    for event in rx {
        match event {
            Event::Found { id, name, rssi } => {
                found.insert(id, (name, rssi));
            }
            Event::Closed(why) => {
                println!("échec : {}", why.unwrap_or_default());
                break;
            }
            Event::Phase(Phase::Idle) => {
                println!("recherche terminée, {} module(s) : {:?}", found.len(), found.values());
                break;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Icône : le module et ses ondes.
fn icon() -> egui::IconData {
    const N: usize = 256;
    let mut rgba = vec![0u8; N * N * 4];
    for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % N) as f32 - 127.5, (i / N) as f32 - 127.5);
        let d = x.hypot(y);
        let corner = (x.abs() - 70.0).max(0.0).hypot((y.abs() - 70.0).max(0.0));
        let inside = (51.0 - corner).clamp(0.0, 1.0);
        let ring = |r: f32| (7.0 - (d - r).abs()).clamp(0.0, 1.0);
        let mark = (22.0 - d).clamp(0.0, 1.0).max(ring(48.0) * 0.8).max(ring(80.0) * 0.45);
        for (c, (back, front)) in [(13.0, 255.0), (107.0, 255.0), (78.0, 255.0)].into_iter().enumerate() {
            px[c] = (back + (front - back) * mark) as u8;
        }
        px[3] = (255.0 * inside) as u8;
    }
    egui::IconData { rgba, width: N as u32, height: N as u32 }
}

/// Le programme lancé au départ, quand l'application s'est relancée depuis son dossier `.app`.
const ORIGIN: &str = "TCHINISS_ORIGIN";

/// Fichier à surveiller pour savoir si une version plus récente est prête.
pub fn origin() -> Option<PathBuf> {
    std::env::var_os(ORIGIN).map(PathBuf::from).filter(|path| path.is_file()).or_else(|| std::env::current_exe().ok())
}

/// Prépare « Tchiniss Companion.app » à côté du programme. Le Dock, le moniteur d'activité et les demandes
/// d'autorisation affichent le nom du fichier lancé : seul un vrai dossier d'application leur donne le bon.
#[cfg(target_os = "macos")]
fn bundle(exe: &std::path::Path) -> std::io::Result<PathBuf> {
    use std::fs;
    let app = exe.with_file_name(format!("{APP_NAME}.app"));
    let inside = format!("Contents/MacOS/{APP_NAME}");
    let built = |path: &std::path::Path| fs::metadata(path)?.modified();
    if built(&app.join(&inside)).is_ok_and(|copy| built(exe).is_ok_and(|original| copy > original)) {
        return Ok(app.join(inside));
    }
    // Préparée à part puis mise en place d'un coup : on ne lance jamais une application incomplète.
    let part = exe.with_file_name(format!("{APP_NAME}-{}.part", std::process::id()));
    let prepare = || {
        fs::create_dir_all(part.join("Contents/MacOS"))?;
        fs::create_dir_all(part.join("Contents/Resources"))?;
        fs::copy(exe, part.join(&inside))?;
        fs::write(part.join("Contents/Info.plist"), include_str!("../Info.plist"))?;
        fs::write(part.join("Contents/Resources/AppIcon.icns"), include_bytes!("../assets/AppIcon.icns"))?;
        let texts =
            [("en", include_str!("../assets/en.lproj/InfoPlist.strings")), ("fr", include_str!("../assets/fr.lproj/InfoPlist.strings")), ("nl", include_str!("../assets/nl.lproj/InfoPlist.strings"))];
        for (language, texts) in texts {
            let folder = part.join(format!("Contents/Resources/{language}.lproj"));
            fs::create_dir_all(&folder)?;
            fs::write(folder.join("InfoPlist.strings"), texts)?;
        }
        let signed = std::process::Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&part).output()?;
        if !signed.status.success() {
            return Err(std::io::Error::other("signature"));
        }
        if app.exists() {
            fs::remove_dir_all(&app)?;
        }
        fs::rename(&part, &app)
    };
    let ready = prepare();
    if ready.is_err() {
        let _ = fs::remove_dir_all(&part);
    }
    ready.map(|_| app.join(inside))
}

/// Sur macOS, l'autorisation Bluetooth est demandée au nom du programme « responsable ».
/// Lancée depuis un autre programme qui n'a pas prévu le Bluetooth, l'application serait fermée
/// d'office par le système. On se relance donc une fois, depuis le dossier `.app`, en étant responsable de soi :
/// la demande d'autorisation s'affiche alors normalement, au nom de cette application.
#[cfg(target_os = "macos")]
fn own_permissions() {
    use std::ffi::{c_char, c_int, c_short, c_void, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    const SETEXEC: c_short = 0x0040;
    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

    extern "C" {
        static environ: *const *mut c_char;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        fn posix_spawnattr_init(attr: *mut *mut c_void) -> c_int;
        fn posix_spawnattr_setflags(attr: *mut *mut c_void, flags: c_short) -> c_int;
        fn posix_spawn(pid: *mut c_int, path: *const c_char, actions: *const c_void, attr: *const *mut c_void, argv: *const *mut c_char, envp: *const *mut c_char) -> c_int;
    }

    let Ok(exe) = std::env::current_exe() else { return };
    let bundled = exe.to_string_lossy().contains(".app/Contents/MacOS/");
    if bundled || std::env::var_os(ORIGIN).is_some() {
        return;
    }
    std::env::set_var(ORIGIN, &exe);
    let program = bundle(&exe).unwrap_or(exe);
    let Ok(path) = CString::new(program.as_os_str().as_bytes()) else { return };
    let args: Vec<CString> = std::env::args_os().filter_map(|a| CString::new(a.as_bytes()).ok()).collect();
    let mut argv: Vec<*mut c_char> = args.iter().map(|a| a.as_ptr() as *mut c_char).collect();
    argv.push(null_mut());

    // SAFETY : tous les pointeurs vivent jusqu'à l'appel ; en cas d'échec on continue simplement ici.
    unsafe {
        let disclaim = dlsym(RTLD_DEFAULT, c"responsibility_spawnattrs_setdisclaim".as_ptr());
        if disclaim.is_null() {
            return;
        }
        let disclaim: extern "C" fn(*mut *mut c_void, c_int) -> c_int = std::mem::transmute(disclaim);
        let mut attr: *mut c_void = null_mut();
        if posix_spawnattr_init(&mut attr) == 0 && posix_spawnattr_setflags(&mut attr, SETEXEC) == 0 && disclaim(&mut attr, 1) == 0 {
            posix_spawn(null_mut(), path.as_ptr(), null(), &attr, argv.as_ptr(), environ);
        }
    }
}
