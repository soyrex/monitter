#include "bitwarden.h"
#include <QApplication>
#include <QWebEngineLoadingInfo>
#include <QWebEngineProfileBuilder>
#include <QAuthenticator>
#include <QClipboard>
#include <QEventLoop>
#include <QFrame>
#include <QLabel>
#include <QLineEdit>
#include <QPushButton>
#include <QVBoxLayout>
#include <QHBoxLayout>
#include <QDir>
#include <QElapsedTimer>
#include <QFileInfo>
#include <QHash>
#include <QInputMethodEvent>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPointer>
#include <QSocketNotifier>
#include <QScrollArea>
#include <QTimer>
#include <QtGlobal>
#include <QWebEngineCertificateError>
#include <QWebEngineDownloadRequest>
#include <QWebEnginePage>
#include <QWebEnginePermission>
#include <QWebEngineProfile>
#include <QWebEngineSettings>
#include <QWebEngineUrlRequestInfo>
#include <QWebEngineUrlRequestInterceptor>
#include <QWebEngineView>
#include <QWheelEvent>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <unistd.h>

static void writeLine(const QJsonObject &object) {
  const QByteArray data = QJsonDocument(object).toJson(QJsonDocument::Compact);
  fwrite(data.constData(), 1, data.size(), stdout);
  fputc('\n', stdout);
  fflush(stdout);
}

