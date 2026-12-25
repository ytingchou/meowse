//! Schannel client（secur32/crypt32 FFI）。系統憑證存放區自動驗證
//! （SCH_CRED_AUTO_CRED_VALIDATION，含主機名）；ca_file 的 PEM 憑證
//! 載入記憶體 root store 併用。未在 Windows 實機驗證（交叉編譯＋
//! 分類邏輯測試覆蓋），見 docs/mcp.zh-TW.md 誠實標示。
// Phase3 拆分：自 src/mcp.rs 機械搬移（原 mod windows_tls），行為不變。
use super::*;

use std::ffi::c_void;

type SecStatus = i32;
const SEC_E_OK: SecStatus = 0;
const SEC_I_CONTINUE_NEEDED: SecStatus = 0x0009_0312;
const SEC_E_INCOMPLETE_MESSAGE: SecStatus = 0x8009_0318u32 as i32;
const SEC_I_CONTEXT_EXPIRED: SecStatus = 0x0009_0317;
const SEC_I_RENEGOTIATE: SecStatus = 0x0009_0321;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SecHandle {
    lower: usize,
    upper: usize,
}
#[repr(C)]
struct SecBuffer {
    cb: u32,
    buffer_type: u32,
    pv: *mut c_void,
}
#[repr(C)]
struct SecBufferDesc {
    version: u32,
    count: u32,
    buffers: *mut SecBuffer,
}
#[repr(C)]
#[derive(Default)]
struct StreamSizes {
    header: u32,
    trailer: u32,
    max_message: u32,
    buffers: u32,
    block: u32,
}
/// SCHANNEL_CRED（dwVersion=4）版面，依 schannel.h 欄位順序。
#[repr(C)]
struct SchannelCred {
    version: u32,
    creds_count: u32,
    creds: *mut c_void,
    root_store: *mut c_void,
    mappers_count: u32,
    mappers: *mut c_void,
    supported_algs_count: u32,
    supported_algs: *mut u32,
    enabled_protocols: u32,
    min_cipher_strength: u32,
    max_cipher_strength: u32,
    session_lifespan: u32,
    flags: u32,
}

