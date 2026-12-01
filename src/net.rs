use std::{
    collections::HashMap, io::{self, Read, Write}, net::{SocketAddr, TcpListener, TcpStream}, os::fd::{AsRawFd, RawFd}, sync::{Arc, LazyLock, Mutex},
};

use ys_macros::{native_module, ys_type};

use crate::{
    argument_error,
    event::{EventHandler, EventManager, PollEvent, get_event_manager},
    io_error,
    module::*,
    native::NATIVE_MODULE_INTERPRETER,
    rt::{
        CallResult, VT_BYTEARRAY, VT_OPAQUE, Value, YsObject, YsObjectType,
        YsResult, check_least_args,
    },
    runtime_error,
    vm::YsVM,
    yr::WaitQueueNoLock,
};

struct TcpAcceptor {
    listener: Option<TcpListener>,
    lock: Mutex<()>,
    wq: WaitQueueNoLock,
}

impl TcpAcceptor {
    fn new(listener: TcpListener) -> Self {
        Self {
            listener: Some(listener),
            lock: Mutex::new(()),
            wq: WaitQueueNoLock::new(),
        }
    }
}

struct TcpSo {
    lock: Mutex<()>,
    stream: Option<TcpStream>,
    peer_addr: SocketAddr,
    wq: WaitQueueNoLock,
}

impl TcpSo {
    fn new(stream: TcpStream, peer_addr: SocketAddr) -> Self {
        Self {
            lock: Mutex::new(()),
            stream: Some(stream),
            peer_addr,
            wq: WaitQueueNoLock::new(),
        }
    }
}

#[ys_type(TcpSo, "TcpSocket")]
impl TcpSoType {
    const BUF_SIZ: usize = 1024;
    #[method]
    fn read(v: Value, args: &[Value]) -> YsResult<CallResult> {
        let t = v.get_heap_obj::<TcpSo>()?.get_object();
        if t.stream.is_none() {
            return Err(runtime_error!("Tcp socket was already closed"))
        }
        let stream = t.stream.as_mut().unwrap();
        let fd = stream.as_raw_fd();

        let buf = if args.len() > 0 {
            let ba = args[0].get_byte_array()?;
            if ba.capacity() == 0 { // provided buffer has no room
                return Err(argument_error!("TCP socket read: provided buffer has no room(len = 0)"));
            }
            ba.resize(ba.capacity(), 0);
            args[0].get()
        } else {
            let mut vec = Vec::with_capacity(Self::BUF_SIZ);
            vec.resize(Self::BUF_SIZ, 0);
            Value::byte_array(vec)
        };
        let b = buf.get_byte_array()?;

        let cleanup = || -> YsResult<()> {
            // unregister
            buf.put();
            get_event_manager().unregister_fd(fd).map_err(|e| io_error!("{}", e.to_string()))?;
            Ok(())
        };

        let _lock = t.lock.lock().unwrap();
        let r = stream.read(b);
        if let Err(e) = r {
            if e.kind() == io::ErrorKind::WouldBlock {
                buf.put(); // release the buffer
                t.wq.wait()?;
                let ev = PollEvent {
                    events: PollEvent::READ,
                };
                let _ = get_event_manager().modify_events(fd, ev);
                return Ok(CallResult::Restart);
            }
            // unregister
            let _ = cleanup();
            return Err(io_error!("{}", e.to_string()));
        }
        let len = r.unwrap();
        if len == 0 { // done
            cleanup()?;
            return Ok(CallResult::Return(None)); 
        }
        b.resize(len, 0);
        Ok(CallResult::Return(Some(buf)))
    }

