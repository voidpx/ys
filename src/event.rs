use std::ffi::c_void;
use std::fmt::Debug;
use std::io::{self};
use std::os::fd::RawFd;
use std::sync::atomic::AtomicUsize;
use std::sync::LazyLock;
use std::time::Duration;

use libc::{EV_RECEIPT, intptr_t};

#[cfg(target_os = "macos")]
pub type Poller = MacPoller;

#[cfg(target_os = "macos")]
pub type EvManager = MacPoller;


#[derive(Clone, Copy)]
pub enum PollEvent {
    Read(Option<*const EventHandler>), // caller should ensure the life time of the event handler is as long as it's needed
    Write(Option<*const EventHandler>),
    Timer(usize),
}

#[derive(Clone, Copy)]
pub struct EventHandler {
    pub data: *const (),
    pub handler: fn(&EventHandler, PollEvent),
}

impl EventHandler {
    pub fn new(handler: fn(&EventHandler, PollEvent), data: *const ()) -> Self {
        EventHandler { data, handler }
    }
}

pub trait EventManager {
    fn register_fd(&self, fd: RawFd, events: &[PollEvent]) -> io::Result<()>;

    fn modify_events(&self, fd: RawFd, events: &[PollEvent]) -> io::Result<()>;

    fn unregister_fd(&self, fd: RawFd) -> io::Result<()>;

    fn register_oneshot_timer(
        &self,
        duration: Duration,
        handler: *const EventHandler,
    ) -> io::Result<usize>;
}

pub trait EventPoller {
    fn poll(&self, timeout: Option<Duration>) -> io::Result<()>;
}

#[derive(Debug)]
#[cfg(target_os = "macos")]
pub struct MacPoller {
    kqueue: i32,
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
            })
        }
    }

    fn kqueue_fd_call(
        &self,
        fd: RawFd,
        events: &[PollEvent],
    ) -> io::Result<()> {
        let create_ev = |flags, filter, data| {
            libc::kevent {
                ident: fd as libc::uintptr_t,
                filter: filter,
                flags: flags,
                fflags: 0,
                data: 0,
                udata: data,
            }
        };

        let mut ev = Vec::new();
        if events.is_empty() {
            ev.push(create_ev(libc::EV_DELETE | libc::EV_RECEIPT, libc::EVFILT_READ, 0 as *mut c_void));
            ev.push(create_ev(libc::EV_DELETE | libc::EV_RECEIPT, libc::EVFILT_WRITE, 0 as *mut c_void));
        } else {
            events.iter().for_each(|e| {
                let mut flags = libc::EV_ADD | libc::EV_RECEIPT;
                let filter: i16;
                let ptr;
                if matches!(e, PollEvent::Read(..)) {
                    filter = libc::EVFILT_READ;
                } else if matches!(e, PollEvent::Write(..))  {
                    filter = libc::EVFILT_WRITE;
                } else {
                    unreachable!()
                }
                match e {
                    PollEvent::Read(h) | PollEvent::Write(h) => {
                        if let Some(handler) = h {
                            flags |= libc::EV_ENABLE;
                            ptr = (*handler) as *const EventHandler as *mut c_void;
                        } else {
                            flags |= libc::EV_DISABLE;
                            ptr = 0 as *mut c_void;
                        }
                    }
                    _ => unreachable!()
                }
                ev.push(create_ev(flags, filter, ptr));
            });
        }
        
        let ev_data: &[libc::kevent] = &ev;
        let mut rct = Vec::with_capacity(ev_data.len());
        rct.resize(ev_data.len(), unsafe { std::mem::zeroed() });
        let receipts: &mut [libc::kevent] = &mut rct;
        let ret = unsafe {
            libc::kevent(
                self.kqueue,
                ev_data.as_ptr(),
                ev_data.len() as i32,
                receipts.as_mut_ptr(),
                receipts.len() as i32,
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
    fn register_fd(&self, fd: RawFd, events: &[PollEvent]) -> io::Result<()> {
        assert!(!events.is_empty());
        self.kqueue_fd_call(fd, events)
    }

    fn modify_events(&self, fd: RawFd, events: &[PollEvent]) -> io::Result<()> {
        assert!(!events.is_empty());
        self.kqueue_fd_call(fd, events)
    }

    fn unregister_fd(&self, fd: RawFd) -> io::Result<()> {
        self.kqueue_fd_call(fd, &[])
    }

    fn register_oneshot_timer(
        &self,
        duration: Duration,
        handler: *const EventHandler
    ) -> io::Result<usize> {
        let id = TIMER_ID.fetch_add(1, std::sync::atomic::Ordering::Acquire);
        let e = libc::kevent {
            ident: id as libc::uintptr_t,
            filter: libc::EVFILT_TIMER,
            flags: libc::EV_ADD | libc::EV_ENABLE | libc::EV_ONESHOT,
            fflags: libc::NOTE_NSECONDS,
            data: duration.as_nanos() as intptr_t,
            udata: handler as *mut c_void,
        };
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
    fn register_fd(&self, fd: RawFd, events: &[PollEvent]) -> io::Result<()> {
        (*self).register_fd(fd, events)
    }

    fn modify_events(&self, fd: RawFd, events: &[PollEvent]) -> io::Result<()> {
        (*self).modify_events(fd, events)
    }

    fn unregister_fd(&self, fd: RawFd) -> io::Result<()> {
        (*self).unregister_fd(fd)
    }

    fn register_oneshot_timer(
        &self,
        duration: Duration,
        handler: *const EventHandler,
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
            let h = unsafe {
                &*(event.udata as *const EventHandler)
            };
            if event.filter == libc::EVFILT_TIMER {
                let id = event.ident;
                let ev = PollEvent::Timer(id);
                (h.handler)(h, ev);
            } else{ 
                let ev;
                if event.filter == libc::EVFILT_READ || event.flags & libc::EV_EOF > 0 {
                    ev = PollEvent::Read(Some(h));
                } else if event.filter == libc::EVFILT_WRITE || event.flags & libc::EV_EOF > 0 {
                    ev = PollEvent::Write(Some(h));
                } else {
                    unreachable!(); //?   
                }
                (h.handler)(h, ev);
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
        let p = P { a: 0 };
        fn h(h:&EventHandler, _: PollEvent) {
                let r = unsafe { &mut *(h.data as *const P as *mut P) };
                println!("{}", r.a);
                r.a += 1;
                r.start_timer(h).unwrap();
            
        }
        let handler = EventHandler {
                        data: &p as *const P as *const (),
                        handler: h,
                    };

        impl P {
            fn start_timer(&self, handler: &EventHandler) -> io::Result<usize> {
                POLLER.register_oneshot_timer(
                    Duration::from_millis(100),
                    handler
                )
            }
        }
        p.start_timer(&handler).unwrap();

        thread::sleep(Duration::from_millis(500));
        assert!(p.a >= 4 && p.a <= 5);
    }
}
