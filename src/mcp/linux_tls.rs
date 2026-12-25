// Phase3 拆分：自 src/mcp.rs 機械搬移（原 mod linux_tls），行為不變。
use super::*;

use std::ffi::{c_char, c_int, c_long, c_void, CString};
use std::os::unix::io::AsRawFd;
use std::sync::OnceLock;

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

type Ptr = *mut c_void;
#[derive(Clone, Copy)]
struct Api {
    tls_client_method: unsafe extern "C" fn() -> Ptr,
    ctx_new: unsafe extern "C" fn(Ptr) -> Ptr,
    ctx_free: unsafe extern "C" fn(Ptr),
    ctx_set_default_verify_paths: unsafe extern "C" fn(Ptr) -> c_int,
    ctx_load_verify_locations: unsafe extern "C" fn(Ptr, *const c_char, *const c_char) -> c_int,
    ctx_set_verify: unsafe extern "C" fn(Ptr, c_int, Ptr),
    ctx_ctrl: unsafe extern "C" fn(Ptr, c_int, c_long, Ptr) -> c_long,
    ssl_new: unsafe extern "C" fn(Ptr) -> Ptr,
    ssl_free: unsafe extern "C" fn(Ptr),
    ssl_set_fd: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    ssl_ctrl: unsafe extern "C" fn(Ptr, c_int, c_long, Ptr) -> c_long,
    ssl_set1_host: unsafe extern "C" fn(Ptr, *const c_char) -> c_int,
    ssl_set1_ip_asc: Option<unsafe extern "C" fn(Ptr, *const c_char) -> c_int>,
    ssl_set_hostflags: unsafe extern "C" fn(Ptr, u32),
    ssl_connect: unsafe extern "C" fn(Ptr) -> c_int,
    ssl_read: unsafe extern "C" fn(Ptr, *mut c_void, c_int) -> c_int,
    ssl_write: unsafe extern "C" fn(Ptr, *const c_void, c_int) -> c_int,
    ssl_shutdown: unsafe extern "C" fn(Ptr) -> c_int,
    ssl_get_error: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    ssl_get_verify_result: unsafe extern "C" fn(Ptr) -> c_long,
    ctx_use_cert_chain: Option<unsafe extern "C" fn(Ptr, *const c_char) -> c_int>,
    ctx_use_privkey: Option<unsafe extern "C" fn(Ptr, *const c_char, c_int) -> c_int>,
    ctx_check_privkey: Option<unsafe extern "C" fn(Ptr) -> c_int>,
    ctx_get_cert_store: Option<unsafe extern "C" fn(Ptr) -> Ptr>,
    store_set_flags: Option<unsafe extern "C" fn(Ptr, std::ffi::c_ulong) -> c_int>,
    err_get_error: unsafe extern "C" fn() -> std::ffi::c_ulong,
    err_error_string_n: unsafe extern "C" fn(std::ffi::c_ulong, *mut c_char, usize),
}

/// Phase3 深度攤平：dlsym 查符號（libssl 找不到再開 libcrypto 查）。
/// SAFETY: lib 為 dlopen 回傳 handle；crypto 由呼叫端持有並在此更新。
unsafe fn load_sym(lib: Ptr, crypto: &mut Ptr, name: &str) -> Result<Ptr, String> {
    let cname = CString::new(name).unwrap();
    let mut p = dlsym(lib, cname.as_ptr());
    if p.is_null() {
        if crypto.is_null() {
            for n in ["libcrypto.so.3", "libcrypto.so.1.1", "libcrypto.so"] {
                let cn = CString::new(n).unwrap();
                *crypto = dlopen(cn.as_ptr(), 1);
                if !crypto.is_null() {
                    break;
                }
            }
        }
        if !crypto.is_null() {
            p = dlsym(*crypto, cname.as_ptr());
        }
    }
    if p.is_null() {
        return Err(format!("系統 OpenSSL 缺少符號 {}", name));
    }
    Ok(p)
}

