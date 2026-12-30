//! 弹幕 QML 桥接：网络请求在后台线程，GUI 线程只处理事件。
//!
//! 数据层在 `mocchi-danmaku` crate；这里按当前播放上下文为每个来源分别缓存结果，
//! 同时开启的来源会合并显示；关闭来源立即剔除，重新开启或关闭再打开弹幕时优先复用
//! 已获取的弹幕，只有未获取过的来源才发起请求。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QByteArray, QString};

use mocchi_danmaku::{
    build_layout, detect_manual_source, encode_layout_snapshot, DanmakuBatch, DanmakuComment,
    DanmakuError, DanmakuLayout, DanmakuMode, DanmakuSource, DanmakuTitleCandidate, LayoutConfig,
    MappingStore, MatchContext, SourcePreference,
};

use crate::danmaku_prefs::{
    DanmakuPrefs, DanmakuPrefsStore, TitleMatch, MAX_SCROLL_SECONDS, MIN_SCROLL_SECONDS,
};

const SYNTHETIC_TEXTS: &[&str] = &[
    "好耶",
    "233333",
    "前方高能",
    "这一幕太美了",
    "泪目",
    "这个 BGM 太燃了",
    "啊？",
    "名场面",
    "打卡",
    "笑死我了",
    "下次一定",
    "制作组辛苦了",
    "这也太离谱了吧",
    "233",
    "awsl",
    "经费用在刀刃上",
    "终于等到了",
    "真的假的",
    "太强了",
    "全体起立",
    "爷青回",
    "这集封神",
    "来晚了",
    "有人吗",
    "草",
    "哈哈哈哈哈哈哈哈",
    "这波操作可以",
    "暂停成功",
    "二刷打卡",
];

const SYNTHETIC_COLORS: &[&str] = &[
    "#FF6B6B", "#FFD93D", "#6BCB77", "#4D96FF", "#FF9F1C", "#C77DFF",
];

struct SyntheticRng(u64);

impl SyntheticRng {
    fn new(seed: u32) -> Self {
        Self((seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next_u32(&mut self) -> u32 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        (value >> 16) as u32
    }

    fn next_f64(&mut self) -> f64 {
        self.next_u32() as f64 / u32::MAX as f64
    }
}

unsafe extern "C" {
    fn mocchi_danmaku_measure_text(text: *const u8, len: usize, pixel_size: f64) -> f64;
}

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;

        include!("cxx-qt-lib/qbytearray.h");
        type QByteArray = cxx_qt_lib::QByteArray;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(bool, enabled, READ, NOTIFY = changed)]
        #[qproperty(QString, source, READ, NOTIFY = changed)]
        #[qproperty(bool, bilibili_enabled, cxx_name = "bilibiliEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, bahamut_enabled, cxx_name = "bahamutEnabled", READ, NOTIFY = changed)]
        #[qproperty(i32, bilibili_count, cxx_name = "bilibiliCount", READ, NOTIFY = changed)]
        #[qproperty(i32, bahamut_count, cxx_name = "bahamutCount", READ, NOTIFY = changed)]
        #[qproperty(i32, offset_ms, cxx_name = "offsetMs", READ, NOTIFY = changed)]
        #[qproperty(i32, font_size, cxx_name = "fontSize", READ, NOTIFY = changed)]
        #[qproperty(i32, opacity, READ, NOTIFY = changed)]
        #[qproperty(i32, area_percent, cxx_name = "areaPercent", READ, NOTIFY = changed)]
        #[qproperty(i32, scroll_seconds, cxx_name = "scrollSeconds", READ, NOTIFY = changed)]
        #[qproperty(QString, blocked_words, cxx_name = "blockedWords", READ, NOTIFY = changed)]
        #[qproperty(QString, comments_json, cxx_name = "commentsJson", READ, NOTIFY = changed)]
        #[qproperty(QByteArray, layout_data, cxx_name = "layoutData", READ, NOTIFY = layout_data_changed)]
        #[qproperty(i32, layout_item_count, cxx_name = "layoutItemCount", READ, NOTIFY = layout_data_changed)]
        #[qproperty(i32, layout_max_active, cxx_name = "layoutMaxActive", READ, NOTIFY = layout_data_changed)]
        #[qproperty(QString, status, READ, NOTIFY = changed)]
        #[qproperty(QString, error, READ, NOTIFY = changed)]
        #[qproperty(QString, source_label, cxx_name = "sourceLabel", READ, NOTIFY = changed)]
        #[qproperty(QString, matched_title, cxx_name = "matchedTitle", READ, NOTIFY = changed)]
        #[qproperty(QString, matched_episode, cxx_name = "matchedEpisode", READ, NOTIFY = changed)]
        #[qproperty(QString, manual_ref, cxx_name = "manualRef", READ, NOTIFY = changed)]
        #[qproperty(i32, comment_count, cxx_name = "commentCount", READ, NOTIFY = changed)]
        #[qproperty(bool, loading, READ, NOTIFY = changed)]
        #[qproperty(QString, subject_title, cxx_name = "subjectTitle", READ, NOTIFY = changed)]
        #[qproperty(QString, title_candidates_json, cxx_name = "titleCandidatesJson", READ, NOTIFY = changed)]
        #[qproperty(bool, title_search_busy, cxx_name = "titleSearchBusy", READ, NOTIFY = changed)]
        #[qproperty(QString, title_search_error, cxx_name = "titleSearchError", READ, NOTIFY = changed)]
        #[qproperty(QString, title_match_label, cxx_name = "titleMatchLabel", READ, NOTIFY = changed)]
        type Danmaku = super::DanmakuRust;

        #[qsignal]
        fn changed(self: Pin<&mut Self>);

        #[qsignal]
        #[cxx_name = "layoutDataChanged"]
        fn layout_data_changed(self: Pin<&mut Self>);

        /// 播放上下文变化时调用；相同上下文会去重。
        #[qinvokable]
        fn load(
            self: Pin<&mut Self>,
            subject_id: i32,
            episode_id: i32,
            episode: f64,
            source_episode: i32,
            episode_type: i32,
            subject_title: QString,
            episode_label: QString,
            titles_json: QString,
            year: i32,
            total_episodes: i32,
        );

        /// 忽略缓存重新拉取当前开启的全部来源弹幕。
        #[qinvokable]
        fn reload(self: Pin<&mut Self>);

        /// 清空当前上下文与结果。
        #[qinvokable]
        fn clear(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "setEnabled"]
        fn set_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setBilibiliEnabled"]
        fn set_bilibili_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setBahamutEnabled"]
        fn set_bahamut_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setOffsetMs"]
        fn set_offset_ms(self: Pin<&mut Self>, value: i32);

        #[qinvokable]
        #[cxx_name = "setFontSize"]
        fn set_font_size(self: Pin<&mut Self>, value: i32);

        #[qinvokable]
        #[cxx_name = "setOpacity"]
        fn set_opacity(self: Pin<&mut Self>, value: i32);

        #[qinvokable]
        #[cxx_name = "setAreaPercent"]
        fn set_area_percent(self: Pin<&mut Self>, value: i32);

        #[qinvokable]
        #[cxx_name = "setScrollSeconds"]
        fn set_scroll_seconds(self: Pin<&mut Self>, value: i32);

        #[qinvokable]
        #[cxx_name = "setBlockedWords"]
        fn set_blocked_words(self: Pin<&mut Self>, value: QString);

        /// 由弹幕渲染项在尺寸 / 安全区变化时调用；Rust 据此重新布局并发布紧凑快照。
        #[qinvokable]
        #[cxx_name = "setLayoutViewport"]
        fn set_layout_viewport(
            self: Pin<&mut Self>,
            width: f64,
            height: f64,
            top_inset: f64,
            bottom_inset: f64,
        );

