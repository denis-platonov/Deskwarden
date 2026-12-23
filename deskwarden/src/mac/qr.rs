//! Reading a one-time code's QR code off the screens, out of a picture, or
//! with a camera ([`crate::camera`]).
//!
//! `scripts/mac/read_qr.swift` takes the pictures and reads them, on this Mac
//! and in memory. What a code says is a stranger's word until
//! `totp_form::read_field` has read it: nothing here opens it or follows it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::words::t;
use deskwarden_ui::totp_form::{read_field, refusal_sentence, Reading, TotpForm, DEFAULT_DIGITS, DEFAULT_PERIOD};
use eframe::egui::Context;
use zeroize::Zeroizing;

use crate::camera::{self, Camera, CameraFeed, Open};
use crate::dialogs::{Dialogs, Pick};

/// The ways to look that this system has.
pub fn ways() -> &'static [Look] {
    const ALL: &[Look] = &[Look::Screens, Look::Picture, Look::Camera];
    if has_camera() {
        ALL
    } else {
        &ALL[..2]
    }
}

/// A Flatpak is shown no cameras.
#[cfg(target_os = "linux")]
fn has_camera() -> bool {
    !crate::linux::in_flatpak()
}

#[cfg(not(target_os = "linux"))]
fn has_camera() -> bool {
    true
}

/// How often the camera is asked for a new picture.
const EACH_PICTURE: Duration = Duration::from_millis(33);

/// Where to look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Screens,
    Picture,
    Camera,
    /// The one after the camera that is on.
    NextCamera,
}

/// Why there is nothing to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// macOS lets this app see no other app's windows.
    NotAllowed,
    /// This macOS cannot take the picture.
    TooOld,
    NotAPicture,
    Failed,
}

/// Every different code there was, or why none could be looked for.
pub type Codes = Result<Vec<Zeroizing<String>>, Miss>;

/// Who looks: macOS, or a test.
#[derive(Clone)]
pub struct Reader {
    screens: Arc<dyn Fn() -> Codes + Send + Sync>,
    picture: Arc<dyn Fn(&Path) -> Codes + Send + Sync>,
    camera: Open,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Reader {
    /// `wake` is called after every answer, so the window looks for it.
    pub fn system(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self { screens: Arc::new(mac::screens), picture: Arc::new(mac::picture), camera: Arc::new(camera::mac::open), wake: Arc::new(wake) }
    }

    pub fn answered_by(
        screens: impl Fn() -> Codes + Send + Sync + 'static,
        picture: impl Fn(&Path) -> Codes + Send + Sync + 'static,
    ) -> Self {
        Self { screens: Arc::new(screens), picture: Arc::new(picture), camera: Arc::new(camera::mac::open), wake: Arc::new(|| ()) }
    }

    pub fn with_camera(mut self, open: impl Fn(usize) -> Box<dyn CameraFeed> + Send + Sync + 'static) -> Self {
        self.camera = Arc::new(open);
        self
    }

    /// Off the window's thread, where taking a picture and asking for a file
    /// can both wait. No answer at all means no file was chosen.
    fn look(&self, look: Look, dialogs: &Dialogs) -> Receiver<Codes> {
        let (tell, told) = channel();
        let (reader, dialogs) = (self.clone(), dialogs.clone());
        std::thread::spawn(move || {
            reader.read(look, &dialogs, &tell);
            drop(tell);
            (reader.wake)();
        });
        told
    }

    fn read(&self, look: Look, dialogs: &Dialogs, tell: &Sender<Codes>) {
        let codes = match look {
            Look::Screens => (self.screens)(),
            Look::Picture => {
                let (answer, answered) = channel::<Option<PathBuf>>();
                dialogs.ask(Pick::Open, answer);
                let Ok(Some(path)) = answered.recv() else { return };
                (self.picture)(&path)
            }
            // On until it is let go of, so [`Scan`] has it.
            Look::Camera | Look::NextCamera => return,
        };
        // Nobody listens once the form has closed, and what was read is wiped.
        let _ = tell.send(codes);
    }
}

/// The looking that one form has asked for.
#[derive(Default)]
pub struct Scan {
    asked: Option<(Look, Receiver<Codes>)>,
    /// On, for as long as it is here.
    pub camera: Option<Camera>,
    /// What became of the last one, when it was no use.
    pub trouble: Option<String>,
}

impl Scan {
    pub fn busy(&self) -> bool {
        self.asked.is_some()
    }