fn load() -> Result<Api, String> {
    unsafe {
        let mut lib: Ptr = std::ptr::null_mut();
        for name in ["libssl.so.3", "libssl.so.1.1", "libssl.so"] {
            let cname = CString::new(name).unwrap();
            lib = dlopen(cname.as_ptr(), 1); // RTLD_LAZY
            if !lib.is_null() {
                break;
            }
        }
        if lib.is_null() {
            return Err("找不到系統 OpenSSL（libssl.so.3 / libssl.so.1.1）".into());
        }
        // ERR_* 在 libcrypto；dlsym 對 libssl handle 會搜其相依，找不到再開 libcrypto
        let mut crypto: Ptr = std::ptr::null_mut();
        macro_rules! sym {
            ($name:literal, $ty:ty) => {
                std::mem::transmute::<Ptr, $ty>(load_sym(lib, &mut crypto, $name)?)
            };
        }
        macro_rules! sym_opt {
            ($name:literal, $ty:ty) => {{
                let cname = CString::new($name).unwrap();
                let p = dlsym(lib, cname.as_ptr());
                if p.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<Ptr, $ty>(p))
                }
            }};
        }
        Ok(Api {
            tls_client_method: sym!("TLS_client_method", unsafe extern "C" fn() -> Ptr),
            ctx_new: sym!("SSL_CTX_new", unsafe extern "C" fn(Ptr) -> Ptr),
            ctx_free: sym!("SSL_CTX_free", unsafe extern "C" fn(Ptr)),
            ctx_set_default_verify_paths: sym!(
                "SSL_CTX_set_default_verify_paths",
                unsafe extern "C" fn(Ptr) -> c_int
            ),
            ctx_load_verify_locations: sym!(
                "SSL_CTX_load_verify_locations",
                unsafe extern "C" fn(Ptr, *const c_char, *const c_char) -> c_int
            ),
            ctx_set_verify: sym!(
                "SSL_CTX_set_verify",
                unsafe extern "C" fn(Ptr, c_int, Ptr)
            ),
            ctx_ctrl: sym!(
                "SSL_CTX_ctrl",
                unsafe extern "C" fn(Ptr, c_int, c_long, Ptr) -> c_long
            ),
            ssl_new: sym!("SSL_new", unsafe extern "C" fn(Ptr) -> Ptr),
            ssl_free: sym!("SSL_free", unsafe extern "C" fn(Ptr)),
            ssl_set_fd: sym!("SSL_set_fd", unsafe extern "C" fn(Ptr, c_int) -> c_int),
            ssl_ctrl: sym!(
                "SSL_ctrl",
                unsafe extern "C" fn(Ptr, c_int, c_long, Ptr) -> c_long
            ),
            ssl_set1_host: sym!(
                "SSL_set1_host",
                unsafe extern "C" fn(Ptr, *const c_char) -> c_int
            ),
            ssl_set1_ip_asc: sym_opt!(
                "SSL_set1_ip_asc",
                unsafe extern "C" fn(Ptr, *const c_char) -> c_int
            ),
            ssl_set_hostflags: sym!(
                "SSL_set_hostflags",
                unsafe extern "C" fn(Ptr, u32)
            ),
            ssl_connect: sym!("SSL_connect", unsafe extern "C" fn(Ptr) -> c_int),
            ssl_read: sym!(
                "SSL_read",
                unsafe extern "C" fn(Ptr, *mut c_void, c_int) -> c_int
            ),
            ssl_write: sym!(
                "SSL_write",
                unsafe extern "C" fn(Ptr, *const c_void, c_int) -> c_int
            ),
            ssl_shutdown: sym!("SSL_shutdown", unsafe extern "C" fn(Ptr) -> c_int),
            ssl_get_error: sym!(
                "SSL_get_error",
                unsafe extern "C" fn(Ptr, c_int) -> c_int
            ),
            ssl_get_verify_result: sym!(
                "SSL_get_verify_result",
                unsafe extern "C" fn(Ptr) -> c_long
            ),
            ctx_use_cert_chain: sym_opt!(
                "SSL_CTX_use_certificate_chain_file",
                unsafe extern "C" fn(Ptr, *const c_char) -> c_int
            ),
            ctx_use_privkey: sym_opt!(
                "SSL_CTX_use_PrivateKey_file",
                unsafe extern "C" fn(Ptr, *const c_char, c_int) -> c_int
            ),
            ctx_check_privkey: sym_opt!(
                "SSL_CTX_check_private_key",
                unsafe extern "C" fn(Ptr) -> c_int
            ),
            ctx_get_cert_store: sym_opt!(
                "SSL_CTX_get_cert_store",
                unsafe extern "C" fn(Ptr) -> Ptr
            ),
            store_set_flags: sym_opt!(
                "X509_STORE_set_flags",
                unsafe extern "C" fn(Ptr, std::ffi::c_ulong) -> c_int
            ),
            err_get_error: sym!("ERR_get_error", unsafe extern "C" fn() -> std::ffi::c_ulong),
            err_error_string_n: sym!(
                "ERR_error_string_n",
                unsafe extern "C" fn(std::ffi::c_ulong, *mut c_char, usize)
            ),
        })
    }
}

