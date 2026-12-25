// Phase3 拆分：自 src/v11.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ TLS 1.3 server（手寫，零依賴） ============================
// 支援範圍（現代瀏覽器/curl/openssl 皆可）：TLS 1.3 only、
// TLS_CHACHA20_POLY1305_SHA256 (0x1303)、key_share secp256r1、
// CertificateVerify ecdsa_secp256r1_sha256。不支援：0-RTT、PSK、
// client cert、TLS 1.2 以下（誠實拒絕並回 alert）。

pub struct TlsServerConfig {
    pub cert_der: Vec<u8>,
    pub(crate) private: Big256,
}


struct HsReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> HsReader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos + n > self.data.len() {
            return Err("TLS handshake 訊息截斷".into());
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> { Ok(self.take(1)?[0]) }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(((b[0] as u16) << 8) | b[1] as u16)
    }
    fn vec8(&mut self) -> Result<&'a [u8], String> {
        let n = self.u8()? as usize;
        self.take(n)
    }
    fn vec16(&mut self) -> Result<&'a [u8], String> {
        let n = self.u16()? as usize;
        self.take(n)
    }
}


fn hkdf_expand_label(secret: &[u8; 32], label: &str, context: &[u8], len: usize) -> Vec<u8> {
    let full_label = format!("tls13 {}", label);
    let mut info = Vec::new();
    info.extend_from_slice(&(len as u16).to_be_bytes());
    info.push(full_label.len() as u8);
    info.extend_from_slice(full_label.as_bytes());
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    hkdf_expand(secret, &info, len)
}


fn derive_secret(secret: &[u8; 32], label: &str, transcript_hash: &[u8; 32]) -> [u8; 32] {
    let v = hkdf_expand_label(secret, label, transcript_hash, 32);
    let mut out = [0u8; 32];
    out.copy_from_slice(&v);
    out
}


fn traffic_keys(secret: &[u8; 32]) -> ([u8; 32], [u8; 12]) {
    let key_v = hkdf_expand_label(secret, "key", &[], 32);
    let iv_v = hkdf_expand_label(secret, "iv", &[], 12);
    let mut key = [0u8; 32];
    key.copy_from_slice(&key_v);
    let mut iv = [0u8; 12];
    iv.copy_from_slice(&iv_v);
    (key, iv)
}


fn record_nonce(iv: &[u8; 12], seq: u64) -> [u8; 12] {
    let mut nonce = *iv;
    let seq_bytes = seq.to_be_bytes();
    for i in 0..8 {
        nonce[4 + i] ^= seq_bytes[i];
    }
    nonce
}


pub(crate) struct TlsStream {
    tcp: std::net::TcpStream,
    read_key: [u8; 32],
    read_iv: [u8; 12],
    read_seq: u64,
    read_secret: [u8; 32],
    write_key: [u8; 32],
    write_iv: [u8; 12],
    write_seq: u64,
    write_secret: [u8; 32],
    plain: Vec<u8>,
    plain_pos: usize,
    closed: bool,
}


fn read_exact_vec(tcp: &mut std::net::TcpStream, n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n];
    tcp.read_exact(&mut buf).map_err(|e| format!("TLS 讀取失敗：{}", e))?;
    Ok(buf)
}


/// 讀一個 TLS record，回傳 (type, payload)
fn read_record(tcp: &mut std::net::TcpStream) -> Result<(u8, Vec<u8>), String> {
    let head = read_exact_vec(tcp, 5)?;
    let len = ((head[3] as usize) << 8) | head[4] as usize;
    if len > 18_432 {
        return Err(format!("TLS record 太大（{} bytes）", len));
    }
    let payload = read_exact_vec(tcp, len)?;
    Ok((head[0], payload))
}


fn write_record(tcp: &mut std::net::TcpStream, typ: u8, payload: &[u8]) -> Result<(), String> {
    let mut out = vec![typ, 0x03, 0x03];
    out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    out.extend_from_slice(payload);
    tcp.write_all(&out).map_err(|e| format!("TLS 寫入失敗：{}", e))?;
    tcp.flush().map_err(|e| format!("TLS flush 失敗：{}", e))
}