#[link(name = "secur32")]
extern "system" {
    fn AcquireCredentialsHandleW(
        principal: *const u16,
        package: *const u16,
        credential_use: u32,
        logon_id: *mut c_void,
        auth_data: *mut c_void,
        get_key_fn: *mut c_void,
        get_key_arg: *mut c_void,
        credential: *mut SecHandle,
        expiry: *mut i64,
    ) -> SecStatus;
    fn InitializeSecurityContextW(
        credential: *const SecHandle,
        context: *const SecHandle,
        target_name: *const u16,
        context_req: u32,
        reserved1: u32,
        target_data_rep: u32,
        input: *const SecBufferDesc,
        reserved2: u32,
        new_context: *mut SecHandle,
        output: *mut SecBufferDesc,
        context_attr: *mut u32,
        expiry: *mut i64,
    ) -> SecStatus;
    fn QueryContextAttributesW(
        context: *const SecHandle,
        attribute: u32,
        buffer: *mut c_void,
    ) -> SecStatus;
    fn EncryptMessage(
        context: *const SecHandle,
        qop: u32,
        message: *mut SecBufferDesc,
        sequence: u32,
    ) -> SecStatus;
    fn DecryptMessage(
        context: *const SecHandle,
        message: *mut SecBufferDesc,
        sequence: u32,
        qop: *mut u32,
    ) -> SecStatus;
    fn DeleteSecurityContext(context: *const SecHandle) -> SecStatus;
    fn FreeCredentialsHandle(credential: *const SecHandle) -> SecStatus;
    fn FreeContextBuffer(buffer: *mut c_void) -> SecStatus;
}
#[link(name = "crypt32")]
extern "system" {
    fn CertOpenStore(
        provider: *const u8,
        encoding: u32,
        crypt_prov: usize,
        flags: u32,
        para: *const c_void,
    ) -> *mut c_void;
    fn CertAddEncodedCertificateToStore(
        store: *mut c_void,
        encoding: u32,
        cert: *const u8,
        len: u32,
        disposition: u32,
        context: *mut c_void,
    ) -> i32;
    fn CertCloseStore(store: *mut c_void, flags: u32) -> i32;
    fn PFXImportCertStore(
        pfx: *const CryptDataBlob,
        password: *const u16,
        flags: u32,
    ) -> *mut c_void;
    fn CertEnumCertificatesInStore(
        store: *mut c_void,
        prev: *const c_void,
    ) -> *const c_void;
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    fn CertFreeCertificateContext(context: *const c_void) -> i32;
}
#[repr(C)]
struct CryptDataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}
/// v0.12 mTLS（Windows）：PFX 匯入後取第一張憑證（含私鑰）給 Schannel。
/// 回傳 (store, cert_context)；store 必須活到連線結束。
fn load_client_cert_pfx(path: &Path, credential: &str) -> Result<(*mut c_void, *const c_void), McpError> {
    let mut data = effects::read_bytes(path).map_err(|e| {
        McpError::new(
            "config",
            format!("mTLS client 憑證讀不到（{}）：{}", path.display(), e),
            "Windows mTLS 請提供 PFX（.pfx/.p12）檔，clientCert 指向它、密碼用 clientCertCredentialRef 引用 vault/$VAR。",
        )
    })?;
    let blob = CryptDataBlob { cb_data: data.len() as u32, pb_data: data.as_mut_ptr() };
    let pw = wide(credential);
    unsafe {
        // PKCS12_NO_PERSIST_KEY=0x8000? 實際：CRYPT_EXPORTABLE=1,
        // PKCS12_NO_PERSIST_KEY=0x8000 讓私鑰不落盤
        let store = PFXImportCertStore(&blob, pw.as_ptr(), 0x0000_8000);
        if store.is_null() {
            return Err(McpError::new(
                "config",
                format!("PFX 匯入失敗：{}", path.display()),
                "確認檔案是 PFX 格式且密碼正確（clientCertCredentialRef 引用 vault 條目或 $VAR）。PEM cert+key 是 Linux 路徑，Windows 請轉 PFX。",
            ));
        }
        let cert = CertEnumCertificatesInStore(store, std::ptr::null());
        if cert.is_null() {
            CertCloseStore(store, 0);
            return Err(McpError::new("config", "PFX 內沒有憑證".into(), "確認 PFX 含 client 憑證與私鑰。"));
        }
        Ok((store, cert))
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn load_ca_store(path: &Path) -> Result<*mut c_void, McpError> {
    let text = effects::read_string(path).map_err(|e| {
        McpError::new(
            "config",
            format!("ca_file 讀不到（{}）：{}", path.display(), e),
            "確認檔案存在且為公司 CA 的 PEM 憑證。",
        )
    })?;
    let certs = parse_pem_certificates(&text);
    if certs.is_empty() {
        return Err(McpError::new(
            "config",
            format!("ca_file 內找不到 PEM 憑證區塊：{}", path.display()),
            "確認檔案是 PEM 格式的 CA 憑證（可含多張鏈），不是 DER 或私鑰。",
        ));
    }
    unsafe {
        // CERT_STORE_PROV_MEMORY = (LPCSTR)2
        let store = CertOpenStore(2usize as *const u8, 0, 0, 0, std::ptr::null());
        if store.is_null() {
            return Err(tls_handshake_error("", "CertOpenStore 失敗"));
        }
        for der in &certs {
            // X509_ASN_ENCODING|PKCS_7_ASN_ENCODING, CERT_STORE_ADD_ALWAYS=4
            let ok = CertAddEncodedCertificateToStore(
                store,
                0x0001_0001,
                der.as_ptr(),
                der.len() as u32,
                4,
                std::ptr::null_mut(),
            );
            if ok == 0 {
                CertCloseStore(store, 0);
                return Err(McpError::new(
                    "config",
                    format!("ca_file 憑證載入 Windows 存放區失敗：{}", path.display()),
                    "確認 PEM 內容完整未截斷；或請 IT 把公司 CA 裝進 Windows 受信任根憑證存放區後移除 ca_file。",
                ));
            }
        }
        Ok(store)
    }
}

pub(super) struct SchannelTls {
    tcp: TcpStream,
    cred: SecHandle,
    ctxt: SecHandle,
    sizes: StreamSizes,
    root_store: *mut c_void,
    client_store: *mut c_void,
    enc_leftover: Vec<u8>,
    plain: Vec<u8>,
    plain_pos: usize,
    eof: bool,
}
unsafe impl Send for SchannelTls {}

impl Drop for SchannelTls {
    fn drop(&mut self) {
        unsafe {
            DeleteSecurityContext(&self.ctxt);
            FreeCredentialsHandle(&self.cred);
            if !self.root_store.is_null() {
                CertCloseStore(self.root_store, 0);
            }
            if !self.client_store.is_null() {
                CertCloseStore(self.client_store, 0);
            }
        }
    }
}

impl SchannelTls {
    fn fill_plain(&mut self) -> std::io::Result<()> {
        loop {
            if !self.enc_leftover.is_empty() {
                let mut buffers = [
                    SecBuffer { cb: self.enc_leftover.len() as u32, buffer_type: 1, pv: self.enc_leftover.as_mut_ptr() as *mut c_void },
                    SecBuffer { cb: 0, buffer_type: 0, pv: std::ptr::null_mut() },
                    SecBuffer { cb: 0, buffer_type: 0, pv: std::ptr::null_mut() },
                    SecBuffer { cb: 0, buffer_type: 0, pv: std::ptr::null_mut() },
                ];
                let mut desc = SecBufferDesc { version: 0, count: 4, buffers: buffers.as_mut_ptr() };
                let status = unsafe { DecryptMessage(&self.ctxt, &mut desc, 0, std::ptr::null_mut()) };
                if status == SEC_E_OK {
                    let base = self.enc_leftover.as_ptr() as usize;
                    let mut plain = Vec::new();
                    let mut extra: Vec<u8> = Vec::new();
                    for b in &buffers {
                        if b.cb == 0 || b.pv.is_null() {
                            continue;
                        }
                        let off = (b.pv as usize).saturating_sub(base);
                        let slice = &self.enc_leftover[off..(off + b.cb as usize).min(self.enc_leftover.len())];
                        if b.buffer_type == 1 {
                            plain.extend_from_slice(slice);
                        } else if b.buffer_type == 5 {
                            extra.extend_from_slice(slice);
                        }
                    }
                    self.plain = plain;
                    self.plain_pos = 0;
                    self.enc_leftover = extra;
                    if !self.plain.is_empty() {
                        return Ok(());
                    }
                    continue;
                }
                if status == SEC_I_CONTEXT_EXPIRED {
                    self.eof = true;
                    return Ok(());
                }
                if status == SEC_I_RENEGOTIATE {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "server 要求 TLS 重新協商（renegotiation），Schannel 路徑未支援；請改用 stdio 包裝或回報此 server",
                    ));
                }
                if status != SEC_E_INCOMPLETE_MESSAGE {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::ConnectionAborted,
                        format!("TLS 解密失敗（Schannel status 0x{:08X}）", status as u32),
                    ));
                }
                // INCOMPLETE：往下讀更多
            }
            let mut chunk = [0u8; 16384];
            match self.tcp.read(&mut chunk) {
                Ok(0) => {
                    self.eof = true;
                    return Ok(());
                }
                Ok(n) => self.enc_leftover.extend_from_slice(&chunk[..n]),
                Err(e) => return Err(e),
            }
        }
    }
}

