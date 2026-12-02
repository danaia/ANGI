//! Cursor-plane updates that avoid the legacy cursor ioctl.
use std::io;

use drm::control::{
    AtomicCommitFlags, Device, atomic::AtomicModeReq, crtc, framebuffer, plane, property,
};

use crate::drmoutput::SharedFd;

pub(super) struct AtomicPlane {
    plane: plane::Handle,
    crtc: crtc::Handle,
    framebuffer: property::Handle,
    controller: property::Handle,
    source: [property::Handle; 4],
    destination: [property::Handle; 4],
}

impl AtomicPlane {
    pub(super) fn new(
        device: &SharedFd,
        plane: plane::Handle,
        crtc: crtc::Handle,
    ) -> io::Result<Self> {
        use drm::Device;
        device.set_client_capability(drm::ClientCapability::Atomic, true)?;
        let values = device.get_properties(plane)?;
        let properties = values.as_hashmap(device)?;
        let get = |name: &str| {
            properties
                .get(name)
                .map(property::Info::handle)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::Unsupported,
                        format!("Missing cursor plane property {name}"),
                    )
                })
        };
        Ok(Self {
            plane,
            crtc,
            framebuffer: get("FB_ID")?,
            controller: get("CRTC_ID")?,
            source: [get("SRC_X")?, get("SRC_Y")?, get("SRC_W")?, get("SRC_H")?],
            destination: [
                get("CRTC_X")?,
                get("CRTC_Y")?,
                get("CRTC_W")?,
                get("CRTC_H")?,
            ],
        })
    }

    pub(super) fn update(
        &self,
        device: &SharedFd,
        framebuffer: Option<framebuffer::Handle>,
        position: (i32, i32),
        size: u32,
    ) -> io::Result<()> {
        let mut request = AtomicModeReq::new();
        request.add_property(
            self.plane,
            self.framebuffer,
            property::Value::Framebuffer(framebuffer),
        );
        request.add_property(
            self.plane,
            self.controller,
            property::Value::CRTC(framebuffer.map(|_| self.crtc)),
        );
        if framebuffer.is_some() {
            let size = u64::from(size);
            for (handle, value) in self.source.into_iter().zip([0, 0, size << 16, size << 16]) {
                request.add_property(self.plane, handle, property::Value::UnsignedRange(value));
            }
            let [x, y, width, height] = self.destination;
            request.add_property(
                self.plane,
                x,
                property::Value::SignedRange(i64::from(position.0)),
            );
            request.add_property(
                self.plane,
                y,
                property::Value::SignedRange(i64::from(position.1)),
            );
            request.add_property(self.plane, width, property::Value::UnsignedRange(size));
            request.add_property(self.plane, height, property::Value::UnsignedRange(size));
        }
        device.atomic_commit(AtomicCommitFlags::empty(), request)
    }

    pub(super) fn move_to(&self, device: &SharedFd, position: (i32, i32)) -> io::Result<()> {
        let mut request = AtomicModeReq::new();
        self.add_position(&mut request, position);
        device.atomic_commit(AtomicCommitFlags::NONBLOCK, request)
    }

    pub(super) fn add_position(&self, request: &mut AtomicModeReq, position: (i32, i32)) {
        let [x, y, ..] = self.destination;
        request.add_property(self.plane, x, property::Value::SignedRange(i64::from(position.0)));
        request.add_property(self.plane, y, property::Value::SignedRange(i64::from(position.1)));
    }
}
