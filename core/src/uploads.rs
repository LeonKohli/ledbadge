//! Objects on their way into the flash, and the firmware that waits to be
//! installed.
//!
//! A firmware is checked once, when it is complete, and installed later. Until
//! then nothing may write to the staging area, or the badge would install
//! something it has not checked.

use crate::platform::{Link, Platform};
use crate::storage::{Object, Upload};

/// How long the progress stays on the display after the last packet.
const PROGRESS_MILLIS: u32 = 1000;

struct Transfer {
    link: Link,
    upload: Upload,
}

pub struct Uploads {
    transfer: Option<Transfer>,
    written_at: u32,
    /// The length of a checked firmware in the staging area.
    image: Option<u32>,
}

impl Uploads {
    pub const fn new() -> Self {
        Self { transfer: None, written_at: 0, image: None }
    }

    /// Replaces an unfinished upload. Returns `None` if the object does not
    /// fit, or if a firmware is still waiting to be installed.
    pub fn begin(&mut self, platform: &dyn Platform, link: Link, object: Object, len: u32) -> Option<()> {
        if object == Object::Firmware && self.image.is_some() {
            return None;
        }
        self.transfer = Some(Transfer { link, upload: Upload::begin(platform, object, len)? });
        Some(())
    }

    pub fn write(
        &mut self,
        platform: &mut dyn Platform,
        link: Link,
        offset: u32,
        data: &[u8],
        now: u32,
    ) -> Option<()> {
        let transfer = self.transfer.as_mut().filter(|transfer| transfer.link == link)?;
        self.written_at = now;
        transfer.upload.write(platform, offset, data).then_some(())
    }

    /// Checks the object and makes it valid.
    pub fn commit(&mut self, platform: &mut dyn Platform, link: Link, crc: u32) -> Option<Object> {
        let upload = self.transfer.take_if(|transfer| transfer.link == link)?.upload;
        let (object, len) = (upload.object(), upload.total());
        if !upload.commit(platform, crc) {
            return None;
        }
        if object == Object::Firmware {
            self.image = Some(len);
        }
        Some(object)
    }

    /// The phone is gone, and with it the rest of what it was sending.
    pub fn phone_disconnected(&mut self) {
        self.transfer.take_if(|transfer| transfer.link == Link::Bluetooth);
    }

    /// Bytes written and total size of a firmware that is being sent right now.
    pub fn firmware_progress(&self, now: u32) -> Option<(u32, u32)> {
        let upload = &self.transfer.as_ref()?.upload;
        let is_shown =
            upload.object() == Object::Firmware && now.wrapping_sub(self.written_at) < PROGRESS_MILLIS;
        is_shown.then_some((upload.written(), upload.total()))
    }

    /// The length of a firmware that has to be installed at once: the staging
    /// area may be overwritten from here on.
    pub fn take_image(&mut self) -> Option<u32> {
        self.image.take()
    }
}
