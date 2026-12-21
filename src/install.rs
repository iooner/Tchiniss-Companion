//! Installe une nouvelle version à la place de celle qui tourne.
//!
//! Elle est téléchargée, contrôlée et essayée à l'avance, dans le dossier de l'application. Le remplacement se fait
//! quand la personne quitte, ou au lancement suivant si l'ordinateur s'est éteint avant. En cas d'échec, l'ancienne reste.

use crate::update::{rank, Update};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, io};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// Ce qu'il y a à prendre dans l'archive préparée par `packaging/`.
#[cfg(target_os = "macos")]
const CONTENT: &str = "Tchiniss Companion.app";
#[cfg(windows)]
const CONTENT: &str = "Tchiniss Companion.exe";
#[cfg(not(any(target_os = "macos", windows)))]
const CONTENT: &str = "tchiniss-companion/tchiniss-companion";

/// Pourquoi la nouvelle version ne peut pas s'installer seule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// macOS fait tourner une copie temporaire tant que l'application n'a pas quitté le dossier de téléchargement.
    Moved,
    /// Ce dossier appartient au système ou à quelqu'un d'autre.
    Protected,
    /// Programme construit depuis le code, ou démonstration : on n'y touche pas.
    Homemade,
    Failed,
}

/// Où se trouve l'application, et où préparer la suivante.
#[derive(Clone, Debug)]
pub struct Place {
    target: PathBuf,
    folder: PathBuf,
}

impl Place {
    pub fn find() -> Result<Self, Why> {
        let exe = std::env::current_exe().map_err(|_| Why::Homemade)?;
        let target = application(&exe)?;
        let folder = crate::store::folder().ok_or(Why::Protected)?;
        // Essayer est la seule réponse sûre : les droits affichés ne disent pas tout.
        let trial = target.with_file_name(format!(".tchiniss-{}", std::process::id()));
        fs::create_dir(&trial).and_then(|_| fs::remove_dir(&trial)).map_err(|_| Why::Protected)?;
        Ok(Self { target, folder })
    }

    fn stage(&self) -> PathBuf {
        self.folder.join("mise-a-jour")
    }

    fn refusal(&self) -> PathBuf {
        self.folder.join("mise-a-jour-refusee.txt")
    }

    /// Version prête à être installée.
    pub fn staged(&self) -> Option<String> {
        let version = fs::read_to_string(self.stage().join("version")).ok()?;
        self.stage().join(CONTENT).exists().then_some(version)
    }

    /// Version qui n'a pas pu s'installer ici. On n'insiste pas.
    pub fn refused(&self) -> Option<String> {
        fs::read_to_string(self.refusal()).ok()
    }

    /// La version préparée n'est plus proposée : elle ne s'installera pas.
    pub fn forget(&self) {
        let _ = fs::remove_dir_all(self.stage());
    }

    fn refuse(&self, version: &str) {
        self.forget();
        let _ = fs::write(self.refusal(), version);
    }

    /// Télécharge la version, la contrôle et la tient prête.
    pub fn fetch(&self, update: &Update) -> Outcome<()> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(900)))
            .user_agent(crate::USER_AGENT)
            .build()
            .into();
        let archive = agent.get(&update.file).call()?.body_mut().with_config().limit(200_000_000).read_to_vec()?;
        let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &archive);
        let digest: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        if update.digest.as_deref() != Some(&format!("sha256:{digest}")) {
            return Err("le fichier reçu n'est pas celui que GitHub annonce".into());
        }
        self.prepare(&update.version, &archive)
    }

    fn prepare(&self, version: &str, archive: &[u8]) -> Outcome<()> {
        crate::store::prepare(&self.folder)?;
        let part = self.folder.join("mise-a-jour.part");
        remove(&part)?;
        fs::create_dir(&part)?;
        let ready = unpack(archive, &part).and_then(|_| try_out(&part.join(CONTENT), version));
        if let Err(why) = ready {
            let _ = fs::remove_dir_all(&part);
            // Le fichier est le bon, mais il ne convient pas à cet ordinateur : le reprendre n'y changerait rien.
            self.refuse(version);
            return Err(why);
        }
        fs::write(part.join("version"), version)?;
        remove(&self.stage())?;
        Ok(fs::rename(part, self.stage())?)
    }

    /// Met en place la version préparée, si elle est plus récente que `ours`. Renvoie son numéro.
    pub fn apply(&self, ours: &str) -> Outcome<Option<String>> {
        let Some(version) = self.staged() else { return Ok(None) };
        if rank(&version) <= rank(ours) {
            self.forget();
            return Ok(None);
        }
        if let Err(why) = replace(&self.stage().join(CONTENT), &self.target) {
            self.refuse(&version);
            return Err(why.into());
        }
        self.forget();
        Ok(Some(version))
    }

    /// Ouvre l'application qui se trouve maintenant à cette place.
    pub fn relaunch(&self) -> io::Result<()> {
        if cfg!(target_os = "macos") {
            // Par le système, pour que les autorisations soient demandées au nom de l'application.
            Command::new("/usr/bin/open").arg("-n").arg(&self.target).spawn()?;
        } else {
            Command::new(&self.target).spawn()?;
        }
        Ok(())
    }

    /// Windows garde l'ancien programme tant qu'il tourne : on l'enlève ensuite.
    pub fn sweep(&self) {
        let _ = remove(&beside(&self.target, "ancien"));
        let _ = remove(&beside(&self.target, "nouveau"));
    }
}

