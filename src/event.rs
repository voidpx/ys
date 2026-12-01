use std::collections::HashMap;
use std::fmt::Debug;
use std::io::{self, Error};
use std::os::fd::RawFd;
use std::os::raw::c_void;
use std::sync::atomic::AtomicUsize;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use libc::intptr_t;

#[cfg(target_os = "macos")]
pub type Poller = MacPoller;

#[cfg(target_os = "macos")]
pub type EvManager = MacPoller;

enum EventAction {
    Register,
    Modify,
    Unregister,
}

#[derive(Copy, Clone)]
struct EventData {
    events: PollEvent,
    handler: EventHandler,
}

impl Debug for EventData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventData")
            .field("events", &self.events)
            .finish()
    }
}

impl EventData {
    pub fn new(events: PollEvent, handler: EventHandler) -> Self {
        Self { events, handler }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PollEvent {
    pub events: usize,
}

#[derive(Clone, Copy)]
pub struct EventHandler {
    pub data: *const (),
    pub handler: fn(&EventHandler, PollEvent, &PollEvent),
}

impl PollEvent {
    pub const READ: usize = 0x01;
    pub const WRITE: usize = 0x02;
    pub const TIMER: usize = 0x04;

    pub fn new() -> Self {
        Self { events: 0 }
    }

    pub fn set_data(&mut self) -> &Self {
        self
    }

    pub fn set_read(&mut self, on: bool) -> &mut Self {
        if on {
            self.events |= Self::READ;
        } else {
            self.events &= !Self::READ;
        }
        self
    }

    pub fn set_write(&mut self, on: bool) -> &mut Self {
        if on {
            self.events |= Self::WRITE;
        } else {
            self.events &= !Self::WRITE;
        }
        self
    }

    pub fn set_timer(&mut self, on: bool) -> &mut Self {
        if on {
            self.events |= Self::TIMER;
        } else {
            self.events &= !Self::TIMER;
        }
        self
    }

    pub fn read(&self) -> bool {
        self.events & PollEvent::READ > 0
    }

    pub fn write(&self) -> bool {
        self.events & PollEvent::WRITE > 0
    }

    pub fn timer(&self) -> bool {
        self.events & PollEvent::TIMER > 0
    }
}

pub trait EventManager {
    fn register_fd(&self, fd: RawFd, events: PollEvent, handler: EventHandler) -> io::Result<()>;

    fn modify_events(&self, fd: RawFd, events: PollEvent) -> io::Result<()>;

    fn unregister_fd(&self, fd: RawFd) -> io::Result<()>;

    fn register_oneshot_timer(
        &self,
        duration: Duration,
        handler: EventHandler,
    ) -> io::Result<usize>;
}

pub trait EventPoller {
    fn poll(&self, timeout: Option<Duration>) -> io::Result<()>;
}

#[derive(Debug)]
#[cfg(target_os = "macos")]
pub struct MacPoller {
    kqueue: i32,
    fd_registry: Mutex<HashMap<RawFd, EventData>>,
    timer_registry: Mutex<HashMap<usize, EventData>>,
}

unsafe impl Sync for MacPoller {}
unsafe impl Send for MacPoller {}

static TIMER_ID: AtomicUsize = AtomicUsize::new(0);
impl MacPoller {
    pub fn new() -> io::Result<Self> {
        let fd = unsafe { libc::kqueue() };
        if fd == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self {
                kqueue: fd,
                fd_registry: Mutex::new(HashMap::new()),
                timer_registry: Mutex::new(HashMap::new()),
            })
        }
    }

