#pragma once

#include <atomic>
#include <cstdint>
#include <mutex>
#include <vector>

#include <QtCore/QList>
#include <QtCore/QObject>
#include <QtCore/QString>
#include <QtQml/qqmlregistration.h>
#include <QtQuick/QQuickItem>

class QQuickWindow;

// 基准专用帧计时探针：按 Qt Quick 帧循环记录帧间隔、同步/渲染耗时与进程 CPU。
class FrameProbe : public QQuickItem
{
    Q_OBJECT
    QML_NAMED_ELEMENT(FrameProbe)
    Q_PROPERTY(bool running READ running WRITE setRunning NOTIFY runningChanged)
    Q_PROPERTY(bool animate READ animate WRITE setAnimate NOTIFY animateChanged)
    Q_PROPERTY(int targetHz READ targetHz WRITE setTargetHz NOTIFY targetHzChanged)

public:
    explicit FrameProbe(QQuickItem *parent = nullptr);
    ~FrameProbe() override;

    bool running() const { return m_running.load(std::memory_order_relaxed); }
    void setRunning(bool running);

    bool animate() const { return m_animate.load(std::memory_order_relaxed); }
    void setAnimate(bool animate);

    int targetHz() const { return m_targetHz.load(std::memory_order_relaxed); }
    void setTargetHz(int hz);

    Q_INVOKABLE QString reportJson() const;
    Q_INVOKABLE void reset();
    Q_INVOKABLE bool writeTextFile(const QString &path, const QString &contents) const;
    Q_INVOKABLE bool grabWindowToPng(const QString &path) const;

signals:
    void runningChanged();
    void animateChanged();
    void targetHzChanged();

protected:
    QSGNode *updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *data) override;

private:
    void attachWindow(QQuickWindow *window);
    void detachWindow();
    void resetLocked();
    void recordBeforeSynchronizing();
    void recordAfterRendering();
    void recordFrameSwapped();
    void scheduleNextFrame();
    static void readCpuUsage(qint64 *userUs, qint64 *sysUs);

    std::atomic_bool m_running{false};
    std::atomic_bool m_animate{false};
    std::atomic_int m_targetHz{60};

    mutable std::mutex m_mutex;
    std::vector<double> m_intervalsMs;
    std::vector<double> m_syncRenderMs;
    std::vector<double> m_swapMs;
    std::vector<double> m_gpuBusyPercent;
    qint64 m_firstSwapNs = -1;
    qint64 m_lastSwapNs = -1;
    qint64 m_frameBeforeSyncNs = -1;
    qint64 m_frameAfterRenderNs = -1;
    qint64 m_startNs = -1;
    qint64 m_endNs = -1;
    qint64 m_cpuStartUserUs = 0;
    qint64 m_cpuStartSysUs = 0;

    QQuickWindow *m_window = nullptr;
    QList<QMetaObject::Connection> m_connections;
};
