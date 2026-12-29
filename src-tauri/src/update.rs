//! New versions of the app: published on GitHub Releases, signed with the project's key.

use crate::error::AppError;
use crate::{publish, Companion};
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use std::path::Path;
use std::time::Duration;
use tauri::async_runtime::spawn;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const CHECK_EVERY: TimeDelta = TimeDelta::hours(24);
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
/// The plugin sets no limit: a stalled download would never end.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// What the interface shows about updates.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateView {
    #[default]
    None,
    Available {
        version: String,
    },
    Installing {
        version: String,
    },
}

impl UpdateView {
    fn checked(&mut self, found: Option<String>) {
        if !matches!(self, Self::Installing { .. }) {
            *self = found.map_or(Self::None, |version| Self::Available { version });
        }
    }

    /// False when there is nothing to install, or when it is already being installed.
    fn start(&mut self) -> bool {
        let Self::Available { version } = self else {
            return false;
        };
        *self = Self::Installing {
            version: std::mem::take(version),
        };
        true
    }

    fn failed(&mut self) {
        if let Self::Installing { version } = self {
            *self = Self::Available {
                version: std::mem::take(version),
            };
        }
    }
}

/// Behind one lock: never a check during an install.
#[derive(Default)]
pub struct Checks {
    last: Option<DateTime<Utc>>,
    found: Option<Update>,
}

/// Uses the system clock: `Instant` stands still while the Mac sleeps.
fn is_due(last_check: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    last_check.is_none_or(|last| (now - last).abs() >= CHECK_EVERY)
}

/// Opened from the `.dmg`, or before being moved out of the downloads, the app runs
/// from a read-only place where it cannot be replaced.
fn must_be_moved(exe: &Path) -> bool {
    exe.starts_with("/Volumes") || exe.iter().any(|part| part == "AppTranslocation")
}

pub fn check_if_due(app: &AppHandle) {
    let app = app.clone();
    spawn(async move {
        let companion = app.state::<Companion>();
        let Ok(mut checks) = companion.checks.try_lock() else {
            return;
        };
        if is_due(checks.last, Utc::now()) {
            // Nobody asked for this check: a failure stays silent.
            let _ = check(&app, &mut checks).await;
        }
    });
}

async fn check(app: &AppHandle, checks: &mut Checks) -> Result<bool, AppError> {
    // Outside an .app bundle, the plugin would replace the build folder.
    if tauri::is_dev() {
        return Err(AppError::UpdateCheck);
    }
    checks.last = Some(Utc::now());
    let updater = app
        .updater_builder()
        .timeout(CHECK_TIMEOUT)
        .build()
        .map_err(|_| AppError::UpdateCheck)?;
    checks.found = updater.check().await.map_err(|_| AppError::UpdateCheck)?;
    let version = checks.found.as_ref().map(|update| update.version.clone());
    let available = version.is_some();
    publish(app, |v| v.update.checked(version));
    Ok(available)
}

/// Returns whether a newer version exists.
#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<bool, AppError> {
    let companion = app.state::<Companion>();
    let mut checks = companion.checks.lock().await;
    check(&app, &mut checks).await
}

/// Restarts the app in the new version when it succeeds.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), AppError> {
    if std::env::current_exe().is_ok_and(|exe| must_be_moved(&exe)) {
        return Err(AppError::UpdateLocation);
    }
    let mut started = false;
    publish(&app, |v| started = v.update.start());
    if !started {
        return Ok(());
    }
    let companion = app.state::<Companion>();
    let checks = companion.checks.lock().await;
    let installed = match checks.found.clone() {
        Some(mut update) => {
            update.timeout = Some(DOWNLOAD_TIMEOUT);
            // Checks the signature and the version it was made for before installing.
            update.download_and_install(|_, _| {}, || {}).await.is_ok()
        }
        None => false,
    };
    if installed {
        app.restart();
    }
    publish(&app, |v| v.update.failed());
    Err(AppError::UpdateInstall)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;

    fn available(version: &str) -> UpdateView {
        UpdateView::Available {
            version: version.into(),
        }
    }

    fn installing(version: &str) -> UpdateView {
        UpdateView::Installing {
            version: version.into(),
        }
    }

    #[test]
    fn checks_at_launch_then_once_a_day() {
        let now = Utc::now();
        assert!(is_due(None, now));
        assert!(!is_due(Some(now - TimeDelta::hours(23)), now));
        assert!(is_due(Some(now - TimeDelta::hours(24)), now));
    }

    #[test]
    fn checks_again_when_the_clock_was_set_back() {
        let now = Utc::now();
        assert!(!is_due(Some(now + TimeDelta::minutes(5)), now));
        assert!(is_due(Some(now + TimeDelta::days(30)), now));
    }

    #[test]
    fn must_be_moved_from_disk_images_and_temporary_places() {
        let exe = "Neuralwatt Companion.app/Contents/MacOS/neuralwatt-companion";
        for ok in [
            "/Applications",
            "/Users/ana/Applications",
            "/Users/ana/Volumes",
        ] {
            assert!(!must_be_moved(&Path::new(ok).join(exe)), "{ok}");
        }
        for bad in [
            "/Volumes/Neuralwatt Companion",
            "/private/var/folders/ab/cd/T/AppTranslocation/1234-ABCD/d",
        ] {
            assert!(must_be_moved(&Path::new(bad).join(exe)), "{bad}");
        }
    }

    #[test]
    fn a_check_replaces_or_withdraws_the_offer() {
        let mut view = UpdateView::None;
        view.checked(Some("0.2.0".into()));
        assert_eq!(view, available("0.2.0"));
        view.checked(Some("0.3.0".into()));
        assert_eq!(view, available("0.3.0"));
        view.checked(None);
        assert_eq!(view, UpdateView::None);
    }

    #[test]
    fn installs_once_and_offers_again_after_a_failure() {
        let mut view = UpdateView::None;
        assert!(!view.start());
        view = available("0.2.0");
        assert!(view.start());
        assert_eq!(view, installing("0.2.0"));
        assert!(!view.start());
        view.checked(None);
        assert_eq!(view, installing("0.2.0"));
        view.failed();
        assert_eq!(view, available("0.2.0"));
    }
}
