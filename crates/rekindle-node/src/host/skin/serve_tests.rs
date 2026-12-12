use futures::FutureExt;
use rekindle_ipc::HostApi;

use super::*;
use crate::host::{runtime::tests::skin_requests::stand_in, test_fixtures::offline_host};

#[test]
fn a_prepared_builtin_borrows_the_package_and_serves_without_a_blocking_slot() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let host = offline_host(&dir).await;
        let (_, pack) = builtin::find(builtin::DEFAULT).unwrap();
        let canonical = rekindle_skin::validate::run(pack.bytes).unwrap();
        host.ctx
            .skin
            .helper
            .set(stand_in(&dir, &Ok(canonical)))
            .unwrap();
        let applied = get(&host.ctx, Some(conform::ID.to_owned())).await.unwrap();
        let paths = [&applied.tokens_href, &applied.images[0]].map(|url| {
            // The desktop scheme handler passes the URI path without its query.
            let path = url
                .strip_prefix(serve::origin())
                .unwrap()
                .split('?')
                .next()
                .unwrap();
            let (address, file) = serve::parse_path(path).unwrap();
            let expected = serve::body(pack.bytes, address, file).unwrap().unwrap();
            let cache = match file {
                File::Stylesheet => Cache::NoStore,
                File::Image { .. } => Cache::Immutable,
            };
            (path, expected, cache)
        });

        let (entered, blocked) = tokio::sync::oneshot::channel();
        let (release, hold) = std::sync::mpsc::channel::<()>();
        let worker = tokio::task::spawn_blocking(move || {
            let _ = entered.send(());
            let _ = hold.recv();
        });
        blocked.await.unwrap();
        let package = builtin_package(&host.ctx, conform::ID).now_or_never();
        let answers = paths
            .each_ref()
            .map(|(path, _, _)| host.skin_file(path).now_or_never());
        drop(release);
        worker.await.unwrap();

        let package = package
            .expect("cached lookup can run on the async worker")
            .unwrap();
        let Cow::Borrowed(bytes) = package.bytes else {
            panic!("built-in lookup allocated a copy of the package");
        };
        assert!(std::ptr::eq(bytes, pack.bytes));
        for (answer, (_, expected, cache)) in answers.into_iter().zip(paths) {
            let answer = answer
                .expect("ready file can run on the async worker")
                .unwrap();
            assert_eq!(answer.bytes, expected.bytes);
            assert_eq!(answer.content_type, expected.content_type);
            assert_eq!(answer.cache_control, cache.header());
        }
    });
}
