//! The spoken language Whisper is told to transcribe.

/// Language codes accepted by Whisper's `transcribe(language=...)`, in the
/// order of `whisper.tokenizer.LANGUAGES`.
pub const WHISPER_LANGUAGE_CODES: [&str; 100] = [
    "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it",
    "id", "hi", "fi", "vi", "he", "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur",
    "hr", "bg", "lt", "la", "mi", "ml", "cy", "sk", "te", "fa", "lv", "bn", "sr", "az", "sl", "kn",
    "et", "mk", "br", "eu", "is", "hy", "ne", "mn", "bs", "kk", "sq", "sw", "gl", "mr", "pa", "si",
    "km", "sn", "yo", "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am", "yi", "lo", "uz", "fo",
    "ht", "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln",
    "ha", "ba", "jw", "su", "yue",
];

const DETECT: &str = "auto";

/// Whisper does not translate: a fixed language makes it decode every
/// segment as that language, so a wrong choice yields a garbled transcript.
/// Detection listens to the first 30 seconds and applies the result to the
/// whole file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranscriptionLanguage(Option<&'static str>);

impl TranscriptionLanguage {
    pub const DETECT: Self = Self(None);
    pub const SPANISH: Self = Self(Some("es"));

    /// Every fixed language, in Whisper's order.
    pub fn spoken() -> impl Iterator<Item = Self> {
        WHISPER_LANGUAGE_CODES
            .into_iter()
            .map(|code| Self(Some(code)))
    }

    /// Parses `auto` or a Whisper language code, ignoring case.
    pub fn from_identifier(value: &str) -> Option<Self> {
        if value.eq_ignore_ascii_case(DETECT) {
            return Some(Self::DETECT);
        }
        WHISPER_LANGUAGE_CODES
            .into_iter()
            .find(|code| code.eq_ignore_ascii_case(value))
            .map(|code| Self(Some(code)))
    }

    /// `auto` or the Whisper language code.
    pub const fn identifier(self) -> &'static str {
        match self.0 {
            Some(code) => code,
            None => DETECT,
        }
    }

    /// The Whisper language code, or `None` for automatic detection.
    pub const fn code(self) -> Option<&'static str> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_round_trip_and_ignore_case() {
        assert_eq!(
            TranscriptionLanguage::from_identifier("AUTO"),
            Some(TranscriptionLanguage::DETECT)
        );
        assert_eq!(
            TranscriptionLanguage::from_identifier("Es"),
            Some(TranscriptionLanguage::SPANISH)
        );
        for language in TranscriptionLanguage::spoken() {
            assert_eq!(
                TranscriptionLanguage::from_identifier(language.identifier()),
                Some(language)
            );
        }
    }

    #[test]
    fn unsupported_languages_are_rejected() {
        for value in ["", "xx", "english", "es-ES"] {
            assert_eq!(TranscriptionLanguage::from_identifier(value), None);
        }
    }
}
