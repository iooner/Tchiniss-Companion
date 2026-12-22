//! Traduction d'un message, seulement quand la personne clique sur « Traduire ».
//! La langue du message est reconnue sur l'ordinateur ; seul le texte à traduire part chez MyMemory.

use std::time::Duration;

/// Le service appelé, nommé tel quel dans l'avertissement et dans le README.
pub const SERVICE: &str = "MyMemory (mymemory.translated.net)";
const ADDRESS: &str = "https://api.mymemory.translated.net/get";

/// Code à deux lettres de la langue du message, si elle est reconnue sans doute possible.
pub fn language_of(text: &str) -> Option<&'static str> {
    // Trop court, un message ne dit pas sa langue : « ok », « 73 » ou un prénom.
    if text.split_whitespace().count() < 3 || text.chars().filter(|c| c.is_alphabetic()).count() < 12 {
        return None;
    }
    // Limitée aux langues qu'on croise sur le réseau, la reconnaissance se trompe bien moins sur les phrases courtes.
    // Le seuil « sûr » de la bibliothèque écarterait trop de phrases ordinaires : un lien proposé à tort ne coûte qu'un clic.
    let info = whatlang::Detector::with_allowlist(LIKELY.to_vec()).detect(text).filter(|i| i.confidence() >= 0.25)?;
    code(info.lang().code())
}

/// Langues reconnues : celles d'Europe et les plus parlées ailleurs.
const LIKELY: [whatlang::Lang; 36] = {
    use whatlang::Lang::*;
    [Eng, Fra, Nld, Deu, Spa, Ita, Por, Pol, Ces, Slk, Dan, Swe, Nob, Fin, Hun, Ron, Hrv, Slv, Cat, Tur, Ell, Rus, Ukr, Bul, Ara, Heb, Cmn, Jpn, Kor, Hin, Vie, Ind, Lit, Lav, Est, Epo]
};

/// Codes ISO 639-3 de la détection, en codes à deux lettres compris par le service.
fn code(three: &str) -> Option<&'static str> {
    const CODES: [(&str, &str); 70] = [
        ("epo", "eo"),
        ("eng", "en"),
        ("rus", "ru"),
        ("cmn", "zh-CN"),
        ("spa", "es"),
        ("por", "pt"),
        ("ita", "it"),
        ("ben", "bn"),
        ("fra", "fr"),
        ("deu", "de"),
        ("ukr", "uk"),
        ("kat", "ka"),
        ("ara", "ar"),
        ("hin", "hi"),
        ("jpn", "ja"),
        ("heb", "he"),
        ("yid", "yi"),
        ("pol", "pl"),
        ("amh", "am"),
        ("jav", "jv"),
        ("kor", "ko"),
        ("nob", "no"),
        ("dan", "da"),
        ("swe", "sv"),
        ("fin", "fi"),
        ("tur", "tr"),
        ("nld", "nl"),
        ("hun", "hu"),
        ("ces", "cs"),
        ("ell", "el"),
        ("bul", "bg"),
        ("bel", "be"),
        ("mar", "mr"),
        ("kan", "kn"),
        ("ron", "ro"),
        ("slv", "sl"),
        ("hrv", "hr"),
        ("srp", "sr"),
        ("mkd", "mk"),
        ("lit", "lt"),
        ("lav", "lv"),
        ("est", "et"),
        ("tam", "ta"),
        ("vie", "vi"),
        ("urd", "ur"),
        ("tha", "th"),
        ("guj", "gu"),
        ("uzb", "uz"),
        ("pan", "pa"),
        ("aze", "az"),
        ("ind", "id"),
        ("tel", "te"),
        ("pes", "fa"),
        ("mal", "ml"),
        ("ori", "or"),
        ("mya", "my"),
        ("nep", "ne"),
        ("sin", "si"),
        ("khm", "km"),
        ("tuk", "tk"),
        ("aka", "ak"),
        ("zul", "zu"),
        ("sna", "sn"),
        ("afr", "af"),
        ("lat", "la"),
        ("slk", "sk"),
        ("cat", "ca"),
        ("tgl", "tl"),
        ("hye", "hy"),
        ("cym", "cy"),
    ];
    CODES.iter().find(|(t, _)| *t == three).map(|(_, two)| *two)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// Pas de réponse : pas d'internet, ou le service ne répond pas.
    Unreachable,
    /// La limite du jour est atteinte.
    Quota,
    /// Le service a répondu, mais sans traduction.
    Refused,
}

