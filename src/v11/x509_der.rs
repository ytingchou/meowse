// Phase3 拆分：自 src/v11.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ DER / PEM / X.509 ============================

fn der_len(out: &mut Vec<u8>, len: usize) {
    if len < 128 {
        out.push(len as u8);
    } else {
        let mut bytes = Vec::new();
        let mut n = len;
        while n > 0 {
            bytes.push((n & 0xff) as u8);
            n >>= 8;
        }
        bytes.reverse();
        out.push(0x80 | bytes.len() as u8);
        out.extend_from_slice(&bytes);
    }
}


fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    der_len(&mut out, content.len());
    out.extend_from_slice(content);
    out
}


pub(super) fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut content = Vec::new();
    for p in parts {
        content.extend_from_slice(p);
    }
    der_tlv(0x30, &content)
}


pub(super) fn der_integer(bytes_be: &[u8]) -> Vec<u8> {
    let mut b = bytes_be.to_vec();
    while b.len() > 1 && b[0] == 0 && b[1] & 0x80 == 0 {
        b.remove(0);
    }
    if b.first().map(|x| x & 0x80 != 0).unwrap_or(false) {
        b.insert(0, 0);
    }
    if b.is_empty() {
        b.push(0);
    }
    der_tlv(0x02, &b)
}


fn der_oid(arcs: &[u32]) -> Vec<u8> {
    let mut content = vec![(arcs[0] * 40 + arcs[1]) as u8];
    for arc in &arcs[2..] {
        let mut stack = vec![(*arc & 0x7f) as u8];
        let mut n = arc >> 7;
        while n > 0 {
            stack.push(((n & 0x7f) | 0x80) as u8);
            n >>= 7;
        }
        stack.reverse();
        content.extend_from_slice(&stack);
    }
    der_tlv(0x06, &content)
}


fn der_bit_string(data: &[u8]) -> Vec<u8> {
    let mut content = vec![0u8];
    content.extend_from_slice(data);
    der_tlv(0x03, &content)
}


fn der_octet_string(data: &[u8]) -> Vec<u8> {
    der_tlv(0x04, data)
}


fn der_utf8(s: &str) -> Vec<u8> {
    der_tlv(0x0c, s.as_bytes())
}


/// GeneralizedTime YYYYMMDDHHMMSSZ（自 ms + offset 0）
fn der_generalized_time(ms: i64) -> Vec<u8> {
    let c = util::civil_from_ms(ms, 0);
    let s = format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}Z",
        c.year, c.month, c.day, c.hour, c.min, c.sec
    );
    der_tlv(0x18, s.as_bytes())
}


fn oid_ecdsa_sha256() -> Vec<u8> { der_oid(&[1, 2, 840, 10045, 4, 3, 2]) }

fn oid_ec_public_key() -> Vec<u8> { der_oid(&[1, 2, 840, 10045, 2, 1]) }

fn oid_prime256v1() -> Vec<u8> { der_oid(&[1, 2, 840, 10045, 3, 1, 7]) }


fn der_name(cn: &str) -> Vec<u8> {
    // Name ::= SEQUENCE OF RDN；RDN ::= SET OF AttributeTypeAndValue
    let atv = der_seq(&[der_oid(&[2, 5, 4, 3]), der_utf8(cn)]);
    der_seq(&[der_tlv(0x31, &atv)])
}


