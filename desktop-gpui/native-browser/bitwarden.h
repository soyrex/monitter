#pragma once

#include <QEvent>
#include <QPointer>
#include <QWebEngineView>
#include <QTemporaryDir>
#include <memory>

// A single extension popup per profile. Its page is never registered as a
// browser tab or exposed to the host's document evaluation/metadata channels.
class Bitwarden : public QObject {
public:
  static void configureEngine();
  explicit Bitwarden(QWebEngineProfile *profile);
  void select(QWebEngineView *tab);
  void toggle(QWebEngineView *tab, double scale);
  void dismiss(QWebEngineView *tab);
  void resize(QWebEngineView *tab, double scale);
  bool showing(QWebEngineView *tab) const { return owner == tab; }
  QWebEngineView *popup() const { return extensionView; }
  bool handlePointer(QEvent::Type type, QPointF &position, Qt::MouseButton button);

private:
  void clearBody();
  void showMessage(const QString &message, bool allowEnable);
  void openPopup();
  void load();
  void disable();
  void closePanel();
  QWebEngineProfile *profile;
  QString marker;
  QString problem;
  QUrl action;
  bool available = false;
  bool loading = false;
  std::unique_ptr<QTemporaryDir> package;
  double ratio = 1;
  QPointer<QWebEngineView> owner;
  QPointer<QWidget> panel;
  QPointer<QWebEngineView> extensionView;
  QPointer<QWidget> pressed;
};