    pub fn start(&mut self, look: Look, reader: &Reader, dialogs: &Dialogs) {
        if !self.busy() {
            self.trouble = None;
            // Off before the next goes on.
            let which = match (look, self.camera.take()) {
                (Look::NextCamera, Some(camera)) => camera.next(),
                _ => 0,
            };
            match look {
                Look::Camera | Look::NextCamera => self.camera = Some(Camera::on(&reader.camera, which)),
                Look::Screens | Look::Picture => self.asked = Some((look, reader.look(look, dialogs))),
            }
        }
    }

    /// Turns the camera off.
    pub fn stop(&mut self) {
        self.camera = None;
    }

    /// A code that is of no use is said to be, and the camera goes on looking.
    fn watch(&mut self, ctx: &Context, form: &mut TotpForm) {
        let Some(camera) = &mut self.camera else { return };
        ctx.request_repaint_after(EACH_PICTURE);
        match camera.look(ctx, Instant::now()) {
            Ok(None) => {}
            Ok(Some(code)) => match choose(Ok(vec![code]), Look::Camera) {
                Ok(code) => {
                    self.stop();
                    self.trouble = None;
                    form.take_decoded(code);
                }
                Err(why) => self.trouble = Some(why),
            },
            Err(why) => {
                self.stop();
                self.trouble = Some(why.sentence().to_string());
            }
        }
    }

    /// Puts what was found into `form`. Once a frame.
    pub fn collect(&mut self, ctx: &Context, form: &mut TotpForm) {
        use std::sync::mpsc::TryRecvError;
        self.watch(ctx, form);
        let Some((look, told)) = &self.asked else { return };
        let look = *look;
        let codes = match told.try_recv() {
            Ok(codes) => codes,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.asked = None;
                return;
            }
        };
        self.asked = None;
        match choose(codes, look) {
            Ok(code) => form.take_decoded(code),
            Err(why) => self.trouble = Some(why),
        }
    }
}

/// The one code that sets up one-time codes, or a sentence about why not.
/// Another code beside it, a poster's or a shop's, is in nobody's way.
fn choose(codes: Codes, look: Look) -> Result<Zeroizing<String>, String> {
    let codes = codes.map_err(|miss| sentence(miss).to_string())?;
    let mut good: Vec<Zeroizing<String>> = Vec::new();
    let mut refusal = None;
    for code in codes {
        match read_field(&code, DEFAULT_DIGITS, DEFAULT_PERIOD) {
            // A bare word could pass for a key typed by hand: a scanned one is a link.
            Reading::Ok(_) if code.trim().to_ascii_lowercase().starts_with("otpauth:") => {
                if !good.contains(&code) {
                    good.push(code);
                }
            }
            Reading::Refused(why) => refusal = Some(refusal_sentence(&why)),
            _ => refusal = refusal.or(Some(t("mac.scan_other_code").to_string())),
        }
    }
    match (good.len(), refusal) {
        (1, _) => Ok(good.remove(0)),
        (0, Some(refusal)) => Err(refusal),
        (0, None) => Err(match look {
            Look::Screens => t("mac.scan_none_screen"),
            Look::Picture => t("mac.scan_none_picture"),
            Look::Camera | Look::NextCamera => t("mac.scan_none_camera"),
        }
        .to_string()),
        _ => Err(t("mac.scan_several").to_string()),
    }
}

fn sentence(miss: Miss) -> &'static str {
    match miss {
        Miss::NotAllowed => {
            t("mac.scan_allow")
        }
        Miss::TooOld => t("mac.scan_too_old"),
        Miss::NotAPicture => t("mac.scan_not_picture"),
        Miss::Failed => t("mac.scan_failed"),
    }
}

/// What the Swift half wrote: each code's length in four bytes, then the code.
/// One that is not text is left out.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn unpack(mut bytes: &[u8]) -> Vec<Zeroizing<String>> {
    let mut codes = Vec::new();
    while let Some((length, rest)) = bytes.split_first_chunk::<4>() {
        let Some((code, rest)) = rest.split_at_checked(u32::from_le_bytes(*length) as usize) else { break };
        codes.extend(std::str::from_utf8(code).ok().map(|code| Zeroizing::new(code.to_string())));
        bytes = rest;
    }
    codes
}

