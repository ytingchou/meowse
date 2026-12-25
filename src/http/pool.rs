// v0.24.1 P1 執行緒池 + SSE multiplexer。
//
// 舊版 thread-per-connection（上限 128）：每條連線一條執行緒，
// SSE 長連線與閒置 keep-alive 都佔一條（20 SSE = +20 執行緒、
// 各自 glibc arena 保留，見 perf 報告 H6）。
// 新版：
// - 連線走動態執行緒池：有需求才 spawn、上限 64、閒置 30s 回收
//   至保留 2 條；佇列上限 64，滿了拒絕新連線（背壓，與舊版
//   超過 128 直接關閉語意相同）。worker panic 隔離不減員。
// - 明文 SSE 交給單一 multiplexer 執行緒：非阻塞寫入、5s ping、
//   慢消費者緩衝超過 256KB 斷開（EventSource 自動重連）。
//   TLS SSE（v11 區網 listener）維持連線執行緒寫入（量少、
//   TlsStream 非 TcpStream 無法進 mux），語意不變。
// - 關閉語意：stop 旗標置位後 mux 斷開全部 SSE 退出；pool
//   worker 在佇列清空後閒置回收，不殭屍。
use std::collections::VecDeque;
use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::SseReceiver;
use crate::effects;
use crate::util::LockExt;

pub(crate) const MAX_WORKERS: usize = 64;
const MIN_WORKERS: usize = 2;
const QUEUE_CAP: usize = 64;
const IDLE_RETIRE: Duration = Duration::from_secs(30);
const SSE_CAP: usize = 128;
const SSE_BUF_CAP: usize = 256 * 1024;

static POOL_WORKERS: AtomicUsize = AtomicUsize::new(0);
static POOL_QUEUED: AtomicUsize = AtomicUsize::new(0);
static SSE_CONNS: AtomicUsize = AtomicUsize::new(0);

/// (pool workers, queued jobs, mux SSE connections) 全域快照，
/// 供效能預算測試與診斷；多 server（主 + LAN）時為合計。
pub fn thread_pool_stats() -> (usize, usize, usize) {
    (
        POOL_WORKERS.load(Ordering::SeqCst),
        POOL_QUEUED.load(Ordering::SeqCst),
        SSE_CONNS.load(Ordering::SeqCst),
    )
}

type Job = Box<dyn FnOnce() + Send + 'static>;

struct PoolState {
    queue: VecDeque<Job>,
    workers: usize,
    idle: usize,
}

pub(crate) struct ConnPool {
    state: Arc<(Mutex<PoolState>, Condvar)>,
}

impl ConnPool {
    pub(crate) fn new() -> Self {
        ConnPool {
            state: Arc::new((
                Mutex::new(PoolState { queue: VecDeque::new(), workers: 0, idle: 0 }),
                Condvar::new(),
            )),
        }
    }

    /// 提交連線工作；佇列滿回 false（呼叫端關閉連線，背壓）。
    pub(crate) fn submit<F: FnOnce() + Send + 'static>(&self, job: F) -> bool {
        let (lock, cvar) = &*self.state;
        let mut st = lock.lock_recover();
        if st.queue.len() >= QUEUE_CAP {
            return false;
        }
        st.queue.push_back(Box::new(job));
        POOL_QUEUED.store(st.queue.len(), Ordering::SeqCst);
        if st.idle == 0 && st.workers < MAX_WORKERS {
            st.workers += 1;
            POOL_WORKERS.fetch_add(1, Ordering::SeqCst);
            let state = self.state.clone();
            effects::spawn_thread(move || worker_loop(state));
        }
        cvar.notify_one();
        true
    }
}