/// 產生自簽 X.509 憑證（ECDSA P-256，SAN 含指定 IP/hostname，效期 days 天）
/// 回傳 (cert_der, private_scalar)
pub(super) fn generate_self_signed_cert(
    cn: &str,
    sans: &[String],
    days: i64,
) -> Result<(Vec<u8>, Big256), String> {
    let (d, pubkey) = p256_keygen()?;
    let serial_raw = random_bytes(16)?;
    let mut serial = serial_raw.clone();
    serial[0] &= 0x7f; // 正數
    if serial.iter().all(|b| *b == 0) {
        serial[15] = 1;
    }
    let now = util::now_ms();
    let not_before = now - 3_600_000; // 容忍時鐘誤差 1 小時
    let not_after = now + days.max(1) * 86_400_000;
    // extensions
    let mut exts: Vec<Vec<u8>> = Vec::new();
    // basicConstraints CA:FALSE（空 SEQUENCE）
    exts.push(der_seq(&[
        der_oid(&[2, 5, 29, 19]),
        der_tlv(0x01, &[0xff]), // critical
        der_octet_string(&der_seq(&[])),
    ]));
    // keyUsage digitalSignature (bit 0)
    exts.push(der_seq(&[
        der_oid(&[2, 5, 29, 15]),
        der_tlv(0x01, &[0xff]),
        der_octet_string(&der_tlv(0x03, &[7, 0x80])),
    ]));
    // extKeyUsage serverAuth
    exts.push(der_seq(&[
        der_oid(&[2, 5, 29, 37]),
        der_octet_string(&der_seq(&[der_oid(&[1, 3, 6, 1, 5, 5, 7, 3, 1])])),
    ]));
    // subjectAltName
    let mut san_entries: Vec<Vec<u8>> = Vec::new();
    for san in sans {
        if let Ok(ip) = san.parse::<std::net::IpAddr>() {
            match ip {
                std::net::IpAddr::V4(v4) => san_entries.push(der_tlv(0x87, &v4.octets())),
                std::net::IpAddr::V6(v6) => san_entries.push(der_tlv(0x87, &v6.octets())),
            }
        } else if !san.is_empty() {
            san_entries.push(der_tlv(0x82, san.as_bytes())); // dNSName IA5String implicit
        }
    }
    if san_entries.is_empty() {
        san_entries.push(der_tlv(0x82, b"localhost"));
        san_entries.push(der_tlv(0x87, &[127, 0, 0, 1]));
    }
    exts.push(der_seq(&[
        der_oid(&[2, 5, 29, 17]),
        der_octet_string(&der_seq(&san_entries)),
    ]));
    let spki = der_seq(&[
        der_seq(&[oid_ec_public_key(), oid_prime256v1()]),
        der_bit_string(&pubkey),
    ]);
    let tbs = der_seq(&[
        der_tlv(0xa0, &der_integer(&[2])), // version v3
        der_integer(&serial),
        der_seq(&[oid_ecdsa_sha256()]),
        der_name(cn),
        der_seq(&[der_generalized_time(not_before), der_generalized_time(not_after)]),
        der_name(cn),
        spki,
        der_tlv(0xa3, &der_seq(&exts)),
    ]);
    let sig = ecdsa_p256_sign_der(&d, &sha256(&tbs));
    let cert = der_seq(&[tbs, der_seq(&[oid_ecdsa_sha256()]), der_bit_string(&sig)]);
    Ok((cert, d))
}


/// PKCS#8 私鑰 DER（EC P-256）
pub(super) fn p256_private_key_der(d: &Big256) -> Vec<u8> {
    let pubkey = p256_public_from_private(d).unwrap_or_default();
    let sec1 = der_seq(&[
        der_integer(&[1]),
        der_octet_string(&big_to_bytes_be(d)),
        der_tlv(0xa1, &der_bit_string(&pubkey)),
    ]);
    der_seq(&[
        der_integer(&[0]),
        der_seq(&[oid_ec_public_key(), oid_prime256v1()]),
        der_octet_string(&sec1),
    ])
}


/// PEM 編碼。label 由呼叫端組裝傳入（私鑰標頭字面量不進原始碼，見 secret_scan）。
pub(super) fn pem_encode(label: &str, der: &[u8]) -> String {
    let b64 = browser::base64_encode(der);
    let mut out = format!("-----BEGIN {}-----\n", label);
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push('\n');
    }
    out.push_str(&format!("-----END {}-----\n", label));
    out
}


pub fn pem_decode_all(pem: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut label: Option<String> = None;
    let mut b64 = String::new();
    for line in pem.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("-----BEGIN ") {
            label = Some(rest.trim_end_matches('-').trim().to_string());
            b64.clear();
        } else if line.starts_with("-----END ") {
            if let Some(l) = label.take() {
                if let Ok(der) = browser::base64_decode(&b64) {
                    out.push((l, der));
                }
            }
        } else if label.is_some() && !line.contains(':') {
            b64.push_str(line);
        }
    }
    out
}


// ---- 最小 DER reader（憑證解析：指紋/效期/SAN/演算法） ----

pub struct DerNode<'a> {
    pub(crate) tag: u8,
    pub(crate) content: &'a [u8],
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    pub(crate) full: &'a [u8],
}


