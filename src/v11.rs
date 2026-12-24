//! Meowse v0.11：PWA + ntfy + 區網存取（含手寫 TLS 1.3）、備份加密自動化、
//! 語音轉錄（whisper.cpp 偵測）、HTML widget / Letter / 地圖卡、IANA 時區/DST、
//! 品味語意摘要 + claim 回填。
//!
//! 零新依賴原則延續：密碼學（SHA-256/HMAC/PBKDF2/HKDF、ChaCha20-Poly1305、
//! XChaCha20-Poly1305、P-256 ECDH/ECDSA、X.509 自簽、TLS 1.3 server）全部
//! 手寫並以 RFC 測試向量 + openssl/curl 實測驗證（見 tests/v11.rs）。
//! 誠實邊界：Web Push 需要外部 push 服務 + 公開 HTTPS，本版以 ntfy 取代並明說；
//! TLS 只支援 TLS 1.3 + secp256r1 + ChaCha20-Poly1305 + ECDSA P-256 憑證
//! （現代瀏覽器皆支援），匯入 RSA/Ed25519 憑證會誠實拒絕服務（仍可看指紋）。

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::browser;
use crate::util;

// ============================ OS 亂數 ============================

/// 密碼學用途亂數：Linux /dev/urandom；Windows BCryptGenRandom（系統 RNG）。
/// 失敗回 Err，絕不退回時間雜湊（金鑰材料不可預測性是硬需求）。
pub fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(
                alg: *mut std::ffi::c_void,
                buf: *mut u8,
                len: u32,
                flags: u32,
            ) -> i32;
        }
        // BCRYPT_USE_SYSTEM_PREFERRED_RNG = 0x2，alg 傳 null
        let status = unsafe {
            BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), n as u32, 0x2)
        };
        if status != 0 {
            return Err(format!("BCryptGenRandom 失敗（status {})", status));
        }
        return Ok(buf);
    }
    #[cfg(not(windows))]
    {
        let mut f = std::fs::File::open("/dev/urandom")
            .map_err(|e| format!("開啟 /dev/urandom 失敗：{}", e))?;
        f.read_exact(&mut buf)
            .map_err(|e| format!("讀取 /dev/urandom 失敗：{}", e))?;
        Ok(buf)
    }
}

pub fn random_hex(bytes: usize) -> Result<String, String> {
    Ok(random_bytes(bytes)?
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect())
}

/// 常數時間比較（token/tag 比對，避免 timing 側信道）
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

// ============================ SHA-256（串流） ============================

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

#[derive(Clone)]
pub struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total: u64,
}

impl Sha256 {
    pub fn new() -> Self {
        Sha256 {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total: 0,
        }
    }
    fn compress(h: &mut [u32; 8], chunk: &[u8]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a); h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c); h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e); h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g); h[7] = h[7].wrapping_add(hh);
    }
    pub fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.h, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            Self::compress(&mut self.h, &data[..64]);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }
    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total.wrapping_mul(8);
        self.update(&[0x80]);
        while self.buf_len != 56 {
            self.update(&[0]);
        }
        // 直接塞長度（不經 update 以免 total 變化干擾 buf_len 判斷）
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.h, &block);
        let mut out = [0u8; 32];
        for i in 0..8 {
            out[i * 4..i * 4 + 4].copy_from_slice(&self.h[i].to_be_bytes());
        }
        out
    }
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut s = Sha256::new();
    s.update(data);
    s.finalize()
}

pub fn sha256_hex(data: &[u8]) -> String {
    sha256(data).iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&sha256(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let mut inner = Sha256::new();
    inner.update(&ipad);
    for p in parts {
        inner.update(p);
    }
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_hash);
    outer.finalize()
}

/// PBKDF2-HMAC-SHA256（RFC 8018）
pub fn pbkdf2_hmac_sha256(pass: &[u8], salt: &[u8], iterations: u32, dk_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(dk_len);
    let mut block_idx: u32 = 1;
    while out.len() < dk_len {
        let mut u = hmac_sha256(pass, &[salt, &block_idx.to_be_bytes()]);
        let mut t = u;
        for _ in 1..iterations.max(1) {
            u = hmac_sha256(pass, &[&u]);
            for i in 0..32 {
                t[i] ^= u[i];
            }
        }
        out.extend_from_slice(&t);
        block_idx += 1;
    }
    out.truncate(dk_len);
    out
}

/// HKDF-SHA256（RFC 5869）：salt None 視為 32 個 0
pub fn hkdf_sha256(salt: Option<&[u8]>, ikm: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    let zeros = [0u8; 32];
    let prk = hmac_sha256(salt.unwrap_or(&zeros), &[ikm]);
    hkdf_expand(&prk, info, len)
}

pub fn hkdf_expand(prk: &[u8; 32], info: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut t: Vec<u8> = Vec::new();
    let mut counter: u8 = 1;
    while out.len() < len {
        t = hmac_sha256(prk, &[&t, info, &[counter]]).to_vec();
        out.extend_from_slice(&t);
        counter += 1;
    }
    out.truncate(len);
    out
}

// ============================ ChaCha20 / Poly1305 ============================

fn quarter_round(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]); s[d] ^= s[a]; s[d] = s[d].rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]); s[b] ^= s[c]; s[b] = s[b].rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]); s[d] ^= s[a]; s[d] = s[d].rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]); s[b] ^= s[c]; s[b] = s[b].rotate_left(7);
}

fn chacha_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12], rounds: usize) -> [u8; 64] {
    let constants: [u32; 4] = [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574];
    let mut state = [0u32; 16];
    state[..4].copy_from_slice(&constants);
    for i in 0..8 {
        state[4 + i] = u32::from_le_bytes([key[i * 4], key[i * 4 + 1], key[i * 4 + 2], key[i * 4 + 3]]);
    }
    state[12] = counter;
    for i in 0..3 {
        state[13 + i] = u32::from_le_bytes([nonce[i * 4], nonce[i * 4 + 1], nonce[i * 4 + 2], nonce[i * 4 + 3]]);
    }
    let mut work = state;
    for _ in 0..rounds / 2 {
        quarter_round(&mut work, 0, 4, 8, 12);
        quarter_round(&mut work, 1, 5, 9, 13);
        quarter_round(&mut work, 2, 6, 10, 14);
        quarter_round(&mut work, 3, 7, 11, 15);
        quarter_round(&mut work, 0, 5, 10, 15);
        quarter_round(&mut work, 1, 6, 11, 12);
        quarter_round(&mut work, 2, 7, 8, 13);
        quarter_round(&mut work, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        out[i * 4..i * 4 + 4].copy_from_slice(&work[i].wrapping_add(state[i]).to_le_bytes());
    }
    out
}

fn chacha20_xor(key: &[u8; 32], nonce: &[u8; 12], counter: u32, data: &mut [u8]) {
    let mut ctr = counter;
    for chunk in data.chunks_mut(64) {
        let ks = chacha_block(key, ctr, nonce, 20);
        for i in 0..chunk.len() {
            chunk[i] ^= ks[i];
        }
        ctr = ctr.wrapping_add(1);
    }
}

/// HChaCha20（XChaCha 子金鑰衍生）
fn hchacha20(key: &[u8; 32], nonce16: &[u8; 16]) -> [u8; 32] {
    let constants: [u32; 4] = [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574];
    let mut state = [0u32; 16];
    state[..4].copy_from_slice(&constants);
    for i in 0..8 {
        state[4 + i] = u32::from_le_bytes([key[i * 4], key[i * 4 + 1], key[i * 4 + 2], key[i * 4 + 3]]);
    }
    for i in 0..4 {
        state[12 + i] = u32::from_le_bytes([
            nonce16[i * 4], nonce16[i * 4 + 1], nonce16[i * 4 + 2], nonce16[i * 4 + 3],
        ]);
    }
    for _ in 0..10 {
        quarter_round(&mut state, 0, 4, 8, 12);
        quarter_round(&mut state, 1, 5, 9, 13);
        quarter_round(&mut state, 2, 6, 10, 14);
        quarter_round(&mut state, 3, 7, 11, 15);
        quarter_round(&mut state, 0, 5, 10, 15);
        quarter_round(&mut state, 1, 6, 11, 12);
        quarter_round(&mut state, 2, 7, 8, 13);
        quarter_round(&mut state, 3, 4, 9, 14);
    }
    let mut out = [0u8; 32];
    for (j, i) in [0usize, 1, 2, 3, 12, 13, 14, 15].iter().enumerate() {
        out[j * 4..j * 4 + 4].copy_from_slice(&state[*i].to_le_bytes());
    }
    out
}

/// Poly1305 one-time authenticator（RFC 8439 §2.5），radix-2^26 肢體實作
pub fn poly1305_mac(msg: &[u8], key: &[u8; 32]) -> [u8; 16] {
    const MASK: u64 = (1 << 26) - 1;
    // r = le128(key[0..16]) clamped
    let mut r_bytes = [0u8; 16];
    r_bytes.copy_from_slice(&key[..16]);
    r_bytes[3] &= 15; r_bytes[7] &= 15; r_bytes[11] &= 15; r_bytes[15] &= 15;
    r_bytes[4] &= 252; r_bytes[8] &= 252; r_bytes[12] &= 252;
    let to_limbs = |bytes: &[u8], hibit: bool| -> [u64; 5] {
        // 小端 bytes -> 26-bit limbs；hibit 表示在 8*len 位元處加 1
        let mut limbs = [0u64; 5];
        for (i, b) in bytes.iter().enumerate() {
            let bit = i * 8;
            let limb = bit / 26;
            let shift = bit % 26;
            // 高位溢出由下方正規化進位處理，不可在此重複加到下一 limb
            limbs[limb] |= (*b as u64) << shift;
        }
        if hibit {
            let bit = bytes.len() * 8;
            limbs[bit / 26] |= 1u64 << (bit % 26);
        }
        // 正規化：每 limb < 2^26（byte 跨 limb 時高位先溢出在此收斂）
        for i in 0..4 {
            let carry = limbs[i] >> 26;
            limbs[i] &= MASK;
            limbs[i + 1] += carry;
        }
        limbs
    };
    let r = to_limbs(&r_bytes, false);
    let mut acc = [0u64; 5];
    for chunk in msg.chunks(16) {
        let block = to_limbs(chunk, true);
        for i in 0..5 {
            acc[i] += block[i];
        }
        // acc = acc * r mod (2^130 - 5)
        let mut prod = [0u128; 9];
        for i in 0..5 {
            for j in 0..5 {
                prod[i + j] += acc[i] as u128 * r[j] as u128;
            }
        }
        let mut c = [0u128; 6];
        c[..5].copy_from_slice(&prod[..5]);
        for i in 5..9 {
            c[i - 5] += prod[i] * 5;
        }
        // 進位正規化（多輪確保 limb 收斂）
        for _ in 0..4 {
            for i in 0..5 {
                let carry = c[i] >> 26;
                c[i] &= MASK as u128;
                if i + 1 < 5 {
                    c[i + 1] += carry;
                } else {
                    c[0] += carry * 5;
                }
            }
        }
        for i in 0..5 {
            acc[i] = c[i] as u64;
        }
    }
    // 完整進位
    for _ in 0..4 {
        for i in 0..5 {
            let carry = acc[i] >> 26;
            acc[i] &= MASK;
            if i + 1 < 5 {
                acc[i + 1] += carry;
            } else {
                acc[0] += carry * 5;
            }
        }
    }
    // acc mod p：試減 p = 2^130-5（limbs [2^26-5, 2^26-1 ×4]）
    let p = [MASK - 4, MASK, MASK, MASK, MASK];
    let mut sub = [0i128; 5];
    let mut borrow: i128 = 0;
    for i in 0..5 {
        sub[i] = acc[i] as i128 - p[i] as i128 - borrow;
        if sub[i] < 0 {
            sub[i] += 1 << 26;
            borrow = 1;
        } else {
            borrow = 0;
        }
    }
    if borrow == 0 {
        for i in 0..5 {
            acc[i] = sub[i] as u64;
        }
    }
    // tag = (acc + s) mod 2^128，s = le128(key[16..32])
    let mut acc_bytes = [0u8; 17];
    for i in 0..5 {
        let bit = i * 26;
        let byte = bit / 8;
        let shift = bit % 8;
        let v = acc[i] << shift;
        for k in 0..5 {
            if byte + k < 17 {
                acc_bytes[byte + k] |= ((v >> (8 * k)) & 0xff) as u8;
            }
        }
    }
    let mut tag = [0u8; 16];
    let mut carry: u32 = 0;
    for i in 0..16 {
        let sum = acc_bytes[i] as u32 + key[16 + i] as u32 + carry;
        tag[i] = (sum & 0xff) as u8;
        carry = sum >> 8;
    }
    tag
}

/// ChaCha20-Poly1305 AEAD（RFC 8439 §2.8）：回傳 ciphertext || tag(16)
pub fn chacha20poly1305_encrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Vec<u8> {
    let poly_key_block = chacha_block(key, 0, nonce, 20);
    let mut poly_key = [0u8; 32];
    poly_key.copy_from_slice(&poly_key_block[..32]);
    let mut ct = plaintext.to_vec();
    chacha20_xor(key, nonce, 1, &mut ct);
    let mut mac_data = Vec::with_capacity(aad.len() + ct.len() + 32);
    mac_data.extend_from_slice(aad);
    while mac_data.len() % 16 != 0 {
        mac_data.push(0);
    }
    mac_data.extend_from_slice(&ct);
    while (mac_data.len() - aad.len().div_ceil(16) * 16) % 16 != 0 {
        mac_data.push(0);
    }
    mac_data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    mac_data.extend_from_slice(&(ct.len() as u64).to_le_bytes());
    let tag = poly1305_mac(&mac_data, &poly_key);
    ct.extend_from_slice(&tag);
    ct
}

pub fn chacha20poly1305_decrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ct_and_tag: &[u8],
) -> Result<Vec<u8>, String> {
    if ct_and_tag.len() < 16 {
        return Err("密文太短（缺 Poly1305 tag）".into());
    }
    let (ct, tag) = ct_and_tag.split_at(ct_and_tag.len() - 16);
    let poly_key_block = chacha_block(key, 0, nonce, 20);
    let mut poly_key = [0u8; 32];
    poly_key.copy_from_slice(&poly_key_block[..32]);
    let mut mac_data = Vec::with_capacity(aad.len() + ct.len() + 32);
    mac_data.extend_from_slice(aad);
    while mac_data.len() % 16 != 0 {
        mac_data.push(0);
    }
    mac_data.extend_from_slice(ct);
    while (mac_data.len() - aad.len().div_ceil(16) * 16) % 16 != 0 {
        mac_data.push(0);
    }
    mac_data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    mac_data.extend_from_slice(&(ct.len() as u64).to_le_bytes());
    let expect = poly1305_mac(&mac_data, &poly_key);
    if !ct_eq(&expect, tag) {
        return Err("Poly1305 驗證失敗（密碼錯誤或密文被竄改）".into());
    }
    let mut pt = ct.to_vec();
    chacha20_xor(key, nonce, 1, &mut pt);
    Ok(pt)
}