    #[method]
    fn write(v: Value, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let t = v.get_heap_obj::<TcpSo>()?.get_object();
        if t.stream.is_none() {
            return Err(runtime_error!("Tcp socket was already closed"))
        }
        let stream = t.stream.as_mut().unwrap();
        let fd = stream.as_raw_fd();

        let buf: &[u8];
        if args[0].is(VT_BYTEARRAY) {
            buf = args[0].get_byte_array()?;
        } else if let Ok(s) = args[0].get_str() {
            buf = s.as_bytes();
        } else {
            return Err(io_error!("Invalid data to write to tcp connection: {}", args[0]));
        }

        let r = stream.write(buf);
        if let Err(e) = r {
            if e.kind() == io::ErrorKind::WouldBlock {
                let ev = PollEvent {
                    events: PollEvent::WRITE,
                };
                let _ = get_event_manager().modify_events(fd, ev);
                return Ok(CallResult::Restart);
            }
            let _ = get_event_manager().unregister_fd(fd).map_err(|e| io_error!("{}", e.to_string()));
            return Err(io_error!("Error writing to tcp connection: {}", e.to_string()));
        }
        Ok(CallResult::Return(Some(Value::int(r.unwrap() as i64))))
    }


    #[method("getPeerAddr")]
    fn get_peer_addr(v: Value, _: &[Value]) -> YsResult<CallResult> {
        let t = v.get_heap_obj::<TcpSo>()?.get_object();
        let a = t.peer_addr.ip().to_string();
        Ok(CallResult::Return(Some(Value::string(a))))
    }

    #[method("getPeerPort")]
    fn get_peer_port(v: Value, _: &[Value]) -> YsResult<CallResult> {
        let t = v.get_heap_obj::<TcpSo>()?.get_object();
        let p = t.peer_addr.port();
        Ok(CallResult::Return(Some(Value::int(p as i64))))
    }

    #[destructor]
    fn destructor(o: &mut YsObject<TcpSo>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<TcpSo>) };
        size_of_val(&*b)
    }
}

fn handle_read_event_wakeup(lock: &Mutex<()>, fd: RawFd, e: PollEvent, ev_reg: &PollEvent, wq: &mut WaitQueueNoLock) {
    if !e.read() {
        return;
    }
    let _l = lock.lock().unwrap();
    let mut reg_e = *ev_reg;
    if e.read() && reg_e.read() {
        reg_e.set_read(false);
    }
    if e.write() && reg_e.write() {
        reg_e.set_write(false);
    }
    let _ = get_event_manager().modify_events(fd, reg_e);
    wq.wakeup_one();
}

#[ys_type(TcpAcceptor, "TcpListener")]
impl TcpAcceptorType {
    #[method]
    fn accept(a: Value, _args: &[Value]) -> YsResult<CallResult> {
        let a = a.get_heap_obj::<TcpAcceptor>()?.get_object();
        if a.listener.is_none() {
            return Err(argument_error!("Tcp listener was already closed"));
        }
        let l = a.listener.as_ref().unwrap();
        let lfd = l.as_raw_fd();
        let so;
        {
            let _lock = a.lock.lock().unwrap();
            let r = l.accept();
            if let Err(e) = r {
                if e.kind() == io::ErrorKind::WouldBlock {
                    a.wq.wait()?;
                    let ev = PollEvent {
                        events: PollEvent::READ,
                    };
                    let _ = get_event_manager().modify_events(lfd, ev);
                    return Ok(CallResult::Restart);
                }
                // unregister
                get_event_manager().unregister_fd(l.as_raw_fd()).map_err(|e| io_error!("{}", e.to_string()))?;
                return Err(io_error!("{}", e.to_string()));
            }
            so = r.unwrap();
        }

        so.0.set_nonblocking(true)
            .map_err(|e| io_error!("{}", e.to_string()))?;

        let fd = so.0.as_raw_fd();

        let tso = TcpSo::new(so.0, so.1);
        let tsov = Value::new_heap_obj(tso, *TCPSOTYPE);
        let sobj = tsov.get_heap_obj::<TcpSo>()?.get_object();
        let ev = PollEvent {
            events: PollEvent::READ,
        };
        fn handler(h: &EventHandler, e: PollEvent, reg: &PollEvent) {
            let t = unsafe { &mut *(h.data as *mut TcpSo) };
            if let Some(s) = &t.stream {
                handle_read_event_wakeup(&t.lock, s.as_raw_fd(), e, reg, &mut t.wq);
            }
        }
        get_event_manager()
            .register_fd(
                fd,
                ev,
                EventHandler {
                    data: sobj as *const TcpSo as *const (),
                    handler,
                },
            )
            .map_err(|e| io_error!("{}", e.to_string()))?;

        Ok(CallResult::Return(Some(tsov)))
    }