fn encrypt_record(
    key: &[u8; 32],
    iv: &[u8; 12],
    seq: u64,
    inner_type: u8,
    plaintext: &[u8],
) -> Vec<u8> {
    let mut inner = plaintext.to_vec();
    inner.push(inner_type);
    let total_len = inner.len() + 16;
    let mut aad = vec![23u8, 0x03, 0x03];
    aad.extend_from_slice(&(total_len as u16).to_be_bytes());
    chacha20poly1305_encrypt(key, &record_nonce(iv, seq), &aad, &inner)
}


fn decrypt_record(
    key: &[u8; 32],
    iv: &[u8; 12],
    seq: u64,
    payload: &[u8],
) -> Result<(u8, Vec<u8>), String> {
    let mut aad = vec![23u8, 0x03, 0x03];
    aad.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    let inner = chacha20poly1305_decrypt(key, &record_nonce(iv, seq), &aad, payload)
        .map_err(|_| "TLS record 解密/驗證失敗".to_string())?;
    // 去尾端 padding 0，最後一個非 0 byte 是 content type
    let mut end = inner.len();
    while end > 0 && inner[end - 1] == 0 {
        end -= 1;
    }
    if end == 0 {
        return Err("TLS record 內容為空".into());
    }
    Ok((inner[end - 1], inner[..end - 1].to_vec()))
}


fn hs_message(typ: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![typ];
    out.extend_from_slice(&[
        ((body.len() >> 16) & 0xff) as u8,
        ((body.len() >> 8) & 0xff) as u8,
        (body.len() & 0xff) as u8,
    ]);
    out.extend_from_slice(body);
    out
}


/// Phase2：server flight 訊息與流量密鑰（accept 階段間傳遞）。
struct ServerFlight {
    ee: Vec<u8>,
    cert_msg: Vec<u8>,
    cv_msg: Vec<u8>,
    fin_msg: Vec<u8>,
    c_hs: [u8; 32],
    s_hs: [u8; 32],
    c_ap: [u8; 32],
    s_ap: [u8; 32],
    th_fin: [u8; 32],
}


/// 讀 ClientHello（可能分多個 record / 夾雜 CCS）（Phase2 自 TlsStream::accept 抽出，本體逐字搬移）
fn read_client_hello(mut tcp: &mut std::net::TcpStream) -> Result<Vec<u8>, String> {

    // ---- 讀 ClientHello（可能分多個 record / 夾雜 CCS）----
    let mut hs_buf: Vec<u8> = Vec::new();
    let client_hello: Vec<u8> = loop {
        let (typ, payload) = read_record(&mut tcp)?;
        if typ == 20 {
            continue; // change_cipher_spec（middlebox 相容）
        }
        if typ == 21 {
            return Err("client 送來 TLS alert，握手中止".into());
        }
        if typ != 22 {
            return Err(format!("預期 ClientHello handshake record，收到 type {}", typ));
        }
        hs_buf.extend_from_slice(&payload);
        if hs_buf.len() >= 4 {
            let msg_len = ((hs_buf[1] as usize) << 16)
                | ((hs_buf[2] as usize) << 8)
                | hs_buf[3] as usize;
            if hs_buf.len() >= 4 + msg_len {
                break hs_buf[..4 + msg_len].to_vec();
            }
        }
        if hs_buf.len() > 65_536 {
            return Err("ClientHello 太大".into());
        }
    };
    if client_hello[0] != 1 {
        return Err("第一個 handshake 訊息不是 ClientHello".into());
    }
    Ok(client_hello)
}