impl Read for SchannelTls {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.plain_pos >= self.plain.len() {
            if self.eof {
                return Ok(0);
            }
            self.fill_plain()?;
            if self.plain_pos >= self.plain.len() && self.eof {
                return Ok(0);
            }
        }
        let n = (self.plain.len() - self.plain_pos).min(buf.len());
        buf[..n].copy_from_slice(&self.plain[self.plain_pos..self.plain_pos + n]);
        self.plain_pos += n;
        Ok(n)
    }
}

impl Write for SchannelTls {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let max = (self.sizes.max_message as usize).max(1);
        let n = buf.len().min(max);
        let total = self.sizes.header as usize + n + self.sizes.trailer as usize;
        let mut data = vec![0u8; total];
        data[self.sizes.header as usize..self.sizes.header as usize + n]
            .copy_from_slice(&buf[..n]);
        let mut buffers = [
            SecBuffer { cb: self.sizes.header, buffer_type: 7, pv: data.as_mut_ptr() as *mut c_void },
            SecBuffer { cb: n as u32, buffer_type: 1, pv: unsafe { data.as_mut_ptr().add(self.sizes.header as usize) } as *mut c_void },
            SecBuffer { cb: self.sizes.trailer, buffer_type: 8, pv: unsafe { data.as_mut_ptr().add(self.sizes.header as usize + n) } as *mut c_void },
            SecBuffer { cb: 0, buffer_type: 0, pv: std::ptr::null_mut() },
        ];
        let mut desc = SecBufferDesc { version: 0, count: 4, buffers: buffers.as_mut_ptr() };
        let status = unsafe { EncryptMessage(&self.ctxt, 0, &mut desc, 0) };
        if status != SEC_E_OK {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionAborted,
                format!("TLS 加密失敗（Schannel status 0x{:08X}）", status as u32),
            ));
        }
        let out_len: usize = buffers.iter().map(|b| b.cb as usize).sum();
        self.tcp.write_all(&data[..out_len.min(data.len())])?;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.tcp.flush()
    }
}

