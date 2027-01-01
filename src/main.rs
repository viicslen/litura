mod address;
mod apps;
mod bookmarks;
mod containers;
mod downloads;
mod extensions;
mod handlers;
mod history;
mod icon;
mod internal;
mod menu;
mod pages;
mod paint;
mod permissions;
mod private;
mod questions;
mod saving;
mod screen;
mod session;
mod settings;
mod shell;
mod suggestions;
mod unloading;

use cef::{args::Args, *};
use std::path::{Path, PathBuf};

/// Addresses and files from another program. It could pass anything, so only websites and files open.
fn addresses(line: &CommandLine, folder: &Path) -> Vec<String> {
    let mut arguments = CefStringList::new();
    line.arguments(Some(&mut arguments));
    arguments.into_iter().filter_map(|argument| address::from_outside(&argument, folder)).collect()
}

fn url_switch(line: &CommandLine) -> Option<String> {
    address::to_url(&CefString::from(&line.switch_value(Some(&"url".into()))).to_string())
}

wrap_app! {
    struct BrowserApp {
        data_dir: PathBuf,
    }

    impl App {
        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            pages::add_scheme(registrar);
        }

        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            // Otherwise CEF never asks us when a server wants a password, and the page only fails.
            if let Some(line) = command_line {
                line.append_switch(Some(&"disable-chrome-login-prompt".into()));
                // Otherwise Chromium fills in passwords as soon as a page loads, and any click there hands them to the site.
                // It also decodes video on the processor when the graphics card is from NVIDIA.
                let switch = CefString::from("enable-features");
                let others = CefString::from(&line.switch_value(Some(&switch))).to_string();
                let features = format!("{others},fill-on-account-select,VaapiOnNvidiaGPUs");
                line.append_switch_with_value(Some(&switch), Some(&features.trim_start_matches(',').into()));
                // Pages would wait for the keyring to unlock, for a key that a private window has no use for.
                if private::is_on() {
                    line.append_switch_with_value(Some(&"password-store".into()), Some(&"basic".into()));
                }
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(ProcessHandler::new(self.data_dir.clone()))
        }
    }
}

wrap_browser_process_handler! {
    struct ProcessHandler {
        data_dir: PathBuf,
    }

    impl BrowserProcessHandler {
        fn default_client(&self) -> Option<Client> {
            Some(handlers::ChromeWindowClient::new())
        }

        fn on_already_running_app_relaunch(
            &self,
            command_line: Option<&mut CommandLine>,
            current_directory: Option<&CefString>,
        ) -> i32 {
            let Some(line) = command_line else { return 0 };
            let folder = PathBuf::from(current_directory.map(CefString::to_string).unwrap_or_default());
            let mut urls = addresses(line, &folder);
            urls.extend(url_switch(line).filter(|url| address::is_web(url)));
            if line.has_switch(Some(&shell::NEW_WINDOW.into())) != 0 {
                shell::open_new_window(urls);
            } else {
                shell::open_from_outside(urls);
            }
            1
        }

        fn on_context_initialized(&self) {
            let folder = std::env::current_dir().unwrap_or_default();
            let mut urls = Vec::new();
            if let Some(line) = command_line_get_global() {
                urls.extend(url_switch(&line));
                urls.extend(addresses(&line, &folder));
            }
            // Chromium would remember for days who got past a warning about a certificate.
            if let Some(context) = request_context_get_global_context() {
                context.clear_certificate_exceptions(None);
            }
            settings::load(&self.data_dir.join("settings"));
            handlers::apply_appearance();
            pages::serve();
            containers::load(&self.data_dir);
            shell::open_windows(self.data_dir.clone(), urls);
        }
    }
}

fn main() {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();

    // CEF starts this same binary for its renderer, GPU and other child processes.
    let exit_code =
        execute_process(Some(args.as_main_args()), Some(&mut unloading::RendererApp::new()), std::ptr::null_mut());
    if exit_code >= 0 {
        std::process::exit(exit_code);
    }

    let data_dir = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("HOME is not set")).join(".local/share"))
        .join("litura");
    private::clean_up();
    let data_dir = if std::env::args().any(|argument| argument.strip_prefix("--") == Some(private::SWITCH)) {
        private::start(&data_dir).expect("could not create a private profile")
    } else {
        data_dir
    };
    let folder = data_dir.clone();
    let path = |path: PathBuf| CefString::from(path.to_str().expect("the data directory is not valid UTF-8"));
    let settings = Settings {
        root_cache_path: path(data_dir.clone()),
        cache_path: path(data_dir.join("Default")),
        ..Default::default()
    };
    let started = initialize(
        Some(args.as_main_args()),
        Some(&settings),
        Some(&mut BrowserApp::new(data_dir)),
        std::ptr::null_mut(),
    );
    // The running browser got the addresses.
    let passed_on = Resultcode::NORMAL_EXIT_PROCESS_NOTIFIED;
    if started != 1 && get_exit_code() == passed_on.get_raw() as i32 {
        return;
    }
    assert_eq!(started, 1, "CEF failed to start");
    // Only now is it certain that no other process uses the folder.
    containers::clean_up(&folder);
    run_message_loop();
    shell::finish_reads();
    shutdown();
    containers::clean_up(&folder);
    private::end();
}
