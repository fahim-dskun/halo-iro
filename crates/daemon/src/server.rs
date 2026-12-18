#[cfg(windows)]
pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let rig = std::sync::Arc::new(std::sync::Mutex::new(
        crate::commands::load_config().and_then(|cfg| {
            if cfg.auto_kill_conflicts && std::env::var_os("HALO_IRO_FORCE_VIRTUAL_RIG").is_none() {
                for issue in halo_conflict_guard::force_close() {
                    eprintln!("{issue}")
                }
            }
            crate::engine::discover(cfg)
        }),
    ));
    let result = run_with(halo_core_types::ipc::PIPE, rig).await;
    crate::engine::stop();
    result
}

/// Run the Named Pipe IPC server plus the 60 FPS render loop on `pipe_name`
/// with `rig`. Split out from [`run`] so integration tests can drive the
/// exact production code path on a throwaway pipe instance without touching
/// the production pipe name or real hardware.
#[cfg(windows)]
pub async fn run_with(
    pipe_name: &str,
    rig: std::sync::Arc<crate::commands::Rig>,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::commands;
    use halo_core_types::ipc::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::windows::named_pipe::ServerOptions,
        time::{timeout, Duration},
    };
    let mut options = ServerOptions::new();
    options
        .reject_remote_clients(true)
        .first_pipe_instance(true);
    let mut pipe = options.create(pipe_name)?;
    options.first_pipe_instance(false);
    if let Ok(mut s) = rig.lock() {
        if let Ok(r) = s.as_mut() {
            r.enable()
        }
    }
    // Windows sleep/resume power recovery: blackout on suspend, clean
    // re-discovery on resume. Message-only window, daemon-local.
    #[cfg(windows)]
    crate::power::start(rig.clone());

    let bg = rig.clone();
    let started = std::time::Instant::now();
    let (stop, done) = std::sync::mpsc::channel::<()>();
    let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if pipe_name == halo_core_types::ipc::PIPE {
        crate::engine::watch(rig.clone(), stopping.clone());
    }
    let render_stop = stopping.clone();
    // Time-of-day scheduler + idle auto-blackout watcher. Both are pure,
    // testable state machines (crate::scheduler / crate::idle) driven by
    // lightweight background threads that share the render loop's stop flag.
    crate::idle::start(rig.clone(), stopping.clone());
    // Monitor Ambient Sync: DXGI Desktop Duplication capture worker feeding
    // `EffectSpec::AmbientScreen`. Runs only while that effect is selected.
    crate::ambient::start(rig.clone(), stopping.clone());
    let openrgb_enabled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
        commands::load_config()
            .map(|c| c.openrgb_sdk_server)
            .unwrap_or(false),
    ));
    if pipe_name == PIPE {
        crate::openrgb_sdk::spawn(rig.clone(), openrgb_enabled.clone(), stopping.clone());
    }
    let room = crate::room::Worker::start(
        rig.clone(),
        pipe_name == PIPE && std::env::var_os("HALO_IRO_FORCE_VIRTUAL_RIG").is_none(),
    )?;
    let sched_rig = rig.clone();
    let sched_stop = stopping.clone();
    std::thread::spawn(move || {
        let mut last_fired: Option<(u8, u8)> = None;
        while !sched_stop.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(500));
            if sched_stop.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let sched_cfg = sched_rig.try_lock().ok().and_then(|guard| {
                guard
                    .as_ref()
                    .ok()
                    .map(|r| (r.config.schedule_enabled, r.config.schedule.clone()))
            });
            let Some((schedule_enabled, schedule)) = sched_cfg else {
                continue;
            };
            if !schedule_enabled || schedule.is_empty() {
                continue;
            }
            let Some((hour, minute)) = crate::scheduler::local_time_hm() else {
                continue;
            };
            if let Some(rule) = crate::scheduler::due_rule(hour, minute, &schedule, last_fired) {
                last_fired = Some((hour, minute));
                if let Err(e) = commands::apply_profile(&sched_rig, rule.profile_name) {
                    eprintln!("scheduler: rule failed: {e}");
                }
            }
        }
    });
    let render = std::thread::spawn(move || {
        let period = Duration::from_nanos(1_000_000_000 / 60);
        loop {
            let frame = std::time::Instant::now();
            if render_stop.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            // Snapshot the frame plan under a brief lock only; per-device non-blocking
            // worker dispatch keeps slow buses from stalling fast HID frames.
            let plan = bg.lock().ok().and_then(|mut guard| {
                guard
                    .as_mut()
                    .ok()
                    .map(|r| r.tick(started.elapsed().as_secs_f64()))
            });
            if let Some(plan) = plan {
                let results = halo_devices::lighting::Lighting::dispatch_plan(plan, &render_stop);
                if let Ok(mut guard) = bg.lock() {
                    if let Ok(r) = guard.as_mut() {
                        r.apply_outcomes(results);
                    }
                }
            }
            if !matches!(
                done.recv_timeout(period.saturating_sub(frame.elapsed())),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                break;
            }
        }
    });
    let room = std::sync::Arc::new(room);
    let quit_notify = std::sync::Arc::new(tokio::sync::Notify::new());
    let handoff_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    loop {
        tokio::select! {
            v = pipe.connect() => v?,
            _ = tokio::signal::ctrl_c() => break,
            _ = quit_notify.notified() => break,
        }
        let mut client = pipe;
        // Create the next server instance on the same pipe we serve, so
        // clients can reconnect while the current request is handled.
        pipe = options.create(pipe_name)?;
        let rig_c = rig.clone();
        let room_c = room.clone();
        let openrgb_c = openrgb_enabled.clone();
        let stopping_c = stopping.clone();
        let quit_notify_c = quit_notify.clone();
        let handoff_c = handoff_flag.clone();
        let in_flight_c = in_flight.clone();
        in_flight_c.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        tokio::spawn(async move {
            struct CounterGuard(std::sync::Arc<std::sync::atomic::AtomicUsize>);
            impl Drop for CounterGuard {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                }
            }
            let _counter = CounterGuard(in_flight_c);

            let mut line = Vec::new();
            let read = timeout(
                Duration::from_secs(2),
                BufReader::new((&mut client).take(MAX_FRAME + 1)).read_until(b'\n', &mut line),
            )
            .await;
            if !matches!(read, Ok(Ok(_)))
                || line.len() as u64 > MAX_FRAME
                || line.last() != Some(&b'\n')
            {
                return;
            }
            let req = serde_json::from_slice::<Request>(&line);
            let mut id = 0;
            let mut quit = false;
            let mut req_handoff = false;
            let reply = match req {
                Ok(req) if req.valid() => {
                    id = req.id;
                    req_handoff = req.method == "quit";
                    quit = req_handoff || req.method == "reload_daemon";
                    let response = match req.method.as_str() {
                        "room_connect" | "room_scan" | "room_status" | "room_test"
                        | "room_end_test" => room_c.handle(&req.method, &req.params),
                        "remove_ble_light" => {
                            let method = req.method.clone();
                            let params = req.params.clone();
                            let rig_blk = rig_c.clone();
                            let result = tokio::task::spawn_blocking(move || {
                                commands::dispatch(&rig_blk, &method, &params)
                            })
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()));
                            if result.is_ok() {
                                room_c.removed(req.params["address"].as_str().unwrap_or_default());
                            }
                            result
                        }
                        _ => {
                            let method = req.method.clone();
                            let params = req.params.clone();
                            let rig_blk = rig_c.clone();
                            let res = tokio::task::spawn_blocking(move || {
                                commands::dispatch(&rig_blk, &method, &params)
                            })
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()));
                            if res.is_ok()
                                && matches!(
                                    req.method.as_str(),
                                    "set_openrgb_sdk"
                                        | "save_config"
                                        | "import_settings"
                                        | "reset_all_defaults"
                                )
                            {
                                if let Ok(guard) = rig_c.try_lock() {
                                    if let Ok(r) = guard.as_ref() {
                                        openrgb_c.store(
                                            r.config.openrgb_sdk_server,
                                            std::sync::atomic::Ordering::Relaxed,
                                        );
                                    }
                                } else if let Ok(c) = commands::load_config() {
                                    openrgb_c.store(
                                        c.openrgb_sdk_server,
                                        std::sync::atomic::Ordering::Relaxed,
                                    );
                                }
                            }
                            res
                        }
                    };
                    match response {
                        Ok(v) => Reply::Result(v),
                        Err(message) => Reply::Error {
                            code: -32000,
                            message,
                        },
                    }
                }
                Ok(req) => {
                    id = req.id;
                    Reply::Error {
                        code: -32600,
                        message: "Unsupported protocol version".into(),
                    }
                }
                Err(e) => Reply::Error {
                    code: -32700,
                    message: e.to_string(),
                },
            };
            if let Ok(mut msg) = serde_json::to_vec(&Response {
                jsonrpc: "2.0".into(),
                id,
                reply,
            }) {
                msg.push(b'\n');
                let _ = timeout(Duration::from_secs(2), client.write_all(&msg)).await;
            }
            if quit {
                handoff_c.store(req_handoff, std::sync::atomic::Ordering::Release);
                stopping_c.store(true, std::sync::atomic::Ordering::Relaxed);
                quit_notify_c.notify_one();
            }
        });
    }
    drop(stop);
    let _ = render.join();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while in_flight.load(std::sync::atomic::Ordering::Acquire) > 0
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let handoff = handoff_flag.load(std::sync::atomic::Ordering::Acquire);
    if let Ok(room) = std::sync::Arc::try_unwrap(room) {
        room.shutdown(handoff);
    }
    if handoff {
        // Detach first. No IPC, idle or power handler can race the final transfers.
        let retired = rig
            .lock()
            .ok()
            .and_then(|mut slot| std::mem::replace(&mut *slot, Err("Shutting down".into())).ok());
        if let Some(mut lighting) = retired {
            lighting.finish_quit()
        }
    }
    if pipe_name == halo_core_types::ipc::PIPE {
        crate::engine::STOPPING.store(true, std::sync::atomic::Ordering::Release);
        let _lock = crate::engine::RESCAN.lock();
        crate::engine::stop();
    }
    Ok(())
}
#[cfg(not(windows))]
pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    Err("Windows named pipes are required".into())
}