/// 解析 ClientHello，回 (session_id, client key_share)（Phase2 自 TlsStream::accept 抽出，本體逐字搬移）
fn parse_client_hello(mut tcp: &mut std::net::TcpStream, client_hello: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    // ---- 解析 ClientHello ----
    let mut r = HsReader { data: &client_hello[4..], pos: 0 };
    let _legacy_version = r.u16()?;
    let _client_random = r.take(32)?.to_vec();
    let session_id = r.vec8()?.to_vec();
    let cipher_suites = r.vec16()?.to_vec();
    let _compression = r.vec8()?;
    let extensions = r.vec16()?.to_vec();
    let mut offers_chacha = false;
    for pair in cipher_suites.chunks_exact(2) {
        if pair == [0x13, 0x03] {
            offers_chacha = true;
        }
    }
    if !offers_chacha {
        let _ = write_record(&mut tcp, 21, &[2, 40]); // handshake_failure
        return Err("client 未提供 TLS_CHACHA20_POLY1305_SHA256（本機 TLS 僅支援此套件）".into());
    }
    let mut supports_tls13 = false;
    let mut client_key_share: Option<Vec<u8>> = None;
    let mut sig_ok = false;
    {
        let mut er = HsReader { data: &extensions, pos: 0 };
        while er.pos + 4 <= extensions.len() {
            let ext_type = er.u16()?;
            let ext_data = er.vec16()?.to_vec();
            match ext_type {
                43 => {
                    // supported_versions：vec8 of u16
                    let mut vr = HsReader { data: &ext_data, pos: 0 };
                    if let Ok(versions) = vr.vec8() {
                        supports_tls13 = versions.chunks_exact(2).any(|pair| pair == [0x03, 0x04]);
                    }
                }
                51 => {
                    // key_share：vec16 of (group u16, key vec16)
                    let mut kr = HsReader { data: &ext_data, pos: 0 };
                    if let Ok(shares) = kr.vec16() {
                        let shares = shares.to_vec();
                        let mut sr = HsReader { data: &shares, pos: 0 };
                        while sr.pos + 4 <= shares.len() {
                            let group = match sr.u16() { Ok(g) => g, Err(_) => break };
                            let key = match sr.vec16() { Ok(k) => k.to_vec(), Err(_) => break };
                            if group == 0x0017 {
                                client_key_share = Some(key);
                            }
                        }
                    }
                }
                13 => {
                    // signature_algorithms：vec16 of u16
                    let mut sr = HsReader { data: &ext_data, pos: 0 };
                    if let Ok(algs) = sr.vec16() {
                        for pair in algs.chunks_exact(2) {
                            if pair == [0x04, 0x03] {
                                sig_ok = true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if !supports_tls13 {
        let _ = write_record(&mut tcp, 21, &[2, 70]); // protocol_version
        return Err("client 不支援 TLS 1.3（本機 TLS 不降級到 1.2）".into());
    }
    let client_share = match client_key_share {
        Some(k) => k,
        None => {
            // HelloRetryRequest 需選 group 重來；本版誠實拒絕並明說
            // （現代瀏覽器預設 key_share 含 secp256r1 或 x25519；
            //  只送 x25519 的 client 會收到此錯誤，文件註明限制）
            let _ = write_record(&mut tcp, 21, &[2, 40]);
            return Err("client key_share 未含 secp256r1（本機 TLS 僅支援此群組，未實作 HelloRetryRequest）".into());
        }
    };
    if !sig_ok {
        let _ = write_record(&mut tcp, 21, &[2, 40]);
        return Err("client signature_algorithms 未含 ecdsa_secp256r1_sha256".into());
    }
    Ok((session_id, client_share))
}


/// 組 ServerHello（Phase2 自 TlsStream::accept 抽出，本體逐字搬移）
fn build_server_hello(session_id: &[u8], eph_public: &[u8]) -> Result<Vec<u8>, String> {
    // ---- ServerHello ----
    let server_random = random_bytes(32)?;
    let mut sh_body = Vec::new();
    sh_body.extend_from_slice(&[0x03, 0x03]);
    sh_body.extend_from_slice(&server_random);
    sh_body.push(session_id.len() as u8);
    sh_body.extend_from_slice(&session_id);
    sh_body.extend_from_slice(&[0x13, 0x03]); // cipher suite
    sh_body.push(0); // compression
    let mut sh_exts = Vec::new();
    // supported_versions
    sh_exts.extend_from_slice(&43u16.to_be_bytes());
    sh_exts.extend_from_slice(&2u16.to_be_bytes());
    sh_exts.extend_from_slice(&[0x03, 0x04]);
    // key_share
    let mut ks = Vec::new();
    ks.extend_from_slice(&0x0017u16.to_be_bytes());
    ks.extend_from_slice(&(eph_public.len() as u16).to_be_bytes());
    ks.extend_from_slice(&eph_public);
    sh_exts.extend_from_slice(&51u16.to_be_bytes());
    sh_exts.extend_from_slice(&(ks.len() as u16).to_be_bytes());
    sh_exts.extend_from_slice(&ks);
    sh_body.extend_from_slice(&(sh_exts.len() as u16).to_be_bytes());
    sh_body.extend_from_slice(&sh_exts);
    let server_hello = hs_message(2, &sh_body);
    Ok(server_hello)
}


/// Key schedule + EncryptedExtensions/Certificate/CertificateVerify/Finished（Phase2 自 TlsStream::accept 抽出，本體逐字搬移）
fn build_server_flight(cfg: &TlsServerConfig, client_hello: &[u8], server_hello: &[u8], shared: &[u8; 32]) -> ServerFlight {
    let shared = *shared;
    // ---- Key schedule ----
    let mut transcript = Sha256::new();
    transcript.update(&client_hello);
    transcript.update(&server_hello);
    let th_sh = transcript.clone().finalize();
    let zeros = [0u8; 32];
    let early = hmac_sha256(&zeros, &[&zeros]);
    let derived1 = derive_secret(&early, "derived", &sha256(&[]));
    let handshake_secret = hmac_sha256(&derived1, &[&shared]);
    let c_hs = derive_secret(&handshake_secret, "c hs traffic", &th_sh);
    let s_hs = derive_secret(&handshake_secret, "s hs traffic", &th_sh);
    let derived2 = derive_secret(&handshake_secret, "derived", &sha256(&[]));
    let master_secret = hmac_sha256(&derived2, &[&zeros]);
    // ---- EncryptedExtensions / Certificate / CertificateVerify / Finished ----
    let ee = hs_message(8, &[0, 0]); // extensions vec16 空
    transcript.update(&ee);
    let mut cert_body = vec![0u8]; // certificate_request_context 空
    let mut cert_list = Vec::new();
    cert_list.extend_from_slice(&[
        ((cfg.cert_der.len() >> 16) & 0xff) as u8,
        ((cfg.cert_der.len() >> 8) & 0xff) as u8,
        (cfg.cert_der.len() & 0xff) as u8,
    ]);
    cert_list.extend_from_slice(&cfg.cert_der);
    cert_list.extend_from_slice(&[0, 0]); // entry extensions 空
    cert_body.extend_from_slice(&[
        ((cert_list.len() >> 16) & 0xff) as u8,
        ((cert_list.len() >> 8) & 0xff) as u8,
        (cert_list.len() & 0xff) as u8,
    ]);
    cert_body.extend_from_slice(&cert_list);
    let cert_msg = hs_message(11, &cert_body);
    transcript.update(&cert_msg);
    let th_cert = transcript.clone().finalize();
    let mut sign_content = vec![0x20u8; 64];
    sign_content.extend_from_slice(b"TLS 1.3, server CertificateVerify");
    sign_content.push(0);
    sign_content.extend_from_slice(&th_cert);
    let signature = ecdsa_p256_sign_der(&cfg.private, &sha256(&sign_content));
    let mut cv_body = Vec::new();
    cv_body.extend_from_slice(&[0x04, 0x03]);
    cv_body.extend_from_slice(&(signature.len() as u16).to_be_bytes());
    cv_body.extend_from_slice(&signature);
    let cv_msg = hs_message(15, &cv_body);
    transcript.update(&cv_msg);
    let th_cv = transcript.clone().finalize();
    let finished_key = hkdf_expand_label(&s_hs, "finished", &[], 32);
    let mut fk = [0u8; 32];
    fk.copy_from_slice(&finished_key);
    let verify_data = hmac_sha256(&fk, &[&th_cv]);
    let fin_msg = hs_message(20, &verify_data);
    transcript.update(&fin_msg);
    let th_fin = transcript.finalize();
    let c_ap = derive_secret(&master_secret, "c ap traffic", &th_fin);
    let s_ap = derive_secret(&master_secret, "s ap traffic", &th_fin);
    ServerFlight { ee, cert_msg, cv_msg, fin_msg, c_hs, s_hs, c_ap, s_ap, th_fin }
}


/// 送出 server flight 並驗證 client Finished（Phase2 自 TlsStream::accept 抽出，本體逐字搬移）
fn send_flight_and_verify_client(mut tcp: &mut std::net::TcpStream, server_hello: &[u8], flight: &ServerFlight) -> Result<(), String> {
    let ServerFlight { ee, cert_msg, cv_msg, fin_msg, c_hs, s_hs, th_fin, .. } = flight;
    let th_fin = *th_fin;
    // ---- 送出 server flight ----
    write_record(&mut tcp, 22, &server_hello)?;
    let _ = write_record(&mut tcp, 20, &[1]); // CCS middlebox 相容
    let (s_hs_key, s_hs_iv) = traffic_keys(&s_hs);
    let mut flight = Vec::new();
    flight.extend_from_slice(&ee);
    flight.extend_from_slice(&cert_msg);
    flight.extend_from_slice(&cv_msg);
    flight.extend_from_slice(&fin_msg);
    let encrypted = encrypt_record(&s_hs_key, &s_hs_iv, 0, 22, &flight);
    write_record(&mut tcp, 23, &encrypted)?;
    // ---- 讀 client Finished ----
    let (c_hs_key, c_hs_iv) = traffic_keys(&c_hs);
    let mut client_hs: Vec<u8> = Vec::new();
    let mut c_hs_seq: u64 = 0;
    let client_finished_ok = loop {
        let (typ, payload) = read_record(&mut tcp)?;
        if typ == 20 {
            continue;
        }
        if typ == 21 {
            return Err("client 在 Finished 前送來 alert，握手中止".into());
        }
        if typ != 23 {
            return Err(format!("預期加密 handshake record，收到 type {}", typ));
        }
        let (inner_type, plain) = decrypt_record(&c_hs_key, &c_hs_iv, c_hs_seq, &payload)?;
        c_hs_seq += 1;
        if inner_type == 21 {
            return Err("client 送來加密 alert，握手中止".into());
        }
        if inner_type != 22 {
            return Err("client Finished 前送來非 handshake 資料".into());
        }
        client_hs.extend_from_slice(&plain);
        if client_hs.len() >= 4 {
            let msg_len = ((client_hs[1] as usize) << 16)
                | ((client_hs[2] as usize) << 8)
                | client_hs[3] as usize;
            if client_hs.len() >= 4 + msg_len {
                if client_hs[0] != 20 {
                    return Err(format!("預期 client Finished，收到 handshake type {}", client_hs[0]));
                }
                let got = &client_hs[4..4 + msg_len];
                let c_fk_v = hkdf_expand_label(&c_hs, "finished", &[], 32);
                let mut c_fk = [0u8; 32];
                c_fk.copy_from_slice(&c_fk_v);
                let expect = hmac_sha256(&c_fk, &[&th_fin]);
                break ct_eq(got, &expect);
            }
        }
        if client_hs.len() > 65_536 {
            return Err("client handshake 資料太大".into());
        }
    };
    if !client_finished_ok {
        return Err("client Finished verify_data 不符，握手中止".into());
    }
    Ok(())
}


impl TlsStream {
    /// 在已接受的 TcpStream 上完成 TLS 1.3 server handshake
    /// Phase2：只做階段編排，實作在 read/parse/build/send_* 自由函式。
    pub fn accept(mut tcp: std::net::TcpStream, cfg: &TlsServerConfig) -> Result<TlsStream, String> {
        let client_hello = read_client_hello(&mut tcp)?;
        let (session_id, client_share) = parse_client_hello(&mut tcp, &client_hello)?;
        // ---- ECDHE ----
        let (eph_private, eph_public) = p256_keygen()?;
        let shared = p256_ecdh(&eph_private, &client_share)?;
        let server_hello = build_server_hello(&session_id, &eph_public)?;
        let flight = build_server_flight(cfg, &client_hello, &server_hello, &shared);
        send_flight_and_verify_client(&mut tcp, &server_hello, &flight)?;
        let (read_key, read_iv) = traffic_keys(&flight.c_ap);
        let (write_key, write_iv) = traffic_keys(&flight.s_ap);
        Ok(TlsStream {
            tcp,
            read_key,
            read_iv,
            read_seq: 0,
            read_secret: flight.c_ap,
            write_key,
            write_iv,
            write_seq: 0,
            write_secret: flight.s_ap,
            plain: Vec::new(),
            plain_pos: 0,
            closed: false,
        })
    }


    fn fill_plain(&mut self) -> std::io::Result<bool> {
        loop {
            let (typ, payload) = match read_record(&mut self.tcp) {
                Ok(v) => v,
                Err(e) => {
                    return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e));
                }
            };
            if typ == 20 {
                continue;
            }
            if typ != 23 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("TLS 收到非 application_data record type {}", typ),
                ));
            }
            let (inner_type, plain) =
                decrypt_record(&self.read_key, &self.read_iv, self.read_seq, &payload)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            self.read_seq += 1;
            match inner_type {
                23 => {
                    self.plain = plain;
                    self.plain_pos = 0;
                    return Ok(true);
                }
                21 => {
                    self.closed = true;
                    return Ok(false);
                }
                22 => {
                    // post-handshake：KeyUpdate (24)
                    if plain.len() >= 5 && plain[0] == 24 {
                        let update_requested = plain[4] == 1;
                        let next = hkdf_expand_label(&self.read_secret, "traffic upd", &[], 32);
                        self.read_secret.copy_from_slice(&next);
                        let (k, iv) = traffic_keys(&self.read_secret);
                        self.read_key = k;
                        self.read_iv = iv;
                        self.read_seq = 0;
                        if update_requested {
                            let ku = hs_message(24, &[0]);
                            let enc = encrypt_record(
                                &self.write_key, &self.write_iv, self.write_seq, 22, &ku,
                            );
                            self.write_seq += 1;
                            write_record(&mut self.tcp, 23, &enc).map_err(|e| {
                                std::io::Error::new(std::io::ErrorKind::BrokenPipe, e)
                            })?;
                            let next_w =
                                hkdf_expand_label(&self.write_secret, "traffic upd", &[], 32);
                            self.write_secret.copy_from_slice(&next_w);
                            let (k, iv) = traffic_keys(&self.write_secret);
                            self.write_key = k;
                            self.write_iv = iv;
                            self.write_seq = 0;
                        }
                    }
                    continue;
                }
                _ => continue,
            }
        }
    }
}


impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.plain_pos >= self.plain.len() {
            if self.closed {
                return Ok(0);
            }
            match self.fill_plain() {
                Ok(true) => {}
                Ok(false) => return Ok(0),
                Err(e) => {
                    // 對端直接斷線（無 close_notify）視為 EOF，讓 HTTP 層乾淨收尾
                    if e.kind() == std::io::ErrorKind::InvalidData
                        && e.to_string().contains("TLS 讀取失敗")
                    {
                        return Ok(0);
                    }
                    return Err(e);
                }
            }
        }
        let n = (self.plain.len() - self.plain_pos).min(buf.len());
        buf[..n].copy_from_slice(&self.plain[self.plain_pos..self.plain_pos + n]);
        self.plain_pos += n;
        Ok(n)
    }
}


impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        for chunk in buf.chunks(16_384) {
            let enc = encrypt_record(&self.write_key, &self.write_iv, self.write_seq, 23, chunk);
            self.write_seq += 1;
            write_record(&mut self.tcp, 23, &enc)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::BrokenPipe, e))?;
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.tcp.flush()
    }
}


impl Drop for TlsStream {
    fn drop(&mut self) {
        if !self.closed {
            // best-effort close_notify（alert 1,0）
            let enc = encrypt_record(&self.write_key, &self.write_iv, self.write_seq, 21, &[1, 0]);
            let _ = write_record(&mut self.tcp, 23, &enc);
        }
    }
}
