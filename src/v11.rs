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

use crate::util::LockExt;

use crate::effects;

mod crypto_core;
pub use self::crypto_core::*;

mod backup_p256;
pub use self::backup_p256::*;

mod x509_der;
pub use self::x509_der::*;

mod tls_server;
pub(crate) use self::tls_server::*;

mod tz_settings;
pub use self::tz_settings::*;

mod notify_lan_pwa;
pub use self::notify_lan_pwa::*;

mod voice_cards_claims;
pub use self::voice_cards_claims::*;
