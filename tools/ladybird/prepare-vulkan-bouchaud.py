#!/usr/bin/env python3
"""Configure the opt-in Bouchaud Skia/Vulkan compositor in the pinned worktree."""
from pathlib import Path
import sys


def remplace(root: Path, chemin: str, source: str, cible: str) -> None:
    fichier = root / chemin
    texte = fichier.read_text(encoding="utf-8")
    if cible in texte:
        return
    if texte.count(source) != 1:
        raise SystemExit(f"Ancre Vulkan introuvable dans {chemin}")
    fichier.write_text(texte.replace(source, cible, 1), encoding="utf-8")


def prepare_canvas_snapshots(root: Path) -> None:
    """Keep an immutable Skia image at the presentation boundary of GPU canvases."""
    registry = "Libraries/LibWeb/Painting/CanvasSurfaceRegistry.h"
    remplace(root, registry, "#include <AK/HashMap.h>", "#include <AK/HashMap.h>\n#include <core/SkImage.h>")
    remplace(root, registry, "        m_surfaces.set(id, move(surface));",
             "        m_presented_images.remove(id);\n        m_surfaces.set(id, move(surface));")
    remplace(root, registry, "    void remove_canvas_surface(CanvasId id)\n    {",
             """    bool publish_gpu_snapshot(CanvasId id, Gfx::PaintingSurface const& surface)
    {
        if (!surface.skia_backend_context())
            return false;
        auto image = surface.sk_image_snapshot<sk_sp<SkImage>>();
        if (!image)
            return false;
        m_presented_images.set(id, move(image));
        m_surfaces.remove(id);
        return true;
    }

    sk_sp<SkImage> presented_image(CanvasId id) const
    {
        if (auto it = m_presented_images.find(id); it != m_presented_images.end())
            return it->value;
        auto const* surface = canvas_surface(id);
        return surface ? surface->sk_image_snapshot<sk_sp<SkImage>>() : nullptr;
    }

    void remove_canvas_surface(CanvasId id)
    {
        m_presented_images.remove(id);""")
    remplace(root, registry, "    u64 m_next_canvas_id { 1 };",
             "    u64 m_next_canvas_id { 1 };\n    HashMap<CanvasId, sk_sp<SkImage>> m_presented_images;")

    host = "Services/Compositor/CanvasHost.cpp"
    remplace(root, "Services/Compositor/CanvasHost.h",
             "        NonnullRefPtr<Gfx::PaintingSurface> presented_surface;",
             "        RefPtr<Gfx::PaintingSurface> presented_surface;")
    remplace(root, host, """    auto presented_surface = create_presented_canvas_surface(command_player->surface());
    auto canvas_id = m_canvas_surface_registry.create_canvas_surface(presented_surface);
    Canvas2DContext context {
        .command_player = command_player.release_nonnull(),
        .presented_surface = move(presented_surface),
    };""",
             """    auto canvas_id = m_canvas_surface_registry.allocate_canvas_id();
    Canvas2DContext context { .command_player = command_player.release_nonnull(), .presented_surface = {} };
    present_canvas_2d_context(canvas_id, context);""")
    remplace(root, host, """    copy_surface_contents(context.command_player->surface(), context.presented_surface);
    m_canvas_surface_registry.set_canvas_surface(canvas_id, context.presented_surface);""",
             """    auto& source = *context.command_player->surface();
    if (m_canvas_surface_registry.publish_gpu_snapshot(canvas_id, source)) {
        context.presented_surface = nullptr;
    } else {
        if (context.presented_surface)
            copy_surface_contents(source, *context.presented_surface);
        else
            context.presented_surface = create_presented_canvas_surface(source);
        m_canvas_surface_registry.set_canvas_surface(canvas_id, *context.presented_surface);
    }""")
    remplace(root, registry, "    CanvasId allocate_canvas_id()", """    void discard_gpu_snapshot(CanvasId id)
    {
        m_presented_images.remove(id);
    }

    CanvasId allocate_canvas_id()""")
    remplace(root, host, "            canvas_context->command_player->play(segment.commands);",
             """            // The same synchronous segment replaces this presentation. Other
            // consumers keep their sk_sp; Skia still preserves their pixels.
            if (segment.present && !canvas_context->presented_surface)
                m_canvas_surface_registry.discard_gpu_snapshot(segment.canvas_id);
            canvas_context->command_player->play(segment.commands);""")
    remplace(root, "Libraries/LibWeb/Painting/DisplayListPlayerSkia.cpp",
             """    auto* canvas_surface = registry->canvas_surface(command.canvas_id);
    if (!canvas_surface)
        return;

    auto image = canvas_surface->sk_image_snapshot<sk_sp<SkImage>>();""",
             "    auto image = registry->presented_image(command.canvas_id);")


