// Phase3 拆分：自 src/v11.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ OS 亂數 ============================

/// 密碼學用途亂數：Linux /dev/urandom；Windows BCryptGenRandom（系統 RNG）。
/// 失敗回 Err，絕不退回時間雜湊（金鑰材料不可預測性是硬需求）。
pub(crate) fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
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
        let mut f = effects::open_file("/dev/urandom")
            .map_err(|e| format!("開啟 /dev/urandom 失敗：{}", e))?;
        f.read_exact(&mut buf)
            .map_err(|e| format!("讀取 /dev/urandom 失敗：{}", e))?;
        Ok(buf)
    }
}


pub(crate) fn random_hex(bytes: usize) -> Result<String, String> {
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
pub(super) struct Sha256 {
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
    pub(crate) fn update(&mut self, mut data: &[u8]) {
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
    pub(crate) fn finalize(mut self) -> [u8; 32] {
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
#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
fn hkdf_sha256(salt: Option<&[u8]>, ikm: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    let zeros = [0u8; 32];
    let prk = hmac_sha256(salt.unwrap_or(&zeros), &[ikm]);
    hkdf_expand(&prk, info, len)
}


pub(super) fn hkdf_expand(prk: &[u8; 32], info: &[u8], len: usize) -> Vec<u8> {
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
pub(super) fn xchacha_encrypt(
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


pub(super) fn xchacha_decrypt(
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
