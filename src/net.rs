use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket},
    os::fd::{AsRawFd, RawFd},
    sync::{Arc, LazyLock, Mutex},
};

use ys_macros::{native_module, ys_type};

use crate::{
    argument_error, event::{EventHandler, EventManager, PollEvent, get_event_manager}, io_error, module::*, native::NATIVE_MODULE_INTERPRETER, rt::{
        CallResult, VT_BYTEARRAY, VT_OPAQUE, Value, YsObject, YsObjectType, YsResult,
        check_least_args,
    }, runtime_error, utility::do_on_err, vm::YsVM, yr::WaitQueueNoLock,
};

#[ys_type(SocketAddr, "SockAddr")]
impl SockAddrType {
    #[method("getIpAddr")]
    fn get_ip(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let a = this.get_heap_obj::<SocketAddr>()?.get_object();
        let s = a.ip().to_string();
        Ok(CallResult::Return(Some(Value::string(s))))
    }

    #[method("getPort")]
    fn get_port(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let a = this.get_heap_obj::<SocketAddr>()?.get_object();
        let s = a.port();
        Ok(CallResult::Return(Some(Value::int(s as i64))))
    }

    #[destructor]
    fn destructor(o: &mut YsObject<SocketAddr>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<SocketAddr>) };
        size_of_val(&*b)
    }

    #[method("toString")]
    fn to_string(this: Value, _args: &[Value]) -> YsResult<CallResult> {
        let a = this.get_heap_obj::<SocketAddr>()?.get_object();
        let port = a.port();
        let addr = a.ip().to_string() + ":" + &port.to_string();
        Ok(CallResult::Return(Some(Value::string(addr))))
    }
}

struct TcpAcceptor {
    listener: Option<TcpListener>,
    event_handler: Option<EventHandler>,
    lock: Mutex<()>,
    wq: WaitQueueNoLock,
}

impl TcpAcceptor {
    fn new(listener: TcpListener) -> YsResult<Value> {
        listener
            .set_nonblocking(true)
            .map_err(|e| io_error!("{}", e.to_string()))?;
        let a = Self {
            listener: Some(listener),
            event_handler: None,
            lock: Mutex::new(()),
            wq: WaitQueueNoLock::new(),
        };

        let obj = Value::new_heap_obj(a, *TCPACCEPTORTYPE);
        let ar = obj.get_heap_obj::<TcpAcceptor>()?.get_object();
        do_on_err(
            || ar.register_accept_event(),
            || {
                obj.put();
            },
        )?;
        Ok(obj)
    }

    fn register_accept_event(&mut self) -> YsResult<()> {
        if self.listener.is_none() {
            return Err(io_error!("Tcp listener was already closed"));
        }
        let l = self.listener.as_ref().unwrap();
        let handler = EventHandler::new(Self::handler, self as *const TcpAcceptor as *const ());
        self.event_handler = Some(handler);
        let ev = PollEvent::Read(Some(self.event_handler.as_ref().unwrap()));
        get_event_manager()
            .register_fd(l.as_raw_fd(), &[ev])
            .map_err(|e| io_error!("{}", e.to_string()))?;
        Ok(())
    }

    fn handler(h: &EventHandler, e: PollEvent) {
        let a = unsafe { &mut *(h.data as *mut TcpAcceptor) };
        if let Some(l) = &a.listener {
            handle_event_wakeup(&a.lock, l.as_raw_fd(), e, &mut a.wq);
        }
    }

    fn enable_accept(&self, enable: bool) -> YsResult<()> {
        if let Some(l) = &self.listener {
            let ev = PollEvent::Read(if enable {
                Some(self.event_handler.as_ref().unwrap())
            } else {
                None
            });
            get_event_manager()
                .modify_events(l.as_raw_fd(), &[ev])
                .map_err(|e| io_error!("{}", e.to_string()))?;
        }
        Ok(())
    }