        #[qinvokable]
        #[cxx_name = "setManualRef"]
        fn set_manual_ref(self: Pin<&mut Self>, value: QString);

        /// 搜索候选作品标题，供用户手动点选。
        #[qinvokable]
        #[cxx_name = "searchTitles"]
        fn search_titles(self: Pin<&mut Self>, query: QString);

        /// 选择候选作品标题（`id` 为 B 站 season_id 或巴哈首集 video_sn）。
        #[qinvokable]
        #[cxx_name = "selectTitle"]
        fn select_title(self: Pin<&mut Self>, id: i32, source_key: QString, title: QString);

        /// 清除当前条目的手动标题选择，恢复自动匹配。
        #[qinvokable]
        #[cxx_name = "clearTitleMatch"]
        fn clear_title_match(self: Pin<&mut Self>);

        /// 基准测试专用：绕过网络，按目标同时活跃数生成确定性弹幕并重建布局。
        #[qinvokable]
        #[cxx_name = "loadSynthetic"]
        fn load_synthetic(self: Pin<&mut Self>, target_active: i32, span_seconds: f64, seed: i32);

        /// 由 QML 定时器调用，排空后台线程结果。
        #[qinvokable]
        fn tick(self: Pin<&mut Self>);

        #[qinvokable]
        fn shutdown(self: &Self);
    }
}

#[derive(Clone)]
struct LoadSpec {
    subject_id: i32,
    episode_id: i32,
    episode: f64,
    source_episode: i32,
    episode_type: i32,
    subject_title: String,
    episode_label: String,
    titles: Vec<String>,
    year: Option<u32>,
    total_episodes: Option<u32>,
}

impl LoadSpec {
    fn key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.subject_id,
            self.episode_id,
            self.episode,
            self.source_episode,
            self.episode_type,
            self.subject_title,
            self.titles.join("\u{1f}"),
            self.year.unwrap_or(0),
            self.total_episodes.unwrap_or(0),
        )
    }

    fn manual_key(&self) -> String {
        let episode = if self.episode_id > 0 {
            self.episode_id.to_string()
        } else {
            format!("{:.0}", self.episode)
        };
        format!("{}:{episode}", self.subject_id)
    }

    fn to_match_context(&self, manual: Option<String>) -> MatchContext {
        MatchContext {
            subject_id: self.subject_id,
            episode_id: self.episode_id,
            episode: self.episode,
            source_episode: self.source_episode,
            episode_type: self.episode_type,
            subject_title: self.subject_title.clone(),
            episode_label: self.episode_label.clone(),
            titles: self.titles.clone(),
            year: self.year,
            total_episodes: self.total_episodes,
            manual,
            mapped_bahamut_video_sn: None,
            mapped_bilibili_season_id: None,
            manual_bilibili_season_id: None,
            manual_bahamut_video_sn: None,
        }
    }
}

struct LoadEvent {
    id: u64,
    context_generation: u64,
    source: DanmakuSource,
    result: Result<DanmakuBatch, SourceFailure>,
}

struct TitleSearchEvent {
    id: u64,
    context_generation: u64,
    result: Result<Vec<DanmakuTitleCandidate>, String>,
}

#[derive(Clone)]
struct SourceFailure {
    message: String,
    suppressed: bool,
}

impl SourceFailure {
    fn from_error(error: DanmakuError, suppress_absence: bool) -> Self {
        let suppressed = suppress_absence
            && matches!(&error, DanmakuError::NotFound(_) | DanmakuError::Empty(_));
        Self {
            message: error.message(),
            suppressed,
        }
    }

    fn visible(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            suppressed: false,
        }
    }
}

#[derive(Clone)]
enum SourceOutcome {
    Loaded(DanmakuBatch),
    Failed(SourceFailure),
}

pub struct DanmakuRust {
    enabled: bool,
    /// 由两个来源开关推导，供标题弹窗等界面展示当前模式（auto / bilibili / bahamut / none）。
    source: QString,
    bilibili_enabled: bool,
    bahamut_enabled: bool,
    bilibili_count: i32,
    bahamut_count: i32,
    offset_ms: i32,
    font_size: i32,
    opacity: i32,
    area_percent: i32,
    scroll_seconds: i32,
    blocked_words: QString,
    comments_json: QString,
    layout_data: QByteArray,
    layout_item_count: i32,
    layout_max_active: i32,
    layout_revision: u32,
    layout_width: f64,
    layout_height: f64,
    layout_top_inset: f64,
    layout_bottom_inset: f64,
    rendered_comments: Vec<DanmakuComment>,
    status: QString,
    error: QString,
    source_label: QString,
    matched_title: QString,
    matched_episode: QString,
    manual_ref: QString,
    comment_count: i32,
    loading: bool,
    subject_title: QString,
    title_candidates_json: QString,
    title_search_busy: bool,
    title_search_error: QString,
    title_match_label: QString,

    prefs: DanmakuPrefsStore,
    manual_matches: BTreeMap<String, String>,
    title_matches: BTreeMap<String, TitleMatch>,
    context: Option<LoadSpec>,
    context_key: String,
    /// 当前上下文下，每个来源已经拿到的结果（成功或失败）。
    outcomes: BTreeMap<DanmakuSource, SourceOutcome>,
    /// 当前上下文下正在请求的来源 → 请求 id。
    pending: BTreeMap<DanmakuSource, u64>,
    context_generation: u64,
    next_fetch_id: u64,
    mapping: MappingStore,
    events: Arc<Mutex<Vec<LoadEvent>>>,
    active_title_search: Option<u64>,
    next_title_search_id: u64,
    title_events: Arc<Mutex<Vec<TitleSearchEvent>>>,
}

