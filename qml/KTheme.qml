import QtQuick

// 播放器窗口的视觉令牌。
//
// 颜色一律从系统 palette 推导：深色会话直接沿用，浅色会话把窗口表面压暗，
// 这样视频周围的 chrome 不会出现刺眼的白边，也不会写死一套独立色板。
// 语义色（错误提示）在 KDE 里同样没有 palette 槽位，集中在这里定义一次。
Item {
    id: theme

    visible: false
    width: 0
    height: 0

    SystemPalette {
        id: system
        colorGroup: SystemPalette.Active
    }

    readonly property bool darkMode: system.window.hsvValue < 0.5

    // —— 颜色 ——
    readonly property color textPrimary: theme.darkMode
        ? system.text
        : Qt.rgba(1 - system.text.r, 1 - system.text.g, 1 - system.text.b, 1)
    readonly property color textSecondary: Qt.rgba(theme.textPrimary.r,
                                                   theme.textPrimary.g,
                                                   theme.textPrimary.b, 0.72)
    readonly property color textMuted: Qt.rgba(theme.textPrimary.r,
                                               theme.textPrimary.g,
                                               theme.textPrimary.b, 0.55)
    /// 窗口 / 控制条底色：深色会话用系统窗口色，浅色会话压暗 5.5 倍。
    readonly property color surface: theme.darkMode
        ? system.window
        : Qt.darker(system.window, 5.5)
    readonly property color surfaceRaised: theme.darkMode
        ? Qt.lighter(system.window, 1.08)
        : Qt.darker(system.window, 4.8)
    readonly property color base: theme.darkMode
        ? system.base
        : Qt.darker(system.base, 12)
    readonly property color button: theme.darkMode
        ? system.button
        : Qt.darker(system.button, 4.5)
    /// 控制条 / 顶栏的浮层底色（保留一点视频透出）。
    readonly property color scrim: Qt.rgba(theme.surface.r, theme.surface.g,
                                           theme.surface.b, 0.92)
    readonly property color scrimClear: Qt.rgba(theme.surface.r, theme.surface.g,
                                                theme.surface.b, 0)
    readonly property color hairline: Qt.rgba(theme.textPrimary.r,
                                              theme.textPrimary.g,
                                              theme.textPrimary.b,
                                              theme.darkMode ? 0.18 : 0.16)
    readonly property color accent: system.highlight
    readonly property color accentForeground: system.highlightedText
    readonly property color hover: Qt.rgba(theme.textPrimary.r,
                                           theme.textPrimary.g,
                                           theme.textPrimary.b, 0.06)
    readonly property color selected: Qt.rgba(theme.accent.r,
                                             theme.accent.g,
                                             theme.accent.b, 0.16)
    /// 错误 / 失败提示：palette 没有语义槽位，用正文色叠一层红色 tint，
    /// 明度仍然跟随系统主题，不在页面里写死颜色。
    readonly property color danger: Qt.tint(theme.textPrimary,
                                           Qt.rgba(0.76, 0.08, 0.06, 0.55))
    readonly property color dangerSurface: Qt.rgba(theme.danger.r,
                                                   theme.danger.g,
                                                   theme.danger.b, 0.12)
    /// 视频底幕跟随窗口色压暗，避免在 QML 里写死黑色。
    readonly property color videoBackdrop: Qt.darker(theme.surface, 20)

    // —— 圆角与间距 ——
    readonly property int radiusControl: 5
    readonly property int radiusSurface: 8
    readonly property int gapXs: 4
    readonly property int gapSm: 8
    readonly property int gapMd: 12
    readonly property int gapLg: 16

    // —— 字号 ——
    readonly property int fontTitle: 18
    readonly property int fontDisplay: 24
    readonly property int fontHeading: 20
    readonly property int fontSection: 14
    readonly property int fontBody: 13
    readonly property int fontMeta: 12

    // —— 动效 ——
    readonly property int motionFast: 120
    readonly property int motionNormal: 220
}
