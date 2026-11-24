use std::collections::HashMap;
use std::sync::OnceLock;

static ENGLISH_CATALOG: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
static SPANISH_CATALOG: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Spanish,
}

impl Language {
    pub fn from_system() -> Self {
        ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|locale| locale.split(':').any(is_spanish_locale))
            .map_or(Self::English, |_| Self::Spanish)
    }
}

pub fn text(language: Language, key: &'static str) -> &'static str {
    catalog(language)
        .get(key)
        .copied()
        .or_else(|| english_catalog().get(key).copied())
        .unwrap_or(key)
}

/// The display name of a Whisper language code, falling back to the code.
pub fn language_name(language: Language, code: &'static str) -> &'static str {
    let key = format!("language-name-{code}");
    [catalog(language), english_catalog()]
        .into_iter()
        .find_map(|catalog| catalog.get(key.as_str()).copied())
        .unwrap_or(code)
}

fn catalog(language: Language) -> &'static HashMap<&'static str, &'static str> {
    match language {
        Language::English => english_catalog(),
        Language::Spanish => spanish_catalog(),
    }
}

fn english_catalog() -> &'static HashMap<&'static str, &'static str> {
    ENGLISH_CATALOG.get_or_init(|| parse_catalog(include_str!("../assets/i18n/en-US.ftl")))
}

fn spanish_catalog() -> &'static HashMap<&'static str, &'static str> {
    SPANISH_CATALOG.get_or_init(|| parse_catalog(include_str!("../assets/i18n/es-ES.ftl")))
}

fn parse_catalog(source: &'static str) -> HashMap<&'static str, &'static str> {
    source
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }

            let (key, value) = line.split_once('=')?;
            Some((key.trim(), value.trim()))
        })
        .collect()
}

fn is_spanish_locale(locale: &str) -> bool {
    locale
        .split(['.', '@', '_', '-'])
        .next()
        .is_some_and(|language| language.eq_ignore_ascii_case("es"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::TranscriptionLanguage;

    #[test]
    fn every_transcription_language_has_a_name_in_each_catalog() {
        for language in TranscriptionLanguage::spoken() {
            let key = format!("language-name-{}", language.identifier());
            for catalog in [english_catalog(), spanish_catalog()] {
                assert!(catalog.contains_key(key.as_str()), "missing {key}");
            }
        }
        assert_eq!(language_name(Language::Spanish, "cs"), "Checo");
        assert_eq!(language_name(Language::English, "cs"), "Czech");
    }
}
