use crate::model::{DanmakuComment, DanmakuMode};

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutConfig {
    pub width: f32,
    pub height: f32,
    pub font_size: i32,
    pub area_percent: i32,
    pub scroll_seconds: i32,
    pub top_inset: f32,
    pub bottom_inset: f32,
    pub blocked_words: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutItem {
    pub start_ms: u32,
    pub end_ms: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub font_px: f32,
    pub speed_px_s: f32,
    pub color_rgb: u32,
    pub mode: DanmakuMode,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DanmakuLayout {
    pub width: f32,
    pub height: f32,
    pub font_px: f32,
    pub items: Vec<LayoutItem>,
}

fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn finite_f32(value: f64, fallback: f32) -> f32 {
    if value.is_finite() {
        value as f32
    } else {
        fallback
    }
}

fn truncate_utf16(text: &str, max_units: usize) -> &str {
    let mut units = 0usize;
    for (index, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > max_units {
            return &text[..index];
        }
    }
    text
}

fn parse_color(value: &str) -> u32 {
    if value.len() == 7
        && value.starts_with('#')
        && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
    {
        u32::from_str_radix(&value[1..], 16).unwrap_or(0xFF_FFFF)
    } else {
        0xFF_FFFF
    }
}

fn blocked_words(value: &str) -> Vec<String> {
    value
        .split(|ch| matches!(ch, '\n' | ',' | '，'))
        .map(|word| word.trim().to_lowercase())
        .filter(|word| !word.is_empty())
        .collect()
}

fn is_blocked(text: &str, words: &[String]) -> bool {
    if words.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    words.iter().any(|word| lower.contains(word))
}

fn end_ms(start_ms: u32, start_s: f64, duration_s: f64) -> u32 {
    let end = (start_s + duration_s).max(0.0) * 1000.0;
    if !end.is_finite() {
        return u32::MAX;
    }
    if end >= u32::MAX as f64 {
        return u32::MAX;
    }
    if end <= start_ms as f64 {
        return start_ms;
    }
    js_round(end) as u32
}

/// 按当前 QML 叠加层的轨道规则预处理弹幕。
///
/// `measure` 接收文本与像素字号并返回真实字体宽度；布局本身不依赖 Qt。
pub fn build_layout(
    comments: &[DanmakuComment],
    config: &LayoutConfig,
    measure: &mut dyn FnMut(&str, f32) -> f32,
) -> DanmakuLayout {
    let width = config.width as f64;
    let height = config.height as f64;
    if !width.is_finite() || !height.is_finite() || width <= 1.0 || height <= 1.0 {
        return DanmakuLayout {
            width: config.width,
            height: config.height,
            font_px: 0.0,
            items: Vec::new(),
        };
    }

    let base_px = 12.0_f64.max(js_round(config.font_size as f64 * height / 1080.0));
    let lane_h = 18.0_f64.max(js_round(base_px * 1.42));
    let top = (config.top_inset as f64).max(0.0);
    let bottom = (config.bottom_inset as f64).max(0.0);
    let available = lane_h.max((height - top - bottom).floor());
    let area_percent = (config.area_percent as f64).clamp(10.0, 100.0);
    let scroll_area = lane_h.max((available * area_percent / 100.0).floor());
    let scroll_lanes = 1usize.max((scroll_area / lane_h).floor() as usize);
    let static_area = lane_h.max(available.min(height * 0.36).floor());
    let static_lanes = 1usize.max((static_area / lane_h).floor() as usize);
    let speed = width.max(80.0) / (config.scroll_seconds as f64).max(3.0);
    let gap = 8.0_f64.max(js_round(base_px * 0.55));
    const STATIC_SECONDS: f64 = 4.5;

    let words = blocked_words(&config.blocked_words);
    let mut scroll_last_start = vec![-1_000_000.0_f64; scroll_lanes];
    let mut scroll_last_width = vec![0.0_f64; scroll_lanes];
    let mut top_end = vec![-1_000_000.0_f64; static_lanes];
    let mut bottom_end = vec![-1_000_000.0_f64; static_lanes];

    let mut sorted: Vec<&DanmakuComment> = comments.iter().collect();
    sorted.sort_by_key(|comment| comment.time_ms);

    let mut items = Vec::new();
    for comment in sorted {
        let start_s = comment.time_ms as f64 / 1000.0;
        let trimmed = comment.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let text = truncate_utf16(trimmed, 120);
        if is_blocked(text, &words) {
            continue;
        }
        let measured = measure(text, base_px as f32) as f64;
        let text_width = if measured.is_finite() {
            measured.max(0.0)
        } else {
            0.0
        };
        let color_rgb = parse_color(&comment.color);

        match comment.mode {
            DanmakuMode::Top | DanmakuMode::Bottom => {
                let ends = if comment.mode == DanmakuMode::Top {
                    &mut top_end
                } else {
                    &mut bottom_end
                };
                let Some(lane) = ends.iter().position(|end| start_s >= *end) else {
                    continue;
                };
                ends[lane] = start_s + STATIC_SECONDS;
                let y = if comment.mode == DanmakuMode::Top {
                    top + lane as f64 * lane_h
                } else {
                    height - bottom - (lane + 1) as f64 * lane_h
                };
                items.push(LayoutItem {
                    start_ms: comment.time_ms,
                    end_ms: end_ms(comment.time_ms, start_s, STATIC_SECONDS),
                    x: finite_f32(((width - text_width) / 2.0).max(0.0), 0.0),
                    y: finite_f32(y, 0.0),
                    width: finite_f32(text_width, 0.0),
                    font_px: finite_f32(base_px, 12.0),
                    speed_px_s: 0.0,
                    color_rgb,
                    mode: comment.mode,
                    text: text.to_owned(),
                });
            }
            DanmakuMode::Scroll => {
                let Some(lane) = (0..scroll_lanes).find(|lane| {
                    (start_s - scroll_last_start[*lane]) * speed >= scroll_last_width[*lane] + gap
                }) else {
                    continue;
                };
                scroll_last_start[lane] = start_s;
                scroll_last_width[lane] = text_width;
                let duration = (width + text_width) / speed;
                items.push(LayoutItem {
                    start_ms: comment.time_ms,
                    end_ms: end_ms(comment.time_ms, start_s, duration),
                    x: 0.0,
                    y: finite_f32(top + lane as f64 * lane_h, 0.0),
                    width: finite_f32(text_width, 0.0),
                    font_px: finite_f32(base_px, 12.0),
                    speed_px_s: finite_f32(speed, 0.0),
                    color_rgb,
                    mode: DanmakuMode::Scroll,
                    text: text.to_owned(),
                });
            }
        }
    }

    DanmakuLayout {
        width: config.width,
        height: config.height,
        font_px: finite_f32(base_px, 12.0),
        items,
    }
}

fn push_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_f32(bytes: &mut Vec<u8>, value: f32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn mode_byte(mode: DanmakuMode) -> u8 {
    match mode {
        DanmakuMode::Scroll => 0,
        DanmakuMode::Top => 1,
        DanmakuMode::Bottom => 2,
    }
}

/// 输出给 C++ 渲染层的紧凑二进制快照。
pub fn encode_layout_snapshot(layout: &DanmakuLayout, revision: u32) -> Vec<u8> {
    const HEADER_BYTES: usize = 32;
    const ITEM_BYTES: usize = 44;

    let item_count = u32::try_from(layout.items.len()).expect("layout item count exceeds u32");
    let text_bytes: usize = layout.items.iter().map(|item| item.text.len()).sum();
    let text_bytes_u32 = u32::try_from(text_bytes).expect("layout text bytes exceed u32");
    let mut bytes = Vec::with_capacity(HEADER_BYTES + layout.items.len() * ITEM_BYTES + text_bytes);

    bytes.extend_from_slice(b"DMK1");
    push_u16(&mut bytes, 1);
    push_u16(&mut bytes, 0);
    push_u32(&mut bytes, revision);
    push_f32(&mut bytes, layout.width);
    push_f32(&mut bytes, layout.height);
    push_f32(&mut bytes, layout.font_px);
    push_u32(&mut bytes, item_count);
    push_u32(&mut bytes, text_bytes_u32);

    let mut text_offset = 0usize;
    for item in &layout.items {
        let text_len = u32::try_from(item.text.len()).expect("layout item text exceeds u32");
        let offset = u32::try_from(text_offset).expect("layout text offset exceeds u32");
        push_u32(&mut bytes, item.start_ms);
        push_u32(&mut bytes, item.end_ms);
        push_f32(&mut bytes, item.x);
        push_f32(&mut bytes, item.y);
        push_f32(&mut bytes, item.width);
        push_f32(&mut bytes, item.font_px);
        push_f32(&mut bytes, item.speed_px_s);
        push_u32(&mut bytes, offset);
        push_u32(&mut bytes, text_len);
        push_u32(&mut bytes, item.color_rgb & 0x00FF_FFFF);
        bytes.push(mode_byte(item.mode));
        bytes.extend_from_slice(&[0, 0, 0]);
        text_offset += item.text.len();
    }
    for item in &layout.items {
        bytes.extend_from_slice(item.text.as_bytes());
    }

    debug_assert_eq!(
        bytes.len(),
        HEADER_BYTES + layout.items.len() * ITEM_BYTES + text_bytes
    );
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(time_ms: u32, mode: DanmakuMode, color: &str, text: &str) -> DanmakuComment {
        DanmakuComment {
            time_ms,
            mode,
            color: color.to_owned(),
            text: text.to_owned(),
        }
    }

    fn config(width: f32, height: f32) -> LayoutConfig {
        LayoutConfig {
            width,
            height,
            font_size: 34,
            area_percent: 100,
            scroll_seconds: 8,
            top_inset: 0.0,
            bottom_inset: 0.0,
            blocked_words: String::new(),
        }
    }

    fn u32_at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    fn f32_at(bytes: &[u8], offset: usize) -> f32 {
        f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn scroll_lanes_avoid_overlap_and_drop_overflow() {
        let mut cfg = config(1000.0, 1080.0);
        cfg.area_percent = 10;
        // basePx = 34, laneH = round(48.28) = 48, scrollArea = 108 => 2 lanes。
        // speed = 1000 / 8 = 125 px/s, gap = round(18.7) = 19, width = 81 => 间隔 0.8s。
        let comments = vec![
            comment(0, DanmakuMode::Scroll, "#FFFFFF", "first"),
            comment(100, DanmakuMode::Scroll, "#FFFFFF", "second"),
            comment(200, DanmakuMode::Scroll, "#FFFFFF", "dropped"),
            comment(800, DanmakuMode::Scroll, "#FFFFFF", "reuse"),
        ];
        let mut measured = Vec::new();
        let layout = build_layout(&comments, &cfg, &mut |text, px| {
            measured.push((text.to_owned(), px));
            81.0
        });

        assert_eq!(layout.font_px, 34.0);
        assert_eq!(measured.len(), 4);
        assert!(measured.iter().all(|(_, px)| *px == 34.0));
        assert_eq!(layout.items.len(), 3);
        assert_eq!(layout.items[0].text, "first");
        assert_eq!(layout.items[0].y, 0.0);
        assert_eq!(layout.items[0].x, 0.0);
        assert_eq!(layout.items[0].speed_px_s, 125.0);
        assert_eq!(layout.items[0].end_ms, 8648);
        assert_eq!(layout.items[1].text, "second");
        assert_eq!(layout.items[1].y, 48.0);
        assert_eq!(layout.items[1].end_ms, 8748);
        assert_eq!(layout.items[2].text, "reuse");
        assert_eq!(layout.items[2].start_ms, 800);
        assert_eq!(layout.items[2].y, 0.0);
    }

    #[test]
    fn top_and_bottom_use_independent_static_lanes() {
        let mut cfg = config(400.0, 200.0);
        cfg.top_inset = 10.0;
        cfg.bottom_inset = 20.0;
        // basePx = max(12, round(34 * 200 / 1080)) = 12, laneH = 18,
        // staticArea = floor(min(170, 72)) = 72 => 4 lanes。
        let comments = vec![
            comment(0, DanmakuMode::Top, "#FFFFFF", "top1"),
            comment(0, DanmakuMode::Top, "#FFFFFF", "top2"),
            comment(0, DanmakuMode::Bottom, "#FFFFFF", "bottom1"),
            comment(0, DanmakuMode::Bottom, "#FFFFFF", "bottom2"),
            comment(0, DanmakuMode::Top, "#FFFFFF", "top3"),
            comment(0, DanmakuMode::Top, "#FFFFFF", "top4"),
            comment(0, DanmakuMode::Top, "#FFFFFF", "top5"),
            comment(4500, DanmakuMode::Top, "#FFFFFF", "top-reuse"),
        ];
        let layout = build_layout(&comments, &cfg, &mut |_, _| 100.0);

        assert_eq!(layout.font_px, 12.0);
        assert_eq!(layout.items.len(), 7);
        let top_items: Vec<_> = layout
            .items
            .iter()
            .filter(|item| item.mode == DanmakuMode::Top)
            .collect();
        let bottom_items: Vec<_> = layout
            .items
            .iter()
            .filter(|item| item.mode == DanmakuMode::Bottom)
            .collect();
        assert_eq!(top_items.len(), 5);
        assert_eq!(bottom_items.len(), 2);
        assert_eq!(top_items[0].y, 10.0);
        assert_eq!(top_items[1].y, 28.0);
        assert_eq!(top_items[2].y, 46.0);
        assert_eq!(top_items[0].x, 150.0);
        assert_eq!(top_items[0].end_ms, 4500);
        assert_eq!(top_items[3].text, "top4");
        assert_eq!(top_items[3].y, 64.0);
        assert_eq!(top_items[4].text, "top-reuse");
        assert_eq!(top_items[4].y, 10.0);
        assert_eq!(top_items[4].end_ms, 9000);
        assert_eq!(bottom_items[0].y, 162.0);
        assert_eq!(bottom_items[1].y, 144.0);
        assert!(layout.items.iter().all(|item| item.speed_px_s == 0.0));
    }

    #[test]
    fn filters_text_color_and_blocked_words_after_truncation() {
        let mut cfg = config(1000.0, 4000.0);
        cfg.blocked_words = " BAD , BlockMe，other\n ".to_owned();
        let long = "x".repeat(130);
        let blocked_after_cut = format!("{}BAD", "a".repeat(120));
        let suffix_blocked_before_cut = format!("{}BAD", "a".repeat(119));
        let comments = vec![
            comment(0, DanmakuMode::Scroll, "#aBc123", "  hello  "),
            comment(10_000, DanmakuMode::Scroll, "#123456", "bad word"),
            comment(20_000, DanmakuMode::Scroll, "#123456", "blockme here"),
            comment(30_000, DanmakuMode::Scroll, "red", "invalid color"),
            comment(40_000, DanmakuMode::Scroll, "#123456", "   "),
            comment(50_000, DanmakuMode::Scroll, "#fedcba", &long),
            comment(60_000, DanmakuMode::Scroll, "#010203", &blocked_after_cut),
            comment(
                70_000,
                DanmakuMode::Scroll,
                "#010203",
                &suffix_blocked_before_cut,
            ),
        ];
        let layout = build_layout(&comments, &cfg, &mut |_, _| 100.0);

        assert_eq!(layout.items.len(), 5);
        assert_eq!(layout.items[0].text, "hello");
        assert_eq!(layout.items[0].color_rgb, 0xABC123);
        assert_eq!(layout.items[1].text, "invalid color");
        assert_eq!(layout.items[1].color_rgb, 0xFFFFFF);
        assert_eq!(layout.items[2].text, "x".repeat(120));
        assert_eq!(layout.items[2].color_rgb, 0xFEDCBA);
        assert_eq!(layout.items[3].text, "a".repeat(120));
        assert_eq!(layout.items[3].color_rgb, 0x010203);
        assert_eq!(layout.items[4].text, format!("{}B", "a".repeat(119)));
        assert_eq!(layout.items[4].color_rgb, 0x010203);
    }

    #[test]
    fn truncates_on_utf16_code_units_without_invalid_utf8() {
        let mut cfg = config(1000.0, 4000.0);
        cfg.area_percent = 100;
        let emoji_60 = "😀".repeat(60);
        let emoji_61 = "😀".repeat(61);
        let boundary = format!("{}😀", "a".repeat(119));
        let comments = vec![
            comment(0, DanmakuMode::Scroll, "#FFFFFF", &emoji_60),
            comment(10_000, DanmakuMode::Scroll, "#FFFFFF", &emoji_61),
            comment(20_000, DanmakuMode::Scroll, "#FFFFFF", &boundary),
        ];
        let layout = build_layout(&comments, &cfg, &mut |_, _| 100.0);

        assert_eq!(layout.items[0].text, emoji_60);
        assert_eq!(layout.items[0].text.encode_utf16().count(), 120);
        assert_eq!(layout.items[1].text, emoji_60);
        assert_eq!(layout.items[1].text.encode_utf16().count(), 120);
        assert_eq!(layout.items[2].text, "a".repeat(119));
        assert_eq!(layout.items[2].text.encode_utf16().count(), 119);
    }

    #[test]
    fn scroll_and_static_positions_and_timing_match_qml() {
        let mut cfg = config(1000.0, 500.0);
        cfg.font_size = 20;
        cfg.scroll_seconds = 5;
        cfg.top_inset = 8.0;
        cfg.bottom_inset = 12.0;
        // basePx = 12, laneH = 18, speed = 200 px/s。
        let comments = vec![
            comment(1000, DanmakuMode::Scroll, "#FFFFFF", "scroll"),
            comment(2000, DanmakuMode::Top, "#FFFFFF", "top"),
            comment(3000, DanmakuMode::Bottom, "#FFFFFF", "bottom"),
        ];
        let layout = build_layout(&comments, &cfg, &mut |_, _| 100.0);

        assert_eq!(layout.items[0].start_ms, 1000);
        assert_eq!(layout.items[0].x, 0.0);
        assert_eq!(layout.items[0].y, 8.0);
        assert_eq!(layout.items[0].speed_px_s, 200.0);
        assert_eq!(layout.items[0].end_ms, 6500);
        assert_eq!(layout.items[1].start_ms, 2000);
        assert_eq!(layout.items[1].x, 450.0);
        assert_eq!(layout.items[1].y, 8.0);
        assert_eq!(layout.items[1].end_ms, 6500);
        assert_eq!(layout.items[2].x, 450.0);
        assert_eq!(layout.items[2].y, 470.0);
        assert_eq!(layout.items[2].end_ms, 7500);
    }

    #[test]
    fn stable_sort_preserves_same_timestamp_order_and_ignores_invalid_viewport() {
        let comments = vec![
            comment(100, DanmakuMode::Top, "#FFFFFF", "a"),
            comment(100, DanmakuMode::Top, "#FFFFFF", "b"),
        ];
        let layout = build_layout(&comments, &config(800.0, 500.0), &mut |_, _| 50.0);
        assert_eq!(layout.items[0].text, "a");
        assert_eq!(layout.items[1].text, "b");

        let empty = build_layout(&comments, &config(1.0, 500.0), &mut |_, _| 50.0);
        assert!(empty.items.is_empty());
        assert_eq!(empty.font_px, 0.0);
    }

    #[test]
    fn snapshot_has_compact_little_endian_layout() {
        let layout = DanmakuLayout {
            width: 1920.0,
            height: 1080.0,
            font_px: 34.0,
            items: vec![
                LayoutItem {
                    start_ms: 100,
                    end_ms: 9500,
                    x: 0.0,
                    y: 64.0,
                    width: 120.5,
                    font_px: 34.0,
                    speed_px_s: 240.0,
                    color_rgb: 0x12_34_56,
                    mode: DanmakuMode::Scroll,
                    text: "你好".to_owned(),
                },
                LayoutItem {
                    start_ms: 200,
                    end_ms: 4700,
                    x: 300.0,
                    y: 10.0,
                    width: 80.0,
                    font_px: 34.0,
                    speed_px_s: 0.0,
                    color_rgb: 0xAB_CDEF,
                    mode: DanmakuMode::Top,
                    text: "AB".to_owned(),
                },
            ],
        };
        let bytes = encode_layout_snapshot(&layout, 0x1122_3344);

        assert_eq!(bytes.len(), 32 + 2 * 44 + 8);
        assert_eq!(&bytes[0..4], b"DMK1");
        assert_eq!(u16::from_le_bytes(bytes[4..6].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(bytes[6..8].try_into().unwrap()), 0);
        assert_eq!(u32_at(&bytes, 8), 0x1122_3344);
        assert_eq!(f32_at(&bytes, 12), 1920.0);
        assert_eq!(f32_at(&bytes, 16), 1080.0);
        assert_eq!(f32_at(&bytes, 20), 34.0);
        assert_eq!(u32_at(&bytes, 24), 2);
        assert_eq!(u32_at(&bytes, 28), 8);

        let item0 = 32;
        assert_eq!(u32_at(&bytes, item0), 100);
        assert_eq!(u32_at(&bytes, item0 + 4), 9500);
        assert_eq!(f32_at(&bytes, item0 + 8), 0.0);
        assert_eq!(f32_at(&bytes, item0 + 12), 64.0);
        assert_eq!(f32_at(&bytes, item0 + 16), 120.5);
        assert_eq!(f32_at(&bytes, item0 + 20), 34.0);
        assert_eq!(f32_at(&bytes, item0 + 24), 240.0);
        assert_eq!(u32_at(&bytes, item0 + 28), 0);
        assert_eq!(u32_at(&bytes, item0 + 32), 6);
        assert_eq!(u32_at(&bytes, item0 + 36), 0x123456);
        assert_eq!(bytes[item0 + 40], 0);
        assert_eq!(&bytes[item0 + 41..item0 + 44], &[0, 0, 0]);

        let item1 = 32 + 44;
        assert_eq!(u32_at(&bytes, item1 + 28), 6);
        assert_eq!(u32_at(&bytes, item1 + 32), 2);
        assert_eq!(u32_at(&bytes, item1 + 36), 0xABCDEF);
        assert_eq!(bytes[item1 + 40], 1);
        assert_eq!(&bytes[item1 + 41..item1 + 44], &[0, 0, 0]);
        assert_eq!(&bytes[32 + 88..], "你好AB".as_bytes());
    }
}