#[cfg(target_os = "macos")]
pub mod mac {
    use super::{unpack, Codes, Miss};
    use std::ffi::{c_char, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use zeroize::Zeroizing;

    /// Twenty of the largest there can be.
    const ROOM: usize = 64 * 1024;

    // In the same library as Touch ID's half.
    #[link(name = "deskwarden_touch_id", kind = "static")]
    extern "C" {
        fn deskwarden_qr_screens(out: *mut u8, room: isize) -> isize;
        fn deskwarden_qr_file(path: *const c_char, out: *mut u8, room: isize) -> isize;
    }

    fn codes(read: impl FnOnce(*mut u8, isize) -> isize) -> Codes {
        let mut out = Zeroizing::new(vec![0u8; ROOM]);
        let wrote = read(out.as_mut_ptr(), ROOM as isize);
        match usize::try_from(wrote) {
            Ok(length) => Ok(unpack(out.get(..length).ok_or(Miss::Failed)?)),
            Err(_) => Err(match wrote {
                -2 => Miss::NotAllowed,
                -3 => Miss::TooOld,
                -4 => Miss::NotAPicture,
                _ => Miss::Failed,
            }),
        }
    }

    pub fn screens() -> Codes {
        // SAFETY: the buffer outlives the call and is as long as it is told.
        codes(|out, room| unsafe { deskwarden_qr_screens(out, room) })
    }

    pub fn picture(path: &Path) -> Codes {
        let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| Miss::NotAPicture)?;
        // SAFETY: as above, and the path ends in a zero and outlives the call.
        codes(|out, room| unsafe { deskwarden_qr_file(path.as_ptr(), out, room) })
    }
}

#[cfg(target_os = "linux")]
pub use crate::linux as mac;

/// Anywhere else this crate is only built to be tested.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub mod mac {
    use super::{Codes, Miss};

    pub fn screens() -> Codes {
        Err(Miss::Failed)
    }

    pub fn picture(_: &std::path::Path) -> Codes {
        Err(Miss::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "otpauth://totp/Shop:ann?secret=JBSWY3DPEHPK3PXP&issuer=Shop";
    const TWO: &str = "otpauth://totp/Bank:ann?secret=GEZDGNBVGY3TQOJQ&issuer=Bank";

    fn chosen(codes: &[&str]) -> Result<String, String> {
        let codes = codes.iter().map(|code| Zeroizing::new(code.to_string())).collect();
        choose(Ok(codes), Look::Screens).map(|code| code.to_string())
    }

    #[test]
    fn one_code_for_one_time_codes_is_taken_whatever_else_is_in_sight() {
        assert_eq!(chosen(&[ONE]), Ok(ONE.into()));
        assert_eq!(chosen(&["https://example.com/menu", ONE, "hello"]), Ok(ONE.into()));
        assert_eq!(chosen(&[ONE, ONE]), Ok(ONE.into()));
    }

    #[test]
    fn it_never_chooses_between_two_and_says_why_it_took_none() {
        assert!(chosen(&[ONE, TWO]).unwrap_err().contains("more than one"));
        assert!(chosen(&[]).unwrap_err().contains("No QR code"));
        // Letters that would pass for a key typed by hand.
        assert!(chosen(&["JBSWY3DPEHPK3PXP"]).unwrap_err().contains("not for one-time codes"));
        for other in ["https://example.com", "otpauth://hotp/a?secret=JBSWY3DPEHPK3PXP&counter=1", "otpauth-migration://offline?data=x"] {
            let why = chosen(&[other]).unwrap_err();
            assert!(!why.is_empty() && !why.contains(other), "{why}");
        }
        assert!(choose(Err(Miss::NotAllowed), Look::Screens).unwrap_err().contains("System Settings"));
    }

    #[test]
    fn what_the_swift_half_wrote_is_read_back_and_a_cut_off_end_is_left_out() {
        let mut bytes = Vec::new();
        for code in ["one", "", "zwölf"] {
            bytes.extend((code.len() as u32).to_le_bytes());
            bytes.extend(code.as_bytes());
        }
        let read = |bytes: &[u8]| unpack(bytes).iter().map(|code| code.to_string()).collect::<Vec<_>>();
        assert_eq!(read(&bytes), ["one", "", "zwölf"]);
        assert_eq!(read(&bytes[..bytes.len() - 1]), ["one", ""]);
        assert!(read(&[255, 255, 255, 255, 1]).is_empty());
    }
}
