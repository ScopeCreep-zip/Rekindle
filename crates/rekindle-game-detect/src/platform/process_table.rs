pub(crate) struct ProcessTable(sysinfo::System);

impl ProcessTable {
    /// On Linux, sysinfo caches a stat file per indexed process and thread
    /// (`sysinfo` 0.38.4 `lib.rs:131-153`). These files pushed the app past
    /// 1,024 descriptors, where libdbus's `select()` overflowed its `fd_set`.
    /// Disable caching once before the first refresh.
    pub(crate) fn new() -> Self {
        static NO_HELD_FILES: std::sync::Once = std::sync::Once::new();
        NO_HELD_FILES.call_once(|| {
            let _ = sysinfo::set_open_files_limit(0);
        });
        Self(sysinfo::System::new())
    }

    /// Serialise refreshes in unit tests. Keep the guard through the callback
    /// so the descriptor test can inspect the live table after its refresh.
    pub(crate) fn with_scan<T>(&mut self, scan: impl FnOnce(&mut sysinfo::System) -> T) -> T {
        #[cfg(test)]
        let _scan = crate::test_support::process_scan();
        scan(&mut self.0)
    }
}
