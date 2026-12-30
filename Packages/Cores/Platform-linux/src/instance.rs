//! One app for each session, over the session bus.

use crate::tray::TrayEvent;
use std::{
    future::Future,
    pin::{Pin, pin},
    sync::Arc,
    task::{Context, Poll, Wake},
    thread::{self, Thread},
    time::{Duration, Instant},
};
use zbus::{Connection, connection::Builder, fdo::RequestNameFlags, interface};

/// The bus name matches the app id of the windows.
const NAME: &str = "com.ipavlidakis.GHOrchestrator";
const PATH: &str = "/com/ipavlidakis/GHOrchestrator";
/// A first instance that does not answer in this time counts as gone.
const TIMEOUT: Duration = Duration::from_secs(10);

struct Launches(Box<dyn Fn() + Send + Sync>);

#[interface(name = "com.ipavlidakis.GHOrchestrator")]
impl Launches {
    fn show(&self) {
        (self.0)();
    }
}

/// The claim of this process. Keep it for as long as the app runs.
pub struct Instance(Option<Connection>);

impl Instance {
    /// Puts the icon of the app in the panel. `on_event` runs on another thread.
    /// Without a session bus there is no icon, and the only event says so.
    pub fn show_tray(&self, on_event: impl Fn(TrayEvent) + Send + Sync + 'static) {
        match &self.0 {
            Some(connection) => crate::tray::serve(connection.clone(), Arc::new(on_event)),
            None => on_event(TrayEvent::Present(false)),
        }
    }
}

/// Returns `None` after it told the running app to show its dashboard: this process
/// must end. `on_show` runs on another thread, when a later launch asks for that.
///
/// Without a session bus the app runs, and a second launch starts a second app.
pub fn claim_instance(on_show: impl Fn() + Send + Sync + 'static) -> Option<Instance> {
    match block_on(claim(Box::new(on_show))) {
        Ok(connection) => connection.map(|connection| Instance(Some(connection))),
        Err(error) => {
            eprintln!("no single instance over the session bus: {error}");
            Some(Instance(None))
        }
    }
}

async fn claim(on_show: Box<dyn Fn() + Send + Sync>) -> zbus::Result<Option<Connection>> {
    let connection = Builder::session()
        .method_timeout(TIMEOUT)
        .serve_at(PATH, Launches(on_show))
        .build()
        .await?;
    let reply = connection
        .request_name_with_flags(NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await;
    match reply {
        Ok(_) => Ok(Some(connection)),
        Err(zbus::Error::NameTaken) => {
            connection
                .call_method(Some(NAME), PATH, Some(NAME), "Show", &())
                .await?;
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// zbus runs its connections on a thread of its own, so this only has to wait.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    block_on_for(pin!(future), None).expect("without a limit, the future ends")
}

/// Returns `None` when `limit` passed first.
pub(crate) fn block_on_for<F: Future>(
    mut future: Pin<&mut F>,
    limit: Option<Duration>,
) -> Option<F::Output> {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Arc::new(Unpark(thread::current())).into();
    let mut context = Context::from_waker(&waker);
    let end = limit.map(|limit| Instant::now() + limit);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return Some(output);
        }
        match end.map(|end| end.saturating_duration_since(Instant::now())) {
            None => thread::park(),
            Some(Duration::ZERO) => return None,
            Some(left) => thread::park_timeout(left),
        }
    }
}
