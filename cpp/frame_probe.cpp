#include "frame_probe.h"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <numeric>
#include <utility>

#include <QtCore/QJsonDocument>
#include <QtCore/QJsonObject>
#include <QtCore/QJsonValue>
#include <QtCore/QFile>
#include <QtCore/QDir>
#include <QtCore/QStringList>
#include <QtGui/QImage>
#include <QtQuick/QQuickWindow>

#include <sys/resource.h>

namespace {

using Clock = std::chrono::steady_clock;

qint64 nowNs()
{
    return std::chrono::duration_cast<std::chrono::nanoseconds>(
               Clock::now().time_since_epoch())
        .count();
}

double nsToMs(double ns)
{
    return ns / 1000000.0;
}

double percentile(std::vector<double> values, double fraction)
{
    if (values.empty())
        return 0.0;
    std::sort(values.begin(), values.end());
    const double position = fraction * static_cast<double>(values.size() - 1);
    const size_t lower = static_cast<size_t>(std::floor(position));
    const size_t upper = std::min(values.size() - 1, lower + 1);
    const double weight = position - static_cast<double>(lower);
    return values[lower] + (values[upper] - values[lower]) * weight;
}

QJsonObject statsObject(const std::vector<double> &values)
{
    QJsonObject object;
    object.insert(QStringLiteral("p50"), percentile(values, 0.50));
    object.insert(QStringLiteral("p95"), percentile(values, 0.95));
    object.insert(QStringLiteral("p99"), percentile(values, 0.99));
    if (values.empty()) {
        object.insert(QStringLiteral("min"), 0.0);
        object.insert(QStringLiteral("max"), 0.0);
        object.insert(QStringLiteral("mean"), 0.0);
        return object;
    }
    const auto [minimum, maximum] = std::minmax_element(values.begin(), values.end());
    const double mean = std::accumulate(values.begin(), values.end(), 0.0)
        / static_cast<double>(values.size());
    object.insert(QStringLiteral("min"), *minimum);
    object.insert(QStringLiteral("max"), *maximum);
    object.insert(QStringLiteral("mean"), mean);
    return object;
}

double readGpuBusyPercent()
{
    double result = -1.0;
    const QDir drm(QStringLiteral("/sys/class/drm"));
    const QStringList entries = drm.entryList(
        QStringList{QStringLiteral("card[0-9]*")}, QDir::Dirs | QDir::NoDotAndDotDot);
    for (const QString &entry : entries) {
        if (entry.contains(QLatin1Char('-')))
            continue;
        QFile file(drm.filePath(entry + QStringLiteral("/device/gpu_busy_percent")));
        if (!file.open(QIODevice::ReadOnly))
            continue;
        bool ok = false;
        const double value = QString::fromLatin1(file.readAll()).trimmed().toDouble(&ok);
        if (ok)
            result = std::max(result, value);
    }
    return result;
}

} // namespace

FrameProbe::FrameProbe(QQuickItem *parent)
    : QQuickItem(parent)
{
    setFlag(ItemHasContents, true);
    setAcceptedMouseButtons(Qt::NoButton);
    setFiltersChildMouseEvents(false);
    connect(this, &QQuickItem::windowChanged, this, &FrameProbe::attachWindow);
}

FrameProbe::~FrameProbe()
{
    detachWindow();
}

void FrameProbe::setRunning(bool running)
{
    if (this->running() == running)
        return;
    if (running) {
        reset();
        m_running.store(true, std::memory_order_relaxed);
        update();
    } else {
        {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_endNs = nowNs();
        }
        m_running.store(false, std::memory_order_relaxed);
    }
    emit runningChanged();
}

void FrameProbe::setAnimate(bool animate)
{
    if (this->animate() == animate)
        return;
    m_animate.store(animate, std::memory_order_relaxed);
    emit animateChanged();
    if (animate && running())
        update();
}

void FrameProbe::setTargetHz(int hz)
{
    hz = std::max(1, hz);
    if (targetHz() == hz)
        return;
    m_targetHz.store(hz, std::memory_order_relaxed);
    emit targetHzChanged();
}

