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
   - The swap costs one stall of 28–70 ms, usually before the user has done anything.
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

Test machine: Intel Core Ultra 9 275HX, Intel Graphics (iGPU) plus NVIDIA GeForce RTX 5060
Laptop GPU, Windows 11 build 26300. See `BENCHMARKS.md` at the repository root for timings.
