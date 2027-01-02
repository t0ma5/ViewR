//! Work that must not hold up the window: decoding, thumbnails, animations.

use crate::decode::{self, Fail, Loaded, Pixels};
use crate::folder;
use image::AnimationDecoder;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::HSTRING;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Want {
    /// Not larger than this, in pixels.
    Fit(u32, u32),
    Whole,
    /// A square tile with this side will show it.
    Thumb(u32),
}

pub type Job = (PathBuf, Want);

pub struct Done {
    pub job: Job,
    pub result: Result<Loaded, Fail>,
    /// When the file was changed last, looked up before it was read.
    pub time: Option<std::time::SystemTime>,
}

#[derive(Default)]
struct Queue {
    jobs: Vec<Job>,
    busy: Vec<Job>,
    stop: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    done: Mutex<Vec<Done>>,
    /// The window that hears of it, as a number so that threads can hold it. 0: none yet.
    window: Mutex<(isize, u32)>,
}

pub struct Loader(Arc<Shared>);

impl Loader {
    pub fn new() -> Loader {
        let s = Arc::new(Shared {
            queue: Mutex::default(),
            wake: Condvar::new(),
            done: Mutex::default(),
            window: Mutex::new((0, 0)),
        });
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 4) {
            let s = s.clone();
            std::thread::spawn(move || work(&s));
        }
        Loader(s)
    }

    /// From now on this window gets `message` when something is done. Also for what was done before.
    pub fn tell(&self, window: HWND, message: u32) {
        *self.0.window.lock().unwrap() = (window.0 as isize, message);
        if !self.0.done.lock().unwrap().is_empty() {
            self.0.tell();
        }
    }

    /// Replaces everything that has not begun. The first is the most urgent.
    pub fn want(&self, jobs: Vec<Job>) {
        let mut q = self.0.queue.lock().unwrap();
        let busy = std::mem::take(&mut q.busy);
        let done = self.0.done.lock().unwrap();
        q.jobs = jobs.into_iter().filter(|j| !busy.contains(j) && !done.iter().any(|d| d.job == *j)).collect();
        drop(done);
        q.busy = busy;
        // the last one is taken first
        q.jobs.reverse();
        drop(q);
        self.0.wake.notify_all();
    }

    pub fn take(&self) -> Vec<Done> {
        std::mem::take(&mut self.0.done.lock().unwrap())
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.0.queue.lock().unwrap().stop = true;
        self.0.wake.notify_all();
    }
}

impl Shared {
    fn tell(&self) {
        let (w, message) = *self.window.lock().unwrap();
        if w != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(w as *mut _)), message, WPARAM(0), LPARAM(0)) };
        }
    }
}

fn work(s: &Shared) {
    decode::start_thread();
    loop {
        let job = {
            let mut q = s.queue.lock().unwrap();
            loop {
                if q.stop {
                    return;
                }
                if let Some(j) = q.jobs.pop() {
                    q.busy.push(j.clone());
                    break j;
                }
                q = s.wake.wait(q).unwrap();
            }
        };
        let time = std::fs::metadata(&job.0).and_then(|m| m.modified()).ok();
        let result = match job.1 {
            Want::Fit(w, h) => decode::load(&job.0, Some((w, h))),
            Want::Whole => decode::load(&job.0, None),
            Want::Thumb(side) => thumbnail(&job.0, side),
        };
        // first the result, then no longer busy: between the two it would be asked for again
        s.done.lock().unwrap().push(Done { job: job.clone(), result, time });
        let mut q = s.queue.lock().unwrap();
        if let Some(i) = q.busy.iter().position(|b| *b == job) {
            q.busy.swap_remove(i);
        }
        drop(q);
        s.tell();
    }
}

// ---- thumbnails ----

