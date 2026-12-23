//! Demande à GitHub si une version plus récente est publiée, et la tient prête quand elle peut s'installer seule.

use crate::install::{Place, Why};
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
    /// Empreinte du fichier annoncée par GitHub, sous la forme `sha256:…`.
    pub digest: Option<String>,
}

/// Ce que GitHub répond à qui demande s'il y a du nouveau.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Latest,
    /// Publiée, mais le fichier de ce système n'y est pas encore joint.
    Soon(String),
    /// Publiée depuis plus d'une heure, toujours sans le fichier de ce système : il ne viendra pas tout seul.
    Missing(String),
    Ready(Update),
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    published_at: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

/// Le fichier que `packaging/` prépare pour ce système.
fn file_name() -> String {
    match std::env::consts::OS {
        "macos" => "Tchiniss-Companion-macOS.zip".into(),
        "windows" => "Tchiniss-Companion-Windows.zip".into(),
        // Jusqu'à la 1.1.5 : « Tchiniss-Companion-Linux-… », plus joint ensuite.
        _ => format!("tchiniss-companion-linux-{}.tar.gz", std::env::consts::ARCH),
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
    let release_date = release.published_at;
    match release.assets.into_iter().find(|a| a.name == file && a.browser_download_url.starts_with(FILES)) {
        Some(asset) => Answer::Ready(Update { version, file: asset.browser_download_url, digest: asset.digest }),
        None if late(release_date.as_deref(), chrono::Utc::now()) => Answer::Missing(version),
        None => Answer::Soon(version),
    }
}

/// Les fichiers sont joints en quelques dizaines de minutes. Passé une heure, il en manque un.
fn late(published: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> bool {
    published.and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok()).is_some_and(|at| now.signed_duration_since(at) > chrono::Duration::hours(1))
}

pub fn check(ours: &str) -> Result<Answer, Box<dyn std::error::Error>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).user_agent(crate::USER_AGENT).build().into();
    let answer = agent.get(LATEST).header("Accept", "application/vnd.github+json").call()?.body_mut().with_config().limit(2_000_000).read_to_vec()?;
    Ok(newer(serde_json::from_slice(&answer)?, ours, &file_name()))
}

/// Où en est la mise à jour, pour le bandeau et les réglages.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Asking,
    Latest,
    Soon(String),
    Missing(String),
    Fetching(String),
    /// Elle s'installera quand la personne quittera l'application.
    Ready(String),
    /// À télécharger et à installer soi-même.
    Manual(Update, Why),
    Failed,
}

pub struct Watch {
    ask: mpsc::Sender<()>,
    pub states: mpsc::Receiver<State>,
}

impl Watch {
    /// Vérifie maintenant, sans attendre la prochaine fois.
    pub fn ask(&self) {
        let _ = self.ask.send(());
    }
}

/// Vérifie au lancement, puis deux fois par jour tant que l'application reste ouverte.
pub fn watch(ctx: eframe::egui::Context, ours: String, place: Result<Place, Why>) -> Watch {
    let (tell, states) = mpsc::channel();
    let (ask, asked) = mpsc::channel();
    let _ = std::thread::Builder::new().name("version".into()).spawn(move || {
        let tell = |state| {
            let _ = tell.send(state);
            ctx.request_repaint();
        };
        let (mut wanted, mut failures) = (false, 0);
        loop {
            let (state, good) = look(&ours, &place, failures, &tell);
            failures = if good { 0 } else { failures + 1 };
            let wait = match state {
                State::Soon(_) => SOON,
                // Un fichier oublié peut être joint à la main : on regarde chaque heure.
                State::Missing(_) => Duration::from_secs(3600),
                _ => patience(failures),
            };
            // Sans internet, l'application fonctionne comme d'habitude : on réessaie plus tard, sans rien dire.
            if wanted || state != State::Failed {
                tell(state);
            }
            if let Ok(place) = &place {
                place.sweep();
            }
            wanted = match asked.recv_timeout(wait) {
                Ok(()) => true,
                Err(mpsc::RecvTimeoutError::Timeout) => false,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            };
        }
    });
    Watch { ask, states }
}

/// Les fichiers d'une version publiée arrivent en une dizaine de minutes.
const SOON: Duration = Duration::from_secs(600);

/// Un échec est souvent passager : on réessaie vite, puis de moins en moins souvent.
fn patience(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 => 12 * 3_600,
        1 => 60,
        2 => 300,
        _ => 3_600,
    })
}