def prepare_canvas_transfers(root: Path) -> None:
    """Clip Canvas2D transfers and reuse small, immutable ImageData sources."""
    canvas = "Libraries/LibWeb/HTML/Canvas"
    view = "Libraries/LibWebView"
    impl = f"{canvas}/Canvas2DContextBase.cpp"
    # Only getImageData consumes the snapshot privately and returns a fresh JS
    # array. Generic bitmap consumers may mutate their result.
    remplace(root, f"{canvas}/Canvas2DContextBase.h", "read_pixels(Gfx::IntRect const&);",
             "read_pixels(Gfx::IntRect const&, bool for_image_data = false);")
    remplace(root, impl, "Canvas2DContextBase::read_pixels(Gfx::IntRect const& rect)",
             "Canvas2DContextBase::read_pixels(Gfx::IntRect const& rect, bool for_image_data)")
    remplace(root, impl, "m_transport->read_back_pixels(rect)",
             "m_transport->read_back_pixels(rect, for_image_data)")
    # A signed WebIDL origin plus a negative extent may exceed 32 bits.
    # Narrow the source only once it is inside the canvas.
    remplace(root, impl, "auto source_rect = Gfx::Rect { x, y, abs_width, abs_height };",
             "Gfx::Rect<i64> source_rect { x, y, abs_width, abs_height };")
    remplace(root, impl, "source_rect.intersected(Gfx::IntRect { {}, m_size });",
             "source_rect.intersected(Gfx::IntRect { {}, m_size }.to_type<i64>());")
    remplace(root, impl, "read_pixels(source_rect_intersected);",
             "read_pixels(source_rect_intersected.to_type<int>(), true);")
    # Pixels outside the canvas remain transparent in the allocated ImageData.
    remplace(root, impl,
             "    painter->draw_bitmap(image_data_bitmap->rect().to_type<float>(), snapshot, snapshot.rect(),",
             """    auto destination = source_rect_intersected.translated(-source_rect.x(), -source_rect.y());
    painter->draw_bitmap(destination.to_type<float>(), snapshot, snapshot.rect(),""")
    remplace(root, impl, "    auto dst_rect = Gfx::FloatRect { dx + dirty_x, dy + dirty_y, dirty_width, dirty_height };",
             "    // Compute the destination after validating the source bitmap below.")
    remplace(root, impl, "    auto source_rect = Gfx::IntRect { dirty_x, dirty_y, dirty_width, dirty_height };",
             "    Gfx::Rect<i64> requested { static_cast<i64>(dirty_x), static_cast<i64>(dirty_y), static_cast<i64>(dirty_width), static_cast<i64>(dirty_height) };")
    remplace(root, impl, "    auto bitmap_snapshot = MUST(Gfx::Bitmap::create_shareable(source_bitmap->format(), source_bitmap->alpha_type(), source_rect.size()));",
             """    // Only the intersection with this canvas can survive the untransformed
    // putImageData. Keep the caller's pixel snapshot at recording time.
    auto const origin_x = static_cast<i64>(dx);
    auto const origin_y = static_cast<i64>(dy);
    auto destination = requested.intersected(source_bitmap->rect().to_type<i64>())
                           .translated(origin_x, origin_y)
                           .intersected(Gfx::IntRect { {}, m_size }.to_type<i64>());
    if (destination.is_empty())
        return {};
    auto source_rect = destination.translated(-origin_x, -origin_y).to_type<int>();
    auto dst_rect = destination.to_type<float>();
    auto bitmap_snapshot = TRY_OR_THROW_OOM(realm().vm(), Gfx::Bitmap::create_shareable(source_bitmap->format(), source_bitmap->alpha_type(), source_rect.size()));""")
    remplace(root, f"{canvas}/RemoteCanvas2DTransport.h", "read_back_pixels(Gfx::IntRect const&) = 0;",
             "read_back_pixels(Gfx::IntRect const&, bool for_image_data) = 0;")
    remplace(root, f"{view}/CompositorHostBase.cpp", "read_back_pixels(Gfx::IntRect const& rect) override",
             "read_back_pixels(Gfx::IntRect const& rect, bool for_image_data) override")
    remplace(root, f"{view}/CompositorHostBase.cpp", "auto shareable_bitmap = m_connection->get_canvas_pixels(*m_canvas_id, rect)",
             "auto shareable_bitmap = m_connection->get_canvas_pixels(*m_canvas_id, rect, for_image_data)")
    header = f"{view}/CompositorConnection.h"
    connection = f"{view}/CompositorConnection.cpp"
    remplace(root, header, "get_canvas_pixels(Web::Painting::CanvasId, Gfx::IntRect);",
             "get_canvas_pixels(Web::Painting::CanvasId, Gfx::IntRect, bool for_image_data = false);")
    remplace(root, header, "    struct PendingScreenshot {", """    struct CanvasPixelRead {
        Web::Painting::CanvasId id;
        Gfx::IntRect rect;
        Gfx::ShareableBitmap pixels;
    };
    Optional<CanvasPixelRead> m_last_canvas_read;

    struct PendingScreenshot {""")
    remplace(root, connection, "    auto encoded_message = MUST(Messages::CompositorWebContentServer::UpdateCanvas2dStream::static_encode(stream.take_segments()));",
             """    auto segments = stream.take_segments();
    if (m_last_canvas_read.has_value()) {
        for (auto const& segment : segments) {
            if (segment.canvas_id == m_last_canvas_read->id && !segment.commands.is_empty()) {
                m_last_canvas_read.clear();
                break;
            }
        }
    }
    auto encoded_message = MUST(Messages::CompositorWebContentServer::UpdateCanvas2dStream::static_encode(segments));""")
    remplace(root, connection, "    async_destroy_canvas_context(canvas_id);",
             """    if (m_last_canvas_read.has_value() && m_last_canvas_read->id == canvas_id)
        m_last_canvas_read.clear();
    async_destroy_canvas_context(canvas_id);""")
    remplace(root, connection, "    m_has_lost_compositor = true;",
             "    m_has_lost_compositor = true;\n    m_last_canvas_read.clear();")
    remplace(root, connection, "CompositorConnection::get_canvas_pixels(Web::Painting::CanvasId canvas_id, Gfx::IntRect rect)",
             "CompositorConnection::get_canvas_pixels(Web::Painting::CanvasId canvas_id, Gfx::IntRect rect, bool for_image_data)")
    remplace(root, connection, """    auto response = send_sync<Messages::CompositorWebContentServer::GetCanvasPixels>(canvas_id, rect);
    return response->take_pixels();""",
             """    if (for_image_data && m_last_canvas_read.has_value()
        && m_last_canvas_read->id == canvas_id && m_last_canvas_read->rect == rect)
        return m_last_canvas_read->pixels;

    auto response = send_sync_but_allow_failure<Messages::CompositorWebContentServer::GetCanvasPixels>(canvas_id, rect);
    if (!response) {
        did_lose_compositor();
        return {};
    }
    auto pixels = response->take_pixels();
    // The compositor creates a fresh shared bitmap for each read. Retain at
    // most one small mapping; ImageData owns its separately converted array.
    if (for_image_data && pixels.is_valid() && pixels.bitmap()->size() == rect.size()
        && pixels.bitmap()->size_in_bytes() <= 16 * KiB)
        m_last_canvas_read = CanvasPixelRead { canvas_id, rect, pixels };
    return pixels;""")
    remplace(root, "Services/Compositor/CanvasHost.cpp",
             "    surface.read_into_bitmap(*bitmap, clipped_rect.location());",
             """    if (!surface.try_read_into_bitmap(*bitmap, clipped_rect.location(), bitmap->rect()))
        return {};""")