/// 關閉憑證存放區（null 安全；Phase6.5 自 connect 內 closure 抽出）。
fn close_cert_store(store: *mut c_void) {
    unsafe {
        if !store.is_null() {
            CertCloseStore(store, 0);
        }
    }
}

/// 載入 CA root store 與 mTLS client 憑證（Phase6.5 階段抽取，本體逐字搬移）。
/// 回傳 (root_store, client_store, client_cert_ctx)；client 載入失敗時
/// 已關閉 root_store。
fn load_schannel_stores(
    opts: &TlsOptions,
) -> Result<(*mut c_void, *mut c_void, *const c_void), McpError> {
    let root_store = match &opts.ca_file {
        Some(p) => load_ca_store(p)?,
        None => std::ptr::null_mut(),
    };
    // v0.12 mTLS client 憑證（PFX）
    let (client_store, client_cert_ctx) = match &opts.client_cert {
        Some((cert_path, _key_path, credential)) => {
            match load_client_cert_pfx(cert_path, credential) {
                Ok(pair) => pair,
                Err(e) => {
                    close_cert_store(root_store);
                    return Err(e);
                }
            }
        }
        None => (std::ptr::null_mut(), std::ptr::null()),
    };
    Ok((root_store, client_store, client_cert_ctx))
}

