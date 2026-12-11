#include "bitwarden.h"
#include <QApplication>
#include <QCryptographicHash>
#include <QDir>
#include <QFile>
#include <QHBoxLayout>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLabel>
#include <QPushButton>
#include <QSaveFile>
#include <QStandardPaths>
#include <QVersionNumber>
#include <QWebEnginePage>
#include <QWebEnginePermission>
#include <QWebEngineProfile>
#include <QWebEngineSettings>
#ifdef MONITTER_OMAWEB
#include <dlfcn.h>
#endif
#if defined(QT_FEATURE_webengine_extensions) && QT_FEATURE_webengine_extensions == 1
#include <QWebEngineExtensionManager>
#define HAS_EXTENSION_MANAGER
#endif

namespace {
const QString storeId = "nngceckbapebfimnlniiiahkandclblb";

bool isPopup(const QUrl &url) {
  return url.scheme() == "chrome-extension" && url.host() == storeId &&
         url.userInfo().isEmpty() && url.port() == -1;
}

class PopupPage final : public QWebEnginePage {
public:
  using QWebEnginePage::QWebEnginePage;
  bool acceptNavigationRequest(const QUrl &url, NavigationType, bool main) override {
    return isPopup(url) || (!main && (url.scheme() == "https" || url == QUrl("about:blank")));
  }
  void javaScriptConsoleMessage(JavaScriptConsoleMessageLevel, const QString &,
                                int, const QString &) override {}
  QStringList chooseFiles(FileSelectionMode, const QStringList &, const QStringList &) override {
    return {};
  }
};

#ifdef HAS_EXTENSION_MANAGER
// Read only extension code. Chrome's profile, settings, cookies and extension
// storage never become Monitter's profile. The public key checks the package
// identity, not its signature. Trust the same local install as Chrome.
QString packagePath() {
  const QString config = QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation);
  const QDir extensions(config + "/google-chrome/Default/Extensions/" + storeId);
  QVersionNumber newest;
  QString path;
  for (const auto &entry : extensions.entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot | QDir::NoSymLinks)) {
    QFile manifest(entry.filePath() + "/manifest.json");
    if (QFileInfo(manifest).isSymLink() || !manifest.open(QIODevice::ReadOnly)) continue;
    const auto json = QJsonDocument::fromJson(manifest.read(1024 * 1024)).object();
    const auto key = QByteArray::fromBase64(json["key"].toString().toLatin1());
    auto id = QCryptographicHash::hash(key, QCryptographicHash::Sha256).left(16).toHex();
    for (char &c : id) c = 'a' + (c <= '9' ? c - '0' : c - 'a' + 10);
    auto version = QVersionNumber::fromString(json["version"].toString());
    if (id == storeId.toLatin1() && json["manifest_version"].toInt() == 3 && version > newest) {
      newest = version;
      path = entry.filePath();
    }
  }
  return path;
}

// Keep Chromium's unpacked-extension housekeeping away from Chrome. A Chrome
// update also must not remove scripts while a Monitter popup is using them.
bool copyPackage(const QDir &source, const QDir &destination) {
  for (const auto &entry : source.entryInfoList(QDir::AllEntries | QDir::NoDotAndDotDot)) {
    const auto name = entry.fileName();
    if (name == "_metadata" || name.endsWith(".map")) continue;
    if (entry.isSymLink()) return false;
    auto target = destination.filePath(name);
    if (entry.isDir()) {
      if (!destination.mkdir(name) || !copyPackage(QDir(entry.filePath()), QDir(target))) return false;
    } else if (!entry.isFile() || !QFile::copy(entry.filePath(), target)) {
      return false;
    }
  }
  return true;
}
#endif
} // namespace

void Bitwarden::configureEngine() {
#ifdef MONITTER_OMAWEB
  // Use matching resources only when this process actually resolved the
  // private engine. A system Qt fallback must keep its own renderer.
  Dl_info info{};
  if (dladdr(reinterpret_cast<void *>(&qWebEngineVersion), &info) && info.dli_fname &&
      QFileInfo(QString::fromLocal8Bit(info.dli_fname)).absolutePath() == "/usr/lib/omaweb/lib") {
    qputenv("QTWEBENGINEPROCESS_PATH", "/usr/lib/omaweb/lib/qt6/QtWebEngineProcess");
    qputenv("QTWEBENGINE_RESOURCES_PATH", "/usr/lib/omaweb/share/qt6/resources");
    qputenv("QTWEBENGINE_LOCALES_PATH", "/usr/lib/omaweb/share/qt6/translations/qtwebengine_locales");
  }
#endif
}

