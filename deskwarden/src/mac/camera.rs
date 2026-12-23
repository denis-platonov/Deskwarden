//! Reading a one-time code's QR code with a camera.
//!
//! `scripts/mac/read_camera.swift` runs it, on threads of macOS' own, and on
//! Linux [`crate::v4l2`]. **The
//! camera is on for as long as a [`Camera`] lives**, so closing the form,
//! locking and hiding the window all turn it off by letting go of it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::words::t;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use zeroize::Zeroizing;

/// How long a running camera may send nothing.
const SILENT_AFTER: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotAllowed,
    NoCamera,
    /// Unplugged, or taken by another app.
    Lost,
    Silent,
    /// Nobody was looking: the window was out of sight.
    Unwatched,
    Failed,
}

impl Refusal {
    pub fn sentence(self) -> &'static str {
        match self {
            Self::NotAllowed => {
                t("mac.camera_allow")
            }
            Self::NoCamera => t("mac.camera_none"),
            Self::Lost => t("mac.camera_lost"),
            Self::Silent => t("mac.camera_silent"),
            Self::Unwatched => t("mac.camera_unwatched"),
            Self::Failed => t("mac.camera_failed"),
        }
    }
}

/// Three bytes a pixel. A picture of a secret, so wiped when it goes.
pub struct CameraPicture {
    pub size: [usize; 2],
    pub pixels: Zeroizing<Vec<u8>>,
    /// How many cameras there are to choose from.
    pub cameras: usize,
}

/// What there is since the last time.
pub enum CameraNews {
    /// macOS is still asking, or starting it.
    Starting,
    Nothing,
    Picture(CameraPicture),
    Code(Zeroizing<String>),
}

/// A camera that is on, until it is let go of.
pub trait CameraFeed {
    fn take(&mut self) -> Result<CameraNews, Refusal>;
}

/// Turns on the usual camera, or that many after it, and never waits.
pub type Open = Arc<dyn Fn(usize) -> Box<dyn CameraFeed> + Send + Sync>;

pub struct Camera {
    feed: Box<dyn CameraFeed>,
    which: usize,
    /// Since when it has been running and silent.
    quiet: Option<Instant>,
    picture: Option<(TextureHandle, [usize; 2])>,
    /// There is another to turn to.
    pub several: bool,
}

impl Camera {
    pub fn on(open: &Open, which: usize) -> Self {
        Self { feed: open(which), which, quiet: None, picture: None, several: false }
    }

    /// The one to turn on for "a different camera".
    pub fn next(&self) -> usize {
        self.which + 1
    }

    pub fn picture(&self) -> Option<(TextureId, [usize; 2])> {
        self.picture.as_ref().map(|(texture, size)| (texture.id(), *size))
    }

    /// Once a frame: a code, once there is one.
    pub fn look(&mut self, ctx: &Context, now: Instant) -> Result<Option<Zeroizing<String>>, Refusal> {
        match self.feed.take()? {
            CameraNews::Starting => {}
            CameraNews::Nothing => {
                if now.duration_since(*self.quiet.get_or_insert(now)) >= SILENT_AFTER {
                    return Err(Refusal::Silent);
                }
            }
            CameraNews::Picture(picture) => {
                self.quiet = Some(now);
                self.several = picture.cameras > 1;
                let image = ColorImage::from_rgb(picture.size, &picture.pixels);
                let options = TextureOptions::LINEAR;
                match &mut self.picture {
                    Some((texture, size)) => {
                        texture.set(image, options);
                        *size = picture.size;
                    }
                    None => self.picture = Some((ctx.load_texture("camera", image, options), picture.size)),
                }
            }
            CameraNews::Code(code) => return Ok(Some(code)),
        }
        Ok(None)
    }
}

#[cfg(target_os = "macos")]
pub mod mac {
    use super::{CameraNews, CameraPicture, CameraFeed, Refusal};
    use std::ffi::c_void;
    use zeroize::Zeroizing;

    /// The largest picture `read_camera.swift` hands over is 640 by 640.
    const ROOM: usize = 640 * 640 * 3;

