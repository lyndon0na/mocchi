#pragma once

#include <atomic>
#include <cstdint>
#include <memory>
#include <mutex>
#include <vector>

#include <QtCore/QByteArray>
#include <QtCore/QMetaObject>
#include <QtCore/QObject>
#include <QtCore/QPointer>
#include <QtCore/QString>
#include <QtQml/qqmlregistration.h>
#include <QtQuick/QQuickItem>

class QQuickWindow;
class QSGNode;
class QTimer;
struct DanmakuBatchPrepareState;

// 弹幕渲染项：C++ 侧按 Qt Quick 帧循环批量绘制字形图集，
// 并可回退到 QSGTextNode；布局数据来自 Rust 端发布的紧凑二进制快照。
class DanmakuItem : public QQuickItem
{
    Q_OBJECT
    QML_NAMED_ELEMENT(DanmakuItem)
    Q_PROPERTY(QObject *source READ source WRITE setSource NOTIFY sourceChanged)
    Q_PROPERTY(qreal position READ position WRITE setPosition NOTIFY positionChanged)
    Q_PROPERTY(bool playing READ playing WRITE setPlaying NOTIFY playingChanged)
    Q_PROPERTY(qreal playbackRate READ playbackRate WRITE setPlaybackRate NOTIFY playbackRateChanged)
    Q_PROPERTY(int offsetMs READ offsetMs WRITE setOffsetMs NOTIFY offsetMsChanged)
    Q_PROPERTY(bool active READ active WRITE setActive NOTIFY activeChanged)
    Q_PROPERTY(bool debugTracking READ debugTracking WRITE setDebugTracking NOTIFY debugTrackingChanged)
    Q_PROPERTY(int renderer READ renderer WRITE setRenderer NOTIFY rendererChanged)

public:
    explicit DanmakuItem(QQuickItem *parent = nullptr);
    ~DanmakuItem() override;

    QObject *source() const { return m_source; }
    void setSource(QObject *source);

    qreal position() const
    {
        std::lock_guard<std::mutex> lock(m_clockMutex);
        return m_position;
    }
    void setPosition(qreal position);

    bool playing() const { return m_playing.load(std::memory_order_relaxed); }
    void setPlaying(bool playing);

    qreal playbackRate() const
    {
        std::lock_guard<std::mutex> lock(m_clockMutex);
        return m_playbackRate;
    }
    void setPlaybackRate(qreal rate);

    int offsetMs() const { return m_offsetMs; }
    void setOffsetMs(int offsetMs);

    bool active() const { return m_active.load(std::memory_order_relaxed); }
    void setActive(bool active);

    bool debugTracking() const { return m_debugTracking; }
    void setDebugTracking(bool enabled);

    int renderer() const { return m_renderer.load(std::memory_order_relaxed); }
    void setRenderer(int renderer);

    Q_INVOKABLE int renderedActiveCount() const;
    Q_INVOKABLE QString debugStateJson() const;

signals:
    void sourceChanged();
    void positionChanged();
    void playingChanged();
    void playbackRateChanged();
    void offsetMsChanged();
    void activeChanged();
    void debugTrackingChanged();
    void rendererChanged();

protected:
    QSGNode *updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *data) override;
    void geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry) override;
    void itemChange(ItemChange change, const ItemChangeData &value) override;

private slots:
    void onSourceLayoutChanged();

private:
    void attachWindow(QQuickWindow *window);
    void detachWindow();
    void requestFrameUpdate();
    void markClockAnchor();
    double clockTimeLocked(qint64 nowNs) const;
    void refreshLayoutFromSource();
    void startBatchPreparation();
    void cancelBatchPreparation();
    void onBatchPreparePoll();

    QPointer<QObject> m_source;
    QMetaObject::Connection m_sourceConnection;
    QByteArray m_layoutData;
    bool m_layoutDirty = true;

    mutable std::mutex m_clockMutex;
    qreal m_position = 0.0;
    double m_clockPosition = 0.0;
    std::atomic_bool m_playing{false};
    qreal m_playbackRate = 1.0;
    int m_offsetMs = 0;
    std::atomic_bool m_active{false};
    bool m_debugTracking = false;
    std::atomic_int m_renderer{1};
    int m_nodeRenderer = -1;
    qint64 m_anchorNs = 0;
    quint64 m_resetSequence = 0;

    QQuickWindow *m_window = nullptr;
    QMetaObject::Connection m_frameSwappedConnection;
    std::atomic_bool m_updateQueued{false};
    std::shared_ptr<DanmakuBatchPrepareState> m_batchPrepare;
    QTimer *m_batchPreparePollTimer = nullptr;

    std::atomic<int> m_activeCount{0};
    mutable std::mutex m_debugMutex;
    double m_debugTime = -1.0;
    quint32 m_debugLayoutRevision = 0;
    std::vector<int> m_debugItems;
    struct DebugEntry {
        int index = -1;
        double x = 0.0;
        double y = 0.0;
        QString text;
    };
    std::vector<DebugEntry> m_debugEntries;
};
