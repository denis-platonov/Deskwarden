//! A webcam on Linux, for reading a one-time code's QR code.
//!
//! The kernel hands a camera over as `/dev/video0` and so on, to the user who
//! sits at the computer. A thread of its own takes the pictures and reads
//! them, and **the camera is on for as long as that thread's file is open**.
//! It ends when the feed is let go of, which waits for it.

use std::fs::File;
use std::io::{Error, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use zeroize::{Zeroize, Zeroizing};

use crate::camera::{CameraFeed, CameraNews, CameraPicture, Refusal};
use crate::linux::codes_in;

/// What is asked for. A camera answers with the nearest it has.
const SIZE: [u32; 2] = [640, 480];
/// The most a camera is taken at its word for.
const LARGEST: usize = 4096;
const BUFFERS: u32 = 3;

const CAPTURE: u32 = 1;
const MAPPED: u32 = 1;
const CAN_CAPTURE: u32 = 0x1;
const CAN_STREAM: u32 = 0x0400_0000;
const SAYS_EACH: u32 = 0x8000_0000;
/// This picture came through broken.
const BROKEN: u32 = 0x40;

const YUYV: u32 = u32::from_le_bytes(*b"YUYV");
const MJPG: u32 = u32::from_le_bytes(*b"MJPG");

/// `struct v4l2_capability`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VideoAble {
    names: [[u8; 16]; 5],
    version: u32,
    device: u32,
    this_file: u32,
    reserved: [u32; 3],
}

/// `struct v4l2_format`, for pictures. The kernel lines the rest of it up on
/// eight bytes.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct VideoShape {
    kind: u32,
    _gap: u32,
    width: u32,
    height: u32,
    letters: u32,
    field: u32,
    line: u32,
    size: u32,
    rest: [u32; 44],
}

/// `struct v4l2_requestbuffers`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct VideoWanted {
    count: u32,
    kind: u32,
    memory: u32,
    able: u32,
    rest: u32,
}

/// `struct v4l2_buffer`.
#[repr(C, align(8))]
#[derive(Clone, Copy, Default)]
struct VideoBuffer {
    index: u32,
    kind: u32,
    used: u32,
    flags: u32,
    field: u32,
    _gap: u32,
    taken_at: [u64; 2],
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    offset: u64,
    length: u32,
    rest: [u32; 3],
}

const fn call(reads: bool, number: u32, size: usize) -> u32 {
    let ways = if reads { 3 } else { 1 };
    ways << 30 | (size as u32) << 16 | (b'V' as u32) << 8 | number
}

const ABLE: u32 = 2 << 30 | (std::mem::size_of::<VideoAble>() as u32) << 16 | (b'V' as u32) << 8;
const SHAPE: u32 = call(true, 5, std::mem::size_of::<VideoShape>());
const GIVE_BUFFERS: u32 = call(true, 8, std::mem::size_of::<VideoWanted>());
const WHERE: u32 = call(true, 9, std::mem::size_of::<VideoBuffer>());
const PUT: u32 = call(true, 15, std::mem::size_of::<VideoBuffer>());
const TAKE: u32 = call(true, 17, std::mem::size_of::<VideoBuffer>());
const START: u32 = call(false, 18, 4);
const STOP: u32 = call(false, 19, 4);

