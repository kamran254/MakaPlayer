#include "video_surface.h"

#include <QOpenGLContext>
#include <QOpenGLFramebufferObject>
#include <QOpenGLFunctions>
#include <QQuickOpenGLUtils>
#include <QQuickWindow>
#include <clocale>
#include <cstdio>
#include <mpv/client.h>
#include <mpv/render_gl.h>

namespace {

void* procAddress(void*, const char* name)
{
    return reinterpret_cast<void*>(QOpenGLContext::currentContext()->getProcAddress(name));
}

class Renderer : public QQuickFramebufferObject::Renderer
{
public:
    Renderer(VideoSurface* item, mpv_handle* mpv)
        : m_item(item)
        , m_mpv(mpv)
    {
    }

    ~Renderer() override
    {
        if (m_context)
            mpv_render_context_free(m_context);
    }

    QOpenGLFramebufferObject* createFramebufferObject(const QSize& size) override
    {
        if (!m_context) {
            printf("OpenGL: %s\n", QOpenGLContext::currentContext()->functions()->glGetString(GL_VERSION));
            mpv_opengl_init_params gl { procAddress, nullptr };
            mpv_render_param params[] {
                { MPV_RENDER_PARAM_API_TYPE, const_cast<char*>(MPV_RENDER_API_TYPE_OPENGL) },
                { MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, &gl },
                { MPV_RENDER_PARAM_INVALID, nullptr },
            };
            const int err = mpv_render_context_create(&m_context, m_mpv, params);
            if (err < 0)
                qFatal("mpv_render_context_create: %s", mpv_error_string(err));
            mpv_render_context_set_update_callback(
                m_context,
                [](void* item) {
                    // از نخ mpv صدا زده می‌شود؛ درخواست بازترسیم را به نخ رابط می‌سپاریم.
                    QMetaObject::invokeMethod(static_cast<QQuickItem*>(item), "update", Qt::QueuedConnection);
                },
                m_item);
            QMetaObject::invokeMethod(m_item, "ready", Qt::QueuedConnection);
        }
        return QQuickFramebufferObject::Renderer::createFramebufferObject(size);
    }

    void render() override
    {
        // mpv حالت پیش‌فرض OpenGL را فرض می‌کند؛ بدون این بازنشانی، تصویر سیاه یا خراب می‌شود.
        QQuickOpenGLUtils::resetOpenGLState();
        mpv_opengl_fbo fbo { static_cast<int>(framebufferObject()->handle()),
            framebufferObject()->width(), framebufferObject()->height(), 0 };
        int flip = 0;
        mpv_render_param params[] {
            { MPV_RENDER_PARAM_OPENGL_FBO, &fbo },
            { MPV_RENDER_PARAM_FLIP_Y, &flip },
            { MPV_RENDER_PARAM_INVALID, nullptr },
        };
        mpv_render_context_render(m_context, params);
        QQuickOpenGLUtils::resetOpenGLState();
    }

private:
    VideoSurface* m_item;
    mpv_handle* m_mpv;
    mpv_render_context* m_context = nullptr;
};

} // namespace

VideoSurface::VideoSurface(QQuickItem* parent)
    : QQuickFramebufferObject(parent)
{
}

QQuickFramebufferObject::Renderer* VideoSurface::createRenderer() const
{
    return new ::Renderer(const_cast<VideoSurface*>(this), reinterpret_cast<mpv_handle*>(m_handle));
}

void prepare_qt()
{
    // Qt زبان سیستم را فعال می‌کند، ولی mpv بدون قالب عددی «C» ساخته نمی‌شود.
    std::setlocale(LC_NUMERIC, "C");
    QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL);
    qmlRegisterType<VideoSurface>("maka.video", 1, 0, "VideoSurface");
}
