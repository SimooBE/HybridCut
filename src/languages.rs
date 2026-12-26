//! Languages of audio and subtitle tracks, with the codes that video files store.

/// (name, three-letter code, two-letter code or "")
const LANGUAGES: &[(&str, &str, &str)] = &[
    ("Abkhazian", "abk", "ab"), ("Afar", "aar", "aa"), ("Afrikaans", "afr", "af"), ("Akan", "aka", "ak"),
    ("Albanian", "sqi", "sq"), ("American Sign Language", "ase", ""), ("Amharic", "amh", "am"),
    ("Ancient Greek", "grc", ""), ("Arabic", "ara", "ar"), ("Arabic (Algerian)", "arq", ""),
    ("Arabic (Egyptian)", "arz", ""), ("Arabic (Gulf)", "afb", ""), ("Arabic (Iraqi)", "acm", ""),
    ("Arabic (Levantine)", "apc", ""), ("Arabic (Moroccan)", "ary", ""), ("Arabic (Tunisian)", "aeb", ""),
    ("Aragonese", "arg", "an"), ("Armenian", "hye", "hy"), ("Assamese", "asm", "as"), ("Asturian", "ast", ""),
    ("Avaric", "ava", "av"), ("Avestan", "ave", "ae"), ("Aymara", "aym", "ay"), ("Azerbaijani", "aze", "az"),
    ("Bambara", "bam", "bm"), ("Bashkir", "bak", "ba"), ("Basque", "eus", "eu"), ("Belarusian", "bel", "be"),
    ("Bengali", "ben", "bn"), ("Bhojpuri", "bho", ""), ("Bislama", "bis", "bi"), ("Bosnian", "bos", "bs"),
    ("Breton", "bre", "br"), ("Bulgarian", "bul", "bg"), ("Burmese", "mya", "my"), ("Cantonese", "yue", ""),
    ("Catalan", "cat", "ca"), ("Cebuano", "ceb", ""), ("Chamorro", "cha", "ch"), ("Chechen", "che", "ce"),
    ("Cherokee", "chr", ""), ("Chichewa", "nya", "ny"), ("Chinese", "zho", "zh"), ("Church Slavic", "chu", "cu"),
    ("Chuvash", "chv", "cv"), ("Cornish", "cor", "kw"), ("Corsican", "cos", "co"), ("Cree", "cre", "cr"),
    ("Croatian", "hrv", "hr"), ("Czech", "ces", "cs"), ("Danish", "dan", "da"), ("Divehi", "div", "dv"),
    ("Dutch", "nld", "nl"), ("Dzongkha", "dzo", "dz"), ("English", "eng", "en"), ("Esperanto", "epo", "eo"),
    ("Estonian", "est", "et"), ("Ewe", "ewe", "ee"), ("Faroese", "fao", "fo"), ("Fijian", "fij", "fj"),
    ("Filipino", "fil", ""), ("Finnish", "fin", "fi"), ("French", "fra", "fr"), ("Frisian", "fry", "fy"),
    ("Fulah", "ful", "ff"), ("Galician", "glg", "gl"), ("Ganda", "lug", "lg"), ("Georgian", "kat", "ka"),
    ("German", "deu", "de"), ("Greek", "ell", "el"), ("Greenlandic", "kal", "kl"), ("Guarani", "grn", "gn"),
    ("Gujarati", "guj", "gu"), ("Haitian Creole", "hat", "ht"), ("Hausa", "hau", "ha"), ("Hawaiian", "haw", ""),
    ("Hebrew", "heb", "he"), ("Herero", "her", "hz"), ("Hindi", "hin", "hi"), ("Hiri Motu", "hmo", "ho"),
    ("Hmong", "hmn", ""), ("Hungarian", "hun", "hu"), ("Icelandic", "isl", "is"), ("Ido", "ido", "io"),
    ("Igbo", "ibo", "ig"), ("Ilocano", "ilo", ""), ("Indonesian", "ind", "id"), ("Interlingua", "ina", "ia"),
    ("Interlingue", "ile", "ie"), ("Inuktitut", "iku", "iu"), ("Inupiaq", "ipk", "ik"), ("Irish", "gle", "ga"),
    ("Italian", "ita", "it"), ("Japanese", "jpn", "ja"), ("Javanese", "jav", "jv"), ("Kabyle", "kab", ""),
    ("Kannada", "kan", "kn"), ("Kanuri", "kau", "kr"), ("Kashmiri", "kas", "ks"), ("Kazakh", "kaz", "kk"),
    ("Khmer", "khm", "km"), ("Kikuyu", "kik", "ki"), ("Kinyarwanda", "kin", "rw"), ("Klingon", "tlh", ""),
    ("Komi", "kom", "kv"), ("Kongo", "kon", "kg"), ("Konkani", "kok", ""), ("Korean", "kor", "ko"),
    ("Kuanyama", "kua", "kj"), ("Kurdish", "kur", "ku"), ("Kurdish (Sorani)", "ckb", ""), ("Kyrgyz", "kir", "ky"),
    ("Lao", "lao", "lo"), ("Latin", "lat", "la"), ("Latvian", "lav", "lv"), ("Limburgish", "lim", "li"),
    ("Lingala", "lin", "ln"), ("Lithuanian", "lit", "lt"), ("Low German", "nds", ""), ("Luba-Katanga", "lub", "lu"),
    ("Luxembourgish", "ltz", "lb"), ("Macedonian", "mkd", "mk"), ("Maithili", "mai", ""), ("Malagasy", "mlg", "mg"),
    ("Malay", "msa", "ms"), ("Malayalam", "mal", "ml"), ("Maltese", "mlt", "mt"), ("Mandarin", "cmn", ""),
    ("Manx", "glv", "gv"), ("Maori", "mri", "mi"), ("Marathi", "mar", "mr"), ("Marshallese", "mah", "mh"),
    ("Mongolian", "mon", "mn"), ("Multiple languages", "mul", ""), ("Nauru", "nau", "na"), ("Navajo", "nav", "nv"),
    ("Ndebele (North)", "nde", "nd"), ("Ndebele (South)", "nbl", "nr"), ("Ndonga", "ndo", "ng"),
    ("Neapolitan", "nap", ""), ("Nepali", "nep", "ne"), ("No speech", "zxx", ""), ("Norwegian", "nor", "no"),
    ("Norwegian Bokmål", "nob", "nb"), ("Norwegian Nynorsk", "nno", "nn"), ("Occitan", "oci", "oc"),
    ("Odia", "ori", "or"), ("Ojibwa", "oji", "oj"), ("Old English", "ang", ""), ("Oromo", "orm", "om"),
    ("Ossetian", "oss", "os"), ("Pali", "pli", "pi"), ("Papiamento", "pap", ""), ("Pashto", "pus", "ps"),
    ("Persian", "fas", "fa"), ("Polish", "pol", "pl"), ("Portuguese", "por", "pt"), ("Punjabi", "pan", "pa"),
    ("Quechua", "que", "qu"), ("Romanian", "ron", "ro"), ("Romansh", "roh", "rm"), ("Rundi", "run", "rn"),
    ("Russian", "rus", "ru"), ("Sami (Northern)", "sme", "se"), ("Samoan", "smo", "sm"), ("Sango", "sag", "sg"),
    ("Sanskrit", "san", "sa"), ("Sardinian", "srd", "sc"), ("Scots", "sco", ""), ("Scottish Gaelic", "gla", "gd"),
    ("Serbian", "srp", "sr"), ("Shona", "sna", "sn"), ("Sichuan Yi", "iii", "ii"), ("Sicilian", "scn", ""),
    ("Sindhi", "snd", "sd"), ("Sinhala", "sin", "si"), ("Slovak", "slk", "sk"), ("Slovenian", "slv", "sl"),
    ("Somali", "som", "so"), ("Sotho", "sot", "st"), ("Spanish", "spa", "es"), ("Sundanese", "sun", "su"),
    ("Swahili", "swa", "sw"), ("Swati", "ssw", "ss"), ("Swedish", "swe", "sv"), ("Swiss German", "gsw", ""),
    ("Syriac", "syr", ""), ("Tagalog", "tgl", "tl"), ("Tahitian", "tah", "ty"), ("Tajik", "tgk", "tg"),
    ("Tamazight", "zgh", ""), ("Tamil", "tam", "ta"), ("Tatar", "tat", "tt"), ("Telugu", "tel", "te"),
    ("Thai", "tha", "th"), ("Tibetan", "bod", "bo"), ("Tigrinya", "tir", "ti"), ("Tok Pisin", "tpi", ""),
    ("Tonga", "ton", "to"), ("Tsonga", "tso", "ts"), ("Tswana", "tsn", "tn"), ("Turkish", "tur", "tr"),
    ("Turkmen", "tuk", "tk"), ("Twi", "twi", "tw"), ("Ukrainian", "ukr", "uk"), ("Urdu", "urd", "ur"),
    ("Uyghur", "uig", "ug"), ("Uzbek", "uzb", "uz"), ("Venda", "ven", "ve"), ("Vietnamese", "vie", "vi"),
    ("Volapük", "vol", "vo"), ("Walloon", "wln", "wa"), ("Welsh", "cym", "cy"), ("Wolof", "wol", "wo"),
    ("Xhosa", "xho", "xh"), ("Yiddish", "yid", "yi"), ("Yoruba", "yor", "yo"), ("Zhuang", "zha", "za"),
    ("Zulu", "zul", "zu"),
];

