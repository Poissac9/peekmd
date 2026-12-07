# Vendored gpui 0.2.2 (crates.io) — PeekMD patches

Upstream: https://crates.io/crates/gpui/0.2.2 (Zed Industries, Apache-2.0).
Vendored with `[patch.crates-io]` so these startup fixes apply. Every change is marked
`PeekMD patch` in the source.

1. `src/platform/windows/directx_devices.rs` — create the D3D11 device **once**. Upstream probed
   each adapter with a throwaway `D3D11CreateDevice` and then created the real device, paying the
   GPU driver's device-creation cost twice (~40–50 ms on an NVIDIA desktop GPU).
2. `src/platform/windows/platform.rs` — warm DirectWrite's shared system font collection on a
   helper thread while the GPU device is created on the main thread (~40 ms overlapped).
3. `src/platform/windows/platform.rs` — `PEEKMD_TRACE_STARTUP=1` prints init phase timings.

Measured on a Ryzen 7 9800X3D / NVIDIA desktop: `Application::new()` 170 ms → ~90 ms.