fn worker_loop(state: Arc<(Mutex<PoolState>, Condvar)>) {
    let (lock, cvar) = &*state;
    loop {
        let job = {
            let mut st = lock.lock_recover();
            loop {
                if let Some(job) = st.queue.pop_front() {
                    POOL_QUEUED.store(st.queue.len(), Ordering::SeqCst);
                    break job;
                }
                st.idle += 1;
                let (guard, timeout) = cvar
                    .wait_timeout(st, IDLE_RETIRE)
                    .unwrap_or_else(|e| e.into_inner());
                st = guard;
                st.idle -= 1;
                if timeout.timed_out()
                    && st.queue.is_empty()
                    && st.workers > MIN_WORKERS
                {
                    st.workers -= 1;
                    POOL_WORKERS.fetch_sub(1, Ordering::SeqCst);
                    return;
                }
            }
        };
        // worker 不因單一連線 panic 減員（serve_conn 內已有隔離，
        // 這裡是最後防線）
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
    }
}

struct SseConn {
    stream: TcpStream,
    rx: SseReceiver,
    buf: Vec<u8>,
    last_ping: Instant,
}

#[derive(Clone)]
pub(crate) struct SseHub {
    tx: SyncSender<(TcpStream, SseReceiver)>,
}

impl SseHub {
    pub(crate) fn new(stop: Arc<AtomicBool>) -> Self {
        let (tx, rx) = sync_channel::<(TcpStream, SseReceiver)>(SSE_CAP);
        effects::spawn_thread(move || mux_loop(rx, stop));
        SseHub { tx }
    }

    /// 交給 mux；佇列滿把連線還給呼叫端（退回連線執行緒寫入）。
    pub(crate) fn submit(
        &self,
        stream: TcpStream,
        rx: SseReceiver,
    ) -> Result<(), (TcpStream, SseReceiver)> {
        self.tx.try_send((stream, rx)).map_err(|e| match e {
            std::sync::mpsc::TrySendError::Full(v) => v,
            std::sync::mpsc::TrySendError::Disconnected(v) => v,
        })
    }
}

fn mux_loop(
    rx: std::sync::mpsc::Receiver<(TcpStream, SseReceiver)>,
    stop: Arc<AtomicBool>,
) {
    let mut conns: Vec<SseConn> = Vec::new();
    loop {
        if stop.load(Ordering::SeqCst) {
            SSE_CONNS.store(0, Ordering::SeqCst);
            return;
        }
        // 收新連線（有連線時短 tick 掃描事件，閒置時長 tick 省 CPU）
        let tick = if conns.is_empty() {
            Duration::from_millis(200)
        } else {
            Duration::from_millis(20)
        };
        match rx.recv_timeout(tick) {
            Ok((stream, sse_rx)) => {
                if conns.len() < SSE_CAP && stream.set_nonblocking(true).is_ok() {
                    let head = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\nConnection: keep-alive\r\n\r\n";
                    conns.push(SseConn {
                        stream,
                        rx: sse_rx,
                        buf: head.to_vec(),
                        last_ping: Instant::now(),
                    });
                    SSE_CONNS.store(conns.len(), Ordering::SeqCst);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                if conns.is_empty() {
                    return;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        if conns.is_empty() {
            continue;
        }
        let now = Instant::now();
        conns.retain_mut(|conn| {
            // 排空事件佇列進寫入緩衝
            loop {
                match conn.rx.rx.try_recv() {
                    Ok(data) => {
                        conn.buf.extend_from_slice(b"data: ");
                        conn.buf.extend_from_slice(data.as_bytes());
                        conn.buf.extend_from_slice(b"\n\n");
                        if conn.buf.len() > SSE_BUF_CAP {
                            return false; // 慢消費者：斷開重連
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return false,
                }
            }
            if now.duration_since(conn.last_ping) >= Duration::from_secs(5) {
                conn.buf.extend_from_slice(b": ping\n\n");
                conn.last_ping = now;
            }
            while !conn.buf.is_empty() {
                match conn.stream.write(&conn.buf) {
                    Ok(0) => return false,
                    Ok(n) => {
                        conn.buf.drain(..n);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => return false,
                }
            }
            true
        });
        SSE_CONNS.store(conns.len(), Ordering::SeqCst);
    }
}