    fn close(&mut self) {
        if let Some(l) = self.listener.take() {
            _ = get_event_manager().unregister_fd(l.as_raw_fd());
        }
        self.event_handler.take();
    }
}

struct TcpSo {
    lock: Mutex<()>,
    stream: Option<TcpStream>,
    event_handler: Option<EventHandler>,
    peer_addr: SocketAddr,
    wq: WaitQueueNoLock,
}

impl TcpSo {
    fn new(stream: TcpStream, peer_addr: SocketAddr) -> YsResult<Value> {
        stream
            .set_nonblocking(true)
            .map_err(|e| io_error!("{}", e.to_string()))?;
        let t = Self {
            lock: Mutex::new(()),
            stream: Some(stream),
            event_handler: None,
            peer_addr,
            wq: WaitQueueNoLock::new(),
        };
        let obj = Value::new_heap_obj(t, *TCPSOTYPE);
        let s = obj.get_heap_obj::<TcpSo>()?.get_object();
        do_on_err(
            || s.register_event(true),
            || {
                obj.put();
            },
        )?;
        Ok(obj)
    }

    fn handler(h: &EventHandler, e: PollEvent) {
        let a = unsafe { &mut *(h.data as *mut TcpSo) };
        if let Some(s) = &a.stream {
            handle_event_wakeup(&a.lock, s.as_raw_fd(), e, &mut a.wq);
        }
    }

    fn close(&mut self) {
        if let Some(s) = self.stream.take() {
            _ = get_event_manager().unregister_fd(s.as_raw_fd());
            self.event_handler.take();
        }
    }

    fn register_event(&mut self, rw: bool) -> YsResult<()> {
        if self.stream.is_none() {
            return Err(io_error!("Tcp listener was already closed"));
        }
        let s = self.stream.as_ref().unwrap();
        let handler = EventHandler::new(Self::handler, self as *const TcpSo as *const ());
        self.event_handler = Some(handler);
        let ev = if rw {
            PollEvent::Read(Some(self.event_handler.as_ref().unwrap()))
        } else {
            PollEvent::Write(Some(self.event_handler.as_ref().unwrap()))
        };
        get_event_manager()
            .register_fd(s.as_raw_fd(), &[ev])
            .map_err(|e| io_error!("{}", e.to_string()))?;
        Ok(())
    }

    fn enable_event(&self, rw: bool, enable: bool) -> YsResult<()> {
        if let Some(s) = &self.stream {
            let ev = if rw {
                PollEvent::Read(if enable {
                    Some(self.event_handler.as_ref().unwrap())
                } else {
                    None
                })
            } else {
                PollEvent::Write(if enable {
                    Some(self.event_handler.as_ref().unwrap())
                } else {
                    None
                })
            };
            get_event_manager()
                .modify_events(s.as_raw_fd(), &[ev])
                .map_err(|e| io_error!("{}", e.to_string()))?;
        }
        Ok(())
    }
}

#[ys_type(TcpSo, "TcpSocket")]
impl TcpSoType {
    const BUF_SIZ: usize = 1024;
    #[method]
    fn read(v: Value, args: &[Value]) -> YsResult<CallResult> {
        let t = v.get_heap_obj::<TcpSo>()?.get_object();
        if t.stream.is_none() {
            return Err(io_error!("TCP socket was already closed"));
        }
        let stream = t.stream.as_mut().unwrap();

        let buf = if args.len() > 0 {
            let ba = args[0].get_byte_array()?;
            if ba.capacity() == 0 {
                // provided buffer has no room
                return Err(argument_error!(
                    "TCP socket read: provided buffer has no room(len = 0)"
                ));
            }
            ba.resize(ba.capacity(), 0);
            args[0].get()
        } else {
            let mut vec = Vec::with_capacity(Self::BUF_SIZ);
            vec.resize(Self::BUF_SIZ, 0);
            Value::byte_array(vec)
        };
        let b = buf.get_byte_array()?;

        let ret = {
            let _lock = t.lock.lock().unwrap();
            let r = stream.read(b);
            if let Err(e) = r {
                if e.kind() == io::ErrorKind::WouldBlock {
                    buf.put(); // release the buffer
                    t.wq.wait()?;
                    t.enable_event(true, true)?;
                    return Ok(CallResult::Restart);
                }
                Err(io_error!("{}", e.to_string()))
            } else {
                Ok(r.unwrap())
            }
        };
        let cleanup = |a: &mut TcpSo| {
            buf.put();
            a.close();
        };
        if let Err(e) = ret {
            cleanup(t);
            return Err(e);
        }
        let len = ret.unwrap();
        if len == 0 {
            // done
            cleanup(t);
            return Ok(CallResult::Return(None));
        }
        b.resize(len, 0);
        Ok(CallResult::Return(Some(buf)))
    }

