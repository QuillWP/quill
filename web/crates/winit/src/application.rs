//! What an application does with its events.

use crate::event::{StartCause, WindowEvent};
use crate::event_loop::ActiveEventLoop;
use crate::window::WindowId;

pub trait ApplicationHandler<T: 'static = ()> {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, _cause: StartCause) {}
    fn resumed(&mut self, event_loop: &ActiveEventLoop);
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: T) {}
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent);
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {}
}
