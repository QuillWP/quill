//! What only this platform has.

pub mod web {
    use crate::application::ApplicationHandler;
    use crate::event_loop::EventLoop;

    /// The browser owns the loop, so an application is handed over to it
    /// instead of being run until it ends.
    pub trait EventLoopExtWebSys<T: 'static> {
        fn spawn_app<A: ApplicationHandler<T> + 'static>(self, app: A);
    }

    impl<T: 'static> EventLoopExtWebSys<T> for EventLoop<T> {
        fn spawn_app<A: ApplicationHandler<T> + 'static>(self, app: A) {
            self.start(app);
        }
    }
}
