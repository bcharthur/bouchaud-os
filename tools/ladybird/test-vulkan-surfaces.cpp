// Host qualification of the pinned Compositor's actual publication buffers.
#include <Compositor/BackingStoreManager.h>
#include <LibGfx/Bitmap.h>
#include <LibGfx/PaintingSurface.h>
#include <LibGfx/SharedImageBuffer.h>
#include <LibWeb/Painting/CanvasSurfaceRegistry.h>
#include <core/SkCanvas.h>
#include <core/SkPaint.h>
#include <core/SkPixmap.h>
#include <gpu/ganesh/GrBackendSurface.h>
#include <gpu/ganesh/SkImageGanesh.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

// The pinned Skia archive is static. Count transfers at the real SkPixmap
// overload, independently of the compositor's telemetry. Forward the call
// unchanged except when explicitly exercising the failed-subset retry.
static unsigned read_calls;
static u64 read_bytes;
static bool reject_next_read;
extern "C" bool real_read(SkSurface*, SkPixmap const&, int, int) asm("__real__ZN9SkSurface10readPixelsERK8SkPixmapii");
extern "C" bool observed_read(SkSurface*, SkPixmap const&, int, int) asm("__wrap__ZN9SkSurface10readPixelsERK8SkPixmapii");
bool observed_read(SkSurface* surface, SkPixmap const& dest, int x, int y)
{
    ++read_calls;
    if (reject_next_read) {
        reject_next_read = false;
        return false;
    }
    bool success = real_read(surface, dest, x, y);
    if (success)
        read_bytes += static_cast<u64>(dest.width()) * dest.height() * 4;
    return success;
}

static u64 nanoseconds()
{
    timespec ts {};
    VERIFY(clock_gettime(CLOCK_MONOTONIC, &ts) == 0);
    return static_cast<u64>(ts.tv_sec) * 1000000000 + static_cast<u64>(ts.tv_nsec);
}

static void verify_canvas_snapshot(RefPtr<Gfx::SkiaBackendContext> const& context)
{
    Web::Painting::CanvasSurfaceRegistry registry;
    auto make_surface = [&] {
        return Gfx::PaintingSurface::create_with_size({ 17, 19 },
            Gfx::BitmapFormat::BGRA8888, Gfx::AlphaType::Premultiplied, context);
    };
    RefPtr<Gfx::PaintingSurface> draw = make_surface();
    draw->canvas().clear(SK_ColorRED);
    auto id = registry.allocate_canvas_id();
    read_calls = 0;
    VERIFY(registry.publish_gpu_snapshot(id, *draw) == static_cast<bool>(context));
    if (!context)
        registry.set_canvas_surface(id, *draw);
    auto red_frame = registry.presented_image(id);
    VERIFY(red_frame);
    draw->canvas().clear(SK_ColorGREEN);
    if (context)
        VERIFY(registry.publish_gpu_snapshot(id, *draw));
    auto green_frame = registry.presented_image(id);
    VERIFY(green_frame);
    registry.remove_canvas_surface(id);
    VERIFY(!registry.presented_image(id));
    draw = nullptr;
    auto composite = make_surface();
    composite->canvas().drawImage(red_frame, 0, 0);
    composite->canvas().drawImage(green_frame, 8, 0);
    VERIFY(read_calls == 0);
    auto pixels = composite->snapshot_bitmap();
    VERIFY(pixels->scanline(3)[0] == 0xffff0000u);
    VERIFY(pixels->scanline(3)[8] == 0xff00ff00u);
}