/// From the store of Windows, which also keeps those it makes now. What it can't make comes from our own decoders.
fn thumbnail(path: &Path, side: u32) -> Result<Loaded, Fail> {
    if let Some(pixels) = unsafe { by_windows(path, side) } {
        return Ok(Loaded { full: (pixels.w, pixels.h), pixels, moves: false });
    }
    if folder::is_only_online(path) {
        return Err(Fail::NoCodec);
    }
    let bytes = decode::read_file(path)?;
    // `side` is half as much again as the tile
    if let Some(l) = decode::heif_thumbnail(&bytes, side * 2 / 3) {
        return Ok(l);
    }
    // twice the side, as a long picture fills the tile with its short side
    decode::decode(&bytes, folder::is_raw(path), Some((side * 2, side * 2)))
}

unsafe fn by_windows(path: &Path, side: u32) -> Option<Pixels> {
    let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
    let size = SIZE { cx: side as i32, cy: side as i32 };
    let bitmap = item.GetImage(size, SIIGBF_THUMBNAILONLY).ok()?;
    let p = from_gdi(bitmap);
    let _ = DeleteObject(bitmap.into());
    p
}

unsafe fn from_gdi(bitmap: HBITMAP) -> Option<Pixels> {
    let mut b = BITMAP::default();
    let size = std::mem::size_of::<BITMAP>() as i32;
    if GetObjectW(bitmap.into(), size, Some((&mut b as *mut BITMAP).cast())) == 0 {
        return None;
    }
    let (w, h) = (b.bmWidth, b.bmHeight.abs());
    if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
        return None;
    }
    let mut head = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0u8; w as usize * h as usize * 4];
    let dc = GetDC(None);
    let rows = GetDIBits(dc, bitmap, 0, h as u32, Some(data.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    if rows != h {
        return None;
    }
    let pixels = data.as_chunks_mut::<4>().0;
    if b.bmBitsPixel != 32 || pixels.iter().all(|c| c[3] == 0) {
        pixels.iter_mut().for_each(|c| c[3] = 255);
    } else {
        // must be multiplied; some makers of thumbnails forget it
        for c in pixels {
            let a = c[3];
            c[..3].iter_mut().for_each(|v| *v = (*v).min(a));
        }
    }
    Some(Pixels { w: w as u32, h: h as u32, data })
}

// ---- animations ----

pub struct Frame {
    pub pixels: Pixels,
    pub time: Duration,
}

/// Decodes a few frames ahead and starts again at the end. So even a long one needs little memory.
pub struct Moving {
    frames: Receiver<Frame>,
    stop: Arc<AtomicBool>,
}

pub enum Next {
    Frame(Frame),
    NotYet,
    /// It has only one frame, or the rest is damaged.
    Over,
}

impl Moving {
    pub fn start(path: &Path) -> Moving {
        let (send, frames) = sync_channel(3);
        let stop = Arc::new(AtomicBool::new(false));
        let (path, stopped) = (path.to_path_buf(), stop.clone());
        std::thread::spawn(move || {
            let Ok(bytes) = decode::read_file(&path) else { return };
            loop {
                let mut n = 0;
                let Some(all) = open(&bytes) else { return };
                for f in all {
                    // a frame that is damaged ends the round, the ones before are still shown
                    let Ok(f) = f else { break };
                    let (a, b) = f.delay().numer_denom_ms();
                    let ms = a / b.max(1);
                    // as browsers do: many files say 0 and mean "normal"
                    let ms = if ms <= 10 { 100 } else { ms };
                    let i = f.into_buffer();
                    let (w, h) = (i.width(), i.height());
                    let frame = Frame { pixels: multiplied(w, h, i.into_raw()), time: Duration::from_millis(ms as u64) };
                    if stopped.load(Ordering::Relaxed) || send.send(frame).is_err() {
                        return;
                    }
                    n += 1;
                }
                if n < 2 {
                    return;
                }
            }
        });
        Moving { frames, stop }
    }

    pub fn next(&self) -> Next {
        match self.frames.try_recv() {
            Ok(f) => Next::Frame(f),
            Err(TryRecvError::Empty) => Next::NotYet,
            Err(TryRecvError::Disconnected) => Next::Over,
        }
    }
}

impl Drop for Moving {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn limits() -> image::Limits {
    let mut l = image::Limits::default();
    l.max_alloc = Some(1_000_000_000);
    l
}

fn open(bytes: &[u8]) -> Option<image::Frames<'_>> {
    use image::ImageDecoder;
    let c = Cursor::new(bytes);
    if bytes.starts_with(b"GIF8") {
        let mut d = image::codecs::gif::GifDecoder::new(c).ok()?;
        d.set_limits(limits()).ok()?;
        return Some(d.into_frames());
    }
    if bytes.starts_with(b"RIFF") {
        let mut d = image::codecs::webp::WebPDecoder::new(c).ok()?;
        d.set_limits(limits()).ok()?;
        return d.has_animation().then(|| d.into_frames());
    }
    let d = image::codecs::png::PngDecoder::with_limits(c, limits()).ok()?;
    d.is_apng().ok()?.then(|| d.apng().ok().map(|a| a.into_frames())).flatten()
}

/// From red, green, blue and alpha to our order, multiplied.
fn multiplied(w: u32, h: u32, mut data: Vec<u8>) -> Pixels {
    for c in data.as_chunks_mut::<4>().0 {
        let a = c[3] as u32;
        let n = |v: u8| ((v as u32 * a + 127) / 255) as u8;
        *c = [n(c[2]), n(c[1]), n(c[0]), c[3]];
    }
    Pixels { w, h, data }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use image::codecs::gif::{GifEncoder, Repeat};

    pub fn gif() -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = GifEncoder::new(&mut out);
        e.set_repeat(Repeat::Infinite).unwrap();
        for c in [[255, 0, 0, 255], [0, 0, 255, 255]] {
            let i = image::RgbaImage::from_pixel(20, 10, image::Rgba(c));
            e.encode_frame(image::Frame::from_parts(i, 0, 0, image::Delay::from_numer_denom_ms(50, 1))).unwrap();
        }
        drop(e);
        out
    }

    #[test]
    fn a_gif_goes_round() {
        let p = std::env::temp_dir().join(format!("viewr-{}.gif", std::process::id()));
        std::fs::write(&p, gif()).unwrap();
        assert!(decode::may_move(&gif()));
        let m = Moving::start(&p);
        let mut seen = Vec::new();
        while seen.len() < 5 {
            match m.next() {
                Next::Frame(f) => {
                    assert_eq!((f.pixels.w, f.pixels.h, f.time), (20, 10, Duration::from_millis(50)));
                    seen.push(f.pixels.data[0] > 128);
                }
                Next::NotYet => std::thread::sleep(Duration::from_millis(1)),
                Next::Over => panic!("it must not end"),
            }
        }
        assert_eq!(seen, [false, true, false, true, false]);
        drop(m);
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn loads_in_the_background() {
        decode::start_thread();
        let p = std::env::temp_dir().join(format!("viewr-load-{}.png", std::process::id()));
        let b = crate::save::encode(&decode::tests::sample(300, 200), crate::save::Kind::Png, None).unwrap();
        std::fs::write(&p, b).unwrap();
        let l = Loader::new();
        l.want(vec![(p.clone(), Want::Fit(30, 30)), (p.clone(), Want::Thumb(64)), (p.with_extension("no"), Want::Whole)]);
        let mut all = Vec::new();
        for _ in 0..2000 {
            all.extend(l.take());
            if all.len() == 3 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(all.len(), 3);
        for d in all {
            match d.job.1 {
                Want::Fit(..) => assert_eq!(d.result.ok().unwrap().pixels.w, 30),
                Want::Thumb(_) => assert!(d.result.ok().unwrap().pixels.w >= 64),
                Want::Whole => assert_eq!(d.result.err(), Some(Fail::Gone)),
            }
        }
        std::fs::remove_file(&p).unwrap();
    }
}
