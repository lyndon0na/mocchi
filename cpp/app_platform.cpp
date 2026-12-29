#include "app_platform.h"

#include <QtCore/qglobal.h>
#include <QGuiApplication>
#include <QIcon>
#include <QString>

#include <cstdio>

extern "C" void mocchi_install_app_icon()
{
    // 优先走图标主题：KWin 收到能解析的 icon name 后会忽略应用自带的
    // 像素 buffer，避开 KWin 6.8.4 在 xdg_toplevel_icon_v1 上把半透明
    // 边缘画花的问题（KDE Bug 530518）。内置 SVG 仅作为未安装图标时的回退。
    QIcon icon = QIcon::fromTheme(QStringLiteral("io.github.lyndon0na.Mocchi"));
    if (icon.isNull()) {
        icon = QIcon(QStringLiteral(":/assets/icon.svg"));
    }
    QGuiApplication::setWindowIcon(icon);
}

extern "C" void mocchi_install_message_handler()
{
    qInstallMessageHandler([](QtMsgType type, const QMessageLogContext &, const QString &message) {
        const char *level = "info";
        switch (type) {
        case QtDebugMsg:
            level = "debug";
            break;
        case QtInfoMsg:
            level = "info";
            break;
        case QtWarningMsg:
            level = "warning";
            break;
        case QtCriticalMsg:
            level = "critical";
            break;
        case QtFatalMsg:
            level = "fatal";
            break;
        }
        std::fprintf(stderr, "[qt:%s] %s\n", level, message.toUtf8().constData());
        std::fflush(stderr);
    });
}