pub fn der_read(data: &[u8]) -> Option<(DerNode<'_>, usize)> {
    if data.len() < 2 {
        return None;
    }
    let tag = data[0];
    let mut pos = 1;
    if tag & 0x1f == 0x1f {
        // multi-byte tag 不支援（憑證用不到）
        return None;
    }
    let first_len = data[pos];
    pos += 1;
    let len = if first_len & 0x80 == 0 {
        first_len as usize
    } else {
        let n = (first_len & 0x7f) as usize;
        if n == 0 || n > 4 || pos + n > data.len() {
            return None;
        }
        let mut l = 0usize;
        for i in 0..n {
            l = (l << 8) | data[pos + i] as usize;
        }
        pos += n;
        l
    };
    if pos + len > data.len() {
        return None;
    }
    Some((
        DerNode { tag, content: &data[pos..pos + len], full: &data[..pos + len] },
        pos + len,
    ))
}


pub fn der_children(content: &[u8]) -> Vec<DerNode<'_>> {
    let mut out = Vec::new();
    let mut rest = content;
    while !rest.is_empty() {
        match der_read(rest) {
            Some((node, used)) => {
                out.push(node);
                rest = &rest[used..];
            }
            None => break,
        }
    }
    out
}


fn oid_to_string(content: &[u8]) -> String {
    if content.is_empty() {
        return String::new();
    }
    let mut arcs = vec![(content[0] / 40) as u32, (content[0] % 40) as u32];
    let mut cur: u32 = 0;
    for b in &content[1..] {
        cur = (cur << 7) | (*b & 0x7f) as u32;
        if b & 0x80 == 0 {
            arcs.push(cur);
            cur = 0;
        }
    }
    arcs.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(".")
}


fn parse_asn1_time(tag: u8, content: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(content).ok()?;
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    let (year, rest) = if tag == 0x17 {
        // UTCTime YYMMDDHHMMSSZ
        if digits.len() < 12 {
            return None;
        }
        let yy: i64 = digits[..2].parse().ok()?;
        (if yy < 50 { 2000 + yy } else { 1900 + yy }, &digits[2..])
    } else {
        if digits.len() < 14 {
            return None;
        }
        (digits[..4].parse().ok()?, &digits[4..])
    };
    if rest.len() < 10 {
        return None;
    }
    let mo: u32 = rest[0..2].parse().ok()?;
    let d: u32 = rest[2..4].parse().ok()?;
    let h: u32 = rest[4..6].parse().ok()?;
    let mi: u32 = rest[6..8].parse().ok()?;
    let sec: u32 = rest.get(8..10).and_then(|x| x.parse().ok()).unwrap_or(0);
    Some(util::ms_from_civil(year, mo, d, h, mi, 0) + sec as i64 * 1000)
}


#[derive(Clone, Debug, Default)]
pub struct CertInfo {
    pub fingerprint_sha256: String,
    pub not_before_ms: Option<i64>,
    pub not_after_ms: Option<i64>,
    pub sans: Vec<String>,
    pub(crate) spki_algorithm: String, // OID 字串
    pub(crate) curve_oid: String,
    pub(crate) public_key: Vec<u8>, // BIT STRING 內容（去掉 unused-bits byte）
    pub servable: bool,      // EC P-256 才可由本機 TLS 服務
    pub(crate) subject_cn: String,
}


