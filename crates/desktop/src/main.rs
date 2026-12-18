#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use git_canvas_core::gh_cli::GhService;
use git_canvas_core::github::build_http_client;
use git_canvas_core::services::{
    resolve_protected_roots, resolve_storage_dir, AppServices,
};
use git_canvas_core::storage::{StoragePaths, StorageService};
use single_instance::SingleInstance;

mod anim;
mod app;
mod cell_fx;
mod glass;
mod icons;
mod motion;
mod pending;
mod theme;
#[cfg(test)]
mod ui_audit_tests;
pub mod views;
pub mod widgets;

const APP_IDENTIFIER: &str = "com.thuantran.github-contribution-filler";
const SINGLE_INSTANCE_ID: &str = "com.thuantran.github-contribution-filler.desktop";

fn acquire_single_instance(name: &str) -> Result<SingleInstance, String> {
    SingleInstance::new(name)
        .map_err(|err| format!("Không thể khởi tạo khóa đơn phiên bản ứng dụng: {err}"))
}

fn resolve_app_storage_dir() -> PathBuf {
    let base = dirs::data_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("AppData").join("Roaming")))
        .unwrap_or_else(std::env::temp_dir)
        .join(APP_IDENTIFIER);
    resolve_storage_dir(&base, cfg!(debug_assertions))
}

fn resolve_default_repo_path() -> PathBuf {
    dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
        .unwrap_or_else(std::env::temp_dir)
        .join("ContributionFiller")
        .join("contribution-repo")
}

fn load_window_icon() -> Option<iced::window::Icon> {
    const ICON_PNG: &[u8] = include_bytes!("../../../build/icon.png");
    let img = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png).ok()?;
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    iced::window::icon::from_rgba(rgba.into_raw(), w, h).ok()
}

struct SingleWorkerTokioExecutor(tokio::runtime::Runtime);

impl iced::Executor for SingleWorkerTokioExecutor {
    fn new() -> Result<Self, std::io::Error> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(2)
            .thread_keep_alive(std::time::Duration::from_secs(5))
            .enable_all()
            .build()
            .map(Self)
    }

    fn spawn(&self, future: impl std::future::Future<Output = ()> + Send + 'static) {
        drop(self.0.spawn(future));
    }

    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.0.enter();
        f()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn block_on<T>(&self, future: impl std::future::Future<Output = T>) -> T {
        self.0.block_on(future)
    }
}

fn build_app_services() -> Result<Arc<AppServices>, String> {
    let storage_dir = resolve_app_storage_dir();
    std::fs::create_dir_all(&storage_dir)
        .map_err(|err| format!("Không thể tạo thư mục lưu trữ ứng dụng: {err}"))?;

    let default_repo_path = resolve_default_repo_path();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let (app_root, extra_roots) =
        resolve_protected_roots(cfg!(debug_assertions), exe_dir, None, &storage_dir);

    let storage = StorageService::new(
        StoragePaths {
            config_file: storage_dir.join(".tool-config.json"),
            history_file: storage_dir.join(".tool-history.json"),
            default_repo_path,
        },
        app_root,
        extra_roots,
    );

    let http_client = build_http_client()?;

    Ok(Arc::new(AppServices {
        storage,
        gh: GhService::new(),
        http_client,
        repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
    }))
}

/// Release builds have no console, so a startup error is only visible if shown to the user.
fn report_startup_error<E: std::fmt::Display>(
    result: Result<(), E>,
    show: impl FnOnce(&str),
) -> Result<(), E> {
    if let Err(err) = &result {
        show(&err.to_string());
    }
    result
}

