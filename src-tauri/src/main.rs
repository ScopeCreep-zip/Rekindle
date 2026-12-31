#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args_os().skip(1).any(|arg| arg == "--version") {
        use std::io::Write;
        if writeln!(
            std::io::stdout(),
            "Rekindle {}",
            rekindle_ipc::build_identity::LONG_VERSION
        )
        .is_err()
        {
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "linux")]
    rekindle_utils::process_limits::cap_descriptors_below_fd_setsize()
        .expect("cannot bound file descriptors for libdbus");
    rekindle_lib::run();
}
