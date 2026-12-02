//! Coordinate primary-framebuffer flips with nonblocking cursor-plane moves.
use std::cell::Cell;
use std::io;
use std::time::{Duration, Instant};

use drm::control::{
    AtomicCommitFlags, Device, PageFlipFlags, PlaneType, atomic::AtomicModeReq, crtc, framebuffer,
    plane, property,
};

use super::SharedFd;

#[derive(Default)]
pub(super) struct CursorFlip {
    primary: Cell<Option<(plane::Handle, property::Handle)>>,
}

impl CursorFlip {
    pub(super) fn post(
        &self,
        device: &SharedFd,
        crtc: crtc::Handle,
        framebuffer: framebuffer::Handle,
    ) -> io::Result<()> {
        let retry_until = Instant::now() + Duration::from_millis(50);
        loop {
            match self.try_post(device, crtc, framebuffer) {
                Err(error)
                    if crate::hwcursor::uses_atomic_updates()
                        && crate::hwcursor::flip_busy(&error)
                        && Instant::now() < retry_until =>
                {
                    // A cursor-only commit can already be pending on this CRTC.
                    std::thread::sleep(Duration::from_millis(1));
                }
                result => return result,
            }
        }
    }

    fn try_post(
        &self,
        device: &SharedFd,
        crtc: crtc::Handle,
        framebuffer: framebuffer::Handle,
    ) -> io::Result<()> {
        if !crate::hwcursor::motion_pending() {
            return device.page_flip(crtc, framebuffer, PageFlipFlags::EVENT, None);
        }
        let mut request = AtomicModeReq::new();
        if !crate::hwcursor::add_pending_motion(&mut request, crtc) {
            return device.page_flip(crtc, framebuffer, PageFlipFlags::EVENT, None);
        }
        let primary = self.primary.get().or_else(|| {
            let primary = find_primary(device, crtc);
            self.primary.set(primary);
            primary
        });
        let Some((plane, property)) = primary else {
            return device.page_flip(crtc, framebuffer, PageFlipFlags::EVENT, None);
        };
        request.add_property(plane, property, property::Value::Framebuffer(Some(framebuffer)));
        device.atomic_commit(AtomicCommitFlags::NONBLOCK | AtomicCommitFlags::PAGE_FLIP_EVENT, request)?;
        crate::hwcursor::motion_presented(crtc);
        Ok(())
    }
}

fn find_primary(device: &SharedFd, crtc: crtc::Handle) -> Option<(plane::Handle, property::Handle)> {
    device.plane_handles().ok()?.into_iter().find_map(|plane| {
        if device.get_plane(plane).ok()?.crtc() != Some(crtc) {
            return None;
        }
        let values = device.get_properties(plane).ok()?;
        let properties = values.as_hashmap(device).ok()?;
        let type_id = properties.get("type")?.handle();
        let primary = values.iter().any(|(id, value)| {
            *id == type_id && *value == PlaneType::Primary as u64
        });
        primary.then_some((plane, properties.get("FB_ID")?.handle()))
    })
}