fn api() -> Result<&'static Api, McpError> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    match API.get_or_init(load) {
        Ok(a) => Ok(a),
        Err(e) => Err(McpError::new(
            "tls_unavailable",
            format!("無法載入系統 TLS 函式庫：{}", e),
            "安裝系統 OpenSSL 3（例如 openssl / libssl3 套件）後重試；或改用 stdio 包裝。在此之前 https:// MCP 不可用，不會降級明文。",
        )),
    }
}

fn err_detail(api: &Api) -> String {
    unsafe {
        let code = (api.err_get_error)();
        if code == 0 {
            return "無 OpenSSL 錯誤細節".into();
        }
        let mut buf = [0u8; 256];
        (api.err_error_string_n)(code, buf.as_mut_ptr() as *mut c_char, buf.len());
        let s = String::from_utf8_lossy(&buf);
        s.trim_end_matches('\0').trim().to_string()
    }
}

pub(super) struct LinuxTls {
    api: &'static Api,
    ssl: Ptr,
    ctx: Ptr,
    _tcp: TcpStream,
}
// SSL 物件只在單一連線內使用，不跨執行緒共享（HttpConn 每次 post 新連線）
unsafe impl Send for LinuxTls {}

impl Drop for LinuxTls {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.api.ssl_shutdown)(self.ssl);
            (self.api.ssl_free)(self.ssl);
            (self.api.ctx_free)(self.ctx);
        }
    }
}

impl Read for LinuxTls {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = unsafe {
            (self.api.ssl_read)(
                self.ssl,
                buf.as_mut_ptr() as *mut c_void,
                buf.len().min(i32::MAX as usize) as c_int,
            )
        };
        if n > 0 {
            return Ok(n as usize);
        }
        let e = unsafe { (self.api.ssl_get_error)(self.ssl, n) };
        match e {
            6 => Ok(0), // SSL_ERROR_ZERO_RETURN：對方正常關閉
            // 對方直接關 TCP 未送 close_notify（常見於簡單 server）視為 EOF
            5 if n == 0 => Ok(0),
            1 if err_detail(self.api).contains("unexpected eof") => Ok(0),
            2 | 3 => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "TLS 讀取逾時（socket read timeout）",
            )),
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionAborted,
                format!("TLS 讀取失敗：{}", err_detail(self.api)),
            )),
        }
    }
}

impl Write for LinuxTls {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = unsafe {
            (self.api.ssl_write)(
                self.ssl,
                buf.as_ptr() as *const c_void,
                buf.len().min(i32::MAX as usize) as c_int,
            )
        };
        if n > 0 {
            Ok(n as usize)
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionAborted,
                format!("TLS 寫入失敗：{}", err_detail(self.api)),
            ))
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self._tcp.flush()
    }
}