QString FrameProbe::reportJson() const
{
    std::vector<double> intervalsMs;
    std::vector<double> syncRenderMs;
    std::vector<double> swapMs;
    std::vector<double> gpuBusyPercent;
    qint64 firstSwapNs = -1;
    qint64 lastSwapNs = -1;
    qint64 startNs = -1;
    qint64 endNs = -1;
    qint64 cpuStartUserUs = 0;
    qint64 cpuStartSysUs = 0;

    {
        std::lock_guard<std::mutex> lock(m_mutex);
        intervalsMs = m_intervalsMs;
        syncRenderMs = m_syncRenderMs;
        swapMs = m_swapMs;
        gpuBusyPercent = m_gpuBusyPercent;
        firstSwapNs = m_firstSwapNs;
        lastSwapNs = m_lastSwapNs;
        startNs = m_startNs;
        endNs = m_endNs > 0 ? m_endNs : nowNs();
        cpuStartUserUs = m_cpuStartUserUs;
        cpuStartSysUs = m_cpuStartSysUs;
    }

    qint64 cpuUserUs = 0;
    qint64 cpuSysUs = 0;
    readCpuUsage(&cpuUserUs, &cpuSysUs);

    const int frameCount = static_cast<int>(intervalsMs.size()) + (firstSwapNs >= 0 ? 1 : 0);
    const double wallMs = (startNs >= 0 && endNs >= startNs)
        ? nsToMs(static_cast<double>(endNs - startNs))
        : 0.0;
    const double durationMs = (firstSwapNs >= 0 && lastSwapNs >= firstSwapNs)
        ? nsToMs(static_cast<double>(lastSwapNs - firstSwapNs))
        : 0.0;
    const double fps = (durationMs > 0.0 && frameCount > 1)
        ? static_cast<double>(frameCount - 1) / (durationMs / 1000.0)
        : 0.0;
    const double cpuUserMs = static_cast<double>(cpuUserUs - cpuStartUserUs) / 1000.0;
    const double cpuSysMs = static_cast<double>(cpuSysUs - cpuStartSysUs) / 1000.0;
    const double cpuPercent = wallMs > 0.0
        ? (cpuUserMs + cpuSysMs) / wallMs * 100.0
        : 0.0;

    const int hz = targetHz();
    const double periodMs = 1000.0 / static_cast<double>(hz);
    int droppedFrames = 0;
    int missedFrames = 0;
    for (double intervalMs : intervalsMs) {
        if (intervalMs > periodMs * 1.5)
            ++droppedFrames;
        const long long steps = std::llround(intervalMs / periodMs);
        if (steps > 1)
            missedFrames += static_cast<int>(steps - 1);
    }

    QJsonObject report;
    report.insert(QStringLiteral("frameCount"), frameCount);
    report.insert(QStringLiteral("wallMs"), wallMs);
    report.insert(QStringLiteral("durationMs"), durationMs);
    report.insert(QStringLiteral("fps"), fps);
    report.insert(QStringLiteral("targetHz"), hz);
    report.insert(QStringLiteral("intervalsMs"), statsObject(intervalsMs));
    report.insert(QStringLiteral("droppedFrames"), droppedFrames);
    report.insert(QStringLiteral("missedFrames"), missedFrames);
    report.insert(QStringLiteral("cpuUserMs"), cpuUserMs);
    report.insert(QStringLiteral("cpuSysMs"), cpuSysMs);
    report.insert(QStringLiteral("cpuPercent"), cpuPercent);
    report.insert(QStringLiteral("syncRenderMs"), statsObject(syncRenderMs));
    report.insert(QStringLiteral("swapMs"), statsObject(swapMs));
    if (gpuBusyPercent.empty())
        report.insert(QStringLiteral("gpuBusyPercent"), QJsonValue(QJsonValue::Null));
    else
        report.insert(QStringLiteral("gpuBusyPercent"), statsObject(gpuBusyPercent));
    return QString::fromUtf8(
        QJsonDocument(report).toJson(QJsonDocument::Compact));
}

void FrameProbe::reset()
{
    {
        std::lock_guard<std::mutex> lock(m_mutex);
        resetLocked();
    }
    if (running())
        update();
}

bool FrameProbe::writeTextFile(const QString &path, const QString &contents) const
{
    if (path.isEmpty())
        return false;
    QFile file(path);
    if (!file.open(QIODevice::WriteOnly | QIODevice::Truncate))
        return false;
    const QByteArray bytes = contents.toUtf8();
    return file.write(bytes) == bytes.size();
}

bool FrameProbe::grabWindowToPng(const QString &path) const
{
    if (!m_window || path.isEmpty())
        return false;
    const QImage image = m_window->grabWindow();
    return !image.isNull() && image.save(path);
}

