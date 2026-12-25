// Phase3 拆分：自 src/desktop.rs 機械搬移（原 mod dbus），行為不變。
use super::*;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    Double(f64),
    Str(String),
    ObjPath(String),
    Sig(String),
    Array(Vec<Value>),
    Struct(Vec<Value>),
    Variant(Box<Value>, String),
}

#[derive(Clone, Debug, PartialEq)]
enum Type {
    Byte, Bool, I16, U16, I32, U32, I64, U64, Double,
    Str, ObjPath, Sig, Variant,
    Array(Box<Type>),
    Struct(Vec<Type>),
    DictEntry(Box<Type>, Box<Type>),
}

fn parse_sig(sig: &str) -> Result<Vec<Type>, String> {
    let bytes: Vec<char> = sig.chars().collect();
    let mut pos = 0;
    let mut out = Vec::new();
    while pos < bytes.len() {
        out.push(parse_type(&bytes, &mut pos)?);
    }
    Ok(out)
}

fn parse_type(b: &[char], pos: &mut usize) -> Result<Type, String> {
    let c = *b.get(*pos).ok_or("signature truncated")?;
    *pos += 1;
    Ok(match c {
        'y' => Type::Byte,
        'b' => Type::Bool,
        'n' => Type::I16,
        'q' => Type::U16,
        'i' => Type::I32,
        'u' => Type::U32,
        'x' => Type::I64,
        't' => Type::U64,
        'd' => Type::Double,
        's' => Type::Str,
        'o' => Type::ObjPath,
        'g' => Type::Sig,
        'v' => Type::Variant,
        'a' => {
            if b.get(*pos) == Some(&'{') {
                *pos += 1;
                let k = parse_type(b, pos)?;
                let v = parse_type(b, pos)?;
                if b.get(*pos) != Some(&'}') { return Err("dict entry missing }".into()); }
                *pos += 1;
                Type::Array(Box::new(Type::DictEntry(Box::new(k), Box::new(v))))
            } else {
                Type::Array(Box::new(parse_type(b, pos)?))
            }
        }
        '(' => {
            let mut fields = Vec::new();
            while b.get(*pos) != Some(&')') {
                fields.push(parse_type(b, pos)?);
            }
            *pos += 1;
            Type::Struct(fields)
        }
        '{' => {
            let k = parse_type(b, pos)?;
            let v = parse_type(b, pos)?;
            if b.get(*pos) != Some(&'}') { return Err("dict entry missing }".into()); }
            *pos += 1;
            Type::DictEntry(Box::new(k), Box::new(v))
        }
        other => return Err(format!("unsupported signature char {}", other)),
    })
}

fn alignment(t: &Type) -> usize {
    match t {
        Type::Byte | Type::Sig => 1,
        Type::I16 | Type::U16 => 2,
        Type::Bool | Type::I32 | Type::U32 | Type::Str | Type::ObjPath | Type::Array(_) => 4,
        Type::I64 | Type::U64 | Type::Double | Type::Struct(_) | Type::DictEntry(..) => 8,
        Type::Variant => 1,
    }
}

fn pad(buf: &mut Vec<u8>, align: usize) {
    while buf.len() % align != 0 {
        buf.push(0);
    }
}

pub(super) fn marshal(values: &[Value], sig: &str) -> Result<Vec<u8>, String> {
    let types = parse_sig(sig)?;
    if types.len() != values.len() {
        return Err(format!("marshal arity {} vs sig {}", values.len(), sig));
    }
    let mut buf = Vec::new();
    for (v, t) in values.iter().zip(types.iter()) {
        marshal_one(v, t, &mut buf)?;
    }
    Ok(buf)
}

