//! Demande à GitHub si une version plus récente est publiée. Rien n'est installé : on propose le fichier à télécharger.

use serde::Deserialize;
use std::sync::mpsc;
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/iooner/Tchiniss-Companion/releases/latest";
/// Un fichier venu d'ailleurs n'est jamais proposé.
const FILES: &str = "https://github.com/iooner/Tchiniss-Companion/releases/download/";

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    /// Adresse directe du fichier pour ce système.
    pub file: String,
}

/// Ce que GitHub répond à qui demande s'il y a du nouveau.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Latest,
    /// Publiée, mais le fichier de ce système n'y est pas encore joint.
    Soon(String),
    Ready(Update),
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// Le fichier que `packaging/` prépare pour ce système.
fn file_name() -> String {
    match std::env::consts::OS {
        "macos" => "Tchiniss-Companion-macOS.zip".into(),
        "windows" => "Tchiniss-Companion-Windows.zip".into(),
        _ => format!("Tchiniss-Companion-Linux-{}.tar.gz", std::env::consts::ARCH),
    }
}

/// `v1`, `v1.2` et `1.2.3-test` conviennent. Une version d'essai passe avant la version finale du même numéro.
pub fn rank(version: &str) -> Option<([u32; 3], bool)> {
    let version = version.trim_start_matches(['v', 'V']);
    let (numbers, trial) = version.split_once('-').map_or((version, false), |(numbers, _)| (numbers, true));
    let mut rank = [0; 3];
    for (i, part) in numbers.split('.').enumerate() {
        *rank.get_mut(i)? = part.parse().ok()?;
    }
    Some((rank, !trial))
}

/// Les fichiers arrivent quelques minutes après la publication.
fn newer(release: Release, ours: &str, file: &str) -> Answer {
    // Une étiquette qui n'est pas un numéro ne compte pas.
    if rank(&release.tag_name).is_none_or(|theirs| Some(theirs) <= rank(ours)) {
        return Answer::Latest;
    }
    let version = release.tag_name.trim_start_matches(['v', 'V']).to_owned();
    match release.assets.into_iter().find(|a| a.name == file && a.browser_download_url.starts_with(FILES)) {
        Some(asset) => Answer::Ready(Update { version, file: asset.browser_download_url }),
        None => Answer::Soon(version),
    }
}

pub fn check(ours: &str) -> Result<Answer, Box<dyn std::error::Error>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).user_agent(crate::USER_AGENT).build().into();
    let answer = agent.get(LATEST).header("Accept", "application/vnd.github+json").call()?.body_mut().with_config().limit(2_000_000).read_to_vec()?;
    Ok(newer(serde_json::from_slice(&answer)?, ours, &file_name()))
}

/// Vérifie au lancement, puis deux fois par jour tant que l'application reste ouverte.
pub fn watch(ctx: eframe::egui::Context) -> mpsc::Receiver<Update> {
    let (found, waiting) = mpsc::channel();
    let _ = std::thread::Builder::new().name("version".into()).spawn(move || loop {
        // Sans internet, l'application fonctionne comme d'habitude : on réessaie plus tard, sans rien dire.
        let hours = match check(env!("CARGO_PKG_VERSION")) {
            Ok(Answer::Ready(update)) => {
                if found.send(update).is_err() {
                    return;
                }
                ctx.request_repaint();
                12
            }
            Ok(Answer::Latest) => 12,
            Ok(Answer::Soon(_)) | Err(_) => 1,
        };
        std::thread::sleep(Duration::from_secs(hours * 3_600));
    });
    waiting
}

/// Une seule vérification, demandée par la personne. Rien en retour si GitHub n'a pas répondu.
pub fn ask(ctx: eframe::egui::Context) -> mpsc::Receiver<Option<Answer>> {
    let (answer, waiting) = mpsc::channel();
    let _ = std::thread::Builder::new().name("version-demandée".into()).spawn(move || {
        let _ = answer.send(check(env!("CARGO_PKG_VERSION")).ok());
        ctx.request_repaint();
    });
    waiting
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, name: &str, address: &str) -> Release {
        let json =
            format!(r#"{{"tag_name":"{tag}","draft":false,"assets":[{{"name":"autre.txt","browser_download_url":"x"}},{{"name":"{name}","size":1,"browser_download_url":"{address}{name}"}}]}}"#);
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn only_a_higher_version_is_announced() {
        let found = |tag: &str, ours: &str| match newer(release(tag, "a.zip", FILES), ours, "a.zip") {
            Answer::Ready(update) => Some(update.version),
            Answer::Latest => None,
            soon => panic!("{soon:?}"),
        };
        for (tag, ours) in [("v1.0.1", "1.0.0"), ("v1.10.0", "1.9.3"), ("v2", "1.9.9"), ("v1.0.0", "1.0.0-test"), ("1.1", "1.0.0")] {
            assert_eq!(found(tag, ours).as_deref(), Some(tag.trim_start_matches('v')), "{tag} après {ours}");
        }
        for (tag, ours) in [("v1.0.0", "1.0.0"), ("v1.0", "1.0.0"), ("v0.9.9", "1.0.0"), ("v1.0.0-test", "1.0.0"), ("essai", "1.0.0"), ("v1.2.3.4", "1.0.0"), ("", "1.0.0")] {
            assert_eq!(found(tag, ours), None, "{tag} après {ours}");
        }
    }

    #[test]
    fn only_our_own_file_for_this_system_is_offered() {
        let soon = Answer::Soon("2.0.0".into());
        assert_eq!(newer(release("v2.0.0", "a.zip", FILES), "1.0.0", "a.zip"), Answer::Ready(Update { version: "2.0.0".into(), file: format!("{FILES}a.zip") }));
        assert_eq!(newer(release("v2.0.0", "a.zip", FILES), "1.0.0", "b.zip"), soon);
        assert_eq!(newer(release("v2.0.0", "a.zip", "https://exemple.be/"), "1.0.0", "a.zip"), soon);
    }
}