impl Default for DanmakuRust {
    fn default() -> Self {
        let store = DanmakuPrefsStore::new();
        let prefs = store.prefs().clone();
        Self {
            enabled: prefs.enabled,
            source: QString::from(source_key(prefs.bilibili_enabled, prefs.bahamut_enabled)),
            bilibili_enabled: prefs.bilibili_enabled,
            bahamut_enabled: prefs.bahamut_enabled,
            bilibili_count: 0,
            bahamut_count: 0,
            offset_ms: prefs.offset_ms,
            font_size: prefs.font_size,
            opacity: prefs.opacity,
            area_percent: prefs.area_percent,
            scroll_seconds: prefs.scroll_seconds,
            blocked_words: QString::from(prefs.blocked_words.as_str()),
            comments_json: QString::from("[]"),
            layout_data: QByteArray::default(),
            layout_item_count: 0,
            layout_max_active: 0,
            layout_revision: 0,
            layout_width: 0.0,
            layout_height: 0.0,
            layout_top_inset: 0.0,
            layout_bottom_inset: 0.0,
            rendered_comments: Vec::new(),
            status: QString::default(),
            error: QString::default(),
            source_label: QString::default(),
            matched_title: QString::default(),
            matched_episode: QString::default(),
            manual_ref: QString::default(),
            comment_count: 0,
            loading: false,
            subject_title: QString::default(),
            title_candidates_json: QString::from("[]"),
            title_search_busy: false,
            title_search_error: QString::default(),
            title_match_label: QString::default(),
            manual_matches: prefs.manual_matches,
            title_matches: prefs.title_matches,
            prefs: store,
            context: None,
            context_key: String::new(),
            outcomes: BTreeMap::new(),
            pending: BTreeMap::new(),
            context_generation: 0,
            next_fetch_id: 0,
            mapping: MappingStore::new(&mocchi_danmaku::default_cache_dir()),
            events: Arc::new(Mutex::new(Vec::new())),
            active_title_search: None,
            next_title_search_id: 0,
            title_events: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl DanmakuRust {
    fn rebuild_layout(&mut self) {
        self.layout_revision = self.layout_revision.wrapping_add(1);
        let font_px = if self.layout_height > 0.0 {
            ((self.font_size as f64 * self.layout_height / 1080.0).round()).max(12.0) as f32
        } else {
            0.0
        };
        let layout = if self.layout_width <= 1.0
            || self.layout_height <= 1.0
            || self.rendered_comments.is_empty()
        {
            DanmakuLayout {
                width: self.layout_width as f32,
                height: self.layout_height as f32,
                font_px,
                items: Vec::new(),
            }
        } else {
            let config = LayoutConfig {
                width: self.layout_width as f32,
                height: self.layout_height as f32,
                font_size: self.font_size,
                area_percent: self.area_percent,
                scroll_seconds: self.scroll_seconds,
                top_inset: self.layout_top_inset as f32,
                bottom_inset: self.layout_bottom_inset as f32,
                blocked_words: self.blocked_words.to_string(),
            };
            let mut measure = |text: &str, px: f32| unsafe {
                mocchi_danmaku_measure_text(text.as_ptr(), text.len(), px as f64) as f32
            };
            build_layout(&self.rendered_comments, &config, &mut measure)
        };
        self.layout_item_count = i32::try_from(layout.items.len()).unwrap_or(i32::MAX);
        self.layout_max_active = max_active_items(&layout);
        let snapshot = encode_layout_snapshot(&layout, self.layout_revision);
        self.layout_data = QByteArray::from(snapshot.as_slice());
    }

    fn synthetic_comments(
        &self,
        target_active: i32,
        span_seconds: f64,
        seed: u32,
    ) -> Vec<DanmakuComment> {
        let target = target_active.clamp(1, 5_000) as usize;
        let span = if span_seconds.is_finite() {
            span_seconds.clamp(2.0, 180.0)
        } else {
            12.0
        };
        let generate = |rate: f64| -> Vec<DanmakuComment> {
            let rate = rate.max(0.01);
            let count = ((rate * span).ceil() as usize).clamp(1, 200_000);
            let mut rng = SyntheticRng::new(seed);
            let mut comments = Vec::with_capacity(count);
            for index in 0..count {
                let jitter = (rng.next_f64() - 0.5) * 0.30;
                let timestamp = ((index as f64 + jitter) / rate).max(0.0);
                if timestamp > span {
                    continue;
                }
                let text = SYNTHETIC_TEXTS[(rng.next_u32() as usize) % SYNTHETIC_TEXTS.len()];
                let mode_roll = rng.next_u32() % 100;
                let mode = if mode_roll < 8 {
                    DanmakuMode::Top
                } else if mode_roll < 15 {
                    DanmakuMode::Bottom
                } else {
                    DanmakuMode::Scroll
                };
                let color = if rng.next_u32() % 10 < 7 {
                    "#FFFFFF"
                } else {
                    SYNTHETIC_COLORS[(rng.next_u32() as usize) % SYNTHETIC_COLORS.len()]
                };
                comments.push(DanmakuComment {
                    time_ms: (timestamp * 1000.0).round() as u32,
                    mode,
                    color: color.to_owned(),
                    text: text.to_owned(),
                });
            }
            comments
        };

        if self.layout_width <= 1.0 || self.layout_height <= 1.0 {
            return generate(target as f64 / 3.0);
        }

        let config = LayoutConfig {
            width: self.layout_width as f32,
            height: self.layout_height as f32,
            font_size: self.font_size,
            area_percent: self.area_percent,
            scroll_seconds: self.scroll_seconds,
            top_inset: self.layout_top_inset as f32,
            bottom_inset: self.layout_bottom_inset as f32,
            blocked_words: self.blocked_words.to_string(),
        };
        let base_px = ((self.font_size as f64 * self.layout_height / 1080.0).round()).max(12.0);
        let mut width_cache: HashMap<String, f32> = HashMap::new();
        let mut measure = |text: &str, px: f32| -> f32 {
            if let Some(width) = width_cache.get(text) {
                return *width;
            }
            let width =
                unsafe { mocchi_danmaku_measure_text(text.as_ptr(), text.len(), px as f64) as f32 };
            width_cache.insert(text.to_owned(), width);
            width
        };
        let avg_width = SYNTHETIC_TEXTS
            .iter()
            .map(|text| measure(text, base_px as f32) as f64)
            .sum::<f64>()
            / SYNTHETIC_TEXTS.len() as f64;
        let width = self.layout_width.max(80.0);
        let speed = width / self.scroll_seconds.max(3) as f64;
        let lifetime = ((width + avg_width) / speed).max(1.0);
        let mut rate = target as f64 / lifetime;
        let mut best_rate = rate;
        let mut best_difference = i32::MAX;
        for _ in 0..8 {
            let comments = generate(rate);
            let layout = build_layout(&comments, &config, &mut measure);
            let peak = max_active_items(&layout);
            let difference = (peak - target as i32).abs();
            if difference < best_difference {
                best_difference = difference;
                best_rate = rate;
            }
            if peak == 0 {
                rate = (rate * 2.0).min(5_000.0);
                continue;
            }
            if difference <= (target as i32 / 30).max(2) {
                break;
            }
            rate = (rate * target as f64 / peak as f64).clamp(0.05, 5_000.0);
        }
        generate(best_rate)
    }

    fn persist(&mut self) {
        let prefs = DanmakuPrefs {
            enabled: self.enabled,
            bilibili_enabled: self.bilibili_enabled,
            bahamut_enabled: self.bahamut_enabled,
            offset_ms: self.offset_ms,
            font_size: self.font_size,
            opacity: self.opacity,
            area_percent: self.area_percent,
            scroll_seconds: self.scroll_seconds,
            blocked_words: self.blocked_words.to_string(),
            manual_matches: self.manual_matches.clone(),
            title_matches: self.title_matches.clone(),
        };
        let _ = self.prefs.save(prefs);
    }

    fn source_preference(&self) -> Option<SourcePreference> {
        match (self.bilibili_enabled, self.bahamut_enabled) {
            (true, true) => Some(SourcePreference::Auto),
            (true, false) => Some(SourcePreference::Bilibili),
            (false, true) => Some(SourcePreference::Bahamut),
            (false, false) => None,
        }
    }

    fn enabled_sources(&self) -> Vec<DanmakuSource> {
        let mut sources = Vec::with_capacity(2);
        if self.bilibili_enabled {
            sources.push(DanmakuSource::Bilibili);
        }
        if self.bahamut_enabled {
            sources.push(DanmakuSource::Bahamut);
        }
        sources
    }

    fn refresh_source_key(&mut self) {
        self.source = QString::from(source_key(self.bilibili_enabled, self.bahamut_enabled));
    }

    fn invalidate_source(&mut self, source: DanmakuSource) {
        self.outcomes.remove(&source);
        self.pending.remove(&source);
    }

    fn set_source_enabled(&mut self, source: DanmakuSource, enabled: bool) {
        let current = match source {
            DanmakuSource::Bilibili => self.bilibili_enabled,
            DanmakuSource::Bahamut => self.bahamut_enabled,
        };
        if current == enabled {
            return;
        }
        match source {
            DanmakuSource::Bilibili => self.bilibili_enabled = enabled,
            DanmakuSource::Bahamut => self.bahamut_enabled = enabled,
        }
        self.refresh_source_key();
        self.reset_title_search();
        self.persist();
        if self.context.is_some() {
            if self.enabled {
                self.refresh_display(true);
            }
        } else {
            self.status = QString::from(self.idle_status());
        }
    }

    fn idle_status(&self) -> &'static str {
        if !self.enabled {
            "弹幕已关闭"
        } else if self.enabled_sources().is_empty() {
            "未启用任何弹幕来源"
        } else {
            "等待开始播放后匹配弹幕"
        }
    }

    fn manual_key(&self) -> Option<String> {
        self.context.as_ref().map(LoadSpec::manual_key)
    }

    fn reset_title_search(&mut self) {
        self.active_title_search = None;
        self.title_search_busy = false;
        self.title_candidates_json = QString::from("[]");
        self.title_search_error = QString::default();
    }

    fn update_title_match_label(&mut self) {
        let Some(subject_id) = self.context.as_ref().map(|spec| spec.subject_id) else {
            self.title_match_label = QString::default();
            return;
        };
        let mut parts = Vec::new();
        for source in [DanmakuSource::Bilibili, DanmakuSource::Bahamut] {
            if let Some(matched) = self.title_matches.get(&title_match_key(subject_id, source)) {
                let id = match source {
                    DanmakuSource::Bilibili => format!("ss{}", matched.id),
                    DanmakuSource::Bahamut => format!("video {}", matched.id),
                };
                parts.push(format!(
                    "{} · {}（{id}）",
                    source.label(),
                    matched.title.trim()
                ));
            }
        }
        self.title_match_label = QString::from(parts.join("；").as_str());
    }

    fn clear_result(&mut self) {
        self.clear_rendered_comment();
        self.error = QString::default();
        self.loading = false;
    }

    fn clear_rendered_comment(&mut self) {
        self.comments_json = QString::from("[]");
        self.rendered_comments.clear();
        self.rebuild_layout();
        self.comment_count = 0;
        self.bilibili_count = 0;
        self.bahamut_count = 0;
        self.source_label = QString::default();
        self.matched_title = QString::default();
        self.matched_episode = QString::default();
    }

    fn start_fetch(&mut self, source: DanmakuSource, force: bool) -> bool {
        if !self.enabled {
            return false;
        }
        let source_enabled = match source {
            DanmakuSource::Bilibili => self.bilibili_enabled,
            DanmakuSource::Bahamut => self.bahamut_enabled,
        };
        if !source_enabled {
            return false;
        }
        let Some(spec) = self.context.clone() else {
            return false;
        };
        if self.pending.contains_key(&source) {
            return false;
        }
        self.next_fetch_id = self.next_fetch_id.wrapping_add(1);
        let id = self.next_fetch_id;
        self.pending.insert(source, id);
        let manual = manual_for_source(&self.manual_ref.to_string(), source);
        let mut ctx = spec.to_match_context(manual);
        let mapping = self.mapping.lookup(ctx.subject_id);
        ctx.mapped_bahamut_video_sn = mapping.bahamut_video_sn;
        ctx.mapped_bilibili_season_id = mapping.bilibili_season_id;
        if let Some(matched) = self
            .title_matches
            .get(&title_match_key(ctx.subject_id, source))
        {
            match source {
                DanmakuSource::Bilibili => ctx.manual_bilibili_season_id = Some(matched.id),
                DanmakuSource::Bahamut => ctx.manual_bahamut_video_sn = Some(matched.id),
            }
        }
        let user_selected = ctx.manual_ref().is_some()
            || match source {
                DanmakuSource::Bilibili => ctx.manual_bilibili_season_id.is_some(),
                DanmakuSource::Bahamut => ctx.manual_bahamut_video_sn.is_some(),
            };
        let context_generation = self.context_generation;
        let events = Arc::clone(&self.events);
        let spawned = std::thread::Builder::new()
            .name("mocchi-danmaku".to_owned())
            .spawn(move || {
                let result = mocchi_danmaku::Client::new()
                    .fetch(&ctx, source, force)
                    .map_err(|error: DanmakuError| {
                        SourceFailure::from_error(error, !user_selected)
                    });
                if let Ok(mut queue) = events.lock() {
                    queue.push(LoadEvent {
                        id,
                        context_generation,
                        source,
                        result,
                    });
                }
            });
        if spawned.is_err() {
            self.pending.remove(&source);
            self.outcomes.insert(
                source,
                SourceOutcome::Failed(SourceFailure::visible("无法启动弹幕请求")),
            );
            self.loading = false;
            self.error = QString::from("无法启动弹幕请求");
            self.status = QString::from("弹幕加载失败");
            return false;
        }
        true
    }

    fn apply_display(&mut self, enabled: &[DanmakuSource], clear_if_empty: bool) {
        let loaded: Vec<(DanmakuSource, DanmakuBatch)> = enabled
            .iter()
            .filter_map(|source| match self.outcomes.get(source) {
                Some(SourceOutcome::Loaded(batch)) => Some((*source, batch.clone())),
                _ => None,
            })
            .collect();
        let pending = enabled
            .iter()
            .any(|source| self.pending.contains_key(source));
        let failures: Vec<(DanmakuSource, SourceFailure)> = enabled
            .iter()
            .filter_map(|source| match self.outcomes.get(source) {
                Some(SourceOutcome::Failed(failure)) => Some((*source, failure.clone())),
                _ => None,
            })
            .collect();

        self.loading = pending;
        self.error = QString::from(format_visible_source_errors(&failures, enabled.len()).as_str());

        if loaded.is_empty() {
            if enabled.is_empty() || clear_if_empty {
                self.clear_rendered_comment();
            }
            self.status = QString::from(empty_status(enabled, pending, failures.len()).as_str());
            return;
        }

        let batches: Vec<&DanmakuBatch> = loaded.iter().map(|(_, batch)| batch).collect();
        let merged = merge_batches(&batches);
        let (bilibili_count, bahamut_count) = source_counts(&merged.counts);
        let json = serde_json::to_string(&merged.comments).unwrap_or_else(|_| "[]".to_owned());
        self.rendered_comments = merged.comments.clone();
        self.comments_json = QString::from(json.as_str());
        self.rebuild_layout();
        self.comment_count = merged.comments.len() as i32;
        self.bilibili_count = bilibili_count;
        self.bahamut_count = bahamut_count;
        self.source_label = QString::from(merged.source_label.as_str());
        self.matched_title = QString::from(merged.title.as_str());
        self.matched_episode = QString::from(merged.episode_label.as_str());
        self.status = QString::from(
            loaded_status(enabled, &merged.counts, merged.comments.len(), pending).as_str(),
        );
    }

    fn refresh_display(&mut self, clear_if_empty: bool) {
        if self.context.is_none() || !self.enabled {
            self.loading = false;
            return;
        }
        let enabled = self.enabled_sources();
        for source in &enabled {
            if !self.outcomes.contains_key(source) && !self.pending.contains_key(source) {
                self.start_fetch(*source, false);
            }
        }
        self.apply_display(&enabled, clear_if_empty);
    }

    fn handle_event(&mut self, event: LoadEvent) -> bool {
        if event.context_generation != self.context_generation {
            return false;
        }
        if self.pending.get(&event.source).copied() != Some(event.id) {
            return false;
        }
        self.pending.remove(&event.source);
        match event.result {
            Ok(batch) => {
                self.outcomes
                    .insert(event.source, SourceOutcome::Loaded(batch));
            }
            Err(failure) => {
                self.outcomes
                    .insert(event.source, SourceOutcome::Failed(failure));
            }
        }
        if self.enabled && self.context.is_some() {
            self.refresh_display(false);
        } else {
            self.loading = false;
        }
        true
    }

    fn handle_title_event(&mut self, event: TitleSearchEvent) -> bool {
        if event.context_generation != self.context_generation {
            return false;
        }
        if self.active_title_search != Some(event.id) {
            return false;
        }
        self.active_title_search = None;
        self.title_search_busy = false;
        match event.result {
            Ok(candidates) => {
                let json = serde_json::to_string(&candidates).unwrap_or_else(|_| "[]".to_owned());
                self.title_candidates_json = QString::from(json.as_str());
                self.title_search_error = QString::default();
            }
            Err(message) => {
                self.title_candidates_json = QString::from("[]");
                self.title_search_error = QString::from(message.as_str());
            }
        }
        true
    }
}

fn manual_source(value: &str) -> Option<DanmakuSource> {
    detect_manual_source(value)
}

fn max_active_items(layout: &DanmakuLayout) -> i32 {
    let mut events = Vec::with_capacity(layout.items.len().saturating_mul(2));
    for item in &layout.items {
        if item.end_ms <= item.start_ms {
            continue;
        }
        events.push((item.start_ms, 1));
        events.push((item.end_ms, -1));
    }
    events.sort_unstable_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
    let mut active = 0i32;
    let mut peak = 0i32;
    for (_, delta) in events {
        active += delta;
        peak = peak.max(active);
    }
    peak
}

/// 手动匹配串只作用于它对应的来源；其他已开启来源继续自动匹配。
fn manual_for_source(value: &str, source: DanmakuSource) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    match manual_source(trimmed) {
        Some(detected) => (detected == source).then(|| trimmed.to_owned()),
        None => Some(trimmed.to_owned()),
    }
}

/// 手动匹配变化时受影响的来源：识别出来源时只影响该来源，未识别时两个来源都会尝试解析并失败。
fn affected_manual_sources(value: &str) -> Vec<DanmakuSource> {
    if value.trim().is_empty() {
        return Vec::new();
    }
    match manual_source(value) {
        Some(source) => vec![source],
        None => vec![DanmakuSource::Bilibili, DanmakuSource::Bahamut],
    }
}

fn source_key(bilibili_enabled: bool, bahamut_enabled: bool) -> &'static str {
    match (bilibili_enabled, bahamut_enabled) {
        (true, true) => "auto",
        (true, false) => "bilibili",
        (false, true) => "bahamut",
        (false, false) => "none",
    }
}

