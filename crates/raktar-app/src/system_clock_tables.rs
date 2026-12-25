//! Locale hour tables from Unicode CLDR version 49.
//! Source: https://github.com/unicode-org/cldr-json (`timeData.json` and `likelySubtags.json`
//! in `cldr-json/cldr-core/supplemental`).
//! License: Unicode-3.0.

use crate::local_time::ClockStyle;

pub(super) const PAIR_OVERRIDES: [(&str, &str, ClockStyle); 4] = [
    ("ar", "001", ClockStyle::TwelveHour),
    ("en", "001", ClockStyle::TwelveHour),
    ("fr", "CA", ClockStyle::TwentyFourHour),
    ("ku", "SY", ClockStyle::TwentyFourHour),
];

pub(super) const TERRITORIES_12H: [&str; 100] = [
    "419", "AE", "AG", "AL", "AS", "AU", "BB", "BD", "BH", "BM", "BN", "BO", "BS", "BT", "CA",
    "CO", "CR", "CU", "CY", "DJ", "DM", "DO", "DZ", "EC", "EG", "EH", "ER", "ET", "FJ", "FM", "GD",
    "GH", "GM", "GR", "GT", "GU", "GY", "HK", "HN", "IN", "IQ", "JM", "JO", "KH", "KI", "KN", "KP",
    "KR", "KW", "KY", "LB", "LC", "LR", "LS", "LY", "MH", "MO", "MP", "MR", "MW", "MX", "MY", "NA",
    "NI", "NZ", "OM", "PA", "PE", "PG", "PH", "PK", "PR", "PS", "PW", "QA", "SA", "SB", "SD", "SG",
    "SL", "SO", "SS", "SV", "SY", "SZ", "TC", "TD", "TN", "TO", "TT", "TW", "UM", "US", "VC", "VE",
    "VG", "VI", "VU", "WS", "YE",
];

pub(super) const TERRITORIES_24H: [&str; 153] = [
    "001", "AC", "AD", "AF", "AI", "AM", "AO", "AR", "AT", "AW", "AX", "AZ", "BA", "BE", "BF",
    "BG", "BI", "BJ", "BL", "BQ", "BR", "BW", "BY", "BZ", "CC", "CD", "CF", "CG", "CH", "CI", "CK",
    "CL", "CM", "CN", "CP", "CV", "CW", "CX", "CZ", "DE", "DG", "DK", "EA", "EE", "ES", "FI", "FK",
    "FO", "FR", "GA", "GB", "GE", "GF", "GG", "GI", "GL", "GN", "GP", "GQ", "GS", "GW", "HR", "HT",
    "HU", "IC", "ID", "IE", "IL", "IM", "IO", "IR", "IS", "IT", "JE", "JP", "KE", "KG", "KM", "KZ",
    "LA", "LI", "LK", "LT", "LU", "LV", "MA", "MC", "MD", "ME", "MF", "MG", "MK", "ML", "MM", "MN",
    "MQ", "MS", "MT", "MU", "MV", "MZ", "NC", "NE", "NF", "NG", "NL", "NO", "NP", "NR", "NU", "PF",
    "PL", "PM", "PN", "PT", "PY", "RE", "RO", "RS", "RU", "RW", "SC", "SE", "SH", "SI", "SJ", "SK",
    "SM", "SN", "SR", "ST", "SX", "TA", "TF", "TG", "TH", "TJ", "TL", "TM", "TR", "TZ", "UA", "UG",
    "UY", "UZ", "VA", "VN", "WF", "XK", "YT", "ZA", "ZM", "ZW",
];

pub(super) const LANGUAGES_12H: [&str; 86] = [
    "aa", "agr", "ak", "am", "anp", "ar", "as", "ay", "ayc", "bhb", "bho", "bi", "bn", "brx",
    "byn", "ch", "chr", "ckb", "cr", "doi", "dz", "ee", "el", "en", "fil", "fj", "gbm", "gez",
    "gu", "hi", "hif", "hne", "ho", "hz", "ik", "iu", "kab", "kj", "km", "kn", "ko", "kok", "ks",
    "mag", "mai", "mh", "mi", "miq", "mjw", "ml", "mni", "mr", "ms", "ng", "nhn", "nv", "ny", "oj",
    "om", "or", "pa", "qu", "raj", "sa", "sat", "sd", "shs", "sid", "sm", "so", "sq", "ssy", "syr",
    "ta", "tcy", "te", "ti", "tig", "tl", "to", "tpi", "unm", "ur", "wal", "yue", "yuw",
];

pub(super) const LANGUAGES_24H: [&str; 166] = [
    "ab", "ae", "af", "an", "ast", "av", "az", "ba", "be", "bem", "bg", "bm", "bo", "br", "bs",
    "ca", "ce", "co", "crh", "cs", "csb", "cu", "cv", "cy", "da", "de", "dsb", "dv", "eo", "es",
    "et", "eu", "fa", "ff", "fi", "fo", "fr", "fur", "fy", "ga", "gd", "gl", "gn", "gv", "ha",
    "hak", "he", "hr", "hsb", "ht", "hu", "hy", "ia", "id", "ie", "ig", "ii", "in", "io", "is",
    "it", "iw", "ja", "ji", "jv", "jw", "ka", "kg", "ki", "kk", "kl", "kr", "ku", "kv", "kw", "ky",
    "la", "lb", "lg", "li", "lij", "ln", "lo", "lt", "ltg", "lu", "lv", "lzh", "mdf", "mfe", "mg",
    "mk", "mn", "mnw", "mo", "mt", "my", "na", "nan", "nb", "nd", "nds", "ne", "niu", "nl", "nn",
    "no", "nr", "nso", "oc", "os", "pap", "pi", "pl", "ps", "pt", "rif", "rm", "rn", "ro", "ru",
    "rw", "sah", "sc", "scn", "se", "sg", "sgs", "shn", "si", "sk", "sl", "sn", "sr", "ss", "st",
    "su", "sv", "sw", "szl", "tg", "th", "the", "tk", "tn", "tok", "tr", "ts", "tt", "ty", "ug",
    "uk", "uz", "ve", "vi", "vo", "wa", "wae", "wo", "xh", "yi", "yo", "za", "zgh", "zh", "zu",
];
