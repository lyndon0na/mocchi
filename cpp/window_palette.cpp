#include "window_palette.h"
#include "xdg.h"

#include <QCoreApplication>
#include <QDir>
#include <QEvent>
#include <QFile>
#include <QGuiApplication>
#include <QPalette>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QSettings>
#include <QTimer>
#include <QUuid>
#include <QtGui/qguiapplication_platform.h>

#include <wayland-client.h>

#include <cstring>

namespace {

extern const struct wl_interface paletteInterface;

static const struct wl_interface *palette_types[] = {
    nullptr,
    &paletteInterface,
    &wl_surface_interface,
};

static const struct wl_message palette_requests[] = {
    { "set_palette", "s", palette_types },
    { "release", "", palette_types },
};

const struct wl_interface paletteInterface = {
    "org_kde_kwin_server_decoration_palette", 1,
    2, palette_requests,
    0, nullptr,
};

static const struct wl_message palette_manager_requests[] = {
    { "create", "no", palette_types + 1 },
};

const struct wl_interface paletteManagerInterface = {
    "org_kde_kwin_server_decoration_palette_manager", 1,
    1, palette_manager_requests,
    0, nullptr,
};

KWinDecorationPalette *createPalette(KWinDecorationPaletteManager *manager, wl_surface *surface)
{
    auto *proxy = reinterpret_cast<wl_proxy *>(manager);
    return reinterpret_cast<KWinDecorationPalette *>(wl_proxy_marshal_flags(
        proxy, 0, &paletteInterface, wl_proxy_get_version(proxy), 0, nullptr, surface));
}

void setPalette(KWinDecorationPalette *palette, const char *name)
{
    auto *proxy = reinterpret_cast<wl_proxy *>(palette);
    wl_proxy_marshal_flags(proxy, 0, nullptr, wl_proxy_get_version(proxy), 0, name);
}

void releasePalette(KWinDecorationPalette *palette)
{
    auto *proxy = reinterpret_cast<wl_proxy *>(palette);
    wl_proxy_marshal_flags(proxy, 1, nullptr, wl_proxy_get_version(proxy),
                          WL_MARSHAL_FLAG_DESTROY);
}

QColor mixColor(const QColor &a, const QColor &b, qreal amount)
{
    const qreal t = qBound<qreal>(0.0, amount, 1.0);
    return QColor::fromRgbF(a.redF() + (b.redF() - a.redF()) * t,
                            a.greenF() + (b.greenF() - a.greenF()) * t,
                            a.blueF() + (b.blueF() - a.blueF()) * t);
}

QColor colorFrom(const QVariantMap &colors, const QString &key, const QColor &fallback)
{
    const auto it = colors.constFind(key);
    if (it == colors.constEnd())
        return fallback;
    QColor color = it->value<QColor>();
    if (!color.isValid())
        color = QColor(it->toString());
    return color.isValid() ? color : fallback;
}

QString paletteRuntimeRoot()
{
    const QString runtimeDir = MocchiXdg::runtimeDir();
    if (runtimeDir.isEmpty())
        return QString();
    return QDir(runtimeDir).filePath(QStringLiteral("io.github.lyndon0na.Mocchi/titlebar"));
}

double systemFrameContrast()
{
    const QString path = QDir(MocchiXdg::configHome()).filePath(QStringLiteral("kdeglobals"));
    QSettings settings(path, QSettings::IniFormat);
    bool ok = false;
    const double value = settings.value(QStringLiteral("KDE/frameContrast")).toDouble(&ok);
    return ok ? qBound(0.0, value, 1.0) : 0.2;
}

QString buildColorScheme(const QVariantMap &colors)
{
    const QColor background = colorFrom(colors, QStringLiteral("background"), QColor());
    if (!background.isValid())
        return QString();

    const auto rgb = [&background](const QColor &color) {
        QColor solid = color;
        if (solid.alpha() < 255) {
            const qreal alpha = solid.alphaF();
            const qreal rest = 1.0 - alpha;
            solid = QColor::fromRgbF(
                solid.redF() * alpha + background.redF() * rest,
                solid.greenF() * alpha + background.greenF() * rest,
                solid.blueF() * alpha + background.blueF() * rest);
        }
        return QStringLiteral("%1,%2,%3")
            .arg(solid.red())
            .arg(solid.green())
            .arg(solid.blue());
    };

    const QColor backgroundAlt = colorFrom(colors, QStringLiteral("backgroundAlt"), background);
    const QColor foreground = colorFrom(colors, QStringLiteral("foreground"), background);
    const QColor foregroundInactive = colorFrom(colors, QStringLiteral("foregroundInactive"),
                                                foreground);
    const QColor foregroundMuted = colorFrom(colors, QStringLiteral("foregroundMuted"),
                                             foregroundInactive);
    const QColor base = colorFrom(colors, QStringLiteral("base"), background);
    const QColor surfaceRaised = colorFrom(colors, QStringLiteral("surfaceRaised"), background);
    const QColor button = colorFrom(colors, QStringLiteral("button"), surfaceRaised);
    const QColor accent = colorFrom(colors, QStringLiteral("accent"), foreground);
    const QColor accentForeground = colorFrom(colors, QStringLiteral("accentForeground"),
                                              background);
    const QColor accentText = colorFrom(colors, QStringLiteral("accentText"), accent);
    const QColor danger = colorFrom(colors, QStringLiteral("danger"), accent);
    const QColor success = colorFrom(colors, QStringLiteral("success"), accent);
    const QColor neutral = mixColor(accent, danger, 0.45);
    const QColor buttonAlt = mixColor(button, background, 0.5);
    const QColor viewAlt = mixColor(base, surfaceRaised, 0.5);
    const QColor tooltipAlt = mixColor(surfaceRaised, background, 0.5);
    // Breeze 用 [WM] frame 与 [Colors:View] ForegroundNormal 混合出窗口边框线。
    // 这两项保持系统主题色，避免页面配色或全屏退出后的缓存把边框线染色。
    const QPalette systemPalette = QGuiApplication::palette();
    const QColor systemFrame = systemPalette.color(QPalette::Active, QPalette::Window);
    const QColor systemText = systemPalette.color(QPalette::Active, QPalette::Text);

    QString out;
    out.reserve(4096);
    const auto line = [&out](const QString &text) {
        out += text;
        out += QLatin1Char('\n');
    };
    const auto writeGroup = [&](const QString &name, const QColor &bg, const QColor &alt,
                                const QColor &fg, const QColor &inactiveFg) {
        line(QStringLiteral("[%1]").arg(name));
        line(QStringLiteral("BackgroundAlternate=%1").arg(rgb(alt)));
        line(QStringLiteral("BackgroundNormal=%1").arg(rgb(bg)));
        line(QStringLiteral("DecorationFocus=%1").arg(rgb(accent)));
        line(QStringLiteral("DecorationHover=%1").arg(rgb(accent)));
        line(QStringLiteral("ForegroundActive=%1").arg(rgb(accentText)));
        line(QStringLiteral("ForegroundInactive=%1").arg(rgb(inactiveFg)));
        line(QStringLiteral("ForegroundLink=%1").arg(rgb(accentText)));
        line(QStringLiteral("ForegroundNegative=%1").arg(rgb(danger)));
        line(QStringLiteral("ForegroundNeutral=%1").arg(rgb(neutral)));
        line(QStringLiteral("ForegroundNormal=%1").arg(rgb(fg)));
        line(QStringLiteral("ForegroundPositive=%1").arg(rgb(success)));
        line(QStringLiteral("ForegroundVisited=%1").arg(rgb(accentText)));
        line(QString());
    };

    line(QStringLiteral("[ColorEffects:Disabled]"));
    line(QStringLiteral("Color=56,56,56"));
    line(QStringLiteral("ColorAmount=0"));
    line(QStringLiteral("ColorEffect=0"));
    line(QStringLiteral("ContrastAmount=0.65"));
    line(QStringLiteral("ContrastEffect=1"));
    line(QStringLiteral("IntensityAmount=0.1"));
    line(QStringLiteral("IntensityEffect=2"));
    line(QString());

    line(QStringLiteral("[ColorEffects:Inactive]"));
    line(QStringLiteral("ChangeSelectionColor=true"));
    line(QStringLiteral("Color=112,111,110"));
    line(QStringLiteral("ColorAmount=0.025"));
    line(QStringLiteral("ColorEffect=2"));
    line(QStringLiteral("ContrastAmount=0.1"));
    line(QStringLiteral("ContrastEffect=2"));
    line(QStringLiteral("Enable=false"));
    line(QStringLiteral("IntensityAmount=0"));
    line(QStringLiteral("IntensityEffect=0"));
    line(QString());

    writeGroup(QStringLiteral("Colors:Button"), button, buttonAlt, foreground, foregroundInactive);
    writeGroup(QStringLiteral("Colors:Complementary"), background, backgroundAlt, foreground,
               foregroundInactive);

    line(QStringLiteral("[Colors:Selection]"));
    line(QStringLiteral("BackgroundAlternate=%1").arg(rgb(accent)));
    line(QStringLiteral("BackgroundNormal=%1").arg(rgb(accent)));
    line(QStringLiteral("DecorationFocus=%1").arg(rgb(accent)));
    line(QStringLiteral("DecorationHover=%1").arg(rgb(accent)));
    line(QStringLiteral("ForegroundActive=%1").arg(rgb(accentForeground)));
    line(QStringLiteral("ForegroundInactive=%1").arg(rgb(accentForeground)));
    line(QStringLiteral("ForegroundLink=%1").arg(rgb(accentForeground)));
    line(QStringLiteral("ForegroundNegative=%1").arg(rgb(accentForeground)));
    line(QStringLiteral("ForegroundNeutral=%1").arg(rgb(accentForeground)));
    line(QStringLiteral("ForegroundNormal=%1").arg(rgb(accentForeground)));
    line(QStringLiteral("ForegroundPositive=%1").arg(rgb(accentForeground)));
    line(QStringLiteral("ForegroundVisited=%1").arg(rgb(accentForeground)));
    line(QString());

    writeGroup(QStringLiteral("Colors:Tooltip"), surfaceRaised, tooltipAlt, foreground,
               foregroundInactive);
    writeGroup(QStringLiteral("Colors:View"), base, viewAlt, systemText, foregroundInactive);
    writeGroup(QStringLiteral("Colors:Window"), background, backgroundAlt, foreground,
               foregroundMuted);

    line(QStringLiteral("[General]"));
    line(QStringLiteral("ColorScheme=mocchi-titlebar"));
    line(QStringLiteral("Name=Mocchi Titlebar"));
    line(QString());
    line(QStringLiteral("[KDE]"));
    line(QStringLiteral("contrast=4"));
    line(QStringLiteral("frameContrast=%1").arg(systemFrameContrast()));
    line(QString());
    line(QStringLiteral("[WM]"));
    line(QStringLiteral("activeBackground=%1").arg(rgb(background)));
    line(QStringLiteral("activeBlend=%1").arg(rgb(background)));
    line(QStringLiteral("activeForeground=%1").arg(rgb(foreground)));
    line(QStringLiteral("inactiveBackground=%1").arg(rgb(background)));
    line(QStringLiteral("inactiveBlend=%1").arg(rgb(background)));
    line(QStringLiteral("inactiveForeground=%1").arg(rgb(foregroundMuted)));
    line(QStringLiteral("frame=%1").arg(rgb(systemFrame)));
    line(QStringLiteral("inactiveFrame=%1").arg(rgb(systemFrame)));
    return out;
}

} // namespace

