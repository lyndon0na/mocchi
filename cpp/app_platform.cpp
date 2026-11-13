#include "app_platform.h"

#include <QtCore/qglobal.h>
#include <QString>

#include <cstdio>

extern "C" void ani_install_message_handler()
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
