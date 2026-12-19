//! Decoding one AV1 image, as an AVIF item holds, with `rav1d`, the Rust
//! port of dav1d. It is built without its assembly, so no assembler is
//! needed, and used through its dav1d-compatible C interface: that is the
//! only interface it offers, so this module is the one place in
//! theia-codecs with `unsafe` code, kept to those calls.
//!
//! A panic inside that interface can't unwind out of it and would abort
//! the whole program, and `rav1d` panics on some damaged files. So each
//! image is decoded on a thread of its own, and a panic there is turned
//! into an error for that file (see [`decode`]).
//!
//! Adapted from `input/av1.rs` of hdrshot-core 2.5.0
//! (https://github.com/snaketech-tu/hdrshot), licensed under the Apache
//! License, Version 2.0; see LICENSE-APACHE in this directory. Changed for
//! Theia: errors and color code points use Theia's types, and the thread
//! has Theia's name.

use std::cell::Cell;
use std::mem::MaybeUninit;
use std::ptr::NonNull;
use std::sync::Once;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{
    DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I422,
};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_get_picture,
    dav1d_open, dav1d_picture_unref, dav1d_send_data,
};

use crate::decoder::{CicpMetadata, EngineError};

type Result<T> = std::result::Result<T, EngineError>;

fn error(message: impl Into<String>) -> EngineError {
    EngineError::Decode(message.into())
}

/// A decoded picture: planar YUV (or monochrome) samples.
pub(super) struct Planes {
    pub width: usize,
    pub height: usize,
    pub bit_depth: u32,
    /// Horizontal and vertical chroma subsampling, as shifts; `None` for
    /// monochrome.
    pub subsampling: Option<(u32, u32)>,
    pub y: Vec<u16>,
    pub u: Vec<u16>,
    pub v: Vec<u16>,
    /// The color code points of the AV1 sequence header.
    pub color: CicpMetadata,
}

impl Planes {
    pub fn chroma_width(&self) -> usize {
        self.subsampling
            .map_or(0, |(x, _)| (self.width + (1 << x) - 1) >> x)
    }

    pub fn chroma_height(&self) -> usize {
        self.subsampling
            .map_or(0, |(_, y)| (self.height + (1 << y) - 1) >> y)
    }
}

/// An open decoder, closed when dropped.
struct Context(Option<Dav1dContext>);

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the context came from `dav1d_open` and is closed once.
        unsafe { dav1d_close(Some(NonNull::from(&mut self.0))) };
    }
}

/// A decoded picture, released when dropped.
struct Picture(Dav1dPicture);

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: the picture was filled in by `dav1d_get_picture`, or is
        // the default (empty) one, which unref ignores.
        unsafe { dav1d_picture_unref(Some(NonNull::from(&mut self.0))) };
    }
}

fn check(result: rav1d::Dav1dResult, what: &str) -> Result<()> {
    if result.0 == 0 {
        Ok(())
    } else {
        Err(error(format!("AV1 {what} failed ({})", result.0)))
    }
}

thread_local! {
    /// On a decoding thread, where its result goes.
    static RESULT: Cell<Option<Sender<Result<Planes>>>> = const { Cell::new(None) };
}

/// Longest time one image may take, far more than even a large photo
/// needs, in case a damaged file sends the decoder into a loop.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The decoding thread's stack. `rav1d` keeps large buffers on the stack,
/// and a stack overflow aborts the program instead of failing one file,
/// so this is four times the standard library's 2 MiB.
const STACK_SIZE: usize = 8 * 1024 * 1024;

/// Decodes `obus`, the AV1 data of one image, with its configuration OBUs
/// first.
///
/// The decoding runs on a new thread. If `rav1d` panics there, a panic
/// hook reports the file as damaged and parks the thread for good instead
/// of letting the panic reach the C interface, where it would abort the
/// program. The parked thread and its memory are lost, which is rare and
/// far better than losing the viewer.
///
/// The parked thread keeps the standard library's lock on the panic hook,
/// so a program reading AVIFs must not call `std::panic::set_hook` or
/// `take_hook` after a damaged one: it would wait forever. That includes
/// the end of a `cargo test` run, so tests must not decode damaged AVIFs
/// in the test process.
pub(super) fn decode(obus: &[u8]) -> Result<Planes> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| match RESULT.take() {
            Some(result) => {
                let _ = result.send(Err(error("the AV1 data is damaged")));
                loop {
                    std::thread::park();
                }
            }
            None => previous(info),
        }));
    });
    let (sender, receiver) = channel();
    let obus = obus.to_vec();
    std::thread::Builder::new()
        .name("theia-av1".into())
        .stack_size(STACK_SIZE)
        .spawn(move || {
            RESULT.set(Some(sender));
            let result = decode_here(&obus);
            if let Some(sender) = RESULT.take() {
                let _ = sender.send(result);
            }
        })
        .map_err(|spawn_error| error(format!("could not start the AV1 decoder: {spawn_error}")))?;
    receiver
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|_| Err(error("the AV1 decoder stopped responding")))
}