/// Ce qui sera remplacé : le dossier `.app` sur macOS, le programme ailleurs.
fn application(exe: &Path) -> Result<PathBuf, Why> {
    if std::env::var_os(crate::ORIGIN).is_some() {
        return Err(Why::Homemade);
    }
    // Sous Linux, le programme publié porte le même nom que celui de `cargo build`, mais il a son fichier `.desktop`.
    // Sorti de son dossier et renommé à la main, il est publié lui aussi : seul `cargo build` donne ce nom sans le fichier.
    #[cfg(not(any(target_os = "macos", windows)))]
    return if crate::linux::packaged(exe) || exe.file_name().is_some_and(|name| name != crate::linux::NAME) { Ok(exe.to_owned()) } else { Err(Why::Homemade) };
    // Ailleurs, `cargo build` donne un autre nom que celui des fichiers publiés.
    #[allow(unreachable_code)]
    if exe.file_stem().is_some_and(|name| name == env!("CARGO_PKG_NAME")) {
        return Err(Why::Homemade);
    }
    if !cfg!(target_os = "macos") {
        return Ok(exe.to_owned());
    }
    if exe.components().any(|part| part.as_os_str() == "AppTranslocation") {
        return Err(Why::Moved);
    }
    exe.ancestors().nth(3).filter(|app| app.extension().is_some_and(|e| e == "app")).map(Path::to_owned).ok_or(Why::Homemade)
}

fn beside(target: &Path, what: &str) -> PathBuf {
    target.with_file_name(format!(".{}.{what}", target.file_name().unwrap_or_default().to_string_lossy()))
}

fn remove(path: &Path) -> io::Result<()> {
    let removed = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    removed.or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

fn run(command: &mut Command) -> Outcome<()> {
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&output.stderr).trim().into())
}

/// Copie d'abord à côté, sur le même disque : le remplacement lui-même n'est plus que deux changements de nom.
fn replace(fresh: &Path, target: &Path) -> io::Result<()> {
    let (new, old) = (beside(target, "nouveau"), beside(target, "ancien"));
    remove(&new)?;
    remove(&old)?;
    let swapped = copy(fresh, &new).and_then(|_| fs::rename(target, &old)).and_then(|_| {
        fs::rename(&new, target).inspect_err(|_| {
            let _ = fs::rename(&old, target);
        })
    });
    let _ = remove(if swapped.is_ok() { &old } else { &new });
    swapped
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        // Garde les droits et la signature du dossier `.app`.
        return run(Command::new("/usr/bin/ditto").arg(from).arg(to)).map_err(|e| io::Error::other(e.to_string()));
    }
    fs::copy(from, to).map(|_| ())
}

#[cfg(target_os = "macos")]
fn unpack(archive: &[u8], folder: &Path) -> Outcome<()> {
    let file = folder.join("archive");
    fs::write(&file, archive)?;
    run(Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(&file).arg(folder))?;
    fs::remove_file(file)?;
    run(Command::new("/usr/bin/codesign").args(["--verify", "--strict"]).arg(folder.join(CONTENT)))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn unpack(archive: &[u8], folder: &Path) -> Outcome<()> {
    let file = folder.join("archive");
    fs::write(&file, archive)?;
    run(Command::new("tar").arg("-xzf").arg(&file).arg("-C").arg(folder).arg(CONTENT))?;
    Ok(fs::remove_file(file)?)
}

#[cfg(windows)]
fn unpack(archive: &[u8], folder: &Path) -> Outcome<()> {
    unzip(archive, CONTENT, &folder.join(CONTENT))
}

/// Prend un seul fichier dans une archive ZIP.
#[cfg(any(windows, test))]
fn unzip(archive: &[u8], name: &str, to: &Path) -> Outcome<()> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(archive))?;
    io::copy(&mut archive.by_name(name)?, &mut fs::File::create(to)?)?;
    Ok(())
}