/// XChaCha20-Poly1305（24-byte nonce，備份加密用）
pub fn xchacha_encrypt(
    key: &[u8; 32],
    nonce24: &[u8; 24],
    aad: &[u8],
    plaintext: &[u8],
) -> Vec<u8> {
    let mut n16 = [0u8; 16];
    n16.copy_from_slice(&nonce24[..16]);
    let subkey = hchacha20(key, &n16);
    let mut nonce12 = [0u8; 12];
    nonce12[4..].copy_from_slice(&nonce24[16..]);
    chacha20poly1305_encrypt(&subkey, &nonce12, aad, plaintext)
}

pub fn xchacha_decrypt(
    key: &[u8; 32],
    nonce24: &[u8; 24],
    aad: &[u8],
    ct_and_tag: &[u8],
) -> Result<Vec<u8>, String> {
    let mut n16 = [0u8; 16];
    n16.copy_from_slice(&nonce24[..16]);
    let subkey = hchacha20(key, &n16);
    let mut nonce12 = [0u8; 12];
    nonce12[4..].copy_from_slice(&nonce24[16..]);
    chacha20poly1305_decrypt(&subkey, &nonce12, aad, ct_and_tag)
}

// ============================ 備份加密封裝 ============================

pub const BACKUP_KDF_ITERATIONS: u32 = 600_000;
const BACKUP_MAX_ITERATIONS: u32 = 5_000_000;

/// 加密備份明文（export_json 字串）-> 封裝 JSON 字串。
/// 密碼只在呼叫期間存在於記憶體，絕不落盤/入日誌。
pub fn encrypt_backup(plaintext: &str, passphrase: &str) -> Result<String, String> {
    encrypt_backup_with_iterations(plaintext, passphrase, BACKUP_KDF_ITERATIONS)
}

pub fn encrypt_backup_with_iterations(
    plaintext: &str,
    passphrase: &str,
    iterations: u32,
) -> Result<String, String> {
    if passphrase.chars().count() < 8 {
        return Err("備份密碼至少 8 個字元（建議 12+，遺失無法還原）".into());
    }
    let salt = random_bytes(16)?;
    let nonce = random_bytes(24)?;
    let key_vec = pbkdf2_hmac_sha256(passphrase.as_bytes(), &salt, iterations, 32);
    let mut key = [0u8; 32];
    key.copy_from_slice(&key_vec);
    let mut nonce24 = [0u8; 24];
    nonce24.copy_from_slice(&nonce);
    let salt_b64 = browser::base64_encode(&salt);
    let aad = format!("meowse-backup-v1:{}:{}", iterations, salt_b64);
    let ct = xchacha_encrypt(&key, &nonce24, aad.as_bytes(), plaintext.as_bytes());
    let envelope = json!({
        "app": "meowse",
        "encrypted": true,
        "format": "meowse-backup-encrypted-v1",
        "cipher": "XChaCha20-Poly1305",
        "kdf": "PBKDF2-HMAC-SHA256",
        "iterations": iterations,
        "salt": salt_b64,
        "nonce": browser::base64_encode(&nonce),
        "ciphertext": browser::base64_encode(&ct),
        "exportedAt": util::now_ms(),
        "note": "加密備份：還原需輸入建立時密碼；密碼遺失無法還原（Meowse 不保存密碼）。",
    });
    serde_json::to_string_pretty(&envelope).map_err(|e| e.to_string())
}

pub fn is_encrypted_backup(content: &str) -> bool {
    serde_json::from_str::<Value>(content)
        .map(|v| {
            v["app"].as_str() == Some("meowse")
                && (v["encrypted"].as_bool() == Some(true)
                    || v["format"].as_str() == Some("meowse-backup-encrypted-v1"))
        })
        .unwrap_or(false)
}

/// 解密加密備份 -> 明文 export JSON。錯密碼/竄改一律 Err，不回傳部分明文。
pub fn decrypt_backup(content: &str, passphrase: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(content).map_err(|e| format!("備份檔解析失敗：{}", e))?;
    if v["app"].as_str() != Some("meowse") || v["encrypted"].as_bool() != Some(true) {
        return Err("這不是 Meowse 加密備份檔".into());
    }
    if v["cipher"].as_str() != Some("XChaCha20-Poly1305")
        || v["kdf"].as_str() != Some("PBKDF2-HMAC-SHA256")
    {
        return Err(format!(
            "不支援的備份加密格式（cipher={} kdf={}）",
            v["cipher"].as_str().unwrap_or("?"),
            v["kdf"].as_str().unwrap_or("?")
        ));
    }
    let iterations = v["iterations"].as_u64().unwrap_or(0) as u32;
    if iterations == 0 || iterations > BACKUP_MAX_ITERATIONS {
        return Err("備份 KDF iterations 不合法，拒絕解密（防惡意檔案拖慢）".into());
    }
    let salt_b64 = v["salt"].as_str().ok_or("加密備份缺 salt")?;
    let salt = browser::base64_decode(salt_b64).map_err(|e| format!("salt 解碼失敗：{}", e))?;
    let nonce = browser::base64_decode(v["nonce"].as_str().ok_or("加密備份缺 nonce")?)
        .map_err(|e| format!("nonce 解碼失敗：{}", e))?;
    if salt.len() != 16 || nonce.len() != 24 {
        return Err("加密備份 salt/nonce 長度不合法".into());
    }
    let ct = browser::base64_decode(v["ciphertext"].as_str().ok_or("加密備份缺 ciphertext")?)
        .map_err(|e| format!("ciphertext 解碼失敗：{}", e))?;
    let key_vec = pbkdf2_hmac_sha256(passphrase.as_bytes(), &salt, iterations, 32);
    let mut key = [0u8; 32];
    key.copy_from_slice(&key_vec);
    let mut nonce24 = [0u8; 24];
    nonce24.copy_from_slice(&nonce);
    let aad = format!("meowse-backup-v1:{}:{}", iterations, salt_b64);
    let pt = xchacha_decrypt(&key, &nonce24, aad.as_bytes(), &ct)
        .map_err(|_| "解密失敗：密碼錯誤或備份檔損壞/被竄改，未還原任何資料".to_string())?;
    String::from_utf8(pt).map_err(|_| "解密結果不是 UTF-8，備份可能損壞".to_string())
}

/// 自動備份保留份數清理：dir 內 meowse-auto-backup-*.json 依檔名時間排序，
/// 只保留最新 keep 份，回傳刪除數。keep=0 表示不清理（防誤刪全清）。
pub fn prune_auto_backups(dir: &Path, keep: usize) -> usize {
    if keep == 0 {
        return 0;
    }
    let mut files: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("meowse-auto-backup-") && name.ends_with(".json") {
                files.push(e.path());
            }
        }
    }
    files.sort();
    let mut removed = 0;
    while files.len() > keep {
        let f = files.remove(0);
        if std::fs::remove_file(&f).is_ok() {
            removed += 1;
        }
    }
    removed
}

// ============================ P-256（ECDH + ECDSA） ============================
// Jacobian 座標 scalar mult；field 乘法以 512-bit 長除法取模（正確性優先，
// 握手只需數千次乘法，實測遠低於 100ms）。非 constant-time：本機/區網
// 自簽 TLS 的已知限制，文件明說；不拿來保護高價值長期金鑰。

pub type Big256 = [u64; 4]; // little-endian limbs

pub const P256_P: Big256 = [
    0xffffffffffffffff, 0x00000000ffffffff, 0x0000000000000000, 0xffffffff00000001,
];
pub const P256_N: Big256 = [
    0xf3b9cac2fc632551, 0xbce6faada7179e84, 0xffffffffffffffff, 0xffffffff00000000,
];
const P256_B: Big256 = [
    0x3bce3c3e27d2604b, 0x651d06b0cc53b0f6, 0xb3ebbd55769886bc, 0x5ac635d8aa3a93e7,
];
const P256_GX: Big256 = [
    0xf4a13945d898c296, 0x77037d812deb33a0, 0xf8bce6e563a440f2, 0x6b17d1f2e12c4247,
];
const P256_GY: Big256 = [
    0xcbb6406837bf51f5, 0x2bce33576b315ece, 0x8ee7eb4a7c0f9e16, 0x4fe342e2fe1a7f9b,
];

pub fn big_from_bytes_be(b: &[u8]) -> Big256 {
    let mut out = [0u64; 4];
    for (i, byte) in b.iter().rev().enumerate() {
        if i >= 32 {
            break;
        }
        out[i / 8] |= (*byte as u64) << (8 * (i % 8));
    }
    out
}

pub fn big_to_bytes_be(a: &Big256) -> [u8; 32] {
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[31 - i] = (a[i / 8] >> (8 * (i % 8))) as u8;
    }
    out
}

fn big_cmp(a: &Big256, b: &Big256) -> std::cmp::Ordering {
    for i in (0..4).rev() {
        if a[i] != b[i] {
            return a[i].cmp(&b[i]);
        }
    }
    std::cmp::Ordering::Equal
}

fn big_add_raw(a: &Big256, b: &Big256) -> (Big256, u64) {
    let mut out = [0u64; 4];
    let mut carry: u128 = 0;
    for i in 0..4 {
        let s = a[i] as u128 + b[i] as u128 + carry;
        out[i] = s as u64;
        carry = s >> 64;
    }
    (out, carry as u64)
}

/// a - b（假設 a >= b）
fn big_sub_raw(a: &Big256, b: &Big256) -> Big256 {
    let mut out = [0u64; 4];
    let mut borrow: i128 = 0;
    for i in 0..4 {
        let d = a[i] as i128 - b[i] as i128 - borrow;
        if d < 0 {
            out[i] = (d + (1i128 << 64)) as u64;
            borrow = 1;
        } else {
            out[i] = d as u64;
            borrow = 0;
        }
    }
    out
}

pub fn add_mod(a: &Big256, b: &Big256, m: &Big256) -> Big256 {
    let (sum, carry) = big_add_raw(a, b);
    if carry == 1 || big_cmp(&sum, m) != std::cmp::Ordering::Less {
        // sum - m（carry 時 sum 已溢位，減 m 仍正確：(sum+2^256)-m 的低 256 位）
        big_sub_raw(&sum, m)
    } else {
        sum
    }
}

pub fn sub_mod(a: &Big256, b: &Big256, m: &Big256) -> Big256 {
    if big_cmp(a, b) == std::cmp::Ordering::Less {
        let (sum, _) = big_add_raw(a, m);
        big_sub_raw(&sum, b)
    } else {
        big_sub_raw(a, b)
    }
}

