mod address;
mod apps;
mod downloads;
mod handlers;
mod history;
mod internal;
mod pages;
mod paint;
mod permissions;
mod settings;
mod shell;
mod suggestions;
mod unloading;

use cef::{args::Args, *};
use std::path::PathBuf;

wrap_app! {
    struct BrowserApp {
        data_dir: PathBuf,
    }

    impl App {
        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            pages::add_scheme(registrar);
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

        fn on_context_initialized(&self) {
            let url = command_line_get_global()
                .map(|line| CefString::from(&line.switch_value(Some(&CefString::from("url")))).to_string())
                .and_then(|url| address::to_url(&url))
                .unwrap_or_else(|| shell::BLANK.into());
            settings::load(&self.data_dir.join("settings"));
            handlers::apply_appearance();
            pages::serve();
            shell::open_window(self.data_dir.clone(), url);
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
    assert_eq!(started, 1, "CEF failed to start");
    run_message_loop();
    shutdown();
}
