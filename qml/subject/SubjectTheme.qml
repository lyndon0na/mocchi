import QtQuick

// 详情页页面级主题：以 KTheme（SystemPalette）为底，按封面采样色派生
// 按钮、进度、评分柱、选中态、标签/角标、细边框与页面渐变底。
// 没有封面取色或取色失败时全部回退到基础主题令牌，不改动全局 KTheme。
QtObject {
    id: root

    property var baseTheme: null
    property bool hasCoverColor: false
    property color coverPrimary: "transparent"
    property color coverSecondary: "transparent"

    readonly property bool darkMode: baseTheme ? baseTheme.darkMode : false
    readonly property bool nsfwBlur: baseTheme ? baseTheme.nsfwBlur === true : true

    function clamp01(value) {
        return Math.max(0, Math.min(1, value))
    }

    function soildColor(color) {
        return Qt.rgba(color.r, color.g, color.b, 1)
    }

    function mix(a, b, amount) {
        var t = clamp01(amount)
        return Qt.rgba(a.r + (b.r - a.r) * t,
                       a.g + (b.g - a.g) * t,
                       a.b + (b.b - a.b) * t, 1)
    }

    function alpha(color, amount) {
        return Qt.rgba(color.r, color.g, color.b, clamp01(amount))
    }

    function luminance(color) {
        return 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b
    }

    function harmonize(color, minLum, maxLum) {
        var base = soildColor(color)
        var lum = luminance(base)
        if (lum < minLum) {
            var lift = (minLum - lum) / Math.max(0.0001, 1 - lum)
            return mix(base, Qt.rgba(1, 1, 1, 1), lift)
        }
        if (lum > maxLum) {
            var sink = (lum - maxLum) / Math.max(0.0001, lum)
            return mix(base, Qt.rgba(0, 0, 0, 1), sink)
        }
        return base
    }

    readonly property color _primarySource: hasCoverColor && coverPrimary.a > 0
        ? coverPrimary : (baseTheme ? baseTheme.accent : "#4f8a86")
    readonly property color _secondarySource: hasCoverColor && coverSecondary.a > 0
        ? coverSecondary : (baseTheme ? baseTheme.accent : "#6f5f9b")
    readonly property color _accentBase: harmonize(_primarySource,
        darkMode ? 0.50 : 0.26, darkMode ? 0.72 : 0.44)
    readonly property color _secondaryTuned: harmonize(_secondarySource,
        darkMode ? 0.46 : 0.24, darkMode ? 0.74 : 0.48)
    readonly property color _accentTone: hasCoverColor ? _accentBase : baseTheme.accent
    readonly property color _secondaryTone: hasCoverColor ? _secondaryTuned : baseTheme.accent

    // —— 封面取色映射 ——
    readonly property color accent: _accentTone
    readonly property color accentForeground: hasCoverColor
        ? (luminance(_accentBase) > 0.5
           ? mix(_accentBase, Qt.rgba(0, 0, 0, 1), 0.78)
           : Qt.rgba(1, 1, 1, 1))
        : baseTheme.accentForeground
    readonly property color accentText: hasCoverColor
        ? harmonize(_primarySource, darkMode ? 0.56 : 0.16, darkMode ? 0.82 : 0.34)
        : baseTheme.accentText
    readonly property color accentSoft: hasCoverColor
        ? alpha(_accentBase, darkMode ? 0.22 : 0.12)
        : baseTheme.selected
    readonly property color accentSoftBorder: hasCoverColor
        ? alpha(_accentBase, darkMode ? 0.42 : 0.24)
        : alpha(baseTheme.accent, 0.28)
    readonly property color pageBgTop: hasCoverColor
        ? mix(baseTheme.surface, _primarySource, darkMode ? 0.15 : 0.10)
        : baseTheme.surface
    readonly property color pageBgBottom: hasCoverColor
        ? mix(baseTheme.surface, _secondarySource, darkMode ? 0.13 : 0.08)
        : baseTheme.surface
    readonly property color pageGlowPrimary: hasCoverColor
        ? alpha(_accentBase, darkMode ? 0.22 : 0.10)
        : alpha(baseTheme.accent, darkMode ? 0.10 : 0.05)
    readonly property color pageGlowSecondary: hasCoverColor
        ? alpha(_secondaryTuned, darkMode ? 0.18 : 0.08)
        : alpha(baseTheme.accent, darkMode ? 0.08 : 0.03)
    readonly property color divider: hasCoverColor
        ? alpha(mix(baseTheme.textPrimary, _accentBase, 0.35), darkMode ? 0.22 : 0.14)
        : baseTheme.hairline
    readonly property color hairline: hasCoverColor
        ? alpha(mix(baseTheme.textPrimary, _accentBase, 0.25), darkMode ? 0.22 : 0.16)
        : baseTheme.hairline
    readonly property color surface: baseTheme.surface
    readonly property color surfaceRaised: hasCoverColor
        ? mix(baseTheme.surfaceRaised, _primarySource, darkMode ? 0.10 : 0.05)
        : baseTheme.surfaceRaised
    readonly property color tileSurface: hasCoverColor
        ? alpha(mix(baseTheme.surfaceRaised, _primarySource, darkMode ? 0.12 : 0.06),
                darkMode ? 0.56 : 0.62)
        : baseTheme.surfaceRaised
    readonly property color controlSurface: hasCoverColor
        ? mix(baseTheme.surfaceRaised, _primarySource, darkMode ? 0.12 : 0.07)
        : baseTheme.surfaceRaised
    readonly property color outlineBorder: hasCoverColor
        ? alpha(mix(baseTheme.textPrimary, _accentBase, 0.30), darkMode ? 0.26 : 0.18)
        : baseTheme.hairline
    readonly property color base: baseTheme.base
    readonly property color button: hasCoverColor
        ? mix(baseTheme.button, _primarySource, 0.06)
        : baseTheme.button
    readonly property color textPrimary: baseTheme.textPrimary
    readonly property color textSecondary: baseTheme.textSecondary
    readonly property color textMuted: baseTheme.textMuted
    readonly property color hover: baseTheme.hover
    readonly property color selected: accentSoft
    readonly property color scrim: baseTheme.scrim
    readonly property color scrollHandle: hasCoverColor
        ? alpha(mix(baseTheme.textPrimary, _accentBase, 0.35), darkMode ? 0.36 : 0.30)
        : baseTheme.scrollHandle
    readonly property color danger: baseTheme.danger
    readonly property color dangerSurface: baseTheme.dangerSurface
    readonly property color success: baseTheme.success
    readonly property color successSurface: baseTheme.successSurface
    readonly property color chipSurface: hasCoverColor
        ? alpha(mix(baseTheme.textPrimary, _accentBase, 0.22), darkMode ? 0.13 : 0.06)
        : baseTheme.chipSurface
    readonly property color chipBorder: hasCoverColor
        ? alpha(mix(baseTheme.textPrimary, _accentBase, 0.25), darkMode ? 0.18 : 0.11)
        : baseTheme.hairline
    readonly property color chipText: baseTheme.chipText
    readonly property color coverOverlay: baseTheme.coverOverlay
    readonly property color videoBackdrop: baseTheme.videoBackdrop
    readonly property color videoText: baseTheme.videoText
    readonly property color videoTextSecondary: baseTheme.videoTextSecondary
    readonly property color videoTextMuted: baseTheme.videoTextMuted
    readonly property color badgeOverlay: alpha(baseTheme.videoBackdrop, 0.62)
    readonly property color badgeOverlaySoft: alpha(baseTheme.videoBackdrop, 0.50)
    readonly property color badgeText: baseTheme.videoText
    readonly property color badgeRecBg: hasCoverColor ? accentSoft : baseTheme.selected
    readonly property color badgeRecText: accentText
    readonly property color barTrack: hasCoverColor
        ? alpha(baseTheme.textPrimary, darkMode ? 0.16 : 0.10)
        : alpha(baseTheme.textPrimary, darkMode ? 0.18 : 0.12)
    readonly property color barBase: hasCoverColor
        ? mix(_accentBase, baseTheme.surface, 0.55)
        : alpha(baseTheme.accent, 0.45)
    readonly property color barHot: _accentTone
    readonly property color coverBorder: hasCoverColor
        ? alpha(baseTheme.textPrimary, darkMode ? 0.28 : 0.16)
        : baseTheme.hairline
    readonly property color coverShadow: alpha(Qt.rgba(0, 0, 0, 1),
                                                darkMode ? 0.45 : 0.20)
    readonly property color coverPlaceholder: hasCoverColor
        ? mix(baseTheme.surfaceRaised, _primarySource, 0.18)
        : baseTheme.surfaceRaised
    readonly property color rankBg: hasCoverColor ? accentSoft : baseTheme.selected
    readonly property color rankText: accentText
    readonly property color tagSurface: chipSurface
    readonly property color tagBorder: chipBorder
    readonly property color tagText: baseTheme.textSecondary
    readonly property color metaSurface: hasCoverColor
        ? alpha(mix(baseTheme.textPrimary, _accentBase, 0.12), darkMode ? 0.10 : 0.05)
        : baseTheme.chipSurface
    readonly property color metaBorder: hasCoverColor
        ? alpha(mix(baseTheme.textPrimary, _accentBase, 0.18), darkMode ? 0.15 : 0.09)
        : baseTheme.hairline
    readonly property color shelfCoverBg: hasCoverColor
        ? mix(baseTheme.surfaceRaised, _primarySource, 0.12)
        : baseTheme.surfaceRaised
    readonly property color collectionTrack: alpha(baseTheme.textPrimary,
                                                    darkMode ? 0.14 : 0.08)
    readonly property var collectionColors: hasCoverColor
        ? [
            mix(_accentBase, baseTheme.surface, 0.42),
            mix(_accentBase, baseTheme.surface, 0.18),
            _accentBase,
            mix(_secondaryTuned, baseTheme.surface, 0.18),
            mix(_secondaryTuned, baseTheme.surface, 0.42)
        ]
        : [
            alpha(baseTheme.accent, 0.30),
            alpha(baseTheme.accent, 0.55),
            baseTheme.accent,
            alpha(baseTheme.textPrimary, 0.30),
            alpha(baseTheme.textPrimary, 0.18)
        ]

    // —— 与 KTheme 对齐的固定令牌 ——
    readonly property int radiusSmall: baseTheme.radiusSmall
    readonly property int radiusControl: baseTheme.radiusControl
    readonly property int radiusSurface: baseTheme.radiusSurface
    readonly property int radiusCard: baseTheme.radiusCard
    readonly property int radiusButton: baseTheme.radiusButton
    readonly property int mediaRadius: baseTheme.mediaRadius
    readonly property int scrollBarThickness: baseTheme.scrollBarThickness
    readonly property int gapXs: baseTheme.gapXs
    readonly property int gapSm: baseTheme.gapSm
    readonly property int gapMd: baseTheme.gapMd
    readonly property int gapLg: baseTheme.gapLg
    readonly property int gapXl: baseTheme.gapXl
    readonly property int gapSection: baseTheme.gapSection
    readonly property int gapCard: baseTheme.gapCard
    readonly property int fontTitle: baseTheme.fontTitle
    readonly property int fontDisplay: baseTheme.fontDisplay
    readonly property int fontHeading: baseTheme.fontHeading
    readonly property int fontSection: baseTheme.fontSection
    readonly property int fontSectionLarge: baseTheme.fontSectionLarge
    readonly property int fontBody: baseTheme.fontBody
    readonly property int fontMeta: baseTheme.fontMeta
    readonly property int fontCaption: baseTheme.fontCaption
    readonly property int fontHomeTitle: baseTheme.fontHomeTitle
    readonly property real fontHomeHeading: baseTheme.fontHomeHeading
    readonly property int fontHomeBody: baseTheme.fontHomeBody
    readonly property int fontHomeMeta: baseTheme.fontHomeMeta
    readonly property int motionFast: baseTheme.motionFast
    readonly property int motionNormal: baseTheme.motionNormal
    readonly property int motionPage: baseTheme.motionPage
    readonly property int motionSelection: baseTheme.motionSelection
    readonly property int motionPageLift: baseTheme.motionPageLift
    readonly property int motionPageSlide: baseTheme.motionPageSlide
}