extern "C" void mocchi_install_window_palette(void *engine)
{
    auto *qmlEngine = static_cast<QQmlApplicationEngine *>(engine);
    if (!qmlEngine)
        return;
    auto *palette = new WindowPalette(qmlEngine);
    qmlEngine->rootContext()->setContextProperty(QStringLiteral("WindowPalette"), palette);
}

WindowPalette::WindowPalette(QObject *parent)
    : QObject(parent)
{
    if (qApp)
        qApp->installEventFilter(this);
}

WindowPalette::~WindowPalette()
{
    if (QCoreApplication::instance())
        QCoreApplication::instance()->removeEventFilter(this);
    if (m_palette) {
        if (m_display) {
            setPalette(m_palette, "kdeglobals");
            wl_display_flush(m_display);
        }
        releasePalette(m_palette);
        if (m_display)
            wl_display_flush(m_display);
        m_palette = nullptr;
    }
    if (m_manager)
        wl_proxy_destroy(reinterpret_cast<wl_proxy *>(m_manager));
    if (m_registry)
        wl_registry_destroy(m_registry);
    if (m_queue)
        wl_event_queue_destroy(m_queue);
    if (!m_runtimeDir.isEmpty())
        QDir(m_runtimeDir).removeRecursively();
}

bool WindowPalette::eventFilter(QObject *watched, QEvent *event)
{
    if (watched == qApp && event->type() == QEvent::ApplicationPaletteChange) {
        m_recreatePalette = true;
        schedulePaletteReapply();
    }
    return QObject::eventFilter(watched, event);
}

