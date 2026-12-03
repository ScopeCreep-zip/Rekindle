#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    rekindle_utils::process_limits::cap_descriptors_below_fd_setsize()
        .expect("cannot bound file descriptors for libdbus");
    rekindle_lib::run();
}