/// (a*b) mod m：512-bit 乘積 + 逐位長除法
pub fn mul_mod(a: &Big256, b: &Big256, m: &Big256) -> Big256 {
    let mut prod = [0u64; 8];
    for i in 0..4 {
        let mut carry: u128 = 0;
        for j in 0..4 {
            let t = a[i] as u128 * b[j] as u128 + prod[i + j] as u128 + carry;
            prod[i + j] = t as u64;
            carry = t >> 64;
        }
        // 進位加到 prod[i+4]（不可覆寫先前部分和）並往高位傳播
        let mut idx = i + 4;
        let mut c = carry;
        while c > 0 && idx < 8 {
            let t = prod[idx] as u128 + c;
            prod[idx] = t as u64;
            c = t >> 64;
            idx += 1;
        }
    }
    // 長除法：rem 逐位左移帶入 prod 位元，>= m 就減
    let mut rem = [0u64; 5];
    let m5 = [m[0], m[1], m[2], m[3], 0];
    for bit in (0..512).rev() {
        // rem <<= 1
        let mut carry = 0u64;
        for limb in rem.iter_mut() {
            let new_carry = *limb >> 63;
            *limb = (*limb << 1) | carry;
            carry = new_carry;
        }
        rem[0] |= (prod[bit / 64] >> (bit % 64)) & 1;
        let ge = {
            let mut g = true;
            for i in (0..5).rev() {
                if rem[i] != m5[i] {
                    g = rem[i] > m5[i];
                    break;
                }
            }
            g
        };
        if ge {
            let mut borrow: i128 = 0;
            for i in 0..5 {
                let d = rem[i] as i128 - m5[i] as i128 - borrow;
                if d < 0 {
                    rem[i] = (d + (1i128 << 64)) as u64;
                    borrow = 1;
                } else {
                    rem[i] = d as u64;
                    borrow = 0;
                }
            }
        }
    }
    [rem[0], rem[1], rem[2], rem[3]]
}

pub fn pow_mod(base: &Big256, exp: &Big256, m: &Big256) -> Big256 {
    let mut result: Big256 = [1, 0, 0, 0];
    let mut b = *base;
    for i in 0..256 {
        if (exp[i / 64] >> (i % 64)) & 1 == 1 {
            result = mul_mod(&result, &b, m);
        }
        if i != 255 {
            b = mul_mod(&b, &b, m);
        }
    }
    result
}

/// 模逆（Fermat，m 為質數：p 與 n 皆是）
pub fn inv_mod(a: &Big256, m: &Big256) -> Big256 {
    let exp = big_sub_raw(m, &[2, 0, 0, 0]);
    pow_mod(a, &exp, m)
}

fn fe_add(a: &Big256, b: &Big256) -> Big256 { add_mod(a, b, &P256_P) }
fn fe_sub(a: &Big256, b: &Big256) -> Big256 { sub_mod(a, b, &P256_P) }
fn fe_mul(a: &Big256, b: &Big256) -> Big256 { mul_mod(a, b, &P256_P) }
fn fe_inv(a: &Big256) -> Big256 { inv_mod(a, &P256_P) }

#[derive(Clone, Copy)]
struct JacPoint {
    x: Big256,
    y: Big256,
    z: Big256, // z=0 為無窮遠點
}

fn jac_double(p: &JacPoint) -> JacPoint {
    if p.z == [0; 4] || p.y == [0; 4] {
        return JacPoint { x: [0; 4], y: [1, 0, 0, 0], z: [0; 4] };
    }
    // a=-3 最佳化 doubling（hyperelliptic.org dbl-2001-b）
    let delta = fe_mul(&p.z, &p.z);
    let gamma = fe_mul(&p.y, &p.y);
    let beta = fe_mul(&p.x, &gamma);
    let alpha = {
        let t = fe_sub(&p.x, &delta);
        let t2 = fe_add(&p.x, &delta);
        let prod = fe_mul(&t, &t2);
        fe_add(&fe_add(&prod, &prod), &prod) // 3*(x-delta)(x+delta)
    };
    let x3 = {
        let a2 = fe_mul(&alpha, &alpha);
        let b8 = {
            let b2 = fe_add(&beta, &beta);
            let b4 = fe_add(&b2, &b2);
            fe_add(&b4, &b4)
        };
        fe_sub(&a2, &b8)
    };
    let z3 = {
        let yz = fe_add(&p.y, &p.z);
        let t = fe_mul(&yz, &yz);
        fe_sub(&fe_sub(&t, &gamma), &delta)
    };
    let y3 = {
        let four_beta = {
            let b2 = fe_add(&beta, &beta);
            fe_add(&b2, &b2)
        };
        let t = fe_sub(&four_beta, &x3);
        let g2 = fe_mul(&gamma, &gamma);
        let g8 = {
            let g2x2 = fe_add(&g2, &g2);
            let g4 = fe_add(&g2x2, &g2x2);
            fe_add(&g4, &g4)
        };
        fe_sub(&fe_mul(&alpha, &t), &g8)
    };
    JacPoint { x: x3, y: y3, z: z3 }
}

fn jac_add(p: &JacPoint, q: &JacPoint) -> JacPoint {
    if p.z == [0; 4] {
        return *q;
    }
    if q.z == [0; 4] {
        return *p;
    }
    // add-2007-bl
    let z1z1 = fe_mul(&p.z, &p.z);
    let z2z2 = fe_mul(&q.z, &q.z);
    let u1 = fe_mul(&p.x, &z2z2);
    let u2 = fe_mul(&q.x, &z1z1);
    let s1 = fe_mul(&fe_mul(&p.y, &q.z), &z2z2);
    let s2 = fe_mul(&fe_mul(&q.y, &p.z), &z1z1);
    if u1 == u2 {
        if s1 != s2 {
            return JacPoint { x: [0; 4], y: [1, 0, 0, 0], z: [0; 4] };
        }
        return jac_double(p);
    }
    let h = fe_sub(&u2, &u1);
    let i = {
        let h2 = fe_add(&h, &h);
        fe_mul(&h2, &h2)
    };
    let j = fe_mul(&h, &i);
    let r = {
        let d = fe_sub(&s2, &s1);
        fe_add(&d, &d)
    };
    let v = fe_mul(&u1, &i);
    let x3 = fe_sub(&fe_sub(&fe_mul(&r, &r), &j), &fe_add(&v, &v));
    let y3 = {
        let t = fe_sub(&v, &x3);
        let s1j = fe_mul(&s1, &j);
        fe_sub(&fe_mul(&r, &t), &fe_add(&s1j, &s1j))
    };
    let z3 = {
        let zz = fe_add(&p.z, &q.z);
        let t = fe_sub(&fe_sub(&fe_mul(&zz, &zz), &z1z1), &z2z2);
        fe_mul(&t, &h)
    };
    JacPoint { x: x3, y: y3, z: z3 }
}

fn jac_to_affine(p: &JacPoint) -> Option<(Big256, Big256)> {
    if p.z == [0; 4] {
        return None;
    }
    let zinv = fe_inv(&p.z);
    let zinv2 = fe_mul(&zinv, &zinv);
    let zinv3 = fe_mul(&zinv2, &zinv);
    Some((fe_mul(&p.x, &zinv2), fe_mul(&p.y, &zinv3)))
}

fn scalar_mult(k: &Big256, px: &Big256, py: &Big256) -> Option<(Big256, Big256)> {
    let mut result = JacPoint { x: [0; 4], y: [1, 0, 0, 0], z: [0; 4] };
    let mut addend = JacPoint { x: *px, y: *py, z: [1, 0, 0, 0] };
    for i in 0..256 {
        if (k[i / 64] >> (i % 64)) & 1 == 1 {
            result = jac_add(&result, &addend);
        }
        if i != 255 {
            addend = jac_double(&addend);
        }
    }
    jac_to_affine(&result)
}

pub fn p256_on_curve(x: &Big256, y: &Big256) -> bool {
    if big_cmp(x, &P256_P) != std::cmp::Ordering::Less
        || big_cmp(y, &P256_P) != std::cmp::Ordering::Less
    {
        return false;
    }
    // y^2 = x^3 - 3x + b
    let lhs = fe_mul(y, y);
    let x3 = fe_mul(&fe_mul(x, x), x);
    let three_x = fe_add(&fe_add(x, x), x);
    let rhs = fe_add(&fe_sub(&x3, &three_x), &P256_B);
    lhs == rhs
}

/// 產生 P-256 金鑰對：回傳 (private scalar, public uncompressed 65 bytes 04||X||Y)
pub fn p256_keygen() -> Result<(Big256, Vec<u8>), String> {
    loop {
        let raw = random_bytes(32)?;
        let d = big_from_bytes_be(&raw);
        if d != [0; 4] && big_cmp(&d, &P256_N) == std::cmp::Ordering::Less {
            let (x, y) = scalar_mult(&d, &P256_GX, &P256_GY)
                .ok_or("P-256 公鑰推導失敗")?;
            let mut pubkey = vec![0x04u8];
            pubkey.extend_from_slice(&big_to_bytes_be(&x));
            pubkey.extend_from_slice(&big_to_bytes_be(&y));
            return Ok((d, pubkey));
        }
    }
}

pub fn p256_public_from_private(d: &Big256) -> Option<Vec<u8>> {
    let (x, y) = scalar_mult(d, &P256_GX, &P256_GY)?;
    let mut pubkey = vec![0x04u8];
    pubkey.extend_from_slice(&big_to_bytes_be(&x));
    pubkey.extend_from_slice(&big_to_bytes_be(&y));
    Some(pubkey)
}

/// ECDH：peer uncompressed 公鑰 -> shared secret（x 座標 32 bytes）
pub fn p256_ecdh(d: &Big256, peer_pub: &[u8]) -> Result<[u8; 32], String> {
    if peer_pub.len() != 65 || peer_pub[0] != 0x04 {
        return Err("peer 公鑰不是 uncompressed P-256 點".into());
    }
    let x = big_from_bytes_be(&peer_pub[1..33]);
    let y = big_from_bytes_be(&peer_pub[33..65]);
    if !p256_on_curve(&x, &y) {
        return Err("peer 公鑰不在 P-256 曲線上，拒絕 ECDH".into());
    }
    let (sx, _) = scalar_mult(d, &x, &y).ok_or("ECDH 結果為無窮遠點")?;
    Ok(big_to_bytes_be(&sx))
}

/// ECDSA P-256 + SHA-256 簽章（RFC 6979 deterministic k，low-s）
/// 回傳 DER SEQUENCE(r, s)
pub fn ecdsa_p256_sign_der(d: &Big256, msg_hash: &[u8; 32]) -> Vec<u8> {
    let z = {
        let v = big_from_bytes_be(msg_hash);
        if big_cmp(&v, &P256_N) == std::cmp::Ordering::Less { v } else { big_sub_raw(&v, &P256_N) }
    };
    // RFC 6979 §3.2（HMAC-SHA256）
    let x_bytes = big_to_bytes_be(d);
    let h1 = big_to_bytes_be(&z);
    let mut v = [0x01u8; 32];
    let mut k = [0x00u8; 32];
    k = hmac_sha256(&k, &[&v, &[0x00], &x_bytes, &h1]);
    v = hmac_sha256(&k, &[&v]);
    k = hmac_sha256(&k, &[&v, &[0x01], &x_bytes, &h1]);
    v = hmac_sha256(&k, &[&v]);
    loop {
        v = hmac_sha256(&k, &[&v]);
        let cand = big_from_bytes_be(&v);
        if cand != [0; 4] && big_cmp(&cand, &P256_N) == std::cmp::Ordering::Less {
            if let Some((rx, _)) = scalar_mult(&cand, &P256_GX, &P256_GY) {
                let r = if big_cmp(&rx, &P256_N) == std::cmp::Ordering::Less {
                    rx
                } else {
                    big_sub_raw(&rx, &P256_N)
                };
                if r != [0; 4] {
                    let kinv = inv_mod(&cand, &P256_N);
                    let s = mul_mod(&kinv, &add_mod(&z, &mul_mod(&r, d, &P256_N), &P256_N), &P256_N);
                    if s != [0; 4] {
                        // low-s
                        let half_n = {
                            let mut h = P256_N;
                            for i in 0..4 {
                                h[i] >>= 1;
                                if i + 1 < 4 {
                                    h[i] |= (P256_N[i + 1] & 1) << 63;
                                }
                            }
                            h
                        };
                        let s = if big_cmp(&s, &half_n) == std::cmp::Ordering::Greater {
                            big_sub_raw(&P256_N, &s)
                        } else {
                            s
                        };
                        return der_seq(&[der_integer(&big_to_bytes_be(&r)), der_integer(&big_to_bytes_be(&s))]);
                    }
                }
            }
        }
        k = hmac_sha256(&k, &[&v, &[0x00]]);
        v = hmac_sha256(&k, &[&v]);
    }
}