/// Shown first in the list.
const COMMON: &[&str] = &[
    "eng", "fra", "spa", "deu", "ita", "por", "rus", "ara", "hin", "jpn", "kor", "zho", "tur", "pol", "nld",
];

/// Other names and older codes for languages in the list.
const ALSO: &[(&str, &str)] = &[
    ("alb", "sqi"), ("arm", "hye"), ("baq", "eus"), ("bur", "mya"), ("chi", "zho"), ("cze", "ces"), ("dut", "nld"),
    ("fre", "fra"), ("geo", "kat"), ("ger", "deu"), ("gre", "ell"), ("ice", "isl"), ("mac", "mkd"), ("mao", "mri"),
    ("may", "msa"), ("per", "fas"), ("rum", "ron"), ("slo", "slk"), ("tib", "bod"), ("wel", "cym"), ("iw", "heb"),
    ("farsi", "fas"), ("darija", "ary"), ("moroccan", "ary"), ("egyptian", "arz"), ("berber", "zgh"),
    ("flemish", "nld"), ("castilian", "spa"), ("moldovan", "ron"), ("kirghiz", "kir"), ("uighur", "uig"),
    ("oriya", "ori"), ("sorani", "ckb"), ("gaelic", "gla"), ("creole", "hat"), ("français", "fra"),
    ("francais", "fra"), ("español", "spa"), ("espanol", "spa"), ("deutsch", "deu"), ("italiano", "ita"),
    ("português", "por"), ("portugues", "por"),
];