void FrameProbe::resetLocked()
{
    m_intervalsMs.clear();
    m_syncRenderMs.clear();
    m_swapMs.clear();
    m_gpuBusyPercent.clear();
    m_firstSwapNs = -1;
    m_lastSwapNs = -1;
    m_frameBeforeSyncNs = -1;
    m_frameAfterRenderNs = -1;
    m_startNs = nowNs();
    m_endNs = -1;
    readCpuUsage(&m_cpuStartUserUs, &m_cpuStartSysUs);
}

void FrameProbe::attachWindow(QQuickWindow *window)
{
    if (m_window == window)
        return;
    detachWindow();
    m_window = window;
    if (!m_window)
        return;

    m_connections.reserve(4);
    m_connections.append(connect(
        m_window, &QQuickWindow::beforeSynchronizing, this,
        [this] { recordBeforeSynchronizing(); }, Qt::DirectConnection));
    m_connections.append(connect(
        m_window, &QQuickWindow::afterRendering, this,
        [this] { recordAfterRendering(); }, Qt::DirectConnection));
    m_connections.append(connect(
        m_window, &QQuickWindow::frameSwapped, this,
        [this] { recordFrameSwapped(); }, Qt::DirectConnection));
    // 默认 AutoConnection：若 frameSwapped 在渲染线程发出，会安全地排队回 GUI 线程。
    m_connections.append(connect(
        m_window, &QQuickWindow::frameSwapped, this,
        [this] { scheduleNextFrame(); }));
}

void FrameProbe::detachWindow()
{
    for (const QMetaObject::Connection &connection : std::as_const(m_connections))
        disconnect(connection);
    m_connections.clear();
    m_window = nullptr;
}

void FrameProbe::recordBeforeSynchronizing()
{
    if (!running())
        return;
    const qint64 timestamp = nowNs();
    std::lock_guard<std::mutex> lock(m_mutex);
    m_frameBeforeSyncNs = timestamp;
    m_frameAfterRenderNs = -1;
}

void FrameProbe::recordAfterRendering()
{
    if (!running())
        return;
    const qint64 timestamp = nowNs();
    std::lock_guard<std::mutex> lock(m_mutex);
    if (m_frameBeforeSyncNs >= 0)
        m_frameAfterRenderNs = timestamp;
}

void FrameProbe::recordFrameSwapped()
{
    if (!running())
        return;
    const qint64 timestamp = nowNs();
    const double gpuBusyPercent = readGpuBusyPercent();
    std::lock_guard<std::mutex> lock(m_mutex);
    if (gpuBusyPercent >= 0.0)
        m_gpuBusyPercent.push_back(gpuBusyPercent);
    if (m_lastSwapNs >= 0)
        m_intervalsMs.push_back(nsToMs(static_cast<double>(timestamp - m_lastSwapNs)));
    if (m_firstSwapNs < 0)
        m_firstSwapNs = timestamp;
    m_lastSwapNs = timestamp;

    if (m_frameBeforeSyncNs >= 0 && m_frameAfterRenderNs >= m_frameBeforeSyncNs) {
        m_syncRenderMs.push_back(
            nsToMs(static_cast<double>(m_frameAfterRenderNs - m_frameBeforeSyncNs)));
    }
    if (m_frameAfterRenderNs >= 0 && timestamp >= m_frameAfterRenderNs) {
        m_swapMs.push_back(
            nsToMs(static_cast<double>(timestamp - m_frameAfterRenderNs)));
    }
    m_frameBeforeSyncNs = -1;
    m_frameAfterRenderNs = -1;
}

void FrameProbe::scheduleNextFrame()
{
    if (running() && animate())
        update();
}

QSGNode *FrameProbe::updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *)
{
    return oldNode;
}

void FrameProbe::readCpuUsage(qint64 *userUs, qint64 *sysUs)
{
    struct rusage usage {};
    if (getrusage(RUSAGE_SELF, &usage) != 0) {
        *userUs = 0;
        *sysUs = 0;
        return;
    }
    *userUs = static_cast<qint64>(usage.ru_utime.tv_sec) * 1000000LL
        + static_cast<qint64>(usage.ru_utime.tv_usec);
    *sysUs = static_cast<qint64>(usage.ru_stime.tv_sec) * 1000000LL
        + static_cast<qint64>(usage.ru_stime.tv_usec);
}