fn marshal_one(v: &Value, t: &Type, buf: &mut Vec<u8>) -> Result<(), String> {
    match (v, t) {
        (Value::Byte(n), Type::Byte) => buf.push(*n),
        (Value::Bool(b), Type::Bool) => {
            pad(buf, 4);
            buf.extend_from_slice(&(*b as u32).to_le_bytes());
        }
        (Value::I32(n), Type::I32) => { pad(buf, 4); buf.extend_from_slice(&n.to_le_bytes()); }
        (Value::I32(n), Type::I16) => { pad(buf, 2); buf.extend_from_slice(&(*n as i16).to_le_bytes()); }
        (Value::U32(n), Type::U32) => { pad(buf, 4); buf.extend_from_slice(&n.to_le_bytes()); }
        (Value::U32(n), Type::U16) => { pad(buf, 2); buf.extend_from_slice(&(*n as u16).to_le_bytes()); }
        (Value::I64(n), Type::I64) => { pad(buf, 8); buf.extend_from_slice(&n.to_le_bytes()); }
        (Value::U64(n), Type::U64) => { pad(buf, 8); buf.extend_from_slice(&n.to_le_bytes()); }
        (Value::Double(n), Type::Double) => { pad(buf, 8); buf.extend_from_slice(&n.to_le_bytes()); }
        (Value::Str(s), Type::Str) | (Value::ObjPath(s), Type::ObjPath) => {
            pad(buf, 4);
            buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
            buf.extend_from_slice(s.as_bytes());
            buf.push(0);
        }
        (Value::Sig(s), Type::Sig) => {
            buf.push(s.len() as u8);
            buf.extend_from_slice(s.as_bytes());
            buf.push(0);
        }
        (Value::Array(items), Type::Array(elem)) => {
            pad(buf, 4);
            let len_pos = buf.len();
            buf.extend_from_slice(&[0, 0, 0, 0]);
            pad(buf, alignment(elem));
            let start = buf.len();
            for item in items {
                marshal_one(item, elem, buf)?;
            }
            let len = (buf.len() - start) as u32;
            buf[len_pos..len_pos + 4].copy_from_slice(&len.to_le_bytes());
        }
        (Value::Struct(fields), Type::Struct(_)) | (Value::Struct(fields), Type::DictEntry(..)) => {
            pad(buf, 8);
            let types: Vec<Type> = match t {
                Type::Struct(ts) => ts.clone(),
                Type::DictEntry(k, v) => vec![(**k).clone(), (**v).clone()],
                _ => unreachable!(),
            };
            if fields.len() != types.len() {
                return Err("struct arity mismatch".into());
            }
            for (f, ft) in fields.iter().zip(types.iter()) {
                marshal_one(f, ft, buf)?;
            }
        }
        (Value::Variant(inner, inner_sig), Type::Variant) => {
            marshal_one(&Value::Sig(inner_sig.clone()), &Type::Sig, buf)?;
            let inner_types = parse_sig(inner_sig)?;
            if inner_types.len() != 1 {
                return Err("variant must hold exactly one type".into());
            }
            marshal_one(inner, &inner_types[0], buf)?;
        }
        _ => return Err(format!("marshal type mismatch {:?} vs {:?}", v, t)),
    }
    Ok(())
}

pub(super) fn unmarshal(buf: &[u8], sig: &str) -> Result<Vec<Value>, String> {
    let types = parse_sig(sig)?;
    let mut pos = 0usize;
    let mut out = Vec::new();
    for t in &types {
        out.push(unmarshal_one(buf, &mut pos, t)?);
    }
    Ok(out)
}

fn skip_pad(buf: &[u8], pos: &mut usize, align: usize) -> Result<(), String> {
    while *pos % align != 0 {
        *pos += 1;
        if *pos > buf.len() { return Err("unmarshal overrun (pad)".into()); }
    }
    Ok(())
}

fn take<'a>(buf: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], String> {
    if *pos + n > buf.len() { return Err("unmarshal overrun".into()); }
    let s = &buf[*pos..*pos + n];
    *pos += n;
    Ok(s)
}