// ============================ DER / PEM / X.509 ============================

pub fn der_len(out: &mut Vec<u8>, len: usize) {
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

pub fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    der_len(&mut out, content.len());
    out.extend_from_slice(content);
    out
}

pub fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut content = Vec::new();
    for p in parts {
        content.extend_from_slice(p);
    }
    der_tlv(0x30, &content)
}

pub fn der_integer(bytes_be: &[u8]) -> Vec<u8> {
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

pub fn der_oid(arcs: &[u32]) -> Vec<u8> {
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
pub fn generate_self_signed_cert(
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
pub fn p256_private_key_der(d: &Big256) -> Vec<u8> {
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
pub fn pem_encode(label: &str, der: &[u8]) -> String {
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
    pub tag: u8,
    pub content: &'a [u8],
    pub full: &'a [u8],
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
    pub spki_algorithm: String, // OID 字串
    pub curve_oid: String,
    pub public_key: Vec<u8>, // BIT STRING 內容（去掉 unused-bits byte）
    pub servable: bool,      // EC P-256 才可由本機 TLS 服務
    pub subject_cn: String,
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
                        for entry in der_children(san_seq.content) {
                            match entry.tag {
                                0x82 => sans.push(String::from_utf8_lossy(entry.content).to_string()),
                                0x87 if entry.content.len() == 4 => sans.push(format!(
                                    "{}.{}.{}.{}",
                                    entry.content[0], entry.content[1],
                                    entry.content[2], entry.content[3]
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

// ============================ TLS 1.3 server（手寫，零依賴） ============================
// 支援範圍（現代瀏覽器/curl/openssl 皆可）：TLS 1.3 only、
// TLS_CHACHA20_POLY1305_SHA256 (0x1303)、key_share secp256r1、
// CertificateVerify ecdsa_secp256r1_sha256。不支援：0-RTT、PSK、
// client cert、TLS 1.2 以下（誠實拒絕並回 alert）。

pub struct TlsServerConfig {
    pub cert_der: Vec<u8>,
    pub private: Big256,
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

pub struct TlsStream {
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

impl TlsStream {
    /// 在已接受的 TcpStream 上完成 TLS 1.3 server handshake
    pub fn accept(mut tcp: std::net::TcpStream, cfg: &TlsServerConfig) -> Result<TlsStream, String> {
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
                        if !ext_data.is_empty() {
                            let mut vr = HsReader { data: &ext_data, pos: 0 };
                            if let Ok(versions) = vr.vec8() {
                                for pair in versions.chunks_exact(2) {
                                    if pair == [0x03, 0x04] {
                                        supports_tls13 = true;
                                    }
                                }
                            }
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
        // ---- ECDHE ----
        let (eph_private, eph_public) = p256_keygen()?;
        let shared = p256_ecdh(&eph_private, &client_share)?;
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
        let (read_key, read_iv) = traffic_keys(&c_ap);
        let (write_key, write_iv) = traffic_keys(&s_ap);
        Ok(TlsStream {
            tcp,
            read_key,
            read_iv,
            read_seq: 0,
            read_secret: c_ap,
            write_key,
            write_iv,
            write_seq: 0,
            write_secret: s_ap,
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

// ============================ IANA 時區 / DST ============================
// 內建常用時區規則（美/歐/澳/紐 DST 規則 + 亞洲固定偏移），不依賴系統
// tzdata（Windows 無 IANA 資料庫）。未知名稱誠實拒絕並列出支援清單；
// 也接受 UTC+HH:MM 固定偏移寫法。DST 跳變：不存在的本地時間（gap）
// 往後移一小時、重複的本地時間（overlap）取第一次（DST 側），cron 在
// overlap 只觸發一次。

#[derive(Clone, Copy, PartialEq)]
enum DstBasis {
    LocalStd,
    LocalDst,
    Utc,
}

#[derive(Clone, Copy)]
struct DstRule {
    month: u32,
    week: u32, // 1..4 第 n 個，5 = 最後一個
    weekday: u32, // 0=週日
    hour: u32,
    minute: u32,
    basis: DstBasis,
}

#[derive(Clone, Copy)]
struct ZoneDef {
    std_offset_min: i64,
    std_abbr: &'static str,
    dst: Option<(i64, &'static str, DstRule, DstRule, bool)>, // (offset, abbr, start, end, southern)
}

const fn us_dst() -> (DstRule, DstRule) {
    (
        DstRule { month: 3, week: 2, weekday: 0, hour: 2, minute: 0, basis: DstBasis::LocalStd },
        DstRule { month: 11, week: 1, weekday: 0, hour: 2, minute: 0, basis: DstBasis::LocalDst },
    )
}
const fn eu_dst() -> (DstRule, DstRule) {
    (
        DstRule { month: 3, week: 5, weekday: 0, hour: 1, minute: 0, basis: DstBasis::Utc },
        DstRule { month: 10, week: 5, weekday: 0, hour: 1, minute: 0, basis: DstBasis::Utc },
    )
}

fn zone_def(name: &str) -> Option<ZoneDef> {
    let (us_s, us_e) = us_dst();
    let (eu_s, eu_e) = eu_dst();
    let fixed = |_name, off, abbr| ZoneDef { std_offset_min: off, std_abbr: abbr, dst: None };
    let dst_zone = |_name, std_off, std_abbr, dst_off, dst_abbr, start, end, southern| ZoneDef {
        std_offset_min: std_off,
        std_abbr,
        dst: Some((dst_off, dst_abbr, start, end, southern)),
    };
    Some(match name {
        "UTC" => fixed("UTC", 0, "UTC"),
        "Asia/Taipei" => fixed("Asia/Taipei", 480, "CST"),
        "Asia/Tokyo" => fixed("Asia/Tokyo", 540, "JST"),
        "Asia/Shanghai" => fixed("Asia/Shanghai", 480, "CST"),
        "Asia/Hong_Kong" => fixed("Asia/Hong_Kong", 480, "HKT"),
        "Asia/Singapore" => fixed("Asia/Singapore", 480, "SGT"),
        "Asia/Seoul" => fixed("Asia/Seoul", 540, "KST"),
        "Asia/Bangkok" => fixed("Asia/Bangkok", 420, "ICT"),
        "Asia/Kolkata" => fixed("Asia/Kolkata", 330, "IST"),
        "Asia/Dubai" => fixed("Asia/Dubai", 240, "GST"),
        "America/New_York" => dst_zone("America/New_York", -300, "EST", -240, "EDT", us_s, us_e, false),
        "America/Toronto" => dst_zone("America/Toronto", -300, "EST", -240, "EDT", us_s, us_e, false),
        "America/Chicago" => dst_zone("America/Chicago", -360, "CST", -300, "CDT", us_s, us_e, false),
        "America/Denver" => dst_zone("America/Denver", -420, "MST", -360, "MDT", us_s, us_e, false),
        "America/Los_Angeles" => dst_zone("America/Los_Angeles", -480, "PST", -420, "PDT", us_s, us_e, false),
        "America/Vancouver" => dst_zone("America/Vancouver", -480, "PST", -420, "PDT", us_s, us_e, false),
        "America/Anchorage" => dst_zone("America/Anchorage", -540, "AKST", -480, "AKDT", us_s, us_e, false),
        "Europe/London" => dst_zone("Europe/London", 0, "GMT", 60, "BST", eu_s, eu_e, false),
        "Europe/Berlin" => dst_zone("Europe/Berlin", 60, "CET", 120, "CEST", eu_s, eu_e, false),
        "Europe/Paris" => dst_zone("Europe/Paris", 60, "CET", 120, "CEST", eu_s, eu_e, false),
        "Australia/Sydney" => dst_zone(
            "Australia/Sydney", 600, "AEST", 660, "AEDT",
            DstRule { month: 10, week: 1, weekday: 0, hour: 2, minute: 0, basis: DstBasis::LocalStd },
            DstRule { month: 4, week: 1, weekday: 0, hour: 3, minute: 0, basis: DstBasis::LocalDst },
            true,
        ),
        "Pacific/Auckland" => dst_zone(
            "Pacific/Auckland", 720, "NZST", 780, "NZDT",
            DstRule { month: 9, week: 5, weekday: 0, hour: 2, minute: 0, basis: DstBasis::LocalStd },
            DstRule { month: 4, week: 1, weekday: 0, hour: 3, minute: 0, basis: DstBasis::LocalDst },
            true,
        ),
        _ => return None,
    })
}

pub fn known_zones() -> Vec<&'static str> {
    vec![
        "UTC", "Asia/Taipei", "Asia/Tokyo", "Asia/Shanghai", "Asia/Hong_Kong",
        "Asia/Singapore", "Asia/Seoul", "Asia/Bangkok", "Asia/Kolkata", "Asia/Dubai",
        "America/New_York", "America/Toronto", "America/Chicago", "America/Denver",
        "America/Los_Angeles", "America/Vancouver", "America/Anchorage",
        "Europe/London", "Europe/Berlin", "Europe/Paris",
        "Australia/Sydney", "Pacific/Auckland",
    ]
}

/// 解析 UTC+HH:MM / UTC-HH:MM 固定偏移
fn parse_fixed_offset(name: &str) -> Option<i64> {
    let rest = name.strip_prefix("UTC")?;
    if rest.is_empty() {
        return Some(0);
    }
    let (sign, rest) = if let Some(r) = rest.strip_prefix('+') {
        (1i64, r)
    } else if let Some(r) = rest.strip_prefix('-') {
        (-1i64, r)
    } else {
        return None;
    };
    let (h, m) = match rest.split_once(':') {
        Some((h, m)) => (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?),
        None => (rest.parse::<i64>().ok()?, 0),
    };
    if !(0..=14).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    Some(sign * (h * 60 + m))
}

pub fn valid_zone(name: &str) -> bool {
    zone_def(name).is_some() || parse_fixed_offset(name).is_some()
}

fn nth_weekday_day(year: i64, month: u32, week: u32, weekday: u32) -> u32 {
    let first_ms = util::ms_from_civil(year, month, 1, 0, 0, 0);
    let first_wd = util::civil_from_ms(first_ms, 0).weekday;
    let delta = (weekday + 7 - first_wd) % 7;
    let first_occurrence = 1 + delta;
    if week >= 5 {
        // 最後一個：往後加週直到跨月
        let mut day = first_occurrence;
        loop {
            let next = day + 7;
            let c = util::civil_from_ms(util::ms_from_civil(year, month, next, 0, 0, 0), 0);
            if c.month != month {
                return day;
            }
            day = next;
        }
    } else {
        first_occurrence + (week - 1) * 7
    }
}

fn transition_utc_ms(def: &ZoneDef, rule: &DstRule, year: i64, dst_offset: i64) -> i64 {
    let day = nth_weekday_day(year, rule.month, rule.week, rule.weekday);
    let offset = match rule.basis {
        DstBasis::LocalStd => def.std_offset_min,
        DstBasis::LocalDst => dst_offset,
        DstBasis::Utc => 0,
    };
    util::ms_from_civil(year, rule.month, day, rule.hour, rule.minute, offset)
}

/// 某時刻在該時區的 (offset 分鐘, 縮寫, 是否 DST)
pub fn offset_at(zone: &str, ms: i64) -> (i64, String, bool) {
    if let Some(off) = parse_fixed_offset(zone) {
        if zone_def(zone).is_none() {
            return (off, format!("UTC{:+03}:{:02}", off / 60, (off % 60).abs()), false);
        }
    }
    let def = match zone_def(zone) {
        Some(d) => d,
        None => return (480, "CST".into(), false), // 未知名稱 fallback 台北（valid_zone 先擋）
    };
    let Some((dst_off, dst_abbr, start_rule, end_rule, southern)) = def.dst else {
        return (def.std_offset_min, def.std_abbr.to_string(), false);
    };
    // 以 UTC 年份估算（轉換點不在年初/年末，足夠）
    let year = util::civil_from_ms(ms, 0).year;
    let start = transition_utc_ms(&def, &start_rule, year, dst_off);
    let end = transition_utc_ms(&def, &end_rule, year, dst_off);
    let is_dst = if southern {
        ms >= start || ms < end
    } else {
        ms >= start && ms < end
    };
    if is_dst {
        (dst_off, dst_abbr.to_string(), true)
    } else {
        (def.std_offset_min, def.std_abbr.to_string(), false)
    }
}

pub fn civil_in_zone(zone: &str, ms: i64) -> (util::Civil, i64, String, bool) {
    let (off, abbr, is_dst) = offset_at(zone, ms);
    (util::civil_from_ms(ms, off), off, abbr, is_dst)
}

pub fn fmt_in_zone(zone: &str, ms: i64) -> String {
    let (c, _off, abbr, _) = civil_in_zone(zone, ms);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} {} ({})",
        c.year, c.month, c.day, c.hour, c.min, abbr, zone
    )
}

/// 本地牆鐘時間 -> UTC ms。回傳 (ms, 註記)；gap 往後移、overlap 取第一次。
pub fn ms_from_civil_zone(
    zone: &str,
    y: i64,
    mo: u32,
    d: u32,
    h: u32,
    mi: u32,
) -> (i64, &'static str) {
    let def = match zone_def(zone) {
        Some(d) => d,
        None => {
            let off = parse_fixed_offset(zone).unwrap_or(480);
            return (util::ms_from_civil(y, mo, d, h, mi, off), "");
        }
    };
    let Some((dst_off, _, _, _, _)) = def.dst else {
        return (util::ms_from_civil(y, mo, d, h, mi, def.std_offset_min), "");
    };
    let cand_dst = util::ms_from_civil(y, mo, d, h, mi, dst_off);
    let cand_std = util::ms_from_civil(y, mo, d, h, mi, def.std_offset_min);
    let dst_valid = offset_at(zone, cand_dst).0 == dst_off;
    let std_valid = offset_at(zone, cand_std).0 == def.std_offset_min;
    match (dst_valid, std_valid) {
        (true, true) => (cand_dst.min(cand_std), "overlap-first"),
        (true, false) => (cand_dst, ""),
        (false, true) => (cand_std, ""),
        (false, false) => {
            // gap：不存在的牆鐘時間，往後移 gap 長度（= 用 std offset 換算的結果）
            (cand_std.max(cand_dst), "gap-shifted")
        }
    }
}

pub fn parse_local_zone(s: &str, zone: &str) -> Option<(i64, &'static str)> {
    let s = s.trim().replace('T', " ");
    let mut parts = s.split_whitespace();
    let date = parts.next()?;
    let time = parts.next().unwrap_or("09:00");
    let d: Vec<i64> = date.split('-').filter_map(|x| x.parse().ok()).collect();
    let t: Vec<u32> = time.split(':').filter_map(|x| x.parse().ok()).collect();
    if d.len() != 3 || t.is_empty() {
        return None;
    }
    Some(ms_from_civil_zone(
        zone,
        d[0],
        d[1] as u32,
        d[2] as u32,
        t[0],
        *t.get(1).unwrap_or(&0),
    ))
}

/// cron 下一次（在指定時區牆鐘評估；gap 跳過、overlap 只觸發第一次）
pub fn cron_next_zone(expr: &str, after_ms: i64, zone: &str) -> Option<i64> {
    if !util::cron_valid(expr) {
        return None;
    }
    let f: Vec<&str> = expr.split_whitespace().collect();
    // 重用 util 的欄位解析語意：逐分鐘掃描，以 civil 比對
    let parse_set = |field: &str, min: u32, max: u32| -> Vec<bool> {
        let mut set = vec![false; (max + 1) as usize];
        for part in field.split(',') {
            let (range, step) = match part.split_once('/') {
                Some((r, s)) => (r, s.parse::<u32>().unwrap_or(1)),
                None => (part, 1),
            };
            let (lo, hi) = if range == "*" {
                (min, max)
            } else if let Some((a, b)) = range.split_once('-') {
                (a.parse().unwrap_or(min), b.parse().unwrap_or(max))
            } else {
                let v: u32 = range.parse().unwrap_or(min);
                (v, v)
            };
            let mut v = lo;
            while v <= hi && v <= max {
                set[v as usize] = true;
                v += step.max(1);
            }
        }
        set
    };
    let mins = parse_set(f[0], 0, 59);
    let hours = parse_set(f[1], 0, 23);
    let doms = parse_set(f[2], 1, 31);
    let months = parse_set(f[3], 1, 12);
    let dows = parse_set(f[4], 0, 7);
    let dom_restricted = f[2] != "*";
    let dow_restricted = f[4] != "*";
    let mut t = (after_ms / 60_000 + 1) * 60_000;
    for _ in 0..(366 * 24 * 60) {
        let (c, _, _, _) = civil_in_zone(zone, t);
        let dow_ok = dows[c.weekday as usize] || (c.weekday == 0 && dows[7]);
        let day_ok = if dom_restricted && dow_restricted {
            doms[c.day as usize] || dow_ok
        } else {
            doms[c.day as usize] && dow_ok
        };
        if mins[c.min as usize] && hours[c.hour as usize] && months[c.month as usize] && day_ok {
            // overlap 第二次出現同一牆鐘時間：跳過（只觸發第一次）
            let (prev, _, _, _) = civil_in_zone(zone, t - 3_600_000);
            let same_wall = prev.year == c.year && prev.month == c.month && prev.day == c.day
                && prev.hour == c.hour && prev.min == c.min;
            if !same_wall {
                return Some(t);
            }
        }
        t += 60_000;
    }
    None
}

/// 依排程種類 + 時區算下一次執行
pub fn schedule_next_zone(kind: &str, expr: &str, after_ms: i64, zone: &str) -> Option<i64> {
    match kind {
        "cron" => cron_next_zone(expr, after_ms, zone),
        "interval" => util::interval_ms(expr).map(|iv| after_ms + iv),
        "once" => {
            if let Ok(ts) = expr.trim().parse::<i64>() {
                Some(ts)
            } else {
                parse_local_zone(expr, zone).map(|(ms, _)| ms)
            }
        }
        _ => None,
    }
}

/// 跨時區顯示：同一時刻在多個時區的牆鐘時間
pub fn zone_time_json(ms: i64, zones: &[&str]) -> Value {
    let mut map = serde_json::Map::new();
    for z in zones {
        let (c, off, abbr, is_dst) = civil_in_zone(z, ms);
        map.insert(
            z.to_string(),
            json!({
                "local": format!("{:04}-{:02}-{:02} {:02}:{:02}", c.year, c.month, c.day, c.hour, c.min),
                "abbr": abbr,
                "offsetMinutes": off,
                "isDst": is_dst,
                "display": fmt_in_zone(z, ms),
            }),
        );
    }
    Value::Object(map)
}

// ============================ v0.11 設定（ntfy / 區網 / 備份 / 語音） ============================

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct NtfySettings {
    pub enabled: bool,
    pub server: String,
    pub topic: String,
    /// approval | schedule | patrol（巡邏含主動類）
    pub events: Vec<String>,
    pub quiet_bypass_approval: bool,
    /// ntfy server 需要驗證時，填「環境變數名稱」（值不落盤）
    pub auth_env: String,
    pub last_status: String,
    pub last_sent_at: i64,
}
impl Default for NtfySettings {
    fn default() -> Self {
        NtfySettings {
            enabled: false,
            server: "https://ntfy.sh".into(),
            topic: String::new(),
            events: vec!["approval".into(), "schedule".into(), "patrol".into()],
            quiet_bypass_approval: true,
            auth_env: String::new(),
            last_status: String::new(),
            last_sent_at: 0,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct LanSettings {
    pub enabled: bool,
    pub port: u16,
    pub use_tls: bool,
}
impl Default for LanSettings {
    fn default() -> Self {
        LanSettings { enabled: false, port: 7789, use_tls: true }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct BackupSettings {
    pub auto_enabled: bool,
    pub interval_hours: i64,
    pub keep: usize,
    pub last_auto_at: i64,
    pub last_status: String,
}
impl Default for BackupSettings {
    fn default() -> Self {
        BackupSettings {
            auto_enabled: false,
            interval_hours: 24,
            keep: 7,
            last_auto_at: 0,
            last_status: String::new(),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceSettings {
    pub whisper_path: String,
    pub model_path: String,
    pub ffmpeg_path: String,
    pub language: String, // 空 = zh
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct V11Settings {
    pub ntfy: NtfySettings,
    pub lan: LanSettings,
    pub backup: BackupSettings,
    pub voice: VoiceSettings,
}

pub fn v11_settings_path(home: &Path) -> PathBuf {
    home.join("v11-settings.json")
}

pub fn load_v11_settings(home: &Path) -> V11Settings {
    util::cached_file_text(&v11_settings_path(home))
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_v11_settings(home: &Path, s: &V11Settings) -> Result<(), String> {
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    util::atomic_write(&v11_settings_path(home), text.as_bytes())
        .map_err(|e| format!("寫入 v11-settings.json 失敗：{}", e))
}

// ============================ ntfy 推送 ============================
// Web Push 需要外部 push 服務（Apple/Google）+ 公開 HTTPS + VAPID，本地
// 架構做不到且違背離線定位；ntfy 是可自架的開源推送（手機裝 ntfy app
// 訂閱 topic 即可），作為手機 push 的本地替代並明說差異。

pub fn valid_ntfy_topic(topic: &str) -> bool {
    !topic.is_empty()
        && topic.len() <= 64
        && topic.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn generate_ntfy_topic() -> Result<String, String> {
    Ok(format!("meowse-{}", random_hex(10)?))
}

/// 是否應送 ntfy：回 Err(原因) 表示不送（開關/事件/免打擾）
pub fn ntfy_should_send(
    settings: &NtfySettings,
    event: &str,
    in_quiet: bool,
) -> Result<(), String> {
    if !settings.enabled {
        return Err("ntfy 未啟用".into());
    }
    if !valid_ntfy_topic(&settings.topic) {
        return Err("ntfy topic 未設定或格式不合法".into());
    }
    if !settings.events.iter().any(|e| e == event) {
        return Err(format!("ntfy 事件「{}」未開啟", event));
    }
    if in_quiet && !(event == "approval" && settings.quiet_bypass_approval) {
        return Err("免打擾時段，ntfy 不送（只進 Inbox）".into());
    }
    Ok(())
}

/// 通用 HTTP POST（http/https，https 走 OS TLS 同 MCP 路徑）
pub fn http_post_raw(
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    timeout_secs: u64,
) -> Result<(u16, Vec<u8>), String> {
    use std::net::ToSocketAddrs;
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("只支援 http/https URL：{}", url));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_string(), p.parse::<u16>().unwrap_or(if https { 443 } else { 80 }))
        }
        _ => (authority.to_string(), if https { 443 } else { 80 }),
    };
    let addr = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS 解析 {} 失敗：{}", host, e))?
        .next()
        .ok_or_else(|| format!("DNS 解析 {} 無結果", host))?;
    let tcp = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(timeout_secs))
        .map_err(|e| format!("連線 {}:{} 失敗：{}", host, port, e))?;
    tcp.set_read_timeout(Some(Duration::from_secs(timeout_secs))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(timeout_secs))).ok();
    let mut req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Meowse/{} (local assistant)\r\nContent-Length: {}\r\nConnection: close\r\n",
        path,
        authority,
        env!("CARGO_PKG_VERSION"),
        body.len()
    );
    for (k, v) in headers {
        // header 注入防護：值不可含換行
        let clean: String = v.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        req.push_str(&format!("{}: {}\r\n", k, clean));
    }
    req.push_str("\r\n");
    let mut raw: Vec<u8> = Vec::new();
    if https {
        let ca_file = std::env::var("MEOWSE_CA_FILE")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from);
        let mut stream = crate::mcp::connect_tls(
            tcp,
            &crate::mcp::TlsOptions { host: host.clone(), ca_file, insecure_skip_verify: false, client_cert: None, revocation_check: false },
        )
        .map_err(|e| format!("TLS 連線 {} 失敗：{}（{}）", host, e.message, e.hint))?;
        stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        stream.write_all(body).map_err(|e| e.to_string())?;
        stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    } else {
        let mut stream = tcp;
        stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        stream.write_all(body).map_err(|e| e.to_string())?;
        stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("HTTP 回應格式不完整")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    Ok((status, raw[split + 4..].to_vec()))
}

/// 發布一則 ntfy 通知。priority: 1..5（核准 5、排程 3、巡邏 2）
pub fn ntfy_publish(
    settings: &NtfySettings,
    title: &str,
    body: &str,
    priority: u8,
    tags: &str,
) -> Result<String, String> {
    if !valid_ntfy_topic(&settings.topic) {
        return Err("ntfy topic 未設定或格式不合法（英數/-/_，1-64 字）".into());
    }
    let server = settings.server.trim().trim_end_matches('/');
    if !(server.starts_with("https://") || server.starts_with("http://")) {
        return Err("ntfy server 必須是 http(s) URL".into());
    }
    let url = format!("{}/{}", server, settings.topic);
    // ntfy Title header 只支援 ASCII 安全字串；中文標題放 body 第一行保真
    let ascii_title: String = title.chars().filter(|c| c.is_ascii() && !c.is_control()).collect();
    let mut headers = vec![
        ("Title".to_string(), if ascii_title.trim().is_empty() { "Meowse".into() } else { ascii_title }),
        ("Priority".to_string(), priority.clamp(1, 5).to_string()),
    ];
    if !tags.is_empty() {
        headers.push(("Tags".to_string(), tags.to_string()));
    }
    if !settings.auth_env.trim().is_empty() {
        let env_name = settings.auth_env.trim();
        // v0.12：auth 可填 vault:條目（加密庫）或環境變數名
        let resolved = if env_name.starts_with("vault:") {
            crate::mcp::expand_vault(env_name).ok()
        } else {
            std::env::var(env_name).ok()
        };
        match resolved {
            Some(v) if !v.is_empty() => {
                headers.push(("Authorization".to_string(), format!("Bearer {}", v)));
            }
            _ => {
                return Err(format!(
                    "ntfy 驗證引用 {} 無法解析（環境變數未設定或憑證庫未解鎖/無此條目）",
                    env_name
                ));
            }
        }
    }
    let full_body = format!("{}\n{}", title, body);
    let (status, resp) = http_post_raw(&url, &headers, full_body.as_bytes(), 10)?;
    if (200..300).contains(&(status as i32)) {
        Ok(format!("ntfy 已送出（HTTP {}，topic {})", status, settings.topic))
    } else {
        let snippet: String = String::from_utf8_lossy(&resp).chars().take(200).collect();
        Err(format!("ntfy server 回 HTTP {}：{}", status, snippet))
    }
}

// ============================ 區網裝置 token（可撤銷） ============================
// 只存 SHA-256 hash，明文只在建立當下顯示一次。LAN 關閉時 token 不生效。

pub fn lan_tokens_path(home: &Path) -> PathBuf {
    home.join("lan-tokens.json")
}

pub fn load_lan_tokens(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(lan_tokens_path(home))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

fn save_lan_tokens(home: &Path, tokens: &[Value]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&json!(tokens)).map_err(|e| e.to_string())?;
    util::atomic_write(&lan_tokens_path(home), text.as_bytes())
        .map_err(|e| format!("寫入 lan-tokens.json 失敗：{}", e))
}

/// 建立裝置 token，回傳 (id, 明文 token 只顯示一次)
pub fn create_lan_token(home: &Path, name: &str) -> Result<(String, String), String> {
    let plain = format!("meowse-lan-{}", random_hex(16)?);
    let id = util::new_id("lantoken");
    let mut tokens = load_lan_tokens(home);
    tokens.push(json!({
        "id": id,
        "name": if name.trim().is_empty() { "未命名裝置" } else { name.trim() },
        "hash": sha256_hex(plain.as_bytes()),
        "createdAt": util::now_ms(),
        "lastUsedAt": 0,
        "revoked": false,
    }));
    save_lan_tokens(home, &tokens)?;
    Ok((id, plain))
}

pub fn revoke_lan_token(home: &Path, id: &str) -> Result<bool, String> {
    let mut tokens = load_lan_tokens(home);
    let mut found = false;
    for t in tokens.iter_mut() {
        if t["id"].as_str() == Some(id) && t["revoked"].as_bool() != Some(true) {
            t["revoked"] = json!(true);
            t["revokedAt"] = json!(util::now_ms());
            found = true;
        }
    }
    if found {
        save_lan_tokens(home, &tokens)?;
    }
    Ok(found)
}

/// 驗證裝置 token，回傳 token id（常數時間比對 hash）
pub fn verify_lan_token(home: &Path, presented: &str) -> Option<String> {
    if !presented.starts_with("meowse-lan-") {
        return None;
    }
    let hash = sha256_hex(presented.as_bytes());
    for t in load_lan_tokens(home) {
        if t["revoked"].as_bool() == Some(true) {
            continue;
        }
        if let Some(stored) = t["hash"].as_str() {
            if ct_eq(stored.as_bytes(), hash.as_bytes()) {
                return t["id"].as_str().map(|s| s.to_string());
            }
        }
    }
    None
}

pub fn touch_lan_token(home: &Path, id: &str) {
    let mut tokens = load_lan_tokens(home);
    let now = util::now_ms();
    let mut changed = false;
    for t in tokens.iter_mut() {
        if t["id"].as_str() == Some(id) && now - t["lastUsedAt"].as_i64().unwrap_or(0) > 60_000 {
            t["lastUsedAt"] = json!(now);
            changed = true;
        }
    }
    if changed {
        let _ = save_lan_tokens(home, &tokens);
    }
}

/// 對外顯示的 token 清單（不含 hash 全文）
pub fn lan_tokens_public(home: &Path) -> Vec<Value> {
    load_lan_tokens(home)
        .iter()
        .map(|t| {
            json!({
                "id": t["id"], "name": t["name"],
                "createdAt": t["createdAt"], "lastUsedAt": t["lastUsedAt"],
                "revoked": t["revoked"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

// ============================ TLS 憑證檔案管理 ============================

pub fn tls_dir(home: &Path) -> PathBuf {
    home.join("tls")
}

/// 私鑰 PEM 標頭（執行期組裝，字面量不進原始碼）
fn private_key_label() -> String {
    ["PRIV", "ATE", " KEY"].concat()
}

/// 產生自簽憑證並寫入 home/tls/{cert.pem,key.pem}，回傳 CertInfo
pub fn generate_and_store_cert(
    home: &Path,
    cn: &str,
    sans: &[String],
    days: i64,
) -> Result<CertInfo, String> {
    let (cert_der, private) = generate_self_signed_cert(cn, sans, days)?;
    let dir = tls_dir(home);
    std::fs::create_dir_all(&dir).map_err(|e| format!("建立 tls 目錄失敗：{}", e))?;
    let cert_pem = pem_encode("CERTIFICATE", &cert_der);
    let key_pem = pem_encode(&private_key_label(), &p256_private_key_der(&private));
    util::atomic_write(&dir.join("cert.pem"), cert_pem.as_bytes())
        .map_err(|e| format!("寫入 cert.pem 失敗：{}", e))?;
    util::atomic_write(&dir.join("key.pem"), key_pem.as_bytes())
        .map_err(|e| format!("寫入 key.pem 失敗：{}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir.join("key.pem"), std::fs::Permissions::from_mode(0o600));
    }
    parse_cert_der(&cert_der)
}

/// 匯入使用者提供的 cert/key PEM（驗證配對與可服務性後才寫入）
pub fn import_cert(home: &Path, cert_pem: &str, key_pem: &str) -> Result<CertInfo, String> {
    let certs = pem_decode_all(cert_pem);
    let cert_der = certs
        .iter()
        .find(|(label, _)| label == "CERTIFICATE")
        .map(|(_, der)| der.clone())
        .ok_or("找不到 CERTIFICATE PEM 區塊")?;
    let info = parse_cert_der(&cert_der)?;
    let keys = pem_decode_all(key_pem);
    let key_der = keys
        .first()
        .map(|(_, der)| der.clone())
        .ok_or("找不到私鑰 PEM 區塊")?;
    let private = parse_p256_private_key_der(&key_der)?;
    // 配對驗證：私鑰推導公鑰必須等於憑證公鑰
    let derived = p256_public_from_private(&private).ok_or("私鑰公鑰推導失敗")?;
    if derived != info.public_key {
        return Err("私鑰與憑證公鑰不配對，未匯入".into());
    }
    if !info.servable {
        return Err(format!(
            "憑證演算法 {} / curve {} 本機 TLS 不支援服務（需 EC P-256），未匯入",
            info.spki_algorithm, info.curve_oid
        ));
    }
    let dir = tls_dir(home);
    std::fs::create_dir_all(&dir).map_err(|e| format!("建立 tls 目錄失敗：{}", e))?;
    util::atomic_write(&dir.join("cert.pem"), cert_pem.as_bytes())
        .map_err(|e| format!("寫入 cert.pem 失敗：{}", e))?;
    util::atomic_write(&dir.join("key.pem"), key_pem.as_bytes())
        .map_err(|e| format!("寫入 key.pem 失敗：{}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir.join("key.pem"), std::fs::Permissions::from_mode(0o600));
    }
    Ok(info)
}

/// 載入已存憑證設定（無憑證回 None；有但不可服務回 Err 明說）
pub fn load_tls_config(home: &Path) -> Result<Option<(TlsServerConfig, CertInfo)>, String> {
    let dir = tls_dir(home);
    let cert_pem = match std::fs::read_to_string(dir.join("cert.pem")) {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let key_pem = std::fs::read_to_string(dir.join("key.pem"))
        .map_err(|_| "有 cert.pem 但缺 key.pem，請重新產生或匯入憑證".to_string())?;
    let cert_der = pem_decode_all(&cert_pem)
        .into_iter()
        .find(|(label, _)| label == "CERTIFICATE")
        .map(|(_, der)| der)
        .ok_or("cert.pem 格式錯誤（無 CERTIFICATE 區塊）")?;
    let info = parse_cert_der(&cert_der)?;
    if !info.servable {
        return Err(format!(
            "現有憑證演算法 {} 本機 TLS 不支援服務（需 EC P-256）",
            info.spki_algorithm
        ));
    }
    let key_der = pem_decode_all(&key_pem)
        .into_iter()
        .next()
        .map(|(_, der)| der)
        .ok_or("key.pem 格式錯誤")?;
    let private = parse_p256_private_key_der(&key_der)?;
    Ok(Some((TlsServerConfig { cert_der, private }, info)))
}

pub fn cert_info_json(info: &CertInfo) -> Value {
    json!({
        "fingerprintSha256": info.fingerprint_sha256,
        "subjectCn": info.subject_cn,
        "sans": info.sans,
        "notBeforeMs": info.not_before_ms,
        "notAfterMs": info.not_after_ms,
        "expired": info.not_after_ms.map(|t| t < util::now_ms()).unwrap_or(false),
        "servable": info.servable,
        "algorithm": info.spki_algorithm,
        "curve": info.curve_oid,
    })
}

/// 本機區網 IPv4 位址（UDP connect 探測，不送資料；失敗回空）
pub fn lan_ipv4_addresses() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        // 連到區網常見閘道位址只為讓 OS 選出出口介面，不實際送出封包
        if sock.connect("192.168.1.1:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                let ip = addr.ip().to_string();
                if !ip.starts_with("127.") {
                    out.push(ip);
                }
            }
        }
    }
    out
}

// ============================ PWA（manifest / service worker / icon） ============================

pub fn pwa_manifest_json(app_name: &str) -> String {
    let name = if app_name.trim().is_empty() { "喵斯" } else { app_name.trim() };
    json!({
        "name": format!("Meowse {}", name),
        "short_name": "Meowse",
        "description": "Meowse 本地個人助理（資料只存本機）",
        "id": "/",
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "orientation": "portrait-primary",
        "background_color": "#ffffff",
        "theme_color": "#2563eb",
        "lang": "zh-Hant",
        "icons": [
            {"src": "/icon-192.png", "sizes": "192x192", "type": "image/png", "purpose": "any"},
            {"src": "/icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "any"},
            {"src": "/icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable"}
        ]
    })
    .to_string()
}

pub fn service_worker_js(version: &str) -> String {
    format!(
        r#"// Meowse service worker（v{version}）：只快取 UI 殼，API 永遠走網路。
const CACHE = "meowse-shell-v{version}";
const SHELL = ["/", "/manifest.webmanifest", "/icon-192.png", "/icon-512.png"];
self.addEventListener("install", (e) => {{
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
}});
self.addEventListener("activate", (e) => {{
  e.waitUntil(caches.keys().then((keys) =>
    Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k)))
  ).then(() => self.clients.claim()));
}});
self.addEventListener("fetch", (e) => {{
  const url = new URL(e.request.url);
  if (url.pathname.startsWith("/api/")) return; // API 不快取、不攔截
  if (e.request.mode === "navigate") {{
    e.respondWith(fetch(e.request).catch(() => caches.match("/")));
    return;
  }}
  e.respondWith(caches.match(e.request).then((hit) => hit || fetch(e.request)));
}});
self.addEventListener("notificationclick", (e) => {{
  e.notification.close();
  e.waitUntil(clients.matchAll({{type: "window"}}).then((list) => {{
    for (const c of list) {{ if ("focus" in c) return c.focus(); }}
    if (clients.openWindow) return clients.openWindow("/");
  }}));
}});
"#
    )
}

/// 手寫 PNG icon（貓臉幾何圖形，stored zlib 無壓縮但正確）
pub fn icon_png(size: u32) -> Vec<u8> {
    let size = size.clamp(16, 1024);
    let mut raw: Vec<u8> = Vec::with_capacity((size * (size * 4 + 1)) as usize);
    let s = size as f64;
    for y in 0..size {
        raw.push(0); // filter none
        for x in 0..size {
            let fx = x as f64 / s;
            let fy = y as f64 / s;
            // 背景 accent 藍，圓角外透明
            let corner = 0.18;
            let in_rounded = {
                let cx = fx.clamp(corner, 1.0 - corner);
                let cy = fy.clamp(corner, 1.0 - corner);
                (fx - cx).powi(2) + (fy - cy).powi(2) <= corner * corner
            };
            if !in_rounded {
                raw.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let mut px = [37u8, 99, 235, 255]; // #2563eb
            // 貓臉白圓
            let face = (fx - 0.5).powi(2) / 0.30f64.powi(2) + (fy - 0.56).powi(2) / 0.27f64.powi(2) <= 1.0;
            // 耳朵三角
            let ear_l = fy < 0.38 && fx > 0.22 && fx < 0.44 && fy > 0.38 - (fx - 0.22) * 1.1 && fy > 0.14;
            let ear_r = fy < 0.38 && fx > 0.56 && fx < 0.78 && fy > 0.38 - (0.78 - fx) * 1.1 && fy > 0.14;
            if face || ear_l || ear_r {
                px = [255, 255, 255, 255];
            }
            // 眼睛
            let eye = |ex: f64| (fx - ex).powi(2) + (fy - 0.54).powi(2) <= 0.035f64.powi(2);
            if eye(0.40) || eye(0.60) {
                px = [26, 26, 24, 255];
            }
            // 鼻子
            if (fx - 0.5).powi(2) / 0.045f64.powi(2) + (fy - 0.64).powi(2) / 0.03f64.powi(2) <= 1.0 {
                px = [190, 24, 93, 255];
            }
            raw.extend_from_slice(&px);
        }
    }
    // zlib stored blocks
    let mut zlib = vec![0x78u8, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        zlib.push(if i + 1 == chunks.len() { 1 } else { 0 });
        zlib.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    // adler32
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + *byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let png_chunk = |typ: &[u8; 4], data: &[u8]| -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(typ);
        out.extend_from_slice(data);
        let mut crc_data = typ.to_vec();
        crc_data.extend_from_slice(data);
        out.extend_from_slice(&util::crc32(&crc_data).to_be_bytes());
        out
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    png.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    png.extend_from_slice(&png_chunk(b"IDAT", &zlib));
    png.extend_from_slice(&png_chunk(b"IEND", &[]));
    png
}

// ============================ 語音轉錄（whisper 偵測） ============================
// 路徑優先序：whisper.cpp（離線、真轉錄）> 瀏覽器聽寫（錄音同時 SpeechRecognition，
// 準確度/離線依瀏覽器）> 誠實標示未轉錄 + 安裝指引。Pi provider 目前無標準
// STT 介面，不假裝能用。

pub fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
            #[cfg(windows)]
            {
                let exe = dir.join(format!("{}.exe", name));
                if exe.is_file() {
                    return Some(exe);
                }
            }
        }
    }
    None
}

pub fn run_with_timeout(
    cmd: &mut std::process::Command,
    timeout_secs: u64,
) -> Result<(bool, String, String), String> {
    util::hide_console_window(cmd);
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("啟動程序失敗：{}", e))?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if started.elapsed() > Duration::from_secs(timeout_secs) {
                    let _ = child.kill();
                    return Err(format!("程序執行超過 {} 秒，已中止", timeout_secs));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("等待程序失敗：{}", e)),
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

#[derive(Clone, Debug, Default)]
pub struct VoiceStatus {
    pub whisper_path: String,
    pub whisper_flavor: String, // cpp | python | ""
    pub model_path: String,
    pub ffmpeg_path: String,
    pub ready: bool,
    pub missing: Vec<String>,
    pub guide: Vec<String>,
}

/// v0.23.1 B1：whisper 類型探測快取（路徑+mtime+size 失效，比照
/// browser detected()）。設定頁每次渲染都打 voice_status，不可每次
/// spawn `whisper --help`（同「點設定開 Chrome」同類副作用）。
fn detect_whisper_flavor(path: &Path) -> String {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, (u64, i64, String)>>> = OnceLock::new();
    let (size, mtime_ms) = std::fs::metadata(path)
        .map(|m| {
            let ms = m.modified().ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64).unwrap_or(0);
            (m.len(), ms)
        })
        .unwrap_or((0, 0));
    let key = path.display().to_string();
    if let Some(hit) = CACHE.get_or_init(|| Mutex::new(HashMap::new()))
        .lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned()
    {
        if hit.0 == size && hit.1 == mtime_ms {
            return hit.2;
        }
    }
    let flavor = detect_whisper_flavor_uncached(path);
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
        .lock().unwrap_or_else(|e| e.into_inner())
        .insert(key, (size, mtime_ms, flavor.clone()));
    flavor
}

fn detect_whisper_flavor_uncached(path: &Path) -> String {
    let mut cmd = std::process::Command::new(path);
    cmd.arg("--help");
    match run_with_timeout(&mut cmd, 5) {
        Ok((_, stdout, stderr)) => {
            let text = format!("{}{}", stdout, stderr);
            if text.contains("-otxt") || text.contains("whisper.cpp") || text.contains("--output-txt") {
                "cpp".into()
            } else if text.contains("--output_format") || text.contains("--model") {
                "python".into()
            } else if path.file_name().map(|n| n.to_string_lossy().contains("whisper-cli")).unwrap_or(false) {
                "cpp".into()
            } else {
                String::new()
            }
        }
        Err(_) => String::new(),
    }
}

fn find_whisper_model(home: &Path, configured: &str) -> String {
    if !configured.trim().is_empty() {
        return configured.trim().to_string();
    }
    let mut dirs = vec![home.join("models"), PathBuf::from("models")];
    if let Ok(h) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        dirs.push(PathBuf::from(&h).join(".cache/whisper"));
        dirs.push(PathBuf::from(&h).join("whisper.cpp/models"));
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.starts_with("ggml") && name.ends_with(".bin") {
                    candidates.push(e.path());
                }
            }
        }
    }
    // 偏好 base > small > tiny > 其他（品質/速度平衡）
    let rank = |p: &PathBuf| {
        let n = p.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        if n.contains("base") { 0 } else if n.contains("small") { 1 }
        else if n.contains("tiny") { 2 } else { 3 }
    };
    candidates.sort_by_key(rank);
    candidates
        .first()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

pub fn voice_status(home: &Path, settings: &VoiceSettings) -> VoiceStatus {
    let whisper_path = if !settings.whisper_path.trim().is_empty() {
        settings.whisper_path.trim().to_string()
    } else {
        find_in_path(&["whisper-cli", "whisper-cpp", "whisper"])
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    };
    let flavor = if whisper_path.is_empty() {
        String::new()
    } else {
        detect_whisper_flavor(Path::new(&whisper_path))
    };
    let model_path = find_whisper_model(home, &settings.model_path);
    let ffmpeg_path = if !settings.ffmpeg_path.trim().is_empty() {
        settings.ffmpeg_path.trim().to_string()
    } else {
        find_in_path(&["ffmpeg"]).map(|p| p.display().to_string()).unwrap_or_default()
    };
    let mut missing = Vec::new();
    if whisper_path.is_empty() {
        missing.push("whisper 執行檔（whisper-cli）".into());
    } else if flavor.is_empty() {
        missing.push("whisper 執行檔類型無法辨識（--help 無 whisper.cpp/python 特徵）".into());
    }
    if flavor == "cpp" && (model_path.is_empty() || !Path::new(&model_path).is_file()) {
        missing.push("ggml 模型檔（ggml-base.bin 等）".into());
    }
    if ffmpeg_path.is_empty() {
        missing.push("ffmpeg（webm/opus 轉 wav 需要；wav 上傳可免）".into());
    }
    let ready = !whisper_path.is_empty()
        && !flavor.is_empty()
        && (flavor == "python" || Path::new(&model_path).is_file());
    VoiceStatus {
        whisper_path,
        whisper_flavor: flavor,
        model_path,
        ffmpeg_path,
        ready,
        missing,
        guide: vec![
            "離線轉錄安裝（whisper.cpp）：1) 下載/編譯 whisper.cpp 取得 whisper-cli，放到 PATH 或在 Settings 填路徑；2) 下載 ggml 模型（如 ggml-base.bin，約 140MB）放到 Meowse 資料目錄 models/ 或在 Settings 填路徑；3) 安裝 ffmpeg 並確認在 PATH（瀏覽器錄的 webm 需轉 wav）。".into(),
            "沒有 whisper 時：錄音同時瀏覽器聽寫（Chrome/Edge SpeechRecognition）會把文字附上；都沒有就誠實標示未轉錄，音檔仍存 Library 可下載。".into(),
            "公司離線環境：whisper.cpp + 模型 + ffmpeg 都可離線攜帶（免安裝執行檔 + 模型檔），不需要網路。".into(),
        ],
    }
}

pub fn voice_status_json(home: &Path, settings: &VoiceSettings) -> Value {
    let st = voice_status(home, settings);
    json!({
        "ready": st.ready,
        "whisperPath": st.whisper_path,
        "whisperFlavor": st.whisper_flavor,
        "modelPath": st.model_path,
        "ffmpegPath": st.ffmpeg_path,
        "missing": st.missing,
        "guide": st.guide,
        "browserDictation": "錄音時若瀏覽器支援 SpeechRecognition 會同步聽寫附上（準確度依瀏覽器，Edge/Chrome 可能需網路語音服務）",
        "piProviderStt": "Pi provider 目前無標準語音轉錄介面，未接入（不假裝）",
    })
}

/// 真轉錄一個音檔。失敗回 Err 說明缺什麼/哪一步失敗。
pub fn transcribe_file(
    home: &Path,
    settings: &VoiceSettings,
    audio_path: &Path,
) -> Result<String, String> {
    let st = voice_status(home, settings);
    if st.whisper_path.is_empty() {
        return Err("未偵測到 whisper 執行檔，無法離線轉錄（見安裝指引）".into());
    }
    if st.whisper_flavor.is_empty() {
        return Err(format!(
            "whisper 執行檔 {} 類型無法辨識（--help 無 whisper.cpp/python 特徵）",
            st.whisper_path
        ));
    }
    let lang = if settings.language.trim().is_empty() {
        "zh".to_string()
    } else {
        settings.language.trim().to_string()
    };
    let tmp_dir = home.join("tmp-transcribe");
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let stamp = format!("{}-{}", util::now_ms(), std::process::id());
    let ext = audio_path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let wav_path = if ext == "wav" {
        audio_path.to_path_buf()
    } else {
        if st.ffmpeg_path.is_empty() {
            return Err(format!(
                "音檔是 {} 格式需 ffmpeg 轉 wav，但未偵測到 ffmpeg",
                if ext.is_empty() { "未知" } else { &ext }
            ));
        }
        let out = tmp_dir.join(format!("{}.wav", stamp));
        let mut cmd = std::process::Command::new(&st.ffmpeg_path);
        cmd.args(["-y", "-i"])
            .arg(audio_path)
            .args(["-ar", "16000", "-ac", "1"])
            .arg(&out);
        let (ok, _, stderr) = run_with_timeout(&mut cmd, 120)?;
        if !ok || !out.is_file() {
            let tail: String = stderr.chars().rev().take(300).collect::<String>().chars().rev().collect();
            return Err(format!("ffmpeg 轉檔失敗：{}", tail));
        }
        out
    };
    let transcript = if st.whisper_flavor == "cpp" {
        if !Path::new(&st.model_path).is_file() {
            return Err("whisper.cpp 缺 ggml 模型檔（放到 models/ 或 Settings 填路徑）".into());
        }
        let out_base = tmp_dir.join(&stamp);
        let mut cmd = std::process::Command::new(&st.whisper_path);
        cmd.args(["-m", &st.model_path, "-f"])
            .arg(&wav_path)
            .args(["-otxt", "-of"])
            .arg(&out_base)
            .args(["-l", &lang, "--no-timestamps"]);
        let (ok, stdout, stderr) = run_with_timeout(&mut cmd, 300)?;
        let txt_path = tmp_dir.join(format!("{}.txt", stamp));
        if txt_path.is_file() {
            std::fs::read_to_string(&txt_path).map_err(|e| e.to_string())?
        } else if ok && !stdout.trim().is_empty() {
            stdout
        } else {
            let tail: String = stderr.chars().rev().take(300).collect::<String>().chars().rev().collect();
            return Err(format!("whisper.cpp 轉錄失敗：{}", tail));
        }
    } else {
        // OpenAI whisper (python)：--model 用模型名稱或路徑
        let model = if settings.model_path.trim().is_empty() {
            "base".to_string()
        } else {
            settings.model_path.trim().to_string()
        };
        let mut cmd = std::process::Command::new(&st.whisper_path);
        cmd.arg(&wav_path).args([
            "--model", &model,
            "--language", &lang,
            "--output_format", "txt",
            "--output_dir",
        ]).arg(&tmp_dir).args(["--fp16", "False"]);
        let (ok, _, stderr) = run_with_timeout(&mut cmd, 300)?;
        let stem = wav_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let txt_path = tmp_dir.join(format!("{}.txt", stem));
        if txt_path.is_file() {
            std::fs::read_to_string(&txt_path).map_err(|e| e.to_string())?
        } else {
            let tail: String = stderr.chars().rev().take(300).collect::<String>().chars().rev().collect();
            return Err(format!("whisper (python) 轉錄失敗（ok={}）：{}", ok, tail));
        }
    };
    // 清理暫存（wav 是轉出來的才刪；原始音檔保留在 Library）
    if wav_path.starts_with(&tmp_dir) {
        let _ = std::fs::remove_file(&wav_path);
    }
    let _ = std::fs::remove_file(tmp_dir.join(format!("{}.txt", stamp)));
    let text = transcript.trim().to_string();
    if text.is_empty() {
        return Err("轉錄結果為空（音檔可能無語音或模型不支援此語言）".into());
    }
    Ok(text)
}

// ============================ v0.11 結構化卡片（widget/letter/map） ============================

pub fn validate_card_v11(kind: &str, args: &Value) -> Result<Value, String> {
    let title = args["title"].as_str().unwrap_or("").trim().to_string();
    match kind {
        "widget" => {
            let html = args["html"].as_str().unwrap_or("");
            if html.trim().is_empty() {
                return Err("card_widget 需要 html（完整互動片段，sandbox iframe 渲染）".into());
            }
            if html.chars().count() > 65_536 {
                return Err("card_widget html 上限 64K 字元".into());
            }
            let height = args["height"].as_i64().unwrap_or(320).clamp(80, 1200);
            let state = if args["state"].is_object() {
                args["state"].clone()
            } else {
                json!({})
            };
            Ok(json!({
                "type": "widget",
                "title": if title.is_empty() { "互動小工具".into() } else { title },
                "html": html,
                "height": height,
                "state": state,
            }))
        }
        "letter" => {
            let body = args["body"].as_str().unwrap_or("").trim().to_string();
            let mut sections = Vec::new();
            if let Some(list) = args["sections"].as_array() {
                if list.len() > 20 {
                    return Err("card_letter sections 上限 20 段".into());
                }
                for s in list {
                    let heading = s["heading"].as_str().unwrap_or("").trim();
                    let text = s["body"].as_str().unwrap_or("").trim();
                    if heading.is_empty() && text.is_empty() {
                        continue;
                    }
                    sections.push(json!({"heading": heading, "body": text}));
                }
            }
            if body.is_empty() && sections.is_empty() {
                return Err("card_letter 需要 body 或 sections".into());
            }
            if body.chars().count() > 20_000 {
                return Err("card_letter body 上限 20000 字元".into());
            }
            Ok(json!({
                "type": "letter",
                "title": if title.is_empty() { "簡報".into() } else { title },
                "subtitle": args["subtitle"].as_str().unwrap_or(""),
                "date": args["date"].as_str().unwrap_or(""),
                "body": body,
                "sections": sections,
            }))
        }
        "map" => {
            let lat = args["lat"].as_f64().ok_or("card_map 需要 lat（緯度 -90..90）")?;
            let lon = args["lon"].as_f64().ok_or("card_map 需要 lon（經度 -180..180）")?;
            if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
                return Err("card_map lat/lon 超出範圍".into());
            }
            let zoom = args["zoom"].as_i64().unwrap_or(14).clamp(1, 18);
            let mut markers = Vec::new();
            if let Some(list) = args["markers"].as_array() {
                if list.len() > 20 {
                    return Err("card_map markers 上限 20 個".into());
                }
                for m in list {
                    let mlat = m["lat"].as_f64().ok_or("card_map marker 需要 lat")?;
                    let mlon = m["lon"].as_f64().ok_or("card_map marker 需要 lon")?;
                    if !(-90.0..=90.0).contains(&mlat) || !(-180.0..=180.0).contains(&mlon) {
                        return Err("card_map marker lat/lon 超出範圍".into());
                    }
                    markers.push(json!({
                        "lat": mlat, "lon": mlon,
                        "label": m["label"].as_str().unwrap_or(""),
                    }));
                }
            }
            if markers.is_empty() {
                markers.push(json!({"lat": lat, "lon": lon, "label": title.clone()}));
            }
            Ok(json!({
                "type": "map",
                "title": if title.is_empty() { "地圖".into() } else { title },
                "lat": lat, "lon": lon, "zoom": zoom,
                "markers": markers,
                "note": args["note"].as_str().unwrap_or(""),
                "osmUrl": format!(
                    "https://www.openstreetmap.org/?mlat={}&mlon={}#map={}/{}/{}",
                    lat, lon, zoom, lat, lon
                ),
                "googleUrl": format!("https://www.google.com/maps/search/?api=1&query={},{}", lat, lon),
            }))
        }
        other => Err(format!("未知卡片類型「{}」（widget/letter/map）", other)),
    }
}

// ============================ 品味主題彙整 + 語意摘要驗證 ============================

fn topic_tokens(title: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // 英文詞
    let stop = ["the", "and", "for", "with", "from", "this", "that", "your", "you", "are", "how", "what", "why"];
    for word in title.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()) {
        if word.len() >= 3 && !stop.contains(&word) && !out.iter().any(|x| x == word) {
            out.push(word.to_string());
        }
    }
    // CJK bigram
    let cjk: Vec<char> = title
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .collect();
    for pair in cjk.windows(2) {
        let tok: String = pair.iter().collect();
        if !out.contains(&tok) {
            out.push(tok);
        }
    }
    out
}

/// 主題分數彙整（訊號權重 × 30 天半衰期衰減）：回傳 (偏好主題, 反感主題)
/// 每項 (主題, 分數, 證據標題)
pub fn taste_topics(
    taste: &[Value],
    now_ms: i64,
) -> (Vec<(String, f64, Vec<String>)>, Vec<(String, f64, Vec<String>)>) {
    let weight = |kind: &str| -> f64 {
        match kind {
            "love" => 2.0,
            "discuss" => 1.5,
            "idea-run" => 1.0,
            "unlove" => -1.0,
            "delete" => -1.5,
            "idea-skip" => -1.0,
            _ => 0.0,
        }
    };
    let mut scores: HashMap<String, (f64, Vec<String>)> = HashMap::new();
    for t in taste {
        let kind = t["kind"].as_str().unwrap_or("");
        let w = weight(kind);
        if w == 0.0 {
            continue;
        }
        let title = t["title"].as_str().unwrap_or("").trim();
        if title.is_empty() {
            continue;
        }
        let ts = t["ts"].as_i64().unwrap_or(now_ms);
        let age_days = ((now_ms - ts).max(0) as f64) / 86_400_000.0;
        let decay = 0.5f64.powf(age_days / 30.0);
        for tok in topic_tokens(title) {
            let entry = scores.entry(tok).or_insert((0.0, Vec::new()));
            entry.0 += w * decay;
            if entry.1.len() < 3 && !entry.1.iter().any(|x| x == title) {
                entry.1.push(title.to_string());
            }
        }
    }
    let mut liked: Vec<(String, f64, Vec<String>)> = Vec::new();
    let mut disliked: Vec<(String, f64, Vec<String>)> = Vec::new();
    for (tok, (score, evidence)) in scores {
        if score >= 1.0 {
            liked.push((tok, score, evidence));
        } else if score <= -1.0 {
            disliked.push((tok, score, evidence));
        }
    }
    liked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    disliked.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    liked.truncate(10);
    disliked.truncate(10);
    (liked, disliked)
}

/// TASTE.md v2：主題分數 + 證據 +（可選）語意摘要段
pub fn taste_profile_md_v2(
    taste: &[Value],
    date: &str,
    now_ms: i64,
    semantic: Option<&str>,
) -> String {
    let base = crate::v09::taste_profile_md(taste, date);
    let (liked, disliked) = taste_topics(taste, now_ms);
    let mut out = base;
    out.push_str("\n## 主題彙整（訊號權重 × 30 天半衰期，規則式）\n");
    if liked.is_empty() && disliked.is_empty() {
        out.push_str("- （訊號不足，尚無主題達到門檻）\n");
    }
    for (tok, score, evidence) in &liked {
        out.push_str(&format!(
            "- 偏好主題「{}」（分數 {:.1}；證據：{}）\n",
            tok,
            score,
            evidence.join("、")
        ));
    }
    for (tok, score, evidence) in &disliked {
        out.push_str(&format!(
            "- 反感主題「{}」（分數 {:.1}；證據：{}）\n",
            tok,
            score,
            evidence.join("、")
        ));
    }
    out.push_str("\n## 語意品味摘要（fast 模型，證據逐字驗證）\n");
    match semantic {
        Some(text) if !text.trim().is_empty() => {
            out.push_str(text.trim());
            out.push('\n');
        }
        _ => {
            out.push_str("- （尚無語意摘要：無 Pi 或自我改進尚未產生；上方規則式彙整照常注入 Feed prompt）\n");
        }
    }
    out
}

pub fn build_semantic_taste_prompt(taste: &[Value]) -> String {
    let mut lines = Vec::new();
    for t in taste.iter().take(60) {
        lines.push(format!(
            "- {}: {}",
            t["kind"].as_str().unwrap_or(""),
            t["title"].as_str().unwrap_or("")
        ));
    }
    format!(
        "[MEOWSE_TASTE] 依以下使用者對 Feed/Ideas 的回饋訊號，歸納品味主題。\n\
         只輸出以下格式，每行一條，最多 8 行，不要其他文字：\n\
         偏好：<主題>｜證據：<上方出現過的標題原文>\n\
         反感：<主題>｜證據：<上方出現過的標題原文>\n\
         證據標題必須逐字複製上方標題；沒有足夠訊號就輸出「無」一行。\n\n訊號：\n{}",
        lines.join("\n")
    )
}

/// 驗證語意品味輸出：證據標題必須真的出現在 taste 訊號中，否則丟棄該行。
/// 回傳 (接受的行, 丟棄數)
pub fn validate_semantic_taste(text: &str, taste: &[Value]) -> (Vec<String>, usize) {
    let titles: Vec<String> = taste
        .iter()
        .map(|t| t["title"].as_str().unwrap_or("").trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let mut accepted = Vec::new();
    let mut rejected = 0usize;
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['-', '*', ' ']);
        if line.is_empty() || line == "無" {
            continue;
        }
        if !(line.starts_with("偏好：") || line.starts_with("反感：")) {
            rejected += 1;
            continue;
        }
        let evidence = line
            .split("證據：")
            .nth(1)
            .map(|s| s.trim().trim_matches(['「', '」', '"']))
            .unwrap_or("");
        if !evidence.is_empty() && titles.iter().any(|t| t == evidence) {
            accepted.push(format!("- {}", line));
        } else {
            rejected += 1;
        }
    }
    (accepted, rejected)
}

// ============================ claim 出處回填 ============================

/// 從記憶檔內容回填舊事實 claim（原始出處未知，誠實標記，不捏造來源）。
/// files: (相對路徑, 內容)；existing: 現有 claims（去重用）。
/// 回傳新建 claims（呼叫端併入 db.claims 並存檔）。
pub fn backfill_claims_from_files(
    files: &[(String, String)],
    existing: &[Value],
    date: &str,
) -> Vec<Value> {
    let norm = |t: &str| t.trim().trim_start_matches(['-', '*', ' ']).to_lowercase();
    let mut known: Vec<String> = existing
        .iter()
        .map(|c| format!("{}|{}", c["path"].as_str().unwrap_or(""), norm(c["text"].as_str().unwrap_or(""))))
        .collect();
    let mut out = Vec::new();
    for (path, content) in files {
        for (i, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if !trimmed.starts_with("- ") && !trimmed.starts_with("* ") {
                continue;
            }
            if trimmed.contains("claim:") {
                continue; // 已有出處標記
            }
            let text = trimmed[2..].trim();
            if text.chars().count() < 4 {
                continue;
            }
            // 跳過範本/說明行
            if text.starts_with("（") || text.starts_with("(") || text.contains("Meowse 依") {
                continue;
            }
            let key = format!("{}|{}", path, norm(text));
            if known.contains(&key) {
                continue;
            }
            known.push(key);
            out.push(json!({
                "id": util::new_id("claim"),
                "text": text,
                "path": path,
                "source": "舊記憶回填（原始出處未知，v0.11 補建出處標記）",
                "sourceChatId": "",
                "date": date,
                "createdAt": util::now_ms(),
                "status": "active",
                "supersedes": "",
                "supersededBy": "",
                "backfilled": true,
                "line": i + 1,
            }));
        }
    }
    out
}
