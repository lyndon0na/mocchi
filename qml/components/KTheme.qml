import QtQuick
import org.kde.kirigami as Kirigami

// 播放器窗口的视觉令牌。
//
// 颜色一律从系统 palette 推导，浅色 / 深色会话各自沿用系统表面与正文色，
// 不写死一套独立色板；系统切换配色时 SystemPalette 会自动刷新。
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
    property bool nsfwBlur: true

    // —— 颜色 ——
    readonly property color textPrimary: system.text
    readonly property color textSecondary: Qt.rgba(theme.textPrimary.r,
                                                   theme.textPrimary.g,
                                                   theme.textPrimary.b, 0.72)
    readonly property color textMuted: Qt.rgba(theme.textPrimary.r,
                                               theme.textPrimary.g,
                                               theme.textPrimary.b, 0.55)
    /// 窗口 / 控制条底色：直接使用系统窗口色，浅色与深色会话都保持原生观感。
    readonly property color surface: system.window
    readonly property color surfaceRaised: theme.darkMode
        ? Qt.lighter(system.window, 1.08)
        : system.base
    readonly property color base: system.base
    readonly property color button: system.button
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
    /// 用于浅色 accent 底上的文字 / 链接：从系统高亮色向正文方向压一档，
    /// 避免 Breeze 浅紫高亮直接当正文色时对比不足。
    readonly property color accentText: theme.darkMode
        ? Qt.lighter(theme.accent, 1.35)
        : Qt.darker(theme.accent, 1.55)
    readonly property color hover: Qt.rgba(theme.textPrimary.r,
                                           theme.textPrimary.g,
                                           theme.textPrimary.b, 0.06)
    /// 开关轨道：关闭态是正文色叠出的灰，悬停时加深一档；打开态直接用系统高亮。
    readonly property color switchTrack: Qt.rgba(theme.textPrimary.r,
                                                  theme.textPrimary.g,
                                                  theme.textPrimary.b,
                                                  theme.darkMode ? 0.30 : 0.22)
    readonly property color switchTrackHover: Qt.rgba(theme.textPrimary.r,
                                                       theme.textPrimary.g,
                                                       theme.textPrimary.b,
                                                       theme.darkMode ? 0.40 : 0.32)
    /// 开关滑块：关闭态取与轨道反差最大的一侧，打开态取高亮上的前景色。
    readonly property color switchKnob: theme.darkMode ? theme.textPrimary : theme.base
    readonly property color selected: Qt.rgba(theme.accent.r,
                                             theme.accent.g,
                                             theme.accent.b, 0.16)
    /// 滚动条手柄：不画轨道，只用正文色叠一点透明度，贴着内容边缘。
    readonly property color scrollHandle: Qt.rgba(theme.textPrimary.r,
                                                  theme.textPrimary.g,
                                                  theme.textPrimary.b,
                                                  theme.darkMode ? 0.36 : 0.3)
    /// 错误 / 失败提示：palette 没有语义槽位，用正文色叠一层红色 tint，
    /// 明度仍然跟随系统主题，不在页面里写死颜色。
    readonly property color danger: Qt.tint(theme.textPrimary,
                                           Qt.rgba(0.76, 0.08, 0.06, 0.55))
    readonly property color dangerSurface: Qt.rgba(theme.danger.r,
                                                   theme.danger.g,
                                                   theme.danger.b, 0.12)
    /// 成功 / 可用状态：与 danger 对称，用正文色叠一层绿色 tint。
    readonly property color success: Qt.tint(theme.textPrimary,
                                             Qt.rgba(0.06, 0.52, 0.30, 0.55))
    /// 今日更新徽章底色：与 success 同一色相，只降低不透明度。
    readonly property color successSurface: Qt.rgba(theme.success.r,
                                                    theme.success.g,
                                                    theme.success.b, 0.13)
    /// KDE Wayland 窗口标题栏配色：无页面专属配色时与窗口底色保持一致。
    readonly property var titleBarPalette: ({
        background: theme.surface,
        backgroundAlt: theme.surface,
        foreground: theme.textPrimary,
        foregroundInactive: theme.textSecondary,
        foregroundMuted: theme.textMuted,
        base: theme.base,
        surfaceRaised: theme.surfaceRaised,
        button: theme.button,
        accent: theme.accent,
        accentForeground: theme.accentForeground,
        accentText: theme.accentText,
        danger: theme.danger,
        success: theme.success
    })
    /// 中性徽章 / 计数胶囊，层级来自正文色的低透明度叠层。
    readonly property color chipSurface: Qt.rgba(theme.textPrimary.r,
                                                 theme.textPrimary.g,
                                                 theme.textPrimary.b,
                                                 theme.darkMode ? 0.14 : 0.07)
    readonly property color chipText: theme.textSecondary
    /// 封面上的播放角标：半透明正文色，悬停时换成 accent。
    readonly property color coverOverlay: Qt.rgba(theme.textPrimary.r,
                                                  theme.textPrimary.g,
                                                  theme.textPrimary.b, 0.48)
    /// 视频底幕取正文色压到最暗，保持中性黑，避免界面色相把画面染色。
    readonly property color videoBackdrop: Qt.darker(theme.textPrimary, 20)
    /// 视频底幕始终接近黑色，这里的文字取系统 palette 里与底幕反差最大的一侧。
    readonly property color videoText: theme.darkMode ? system.text : system.window
    readonly property color videoTextSecondary: Qt.rgba(theme.videoText.r,
                                                        theme.videoText.g,
                                                        theme.videoText.b, 0.78)
    readonly property color videoTextMuted: Qt.rgba(theme.videoText.r,
                                                    theme.videoText.g,
                                                    theme.videoText.b, 0.62)

    // —— 播放器浮层 ——
    // 播放器控制层始终压在视频上，不能沿用窗口表面色，否则浅色主题会在
    // 画面上出现亮色横带。这里从压暗后的视频底幕提亮出一层深色玻璃，
    // 明度仍跟随系统主题，不写死黑色。
    readonly property color chromeLift: theme.darkMode
        ? Qt.lighter(theme.videoBackdrop, 3.2)
        : Qt.lighter(theme.videoBackdrop, 12)
    readonly property color chrome: Qt.rgba(theme.chromeLift.r, theme.chromeLift.g,
                                            theme.chromeLift.b, 0.82)
    readonly property color chromeText: theme.videoText
    readonly property color chromeTextMuted: Qt.rgba(theme.chromeText.r, theme.chromeText.g,
                                                     theme.chromeText.b, 0.62)
    readonly property color chromeHairline: Qt.rgba(theme.chromeText.r, theme.chromeText.g,
                                                    theme.chromeText.b, 0.16)
    readonly property color chromeHover: Qt.rgba(theme.chromeText.r, theme.chromeText.g,
                                                 theme.chromeText.b, 0.14)
    readonly property color chromePressed: Qt.rgba(theme.chromeText.r, theme.chromeText.g,
                                                   theme.chromeText.b, 0.24)
    readonly property color chromeTrack: Qt.rgba(theme.chromeText.r, theme.chromeText.g,
                                                 theme.chromeText.b, 0.22)
    readonly property color chromeDanger: Qt.tint(theme.chromeText,
                                                  Qt.rgba(0.92, 0.28, 0.24, 0.55))
    readonly property color topScrim: Qt.rgba(theme.videoBackdrop.r, theme.videoBackdrop.g,
                                              theme.videoBackdrop.b, 0.6)
    readonly property color topScrimFade: Qt.rgba(theme.videoBackdrop.r, theme.videoBackdrop.g,
                                                  theme.videoBackdrop.b, 0)
    readonly property color bottomScrim: Qt.rgba(theme.videoBackdrop.r, theme.videoBackdrop.g,
                                                 theme.videoBackdrop.b, 0.78)
    readonly property color bottomScrimSoft: Qt.rgba(theme.videoBackdrop.r,
                                                     theme.videoBackdrop.g,
                                                     theme.videoBackdrop.b, 0.34)
    /// 播放器浮层 / 面板表面：压在视频上的深色玻璃，不跟随窗口浅色底。
    readonly property color mediaSurface: Qt.rgba(theme.videoBackdrop.r,
                                                  theme.videoBackdrop.g,
                                                  theme.videoBackdrop.b, 0.93)
    readonly property color mediaBorder: Qt.rgba(theme.mediaText.r, theme.mediaText.g,
                                                 theme.mediaText.b, 0.15)
    readonly property color mediaHover: Qt.rgba(theme.mediaText.r, theme.mediaText.g,
                                                theme.mediaText.b, 0.12)
    readonly property color mediaPressed: Qt.rgba(theme.mediaText.r, theme.mediaText.g,
                                                  theme.mediaText.b, 0.2)
    readonly property color mediaSelected: Qt.rgba(theme.mediaText.r, theme.mediaText.g,
                                                   theme.mediaText.b, 0.08)
    readonly property color mediaText: theme.chromeText
    readonly property color mediaTextMuted: Qt.rgba(theme.mediaText.r, theme.mediaText.g,
                                                    theme.mediaText.b, 0.6)
    /// 进度条已缓存区间：介于轨道与已播放之间，预览已下载到本地的部分。
    readonly property color mediaCache: Qt.rgba(theme.mediaText.r, theme.mediaText.g,
                                                theme.mediaText.b, 0.36)

    // —— 圆角与间距 ——
    readonly property int radiusSmall: 4
    readonly property int radiusControl: 5
    readonly property int radiusSurface: 8
    readonly property int radiusCard: 12
    readonly property int radiusButton: 8
    readonly property int mediaRadius: 10
    readonly property int scrollBarThickness: 10
    readonly property int gapXs: 4
    readonly property int gapSm: 8
    readonly property int gapMd: 12
    readonly property int gapLg: 16
    readonly property int gapXl: 24
    readonly property int gapSection: 34
    readonly property int gapCard: 16

    // —— 字号 ——
    readonly property int fontTitle: 18
    readonly property int fontDisplay: 24
    readonly property int fontHeading: 20
    readonly property int fontSection: 14
    /// 首页分区标题：比卡片里的正文高一档。
    readonly property int fontSectionLarge: 16
    readonly property int fontBody: 13
    readonly property int fontMeta: 12
    readonly property int fontCaption: 11
    /// 首页字号阶梯：日期 / 分区标题 / 卡片标题 / meta。
    readonly property int fontHomeTitle: 26
    readonly property real fontHomeHeading: 16
    readonly property int fontHomeBody: 14
    readonly property int fontHomeMeta: 12

    // —— 动效 ——
    // 时长跟随 KDE 的动画速度设置；系统关闭动效时自动变为瞬时。
    readonly property int motionFast: Kirigami.Units.shortDuration
    readonly property int motionNormal: Kirigami.Units.longDuration
    // 页面转场比普通控件稍慢，仍随 KDE 速度缩放。
    readonly property int motionPage: Math.round(Kirigami.Units.longDuration * 1.5)
    readonly property int motionSelection: Math.round(Kirigami.Units.longDuration * 0.85)
    readonly property int motionPageLift: 4
    readonly property int motionPageSlide: 40
}