fn unmarshal_one(buf: &[u8], pos: &mut usize, t: &Type) -> Result<Value, String> {
    Ok(match t {
        Type::Byte => Value::Byte(take(buf, pos, 1)?[0]),
        Type::Bool => {
            skip_pad(buf, pos, 4)?;
            Value::Bool(u32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap()) != 0)
        }
        Type::I16 => { skip_pad(buf, pos, 2)?; Value::I32(i16::from_le_bytes(take(buf, pos, 2)?.try_into().unwrap()) as i32) }
        Type::U16 => { skip_pad(buf, pos, 2)?; Value::U32(u16::from_le_bytes(take(buf, pos, 2)?.try_into().unwrap()) as u32) }
        Type::I32 => { skip_pad(buf, pos, 4)?; Value::I32(i32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap())) }
        Type::U32 => { skip_pad(buf, pos, 4)?; Value::U32(u32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap())) }
        Type::I64 => { skip_pad(buf, pos, 8)?; Value::I64(i64::from_le_bytes(take(buf, pos, 8)?.try_into().unwrap())) }
        Type::U64 => { skip_pad(buf, pos, 8)?; Value::U64(u64::from_le_bytes(take(buf, pos, 8)?.try_into().unwrap())) }
        Type::Double => { skip_pad(buf, pos, 8)?; Value::Double(f64::from_le_bytes(take(buf, pos, 8)?.try_into().unwrap())) }
        Type::Str | Type::ObjPath => {
            skip_pad(buf, pos, 4)?;
            let len = u32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap()) as usize;
            let bytes = take(buf, pos, len)?.to_vec();
            take(buf, pos, 1)?; // NUL
            let s = String::from_utf8_lossy(&bytes).to_string();
            if matches!(t, Type::ObjPath) { Value::ObjPath(s) } else { Value::Str(s) }
        }
        Type::Sig => {
            let len = take(buf, pos, 1)?[0] as usize;
            let bytes = take(buf, pos, len)?.to_vec();
            take(buf, pos, 1)?;
            Value::Sig(String::from_utf8_lossy(&bytes).to_string())
        }
        Type::Array(elem) => {
            skip_pad(buf, pos, 4)?;
            let len = u32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap()) as usize;
            skip_pad(buf, pos, alignment(elem))?;
            let end = *pos + len;
            if end > buf.len() { return Err("array overrun".into()); }
            let mut items = Vec::new();
            while *pos < end {
                items.push(unmarshal_one(buf, pos, elem)?);
            }
            Value::Array(items)
        }
        Type::Struct(types) => {
            skip_pad(buf, pos, 8)?;
            let mut fields = Vec::new();
            for ft in types {
                fields.push(unmarshal_one(buf, pos, ft)?);
            }
            Value::Struct(fields)
        }
        Type::DictEntry(k, v) => {
            skip_pad(buf, pos, 8)?;
            let key = unmarshal_one(buf, pos, k)?;
            let val = unmarshal_one(buf, pos, v)?;
            Value::Struct(vec![key, val])
        }
        Type::Variant => {
            let sig = match unmarshal_one(buf, pos, &Type::Sig)? {
                Value::Sig(s) => s,
                _ => unreachable!(),
            };
            let types = parse_sig(&sig)?;
            if types.len() != 1 { return Err("variant sig arity".into()); }
            let inner = unmarshal_one(buf, pos, &types[0])?;
            Value::Variant(Box::new(inner), sig)
        }
    })
}

#[derive(Debug, Clone, Default)]
pub(super) struct Message {
    pub(crate) msg_type: u8, // 1 call, 2 return, 3 error, 4 signal
    pub(crate) serial: u32,
    pub(crate) path: String,
    pub(crate) interface: String,
    pub(crate) member: String,
    pub(crate) error_name: String,
    pub(crate) reply_serial: u32,
    pub(crate) destination: String,
    pub(crate) sender: String,
    pub(crate) signature: String,
    pub(crate) body: Vec<u8>,
}

impl Message {
    pub fn args(&self) -> Result<Vec<Value>, String> {
        if self.signature.is_empty() {
            Ok(vec![])
        } else {
            unmarshal(&self.body, &self.signature)
        }
    }
}

pub struct Conn {
    stream: UnixStream,
    serial: u32,
    pub unique_name: String,
    pub pending: VecDeque<Message>,
}

fn bus_address() -> Result<String, String> {
    if let Ok(a) = effects::env_var("DBUS_SESSION_BUS_ADDRESS") {
        if !a.trim().is_empty() {
            return Ok(a);
        }
    }
    // systemd user bus 預設位置
    if let Ok(rt) = effects::env_var("XDG_RUNTIME_DIR") {
        let p = format!("{}/bus", rt);
        if effects::path_exists(&(std::path::Path::new(&p))) {
            return Ok(format!("unix:path={}", p));
        }
    }
    Err("no session bus (DBUS_SESSION_BUS_ADDRESS unset, no $XDG_RUNTIME_DIR/bus)".into())
}

fn connect_stream(addr: &str) -> Result<UnixStream, String> {
    for part in addr.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix("unix:") {
            for kv in rest.split(',') {
                if let Some(path) = kv.strip_prefix("path=") {
                    return UnixStream::connect(path)
                        .map_err(|e| format!("connect {}: {}", path, e));
                }
                if let Some(abs) = kv.strip_prefix("abstract=") {
                    return connect_abstract(abs);
                }
            }
        }
    }
    Err(format!("unsupported bus address: {}", addr))
}

