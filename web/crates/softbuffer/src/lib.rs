//! The part of `softbuffer`'s interface Quill uses, drawing to a window's
//! canvas. Only the rows that changed since the last frame are sent, since
//! most frames change a line of text or the caret.
#![cfg(target_os = "wasi")]

use std::fmt;
use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::ops::{Deref, DerefMut};
use winit::window::{Window, WindowId};

#[derive(Debug)]
pub struct SoftBufferError;

impl fmt::Display for SoftBufferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the browser gave no canvas to draw on")
    }
}

pub struct Context<D>(PhantomData<D>);

impl<D> Context<D> {
    pub fn new(_display: D) -> Result<Context<D>, SoftBufferError> {
        Ok(Context(PhantomData))
    }
}

pub struct Surface<D, W> {
    window: WindowId,
    size: (u32, u32),
    /// The frame being drawn, a pixel to a number: 0x00RRGGBB.
    pixels: Vec<u32>,
    /// The frame on the canvas. Empty when none of this size is.
    shown: Vec<u32>,
    _handles: PhantomData<(D, W)>,
}

impl<D, W: Deref<Target = Window>> Surface<D, W> {
    pub fn new(_context: &Context<D>, window: W) -> Result<Surface<D, W>, SoftBufferError> {
        Ok(Surface {
            window: window.id(),
            size: (0, 0),
            pixels: Vec::new(),
            shown: Vec::new(),
            _handles: PhantomData,
        })
    }
}

impl<D, W> Surface<D, W> {
    pub fn resize(&mut self, width: NonZeroU32, height: NonZeroU32) -> Result<(), SoftBufferError> {
        let size = (width.get(), height.get());
        if size != self.size {
            self.size = size;
            self.pixels = vec![0; size.0 as usize * size.1 as usize];
            self.shown = Vec::new();
        }
        Ok(())
    }

    pub fn buffer_mut(&mut self) -> Result<Buffer<'_, D, W>, SoftBufferError> {
        Ok(Buffer(self))
    }
}

pub struct Buffer<'a, D, W>(&'a mut Surface<D, W>);

impl<D, W> Deref for Buffer<'_, D, W> {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        &self.0.pixels
    }
}

impl<D, W> DerefMut for Buffer<'_, D, W> {
    fn deref_mut(&mut self) -> &mut [u32] {
        &mut self.0.pixels
    }
}

impl<D, W> Buffer<'_, D, W> {
    pub fn present(self) -> Result<(), SoftBufferError> {
        let s = self.0;
        let width = s.size.0 as usize;
        let rows = s.size.1 as usize;
        let (top, bottom) = if s.shown.len() == s.pixels.len() {
            let differs = |y: &usize| {
                let row = y * width..(y + 1) * width;
                s.pixels[row.clone()] != s.shown[row]
            };
            let Some(top) = (0..rows).find(differs) else {
                return Ok(());
            };
            let bottom = (top..rows).rev().find(differs).map_or(rows, |y| y + 1);
            (top, bottom)
        } else {
            (0, rows)
        };
        let changed = &s.pixels[top * width..bottom * width];
        let mut rgba = Vec::with_capacity(changed.len() * 4);
        for p in changed {
            rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
        }
        quill_web_host::window_present(s.window.into(), &rgba, s.size, top as u32);
        s.shown.clone_from(&s.pixels);
        Ok(())
    }
}
