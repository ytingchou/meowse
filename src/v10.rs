//! v0.10：文件產出管線（PDF/xlsx/pptx/docx 手寫 zip+XML、CSV、HTML 簡報）、
//! 更新機制（update_source：私人 GitLab/Azure/manifest 來源檢查；update：下載/checksum/替換/回退）、Skills 管理（啟停/版本/
//! 來源/預覽/匯入匯出）、自我改進語意整理（Pi fast 結構化輸出解析與安全套用）。
//! 零新依賴：zip 用 util::deflate_fixed + crc32，PDF 手寫物件/xref，
//! CJK 字型用 PDF 內建 CIDFont（STSong-Light/UniGB-UCS2-H，閱讀器內建，
//! 不嵌字型檔）；OOXML 全部手寫 XML。誠實限制寫在各函式註解與 README。

use serde_json::{json, Value};

#[cfg_attr(windows, allow(unused_imports))]
use std::fs;

use std::io::{Read, Write};

use std::path::{Path, PathBuf};

use std::time::Duration;


use crate::util;

use crate::v09::sha256_hex;

use crate::effects;

mod docs_pdf;
pub use self::docs_pdf::*;

mod office;
use self::office::*;

mod update;
pub use self::update::*;

mod update_http;
pub use self::update_http::*;

mod update_source;
pub use self::update_source::*;