void WindowPalette::registryGlobal(void *data, wl_registry *registry, uint32_t name,
                                   const char *interface, uint32_t version)
{
    (void)version;
    auto *self = static_cast<WindowPalette *>(data);
    if (std::strcmp(interface, paletteManagerInterface.name) == 0)
        self->bindManager(registry, name);
}

void WindowPalette::registryGlobalRemove(void *, wl_registry *, uint32_t)
{
}

void WindowPalette::bindManager(wl_registry *registry, uint32_t name)
{
    if (m_manager)
        return;
    m_manager = static_cast<KWinDecorationPaletteManager *>(
        wl_registry_bind(registry, name, &paletteManagerInterface, 1));
    if (m_manager)
        wl_proxy_set_queue(reinterpret_cast<wl_proxy *>(m_manager), m_queue);
}

bool WindowPalette::ensureManager()
{
    if (m_manager)
        return true;
    if (m_managerResolved)
        return false;

    auto *waylandApp = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>();
    if (!waylandApp || !waylandApp->display()) {
        m_managerResolved = true;
        return false;
    }
    if (!m_display) {
        m_display = waylandApp->display();
        m_queue = wl_display_create_queue(m_display);
        if (!m_queue) {
            m_managerResolved = true;
            return false;
        }
        m_registry = wl_display_get_registry(m_display);
        if (!m_registry) {
            wl_event_queue_destroy(m_queue);
            m_queue = nullptr;
            m_managerResolved = true;
            return false;
        }
        wl_proxy_set_queue(reinterpret_cast<wl_proxy *>(m_registry), m_queue);
        static const wl_registry_listener listener = {
            registryGlobal,
            registryGlobalRemove,
        };
        wl_registry_add_listener(m_registry, &listener, this);
    }
    if (wl_display_roundtrip_queue(m_display, m_queue) < 0) {
        m_managerResolved = true;
        return false;
    }
    m_managerResolved = true;
    return m_manager != nullptr;
}