    fn kqueue_fd_call(
        &self,
        fd: RawFd,
        events: Option<PollEvent>,
        handler: Option<EventHandler>,
        action: EventAction,
    ) -> io::Result<Option<EventData>> {
        let pe: &EventData;
        let flags: u16;
        let mut old = None;
        let registry = &mut *self.fd_registry.lock().unwrap();
        match action {
            EventAction::Register => {
                let ev =
                    events.ok_or_else(|| Error::new(io::ErrorKind::Other, "No events provided"))?;
                let h = handler
                    .ok_or_else(|| Error::new(io::ErrorKind::Other, "No event handler provided"))?;
                if registry.contains_key(&fd) {
                    return Err(Error::new(io::ErrorKind::Other, "fd already registered"));
                }
                let e = EventData::new(ev, h);
                registry.insert(fd, e);
                pe = registry.get(&fd).unwrap();
                flags = libc::EV_ADD;
            }
            EventAction::Modify => {
                if !registry.contains_key(&fd) {
                    return Err(Error::new(io::ErrorKind::Other, "fd not registered"));
                }
                let ev = registry.get_mut(&fd).unwrap();
                if let Some(e) = events {
                    ev.events = e;
                }
                if let Some(h) = handler {
                    ev.handler = h;
                }
                pe = ev;
                flags = libc::EV_ADD;
            }
            EventAction::Unregister => {
                old = registry.remove(&fd);
                pe = old
                    .as_ref()
                    .ok_or_else(|| Error::new(io::ErrorKind::Other, "fd not registered"))?;
                flags = libc::EV_DELETE;
            }
        }

        let p = pe as *const EventData as *mut c_void;

        let create_ev = |ft: i16, fg: u16| libc::kevent {
            ident: fd as libc::uintptr_t,
            filter: ft,
            flags: fg,
            fflags: 0,
            data: 0,
            udata: p,
        };

        let enable_fg;
        let disable_fg;
        if flags == libc::EV_ADD {
            enable_fg = flags | libc::EV_ENABLE;
            disable_fg = flags | libc::EV_DISABLE;
        } else {
            // delete
            enable_fg = flags;
            disable_fg = flags;
        }

        let ev_read = create_ev(libc::EVFILT_READ, enable_fg);
        let dis_read = create_ev(libc::EVFILT_READ, disable_fg);

        let ev_write = create_ev(libc::EVFILT_WRITE, enable_fg);
        let dis_write = create_ev(libc::EVFILT_WRITE, disable_fg);

        let ev_read_only = [ev_read, dis_write];
        let ev_write_only = [dis_read, ev_write];
        let ev_read_write = [ev_read, ev_write];
        let ev_none = [dis_read, dis_write];

        let ev: &[libc::kevent];
        if pe.events.read() && pe.events.write() {
            ev = &ev_read_write;
        } else if pe.events.read() {
            ev = &ev_read_only;
        } else if pe.events.write() {
            ev = &ev_write_only;
        } else {
            ev = &ev_none;
        }

        let ret = unsafe {
            libc::kevent(
                self.kqueue,
                ev.as_ptr(),
                ev.len() as i32,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
            )
        };

        if ret == -1 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(old)
    }
}

impl EventManager for MacPoller {
    fn register_fd(&self, fd: RawFd, events: PollEvent, handler: EventHandler) -> io::Result<()> {
        let old = self.kqueue_fd_call(fd, Some(events), Some(handler), EventAction::Register)?;
        assert!(old.is_none());
        Ok(())
    }

    fn modify_events(&self, fd: RawFd, events: PollEvent) -> io::Result<()> {
        let _old = self.kqueue_fd_call(fd, Some(events), None, EventAction::Modify)?;
        Ok(())
    }

    fn unregister_fd(&self, fd: RawFd) -> io::Result<()> {
        let _old = self.kqueue_fd_call(fd, None, None, EventAction::Unregister)?;
        Ok(())
    }

    fn register_oneshot_timer(
        &self,
        duration: Duration,
        handler: EventHandler,
    ) -> io::Result<usize> {
        let id = TIMER_ID.fetch_add(1, std::sync::atomic::Ordering::Acquire);
        let e = libc::kevent {
            ident: id as libc::uintptr_t,
            filter: libc::EVFILT_TIMER,
            flags: libc::EV_ADD | libc::EV_ENABLE | libc::EV_ONESHOT,
            fflags: libc::NOTE_NSECONDS,
            data: duration.as_nanos() as intptr_t,
            udata: id as *mut c_void,
        };
        let registry = &mut *self.timer_registry.lock().unwrap();
        registry.insert(
            id,
            EventData::new(
                PollEvent {
                    events: PollEvent::TIMER,
                },
                handler,
            ),
        );
        let ret = unsafe {
            libc::kevent(
                self.kqueue,
                &e,
                1,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
            )
        };

        if ret == -1 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(id)
    }
}

