// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Device connection lifecycle, acquisition stream orchestration and shutdown commands.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::events::{Feed, Notice};
use hidapi::HidApi;

use crate::hid_source::{collect_supported_device_infos, device_info_from_hid, HidSource};
use crate::pd_capture::{now_ms, PdEvent};
use crate::{
    acquire, km003c_session, stream, usb_port, AppState, BackgroundTask, DeviceFamily, DeviceInfo,
    DeviceSession,
};

pub(crate) use stream::Outgoing as DeviceOutgoing;

const PD_PENDING_CAP: usize = 256;

pub(crate) fn enqueue_pd_pending(pending: &mut VecDeque<Arc<PdEvent>>, event: Arc<PdEvent>) {
    if pending.len() >= PD_PENDING_CAP {
        pending.pop_front();
    }
    pending.push_back(event);
}

/// 把 pending 里的 PD 事件尽量送进通道。发送端已断开时返回 `false`。
pub(crate) fn drain_pd_pending(
    tx: &mpsc::SyncSender<DeviceOutgoing>,
    pending: &mut VecDeque<Arc<PdEvent>>,
) -> bool {
    while let Some(event) = pending.pop_front() {
        match tx.try_send(DeviceOutgoing::Pd(event)) {
            Ok(()) => {}
            Err(mpsc::TrySendError::Disconnected(_)) => return false,
            Err(mpsc::TrySendError::Full(msg)) => {
                if let DeviceOutgoing::Pd(event) = msg {
                    pending.push_front(event);
                }
                break;
            }
        }
    }
    true
}

/// Keep the stopped session until its final seq has been acknowledged.
pub(crate) fn drain_device_task(task: &mut BackgroundTask) -> Result<Option<stream::End>, String> {
    task.running.store(false, Ordering::Release);
    for join in task.joins.drain(..) {
        // Even after a producer failure the consumer must be joined. Dropping
        // the remaining handles would allow it to outlive a reconnect.
        task.panicked |= join.join().is_err();
    }
    if task.panicked {
        return Err("device worker panicked".into());
    }
    match &task.session {
        Some(session) => Ok(session
            .end
            .lock()
            .map_err(|_| "stream end state poisoned")?
            .clone()),
        None => Ok(None),
    }
}

pub(crate) fn stop_task(slot: &mut Option<BackgroundTask>) {
    if let Some(task) = slot.take() {
        task.stop();
    }
}

/// 终态逃生口的前半段：校验并取回末包回执，不动 `consumed`。
///
/// 与 `drain_device_task` 分开放，是为了让 `shutdown` 的严格校验一字不改地继续守着
/// 正常路径。走到这里的生产端已经停止、线程已 join、`end` 已定稿（或工作线程已 panic
/// 退出），屏障保护的样本不会再出现；此时只剩「放行销毁」与「整个进程再也退不出去」两个选项。
/// 这里绝不写 `consumed`——空洞仍然是未消费。
pub(crate) fn abandon_device_task(
    task: &mut BackgroundTask,
    generation: u64,
) -> Result<Option<stream::End>, String> {
    if task.running.load(Ordering::Acquire) {
        return Err("cannot abandon a running stream".into());
    }
    if !task.joins.is_empty() {
        return Err("join all stream workers before retiring the session".into());
    }
    let Some(session) = task.session.as_ref() else {
        return Ok(None);
    };
    if session.generation != generation {
        return Err("stale stream generation".into());
    }
    let end = match session.end.lock() {
        Ok(guard) => guard.clone(),
        Err(_) if task.panicked => None,
        Err(_) => return Err("stream end state poisoned".into()),
    };
    if end.is_none() && !task.panicked {
        return Err("no stream end receipt to abandon".into());
    }
    Ok(end)
}