bool WindowPalette::ensurePalette(QWindow *window, bool recreate)
{
    if (!window || !ensureManager())
        return false;
    const WId id = window->winId();
    if (id < 0x10000)
        return false;
    auto *surface = reinterpret_cast<wl_surface *>(id);
    if (!recreate && m_palette && m_surface == surface)
        return true;
    if (m_palette) {
        releasePalette(m_palette);
        m_palette = nullptr;
    }
    m_surface = surface;
    m_palette = createPalette(m_manager, surface);
    if (!m_palette)
        return false;
    wl_proxy_set_queue(reinterpret_cast<wl_proxy *>(m_palette), m_queue);
    m_lastContent.clear();
    wl_display_flush(m_display);
    return true;
}

QString WindowPalette::writePaletteFile(const QString &content)
{
    if (m_runtimeDir.isEmpty()) {
        const QString root = paletteRuntimeRoot();
        if (!root.isEmpty() && QDir().mkpath(root)) {
            QFile::setPermissions(root, QFileDevice::ReadOwner | QFileDevice::WriteOwner
                                            | QFileDevice::ExeOwner);
            const QString id = QUuid::createUuid().toString(QUuid::WithoutBraces);
            const QString instanceDir = QDir(root).filePath(QStringLiteral("run-%1").arg(id));
            if (QDir().mkpath(instanceDir)) {
                QFile::setPermissions(instanceDir,
                                      QFileDevice::ReadOwner | QFileDevice::WriteOwner
                                          | QFileDevice::ExeOwner);
                m_runtimeDir = instanceDir;
            }
        }
        if (m_runtimeDir.isEmpty()) {
            // XDG_RUNTIME_DIR 缺失或不安全时也不能丢掉标题栏配色：
            // 退回临时目录下随机命名的私有目录，避免使用共享固定路径。
            QString tempRoot = QDir::tempPath();
            if (!QDir::isAbsolutePath(tempRoot))
                tempRoot = QStringLiteral("/tmp");
            const QString id = QUuid::createUuid().toString(QUuid::WithoutBraces);
            const QString name = QStringLiteral("mocchi-titlebar-%1").arg(id);
            if (!QDir(tempRoot).mkdir(name))
                return QString();
            const QString instanceDir = QDir(tempRoot).filePath(name);
            QFile::setPermissions(instanceDir,
                                  QFileDevice::ReadOwner | QFileDevice::WriteOwner
                                      | QFileDevice::ExeOwner);
            m_runtimeDir = instanceDir;
        }
    }
    const QString path = m_runtimeDir + QStringLiteral("/%1.colors").arg(++m_revision);
    QFile file(path);
    if (!file.open(QIODevice::WriteOnly | QIODevice::Truncate))
        return QString();
    file.setPermissions(QFileDevice::ReadOwner | QFileDevice::WriteOwner);
    const QByteArray data = content.toUtf8();
    if (file.write(data) != data.size()) {
        file.close();
        file.remove();
        return QString();
    }
    file.close();
    return path;
}