/// 設定 SSL_CTX 憑證驗證（Phase6.5 階段抽取，本體逐字搬移）。
/// 失敗時由呼叫端 cleanup ctx；錯誤訊息與原 connect 相同。
/// SAFETY: ctx 為 ctx_new 回傳的非 null handle，呼叫期間有效。
unsafe fn configure_ctx_verify(
    api: &Api,
    ctx: Ptr,
    opts: &TlsOptions,
    ca_configured: bool,
) -> Result<(), McpError> {
    if opts.insecure_skip_verify {
        (api.ctx_set_verify)(ctx, 0, std::ptr::null_mut()); // SSL_VERIFY_NONE
    } else {
        (api.ctx_set_verify)(ctx, 0x01, std::ptr::null_mut()); // SSL_VERIFY_PEER
        let sys_ok = (api.ctx_set_default_verify_paths)(ctx) == 1;
        if !sys_ok && !ca_configured {
            return Err(McpError::new(
                "tls_unavailable",
                "找不到系統 CA 憑證庫，無法驗證 server 憑證".into(),
                "安裝 ca-certificates 套件，或在設定 ca_file 指向公司 CA。",
            ));
        }
        if let Some(ca) = &opts.ca_file {
            let cpath = CString::new(ca.to_string_lossy().as_bytes()).map_err(|_| {
                McpError::config(format!("ca_file 路徑含不合法字元：{}", ca.display()))
            })?;
            if (api.ctx_load_verify_locations)(ctx, cpath.as_ptr(), std::ptr::null())
                != 1
            {
                let detail = err_detail(api);
                return Err(McpError::new(
                    "config",
                    format!("ca_file 載入失敗（{}）：{}", ca.display(), detail),
                    "確認檔案是 PEM 格式的 CA 憑證（可含多張鏈），不是 server 憑證或私鑰。",
                ));
            }
        }
    }
    Ok(())
}

/// 載入 mTLS client 憑證並設定 CRL 吊銷檢查（Phase6.5 階段抽取，
/// 本體逐字搬移）。失敗時由呼叫端 cleanup ctx。
/// SAFETY: ctx 為 ctx_new 回傳的非 null handle，呼叫期間有效。
unsafe fn configure_ctx_client_cert(
    api: &Api,
    ctx: Ptr,
    opts: &TlsOptions,
) -> Result<(), McpError> {
    // v0.12 mTLS client 憑證（PEM cert chain + key）與 CRL 吊銷檢查
    if let Some((cert_path, key_path, _cred)) = &opts.client_cert {
        let load = |path: &std::path::Path| CString::new(path.to_string_lossy().as_bytes());
        let ok = match (api.ctx_use_cert_chain, api.ctx_use_privkey, load(cert_path), load(key_path)) {
            (Some(use_cert), Some(use_key), Ok(cert_c), Ok(key_c)) => {
                // SSL_FILETYPE_PEM = 1
                use_cert(ctx, cert_c.as_ptr()) == 1
                    && use_key(ctx, key_c.as_ptr(), 1) == 1
                    && api.ctx_check_privkey.map(|f| f(ctx) == 1).unwrap_or(true)
            }
            _ => false,
        };
        if !ok {
            let detail = err_detail(api);
            return Err(McpError::new(
                "config",
                format!("mTLS client 憑證載入失敗（cert={} key={}）：{}", cert_path.display(), key_path.display(), detail),
                "確認 clientCert/clientKey 指向 PEM 格式憑證與私鑰、兩者配對且未加密（加密私鑰請先解密或改用 PFX 平台路徑）。",
            ));
        }
    }
    if opts.revocation_check {
        if let (Some(get_store), Some(set_flags)) = (api.ctx_get_cert_store, api.store_set_flags) {
            let store = get_store(ctx);
            if !store.is_null() {
                // X509_V_FLAG_CRL_CHECK = 0x4
                let _ = set_flags(store, 0x4);
            }
        }
    }
    Ok(())
}