Bitwarden::Bitwarden(QWebEngineProfile *profile) : profile(profile) {
  marker = profile->persistentStoragePath() + "/bitwarden-enabled";
#ifdef HAS_EXTENSION_MANAGER
  auto manager = profile->extensionManager();
  if (manager && manager->metaObject()->indexOfMethod("setSelectedPage(QObject*)") >= 0) {
    available = true;
    connect(manager, &QWebEngineExtensionManager::loadFinished, this,
            [this, manager](const QWebEngineExtensionInfo &extension) {
      if (!loading) return;
      loading = false;
      if (!extension.isLoaded() || extension.id() != storeId || !isPopup(extension.actionPopupUrl())) {
        problem = "Bitwarden could not load. Check the extension in Chrome, then try again.";
        if (extension.isLoaded()) manager->unloadExtension(extension);
        if (panel) showMessage(problem, true);
        return;
      }
      manager->setExtensionEnabled(extension, true);
      action = extension.actionPopupUrl();
      if (panel) openPopup();
    });
    if (QFileInfo::exists(marker)) load();
    return;
  }
#endif
  problem = "Bitwarden requires the Omaweb Qt WebEngine with active tab support.";
}

void Bitwarden::load() {
#ifdef HAS_EXTENSION_MANAGER
  const auto path = packagePath();
  if (path.isEmpty()) {
    problem = "Install Bitwarden in Chrome’s Default profile, then try again.";
    if (panel) showMessage(problem, true);
    return;
  }
  package = std::make_unique<QTemporaryDir>(profile->cachePath() + "/bitwarden-XXXXXX");
  if (!package->isValid() || !copyPackage(QDir(path), QDir(package->path()))) {
    problem = "Could not prepare Bitwarden in Monitter’s browser cache.";
    if (panel) showMessage(problem, true);
    return;
  }
  QSaveFile enabled(marker);
  if (!enabled.open(QIODevice::WriteOnly) || enabled.write("1") != 1 || !enabled.commit()) {
    if (panel) showMessage("Could not save your Bitwarden preference.", true);
    return;
  }
  loading = true;
  if (panel) showMessage("Opening Bitwarden…", false);
  profile->extensionManager()->loadExtension(package->path());
#endif
}

void Bitwarden::disable() {
#ifdef HAS_EXTENSION_MANAGER
  if (QFileInfo::exists(marker) && !QFile::remove(marker)) {
    showMessage("Could not save your Bitwarden preference.", false);
    return;
  }
  closePanel();
  auto manager = profile->extensionManager();
  for (const auto &extension : manager->extensions()) {
    if (extension.id() == storeId) {
      manager->setExtensionEnabled(extension, false);
      manager->unloadExtension(extension);
    }
  }
  action.clear();
  problem.clear();
#endif
}

void Bitwarden::select(QWebEngineView *tab) {
  if (owner && owner != tab) closePanel();
#ifdef HAS_EXTENSION_MANAGER
  auto manager = profile->extensionManager();
  if (available)
    QMetaObject::invokeMethod(manager, "setSelectedPage", Q_ARG(QObject *, tab ? tab->page() : nullptr));
#endif
}

void Bitwarden::toggle(QWebEngineView *tab, double scale) {
  if (owner == tab) {
    closePanel();
    return;
  }
  select(tab);
  owner = tab;
  ratio = scale;
  panel = new QWidget(tab);
  panel->setObjectName("vault");
  panel->setStyleSheet(
      "#vault {background:#171f30;} QLabel {color:#eef2ff;}"
      "QPushButton {color:white; background:#34425b; padding:0.35em 0.7em; border-radius:4px;}"
      "QPushButton:pressed {background:#485f85;} QPushButton#enable {background:#2154ce;}");
  auto layout = new QVBoxLayout(panel);
  auto bar = new QHBoxLayout;
  bar->addWidget(new QLabel("Bitwarden", panel));
  bar->addStretch();
  auto disableButton = new QPushButton("Disable", panel);
  disableButton->setObjectName("disable");
  bar->addWidget(disableButton);
  connect(disableButton, &QPushButton::clicked, this, &Bitwarden::disable);
  auto close = new QPushButton("Close", panel);
  bar->addWidget(close);
  connect(close, &QPushButton::clicked, this, &Bitwarden::closePanel);
  // Keep the controls at the bottom. GPUI reveals the pane toolbar on
  // hover at the top, shifting any targets in that band away from the mouse.
  layout->addLayout(bar);
  if (!action.isEmpty()) openPopup();
  else if (loading) showMessage("Opening Bitwarden…", false);
  else if (!problem.isEmpty()) showMessage(problem, available);
  else showMessage("Enable Chrome’s Bitwarden extension in Monitter? It can read and change "
                   "pages here. Sign in separately. Your Chrome cookies stay in Chrome.", true);
  resize(tab, scale);
  panel->show();
  panel->raise();
}

