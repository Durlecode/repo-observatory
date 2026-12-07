use std::sync::Arc;

use chrono::Utc;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::app::{show_main, AppState};
use crate::contracts::{RepositorySummary, SelectRepoPayload, Settings};
use crate::time_util::parse_iso;

const TRAY_ID: &str = "observatory-tray";
const MAX_TRAY_REPOS: usize = 5;

pub fn init<R: Runtime>(app: &AppHandle<R>, state: &Arc<AppState<R>>) -> tauri::Result<()> {
    let settings = &state.initial_settings;
    let menu = build_menu(app, settings, &[])?;
    #[cfg(target_os = "macos")]
    let tray = {
        let image = Image::from_bytes(include_bytes!("../icons/tray-template@2x.png"))?;
        TrayIconBuilder::with_id(TRAY_ID)
            .icon_templated(image)
            .menu(&menu)
            .show_menu_on_left_click(true)
            .on_menu_event(|app, event| handle_menu(app, event.id().as_ref()))
            .build(app)?
    };
    #[cfg(not(target_os = "macos"))]
    let tray = {
        let image = Image::from_bytes(include_bytes!("../icons/32x32.png"))?;
        TrayIconBuilder::with_id(TRAY_ID)
            .icon(image)
            .tooltip(tray_tooltip(settings, &[]))
            .menu(&menu)
            .show_menu_on_left_click(true)
            .on_menu_event(|app, event| handle_menu(app, event.id().as_ref()))
            .build(app)?
    };
    tray.set_visible(settings.show_tray_icon)?;
    #[cfg(target_os = "macos")]
    tray.set_title(active_title(settings, &[]).as_deref())?;
    Ok(())
}

/// Menu and title are rebuilt on the main thread because native tray/menu objects are main-thread only.
pub fn refresh<R: Runtime>(
    app: &AppHandle<R>,
    settings: &Settings,
    repositories: &[RepositorySummary],
) {
    let handle = app.clone();
    let main_app = app.clone();
    let settings = settings.clone();
    let repositories = repositories.to_vec();
    let _ = handle.run_on_main_thread(move || {
        let Some(tray) = main_app.tray_by_id(TRAY_ID) else {
            return;
        };
        let _ = tray.set_visible(settings.show_tray_icon);
        if let Ok(menu) = build_menu(&main_app, &settings, &repositories) {
            let _ = tray.set_menu(Some(menu));
        }
        #[cfg(target_os = "macos")]
        let _ = tray.set_title(active_title(&settings, &repositories).as_deref());
        #[cfg(not(target_os = "macos"))]
        let _ = tray.set_tooltip(Some(tray_tooltip(&settings, &repositories)));
    });
}

fn handle_menu<R: Runtime>(app: &AppHandle<R>, id: &str) {
    match id {
        "open" => show_main(app),
        "rescan" => {
            let state = Arc::clone(app.state::<Arc<AppState<R>>>().inner());
            tauri::async_runtime::spawn(async move {
                let _ = state.refresh_workspace().await;
            });
        }
        "quit" => app.exit(0),
        _ => {
            if let Some(repository_id) = id.strip_prefix("repo:") {
                show_main(app);
                let _ = app.emit(
                    "observatory:select-repo",
                    SelectRepoPayload {
                        id: repository_id.to_string(),
                    },
                );
            }
        }
    }
}