/// All languages as (code, name), in alphabetical order.
pub fn all() -> impl Iterator<Item = (&'static str, &'static str)> {
    LANGUAGES.iter().map(|(name, code, _)| (*code, *name))
}

/// The languages used most, as (code, name).
pub fn common() -> impl Iterator<Item = (&'static str, &'static str)> {
    COMMON.iter().filter_map(|code| all().find(|(c, _)| c == code))
}

/// Three-letter code for a name or code someone typed, or that a video has. None: not in the list.
pub fn code_of(text: &str) -> Option<&'static str> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }
    LANGUAGES
        .iter()
        .find(|(name, code, short)| *code == text || *short == text || name.to_lowercase() == text)
        .map(|(_, code, _)| *code)
        .or_else(|| ALSO.iter().find(|(other, _)| *other == text).map(|(_, code)| *code))
}

/// The language in the name of an audio or subtitle file: "Movie.en.srt", "Movie_2_sound_eng.ac3" or
/// "French.srt". Files like AC3, MP3 and SRT have no other place for it.
pub fn in_file_name(name: &str) -> Option<&'static str> {
    let is_separator = |c: char| !c.is_alphanumeric();
    let mut words: Vec<(char, &str)> = Vec::new();
    let mut before = ' ';
    let mut rest = name;
    while !rest.is_empty() {
        let end = rest.find(is_separator).unwrap_or(rest.len());
        if end > 0 {
            words.push((before, &rest[..end]));
        }
        let Some(separator) = rest[end..].chars().next() else { break };
        before = separator;
        rest = &rest[end + separator.len_utf8()..];
    }
    // From the end: "The French Movie.en.srt" is English.
    words.iter().rev().find_map(|(before, word)| {
        // Short words can also be codes ("it", "her", "cat"): only after a separator that names use for codes.
        let can_be_code = matches!(before, '.' | '_' | '[' | '(');
        if word.chars().count() > 3 || can_be_code { code_of(word) } else { None }
    })
}