/// 取得 Schannel 憑證 handle（Phase6.5 階段抽取，本體逐字搬移）。
/// 先試 TLS1.2+1.3，舊 Windows 不認 1.3 位元時退回只 1.2；
/// 失敗回最後一次 status。
fn acquire_schannel_credentials(
    opts: &TlsOptions,
    root_store: *mut c_void,
    client_cert_ctx: *const c_void,
) -> Result<SecHandle, SecStatus> {
    // SCH_CRED_* flags
    let mut cred_flags: u32 = if opts.insecure_skip_verify {
        0x0000_0008 | 0x0000_0004 // MANUAL_CRED_VALIDATION | NO_SERVERNAME_CHECK
    } else {
        0x0000_0020 // AUTO_CRED_VALIDATION（系統存放區＋root store、含主機名）
    };
    if opts.revocation_check {
        cred_flags |= 0x0000_0400; // SCH_CRED_REVOCATION_CHECK_CHAIN
    }
    let mut client_certs: [*const c_void; 1] = [client_cert_ctx];
    let package = wide("Microsoft Unified Security Protocol Provider");
    // 先試 TLS1.2+1.3，舊 Windows 不認 1.3 位元時退回只 1.2
    let mut cred_handle = SecHandle::default();
    let mut acquired: Option<SecStatus> = None;
    for protocols in [0x0000_0800u32 | 0x0000_2000, 0x0000_0800] {
        let mut cred = SchannelCred {
            version: 4, // SCHANNEL_CRED_VERSION
            creds_count: if client_cert_ctx.is_null() { 0 } else { 1 },
            creds: if client_cert_ctx.is_null() {
                std::ptr::null_mut()
            } else {
                client_certs.as_mut_ptr() as *mut c_void
            },
            root_store,
            mappers_count: 0,
            mappers: std::ptr::null_mut(),
            supported_algs_count: 0,
            supported_algs: std::ptr::null_mut(),
            enabled_protocols: protocols,
            min_cipher_strength: 0,
            max_cipher_strength: 0,
            session_lifespan: 0,
            flags: cred_flags,
        };
        let mut expiry: i64 = 0;
        let status = unsafe {
            AcquireCredentialsHandleW(
                std::ptr::null(),
                package.as_ptr(),
                2, // SECPKG_CRED_OUTBOUND
                std::ptr::null_mut(),
                &mut cred as *mut SchannelCred as *mut c_void,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut cred_handle,
                &mut expiry,
            )
        };
        acquired = Some(status);
        if status == SEC_E_OK {
            break;
        }
    }
    match acquired {
        Some(SEC_E_OK) => Ok(cred_handle),
        Some(status) => Err(status),
        None => Err(-1),
    }
}

pub fn connect(mut tcp: TcpStream, opts: &TlsOptions) -> Result<SchannelTls, McpError> {
    let ca_configured = opts.ca_file.is_some();
    let (root_store, client_store, client_cert_ctx) = load_schannel_stores(opts)?;
    let target = wide(&opts.host);
    let cred_handle = match acquire_schannel_credentials(opts, root_store, client_cert_ctx) {
        Ok(handle) => handle,
        Err(status) => {
            close_cert_store(root_store);
            close_cert_store(client_store);
            return Err(classify_windows_tls_status(
                status as u32,
                &opts.host,
                ca_configured,
            ));
        }
    };
    // ISC_REQ_STREAM|CONFIDENTIALITY|REPLAY|SEQUENCE|ALLOCATE_MEMORY|EXTENDED_ERROR
    let mut isc_flags: u32 = 0x8000 | 0x10 | 0x04 | 0x08 | 0x100 | 0x4000;
    if opts.insecure_skip_verify {
        isc_flags |= 0x0008_0000; // ISC_REQ_MANUAL_CRED_VALIDATION
    }
    let mut ctxt = SecHandle::default();
    let mut first = true;
    let mut in_buf: Vec<u8> = Vec::new();
    if let Err(e) = schannel_handshake_loop(&mut tcp, &mut ctxt, &mut first, &mut in_buf, &cred_handle, isc_flags, &target, opts, ca_configured) {
        unsafe {
            if !first {
                DeleteSecurityContext(&ctxt);
            }
            FreeCredentialsHandle(&cred_handle);
        }
        close_cert_store(root_store);
        close_cert_store(client_store);
        return Err(e);
    }
    let mut sizes = StreamSizes::default();
    let status = unsafe {
        QueryContextAttributesW(&ctxt, 4, &mut sizes as *mut StreamSizes as *mut c_void)
    };
    if status != SEC_E_OK {
        unsafe {
            DeleteSecurityContext(&ctxt);
            FreeCredentialsHandle(&cred_handle);
        }
        close_cert_store(root_store);
        close_cert_store(client_store);
        return Err(classify_windows_tls_status(status as u32, &opts.host, ca_configured));
    }
    Ok(SchannelTls {
        tcp,
        cred: cred_handle,
        ctxt,
        sizes,
        root_store,
        client_store,
        enc_leftover: Vec::new(),
        plain: Vec::new(),
        plain_pos: 0,
        eof: false,
    })
}

