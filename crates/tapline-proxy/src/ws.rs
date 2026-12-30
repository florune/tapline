use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use tapline_core::{RecordId, TrafficStore, WsDirection, WsFrame, WsOpcode};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Copies raw bytes losslessly between two upgraded WebSocket streams while
/// non-destructively parsing RFC6455 frames for inspection.
pub async fn relay_websocket_with_tap<C, S>(
    client: C,
    server: S,
    store: Arc<TrafficStore>,
    record_id: RecordId,
    started: Instant,
) where
    C: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut c_read, mut c_write) = tokio::io::split(client);
    let (mut s_read, mut s_write) = tokio::io::split(server);
    let seq = Arc::new(AtomicUsize::new(0));

    let store_c = store.clone();
    let seq_c = seq.clone();
    let c2s = tokio::spawn(async move {
        let mut parser = WsFrameTap::new(WsDirection::ClientToServer);
        let mut buf = [0u8; 8192];
        loop {
            match c_read.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if s_write.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    store_c.add_io_bytes(n as u64, 0);
                    let elapsed = started.elapsed().as_millis() as u64;
                    for frame in parser.feed(&buf[..n], elapsed, &seq_c) {
                        store_c.append_ws_frame(record_id, frame);
                    }
                }
            }
        }
        let _ = s_write.shutdown().await;
    });

    let store_s = store.clone();
    let seq_s = seq.clone();
    let s2c = tokio::spawn(async move {
        let mut parser = WsFrameTap::new(WsDirection::ServerToClient);
        let mut buf = [0u8; 8192];
        loop {
            match s_read.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if c_write.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    store_s.add_io_bytes(0, n as u64);
                    let elapsed = started.elapsed().as_millis() as u64;
                    for frame in parser.feed(&buf[..n], elapsed, &seq_s) {
                        store_s.append_ws_frame(record_id, frame);
                    }
                }
            }
        }
        let _ = c_write.shutdown().await;
    });

    let _ = tokio::join!(c2s, s2c);
}

struct WsFrameTap {
    direction: WsDirection,
    buf: Vec<u8>,
}

impl WsFrameTap {
    fn new(direction: WsDirection) -> Self {
        Self {
            direction,
            buf: Vec::new(),
        }
    }

    fn feed(&mut self, chunk: &[u8], elapsed_ms: u64, seq: &AtomicUsize) -> Vec<WsFrame> {
        // Bound internal parse buffer for huge binary frames
        if self.buf.len() > 2 * 1024 * 1024 {
            self.buf.clear();
        }
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();

        loop {
            if self.buf.len() < 2 {
                break;
            }
            let b0 = self.buf[0];
            let b1 = self.buf[1];
            let fin = (b0 & 0x80) != 0;
            let opcode = WsOpcode::from_u8(b0);
            let masked = (b1 & 0x80) != 0;
            let len7 = (b1 & 0x7f) as usize;
            let mut offset: usize = 2;
            let payload_len = if len7 < 126 {
                len7
            } else if len7 == 126 {
                if self.buf.len() < 4 {
                    break;
                }
                offset = 4;
                u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize
            } else {
                if self.buf.len() < 10 {
                    break;
                }
                offset = 10;
                u64::from_be_bytes([
                    self.buf[2],
                    self.buf[3],
                    self.buf[4],
                    self.buf[5],
                    self.buf[6],
                    self.buf[7],
                    self.buf[8],
                    self.buf[9],
                ]) as usize
            };

            let mask_len = if masked { 4 } else { 0 };
            let total_len = offset.saturating_add(mask_len).saturating_add(payload_len);
            if payload_len > 1024 * 1024 {
                // Record header only for giant frame without buffering full payload
                self.buf.clear();
                out.push(WsFrame {
                    seq: seq.fetch_add(1, Ordering::Relaxed),
                    timestamp_ms: elapsed_ms,
                    direction: self.direction,
                    opcode,
                    fin,
                    payload_len,
                    preview: format!("<large frame {payload_len} bytes>"),
                });
                break;
            }
            if self.buf.len() < total_len {
                break;
            }

            let mask_key = if masked {
                [
                    self.buf[offset],
                    self.buf[offset + 1],
                    self.buf[offset + 2],
                    self.buf[offset + 3],
                ]
            } else {
                [0; 4]
            };
            let payload_start = offset + mask_len;
            let mut payload = self.buf[payload_start..total_len].to_vec();
            if masked {
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= mask_key[i % 4];
                }
            }
            self.buf.drain(..total_len);

            let preview = match opcode {
                WsOpcode::Text => {
                    let s = String::from_utf8_lossy(&payload);
                    if s.len() > 4096 {
                        format!("{}...", &s[..s.floor_char_boundary(4096)])
                    } else {
                        s.into_owned()
                    }
                }
                WsOpcode::Close => {
                    if payload.len() >= 2 {
                        let code = u16::from_be_bytes([payload[0], payload[1]]);
                        let reason = String::from_utf8_lossy(&payload[2..]);
                        format!("Close({code}) {reason}")
                    } else {
                        "Close".into()
                    }
                }
                WsOpcode::Ping | WsOpcode::Pong => format!("{} ({} B)", opcode.label(), payload.len()),
                _ => format!("<{} {} bytes>", opcode.label(), payload.len()),
            };

            out.push(WsFrame {
                seq: seq.fetch_add(1, Ordering::Relaxed),
                timestamp_ms: elapsed_ms,
                direction: self.direction,
                opcode,
                fin,
                payload_len,
                preview,
            });
        }
        out
    }
}
