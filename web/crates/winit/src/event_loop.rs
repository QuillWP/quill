//! The event loop. The browser runs it: the page calls in with each event,
//! and Quill returns to the browser after it.

use crate::application::ApplicationHandler;
use crate::error::{EventLoopError, OsError};
use crate::window::{CustomCursor, CustomCursorSource, MonitorHandle, Window, WindowAttributes};
use std::cell::Cell;
use std::collections::VecDeque;
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlFlow {
    Poll,
    #[default]
    Wait,
    WaitUntil(Instant),
}

pub struct ActiveEventLoop {
    pub(crate) flow: Cell<ControlFlow>,
    pub(crate) exiting: Cell<bool>,
}

impl ActiveEventLoop {
    pub fn create_window(&self, attributes: WindowAttributes) -> Result<Window, OsError> {
        Ok(Window::create(attributes))
    }

    pub fn create_custom_cursor(&self, _source: CustomCursorSource) -> CustomCursor {
        CustomCursor
    }

    /// The page is the one screen there is.
    pub fn primary_monitor(&self) -> Option<MonitorHandle> {
        Some(MonitorHandle)
    }

    pub fn available_monitors(&self) -> impl Iterator<Item = MonitorHandle> {
        std::iter::once(MonitorHandle)
    }

    pub fn set_control_flow(&self, flow: ControlFlow) {
        self.flow.set(flow);
    }

    pub fn exit(&self) {
        self.exiting.set(true);
    }
}

type Queue<T> = Arc<Mutex<VecDeque<T>>>;

pub struct EventLoop<T: 'static> {
    queue: Queue<T>,
}

pub struct EventLoopBuilder<T>(PhantomData<T>);

impl<T> EventLoopBuilder<T> {
    pub fn build(&mut self) -> Result<EventLoop<T>, EventLoopError> {
        Ok(EventLoop {
            queue: Queue::default(),
        })
    }
}

impl<T: 'static> EventLoop<T> {
    pub fn with_user_event() -> EventLoopBuilder<T> {
        EventLoopBuilder(PhantomData)
    }

    pub fn create_proxy(&self) -> EventLoopProxy<T> {
        EventLoopProxy {
            queue: self.queue.clone(),
        }
    }

    pub(crate) fn start<A: ApplicationHandler<T> + 'static>(self, app: A) {
        crate::runner::start(app, self.create_proxy());
    }
}

pub struct EventLoopProxy<T: 'static> {
    queue: Queue<T>,
}

impl<T> Clone for EventLoopProxy<T> {
    fn clone(&self) -> Self {
        EventLoopProxy {
            queue: self.queue.clone(),
        }
    }
}

pub struct EventLoopClosed<T>(pub T);

impl<T> fmt::Debug for EventLoopClosed<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EventLoopClosed")
    }
}

impl<T> EventLoopProxy<T> {
    /// Queue an event. Everything runs on the page's one thread, so Quill
    /// is already running and takes it before it returns to the browser.
    pub fn send_event(&self, event: T) -> Result<(), EventLoopClosed<T>> {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(event);
        Ok(())
    }

    pub(crate) fn next(&self) -> Option<T> {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }
}
