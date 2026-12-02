# AGX changes to i-slint-backend-linuxkms 1.19.0

Vendored from crates.io and patched through `[patch.crates-io]` in `crates/agx-gui/Cargo.toml`.

- `hwcursor.rs`: shows the pointer on the DRM hardware cursor plane and exposes its state to
  ANGI's input hook. `hwcursor/atomic_plane.rs` submits nonblocking position updates on
  BCM2712, avoiding the vc4 legacy cursor path. The in-frame cursor is used if the hardware
  plane is unavailable, a cursor update fails, rotation is enabled, or `AGX_SOFTWARE_CURSOR` is set.
- `drmoutput.rs`: calls `hwcursor::install` once the CRTC is chosen.
  `drmoutput/cursor_flip.rs` combines queued cursor motion with the primary-framebuffer flip.
- `fullscreenwindowadapter.rs`: `set_mouse_cursor` hands the shape to the hardware plane first.
- `cursors/*.svg`: copies of `ui/cursors/*.svg` for the move and resize shapes.

Everything else is unchanged; drop the patch when upstream gains cursor-plane support.
