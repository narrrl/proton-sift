//! Proton Sift for Linux and Windows.
//!
//! `proton-sift --demo` shows a made-up Drive, without an account. A name after
//! it opens that screen, for screenshots.

// A release build started from the Start menu brings no console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod design;
mod manage;

use app::App;

const USAGE: &str = "Usage: proton-sift [--demo [overview|map|folder|select|chunks|duplicates|computers|trash|question|queue|sign-in|locked]]";

fn main() -> iced::Result {
    let mut demo = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--demo" => demo = Some(arguments.next().unwrap_or_default()),
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            _ => {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
        }
    }
    // The SDK logs node IDs with its warnings, so only this app's own crates
    // speak unless asked otherwise.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("SIFT_LOG")
                .unwrap_or_else(|_| "proton_sift=warn,sift_drive=warn".into()),
        )
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();
    keep_out_of_core_dumps();
    // Resolving keys nests large futures, more than a default thread holds.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(16 * 1024 * 1024)
        .enable_all()
        .build()
        .expect("start the background threads");
    let handle = runtime.handle().clone();
    iced::application(
        move || App::boot(demo.as_deref(), handle.clone()),
        App::update,
        App::view,
    )
    .title("Proton Sift")
    .theme(App::theme)
    .subscription(App::subscription)
    .font(include_bytes!("../fonts/Inter-Regular.ttf").as_slice())
    .font(include_bytes!("../fonts/Inter-SemiBold.ttf").as_slice())
    .default_font(iced::Font::with_name("Inter"))
    .window(iced::window::Settings {
        size: (1080.0, 760.0).into(),
        min_size: Some((560.0, 480.0).into()),
        // What waits is finished first.
        exit_on_close_request: false,
        #[cfg(target_os = "linux")]
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: "io.narl.proton-sift".into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .run()
}

/// A crash must not write the index or the keys to disk. This also keeps other
/// programs of the same user from reading the memory.
fn keep_out_of_core_dumps() {
    #[cfg(target_os = "linux")]
    if rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
        .is_err()
    {
        tracing::warn!("core dumps could not be turned off");
    }
}