/// Asks the camera's driver one thing, about a structure of its own.
fn ask<T: Copy>(file: &File, what: u32, about: &mut T) -> std::io::Result<()> {
    loop {
        // SAFETY: `what` holds the size of `T`, which is all the kernel reads
        // and writes, and `about` is there for as long as the call.
        if unsafe { libc::ioctl(file.as_raw_fd(), what as _, std::ptr::from_mut(about)) } != -1 {
            return Ok(());
        }
        let e = Error::last_os_error();
        if e.kind() != ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

/// One of the driver's buffers, seen from here.
struct VideoRoom {
    at: *mut libc::c_void,
    length: usize,
}

impl VideoRoom {
    fn new(file: &File, buffer: &VideoBuffer) -> std::io::Result<Self> {
        let length = buffer.length as usize;
        // SAFETY: a new mapping, of what the driver said is there. Unmapped
        // once, by `drop`.
        let at = unsafe {
            libc::mmap(std::ptr::null_mut(), length, libc::PROT_READ, libc::MAP_SHARED, file.as_raw_fd(), buffer.offset as libc::off_t)
        };
        if at == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        Ok(Self { at, length })
    }

    /// A copy: the driver may write there again.
    fn picture(&self, used: usize) -> Zeroizing<Vec<u8>> {
        // SAFETY: mapped for that long, and the driver does not write to a
        // buffer it has handed over.
        Zeroizing::new(unsafe { std::slice::from_raw_parts(self.at.cast::<u8>(), used.min(self.length)) }.to_vec())
    }
}

impl Drop for VideoRoom {
    fn drop(&mut self) {
        // SAFETY: mapped by `new`, for this long.
        unsafe { libc::munmap(self.at, self.length) };
    }
}

fn open_file(path: &PathBuf) -> std::io::Result<File> {
    std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(path)
}

/// Every camera of this computer. One camera may have several files, most of
/// which give no pictures.
fn cameras() -> Vec<PathBuf> {
    let gives_pictures = |path: &PathBuf| {
        let mut able = VideoAble::default();
        let Ok(()) = open_file(path).and_then(|file| ask(&file, ABLE, &mut able)) else { return false };
        let can = if able.device & SAYS_EACH != 0 { able.this_file } else { able.device };
        can & CAN_CAPTURE != 0 && can & CAN_STREAM != 0
    };
    (0..64).map(|n| PathBuf::from(format!("/dev/video{n}"))).filter(|path| path.exists()).filter(gives_pictures).collect()
}

struct WebcamOn {
    file: File,
    rooms: Vec<VideoRoom>,
    shape: VideoShape,
}

impl WebcamOn {
    fn start(path: &PathBuf) -> std::io::Result<Self> {
        let file = open_file(path)?;
        let shape = [YUYV, MJPG].into_iter().find_map(|letters| {
            let mut shape = VideoShape { kind: CAPTURE, _gap: 0, width: SIZE[0], height: SIZE[1], letters, field: 0, line: 0, size: 0, rest: [0; 44] };
            match ask(&file, SHAPE, &mut shape) {
                Ok(()) if shape.letters == letters => Some(Ok(shape)),
                // It has other formats, of which the next may be one.
                Ok(()) => None,
                Err(e) if e.raw_os_error() == Some(libc::EINVAL) => None,
                Err(e) => Some(Err(e)),
            }
        });
        let shape = shape.unwrap_or_else(|| Err(ErrorKind::Unsupported.into()))?;
        if [shape.width, shape.height].iter().any(|side| !(1..=LARGEST).contains(&(*side as usize))) {
            return Err(ErrorKind::Unsupported.into());
        }
        let mut wanted = VideoWanted { count: BUFFERS, kind: CAPTURE, memory: MAPPED, ..VideoWanted::default() };
        ask(&file, GIVE_BUFFERS, &mut wanted)?;
        let mut running = Self { file, rooms: Vec::new(), shape };
        for index in 0..wanted.count {
            let mut buffer = VideoBuffer { index, kind: CAPTURE, memory: MAPPED, ..VideoBuffer::default() };
            ask(&running.file, WHERE, &mut buffer)?;
            running.rooms.push(VideoRoom::new(&running.file, &buffer)?);
            ask(&running.file, PUT, &mut buffer)?;
        }
        ask(&running.file, START, &mut { CAPTURE })?;
        Ok(running)
    }

    /// The next picture, or none for a moment.
    fn next(&self) -> std::io::Result<Option<CameraPicture>> {
        let mut waits = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one file, which is open for as long as `self` is.
        let ready = unsafe { libc::poll(&mut waits, 1, 100) };
        if ready <= 0 {
            return Ok(None);
        }
        let mut buffer = VideoBuffer { kind: CAPTURE, memory: MAPPED, ..VideoBuffer::default() };
        match ask(&self.file, TAKE, &mut buffer) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock && waits.revents & (libc::POLLERR | libc::POLLHUP) == 0 => return Ok(None),
            Err(e) => return Err(e),
        }
        let whole = buffer.flags & BROKEN == 0;
        let bytes = self.rooms.get(buffer.index as usize).filter(|_| whole).map(|room| room.picture(buffer.used as usize));
        ask(&self.file, PUT, &mut buffer)?;
        Ok(bytes.and_then(|bytes| {
            let size = [self.shape.width as usize, self.shape.height as usize];
            if self.shape.letters == MJPG {
                return from_jpeg(&bytes);
            }
            Some(CameraPicture { size, pixels: from_yuyv(&bytes, size, self.shape.line as usize)?, cameras: 0 })
        }))
    }
}

impl Drop for WebcamOn {
    fn drop(&mut self) {
        let _ = ask(&self.file, STOP, &mut { CAPTURE });
    }
}

/// Two pixels in four bytes, each with a brightness of its own and one colour
/// between them.
fn from_yuyv(bytes: &[u8], [wide, high]: [usize; 2], line: usize) -> Option<Zeroizing<Vec<u8>>> {
    let line = line.max(wide * 2);
    let mut pixels = Zeroizing::new(Vec::with_capacity(wide * high * 3));
    for row in 0..high {
        let row = bytes.get(row * line..row * line + wide * 2)?;
        for (x, y) in row.iter().step_by(2).enumerate() {
            let pair = &row[x / 2 * 4..];
            let colour = |at: usize| pair.get(at).map_or(0.0, |byte| f32::from(*byte) - 128.0);
            let (light, u, v) = ((f32::from(*y) - 16.0) * 1.164, colour(1), colour(3));
            pixels.extend([light + 1.596 * v, light - 0.392 * u - 0.813 * v, light + 2.017 * u].map(|part| part as u8));
        }
    }
    Some(pixels)
}

/// Webcams leave out what a file would have in front of the picture, and the
/// decoder knows the usual values. A broken one is skipped.
fn from_jpeg(bytes: &[u8]) -> Option<CameraPicture> {
    let picture = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).ok()?.into_rgb8();
    let size = [picture.width() as usize, picture.height() as usize];
    Some(CameraPicture { size, pixels: Zeroizing::new(picture.into_raw()), cameras: 0 })
}

