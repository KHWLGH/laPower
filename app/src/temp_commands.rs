// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Manage the optional external TCP temperature service thread.

use std::future::Future;
use std::io;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::Poll;
use std::thread;
use std::time::{Duration, Instant};

use crate::events::Feed;

use crate::stream_commands::stop_task;
use crate::{temperature_reader, AppState, BackgroundTask};

const CONNECT_TOTAL_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_MIN_PER_ADDR: Duration = Duration::from_millis(500);
const SHUTDOWN_POLL: Duration = Duration::from_millis(100);

enum ConnectError {
    ShuttingDown,
    Io(io::Error),
}

async fn connect_cancellable(
    socket: SocketAddr,
    deadline: Instant,
    shutting_down: &AtomicBool,
) -> Result<TcpStream, ConnectError> {
    let mut connect = std::pin::pin!(tokio::net::TcpStream::connect(socket));
    let first_wait = deadline
        .saturating_duration_since(Instant::now())
        .min(SHUTDOWN_POLL);
    let mut tick = std::pin::pin!(tokio::time::sleep(first_wait));
    let stream = std::future::poll_fn(|cx| loop {
        if shutting_down.load(Ordering::Acquire) {
            return Poll::Ready(Err(ConnectError::ShuttingDown));
        }
        if let Poll::Ready(result) = connect.as_mut().poll(cx) {
            return Poll::Ready(result.map_err(ConnectError::Io));
        }
        let now = Instant::now();
        if now >= deadline {
            return Poll::Ready(Err(ConnectError::Io(io::Error::new(
                io::ErrorKind::TimedOut,
                "connection timed out",
            ))));
        }
        if tick.as_mut().poll(cx).is_pending() {
            return Poll::Pending;
        }
        let next = (now + SHUTDOWN_POLL).min(deadline);
        tick.as_mut().reset(tokio::time::Instant::from_std(next));
    })
    .await?;
    let stream = stream.into_std().map_err(ConnectError::Io)?;
    stream.set_nonblocking(false).map_err(ConnectError::Io)?;
    Ok(stream)
}

/// 连接温度服务
pub(crate) fn connect(
    ip: String,
    port: u16,
    state: &AppState,
    feed: Arc<Feed>,
) -> Result<String, crate::app_error::AppError> {
    let result: Result<String, String> = (|| {
        {
            let mut task_slot = state
                .temp_task
                .lock()
                .map_err(|_| "温度任务状态已损坏".to_string())?;
            stop_task(&mut task_slot);
            if state.shutting_down.load(Ordering::Acquire) {
                return Err("app is shutting down".to_string());
            }
        }

        let addr = format!("{ip}:{port}");
        let mut addrs: Vec<_> = (ip.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| format!("无效地址: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("无法解析地址 {addr}"));
        }
        if state.shutting_down.load(Ordering::Acquire) {
            return Err("app is shutting down".to_string());
        }
        addrs.sort_by_key(|socket| u8::from(socket.is_ipv6()));

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("无法初始化网络运行时: {e}"))?;

        let total_deadline = Instant::now() + CONNECT_TOTAL_TIMEOUT;
        let mut last_error = None;
        let mut stream = None;
        for (idx, socket) in addrs.iter().enumerate() {
            if state.shutting_down.load(Ordering::Acquire) {
                return Err("app is shutting down".to_string());
            }
            let now = Instant::now();
            let remaining = total_deadline.saturating_duration_since(now);
            if remaining.is_zero() {
                break;
            }
            let left = (addrs.len() - idx) as u32;
            let slice = remaining
                .checked_div(left)
                .unwrap_or(remaining)
                .max(CONNECT_MIN_PER_ADDR)
                .min(remaining);
            let addr_deadline = now + slice;
            match runtime.block_on(connect_cancellable(
                *socket,
                addr_deadline,
                &state.shutting_down,
            )) {
                Ok(connected) => {
                    stream = Some(connected);
                    break;
                }
                Err(ConnectError::ShuttingDown) => {
                    return Err("app is shutting down".to_string());
                }
                Err(ConnectError::Io(error)) => last_error = Some(error),
            }
        }
        let stream = stream.ok_or_else(|| {
            format!(
                "连接失败: {}",
                last_error
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "无可用地址".to_string())
            )
        })?;

        stream
            .set_read_timeout(Some(Duration::from_millis(250)))
            .map_err(|e| format!("设置超时失败: {}", e))?;

        let mut task_slot = state
            .temp_task
            .lock()
            .map_err(|_| "温度任务状态已损坏".to_string())?;
        stop_task(&mut task_slot);
        if state.shutting_down.load(Ordering::Acquire) {
            return Err("app is shutting down".to_string());
        }

        // 启动接收线程
        let running = Arc::new(AtomicBool::new(true));
        let running_for_thread = Arc::clone(&running);

        let join = thread::spawn(move || {
            let result = temperature_reader::receive(stream, &running_for_thread, |temp| {
                feed.temperature(Some(temp));
            });
            if running_for_thread.load(Ordering::Relaxed) {
                if let Err(error) = result {
                    eprintln!("温度读取错误: {error}");
                }
                feed.temperature(None);
            }
            running_for_thread.store(false, Ordering::Relaxed);
        });
        task_slot.replace(BackgroundTask {
            running,
            joins: vec![join],
            session: None,
            panicked: false,
        });

        Ok(format!("已连接到温度服务 {}", addr))
    })();
    result.map_err(|detail| crate::app_error::AppError::new("tempConnectFailed", detail))
}

/// 断开温度服务
pub(crate) fn disconnect(state: &AppState) -> Result<String, crate::app_error::AppError> {
    let result: Result<String, String> = (|| {
        let mut task_slot = state
            .temp_task
            .lock()
            .map_err(|_| "温度任务状态已损坏".to_string())?;
        stop_task(&mut task_slot);
        Ok("已断开温度服务连接".to_string())
    })();
    result.map_err(|detail| crate::app_error::AppError::new("tempDisconnectFailed", detail))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn connect_rejects_when_shutting_down_without_spawning_reader() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = AppState::default();
        state.shutting_down.store(true, Ordering::Release);
        let feed = Arc::new(Feed::new(async_channel::unbounded().0));

        let err = connect("127.0.0.1".into(), port, &state, feed).unwrap_err();
        assert_eq!(err.code, "tempConnectFailed");
        assert!(state.temp_task.lock().unwrap().is_none());
    }

    #[test]
    fn connect_and_disconnect_round_trip_on_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(50));
        });
        let state = AppState::default();
        let feed = Arc::new(Feed::new(async_channel::unbounded().0));

        connect("127.0.0.1".into(), port, &state, feed).unwrap();
        assert!(state.temp_task.lock().unwrap().is_some());
        disconnect(&state).unwrap();
        assert!(state.temp_task.lock().unwrap().is_none());
        server.join().unwrap();
    }
}
