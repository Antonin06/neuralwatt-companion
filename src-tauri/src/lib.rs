mod api;
mod error;
mod keychain;
mod quota;
mod update;

use chrono::Utc;
use error::AppError;
use quota::{Pace, Quota, Snapshot};
use serde::Serialize;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::async_runtime::{spawn, spawn_blocking, Mutex as AsyncMutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewWindow, WindowEvent,
};
use update::UpdateView;

const TRAY: &str = "main";
const WINDOW_WIDTH: f64 = 340.0;
const POLL_EVERY: Duration = Duration::from_secs(60);
/// Neuralwatt refreshes its figures every 30 s and allows 1 request per second.
const FRESH_FOR: Duration = Duration::from_secs(30);
const MIN_GAP: Duration = Duration::from_millis(1100);

static FRENCH: LazyLock<bool> =
    LazyLock::new(|| sys_locale::get_locale().is_some_and(|l| l.starts_with("fr")));

#[derive(Clone, Default, Serialize)]
struct ViewState {
    /// False until the keychain has been read.
    ready: bool,
    has_key: bool,
    snapshot: Option<Snapshot>,
    error: Option<AppError>,
    update: UpdateView,
}

impl ViewState {
    /// Forgets the account, not the update on offer.
    fn reset_account(&mut self) {
        *self = Self {
            ready: true,
            update: std::mem::take(&mut self.update),
            ..Self::default()
        };
    }
}

enum Key {
    Unread,
    Unreadable,
    Missing,
    Present(String),
}

/// Behind one lock: a single request at a time, never with a stale key.
struct Session {
    key: Key,
    last_call: Option<Instant>,
}

struct Companion {
    client: reqwest::Client,
    session: AsyncMutex<Session>,
    checks: AsyncMutex<update::Checks>,
    view: Mutex<ViewState>,
    hidden_at: Mutex<Option<Instant>>,
}

// ---------- Data ----------

async fn fetch(companion: &Companion, session: &mut Session, key: &str) -> Result<Quota, AppError> {
    let result = api::fetch_quota(&companion.client, api::BASE_URL, key).await;
    // Counted from the end: a call may include a retry.
    session.last_call = Some(Instant::now());
    result
}

async fn refresh(app: &AppHandle, max_age: Duration) {
    let companion = app.state::<Companion>();
    let mut session = companion.session.lock().await;

    if matches!(session.key, Key::Unread) {
        session.key = match spawn_blocking(keychain::load).await {
            Ok(Ok(Some(key))) => Key::Present(key),
            Ok(Ok(None)) => Key::Missing,
            _ => Key::Unreadable,
        };
    }
    let key = match &session.key {
        Key::Present(key) => key.clone(),
        Key::Missing | Key::Unread => {
            return publish(app, ViewState::reset_account);
        }
        Key::Unreadable => {
            return publish(app, |v| {
                v.ready = true;
                v.error = Some(AppError::KeychainRead);
            });
        }
    };
    if session.last_call.is_some_and(|t| t.elapsed() < max_age) {
        return;
    }
    let result = fetch(&companion, &mut session, &key).await;
    publish(app, |v| {
        v.ready = true;
        v.has_key = true;
        match result {
            Ok(quota) => {
                v.snapshot = Some(Snapshot::new(quota, Utc::now()));
                v.error = None;
            }
            // The last known figures stay on screen below the error.
            Err(e) => v.error = Some(e),
        }
    });
}

fn publish(app: &AppHandle, update: impl FnOnce(&mut ViewState)) {
    let companion = app.state::<Companion>();
    let view = {
        let mut view = companion.view.lock().unwrap();
        update(&mut view);
        view.clone()
    };
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_title(Some(tray_title(&view, *FRENCH)));
    }
    let _ = app.emit("state", view);
}

fn tray_title(view: &ViewState, french: bool) -> String {
    let Some(month) = view.snapshot.as_ref().and_then(|s| s.month.as_ref()) else {
        return String::new();
    };
    let percent = format!("{}{}%", month.used_percent, if french { " " } else { "" });
    match month.pace {
        Pace::Ahead => format!("{percent} ▲"),
        Pace::Exhausted => format!("{percent} !"),
        _ => percent,
    }
}

// ---------- Commands called by the interface ----------

#[tauri::command]
fn language() -> &'static str {
    if *FRENCH {
        "fr"
    } else {
        "en"
    }
}

#[tauri::command]
fn version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
fn get_state(companion: State<'_, Companion>) -> ViewState {
    companion.view.lock().unwrap().clone()
}

#[tauri::command]
async fn refresh_now(app: AppHandle) {
    {
        let companion = app.state::<Companion>();
        let mut session = companion.session.lock().await;
        if matches!(session.key, Key::Unreadable) {
            session.key = Key::Unread;
        }
    }
    refresh(&app, MIN_GAP).await;
}

/// Checks the key with Neuralwatt before storing it.
#[tauri::command]
async fn save_key(app: AppHandle, key: String) -> Result<(), AppError> {
    let key = key.trim().to_owned();
    if key.is_empty() {
        return Err(AppError::EmptyKey);
    }
    let companion = app.state::<Companion>();
    let mut session = companion.session.lock().await;
    if let Some(wait) = session
        .last_call
        .and_then(|t| MIN_GAP.checked_sub(t.elapsed()))
    {
        tokio::time::sleep(wait).await;
    }
    let quota = fetch(&companion, &mut session, &key).await?;

    let to_save = key.clone();
    let saved = spawn_blocking(move || keychain::save(&to_save)).await;
    if !matches!(saved, Ok(Ok(()))) {
        return Err(AppError::KeychainWrite);
    }
    session.key = Key::Present(key);
    publish(&app, |v| {
        v.reset_account();
        v.has_key = true;
        v.snapshot = Some(Snapshot::new(quota, Utc::now()));
    });
    Ok(())
}

