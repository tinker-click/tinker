//! The server's own error reports. A test binary of its own: error reporting is set up
//! once per process, and these tests need it on.

use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use tenkts_server::auth::Auth;
use tenkts_server::paddle::Event;
use tenkts_server::Allow;

/// Applying a Paddle event holds the database for its transaction. An error it
/// reports on the way (here: a transaction this server did not make) used to lock the
/// database again on the same thread, which waits forever and stops the whole server.
#[test]
fn an_error_reported_while_applying_a_paddle_event_does_not_lock_up_the_server() {
    let auth = Arc::new(Auth::in_memory(
        vec![],
        "http://localhost",
        Allow::parse("*"),
    ));
    tenkts_server::install_error_reporting(auth.clone());
    let event = Event::parse(
        br#"{"event_id":"evt_01","event_type":"transaction.completed","occurred_at":"2026-11-12T10:00:00.000000Z","data":{"id":"txn_01"}}"#,
    )
    .unwrap();

    let (done, wait) = mpsc::channel();
    let applier = auth.clone();
    std::thread::spawn(move || done.send(applier.apply_paddle_event(&event)).unwrap());
    let outcome = wait
        .recv_timeout(Duration::from_secs(10))
        .expect("applying the event never finished: the database is locked twice");
    assert_eq!(outcome.unwrap(), "txn_01 is not a purchase of this server");

    // The report is still kept, once the event has let go of the database.
    let start = Instant::now();
    loop {
        let log = auth.error_log(None, &[], 10, false).unwrap().to_string();
        if log.contains("Paddle completed transaction txn_01, which this server did not make") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no error report: {log}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
