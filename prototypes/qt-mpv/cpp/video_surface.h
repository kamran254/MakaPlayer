#pragma once

#include <QQuickFramebufferObject>

// سطحی در صحنهٔ QML که mpv روی آن نقاشی می‌کند. Qt ارث‌بری از
// QQuickFramebufferObject را لازم دارد و این کار فقط در ++C ممکن است.
class VideoSurface : public QQuickFramebufferObject
{
    Q_OBJECT
    // نشانی mpv_handle که سمت Rust مالک آن است.
    Q_PROPERTY(qint64 handle MEMBER m_handle NOTIFY handleChanged)

public:
    explicit VideoSurface(QQuickItem* parent = nullptr);
    Renderer* createRenderer() const override;

Q_SIGNALS:
    void handleChanged();
    void ready();

private:
    qint64 m_handle = 0;
};

// باید پس از ساخت QGuiApplication و پیش از ساخت mpv و پنجره صدا زده شود.
void prepare_qt();
