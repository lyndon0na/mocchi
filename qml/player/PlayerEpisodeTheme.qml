import QtQuick

// 播放器右侧面板主题：几何与字号沿用 KTheme，颜色切到播放器暗色令牌，
// 保证浅色系统主题下剧集 / 吐槽面板仍与视频控制层保持同一暗色基调。
QtObject {
    id: root

    property var baseTheme: null

    readonly property bool darkMode: true
    readonly property bool nsfwBlur: baseTheme ? baseTheme.nsfwBlur : true

    readonly property color surface: baseTheme ? baseTheme.videoBackdrop : "#0d0d0d"
    readonly property color surfaceRaised: baseTheme ? baseTheme.chromeLift : "#242424"
    readonly property color base: surfaceRaised
    readonly property color button: surfaceRaised
    readonly property color textPrimary: baseTheme ? baseTheme.mediaText : "#f2f2f2"
    readonly property color textSecondary: baseTheme
        ? baseTheme.videoTextSecondary : "#c7ffffff"
    readonly property color textMuted: baseTheme
        ? baseTheme.mediaTextMuted : "#9effffff"
    readonly property color hairline: baseTheme
        ? baseTheme.chromeHairline : "#29ffffff"
    readonly property color accent: baseTheme ? baseTheme.accent : "#3daee9"
    readonly property color accentForeground: baseTheme
        ? baseTheme.accentForeground : "#ffffff"
    readonly property color accentText: baseTheme ? baseTheme.videoText : "#ffffff"
    readonly property color hover: baseTheme ? baseTheme.mediaHover : "#1fffffff"
    readonly property color selected: baseTheme ? baseTheme.selected : "#293daee9"
    readonly property color scrollHandle: baseTheme
        ? Qt.rgba(baseTheme.mediaText.r, baseTheme.mediaText.g,
                  baseTheme.mediaText.b, 0.36)
        : "#5cffffff"
    readonly property color danger: baseTheme ? baseTheme.chromeDanger : "#ff8078"
    readonly property color dangerSurface: Qt.rgba(root.danger.r,
                                                   root.danger.g,
                                                   root.danger.b, 0.12)
    readonly property color chipSurface: Qt.rgba(root.textPrimary.r,
                                                 root.textPrimary.g,
                                                 root.textPrimary.b, 0.14)
    readonly property color success: baseTheme
        ? Qt.tint(baseTheme.mediaText, Qt.rgba(0.06, 0.52, 0.30, 0.55))
        : "#66d99a"

    readonly property color mediaText: textPrimary
    readonly property color mediaTextMuted: textMuted
    readonly property color mediaHover: hover
    readonly property color mediaPressed: baseTheme
        ? baseTheme.mediaPressed : "#33ffffff"
    readonly property color mediaSelected: baseTheme
        ? baseTheme.mediaSelected : "#1fffffff"
    readonly property color mediaBorder: hairline

    readonly property int radiusSmall: baseTheme ? baseTheme.radiusSmall : 4
    readonly property int radiusControl: baseTheme ? baseTheme.radiusControl : 5
    readonly property int radiusSurface: baseTheme ? baseTheme.radiusSurface : 8
    readonly property int radiusCard: baseTheme ? baseTheme.radiusCard : 12
    readonly property int radiusButton: baseTheme ? baseTheme.radiusButton : 8
    readonly property int scrollBarThickness: baseTheme
        ? baseTheme.scrollBarThickness : 10
    readonly property int gapXs: baseTheme ? baseTheme.gapXs : 4
    readonly property int gapSm: baseTheme ? baseTheme.gapSm : 8
    readonly property int gapMd: baseTheme ? baseTheme.gapMd : 12
    readonly property int gapLg: baseTheme ? baseTheme.gapLg : 16
    readonly property int fontTitle: baseTheme ? baseTheme.fontTitle : 18
    readonly property int fontHeading: baseTheme ? baseTheme.fontHeading : 20
    readonly property int fontSection: baseTheme ? baseTheme.fontSection : 14
    readonly property int fontSectionLarge: baseTheme
        ? baseTheme.fontSectionLarge : 16
    readonly property int fontBody: baseTheme ? baseTheme.fontBody : 13
    readonly property int fontMeta: baseTheme ? baseTheme.fontMeta : 12
    readonly property int fontCaption: baseTheme ? baseTheme.fontCaption : 11
    readonly property int motionFast: baseTheme ? baseTheme.motionFast : 120
    readonly property int motionNormal: baseTheme ? baseTheme.motionNormal : 200
    readonly property int motionSelection: baseTheme
        ? baseTheme.motionSelection : 180
    readonly property int motionPage: baseTheme ? baseTheme.motionPage : 300
}