/// Pour qui lance l'application depuis un terminal. Sans terminal, rien ne doit échouer pour autant.
fn note(what: &str, why: &dyn std::error::Error) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{what} : {why}");
}

/// Ce qu'il y a à dire, et si tout s'est bien passé.
fn look(ours: &str, place: &Result<Place, Why>, failures: u32, tell: &dyn Fn(State)) -> (State, bool) {
    let update = match check(ours) {
        Ok(Answer::Ready(update)) => update,
        Ok(Answer::Latest) => {
            // Une version retirée de GitHub entre-temps ne doit plus s'installer.
            if let Ok(place) = place {
                place.forget();
            }
            return (State::Latest, true);
        }
        Ok(Answer::Soon(version)) => return (State::Soon(version), true),
        Ok(Answer::Missing(version)) => return (State::Missing(version), true),
        Err(why) => {
            note("recherche d'une mise à jour", &*why);
            return (place.as_ref().ok().and_then(Place::staged).map_or(State::Failed, State::Ready), false);
        }
    };
    let place = match place {
        Ok(place) => place,
        Err(why) => return (State::Manual(update, *why), true),
    };
    if place.refused().as_ref() == Some(&update.version) {
        return (State::Manual(update, Why::Failed), true);
    }
    if place.staged().as_ref() == Some(&update.version) {
        return (State::Ready(update.version), true);
    }
    tell(State::Fetching(update.version.clone()));
    match place.fetch(&update) {
        Ok(()) => (State::Ready(update.version), true),
        Err(why) => {
            note("mise à jour", &*why);
            // Une coupure ne dérange pas la personne : on reprend un peu plus tard, avant de lui proposer de s'en charger.
            let passing = failures < 2 && place.refused().as_ref() != Some(&update.version);
            (if passing { State::Fetching(update.version) } else { State::Manual(update, Why::Failed) }, false)
        }
    }
}

/// Contrôle sans fenêtre : cherche, télécharge et installe pour de vrai, comme si cette application avait le numéro donné.
pub fn check_install(ours: &str) -> Result<String, Box<dyn std::error::Error>> {
    let place = Place::find().map_err(|why| format!("{why:?}"))?;
    let Answer::Ready(update) = check(ours)? else { return Err("rien de plus récent".into()) };
    place.fetch(&update)?;
    place.apply(ours)?.ok_or_else(|| "rien n'a été installé".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, name: &str, address: &str) -> Release {
        let json = format!(
            r#"{{"tag_name":"{tag}","draft":false,"assets":[{{"name":"autre.txt","browser_download_url":"x"}},{{"name":"{name}","size":1,"digest":"sha256:ab","browser_download_url":"{address}{name}"}}]}}"#
        );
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
    fn a_failure_is_retried_soon_then_less_often() {
        let minutes: Vec<u64> = (0..5).map(|n| patience(n).as_secs() / 60).collect();
        assert_eq!(minutes, [720, 1, 5, 60, 60]);
    }

    #[test]
    fn only_our_own_file_for_this_system_is_offered() {
        let soon = Answer::Soon("2.0.0".into());
        assert_eq!(newer(release("v2.0.0", "a.zip", FILES), "1.0.0", "a.zip"), Answer::Ready(Update { version: "2.0.0".into(), file: format!("{FILES}a.zip"), digest: Some("sha256:ab".into()) }));
        assert_eq!(newer(release("v2.0.0", "a.zip", FILES), "1.0.0", "b.zip"), soon);
        assert_eq!(newer(release("v2.0.0", "a.zip", "https://exemple.be/"), "1.0.0", "a.zip"), soon);
    }

    #[test]
    fn a_file_still_missing_after_an_hour_is_said_missing() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-23T12:00:00Z").unwrap().with_timezone(&chrono::Utc);
        assert!(!late(Some("2026-12-23T11:30:00Z"), now));
        assert!(late(Some("2026-12-23T10:00:00Z"), now));
        assert!(!late(None, now));
        assert!(!late(Some("hier"), now));
        let mut old = release("v2.0.0", "a.zip", FILES);
        old.published_at = Some("2020-01-01T00:00:00Z".into());
        assert_eq!(newer(old, "1.0.0", "b.zip"), Answer::Missing("2.0.0".into()));
    }
}