// An observer that holds a previous presentation forces Skia to preserve it.
// Observe the actual backend texture across otherwise identical small writes.
static void verify_canvas_texture_reuse(Gfx::SkiaBackendContext& context, bool discard)
{
    Web::Painting::CanvasSurfaceRegistry registry;
    auto id = registry.allocate_canvas_id();
    auto source = Gfx::PaintingSurface::create_with_size({ 512, 256 },
        Gfx::BitmapFormat::BGRA8888, Gfx::AlphaType::Premultiplied, context);
    source->canvas().clear(SK_ColorBLUE);
    VERIFY(registry.publish_gpu_snapshot(id, *source));
    auto texture = [&] {
        GrBackendTexture result;
        VERIFY(SkImages::GetBackendTextureFromImage(registry.presented_image(id).get(), &result, false));
        return result;
    };
    auto previous = texture();
    unsigned changes = 0;
    read_calls = 0;
    sk_sp<SkImage> held;
    auto start = nanoseconds();
    for (int i = 0; i < 48; ++i) {
        if (i == 24)
            held = registry.presented_image(id);
        if (discard)
            registry.discard_gpu_snapshot(id);
        SkPaint paint;
        paint.setColor(SkColorSetARGB(255, i, 0, 0));
        source->canvas().drawRect(SkRect::MakeXYWH(8, 8, 16, 16), paint);
        VERIFY(registry.publish_gpu_snapshot(id, *source));
        auto current = texture();
        changes += !previous.isSameTexture(current);
        previous = current;
    }
    context.flush_and_submit(&source->sk_surface());
    auto result = source->snapshot_bitmap();
    auto elapsed = nanoseconds() - start;
    VERIFY(read_calls == 1);
    VERIFY(changes == (discard ? 1u : 48u));
    VERIFY(result->scanline(9)[9] == 0xff2f0000u && result->scanline(0)[0] == 0xff0000ffu);
    registry.remove_canvas_surface(id);
    source->canvas().clear(SK_ColorGREEN);
    source->canvas().drawImage(held, 0, 0);
    auto saved = source->snapshot_bitmap();
    VERIFY(saved->scanline(9)[9] == 0xff170000u && saved->scanline(0)[0] == 0xff0000ffu);
    printf("canvas_frames=48 discard=%u changed_textures=%u through_read_us=%llu\n",
        discard, changes, static_cast<unsigned long long>(elapsed / 1000));
}

