#pragma once

#include <QColor>
#include <QObject>
#include <QPointer>
#include <QString>
#include <QVariant>
#include <QWindow>

#include <cstdint>

class QEvent;
struct wl_display;
struct wl_event_queue;
struct wl_registry;
struct wl_surface;
struct KWinDecorationPaletteManager;
struct KWinDecorationPalette;

extern "C" void mocchi_install_window_palette(void *engine);

// 页面配色变化时，通过 KWin 的 server-side decoration palette 协议同步系统
// 标题栏配色；无页面专属配色时使用基础主题。非 KDE Wayland 静默跳过。
class WindowPalette : public QObject
{
    Q_OBJECT

public:
    explicit WindowPalette(QObject *parent = nullptr);
    ~WindowPalette() override;

    Q_INVOKABLE void apply(QObject *window, const QVariantMap &colors, bool force = false);
    Q_INVOKABLE void reset(QObject *window);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    static void registryGlobal(void *data, wl_registry *registry, uint32_t name,
                               const char *interface, uint32_t version);
    static void registryGlobalRemove(void *data, wl_registry *registry, uint32_t name);

    bool ensureManager();
    bool ensurePalette(QWindow *window, bool recreate = false);
    void bindManager(wl_registry *registry, uint32_t name);
    QString writePaletteFile(const QString &content);
    void scheduleRetry();
    void schedulePaletteReapply();
    void reapplyPalette();

    QPointer<QWindow> m_pendingWindow;
    QPointer<QWindow> m_window;
    QVariantMap m_pendingColors;
    bool m_pendingForce = false;
    wl_display *m_display = nullptr;
    wl_event_queue *m_queue = nullptr;
    wl_registry *m_registry = nullptr;
    KWinDecorationPaletteManager *m_manager = nullptr;
    KWinDecorationPalette *m_palette = nullptr;
    wl_surface *m_surface = nullptr;
    QString m_runtimeDir;
    QString m_lastContent;
    QString m_lastPath;
    int m_revision = 0;
    int m_retries = 0;
    bool m_managerResolved = false;
    bool m_customApplied = false;
    bool m_retryScheduled = false;
    bool m_reapplyScheduled = false;
    bool m_recreatePalette = false;
};
