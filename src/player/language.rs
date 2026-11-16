//! 播放器首选语言：音轨默认视频自身音轨，字幕跟随系统语言；展开成 mpv
//! 语言标签与字幕文件名标记。

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 中文语言标记（ASCII token，按 `.` / `-` / `_` / 空格 / `&` / `+` 切分后精确匹配）。
pub const CHINESE_ASCII: &[&str] = &[
    "zh", "zho", "chi", "chs", "cht", "sc", "tc", "cn", "hans", "hant", "chinese",
];

/// 中文语言标记（非 ASCII，按后缀包含判断）。
pub const CHINESE_TEXT: &[&str] = &[
    "简体", "簡體", "繁体", "繁體", "中文", "中字", "简中", "繁中", "简", "繁", "中",
];

/// 内嵌播放器的首选语言。
///
/// `Auto` 对字幕表示每次开播时读取 Linux 系统语言（`LC_ALL` → `LC_MESSAGES`
/// → `LANG` → `LANGUAGE`）；对音轨表示使用视频自身的默认音轨。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreferredLanguage {
    #[default]
    Auto,
    Chinese,
    Cantonese,
    English,
    Japanese,
    Korean,
}

/// 展开后的语言标记。
///
/// `mpv` 是给 `alang` / `slang` 的 IETF 标签（逗号列表），`names` 是外挂字幕
/// 文件名匹配用的标记（可含「简体」「中字」这类非 ASCII 词）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LanguageTags {
    pub mpv: Vec<String>,
    pub names: Vec<String>,
}

impl LanguageTags {
    fn new(mpv: &[&str], names: &[&str]) -> Self {
        Self {
            mpv: mpv.iter().map(|tag| (*tag).to_owned()).collect(),
            names: names.iter().map(|tag| (*tag).to_owned()).collect(),
        }
    }

    fn generic(code: &str) -> Self {
        Self {
            mpv: vec![code.to_owned()],
            names: vec![code.to_owned()],
        }
    }

    /// mpv 的逗号列表；空列表返回 `None`（不写选项，保持 mpv 默认）。
    pub fn mpv_value(&self) -> Option<String> {
        (!self.mpv.is_empty()).then(|| self.mpv.join(","))
    }
}

impl PreferredLanguage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Chinese => "zh",
            Self::Cantonese => "yue",
            Self::English => "en",
            Self::Japanese => "ja",
            Self::Korean => "ko",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "zh" => Self::Chinese,
            "yue" => Self::Cantonese,
            "en" => Self::English,
            "ja" => Self::Japanese,
            "ko" => Self::Korean,
            _ => Self::Auto,
        }
    }

    /// 展开成字幕语言标记；`Auto` 跟随系统语言，认不出时返回空。
    pub fn tags(self) -> LanguageTags {
        match self {
            Self::Auto => system_language_tags().unwrap_or_default(),
            Self::Chinese => chinese_tags(),
            Self::Cantonese => LanguageTags::new(
                &["yue", "zh-yue"],
                &["yue", "cantonese", "粤语", "粵語", "粤", "粵"],
            ),
            Self::English => {
                LanguageTags::new(&["en", "eng"], &["en", "eng", "english", "英语", "英文"])
            }
            Self::Japanese => LanguageTags::new(
                &["ja", "jpn"],
                &["ja", "jpn", "japanese", "日语", "日文", "日本語"],
            ),
            Self::Korean => LanguageTags::new(
                &["ko", "kor"],
                &[
                    "ko",
                    "kor",
                    "korean",
                    "韩语",
                    "韓語",
                    "韩文",
                    "韓文",
                    "한국어",
                ],
            ),
        }
    }

    /// 展开成音轨语言标记；`Auto` 返回空，让 mpv 选择视频自身的默认音轨。
    pub fn audio_tags(self) -> LanguageTags {
        if self == Self::Auto {
            LanguageTags::default()
        } else {
            self.tags()
        }
    }
}

fn chinese_tags() -> LanguageTags {
    let mut names = CHINESE_ASCII.to_vec();
    names.extend_from_slice(CHINESE_TEXT);
    LanguageTags::new(&["zh", "chi", "zho", "cmn"], &names)
}