/// What the thread has seen since the last time it was asked.
#[derive(Default)]
struct WebcamSeen {
    started: bool,
    picture: Option<CameraPicture>,
    code: Option<Zeroizing<String>>,
    refused: Option<Refusal>,
}

struct VideoFeed {
    seen: Arc<Mutex<WebcamSeen>>,
    over: Arc<AtomicBool>,
    works: Option<JoinHandle<()>>,
}

fn held(seen: &Mutex<WebcamSeen>) -> MutexGuard<'_, WebcamSeen> {
    seen.lock().unwrap_or_else(|broken| broken.into_inner())
}

fn refusal(e: &Error) -> Refusal {
    match e.raw_os_error() {
        Some(libc::ENODEV | libc::ENXIO | libc::EIO | libc::EBUSY) => Refusal::Lost,
        _ => Refusal::Failed,
    }
}

fn watch(which: usize, seen: &Mutex<WebcamSeen>, over: &AtomicBool) -> Result<(), Refusal> {
    let all = cameras();
    let path = all.get(which % all.len().max(1)).ok_or(Refusal::NoCamera)?;
    let went = WebcamOn::start(path).and_then(|running| {
        while !over.load(Ordering::SeqCst) {
            let Some(mut picture) = running.next()? else { continue };
            picture.cameras = all.len();
            let mut light = Zeroizing::new(vec![0u8; picture.size[0] * picture.size[1]]);
            for (light, pixel) in light.iter_mut().zip(picture.pixels.as_chunks::<3>().0) {
                // Green weighs most of all in how bright a colour looks.
                *light = pixel[1];
            }
            let code = codes_in(&light, picture.size).into_iter().next();
            light.zeroize();
            let mut seen = held(seen);
            seen.started = true;
            seen.picture = Some(picture);
            seen.code = code.or(seen.code.take());
        }
        Ok(())
    });
    went.map_err(|e| {
        log::warn!("the camera stopped: {e}");
        refusal(&e)
    })
}

impl CameraFeed for VideoFeed {
    fn take(&mut self) -> Result<CameraNews, Refusal> {
        let mut seen = held(&self.seen);
        if let Some(why) = seen.refused {
            return Err(why);
        }
        Ok(match (seen.code.take(), seen.picture.take()) {
            (Some(code), _) => CameraNews::Code(code),
            (None, Some(picture)) => CameraNews::Picture(picture),
            (None, None) if seen.started => CameraNews::Nothing,
            (None, None) => CameraNews::Starting,
        })
    }
}

impl Drop for VideoFeed {
    /// The camera is off once this returns, so that another look can have it.
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        if let Some(works) = self.works.take() {
            let _ = works.join();
        }
    }
}

pub fn open(which: usize) -> Box<dyn CameraFeed> {
    let (seen, over) = (Arc::<Mutex<WebcamSeen>>::default(), Arc::<AtomicBool>::default());
    let theirs = (seen.clone(), over.clone());
    let works = std::thread::spawn(move || {
        if let Err(why) = watch(which, &theirs.0, &theirs.1) {
            held(&theirs.0).refused = Some(why);
        }
    });
    Box::new(VideoFeed { seen, over, works: Some(works) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kernel's own numbers for these calls, which hold the sizes.
    #[test]
    fn the_calls_are_the_kernels() {
        assert_eq!([ABLE, SHAPE, GIVE_BUFFERS, WHERE], [0x8068_5600, 0xc0d0_5605, 0xc014_5608, 0xc058_5609]);
        // The two that only hand something over say so.
        assert_eq!([PUT, TAKE, START, STOP], [0xc058_560f, 0xc058_5611, 0x4004_5612, 0x4004_5613]);
    }

    #[test]
    fn a_webcams_colours_are_the_ones_it_saw() {
        // White, black, and two reds, in a line with four bytes to spare.
        let bytes = [235, 128, 16, 128, 81, 90, 81, 240, 9, 9, 9, 9];
        let pixels = from_yuyv(&bytes, [4, 1], 12).unwrap();
        let near = |at: usize, wanted: [u8; 3]| pixels[at * 3..at * 3 + 3].iter().zip(wanted).all(|(a, b)| a.abs_diff(b) < 4);
        assert!(near(0, [255, 255, 255]) && near(1, [0, 0, 0]) && near(2, [255, 0, 0]) && near(3, [255, 0, 0]), "{:?}", &pixels[..]);
        assert!(from_yuyv(&bytes, [4, 2], 12).is_none(), "half a picture is none");
        assert!(from_jpeg(b"not a picture").is_none());
    }

    #[test]
    fn why_a_camera_stopped_is_told_apart() {
        for (number, wanted) in [(libc::ENODEV, Refusal::Lost), (libc::EBUSY, Refusal::Lost), (libc::EACCES, Refusal::Failed)] {
            assert_eq!(refusal(&Error::from_raw_os_error(number)), wanted);
        }
    }
}