int main(int argc, char** argv)
{
    VERIFY(argc == 2 || (argc == 3 && strcmp(argv[2], "retry") == 0));
    bool const exercise_retry = argc == 3;
    auto const* setting = getenv("BOUCHAUD_SKIA_PARTIAL_READBACK");
    bool const partial = setting && strcmp(setting, "1") == 0;
    VERIFY(!exercise_retry || partial);
    bool const expect_gpu = strcmp(argv[1], "vulkan") == 0;
    VERIFY(expect_gpu || strcmp(argv[1], "cpu") == 0);
    auto context = Gfx::SkiaBackendContext::create_independent_gpu_backend();
    VERIFY(static_cast<bool>(context) == expect_gpu);

    verify_canvas_snapshot(context);
    if (context) {
        verify_canvas_texture_reuse(*context, partial);
        verify_canvas_texture_reuse(*context, !partial);
    }

    using Manager = Compositor::BackingStoreManager;
    u64 calls = 0, bytes = 0, elapsed = 0;
    for (int width : { 641, 800 }) {
        int const height = 480;
        Gfx::IntRect bounds { 0, 0, width, height };
        Manager stores;
        auto alloc = stores.resize_backing_stores_if_needed(bounds.size(), Web::Compositor::WindowResizingInProgress::No).release_value();
        auto publication = stores.allocate_backing_stores(alloc, context, true, Manager::GpuSharing::Allowed).release_value();
        Vector<Gfx::SharedImageBuffer> buffers;
        for (auto& image : publication.shared_images)
            buffers.append(Gfx::SharedImageBuffer::import_from_shared_image(move(image)));

        Manager nested;
        VERIFY(!nested.allocate_backing_stores(alloc, context, false, Manager::GpuSharing::Allowed).has_value());
        auto child = nested.acquire_render_target(bounds).release_value();
        VERIFY(!child.surface.on_flush);
        VERIFY(static_cast<bool>(child.surface.skia_backend_context()) == expect_gpu);
        child.surface.canvas().clear(SK_ColorBLUE);
        nested.complete_rendering(child.bitmap_id, false);
        // Sample a nested, unpublished surface in the same graphics context.
        // The parent owns the resulting pixels after releasing the child store.
        auto parent = Gfx::PaintingSurface::create_with_size(bounds.size(), Gfx::BitmapFormat::BGRA8888,
            Gfx::AlphaType::Premultiplied, context);
        parent->copy_from_surface(child.surface);
        VERIFY(!nested.allocate_backing_stores(alloc, context, false, Manager::GpuSharing::Allowed).has_value());
        auto snapshot = parent->snapshot_bitmap();
        VERIFY(snapshot->scanline(height / 2)[width / 2] == 0xff0000ffu);
        Gfx::IntRect dest { 1, 1, 3, 3 };
        snapshot->scanline(1)[1] = 0xff00ff00;
        read_calls = 0;
        VERIFY(!parent->try_read_into_bitmap(*snapshot, { width - 2, height - 2 }, dest));
        VERIFY(!parent->try_read_into_bitmap(*snapshot, {}, Gfx::IntRect { width - 1, 1, 3, 3 }));
        VERIFY(read_calls == 0 && snapshot->scanline(1)[1] == 0xff00ff00);

        if (context) {
            bool completed = false;
            parent->canvas().clear(SK_ColorGREEN);
            context->flush_and_submit_async(&parent->sk_surface(), [&completed] { completed = true; });
            auto deadline = nanoseconds() + 5'000'000'000;
            while (!completed) {
                context->check_async_work_completion();
                VERIFY(nanoseconds() < deadline);
            }
            VERIFY(parent->snapshot_bitmap()->scanline(0)[0] == 0xff00ff00u);
        }

        Vector<u32> expected;
        expected.resize(static_cast<size_t>(width) * height);
        i32 front = publication.bitmap_ids.first();
        for (int frame = 0; frame < 120; ++frame) {
            Gfx::IntRect damage;
            if (frame % 30 == 0)
                damage = bounds;
            else if (frame % 5 < 2)
                damage = { (frame * 7) % (width - 20), height - 12, 20, 12 };
            auto color = static_cast<u32>(0xff000000u | (static_cast<u32>(frame) * 0x010203u));
            for (int y = damage.y(); y < damage.bottom(); ++y) {
                for (int x = damage.x(); x < damage.right(); ++x)
                    expected[static_cast<size_t>(y * width + x)] = color;
            }

            auto target = stores.acquire_render_target(damage).release_value();
            VERIFY(target.bitmap_id != front);
            auto& surface = target.surface;
            VERIFY(static_cast<bool>(surface.skia_backend_context()) == expect_gpu);
            // Repaint exactly the accumulated damage for THIS alternating store.
            auto const r = target.damage_rect;
            SkPaint paint;
            for (int y = r.y(); y < r.bottom(); ++y) {
                for (int x = r.x(); x < r.right();) {
                    int end = x + 1;
                    auto pixel = expected[static_cast<size_t>(y * width + x)];
                    while (end < r.right() && expected[static_cast<size_t>(y * width + end)] == pixel)
                        ++end;
                    paint.setColor(pixel);
                    surface.canvas().drawRect(SkRect::MakeXYWH(x, y, end - x, 1), paint);
                    x = end;
                }
            }
            bool const retry = exercise_retry && frame == 2;
            reject_next_read = retry;
            read_calls = 0;
            read_bytes = 0;
            auto start = nanoseconds();
            if (context)
                context->flush_and_submit(&surface.sk_surface());
            surface.flush();
            elapsed += nanoseconds() - start;
            if (expect_gpu) {
                VERIFY(surface.bouchaud_readback_succeeded);
                auto copied = partial && !retry ? r : bounds;
                VERIFY(read_calls == (retry ? 2u : copied.is_empty() ? 0u : 1u));
                VERIFY(read_bytes == static_cast<u64>(copied.width()) * copied.height() * 4);
            } else {
                VERIFY(read_calls == 0);
            }
            calls += read_calls;
            bytes += read_bytes;
            stores.complete_rendering(target.bitmap_id, true);
            VERIFY(!stores.has_available_buffer());
            auto bitmap = buffers[target.bitmap_id == publication.bitmap_ids.first() ? 0 : 1].bitmap();
            for (int y = 0; y < height; ++y)
                VERIFY(memcmp(bitmap->scanline(y), &expected[static_cast<size_t>(y * width)], static_cast<size_t>(width) * 4) == 0);
            VERIFY(stores.release_buffer(front));
            VERIFY(!stores.release_buffer(front));
            front = target.bitmap_id;
        }
    }
    printf("backend=%s frames=240 readPixels=%llu bytes=%llu submit_and_read_us=%llu\n",
        argv[1], static_cast<unsigned long long>(calls), static_cast<unsigned long long>(bytes), static_cast<unsigned long long>(elapsed / 1000));
}