/// What a video file stores for a language: its code, and a name when there is no code for it.
pub fn stored_as(language: &str) -> (String, Option<String>) {
    let language = language.trim();
    if language.is_empty() || language == "und" {
        return ("und".to_string(), None);
    }
    if let Some(code) = code_of(language) {
        return (code.to_string(), None);
    }
    // Three small letters: a code that is not in the list. There are thousands of them.
    if language.len() == 3 && language.bytes().all(|b| b.is_ascii_lowercase()) {
        return (language.to_string(), None);
    }
    // "pt-BR": the language has a code, the region goes into the name.
    let known = language.split_once('-').and_then(|(first, _)| code_of(first));
    (known.unwrap_or("und").to_string(), Some(language.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_is_there_once() {
        let mut codes: Vec<_> = LANGUAGES.iter().flat_map(|(_, code, short)| [*code, *short]).filter(|c| !c.is_empty()).collect();
        let count = codes.len();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), count);
        assert!(LANGUAGES.windows(2).all(|w| w[0].0 < w[1].0), "not in alphabetical order");
        assert_eq!(common().count(), COMMON.len());
        assert!(ALSO.iter().all(|(_, code)| LANGUAGES.iter().any(|l| l.1 == *code)));
        assert_eq!(LANGUAGES.iter().filter(|l| !l.2.is_empty()).count(), 183);
    }

    #[test]
    fn language_is_found_in_file_names() {
        for (name, code) in [
            ("Movie_2_sound_eng", Some("eng")),
            ("Movie_3_sound_fre_Commentary", Some("fra")),
            ("Movie.en", Some("eng")),
            ("Movie.en.forced", Some("eng")),
            ("The French Movie.es", Some("spa")),
            ("Movie [rus]", Some("rus")),
            ("Arabic subs", Some("ara")),
            ("Let it go", None),
            ("Her cat", None),
            ("Movie", None),
            ("", None),
        ] {
            assert_eq!(in_file_name(name), code, "{name}");
        }
    }

    #[test]
    fn typed_languages_get_their_code() {
        for (typed, code) in [("Hebrew", "heb"), (" hebrew ", "heb"), ("he", "heb"), ("fre", "fra"), ("Darija", "ary"), ("ENG", "eng")] {
            assert_eq!(stored_as(typed), (code.to_string(), None), "{typed}");
        }
        assert_eq!(stored_as("wuu"), ("wuu".to_string(), None));
        assert_eq!(stored_as("Elvish"), ("und".to_string(), Some("Elvish".to_string())));
        assert_eq!(stored_as("pt-BR"), ("por".to_string(), Some("pt-BR".to_string())));
        assert_eq!(stored_as(""), ("und".to_string(), None));
    }
}
