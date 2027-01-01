//! IPC server: listener, connection handling and request dispatch.

use std::io::{BufReader, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(unix)]
type IpcListener = UnixListener;
#[cfg(unix)]
type IpcStream = UnixStream;

#[cfg(windows)]
use flystation_ipc::pipe::{PipeListener, PipeStream};
#[cfg(windows)]
type IpcListener = PipeListener;
#[cfg(windows)]
type IpcStream = PipeStream;

use flystation_ipc::{read_line_capped, DaemonStatus, MotionSettings, Request, Response};

use super::profiles::{
    delete_profile_toml, list_profiles, load_rumble_library, load_rumble_library_at_result,
    read_profile_toml, resolve_profile_rumble, rumble_library_path, save_profile_toml,
    save_rumble_library, wall_ms,
};
use super::state::{
    device_op_gate_error, device_op_sleep_gate_error, device_op_write_gate_error, events_since,
    expire_pending_device_op, queue_device_op, v1_model_from_state, ConnectionGuard,
    DeviceConfigOp, PendingProfile, RumbleRequest, SharedState,
};
use super::{
    now_wall_ms, MAX_CONNECTIONS, MAX_REQUEST_BYTES, OUTPUT_MUTE_TTL_MS, REQUEST_READ_DEADLINE,
};

pub struct IpcServer {
    pub(crate) listener: IpcListener,
    pub(crate) state: Arc<Mutex<SharedState>>,
    /// Daemon-wide shutdown flag (Ctrl+C handler and Request::Shutdown).
    pub(crate) shutdown: Arc<AtomicBool>,
    started: Instant,
    pub(crate) active_connections: AtomicUsize,
}

