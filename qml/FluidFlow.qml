import QtQuick

// 自适应列宽网格：按容器宽度选列数，再把卡片拉伸到刚好铺满，
// 窗口放大时右侧不会留下空白。页面里的卡片网格统一用它，
// 不要在 delegate 里写死卡片宽度。
//
// 用法：
//   FluidFlow {
//       id: grid
//       width: parent.width
//       minItemWidth: 210        // 卡片最小宽度，列数按它算
//       spacing: theme.gapLg
//
//       Repeater {
//           model: page.items
//           delegate: SubjectCard { width: grid.itemWidth }
//       }
//   }
Flow {
    id: flow

    property real minItemWidth: 210

    readonly property int columns: Math.max(1, Math.floor(width / Math.max(1, minItemWidth)))
    // Flow 换行时会把小数宽度累加，刚好铺满的最后一列可能因浮点误差被
    // 误判为放不下而整列换行；留 0.01px 余量避免右侧空出一整列。
    readonly property real itemWidth: columns > 0
        ? Math.max(0, (width - spacing * (columns - 1)) / columns - 0.01)
        : width
}