/// 枚举所有已连接的设备：维简 HID 仪表与 POWER-Z KM003C / KM002C
pub(crate) fn enumerate_devices() -> Result<Vec<DeviceInfo>, crate::app_error::AppError> {
    let result: Result<Vec<DeviceInfo>, String> = (|| {
        let api = HidApi::new().map_err(|e| format!("无法初始化HID API: {}", e))?;
        let mut devices = collect_supported_device_infos(&api);
        devices.extend(km003c_session::device_infos());
        Ok(devices)
    })();
    result.map_err(|detail| crate::app_error::AppError::new("hidInitFailed", detail))
}

pub(crate) fn connect_device_on_path(
    path: String,
    state: &AppState,
    feed: Arc<Feed>,
) -> Result<stream::Open, String> {
    if let Some(location) = path.strip_prefix(km003c_session::PATH_PREFIX) {
        return km003c_session::connect(&path, location, state, feed);
    }
    let api = HidApi::new().map_err(|e| e.to_string())?;

    let current_info = collect_supported_device_infos(&api)
        .into_iter()
        .find(|device| device.path == path)
        .or_else(|| {
            api.device_list()
                .find(|device| device.path().to_string_lossy() == path)
                .map(|device| device_info_from_hid(&api, device))
        })
        .ok_or("找不到指定设备")?;
    let (mut task_slot, had_session) = claim_device_slot(state)?;

    // 与 USB 端口枚举共用非独占打开策略。
    let path_cstr = std::ffi::CString::new(path.clone()).map_err(|e| e.to_string())?;
    let device = match usb_port::open_device_nonexclusive(&api, path_cstr.as_c_str()) {
        Ok(device) => device,
        Err(e) => {
            report_open_failure(state, had_session);
            return Err(format!("无法打开设备: {}", e));
        }
    };
    // 维简仪表没有写通路，不提供协议控制。
    if let Ok(mut control) = state.km003c.lock() {
        *control = None;
    }
    Ok(launch_stream(
        state,
        feed,
        &mut task_slot,
        current_info,
        |seed| (HidSource::new(device, seed.epoch), Vec::new()),
    ))
}

/// 为新连接占用设备槽：退出中拒绝；旧代还有未消费的已选点时拒绝退休它。
///
/// 返回持有中的设备槽锁，以及之前是否存在会话（打开失败时据此通知前端断开）。
pub(crate) fn claim_device_slot(
    state: &AppState,
) -> Result<(std::sync::MutexGuard<'_, Option<BackgroundTask>>, bool), String> {
    // Reconnect cannot retire a generation with unconsumed selected data.
    let mut task_slot = state.device_task.lock().map_err(|_| "设备任务状态已损坏")?;
    if state.shutting_down.load(Ordering::Acquire) {
        return Err("app is shutting down".into());
    }
    if let Some(task) = task_slot.as_mut() {
        let end = drain_device_task(task)?.ok_or("missing stream end receipt")?;
        let session = task.session.as_ref().ok_or("missing stream session")?;
        if session.consumed.load(Ordering::Acquire) != end.last_seq {
            return Err("consume and acknowledge old generation before reconnecting".into());
        }
    }
    let had_session = task_slot.is_some();
    stop_task(&mut task_slot);
    Ok((task_slot, had_session))
}

/// 新设备打开失败时清除已退休会话的设备信息。
pub(crate) fn report_open_failure(state: &AppState, had_session: bool) {
    if had_session {
        if let Ok(mut info) = state.current_device_info.lock() {
            *info = None;
        }
    }
}

/// 新会话的身份与时钟，在构造采集源之前确定。
pub(crate) struct SessionSeed {
    pub generation: u64,
    pub epoch: Instant,
    /// 会话存活标志；读线程、发射线程与附属线程共用。
    pub running: Arc<AtomicBool>,
}

struct EmitGuard {
    armed: bool,
    generation: u64,
    running: Arc<AtomicBool>,
    feed: Arc<Feed>,
}