impl IpcServer {
    pub fn bind(state: Arc<Mutex<SharedState>>, shutdown: Arc<AtomicBool>) -> anyhow::Result<Self> {
        #[cfg(unix)]
        let listener = {
            let path = flystation_ipc::socket_path();
            if let Some(parent) = path.parent() {
                // Runtime directory — owner only (0700), audit 2026-12-10:
                // with the fallback to temp this is the only barrier before peercred.
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)?;
            }
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path)?;
            // Explicit socket mode 0600 instead of relying on umask (audit P1).
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            tracing::info!(socket = %path.display(), "IPC-сервер запущен");
            listener
        };
        #[cfg(windows)]
        let listener = {
            // The pipe DACL grants access to the current user's SID only
            // (the analogue of the 0700 dir + 0600 socket); the handler also
            // verifies the client process token (the analogue of peercred).
            let listener = PipeListener::bind()?;
            tracing::info!(
                pipe = %flystation_ipc::pipe::pipe_name(),
                "IPC-сервер запущен (named pipe)"
            );
            listener
        };
        Ok(Self {
            listener,
            state,
            shutdown,
            started: Instant::now(),
            active_connections: AtomicUsize::new(0),
        })
    }

    /// Test-only constructor around an existing listener: bind() removes and
    /// recreates the real endpoint, which is unsafe while a live daemon owns
    /// it. Dispatch tests use a temporary socket/pipe instead.
    #[cfg(test)]
    pub(crate) fn with_listener(
        state: Arc<Mutex<SharedState>>,
        shutdown: Arc<AtomicBool>,
        listener: IpcListener,
    ) -> Self {
        Self {
            listener,
            state,
            shutdown,
            started: Instant::now(),
            active_connections: AtomicUsize::new(0),
        }
    }

    /// IPC lives in a separate thread: the daemon's main loop is blocked
    /// in the session for its whole duration, so accept must not depend on
    /// being polled from there. Both platforms: blocking accept in the
    /// dedicated thread, with backoff retry on transient failures so a
    /// single error cannot kill IPC for the daemon's lifetime.
    pub fn spawn(self) {
        let server = Arc::new(self);
        let s = server.clone();
        #[cfg(unix)]
        std::thread::spawn(move || {
            let mut backoff = Duration::from_millis(100);
            loop {
                match s.listener.accept() {
                    Ok((stream, _)) => {
                        backoff = Duration::from_millis(100);
                        s.serve_connection(stream);
                    }
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            backoff_ms = backoff.as_millis(),
                            "IPC accept (unix socket), повтор"
                        );
                        std::thread::sleep(backoff);
                        backoff = (backoff * 2).min(Duration::from_secs(1));
                    }
                }
            }
        });
        #[cfg(windows)]
        std::thread::spawn(move || {
            // A transient accept failure (e.g. CreateNamedPipeW resource
            // exhaustion) must not kill IPC for the daemon's lifetime:
            // retry with backoff like the Unix poll loop (audit 2026-12-18,
            // P2-4). The listener recreates its instance on the next accept.
            let mut backoff = Duration::from_millis(100);
            loop {
                match s.listener.accept() {
                    Ok((stream, ())) => {
                        backoff = Duration::from_millis(100);
                        s.serve_connection(stream);
                    }
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            backoff_ms = backoff.as_millis(),
                            "IPC accept (named pipe), повтор"
                        );
                        std::thread::sleep(backoff);
                        backoff = (backoff * 2).min(Duration::from_secs(1));
                    }
                }
            }
        });
    }

    /// Each connection gets its own thread: a slow client (read timeout
    /// up to 2 s) does not block other clients' requests (audit P3).
    fn serve_connection(self: &Arc<Self>, stream: IpcStream) {
        if self.active_connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            self.active_connections.fetch_sub(1, Ordering::SeqCst);
            tracing::warn!("IPC: лимит соединений достигнут, соединение отклонено");
            return;
        }
        let server = self.clone();
        std::thread::spawn(move || {
            // RAII: the counter is restored even if handle panics.
            let _guard = ConnectionGuard {
                server: server.clone(),
            };
            server.handle(stream);
        });
    }

    fn handle(&self, mut stream: IpcStream) {
        // P1: check the peer credentials — a foreign user is not our client.
        // Linux: SO_PEERCRED via libc (UnixStream::peer_cred is not stable);
        // the socket already lives in XDG_RUNTIME_DIR (0700), this is the
        // second barrier. Windows: the pipe DACL is user-only (first barrier)
        // and the client process token SID must match ours (second barrier).
        // Both are fail-closed (audit 2026-12-10).
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let mut cred = libc::ucred {
                pid: 0,
                uid: 0,
                gid: 0,
            };
            let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            // SAFETY: `stream` is a live socket; `cred`/`len` are valid
            // writable buffers for the `ucred` returned by the kernel.
            let rc = unsafe {
                libc::getsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    &mut cred as *mut libc::ucred as *mut libc::c_void,
                    &mut len,
                )
            };
            // Audit 2026-12-10: fail-closed. Previously a getsockopt error
            // let the connection through, and a metadata error replaced the
            // expected uid with the client's uid — the check always passed on failure.
            if rc != 0 {
                tracing::warn!(
                    error = %std::io::Error::last_os_error(),
                    "IPC: SO_PEERCRED недоступен, соединение отклонено"
                );
                return;
            }
            // SAFETY: `getuid` takes no arguments and has no preconditions.
            let own_uid = unsafe { libc::getuid() };
            if cred.uid != own_uid {
                tracing::warn!(
                    uid = cred.uid,
                    "IPC: отклонено соединение от чужого пользователя"
                );
                return;
            }
        }
        #[cfg(windows)]
        if !flystation_ipc::pipe::client_is_same_user(&stream) {
            tracing::warn!("IPC: отклонено соединение от чужого пользователя (token SID)");
            return;
        }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        // The reader borrows the stream; it is dropped before any response
        // write (Unix previously used try_clone — same socket, same semantics).
        let read_result = {
            let mut reader = BufReader::new(&mut stream);
            read_line_capped(
                &mut reader,
                MAX_REQUEST_BYTES,
                Instant::now() + REQUEST_READ_DEADLINE,
            )
        };
        let line = match read_result {
            Ok(Some(line)) => line,
            Ok(None) => return,
            Err(e) => {
                let response = Response::error(format!("ошибка чтения IPC: {e}"));
                if let Ok(payload) = flystation_ipc::encode_response(&response) {
                    let _ = stream.write_all(payload.as_bytes());
                }
                #[cfg(windows)]
                stream.drain_until_eof();
                return;
            }
        };
        let response = match flystation_ipc::decode_request(&line) {
            Ok(req) => {
                // A handler panic must not silently leave a poisoned lock
                // and a dangling counter: catch it, log it, respond with an error.
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.dispatch(req)))
                {
                    Ok(resp) => resp,
                    Err(_) => {
                        tracing::error!("паника в IPC dispatch перехвачена");
                        Response::error("внутренняя ошибка IPC")
                    }
                }
            }
            Err(e) => Response::error(format!("неверный IPC-запрос: {e}")),
        };
        if let Ok(payload) = flystation_ipc::encode_response(&response) {
            let _ = stream.write_all(payload.as_bytes());
        }
        #[cfg(windows)]
        stream.drain_until_eof();
    }

    /// Lock SharedState with an explicit error on poison instead of silent defaults
    /// (audit 2026-12-10): a panic under the lock used to turn every `.ok()`
    /// into a silent no-op/default for the rest of the daemon's life.
    pub(crate) fn lock_state(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, SharedState>, &'static str> {
        match self.state.lock() {
            Ok(guard) => Ok(guard),
            Err(e) => {
                tracing::error!(error = %e, "SharedState lock poisoned: IPC отвечает ошибкой");
                Err("IPC-состояние недоступно")
            }
        }
    }

    pub(crate) fn dispatch(&self, req: Request) -> Response {
        match req {
            Request::Ping => Response::ok(),
            Request::Snapshot => {
                let (device_info, live_state, profile_name, profile_stem) = match self.lock_state()
                {
                    Ok(s) => (
                        s.device_info.clone(),
                        s.live_state.clone(),
                        s.active_profile_name.clone(),
                        s.active_profile_stem.clone(),
                    ),
                    Err(msg) => return Response::error(msg),
                };
                Response::snapshot(
                    self.status(),
                    device_info,
                    live_state,
                    profile_name,
                    profile_stem,
                )
            }
            Request::Shutdown => {
                // Graceful stop (audit 2026-12-18, P2-7): the session loop
                // notices the flag and exits, Drop releases HidHide/pads.
                // The same-user gate in handle() already applied.
                self.shutdown.store(true, Ordering::SeqCst);
                tracing::info!("IPC: Shutdown — демон останавливается");
                Response::ok()
            }
            Request::Status => Response::status(self.status()),
            Request::ListDevices => {
                let (active_id, selected, virtual_slot) = match self.lock_state() {
                    Ok(s) => (
                        s.device_path.clone(),
                        s.selected_device.clone(),
                        s.virtual_xinput_slot,
                    ),
                    Err(msg) => return Response::error(msg),
                };
                let pads = crate::devices::list_connected_pads(virtual_slot);
                let summaries = crate::devices::device_summaries(&pads, active_id.as_deref());
                Response::devices(summaries, selected)
            }
            Request::SelectDevice { id } => match self.lock_state() {
                Ok(mut s) => {
                    // Unchanged selection: nothing to do.
                    if s.selected_device == id {
                        return Response::ok();
                    }
                    // Pinning the already-active pad must not restart its session.
                    let pins_active = id.is_some() && id == s.device_path;
                    s.selected_device = id;
                    if !pins_active {
                        s.device_selection_seq = s.device_selection_seq.wrapping_add(1);
                        tracing::info!(
                            selected = ?s.selected_device,
                            "IPC: SelectDevice — смена активного геймпада"
                        );
                    }
                    Response::ok()
                }
                Err(_) => Response::error("IPC-состояние недоступно"),
            },
            Request::DeviceInfo => {
                let info = match self.lock_state() {
                    Ok(s) => s.device_info.clone(),
                    Err(msg) => return Response::error(msg),
                };
                match info {
                    Some(info) => Response::device_info(info),
                    None => Response::device_error(
                        "device info недоступна: устройство не подключено или ещё не ответило",
                    ),
                }
            }
            Request::Rumble {
                left,
                right,
                left_trigger,
                right_trigger,
                duration_ms,
            } => {
                let until = Instant::now() + Duration::from_millis(duration_ms.clamp(1, 10_000));
                match self.lock_state() {
                    Ok(mut s) => {
                        s.pending_rumble = Some(RumbleRequest {
                            left,
                            right,
                            left_trigger,
                            right_trigger,
                            until,
                        });
                        Response::ok()
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::ListProfiles => match list_profiles() {
                Ok(summaries) => Response::profile_summaries(summaries),
                Err(e) => Response::error(format!("не удалось перечислить профили: {e}")),
            },
            Request::CurrentProfile => {
                let (name, stem) = match self.lock_state() {
                    Ok(s) => (s.active_profile_name.clone(), s.active_profile_stem.clone()),
                    Err(msg) => return Response::error(msg),
                };
                match name {
                    Some(name) => Response::profile_name_with_stem(name, stem),
                    None => Response::not_found_error(
                        "профиль не применён: активен passthrough по умолчанию",
                    ),
                }
            }
            Request::ApplyProfile { toml, stem } => {
                // parse without validation → resolve library references →
                // validate (otherwise a reference to a library pattern is rejected
                // as "pattern not found" before resolution).
                let mut profile = match input_engine::profile::Profile::parse_toml(&toml) {
                    Ok(p) => p,
                    Err(e) => return Response::validation_error(format!("неверный профиль: {e}")),
                };
                resolve_profile_rumble(&mut profile);
                if let Err(e) = profile.validate() {
                    return Response::validation_error(format!("профиль не прошёл валидацию: {e}"));
                }
                if let Ok(s) = self.lock_state() {
                    let kind = s.device_kind.clone();
                    if !input_engine::profile::profile_matches_connected(&profile.device, &kind) {
                        return Response::error(format!(
                            "профиль '{}' создан для {} и не подходит для подключённого геймпада ({})",
                            profile.name,
                            input_engine::profile::device_label(&profile.device),
                            input_engine::profile::device_label(&kind)
                        ));
                    }
                }
                match self.lock_state() {
                    Ok(mut s) => {
                        // Embedded patterns go into the applied TOML: the engine
                        // receives resolved library references.
                        let resolved_toml = match profile.to_toml() {
                            Ok(t) => t,
                            Err(e) => {
                                return Response::error(format!(
                                    "не удалось сериализовать профиль: {e}"
                                ))
                            }
                        };
                        s.pending_profile = Some(PendingProfile {
                            name: profile.name.clone(),
                            toml: resolved_toml,
                            stem,
                        });
                        Response::profile_name(profile.name)
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::SaveProfile { toml } => {
                let mut profile = match input_engine::profile::Profile::parse_toml(&toml) {
                    Ok(p) => p,
                    Err(e) => return Response::validation_error(format!("неверный профиль: {e}")),
                };
                resolve_profile_rumble(&mut profile);
                if let Err(e) = profile.validate() {
                    return Response::validation_error(format!("профиль не прошёл валидацию: {e}"));
                }
                // Persist the resolved form (library rumble references
                // inlined), not the raw request TOML: a reloaded profile
                // must not silently lose patterns if the library changes.
                let resolved_toml = match profile.to_toml() {
                    Ok(t) => t,
                    Err(e) => {
                        return Response::error(format!("не удалось сериализовать профиль: {e}"))
                    }
                };
                match save_profile_toml(&profile.name, &resolved_toml) {
                    Ok(stem) => Response::profile_name_with_stem(profile.name, Some(stem)),
                    Err(e) => Response::error(format!("не удалось сохранить профиль: {e}")),
                }
            }
            Request::GetNamedProfile { name } => match read_profile_toml(&name) {
                Ok((profile_name, toml)) => {
                    Response::profile_with_stem(profile_name, toml, Some(name))
                }
                Err(e) => Response::error(e),
            },
            Request::DeleteProfile { name } => {
                let active = match self.lock_state() {
                    Ok(s) => s.active_profile_name.clone(),
                    Err(msg) => return Response::error(msg),
                };
                match delete_profile_toml(&name, active.as_deref()) {
                    Ok(()) => Response::ok(),
                    Err(e) => Response::error(e),
                }
            }
            Request::ListRumblePatterns => {
                let lib = load_rumble_library();
                Response::rumble_patterns(lib.patterns)
            }
            Request::SaveRumblePattern { pattern } => {
                if let Err(e) = pattern.validate() {
                    return Response::validation_error(format!("неверный паттерн вибрации: {e}"));
                }
                let mut lib = match load_rumble_library_at_result(&rumble_library_path()) {
                    Ok(lib) => lib,
                    Err(e) => return Response::error(e),
                };
                lib.upsert(pattern);
                if let Err(e) = lib.validate() {
                    return Response::error(format!("библиотека паттернов: {e}"));
                }
                match save_rumble_library(&lib) {
                    Ok(()) => Response::ok(),
                    Err(e) => Response::error(format!("не удалось сохранить паттерн: {e}")),
                }
            }
            Request::DeleteRumblePattern { name } => {
                let mut lib = match load_rumble_library_at_result(&rumble_library_path()) {
                    Ok(lib) => lib,
                    Err(e) => return Response::error(e),
                };
                if !lib.remove(&name) {
                    return Response::not_found_error(format!("паттерн не найден: {name}"));
                }
                match save_rumble_library(&lib) {
                    Ok(()) => Response::ok(),
                    Err(e) => Response::error(format!("не удалось удалить паттерн: {e}")),
                }
            }
            Request::TestRumblePattern { steps, looped } => {
                let pattern = input_engine::rumble::RumblePattern {
                    name: "preview".into(),
                    steps,
                    looped,
                    description: None,
                };
                if let Err(e) = pattern.validate() {
                    return Response::error(format!("неверный паттерн: {e}"));
                }
                let mut player = input_engine::combos::ComboPlayer::new(pattern.to_combo());
                player.start(wall_ms());
                match self.lock_state() {
                    Ok(mut s) => {
                        s.rumble_preview = Some(player);
                        Response::ok()
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::StopRumblePreview => {
                if let Ok(mut s) = self.lock_state() {
                    s.rumble_preview = None;
                }
                Response::ok()
            }
            Request::GetLedConfig { force } => match self.lock_state() {
                Ok(mut s) => {
                    expire_pending_device_op(&mut s, Instant::now());
                    if force {
                        s.led_summary = None;
                        s.led_op_error = None;
                        s.led_blob = None;
                    }
                    if let Some(summary) = s.led_summary.clone() {
                        Response::led_summary(summary)
                    } else if let Some(e) = s.led_op_error.take() {
                        Response::error(e)
                    } else if let Some(gate) = device_op_gate_error(&s) {
                        Response::error(gate)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            queue_device_op(&mut s, DeviceConfigOp::ReadLed);
                        }
                        Response::error("LED читается из устройства, повторите через секунду")
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "SharedState lock poisoned");
                    Response::error("IPC-состояние недоступно")
                }
            },
            Request::GetDeviceConfig { force } => match self.lock_state() {
                Ok(mut s) => {
                    expire_pending_device_op(&mut s, Instant::now());
                    if force {
                        s.device_summary = None;
                        s.device_cfg_error = None;
                        s.device_blob = None;
                    }
                    if let Some(summary) = s.device_summary.clone() {
                        Response::device_summary(summary)
                    } else if let Some(e) = s.device_cfg_error.take() {
                        Response::error(e)
                    } else if let Some(gate) = device_op_gate_error(&s) {
                        Response::error(gate)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            queue_device_op(&mut s, DeviceConfigOp::ReadDevice);
                        }
                        Response::error("конфиг читается из устройства, повторите через секунду")
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "SharedState lock poisoned");
                    Response::error("IPC-состояние недоступно")
                }
            },
            Request::GetDeviceBlob { led, force } => match self.lock_state() {
                Ok(mut s) => {
                    expire_pending_device_op(&mut s, Instant::now());
                    if force {
                        if led {
                            s.led_blob = None;
                            s.led_summary = None;
                            s.led_op_error = None;
                        } else {
                            s.device_blob = None;
                            s.device_summary = None;
                            s.device_cfg_error = None;
                        }
                    }
                    let cached = if led {
                        s.led_blob.clone()
                    } else {
                        s.device_blob.clone()
                    };
                    let taken_error = if led {
                        s.led_op_error.take()
                    } else {
                        s.device_cfg_error.take()
                    };
                    if let Some(blob) = cached {
                        // Cheap Arc clone under the lock; unwrap avoids a
                        // Vec copy when no other reader holds the blob.
                        let blob = Arc::try_unwrap(blob).unwrap_or_else(|a| (*a).clone());
                        Response::device_blob(blob)
                    } else if let Some(e) = taken_error {
                        Response::error(e)
                    } else if let Some(gate) = device_op_gate_error(&s) {
                        Response::error(gate)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            queue_device_op(
                                &mut s,
                                if led {
                                    DeviceConfigOp::ReadLed
                                } else {
                                    DeviceConfigOp::ReadDevice
                                },
                            );
                        }
                        Response::error("конфиг читается из устройства, повторите через секунду")
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "SharedState lock poisoned");
                    Response::error("IPC-состояние недоступно")
                }
            },
            Request::SetDeviceBlob { led, blob } => {
                // The V1 generation (Vader 2/2 Pro, version 0.1) is parsed
                // by its own parser — the new parse_config rejects it.
                let valid = if led {
                    flydigi_proto::config::parse_led_config(&blob).map(|_| ())
                } else if flydigi_proto::config::is_v1_config(&blob) {
                    flydigi_proto::config::parse_config_v1(&blob).map(|_| ())
                } else {
                    flydigi_proto::config::parse_config(&blob).map(|_| ())
                };
                if let Err(e) = valid {
                    return Response::error(format!(
                        "невалидный {}-блоб: {e}",
                        if led { "LED" } else { "config" }
                    ));
                }
                match self.lock_state() {
                    Ok(mut s) => {
                        expire_pending_device_op(&mut s, Instant::now());
                        if let Some(gate) = device_op_write_gate_error(&s) {
                            Response::error(gate)
                        } else if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            if led {
                                s.led_summary = None;
                                s.led_op_error = None;
                                s.led_blob = None;
                            } else {
                                s.device_summary = None;
                                s.device_cfg_error = None;
                                s.device_blob = None;
                            }
                            queue_device_op(
                                &mut s,
                                if led {
                                    DeviceConfigOp::SetLedBlob { blob }
                                } else {
                                    DeviceConfigOp::SetDeviceConfig { blob }
                                },
                            );
                            Response::ok()
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "SharedState lock poisoned");
                        Response::error("IPC-состояние недоступно")
                    }
                }
            }
            Request::GetSleepTimeout { force } => match self.lock_state() {
                Ok(mut s) => {
                    expire_pending_device_op(&mut s, Instant::now());
                    if force {
                        s.sleep_timeout_minutes = None;
                        s.sleep_error = None;
                    }
                    if let Some(minutes) = s.sleep_timeout_minutes {
                        Response::sleep_timeout(minutes)
                    } else if let Some(e) = s.sleep_error.take() {
                        Response::error(e)
                    } else if let Some(gate) = device_op_sleep_gate_error(&s) {
                        Response::error(gate)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            queue_device_op(&mut s, DeviceConfigOp::ReadSleep);
                        }
                        Response::error(
                            "таймер сна читается из устройства, повторите через секунду",
                        )
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "SharedState lock poisoned");
                    Response::error("IPC-состояние недоступно")
                }
            },
            Request::SetSleepTimeout { minutes } => {
                if !flydigi_proto::sleep::sleep_timeout_valid(minutes) {
                    return Response::error(format!(
                        "недопустимое значение таймера сна: {minutes}; допустимо 0..30 минут (0 = никогда), а также 60 и 180"
                    ));
                }
                match self.lock_state() {
                    Ok(mut s) => {
                        expire_pending_device_op(&mut s, Instant::now());
                        if let Some(gate) = device_op_sleep_gate_error(&s) {
                            Response::error(gate)
                        } else if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            s.sleep_timeout_minutes = None;
                            s.sleep_error = None;
                            queue_device_op(&mut s, DeviceConfigOp::SetSleep { minutes });
                            Response::ok()
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "SharedState lock poisoned");
                        Response::error("IPC-состояние недоступно")
                    }
                }
            }
            Request::SetLedSteady { rgb, brightness } => {
                if let Some(b) = brightness {
                    if b > 100 {
                        return Response::error("яркость вне диапазона 0..=100");
                    }
                }
                match self.lock_state() {
                    Ok(mut s) => {
                        expire_pending_device_op(&mut s, Instant::now());
                        // The general gate applies to ALL branches, including
                        // the V1 packed-gyro one (audit 2026-12-18, P2-2): on
                        // Windows every config/LED operation is disabled until
                        // hardware-verified, on Linux the device must be a
                        // connected Flydigi V1.
                        if let Some(gate) = device_op_gate_error(&s) {
                            Response::error(gate)
                        } else if v1_model_from_state(&s).is_some_and(|m| m.has_packed_gyro()) {
                            // V1 models (V2/V2P): no LED blob — patch Basic LED
                            // in the main config; the writable gate does not apply
                            // to them, but the model must be identified and the
                            // slot free.
                            if s.device_op_busy || s.pending_device_op.is_some() {
                                Response::error("операция с устройством уже выполняется, подождите")
                            } else {
                                s.led_summary = None;
                                s.led_op_error = None;
                                s.led_blob = None;
                                queue_device_op(
                                    &mut s,
                                    DeviceConfigOp::SetLedV1Steady { rgb, brightness },
                                );
                                Response::ok()
                            }
                        } else if let Some(gate) = device_op_write_gate_error(&s) {
                            Response::error(gate)
                        } else if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            s.led_summary = None;
                            s.led_op_error = None;
                            s.led_blob = None;
                            queue_device_op(
                                &mut s,
                                DeviceConfigOp::SetLedSteady { rgb, brightness },
                            );
                            Response::ok()
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "SharedState lock poisoned");
                        Response::error("IPC-состояние недоступно")
                    }
                }
            }
            Request::SetLedStreamlined { speed, brightness } => {
                if speed > 100 {
                    return Response::error("скорость вне диапазона 0..=100");
                }
                if let Some(b) = brightness {
                    if b > 100 {
                        return Response::error("яркость вне диапазона 0..=100");
                    }
                }
                match self.lock_state() {
                    Ok(mut s) => {
                        expire_pending_device_op(&mut s, Instant::now());
                        // General gate first — see SetLedSteady (audit P2-2).
                        if let Some(gate) = device_op_gate_error(&s) {
                            Response::error(gate)
                        } else if v1_model_from_state(&s).is_some_and(|m| m.has_packed_gyro()) {
                            // V1 models: see SetLedSteady above.
                            if s.device_op_busy || s.pending_device_op.is_some() {
                                Response::error("операция с устройством уже выполняется, подождите")
                            } else {
                                s.led_summary = None;
                                s.led_op_error = None;
                                s.led_blob = None;
                                queue_device_op(
                                    &mut s,
                                    DeviceConfigOp::SetLedV1Streamlined { speed, brightness },
                                );
                                Response::ok()
                            }
                        } else if let Some(gate) = device_op_write_gate_error(&s) {
                            Response::error(gate)
                        } else if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            s.led_summary = None;
                            s.led_op_error = None;
                            s.led_blob = None;
                            queue_device_op(
                                &mut s,
                                DeviceConfigOp::SetLedStreamlined { speed, brightness },
                            );
                            Response::ok()
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "SharedState lock poisoned");
                        Response::error("IPC-состояние недоступно")
                    }
                }
            }
            Request::GetProfile => {
                let (pending, kind) = match self.lock_state() {
                    Ok(s) => (s.pending_profile.clone(), s.device_kind.clone()),
                    Err(msg) => return Response::error(msg),
                };
                // Pending is returned only if the engine actually applied it:
                // a foreign, unparseable or invalid profile is rejected by the
                // session in favor of the default for the connected kind
                // (validate added by audit 2026-12-13, P2-6).
                let usable = pending.and_then(|p| {
                    let profile = input_engine::profile::Profile::from_toml(&p.toml).ok()?;
                    if profile.validate().is_ok()
                        && input_engine::profile::profile_matches_connected(&profile.device, &kind)
                    {
                        Some(p)
                    } else {
                        None
                    }
                });
                match usable {
                    Some(p) => Response::profile_with_stem(p.name, p.toml, p.stem),
                    None => {
                        // Nothing applicable — the passthrough default for the
                        // connected kind is active; the UI can edit and
                        // apply it (audit P3).
                        let p = input_engine::profile::Profile::default_for_connected_kind(&kind);
                        match p.to_toml() {
                            Ok(toml) => Response::profile(p.name, toml),
                            Err(e) => Response::error(format!(
                                "не удалось сериализовать default-профиль: {e}"
                            )),
                        }
                    }
                }
            }
            Request::GetLiveState => {
                let live = match self.lock_state() {
                    Ok(s) => s.live_state.clone(),
                    Err(msg) => return Response::error(msg),
                };
                match live {
                    Some(live) => Response::live_state(live),
                    None => Response::error(
                        "живое состояние недоступно: устройство не подключено или сессия не активна",
                    ),
                }
            }
            Request::GetInputEvents { since_seq } => match self.lock_state() {
                Ok(s) => Response::input_events(events_since(&s, since_seq)),
                Err(_) => Response::error("IPC-состояние недоступно"),
            },
            Request::SetPollingRate { hz } => {
                if !flystation_ipc::polling_rate_valid(hz) {
                    return Response::error(
                        "частота опроса должна быть одной из 0 (авто), 125, 250, 500, 1000 Гц",
                    );
                }
                match self.lock_state() {
                    Ok(mut s) => {
                        s.polling_rate_hz = hz;
                        Response::ok()
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::SetOutputMute { muted } => match self.lock_state() {
                Ok(mut s) => {
                    s.output_mute_until_ms = if muted {
                        Some(now_wall_ms() + OUTPUT_MUTE_TTL_MS)
                    } else {
                        None
                    };
                    Response::ok()
                }
                Err(_) => Response::error("IPC-состояние недоступно"),
            },
            Request::GetMotionSettings => match self.current_profile() {
                Ok(profile) => Response::motion_settings(MotionSettings::from(&profile)),
                Err(e) => Response::error(e),
            },
            Request::SetMotionSettings { settings } => {
                if let Err(e) = settings.validate() {
                    return Response::error(format!("настройки не прошли валидацию: {e}"));
                }
                // One lock transaction for the whole read-modify-write: reading
                // pending, checking the kind, editing, writing the file and setting
                // pending — no window for a concurrent ApplyProfile/
                // SetMotionSettings (audit 2026-12-13, P2-6). File I/O
                // under the lock is brief (atomic write); the session meanwhile
                // waits on lock_state in its frame. The lock order state →
                // PROFILE_SAVE_LOCK is one-way — deadlock is excluded.
                let mut s = match self.lock_state() {
                    Ok(s) => s,
                    Err(msg) => return Response::error(msg),
                };
                let pending = match s.pending_profile.clone() {
                    Some(p) => p,
                    None => {
                        return Response::error(
                            "профиль не применён: сначала примените профиль (apply)",
                        )
                    }
                };
                let mut profile = match input_engine::profile::Profile::from_toml(&pending.toml) {
                    Ok(p) => p,
                    Err(e) => return Response::error(format!("активный профиль не парсится: {e}")),
                };
                if let Err(e) = profile.validate() {
                    return Response::error(e);
                }
                if !input_engine::profile::profile_matches_connected(
                    &profile.device,
                    &s.device_kind,
                ) {
                    return Response::error(format!(
                        "профиль '{}' создан для {} и не подходит для подключённого геймпада ({})",
                        profile.name,
                        input_engine::profile::device_label(&profile.device),
                        input_engine::profile::device_label(&s.device_kind)
                    ));
                }
                profile.gyro = settings.gyro.clone();
                profile.stick_to_mouse = settings.stick_to_mouse;
                profile.mouse_to_stick = settings.mouse_to_stick;
                if let Err(e) = profile.validate() {
                    return Response::validation_error(format!("профиль не прошёл валидацию: {e}"));
                }
                let toml = match profile.to_toml() {
                    Ok(t) => t,
                    Err(e) => {
                        return Response::error(format!("не удалось сериализовать профиль: {e}"))
                    }
                };
                if let Err(e) = save_profile_toml(&profile.name, &toml) {
                    return Response::error(format!("не удалось сохранить профиль: {e}"));
                }
                s.pending_profile = Some(PendingProfile {
                    name: profile.name.clone(),
                    toml,
                    stem: pending.stem.clone(),
                });
                s.active_profile_name = Some(profile.name.clone());
                s.active_profile_stem = pending.stem.clone();
                Response::motion_settings(settings)
            }
        }
    }

    /// The daemon's active profile: the last applied one (pending keeps its
    /// TOML even after a hot swap in the session).
    pub(crate) fn current_profile(&self) -> Result<input_engine::profile::Profile, String> {
        let pending = match self.lock_state() {
            Ok(s) => s.pending_profile.clone(),
            Err(e) => {
                tracing::error!(error = %e, "SharedState lock poisoned");
                return Err("IPC-состояние недоступно".to_string());
            }
        };
        let pending = pending
            .ok_or_else(|| "профиль не применён: сначала примените профиль (apply)".to_string())?;
        let profile = input_engine::profile::Profile::from_toml(&pending.toml)
            .map_err(|e| format!("активный профиль не парсится: {e}"))?;
        profile.validate()?;
        Ok(profile)
    }

    pub fn status(&self) -> DaemonStatus {
        let s = match self.lock_state() {
            Ok(guard) => Some(guard),
            Err(e) => {
                tracing::error!(error = %e, "SharedState lock poisoned");
                None
            }
        };
        DaemonStatus {
            protocol_version: flystation_ipc::PROTOCOL_VERSION,
            daemon_version: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            uptime_ms: self.started.elapsed().as_millis() as u64,
            device_connected: s.as_ref().map(|v| v.device_connected).unwrap_or(false),
            device_path: s.as_ref().and_then(|v| v.device_path.clone()),
            device_kind: s
                .as_ref()
                .map(|v| v.device_kind.clone())
                .unwrap_or_default(),
            frames_hz: s.as_ref().map(|v| v.frames_hz).unwrap_or(0),
            polling_rate_hz: s.as_ref().map(|v| v.polling_rate_hz).unwrap_or(0),
            output_device: s
                .as_ref()
                .map(|v| v.applied_output_device.clone())
                .unwrap_or_default(),
            virtual_pad_present: s.as_ref().map(|v| v.virtual_pad_present).unwrap_or(false),
            output_error: s.as_ref().and_then(|v| v.output_error.clone()),
            latency_p50_us: s.as_ref().map(|v| v.latency_p50_us).unwrap_or(0),
            latency_p95_us: s.as_ref().map(|v| v.latency_p95_us).unwrap_or(0),
            latency_max_us: s.as_ref().map(|v| v.latency_max_us).unwrap_or(0),
        }
    }
}