impl<T: EventManager + ?Sized> EventManager for &T {
    fn register_fd(&self, fd: RawFd, events: PollEvent, handler: EventHandler) -> io::Result<()> {
        (*self).register_fd(fd, events, handler)
    }

    fn modify_events(&self, fd: RawFd, events: PollEvent) -> io::Result<()> {
        (*self).modify_events(fd, events)
    }

    fn unregister_fd(&self, fd: RawFd) -> io::Result<()> {
        (*self).unregister_fd(fd)
    }

    fn register_oneshot_timer(
        &self,
        duration: Duration,
        handler: EventHandler,
    ) -> io::Result<usize> {
        (*self).register_oneshot_timer(duration, handler)
    }
}

impl EventPoller for MacPoller {
    fn poll(&self, timeout: Option<Duration>) -> io::Result<()> {
        let mut events = [unsafe { std::mem::zeroed::<libc::kevent>() }; 64];
        let mut to: *const libc::timespec = std::ptr::null();
        let duration;
        if let Some(t) = timeout {
            duration = libc::timespec {
                tv_sec: t.as_secs() as libc::time_t,
                tv_nsec: t.subsec_nanos() as libc::c_long,
            };
            to = &duration;
        }
        let n = unsafe {
            libc::kevent(
                self.kqueue,
                std::ptr::null(),
                0,
                events.as_mut_ptr(),
                events.len() as i32,
                to,
            )
        };

        if n == -1 {
            return Err(std::io::Error::last_os_error());
        }

        for event in &events[..n as usize] {
            if event.filter == libc::EVFILT_TIMER {
                let id = event.ident;
                let mut e = {
                    let reg = &mut *self.timer_registry.lock().unwrap();
                    reg.remove(&id)
                };
                if let Some(ev) = &mut e {
                    // events is set to the timer id
                    (ev.handler.handler)(&ev.handler, PollEvent { events: id }, &ev.events);
                }
            } else {
                let ed = {
                    let reg = &mut *&mut self.fd_registry.lock().unwrap();
                    reg.get(&(event.ident as RawFd)).cloned()
                };
                if let Some(t) = ed {
                    let mut e = PollEvent::new();
                    if event.filter == libc::EVFILT_READ || event.flags & libc::EV_EOF > 0 {
                        e.set_read(true);
                    }
                    if event.filter == libc::EVFILT_WRITE || event.flags & libc::EV_EOF > 0 {
                        e.set_write(true);
                    }
                    (t.handler.handler)(&t.handler, e, &t.events);
                }
            }
        }

        Ok(())
    }
}

static POLLER: LazyLock<Poller> = LazyLock::new(|| Poller::new().unwrap());

pub fn get_event_manager() -> &'static impl EventManager {
    &*POLLER
}

pub fn start_event_poller<F>(mut poll_runner: F)
where
    F: FnMut(Box<dyn FnMut() + Send>),
{
    let p = &*POLLER;
    poll_runner(Box::new(|| {
        loop {
            p.poll(None).unwrap();
        }
    }));
}

#[cfg(test)]
mod tests {

    use std::thread;

    use super::*;

    #[test]
    fn test_event() {
        start_event_poller(|mut f| {
            thread::spawn(move || {
                f();
            });
        });

        #[derive(Copy, Clone)]
        struct P {
            a: i32,
        }

        impl P {
            fn start_timer(&self) -> io::Result<usize> {
                fn h(h:&EventHandler, _: PollEvent, _: &PollEvent) {
                        let r = unsafe { &mut *(h.data as *const P as *mut P) };
                        println!("{}", r.a);
                        r.a += 1;
                        r.start_timer().unwrap();
                    
                }
                POLLER.register_oneshot_timer(
                    Duration::from_millis(100),
                    EventHandler {
                        data: self as *const P as *const (),
                        handler: h,
                    },
                )
            }
        }
        let p = P { a: 0 };
        p.start_timer().unwrap();

        thread::sleep(Duration::from_millis(500));
        assert!(p.a >= 4 && p.a <= 5);
    }
}
