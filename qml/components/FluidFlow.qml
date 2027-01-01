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
    /// 可选的列数上限：首页用来避免超宽窗口把单张卡拉得过长。
    property int maxColumns: 0

    function columnCountFor(available, gap, minWidth, maxColumns) {
        // 列间距也占宽度；只按 width / minItemWidth 算会在阈值附近多塞一列，
        // 单卡反而被压到最小宽度以下。
        var fit = Math.floor((available + gap) / Math.max(1, minWidth + gap))
        if (!isFinite(fit) || fit < 1)
            fit = 1
        return maxColumns > 0 ? Math.min(fit, maxColumns) : fit
    }
    readonly property int columns: columnCountFor(width, spacing, minItemWidth,
                                                   maxColumns)
    // 不要依赖 columns 属性：width 更新的第一轮求值里 columns 可能还是旧值，
    // 会让卡片瞬间拿到整页宽度，并触发封面按整页尺寸解码。
    // Flow 换行时会把小数宽度累加，刚好铺满的最后一列可能因浮点误差被
    // 误判为放不下而整列换行；留 0.01px 余量避免右侧空出一整列。
    readonly property real itemWidth: {
        if (!(width > 0) || !isFinite(width))
            return 0
        var count = columnCountFor(width, spacing, minItemWidth, maxColumns)
        return Math.max(0, (width - spacing * (count - 1)) / count - 0.01)
    }
}