    #[method]
    fn close(v: Value, _args: &[Value]) -> YsResult<CallResult> {
        let t = v.get_heap_obj::<TcpSo>()?.get_object();
        t.close();
        Ok(CallResult::Return(None))
    }

    #[method("isClosed")]
    fn is_closed(a: Value, _: &[Value]) -> YsResult<CallResult> {
        let f = a.get_heap_obj::<TcpSo>()?.get_object();
        Ok(CallResult::Return(Some(Value::bool(f.stream.is_none()))))
    }

    #[method]
    fn write(v: Value, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let t = v.get_heap_obj::<TcpSo>()?.get_object();
        if t.stream.is_none() {
            return Err(io_error!("TCP socket was already closed"));
        }

        let buf: &[u8];
        if args[0].is(VT_BYTEARRAY) {
            buf = args[0].get_byte_array()?;
        } else if let Ok(s) = args[0].get_str() {
            buf = s.as_bytes();
        } else {
            return Err(io_error!(
                "Invalid data to write to tcp connection: {}",
                args[0]
            ));
        }

        let stream = t.stream.as_mut().unwrap();
        let ret = {
            let _lock = t.lock.lock().unwrap();
            let r = stream.write(buf);
            if let Err(e) = r {
                if e.kind() == io::ErrorKind::WouldBlock {
                    t.wq.wait()?;
                    t.enable_event(false, true)?;
                    return Ok(CallResult::Restart);
                }
                Err(io_error!(
                    "Error writing to tcp connection: {}",
                    e.to_string()
                ))
            } else {
                Ok(r.unwrap())
            }
        };
        if let Err(e) = ret {
            t.close();
            return Err(e);
        }
        let len = ret.unwrap();
        Ok(CallResult::Return(Some(Value::int(len as i64))))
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
        let o = b.get_object();
        o.close();
        size_of_val(&*b)
    }
}

fn handle_event_wakeup(lock: &Mutex<()>, fd: RawFd, e: PollEvent, wq: &mut WaitQueueNoLock) {
    let _l = lock.lock().unwrap();
    let ne = match e {
        PollEvent::Read(..) => PollEvent::Read(None),
        PollEvent::Write(..) => PollEvent::Write(None),
        _ => unreachable!(),
    };
    let _ = get_event_manager().modify_events(fd, &[ne]);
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
        let ret = {
            let _lock = a.lock.lock().unwrap();
            let r = l.accept();
            if let Err(e) = r {
                if e.kind() == io::ErrorKind::WouldBlock {
                    a.wq.wait()?;
                    a.enable_accept(true)?;
                    return Ok(CallResult::Restart);
                }
                // other error: unregister
                Err(io_error!("{}", e.to_string()))
            } else {
                Ok(r.unwrap())
            }
        };
        if let Err(e) = ret {
            a.close();
            return Err(e);
        }
        let so = ret.unwrap();
        let tso = TcpSo::new(so.0, so.1)?;
        Ok(CallResult::Return(Some(tso)))
    }

    #[method("isClosed")]
    fn is_closed(a: Value, _: &[Value]) -> YsResult<CallResult> {
        let f = a.get_heap_obj::<TcpAcceptor>()?.get_object();
        Ok(CallResult::Return(Some(Value::bool(f.listener.is_none()))))
    }

    #[destructor]
    fn destructor(o: &mut YsObject<TcpAcceptor>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<TcpAcceptor>) };
        let o = b.get_object();
        o.close();
        size_of_val(&*b)
    }
}

