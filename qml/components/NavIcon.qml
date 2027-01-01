import QtQuick
import QtQuick.Controls.impl

// 单色线稿图标：路径来自 Tabler Icons（MIT），不依赖系统图标主题。
// 先按目标物理像素栅格化再着色，避免 Shape 在 1x 屏幕上的几何锯齿。
Item {
    id: icon

    property string name: ""
    property color color: "transparent"
    property bool filled: false

    implicitWidth: 18
    implicitHeight: 18

    readonly property var pathData: ({
        "chevron-left": "M15 6l-6 6l6 6",
        "chevron-right": "M9 6l6 6l-6 6",
        "chevron-down": "M6 9l6 6l6 -6",
        "skip-back": "M20 5v14l-12 -7z M4 5l0 14",
        "skip-forward": "M4 5v14l12 -7z M20 5l0 14",
        play: "M7 4v16l13 -8z",
        pause: "M6 4h3v16h-3z M15 4h3v16h-3z",
        volume: "M11 5l-4 4h-3v6h3l4 4z",
        "volume-2": "M11 5l-4 4h-3v6h3l4 4z M15 9a4 4 0 0 1 0 6",
        "volume-3": "M11 5l-4 4h-3v6h3l4 4z M15 9a4 4 0 0 1 0 6 M18 6a8 8 0 0 1 0 12",
        "volume-x": "M11 5l-4 4h-3v6h3l4 4z M16 9l4 6 M20 9l-4 6",
        music: "M8 17a3 3 0 1 0 6 0a3 3 0 1 0 -6 0 M14 17v-13h4",
        subtitle: "M18 5a3 3 0 0 1 3 3v8a3 3 0 0 1 -3 3h-12a3 3 0 0 1 -3 -3v-8a3 3 0 0 1 3 -3h12"
                  + " M7 15h5 M15 15h2 M17 12h-3 M11 12h-1",
        "device-tv": "M3 7a2 2 0 0 1 2 -2h14a2 2 0 0 1 2 2v10a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2v-10z"
                     + " M8 3l4 4l4 -4",
        maximize: "M4 8v-2a2 2 0 0 1 2 -2h2 M4 16v2a2 2 0 0 0 2 2h2"
                  + " M16 4h2a2 2 0 0 1 2 2v2 M16 20h2a2 2 0 0 0 2 -2v-2",
        minimize: "M15 19v-2a2 2 0 0 1 2 -2h2 M15 5v2a2 2 0 0 0 2 2h2"
                  + " M5 15h2a2 2 0 0 1 2 2v2 M5 9h2a2 2 0 0 0 2 -2v-2",
        "layout-sidebar": "M4 4h16v16h-16z M9 4v16",
        "layout-grid": "M4 4h6v6h-6z M14 4h6v6h-6z M4 14h6v6h-6z M14 14h6v6h-6z",
        "calendar": "M4 7a2 2 0 0 1 2 -2h12a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2z"
                    + " M16 3v4 M8 3v4 M4 11h16",
        "list": "M9 6l11 0 M9 12l11 0 M9 18l11 0 M5 6l0 .01 M5 12l0 .01 M5 18l0 .01",
        user: "M8 7a4 4 0 1 0 8 0a4 4 0 0 0 -8 0 M6 21v-2a4 4 0 0 1 4 -4h4a4 4 0 0 1 4 4v2",
        eye: "M10 12a2 2 0 1 0 4 0a2 2 0 0 0 -4 0 M21 12c-2.4 4 -5.4 6 -9 6c-3.6 0 -6.6 -2 -9 -6c2.4 -4 5.4 -6 9 -6c3.6 0 6.6 2 9 6",
        database: "M4 6a8 3 0 1 0 16 0a8 3 0 1 0 -16 0 M4 6v6a8 3 0 0 0 16 0v-6 M4 12v6a8 3 0 0 0 16 0v-6",
        heart: "M19.5 12.572l-7.5 7.428l-7.5 -7.428a5 5 0 1 1 7.5 -6.566a5 5 0 1 1 7.5 6.566z",
        search: "M10 10m-7 0a7 7 0 1 0 14 0a7 7 0 1 0 -14 0 M21 21l-6 -6",
        filter: "M4 4h16l-6 8v6l-4 2v-8z",
        download: "M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2 -2v-2 M7 11l5 5l5 -5 M12 4l0 12",
        trash: "M4 7l16 0 M10 11l0 6 M14 11l0 6 M5 7l1 12a2 2 0 0 0 2 2h8a2 2 0 0 0 2 -2l1 -12 M9 7v-3a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v3",
        compass: "M8 16l2.5 -5.5l5.5 -2.5l-2.5 5.5l-5.5 2.5z"
                 + " M12 12m-9 0a9 9 0 1 0 18 0a9 9 0 1 0 -18 0",
        settings: "M10.325 4.317c.426 -1.756 2.924 -1.756 3.35 0a1.724 1.724 0 0 0 2.573 1.066c1.543 -.94 3.31 .826 2.37 2.37a1.724 1.724 0 0 0 1.065 2.572c1.756 .426 1.756 2.924 0 3.35a1.724 1.724 0 0 0 -1.066 2.573c.94 1.543 -.826 3.31 -2.37 2.37a1.724 1.724 0 0 0 -2.572 1.065c-.426 1.756 -2.924 1.756 -3.35 0a1.724 1.724 0 0 0 -2.573 -1.066c-1.543 .94 -3.31 -.826 -2.37 -2.37a1.724 1.724 0 0 0 -1.065 -2.572c-1.756 -.426 -1.756 -2.924 0 -3.35a1.724 1.724 0 0 0 1.066 -2.573c-.94 -1.543 .826 -3.31 2.37 -2.37c1 .608 2.296 .07 2.572 -1.065z M9 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0",
        x: "M18 6l-12 12 M6 6l12 12",
        minus: "M5 12l14 0",
        plus: "M12 5l0 14 M5 12l14 0",
        check: "M5 12l5 5l9 -9",
        refresh: "M19.933 13.041a8 8 0 1 1 -9.925 -8.788c3.899 -1 7.935 1.007 9.425 4.747"
                 + " M20 4v5h-5",
        "current-location": "M12 12m-3 0a3 3 0 1 0 6 0a3 3 0 1 0 -6 0"
                            + " M12 2l0 2 M12 20l0 2 M2 12l2 0 M20 12l2 0",
        "switch-horizontal": "M16 3l4 4l-4 4 M20 7h-16 M8 21l-4 -4l4 -4 M4 17h16",
        "external-link": "M12 6h-6a2 2 0 0 0 -2 2v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2 -2v-6"
                       + " M11 13l9 -9 M15 4h5v5",
        dots: "M5 12m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0"
              + " M12 12m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0"
              + " M19 12m-1 0a1 1 0 1 0 2 0a1 1 0 1 0 -2 0"
    })

    readonly property string svgSource: {
        var fill = filled ? "#000000" : "none"
        var svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="'
            + fill + '" stroke="#000000" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round">'
            + '<path d="' + (pathData[name] || "") + '"/></svg>'
        return "data:image/svg+xml," + encodeURIComponent(svg)
    }

    IconImage {
        anchors.fill: parent
        source: icon.svgSource
        color: icon.color
        sourceSize.width: Math.max(1, Math.ceil(icon.width * Screen.devicePixelRatio))
        sourceSize.height: Math.max(1, Math.ceil(icon.height * Screen.devicePixelRatio))
        fillMode: Image.PreserveAspectFit
        smooth: true
    }
}