pub fn parse_cert_der(der: &[u8]) -> Result<CertInfo, String> {
    let (cert, _) = der_read(der).ok_or("憑證 DER 解析失敗")?;
    if cert.tag != 0x30 {
        return Err("憑證不是 SEQUENCE".into());
    }
    let parts = der_children(cert.content);
    if parts.len() < 3 {
        return Err("憑證結構不完整（缺 TBS/演算法/簽章）".into());
    }
    let tbs = &parts[0];
    let fields = der_children(tbs.content);
    let mut idx = 0;
    if !fields.is_empty() && fields[0].tag == 0xa0 {
        idx = 1; // version
    }
    // serial, signature, issuer, validity, subject, spki, ...
    if fields.len() < idx + 6 {
        return Err("憑證 TBS 欄位不足".into());
    }
    let validity = der_children(fields[idx + 3].content);
    let (nb, na) = if validity.len() >= 2 {
        (
            parse_asn1_time(validity[0].tag, validity[0].content),
            parse_asn1_time(validity[1].tag, validity[1].content),
        )
    } else {
        (None, None)
    };
    // subject CN
    let mut cn = String::new();
    for rdn in der_children(fields[idx + 4].content) {
        for atv in der_children(rdn.content) {
            let pair = der_children(atv.content);
            if pair.len() == 2 && pair[0].tag == 0x06 && oid_to_string(pair[0].content) == "2.5.4.3" {
                cn = String::from_utf8_lossy(pair[1].content).to_string();
            }
        }
    }
    // SPKI
    let spki = der_children(fields[idx + 5].content);
    let (mut alg_oid, mut curve_oid, mut pubkey) = (String::new(), String::new(), Vec::new());
    if spki.len() >= 2 {
        let alg = der_children(spki[0].content);
        if !alg.is_empty() && alg[0].tag == 0x06 {
            alg_oid = oid_to_string(alg[0].content);
        }
        if alg.len() >= 2 && alg[1].tag == 0x06 {
            curve_oid = oid_to_string(alg[1].content);
        }
        if spki[1].tag == 0x03 && !spki[1].content.is_empty() {
            pubkey = spki[1].content[1..].to_vec();
        }
    }
    // SAN extension（[3] explicit）
    let mut sans = Vec::new();
    for f in fields.iter().skip(idx + 6) {
        if f.tag != 0xa3 {
            continue;
        }
        for seq in der_children(f.content) {
            for ext in der_children(seq.content) {
                let eparts = der_children(ext.content);
                if eparts.len() >= 2
                    && eparts[0].tag == 0x06
                    && oid_to_string(eparts[0].content) == "2.5.29.17"
                {
                    let value = eparts.last().unwrap();
                    if let Some((san_seq, _)) = der_read(value.content) {
                        push_san_entries(&mut sans, san_seq.content);
                    }
                }
            }
        }
    }
    let servable = alg_oid == "1.2.840.10045.2.1"
        && curve_oid == "1.2.840.10045.3.1.7"
        && pubkey.len() == 65
        && pubkey[0] == 0x04;
    Ok(CertInfo {
        fingerprint_sha256: sha256_hex(der),
        not_before_ms: nb,
        not_after_ms: na,
        sans,
        spki_algorithm: alg_oid,
        curve_oid,
        public_key: pubkey,
        servable,
        subject_cn: cn,
    })
}


/// 從 PKCS#8 / SEC1 私鑰 DER 取 P-256 scalar
pub fn parse_p256_private_key_der(der: &[u8]) -> Result<Big256, String> {
    let (top, _) = der_read(der).ok_or("私鑰 DER 解析失敗")?;
    let fields = der_children(top.content);
    // PKCS#8: SEQ(version, algId, OCTET STRING(sec1))
    // SEC1:   SEQ(version, OCTET STRING(d), [0]?, [1]?)
    for f in &fields {
        if f.tag == 0x04 {
            if f.content.len() == 32 {
                // SEC1 直接 scalar（或 PKCS8 內層剛好 32 不可能，sec1 較長）
                let d = big_from_bytes_be(f.content);
                if d != [0; 4] && big_cmp(&d, &P256_N) == std::cmp::Ordering::Less {
                    return Ok(d);
                }
            }
            // PKCS#8 內層 SEC1
            if let Ok(d) = parse_p256_private_key_der(f.content) {
                return Ok(d);
            }
        }
    }
    Err("私鑰不是 EC P-256（PKCS#8/SEC1）；RSA/Ed25519 私鑰本機 TLS 不支援服務".into())
}

/// Phase3 深度攤平：SAN 條目（dNSName / iPAddress）收集。
fn push_san_entries(sans: &mut Vec<String>, content: &[u8]) {
    for entry in der_children(content) {
        match entry.tag {
            0x82 => sans.push(String::from_utf8_lossy(entry.content).to_string()),
            0x87 if entry.content.len() == 4 => sans.push(format!(
                "{}.{}.{}.{}",
                entry.content[0], entry.content[1], entry.content[2], entry.content[3]
            )),
            0x87 if entry.content.len() == 16 => {
                let mut octets = [0u8; 16];
                octets.copy_from_slice(entry.content);
                sans.push(std::net::Ipv6Addr::from(octets).to_string());
            }
            _ => {}
        }
    }
}