void WindowPalette::scheduleRetry()
{
    if (m_retryScheduled || m_retries >= 20)
        return;
    m_retryScheduled = true;
    ++m_retries;
    QTimer::singleShot(80, this, [this]() {
        m_retryScheduled = false;
        if (!m_pendingWindow || m_pendingColors.isEmpty())
            return;
        apply(m_pendingWindow, m_pendingColors, m_pendingForce);
    });
}

void WindowPalette::schedulePaletteReapply()
{
    if (m_reapplyScheduled)
        return;
    m_reapplyScheduled = true;
    QTimer::singleShot(0, this, [this]() {
        m_reapplyScheduled = false;
        reapplyPalette();
    });
}

void WindowPalette::reapplyPalette()
{
    if (!m_customApplied || !m_window || !m_display || m_lastPath.isEmpty())
        return;
    if (m_window->visibility() == QWindow::FullScreen)
        return;
    if (!ensurePalette(m_window, m_recreatePalette))
        return;
    m_recreatePalette = false;
    const QByteArray encoded = QFile::encodeName(m_lastPath);
    setPalette(m_palette, encoded.constData());
    wl_display_flush(m_display);
}

void WindowPalette::apply(QObject *window, const QVariantMap &colors, bool force)
{
    auto *win = qobject_cast<QWindow *>(window);
    if (!win || colors.isEmpty())
        return;
    const QString content = buildColorScheme(colors);
    if (content.isEmpty())
        return;
    if (!ensureManager()) {
        m_pendingWindow = nullptr;
        m_pendingColors.clear();
        m_pendingForce = false;
        return;
    }
    if (!ensurePalette(win, m_recreatePalette)) {
        m_pendingWindow = win;
        m_pendingColors = colors;
        m_pendingForce = force;
        scheduleRetry();
        return;
    }
    m_recreatePalette = false;
    m_pendingWindow = nullptr;
    m_pendingColors.clear();
    m_pendingForce = false;
    m_retries = 0;

    if (!force && m_customApplied && content == m_lastContent)
        return;

    const QString path = writePaletteFile(content);
    if (path.isEmpty())
        return;
    const QByteArray encoded = QFile::encodeName(path);
    setPalette(m_palette, encoded.constData());
    wl_display_flush(m_display);
    m_lastContent = content;
    m_lastPath = path;
    m_window = win;
    m_customApplied = true;
}

void WindowPalette::reset(QObject *window)
{
    m_pendingWindow = nullptr;
    m_pendingColors.clear();
    m_pendingForce = false;
    m_retries = 0;
    if (!m_customApplied)
        return;
    auto *win = qobject_cast<QWindow *>(window);
    if (!win || !ensurePalette(win, m_recreatePalette))
        return;
    m_recreatePalette = false;
    setPalette(m_palette, "kdeglobals");
    wl_display_flush(m_display);
    m_customApplied = false;
    m_lastContent.clear();
    m_lastPath.clear();
}
