#include <QAction>
#include <QApplication>
#include <QByteArray>
#include <QIcon>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMenu>
#include <QMessageBox>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QPointer>
#include <QSocketNotifier>
#include <QSystemTrayIcon>
#include <QStringList>
#include <functional>
#include <cerrno>
#include <cstdio>
#include <fcntl.h>
#include <unistd.h>

namespace {
constexpr int kMaxLine = 64 * 1024;
constexpr int kMaxAgents = 100;

// The M follows the path in the repository's app-icon.svg, rendered in white
// without the app icon's opaque background so it remains legible in Waybar.
QIcon trayIcon() {
    QPixmap image(64, 64);
    image.fill(Qt::transparent);
    QPainter painter(&image);
    painter.setRenderHint(QPainter::Antialiasing);
    painter.translate(32, 32);
    painter.scale(64.0 * 0.76 / 470.0, 64.0 * 0.76 / 470.0);
    painter.translate(-512, -518);
    QPainterPath mark;
    mark.moveTo(277, 671); mark.lineTo(277, 365); mark.lineTo(351, 365);
    mark.lineTo(512, 531); mark.lineTo(673, 365); mark.lineTo(747, 365);
    mark.lineTo(747, 671); mark.lineTo(664, 671); mark.lineTo(664, 491);
    mark.lineTo(512, 645); mark.lineTo(360, 491); mark.lineTo(360, 671);
    mark.closeSubpath();
    painter.setPen(QPen(QColor(25, 25, 25, 220), 35, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
    painter.setBrush(Qt::white);
    painter.drawPath(mark);
    return QIcon(image);
}

QString safeLabel(const QString &value, int limit = 120) {
    QString result;
    for (const QChar c : value) {
        if (result.size() >= limit) { result += QChar(0x2026); break; }
        if (c.isPrint()) result += c;
        else result += QLatin1Char(' ');
    }
    // QAction treats ampersands as mnemonic markers.
    result.replace(QStringLiteral("&"), QStringLiteral("&&"));
    return result;
}

class Tray {
public:
    explicit Tray(bool smoke = false) : icon(trayIcon()), smokeMode(smoke) {
        open = menu.addAction(QStringLiteral("Open Monitter"), [&] { send("open"); });
        status = menu.addAction(QStringLiteral("Status: Connecting…"));
        status->setEnabled(false);
        agents = menu.addMenu(QStringLiteral("Running agents"));
        menu.addSeparator();
        restartWindow = menu.addAction(QStringLiteral("Restart window"), [&] { send("restart_gui"); });
        restartIdle = menu.addAction(QStringLiteral("Restart Monitter when agents finish"), [&] { send("restart_when_idle"); });
        restartNow = menu.addAction(QStringLiteral("Restart Monitter now…"), [&] {
            send("request_restart_now");
        });
        retry = menu.addAction(QStringLiteral("Retry pending restart"), [&] { send("retry_restart"); });
        cancel = menu.addAction(QStringLiteral("Cancel pending restart"), [&] { send("cancel_restart"); });
        menu.addSeparator();
        quit = menu.addAction(QStringLiteral("Quit Monitter…"), [&] {
            if (confirm(QStringLiteral("Quit Monitter?"),
                        QStringLiteral("This will stop the backend and running agents.")) && quit->isEnabled()) send("quit");
        });
        icon.setContextMenu(&menu);
        icon.setToolTip(QStringLiteral("Monitter"));
        QObject::connect(&icon, &QSystemTrayIcon::activated, [&](QSystemTrayIcon::ActivationReason reason) {
            if (reason == QSystemTrayIcon::Trigger && open->isEnabled()) send("open");
        });
        update(QJsonObject());
        if (!smokeMode) icon.show(); // Registration may succeed later when a tray host appears.
    }

    void update(const QJsonObject &state) {
        const QString text = state.value(QStringLiteral("status")).toString(QStringLiteral("Connecting…"));
        status->setText(QStringLiteral("Status: ") + safeLabel(text));
        const QString tooltip = QStringLiteral("Monitter — ") + text.left(120);
        if (icon.toolTip() != tooltip) icon.setToolTip(tooltip);
        const QJsonArray list = state.value(QStringLiteral("activeAgents")).toArray();
        if (!agentsInitialized || list != lastAgents) {
            agentsInitialized = true;
            lastAgents = list;
            // Qt's D-Bus menu IDs wrap after 65,536 allocations. Rebuilding
            // this submenu can silently disconnect permanent restart actions.
            // Keep at most kMaxAgents + 1 slots for the lifetime of the menu.
            const auto slotsInUse = agents->actions();
            int count = 0;
            auto showEntry = [&](const QString &label) {
                QAction *entry = slotsInUse.value(count++);
                if (!entry) {
                    entry = agents->addAction(label);
                    entry->setEnabled(false);
                } else {
                    if (entry->text() != label) entry->setText(label);
                    entry->setVisible(true);
                }
            };
            for (const QJsonValue &value : list) {
                if (!value.isString()) continue;
                if (count >= kMaxAgents) {
                    showEntry(QStringLiteral("More agents…"));
                    break;
                }
                showEntry(safeLabel(value.toString()));
            }
            if (!count) showEntry(QStringLiteral("No running agents"));
            for (int i = count; i < slotsInUse.size(); ++i) {
                QAction *entry = slotsInUse.at(i);
                if (entry->isVisible()) {
                    entry->setVisible(false);
                    entry->setText(QString());
                }
            }
        }
        const bool busy = state.value(QStringLiteral("busy")).toBool(true);
        const bool pending = state.value(QStringLiteral("restartPending")).toBool(false);
        open->setEnabled(!busy);
        restartWindow->setEnabled(!busy && !pending);
        restartIdle->setEnabled(!busy && !pending);
        restartNow->setEnabled(!busy && !pending);
        const QString request = state.value(QStringLiteral("confirmationId")).toString();
        quit->setEnabled(!busy && request.isEmpty());
        const bool retryable = state.value(QStringLiteral("restartRetryable")).toBool(false);
        retry->setVisible(pending && retryable);
        retry->setEnabled(!busy && pending && retryable);
        cancel->setEnabled(!busy && pending);
        if (request == confirmationId) return;
        confirmationId = request;
        if (restartPrompt) restartPrompt->close();
        if (request.isEmpty()) return;

        auto answer = [this, request](bool accepted) {
            if (confirmationId == request)
                send(accepted ? "confirm_restart" : "decline_restart", request);
        };
        if (confirmation) { answer(confirmation()); return; }
        restartPrompt = new QMessageBox(QMessageBox::Warning, QStringLiteral("Restart Monitter now?"),
            QStringLiteral("Running agents will be interrupted. Sessions will resume where supported."),
            QMessageBox::Yes | QMessageBox::Cancel);
        restartPrompt->setDefaultButton(QMessageBox::Cancel);
        restartPrompt->setAttribute(Qt::WA_DeleteOnClose);
        QObject::connect(restartPrompt.data(), &QDialog::finished, [answer](int result) { answer(result == QMessageBox::Yes); });
        restartPrompt->open();
    }

    bool smokeTest() {
        QStringList emitted;
        if (agents->actions().size() != 1 || agents->actions().first()->text() != "No running agents") return false;
        QPointer<QAction> emptyEntry = agents->actions().first();
        update(QJsonObject());
        if (!emptyEntry || agents->actions().first() != emptyEntry || icon.toolTip() != QStringLiteral("Monitter — Connecting…")) return false;
        if (open->isEnabled() || restartWindow->isEnabled() || restartIdle->isEnabled() || restartNow->isEnabled() || quit->isEnabled() || cancel->isEnabled()) return false;
        update(QJsonObject{{"busy", false}});
        sink = [&](const char *action, const QString &request) { emitted << QString::fromLatin1(action) + request; };
        confirmation = [] { return false; };
        restartNow->trigger(); quit->trigger();
        if (emitted != QStringList({"request_restart_now"})) return false;
        update(QJsonObject{{"busy", false}, {"restartPending", true}, {"confirmationId", "first"}});
        if (emitted.last() != "decline_restartfirst") return false;
        confirmation = [] { return true; };
        update(QJsonObject{{"busy", false}, {"restartPending", true}, {"confirmationId", "second"}});
        if (emitted.last() != "confirm_restartsecond") return false;
        update(QJsonObject{{"busy", false}});
        emitted.clear();
        confirmation = [] { return true; };
        open->trigger(); restartNow->trigger(); quit->trigger(); restartWindow->trigger(); restartIdle->trigger();
        if (emitted != QStringList({"open", "request_restart_now", "quit", "restart_gui", "restart_when_idle"})) return false;
        update(QJsonObject{{"type", "state"}, {"busy", true}, {"restartPending", true}});
        if (open->isEnabled() || restartWindow->isEnabled() || restartIdle->isEnabled() || restartNow->isEnabled() || quit->isEnabled() || cancel->isEnabled()) return false;
        update(QJsonObject{{"type", "state"}, {"busy", false}, {"restartPending", true}, {"activeAgents", QJsonArray{"Agent & one"}}});
        if (restartWindow->isEnabled() || restartIdle->isEnabled() || restartNow->isEnabled() || !cancel->isEnabled() || agents->actions().size() != 1 || agents->actions().first()->text() != "Agent && one") return false;
        QPointer<QAction> agentEntry = agents->actions().first();
        update(QJsonObject{{"status", "Changed"}, {"busy", false}, {"restartPending", true}, {"activeAgents", QJsonArray{"Agent & one"}}});
        if (!agentEntry || agents->actions().first() != agentEntry || icon.toolTip() != QStringLiteral("Monitter — Changed")) return false;
        update(QJsonObject{{"busy", false}, {"activeAgents", QJsonArray{"Another agent"}}});
        if (!agentEntry || agentEntry != emptyEntry || agentEntry->text() != "Another agent") return false;
        QJsonArray many;
        for (int i = 0; i <= kMaxAgents; ++i) many.append(QString::number(i));
        update(QJsonObject{{"busy", false}, {"activeAgents", many}});
        const auto entries = agents->actions();
        if (entries.size() != kMaxAgents + 1 || entries.last()->text() != QStringLiteral("More agents…")) return false;
        update(QJsonObject{{"busy", false}});
        if (!agentEntry || agentEntry->text() != "No running agents") return false;
        for (int i = 1; i < entries.size(); ++i)
            if (entries.at(i)->isVisible() || !entries.at(i)->text().isEmpty()) return false;
        update(QJsonObject{{"busy", false}, {"activeAgents", many}});
        if (entries != agents->actions() || !entries.last()->isVisible() || entries.last()->isEnabled()) return false;
        if (retry->isVisible() || retry->isEnabled()) return false;
        update(QJsonObject{{"busy", false}, {"restartPending", true}, {"restartRetryable", true}});
        if (!retry->isVisible() || !retry->isEnabled() || !cancel->isEnabled() || restartNow->isEnabled()) return false;
        retry->trigger();
        if (emitted.last() != "retry_restart") return false;
        cancel->trigger();
        return emitted.last() == "cancel_restart";
    }
private:
    void send(const char *action, const QString &request = {}) {
        if (sink) { sink(action, request); return; }
        QJsonObject event{{QStringLiteral("action"), QString::fromLatin1(action)}};
        if (!request.isEmpty()) event.insert(QStringLiteral("confirmation_id"), request);
        const QByteArray line = QJsonDocument(event).toJson(QJsonDocument::Compact) + '\n';
        if (std::fwrite(line.constData(), 1, static_cast<size_t>(line.size()), stdout) != static_cast<size_t>(line.size()) || std::fflush(stdout) != 0)
            QApplication::quit();
    }
    bool confirm(const QString &title, const QString &message) {
        if (confirmation) return confirmation();
        return QMessageBox::warning(nullptr, title, message, QMessageBox::Yes | QMessageBox::Cancel, QMessageBox::Cancel) == QMessageBox::Yes;
    }
    QSystemTrayIcon icon;
    QMenu menu;
    QAction *open = nullptr, *status = nullptr, *restartWindow = nullptr, *restartIdle = nullptr, *restartNow = nullptr, *retry = nullptr, *cancel = nullptr, *quit = nullptr;
    QMenu *agents = nullptr;
    bool smokeMode;
    bool agentsInitialized = false;
    QJsonArray lastAgents;
    QString confirmationId;
    QPointer<QMessageBox> restartPrompt;
    std::function<void(const char *, const QString &)> sink;
    std::function<bool()> confirmation;
};

class Input {
public:
    explicit Input(Tray &tray) : tray(tray), notifier(STDIN_FILENO, QSocketNotifier::Read) {
        const int flags = fcntl(STDIN_FILENO, F_GETFL);
        if (flags >= 0) fcntl(STDIN_FILENO, F_SETFL, flags | O_NONBLOCK);
        QObject::connect(&notifier, &QSocketNotifier::activated, [&] { readAvailable(); });
    }
private:
    void readAvailable() {
        char chunk[4096];
        for (;;) {
            const ssize_t n = ::read(STDIN_FILENO, chunk, sizeof(chunk));
            if (n == 0) { QApplication::quit(); return; }
            if (n < 0) {
                if (errno == EINTR) continue;
                if (errno != EAGAIN && errno != EWOULDBLOCK) QApplication::quit();
                return;
            }
            for (ssize_t i = 0; i < n; ++i) {
                if (chunk[i] == '\n') {
                    if (!discarding) {
                        const auto doc = QJsonDocument::fromJson(buffer);
                        const auto object = doc.object();
                        if (doc.isObject() && object.value(QStringLiteral("type")).toString() == QStringLiteral("state")) tray.update(object);
                    }
                    buffer.clear(); discarding = false;
                } else if (!discarding) {
                    if (buffer.size() >= kMaxLine) { buffer.clear(); discarding = true; }
                    else buffer.append(chunk[i]);
                }
            }
        }
    }
    Tray &tray;
    QSocketNotifier notifier;
    QByteArray buffer;
    bool discarding = false;
};
}

int main(int argc, char **argv) {
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("Monitter"));
    app.setApplicationDisplayName(QStringLiteral("Monitter"));
    app.setQuitOnLastWindowClosed(false);
    const bool smoke = app.arguments().contains(QStringLiteral("--smoke-test"));
    Tray tray(smoke);
    if (smoke) return tray.smokeTest() ? 0 : 1;
    Input input(tray);
    return app.exec();
}