fn parse_source_key(value: &str) -> Option<DanmakuSource> {
    match value.trim().to_ascii_lowercase().as_str() {
        "bilibili" | "bili" => Some(DanmakuSource::Bilibili),
        "bahamut" | "baha" => Some(DanmakuSource::Bahamut),
        _ => None,
    }
}

fn title_match_key(subject_id: i32, source: DanmakuSource) -> String {
    format!("{subject_id}:{}", source.key())
}

fn short_source_label(source: DanmakuSource) -> &'static str {
    match source {
        DanmakuSource::Bilibili => "Bilibili",
        DanmakuSource::Bahamut => "巴哈姆特",
    }
}

struct MergedBatch {
    comments: Vec<DanmakuComment>,
    source_label: String,
    title: String,
    episode_label: String,
    /// 每个来源合并后实际保留的弹幕数（已扣除跨来源重复）。
    counts: Vec<(DanmakuSource, usize)>,
}

fn push_unique<'a>(values: &mut Vec<&'a str>, value: &'a str) {
    let trimmed = value.trim();
    if !trimmed.is_empty() && !values.contains(&trimmed) {
        values.push(trimmed);
    }
}

/// 合并多个来源的批次：按传入顺序拼接弹幕，并去除跨来源完全相同的重复条目。
/// 同一来源内重复发送的相同弹幕会保留；来源标签、作品名与集标题去重后拼接。
fn merge_batches(batches: &[&DanmakuBatch]) -> MergedBatch {
    let mut seen: HashSet<(u32, DanmakuMode, &str, &str)> = HashSet::new();
    let mut comments = Vec::new();
    let mut labels = Vec::new();
    let mut titles = Vec::new();
    let mut episodes = Vec::new();
    let mut counts = Vec::new();
    for batch in batches {
        push_unique(&mut labels, batch.source_label.as_str());
        push_unique(&mut titles, batch.title.as_str());
        push_unique(&mut episodes, batch.episode_label.as_str());
        let mut added_keys = Vec::with_capacity(batch.comments.len());
        let mut kept = 0;
        for comment in &batch.comments {
            let key = (
                comment.time_ms,
                comment.mode,
                comment.color.as_str(),
                comment.text.as_str(),
            );
            if seen.contains(&key) {
                continue;
            }
            comments.push(comment.clone());
            added_keys.push(key);
            kept += 1;
        }
        seen.extend(added_keys);
        counts.push((batch.source, kept));
    }
    MergedBatch {
        comments,
        source_label: labels.join(" + "),
        title: titles.join(" / "),
        episode_label: episodes.join(" / "),
        counts,
    }
}