static void out(QJsonObject object) {
  constexpr qsizetype maxLine = 1024 * 1024;
  if (QJsonDocument(object).toJson(QJsonDocument::Compact).size() + 1 <=
      maxLine) {
    writeLine(object);
    return;
  }
  QJsonObject error{
      {"event", "error"},
      {"id", object.value("id")},
      {"message", "Browser event exceeded the protocol size limit"}};
  writeLine(error);
  if (object.value("event").toString() == "eval") {
    QJsonObject response{{"event", "eval"},
                         {"id", object.value("id")},
                         {"request", object.value("request")},
                         {"value", QJsonValue::Null}};
    if (QJsonDocument(response).toJson(QJsonDocument::Compact).size() + 1 <=
        maxLine)
      writeLine(response);
  }
}
static bool valid(const QString &s) {
  if (s.isEmpty() || s.size() > 8192)
    return false;
  for (auto c : s)
    if (c.category() == QChar::Other_Control)
      return false;
  QUrl u(s.trimmed(), QUrl::StrictMode);
  if (!u.isValid())
    return false;
  if (u.toString() == "about:blank")
    return true;
  if (u.scheme() == "http" || u.scheme() == "https")
    return !u.host().isEmpty() && u.userInfo().isEmpty();
  if (u.scheme() == "file") {
    auto path = u.toLocalFile();
    auto ext = QFileInfo(path).suffix().toLower();
    return u.host().isEmpty() && u.userInfo().isEmpty() && u.port() == -1 &&
           !u.hasQuery() && path.startsWith('/') &&
           (ext == "html" || ext == "htm") &&
           !path.contains(QRegularExpression("[\\x00-\\x1f\\x7f]"));
  }
  return false;
}
class LocalResourcePolicy : public QWebEngineUrlRequestInterceptor {
public:
  using QWebEngineUrlRequestInterceptor::QWebEngineUrlRequestInterceptor;
  void interceptRequest(QWebEngineUrlRequestInfo &info) override {
    const QUrl resource = info.requestUrl();
    if (resource.scheme() != "file")
      return;
    if (info.resourceType() ==
        QWebEngineUrlRequestInfo::ResourceTypeMainFrame) {
      if (!valid(resource.toString()))
        info.block(true);
      return;
    }
    const QUrl first = info.firstPartyUrl();
    const QString root = QFileInfo(first.toLocalFile()).canonicalPath();
    const QString path = QFileInfo(resource.toLocalFile()).canonicalFilePath();
    if (first.scheme() != "file" || root.isEmpty() || path.isEmpty() ||
        !(path == root || path.startsWith(root.endsWith(QDir::separator())
                                              ? root
                                              : root + QDir::separator())))
      info.block(true);
  }
};
class Page : public QWebEnginePage {
public:
  double id;
  Page(QWebEngineProfile *p, double i, QObject *parent)
      : QWebEnginePage(p, parent), id(i) {}
  bool acceptNavigationRequest(const QUrl &u, NavigationType,
                               bool main) override {
    if (!main)
      return u.scheme() == "http" || u.scheme() == "https" ||
             (u.scheme() == "file" && url().scheme() == "file") ||
             u.toString() == "about:blank";
    bool ok = valid(u.toString());
    if (!ok)
      out({{"event", "error"}, {"id", id}, {"message", "Blocked navigation"}});
    return ok;
  }
  QWebEnginePage *createWindow(WebWindowType) override { return nullptr; }
  void unsupported(const char *what) {
    out({{"event", "error"},
         {"id", id},
         {"message", QString::fromLatin1(what) + " is unsupported"}});
  }
  void javaScriptAlert(const QUrl &, const QString &) override {
    unsupported("JavaScript alert");
  }
  bool javaScriptConfirm(const QUrl &, const QString &) override {
    unsupported("JavaScript confirm");
    return false;
  }
  bool javaScriptPrompt(const QUrl &, const QString &, const QString &,
                        QString *) override {
    unsupported("JavaScript prompt");
    return false;
  }
  QStringList chooseFiles(FileSelectionMode, const QStringList &,
                          const QStringList &) override {
    unsupported("File chooser");
    return {};
  }
};
struct View {
  QWebEngineView *widget;
  Page *page;
  bool visible = false;
  double scale = 1;
  // Capture state. `frame` is the last image sent (implicitly shared, so
  // retaining it copies nothing) and is only held while the view is visible.
  QImage frame;
  bool framePrivate = false;
  bool dirty = true;
  qint64 capturedAt = 0;
  double wheelX = 0, wheelY = 0;
  QEventLoop *authLoop = nullptr;
  QWidget *authOverlay = nullptr;
  bool authAccepted = false;
  bool closing = false;
  QString authAttempt = {};
  QJsonObject pendingNavigation = {};
  // The next capture is sent even if its pixels match the previous one.
  void invalidate() {
    frame = QImage();
    dirty = true;
  }
};
// A view renders offscreen through child widgets (the WebEngine QQuickWidget,
// the auth overlay, the vault panel and its popup). Each repaint of one of them
// arrives as Paint or UpdateRequest, including for children created later.
class RepaintWatcher : public QObject {
public:
  explicit RepaintWatcher(const QHash<quint64, View *> &views) : views(views) {}
  // QWidget::grab() paints synchronously; those events are not page changes.
  bool grabbing = false;
  bool eventFilter(QObject *object, QEvent *event) override {
    if (!grabbing && object->isWidgetType() &&
        (event->type() == QEvent::Paint ||
         event->type() == QEvent::UpdateRequest)) {
      const QWidget *window = static_cast<QWidget *>(object)->window();
      for (auto v : views)
        if (v->widget == window) {
          v->dirty = true;
          break;
        }
    }
    return false;
  }

private:
  const QHash<quint64, View *> &views;
};
static void cancelAuth(View *v) {
  if (v->authLoop) {
    v->authAccepted = false;
    v->authLoop->quit();
  }
}
static void positionAuth(View *v) {
  if (!v->authOverlay) return;
  v->authOverlay->setGeometry(v->widget->rect());
  QFont font = QApplication::font();
  font.setPixelSize(qMax(8, qRound(14 * v->scale)));
  v->authOverlay->setFont(font);
  if (auto card = v->authOverlay->findChild<QFrame *>("authCard"))
    card->setMaximumWidth(qMax(1, qRound(440 * v->scale)));
}
static void authenticate(View *v, const QUrl &url, QAuthenticator *auth) {
  if (!v->visible || v->authLoop || v->closing ||
      (url.scheme() != "http" && url.scheme() != "https")) {
    *auth = QAuthenticator();
    return;
  }
  const double id = v->page->id;
  const QString originText = url.adjusted(QUrl::RemoveUserInfo | QUrl::RemovePath |
                                          QUrl::RemoveQuery | QUrl::RemoveFragment).toDisplayString();
  const QString realmText = auth->realm();
  const QString attemptKey = originText + QChar(0) + realmText;
  auto overlay = new QWidget(v->widget);
  v->authOverlay = overlay;
  overlay->setStyleSheet("QWidget#authOverlay { background: rgba(0, 0, 0, 180); }"
                         "QFrame#authCard { background: #f6f6f6; border-radius: 8px; }"
                         "QLabel { color: #202020; } QLineEdit { background: white; color: black; padding: 5px; }"
                         "QPushButton { padding: 6px 12px; color: black; }");
  overlay->setObjectName("authOverlay");
  auto outer = new QVBoxLayout(overlay);
  outer->setContentsMargins(0, 0, 0, 0);
  auto scroll = new QScrollArea(overlay);
  scroll->setWidgetResizable(true);
  scroll->setFrameShape(QFrame::NoFrame);
  scroll->setStyleSheet("QScrollArea { background: transparent; } QWidget#authContent { background: transparent; }");
  auto content = new QWidget;
  content->setObjectName("authContent");
  auto contentLayout = new QVBoxLayout(content);
  auto card = new QFrame(content);
  card->setObjectName("authCard");
  card->setMaximumWidth(440);
  auto layout = new QVBoxLayout(card);
  auto title = new QLabel("Authentication required", card);
  auto origin = new QLabel(originText, card);
  auto realm = new QLabel(realmText, card);
  origin->setTextFormat(Qt::PlainText);
  realm->setTextFormat(Qt::PlainText);
  origin->setWordWrap(true);
  realm->setWordWrap(true);
  auto user = new QLineEdit(card);
  auto password = new QLineEdit(card);
  user->setAccessibleName("Username");
  password->setAccessibleName("Password");
  auto userLabel = new QLabel("Username", card);
  auto passwordLabel = new QLabel("Password", card);
  userLabel->setBuddy(user);
  passwordLabel->setBuddy(password);
  password->setEchoMode(QLineEdit::Password);
  auto buttons = new QHBoxLayout;
  auto cancel = new QPushButton("Cancel", card);
  auto submit = new QPushButton("Sign in", card);
  buttons->addStretch();
  buttons->addWidget(cancel);
  buttons->addWidget(submit);
  layout->addWidget(title);
  layout->addWidget(origin);
  layout->addWidget(realm);
  if (v->authAttempt == attemptKey) {
    auto rejected = new QLabel("The previous credentials were rejected. Please try again.", card);
    rejected->setWordWrap(true);
    layout->addWidget(rejected);
  }
  layout->addWidget(userLabel);
  layout->addWidget(user);
  layout->addWidget(passwordLabel);
  layout->addWidget(password);
  layout->addLayout(buttons);
  contentLayout->addStretch();
  contentLayout->addWidget(card, 0, Qt::AlignHCenter);
  contentLayout->addStretch();
  scroll->setWidget(content);
  outer->addWidget(scroll);
  // WebEngine needs the authenticator filled before this signal returns. A
  // nested loop keeps input, frame capture and cancellation commands alive.
  QEventLoop loop;
  v->authLoop = &loop;
  v->authAccepted = false;
  QObject::connect(cancel, &QPushButton::clicked, &loop, &QEventLoop::quit);
  auto accept = [&] { v->authAccepted = true; loop.quit(); };
  QObject::connect(submit, &QPushButton::clicked, &loop, accept);
  QObject::connect(password, &QLineEdit::returnPressed, &loop, accept);
  QObject::connect(user, &QLineEdit::returnPressed, password, [password] { password->setFocus(); });
  positionAuth(v);
  overlay->show();
  overlay->raise();
  user->setFocus();
  v->invalidate();
  out({{"event", "auth"}, {"id", id}, {"pending", true},
       {"origin", originText}, {"realm", realmText}});
  loop.exec();
  if (v->authAccepted && !v->closing) {
    v->authAttempt = attemptKey;
    auth->setUser(user->text());
    auth->setPassword(password->text());
  } else {
    v->authAttempt.clear();
    *auth = QAuthenticator();
  }
  out({{"event", "auth"}, {"id", id}, {"pending", false}});
  v->authLoop = nullptr;
  v->authOverlay = nullptr;
  delete overlay;
  // Schedule only after this loop has unwound; another view may have its own
  // nested authentication loop running while a navigation command arrives.
  if (!v->closing && !v->pendingNavigation.isEmpty()) {
    QJsonObject deferred = v->pendingNavigation;
    v->pendingNavigation = {};
    QPointer<Page> page(v->page);
    QTimer::singleShot(0, v->page, [page, deferred] {
      if (!page) return;
      const QString action = deferred["op"].toString();
      if (action == "load") {
        const QString url = deferred["url"].toString();
        if (valid(url)) page->load(QUrl(url));
      } else {
        page->triggerAction(action == "reload" ? QWebEnginePage::Reload :
                            action == "back" ? QWebEnginePage::Back :
                            action == "forward" ? QWebEnginePage::Forward : QWebEnginePage::Stop);
      }
    });
  }
  if (v->closing) {
    // The page is still on the authentication signal stack; destroy it only
    // after this callback has returned to WebEngine.
    QObject::connect(v->page, &QObject::destroyed, [v] { delete v; });
    v->widget->deleteLater();
  } else {
    v->invalidate();
  }
}
static Qt::KeyboardModifiers mods(const QJsonArray &a) {
  Qt::KeyboardModifiers m;
  for (auto v : a) {
    auto s = v.toString();
    if (s == "shift")
      m |= Qt::ShiftModifier;
    else if (s == "control")
      m |= Qt::ControlModifier;
    else if (s == "alt")
      m |= Qt::AltModifier;
    else if (s == "meta")
      m |= Qt::MetaModifier;
  }
  return m;
}
static Qt::MouseButton button(QString s) {
  return s == "left"     ? Qt::LeftButton
         : s == "right"  ? Qt::RightButton
         : s == "middle" ? Qt::MiddleButton
                         : Qt::NoButton;
}
static int keycode(QString s) {
  s = s.toLower();
  if (s.size() == 1)
    return s.toUpper().at(0).unicode();
  static const QHash<QString, int> keys = {
      {"enter", Qt::Key_Return},   {"return", Qt::Key_Return},
      {"tab", Qt::Key_Tab},        {"backtab", Qt::Key_Backtab},
      {"backspace", Qt::Key_Backspace},
      {"escape", Qt::Key_Escape},  {"delete", Qt::Key_Delete},
      {"left", Qt::Key_Left},      {"right", Qt::Key_Right},
      {"up", Qt::Key_Up},          {"down", Qt::Key_Down},
      {"arrowleft", Qt::Key_Left}, {"arrowright", Qt::Key_Right},
      {"arrowup", Qt::Key_Up},     {"arrowdown", Qt::Key_Down},
      {"home", Qt::Key_Home},      {"end", Qt::Key_End},
      {"pageup", Qt::Key_PageUp},  {"pagedown", Qt::Key_PageDown},
      {"space", Qt::Key_Space}};
  if (s.startsWith('f')) {
    bool ok = false;
    int n = s.mid(1).toInt(&ok);
    if (ok && n >= 1 && n <= 24)
      return Qt::Key_F1 + n - 1;
  }
  return keys.value(s, Qt::Key_unknown);
}
int main(int argc, char **argv) {
  // This process is an offscreen pixel producer, never an X11/Wayland window.
  // A desktop normally exports DISPLAY even to native Wayland applications.
  // Letting the offscreen plugin discover X11 selects GLX here; Chromium then
  // loses its shared GPU context and QWidget::grab returns a solid grey frame.
  // Isolate only this helper before Qt initializes its platform/render backend.
  qputenv("QT_QPA_PLATFORM", "offscreen");
  qunsetenv("DISPLAY");
  qputenv("QT_SCALE_FACTOR", "1");
  qunsetenv("QT_SCREEN_SCALE_FACTORS");
  Bitwarden::configureEngine();
  QApplication app(argc, argv);
  app.setQuitOnLastWindowClosed(false);
  QString data, cache;
  for (int i = 1; i + 1 < argc; i++) {
    QString a = argv[i];
    if (a == "--data-path")
      data = argv[++i];
    else if (a == "--cache-path")
      cache = argv[++i];
  }
  if (data.isEmpty() || cache.isEmpty()) {
    fprintf(stderr, "data and cache paths required\n");
    return 2;
  }
  LocalResourcePolicy localResourcePolicy;
  // Set storage paths before Chromium creates the extension store.
  QWebEngineProfileBuilder builder;
  builder.setPersistentStoragePath(data)
      .setCachePath(cache)
      .setPersistentCookiesPolicy(QWebEngineProfile::AllowPersistentCookies);
  std::unique_ptr<QWebEngineProfile> storage(builder.createProfile("monitter-native-browser"));
  if (!storage) return 2;
  auto &profile = *storage;
  profile.setUrlRequestInterceptor(&localResourcePolicy);
  Bitwarden vault(&profile);
  QObject::connect(&profile, &QWebEngineProfile::downloadRequested,
                   [](QWebEngineDownloadRequest *d) { d->cancel(); });
  QHash<quint64, View *> views;
  auto error = [](double id, QString msg) {
    out({{"event", "error"}, {"id", id}, {"message", msg}});
  };
  auto command = [&](QJsonObject o) {
    QString op = o["op"].toString();
    double id = o["id"].toDouble(-1);
    if (op != "quit" && (!o["id"].isDouble() || id < 0 ||
                         id > 9007199254740991.0 || std::floor(id) != id)) {
      error(id, "Invalid view ID");
      return;
    }
    View *v = views.value(quint64(id), nullptr);
    if (op == "quit") {
      for (auto view : views) cancelAuth(view);
      app.quit();
      return;
    }
    if (op == "create") {
      if (v || views.size() >= 64) {
        error(id, "Duplicate view ID or view limit reached");
        return;
      }
      auto w = new QWebEngineView;
      auto p = new Page(&profile, id, w);
      w->setPage(p);
      w->setContextMenuPolicy(Qt::NoContextMenu);
      w->resize(800, 600);
      w->show();
      p->settings()->setAttribute(
          QWebEngineSettings::LocalContentCanAccessRemoteUrls, false);
      p->settings()->setAttribute(QWebEngineSettings::ShowScrollBars, false);
      QObject::connect(p, &QWebEnginePage::permissionRequested,
                       [](QWebEnginePermission p) { p.deny(); });
      QObject::connect(
          p, &QWebEnginePage::renderProcessTerminated,
          [id, error](QWebEnginePage::RenderProcessTerminationStatus status, int) {
            if (status != QWebEnginePage::NormalTerminationStatus)
              error(id, "Browser render process terminated");
          });

      QObject::connect(
          p, &QWebEnginePage::certificateError,
          [](QWebEngineCertificateError e) { e.rejectCertificate(); });
      QObject::connect(p, &QWebEnginePage::loadStarted, [p, id] {
        out({{"event", "load"},
             {"id", id},
             {"loading", true},
             {"url", p->url().toString()}});
      });
      QObject::connect(p, &QWebEnginePage::loadFinished, [p, id](bool) {
        out({{"event", "load"}, {"id", id}, {"loading", false},
             {"url", p->url().toString()}});
      });
      // loadFinished(false) also covers cancellations and server-rendered
      // HTTP error documents. Only flag actual navigation failures.
      QObject::connect(p, &QWebEnginePage::loadingChanged, [id, error](const QWebEngineLoadingInfo &info) {
        if (info.status() != QWebEngineLoadingInfo::LoadFailedStatus ||
            (info.errorDomain() == QWebEngineLoadingInfo::HttpStatusCodeDomain && !info.isErrorPage()))
          return;
        error(id, QString("Page load failed (code %1)").arg(info.errorCode()));
      });
      QObject::connect(p, &QWebEnginePage::urlChanged, [id](QUrl u) {
        out({{"event", "location"}, {"id", id}, {"url", u.toString()}});
      });
      QObject::connect(p, &QWebEnginePage::titleChanged, [id](QString t) {
        out({{"event", "title"}, {"id", id}, {"title", t.left(512)}});
      });
      QObject::connect(p, &QWebEnginePage::recentlyAudibleChanged, [id](bool audible) {
        out({{"event", "audible"}, {"id", id}, {"audible", audible}});
      });
      v = new View{w, p, false, 1, {}};
      views.insert(quint64(id), v);
      QObject::connect(p, &QWebEnginePage::loadStarted, [v] {
        v->authAttempt.clear();
        cancelAuth(v);
      });
      QObject::connect(p, &QWebEnginePage::loadFinished, [v](bool) {
        v->authAttempt.clear();
      });
      QObject::connect(p, &QWebEnginePage::renderProcessTerminated,
                       [v](QWebEnginePage::RenderProcessTerminationStatus, int) {
                         cancelAuth(v);
                       });
      QObject::connect(p, &QWebEnginePage::authenticationRequired,
                       [v, &vault](const QUrl &url, QAuthenticator *auth) {
                         if (vault.showing(v->widget)) {
                           *auth = QAuthenticator();
                           return;
                         }
                         authenticate(v, url, auth);
                       });
      // Proxy credentials must never be requested through the page prompt.
      QObject::connect(p, &QWebEnginePage::proxyAuthenticationRequired,
                       [](const QUrl &, QAuthenticator *auth, const QString &) {
                         *auth = QAuthenticator();
                       });
      QString url = o["url"].toString("about:blank");
      if (valid(url))
        p->load(QUrl(url));
      else
        error(id, "Invalid browser URL");
      return;
    }
    if (!v) {
      error(id, "Unknown view ID");
      return;
    }
    // Any command may change what is shown. Unchanged pixels are not resent.
    v->dirty = true;
    if (op == "close") {
      vault.dismiss(v->widget);
      views.remove(quint64(id));
      if (v->authLoop) {
        v->closing = true;
        v->pendingNavigation = {};
        cancelAuth(v);
      } else {
        delete v->widget;
        delete v;
      }
      return;
    }
    if (op == "visible") {
      v->visible = o["value"].toBool();
      if (!v->visible) {
        cancelAuth(v);
        vault.dismiss(v->widget);
      }
      v->invalidate();
      return;
    }
    if (op == "resize") {
      int w = o["width"].toInt(), h = o["height"].toInt();
      double s = o["scale"].toDouble(1);
      if (w < 1 || h < 1 || s < 0.25 || s > 4 ||
          double(w) * h * s * s * 4 > 64 * 1024 * 1024) {
        error(id, "Invalid size");
        return;
      }
      v->scale = s;
      v->widget->resize(qRound(w * s), qRound(h * s));
      vault.resize(v->widget, s);
      positionAuth(v);
      v->page->setZoomFactor(s);
      v->invalidate();
      return;
    }
    if (op == "focus") {
      if (!v->visible) return;
      if (o["value"].toBool()) {
        vault.select(v->widget);
        if (vault.showing(v->widget)) {
          if (vault.popup()) vault.popup()->setFocus();
        } else if (v->authOverlay && v->widget->focusWidget())
          v->widget->focusWidget()->setFocus();
        else
          v->widget->setFocus();
      } else if (v->widget->focusWidget()) {
        v->widget->focusWidget()->clearFocus();
      }
      return;
    }
    if (op == "load" || op == "reload" || op == "back" || op == "forward")
      vault.dismiss(v->widget);
    if (v->authLoop && (op == "load" || op == "reload" || op == "back" ||
                        op == "forward" || op == "stop")) {
      if (op == "load" && !valid(o["url"].toString())) {
        error(id, "Invalid browser URL");
        return;
      }
      v->pendingNavigation = o;
      cancelAuth(v);
      return;
    }
    if (op == "load") {
      auto url = o["url"].toString();
      if (valid(url))
        v->page->load(QUrl(url));
      else
        error(id, "Invalid browser URL");
      return;
    }
    if (op == "reload") {
      v->page->triggerAction(QWebEnginePage::Reload);
      return;
    }
    if (op == "back") {
      v->page->triggerAction(QWebEnginePage::Back);
      return;
    }
    if (op == "forward") {
      v->page->triggerAction(QWebEnginePage::Forward);
      return;
    }
    if (op == "stop") {
      v->page->triggerAction(QWebEnginePage::Stop);
      return;
    }
    if (!v->visible && (op == "edit" || op == "mouse" || op == "wheel" ||
                        op == "text" || op == "key" || op == "focus")) return;
    const bool key = op == "key";
    if (op == "bitwarden" || (key && keycode(o["key"].toString()) == Qt::Key_Y &&
        mods(o["modifiers"].toArray()) == (Qt::ControlModifier | Qt::ShiftModifier))) {
      if (v->visible && !v->authLoop && (!key || o["kind"] == "press"))
        vault.toggle(v->widget, v->scale);
      return;
    }
    const bool panel = vault.showing(v->widget);
    if (panel && key && keycode(o["key"].toString()) == Qt::Key_Escape) {
      if (o["kind"] == "press") vault.dismiss(v->widget);
      return;
    }
    auto inputView = panel ? vault.popup() : v->widget;
    if (panel && !inputView && (key || op == "text" || op == "edit")) return;
    if (op == "edit") {
      QString action = o["action"].toString();
      if (v->authLoop) {
        auto field = qobject_cast<QLineEdit *>(v->widget->focusWidget());
        if (!field || !v->authOverlay->isAncestorOf(field)) return;
        if (action == "paste") field->insert(o["text"].toString());
        else if (action == "selectAll") field->selectAll();
        else if ((action == "copy" || action == "cut") &&
                 field->echoMode() == QLineEdit::Normal) {
          out({{"event", "clipboard"}, {"id", id}, {"text", field->selectedText()}});
          if (action == "cut") field->insert(QString());
        }
        return;
      }
      if (action == "paste") {
        QApplication::clipboard()->setText(o["text"].toString());
        inputView->page()->triggerAction(QWebEnginePage::Paste);
      } else if (action == "selectAll")
        inputView->page()->triggerAction(QWebEnginePage::SelectAll);
      else if (action == "copy" || action == "cut") {
        inputView->page()->triggerAction(action == "copy" ? QWebEnginePage::Copy
                                                : QWebEnginePage::Cut);
        QTimer::singleShot(100, inputView->page(), [id] {
          out({{"event", "clipboard"},
               {"id", id},
               {"text", QApplication::clipboard()->text()}});
        });
      } else
        error(id, "Unknown edit action");
      return;
    }
    if (op == "eval") {
      QJsonValue request = o["request"];
      QPointer<Page> guard(v->page);
      v->page->runJavaScript(o["script"].toString(),
                             [id, request, guard](const QVariant &r) {
                               if (!guard)
                                 return;
                               out({{"event", "eval"},
                                    {"id", id},
                                    {"request", request},
                                    {"value", QJsonValue::fromVariant(r)}});
                             });
      return;
    }
    auto widget = v->authOverlay ? v->widget->focusWidget() :
                  inputView ? inputView->focusProxy() : nullptr;
    if (v->authOverlay && (!widget || !v->authOverlay->isAncestorOf(widget))) {
      widget = v->authOverlay->findChild<QLineEdit *>();
      if (widget) widget->setFocus();
    }
    if (!widget)
      widget = v->authOverlay ? v->authOverlay : inputView;
    if (op == "mouse") {
      QString kind = o["kind"].toString();
      auto type = kind == "press"     ? QEvent::MouseButtonPress
                  : kind == "release" ? QEvent::MouseButtonRelease
                                      : QEvent::MouseMove;
      QPointF pos(o["x"].toDouble() * v->scale, o["y"].toDouble() * v->scale);
      if (panel && vault.handlePointer(type, pos, button(o["button"].toString()))) return;
      Qt::MouseButtons buttons;
      for (auto b : o["buttons"].toArray())
        buttons |= button(b.toString());
      if (v->authOverlay) {
        QWidget *target = v->widget->childAt(pos.toPoint());
        if (!target || (target != v->authOverlay && !v->authOverlay->isAncestorOf(target)))
          target = v->authOverlay;
        widget = target;
        pos = widget->mapFrom(v->widget, pos.toPoint());
        if (type == QEvent::MouseButtonPress && widget->focusPolicy() != Qt::NoFocus)
          widget->setFocus();
      }
      QMouseEvent e(type, pos, pos, button(o["button"].toString()), buttons,
                    mods(o["modifiers"].toArray()));
      QApplication::sendEvent(widget, &e);
      return;
    }
    if (op == "wheel") {
      QPointF pos(o["x"].toDouble() * v->scale, o["y"].toDouble() * v->scale);
      if (panel && vault.handlePointer(QEvent::Wheel, pos, Qt::NoButton)) return;
      v->wheelX += o["dx"].toDouble() * v->scale;
      v->wheelY += o["dy"].toDouble() * v->scale;
      int dx = int(v->wheelX), dy = int(v->wheelY);
      v->wheelX -= dx;
      v->wheelY -= dy;
      if (!dx && !dy)
        return;
      if (v->authOverlay) {
        QWidget *target = v->widget->childAt(pos.toPoint());
        if (!target || (target != v->authOverlay && !v->authOverlay->isAncestorOf(target)))
          target = v->authOverlay;
        widget = target;
        pos = widget->mapFrom(v->widget, pos.toPoint());
      }
      // Qt WebEngine ignores pixelDelta unless angleDelta is also present.
      // Express the same movement at 120 angle units per 40 logical pixels.
      QWheelEvent e(pos, pos, QPoint(dx, dy), QPoint(dx * 3, dy * 3),
                    Qt::NoButton, mods(o["modifiers"].toArray()),
                    Qt::NoScrollPhase, false);
      QApplication::sendEvent(widget, &e);
      return;
    }
    if (op == "text") {
      QInputMethodEvent e;
      e.setCommitString(o["text"].toString());
      QApplication::sendEvent(widget, &e);
      return;
    }
    if (op == "key") {
      const int key = keycode(o["key"].toString());
      if (v->authLoop && (key == Qt::Key_Tab || key == Qt::Key_Backtab)) {
        if (o["kind"].toString() != "release") {
          QList<QWidget *> controls;
          for (auto field : v->authOverlay->findChildren<QLineEdit *>()) controls.append(field);
          for (auto button : v->authOverlay->findChildren<QPushButton *>()) controls.append(button);
          if (!controls.isEmpty()) {
            int index = controls.indexOf(v->widget->focusWidget());
            bool reverse = key == Qt::Key_Backtab ||
                           mods(o["modifiers"].toArray()).testFlag(Qt::ShiftModifier);
            index = index < 0 ? (reverse ? controls.size() - 1 : 0) :
                    (index + (reverse ? controls.size() - 1 : 1)) % controls.size();
            controls[index]->setFocus();
          }
        }
        return;
      }
      // Clipboard operations arrive as edit commands with explicit paste text;
      // do not let Qt consult or modify the helper's system clipboard here.
      if (v->authLoop && mods(o["modifiers"].toArray()).testFlag(Qt::ControlModifier) &&
          (keycode(o["key"].toString()) == Qt::Key_V ||
           keycode(o["key"].toString()) == Qt::Key_C ||
           keycode(o["key"].toString()) == Qt::Key_X)) return;
      if (v->authLoop && o["kind"].toString() != "release" &&
          keycode(o["key"].toString()) == Qt::Key_Escape) {
        cancelAuth(v);
        return;
      }
      QKeyEvent e(o["kind"].toString() == "release" ? QEvent::KeyRelease
                                                    : QEvent::KeyPress,
                  keycode(o["key"].toString()), mods(o["modifiers"].toArray()),
                  o["text"].toString());
      QApplication::sendEvent(widget, &e);
      return;
    }
    error(id, "Unknown operation");
  };
  RepaintWatcher repaints(views);
  app.installEventFilter(&repaints);
  QElapsedTimer clock;
  clock.start();
  // Ticks cap the rate near 30fps while any view is visible. A clean view costs
  // nothing, apart from a slow capture in case a repaint signal was missed.
  constexpr qint64 safetyMs = 1000;
  QTimer timer;
  timer.setInterval(33);
  QByteArray pending;
  QSocketNotifier notifier(STDIN_FILENO, QSocketNotifier::Read);
  QObject::connect(&notifier, &QSocketNotifier::activated, [&] {
    char buf[65536];
    ssize_t n = read(STDIN_FILENO, buf, sizeof(buf));
    if (n <= 0) {
      for (auto view : views) cancelAuth(view);
      app.quit();
      return;
    }
    pending.append(buf, n);
    if (pending.size() > 1024 * 1024) {
      for (auto view : views) cancelAuth(view);
      app.quit();
      return;
    }
    int at;
    while ((at = pending.indexOf('\n')) >= 0) {
      auto line = pending.left(at);
      pending.remove(0, at + 1);
      QJsonParseError e;
      auto d = QJsonDocument::fromJson(line, &e);
      if (e.error == QJsonParseError::NoError && d.isObject())
        command(d.object());
      else
        error(-1, "Invalid JSON command");
    }
    // Only commands change which views are visible.
    bool visible = false;
    for (auto view : views) visible |= view->visible;
    if (!visible)
      timer.stop();
    else if (!timer.isActive())
      timer.start();
  });
  QObject::connect(&timer, &QTimer::timeout, [&] {
    for (auto it = views.begin(); it != views.end(); ++it) {
      auto v = it.value();
      if (!v->visible)
        continue;
      // Checked every tick: the vault can close without a command for this view.
      const bool isPrivate =
          vault.showing(v->widget) || v->authOverlay != nullptr;
      const qint64 now = clock.elapsed();
      if (!v->dirty && isPrivate == v->framePrivate &&
          now - v->capturedAt < safetyMs)
        continue;
      v->dirty = false;
      v->capturedAt = now;
      repaints.grabbing = true;
#if Q_BYTE_ORDER == Q_LITTLE_ENDIAN
      // QImage::Format_ARGB32 stores 0xAARRGGBB as [B, G, R, A] in little-endian
      // memory (straight alpha), matching GPUI's RenderImage directly without a
      // per-pixel channel swap on the Rust side.
      constexpr auto captureFormat = QImage::Format_ARGB32;
      constexpr const char *captureFormatName = "bgra";
#else
      constexpr auto captureFormat = QImage::Format_RGBA8888;
      constexpr const char *captureFormatName = "rgba";
#endif
      QImage img =
          v->widget->grab().toImage().convertToFormat(captureFormat);
      repaints.grabbing = false;
      if (img.isNull() || img.sizeInBytes() > 64 * 1024 * 1024) {
        v->dirty = true;
        continue;
      }
      // A change of the private label is sent even when the pixels match.
      if (isPrivate == v->framePrivate && img.size() == v->frame.size() &&
          std::memcmp(img.constBits(), v->frame.constBits(),
                      img.sizeInBytes()) == 0)
        continue;
      v->frame = img;
      v->framePrivate = isPrivate;
      out({{"event", "frame"},
           {"id", double(it.key())},
           {"private", isPrivate},
           {"format", captureFormatName},
           {"width", img.width()},
           {"height", img.height()},
           {"bytes", double(img.sizeInBytes())}});
      fwrite(img.constBits(), 1, img.sizeInBytes(), stdout);
      fflush(stdout);
    }
  });
  out({{"event", "ready"}});
  int result = app.exec();
  app.removeEventFilter(&repaints);
  for (auto v : views) {
    delete v->widget;
    delete v;
  }
  return result;
}