/// La nouvelle version démarre-t-elle sur cet ordinateur ? On lui demande de vérifier les mises à jour, sans fenêtre.
fn try_out(content: &Path, version: &str) -> Outcome<()> {
    let program = if cfg!(target_os = "macos") { content.join("Contents/MacOS").join(crate::APP_NAME) } else { content.to_owned() };
    let mut trial = Command::new(program).args(["--check-update", version]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        match trial.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(format!("la nouvelle version ne démarre pas ici ({status})").into()),
            None if Instant::now() > limit => {
                let _ = trial.kill();
                let _ = trial.wait();
                return Err("la nouvelle version ne répond pas".into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};

    /// Dossier d'essai, supprimé à la fin.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("tchiniss-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Rôle du programme en marche dans l'essai suivant : il dure jusqu'à ce qu'on ferme son entrée.
    #[test]
    #[ignore = "lancé par l'essai suivant"]
    fn lasts_until_told() {
        let _ = io::stdin().read_to_end(&mut vec![]);
    }

    /// Le cas délicat, surtout sur Windows : le programme remplacé est en train de tourner.
    #[test]
    fn a_running_program_is_replaced() {
        let folder = Folder::new("remplacement");
        let (target, fresh) = (folder.0.join("Mon app.exe"), folder.0.join("fraiche"));
        fs::copy(std::env::current_exe().unwrap(), &target).unwrap();
        fs::write(&fresh, "nouvelle version").unwrap();
        let mut running = Command::new(&target).args(["--ignored", "--exact", "install::tests::lasts_until_told"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut said = BufReader::new(running.stdout.take().unwrap());
        let mut line = String::new();
        while !line.contains("running 1 test") {
            line.clear();
            assert!(said.read_line(&mut line).unwrap() > 0, "le programme n'a pas démarré");
        }
        replace(&fresh, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"nouvelle version");
        assert!(running.try_wait().unwrap().is_none(), "le programme remplacé doit continuer");
        drop(running.stdin.take());
        let _ = said.read_to_end(&mut vec![]);
        assert!(running.wait().unwrap().success());
        Place { target, folder: folder.0.clone() }.sweep();
        assert_eq!(folder.names(), ["Mon app.exe", "fraiche"]);
    }

    #[test]
    fn a_failure_leaves_the_old_version_and_is_remembered() {
        let folder = Folder::new("echec");
        let target = folder.0.join("app");
        fs::write(&target, "ancienne").unwrap();
        assert!(replace(&folder.0.join("absente"), &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"ancienne");
        assert_eq!(folder.names(), ["app"]);

        // La place à remplacer a disparu : rien ne s'installe, et cette version n'est plus tentée.
        let place = Place { target: folder.0.join("ailleurs/app"), folder: folder.0.join("donnees") };
        stage(&place, "2.0.0");
        assert!(place.apply("1.0.0").is_err());
        assert_eq!((place.staged(), place.refused().as_deref()), (None, Some("2.0.0")));
    }

    fn stage(place: &Place, version: &str) {
        let content = place.stage().join(CONTENT);
        fs::create_dir_all(content.parent().unwrap()).unwrap();
        fs::write(content, version).unwrap();
        fs::write(place.stage().join("version"), version).unwrap();
    }

    #[test]
    fn only_a_higher_version_takes_the_place() {
        let folder = Folder::new("numeros");
        let place = Place { target: folder.0.join("app"), folder: folder.0.join("donnees") };
        fs::write(&place.target, "1.5.0").unwrap();
        assert_eq!(place.apply("1.5.0").unwrap(), None);
        for (staged, installed) in [("1.4.0", None), ("1.5.0", None), ("1.5.1", Some("1.5.1"))] {
            stage(&place, staged);
            assert_eq!(place.staged().as_deref(), Some(staged));
            assert_eq!(place.apply("1.5.0").unwrap().as_deref(), installed);
            assert_eq!(place.staged(), None);
            assert_eq!(fs::read_to_string(&place.target).unwrap(), installed.unwrap_or("1.5.0"));
        }
    }

    #[test]
    fn a_program_built_from_the_code_is_never_replaced() {
        assert_eq!(application(Path::new("/code/target/release/tchiniss-companion")), Err(Why::Homemade));
        if cfg!(target_os = "macos") {
            let exe = "Tchiniss Companion.app/Contents/MacOS/Tchiniss Companion";
            assert_eq!(application(&Path::new("/Applications").join(exe)), Ok("/Applications/Tchiniss Companion.app".into()));
            assert_eq!(application(&Path::new("/private/var/folders/x/AppTranslocation/y/d").join(exe)), Err(Why::Moved));
        } else if cfg!(windows) {
            assert_eq!(application(Path::new("C:/Apps/Tchiniss Companion.exe")), Ok("C:/Apps/Tchiniss Companion.exe".into()));
        }
    }

    /// Sous Linux, c'est le fichier `.desktop` posé à côté qui distingue le programme publié.
    #[cfg(not(any(target_os = "macos", windows)))]
    #[test]
    fn the_published_linux_program_is_known_by_its_desktop_file() {
        let folder = Folder::new("linux");
        let exe = folder.0.join("tchiniss-companion/tchiniss-companion");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "programme").unwrap();
        assert_eq!(application(&exe), Err(Why::Homemade));
        fs::write(exe.with_file_name(crate::linux::DESKTOP), "[Desktop Entry]\n").unwrap();
        assert_eq!(application(&exe), Ok(exe.clone()));
        // Rangé ailleurs par la personne, sous un autre nom : il se met toujours à jour.
        let moved = folder.0.join("Tchiniss Companion");
        assert_eq!(application(&moved), Ok(moved.clone()));
    }

    #[test]
    fn the_windows_archive_gives_its_program() {
        let folder = Folder::new("zip");
        let mut archive = zip::ZipWriter::new(io::Cursor::new(vec![]));
        for (name, text) in [("Inter-OFL.txt", "licence"), ("Tchiniss Companion.exe", "programme")] {
            archive.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
            archive.write_all(text.repeat(500).as_bytes()).unwrap();
        }
        let archive = archive.finish().unwrap().into_inner();
        let to = folder.0.join("sortie");
        unzip(&archive, "Tchiniss Companion.exe", &to).unwrap();
        assert_eq!(fs::read_to_string(&to).unwrap(), "programme".repeat(500));
        assert!(unzip(&archive, "absent", &to).is_err() && unzip(b"abime", "absent", &to).is_err());
    }

    /// L'archive de ce système, rangée comme le fait `packaging/`, avec un programme qui démarre ou non.
    #[cfg(unix)]
    fn archive(folder: &Path, code: u8) -> Vec<u8> {
        use std::os::unix::fs::PermissionsExt;
        let source = folder.join(format!("source-{code}"));
        let program = source.join(if cfg!(target_os = "macos") { "Tchiniss Companion.app/Contents/MacOS/Tchiniss Companion" } else { CONTENT });
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, format!("#!/bin/sh\nexit {code}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let packed = folder.join(format!("archive-{code}"));
        if cfg!(target_os = "macos") {
            let app = source.join(CONTENT);
            fs::write(app.join("Contents/Info.plist"), include_str!("../Info.plist")).unwrap();
            run(Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app)).unwrap();
            run(Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(&app).arg(&packed)).unwrap();
        } else {
            let top = CONTENT.split('/').next().unwrap();
            run(Command::new("tar").arg("-czf").arg(&packed).arg("-C").arg(&source).arg(top)).unwrap();
        }
        fs::read(packed).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn a_downloaded_version_is_tried_then_put_in_place() {
        let folder = Folder::new("archive");
        let place = Place { target: folder.0.join("Mon app"), folder: folder.0.join("donnees") };
        fs::write(&place.target, "ancienne").unwrap();
        assert!(place.prepare("2.0.0", &archive(&folder.0, 1)).is_err(), "une version qui ne démarre pas");
        assert_eq!((place.staged(), place.refused().as_deref()), (None, Some("2.0.0")));
        assert!(place.prepare("2.0.1", b"abime").is_err());
        assert_eq!(fs::read(&place.target).unwrap(), b"ancienne");

        place.prepare("2.0.2", &archive(&folder.0, 0)).unwrap();
        assert_eq!(place.staged().as_deref(), Some("2.0.2"));
        assert_eq!(place.apply("1.0.0").unwrap().as_deref(), Some("2.0.2"));
        try_out(&place.target, "2.0.2").unwrap();
        assert!(!folder.names().iter().any(|name| name.starts_with('.')), "{:?}", folder.names());
    }
}