fn source_counts(counts: &[(DanmakuSource, usize)]) -> (i32, i32) {
    let mut bilibili: i32 = 0;
    let mut bahamut: i32 = 0;
    for (source, count) in counts {
        let count = i32::try_from(*count).unwrap_or(i32::MAX);
        match *source {
            DanmakuSource::Bilibili => bilibili = bilibili.saturating_add(count),
            DanmakuSource::Bahamut => bahamut = bahamut.saturating_add(count),
        }
    }
    (bilibili, bahamut)
}

fn format_source_errors(failures: &[(DanmakuSource, String)], enabled_count: usize) -> String {
    if failures.is_empty() {
        return String::new();
    }
    if enabled_count == 1 {
        return failures[0].1.clone();
    }
    failures
        .iter()
        .map(|(source, message)| {
            let label = short_source_label(*source);
            if message.starts_with(label) {
                message.clone()
            } else {
                format!("{label}：{message}")
            }
        })
        .collect::<Vec<_>>()
        .join("；")
}

fn format_visible_source_errors(
    failures: &[(DanmakuSource, SourceFailure)],
    enabled_count: usize,
) -> String {
    let visible = failures
        .iter()
        .filter(|(_, failure)| !failure.suppressed)
        .map(|(source, failure)| (*source, failure.message.clone()))
        .collect::<Vec<_>>();
    format_source_errors(&visible, enabled_count)
}

fn empty_status(enabled: &[DanmakuSource], pending: bool, failure_count: usize) -> String {
    if enabled.is_empty() {
        "未启用任何弹幕来源".to_owned()
    } else if pending {
        "正在匹配弹幕…".to_owned()
    } else if failure_count > 0 {
        "弹幕加载失败".to_owned()
    } else {
        "正在匹配弹幕…".to_owned()
    }
}

fn loaded_status(
    enabled: &[DanmakuSource],
    counts: &[(DanmakuSource, usize)],
    total: usize,
    pending: bool,
) -> String {
    let mut status = if total == 0 {
        "本集暂无可显示的弹幕".to_owned()
    } else if enabled.len() > 1 {
        let breakdown = counts
            .iter()
            .map(|(source, count)| format!("{} {count}", short_source_label(*source)))
            .collect::<Vec<_>>()
            .join(" · ");
        format!("已加载 {total} 条弹幕（{breakdown}）")
    } else {
        format!("已加载 {total} 条弹幕")
    };
    if pending {
        status.push_str("，正在加载其他来源…");
    }
    status
}

fn parse_titles(json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default()
}

fn optional_positive(value: i32) -> Option<u32> {
    (value > 0).then_some(value as u32)
}

impl qobject::Danmaku {
    fn notify(mut self: Pin<&mut Self>) {
        self.as_mut().changed();
    }

    fn notify_layout_if_changed(mut self: Pin<&mut Self>, revision: u32) {
        if self.as_ref().rust().layout_revision != revision {
            self.as_mut().layout_data_changed();
        }
    }

