use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::io::{self, Error};
use std::mem::MaybeUninit;
use std::ops::Deref;
use std::os::fd::RawFd;
use std::os::raw::c_void;
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::AtomicUsize;
use std::time::Duration;
use std::fmt::Debug;

use libc::intptr_t;

use crate::error::YsError;
use crate::error::YsErrorKind::RuntimeError;
use crate::utility::Monitored;

#[cfg(target_os = "macos")]
pub type Poller = MacPoller;

#[cfg(target_os = "macos")]
pub type EvManager = MacPoller;

struct EventData {
    events: PollEvent,
    handler: Box<dyn FnMut(PollEvent)>
}

impl Debug for EventData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventData").field("events", &self.events).finish()
    }
}

type EventHandler = Box<dyn FnMut(PollEvent)>;

impl EventData {
    pub fn new(events: PollEvent, handler: EventHandler) -> Self {
        Self { events, handler }
    }

    pub fn handle(&mut self, events: PollEvent) {
        (self.handler)(events);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PollEvent {
    events: usize,
    pub data: *const (),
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

pub trait EventManager {
    fn register_fd<F>(
        &self,
        fd: RawFd,
        events: PollEvent,
        handler: F,
    ) -> io::Result<()>
    where F: FnMut(PollEvent) + 'static;

    fn modify_events<F>(
        &self,
        fd: RawFd,
        events: PollEvent,
        handler: F,
    ) -> io::Result<()>
    where F: FnMut(PollEvent) + 'static;

    fn unregister_fd(&self, fd: RawFd) -> io::Result<()>;

    fn register_oneshot_timer<F>(
        &self,
        duration: Duration,
        data: *const (),
        handler: F,
    ) -> io::Result<usize>
    where F: FnMut(PollEvent) + 'static;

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

    fn kqueue_fd_call(&self, fd: RawFd, ev: Option<EventData>) -> io::Result<()> {
        let pe: &EventData;
        let flags: u16;
        let registry = &mut *self.fd_registry.lock().unwrap();
        if let Some(e) = ev {
            if let Some(r) = registry.get(&fd) {
                pe = r;
            } else {
                registry.insert(fd, e);
                pe = registry.get(&fd).unwrap();
            }
            flags = libc::EV_ADD;
        } else if let Some(r) = registry.get(&fd) {
            pe = r;
            flags = libc::EV_DELETE;
        } else {
            return Err(Error::new(io::ErrorKind::Other, "fd not registered"));
        }

        let p = pe as *const EventData as *mut c_void;

        let create_ev = |ft:i16, fg:u16| libc::kevent {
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
        } else { // delete
            enable_fg = flags;
            disable_fg = flags;
        }

        let ev_read = create_ev(libc::EVFILT_READ, enable_fg);
        let dis_read = create_ev(libc::EVFILT_READ, disable_fg);
        
        let ev_write =create_ev(libc::EVFILT_WRITE, enable_fg);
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
        Ok(())
    }
}

impl EventManager for MacPoller {
    fn register_fd<F>(
        &self,
        fd: RawFd,
        events: PollEvent,
        handler: F,
    ) -> io::Result<()>
    where F: FnMut(PollEvent) + 'static
    {
        self.kqueue_fd_call(fd, Some(EventData::new(events, Box::new(handler))))
    }

    fn modify_events<F>(
        &self,
        fd: RawFd,
        events: PollEvent,
        handler: F,
    ) -> io::Result<()> 
    where F: FnMut(PollEvent) + 'static
    {
        self.kqueue_fd_call(fd, Some(EventData::new(events, Box::new(handler))))
    }

    fn unregister_fd(&self, fd: RawFd) -> io::Result<()> {
        self.kqueue_fd_call(fd, None)
    }

    fn register_oneshot_timer<F>(
        &self,
        duration: Duration,
        data: *const (),
        handler: F,
    ) -> io::Result<usize> 
    where F: FnMut(PollEvent) + 'static
    {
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
            EventData::new(PollEvent { events: PollEvent::TIMER, data }, Box::new(handler))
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

    fn register_fd<F>(
        &self,
        fd: RawFd,
        events: PollEvent,
        handler: F,
    ) -> io::Result<()>
    where F: FnMut(PollEvent) + 'static {
        (*self).register_fd(fd, events, handler)
    }

    fn modify_events<F>(
        &self,
        fd: RawFd,
        events: PollEvent,
        handler: F,
    ) -> io::Result<()>
    where F: FnMut(PollEvent) + 'static {
        (*self).modify_events(fd, events, handler)
    }

    fn unregister_fd(&self, fd: RawFd) -> io::Result<()> {
        (*self).unregister_fd(fd)
    }

    fn register_oneshot_timer<F>(
        &self,
        duration: Duration,
        data: *const (),
        handler: F,
    ) -> io::Result<usize>
    where F: FnMut(PollEvent) + 'static {
        (*self).register_oneshot_timer(duration, data, handler)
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
                let mut e ={
                    let reg = &mut *self.timer_registry.lock().unwrap();
                    if let Some(t) = reg.get_mut(&id) {
                        reg.remove(&id)
                    } else {
                        None
                    }
                };
                if let Some(ev) = &mut e {
                    // events is set to the timer id
                    ev.handle(PollEvent{events: id, data: ev.events.data});
                }
            } else {
                let reg = &mut *&mut self.fd_registry.lock().unwrap();
                if let Some(t) = reg.get_mut(&(event.ident as RawFd)) {
                    let mut e = PollEvent::new();
                    if event.filter == libc::EVFILT_READ || event.flags & libc::EV_EOF > 0 {
                        e.set_read(true);
                        e.set_write(true);
                    }
                    if event.filter == libc::EVFILT_READ || event.flags & libc::EV_EOF > 0 {
                        e.set_read(true);
                        e.set_write(true);
                    }
                    // events is set to the timer id
                    t.handle(e);
                }
                
            }
            
        }

        Ok(())
    }
}

static POLLER: LazyLock<Poller> =  LazyLock::new(|| Poller::new().unwrap());

pub fn get_event_manager() -> &'static impl EventManager {
    &*POLLER
}

pub fn start_event_poller<F>(mut poll_runner: F)
    where F: FnMut(Box<dyn FnMut() + Send>),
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
            fn start_timer(&self)
                -> io::Result<usize> 
                {
                    POLLER.register_oneshot_timer(Duration::from_secs(1), 
                        self as *const P as *const (), |e|{
                            let r = unsafe {
                                 &mut *(e.data as *const P as *mut P)
                            };
                            println!("{}", r.a);
                            r.a += 1;
                            r.start_timer().unwrap();
                        })
            }
        }
        let p = P{a: 0};
        p.start_timer().unwrap();
        
        thread::sleep(Duration::from_secs(60));
    }

}