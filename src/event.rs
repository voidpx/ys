use std::io;
use std::os::fd::RawFd;
use std::time::Duration;


#[derive(Clone, Copy, Debug)]
pub struct EventHandler {
    data: *const (),
    handle: fn(&EventHandler, &[PollEvent])
}

impl EventHandler {
    pub fn new(data: *const (), handle: fn(&EventHandler, &[PollEvent])) -> Self {
        Self {data, handle}
    }

    pub fn handle(&self, events: &[PollEvent]) {
        (self.handle)(self, events);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PollEvent {
    events: u32,

}

impl PollEvent {

    pub const READ: u32 = 0x01;
    pub const WRITE: u32 = 0x02;
    pub const TIMER: u32 = 0x04;

    pub fn new() -> Self {
        Self {events: 0}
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
    fn register_fd(&mut self,
        fd: RawFd,
        events: PollEvent,
        handler: Box<EventHandler>,
    );

    fn unregister_fd(&mut self,
        fd: RawFd,
    );

    fn register_timer(
        &mut self,
        duration: Duration,
        handler: Box<EventHandler>,
    ) -> io::Result<()>;

    fn unregister_timer(
        &mut self,
        handler: Box<EventHandler>,
    ) -> io::Result<()>;

    fn poll(
        &mut self,
        timeout: Option<Duration>,
    ) -> io::Result<()> ;

}