fn get_so_addr(args: &[Value]) -> YsResult<String> {
    check_least_args(args, 1)?;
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

fn resolve_addr_from_string(addr: &str) -> YsResult<SocketAddr> {
    let mut a = addr
        .to_socket_addrs()
        .map_err(|e| argument_error!("{}", e.to_string()))?;
    let i = a
        .next()
        .ok_or_else(|| argument_error!("Invalid address: {}", addr))?;
    Ok(i)
}

fn new_sock_addr(args: &[Value]) -> YsResult<Value> {
    check_least_args(args, 1)?;
    let addr = get_so_addr(args)?;
    let a: SocketAddr = resolve_addr_from_string(&addr)?;
    let v = Value::new_heap_obj(a, *SOCKADDRTYPE);
    Ok(v)
}

fn resolve_sock_addr(args: &[Value]) -> YsResult<SocketAddr> {
    check_least_args(args, 1)?;
    let addr: SocketAddr = if args[0].get_obj_type()?.is_same_as(&*SOCKADDRTYPE) {
        let a = args[0].get_heap_obj::<SocketAddr>()?.get_object();
        *a
    } else {
        resolve_addr_from_string(&get_so_addr(args)?)?
    };
    Ok(addr)
}

pub struct Net;

#[native_module]
impl Net {
    
    #[native("SocketAddr")]
    fn new_sock_addr(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        Ok(CallResult::Return(Some(new_sock_addr(args)?)))
    }
}


pub struct Tcp;

#[native_module("net.tcp")]
impl Tcp {

    #[native("connect")]
    fn tcp_connect(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let addr: SocketAddr = resolve_sock_addr(args)?;
        let so = TcpStream::connect(addr).map_err(|e| io_error!("{}", e.to_string()))?;
        let peer_addr = so.peer_addr().map_err(|e| io_error!("{}", e.to_string()))?;
        let tso = TcpSo::new(so, peer_addr)?;
        Ok(CallResult::Return(Some(tso)))
    }

    #[native("Listener")]
    fn tcp_listener(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let addr: SocketAddr = resolve_sock_addr(args)?;
        let listener = TcpListener::bind(addr).map_err(|e| io_error!("{}", e.to_string()))?;

        let a = TcpAcceptor::new(listener)?;
        Ok(CallResult::Return(Some(a)))
    }
}

struct UdpSo {
    so: Option<UdpSocket>,
    eh: Option<EventHandler>,
    lock: Mutex<()>,
    wq: WaitQueueNoLock,
}

impl UdpSo {
    fn new(so: UdpSocket) -> YsResult<Value> {
        so.set_nonblocking(true)
            .map_err(|e| io_error!("{}", e.to_string()))?;
        let t = Self {
            lock: Mutex::new(()),
            so: Some(so),
            eh: None,
            wq: WaitQueueNoLock::new(),
        };
        let obj = Value::new_heap_obj(t, *UDPSOTYPE);
        let s = obj.get_heap_obj::<UdpSo>()?.get_object();
        do_on_err(
            || s.register_event(true),
            || {
                obj.put();
            },
        )?;
        Ok(obj)
    }

    fn handler(h: &EventHandler, e: PollEvent) {
        let a = unsafe { &mut *(h.data as *mut UdpSo) };
        if let Some(s) = &a.so {
            handle_event_wakeup(&a.lock, s.as_raw_fd(), e, &mut a.wq);
        }
    }

    fn close(&mut self) {
        if let Some(s) = self.so.take() {
            _ = get_event_manager().unregister_fd(s.as_raw_fd());
            self.eh.take();
        }
    }

    fn register_event(&mut self, rw: bool) -> YsResult<()> {
        if self.so.is_none() {
            return Err(io_error!("Tcp listener was already closed"));
        }
        let s = self.so.as_ref().unwrap();
        let handler = EventHandler::new(Self::handler, self as *const UdpSo as *const ());
        self.eh = Some(handler);
        let ev = if rw {
            PollEvent::Read(Some(self.eh.as_ref().unwrap()))
        } else {
            PollEvent::Write(Some(self.eh.as_ref().unwrap()))
        };
        get_event_manager()
            .register_fd(s.as_raw_fd(), &[ev])
            .map_err(|e| io_error!("{}", e.to_string()))?;
        Ok(())
    }

    fn enable_event(&self, rw: bool, enable: bool) -> YsResult<()> {
        if let Some(s) = &self.so {
            let ev = if rw {
                PollEvent::Read(if enable {
                    Some(self.eh.as_ref().unwrap())
                } else {
                    None
                })
            } else {
                PollEvent::Write(if enable {
                    Some(self.eh.as_ref().unwrap())
                } else {
                    None
                })
            };
            get_event_manager()
                .modify_events(s.as_raw_fd(), &[ev])
                .map_err(|e| io_error!("{}", e.to_string()))?;
        }
        Ok(())
    }
}

#[ys_type(UdpSo, "UdpSocket")]
impl UdpSoType {
    const BUF_SIZ: usize = 1024;
    
    #[method]
    fn recv(v: Value, args: &[Value]) -> YsResult<CallResult> {
        let r = Self::recv_from(v, args)?;
        match r {
            CallResult::Return(ret) => {
                if let Some(a) = ret {
                    let arr = a.get_array()?;
                    let b = arr[0];
                    arr[0] = Value::null();
                    a.put(); // release
                    return Ok(CallResult::Return(Some(b)));
                }
            }
            _ => {}
        }
        Ok(r)
    }

    #[method("recvFrom")]
    fn recv_from(v: Value, args: &[Value]) -> YsResult<CallResult> {
        let t = v.get_heap_obj::<UdpSo>()?.get_object();
        if t.so.is_none() {
            return Err(io_error!("UDP socket was already closed"));
        }
        let s = t.so.as_mut().unwrap();

        let buf = if args.len() > 0 {
            let ba = args[0].get_byte_array()?;
            if ba.capacity() == 0 {
                // provided buffer has no room
                return Err(argument_error!(
                    "UDP socket recv: provided buffer has no room(len = 0)"
                ));
            }
            ba.resize(ba.capacity(), 0);
            args[0].get()
        } else {
            let mut vec = Vec::with_capacity(Self::BUF_SIZ);
            vec.resize(Self::BUF_SIZ, 0);
            Value::byte_array(vec)
        };
        let b = buf.get_byte_array()?;

        let ret = {
            let _lock = t.lock.lock().unwrap();
            let r = s.recv_from(b);
            if let Err(e) = r {
                if e.kind() == io::ErrorKind::WouldBlock {
                    buf.put(); // release the buffer
                    t.wq.wait()?;
                    t.enable_event(true, true)?;
                    return Ok(CallResult::Restart);
                }
                Err(io_error!("{}", e.to_string()))
            } else {
                Ok(r.unwrap())
            }
        };
        let cleanup = |a: &mut UdpSo| {
            buf.put();
            a.close();
        };
        if let Err(e) = ret {
            cleanup(t);
            return Err(e);
        }
        let (len, a) = ret.unwrap();
        if len == 0 {
            // done
            cleanup(t);
            return Ok(CallResult::Return(None));
        }
        b.resize(len, 0);

        let peer_addr = Value::new_heap_obj(a, *SOCKADDRTYPE);
        let arr = vec![buf, peer_addr];
        Ok(CallResult::Return(Some(Value::array(arr))))
    }

    #[method]
    fn close(v: Value, _args: &[Value]) -> YsResult<CallResult> {
        let t = v.get_heap_obj::<UdpSo>()?.get_object();
        t.close();
        Ok(CallResult::Return(None))
    }

    #[method("isClosed")]
    fn is_closed(a: Value, _: &[Value]) -> YsResult<CallResult> {
        let f = a.get_heap_obj::<UdpSo>()?.get_object();
        Ok(CallResult::Return(Some(Value::bool(f.so.is_none()))))
    }

    #[method("connect")]
    fn connect(this: Value, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let so = this.get_heap_obj::<UdpSo>()?.get_object();
        let s = so.so.as_ref().ok_or_else(|| runtime_error!("bind() must be called first before calling connect()"))?;
        let addr: SocketAddr = resolve_sock_addr(args)?;
        s.connect(addr).map_err(|e| io_error!("{}", e.to_string()))?;
        Ok(CallResult::Return(None))
    }

    #[method("send")]
    fn send(v: Value, args: &[Value]) -> YsResult<CallResult> {
        Self::__send(v, args, |s, b| s.send(b))
    }

    #[method("sendTo")]
    fn send_to(v: Value, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 2)?;
        let addr: SocketAddr = resolve_sock_addr(&args[1..])?;
        Self::__send(v, args, |s, b| s.send_to(b, addr))
    }

    fn __send<S>(v: Value, args: &[Value], send: S) -> YsResult<CallResult>
    where
        S: FnOnce(&UdpSocket, &[u8]) -> io::Result<usize>,
    {
        check_least_args(args, 1)?;
        let t = v.get_heap_obj::<UdpSo>()?.get_object();
        if t.so.is_none() {
            return Err(io_error!("UDP socket was already closed"));
        }

        let buf: &[u8];
        if args[0].is(VT_BYTEARRAY) {
            buf = args[0].get_byte_array()?;
        } else if let Ok(s) = args[0].get_str() {
            buf = s.as_bytes();
        } else {
            return Err(io_error!(
                "Invalid data to write to UDP connection: {}",
                args[0]
            ));
        }

        let s = t.so.as_mut().unwrap();
        let ret = {
            let _lock = t.lock.lock().unwrap();
            let r = send(s, buf);
            if let Err(e) = r {
                if e.kind() == io::ErrorKind::WouldBlock {
                    t.wq.wait()?;
                    t.enable_event(false, true)?;
                    return Ok(CallResult::Restart);
                }

                // for UDP, write error doesn't cause the socket to be closed
                return Err(io_error!(
                    "Error writing to UDP connection: {}",
                    e.to_string()
                ))
            } else {
                Ok(r.unwrap())
            }
        };
        if let Err(e) = ret {
            t.close();
            return Err(e);
        }
        let len = ret.unwrap();
        Ok(CallResult::Return(Some(Value::int(len as i64))))
    }

    #[destructor]
    fn destructor(o: &mut YsObject<UdpSo>) -> usize {
        let b = unsafe { Box::from_raw(o as *mut YsObject<UdpSo>) };
        let o = b.get_object();
        o.close();
        size_of_val(&*b)
    }
}

pub struct Udp;

#[native_module("net.udp")]
impl Udp {

    #[native("bind")]
    fn bind(_: Arc<YsVM>, args: &[Value]) -> YsResult<CallResult> {
        check_least_args(args, 1)?;
        let addr: SocketAddr = resolve_sock_addr(args)?;
        let s = UdpSocket::bind(addr).map_err(|e| io_error!("{}", e.to_string()))?;
        let v = UdpSo::new(s)?;
        Ok(CallResult::Return(Some(v)))
    }
}