    #[method("isClosed")]
    fn is_closed(a: Value, _: &[Value]) -> YsResult<CallResult> {
        let f = a.get_heap_obj::<TcpAcceptor>()?.get_object();
        Ok(CallResult::Return(Some(Value::bool(f.listener.is_none()))))
    }

    #[destructor]
    fn destructor(o: &mut YsObject<TcpAcceptor>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<TcpAcceptor>) };
        size_of_val(&*b)
    }
}

pub struct Tcp;

#[native_module]
impl Tcp {

    #[native("connect")]
    fn tcp_connect(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let addr = Self::get_so_addr(args)?;
        let so = TcpStream::connect(addr).map_err(|e| io_error!("{}", e.to_string()))?;
        let peer_addr = so.peer_addr().map_err(|e| io_error!("{}", e.to_string()))?;
        let fd = so.as_raw_fd();
        so.set_nonblocking(true).map_err(|e| io_error!("{}", e.to_string()))?;
        let tso = TcpSo::new(so, peer_addr);
        let tsov = Value::new_heap_obj(tso, *TCPSOTYPE);
        let sobj = tsov.get_heap_obj::<TcpSo>()?.get_object();
        let ev = PollEvent {
            events: PollEvent::READ,
        };
        
        fn handler(h: &EventHandler, e: PollEvent, reg: &PollEvent) {
            let t = unsafe { &mut *(h.data as *mut TcpSo) };
            if let Some(s) = &t.stream {
                handle_read_event_wakeup(&t.lock, s.as_raw_fd(), e, reg, &mut t.wq);
            }
        }
        get_event_manager()
            .register_fd(
                fd,
                ev,
                EventHandler {
                    data: sobj as *const TcpSo as *const (),
                    handler,
                },
            )
            .map_err(|e| io_error!("{}", e.to_string()))?;

        Ok(CallResult::Return(Some(tsov)))
    }

    fn get_so_addr(args: &[Value]) -> YsResult<String> {
         let addr;
        if args.len() == 1 {
            addr = args[0].get_str()?.to_string();
        } else if args.len() >= 2 {
            let host = args[0].get_str()?;
            let rp = args[1].get_int();
            let port: u16;
            if rp.is_err() {
                port = args[1]
                    .get_str()?
                    .parse::<u16>()
                    .map_err(|e| argument_error!("Invalid tcp port: {}", e.to_string()))?;
            } else {
                port = rp.unwrap() as u16;
            }
            addr = host.to_string() + ":" + port.to_string().as_str();
        } else {
            unreachable!();
        }
        return Ok(addr);
    }

    #[native("Listener")]
    fn tcp_listener(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let addr = Self::get_so_addr(args)?;
        let listener =
            TcpListener::bind(addr.as_str()).map_err(|e| io_error!("{}", e.to_string()))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| io_error!("{}", e.to_string()))?;
        let fd = listener.as_raw_fd();
        let acceptor = TcpAcceptor::new(listener);
        let obj = Value::new_heap_obj(acceptor, *TCPACCEPTORTYPE);
        let ar = obj.get_heap_obj::<TcpAcceptor>()?.get_object();
        let ev = PollEvent {
            events: PollEvent::READ,
        };

        fn handler(h: &EventHandler, e: PollEvent, reg: &PollEvent) {
            let a = unsafe { &mut *(h.data as *mut TcpAcceptor) };
            if let Some(l) = &a.listener {
                handle_read_event_wakeup(&a.lock, l.as_raw_fd(), e, reg, &mut a.wq);
            }
        }
        get_event_manager()
            .register_fd(
                fd,
                ev,
                EventHandler {
                    data: ar as *const TcpAcceptor as *const (),
                    handler
                },
            )
            .map_err(|e| io_error!("{}", e.to_string()))?;

        Ok(CallResult::Return(Some(obj)))
    }
}
