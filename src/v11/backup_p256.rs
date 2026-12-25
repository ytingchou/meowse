// Phase3 拆分：自 src/v11.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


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
    if let Ok(rd) = effects::read_dir(dir) {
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
        if effects::delete_file(&f).is_ok() {
            removed += 1;
        }
    }
    removed
}


// ============================ P-256（ECDH + ECDSA） ============================
// Jacobian 座標 scalar mult；field 乘法以 512-bit 長除法取模（正確性優先，
// 握手只需數千次乘法，實測遠低於 100ms）。非 constant-time：本機/區網
// 自簽 TLS 的已知限制，文件明說；不拿來保護高價值長期金鑰。

pub(super) type Big256 = [u64; 4]; // little-endian limbs


const P256_P: Big256 = [
    0xffffffffffffffff, 0x00000000ffffffff, 0x0000000000000000, 0xffffffff00000001,
];

pub(super) const P256_N: Big256 = [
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


pub(super) fn big_from_bytes_be(b: &[u8]) -> Big256 {
    let mut out = [0u64; 4];
    for (i, byte) in b.iter().rev().enumerate() {
        if i >= 32 {
            break;
        }
        out[i / 8] |= (*byte as u64) << (8 * (i % 8));
    }
    out
}


pub(super) fn big_to_bytes_be(a: &Big256) -> [u8; 32] {
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[31 - i] = (a[i / 8] >> (8 * (i % 8))) as u8;
    }
    out
}


pub(super) fn big_cmp(a: &Big256, b: &Big256) -> std::cmp::Ordering {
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


fn add_mod(a: &Big256, b: &Big256, m: &Big256) -> Big256 {
    let (sum, carry) = big_add_raw(a, b);
    if carry == 1 || big_cmp(&sum, m) != std::cmp::Ordering::Less {
        // sum - m（carry 時 sum 已溢位，減 m 仍正確：(sum+2^256)-m 的低 256 位）
        big_sub_raw(&sum, m)
    } else {
        sum
    }
}


fn sub_mod(a: &Big256, b: &Big256, m: &Big256) -> Big256 {
    if big_cmp(a, b) == std::cmp::Ordering::Less {
        let (sum, _) = big_add_raw(a, m);
        big_sub_raw(&sum, b)
    } else {
        big_sub_raw(a, b)
    }
}


/// (a*b) mod m：512-bit 乘積 + 逐位長除法
fn mul_mod(a: &Big256, b: &Big256, m: &Big256) -> Big256 {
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


fn pow_mod(base: &Big256, exp: &Big256, m: &Big256) -> Big256 {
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
fn inv_mod(a: &Big256, m: &Big256) -> Big256 {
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


fn p256_on_curve(x: &Big256, y: &Big256) -> bool {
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


pub(super) fn p256_public_from_private(d: &Big256) -> Option<Vec<u8>> {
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
                        let mut half_n = P256_N;
                        for i in 0..3 {
                            half_n[i] = (half_n[i] >> 1) | ((P256_N[i + 1] & 1) << 63);
                        }
                        half_n[3] >>= 1;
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