// Schannel handshake 迴圈（Phase2 自 connect 內 closure 抽出，本體逐字搬移）。
#[allow(clippy::too_many_arguments)]
fn schannel_handshake_loop(
    tcp: &mut TcpStream,
    ctxt: &mut SecHandle,
    first: &mut bool,
    in_buf: &mut Vec<u8>,
    cred_handle: &SecHandle,
    isc_flags: u32,
    target: &[u16],
    opts: &TlsOptions,
    ca_configured: bool,
) -> Result<(), McpError> {

    loop {
        let mut out_buf = SecBuffer { cb: 0, buffer_type: 2, pv: std::ptr::null_mut() };
        let mut out_desc = SecBufferDesc { version: 0, count: 1, buffers: &mut out_buf };
        let mut in_sec = SecBuffer {
            cb: in_buf.len() as u32,
            buffer_type: 2,
            pv: if in_buf.is_empty() { std::ptr::null_mut() } else { in_buf.as_mut_ptr() as *mut c_void },
        };
        let in_desc = SecBufferDesc { version: 0, count: 1, buffers: &mut in_sec };
        let mut attrs: u32 = 0;
        let mut expiry: i64 = 0;
        let status = unsafe {
            InitializeSecurityContextW(
                cred_handle,
                if *first { std::ptr::null() } else { &*ctxt },
                target.as_ptr(),
                isc_flags,
                0,
                0x10, // SECURITY_NATIVE_DREP
                if *first { std::ptr::null() } else { &in_desc },
                0,
                ctxt,
                &mut out_desc,
                &mut attrs,
                &mut expiry,
            )
        };
        *first = false;
        if out_buf.cb > 0 && !out_buf.pv.is_null() {
            let token = unsafe {
                std::slice::from_raw_parts(out_buf.pv as *const u8, out_buf.cb as usize)
            }
            .to_vec();
            unsafe { FreeContextBuffer(out_buf.pv) };
            tcp.write_all(&token).map_err(|e| {
                McpError::new("connect", format!("送出 TLS 握手資料失敗：{}", e), "確認網路與 server 狀態後重試。")
            })?;
        }
        match status {
            SEC_E_OK => return Ok(()),
            SEC_I_CONTINUE_NEEDED => {
                in_buf.clear();
                let mut chunk = [0u8; 16384];
                match tcp.read(&mut chunk) {
                    Ok(0) => {
                        return Err(tls_handshake_error(
                            &opts.host,
                            "server 在握手完成前中斷連線",
                        ))
                    }
                    Ok(n) => in_buf.extend_from_slice(&chunk[..n]),
                    Err(e) => {
                        return Err(McpError::new(
                            "connect",
                            format!("讀取 TLS 握手資料失敗：{}", e),
                            "確認網路與 server 狀態；逾時可調高 timeoutSecs。",
                        ))
                    }
                }
            }
            SEC_E_INCOMPLETE_MESSAGE => {
                let mut chunk = [0u8; 16384];
                match tcp.read(&mut chunk) {
                    Ok(0) => {
                        return Err(tls_handshake_error(
                            &opts.host,
                            "server 在握手完成前中斷連線",
                        ))
                    }
                    Ok(n) => in_buf.extend_from_slice(&chunk[..n]),
                    Err(e) => {
                        return Err(McpError::new(
                            "connect",
                            format!("讀取 TLS 握手資料失敗：{}", e),
                            "確認網路與 server 狀態；逾時可調高 timeoutSecs。",
                        ))
                    }
                }
            }
            other => {
                return Err(classify_windows_tls_status(
                    other as u32,
                    &opts.host,
                    ca_configured,
                ))
            }
        }
    }
}