impl Drop for EmitGuard {
    fn drop(&mut self) {
        if self.armed {
            self.running.store(false, Ordering::Release);
            self.feed.fail(self.generation);
            self.feed.send(Notice::StreamError {
                generation: self.generation,
                error: "device worker panicked".into(),
            });
        }
    }
}

/// 为已打开的设备启动发射线程与读线程，并装入设备槽。
///
/// `build` 在分配 generation 之后构造采集源，可以顺带启动附属线程；附属线程排在
/// 读线程与发射线程之后 join，停止条件同样是 `running`。
pub(crate) fn launch_stream<S, F>(
    state: &AppState,
    feed: Arc<Feed>,
    task_slot: &mut Option<BackgroundTask>,
    info: DeviceInfo,
    build: F,
) -> stream::Open
where
    S: acquire::Source + 'static,
    F: FnOnce(&SessionSeed) -> (S, Vec<JoinHandle<()>>),
{
    if let Ok(mut current) = state.current_device_info.lock() {
        *current = Some(info);
    }

    // 每个连接拥有自己的停止标志；旧连接即使延迟醒来也不会看到新连接的状态。
    let running_arc = Arc::new(AtomicBool::new(true));
    let generation = state.generation.fetch_add(1, Ordering::Relaxed) + 1;
    let epoch = Instant::now();
    let wall_anchor_ms = now_ms();
    let seed = SessionSeed {
        generation,
        epoch,
        running: Arc::clone(&running_arc),
    };
    let (source, extra_joins) = build(&seed);

    let (tx, rx) = mpsc::sync_channel(stream::CHANNEL_CAP);
    let (controls, control_rx) = mpsc::sync_channel(64);
    let produced = Arc::new(AtomicU64::new(0));
    let consumed = Arc::new(AtomicU64::new(0));
    let end = Arc::new(Mutex::new(None));
    let emit_rate_arc = Arc::clone(&state.sample_rate);
    let emit_running = Arc::clone(&running_arc);
    let emit_consumed = Arc::clone(&consumed);
    // The native window may issue Start as soon as connect returns. Publish the
    // generation before that can happen.
    let opened = feed.open(generation);
    let emit_join = thread::spawn(move || {
        let mut guard = EmitGuard {
            armed: true,
            generation,
            running: Arc::clone(&emit_running),
            feed: Arc::clone(&feed),
        };
        let result = opened.and_then(|()| {
            stream::emit_loop(
                rx,
                || {
                    Duration::from_millis(stream::batch_window_ms(
                        emit_rate_arc.load(Ordering::Relaxed),
                    ))
                },
                |samples, pds, end| feed.consume(samples, pds, end, &emit_consumed),
            )
        });
        guard.armed = false;
        if let Err(error) = result {
            emit_running.store(false, Ordering::Release);
            feed.fail(generation);
            feed.send(Notice::StreamError { generation, error });
        }
    });

    // Only the read thread changes segment/rate, always between device reads.
    let ctx = acquire::ReaderCtx {
        generation,
        epoch,
        wall_anchor_ms,
        running: Arc::clone(&running_arc),
        sample_rate: Arc::clone(&state.sample_rate),
        pd_log: Arc::clone(&state.pd_log),
        pd_capture: Arc::clone(&state.pd_capture_enabled),
        device_info: Arc::clone(&state.current_device_info),
        tx,
        controls: control_rx,
        produced: Arc::clone(&produced),
        consumed: Arc::clone(&consumed),
        end: Arc::clone(&end),
    };
    let read_join = thread::spawn(move || acquire::run_reader(source, ctx));

    let mut joins = vec![read_join, emit_join];
    joins.extend(extra_joins);
    task_slot.replace(BackgroundTask {
        running: running_arc,
        joins,
        session: Some(DeviceSession {
            generation,
            controls,
            produced,
            consumed,
            end,
        }),
        panicked: false,
    });

    stream::Open {
        generation,
        wall_anchor_ms,
    }
}