#[tauri::command]
async fn delete_key(app: AppHandle) -> Result<(), AppError> {
    let companion = app.state::<Companion>();
    let mut session = companion.session.lock().await;
    if !matches!(spawn_blocking(keychain::delete).await, Ok(Ok(()))) {
        return Err(AppError::KeychainWrite);
    }
    session.key = Key::Missing;
    publish(&app, ViewState::reset_account);
    Ok(())
}

#[tauri::command]
fn open_portal() -> Result<(), String> {
    tauri_plugin_opener::open_url("https://portal.neuralwatt.com", None::<&str>)
        .map_err(|e| e.to_string())
}

/// Sizes the window to its content.
#[tauri::command]
fn fit(window: WebviewWindow, height: f64) {
    let _ = window.set_size(LogicalSize::new(WINDOW_WIDTH, height.clamp(120.0, 900.0)));
    place_under_tray(&window);
}

#[tauri::command]
fn hide(window: WebviewWindow) {
    let _ = window.hide();
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

// ---------- Window ----------

fn place_under_tray(window: &WebviewWindow) {
    let app = window.app_handle();
    let Some(Ok(Some(rect))) = app.tray_by_id(TRAY).map(|t| t.rect()) else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let icon = rect.position.to_physical::<f64>(scale);
    let icon_size = rect.size.to_physical::<f64>(scale);
    let center = icon.x + icon_size.width / 2.0;

    let monitor = app.monitor_from_point(center, icon.y).ok().flatten();
    let scale = monitor.as_ref().map_or(scale, |m| m.scale_factor());
    let width = WINDOW_WIDTH * scale;
    let mut x = center - width / 2.0;
    if let Some(m) = &monitor {
        let left = m.position().x as f64 + 8.0 * scale;
        let right = m.position().x as f64 + m.size().width as f64 - width - 8.0 * scale;
        x = x.min(right).max(left);
    }
    let y = icon.y + icon_size.height + 4.0 * scale;
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

fn show_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    place_under_tray(&window);
    let _ = window.show();
    let _ = window.set_focus();
    let app = app.clone();
    spawn(async move { refresh(&app, FRESH_FOR).await });
}

fn toggle_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        return;
    }
    // Clicking the icon may first close the window by taking its focus away:
    // do not reopen it right after.
    let hidden_at = *app.state::<Companion>().hidden_at.lock().unwrap();
    if hidden_at.is_none_or(|t| t.elapsed() > Duration::from_millis(300)) {
        show_window(app);
    }
}

pub fn run() {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .expect("HTTP client");

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Companion {
            client,
            session: AsyncMutex::new(Session {
                key: Key::Unread,
                last_call: None,
            }),
            checks: AsyncMutex::default(),
            view: Mutex::default(),
            hidden_at: Mutex::default(),
        })
        .invoke_handler(tauri::generate_handler![
            language,
            version,
            get_state,
            refresh_now,
            save_key,
            delete_key,
            update::check_update,
            update::install_update,
            open_portal,
            fit,
            hide,
            quit
        ])
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(false) => {
                let _ = window.hide();
                *window.state::<Companion>().hidden_at.lock().unwrap() = Some(Instant::now());
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = window.hide();
            }
            _ => {}
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let open = MenuItem::with_id(
                app,
                "open",
                if *FRENCH { "Ouvrir" } else { "Open" },
                true,
                None::<&str>,
            )?;
            let settings = MenuItem::with_id(
                app,
                "settings",
                if *FRENCH {
                    "Réglages…"
                } else {
                    "Settings…"
                },
                true,
                None::<&str>,
            )?;
            let quit = MenuItem::with_id(
                app,
                "quit",
                if *FRENCH { "Quitter" } else { "Quit" },
                true,
                None::<&str>,
            )?;
            TrayIconBuilder::with_id(TRAY)
                .icon_templated(tauri::include_image!("icons/tray.png"))
                .tooltip("Neuralwatt Companion")
                .menu(&Menu::with_items(app, &[&open, &settings, &quit])?)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_window(app),
                    "settings" => {
                        let _ = app.emit("open-settings", ());
                        show_window(app);
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_window(tray.app_handle());
                    }
                })
                .build(app)?;

            let handle = app.handle().clone();
            spawn(async move {
                update::check_if_due(&handle);
                refresh(&handle, FRESH_FOR).await;
                // Without a key, the icon alone does not say what to do.
                if !handle.state::<Companion>().view.lock().unwrap().has_key {
                    show_window(&handle);
                }
                loop {
                    tokio::time::sleep(POLL_EVERY).await;
                    refresh(&handle, FRESH_FOR).await;
                    update::check_if_due(&handle);
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to start Neuralwatt Companion");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_the_key_keeps_the_update_on_offer() {
        let update = UpdateView::Available {
            version: "0.2.0".into(),
        };
        let mut view = ViewState {
            ready: true,
            has_key: true,
            snapshot: None,
            error: Some(AppError::InvalidKey),
            update: update.clone(),
        };
        view.reset_account();
        assert!(view.ready && !view.has_key && view.error.is_none());
        assert_eq!(view.update, update);
    }
}