fn connect_abstract(name: &str) -> Result<UnixStream, String> {
    use std::os::unix::io::FromRawFd;
    #[repr(C)]
    struct SockaddrUn {
        sun_family: u16,
        sun_path: [u8; 108],
    }
    extern "C" {
        fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
        fn connect(fd: i32, addr: *const SockaddrUn, len: u32) -> i32;
        pub(super) fn close(fd: i32) -> i32;
    }
    unsafe {
        let fd = socket(1, 1, 0); // AF_UNIX, SOCK_STREAM
        if fd < 0 { return Err("socket() failed".into()); }
        let mut addr = SockaddrUn { sun_family: 1, sun_path: [0; 108] };
        let bytes = name.as_bytes();
        if bytes.len() > 106 {
            close(fd);
            return Err("abstract socket name too long".into());
        }
        addr.sun_path[1..1 + bytes.len()].copy_from_slice(bytes);
        let len = (2 + 1 + bytes.len()) as u32;
        if connect(fd, &addr, len) != 0 {
            let e = std::io::Error::last_os_error();
            close(fd);
            return Err(format!("abstract connect {}: {}", name, e));
        }
        Ok(UnixStream::from_raw_fd(fd))
    }
}

impl Conn {
    pub fn connect() -> Result<Conn, String> {
        let addr = bus_address()?;
        let mut stream = connect_stream(&addr)?;
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
        stream.set_write_timeout(Some(Duration::from_secs(5))).ok();
        // AUTH EXTERNAL <hex uid>
        extern "C" { fn getuid() -> u32; }
        let uid = unsafe { getuid() };
        let hex: String = uid.to_string().bytes().map(|b| format!("{:02x}", b)).collect();
        stream.write_all(format!("\0AUTH EXTERNAL {}\r\n", hex).as_bytes())
            .map_err(|e| e.to_string())?;
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            let n = stream.read(&mut byte).map_err(|e| e.to_string())?;
            if n == 0 { return Err("bus closed during auth".into()); }
            line.push(byte[0]);
            if line.ends_with(b"\r\n") || line.len() > 512 { break; }
        }
        let line = String::from_utf8_lossy(&line).to_string();
        if !line.starts_with("OK ") {
            return Err(format!("bus auth rejected: {}", line.trim()));
        }
        stream.write_all(b"BEGIN\r\n").map_err(|e| e.to_string())?;
        let mut conn = Conn { stream, serial: 0, unique_name: String::new(), pending: VecDeque::new() };
        let reply = conn.call("org.freedesktop.DBus", "/org/freedesktop/DBus",
            "org.freedesktop.DBus", "Hello", "", &[])?;
        if let Some(Value::Str(name)) = reply.first() {
            conn.unique_name = name.clone();
        }
        Ok(conn)
    }

    fn send(&mut self, msg_type: u8, fields: &[(u8, Value, &str)], sig: &str, args: &[Value]) -> Result<u32, String> {
        self.serial += 1;
        let serial = self.serial;
        let body = if sig.is_empty() { Vec::new() } else { marshal(args, sig)? };
        // header fields a(yv)
        let mut field_values: Vec<Value> = fields.iter()
            .map(|(code, v, s)| Value::Struct(vec![
                Value::Byte(*code),
                Value::Variant(Box::new(v.clone()), s.to_string()),
            ])).collect();
        if !sig.is_empty() {
            field_values.push(Value::Struct(vec![
                Value::Byte(8),
                Value::Variant(Box::new(Value::Sig(sig.to_string())), "g".into()),
            ]));
        }
        let mut out = Vec::new();
        out.push(b'l');
        out.push(msg_type);
        out.push(0); // flags
        out.push(1); // protocol
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&serial.to_le_bytes());
        // header fields 直接 marshal 進訊息 buffer，對齊以訊息起點計算
        let field_types = parse_sig("a(yv)")?;
        marshal_one(&Value::Array(field_values), &field_types[0], &mut out)?;
        while out.len() % 8 != 0 { out.push(0); }
        out.extend_from_slice(&body);
        self.stream.write_all(&out).map_err(|e| e.to_string())?;
        Ok(serial)
    }

    pub fn recv(&mut self) -> Result<Message, String> {
        let mut head = [0u8; 16];
        self.stream.read_exact(&mut head).map_err(|e| e.to_string())?;
        if head[0] != b'l' {
            return Err("big-endian bus message unsupported".into());
        }
        let body_len = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
        let serial = u32::from_le_bytes(head[8..12].try_into().unwrap());
        let fields_len = u32::from_le_bytes(head[12..16].try_into().unwrap()) as usize;
        // header fields array content starts at offset 16 (already 8-aligned)
        let mut fields_buf = vec![0u8; fields_len];
        self.stream.read_exact(&mut fields_buf).map_err(|e| e.to_string())?;
        let mut total = 16 + fields_len;
        let pad = (8 - total % 8) % 8;
        if pad > 0 {
            let mut p = vec![0u8; pad];
            self.stream.read_exact(&mut p).map_err(|e| e.to_string())?;
            total += pad;
        }
        let _ = total;
        let mut body = vec![0u8; body_len];
        if body_len > 0 {
            self.stream.read_exact(&mut body).map_err(|e| e.to_string())?;
        }
        // 解析 header fields：重組 a(yv)（補長度前綴）
        let mut arr = Vec::new();
        arr.extend_from_slice(&(fields_len as u32).to_le_bytes());
        while arr.len() % 8 != 0 { arr.push(0); }
        // 注意：marshal 時 array 元素對齊以訊息起點計；此處 arr 起點即長度欄，
        // 元素 struct 對齊 8 → 需讓元素落在 8 對齊：len(4)+pad(4) 後正好。
        arr.extend_from_slice(&fields_buf);
        let mut msg = Message { msg_type: head[1], serial, body, ..Default::default() };
        if let Ok(vals) = unmarshal(&arr, "a(yv)") {
            if let Some(Value::Array(items)) = vals.first() {
                for item in items {
                    let Value::Struct(f) = item else { continue };
                    let (Some(Value::Byte(code)), Some(Value::Variant(v, _))) =
                        (f.first(), f.get(1)) else { continue };
                    {
                        match (code, &**v) {
                                (1, Value::ObjPath(s)) => msg.path = s.clone(),
                                (2, Value::Str(s)) => msg.interface = s.clone(),
                                (3, Value::Str(s)) => msg.member = s.clone(),
                                (4, Value::Str(s)) => msg.error_name = s.clone(),
                                (5, Value::U32(n)) => msg.reply_serial = *n,
                                (6, Value::Str(s)) => msg.destination = s.clone(),
                                (7, Value::Str(s)) => msg.sender = s.clone(),
                                (8, Value::Sig(s)) => msg.signature = s.clone(),
                            _ => {}
                        }
                    }
                }
            }
        }
        Ok(msg)
    }

    pub fn call(&mut self, dest: &str, path: &str, iface: &str, member: &str,
                sig: &str, args: &[Value]) -> Result<Vec<Value>, String> {
        let serial = self.send(1, &[
            (1, Value::ObjPath(path.into()), "o"),
            (2, Value::Str(iface.into()), "s"),
            (3, Value::Str(member.into()), "s"),
            (6, Value::Str(dest.into()), "s"),
        ], sig, args)?;
        loop {
            let msg = self.recv()?;
            if (msg.msg_type == 2 || msg.msg_type == 3) && msg.reply_serial == serial {
                if msg.msg_type == 3 {
                    let detail = msg.args().ok()
                        .and_then(|a| a.first().cloned())
                        .map(|v| format!("{:?}", v)).unwrap_or_default();
                    return Err(format!("{}: {}", msg.error_name, detail));
                }
                return msg.args();
            }
            self.pending.push_back(msg);
        }
    }

    pub fn reply(&mut self, req: &Message, sig: &str, args: &[Value]) -> Result<(), String> {
        self.send(2, &[
            (5, Value::U32(req.serial), "u"),
            (6, Value::Str(req.sender.clone()), "s"),
        ], sig, args)?;
        Ok(())
    }

    pub(super) fn error_reply(&mut self, req: &Message, name: &str, text: &str) -> Result<(), String> {
        self.send(3, &[
            (4, Value::Str(name.into()), "s"),
            (5, Value::U32(req.serial), "u"),
            (6, Value::Str(req.sender.clone()), "s"),
        ], "s", &[Value::Str(text.into())])?;
        Ok(())
    }

    pub(crate) fn signal(&mut self, path: &str, iface: &str, member: &str,
                  sig: &str, args: &[Value]) -> Result<(), String> {
        self.send(4, &[
            (1, Value::ObjPath(path.into()), "o"),
            (2, Value::Str(iface.into()), "s"),
            (3, Value::Str(member.into()), "s"),
        ], sig, args)?;
        Ok(())
    }

    pub fn set_read_timeout(&self, d: Option<Duration>) {
        self.stream.set_read_timeout(d).ok();
    }

    pub(super) fn name_has_owner(&mut self, name: &str) -> bool {
        matches!(
            self.call("org.freedesktop.DBus", "/org/freedesktop/DBus",
                "org.freedesktop.DBus", "NameHasOwner", "s", &[Value::Str(name.into())]),
            Ok(v) if v.first() == Some(&Value::Bool(true))
        )
    }
}