/// Demande la traduction. À appeler hors du fil de l'interface : la réponse peut prendre quelques secondes.
pub fn fetch(text: &str, from: &str, to: &str, email: Option<&str>) -> Result<String, Problem> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).user_agent(crate::USER_AGENT).build().into();
    let mut request = agent.get(ADDRESS).query("q", text).query("langpair", format!("{from}|{to}"));
    if let Some(email) = email {
        request = request.query("de", email);
    }
    let mut answer = request.call().map_err(|e| if matches!(e, ureq::Error::StatusCode(429)) { Problem::Quota } else { Problem::Unreachable })?;
    let body = answer.body_mut().with_config().limit(200_000).read_to_vec().map_err(|_| Problem::Unreachable)?;
    read(&body)
}

/// Lit la réponse du service.
fn read(body: &[u8]) -> Result<String, Problem> {
    let answer: serde_json::Value = serde_json::from_slice(body).map_err(|_| Problem::Refused)?;
    let text = answer["responseData"]["translatedText"].as_str().unwrap_or_default().trim();
    let status = answer["responseStatus"].as_u64().or_else(|| answer["responseStatus"].as_str()?.parse().ok()).unwrap_or(0);
    // Limite atteinte : le service l'écrit à la place de la traduction.
    if status == 429 || answer["quotaFinished"] == true || text.starts_with("MYMEMORY WARNING") {
        return Err(Problem::Quota);
    }
    if status != 200 || text.is_empty() {
        return Err(Problem::Refused);
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_is_found_on_the_computer() {
        assert_eq!(language_of("Hallo zusammen, ist jemand heute Abend auf dem Berg unterwegs?"), Some("de"));
        assert_eq!(language_of("¿Alguien me escucha desde la montaña esta noche?"), Some("es"));
        assert_eq!(language_of("Bonjour à tous, premier essai ici avec mon antenne."), Some("fr"));
        assert_eq!(language_of("Hi guys, do you like talking just for the sake of talking?"), Some("en"), "phrase ordinaire, jugée peu sûre par la bibliothèque");
        assert_eq!(language_of("I feel like I'm talking to myself here, do you copy?"), Some("en"), "prise pour de l'afrikaans sans la liste");
        assert_eq!(language_of("Kom je vanavond naar de vergadering?"), Some("nl"));
        // Des messages courts en français ne sont jamais pris pour une autre langue.
        for french in ["Tu as installé l'antenne ?", "Bien reçu merci", "Ping test 1 2 3 depuis le balcon", "Je passe ce soir si tu veux", "Quelqu'un capte depuis Cointe ?"] {
            assert!(language_of(french).is_none_or(|l| l == "fr"), "{french}");
        }
        assert_eq!(language_of("ok 73"), None, "trop court pour savoir");
        assert_eq!(code("cmn"), Some("zh-CN"));
    }

    #[test]
    fn the_answer_is_read() {
        assert_eq!(read(br#"{"responseData":{"translatedText":"Hello everyone","match":1},"responseStatus":200}"#), Ok("Hello everyone".into()));
        let quota = br#"{"responseData":{"translatedText":"MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS FOR TODAY."},"responseStatus":429}"#;
        assert_eq!(read(quota), Err(Problem::Quota));
        assert_eq!(read(br#"{"responseData":{"translatedText":"x"},"responseStatus":"403"}"#), Err(Problem::Refused));
        assert_eq!(read(b"<html>"), Err(Problem::Refused));
    }
}