pub(crate) fn drain(
    generation: Option<u64>,
    state: &AppState,
) -> Result<Option<stream::End>, crate::app_error::AppError> {
    let result: Result<Option<stream::End>, String> = (|| {
        let mut slot = state.device_task.lock().map_err(|_| "设备任务状态已损坏")?;
        // A stale drain from an old connection must never stop the newer session.
        let stale = slot
            .as_ref()
            .and_then(|task| task.session.as_ref())
            .is_some_and(|session| generation.is_some_and(|g| session.generation != g));
        if stale {
            return Ok(None);
        }
        let result = slot.as_mut().map(drain_device_task).transpose();
        *state
            .current_device_info
            .lock()
            .map_err(|_| "设备信息状态已损坏")? = None;
        Ok(result?.flatten())
    })();
    result.map_err(|detail| crate::app_error::AppError::new("backendFailure", detail))
}

fn clear_retired_session_state(state: &AppState, generation: Option<u64>) {
    if let Ok(mut info) = state.current_device_info.lock() {
        *info = None;
    }
    if let Some(g) = generation {
        if let Ok(mut control) = state.km003c.lock() {
            if control.as_ref().is_some_and(|c| c.generation == g) {
                *control = None;
            }
        }
    }
}

/// 退休一个终态会话：让已经死掉的连接不再把「断开 / 重连 / 退出」全部锁死。
///
/// 只接受已经停止、已回收线程且已有末包回执（或工作线程已 panic）的会话，
/// 并且不改写 `consumed`，所以空洞依旧算未消费。
/// `shutdown` 的校验保持原样——放宽只发生在这条显式路径上。
pub(crate) fn abandon(
    generation: u64,
    state: &AppState,
) -> Result<Option<stream::End>, crate::app_error::AppError> {
    let result: Result<Option<stream::End>, String> = (|| {
        let mut slot = state.device_task.lock().map_err(|_| "设备任务状态已损坏")?;
        let Some(task) = slot.as_mut() else {
            return Ok(None);
        };
        let end = abandon_device_task(task, generation)?;
        slot.take();
        clear_retired_session_state(state, Some(generation));
        Ok(end)
    })();
    result.map_err(|detail| crate::app_error::AppError::new("backendFailure", detail))
}

/// 退休已停止且已 join 的 panic 会话（用于调用方不持有 generation 的退出兜底路径）。
pub(crate) fn abandon_panicked(state: &AppState) -> Result<(), crate::app_error::AppError> {
    let result: Result<(), String> = (|| {
        let mut slot = state.device_task.lock().map_err(|_| "设备任务状态已损坏")?;
        let Some(task) = slot.as_ref() else {
            return Ok(());
        };
        if task.running.load(Ordering::Acquire) {
            return Err("cannot abandon a running stream".into());
        }
        if !task.joins.is_empty() {
            return Err("join all stream workers before retiring the session".into());
        }
        if !task.panicked {
            return Err("stream session did not panic".into());
        }
        let gen_id = task.session.as_ref().map(|s| s.generation);
        slot.take();
        clear_retired_session_state(state, gen_id);
        Ok(())
    })();
    result.map_err(|detail| crate::app_error::AppError::new("backendFailure", detail))
}

pub(crate) fn set_segment(
    generation: u64,
    segment: u64,
    pd_enabled: bool,
    state: &AppState,
) -> Result<stream::Boundary, crate::app_error::AppError> {
    let result: Result<stream::Boundary, String> = (|| {
        let (reply, rx) = mpsc::channel();
        {
            let slot = state.device_task.lock().map_err(|_| "设备任务状态已损坏")?;
            let task = slot.as_ref().ok_or("device is not connected")?;
            let session = task.session.as_ref().ok_or("no stream session")?;
            if session.generation != generation || !task.running.load(Ordering::Acquire) {
                return Err("stale or stopped stream generation".into());
            }
            session
                .controls
                .try_send(stream::Control::Segment {
                    segment,
                    pd_enabled,
                    reply,
                })
                .map_err(|e| format!("recording control unavailable: {e}"))?;
        }
        // No timeout: an indeterminate timed-out start must never silently activate later.
        rx.recv()
            .map_err(|_| "device stopped before recording boundary".to_string())?
    })();
    result.map_err(|detail| crate::app_error::AppError::new("backendFailure", detail))
}

