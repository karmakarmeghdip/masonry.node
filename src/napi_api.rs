use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi::{Error, JsFunction, Result};
use napi_derive::napi;

use crate::ipc::event_serializer::serialize_event;
use crate::ipc::style_parser::parse_style_json;
use crate::ipc::{IpcChannels, JsCommand, JsCommandSender, LogLevel, UiEventReceiver, WidgetKind};
use crate::ui_thread::{prepare_ui, run_ui_blocking};

const RUNTIME_EXIT_EVENT: &str = r#"{"type":"runtimeExit"}"#;

struct RuntimeState {
    command_sender: JsCommandSender,
    ui_thread: Option<thread::JoinHandle<()>>,
    event_forwarder_thread: Option<thread::JoinHandle<()>>,
}

static RUNTIME_STATE: OnceLock<Mutex<Option<RuntimeState>>> = OnceLock::new();
static EVENT_LISTENER: OnceLock<Mutex<Option<ThreadsafeFunction<String>>>> = OnceLock::new();

fn state_cell() -> &'static Mutex<Option<RuntimeState>> {
    RUNTIME_STATE.get_or_init(|| Mutex::new(None))
}

fn event_listener_cell() -> &'static Mutex<Option<ThreadsafeFunction<String>>> {
    EVENT_LISTENER.get_or_init(|| Mutex::new(None))
}

fn emit_serialized_event(serialized_event: String) {
    let listener = event_listener_cell().lock();
    let Ok(listener_guard) = listener else {
        return;
    };

    if let Some(listener) = listener_guard.as_ref() {
        let _ = listener.call(Ok(serialized_event), ThreadsafeFunctionCallMode::NonBlocking);
    }
}

fn clear_event_listener_internal() {
    let listener = event_listener_cell().lock();
    let Ok(mut listener_guard) = listener else {
        return;
    };

    if let Some(tsfn) = listener_guard.take() {
        let _ = tsfn.abort();
    }
}

fn join_runtime_threads(state: &mut RuntimeState) {
    if let Some(handle) = state.ui_thread.take() {
        let _ = handle.join();
    }

    if let Some(handle) = state.event_forwarder_thread.take() {
        let _ = handle.join();
    }

    clear_event_listener_internal();
}

fn spawn_event_forwarder(event_receiver: UiEventReceiver) -> Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("appjs-event-forwarder".to_string())
        .spawn(move || {
            while let Ok(event) = event_receiver.recv() {
                emit_serialized_event(serialize_event(&event));
            }

            emit_serialized_event(RUNTIME_EXIT_EVENT.to_string());
            clear_event_listener_internal();
        })
        .map_err(|e| Error::from_reason(format!("Failed to spawn event forwarder thread: {e}")))
}

fn cleanup_finished_runtime() -> Result<()> {
    let mut guard = state_cell()
        .lock()
        .map_err(|_| Error::from_reason("Failed to lock runtime state".to_string()))?;

    let should_cleanup = guard
        .as_ref()
        .and_then(|state| state.ui_thread.as_ref())
        .is_some_and(std::thread::JoinHandle::is_finished);

    if should_cleanup {
        let mut state = guard
            .take()
            .ok_or_else(|| Error::from_reason("Runtime state disappeared".to_string()))?;

        join_runtime_threads(&mut state);
    }

    Ok(())
}

fn parse_widget_kind(kind: &str) -> WidgetKind {
    match kind {
        "Label" | "label" => WidgetKind::Label,
        "Button" | "button" => WidgetKind::Button,
        "TextInput" | "textInput" | "text_input" => WidgetKind::TextInput,
        "TextArea" | "textArea" | "text_area" => WidgetKind::TextArea,
        "Checkbox" | "checkbox" => WidgetKind::Checkbox,
        "Container" | "container" => WidgetKind::Container,
        "Flex" | "flex" => WidgetKind::Flex,
        "SizedBox" | "sizedBox" | "sized_box" | "box" => WidgetKind::SizedBox,
        "ProgressBar" | "progressBar" | "progress_bar" | "progress" => WidgetKind::ProgressBar,
        "Spinner" | "spinner" | "loading" => WidgetKind::Spinner,
        "Slider" | "slider" | "range" => WidgetKind::Slider,
        "Prose" | "prose" => WidgetKind::Prose,
        "Grid" | "grid" => WidgetKind::Grid,
        "ZStack" | "zstack" | "z_stack" | "stack" => WidgetKind::ZStack,
        "Portal" | "portal" | "scroll" => WidgetKind::Portal,
        other => WidgetKind::Custom(other.to_string()),
    }
}

fn parse_log_level(level: &str) -> LogLevel {
    match level {
        "debug" => LogLevel::Debug,
        "info" => LogLevel::Info,
        "warn" => LogLevel::Warn,
        "error" => LogLevel::Error,
        _ => LogLevel::Info,
    }
}

fn send_command(cmd: JsCommand) -> Result<()> {
    cleanup_finished_runtime()?;

    let guard = state_cell()
        .lock()
        .map_err(|_| Error::from_reason("Failed to lock runtime state".to_string()))?;

    let state = guard
        .as_ref()
        .ok_or_else(|| Error::from_reason("Runtime is not started".to_string()))?;

    state
        .command_sender
        .send(cmd)
        .map_err(|e| Error::from_reason(format!("Failed to send command: {e}")))
}

#[napi]
pub fn create_window() -> Result<()> {
    start_runtime()
}