void Bitwarden::clearBody() {
  extensionView = nullptr;
  auto layout = panel->layout();
  if (layout->count() > 1) {
    auto item = layout->takeAt(0);
    item->widget()->hide();
    item->widget()->deleteLater();
    delete item;
  }
}

void Bitwarden::showMessage(const QString &message, bool allowEnable) {
  clearBody();
  auto layout = static_cast<QVBoxLayout *>(panel->layout());
  panel->findChild<QPushButton *>("disable")->setVisible(!loading && QFileInfo::exists(marker));
  auto body = new QWidget(panel);
  auto box = new QVBoxLayout(body);
  box->setSpacing(qRound(14 * ratio));
  box->addStretch();
  auto label = new QLabel(message, body);
  label->setTextFormat(Qt::PlainText);
  label->setWordWrap(true);
  label->setAlignment(Qt::AlignCenter);
  box->addWidget(label);
  if (allowEnable) {
    auto enable = new QPushButton("Enable Bitwarden", body);
    enable->setObjectName("enable");
    box->addWidget(enable, 0, Qt::AlignHCenter);
    connect(enable, &QPushButton::clicked, this, &Bitwarden::load);
  }
  box->addStretch();
  layout->insertWidget(0, body, 1);
}

void Bitwarden::openPopup() {
  auto layout = static_cast<QVBoxLayout *>(panel->layout());
  clearBody();
  panel->findChild<QPushButton *>("disable")->show();
  auto view = new QWebEngineView(panel);
  extensionView = view;
  auto page = new PopupPage(profile, view);
  view->setPage(page);
  view->setContextMenuPolicy(Qt::NoContextMenu);
  page->settings()->setAttribute(QWebEngineSettings::LocalContentCanAccessFileUrls, false);
  connect(page, &QWebEnginePage::permissionRequested, [](QWebEnginePermission p) { p.deny(); });
  connect(page, &QWebEnginePage::windowCloseRequested, this, [this, view] {
    if (view == extensionView) closePanel();
  });
  connect(page, &QWebEnginePage::loadFinished, this, [this, view](bool ok) {
    if (view == extensionView && !ok) showMessage("Could not open the Bitwarden popup.", false);
  });
  layout->insertWidget(0, view, 1, Qt::AlignHCenter);
  resize(owner, ratio);
  view->show();
  view->setFocus();
  view->load(action);
}

void Bitwarden::resize(QWebEngineView *tab, double scale) {
  if (owner != tab || !panel) return;
  ratio = scale;
  panel->setGeometry(tab->rect());
  QFont font = QApplication::font();
  font.setPixelSize(qMax(9, qRound(14 * scale)));
  panel->setFont(font);
  auto box = panel->layout();
  int inset = qRound(9 * scale);
  box->setContentsMargins(inset, inset, inset, inset);
  if (extensionView) {
    const int width = qMax(1, qMin(tab->width() - 2 * inset, qRound(420 * scale)));
    extensionView->setFixedWidth(width);
    extensionView->setZoomFactor(qMax(0.25, qMin(scale, width / 380.0)));
  }
}

void Bitwarden::closePanel() {
  if (panel) {
    panel->hide();
    panel->deleteLater();
  }
  if (owner) owner->setFocus();
  pressed = nullptr;
  extensionView = nullptr;
  panel = nullptr;
  owner = nullptr;
}

void Bitwarden::dismiss(QWebEngineView *tab) {
  if (owner == tab) closePanel();
}

// No input falls through to the document underneath the extension.
bool Bitwarden::handlePointer(QEvent::Type type, QPointF &position, Qt::MouseButton button) {
  auto target = panel->childAt(position.toPoint());
  if (type == QEvent::MouseButtonPress && button == Qt::LeftButton)
    pressed = qobject_cast<QPushButton *>(target);
  if (type == QEvent::MouseButtonRelease && pressed) {
    auto click = qobject_cast<QPushButton *>(pressed.data());
    pressed = nullptr;
    if (click && target == click && button == Qt::LeftButton) click->click();
    return true;
  }
  if (!target || !extensionView || (target != extensionView && !extensionView->isAncestorOf(target))) return true;
  position = extensionView->mapFrom(panel, position);
  return false;
}
