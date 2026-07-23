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
    let catalog = match language {
        Language::English => english_catalog(),
        Language::Spanish => spanish_catalog(),
    };

    catalog
        .get(key)
        .copied()
        .or_else(|| english_catalog().get(key).copied())
        .unwrap_or(key)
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