#[napi]
pub fn start_runtime() -> Result<()> {
    if std::env::var_os("RUST_LOG").is_none() {
        unsafe {
            std::env::set_var("RUST_LOG", "warn");
        }
    }

    let mut guard = state_cell()
        .lock()
        .map_err(|_| Error::from_reason("Failed to lock runtime state".to_string()))?;

    if guard.is_some() {
        return Err(Error::from_reason("Runtime is already started".to_string()));
    }

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<
        std::result::Result<(JsCommandSender, UiEventReceiver), String>,
    >();

    let ui_thread = thread::Builder::new()
        .name("appjs-ui".to_string())
        .spawn(move || {
            let (ui_setup, event_loop) = prepare_ui();
            let channels = IpcChannels::new(ui_setup.proxy, ui_setup.window_id);
            let event_receiver = channels.js_thread.event_receiver;
            let command_sender = channels.js_thread.command_sender;

            let _ = ready_tx.send(Ok((command_sender.clone(), event_receiver)));

            run_ui_blocking(event_loop, ui_setup.window_id, channels.ui_thread.event_sender);
        })
        .map_err(|e| Error::from_reason(format!("Failed to spawn UI thread: {e}")))?;

    let startup_result = ready_rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|e| Error::from_reason(format!("UI thread did not initialize: {e}")))?;

    let (command_sender, event_receiver) = startup_result.map_err(Error::from_reason)?;

    let event_forwarder_thread = spawn_event_forwarder(event_receiver)?;

    *guard = Some(RuntimeState {
        command_sender,
        ui_thread: Some(ui_thread),
        event_forwarder_thread: Some(event_forwarder_thread),
    });

    Ok(())
}

#[napi]
pub fn stop_runtime() -> Result<()> {
    let mut guard = state_cell()
        .lock()
        .map_err(|_| Error::from_reason("Failed to lock runtime state".to_string()))?;

    let mut state = guard
        .take()
        .ok_or_else(|| Error::from_reason("Runtime is not started".to_string()))?;

    let _ = state.command_sender.send(JsCommand::ExitApp);

    join_runtime_threads(&mut state);

    Ok(())
}

#[napi]
pub fn is_running() -> Result<bool> {
    cleanup_finished_runtime()?;

    let guard = state_cell()
        .lock()
        .map_err(|_| Error::from_reason("Failed to lock runtime state".to_string()))?;
    Ok(guard.is_some())
}

#[napi]
pub fn set_title(title: String) -> Result<()> {
    send_command(JsCommand::SetTitle(title))
}

#[napi]
pub fn create_widget(
    id: String,
    kind: String,
    parent_id: Option<String>,
    text: Option<String>,
    style_json: Option<String>,
) -> Result<()> {
    let style = style_json.as_deref().and_then(parse_style_json);
    send_command(JsCommand::CreateWidget {
        id,
        kind: parse_widget_kind(&kind),
        parent_id,
        text,
        style,
    })
}

#[napi]
pub fn remove_widget(id: String) -> Result<()> {
    send_command(JsCommand::RemoveWidget { id })
}

#[napi]
pub fn set_widget_text(id: String, text: String) -> Result<()> {
    send_command(JsCommand::SetWidgetText { id, text })
}

#[napi]
pub fn set_widget_visible(id: String, visible: bool) -> Result<()> {
    send_command(JsCommand::SetWidgetVisible { id, visible })
}

#[napi]
pub fn set_widget_style(id: String, style_json: String) -> Result<()> {
    let style = parse_style_json(&style_json).unwrap_or_default();
    send_command(JsCommand::SetWidgetStyle { id, style })
}

#[napi]
pub fn set_style_property(id: String, property: String, value: String) -> Result<()> {
    send_command(JsCommand::SetStyleProperty {
        id,
        property,
        value,
    })
}

#[napi]
pub fn set_widget_value(id: String, value: f64) -> Result<()> {
    send_command(JsCommand::SetWidgetValue { id, value })
}

#[napi]
pub fn set_widget_checked(id: String, checked: bool) -> Result<()> {
    send_command(JsCommand::SetWidgetChecked { id, checked })
}

#[napi]
pub fn resize_window(width: u32, height: u32) -> Result<()> {
    send_command(JsCommand::ResizeWindow { width, height })
}

#[napi]
pub fn close_window() -> Result<()> {
    send_command(JsCommand::CloseWindow)
}

#[napi]
pub fn exit_app() -> Result<()> {
    send_command(JsCommand::ExitApp)
}

#[napi]
pub fn log(level: String, message: String) -> Result<()> {
    send_command(JsCommand::Log {
        level: parse_log_level(&level),
        message,
    })
}

#[napi]
pub fn set_event_listener(callback: JsFunction) -> Result<()> {
    let tsfn: ThreadsafeFunction<String> = callback
        .create_threadsafe_function(1024, |ctx| Ok(vec![ctx.value]))
        .map_err(|e| Error::from_reason(format!("Failed to create event listener TSFN: {e}")))?;

    let mut listener_guard = event_listener_cell()
        .lock()
        .map_err(|_| Error::from_reason("Failed to lock event listener state".to_string()))?;

    if let Some(existing) = listener_guard.take() {
        let _ = existing.abort();
    }

    *listener_guard = Some(tsfn);
    Ok(())
}

#[napi]
pub fn clear_event_listener() -> Result<()> {
    clear_event_listener_internal();
    Ok(())
}
