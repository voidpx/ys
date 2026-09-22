use std::collections::HashMap;
use std::io::{self, Error};
use std::os::fd::RawFd;
use std::os::raw::c_void;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use libc::intptr_t;

#[derive(Clone, Copy, Debug)]
struct EventData {
    events: PollEvent,
    handler: EventHandler,
}

type EventHandler = fn(PollEvent);

impl EventData {
    pub fn new(events: PollEvent, handler: EventHandler) -> Self {
        Self { events, handler }
    }

    pub fn handle(&self, events: PollEvent) {
        (self.handler)(events);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PollEvent {
    events: usize,
    data: *const (),
}

impl PollEvent {
    pub const READ: usize = 0x01;
    pub const WRITE: usize = 0x02;
    pub const TIMER: usize = 0x04;

    pub fn new() -> Self {
        Self {
            events: 0,
            data: std::ptr::null(),
        }
    }

    pub fn set_read(&mut self, on: bool) -> &Self {
        if on {
            self.events |= Self::READ;
        } else {
            self.events &= !Self::READ;
        }
        self
    }

    pub fn set_write(&mut self, on: bool) -> &Self {
        if on {
            self.events |= Self::WRITE;
        } else {
            self.events &= !Self::WRITE;
        }
        self
    }

    pub fn set_timer(&mut self, on: bool) -> &Self {
        if on {
            self.events |= Self::TIMER;
        } else {
            self.events &= !Self::TIMER;
        }
        self
    }

    pub fn read(self) -> bool {
        self.events & PollEvent::READ > 0
    }

    pub fn write(self) -> bool {
        self.events & PollEvent::WRITE > 0
    }

    pub fn timer(self) -> bool {
        self.events & PollEvent::TIMER > 0
    }
}

pub trait EventPoller {
    fn register_fd(
        &mut self,
        fd: RawFd,
        events: PollEvent,
        handler: EventHandler,
    ) -> io::Result<()>;

    fn modify_events(
        &mut self,
        fd: RawFd,
        events: PollEvent,
        handler: EventHandler,
    ) -> io::Result<()>;

    fn unregister_fd(&mut self, fd: RawFd) -> io::Result<()>;

    fn register_oneshot_timer(
        &mut self,
        duration: Duration,
        data: *const (),
        handler: EventHandler,
    ) -> io::Result<usize>;

    fn poll(&mut self, timeout: Option<Duration>) -> io::Result<()>;
}

#[derive(Debug, Clone)]
pub struct MacPoller {
    kqueue: i32,
    fd_registry: HashMap<RawFd, EventData>,
    timer_registry: HashMap<usize, EventData>,
}

static TIMER_ID: AtomicUsize = AtomicUsize::new(0);
impl MacPoller {
    pub fn new() -> io::Result<Self> {
        let fd = unsafe { libc::kqueue() };

        if fd == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self {
                kqueue: fd,
                fd_registry: HashMap::new(),
                timer_registry: HashMap::new(),
            })
        }
    }

    fn kqueue_fd_call(&mut self, fd: RawFd, ev: Option<EventData>) -> io::Result<()> {
        let pe: &EventData;
        let flags: u16;
        if let Some(e) = ev {
            if let Some(r) = self.fd_registry.get(&fd) {
                pe = r;
            } else {
                self.fd_registry.insert(fd, e);
                pe = self.fd_registry.get(&fd).unwrap();
            }
            flags = libc::EV_ADD | libc::EV_ENABLE;
        } else if let Some(r) = self.fd_registry.get(&fd) {
            pe = r;
            flags = libc::EV_DELETE;
        } else {
            return Err(Error::new(io::ErrorKind::Other, "fd not registered"));
        }

        let p = pe as *const EventData as *mut c_void;
        let ev_read = || libc::kevent {
            ident: fd as libc::uintptr_t,
            filter: libc::EVFILT_READ,
            flags: flags,
            fflags: 0,
            data: 0,
            udata: p,
        };
        let ev_write = || libc::kevent {
            ident: fd as libc::uintptr_t,
            filter: libc::EVFILT_WRITE,
            flags: flags,
            fflags: 0,
            data: 0,
            udata: p,
        };

        let ev_read_only = [ev_read()];
        let ev_write_only = [ev_write()];
        let ev_read_write = [ev_read(), ev_write()];

        let ev: &[libc::kevent];
        if pe.events.read() && pe.events.write() {
            ev = &ev_read_write;
        } else if pe.events.read() {
            ev = &ev_read_only;
        } else if pe.events.write() {
            ev = &ev_write_only;
        } else {
            return Err(io::Error::new(io::ErrorKind::Other, "No events"));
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
        Ok(())
    }
}

impl EventPoller for MacPoller {
    fn register_fd(
        &mut self,
        fd: RawFd,
        events: PollEvent,
        handler: EventHandler,
    ) -> io::Result<()> {
        self.kqueue_fd_call(fd, Some(EventData::new(events, handler)))
    }

    fn modify_events(
        &mut self,
        fd: RawFd,
        events: PollEvent,
        handler: EventHandler,
    ) -> io::Result<()> {
        self.kqueue_fd_call(fd, Some(EventData::new(events, handler)))
    }

    fn unregister_fd(&mut self, fd: RawFd) -> io::Result<()> {
        self.kqueue_fd_call(fd, None)
    }

    fn register_oneshot_timer(
        &mut self,
        duration: Duration,
        data: *const (),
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
        self.timer_registry.insert(
            id,
            EventData {
                events: PollEvent { events: PollEvent::TIMER, data },
                handler,
            },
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

    fn poll(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        let mut events = [unsafe { std::mem::zeroed::<libc::kevent>() }; 16];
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
                let mut found = false;
                if let Some(t) = self.timer_registry.get(&id) {
                    // events is set to the timer id
                    let e = PollEvent{events: id, data: t.events.data};
                    t.handle(e);
                    found = true;
                }
                if (found) {
                    // oneshot, unregister
                    self.timer_registry.remove(&id);
                }
            } else {
                if let Some(t) = self.fd_registry.get(&(event.ident as RawFd)) {
                    let mut e = PollEvent::new();
                    if event.filter == libc::EVFILT_READ || event.flags & libc::EV_EOF > 0 {
                        e.set_read(true);
                    }
                    if event.filter == libc::EVFILT_READ || event.flags & libc::EV_EOF > 0 {
                        e.set_read(true);
                    }
                    // events is set to the timer id
                    t.handle(e);
                }
                
            }
            
        }

        Ok(())
    }
}