    pub fn load(
        mut self: Pin<&mut Self>,
        subject_id: i32,
        episode_id: i32,
        episode: f64,
        source_episode: i32,
        episode_type: i32,
        subject_title: QString,
        episode_label: QString,
        titles_json: QString,
        year: i32,
        total_episodes: i32,
    ) {
        if subject_id <= 0 || (episode <= 0.0 && source_episode <= 0) {
            return;
        }
        let spec = LoadSpec {
            subject_id,
            episode_id,
            episode: if episode.is_finite() {
                episode.max(0.0)
            } else {
                0.0
            },
            source_episode,
            episode_type,
            subject_title: subject_title.to_string(),
            episode_label: episode_label.to_string(),
            titles: parse_titles(&titles_json.to_string()),
            year: optional_positive(year),
            total_episodes: optional_positive(total_episodes),
        };
        let key = spec.key();
        let manual_key = spec.manual_key();
        let layout_revision = self.as_ref().rust().layout_revision;
        let changed = {
            let mut rust = self.as_mut().rust_mut();
            if rust.context_key == key && rust.context.is_some() {
                false
            } else {
                rust.context_key = key;
                rust.subject_title = QString::from(spec.subject_title.as_str());
                rust.context = Some(spec);
                rust.outcomes.clear();
                rust.pending.clear();
                rust.context_generation = rust.context_generation.wrapping_add(1);
                rust.clear_result();
                rust.reset_title_search();
                rust.update_title_match_label();
                let manual = rust
                    .manual_matches
                    .get(&manual_key)
                    .cloned()
                    .unwrap_or_default();
                rust.manual_ref = QString::from(manual.as_str());
                if rust.enabled {
                    rust.refresh_display(true);
                } else {
                    rust.status = QString::from("弹幕已关闭");
                }
                true
            }
        };
        if changed {
            self.as_mut().notify();
            self.as_mut().notify_layout_if_changed(layout_revision);
        }
    }

    pub fn reload(mut self: Pin<&mut Self>) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.context.is_none() || !rust.enabled {
                return;
            }
            let sources = rust.enabled_sources();
            for source in &sources {
                rust.invalidate_source(*source);
            }
            if sources.is_empty() {
                rust.refresh_display(true);
            } else {
                for source in &sources {
                    rust.start_fetch(*source, true);
                }
                rust.apply_display(&sources, false);
            }
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn clear(mut self: Pin<&mut Self>) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            rust.context = None;
            rust.context_key.clear();
            rust.outcomes.clear();
            rust.pending.clear();
            rust.context_generation = rust.context_generation.wrapping_add(1);
            rust.clear_result();
            rust.status = QString::default();
            rust.manual_ref = QString::default();
            rust.subject_title = QString::default();
            rust.reset_title_search();
            rust.title_match_label = QString::default();
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn set_enabled(mut self: Pin<&mut Self>, enabled: bool) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.enabled == enabled {
                return;
            }
            rust.enabled = enabled;
            rust.persist();
            if enabled {
                if rust.context.is_some() {
                    rust.refresh_display(true);
                } else {
                    rust.status = QString::from(rust.idle_status());
                }
            } else {
                rust.loading = false;
                rust.error = QString::default();
                rust.status = QString::from("弹幕已关闭");
            }
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn set_bilibili_enabled(mut self: Pin<&mut Self>, enabled: bool) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            rust.set_source_enabled(DanmakuSource::Bilibili, enabled);
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn set_bahamut_enabled(mut self: Pin<&mut Self>, enabled: bool) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            rust.set_source_enabled(DanmakuSource::Bahamut, enabled);
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn set_offset_ms(mut self: Pin<&mut Self>, value: i32) {
        {
            let mut rust = self.as_mut().rust_mut();
            let value = value.clamp(-60_000, 60_000);
            if rust.offset_ms == value {
                return;
            }
            rust.offset_ms = value;
            rust.persist();
        }
        self.as_mut().notify();
    }

    pub fn set_font_size(mut self: Pin<&mut Self>, value: i32) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            let value = value.clamp(16, 64);
            if rust.font_size == value {
                return;
            }
            rust.font_size = value;
            rust.persist();
            rust.rebuild_layout();
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn set_opacity(mut self: Pin<&mut Self>, value: i32) {
        {
            let mut rust = self.as_mut().rust_mut();
            let value = value.clamp(10, 100);
            if rust.opacity == value {
                return;
            }
            rust.opacity = value;
            rust.persist();
        }
        self.as_mut().notify();
    }

