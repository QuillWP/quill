//! Work done on a thread of its own, so the window stays quick. A browser
//! page has one thread, so there the work is done at once instead, before
//! `spawn` returns.

use std::io;

#[cfg(not(target_os = "wasi"))]
pub use std::thread::JoinHandle as Task;

/// Start `work` on a thread called `name`.
#[cfg(not(target_os = "wasi"))]
pub fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<Task<T>> {
    std::thread::Builder::new().name(name.into()).spawn(work)
}

/// Work that is already done, with its answer.
#[cfg(target_os = "wasi")]
pub struct Task<T>(T);

#[cfg(target_os = "wasi")]
impl<T> Task<T> {
    pub fn is_finished(&self) -> bool {
        true
    }

    pub fn join(self) -> std::thread::Result<T> {
        Ok(self.0)
    }
}

#[cfg(target_os = "wasi")]
pub fn spawn<T: Send + 'static>(
    _name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<Task<T>> {
    Ok(Task(work()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn gives_the_answer_from_a_named_thread() {
        let task = super::spawn("quill-test", || {
            std::thread::current().name().map(str::to_string)
        });
        assert_eq!(task.unwrap().join().unwrap().as_deref(), Some("quill-test"));
    }
}