pub(crate) fn set_rate(
    rate: u64,
    generation: Option<u64>,
    state: &AppState,
) -> Result<Option<stream::Boundary>, crate::app_error::AppError> {
    let result: Result<Option<stream::Boundary>, String> = (|| {
        if !(1..=60_000).contains(&rate) {
            return Err("采样间隔必须在 1 到 60000 毫秒之间".to_string());
        }
        let minimum = state
            .current_device_info
            .lock()
            .map_err(|_| "设备信息状态已损坏")?
            .as_ref()
            .map_or(1, |info| {
                if info.family == DeviceFamily::Witrn {
                    10
                } else {
                    1
                }
            });
        if rate < minimum {
            return Err(format!("当前设备的采样间隔不能低于 {minimum} 毫秒"));
        }
        let (reply, rx) = mpsc::channel();
        {
            let slot = state.device_task.lock().map_err(|_| "设备任务状态已损坏")?;
            let live = slot
                .as_ref()
                .filter(|task| task.running.load(Ordering::Acquire));
            if let Some(task) = live {
                let session = task.session.as_ref().ok_or("no stream session")?;
                // 仅对匹配代次下速率命令；旧连接的迟到命令不得改新代。
                if generation.is_some_and(|g| session.generation != g) {
                    return Err("stale or stopped stream generation".into());
                }
                session
                    .controls
                    .try_send(stream::Control::Rate { rate, reply })
                    .map_err(|e| format!("sample rate control unavailable: {e}"))?;
            } else if generation.is_some() {
                return Err("stale or stopped stream generation".into());
            } else {
                state.sample_rate.store(rate, Ordering::Release);
                return Ok(None);
            }
        }
        rx.recv()
            .map_err(|_| "device stopped before rate boundary".to_string())?
            .map(Some)
    })();
    result.map_err(|detail| crate::app_error::AppError::new("backendFailure", detail))
}

pub(crate) fn finish_shutdown(
    generation: Option<u64>,
    last_seq: Option<u64>,
    state: &AppState,
) -> Result<(), crate::app_error::AppError> {
    let result: Result<(), String> = (|| {
        {
            let slot = state.device_task.lock().map_err(|_| "设备任务状态已损坏")?;
            if let Some(task) = slot.as_ref() {
                if task.panicked {
                    return Err("device worker panicked".into());
                }
                let session = task.session.as_ref().ok_or("no stream session")?;
                let end = session
                    .end
                    .lock()
                    .map_err(|_| "stream end state poisoned")?;
                let end = end
                    .as_ref()
                    .ok_or("missing stream end receipt during shutdown")?;
                if task.running.load(Ordering::Acquire)
                    || !task.joins.is_empty()
                    || generation != Some(end.generation)
                    || last_seq != Some(end.last_seq)
                    || session.produced.load(Ordering::Acquire) != end.last_seq
                    || session.consumed.load(Ordering::Acquire) != end.last_seq
                {
                    return Err("final stream seq has not been consumed and acknowledged".into());
                }
            }
            // Publish the teardown intent while still holding the device lock so a
            // concurrent connect either sees the old session or is rejected outright.
            state.shutting_down.store(true, Ordering::Release);
        }
        if let Ok(mut task) = state.temp_task.lock() {
            stop_task(&mut task);
        }
        state.video_exports.begin_shutdown();
        Ok(())
    })();
    result.map_err(|detail| crate::app_error::AppError::new("backendFailure", detail))
}