/// Decodes `obus` on this thread; see [`decode`].
fn decode_here(obus: &[u8]) -> Result<Planes> {
    // SAFETY: each call gets pointers to live, initialized values of the
    // types it expects; the context, data and picture are released by the
    // guards above or by `dav1d_data_unref`.
    unsafe {
        let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
        dav1d_default_settings(NonNull::from(&mut settings).cast());
        let settings = settings.assume_init_mut();
        // No worker threads, so that a panic on a damaged file always
        // happens on this thread, where `decode` catches it. One frame at a
        // time, and only the final layer of a layered image. Film grain is
        // part of the picture.
        settings.n_threads = 1;
        settings.max_frame_delay = 1;
        settings.all_layers = 0;
        settings.apply_grain = 1;
        let mut context = Context(None);
        check(
            dav1d_open(
                Some(NonNull::from(&mut context.0)),
                Some(NonNull::from(settings)),
            ),
            "decoder setup",
        )?;
        let decoder = context.0.ok_or_else(|| error("AV1 decoder setup failed"))?;

        let mut data = Dav1dData::default();
        let buffer = dav1d_data_create(Some(NonNull::from(&mut data)), obus.len());
        let Some(buffer) = NonNull::new(buffer) else {
            return Err(error("out of memory"));
        };
        std::ptr::copy_nonoverlapping(obus.as_ptr(), buffer.as_ptr(), obus.len());

        let mut picture = Picture(Dav1dPicture::default());
        let mut have_picture = false;
        let sent = loop {
            let result = dav1d_send_data(Some(decoder), Some(NonNull::from(&mut data)));
            if result.0 == 0 {
                break Ok(());
            }
            // The decoder holds a picture and wants it taken first.
            let mut pending = Picture(Dav1dPicture::default());
            if dav1d_get_picture(Some(decoder), Some(NonNull::from(&mut pending.0))).0 != 0 {
                break check(result, "decoding");
            }
            picture = pending;
            have_picture = true;
        };
        dav1d_data_unref(Some(NonNull::from(&mut data)));
        sent?;
        loop {
            let mut next = Picture(Dav1dPicture::default());
            if dav1d_get_picture(Some(decoder), Some(NonNull::from(&mut next.0))).0 != 0 {
                break;
            }
            picture = next;
            have_picture = true;
        }
        if !have_picture {
            return Err(error("the AV1 data holds no picture"));
        }
        copy_planes(&picture.0)
    }
}

/// Copies the samples out of a decoded picture.
///
/// # Safety
///
/// `pic` must be a picture returned by `dav1d_get_picture`.
unsafe fn copy_planes(pic: &Dav1dPicture) -> Result<Planes> {
    let (width, height) = (pic.p.w.max(0) as usize, pic.p.h.max(0) as usize);
    let bit_depth = pic.p.bpc as u32;
    let subsampling = match pic.p.layout {
        DAV1D_PIXEL_LAYOUT_I400 => None,
        DAV1D_PIXEL_LAYOUT_I420 => Some((1, 1)),
        DAV1D_PIXEL_LAYOUT_I422 => Some((1, 0)),
        _ => Some((0, 0)),
    };
    let color = pic
        .seq_hdr
        // SAFETY: the sequence header lives as long as the picture.
        .map(|header| unsafe {
            let header = header.as_ref();
            CicpMetadata {
                color_primaries: header.pri as u8,
                transfer_characteristics: header.trc as u8,
                matrix_coefficients: header.mtrx as u8,
                full_range: header.color_range != 0,
            }
        })
        .unwrap_or(CicpMetadata::UNSPECIFIED);
    let mut planes = Planes {
        width,
        height,
        bit_depth,
        subsampling,
        y: Vec::new(),
        u: Vec::new(),
        v: Vec::new(),
        color,
    };
    let (chroma_width, chroma_height) = (planes.chroma_width(), planes.chroma_height());
    let read = |plane: usize, width: usize, height: usize| -> Result<Vec<u16>> {
        let pointer = pic.data[plane]
            .ok_or_else(|| error("AV1 picture without data"))?
            .cast::<u8>();
        let stride = pic.stride[plane.min(1)];
        let mut out = Vec::with_capacity(width * height);
        for row in 0..height as isize {
            // SAFETY: each row lies within the plane, `stride` bytes apart;
            // high bit depths store 16-bit samples.
            unsafe {
                let start = pointer.as_ptr().offset(row * stride);
                if bit_depth > 8 {
                    let row = std::slice::from_raw_parts(start, width * 2);
                    out.extend(
                        row.as_chunks::<2>()
                            .0
                            .iter()
                            .map(|bytes| u16::from_ne_bytes(*bytes)),
                    );
                } else {
                    out.extend(
                        std::slice::from_raw_parts(start, width)
                            .iter()
                            .map(|&byte| u16::from(byte)),
                    );
                }
            }
        }
        Ok(out)
    };
    planes.y = read(0, width, height)?;
    if subsampling.is_some() {
        planes.u = read(1, chroma_width, chroma_height)?;
        planes.v = read(2, chroma_width, chroma_height)?;
    }
    Ok(planes)
}
