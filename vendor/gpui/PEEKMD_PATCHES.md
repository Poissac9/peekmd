# Vendored gpui 0.2.2 (crates.io): PeekMD patches

Upstream: https://crates.io/crates/gpui/0.2.2 (Zed Industries, Apache-2.0). It is vendored
through `[patch.crates-io]` in the root `Cargo.toml` so the startup fixes below apply. Every
change is marked `PeekMD patch` in the source. Only the Windows platform layer is touched.

## Startup

1. **No font-collection rescan.** `platform.rs` and `direct_write.rs` call
   `IDWriteFactory::GetSystemFontCollection` with `checkForUpdates = false`. With `true`,
   DirectWrite rescans the font directory, which took about 70 ms on the test machine.
   PeekMD does not need fonts installed while it is running.
2. **WARP first, hardware GPU later** (`directx_devices.rs`, `platform.rs`):
   - `DirectXDevices::new_fast_start()` creates the first device on WARP (the D3D11 software
     rasterizer, ~25–30 ms). It then starts the thread `d3d-hw-init`, which creates the
     hardware device (~70–90 ms on the test machine).
   - The hardware thread starts only after the WARP device exists, because D3D11 device
     creations serialize inside the runtime.
   - The vsync thread checks `take_hardware_devices()`. When the hardware device is ready,
     it calls `swap_gpu_devices()`, which reuses gpui's own device-lost recovery path
     (`WM_GPUI_GPU_DEVICE_LOST`, `handle_gpu_lost`, per-window `DEVICE_LOST` and forced redraw).
   - The swap reuses the device-lost path. With 7 restored tabs it measured 150–340 ms,
     most of it the driver setting up its first swap chain, and the window went
     see-through for a moment. Now:
     - `warm_up_device()` (`directx_renderer.rs`) builds a throwaway swap chain, render
       targets and shaders on the `d3d-hw-init` thread first, so the driver does that
       setup there. The swap then measured 34–70 ms.
     - While `SWAPPING_TO_HARDWARE` is set, the renderer keeps its DirectComposition
       target, which still shows the last WARP frame, and puts the new swap chain in a
       child visual above it (`layer_swap_chain`). Until the new chain's first frame is on
       screen the child is transparent and the old frame shows through. After 8 frames
       the old content is released. Replacing the visual's content instead left the
       window see-through for a frame in about 1 of 18 starts; layered, 0 of 21.
   - `PEEKMD_NO_WARP_START=1` turns this off.
3. **Adapter preference.** Adapters are enumerated with
   `EnumAdapterByGpuPreference(MINIMUM_POWER)`, so laptops use the integrated GPU and do not
   wake the discrete one. `PEEKMD_GPU=high-performance` selects the discrete GPU.
4. **Deferred drag-and-drop registration** (`window.rs`). `RegisterDragDrop`, which
   initialises OLE, runs on the executor after the first frame instead of in `CreateWindowExW`.
5. **Startup traces.** `PEEKMD_TRACE_STARTUP=1` prints phase timings to stderr: device
   creation, adapter name, atlas, pipelines, DirectComposition and window creation.

## Robustness

6. **Stale atlas tiles after a device swap** (`directx_atlas.rs`, `directx_renderer.rs`). A
   sprite batch recorded before the swap can still name a tile from the old atlas. Upstream
   indexed out of bounds and panicked. `get_texture_view` now returns `None` for unknown
   textures and the mono/poly sprite draws skip that batch; the next frame redraws it. A
   30-run stress test of the swap produced 0 panics.

7. **Caption buttons** (`events.rs`). Upstream sent `WM_NCLBUTTONDOWN` over
   minimize/maximize/close to the app's mouse handlers first. Any handler that marked the
   event handled (a focus handler on the title bar did) cancelled the button, so the
   window couldn't be minimized, maximized or closed. These three hit-test codes are now
   handled by the platform only. The press is recorded and the action runs on release
   over the same button. Verified with simulated clicks: minimize, maximize/restore 4 of 4,
   and close.

## PeekMD hooks

8. **List geometry for an overlay scrollbar** (`elements/list.rs`). `measure_unmeasured`
   lays out every item not yet measured in the next layout (once). `estimated_scroll_extent`
   and `scroll_to_estimated_px` give and set the scroll position in pixels, counting
   unmeasured items at the average measured height. `item_height` reads one item's cached
   height.

9. **Drag and test hooks** (`app.rs`, `interactive.rs`, `window.rs`).
   `App::active_drag_value::<T>()` reads what is being dragged (`ExternalPaths` from
   Explorer). `ExternalPaths::new` and `Window::simulate_input` let a UI test replay a file
   drag. The `Exited` drop event refreshes the window.

10. **Message-loop trace** (`platform/windows/{util,events,platform}.rs`). With
    `PEEKMD_TRACE_FRAMES` set, `peek_trace` logs wheel messages, task batches and draw
    times to `<path>.gpui`. Off otherwise.

11. **`TextLayout::try_bounds`** (`elements/text.rs`). The placed bounds of a text layout,
    or `None` when it was only measured; lets the Markdown preview hit-test its text for
    selection without panicking on blocks that are off screen.

12. **Topmost window-control hitbox wins** (`window.rs`). The Windows hit test used to
    return the first registered window-control area anywhere under the pointer, so a
    title bar marked as a drag area swallowed the tabs and buttons on it. Now only the
    topmost hitbox under the pointer counts, so PeekMD marks its whole title bar as the
    drag area and the controls on top keep their clicks.
    The resize edges (`platform/windows/events.rs`) are checked before the window-control
    areas, so the window still resizes from the title bar's top, left and right edges.
    A left press on the drag area (`HTCAPTION`) is still shown to the app, but always goes
    on to `DefWindowProc` afterwards. Before, any handler that marked it handled (the
    workspace's focus handler did) cancelled it, so the window could not be dragged or
    maximized with a double-click on the title bar.
13. **Measure-all in slices** (`elements/list.rs`). `layout_all_items` measures items for
    up to 6 ms per frame and asks for another frame until every item is measured, instead
    of measuring all of them in one frame. Unmeasured items count at the average height
    until then.
14. **Cloaked until the first frame** (`platform/windows/{window,events,util}.rs`). A new
    window is cloaked (`DWMWA_CLOAK`) before it is shown and uncloaked after its first
    `draw_window`. Before, the window was see-through for a moment before its first frame.
    While `PEEKMD_HOLD_REVEAL` (`gpui.rs`) is set the window stays cloaked through later
    frames too; PeekMD sets it at start-up and clears it once the tab in front can be
    drawn whole, so the window appears complete instead of as an empty frame first.
    It is uncloaked only after two frames drawn without the hold, once the GPU has
    finished them (`wait_for_gpu`, a D3D11 event query, at most 150 ms) and after two
    `DwmFlush`. Uncloaking right after the first such frame still showed the earlier
    empty frame in about 3 of 8 starts; measured after this change: 0 of 10.

Test machine: Intel Core Ultra 9 275HX, Intel Graphics (iGPU) plus NVIDIA GeForce RTX 5060
Laptop GPU, Windows 11 build 26300. See `BENCHMARKS.md` at the repository root for timings.

## 15. Test instances don't take the keyboard focus

`platform/windows/window.rs` `activate()` returns early when `PEEKMD_NO_ACTIVATE` is set.
The UI test harness sets it, so a test window started next to the user's apps never steals
the foreground (gpui's activate sends a synthetic Alt key press to get it).