    pub fn set_area_percent(mut self: Pin<&mut Self>, value: i32) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            let value = value.clamp(10, 100);
            if rust.area_percent == value {
                return;
            }
            rust.area_percent = value;
            rust.persist();
            rust.rebuild_layout();
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn set_scroll_seconds(mut self: Pin<&mut Self>, value: i32) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            let value = value.clamp(MIN_SCROLL_SECONDS, MAX_SCROLL_SECONDS);
            if rust.scroll_seconds == value {
                return;
            }
            rust.scroll_seconds = value;
            rust.persist();
            rust.rebuild_layout();
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn set_blocked_words(mut self: Pin<&mut Self>, value: QString) {
        let text: String = value.to_string().chars().take(2000).collect();
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.blocked_words.to_string() == text {
                return;
            }
            rust.blocked_words = QString::from(text.as_str());
            rust.persist();
            rust.rebuild_layout();
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn set_layout_viewport(
        mut self: Pin<&mut Self>,
        width: f64,
        height: f64,
        top_inset: f64,
        bottom_inset: f64,
    ) {
        let width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        let height = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        let top_inset = if top_inset.is_finite() {
            top_inset.max(0.0)
        } else {
            0.0
        };
        let bottom_inset = if bottom_inset.is_finite() {
            bottom_inset.max(0.0)
        } else {
            0.0
        };
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            if (rust.layout_width - width).abs() < 0.01
                && (rust.layout_height - height).abs() < 0.01
                && (rust.layout_top_inset - top_inset).abs() < 0.01
                && (rust.layout_bottom_inset - bottom_inset).abs() < 0.01
            {
                return;
            }
            rust.layout_width = width;
            rust.layout_height = height;
            rust.layout_top_inset = top_inset;
            rust.layout_bottom_inset = bottom_inset;
            rust.rebuild_layout();
        }
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn set_manual_ref(mut self: Pin<&mut Self>, value: QString) {
        let text: String = value.to_string().trim().chars().take(500).collect();
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            let old_text = rust.manual_ref.to_string();
            if old_text == text {
                return;
            }
            rust.manual_ref = QString::from(text.as_str());
            if rust.context.is_none() {
                rust.error = if text.is_empty() {
                    QString::default()
                } else {
                    QString::from("尚未开始播放，无法按集保存手动匹配")
                };
                return;
            }
            if let Some(key) = rust.manual_key() {
                if text.is_empty() {
                    rust.manual_matches.remove(&key);
                } else {
                    rust.manual_matches.insert(key, text.clone());
                }
                rust.persist();
            }
            if rust.context.is_some() {
                // 手动匹配只影响对应来源；有其他已加载来源时先显示其余来源，
                // 否则保留旧画面直到新结果到达。
                let mut affected = affected_manual_sources(&old_text);
                for source in affected_manual_sources(&text) {
                    if !affected.contains(&source) {
                        affected.push(source);
                    }
                }
                for source in affected {
                    rust.invalidate_source(source);
                }
                if rust.enabled {
                    rust.refresh_display(false);
                } else {
                    rust.loading = false;
                }
            }
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn search_titles(mut self: Pin<&mut Self>, query: QString) {
        let keyword: String = query.to_string().trim().chars().take(200).collect();
        let spawn = {
            let mut rust = self.as_mut().rust_mut();
            if rust.context.is_none() {
                rust.reset_title_search();
                rust.title_search_error = QString::from("尚未开始播放，无法搜索候选标题");
                None
            } else if keyword.is_empty() {
                rust.reset_title_search();
                rust.title_search_error = QString::from("请输入要搜索的标题");
                None
            } else if let Some(preference) = rust.source_preference() {
                rust.next_title_search_id = rust.next_title_search_id.wrapping_add(1);
                let id = rust.next_title_search_id;
                rust.active_title_search = Some(id);
                rust.title_search_busy = true;
                rust.title_search_error = QString::default();
                rust.title_candidates_json = QString::from("[]");
                let context_generation = rust.context_generation;
                let titles = rust
                    .context
                    .as_ref()
                    .map(|spec| spec.titles.clone())
                    .unwrap_or_default();
                Some((
                    id,
                    context_generation,
                    preference,
                    titles,
                    Arc::clone(&rust.title_events),
                ))
            } else {
                rust.reset_title_search();
                rust.title_search_error = QString::from("请先开启至少一个弹幕来源");
                None
            }
        };
        if let Some((id, context_generation, preference, titles, events)) = spawn {
            let spawned = std::thread::Builder::new()
                .name("mocchi-danmaku-titles".to_owned())
                .spawn(move || {
                    let result = mocchi_danmaku::Client::new()
                        .search_titles_for_context(&keyword, &titles, preference)
                        .map_err(|error| error.message());
                    if let Ok(mut queue) = events.lock() {
                        queue.push(TitleSearchEvent {
                            id,
                            context_generation,
                            result,
                        });
                    }
                });
            if spawned.is_err() {
                let mut rust = self.as_mut().rust_mut();
                if rust.active_title_search == Some(id) {
                    rust.active_title_search = None;
                    rust.title_search_busy = false;
                    rust.title_search_error = QString::from("无法启动标题搜索");
                }
            }
        }
        self.as_mut().notify();
    }

    pub fn select_title(mut self: Pin<&mut Self>, id: i32, source_key: QString, title: QString) {
        let Some(source) = parse_source_key(&source_key.to_string()) else {
            return;
        };
        if id <= 0 {
            return;
        }
        let title: String = title.to_string().trim().chars().take(200).collect();
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            let Some(spec) = rust.context.clone() else {
                return;
            };
            let key = title_match_key(spec.subject_id, source);
            rust.title_matches.insert(
                key,
                TitleMatch {
                    id: id as u64,
                    title,
                },
            );
            let old_manual = rust.manual_ref.to_string();
            let clear_manual = match manual_source(&old_manual) {
                None => true,
                Some(detected) => detected == source,
            };
            let mut affected = vec![source];
            if clear_manual {
                rust.manual_ref = QString::default();
                if let Some(manual_key) = rust.manual_key() {
                    rust.manual_matches.remove(&manual_key);
                }
                for affected_source in affected_manual_sources(&old_manual) {
                    if !affected.contains(&affected_source) {
                        affected.push(affected_source);
                    }
                }
            }
            rust.persist();
            for affected_source in affected {
                rust.invalidate_source(affected_source);
            }
            rust.reset_title_search();
            rust.update_title_match_label();
            if rust.enabled {
                rust.refresh_display(false);
            } else {
                rust.loading = false;
            }
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn clear_title_match(mut self: Pin<&mut Self>) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            let Some(spec) = rust.context.clone() else {
                return;
            };
            let prefix = format!("{}:", spec.subject_id);
            let mut affected = Vec::new();
            for source in [DanmakuSource::Bilibili, DanmakuSource::Bahamut] {
                let key = title_match_key(spec.subject_id, source);
                if rust.title_matches.remove(&key).is_some() {
                    affected.push(source);
                }
            }
            rust.title_matches
                .retain(|key, _| !key.starts_with(&prefix));
            rust.persist();
            for source in affected {
                rust.invalidate_source(source);
            }
            rust.reset_title_search();
            rust.update_title_match_label();
            if rust.enabled {
                rust.refresh_display(false);
            } else {
                rust.loading = false;
            }
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn load_synthetic(
        mut self: Pin<&mut Self>,
        target_active: i32,
        span_seconds: f64,
        seed: i32,
    ) {
        let layout_revision = self.as_ref().rust().layout_revision;
        {
            let mut rust = self.as_mut().rust_mut();
            let comments = if target_active <= 0 {
                Vec::new()
            } else {
                rust.synthetic_comments(target_active, span_seconds, seed as u32)
            };
            let json = serde_json::to_string(&comments).unwrap_or_else(|_| "[]".to_owned());
            rust.comments_json = QString::from(json.as_str());
            rust.comment_count = comments.len() as i32;
            rust.bilibili_count = rust.comment_count;
            rust.bahamut_count = 0;
            rust.rendered_comments = comments;
            rust.status = QString::from("合成弹幕基准数据");
            rust.error = QString::default();
            rust.loading = false;
            rust.rebuild_layout();
        }
        self.as_mut().notify();
        self.as_mut().notify_layout_if_changed(layout_revision);
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let (events, title_events) = {
            let this = self.as_ref();
            let rust = this.rust();
            let mut queue = rust
                .events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let events = std::mem::take(&mut *queue);
            let mut title_queue = rust
                .title_events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let title_events = std::mem::take(&mut *title_queue);
            (events, title_events)
        };
        if events.is_empty() && title_events.is_empty() {
            return;
        }
        let layout_revision = self.as_ref().rust().layout_revision;
        let mut changed = false;
        {
            let mut rust = self.as_mut().rust_mut();
            for event in events {
                changed |= rust.handle_event(event);
            }
            for event in title_events {
                changed |= rust.handle_title_event(event);
            }
        }
        if changed {
            self.as_mut().notify();
            self.as_mut().notify_layout_if_changed(layout_revision);
        }
    }

    pub fn shutdown(self: &Self) {
        if let Ok(mut queue) = self.events.lock() {
            queue.clear();
        }
        if let Ok(mut queue) = self.title_events.lock() {
            queue.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_source_detection() {
        assert_eq!(manual_source("ss46089"), Some(DanmakuSource::Bilibili));
        assert_eq!(
            manual_source("https://www.bilibili.com/bangumi/play/ss46089"),
            Some(DanmakuSource::Bilibili)
        );
        assert_eq!(manual_source("baha:35242"), Some(DanmakuSource::Bahamut));
        assert_eq!(
            manual_source("https://ani.gamer.com.tw/animeVideo.php?sn=35242"),
            Some(DanmakuSource::Bahamut)
        );
        assert_eq!(manual_source("35242"), Some(DanmakuSource::Bahamut));
        assert_eq!(manual_source("0"), None);
    }

    #[test]
    fn manual_match_only_applies_to_its_source() {
        assert_eq!(
            manual_for_source("ss46089", DanmakuSource::Bilibili).as_deref(),
            Some("ss46089")
        );
        assert_eq!(manual_for_source("ss46089", DanmakuSource::Bahamut), None);
        assert_eq!(
            manual_for_source("baha:35242", DanmakuSource::Bahamut).as_deref(),
            Some("baha:35242")
        );
        assert_eq!(
            manual_for_source("baha:35242", DanmakuSource::Bilibili),
            None
        );
        assert_eq!(
            manual_for_source("35242", DanmakuSource::Bahamut).as_deref(),
            Some("35242")
        );
        assert_eq!(manual_for_source("35242", DanmakuSource::Bilibili), None);
    }

    #[test]
    fn title_match_keys_are_scoped_by_subject_and_source() {
        assert_eq!(
            title_match_key(400602, DanmakuSource::Bilibili),
            "400602:bilibili"
        );
        assert_eq!(
            title_match_key(400602, DanmakuSource::Bahamut),
            "400602:bahamut"
        );
        assert_ne!(
            title_match_key(400602, DanmakuSource::Bilibili),
            title_match_key(4006020, DanmakuSource::Bilibili)
        );
    }

    fn test_comment(time_ms: u32, mode: DanmakuMode, text: &str) -> DanmakuComment {
        DanmakuComment {
            time_ms,
            mode,
            color: "#FFFFFF".to_owned(),
            text: text.to_owned(),
        }
    }

    fn test_batch(
        source: DanmakuSource,
        title: &str,
        episode_label: &str,
        comments: Vec<DanmakuComment>,
    ) -> DanmakuBatch {
        DanmakuBatch {
            source,
            source_label: source.label().to_owned(),
            title: title.to_owned(),
            episode_label: episode_label.to_owned(),
            match_ref: format!("{}:1", source.key()),
            comments,
            fetched_at: 1,
        }
    }

    #[test]
    fn merge_batches_concatenates_sources_and_dedupes_across_them() {
        let bilibili = test_batch(
            DanmakuSource::Bilibili,
            "葬送的芙莉莲",
            "第 1 集",
            vec![
                test_comment(1_000, DanmakuMode::Scroll, "好看"),
                test_comment(2_000, DanmakuMode::Top, "名场面"),
                test_comment(2_000, DanmakuMode::Top, "名场面"),
            ],
        );
        let bahamut = test_batch(
            DanmakuSource::Bahamut,
            "葬送的芙莉蓮",
            "第 1 集",
            vec![
                test_comment(2_000, DanmakuMode::Top, "名场面"),
                test_comment(1_000, DanmakuMode::Scroll, "好看"),
                test_comment(3_000, DanmakuMode::Bottom, "結束了"),
            ],
        );
        let merged = merge_batches(&[&bilibili, &bahamut]);
        assert_eq!(
            merged
                .comments
                .iter()
                .map(|comment| comment.text.as_str())
                .collect::<Vec<_>>(),
            vec!["好看", "名场面", "名场面", "結束了"]
        );
        assert_eq!(
            merged.counts,
            vec![(DanmakuSource::Bilibili, 3), (DanmakuSource::Bahamut, 1)]
        );
        assert_eq!(merged.source_label, "Bilibili + 巴哈姆特動畫瘋");
        assert_eq!(merged.title, "葬送的芙莉莲 / 葬送的芙莉蓮");
        assert_eq!(merged.episode_label, "第 1 集");
    }

    #[test]
    fn merge_batches_handles_single_and_empty_sources() {
        let bilibili = test_batch(
            DanmakuSource::Bilibili,
            "作品",
            "第 2 集",
            vec![test_comment(1_000, DanmakuMode::Scroll, "a")],
        );
        let merged = merge_batches(&[&bilibili]);
        assert_eq!(merged.comments.len(), 1);
        assert_eq!(merged.source_label, "Bilibili");
        assert_eq!(merged.title, "作品");
        assert_eq!(merged.episode_label, "第 2 集");

        let empty = merge_batches(&[]);
        assert!(empty.comments.is_empty());
        assert_eq!(empty.source_label, "");
        assert!(empty.counts.is_empty());
    }

    #[test]
    fn source_counts_map_retained_comments_to_sources() {
        assert_eq!(
            source_counts(&[(DanmakuSource::Bilibili, 3), (DanmakuSource::Bahamut, 0)]),
            (3, 0)
        );
        assert_eq!(source_counts(&[(DanmakuSource::Bahamut, 57)]), (0, 57));
        assert_eq!(source_counts(&[]), (0, 0));
    }

    #[test]
    fn automatic_absence_errors_are_hidden_without_hiding_real_failures() {
        let suppressed = SourceFailure::from_error(
            DanmakuError::NotFound("Bilibili 没有找到匹配的作品".to_owned()),
            true,
        );
        let empty = SourceFailure::from_error(
            DanmakuError::Empty("Bilibili 这一集暂无可显示的弹幕".to_owned()),
            true,
        );
        let manual = SourceFailure::from_error(
            DanmakuError::NotFound("无法识别 B 站匹配内容".to_owned()),
            false,
        );
        let network = SourceFailure::from_error(DanmakuError::Network("timeout".to_owned()), true);

        assert!(suppressed.suppressed);
        assert!(empty.suppressed);
        assert!(!manual.suppressed);
        assert!(!network.suppressed);
        assert_eq!(
            format_visible_source_errors(
                &[
                    (DanmakuSource::Bilibili, suppressed),
                    (DanmakuSource::Bahamut, network)
                ],
                2
            ),
            "巴哈姆特：弹幕服务连接失败：timeout"
        );
        assert_eq!(
            format_visible_source_errors(&[(DanmakuSource::Bilibili, manual)], 2),
            "Bilibili：无法识别 B 站匹配内容"
        );
    }

    #[test]
    fn source_selection_maps_to_keys_and_manual_invalidation() {
        assert_eq!(source_key(true, true), "auto");
        assert_eq!(source_key(true, false), "bilibili");
        assert_eq!(source_key(false, true), "bahamut");
        assert_eq!(source_key(false, false), "none");
        assert_eq!(parse_source_key("bilibili"), Some(DanmakuSource::Bilibili));
        assert_eq!(parse_source_key("baha"), Some(DanmakuSource::Bahamut));
        assert_eq!(parse_source_key("auto"), None);

        assert!(affected_manual_sources("").is_empty());
        assert_eq!(
            affected_manual_sources("ss46089"),
            vec![DanmakuSource::Bilibili]
        );
        assert_eq!(
            affected_manual_sources("baha:35242"),
            vec![DanmakuSource::Bahamut]
        );
        assert_eq!(
            affected_manual_sources("35242"),
            vec![DanmakuSource::Bahamut]
        );
        assert_eq!(
            affected_manual_sources("abc"),
            vec![DanmakuSource::Bilibili, DanmakuSource::Bahamut]
        );
    }

    #[test]
    fn aggregate_status_and_error_text() {
        assert_eq!(empty_status(&[], true, 0), "未启用任何弹幕来源");
        assert_eq!(
            empty_status(&[DanmakuSource::Bilibili], true, 0),
            "正在匹配弹幕…"
        );
        assert_eq!(
            empty_status(&[DanmakuSource::Bilibili, DanmakuSource::Bahamut], false, 2),
            "弹幕加载失败"
        );
        assert_eq!(
            loaded_status(
                &[DanmakuSource::Bilibili, DanmakuSource::Bahamut],
                &[(DanmakuSource::Bilibili, 3), (DanmakuSource::Bahamut, 1)],
                4,
                false
            ),
            "已加载 4 条弹幕（Bilibili 3 · 巴哈姆特 1）"
        );
        assert_eq!(
            loaded_status(
                &[DanmakuSource::Bilibili, DanmakuSource::Bahamut],
                &[(DanmakuSource::Bilibili, 3)],
                3,
                true
            ),
            "已加载 3 条弹幕（Bilibili 3），正在加载其他来源…"
        );
        assert_eq!(
            loaded_status(
                &[DanmakuSource::Bilibili],
                &[(DanmakuSource::Bilibili, 2)],
                2,
                false
            ),
            "已加载 2 条弹幕"
        );

        assert_eq!(format_source_errors(&[], 2), "");
        assert_eq!(
            format_source_errors(&[(DanmakuSource::Bilibili, "失败".to_owned())], 1),
            "失败"
        );
        assert_eq!(
            format_source_errors(
                &[
                    (
                        DanmakuSource::Bilibili,
                        "Bilibili 这一集暂无可显示的弹幕".to_owned()
                    ),
                    (
                        DanmakuSource::Bahamut,
                        "弹幕服务连接失败：timeout".to_owned()
                    )
                ],
                2
            ),
            "Bilibili 这一集暂无可显示的弹幕；巴哈姆特：弹幕服务连接失败：timeout"
        );
    }
}