fn show_startup_error_dialog(description: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("GitHub Contribution Filler")
        .set_description(description)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// Runs the app and reports a startup error. `run` parks the single-instance guard in the slot
/// it is given, and the guard is dropped only after the error dialog is closed, so an installer
/// keeps seeing the mutex while the dialog is open.
fn run_and_report_startup_error<E: std::fmt::Display>(
    run: impl FnOnce(&mut Option<SingleInstance>) -> Result<(), E>,
    show: impl FnOnce(&str),
) -> Result<(), E> {
    let mut instance_guard = None;
    let result = report_startup_error(run(&mut instance_guard), show);
    drop(instance_guard);
    result
}

/// A machine with no real GPU may offer a software adapter (Microsoft Basic Render Driver):
/// iced_wgpu does not refuse it (`iced_wgpu-0.14.0/src/window/compositor.rs:84-94` asks for
/// `force_fallback_adapter: false`, and wgpu-core `instance.rs` ranks a CPU adapter last but
/// still picks it when it is the only one), and a full-window shader on it would load the CPU.
/// Then the app asks for tiny-skia, which draws the static glass. An explicit `ICED_BACKEND`
/// is left alone.
///
/// Looking at the adapters takes about 150 ms (it creates a D3D12 device per adapter), so it
/// runs on a thread beside `build_app_services` and `prefer_tiny_skia_without_a_gpu` waits for
/// it, before iced starts and while no other thread of ours is running.
fn start_gpu_probe() -> Option<std::thread::JoinHandle<bool>> {
    if std::env::var_os("ICED_BACKEND").is_some() {
        return None;
    }
    std::thread::Builder::new()
        .name("gpu-probe".into())
        .spawn(views::glass_gpu::machine_has_only_software_adapters)
        .ok()
}

fn prefer_tiny_skia_without_a_gpu(probe: Option<std::thread::JoinHandle<bool>>) {
    // A probe that panicked says nothing: leave the choice to iced.
    if probe.and_then(|probe| probe.join().ok()) == Some(true) {
        std::env::set_var("ICED_BACKEND", "tiny-skia");
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    run_and_report_startup_error(run, show_startup_error_dialog)
}

fn run(
    instance_guard: &mut Option<SingleInstance>,
) -> Result<(), Box<dyn std::error::Error>> {
    let instance = acquire_single_instance(SINGLE_INSTANCE_ID)
        .map_err(std::io::Error::other)?;
    if !instance.is_single() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title("GitHub Contribution Filler")
            .set_description("GitHub Contribution Filler đang chạy ở một cửa sổ khác.")
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
        return Ok(());
    }
    *instance_guard = Some(instance);
    let gpu_probe = start_gpu_probe();

    let services = build_app_services().map_err(std::io::Error::other);
    prefer_tiny_skia_without_a_gpu(gpu_probe);
    let services = services?;

    let window = app::window_plan(None);
    let builder = theme::BUNDLED_FONTS.into_iter().fold(
        iced::application(
            move || app::App::boot(Arc::clone(&services)),
            app::App::update,
            app::App::view,
        )
        .title("GitHub Contribution Filler")
        .theme(|_: &app::App| theme::dark_theme())
        .default_font(theme::UI_FONT),
        |app, bytes| app.font(bytes),
    );

    builder
        .executor::<SingleWorkerTokioExecutor>()
        .subscription(app::App::subscription)
        .window(iced::window::Settings {
            size: window.size,
            min_size: Some(window.min_size),
            position: iced::window::Position::SpecificWith(app::initial_window_position),
            icon: load_window_icon(),
            // The app decides when to close, so a running repository operation can finish.
            exit_on_close_request: false,
            ..Default::default()
        })
        .run()?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_instance_blocks_second_acquire_with_same_mutex() {
        let unique_name = format!(
            "com.thuantran.github-contribution-filler.test.{}.{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        );

        let first = acquire_single_instance(&unique_name).expect("first single-instance acquire");
        assert!(first.is_single());

        let second =
            acquire_single_instance(&unique_name).expect("second single-instance acquire");
        assert!(!second.is_single());

        drop(second);
        drop(first);

        let third = acquire_single_instance(&unique_name)
            .expect("re-acquire after dropping first guard");
        assert!(third.is_single());
    }

    #[test]
    fn startup_error_is_shown_and_returned() {
        let mut shown = None;
        let result = report_startup_error(Err("renderer unavailable".to_string()), |text| {
            shown = Some(text.to_string());
        });
        assert_eq!(result, Err("renderer unavailable".to_string()));
        assert_eq!(shown.as_deref(), Some("renderer unavailable"));
    }

    #[test]
    fn instance_guard_outlives_the_startup_error_dialog() {
        let name = format!(
            "com.thuantran.github-contribution-filler.test.guard.{}.{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        );
        let mut held_while_dialog_open = None;

        let result = run_and_report_startup_error(
            |slot| {
                *slot = Some(acquire_single_instance(&name).expect("acquire"));
                Err("renderer unavailable".to_string())
            },
            |_| {
                let probe = acquire_single_instance(&name).expect("probe acquire");
                held_while_dialog_open = Some(!probe.is_single());
            },
        );

        assert_eq!(result, Err("renderer unavailable".to_string()));
        assert_eq!(held_while_dialog_open, Some(true), "guard was dropped before the dialog");
        let after = acquire_single_instance(&name).expect("re-acquire");
        assert!(after.is_single(), "guard must be released once the dialog is closed");
    }

    #[test]
    fn successful_startup_shows_no_dialog() {
        let result = report_startup_error(Ok::<(), String>(()), |_| panic!("no dialog expected"));
        assert!(result.is_ok());
    }

    #[test]
    fn window_icon_decodes_from_embedded_png() {
        assert!(load_window_icon().is_some());
    }

    #[test]
    fn single_worker_tokio_executor_initializes_and_runs_futures() {
        use iced::Executor as _;
        let exec = SingleWorkerTokioExecutor::new().expect("executor init");
        let val = exec.block_on(async {
            let handle = tokio::spawn(async { 42u32 });
            handle.await.expect("join")
        });
        assert_eq!(val, 42);

        let inside_runtime = exec.enter(|| tokio::runtime::Handle::try_current().is_ok());
        assert!(inside_runtime, "Executor::enter must enter the Tokio runtime");

        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        exec.spawn(async move {
            let _ = tx.send(99u32);
        });
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2))
                .expect("spawned future must deliver result"),
            99
        );
    }

    #[test]
    fn storage_and_protected_roots_resolve_safely() {
        let storage_dir = resolve_app_storage_dir();
        let expected_suffix = if cfg!(debug_assertions) {
            "com.thuantran.github-contribution-filler-dev"
        } else {
            "com.thuantran.github-contribution-filler"
        };
        assert_eq!(
            storage_dir.file_name().and_then(|n| n.to_str()),
            Some(expected_suffix)
        );

        let default_repo = resolve_default_repo_path();
        assert_eq!(
            default_repo.file_name().and_then(|n| n.to_str()),
            Some("contribution-repo")
        );

        let (app_root, extra_roots) =
            resolve_protected_roots(cfg!(debug_assertions), None, None, &storage_dir);
        let storage = StorageService::new(
            StoragePaths {
                config_file: storage_dir.join(".tool-config.json"),
                history_file: storage_dir.join(".tool-history.json"),
                default_repo_path: default_repo,
            },
            app_root,
            extra_roots,
        );
        assert!(storage.validate_path(&storage_dir.to_string_lossy()).is_err());
    }
}
