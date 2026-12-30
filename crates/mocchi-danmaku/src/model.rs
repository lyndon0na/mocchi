use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DanmakuSource {
    Bilibili,
    Bahamut,
}

impl DanmakuSource {
    pub fn key(self) -> &'static str {
        match self {
            Self::Bilibili => "bilibili",
            Self::Bahamut => "bahamut",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bilibili => "Bilibili",
            Self::Bahamut => "巴哈姆特動畫瘋",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SourcePreference {
    /// 同时包含全部来源；用于候选标题搜索等跨来源操作。
    #[default]
    Auto,
    Bilibili,
    Bahamut,
}

impl SourcePreference {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "bilibili" | "bili" => Self::Bilibili,
            "bahamut" | "baha" => Self::Bahamut,
            _ => Self::Auto,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Bilibili => "bilibili",
            Self::Bahamut => "bahamut",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DanmakuMode {
    Scroll,
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DanmakuComment {
    /// 相对视频开头的毫秒数。
    pub time_ms: u32,
    pub mode: DanmakuMode,
    /// `#RRGGBB`。
    pub color: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DanmakuBatch {
    pub source: DanmakuSource,
    pub source_label: String,
    /// 匹配到的作品标题。
    pub title: String,
    /// 匹配到的集标题，例如「第 1 集 · 冒险的结束」。
    pub episode_label: String,
    /// 稳定匹配标识，例如 `bilibili:46089:1339446971` 或 `bahamut:35241`。
    pub match_ref: String,
    pub comments: Vec<DanmakuComment>,
    pub fetched_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DanmakuTitleCandidate {
    pub source: DanmakuSource,
    pub source_label: String,
    /// Bilibili `season_id` 或巴哈作品首集 `video_sn`。
    pub id: u64,
    pub title: String,
    pub detail: String,
}

/// 一次弹幕请求对应的 Bangumi 上下文。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MatchContext {
    pub subject_id: i32,
    pub episode_id: i32,
    /// Bangumi 连续集号。
    pub episode: f64,
    /// 本季重新编号后的集号（优先用于分季站点）。
    pub source_episode: i32,
    pub episode_type: i32,
    pub subject_title: String,
    pub episode_label: String,
    /// 标题候选：主标题、原名、别名。
    pub titles: Vec<String>,
    pub year: Option<u32>,
    pub total_episodes: Option<u32>,
    /// 用户手动匹配：B 站 `ss46089`/`md21087073` 或链接；巴哈 `baha:35242` 或单集链接。
    pub manual: Option<String>,
    /// 来自 bangumi-data 的站点映射；由播放桥接预填，provider 优先使用。
    pub mapped_bahamut_video_sn: Option<u64>,
    pub mapped_bilibili_season_id: Option<u64>,
    /// 用户在面板中手动选择的作品（按来源保存，优先级高于映射与搜索）。
    pub manual_bilibili_season_id: Option<u64>,
    pub manual_bahamut_video_sn: Option<u64>,
}

impl MatchContext {
    /// 候选标题，去重并保持顺序；`subject_title` 排在最前。
    pub fn query_titles(&self) -> Vec<String> {
        let mut titles = Vec::new();
        let push = |titles: &mut Vec<String>, value: &str| {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return;
            }
            if titles
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
            {
                return;
            }
            titles.push(trimmed.to_owned());
        };
        push(&mut titles, &self.subject_title);
        for title in &self.titles {
            push(&mut titles, title);
        }
        titles
    }

    /// 本站集号候选：优先本季编号，再试 Bangumi 连续编号。
    pub fn target_episodes(&self) -> Vec<u32> {
        let mut targets = Vec::new();
        if self.source_episode > 0 {
            targets.push(self.source_episode as u32);
        }
        if self.episode.is_finite() && self.episode > 0.0 {
            let ep = self.episode.round() as u32;
            if ep > 0 && !targets.contains(&ep) {
                targets.push(ep);
            }
        }
        targets
    }

    pub fn manual_ref(&self) -> Option<&str> {
        self.manual
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }
}
