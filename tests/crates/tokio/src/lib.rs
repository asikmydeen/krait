//! As much of tokio as shows whether what waits finds its runtime, for tests without a network.

#[cfg(feature = "rt")]
pub mod runtime {
    use std::cell::RefCell;
    use std::future::Future;
    use std::sync::mpsc::{channel, Sender};
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    use std::thread::{current, park, Thread};

    pub(crate) type Job = (u64, Waker);
    thread_local!(static HERE: RefCell<Vec<Handle>> = const { RefCell::new(Vec::new()) });

    #[derive(Clone)]
    pub struct Handle(Sender<Job>);
    pub struct EnterGuard<'a>(&'a Handle);
    impl Drop for EnterGuard<'_> {
        fn drop(&mut self) {
            HERE.with(|h| drop(h.borrow_mut().pop()));
        }
    }
    impl Handle {
        pub fn enter(&self) -> EnterGuard<'_> {
            HERE.with(|h| h.borrow_mut().push(self.clone()));
            EnterGuard(self)
        }
        pub(crate) fn ask(ms: u64, waker: Waker) {
            let handle = HERE.with(|h| h.borrow().last().cloned());
            handle.expect("there is no reactor running, must be called from the context of a Tokio 1.x runtime").0.send((ms, waker)).unwrap();
        }
        pub fn is_here() -> bool {
            HERE.with(|h| !h.borrow().is_empty())
        }
    }

    pub struct Runtime(Handle);
    impl Runtime {
        pub fn handle(&self) -> &Handle {
            &self.0
        }
        pub fn block_on<F: Future>(&self, f: F) -> F::Output {
            struct Unpark(Thread);
            impl Wake for Unpark {
                fn wake(self: Arc<Self>) {
                    self.0.unpark();
                }
            }
            let mut f = Box::pin(f);
            let waker = Waker::from(Arc::new(Unpark(current())));
            loop {
                match f.as_mut().poll(&mut Context::from_waker(&waker)) {
                    Poll::Ready(x) => return x,
                    Poll::Pending => park(),
                }
            }
        }
    }

    pub struct Builder;
    impl Builder {
        pub fn new_current_thread() -> Builder {
            Builder
        }
        pub fn enable_all(&mut self) -> &mut Builder {
            self
        }
        pub fn build(&mut self) -> std::io::Result<Runtime> {
            let (to, from) = channel::<Job>();
            std::thread::spawn(move || {
                while let Ok((ms, waker)) = from.recv() {
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(ms));
                        waker.wake();
                    });
                }
            });
            Ok(Runtime(Handle(to)))
        }
    }
}

#[cfg(feature = "rt")]
pub async fn sleep(ms: u64) {
    let mut asked = false;
    std::future::poll_fn(move |cx| {
        if asked {
            return std::task::Poll::Ready(());
        }
        asked = true;
        runtime::Handle::ask(ms, cx.waker().clone());
        std::task::Poll::Pending
    })
    .await
}