fn build_menu<R: Runtime>(
    app: &AppHandle<R>,
    settings: &Settings,
    repositories: &[RepositorySummary],
) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    let modified = repositories
        .iter()
        .filter(|repository| is_dirty(repository))
        .count();
    let summary = if settings.root.is_some() {
        format!("{} repositories · {} modified", repositories.len(), modified)
    } else {
        "No folder selected".to_string()
    };
    menu.append(&MenuItem::with_id(
        app,
        "summary",
        summary,
        false,
        None::<&str>,
    )?)?;

    let candidates = active_repositories(settings, repositories);
    if !candidates.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for repository in candidates {
            let mut label = format!("{} · {}", repository.name, repository.branch);
            if repository.error.is_some() {
                label.push_str(" · error");
            }
            let label = truncate_label(&label, 56);
            let id = format!("repo:{}", repository.id);
            menu.append(&MenuItem::with_id(app, id, label, true, None::<&str>)?)?;
        }
    }

    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        "open",
        "Open Repo Observatory",
        true,
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        "rescan",
        "Rescan",
        settings.root.is_some(),
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        "quit",
        "Quit",
        true,
        None::<&str>,
    )?)?;
    Ok(menu)
}

fn active_repositories<'a>(
    settings: &Settings,
    repositories: &'a [RepositorySummary],
) -> Vec<&'a RepositorySummary> {
    let now = Utc::now();
    let threshold = settings.activity_threshold.duration();
    let mut selected: Vec<&RepositorySummary> = repositories
        .iter()
        .filter(|repository| is_dirty(repository) || is_recent(repository, now, threshold))
        .collect();
    selected.sort_by(|left, right| {
        dirty_count(right)
            .cmp(&dirty_count(left))
            .then_with(|| last_activity(right).cmp(&last_activity(left)))
            .then_with(|| left.name.cmp(&right.name))
    });
    selected.truncate(MAX_TRAY_REPOS);
    selected
}

#[cfg(target_os = "macos")]
fn active_title(settings: &Settings, repositories: &[RepositorySummary]) -> Option<String> {
    if !settings.show_tray_icon {
        return None;
    }
    let active = active_count(settings, repositories);
    if active == 0 {
        None
    } else {
        Some(active.to_string())
    }
}

#[cfg(not(target_os = "macos"))]
fn tray_tooltip(settings: &Settings, repositories: &[RepositorySummary]) -> String {
    let active = active_count(settings, repositories);
    if active == 0 {
        "Repo Observatory".to_string()
    } else {
        format!("Repo Observatory · {active} active")
    }
}

fn active_count(settings: &Settings, repositories: &[RepositorySummary]) -> usize {
    let now = Utc::now();
    let threshold = settings.activity_threshold.duration();
    repositories
        .iter()
        .filter(|repository| is_dirty(repository) || is_recent(repository, now, threshold))
        .count()
}

fn is_dirty(repository: &RepositorySummary) -> bool {
    repository.staged + repository.unstaged + repository.untracked + repository.conflicts > 0
}

fn dirty_count(repository: &RepositorySummary) -> u64 {
    repository.staged + repository.unstaged + repository.untracked + repository.conflicts
}

fn last_activity(repository: &RepositorySummary) -> Option<chrono::DateTime<Utc>> {
    let activity = repository
        .activity
        .as_ref()
        .and_then(|activity| activity.last_changed_at.as_deref())
        .and_then(parse_iso);
    let estimate = repository
        .local_modification_estimate
        .as_ref()
        .and_then(|estimate| parse_iso(&estimate.at));
    match (activity, estimate) {
        (Some(activity), Some(estimate)) => Some(activity.max(estimate)),
        (Some(activity), None) => Some(activity),
        (None, Some(estimate)) => Some(estimate),
        (None, None) => None,
    }
}

fn is_recent(
    repository: &RepositorySummary,
    now: chrono::DateTime<Utc>,
    threshold: chrono::Duration,
) -> bool {
    last_activity(repository).map_or(false, |activity| {
        now.signed_duration_since(activity) <= threshold
    })
}

fn truncate_label(value: &str, max_chars: usize) -> String {
    let cleaned: String = value
        .chars()
        .map(|value| if value.is_control() { ' ' } else { value })
        .collect();
    let mut result = String::new();
    for character in cleaned.chars().take(max_chars) {
        result.push(character);
    }
    if cleaned.chars().count() > max_chars {
        result.push('…');
    }
    result
}