    // In the same library as Touch ID's half.
    #[link(name = "deskwarden_touch_id", kind = "static")]
    extern "C" {
        fn deskwarden_camera_open(which: i32) -> *mut c_void;
        fn deskwarden_camera_take(camera: *mut c_void, out: *mut u8, room: isize, size: *mut i32) -> i32;
        fn deskwarden_camera_close(camera: *mut c_void);
    }

    struct OpenCamera {
        camera: *mut c_void,
        room: Zeroizing<Vec<u8>>,
    }

    impl Drop for OpenCamera {
        fn drop(&mut self) {
            // SAFETY: opened below, and closed only here.
            unsafe { deskwarden_camera_close(self.camera) }
        }
    }

    impl CameraFeed for OpenCamera {
        fn take(&mut self) -> Result<CameraNews, Refusal> {
            let mut size = [0i32; 4];
            // SAFETY: the camera is open for as long as `self` is, and both
            // buffers are as long as the other side takes them to be.
            let state = unsafe { deskwarden_camera_take(self.camera, self.room.as_mut_ptr(), ROOM as isize, size.as_mut_ptr()) };
            let [wide, high, letters, cameras] = size.map(|n| usize::try_from(n).unwrap_or(0));
            let held = |length: usize| self.room.get(..length).map(|part| Zeroizing::new(part.to_vec()));
            match state {
                0 => Ok(CameraNews::Starting),
                1 if letters > 0 => {
                    let code = held(letters).ok_or(Refusal::Failed)?;
                    let text = std::str::from_utf8(&code).map_err(|_| Refusal::Failed)?;
                    Ok(CameraNews::Code(Zeroizing::new(text.to_string())))
                }
                1 if wide * high > 0 => {
                    let pixels = held(wide * high * 3).ok_or(Refusal::Failed)?;
                    Ok(CameraNews::Picture(CameraPicture { size: [wide, high], pixels, cameras }))
                }
                1 => Ok(CameraNews::Nothing),
                -2 => Err(Refusal::NotAllowed),
                -3 => Err(Refusal::NoCamera),
                -4 => Err(Refusal::Lost),
                -5 => Err(Refusal::Unwatched),
                _ => Err(Refusal::Failed),
            }
        }
    }

    pub fn open(which: usize) -> Box<dyn CameraFeed> {
        // SAFETY: what comes back is used until `OpenCamera` is dropped.
        let camera = unsafe { deskwarden_camera_open(which as i32) };
        Box::new(OpenCamera { camera, room: Zeroizing::new(vec![0; ROOM]) })
    }
}

#[cfg(target_os = "linux")]
pub use crate::v4l2 as mac;

/// Anywhere else this crate is only built to be tested.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub mod mac {
    use super::{CameraNews, CameraFeed, Refusal};

    struct NoCamera;

    impl CameraFeed for NoCamera {
        fn take(&mut self) -> Result<CameraNews, Refusal> {
            Err(Refusal::NoCamera)
        }
    }

    pub fn open(_: usize) -> Box<dyn CameraFeed> {
        Box::new(NoCamera)
    }
}

#[cfg(test)]
mod tests {
    use crate::words::t;
    use deskwarden_core::i18n::{available, with_language};

    /// Under the hardened runtime macOS otherwise refuses it without a word.
    #[test]
    fn the_app_is_signed_as_one_that_uses_the_camera() {
        let may = include_str!("../../../scripts/mac/deskwarden.entitlements");
        assert!(may.contains("<key>com.apple.security.device.camera</key><true/>"));
        let bundle = include_str!("../../../scripts/mac/bundle.sh");
        assert!(bundle.contains("--options runtime --entitlements \"$root/scripts/mac/deskwarden.entitlements\""));
    }

    /// `bundle.sh` takes these words out of the language files, for macOS to
    /// show when it asks whether the app may use the camera. They go into a
    /// quoted line there.
    #[test]
    fn macos_can_say_in_every_language_what_the_camera_is_for() {
        let bundle = include_str!("../../../scripts/mac/bundle.sh");
        assert!(bundle.contains("mac\\.camera_why = "), "the bundle no longer reads them");
        for language in available() {
            let words = with_language(language.tag, || t("mac.camera_why"));
            assert!(!words.is_empty() && !words.contains(['"', '\\', '<', '&', '{']), "{}: {words}", language.tag);
        }
    }
}