/// 設定 SNI 與主機名驗證（Phase6.5 階段抽取，本體逐字搬移）。
/// SAFETY: ssl 為 ssl_new 回傳的非 null handle，呼叫期間有效。
unsafe fn configure_ssl_host(api: &Api, ssl: Ptr, opts: &TlsOptions) {
    let is_ip = opts.host.parse::<std::net::IpAddr>().is_ok();
    if let Ok(chost) = CString::new(opts.host.as_str()) {
        if !is_ip {
            // SNI：SSL_CTRL_SET_TLSEXT_HOSTNAME=55, TLSEXT_NAMETYPE_host_name=0
            let _ = (api.ssl_ctrl)(ssl, 55, 0, chost.as_ptr() as Ptr);
        }
        if !opts.insecure_skip_verify {
            let _ = (api.ssl_set_hostflags)(ssl, 0x04); // NO_PARTIAL_WILDCARDS
            if is_ip {
                if let Some(set_ip) = api.ssl_set1_ip_asc {
                    let _ = set_ip(ssl, chost.as_ptr());
                } else {
                    let _ = (api.ssl_set1_host)(ssl, chost.as_ptr());
                }
            } else {
                let _ = (api.ssl_set1_host)(ssl, chost.as_ptr());
            }
        }
    }
}

pub fn connect(tcp: TcpStream, opts: &TlsOptions) -> Result<LinuxTls, McpError> {
    let api = api()?;
    let ca_configured = opts.ca_file.is_some();
    unsafe {
        let ctx = (api.ctx_new)((api.tls_client_method)());
        if ctx.is_null() {
            return Err(tls_handshake_error(&opts.host, "SSL_CTX_new 失敗"));
        }
        // TLS 1.2 以上（SSL_CTRL_SET_MIN_PROTO_VERSION=123, TLS1_2=0x0303）
        let _ = (api.ctx_ctrl)(ctx, 123, 0x0303, std::ptr::null_mut());
        let cleanup = |ssl: Ptr| {
            if !ssl.is_null() {
                (api.ssl_free)(ssl);
            }
            (api.ctx_free)(ctx);
        };
        if let Err(e) = configure_ctx_verify(api, ctx, opts, ca_configured) {
            cleanup(std::ptr::null_mut());
            return Err(e);
        }
        if let Err(e) = configure_ctx_client_cert(api, ctx, opts) {
            cleanup(std::ptr::null_mut());
            return Err(e);
        }
        let ssl = (api.ssl_new)(ctx);
        if ssl.is_null() {
            cleanup(std::ptr::null_mut());
            return Err(tls_handshake_error(&opts.host, "SSL_new 失敗"));
        }
        if (api.ssl_set_fd)(ssl, tcp.as_raw_fd()) != 1 {
            cleanup(ssl);
            return Err(tls_handshake_error(&opts.host, "SSL_set_fd 失敗"));
        }
        configure_ssl_host(api, ssl, opts);
        if (api.ssl_connect)(ssl) != 1 {
            let verify = (api.ssl_get_verify_result)(ssl);
            let detail = err_detail(api);
            cleanup(ssl);
            if !opts.insecure_skip_verify {
                if let Some(e) =
                    classify_openssl_verify_code(verify, &opts.host, ca_configured)
                {
                    return Err(e);
                }
            }
            return Err(tls_handshake_error(&opts.host, &detail));
        }
        if !opts.insecure_skip_verify {
            let verify = (api.ssl_get_verify_result)(ssl);
            if let Some(e) = classify_openssl_verify_code(verify, &opts.host, ca_configured)
            {
                cleanup(ssl);
                return Err(e);
            }
        }
        Ok(LinuxTls { api, ssl, ctx, _tcp: tcp })
    }
}