/// 依次读 `LC_ALL` / `LC_MESSAGES` / `LANG` / `LANGUAGE`，取第一个认得出的语言。
///
/// `LANGUAGE` 是冒号分隔的候选列表；其它变量通常只有一个值，按同样方式切开无副作用。
fn system_language_tags() -> Option<LanguageTags> {
    for name in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        let Ok(value) = std::env::var(name) else {
            continue;
        };
        for raw in value.split(':') {
            if let Some(tags) = tags_for_locale(raw) {
                return Some(tags);
            }
        }
    }
    None
}

/// 把 `zh_CN.UTF-8` / `zh-TW` / `sr_RS@latin` 这类 locale 转成语言标记。
pub fn tags_for_locale(raw: &str) -> Option<LanguageTags> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let base = raw
        .split(['.', '@'])
        .next()
        .unwrap_or(raw)
        .replace('-', "_");
    let code = base.split('_').next().unwrap_or("").to_ascii_lowercase();
    match code.as_str() {
        "" | "c" | "posix" => None,
        "zh" => Some(chinese_tags()),
        "yue" => Some(PreferredLanguage::Cantonese.tags()),
        "en" => Some(PreferredLanguage::English.tags()),
        "ja" => Some(PreferredLanguage::Japanese.tags()),
        "ko" => Some(PreferredLanguage::Korean.tags()),
        other if is_language_code(other) => Some(LanguageTags::generic(other)),
        _ => None,
    }
}

pub fn is_language_code(code: &str) -> bool {
    (2..=3).contains(&code.len()) && code.chars().all(|ch| ch.is_ascii_lowercase())
}

impl Serialize for PreferredLanguage {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for PreferredLanguage {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        Ok(Self::parse(&text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_languages_and_defaults_to_auto() {
        for (text, expected) in [
            ("auto", PreferredLanguage::Auto),
            ("zh", PreferredLanguage::Chinese),
            ("yue", PreferredLanguage::Cantonese),
            ("en", PreferredLanguage::English),
            ("ja", PreferredLanguage::Japanese),
            ("ko", PreferredLanguage::Korean),
            (" fr ", PreferredLanguage::Auto),
        ] {
            assert_eq!(PreferredLanguage::parse(text), expected, "{text:?}");
        }
    }

    #[test]
    fn locale_aliases_expand_to_mpv_and_name_tags() {
        let chinese = tags_for_locale("zh_CN.UTF-8").expect("zh");
        assert_eq!(chinese.mpv, ["zh", "chi", "zho", "cmn"]);
        assert!(chinese.names.iter().any(|tag| tag == "简体"));
        assert!(chinese.names.iter().any(|tag| tag == "cht"));

        let english = tags_for_locale("en-US").expect("en");
        assert_eq!(english.mpv, ["en", "eng"]);
        assert!(english.names.iter().any(|tag| tag == "english"));

        let french = tags_for_locale("fr_FR.UTF-8").expect("fr");
        assert_eq!(french.mpv, ["fr"]);
        assert_eq!(french.mpv_value().as_deref(), Some("fr"));

        assert!(tags_for_locale("C").is_none());
        assert!(tags_for_locale("POSIX").is_none());
        assert!(tags_for_locale("").is_none());
    }

    #[test]
    fn audio_auto_keeps_the_file_default_track() {
        assert!(PreferredLanguage::Auto.audio_tags().mpv.is_empty());
        assert_eq!(
            PreferredLanguage::Japanese
                .audio_tags()
                .mpv_value()
                .as_deref(),
            Some("ja,jpn")
        );
    }

    #[test]
    fn language_codes_are_short_ascii() {
        assert!(is_language_code("fr"));
        assert!(is_language_code("fil"));
        assert!(!is_language_code("f"));
        assert!(!is_language_code("french"));
        assert!(!is_language_code("f1"));
    }

    #[test]
    fn serialized_preference_round_trips() {
        let text = serde_json::to_string(&PreferredLanguage::Cantonese).expect("serialize");
        assert_eq!(text, "\"yue\"");
        let parsed = serde_json::from_str::<PreferredLanguage>(&text).expect("deserialize");
        assert_eq!(parsed, PreferredLanguage::Cantonese);
    }
}