def main() -> None:
    if len(sys.argv) != 2:
        raise SystemExit("usage: prepare-vulkan-bouchaud.py LADYBIRD_WORKTREE")
    root = Path(sys.argv[1])
    prepare_canvas_snapshots(root)
    prepare_canvas_transfers(root)
    deps = "Meta/CMake/check_for_dependencies.cmake"
    remplace(
        root, deps,
        "        if (((LINUX AND NOT ANDROID) OR BSD) AND GLSLANG_VALIDATOR)",
        "        if (NOT BOUCHAUD_VULKAN_COMPOSITOR AND ((LINUX AND NOT ANDROID) OR BSD) AND GLSLANG_VALIDATOR)",
    )
    remplace(
        root, deps, "\nfind_package(CURL REQUIRED)",
        """
if (BOUCHAUD_VULKAN_COMPOSITOR AND NOT HAS_VULKAN)
    message(FATAL_ERROR "Bouchaud Vulkan compositor requires Vulkan Loader, headers and VMA")
endif()
if (BOUCHAUD_VULKAN_COMPOSITOR)
    add_cxx_compile_definitions(BOUCHAUD_VULKAN_COMPOSITOR=1)
endif()

find_package(CURL REQUIRED)""",
    )

    services = "Services/Compositor"
    (root / services / "BouchaudSurfaceTest.cpp").write_bytes(
        Path(__file__).with_name("test-vulkan-surfaces.cpp").read_bytes()
    )
    remplace(
        root, f"{services}/CMakeLists.txt", "add_executable(Compositor main.cpp)",
        """add_executable(Compositor main.cpp)
if (BOUCHAUD_VULKAN_COMPOSITOR)
    # CompositorState.h exposes CanvasSurfaceRegistry and its Skia snapshots.
    target_link_libraries(compositorservice INTERFACE skia)
    add_executable(BouchaudSurfaceTest EXCLUDE_FROM_ALL BouchaudSurfaceTest.cpp BackingStoreManager.cpp)
    add_dependencies(BouchaudSurfaceTest generate_bindings)
    target_include_directories(BouchaudSurfaceTest PRIVATE ${LADYBIRD_SOURCE_DIR}/Services/)
    target_link_libraries(BouchaudSurfaceTest PRIVATE LibGfx LibCore LibIPC skia)
    # Link the pinned static Rust crates with the runtime compositor link policy.
    target_link_options(BouchaudSurfaceTest PRIVATE $<TARGET_PROPERTY:Compositor,LINK_OPTIONS>
        LINKER:--wrap=_ZN9SkSurface10readPixelsERK8SkPixmapii)
endif()""",
    )

    # Do not inspect handles returned by an unsuccessful or truncated enumeration.
    vulkan = "Libraries/LibGfx/VulkanContext.cpp"
    remplace(
        root, vulkan,
        """    vkEnumeratePhysicalDevices(instance, &device_count, nullptr);""",
        """#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    if (auto result = vkEnumeratePhysicalDevices(instance, &device_count, nullptr); result != VK_SUCCESS) {
        dbgln("[LB:SKIA] vulkan_enumerate_count_error={}", static_cast<int>(result));
        return Error::from_string_literal("Physical device count failed");
    }
#else
    vkEnumeratePhysicalDevices(instance, &device_count, nullptr);
#endif""",
    )
    remplace(
        root, vulkan,
        """    vkEnumeratePhysicalDevices(instance, &device_count, devices.data());""",
        """#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    if (auto result = vkEnumeratePhysicalDevices(instance, &device_count, devices.data()); result != VK_SUCCESS) {
        dbgln("[LB:SKIA] vulkan_enumerate_devices_error={}", static_cast<int>(result));
        return Error::from_string_literal("Physical device enumeration failed");
    }
    if (device_count == 0)
        return Error::from_string_literal("No physical devices after enumeration");
    devices.resize(device_count);
#else
    vkEnumeratePhysicalDevices(instance, &device_count, devices.data());
#endif""",
    )
    remplace(
        root, vulkan,
        """    for (auto const& device : devices) {
        if (picked_device == VK_NULL_HANDLE)""",
        """    for (auto const& device : devices) {
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
        uint32_t queue_count = 0;
        vkGetPhysicalDeviceQueueFamilyProperties(device, &queue_count, nullptr);
        if (queue_count == 0)
            continue;
        Vector<VkQueueFamilyProperties> queues;
        queues.resize(queue_count);
        vkGetPhysicalDeviceQueueFamilyProperties(device, &queue_count, queues.data());
        bool has_graphics = false;
        for (uint32_t index = 0; index < queue_count; ++index) {
            if (queues[index].queueCount > 0 && (queues[index].queueFlags & VK_QUEUE_GRAPHICS_BIT)) {
                has_graphics = true;
                break;
            }
        }
        if (!has_graphics)
            continue;
#endif
        if (picked_device == VK_NULL_HANDLE)""",
    )
    remplace(
        root, vulkan,
        """    VERIFY_NOT_REACHED();
}

static ErrorOr<VkDevice> create_logical_device""",
        """#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    return Error::from_string_literal("No Vulkan physical device with a graphics queue");
#else
    VERIFY_NOT_REACHED();
#endif
}

static ErrorOr<VkDevice> create_logical_device""",
    )

    # The platform selects CPU if optional Vulkan initialisation fails.
    remplace(
        root, "Libraries/LibGfx/SkiaBackendContext.cpp",
        """    backend_context.fMemoryAllocator = create_skia_vulkan_memory_allocator(vulkan_context);
    VERIFY(backend_context.fMemoryAllocator);

    sk_sp<GrDirectContext> ctx = GrDirectContexts::MakeVulkan(backend_context);
    VERIFY(ctx);""",
        """    backend_context.fMemoryAllocator = create_skia_vulkan_memory_allocator(vulkan_context);
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    sk_sp<GrDirectContext> ctx;
    if (backend_context.fMemoryAllocator)
        ctx = GrDirectContexts::MakeVulkan(backend_context);
    if (!ctx) {
        backend_context.fMemoryAllocator.reset();
        vkDestroyDevice(vulkan_context.logical_device, nullptr);
        vkDestroyInstance(vulkan_context.instance, nullptr);
        return {};
    }
#else
    VERIFY(backend_context.fMemoryAllocator);
    sk_sp<GrDirectContext> ctx = GrDirectContexts::MakeVulkan(backend_context);
    VERIFY(ctx);
#endif""",
    )
    remplace(
        root, "Libraries/LibGfx/VulkanContext.cpp",
        """    auto* instance = TRY(create_instance(api_version));
    auto* physical_device = TRY(pick_physical_device(instance));

    uint32_t graphics_queue_family = 0;
    auto* logical_device = TRY(create_logical_device(physical_device, &graphics_queue_family));""",
        """    auto* instance = TRY(create_instance(api_version));
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    auto physical = pick_physical_device(instance);
    if (physical.is_error()) {
        vkDestroyInstance(instance, nullptr);
        return physical.release_error();
    }
    auto* physical_device = physical.release_value();
    uint32_t graphics_queue_family = 0;
    auto device = create_logical_device(physical_device, &graphics_queue_family);
    if (device.is_error()) {
        vkDestroyInstance(instance, nullptr);
        return device.release_error();
    }
    auto* logical_device = device.release_value();
#else
    auto* physical_device = TRY(pick_physical_device(instance));
    uint32_t graphics_queue_family = 0;
    auto* logical_device = TRY(create_logical_device(physical_device, &graphics_queue_family));
#endif""",
    )
    remplace(
        root, "Services/Compositor/main.cpp",
        "    auto skia_backend_context = Gfx::SkiaBackendContext::the_main_thread_context();",
        """    auto skia_backend_context = Gfx::SkiaBackendContext::the_main_thread_context();
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    dbgln("[LB:SKIA] backend={}", skia_backend_context ? "vulkan" : "cpu");
#endif""",
    )

    remplace(
        root, "Libraries/LibGfx/PaintingSurface.h", "#include <LibGfx/Size.h>",
        """#include <LibGfx/Size.h>
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
#    include <AK/Optional.h>
#    include <LibGfx/Rect.h>
#endif""",
    )
    remplace(
        root, "Libraries/LibGfx/PaintingSurface.h",
        "    void read_into_bitmap(Bitmap&, IntPoint source_position = {}) const;",
        """    void read_into_bitmap(Bitmap&, IntPoint source_position = {}) const;
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    bool try_read_into_bitmap(Bitmap&, IntPoint source_position = {}, Optional<IntRect> destination = {}) const;
#endif""",
    )
    remplace(
        root, "Libraries/LibGfx/PaintingSurface.cpp",
        """void PaintingSurface::read_into_bitmap(Bitmap& bitmap, IntPoint source_position) const
{""",
        """void PaintingSurface::read_into_bitmap(Bitmap& bitmap, IntPoint source_position) const
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
{
    try_read_into_bitmap(bitmap, source_position);
}

bool PaintingSurface::try_read_into_bitmap(Bitmap& bitmap, IntPoint source_position, Optional<IntRect> destination) const
#endif
{""",
    )
    remplace(
        root, "Libraries/LibGfx/PaintingSurface.cpp",
        "    m_impl->surface->readPixels(pixmap, source_position.x(), source_position.y());",
        """#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    if (destination.has_value()) {
        auto const& rect = *destination;
        // Skia may clip an out-of-bounds source and still return true. The
        // compositor requires every requested pixel before publishing.
        if (rect.is_empty() || source_position.x() < 0 || source_position.y() < 0
            || rect.width() > size().width() - source_position.x()
            || rect.height() > size().height() - source_position.y())
            return false;
        auto const subset_rect = SkIRect::MakeXYWH(rect.x(), rect.y(), rect.width(), rect.height());
        SkPixmap subset;
        if (!pixmap.bounds().contains(subset_rect) || !pixmap.extractSubset(&subset, subset_rect))
            return false;
        return m_impl->surface->readPixels(subset, source_position.x(), source_position.y());
    }
    return m_impl->surface->readPixels(pixmap, source_position.x(), source_position.y());
#else
    m_impl->surface->readPixels(pixmap, source_position.x(), source_position.y());
#endif""",
    )
    remplace(
        root, "Libraries/LibGfx/PaintingSurface.h",
        "    Function<void(PaintingSurface&)> on_flush;",
        """    Function<void(PaintingSurface&)> on_flush;
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    bool bouchaud_readback_succeeded { false };
    Optional<IntRect> bouchaud_readback_damage;
#endif""",
    )
    remplace(
        root, "Services/Compositor/BackingStoreManager.cpp",
        "#include <AK/AnyOf.h>",
        """#include <AK/AnyOf.h>
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
#    include <AK/Time.h>
#    include <stdlib.h>
#    include <string.h>
#endif""",
    )
    remplace(
        root, "Services/Compositor/BackingStoreManager.cpp",
        """    auto bitmap = buffer.bitmap();
    surface->on_flush = [bitmap = move(bitmap)](auto& surface) {
        surface.read_into_bitmap(*bitmap);
    };""",
        """    auto bitmap = buffer.bitmap();
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    // RenderTarget peut échouer après une initialisation Vulkan réussie.
    // Le repli dessine directement dans le bitmap partagé.
    if (!surface->skia_backend_context())
        return Gfx::PaintingSurface::wrap_bitmap(*bitmap);
    // Each published bitmap needs a complete copy before partial updates.
    surface->on_flush = [bitmap = move(bitmap), needs_full_readback = true](auto& surface) mutable {
        static bool const partial = [] {
            auto const* setting = getenv("BOUCHAUD_SKIA_PARTIAL_READBACK");
            return setting && strcmp(setting, "1") == 0;
        }();
        auto const damage = surface.bouchaud_readback_damage;
        surface.bouchaud_readback_damage.clear();
        // Empty accumulated damage on an initialized store means its shared
        // bitmap still contains every pixel. An absent rectangle is unknown.
        if (partial && !needs_full_readback && damage.has_value() && damage->is_empty())
            return;
        auto const start = MonotonicTime::now();
        bool const try_subset = partial && !needs_full_readback && damage.has_value()
            && !damage->is_empty() && damage->size() != surface.size();
        bool const copied_subset = try_subset && surface.try_read_into_bitmap(*bitmap, damage->location(), damage);
        surface.bouchaud_readback_succeeded = copied_subset || surface.try_read_into_bitmap(*bitmap);
        needs_full_readback = !surface.bouchaud_readback_succeeded;
        if (!surface.bouchaud_readback_succeeded) {
            warnln("[LB:SKIA] readback=failed");
            return;
        }
        static bool reported_subset = false;
        if (copied_subset && !reported_subset) {
            dbgln("[LB:SKIA] readback=partial");
            reported_subset = true;
        }
        // #361 : BOUCHAUD_SKIA_READBACK_TRACE trace chaque relecture (banc A/B).
        static bool const trace = getenv("BOUCHAUD_SKIA_READBACK_TRACE") != nullptr;
        static u64 successful_readbacks = 0;
        if (++successful_readbacks == 1)
            dbgln("[LB:SKIA] readback=vulkan");
        if (trace || successful_readbacks % 120 == 1) {
            auto const copied_size = copied_subset ? damage->size() : bitmap->size();
            dbgln("[LB:SKIA] readback_us={} readback_bytes={} scope={} copy={}",
                (MonotonicTime::now() - start).to_microseconds(),
                static_cast<u64>(copied_size.width()) * copied_size.height() * 4,
                copied_subset ? "partial" : "full", successful_readbacks);
        }
    };
#else
    surface->on_flush = [bitmap = move(bitmap)](auto& surface) {
        surface.read_into_bitmap(*bitmap);
    };
#endif""",
    )

    remplace(
        root, "Services/Compositor/BackingStoreManager.cpp",
        """        auto buffer = Gfx::SharedImageBuffer::create(allocation.size);
        if (should_publish)""",
        """#ifdef BOUCHAUD_VULKAN_COMPOSITOR
        // Nested contexts are sampled as Skia surfaces by the same Compositor.
        // They have no bitmap consumer outside this process.
        if (!should_publish) {
            m_backing_stores.append({
                .surface = Gfx::PaintingSurface::create_with_size(allocation.size, Gfx::BitmapFormat::BGRA8888, Gfx::AlphaType::Premultiplied, skia_backend_context),
                .bitmap_id = allocation.bitmap_ids[i],
                .state = initial_buffer_state(i),
                .accumulated_damage = { {}, allocation.size },
            });
            continue;
        }
#endif
        auto buffer = Gfx::SharedImageBuffer::create(allocation.size);
        if (should_publish)""",
    )
    remplace(
        root, "Services/Compositor/BackingStoreManager.cpp",
        "        auto damage_rect = store.accumulated_damage;",
        """        auto damage_rect = store.accumulated_damage;
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
        store.surface->bouchaud_readback_damage = damage_rect;
#endif""",
    )
    remplace(
        root, "Services/Compositor/ContextState.h", "    void invalidate_backing_stores();",
        """    void invalidate_backing_stores();
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    void disable_gpu_publication();
#endif""",
    )
    remplace(
        root, "Services/Compositor/ContextState.h", "    RefPtr<Gfx::PaintingSurface> m_damage_surface;",
        """    RefPtr<Gfx::PaintingSurface> m_damage_surface;
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    bool m_bouchaud_cpu_publication { false };
#endif""",
    )
    remplace(
        root, "Services/Compositor/ContextState.cpp", "void ContextState::invalidate_backing_stores()",
        """#ifdef BOUCHAUD_VULKAN_COMPOSITOR
void ContextState::disable_gpu_publication()
{
    m_bouchaud_cpu_publication = true;
    m_damage_surface = nullptr;
    m_latest_rendered_surface = nullptr;
    // A queued frame may describe only damage since the failed present.
    // Its publication must also replace every pixel of the lost frame.
    if (m_pending_present_frame.has_value())
        m_pending_present_frame->damage_rect = { {}, m_pending_present_frame->viewport_rect.size() };
    invalidate_backing_stores();
}
#endif

void ContextState::invalidate_backing_stores()""",
    )
    remplace(
        root, "Services/Compositor/ContextState.cpp",
        "    return m_backing_store_manager.allocate_backing_stores(*allocation, skia_backend_context, presents_to_client(), gpu_sharing);",
        """#ifdef BOUCHAUD_VULKAN_COMPOSITOR
    if (m_bouchaud_cpu_publication)
        return m_backing_store_manager.allocate_backing_stores(*allocation, {}, presents_to_client(), gpu_sharing);
#endif
    return m_backing_store_manager.allocate_backing_stores(*allocation, skia_backend_context, presents_to_client(), gpu_sharing);""",
    )
    remplace(
        root, "Services/Compositor/CompositorState.cpp",
        """    context->did_finish_gpu_present(bitmap_id);
    if (context->presents_to_client()) {
        VERIFY(m_client);""",
        """    context->did_finish_gpu_present(bitmap_id);
    if (context->presents_to_client()) {
#ifdef BOUCHAUD_VULKAN_COMPOSITOR
        // The Skia completion callback reached the event loop. Require the
        // corresponding Vulkan surface and successful readback before attesting.
        auto const& rendered = context->latest_rendered_surface();
        if (rendered && rendered->on_flush && !rendered->bouchaud_readback_succeeded) {
            // Never publish stale pixels. The failed buffer was never sent to
            // the UI. Allocate new IDs and repaint the viewport using CPU.
            context->disable_gpu_publication();
            resize_backing_stores_if_needed(context_id, *context);
            schedule_pending_present_frame_if_unblocked(context_id, *context);
            return;
        }
        static bool reported_vulkan_render = false;
        if (!reported_vulkan_render && rendered && rendered->skia_backend_context() && rendered->bouchaud_readback_succeeded) {
            dbgln("LADYBIRD_RENDER_BACKEND=vulkan");
            reported_vulkan_render = true;
        }
#endif
        VERIFY(m_client);""",
    )


if __name__ == "__main__":
    main()
